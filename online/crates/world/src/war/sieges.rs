//! Battles, from the arrival of an army to what the empire makes of the outcome.

use super::config::{millis, ticks, LootConfig};
use super::marches::{self, Army, State};
use super::{cities, config, reinforcements, revenge, sea};
use crate::economy;
use crate::empire::{Delivery, Unit};
use crate::goals::{self, Deed};
use crate::neighbours;
use crate::society;
use anyhow::{bail, ensure, Context, Result};
use claudius_protocol::kinds::*;
use claudius_protocol::{
    ref_args, AccountId, Battle, BattleId, BattleOutcome, CityId, Helper, MarchId, Millis, Missed, MissedKind, Notice,
    Resource, SimInput, StreamKey, WorldUpdate,
};
use futures_util::future::try_join_all;
use tokio_postgres::Row;

/// Until an army looks again at a city that somebody else besieges. The end of that siege calls it earlier.
const RECHECK: Millis = 60_000;
/// Looks at a battle that does not advance before it is given up.
const MAX_LOOKS: i32 = 4;
/// Ticks that a battle needs besides its duration: until the attackers come, and after the end.
const EXTRA_TICKS: i64 = 400;

/// What a battle is doing, `battles.state`.
const FIGHTING: i16 = 0;
const DECIDED: i16 = 1;
const OVER: i16 = 2;

pub struct Siege {
    pub id: BattleId,
    pub march: MarchId,
    pub city: CityId,
    pub origin: CityId,
    pub attacker: AccountId,
    pub defender: AccountId,
    state: i16,
    started: Millis,
    ends: Millis,
    looks: i32,
    seen_tick: i64,
    goods_percent: i32,
    denarii_percent: i32,
    finished: Option<Millis>,
    pub outcome: BattleOutcome,
    helpers: Vec<Helper>,
}

const COLUMNS: &str = "b.id, b.march, b.city, b.origin, b.attacker, b.defender, b.state, b.started, b.ends, b.looks,
    b.seen_tick, b.goods_percent, b.denarii_percent, b.finished, b.attacker_won, b.reason, b.attacker_losses,
    b.defender_losses, b.buildings_destroyed,
    array(select l.resource from battle_loot l where l.battle = b.id order by l.resource),
    array(select l.amount from battle_loot l where l.battle = b.id order by l.resource), b.ally_losses";

const HELPERS: &str = "select battle, owner, origin, first_slot, legions, soldiers, losses from battle_helpers";

fn siege(row: &Row) -> Result<Siege> {
    let resources = row.get::<_, Vec<i16>>(19).into_iter().map(Resource::try_from);
    let loot = resources.zip(row.get::<_, Vec<i32>>(20)).map(|(resource, amount)| Ok((resource?, amount)));
    Ok(Siege {
        id: row.get(0),
        march: row.get(1),
        city: row.get(2),
        origin: row.get(3),
        attacker: row.get(4),
        defender: row.get(5),
        state: row.get(6),
        started: row.get(7),
        ends: row.get(8),
        looks: row.get(9),
        seen_tick: row.get(10),
        goods_percent: row.get(11),
        denarii_percent: row.get(12),
        finished: row.get(13),
        outcome: BattleOutcome {
            attacker_won: row.get(14),
            reason: row.get(15),
            attacker_losses: row.get(16),
            defender_losses: row.get(17),
            ally_losses: row.get(21),
            buildings_destroyed: row.get(18),
            loot: loot.collect::<Result<_>>()?,
        },
        helpers: Vec::new(),
    })
}

fn helper(row: &Row) -> Helper {
    Helper {
        account: row.get(1),
        from: row.get(2),
        first_slot: row.get(3),
        legions: row.get(4),
        soldiers: row.get(5),
        losses: row.get(6),
    }
}

