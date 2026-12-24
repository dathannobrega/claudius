//! Whether the books are right. Nothing here changes anything.

use super::ledger::Account;
use anyhow::Result;
use claudius_protocol::{Millis, Resource};
use std::collections::BTreeMap;
use tokio_postgres::{Client, IsolationLevel};

/// What [`audit`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Audit {
    /// Empty if everything is right.
    pub problems: Vec<String>,
    /// For each commodity (0 is denarii), what the empire holds: escrow, market and transit.
    pub held: BTreeMap<Resource, i64>,
    /// For each commodity, what Rome has brought into the empire, minus what it took out.
    pub from_rome: BTreeMap<Resource, i64>,
    /// Questions that a city has not answered, and since when the oldest one waits. A city that is asleep or besieged does
    /// not answer, but if it is awake and there is something old here, an input was lost: see `journal.quarantined`.
    pub waiting: i64,
    pub oldest: Option<Millis>,
}

/// Every query returns one line of text for each problem.
const CHECKS: &[(&str, &str)] = &[
    (
        "the accounts of a commodity do not add up to 0",
        "select format('commodity %s: %s', commodity, sum(balance)) from ledger_accounts
         group by commodity having sum(balance) <> 0",
    ),
    (
        "a balance is not the sum of its entries",
        "with sides as (
             select from_kind as kind, from_city as city, commodity, -amount as amount from ledger_entries
             union all select to_kind, to_city, commodity, amount from ledger_entries),
         sums as (select kind, city, commodity, sum(amount) as amount from sides group by 1, 2, 3)
         select format('account %s of %s, commodity %s: %s instead of %s',
                       kind, city, commodity, a.balance, s.amount)
         from ledger_accounts a full join sums s using (kind, city, commodity)
         where a.balance is distinct from s.amount",
    ),
    (
        "somebody gave what they did not have",
        "select format('account %s of %s, commodity %s: %s', kind, city, commodity, balance)
         from ledger_accounts where balance < 0 and kind not in (0, 1)",
    ),
    (
        "the escrow of a city is not what its buy orders need",
        "with needed as (
             select city, sum(remaining::bigint * unit_price) as amount from orders
             where is_open and not is_sell group by city),
         held as (select city, balance from ledger_accounts where kind = 2 and balance <> 0)
         select format('city %s: %s instead of %s', city, balance, amount)
         from held full join needed using (city) where balance is distinct from amount",
    ),
    (
        "the market does not hold what the sell orders offer",
        "with offered as (
             select city, resource as commodity, sum(remaining) as amount from orders
             where is_open and is_sell group by 1, 2),
         held as (select city, commodity, balance from ledger_accounts where kind = 3 and balance <> 0)
         select format('city %s, commodity %s: %s instead of %s', city, commodity, balance, amount)
         from held full join offered using (city, commodity) where balance is distinct from amount",
    ),
    (
        "what is in transit is not what travels, waits at the gates or was gathered",
        "with goods as (
             select destination as city, resource as commodity, quantity from shipments
             union all select collector, resource, loads from tributes where loads > 0),
         expected as (select city, commodity, sum(quantity) as amount from goods group by 1, 2),
         held as (select city, commodity, balance from ledger_accounts where kind = 4 and balance <> 0)
         select format('city %s, commodity %s: %s instead of %s', city, commodity, balance, amount)
         from held full join expected using (city, commodity) where balance is distinct from amount",
    ),
    (
        "an order waits for an answer that nobody was asked for, or the other way around",
        "with waiting as (select id from orders where not is_open),
              asked as (select subject as id from crossings where purpose = 0)
         select format('order %s: %s waiting, %s asked', id, count(w.id), count(a.id))
         from waiting w full join asked a using (id) group by id having count(w.id) <> 1 or count(a.id) <> 1",
    ),
    (
        "an order was placed by a rule that does not say so, or that rests",
        "select format('order %s of the city %s: resource %s for %s', o.id, o.city, o.resource, o.unit_price)
         from orders o left join trade_rules r on (r.city, r.resource, r.is_sell, r.unit_price)
                                                = (o.city, o.resource, o.is_sell, o.unit_price)
         left join trade_rule_limits l on l.city = o.city
         where o.by_rule and not o.is_cancelled and (r.city is null or l.is_paused)",
    ),
    (
        "a rule has more than one lot in the market, or asks twice at once",
        "select format('city %s, resource %s: %s times', city, resource, count(*)) from orders
         where by_rule and not is_cancelled group by city, resource, is_open having count(*) > 1",
    ),
    (
        "a trade with Rome waits for an answer that nobody was asked for, or the other way around",
        "with waiting as (select id from rome_trades), asked as (select subject as id from crossings where purpose = 1)
         select format('trade %s: %s waiting, %s asked', id, count(w.id), count(a.id))
         from waiting w full join asked a using (id) group by id having count(w.id) <> 1 or count(a.id) <> 1",
    ),
    (
        "a gift waits for an answer that nobody was asked for, or the other way around",
        "with waiting as (select id from gifts where not has_left),
              asked as (select subject as id from crossings where purpose = 4)
         select format('gift %s: %s waiting, %s asked', id, count(w.id), count(a.id))
         from waiting w full join asked a using (id) group by id having count(w.id) <> 1 or count(a.id) <> 1",
    ),
    (
        "a gift for the great work waits for an answer that nobody was asked for, or the other way around",
        "with waiting as (select id from work_gifts where not has_arrived),
              asked as (select subject as id from crossings where purpose = 5)
         select format('gift %s: %s waiting, %s asked', id, count(w.id), count(a.id))
         from waiting w full join asked a using (id) group by id having count(w.id) <> 1 or count(a.id) <> 1",
    ),
    (
        "the great work got something else than what the ledger says",
        "with entries as (select substr(operation, 6)::bigint as id, from_city as city, commodity, amount
                          from ledger_entries where operation like 'work %')
         select format('gift %s: %s of %s from the city %s, instead of %s of %s from %s', id, e.amount, e.commodity,
                       e.city, g.quantity, g.resource, g.city)
         from (select * from work_gifts where has_arrived) g full join entries e using (id)
         where (g.quantity, g.resource, g.city) is distinct from (e.amount, e.commodity, e.city)",
    ),
    (
        "a stage of the great work has not what the governors gave to it",
        "with gifts as (select season, stage, resource, sum(quantity) as amount,
                               sum(quantity) filter (where has_arrived) as arrived from work_gifts group by 1, 2, 3)
         select format('season %s, stage %s, resource %s: %s of %s, the gifts are %s and %s', season, stage, resource,
                       n.given, n.asked, g.arrived, g.amount)
         from work_needs n left join gifts g using (season, stage, resource)
         where n.given <> coalesce(g.arrived, 0) or coalesce(g.amount, 0) > n.asked",
    ),
    (
        "a stage of the great work is ready and something is missing, or the other way around",
        "select format('season %s, stage %s', season, stage) from work_stages s
         where (s.finished is not null) <> not exists (select 1 from work_needs n
             where n.season = s.season and n.stage = s.stage and n.given < n.asked)
             and not exists (select 1 from works w where w.season = s.season and w.stage = s.stage and w.closed is not null)",
    ),
    (
        "goods at the gates that the city was not asked to take, or the other way around",
        "with goods as (select destination as city, resource, sum(quantity) as amount from shipments
                        where at_gates group by 1, 2),
              asked as (select city, resource, sum(amount) as amount, count(*) as times from crossings
                        where purpose = 2 group by 1, 2)
         select format('city %s, resource %s: %s at the gates, %s asked, next try %s', city, resource,
                       goods.amount, asked.amount, gates.next_try)
         from goods full join gates using (city, resource) full join asked using (city, resource)
         where goods.amount is null or gates.city is null or coalesce(asked.times, 0) > 1
             or asked.amount > goods.amount or (gates.next_try is null) <> (asked.times is not null)",
    ),
    (
        "more goods are outside of a city than those that wait for it",
        "with waiting as (select destination as city, resource, sum(quantity) as amount from shipments
                          where at_gates group by 1, 2)
         select format('city %s, resource %s: %s of %s', city, resource, told, coalesce(amount, 0))
         from gates left join waiting using (city, resource) where told < 0 or told > coalesce(amount, 0)",
    ),
    (
        "two cities agree on a price, no blockade is between them, and they did not trade",
        "with ports as (select c.id as city, s.coastal, b.id as blockade from cities c join slots s on s.id = c.slot
                        left join blockades b on b.port = c.id and b.finished is null)
         select format('resource %s: order %s buys at %s, order %s sells at %s', s.resource, b.id, b.unit_price,
                       s.id, s.unit_price)
         from orders s join orders b on b.resource = s.resource and b.unit_price >= s.unit_price and b.city <> s.city
         join ports seller on seller.city = s.city join ports buyer on buyer.city = b.city
         where s.is_open and s.is_sell and b.is_open and not b.is_sell
             and not (seller.coastal and buyer.coastal and (seller.blockade is not null or buyer.blockade is not null))
         limit 20",
    ),
    (
        "goods are held by a blockade that is over, or that is somewhere else, or for ever",
        "select format('shipment %s held by %s in the port %s until %s, from %s to %s, arrives at %s, needs %s',
                       s.id, b.id, b.port, b.ends, s.origin, s.destination, s.arrives, s.way_left)
         from shipments s join blockades b on b.id = s.held_by
         where b.finished is not null or not s.by_sea or s.arrives <> b.ends + s.way_left
             or b.port is distinct from case when s.way_left > 0 then s.origin else s.destination end",
    ),
    (
        "a fleet has not taken what the ledger says",
        "with taken as (
             select split_part(operation, ' ', 2)::bigint as id, sum(amount) as amount from ledger_entries
             where operation like 'blockade %' group by 1)
         select format('blockade %s: %s instead of %s', id, b.captured, t.amount)
         from (select * from blockades where captured > 0) b full join taken t using (id)
         where b.captured is distinct from t.amount",
    ),
    (
        "a fleet has taken goods that were not for the port, or somebody else has them",
        "select format('%s: from the city %s to the city %s, instead of %s and %s', e.operation, e.from_city, e.to_city,
                       b.port, b.origin)
         from ledger_entries e join blockades b on b.id = split_part(e.operation, ' ', 2)::bigint
         where e.operation like 'blockade %' and (e.from_city, e.to_city) is distinct from (b.port, b.origin)",
    ),
    (
        "a fleet has paid twice, or nobody knows it",
        "with paid as (select substr(operation, 7)::bigint as march from ledger_entries where operation like 'fleet %'
                       union all select subject from crossings where purpose = 3)
         select format('march %s: %s times', march, count(*)) from paid p left join marches m on m.id = p.march
         group by march having count(*) > 1 or count(m.id) = 0 or bool_or(m.mission = 0)",
    ),
    (
        "Rome has not paid what it says for a request, or nobody asked for it",
        "with paid as (
             select substr(operation, 9)::bigint as id, to_city as city, sum(amount) as amount from ledger_entries
             where operation like 'request %' group by 1, 2)
         select format('request %s of the city %s: %s instead of %s', id, city, p.amount, r.paid)
         from (select id, city, paid from goal_requests where paid > 0) r full join paid p using (id, city)
         where r.paid is distinct from p.amount",
    ),
    (
        "the quota of Rome is not what the cities used",
        "with used as (select resource, sum(bought) as bought, sum(sold) as sold from rome_used group by 1)
         select format('resource %s: bought %s and sold %s, the cities %s and %s', resource, q.bought, q.sold,
                       u.bought, u.sold)
         from rome_quotas q full join used u using (resource)
         where coalesce(u.bought, 0) is distinct from q.bought or coalesce(u.sold, 0) is distinct from q.sold",
    ),
];

