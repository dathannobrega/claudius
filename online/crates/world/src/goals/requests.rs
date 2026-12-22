//! The requests of Rome: they are given, counted, paid and exchanged.

use super::choice::{self, Situation, Wish};
use super::{config, rankings};
use crate::economy;
use crate::empire::Unit;
use anyhow::{Context, Result};
use claudius_protocol::{
    AccountId, CityId, GoalNotice, GoalUpdate, Millis, Notice, ReplyValue, RequestError, RequestId, RequestKind,
    Resource, RomanRequest, WorldUpdate, FIRST_STEPS,
};
use tokio_postgres::Row;

const HOUR: Millis = 3_600_000;
const DAY: Millis = 24 * HOUR;
const WEEK: Millis = 7 * DAY;
/// Cities that the timer looks at each time.
const AT_ONCE: i64 = 20;

/// What a city says about itself every month.
#[derive(Clone, Copy, Debug)]
pub struct Report {
    pub population: i32,
    pub culture: i32,
    pub prosperity: i32,
    pub food_months: i32,
    pub legions: i32,
}

/// A row of `goal_cities`.
#[derive(Clone, Debug, PartialEq)]
struct Record {
    city: CityId,
    owner: AccountId,
    waits_for_report: bool,
    population: i32,
    culture: i32,
    prosperity: i32,
    food_months: i32,
    legions: i32,
    best_population: i32,
    best_culture: i32,
    best_prosperity: i32,
    has_sold: bool,
    has_bought: bool,
    steps: i32,
    chosen: i32,
    refill_at: Option<Millis>,
    exchange_at: Millis,
}

impl Record {
    /// `None` for a city that the timer has not seen yet, and for those that nobody governs.
    async fn load(unit: &Unit, city: CityId) -> Result<Option<Record>> {
        let sql = "select c.owner, g.waits_for_report, g.population, g.culture, g.prosperity, g.food_months, g.legions,
                       g.best_population, g.best_culture, g.best_prosperity, g.has_sold, g.has_bought, g.steps, g.chosen,
                       g.refill_at, g.exchange_at
                   from goal_cities g join cities c on c.id = g.city where g.city = $1 and c.neighbour = 0";
        let row = unit.db().query_opt(&unit.prepare(sql).await?, &[&city]).await?;
        Ok(row.map(|row| Record {
            city,
            owner: row.get(0),
            waits_for_report: row.get(1),
            population: row.get(2),
            culture: row.get(3),
            prosperity: row.get(4),
            food_months: row.get(5),
            legions: row.get(6),
            best_population: row.get(7),
            best_culture: row.get(8),
            best_prosperity: row.get(9),
            has_sold: row.get(10),
            has_bought: row.get(11),
            steps: row.get(12),
            chosen: row.get(13),
            refill_at: row.get(14),
            exchange_at: row.get(15),
        }))
    }

    async fn save(&self, unit: &Unit) -> Result<()> {
        let sql = "update goal_cities set waits_for_report = $2, population = $3, culture = $4, prosperity = $5,
                       food_months = $6, legions = $7, best_population = $8, best_culture = $9, best_prosperity = $10,
                       has_sold = $11, has_bought = $12, steps = $13, chosen = $14, refill_at = $15, exchange_at = $16
                   where city = $1";
        let args: [&(dyn tokio_postgres::types::ToSql + Sync); 16] = [
            &self.city,
            &self.waits_for_report,
            &self.population,
            &self.culture,
            &self.prosperity,
            &self.food_months,
            &self.legions,
            &self.best_population,
            &self.best_culture,
            &self.best_prosperity,
            &self.has_sold,
            &self.has_bought,
            &self.steps,
            &self.chosen,
            &self.refill_at,
            &self.exchange_at,
        ];
        unit.db().execute(&unit.prepare(sql).await?, &args).await?;
        Ok(())
    }

    fn hear(&mut self, report: &Report) {
        self.population = report.population;
        self.culture = report.culture;
        self.prosperity = report.prosperity;
        self.food_months = report.food_months;
        self.legions = report.legions;
        self.best_population = self.best_population.max(report.population);
        self.best_culture = self.best_culture.max(report.culture);
        self.best_prosperity = self.best_prosperity.max(report.prosperity);
    }