/// Those that this query finds, with whoever helps in them.
async fn select(unit: &Unit, sql: &str, args: &[&(dyn tokio_postgres::types::ToSql + Sync)]) -> Result<Vec<Siege>> {
    let rows = unit.db().query(&unit.prepare(sql).await?, args).await?;
    let mut sieges = rows.iter().map(siege).collect::<Result<Vec<_>>>()?;
    if !sieges.is_empty() {
        let ids: Vec<BattleId> = sieges.iter().map(|siege| siege.id).collect();
        let sql = format!("{HELPERS} where battle = any($1) order by first_slot");
        for row in unit.db().query(&unit.prepare(&sql).await?, &[&ids]).await? {
            let battle: BattleId = row.get(0);
            let siege = sieges.iter_mut().find(|siege| siege.id == battle);
            siege.context("the helpers of another battle")?.helpers.push(helper(&row));
        }
    }
    Ok(sieges)
}

pub async fn load(unit: &Unit, id: BattleId) -> Result<Option<Siege>> {
    let sql = format!("select {COLUMNS} from battles b where b.id = $1");
    Ok(select(unit, &sql, &[&id]).await?.pop())
}

/// Tells everybody how a battle is now.
pub async fn publish(unit: &mut Unit, id: BattleId) -> Result<()> {
    let siege = load(unit, id).await?.context("a battle that does not exist")?;
    unit.publish(siege.update());
    Ok(())
}

impl Siege {
    /// Everybody sees the battles: they are the news of the empire.
    fn update(&self) -> WorldUpdate {
        let is_over = self.state == OVER;
        // the dead are counted before the end, when nobody is told yet
        let losses = |helper: &Helper| if is_over { helper.losses } else { 0 };
        WorldUpdate::Battle(Battle {
            id: self.id,
            march: self.march,
            attacker: self.attacker,
            defender: self.defender,
            city: self.city,
            started: self.started,
            ends: self.ends,
            outcome: is_over.then(|| self.outcome.clone()),
            helpers: self.helpers.iter().map(|helper| Helper { losses: losses(helper), ..helper.clone() }).collect(),
        })
    }

    /// Nobody has won yet.
    pub fn goes_on(&self) -> bool {
        self.state == FIGHTING
    }

    pub async fn push(&self, unit: &Unit, input: &SimInput) -> Result<()> {
        unit.push_input(StreamKey::Battle(self.id), input, Delivery::WakeUp).await
    }

    async fn push_finish(&self, unit: &Unit) -> Result<()> {
        let [low, high] = ref_args(self.id);
        let args = [low, high, self.goods_percent, self.denarii_percent];
        self.push(unit, &SimInput::new(SYS_BATTLE_FINISH, FACTION_CITY, args)).await
    }
}

/// An army is in front of the city, or has been there for some time.
pub async fn arrive(unit: &mut Unit, army: &mut Army) -> Result<()> {
    if army.detect_at.is_some() {
        army.be_detected(unit).await?;
    }
    let now = unit.now();
    let Some(city) = cities::find(unit, army.target).await?.filter(|city| city.owner != army.owner) else {
        return army.go_home(unit, army.journey).await;
    };
    if society::are_at_peace(unit, army.owner, city.owner).await? {
        return army.go_home(unit, army.journey).await;
    }
    let opening = city.next_opening(now);
    if opening <= now && city.battle.is_none() {
        return begin(unit, army, &city).await;
    }
    army.wait(unit, if city.battle.is_some() { opening.max(now + RECHECK) } else { opening }).await
}