/// Looks at the whole ledger and compares it with the orders, the shipments and the tributes. The empire can go on
/// meanwhile, but reading a long journal takes time: not to be used all the time.
pub async fn audit(client: &mut Client) -> Result<Audit> {
    let tx = client.build_transaction().isolation_level(IsolationLevel::RepeatableRead).read_only(true).start().await?;
    // the journal of years is longer than any other query of the server
    tx.batch_execute("set local statement_timeout = '10min'").await?;
    let mut audit = Audit::default();
    for (problem, sql) in CHECKS {
        for row in tx.query(*sql, &[]).await? {
            audit.problems.push(format!("{problem}: {}", row.get::<_, &str>(0)));
        }
    }
    let (rome, _) = Account::Rome.key();
    let sql = "select commodity, coalesce(sum(balance) filter (where kind > 1), 0)::bigint,
                   coalesce(-sum(balance) filter (where kind = $1), 0)::bigint
               from ledger_accounts group by commodity";
    for row in tx.query(sql, &[&rome]).await? {
        let commodity = row.get::<_, i16>(0) as Resource;
        audit.held.insert(commodity, row.get(1));
        audit.from_rome.insert(commodity, row.get(2));
    }
    let row = tx.query_one("select count(*), min(at) from crossings", &[]).await?;
    (audit.waiting, audit.oldest) = (row.get(0), row.get(1));
    Ok(audit)
}
