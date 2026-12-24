//! Market, ledger, shipments and trade with Rome. See "Money and goods" in docs/online/ARCHITECTURE.md.
//!
//! What a player asks for begins with something that leaves the city, and nothing else happens until the city answers. All
//! the state is in the tables of `migrations/0002_economy.sql`, and every change of it is one [`Unit`].

mod audit;
mod blockades;
mod config;
mod crossing;
mod gifts;
mod goods;
mod ledger;
mod offers;
mod orders;
mod outside;
mod rome;
mod rules;
mod shipments;
#[cfg(test)]
mod tests;
mod tribute;

use crate::empire::{Delivery, Unit};
use crate::works;
use anyhow::{bail, Context, Result};
use claudius_protocol::kinds::*;
use claudius_protocol::{
    ref_from_args, AccountId, BattleId, BlockadeId, CityId, ClientMessage, MarchId, Millis, ReplyValue, RequestError,
    RequestId, Resource, SimEvent, SocietyUpdate, WorldUpdate,
};
use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;
use tokio_postgres::Row;

pub use audit::{audit, Audit};
pub use config::{EconomyConfig, OutsideConfig, Quota, RomeConfig, RulesConfig, TributeConfig};
pub use goods::{part, worth as goods_worth, Good, DENARII, GOODS};
pub use offers::{offer, withdraw as withdraw_offers, Offer};
pub use rules::{follow as follow_rules, is_idle as are_rules_idle, question as rules_question, Stock};
pub use shipments::{distance, travel_time};

/// The most that the simulation moves at once, `MAX_AMOUNT` in `src/online/economy.c`.
const MAX_AMOUNT: i32 = 1_000_000;

static CONFIG: OnceLock<EconomyConfig> = OnceLock::new();

/// Called once by the server, before anything else. The defaults apply if it never is.
pub fn configure(config: EconomyConfig) {
    let _ = CONFIG.set(config);
}

pub fn config() -> &'static EconomyConfig {
    CONFIG.get_or_init(EconomyConfig::default)
}

/// `PlaceOrder`, `CancelOrder`, `TradeWithRome` and `TradeRules`. On a refusal the caller drops the unit.
pub async fn handle_request(
    unit: &mut Unit,
    account: AccountId,
    request: &ClientMessage,
) -> Result<Result<ReplyValue, RequestError>> {
    match *request {
        ClientMessage::PlaceOrder { city, side, resource, quantity, unit_price, .. } => {
            orders::place(unit, account, city, side, resource, quantity, unit_price).await
        }
        ClientMessage::CancelOrder { order, .. } => orders::cancel(unit, account, order).await,
        ClientMessage::TradeWithRome { city, side, resource, quantity, .. } => {
            rome::trade(unit, account, city, side, resource, quantity).await
        }
        ClientMessage::TradeRules { what, .. } => rules::handle_request(unit, account, what).await,
        _ => Ok(Err(RequestError::Invalid)),
    }
}

/// Whether this player may send something through the gates of the city now.
pub async fn governed(unit: &Unit, account: AccountId, city: CityId) -> Result<Result<(), RequestError>> {
    let statement = unit.prepare("select owner, battle is not null from cities where id = $1").await?;
    Ok(match unit.db().query_opt(&statement, &[&city]).await? {
        None => Err(RequestError::NotFound),
        Some(row) if row.get::<_, AccountId>(0) != account => Err(RequestError::NotYours),
        Some(row) if row.get(1) => Err(RequestError::Besieged),
        Some(_) => Ok(()),
    })
}