async fn begin(unit: &mut Unit, army: &mut Army, city: &cities::City) -> Result<()> {
    let (now, config) = (unit.now(), config());
    let id = unit.next_ref().await?;
    let small = &neighbours::config().revenge;
    let (duration, damage_cap) = match army.is_revenge {
        true => (small.battle_duration, small.damage_cap_percent),
        false => (config.battle_duration, config.damage_cap_percent),
    };
    let ends = now + millis(duration);
    let sql = "insert into battles (id, march, city, origin, attacker, defender, started, ends, look_at)
               values ($1, $2, $3, $4, $5, $6, $7, $8, $9)";
    let look_at = ends + millis(config.battle_patience);
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 9] =
        [&id, &army.id, &army.target, &army.origin, &army.owner, &city.owner, &now, &ends, &look_at];
    unit.db().execute(&unit.prepare(sql).await?, &args).await?;
    unit.open_battle(id, army.target).await?;
    let siege = load(unit, id).await?.context("the battle was just written")?;

    // whoever comes to play takes the place of the AI
    let [low, high] = ref_args(id);
    let args = [low, high, ticks(duration), damage_cap, CONTROL_AI, CONTROL_AI];
    siege.push(unit, &SimInput::new(SYS_BATTLE_BEGIN, FACTION_CITY, args)).await?;
    // those of this moment: they stay the same until the battle is over
    let mut inputs = config.numbers_of(id);
    let sql = "select slot, figure_type, alive, max, morale, training from legions
               where march = $1 and state = 1 and alive > 0 order by slot";
    for row in unit.db().query(&unit.prepare(sql).await?, &[&army.id]).await? {
        let slot = row.get::<_, i16>(0).into();
        let args = [low, high, slot, row.get(1), row.get(2), row.get(3), row.get(4), row.get(5)];
        inputs.push(SimInput::new(SYS_BATTLE_ADD_LEGION, FACTION_ATTACKER, args));
    }
    // the statement is prepared by now, so they go together and in this order
    try_join_all(inputs.iter().map(|input| siege.push(unit, input))).await?;

    unit.publish(siege.update());
    let was_seen = army.detect_at.is_none();
    (army.state, army.battle, army.due, army.waiting_since) = (State::Fighting, Some(id), None, None);
    army.save(unit, was_seen).await?;
    for account in [siege.defender, siege.attacker] {
        unit.notify(account, Notice::SiegeStarted { battle: id, city: siege.city });
    }
    if reinforcements::join_all(unit, &siege).await? {
        publish(unit, id).await?;
    }
    if city.is_neighbour || army.is_revenge {
        return Ok(());
    }
    // it may have won another shield while its army was on the road
    cities::unprotect(unit, army.origin).await
}

/// `EVT_BATTLE_LEGION`: `faction, slot or formation, figure type, initial, alive, morale`
pub async fn on_legion(unit: &Unit, battle: BattleId, report: [i32; 6]) -> Result<()> {
    let [faction, slot, figure_type, initial, alive, morale] = report;
    ensure!((0..=initial).contains(&alive), "{alive} of {initial} soldiers are alive");
    let sql = "insert into battle_legions (battle, faction, slot, figure_type, initial, alive, morale)
               select id, $2, $3, $4, $5, $6, $7 from battles where id = $1 and state = 0
               on conflict do nothing";
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 7] =
        [&battle, &(faction as i16), &slot, &figure_type, &initial, &alive, &morale];
    unit.db().execute(&unit.prepare(sql).await?, &args).await?;
    Ok(())
}

/// To beat somebody weaker is no merit: what is won is multiplied by this.
pub fn merit(attacker_population: i32, defender_population: i32, weakest_percent: i32) -> f64 {
    let strength = f64::from(defender_population.max(0)) / f64::from(attacker_population.max(1));
    strength.clamp(f64::from(weakest_percent) / 100.0, 1.0)
}

/// What the winner takes at once: `(goods, denarii)`, in percent.
fn loot_percent(
    config: &LootConfig,
    has_demand: bool,
    attacker_population: i32,
    defender_population: i32,
    victories: i64,
) -> (i32, i32) {
    let mut part = 1.0;
    if has_demand {
        part *= f64::from(config.with_tribute_percent) / 100.0;
    }
    part *= merit(attacker_population, defender_population, config.weakest_percent);
    part *= (f64::from(config.repeated_percent) / 100.0).powi(victories.min(100) as i32);
    let of = |percent: i32| (f64::from(percent) * part + 1e-9) as i32;
    (of(config.goods_percent), of(config.denarii_percent))
}

