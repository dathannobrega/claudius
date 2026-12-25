//! Armies on the road, fleets at sea and legions in the city of an ally. An army is some legions of one city, and each legion is followed on its own:
//! whatever leaves a city comes back to it once, with those who are still alive.

use super::config::{millis, MAX_LEGIONS};
use super::{cities, config, reinforcements, revenge, sea};
use crate::economy;
use crate::empire::{Delivery, Unit};
use crate::society;
use anyhow::{bail, ensure, Context, Result};
use claudius_protocol::kinds::*;
use claudius_protocol::{
    ref_args, AccountId, BattleId, BlockadeEnd, CityId, HelpEnd, March, MarchId, MarchState, Millis, Mission, Notice,
    ReplyValue, RequestError, Resource, SimInput, StreamKey, WorldUpdate, MIN_ARMY_SOLDIERS,
};
use tokio_postgres::Row;

/// Times that a city is asked again before giving up a legion.
const MAX_TRIES: i32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Mobilizing = 0,
    Marching,
    Waiting,
    Fighting,
    Returning,
    Over,
    /// A fleet in its port.
    Stationed,
    /// In the city of an ally.
    Camped,
}

/// What a legion is doing, `legions.state`.
const LEAVING: i16 = 0;
pub const AWAY: i16 = 1;
const ENTERING: i16 = 2;
pub const OVER: i16 = 3;

#[derive(Clone, Debug)]
pub struct Army {
    pub id: MarchId,
    pub owner: AccountId,
    pub origin: CityId,
    pub target: CityId,
    pub demand: Option<Resource>,
    pub mission: Mission,
    /// Soldiers that it must have to leave.
    needed: i32,
    pub state: State,
    pub journey: Millis,
    departed: Millis,
    pub arrives: Millis,
    pub due: Option<Millis>,
    pub detect_at: Option<Millis>,
    pub waiting_since: Option<Millis>,
    pub soldiers: i32,
    /// Its own, or the one in which it helps an ally.
    pub battle: Option<BattleId>,
    /// `None` if the target does not exist any more, or if it is of the same player: his own port.
    pub defender: Option<AccountId>,
    /// The server governs the target.
    is_against_neighbour: bool,
    /// The server governs the city that sent it, see `revenge.rs`.
    pub is_revenge: bool,
}

const COLUMNS: &str = "m.id, m.owner, m.origin, m.target, m.demand, m.state, m.journey, m.departed, m.arrives, m.due,
    m.detect_at, m.waiting_since, soldiers_of(m), coalesce(m.helps, (select b.id from battles b where b.march = m.id)),
    (select c.owner from cities c where c.id = m.target and c.owner <> m.owner), m.mission, m.needed,
    exists (select 1 from cities c where c.id = m.target and c.neighbour > 0), m.is_revenge";

fn army(row: &Row) -> Result<Army> {
    let state = match row.get::<_, i16>(5) {
        0 => State::Mobilizing,
        1 => State::Marching,
        2 => State::Waiting,
        3 => State::Fighting,
        4 => State::Returning,
        5 => State::Over,
        6 => State::Stationed,
        7 => State::Camped,
        other => bail!("a march in the state {other}"),
    };
    let mission = match row.get::<_, i16>(15) {
        0 => Mission::Siege,
        1 => Mission::Blockade,
        2 => Mission::Escort,
        3 => Mission::Reinforce,
        other => bail!("a march with the mission {other}"),
    };
    let demand = row.get::<_, Option<i16>>(4).map(Resource::try_from).transpose()?;
    Ok(Army {
        id: row.get(0),
        owner: row.get(1),
        origin: row.get(2),
        target: row.get(3),
        demand,
        mission,
        needed: row.get(16),
        state,
        journey: row.get(6),
        departed: row.get(7),
        arrives: row.get(8),
        due: row.get(9),
        detect_at: row.get(10),
        waiting_since: row.get(11),
        soldiers: row.get(12),
        battle: row.get(13),
        defender: row.get(14),
        is_against_neighbour: row.get(17),
        is_revenge: row.get(18),
    })
}