/// Events 0x100..0x200 of a city. Called once per event, in the same unit that marks it as seen. Nevertheless, an event
/// that comes again changes nothing.
pub async fn on_event(unit: &mut Unit, city: CityId, event: &SimEvent) -> Result<()> {
    let (reference, done) = match (event.kind, &event.args[..]) {
        (EVT_TREASURY_DEBITED, &[low, high, _, taken]) => (ref_from_args(low, high), taken),
        (EVT_EXPORTED | EVT_IMPORTED, &[low, high, _, _, moved]) => (ref_from_args(low, high), moved),
        (EVT_TRIBUTE, _) => return tribute::on_loads(unit, city, event).await,
        _ => bail!("an event that nobody understands: {event:?}"),
    };
    let Some(asked) = crossing::answered(unit, city, reference).await? else {
        tracing::warn!(city, ?event, "nobody waits for this answer");
        return Ok(());
    };
    anyhow::ensure!((0..=asked.amount).contains(&done), "{done} of {} in {event:?}", asked.amount);
    match asked.purpose {
        crossing::Purpose::Gates => {
            shipments::on_answer(unit, reference, city, asked.resource, asked.amount, done).await
        }
        crossing::Purpose::Order(id) => orders::on_answer(unit, id, asked.amount, done).await,
        crossing::Purpose::Rome(id) => rome::on_answer(unit, id, asked.amount, done).await,
        crossing::Purpose::Fleet(march) => blockades::on_paid(unit, march, city, asked.amount, done).await,
        crossing::Purpose::Gift(id) => gifts::on_answer(unit, id, done).await,
        crossing::Purpose::Work(gift) => build(unit, gift, asked.resource, done, ledger::Account::City(city)).await,
    }
}

/// Rome builds with it, and nobody sees it again.
async fn build(unit: &mut Unit, gift: i64, resource: Resource, amount: i32, from: ledger::Account) -> Result<()> {
    let posting = ledger::Posting::new(format!("work {gift}"));
    ledger::post(unit, &[posting.with(resource, amount.into(), from, ledger::Account::Rome)]).await?;
    works::on_answer(unit, gift, amount).await
}

/// Gives loads that wait outside of a city to the great work, all of `amount`: see [`take_from_outside`].
pub async fn build_from_outside(
    unit: &mut Unit,
    city: CityId,
    gift: i64,
    resource: Resource,
    amount: i32,
) -> Result<()> {
    build(unit, gift, resource, amount, ledger::Account::Transit(city)).await
}

/// Up to so many loads that wait outside of the city. The caller has to give all of them to somebody.
pub async fn take_from_outside(unit: &mut Unit, city: CityId, resource: Resource, most: i32) -> Result<i32> {
    outside::take(unit, city, resource, most).await
}

/// Called about once per second.
pub async fn on_timer(unit: &mut Unit) -> Result<()> {
    let sql = "select exists (select 1 from shipments where not at_gates and arrives <= $1),
                   exists (select 1 from gates where next_try <= $1),
                   exists (select 1 from tributes where ended is null and until <= $1),
                   exists (select 1 from tributes where convoy_at <= $1),
                   exists (select 1 from orders where is_open and expires <= $1),
                   not exists (select 1 from rome_quotas where renews > $1),
                   exists (select 1 from gifts where has_left and day < $1 / 86400000),
                   exists (select 1 from gates where told > 0 and counted <= $1 - 60000),
                   exists (select 1 from trade_rule_deals where at <= $1 - 2 * 3600000)";
    let row = unit.db().query_one(&unit.prepare(sql).await?, &[&unit.now()]).await?;
    if row.get(0) {
        shipments::arrive(unit).await?;
    }
    if row.get(1) {
        shipments::ask(unit).await?;
    }
    if row.get(2) {
        tribute::end_old(unit).await?;
    }
    if row.get(3) {
        tribute::send_convoys(unit).await?;
    }
    if row.get(4) {
        orders::expire(unit).await?;
    }
    if row.get(5) {
        rome::renew(unit).await?;
    }
    if row.get(6) {
        gifts::delete_old(unit).await?;
    }
    if row.get(7) {
        outside::count(unit).await?;
    }
    if row.get(8) {
        rules::forget(unit).await?;
    }
    Ok(())
}

/// A month went by in the life of a city.
pub async fn on_month(unit: &mut Unit, city: CityId) -> Result<()> {
    tribute::on_month(unit, city).await
}