    /// How much of it the city has now, if that can be known by looking at it. The others are counted.
    fn progress(&self, wish: &Wish) -> Option<i32> {
        match wish.kind {
            RequestKind::People => Some(self.population),
            RequestKind::Food => Some(self.food_months),
            RequestKind::Legions => Some(self.legions),
            RequestKind::Culture => Some(self.culture),
            RequestKind::Prosperity => Some(self.prosperity),
            RequestKind::Sell if wish.step > 0 => Some(self.has_sold.into()),
            RequestKind::Buy if wish.step > 0 => Some(self.has_bought.into()),
            RequestKind::Sell | RequestKind::Buy | RequestKind::Partners | RequestKind::Victory => None,
        }
    }

    fn next_step(&mut self) -> Option<Wish> {
        let step = (1..=FIRST_STEPS).find(|step| self.steps & (1 << step) == 0)?;
        self.steps |= 1 << step;
        Some(choice::step(config(), step))
    }

    /// A city that existed before is not told to do what it has already done.
    fn skip_steps(&mut self) {
        for step in 1..=FIRST_STEPS {
            let wish = choice::step(config(), step);
            let best = if wish.kind == RequestKind::People { Some(self.best_population) } else { self.progress(&wish) };
            if best.is_some_and(|best| best >= wish.target) {
                self.steps |= 1 << step;
            }
        }
    }
}

/// An open request.
#[derive(Clone, Debug)]
struct Open {
    request: RomanRequest,
    partners: Vec<CityId>,
    is_changed: bool,
}

impl Open {
    fn set(&mut self, progress: i32) {
        let progress = progress.clamp(0, self.request.target);
        self.is_changed |= progress != self.request.progress;
        self.request.progress = progress;
    }

    fn add(&mut self, amount: i32) {
        self.set(self.request.progress.saturating_add(amount));
    }

    fn look_at(&mut self, record: &Record) {
        let RomanRequest { step, kind, resource, target, .. } = self.request;
        if let Some(progress) = record.progress(&Wish { step, kind, resource, target }) {
            self.set(progress);
        }
    }

    fn is_done(&self) -> bool {
        self.request.progress >= self.request.target
    }

    fn what(&self) -> (RequestKind, Resource) {
        (self.request.kind, self.request.resource)
    }
}

fn request(row: &Row) -> Result<RomanRequest> {
    let kind: i16 = row.get(1);
    Ok(RomanRequest {
        id: row.get(0),
        kind: *RequestKind::ALL.get(kind as usize).with_context(|| format!("request kind {kind}"))?,
        resource: row.get::<_, i16>(2).try_into()?,
        target: row.get(3),
        progress: row.get(4),
        denarii: row.get(5),
        glory: row.get(6),
        step: row.get::<_, i16>(7).try_into()?,
    })
}

async fn open_of(unit: &Unit, city: CityId) -> Result<Vec<Open>> {
    let sql = "select id, kind, resource, target, progress, denarii, glory, step, partners from goal_requests
               where city = $1 and state = 0 order by id";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&city]).await?;
    rows.iter().map(|row| Ok(Open { request: request(row)?, partners: row.get(8), is_changed: false })).collect()
}

/// What Rome did for a city in the last days, the last one first.
struct Past(Vec<Fulfilled>);

struct Fulfilled {
    closed: Millis,
    paid: i32,
    is_step: bool,
}

impl Past {
    async fn load(unit: &Unit, city: CityId) -> Result<Past> {
        let sql = "select closed, paid, step > 0 from goal_requests where city = $1 and state = 1 and closed > $2
                   order by closed desc, id desc";
        let rows = unit.db().query(&unit.prepare(sql).await?, &[&city, &(unit.now() - WEEK)]).await?;
        let fulfilled = |row: &Row| Fulfilled { closed: row.get(0), paid: row.get(1), is_step: row.get(2) };
        Ok(Past(rows.iter().map(fulfilled).collect()))
    }

    fn paid(&self) -> i32 {
        self.0.iter().map(|one| one.paid).sum()
    }

