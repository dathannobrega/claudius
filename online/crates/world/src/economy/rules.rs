//! Rules with which a city buys and sells by itself: "sell what there is above 10 loads for 170 or more", "buy for 62 or less
//! until there are 40". See "Rules of trade" in docs/online/ECONOMY.md.
//!
//! When a month ends in a city with its governor in it, or that goes on slowly without him, its simulation says what it has,
//! and each rule places one order at the most. It is an order like any other: the city has to give what it needs, and it
//! meets those of everybody else. It takes what it finds and leaves a small lot in the market. A rule never wakes up a city.
//!
//! The governor is not told about each trade. He sees the sums of the last hour in his trade advisor, and those of his
//! absence when he comes back.

use super::config::millis;
use super::ledger::Posting;
use super::orders::{self, Incoming, Wish};
use super::{config, goods, governed, resource_of, MAX_AMOUNT};
use crate::empire::Unit;
use crate::missed;
use anyhow::{Context, Result};
use claudius_protocol::{
    AccountId, CityId, Millis, Notice, Order, ReplyValue, RequestError, Resource, RuleLimits, RuleRequest, RuleState,
    RuleStatus, RuleUpdate, Side, TradeRule, WorldUpdate,
};
use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::Duration;
use tokio_postgres::types::ToSql;
use tokio_postgres::{Client, Row, Statement};

/// The sums of the last hour go in these steps.
const STEP: Duration = Duration::from_secs(300);
const HOUR: Duration = Duration::from_secs(3600);
/// More loads than any city can store.
const MAX_LOADS: i32 = 10_000;

/// What the simulation says that a city has.
#[derive(Clone, Debug)]
pub struct Stock {
    pub treasury: i32,
    /// Indexed by resource.
    pub stored: Vec<i32>,
}

/// Something that a rule did.
#[derive(Clone, Copy, Debug)]
pub struct Deal {
    pub city: CityId,
    pub side: Side,
    pub resource: Resource,
    pub quantity: i32,
    pub unit_price: i32,
}

impl Deal {
    /// He only hears about it if he is not there, together with the others.
    pub fn tell(self, unit: &mut Unit, owner: AccountId) {
        let Deal { city, side, resource, quantity, unit_price } = self;
        if let Some(missed) = missed::of(&Notice::TradeDone { city, side, resource, quantity, unit_price }) {
            unit.remember(owner, missed);
        }
    }
}

/// Adds them to the sums of the last hour.
pub async fn remember(unit: &Unit, deals: &[Deal]) -> Result<()> {
    if deals.is_empty() {
        return Ok(());
    }
    let mut sums: BTreeMap<(CityId, i16, bool), (i32, i64)> = BTreeMap::new();
    for deal in deals {
        let sum = sums.entry((deal.city, deal.resource.into(), deal.side == Side::Sell)).or_default();
        sum.0 += deal.quantity;
        sum.1 += i64::from(deal.quantity) * i64::from(deal.unit_price);
    }
    let cities: Vec<CityId> = sums.keys().map(|key| key.0).collect();
    let resources: Vec<i16> = sums.keys().map(|key| key.1).collect();
    let sides: Vec<bool> = sums.keys().map(|key| key.2).collect();
    let loads: Vec<i32> = sums.values().map(|sum| sum.0).collect();
    let denarii: Vec<i64> = sums.values().map(|sum| sum.1).collect();
    let step = unit.now() - unit.now() % millis(STEP);
    let sql = "insert into trade_rule_deals (city, resource, is_sell, at, loads, denarii)
               select c, r, s, $1, l, d
               from unnest($2::bigint[], $3::smallint[], $4::bool[], $5::int[], $6::bigint[]) as u (c, r, s, l, d)
               on conflict (city, resource, is_sell, at) do update set
                   loads = trade_rule_deals.loads + excluded.loads, denarii = trade_rule_deals.denarii + excluded.denarii";
    let args: [&(dyn ToSql + Sync); 6] = [&step, &cities, &resources, &sides, &loads, &denarii];
    unit.db().execute(&unit.prepare(sql).await?, &args).await?;
    Ok(())
}

