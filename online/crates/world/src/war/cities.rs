//! When a city can be besieged: its daily hours and its shield.

use super::config::millis;
use super::{config, marches, sea};
use crate::empire::Unit;
use anyhow::Result;
use claudius_protocol::{AccountId, BattleId, CityId, Millis, ReplyValue, RequestError, Resource};
use std::time::Duration;

const MINUTE: Millis = 60_000;
const DAY: Millis = 24 * 60 * MINUTE;
const MINUTES_OF_A_DAY: u16 = 1440;

/// What the war needs to know about a city.
#[derive(Clone, Debug)]
pub struct City {
    pub owner: AccountId,
    pub position: (i16, i16),
    pub is_coastal: bool,
    pub produces: Vec<i16>,
    pub population: i32,
    pub has_attacked: bool,
    pub shield_until: Option<Millis>,
    window_start: u16,
    pub battle: Option<BattleId>,
    /// Nobody can close its port until then.
    pub truce_until: Option<Millis>,
    /// The server governs it. It can always be attacked, and whoever does it is no enemy of the players.
    pub is_neighbour: bool,
}

/// `None` if it does not exist (any more).
pub async fn find(unit: &Unit, id: CityId) -> Result<Option<City>> {
    let sql = "select c.owner, s.x, s.y, s.coastal, s.produces, c.population, c.has_attacked,
                   (extract(epoch from c.shield_until) * 1000)::bigint, c.siege_window_start, c.battle, c.sea_truce_until,
                   c.neighbour > 0
               from cities c join slots s on s.id = c.slot where c.id = $1";
    let row = unit.db().query_opt(&unit.prepare(sql).await?, &[&id]).await?;
    Ok(row.map(|row| City {
        owner: row.get(0),
        position: (row.get(1), row.get(2)),
        is_coastal: row.get(3),
        produces: row.get(4),
        population: row.get(5),
        has_attacked: row.get(6),
        shield_until: row.get(7),
        window_start: row.get::<_, i16>(8) as u16,
        battle: row.get(9),
        truce_until: row.get(10),
        is_neighbour: row.get(11),
    }))
}

impl City {
    pub fn is_shielded(&self, now: Millis) -> bool {
        self.shield_until.is_some_and(|until| until > now)
    }

    /// Whether an army may set out against it. An army on its way does not turn back because people left the city: only a
    /// shield stops it.
    pub fn is_protected(&self, now: Millis) -> bool {
        let is_small = self.population < config().shield.min_population;
        self.is_shielded(now) || (is_small && !self.has_attacked && !self.is_neighbour)
    }

    /// The first moment, from now on, when a siege or a blockade may begin, if nothing changes.
    pub fn next_opening(&self, now: Millis) -> Millis {
        let from = self.shield_until.map_or(now, |until| until.max(now));
        next_opening(self.window_start, window_minutes(self.is_neighbour), from)
    }

    pub fn makes(&self, resource: Resource) -> bool {
        self.produces.contains(&resource.into())
    }
}

/// Of each day, in which a siege of a city may begin.
pub fn window_minutes(is_neighbour: bool) -> u16 {
    if is_neighbour {
        MINUTES_OF_A_DAY
    } else {
        config().siege_window_minutes
    }
}

/// `from` itself if it is within the hours.
fn next_opening(start_minute: u16, minutes: u16, from: Millis) -> Millis {
    let since_opening = (from - i64::from(start_minute) * MINUTE).rem_euclid(DAY);
    if since_opening < i64::from(minutes) * MINUTE {
        from
    } else {
        from + DAY - since_opening
    }
}