    /// When the next request may be given.
    fn next(&self, now: Millis) -> Millis {
        let mut today = self.0.iter().filter(|one| !one.is_step && one.closed > now - DAY);
        today.nth(config().daily_requests as usize - 1).map_or(now, |one| one.closed + DAY)
    }
}

fn update(record: &Record, open: &[Open], past: &Past) -> WorldUpdate {
    WorldUpdate::Goals(GoalUpdate::Requests {
        city: record.city,
        requests: open.iter().map(|open| open.request).collect(),
        next: record.refill_at,
        exchange: record.exchange_at,
        paid: past.paid(),
        most: config().weekly_denarii,
    })
}

/// Pays what is done, gives what is missing, and keeps everything. `exchanged` is what one of them was, and then the new one
/// comes at once and is something else.
async fn settle(
    unit: &mut Unit,
    before: &Record,
    mut record: Record,
    mut open: Vec<Open>,
    exchanged: Option<(RequestKind, Resource)>,
) -> Result<()> {
    let now = unit.now();
    let wanted = config().requests as usize;
    let is_missing = |open: &[Open], record: &Record| open.len() < wanted && !record.waits_for_report;
    let is_changed = exchanged.is_some() || open.iter().any(|open| open.is_changed);
    if !is_changed && !is_missing(&open, &record) {
        if record != *before {
            record.save(unit).await?;
        }
        return Ok(());
    }

    let mut past = Past::load(unit, record.city).await?;
    let mut last = exchanged;
    let mut is_free = exchanged.is_some();
    let mut situation = None;
    let mut is_told = is_changed;
    record.refill_at = None;
    loop {
        if let Some(index) = open.iter().position(Open::is_done) {
            let done = open.remove(index);
            last = Some(done.what());
            fulfil(unit, &record, &done.request, &mut past).await?;
            is_told = true;
            continue;
        }
        if !is_missing(&open, &record) {
            break;
        }
        let wish = match record.next_step() {
            Some(step) => step,
            None => {
                let next = past.next(now);
                if next > now && !is_free {
                    record.refill_at = Some(next);
                    break;
                }
                if situation.is_none() {
                    situation = Some(look_around(unit, &record).await?);
                }
                let whats: Vec<_> = open.iter().map(Open::what).collect();
                // every city has an order of its own
                let seed = (record.city as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(record.chosen as u64);
                let situation = situation.as_ref().expect("just looked");
                let Some(wish) = choice::choose(config(), situation, &whats, last, seed) else {
                    record.refill_at = Some(now + HOUR);
                    break;
                };
                is_free = false;
                wish
            }
        };
        let mut new = give(unit, &mut record, wish).await?;
        new.look_at(&record);
        open.push(new);
        is_told = true;
    }

    for open in open.iter().filter(|open| open.is_changed) {
        let sql = "update goal_requests set progress = $2, partners = $3 where id = $1";
        let statement = unit.prepare(sql).await?;
        unit.db().execute(&statement, &[&open.request.id, &open.request.progress, &open.partners]).await?;
    }
    record.save(unit).await?;
    if is_told || record.refill_at != before.refill_at {
        unit.publish_to(record.owner, update(&record, &open, &past));
    }
    Ok(())
}

async fn look_around(unit: &Unit, record: &Record) -> Result<Situation> {
    let sql = "select (select s.produces from cities c join slots s on s.id = c.slot where c.id = $1),
                   coalesce((select array_agg(distinct resource) from cities c join slots s on s.id = c.slot,
                             unnest(s.produces) as resource where c.owner <> $2), '{}'),
                   (select count(*) from cities where owner <> $2)";
    let row = unit.db().query_one(&unit.prepare(sql).await?, &[&record.city, &record.owner]).await?;
    let lands = |column| row.get::<_, Vec<i16>>(column).into_iter().filter_map(|resource| resource.try_into().ok());
    Ok(Situation {
        population: record.population,
        best_population: record.best_population,
        best_culture: record.best_culture,
        best_prosperity: record.best_prosperity,
        own_land: lands(0).collect(),
        other_lands: lands(1).collect(),
        other_cities: row.get::<_, i64>(2).try_into().unwrap_or(i32::MAX),
    })
}

async fn give(unit: &Unit, record: &mut Record, wish: Wish) -> Result<Open> {
    let Wish { step, kind, resource, target } = wish;
    let steps = &config().first_steps;
    let (denarii, glory) = match step {
        0 => config().rewards.of(kind, record.population),
        _ => (steps.denarii, steps.glory),
    };
    let sql = "insert into goal_requests (city, step, kind, resource, target, denarii, glory, given)
               values ($1, $2, $3, $4, $5, $6, $7, $8) returning id";
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 8] =
        [&record.city, &i16::from(step), &(kind as i16), &i16::from(resource), &target, &denarii, &glory, &unit.now()];
    let id: RequestId = unit.db().query_one(&unit.prepare(sql).await?, &args).await?.get(0);
    record.chosen = record.chosen.wrapping_add(1);
    let request = RomanRequest { id, kind, resource, target, progress: 0, denarii, glory, step };
    Ok(Open { request, partners: Vec::new(), is_changed: false })
}