/// The first step that still counts.
fn an_hour_ago(now: Millis) -> Millis {
    now - millis(HOUR) + 1
}

/// Nobody looks at the older ones any more.
pub async fn forget(unit: &Unit) -> Result<()> {
    let sql = "delete from trade_rule_deals where at < $1";
    unit.db().execute(&unit.prepare(sql).await?, &[&an_hour_ago(unit.now())]).await?;
    Ok(())
}

pub async fn handle_request(
    unit: &mut Unit,
    account: AccountId,
    request: RuleRequest,
) -> Result<Result<ReplyValue, RequestError>> {
    let (RuleRequest::Set { city, .. } | RuleRequest::Remove { city, .. } | RuleRequest::Limit { city, .. }) = request;
    // like the orders of the governor: during a siege nothing leaves the market, see `orders::plunder`
    if let Err(refusal) = governed(unit, account, city).await? {
        return Ok(Err(refusal));
    }
    let done = match request {
        RuleRequest::Set { rule, .. } => set(unit, account, city, rule).await?,
        RuleRequest::Remove { resource, .. } => remove(unit, account, city, resource).await?,
        RuleRequest::Limit { budget, is_paused, .. } => limit(unit, account, city, budget, is_paused).await?,
    };
    Ok(done.map(|()| ReplyValue::Done))
}

async fn set(unit: &mut Unit, account: AccountId, city: CityId, rule: TradeRule) -> Result<Result<(), RequestError>> {
    let TradeRule { resource, side, unit_price, amount } = rule;
    let Some(good) = goods::find(resource) else { return Ok(Err(RequestError::Invalid)) };
    let (lowest, highest) = config().prices(good);
    // to buy until there is nothing is no rule
    let least = i32::from(side == Side::Buy);
    if !(lowest..=highest).contains(&unit_price) || !(least..=MAX_LOADS).contains(&amount) {
        return Ok(Err(RequestError::Invalid));
    }
    let sql = "select is_sell, unit_price from trade_rules where city = $1 and resource = $2 for update";
    let old = unit.db().query_opt(&unit.prepare(sql).await?, &[&city, &i16::from(resource)]).await?;
    let is_sell = side == Side::Sell;
    if old.is_some_and(|row| (row.get(0), row.get(1)) != (is_sell, unit_price)) {
        recall(unit, city, Some(resource)).await?;
    }
    let sql =
        "insert into trade_rules (city, resource, is_sell, unit_price, amount, state) values ($1, $2, $3, $4, $5, $6)
               on conflict (city, resource) do update set is_sell = excluded.is_sell, unit_price = excluded.unit_price,
                   amount = excluded.amount, state = excluded.state";
    let state = RuleState::New as i16;
    let args: [&(dyn ToSql + Sync); 6] = [&city, &i16::from(resource), &is_sell, &unit_price, &amount, &state];
    unit.db().execute(&unit.prepare(sql).await?, &args).await?;
    show(unit, account, city).await?;
    Ok(Ok(()))
}

async fn remove(
    unit: &mut Unit,
    account: AccountId,
    city: CityId,
    resource: Resource,
) -> Result<Result<(), RequestError>> {
    let statement = unit.prepare("delete from trade_rules where city = $1 and resource = $2").await?;
    if unit.db().execute(&statement, &[&city, &i16::from(resource)]).await? == 0 {
        return Ok(Err(RequestError::NotFound));
    }
    recall(unit, city, Some(resource)).await?;
    unit.publish_to(account, WorldUpdate::TradeRules(RuleUpdate::Gone { city, resource }));
    Ok(Ok(()))
}

async fn limit(
    unit: &mut Unit,
    account: AccountId,
    city: CityId,
    budget: i32,
    is_paused: bool,
) -> Result<Result<(), RequestError>> {
    if !(0..=MAX_AMOUNT).contains(&budget) {
        return Ok(Err(RequestError::Invalid));
    }
    let sql = "insert into trade_rule_limits (city, budget, is_paused) values ($1, $2, $3)
               on conflict (city) do update set budget = excluded.budget, is_paused = excluded.is_paused";
    unit.db().execute(&unit.prepare(sql).await?, &[&city, &budget, &is_paused]).await?;
    if is_paused {
        recall(unit, city, None).await?;
    }
    // whatever they found was with other limits
    let statement = unit.prepare("update trade_rules set state = $2 where city = $1").await?;
    unit.db().execute(&statement, &[&city, &(RuleState::New as i16)]).await?;
    show(unit, account, city).await?;
    Ok(Ok(()))
}