pub async fn load(unit: &Unit, id: MarchId) -> Result<Option<Army>> {
    let sql = format!("select {COLUMNS} from marches m where m.id = $1");
    let row = unit.db().query_opt(&unit.prepare(&sql).await?, &[&id]).await?;
    row.as_ref().map(army).transpose()
}

impl Army {
    fn update(&self) -> Result<WorldUpdate> {
        let state = match self.state {
            State::Mobilizing => MarchState::Mobilizing,
            State::Marching => MarchState::Marching,
            State::Waiting => MarchState::Waiting,
            State::Fighting => MarchState::Fighting(self.battle.context("an army that fights without a battle")?),
            State::Returning | State::Over => MarchState::Returning,
            State::Stationed => MarchState::Stationed { until: self.due.context("a fleet that stays for ever")? },
            State::Camped => self.battle.map_or(MarchState::Camped, MarchState::Fighting),
        };
        Ok(WorldUpdate::March(March {
            id: self.id,
            owner: self.owner,
            from: self.origin,
            to: self.target,
            state,
            soldiers: self.soldiers,
            departed: self.departed,
            arrives: self.arrives,
            demand: self.demand,
            mission: self.mission,
        }))
    }

    /// Whether the governor of the target knows about it.
    pub fn is_seen(&self) -> bool {
        let is_there = matches!(self.state, State::Waiting | State::Fighting | State::Stationed | State::Camped);
        (is_there || self.state == State::Marching) && self.detect_at.is_none()
    }

    /// Writes how the army is now and tells whoever may know. `was_seen` is how it was before.
    pub async fn save(&mut self, unit: &mut Unit, was_seen: bool) -> Result<()> {
        let sql = "update marches m set state = $2, departed = $3, arrives = $4, due = $5, detect_at = $6,
                       waiting_since = $7, helps = $8 where id = $1 returning soldiers_of(m)";
        let statement = unit.prepare(sql).await?;
        let state = self.state as i16;
        let helps = self.battle.filter(|_| self.state == State::Camped);
        let args: [&(dyn tokio_postgres::types::ToSql + Sync); 8] =
            [&self.id, &state, &self.departed, &self.arrives, &self.due, &self.detect_at, &self.waiting_since, &helps];
        self.soldiers = unit.db().query_one(&statement, &args).await?.get(0);
        match self.state {
            State::Over => unit.publish_to(self.owner, WorldUpdate::MarchGone(self.id)),
            _ => unit.publish_to(self.owner, self.update()?),
        }
        if let Some(defender) = self.defender {
            match (was_seen, self.is_seen()) {
                (_, true) => unit.publish_to(defender, self.update()?),
                (true, false) => unit.publish_to(defender, WorldUpdate::MarchGone(self.id)),
                _ => {}
            }
        }
        Ok(())
    }

    /// The scouts of the target see it.
    pub async fn be_detected(&mut self, unit: &mut Unit) -> Result<()> {
        self.detect_at = None;
        self.save(unit, false).await?;
        if let Some(defender) = self.defender {
            let (march, city, arrives, soldiers) = (self.id, self.target, self.arrives, self.soldiers);
            let mission = self.mission;
            unit.notify(defender, Notice::ArmyApproaching { march, city, arrives, soldiers, mission });
        }
        Ok(())
    }

    /// Nothing can begin before `next`. If that is too late, the army goes home.
    pub async fn wait(&mut self, unit: &mut Unit, next: Millis) -> Result<()> {
        let since = self.waiting_since.unwrap_or(unit.now());
        if next > since + millis(config().longest_wait) {
            return self.go_home(unit, self.journey).await;
        }
        let is_new = self.state != State::Waiting;
        (self.state, self.waiting_since, self.due) = (State::Waiting, Some(since), Some(next));
        if is_new {
            return self.save(unit, true).await;
        }
        // the players know
        let sql = "update marches set due = $2 where id = $1";
        unit.db().execute(&unit.prepare(sql).await?, &[&self.id, &next]).await?;
        Ok(())
    }

    /// There is only a message, so that their city can fill the fort again.
    pub async fn send_dead_home(&self, unit: &Unit) -> Result<()> {
        let sql = "select ref from legions where march = $1 and state = 1 and alive = 0 order by slot";
        for row in unit.db().query(&unit.prepare(sql).await?, &[&self.id]).await? {
            send_home(unit, row.get(0)).await?;
        }
        Ok(())
    }