/// `EVT_BATTLE_ENDED`: the battle has a winner, who takes the loot.
pub async fn on_ended(unit: &mut Unit, battle: BattleId, winner: i32, reason: i32, destroyed: i32) -> Result<()> {
    let Some(mut siege) = load(unit, battle).await?.filter(|siege| siege.state == FIGHTING) else { return Ok(()) };
    let has_won = winner == i32::from(FACTION_ATTACKER);
    if has_won {
        let sql = "select m.demand is not null,
                       coalesce((select population from cities where id = $2), 0),
                       coalesce((select population from cities where id = $3), 0),
                       (select count(*) from battles where attacker = $4 and city = $3 and attacker_won and finished > $5),
                       exists (select 1 from cities where id = $3 and neighbour > 0), m.is_revenge
                   from marches m where m.id = $1";
        let recently = unit.now() - millis(config().loot.repeated_within);
        let args: [&(dyn tokio_postgres::types::ToSql + Sync); 5] =
            [&siege.march, &siege.origin, &siege.city, &siege.attacker, &recently];
        let row = unit.db().query_one(&unit.prepare(sql).await?, &args).await?;
        if row.get(4) {
            // its town was made for this battle, so what the simulation has in it says nothing
            for (resource, amount) in neighbours::loot(unit, siege.city, siege.attacker).await? {
                on_loot(unit, battle, resource.into(), amount).await?;
            }
        } else if !row.get::<_, bool>(5) {
            let (goods, denarii) = loot_percent(&config().loot, row.get(0), row.get(1), row.get(2), row.get(3));
            (siege.goods_percent, siege.denarii_percent) = (goods, denarii);
        }
    }
    let sql = "update battles set state = $8, attacker_won = $2, reason = $3, buildings_destroyed = $4,
                   goods_percent = $5, denarii_percent = $6, look_at = $7, looks = 0 where id = $1";
    let look_at = unit.now() + millis(config().battle_patience);
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 8] =
        [&battle, &has_won, &reason, &destroyed, &siege.goods_percent, &siege.denarii_percent, &look_at, &DECIDED];
    unit.db().execute(&unit.prepare(sql).await?, &args).await?;
    siege.push_finish(unit).await
}

/// `EVT_BATTLE_LOOT`
pub async fn on_loot(unit: &Unit, battle: BattleId, resource: i32, amount: i32) -> Result<()> {
    if amount <= 0 {
        return Ok(());
    }
    let sql = "insert into battle_loot (battle, resource, amount) select id, $2, $3 from battles
               where id = $1 and state < 2 on conflict do nothing";
    let resource = i16::from(Resource::try_from(resource).context("loot of something that does not exist")?);
    unit.db().execute(&unit.prepare(sql).await?, &[&battle, &resource, &amount]).await?;
    Ok(())
}