async fn fulfil(unit: &mut Unit, record: &Record, request: &RomanRequest, past: &mut Past) -> Result<()> {
    let (city, closed) = (record.city, unit.now());
    let paid = request.denarii.min(config().weekly_denarii - past.paid()).max(0);
    let sql = "update goal_requests set state = 1, progress = target, closed = $2, paid = $3
               where id = $1 and state = 0";
    let changed = unit.db().execute(&unit.prepare(sql).await?, &[&request.id, &closed, &paid]).await?;
    anyhow::ensure!(changed == 1, "the request {} was already closed", request.id);
    past.0.insert(0, Fulfilled { closed, paid, is_step: request.step > 0 });
    if paid > 0 {
        economy::reward(unit, city, request.id, paid).await?;
    }
    unit.notify(record.owner, Notice::Goals(GoalNotice::Fulfilled { city, request: *request, paid }));
    rankings::add_glory(unit, record.owner, request.glory).await
}

/// `None` for a city that Rome asks for nothing. Every deed begins here, so both questions travel together.
async fn load(unit: &Unit, city: CityId) -> Result<Option<(Record, Vec<Open>)>> {
    let (record, open) = tokio::try_join!(Record::load(unit, city), open_of(unit, city))?;
    Ok(record.map(|record| (record, open)))
}

pub async fn on_month(unit: &mut Unit, city: CityId, report: &Report) -> Result<()> {
    let Some((before, mut open)) = load(unit, city).await? else { return Ok(()) };
    let mut record = before.clone();
    record.hear(report);
    if record.waits_for_report {
        record.waits_for_report = false;
        record.skip_steps();
    }
    open.iter_mut().for_each(|open| open.look_at(&record));
    let is_ranked = |record: &Record| (record.population, record.culture + record.prosperity);
    let has_changed = is_ranked(&before) != is_ranked(&record);
    settle(unit, &before, record, open, None).await?;
    if has_changed {
        rankings::on_month(unit, before.owner).await?;
    }
    Ok(())
}

/// `with` is `None` for Rome. The other city belongs to somebody else.
pub async fn on_trade(
    unit: &mut Unit,
    city: CityId,
    with: Option<CityId>,
    is_sale: bool,
    resource: Resource,
    quantity: i32,
) -> Result<()> {
    let Some((before, mut open)) = load(unit, city).await? else { return Ok(()) };
    let mut record = before.clone();
    if is_sale {
        record.has_sold = true;
    } else {
        record.has_bought = true;
    }
    for open in &mut open {
        let is_this = open.request.step == 0 && open.request.resource == resource;
        match (open.request.kind, with) {
            (RequestKind::Sell, _) if is_sale && is_this => open.add(quantity),
            (RequestKind::Buy, Some(_)) if !is_sale && is_this => open.add(quantity),
            (RequestKind::Partners, Some(with)) if !open.partners.contains(&with) => {
                open.partners.push(with);
                open.add(1);
            }
            _ => open.look_at(&record),
        }
    }
    settle(unit, &before, record, open, None).await
}

pub async fn on_victory(unit: &mut Unit, city: CityId) -> Result<()> {
    let Some((record, mut open)) = load(unit, city).await? else { return Ok(()) };
    open.iter_mut().filter(|open| open.request.kind == RequestKind::Victory).for_each(|open| open.add(1));
    settle(unit, &record, record.clone(), open, None).await
}