    /// The survivors begin the way back.
    pub async fn retreat(&mut self, unit: &mut Unit) -> Result<()> {
        if self.is_revenge {
            return revenge::disperse(unit, self).await;
        }
        self.send_dead_home(unit).await?;
        match self.soldiers {
            0 => self.finish(unit).await,
            _ => self.go_home(unit, self.journey).await,
        }
    }

    /// Turns the army around. The players see it as far from home as it is.
    pub async fn go_home(&mut self, unit: &mut Unit, time: Millis) -> Result<()> {
        if self.is_revenge {
            return revenge::disperse(unit, self).await;
        }
        let was_seen = self.is_seen();
        self.state = State::Returning;
        self.arrives = unit.now() + time;
        self.departed = self.arrives - self.journey;
        (self.due, self.detect_at, self.waiting_since) = (Some(self.arrives), None, None);
        self.save(unit, was_seen).await
    }

    /// The army is at the gates of its own city.
    pub async fn enter(&mut self, unit: &mut Unit) -> Result<()> {
        self.due = None;
        let sql = "select ref from legions where march = $1 and state = 1 order by slot";
        for row in unit.db().query(&unit.prepare(sql).await?, &[&self.id]).await? {
            send_home(unit, row.get(0)).await?;
        }
        // nobody is out only if the city does not exist any more
        if !self.end_if_all_are_home(unit).await? {
            self.save(unit, false).await?;
        }
        Ok(())
    }