/// `SetSiegeWindow`. It always takes effect after the same time, so that no answer tells whether an army is on its way. But
/// if everybody can see that nobody could begin a siege before that, it does at once: a new city chooses its hours.
pub async fn set_window(
    unit: &mut Unit,
    account: AccountId,
    city: CityId,
    start_minute: u16,
) -> Result<Result<ReplyValue, RequestError>> {
    if start_minute >= MINUTES_OF_A_DAY {
        return Ok(Err(RequestError::Invalid));
    }
    let sql = "select owner, (extract(epoch from siege_window_changed_at) * 1000)::bigint,
                   (extract(epoch from shield_until) * 1000)::bigint
               from cities where id = $1";
    let Some(row) = unit.db().query_opt(&unit.prepare(sql).await?, &[&city]).await? else {
        return Ok(Err(RequestError::NotFound));
    };
    if row.get::<_, AccountId>(0) != account {
        return Ok(Err(RequestError::NotYours));
    }
    let (changed_at, shield_until): (Option<Millis>, Option<Millis>) = (row.get(1), row.get(2));
    let now = unit.now();
    if changed_at.is_some_and(|at| at + millis(config().window_change_interval) > now) {
        return Ok(Err(RequestError::Cooldown));
    }
    let mut takes_effect = now + millis(config().window_change_delay);
    if shield_until.is_some_and(|until| until >= takes_effect) {
        takes_effect = now;
    }
    let sql = "update cities set siege_window_changed_at = to_timestamp($2::bigint / 1000.0), siege_window_next = $3,
                   siege_window_next_at = $4 where id = $1";
    let start_minute = start_minute as i16;
    unit.db().execute(&unit.prepare(sql).await?, &[&city, &now, &start_minute, &takes_effect]).await?;
    if takes_effect <= now {
        apply_window(unit, city).await?;
    }
    Ok(Ok(ReplyValue::Done))
}

/// The hours that the governor asked for begin to count, if it is time.
pub async fn apply_window(unit: &mut Unit, city: CityId) -> Result<()> {
    let sql = "update cities set siege_window_start = siege_window_next, siege_window_next = null,
                   siege_window_next_at = null
               where id = $1 and siege_window_next_at <= $2";
    if unit.db().execute(&unit.prepare(sql).await?, &[&city, &unit.now()]).await? == 0 {
        return Ok(());
    }
    marches::look_again(unit, city).await?;
    unit.publish_city(city).await
}

/// Nobody can attack the city for so long, and whoever is in front of its port leaves.
pub async fn protect(unit: &mut Unit, city: CityId, time: Duration) -> Result<()> {
    if raise_shield(unit, city, time).await? {
        unit.publish_city(city).await?;
        sea::on_shield(unit, city).await?;
    }
    Ok(())
}

/// `false` if nothing changed: a shield never shortens another one.
pub async fn raise_shield(unit: &Unit, city: CityId, time: Duration) -> Result<bool> {
    let until = unit.now() + millis(time);
    let sql = "update cities set shield_until = to_timestamp($2::bigint / 1000.0)
               where id = $1 and (shield_until is null or shield_until < to_timestamp($2::bigint / 1000.0))";
    Ok(millis(time) > 0 && unit.db().execute(&unit.prepare(sql).await?, &[&city, &until]).await? > 0)
}

/// Whoever attacks gives up any protection.
pub async fn unprotect(unit: &mut Unit, city: CityId) -> Result<()> {
    let sql = "update cities c set shield_until = null, has_attacked = true
               from (select id, shield_until from cities where id = $1) old
               where c.id = old.id and (old.shield_until is not null or not c.has_attacked)
               returning old.shield_until is not null";
    let row = unit.db().query_opt(&unit.prepare(sql).await?, &[&city]).await?;
    if row.is_some_and(|row| row.get(0)) {
        unit.publish_city(city).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_of_siege() {
        let hour = 60 * MINUTE;
        let day = 19_700 * DAY;
        let evening = |time| next_opening(20 * 60, 240, day + time) - day;
        assert_eq!(evening(0), 20 * hour);
        assert_eq!(evening(20 * hour - 1), 20 * hour);
        assert_eq!(evening(20 * hour), 20 * hour);
        assert_eq!(evening(24 * hour - 1), 24 * hour - 1);
        assert_eq!(evening(24 * hour), 44 * hour);
        // around midnight
        let night = |time| next_opening(23 * 60, 240, day + time) - day;
        assert_eq!(night(0), 0);
        assert_eq!(night(3 * hour - 1), 3 * hour - 1);
        assert_eq!(night(3 * hour), 23 * hour);
        assert_eq!(night(23 * hour + 5), 23 * hour + 5);
        // always open
        assert_eq!(next_opening(700, 1440, 12_345), 12_345);
        assert_eq!(next_opening(700, 1440, -12_345), -12_345);
    }
}