/// What a rule has in the market goes home, and so does what the city has not given yet, as soon as it does. Of all of them
/// without a resource.
async fn recall(unit: &mut Unit, city: CityId, resource: Option<Resource>) -> Result<()> {
    let sql = format!(
        "select {}, is_open from orders where city = $1 and by_rule and not is_cancelled
             and ($2::smallint is null or resource = $2) order by id",
        orders::COLUMNS
    );
    let resource = resource.map(i16::from);
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&city, &resource]).await?;
    let (mut open, mut asked) = (Vec::new(), Vec::new());
    for row in &rows {
        let order = orders::order(row)?;
        if row.get(6) {
            open.push(order);
        } else {
            asked.push(order.id);
        }
    }
    let statement = unit.prepare("update orders set is_cancelled = true where id = any($1)").await?;
    unit.db().execute(&statement, &[&asked]).await?;
    orders::close(unit, &open).await?;
    for order in open {
        unit.publish(WorldUpdate::OrderGone(order.id));
    }
    Ok(())
}

/// The city gave what an order of a rule needs. Nobody knows it yet. It joins what the rule has already in the market, so
/// that there is only one lot of each. Whoever wanted more may have gone meanwhile: what is too much for a lot goes home.
pub async fn on_answer(unit: &mut Unit, mut order: Order, posting: Posting) -> Result<()> {
    let sql = "delete from orders where city = $1 and resource = $2 and is_sell = $3 and unit_price = $4
                   and by_rule and is_open returning id, remaining";
    let args: [&(dyn ToSql + Sync); 4] =
        [&order.city, &i16::from(order.resource), &(order.side == Side::Sell), &order.unit_price];
    for row in unit.db().query(&unit.prepare(sql).await?, &args).await? {
        unit.publish(WorldUpdate::OrderGone(row.get(0)));
        order.remaining += row.get::<_, i32>(1);
    }
    let incoming = Incoming { order: order.clone(), by_rule: true, is_new: true };
    order.remaining = orders::enter(unit, incoming, posting).await?;
    if order.remaining > config().rules.lot {
        orders::shrink(unit, &order, config().rules.lot).await?;
    }
    Ok(())
}

/// A rule, and everything that it has to know.
#[derive(Clone, Debug)]
struct Case {
    rule: TradeRule,
    /// What it found the last time.
    was: RuleState,
    /// In the last hour.
    loads: i32,
    denarii: i64,
    /// Loads that the city was asked for, and has not given yet.
    leaving: i32,
    /// That wait outside of the walls.
    outside: i32,
    /// That are on the road, those that wait at the gates included.
    coming: i32,
    /// That the governor wants to buy with orders of his own, for as much as the rule pays or more. A cheaper one may wait for
    /// days while others sell for the price of the rule, so it does not count.
    by_hand: i32,
    /// Its order in the market.
    lot: Option<Order>,
    /// It has asked for something, and the city has not answered.
    is_asking: bool,
    /// Loads that others want for its price, or that they sell.
    wanted: i32,
}