    /// `true` if it was the end of the march.
    async fn end_if_all_are_home(&mut self, unit: &mut Unit) -> Result<bool> {
        let sql = "select not exists (select 1 from legions where march = $1 and state < 3)";
        let are_home: bool = unit.db().query_one(&unit.prepare(sql).await?, &[&self.id]).await?.get(0);
        if self.state == State::Returning && are_home {
            self.finish(unit).await?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Nobody is on the road any more.
    pub async fn finish(&mut self, unit: &mut Unit) -> Result<()> {
        let was_seen = self.is_seen();
        self.state = State::Over;
        (self.due, self.detect_at, self.waiting_since) = (None, None, None);
        self.save(unit, was_seen).await
    }

    /// The army leaves when nobody is still inside of the city. If too few came, they turn back.
    async fn muster(&mut self, unit: &mut Unit) -> Result<()> {
        let sql = "select exists (select 1 from legions where march = $1 and state = 0)";
        if unit.db().query_one(&unit.prepare(sql).await?, &[&self.id]).await?.get(0) {
            return self.save(unit, false).await;
        }
        if self.soldiers < self.needed {
            let (march, city, soldiers, needed) = (self.id, self.target, self.soldiers, self.needed);
            unit.notify(self.owner, Notice::ArmyTooSmall { march, city, soldiers, needed });
            if self.soldiers == 0 {
                return self.finish(unit).await;
            }
            // nobody else has seen them, and they have not attacked anybody
            self.go_home(unit, 0).await?;
            return self.enter(unit).await;
        }
        let now = unit.now();
        self.state = State::Marching;
        self.departed = now;
        self.arrives = now + self.journey;
        self.due = Some(self.arrives);
        if matches!(self.mission, Mission::Escort | Mission::Reinforce) {
            // a friend, or oneself: no secret, and no attack
            self.save(unit, false).await?;
            if self.mission == Mission::Reinforce {
                reinforcements::announce(unit, self);
            }
            return Ok(());
        }
        self.detect_at = Some((self.arrives - millis(config().warning)).max(now + self.journey / 2));
        self.save(unit, false).await?;
        if self.is_against_neighbour {
            // no player has a reason to answer
            return Ok(());
        }
        cities::unprotect(unit, self.origin).await
    }

    /// `false` if it cannot be called back any more.
    pub async fn turn_back(&mut self, unit: &mut Unit) -> Result<bool> {
        let time = match self.state {
            // those who are still inside turn back as soon as they are out
            State::Mobilizing => 0,
            State::Marching => (unit.now() - self.departed).clamp(0, self.journey),
            State::Waiting => self.journey,
            State::Camped if self.battle.is_none() => self.journey,
            State::Stationed => {
                sea::withdraw(unit, self, BlockadeEnd::Recalled).await?;
                return Ok(true);
            }
            State::Camped | State::Fighting | State::Returning | State::Over => return Ok(false),
        };
        self.go_home(unit, time).await?;
        if time == 0 && self.state == State::Returning {
            self.enter(unit).await?;
        }
        Ok(true)
    }
}

fn journey(from: &cities::City, to: &cities::City) -> Millis {
    let config = config();
    let crossing = if from.is_coastal && to.is_coastal { config.sea_crossing } else { config.land_crossing };
    let distance = economy::distance(from.position, to.position);
    (millis(crossing) * i64::from(distance) / 1000).max(millis(config.shortest_march))
}

/// What an army is called for, once it is known that it may go.
struct Plan {
    mission: Mission,
    demand: Option<Resource>,
    needed: i32,
    /// Denarii for the ships.
    cost: i32,
    journey: Millis,
}

/// `SendMarch`
pub async fn send(
    unit: &mut Unit,
    account: AccountId,
    from: CityId,
    to: CityId,
    formations: &[i32],
    demand: Option<Resource>,
) -> Result<Result<ReplyValue, RequestError>> {
    let (origin, target) = match ends(unit, account, from, to).await? {
        Ok(ends) => ends,
        Err(refusal) => return Ok(Err(refusal)),
    };
    if target.is_neighbour && demand.is_some() {
        return Ok(Err(RequestError::Neighbour));
    }
    let is_fair = demand.is_none_or(|resource| target.makes(resource) && economy::is_from_land(resource));
    if target.owner == account || !is_army(formations) || !is_fair {
        return Ok(Err(RequestError::Invalid));
    }
    if origin.battle.is_some() {
        return Ok(Err(RequestError::Besieged));
    }
    if target.is_protected(unit.now()) {
        return Ok(Err(RequestError::Shielded));
    }
    if society::are_at_peace(unit, account, target.owner).await? {
        return Ok(Err(RequestError::AtPeace));
    }
    let journey = journey(&origin, &target);
    let plan = Plan { mission: Mission::Siege, demand, needed: MIN_ARMY_SOLDIERS, cost: 0, journey };
    call(unit, account, from, to, formations, plan).await
}

/// `SendFleet`
pub async fn send_fleet(
    unit: &mut Unit,
    account: AccountId,
    from: CityId,
    to: CityId,
    formations: &[i32],
    mission: Mission,
) -> Result<Result<ReplyValue, RequestError>> {
    let (origin, target) = match ends(unit, account, from, to).await? {
        Ok(ends) => ends,
        Err(refusal) => return Ok(Err(refusal)),
    };
    if target.is_neighbour {
        // it closes no ports, and nobody closes its own
        return Ok(Err(RequestError::Neighbour));
    }
    let sea = &config().sea;
    let legions = formations.len() as i32;
    let (needed, cost) = match mission {
        Mission::Siege | Mission::Reinforce => return Ok(Err(RequestError::Invalid)),
        Mission::Blockade if target.owner == account => return Ok(Err(RequestError::Invalid)),
        Mission::Blockade => (sea.soldiers_to_close(target.population), sea.blockade_cost * legions),
        Mission::Escort => (MIN_ARMY_SOLDIERS, sea.escort_cost * legions),
    };
    if !is_army(formations) {
        return Ok(Err(RequestError::Invalid));
    }
    if !origin.is_coastal || !target.is_coastal {
        return Ok(Err(RequestError::NoCoast));
    }
    if origin.battle.is_some() {
        return Ok(Err(RequestError::Besieged));
    }
    if mission == Mission::Blockade {
        if target.is_protected(unit.now()) {
            return Ok(Err(RequestError::Shielded));
        }
        if target.truce_until.is_some_and(|until| until > unit.now()) {
            return Ok(Err(RequestError::Truce));
        }
        if society::are_at_peace(unit, account, target.owner).await? {
            return Ok(Err(RequestError::AtPeace));
        }
    }
    let plan = Plan { mission, demand: None, needed, cost, journey: journey(&origin, &target) };
    call(unit, account, from, to, formations, plan).await
}

/// `Reinforce`. A shield is no obstacle, and nobody loses his own. The city may be under siege: that is when it matters most.
pub async fn reinforce(
    unit: &mut Unit,
    account: AccountId,
    from: CityId,
    to: CityId,
    formations: &[i32],
) -> Result<Result<ReplyValue, RequestError>> {
    let (origin, target) = match ends(unit, account, from, to).await? {
        Ok(ends) => ends,
        Err(refusal) => return Ok(Err(refusal)),
    };
    if target.is_neighbour {
        return Ok(Err(RequestError::Neighbour));
    }
    if target.owner == account || !is_army(formations) {
        return Ok(Err(RequestError::Invalid));
    }
    if !society::are_allied(unit, account, target.owner).await? {
        return Ok(Err(RequestError::NotAllied));
    }
    if origin.battle.is_some() {
        return Ok(Err(RequestError::Besieged));
    }
    if !reinforcements::has_room(unit, to, formations.len()).await? {
        return Ok(Err(RequestError::CampFull));
    }
    let mission = Mission::Reinforce;
    let plan = Plan { mission, demand: None, needed: MIN_ARMY_SOLDIERS, cost: 0, journey: journey(&origin, &target) };
    call(unit, account, from, to, formations, plan).await
}

/// The city of the player and the other one, if they exist. They can be the same.
async fn ends(
    unit: &Unit,
    account: AccountId,
    from: CityId,
    to: CityId,
) -> Result<Result<(cities::City, cities::City), RequestError>> {
    let Some(origin) = cities::find(unit, from).await? else { return Ok(Err(RequestError::NotFound)) };
    if origin.owner != account {
        return Ok(Err(RequestError::NotYours));
    }
    let Some(target) = cities::find(unit, to).await? else { return Ok(Err(RequestError::NotFound)) };
    Ok(Ok((origin, target)))
}

fn is_army(formations: &[i32]) -> bool {
    (1..=MAX_LEGIONS).contains(&formations.len())
        && formations.iter().enumerate().all(|(index, id)| *id > 0 && !formations[..index].contains(id))
}

/// The legions are called, if the city has not sent too many already.
async fn call(
    unit: &mut Unit,
    account: AccountId,
    from: CityId,
    to: CityId,
    formations: &[i32],
    plan: Plan,
) -> Result<Result<ReplyValue, RequestError>> {
    let now = unit.now();
    let sql = "select (select count(*) from marches where origin = $1 and state <> 5),
                   exists (select 1 from marches m join legions l on l.march = m.id
                           where m.origin = $1 and l.state < 3 and l.formation = any($2))";
    let row = unit.db().query_one(&unit.prepare(sql).await?, &[&from, &formations]).await?;
    if row.get::<_, i64>(0) >= config().max_marches.into() {
        return Ok(Err(RequestError::LimitReached));
    }
    if row.get(1) {
        return Ok(Err(RequestError::NoLegions));
    }

    let Plan { mission, demand, needed, cost, journey } = plan;
    let sql = "insert into marches (owner, origin, target, demand, journey, departed, arrives, mission, needed)
               values ($1, $2, $3, $4, $5, $6, $7, $8, $9) returning id";
    let arrives = now + journey;
    let resource = demand.map(i16::from);
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 9] =
        [&account, &from, &to, &resource, &journey, &now, &arrives, &(mission as i16), &needed];
    let id: MarchId = unit.db().query_one(&unit.prepare(sql).await?, &args).await?.get(0);
    // the city pays before anybody leaves
    economy::charge_fleet(unit, from, id, cost).await?;
    for (slot, formation) in formations.iter().enumerate() {
        let reference = unit.next_ref().await?;
        let sql = "insert into legions (ref, march, slot, formation, look_at) values ($1, $2, $3, $4, $5)";
        let look_at = now + millis(config().answer_timeout);
        let statement = unit.prepare(sql).await?;
        unit.db().execute(&statement, &[&reference, &id, &(slot as i16), formation, &look_at]).await?;
        let input = dispatch(reference, *formation);
        unit.push_input(StreamKey::City(from), &input, Delivery::WakeUp).await?;
    }
    let army = load(unit, id).await?.context("the march was just written")?;
    unit.publish_to(account, army.update()?);
    Ok(Ok(ReplyValue::MarchSent(id)))
}

/// `RecallMarch`. Whoever governs the city that is helped may send the others home as soon as he sees them.
pub async fn recall(unit: &mut Unit, account: AccountId, id: MarchId) -> Result<Result<ReplyValue, RequestError>> {
    let Some(mut army) = load(unit, id).await?.filter(|army| army.state != State::Over) else {
        return Ok(Err(RequestError::NotFound));
    };
    let is_help = army.mission == Mission::Reinforce;
    let is_host = is_help && army.defender == Some(account) && army.is_seen();
    if army.owner != account && !is_host {
        return Ok(Err(RequestError::NotFound));
    }
    let has_turned = if is_help {
        let reason = if is_host { HelpEnd::SentHome } else { HelpEnd::Recalled };
        reinforcements::call_back(unit, &mut army, reason).await?
    } else {
        army.turn_back(unit).await?
    };
    Ok(match has_turned {
        true => Ok(ReplyValue::Done),
        false => Err(RequestError::Refused),
    })
}

/// Between these players there is peace from now on.
pub async fn on_peace(unit: &mut Unit, one: AccountId, other: AccountId) -> Result<()> {
    let sql = "select m.id from marches m join cities c on c.id = m.target
               where m.state in (0, 1, 2, 6) and m.mission in (0, 1)
                   and ((m.owner = $1 and c.owner = $2) or (m.owner = $2 and c.owner = $1))
               order by m.id";
    for row in unit.db().query(&unit.prepare(sql).await?, &[&one, &other]).await? {
        let mut army = load(unit, row.get(0)).await?.context("an army that has just been there")?;
        army.turn_back(unit).await?;
    }
    Ok(())
}

/// The city could not pay the ships.
pub async fn on_unpaid(unit: &mut Unit, id: MarchId, denarii: i32) -> Result<()> {
    let mut army = load(unit, id).await?.context("the ships of nobody")?;
    if army.turn_back(unit).await? {
        unit.notify(army.owner, Notice::FleetUnpaid { march: id, city: army.target, denarii });
    }
    Ok(())
}

/// These armies fight together and lose so many soldiers, each legion its part.
pub async fn bury(unit: &Unit, armies: &[MarchId], losses: i32) -> Result<()> {
    let sql = "select ref, alive from legions where march = any($1) and state = 1 and alive > 0 order by march, slot";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&armies]).await?;
    let refs: Vec<i64> = rows.iter().map(|row| row.get(0)).collect();
    let alive: Vec<i32> = rows.iter().map(|row| row.get(1)).collect();
    let dead = share(&alive, losses);
    let sql = "update legions l set alive = l.alive - u.dead from unnest($1::bigint[], $2::int[]) as u (ref, dead)
               where l.ref = u.ref";
    unit.db().execute(&unit.prepare(sql).await?, &[&refs, &dead]).await?;
    Ok(())
}