pub async fn exchange(unit: &mut Unit, account: AccountId, id: RequestId) -> Result<Result<ReplyValue, RequestError>> {
    let sql = "select r.id, r.kind, r.resource, r.target, r.progress, r.denarii, r.glory, r.step, r.city, c.owner
               from goal_requests r join cities c on c.id = r.city where r.id = $1 and r.state = 0";
    let Some(row) = unit.db().query_opt(&unit.prepare(sql).await?, &[&id]).await? else {
        return Ok(Err(RequestError::NotFound));
    };
    if row.get::<_, AccountId>(9) != account {
        return Ok(Err(RequestError::NotYours));
    }
    let Some((before, mut open)) = load(unit, row.get(8)).await? else { return Ok(Err(RequestError::NotFound)) };
    open.retain(|open| open.request.id != id);
    let now = unit.now();
    if before.exchange_at > now {
        return Ok(Err(RequestError::Cooldown));
    }
    let sql = "update goal_requests set state = 2, closed = $2 where id = $1";
    unit.db().execute(&unit.prepare(sql).await?, &[&id, &now]).await?;
    let RomanRequest { kind, resource, .. } = request(&row)?;
    let mut record = before.clone();
    record.exchange_at = now + config().exchange_every.as_millis() as Millis;
    open.iter_mut().for_each(|open| open.look_at(&record));
    settle(unit, &before, record, open, Some((kind, resource))).await?;
    Ok(Ok(ReplyValue::Done))
}

/// Cities that nobody has looked at yet. One that has people is from before: what it has already done is in the ledger, and
/// the rest in its next report.
pub async fn adopt(unit: &Unit) -> Result<()> {
    let sql =
        "insert into goal_cities (city, waits_for_report, population, best_population, has_sold, has_bought, refill_at)
               select c.id, c.population > 0, c.population, c.population,
                   c.population > 0 and exists (select 1 from ledger_entries e where e.commodity = 0 and e.to_kind = 0
                       and e.to_city = c.id and e.from_kind in (1, 2) and e.from_city <> c.id),
                   c.population > 0 and exists (select 1 from ledger_entries e where e.commodity = 0
                       and ((e.from_kind = 2 and e.from_city = c.id and e.to_kind = 0 and e.to_city <> c.id)
                           or (e.from_kind = 0 and e.from_city = c.id and e.to_kind = 1
                               and e.operation not like 'fleet %'))),
                   case when c.population = 0 then $1::bigint end
               from cities c where c.neighbour = 0 and not exists (select 1 from goal_cities g where g.city = c.id)
               order by c.id limit $2 returning (select owner from cities where id = goal_cities.city)";
    for row in unit.db().query(&unit.prepare(sql).await?, &[&unit.now(), &AT_ONCE]).await? {
        rankings::on_month(unit, row.get(0)).await?;
    }
    Ok(())
}

/// Cities that wait for a new request.
pub async fn refill(unit: &mut Unit) -> Result<()> {
    let sql = "select city from goal_cities where refill_at <= $1 order by refill_at, city limit $2";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&unit.now(), &AT_ONCE]).await?;
    for row in rows {
        let city = row.get(0);
        match load(unit, city).await? {
            Some((before, mut open)) => {
                open.iter_mut().for_each(|open| open.look_at(&before));
                let mut record = before.clone();
                record.refill_at = None;
                settle(unit, &before, record, open, None).await?;
            }
            // it is not the city of a player any more
            None => {
                let sql = "update goal_cities set refill_at = null where city = $1";
                unit.db().execute(&unit.prepare(sql).await?, &[&city]).await?;
            }
        }
    }
    Ok(())
}

pub async fn snapshot(unit: &Unit, account: AccountId) -> Result<Vec<WorldUpdate>> {
    let sql = "select g.city from goal_cities g join cities c on c.id = g.city where c.owner = $1 order by g.city";
    let mut updates = Vec::new();
    for row in unit.db().query(&unit.prepare(sql).await?, &[&account]).await? {
        let city = row.get(0);
        if let Some((record, open)) = load(unit, city).await? {
            updates.push(update(&record, &open, &Past::load(unit, city).await?));
        }
    }
    Ok(updates)
}