/// What the rules of a city share.
#[derive(Clone, Copy, Debug)]
struct Purse {
    /// Denarii that they may take from the treasury...
    money: i64,
    /// ...and in this hour.
    budget: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Step {
    state: RuleState,
    /// Loads that stay in the market, of those that are there.
    lot: i32,
    /// What it sells from outside of the walls, to those who want it now.
    from_outside: i32,
    /// What it asks the city for: loads to sell, or the denarii for so many.
    quantity: i32,
}

/// `stored` is what the simulation has, and everything that it did until then the empire has already heard.
fn decide(case: &Case, stored: i32, purse: &mut Purse) -> Step {
    let settings = config();
    let lot = case.lot.as_ref().map_or(0, |order| order.remaining);
    let step = |state| Step { state, lot, from_outside: 0, quantity: 0 };
    if case.is_asking {
        return step(RuleState::Trading);
    }
    let inside = stored - case.leaving;
    let room = (settings.rules.lot - lot).max(0);
    match case.rule.side {
        Side::Sell => {
            let spare = inside - case.rule.amount;
            if spare < 0 && lot > 0 {
                // the city has used what it wanted to keep
                return Step { lot: (lot + spare).max(0), ..step(RuleState::Satisfied) };
            }
            let from_outside = case.outside.min(case.wanted).min(spare + case.outside).max(0);
            let more = case.wanted - from_outside + room;
            let quantity = more.min(spare).min(settings.max_quantity).max(0);
            let state = match (case.wanted > 0 && from_outside + quantity > 0, lot + quantity > 0) {
                (true, _) => RuleState::Trading,
                (_, true) => RuleState::Waiting,
                _ => RuleState::Satisfied,
            };
            Step { state, lot, from_outside, quantity }
        }
        Side::Buy => {
            if case.outside > 0 {
                return Step { lot: 0, ..step(RuleState::NoRoom) };
            }
            let missing = case.rule.amount - inside - case.coming - case.by_hand;
            if missing < lot || missing <= 0 {
                let state = if missing > 0 { RuleState::Waiting } else { RuleState::Satisfied };
                return Step { lot: missing.max(0), ..step(state) };
            }
            let wish = (missing - lot).min(case.wanted + room).min(settings.max_quantity);
            let price = i64::from(case.rule.unit_price);
            let affordable = |denarii: i64| (denarii.max(0) / price).min(wish.into()) as i32;
            let (money, budget) = (affordable(purse.money), affordable(purse.budget));
            let quantity = money.min(budget);
            purse.money -= i64::from(quantity) * price;
            purse.budget -= i64::from(quantity) * price;
            let state = match quantity {
                0 if wish > 0 && (case.wanted > 0 || lot == 0) => {
                    if money == 0 {
                        RuleState::NoMoney
                    } else {
                        RuleState::NoBudget
                    }
                }
                _ if case.wanted > 0 => RuleState::Trading,
                _ => RuleState::Waiting,
            };
            Step { state, lot, from_outside: 0, quantity }
        }
    }
}

/// What the rules of a city do at the end of a month.
struct Plan {
    owner: AccountId,
    steps: Vec<(Case, Step)>,
    limits: RuleLimits,
}

impl Plan {
    /// Everything that the governor sees.
    fn updates(&self) -> Vec<RuleUpdate> {
        let city = self.limits.city;
        let status = |(case, step): &(Case, Step)| {
            let Case { rule, loads, denarii, .. } = *case;
            RuleUpdate::Rule(RuleStatus { city, rule, state: step.state, loads, denarii })
        };
        self.steps.iter().map(status).chain([RuleUpdate::Limits(self.limits)]).collect()
    }

    /// Nothing changes, and the governor knows it.
    fn is_idle(&self, shown: &[RuleUpdate]) -> bool {
        let does_nothing = |(case, step): &(Case, Step)| {
            let lot = case.lot.as_ref().map_or(0, |order| order.remaining);
            step.quantity == 0 && step.from_outside == 0 && step.lot == lot && step.state == case.was
        };
        self.steps.iter().all(does_nothing) && self.updates().iter().all(|update| shown.contains(update))
    }
}

/// What the governor sees of each rule `r`.
const STATUS_SQL: &str =
    "select r.city, r.resource, r.is_sell, r.unit_price, r.amount, r.state, coalesce(deals.loads, 0)::int,
         coalesce(deals.denarii, 0)::bigint
     from trade_rules r left join lateral (
         select sum(loads) as loads, sum(denarii) as denarii from trade_rule_deals d
         where d.city = r.city and d.resource = r.resource and d.is_sell = r.is_sell and d.at >= $2) deals on true";

/// And of all the rules of each city `c`.
const LIMITS_SQL: &str = "select c.id, coalesce(l.budget, $3), coalesce(l.is_paused, false), coalesce((
         select sum(denarii) from trade_rule_deals d where d.city = c.id and not d.is_sell and d.at >= $2), 0)::bigint
     from cities c left join trade_rule_limits l on l.city = c.id";