/// The losses of each legion, in proportion to its soldiers.
fn share(alive: &[i32], losses: i32) -> Vec<i32> {
    let total: i64 = alive.iter().map(|soldiers| i64::from(*soldiers)).sum();
    let losses = i64::from(losses).clamp(0, total);
    let (mut counted, mut dead) = (0, 0);
    let one = |soldiers: &i32| {
        counted += i64::from(*soldiers);
        let before = std::mem::replace(&mut dead, counted * losses / total);
        (dead - before) as i32
    };
    alive.iter().map(one).collect()
}

/// Something changed in a city: the armies that wait outside look again.
pub async fn look_again(unit: &Unit, target: CityId) -> Result<()> {
    let sql = "update marches set due = $2 where target = $1 and state = 2 and due > $2";
    unit.db().execute(&unit.prepare(sql).await?, &[&target, &unit.now()]).await?;
    Ok(())
}

fn dispatch(reference: i64, formation: i32) -> SimInput {
    let [low, high] = ref_args(reference);
    SimInput::new(SYS_LEGION_DISPATCH, FACTION_CITY, [low, high, formation])
}

struct Legion {
    march: MarchId,
    formation: i32,
    state: i16,
    departed: i32,
    alive: i32,
    morale: i32,
    tries: i32,
    /// `None` if its city does not exist any more.
    city: Option<CityId>,
}