/// Everything about the economy that this player may see, sent when connecting. The same as receiving every update since
/// the beginning.
pub async fn snapshot(unit: &Unit, account: AccountId) -> Result<Vec<WorldUpdate>> {
    let mut updates = orders::snapshot(unit, account).await?;
    updates.extend(rome::snapshot(unit, account).await?);
    updates.extend(shipments::snapshot(unit, account).await?);
    updates.extend(tribute::snapshot(unit).await?);
    updates.extend(outside::snapshot(unit, account).await?);
    updates.extend(rules::snapshot(unit, account).await?);
    Ok(updates)
}

/// `from` lost a siege against `to`, that wanted this resource: a part of what its land gives of it goes to `to` for some
/// years of `from`. To be called in the unit that ends the siege. Whoever collected it before does not any more.
pub async fn start_tribute(unit: &mut Unit, from: CityId, to: CityId, resource: Resource) -> Result<()> {
    tribute::start(unit, from, to, resource).await
}

/// A food or a raw material. Only about these there can be a war.
pub fn is_from_land(resource: Resource) -> bool {
    goods::find(resource).is_some_and(|good| good.from_land)
}

/// `from` frees itself from everything that it pays to `to`.
pub async fn end_tributes(unit: &mut Unit, from: CityId, to: CityId) -> Result<()> {
    tribute::end_all(unit, from, to).await
}

/// What a battle has already taken from the warehouses and the treasury of `from` goes to `to`. To be called once, when
/// the battle is finished: the goods leave then and travel as any other shipment. The denarii arrive at once.
pub async fn deliver_loot(
    unit: &mut Unit,
    from: CityId,
    to: CityId,
    goods: &[(Resource, i32)],
    denarii: i32,
) -> Result<()> {
    shipments::deliver_loot(unit, from, to, goods, denarii).await
}

/// Whatever did not fit in `from` when it lost a siege is lost, and so is what it offered for more than Rome asks: that is no
/// offer, but another place to keep goods. So many soldiers of `to` carry a part home, and only `percent` of that if to win was
/// no merit. To be called once, before [`plunder`].
pub async fn sack(
    unit: &mut Unit,
    battle: BattleId,
    from: CityId,
    to: CityId,
    soldiers: i32,
    percent: i32,
) -> Result<()> {
    outside::sack(unit, battle, from, to, soldiers, percent).await
}

/// The winner of a siege also takes a share of what the loser has in the market, or it would be the place to hide everything
/// from [`deliver_loot`]. To be called next to it, with the same percentages. What the loser has not handed over yet for an
/// order, or was not asked to take in yet, stays his.
pub async fn plunder(
    unit: &mut Unit,
    from: CityId,
    to: CityId,
    goods_percent: i32,
    denarii_percent: i32,
) -> Result<()> {
    orders::plunder(unit, from, to, goods_percent, denarii_percent).await
}

/// `SendGoods`: loads for the city of somebody else, for nothing. The caller drops the unit on a refusal.
pub async fn send_gift(
    unit: &mut Unit,
    account: AccountId,
    from: CityId,
    to: CityId,
    resource: Resource,
    quantity: i32,
) -> Result<Result<(), RequestError>> {
    gifts::send(unit, account, from, to, resource, quantity).await
}

/// What a player has sent for nothing today.
pub async fn gifts_sent(unit: &Unit, account: AccountId) -> Result<SocietyUpdate> {
    gifts::sent(unit, account).await
}

/// Asks a city for the denarii that the ships of a fleet cost. If it does not have them [`crate::war::on_unpaid`] hears it.
pub async fn charge_fleet(unit: &Unit, city: CityId, march: MarchId, denarii: i32) -> Result<()> {
    blockades::charge(unit, city, march, denarii).await
}