fn status(row: &Row) -> Result<RuleStatus> {
    Ok(RuleStatus {
        city: row.get(0),
        rule: TradeRule {
            resource: resource_of(row, 1)?,
            side: orders::side_of(row.get(2)),
            unit_price: row.get(3),
            amount: row.get(4),
        },
        state: state(row.get(5))?,
        loads: row.get(6),
        denarii: row.get(7),
    })
}

fn state(number: i16) -> Result<RuleState> {
    let known = usize::try_from(number).ok().and_then(|number| RuleState::ALL.get(number));
    known.copied().with_context(|| format!("state {number} of a rule"))
}

fn limits(row: &Row) -> RuleLimits {
    let treasury = config().rules.treasury;
    RuleLimits { city: row.get(0), budget: row.get(1), is_paused: row.get(2), spent: row.get(3), treasury }
}

/// Tells the governor about all the rules of a city.
async fn show(unit: &mut Unit, account: AccountId, city: CityId) -> Result<()> {
    let hour = an_hour_ago(unit.now());
    let sql = format!("{STATUS_SQL} where r.city = $1 order by r.resource");
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&city, &hour]).await?;
    for row in &rows {
        unit.publish_to(account, WorldUpdate::TradeRules(RuleUpdate::Rule(status(row)?)));
    }
    let sql = format!("{LIMITS_SQL} where c.id = $1");
    let row = unit.db().query_one(&unit.prepare(&sql).await?, &[&city, &hour, &config().rules.budget]).await?;
    unit.publish_to(account, WorldUpdate::TradeRules(RuleUpdate::Limits(limits(&row))));
    Ok(())
}

pub async fn snapshot(unit: &Unit, account: AccountId) -> Result<Vec<WorldUpdate>> {
    let hour = an_hour_ago(unit.now());
    let sql = format!("{STATUS_SQL} join cities c on c.id = r.city where c.owner = $1 order by r.city, r.resource");
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&account, &hour]).await?;
    let mut updates = rows.iter().map(|row| Ok(RuleUpdate::Rule(status(row)?))).collect::<Result<Vec<_>>>()?;
    let sql = format!("{LIMITS_SQL} where c.owner = $1 order by c.id");
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&account, &hour, &config().rules.budget]).await?;
    updates.extend(rows.iter().map(|row| RuleUpdate::Limits(limits(row))));
    let sql = "select o.id from orders o join cities c on c.id = o.city
               where o.by_rule and o.is_open and c.owner = $1 order by o.id";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&account]).await?;
    updates.extend(rows.iter().map(|row| RuleUpdate::Order(row.get(0))));
    Ok(updates.into_iter().map(WorldUpdate::TradeRules).collect())
}

/// Everything that the rules of a city need, in one question. It is asked twice: first out of the way of everybody else, and
/// again in a unit only if there is something to do.
pub fn question() -> &'static str {
    static QUESTION: OnceLock<String> = OnceLock::new();
    QUESTION.get_or_init(write_question)
}