async fn legion(unit: &Unit, reference: i64) -> Result<Option<Legion>> {
    let sql = "select l.march, l.formation, l.state, l.departed, l.alive, l.morale, l.tries,
                   (select c.id from cities c where c.id = m.origin)
               from legions l join marches m on m.id = l.march where l.ref = $1";
    let row = unit.db().query_opt(&unit.prepare(sql).await?, &[&reference]).await?;
    Ok(row.map(|row| Legion {
        march: row.get(0),
        formation: row.get(1),
        state: row.get(2),
        departed: row.get(3),
        alive: row.get(4),
        morale: row.get(5),
        tries: row.get(6),
        city: row.get(7),
    }))
}

impl Legion {
    fn returning(&self, reference: i64) -> SimInput {
        let [low, high] = ref_args(reference);
        SimInput::new(SYS_LEGION_RETURN, FACTION_CITY, [low, high, self.formation, self.alive, self.morale])
    }
}

/// The survivors of a legion enter their city. With nobody left this only tells the city, which can fill the fort again.
pub async fn send_home(unit: &Unit, reference: i64) -> Result<()> {
    let legion = legion(unit, reference).await?.context("a legion that does not exist")?;
    ensure!(legion.state == AWAY, "the legion {reference} goes home from the state {}", legion.state);
    let Some(city) = legion.city else {
        tracing::warn!(reference, soldiers = legion.alive, "the city of a legion does not exist, it is dissolved");
        return end_legion(unit, reference, 0).await;
    };
    let sql = "update legions set state = $2, look_at = $3, tries = 0 where ref = $1";
    let look_at = unit.now() + millis(config().answer_timeout);
    unit.db().execute(&unit.prepare(sql).await?, &[&reference, &ENTERING, &look_at]).await?;
    unit.push_input(StreamKey::City(city), &legion.returning(reference), Delivery::WakeUp).await
}