/// `EVT_BATTLE_FINISHED`: the city gets its new state in this unit, and here is everything else that the battle changes.
pub async fn on_finished(unit: &mut Unit, battle: BattleId) -> Result<()> {
    let Some(mut siege) = load(unit, battle).await? else {
        bail!("a battle that the empire does not know");
    };
    if siege.state == OVER {
        return Ok(());
    }
    let has_winner = siege.state == DECIDED;
    if !has_winner {
        tracing::warn!(battle, "a battle without a winner, the city keeps everything");
    }
    let army = marches::load(unit, siege.march).await?.context("a battle without an army")?;
    let (demand, is_revenge) = (army.demand, army.is_revenge);

    let sql = "select coalesce(sum(alive), 0)::int from legions where march = $1 and state = 1";
    let count_soldiers = unit.prepare(sql).await?;
    let before: i32 = unit.db().query_one(&count_soldiers, &[&siege.march]).await?.get(0);
    // a legion without a report did not fight
    let sql = "update legions l set alive = least(l.alive, r.alive), morale = r.morale
               from battle_legions r where r.battle = $1 and r.faction = $2 and l.march = $3 and l.slot = r.slot
               and l.state = 1";
    let attackers = i16::from(FACTION_ATTACKER);
    unit.db().execute(&unit.prepare(sql).await?, &[&battle, &attackers, &siege.march]).await?;
    let after: i32 = unit.db().query_one(&count_soldiers, &[&siege.march]).await?.get(0);
    siege.outcome.attacker_losses = before - after;
    let sql = "select coalesce(sum(initial - alive), 0)::int from battle_legions where battle = $1 and faction = $2";
    let row = unit.db().query_one(&unit.prepare(sql).await?, &[&battle, &i16::from(FACTION_CITY)]).await?;
    siege.outcome.defender_losses = row.get(0);
    siege.outcome.ally_losses = reinforcements::bury(unit, &siege).await?;
    let has_resisted = is_revenge && has_winner && !siege.outcome.attacker_won;
    let prize = if has_resisted { revenge::prize(unit, &siege).await? } else { 0 };
    close(unit, &mut siege, prize).await?;
    reinforcements::disband(unit, &siege).await?;
    reinforcements::thank(unit, &siege, has_winner).await?;

    let Siege { city, origin, .. } = siege;
    let is_neighbour = cities::find(unit, city).await?.is_some_and(|city| city.is_neighbour);
    if siege.outcome.attacker_won && !is_revenge {
        let is_money = |entry: &&(Resource, i32)| entry.0 == 0;
        let denarii = siege.outcome.loot.iter().find(is_money).map_or(0, |entry| entry.1);
        let goods: Vec<_> = siege.outcome.loot.iter().filter(|entry| !is_money(entry)).copied().collect();
        economy::deliver_loot(unit, city, origin, &goods, denarii).await?;
    }
    if is_neighbour {
        if siege.outcome.attacker_won {
            cities::protect(unit, city, neighbours::config().shield).await?;
            let left = neighbours::loot_left(unit, siege.attacker, Some(city)).await?;
            left.into_iter().for_each(|update| unit.publish_to(siege.attacker, update));
            revenge::on_defeat(unit, &siege).await?;
        }
        // and if it won, it is there for the next one. It has no other business with anybody
    } else if is_revenge {
        // no shield either: nobody may hide from the players behind a small siege
        revenge::pay(unit, &siege, prize).await?;
    } else if siege.outcome.attacker_won {
        let merit = siege.goods_percent * 100 / config().loot.goods_percent.max(1);
        economy::sack(unit, battle, city, origin, after, merit).await?;
        economy::plunder(unit, city, origin, siege.goods_percent, siege.denarii_percent).await?;
        if cities::find(unit, origin).await?.is_some() {
            // the winner is free from the loser before the loser begins to pay
            economy::end_tributes(unit, origin, city).await?;
            if let Some(resource) = demand {
                economy::start_tribute(unit, city, origin, resource).await?;
            }
        }
        cities::protect(unit, city, config().shield.defeat).await?;
        sea::on_defeat(unit, city, siege.attacker).await?;
    } else {
        if has_winner {
            // whoever defeats its collector is free, also at its own walls. And so is its port
            economy::end_tributes(unit, city, origin).await?;
            sea::on_defeat(unit, origin, siege.defender).await?;
        }
        let shield = &config().shield;
        let fallen = siege.outcome.attacker_losses.max(0) as u32;
        cities::protect(unit, city, (shield.victory_per_fallen * fallen).min(shield.victory)).await?;
    }
    if has_winner {
        let BattleOutcome { attacker_won, attacker_losses, defender_losses, .. } = siege.outcome;
        let deed = Deed::Siege { attacker: origin, defender: city, attacker_won, attacker_losses, defender_losses };
        goals::on_deed(unit, deed).await?;
    }
    retreat(unit, &siege).await
}