fn write_question() -> String {
    // of the governor or of his rules, those that were recalled have nothing to do with it
    let mine = "from orders o where o.city = r.city and o.resource = r.resource and o.is_sell = r.is_sell
                    and not o.is_cancelled";
    // each side has its index, which knows the prices
    let wanted = |agrees: &str| {
        let route = orders::open_route("w.city", "r.city");
        format!(
            "(select least(coalesce(sum(w.remaining), 0), 1000000) from orders w
              where w.resource = r.resource and w.is_open and {agrees} and w.city <> r.city and {route})::int"
        )
    };
    format!(
        "with rules as (select * from ({STATUS_SQL}) s (city, resource, is_sell, unit_price, amount, state, loads, denarii)
                        where city = $1),
             city as (select l.*, c.owner, c.battle is null as is_free,
                          (select coalesce(sum(amount), 0) from crossings
                           where city = $1 and resource = 0 and purpose <> 2)::bigint as owed,
                          (select coalesce(sum(remaining::bigint * unit_price), 0) from orders
                           where city = $1 and by_rule and not is_sell and not is_cancelled)::bigint as committed
                      from ({LIMITS_SQL} where c.id = $1) l (id, budget, is_paused, spent) join cities c on c.id = l.id)
         select r.*, l.id, l.budget, l.is_paused, l.spent, l.owner, l.is_free, l.owed, l.committed,
             (select coalesce(sum(amount), 0) from crossings
              where city = r.city and resource = r.resource and purpose <> 2)::int,
             coalesce((select told from gates where city = r.city and resource = r.resource), 0)::int,
             (select coalesce(sum(quantity), 0) from shipments
              where destination = r.city and resource = r.resource)::int
                 + (select coalesce(sum(quantity), 0) from rome_trades
                    where city = r.city and resource = r.resource and not is_sell)::int,
             (select coalesce(sum(remaining), 0) {mine} and not o.by_rule and o.unit_price >= r.unit_price)::int,
             (select max(id) {mine} and o.by_rule and o.is_open),
             (select coalesce(sum(remaining), 0) {mine} and o.by_rule and o.is_open)::int,
             exists (select 1 {mine} and o.by_rule and not o.is_open),
             case when r.is_sell then {} else {} end
         from rules r cross join city l order by r.resource",
        wanted("not w.is_sell and w.unit_price >= r.unit_price"),
        wanted("w.is_sell and w.unit_price <= r.unit_price"),
    )
}

/// `None` if there is nothing to be done: no rules, or a siege.
async fn plan(client: &Client, question: &Statement, now: Millis, city: CityId, stock: &Stock) -> Result<Option<Plan>> {
    let rows = client.query(question, &[&city, &an_hour_ago(now), &config().rules.budget]).await?;
    let Some(first) = rows.first().filter(|row| row.get(13)) else { return Ok(None) };
    let limits = RuleLimits {
        city,
        budget: first.get(9),
        is_paused: first.get(10),
        spent: first.get(11),
        treasury: config().rules.treasury,
    };
    let (owed, committed): (i64, i64) = (first.get(14), first.get(15));
    let mut purse = Purse {
        money: i64::from(stock.treasury) - owed - i64::from(limits.treasury),
        budget: i64::from(limits.budget) - limits.spent - committed,
    };
    let mut plan = Plan { owner: first.get(12), steps: Vec::new(), limits };
    for row in &rows {
        let RuleStatus { rule, state: was, loads, denarii, .. } = status(row)?;
        let TradeRule { resource, side, unit_price, .. } = rule;
        let lot = row.get::<_, Option<i64>>(20);
        let case = Case {
            rule,
            was,
            loads,
            denarii,
            leaving: row.get(16),
            outside: row.get(17),
            coming: row.get(18),
            by_hand: row.get(19),
            lot: lot.map(|id| Order { id, city, side, resource, remaining: row.get(21), unit_price }),
            is_asking: row.get(22),
            wanted: row.get(23),
        };
        let stored = stock.stored.get(usize::from(resource)).copied().unwrap_or(0);
        let step = match limits.is_paused {
            true => Step { state: was, lot: 0, from_outside: 0, quantity: 0 },
            false => decide(&case, stored, &mut purse),
        };
        plan.steps.push((case, step));
    }
    Ok(Some(plan))
}

/// Whether the rules of a city have nothing to do this month and its governor knows how they are. `shown` is what
/// [`follow`] returned the last time.
pub async fn is_idle(
    client: &Client,
    question: &Statement,
    now: Millis,
    city: CityId,
    stock: &Stock,
    shown: &[RuleUpdate],
) -> Result<bool> {
    let plan = plan(client, question, now, city, stock).await?;
    Ok(plan.is_none_or(|plan| plan.is_idle(shown)))
}