async fn end_legion(unit: &Unit, reference: i64, home: i32) -> Result<()> {
    let sql = "update legions set state = $2, look_at = null, home = least($3, alive) where ref = $1";
    unit.db().execute(&unit.prepare(sql).await?, &[&reference, &OVER, &home]).await?;
    Ok(())
}

/// What the city says about a legion that was called.
pub struct Departure {
    pub figure_type: i32,
    pub alive: i32,
    pub max: i32,
    pub morale: i32,
    pub training: i32,
}

/// `EVT_LEGION_DEPARTED`
pub async fn on_departed(unit: &mut Unit, reference: i64, departure: &Departure) -> Result<()> {
    let Some(legion) = legion(unit, reference).await? else {
        tracing::warn!(reference, "a legion that nobody called left its city");
        return Ok(());
    };
    // the empire may have thought that it would never leave
    let is_late = legion.state == OVER && legion.departed == 0 && departure.alive > 0;
    if legion.state != LEAVING && !is_late {
        return Ok(());
    }
    let mut army = load(unit, legion.march).await?.context("a legion without a march")?;
    if departure.alive <= 0 {
        end_legion(unit, reference, 0).await?;
    } else {
        let sql = "update legions set state = $2, look_at = null, home = null, figure_type = $3, departed = $4,
                       alive = $4, max = $5, morale = $6, training = $7 where ref = $1";
        let Departure { figure_type, alive, max, morale, training } = departure;
        let args: [&(dyn tokio_postgres::types::ToSql + Sync); 7] =
            [&reference, &AWAY, figure_type, alive, max, morale, training];
        unit.db().execute(&unit.prepare(sql).await?, &args).await?;
        if army.state != State::Mobilizing {
            // the others are gone, or they were called back
            send_home(unit, reference).await?;
        }
    }
    let soldiers = army.soldiers;
    army.soldiers = load(unit, army.id).await?.context("a legion without a march")?.soldiers;
    match army.state {
        State::Mobilizing => army.muster(unit).await,
        State::Returning if army.due.is_none() => {
            if !army.end_if_all_are_home(unit).await? && army.soldiers != soldiers {
                army.save(unit, false).await?;
            }
            Ok(())
        }
        State::Over => Ok(()),
        _ => army.save(unit, army.is_seen()).await,
    }
}