/// Rome pays a city for one of the requests of [`crate::goals`]. Paying twice for the same one is an error.
pub async fn reward(unit: &Unit, city: CityId, request: RequestId, denarii: i32) -> Result<()> {
    let posting = ledger::Posting::new(format!("request {request}"));
    let posting = posting.with(goods::DENARII, denarii.into(), ledger::Account::Rome, ledger::Account::City(city));
    ledger::post(unit, &[posting]).await?;
    let credits: Vec<_> = crossing::Crossing::credits(city, denarii.into()).collect();
    crossing::send(unit, &credits, Delivery::WhenAwake).await
}

/// Asks a city for loads, or for denarii, for the great work. What it gives [`crate::works::on_answer`] hears.
pub async fn ask_for_work(unit: &Unit, city: CityId, gift: i64, resource: Resource, amount: i32) -> Result<()> {
    let purpose = crossing::Purpose::Work(gift);
    let what = match resource {
        DENARII => crossing::Move::Debit(purpose),
        _ => crossing::Move::Export(purpose, resource),
    };
    crossing::send(unit, &[crossing::Crossing { city, what, amount }], Delivery::WakeUp).await
}

/// What a city can be asked for at once.
pub fn largest_gift(resource: Resource) -> i32 {
    if resource == DENARII {
        MAX_AMOUNT
    } else {
        config().max_quantity
    }
}

/// What the traders of the original game ask for a load. `None` if it cannot be traded.
pub fn price(resource: Resource) -> Option<i32> {
    goods::find(resource).map(|good| good.price)
}

/// This blockade is over, and its row says so: the goods that it held go on, and the orders of the city meet those of the
/// other coasts. Returns the players whose goods were held.
pub async fn reopen_port(unit: &mut Unit, blockade: BlockadeId, port: CityId) -> Result<BTreeSet<AccountId>> {
    let owners = blockades::release(unit, blockade).await?;
    orders::reopen(unit, port).await?;
    Ok(owners)
}

/// What the economy needs to know about a city, or about Rome.
#[derive(Clone, Copy, Debug)]
struct Place {
    owner: AccountId,
    position: (i16, i16),
    is_coastal: bool,
    /// The server governs it.
    is_neighbour: bool,
    closed: Option<Closed>,
    /// Less time for the goods of its governor, in percent, by land and by sea. See [`crate::works`].
    faster: [i32; 2],
}

/// The fleet in front of a port.
#[derive(Clone, Copy, Debug)]
struct Closed {
    blockade: BlockadeId,
    owner: AccountId,
    ends: Millis,
}

type Places = HashMap<CityId, Place>;

/// Those that do not exist are missing in the answer.
async fn places(unit: &Unit, cities: &[CityId]) -> Result<Places> {
    if cities.is_empty() {
        return Ok(Places::new());
    }
    let sql = format!(
        "select c.id, c.owner, s.x, s.y, s.coastal, b.id, b.owner, b.ends, {}, c.neighbour > 0
         from cities c join slots s on s.id = c.slot
         left join blockades b on b.port = c.id and b.finished is null
         where c.id = any($1)",
        works::faster("$2")
    );
    let rows = unit.db().query(&unit.prepare(&sql).await?, &[&cities, &unit.now()]).await?;
    let closed =
        |row: &Row| Some(Closed { blockade: row.get::<_, Option<_>>(5)?, owner: row.get(6), ends: row.get(7) });
    let place = |row: &Row| Place {
        owner: row.get(1),
        position: (row.get(2), row.get(3)),
        is_coastal: row.get(4),
        is_neighbour: row.get(10),
        closed: closed(row),
        faster: [row.get(8), row.get(9)],
    };
    Ok(rows.iter().map(|row| (row.get(0), place(row))).collect())
}

/// Rome has its harbour in Ostia.
fn place_of(rome: &RomeConfig) -> Place {
    Place { owner: 0, position: (rome.x, rome.y), is_coastal: true, is_neighbour: false, closed: None, faster: [0; 2] }
}

fn resource_of(row: &Row, column: usize) -> Result<Resource> {
    Resource::try_from(row.get::<_, i16>(column)).context("a resource that does not exist")
}