/// The rules of a city do what they have to. Returns what its governor knows about them now.
pub async fn follow(unit: &mut Unit, city: CityId, stock: &Stock, shown: &[RuleUpdate]) -> Result<Vec<RuleUpdate>> {
    let statement = unit.prepare(question()).await?;
    let Some(plan) = plan(unit.db(), &statement, unit.now(), city, stock).await? else { return Ok(Vec::new()) };
    let mut wishes = Vec::new();
    let (mut resources, mut states) = (Vec::new(), Vec::new());
    for (case, step) in &plan.steps {
        let TradeRule { resource, side, unit_price, .. } = case.rule;
        if let Some(lot) = case.lot.as_ref().filter(|lot| step.lot < lot.remaining) {
            orders::shrink(unit, lot, step.lot).await?;
        }
        if step.from_outside > 0 {
            let load = (resource, step.from_outside, unit_price);
            orders::sell_from_outside(unit, plan.owner, city, load, true).await?;
        }
        if step.quantity > 0 {
            wishes.push(Wish { side, resource, quantity: step.quantity, unit_price });
        }
        if step.state != case.was {
            resources.push(i16::from(resource));
            states.push(step.state as i16);
        }
    }
    orders::place_by_rules(unit, city, &wishes).await?;
    if !resources.is_empty() {
        let sql = "update trade_rules r set state = u.state from unnest($2::smallint[], $3::smallint[]) as u (resource, state)
                   where r.city = $1 and r.resource = u.resource";
        unit.db().execute(&unit.prepare(sql).await?, &[&city, &resources, &states]).await?;
    }
    let updates = plan.updates();
    let is_known = |update: &RuleUpdate| {
        let has_changed =
            matches!(update, RuleUpdate::Rule(status) if resources.contains(&status.rule.resource.into()));
        !has_changed && shown.contains(update)
    };
    for update in updates.iter().filter(|update| !is_known(update)) {
        unit.publish_to(plan.owner, WorldUpdate::TradeRules(*update));
    }
    Ok(updates)
}

#[cfg(test)]
mod tests {
    use super::*;
    use RuleState::*;

    const TIMBER: Resource = 7;

    fn case(side: Side, unit_price: i32, amount: i32) -> Case {
        Case {
            rule: TradeRule { resource: TIMBER, side, unit_price, amount },
            was: New,
            loads: 0,
            denarii: 0,
            leaving: 0,
            outside: 0,
            coming: 0,
            by_hand: 0,
            lot: None,
            is_asking: false,
            wanted: 0,
        }
    }

    fn with_lot(case: Case, remaining: i32) -> Case {
        let TradeRule { resource, side, unit_price, .. } = case.rule;
        Case { lot: Some(Order { id: 1, city: 1, side, resource, remaining, unit_price }), ..case }
    }

    const RICH: Purse = Purse { money: 1_000_000, budget: 1_000_000 };

    /// State, what stays of the lot, what is sold from outside and what the city is asked for.
    fn step(case: &Case, stored: i32, mut purse: Purse) -> (RuleState, i32, i32, i32) {
        let Step { state, lot, from_outside, quantity } = decide(case, stored, &mut purse);
        (state, lot, from_outside, quantity)
    }

    #[test]
    fn it_sells_what_is_above_what_it_keeps() {
        let rule = case(Side::Sell, 60, 10);
        assert_eq!(step(&rule, 10, RICH), (Satisfied, 0, 0, 0));
        assert_eq!(step(&rule, 13, RICH), (Waiting, 0, 0, 3));
        // nobody wants it, so only a lot leaves
        assert_eq!(step(&rule, 500, RICH), (Waiting, 0, 0, 10));
        assert_eq!(step(&with_lot(rule.clone(), 10), 500, RICH), (Waiting, 10, 0, 0));
        assert_eq!(step(&with_lot(rule.clone(), 4), 500, RICH), (Waiting, 4, 0, 6));
        // those who want it get it, and a lot more waits for the next one
        let wanted = Case { wanted: 32, ..rule.clone() };
        assert_eq!(step(&wanted, 500, RICH), (Trading, 0, 0, 42));
        assert_eq!(step(&wanted, 25, RICH), (Trading, 0, 0, 15));
        assert_eq!(step(&wanted, 10, RICH), (Satisfied, 0, 0, 0));
        assert_eq!(step(&Case { wanted: 5000, ..rule.clone() }, 5000, RICH), (Trading, 0, 0, 200));
        // what has been asked for is as good as gone
        assert_eq!(step(&Case { leaving: 12, ..wanted.clone() }, 25, RICH), (Trading, 0, 0, 3));
        assert_eq!(step(&Case { is_asking: true, ..wanted }, 500, RICH), (Trading, 0, 0, 0));
    }