/// The battle is over for the empire, and everybody hears how it was.
/// `prize` is what a city gets that resisted.
async fn close(unit: &mut Unit, siege: &mut Siege, prize: i32) -> Result<()> {
    let now = unit.now();
    let sql =
        "update battles set state = 2, finished = $2, ends = least(ends, $2), look_at = null, attacker_losses = $3,
                   defender_losses = $4, ally_losses = $5 where id = $1 returning ends";
    let BattleOutcome { attacker_losses, defender_losses, ally_losses, .. } = siege.outcome;
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 5] =
        [&siege.id, &now, &attacker_losses, &defender_losses, &ally_losses];
    siege.ends = unit.db().query_one(&unit.prepare(sql).await?, &args).await?.get(0);
    (siege.state, siege.finished) = (OVER, Some(now));
    unit.publish(siege.update());
    for account in [siege.attacker, siege.defender] {
        let (battle, city, outcome) = (siege.id, siege.city, siege.outcome.clone());
        unit.notify(account, Notice::BattleOver { battle, city, outcome });
        let outcome = &siege.outcome;
        let (kind, other, fallen) = match (account == siege.attacker, outcome.attacker_won) {
            (true, true) => (MissedKind::AttackWon, siege.city, outcome.attacker_losses),
            (true, false) => (MissedKind::AttackLost, siege.city, outcome.attacker_losses),
            (false, false) => (MissedKind::DefenceWon, siege.origin, outcome.defender_losses),
            (false, true) => (MissedKind::DefenceLost, siege.origin, outcome.defender_losses),
        };
        let denarii = match kind {
            MissedKind::DefenceWon => prize.into(),
            _ => outcome.loot.iter().find(|entry| entry.0 == 0).map_or(0, |entry| entry.1.into()),
        };
        let (resource, times, quantity) = (0, 1, fallen.into());
        unit.remember(account, Missed { kind, city: other, resource, battle, times, quantity, denarii });
    }
    // others may be waiting for their turn
    marches::look_again(unit, siege.city).await
}

async fn retreat(unit: &mut Unit, siege: &Siege) -> Result<()> {
    marches::load(unit, siege.march).await?.context("a battle without an army")?.retreat(unit).await
}

/// A battle that should have ended long ago.
pub async fn look(unit: &mut Unit, battle: BattleId) -> Result<()> {
    let Some(mut siege) = load(unit, battle).await?.filter(|siege| siege.state != OVER) else { return Ok(()) };
    let sql = "select coalesce((select confirmed_tick from stages where kind = 1 and id = $1), 0),
                   (select min(tick) from snapshots where kind = 1 and stage = $1)";
    let row = unit.db().query_one(&unit.prepare(sql).await?, &[&battle]).await?;
    let (tick, first_tick): (i64, Option<i64>) = (row.get(0), row.get(1));
    let has_advanced = tick > siege.seen_tick;
    let has_time_left = first_tick.is_none_or(|first| tick - first < i64::from(config().battle_ticks()) + EXTRA_TICKS);
    if siege.state == FIGHTING && has_advanced && (has_time_left || siege.seen_tick == 0) {
        // the times that it did not advance are over. Maybe it could not even begin until now
        siege.looks = 0;
    }
    if siege.state == FIGHTING && has_advanced && has_time_left {
        tracing::warn!(battle, tick, ?first_tick, "a battle is late, but it goes on");
    } else {
        siege.looks += 1;
        tracing::error!(battle, city = siege.city, tick, looks = siege.looks, "a battle does not end");
        if siege.looks > MAX_LOOKS {
            return abandon(unit, siege).await;
        }
        // while it is fought the simulation refuses this, but its end may be what the empire has not heard
        if siege.looks == 1 {
            siege.push_finish(unit).await?;
        }
    }
    let sql = "update battles set looks = $2, seen_tick = $3, look_at = $4 where id = $1";
    let look_at = unit.now() + millis(config().battle_patience);
    unit.db().execute(&unit.prepare(sql).await?, &[&battle, &siege.looks, &tick, &look_at]).await?;
    Ok(())
}