/// `EVT_LEGION_HOME`
pub async fn on_home(unit: &mut Unit, reference: i64, alive: i32) -> Result<()> {
    let Some(legion) = legion(unit, reference).await? else {
        tracing::warn!(reference, "a legion that nobody sent came home");
        return Ok(());
    };
    let sql = "select home = 0 from legions where ref = $1 and state = 3";
    let was_given_up = unit.db().query_opt(&unit.prepare(sql).await?, &[&reference]).await?;
    match legion.state {
        ENTERING => {}
        OVER if alive > 0 && was_given_up.is_some_and(|row| row.get(0)) => {}
        OVER => return Ok(()),
        _ => {
            tracing::error!(reference, state = legion.state, alive, "a legion is home before it was sent there");
            return Ok(());
        }
    }
    end_legion(unit, reference, alive.max(0)).await?;
    settle(unit, legion.march).await
}

/// After something happened to one of its legions.
async fn settle(unit: &mut Unit, march: MarchId) -> Result<()> {
    let mut army = load(unit, march).await?.context("a legion without a march")?;
    match army.state {
        State::Mobilizing => army.muster(unit).await,
        State::Returning => {
            if !army.end_if_all_are_home(unit).await? {
                army.save(unit, false).await?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// A city has not answered for a long time. It may be asleep, besieged or broken, and then there is nothing to do. But an
/// input that broke the simulation was put aside and nobody will ever answer it: it is sent again. The simulation does the
/// same thing only once.
pub async fn remind(unit: &mut Unit, reference: i64) -> Result<()> {
    let Some(legion) = legion(unit, reference).await? else { return Ok(()) };
    let input = match legion.state {
        LEAVING => dispatch(reference, legion.formation),
        ENTERING => legion.returning(reference),
        _ => return Ok(()),
    };
    let Some(city) = legion.city else {
        end_legion(unit, reference, 0).await?;
        return settle(unit, legion.march).await;
    };
    let sql = "select exists (select 1 from inbox where kind = 0 and stage = $1 and input = $2)
                   or exists (select 1 from cities where id = $1 and battle is not null)
                   or exists (select 1 from stages where kind = 0 and id = $1 and failure is not null)";
    let bytes = postcard::to_stdvec(&input)?;
    let is_waiting: bool = unit.db().query_one(&unit.prepare(sql).await?, &[&city, &bytes]).await?.get(0);
    if !is_waiting && legion.tries >= MAX_TRIES {
        tracing::error!(reference, city, soldiers = legion.alive, state = legion.state, "a city never answered");
        end_legion(unit, reference, 0).await?;
        return settle(unit, legion.march).await;
    }
    if !is_waiting {
        tracing::warn!(reference, city, ?input, "a city does not answer, asking again");
        unit.push_input(StreamKey::City(city), &input, Delivery::WakeUp).await?;
    }
    let sql = "update legions set look_at = $2, tries = tries + $3 where ref = $1";
    let look_at = unit.now() + millis(config().answer_timeout);
    unit.db().execute(&unit.prepare(sql).await?, &[&reference, &look_at, &i32::from(!is_waiting)]).await?;
    Ok(())
}

/// Marches of this player, and those that his scouts have seen.
pub async fn snapshot(unit: &Unit, account: AccountId) -> Result<Vec<WorldUpdate>> {
    let sql = format!(
        "select {COLUMNS} from marches m where m.state <> 5 and (m.owner = $1
             or (m.state in (1, 2, 3, 6, 7) and m.detect_at is null
                 and m.target in (select id from cities where owner = $1)))
         order by m.id"
    );
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&account]).await?;
    rows.iter().map(|row| army(row)?.update()).collect()
}

#[cfg(test)]
mod tests {
    use super::share;

    #[test]
    fn every_legion_has_its_part_of_the_losses() {
        assert_eq!(share(&[16, 16, 16], 24), [8, 8, 8]);
        assert_eq!(share(&[16, 1, 3], 10), [8, 0, 2]);
        assert_eq!(share(&[1, 1, 1, 1], 3), [0, 1, 1, 1]);
        assert_eq!(share(&[5, 7], 12), [5, 7]);
        assert_eq!(share(&[5, 7], 99), [5, 7]);
        assert_eq!(share(&[5, 7], 0), [0, 0]);
        assert_eq!(share(&[], 3), [0; 0]);
    }
}