    #[test]
    fn what_it_keeps_comes_back_from_the_market() {
        let rule = with_lot(case(Side::Sell, 60, 10), 8);
        assert_eq!(step(&rule, 10, RICH), (Waiting, 8, 0, 0));
        assert_eq!(step(&rule, 7, RICH), (Satisfied, 5, 0, 0));
        assert_eq!(step(&rule, 0, RICH), (Satisfied, 0, 0, 0));
    }

    #[test]
    fn what_waits_outside_is_sold_first() {
        let rule = Case { outside: 20, ..case(Side::Sell, 60, 10) };
        // nobody wants it now: it would be safe in the market
        assert_eq!(step(&rule, 0, RICH), (Satisfied, 0, 0, 0));
        let wanted = Case { wanted: 15, ..rule };
        assert_eq!(step(&wanted, 0, RICH), (Trading, 0, 10, 0));
        assert_eq!(step(&wanted, 100, RICH), (Trading, 0, 15, 10));
        assert_eq!(step(&Case { wanted: 30, ..wanted }, 100, RICH), (Trading, 0, 20, 20));
    }

    #[test]
    fn it_buys_up_to_what_it_wants() {
        let rule = case(Side::Buy, 60, 40);
        assert_eq!(step(&rule, 40, RICH), (Satisfied, 0, 0, 0));
        assert_eq!(step(&rule, 35, RICH), (Waiting, 0, 0, 5));
        assert_eq!(step(&rule, 0, RICH), (Waiting, 0, 0, 10));
        let sold = Case { wanted: 25, ..rule.clone() };
        assert_eq!(step(&sold, 0, RICH), (Trading, 0, 0, 35));
        assert_eq!(step(&sold, 30, RICH), (Trading, 0, 0, 10));
        // everything that is already his counts
        let busy = Case { coming: 12, by_hand: 8, leaving: 5, ..sold.clone() };
        assert_eq!(step(&busy, 20, RICH), (Trading, 0, 0, 5));
        assert_eq!(step(&with_lot(busy, 4), 20, RICH), (Trading, 4, 0, 1));
        // what does not fit is a reason not to buy more
        assert_eq!(step(&with_lot(Case { outside: 1, coming: 1, ..sold }, 4), 0, RICH), (NoRoom, 0, 0, 0));
    }

    #[test]
    fn it_does_not_buy_more_than_it_wants() {
        let rule = with_lot(case(Side::Buy, 60, 40), 10);
        assert_eq!(step(&rule, 30, RICH), (Waiting, 10, 0, 0));
        assert_eq!(step(&rule, 36, RICH), (Waiting, 4, 0, 0));
        assert_eq!(step(&rule, 50, RICH), (Satisfied, 0, 0, 0));
    }

    #[test]
    fn it_spends_what_it_may() {
        let rule = Case { wanted: 100, ..case(Side::Buy, 60, 40) };
        let with = |money, budget| step(&rule, 0, Purse { money, budget });
        assert_eq!(with(2400, 2400), (Trading, 0, 0, 40));
        assert_eq!(with(700, 10_000), (Trading, 0, 0, 11));
        assert_eq!(with(10_000, 700), (Trading, 0, 0, 11));
        assert_eq!(with(59, 10_000), (NoMoney, 0, 0, 0));
        assert_eq!(with(-3000, -3000), (NoMoney, 0, 0, 0));
        assert_eq!(with(10_000, 59), (NoBudget, 0, 0, 0));
        // both of them share it, the first one first
        let mut purse = Purse { money: 3000, budget: 10_000 };
        let quantities = [0; 3].map(|_| decide(&rule, 0, &mut purse).quantity);
        assert_eq!((quantities, purse.money, purse.budget), ([40, 10, 0], 0, 7000));
        // its lot goes on waiting, and that costs nothing more
        assert_eq!(step(&with_lot(case(Side::Buy, 60, 40), 10), 0, Purse { money: 0, budget: 0 }), (Waiting, 10, 0, 0));
    }
}