/// The simulation cannot end it. The city goes on as it was before, and the army goes home as it came.
async fn abandon(unit: &mut Unit, mut siege: Siege) -> Result<()> {
    tracing::error!(battle = siege.id, city = siege.city, "a battle was given up, as if it had never been");
    let sql = "update battles set attacker_won = false, reason = 2, goods_percent = 0, denarii_percent = 0,
                   buildings_destroyed = 0 where id = $1";
    unit.db().execute(&unit.prepare(sql).await?, &[&siege.id]).await?;
    for table in ["battle_legions", "battle_loot"] {
        unit.db().execute(&format!("delete from {table} where battle = $1"), &[&siege.id]).await?;
    }
    // whoever simulates it finds out with its next write
    unit.db().execute("delete from inbox where kind = 1 and stage = $1", &[&siege.id]).await?;
    unit.db().execute("delete from stages where kind = 1 and id = $1", &[&siege.id]).await?;
    unit.db()
        .execute("update cities set battle = null where id = $1 and battle = $2", &[&siege.city, &siege.id])
        .await?;
    siege.outcome = BattleOutcome {
        attacker_won: false,
        reason: 2,
        attacker_losses: 0,
        defender_losses: 0,
        ally_losses: 0,
        buildings_destroyed: 0,
        loot: Vec::new(),
    };
    siege.helpers.iter_mut().for_each(|helper| helper.losses = 0);
    close(unit, &mut siege, 0).await?;
    reinforcements::disband(unit, &siege).await?;
    retreat(unit, &siege).await
}

/// The time that the server was stopped does not count.
pub async fn postpone(unit: &mut Unit, time: Millis) -> Result<()> {
    let sql =
        format!("update battles b set ends = ends + $1, look_at = look_at + $1 where state < 2 returning {COLUMNS}");
    for siege in select(unit, &sql, &[&time]).await? {
        unit.publish(siege.update());
    }
    Ok(())
}

/// Nobody talks about it any more.
pub async fn forget(unit: &mut Unit, battle: BattleId) -> Result<()> {
    let sql = "update battles set is_news = false where id = $1 and is_news and state = 2";
    if unit.db().execute(&unit.prepare(sql).await?, &[&battle]).await? > 0 {
        unit.publish(WorldUpdate::BattleGone(battle));
    }
    Ok(())
}

pub async fn faction_of(unit: &Unit, battle: BattleId, account: AccountId) -> Result<Option<u8>> {
    let siege = load(unit, battle).await?.filter(|siege| siege.state != OVER);
    Ok(siege.and_then(|siege| match account {
        _ if account == siege.attacker => Some(FACTION_ATTACKER),
        _ if account == siege.defender => Some(FACTION_CITY),
        // they only watch: the governor of the city commands their legions
        _ if siege.helpers.iter().any(|helper| helper.account == account) => Some(FACTION_ALLY),
        _ => None,
    }))
}

pub async fn snapshot(unit: &Unit) -> Result<Vec<WorldUpdate>> {
    let sql = format!("select {COLUMNS} from battles b where b.is_news order by b.id");
    Ok(select(unit, &sql, &[]).await?.iter().map(Siege::update).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loot_is_small_against_the_weak_and_the_beaten() {
        let config = LootConfig::default();
        let loot = |has_demand, attacker, defender, victories| {
            loot_percent(&config, has_demand, attacker, defender, victories)
        };
        assert_eq!(loot(false, 1000, 1000, 0), (20, 10));
        assert_eq!(loot(false, 1000, 5000, 0), (20, 10));
        assert_eq!(loot(true, 1000, 1000, 0), (5, 2));
        assert_eq!(loot(false, 1000, 500, 0), (10, 5));
        assert_eq!(loot(false, 5000, 100, 0), (5, 2));
        assert_eq!(loot(false, 1000, 1000, 1), (10, 5));
        assert_eq!(loot(false, 1000, 1000, 3), (2, 1));
        assert_eq!(loot(true, 5000, 0, 9), (0, 0));
        assert_eq!(loot(false, 0, 0, 0), (5, 2));
    }
}
