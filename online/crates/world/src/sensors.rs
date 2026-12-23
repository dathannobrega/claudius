//! What is remembered only to know how the game goes, and the report about it: `claudius-world sensors`.
//!
//! No rule reads these tables (`migrations/0012_sensors.sql`), and the simulation knows nothing about them. The ledger, the requests
//! and the works remember the rest by themselves. See "Sensors" in docs/online/ARCHITECTURE.md.

use crate::economy::GOODS;
use crate::empire::Unit;
use anyhow::Result;
use claudius_protocol::{kinds, CityId, SimInput, TICKS_PER_SECOND};
use std::collections::BTreeMap;
use tokio_postgres::{Client, IsolationLevel};

const DAY: i64 = 86_400_000;

/// With this in the treasury, or less, nothing can be built: `city_finance_out_of_money()` in the engine.
const STUCK: i32 = -5000;

/// With fewer people than this who pay, in percent, nobody collects the taxes: `debt.c` in the engine.
const UNTAXED: i32 = 10;

/// What a city says at the end of a month.
#[derive(Clone, Copy, Debug)]
pub struct Month {
    pub population: i32,
    pub treasury: i32,
    pub culture: i32,
    pub prosperity: i32,
    pub unemployment: i32,
    pub food_months: i32,
    pub wages: i32,
    pub legions: i32,
    pub tax_rate: i32,
    /// Percent of the people whom the collectors reach.
    pub taxed: i32,
    pub happiness: i32,
    /// What is left to pay of the agreement with Rome.
    pub owed: i32,
}

const ON_MONTH: &str = "with told as (
        update cities set population = $3, treasury = $4 where id = $1 and neighbour = 0
        returning id, governor_present::integer as here)
    insert into city_days as d (city, day, months, months_away, months_in_debt, months_stuck, months_hungry,
        months_untaxed, first_population, first_treasury, lowest_treasury, population, treasury, culture, prosperity,
        unemployment, food_months, wages, legions, tax_rate, taxed, happiness, owed)
    select id, $2, here, 1 - here, here * ($4 < 0)::integer, here * ($4 <= $15)::integer,
        here * ($8 <= 0)::integer, here * ($11 > 0 and $12::integer < $16)::integer, $3, $4, $4, $3, $4, $5, $6, $7, $8, $9, $10,
        $11, $12, $13, $14
    from told
    on conflict (city, day) do update set
        months = d.months + excluded.months,
        months_away = d.months_away + excluded.months_away,
        months_in_debt = d.months_in_debt + excluded.months_in_debt,
        months_stuck = d.months_stuck + excluded.months_stuck,
        months_hungry = d.months_hungry + excluded.months_hungry,
        months_untaxed = d.months_untaxed + excluded.months_untaxed,
        lowest_treasury = least(d.lowest_treasury, excluded.lowest_treasury),
        population = excluded.population, treasury = excluded.treasury, culture = excluded.culture,
        prosperity = excluded.prosperity, unemployment = excluded.unemployment,
        food_months = excluded.food_months, wages = excluded.wages, legions = excluded.legions,
        tax_rate = excluded.tax_rate, taxed = excluded.taxed, happiness = excluded.happiness, owed = excluded.owed";

/// Keeps it in the row of the city too: this happens more than anything else, and one question is better than two.
/// `false` for a city that the server governs, where nothing changes.
pub async fn on_month(unit: &Unit, city: CityId, month: &Month) -> Result<bool> {
    let day = (unit.now() / DAY) as i32;
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 16] = [
        &city,
        &day,
        &month.population,
        &month.treasury,
        &month.culture,
        &month.prosperity,
        &month.unemployment,
        &month.food_months,
        &month.wages,
        &month.legions,
        &month.tax_rate,
        &month.taxed,
        &month.happiness,
        &month.owed,
        &STUCK,
        &UNTAXED,
    ];
    Ok(unit.db().execute(&unit.prepare(ON_MONTH).await?, &args).await? > 0)
}

/// Before [`on_month`] leaves together with other questions: preparing it would let them go first.
pub async fn ready(unit: &Unit) -> Result<()> {
    unit.prepare(ON_MONTH).await?;
    Ok(())
}

/// The governor is in his city from this tick on. He may have been there already, before the server started.
pub async fn on_arrival(db: &Client, city: CityId, tick: i64) -> Result<()> {
    let sql = "insert into visits (city, came, came_tick, came_population, came_treasury)
               select id, (extract(epoch from now()) * 1000)::bigint, $2, population, treasury from cities
               where id = $1 and neighbour = 0
               on conflict (city) where ended is null do nothing";
    db.execute(sql, &[&city, &tick]).await?;
    Ok(())
}

pub async fn on_departure(db: &Client, city: CityId, tick: i64) -> Result<()> {
    let sql = "update visits v set ended = (extract(epoch from now()) * 1000)::bigint, ended_tick = $2,
                   ended_population = c.population, ended_treasury = c.treasury
               from cities c where v.city = $1 and c.id = $1 and v.ended is null";
    db.execute(sql, &[&city, &tick]).await?;
    Ok(())
}

/// How often each command of a player is among these inputs. The empire has its own ones, and they do not count.
pub fn commands<'a>(inputs: impl Iterator<Item = &'a SimInput>) -> (Vec<i32>, Vec<i32>) {
    let mut times: BTreeMap<i32, i32> = BTreeMap::new();
    for input in inputs.filter(|input| input.kind < kinds::SYS_TREASURY_CREDIT) {
        *times.entry(input.kind.into()).or_default() += 1;
    }
    times.into_iter().unzip()
}

/// Comes before every question: when the period begins, and the names of the goods.
const PERIOD: &str =
    "with period as (select $1::bigint as since, ($1::bigint / 86400000)::integer as first_day, $2::bigint as now),
     goods as (select * from unnest($3::smallint[], $4::text[]) as u (id, name)),
     rates as (select 60 * $5::bigint as ticks_per_minute),
     players as (select id, owner, governor_present, governor_left, population, treasury,
                     (extract(epoch from founded_at) * 1000)::bigint as founded from cities where neighbour = 0),
     visited as (select v.* from visits v, period where v.came >= since or v.ended is null or v.ended >= since),
     days as (select d.* from city_days d, period where d.day >= first_day)";

/// Each question goes on after [`PERIOD`], and every row of its answer is a line of text.
const QUESTIONS: &[(&str, &str)] = &[
    (
        "Who comes back?",
        "select format('%s cities of players, %s were visited, %s of them on two days or more',
             (select count(*) from players), count(*), count(*) filter (where days > 1))
         from (select count(distinct came / 86400000) as days from visited group by city) c
         union all
         select format('visits: %s, half of them shorter than %s minutes', count(*),
             round(percentile_cont(0.5) within group (order by (ended_tick - came_tick)::float8 / ticks_per_minute)::numeric))
         from visited, rates where ended is not null having count(*) > 0
         union all
         select format('%s of %s cities founded %s days ago or more saw their governor again after that time', back, old, after)
         from (select after, count(*) as old, count(*) filter (where governor_present
                   or extract(epoch from governor_left) * 1000 >= founded + after * 86400000::bigint) as back
               from players, period, unnest(array[1, 7, 28]) as after
               where founded + after * 86400000::bigint <= now group by after order by after) a",
    ),
    (
        "How do the cities go?",
        ", ends as (select distinct on (city) * from days order by city, day desc),
         starts as (select distinct on (city) city, first_population, first_treasury from days order by city, day),
         sums as (select city, sum(months) as months, sum(months_hungry) as hungry from days group by city)
         select format('city %s: %s months played, %s of them hungry, people %s -> %s, treasury %s -> %s Dn, culture %s, '
                       'prosperity %s, happiness %s, unemployment %s %%, wages %s, legions %s', city, m.months, hungry, starts.first_population,
                       population, starts.first_treasury, treasury, culture, prosperity, happiness, unemployment, wages, legions)
         from ends join starts using (city) join sums m using (city) order by m.months desc, city limit 30",
    ),
    (
        "Who is in debt, and who gets out of it?",
        ", debts as (select city, sum(months) as months, sum(months_in_debt) as in_debt, sum(months_stuck) as stuck,
                        min(lowest_treasury) as lowest from days group by city)
         select format('%s of %s cities were in debt, %s of them could not build, %s are in debt now',
             count(*) filter (where in_debt > 0), count(*), count(*) filter (where stuck > 0),
             count(*) filter (where in_debt > 0 and treasury < 0))
         from debts join players on id = city having count(*) > 0
         union all
         select * from (select format('city %s: %s of %s months in debt, %s without being able to build, at worst %s Dn, now %s Dn%s',
             city, in_debt, months, stuck, lowest, treasury,
             case when not governor_present and governor_left < to_timestamp(now / 1000.0) - interval '3 days'
                 then ', nobody came for 3 days' else '' end)
         from debts join players on id = city, period where in_debt > 0 order by treasury, city limit 30) d",
    ),
    (
        "Who collects taxes, and who owes money to Rome?",
        ", ends as (select distinct on (city) * from days order by city, day desc),
         sums as (select city, sum(months) as months, sum(months_untaxed) as untaxed from days group by city)
         select format('city %s: %s %% of taxes from %s %% of the people, happiness %s, %s of %s months without collectors%s',
             city, tax_rate, taxed, happiness, untaxed, m.months,
             case when owed > 0 then format(', owes %s Dn to Rome', owed) else '' end)
         from ends join sums m using (city) order by m.months desc, city limit 30",
    ),
    (
        "What do governors decide?",
        "select format('%s: %s times in %s of %s cities', what, sum(times), count(distinct city), (select count(*) from players))
         from (select city, times, case
                   when kind = x'0200'::integer then 'taxes'
                   when kind = x'0201'::integer then 'wages'
                   when kind = x'0202'::integer then 'priorities of labor'
                   when kind = x'020c'::integer then 'agreements with Rome'
                   when kind < x'0100'::integer then 'building'
                   when kind < x'0200'::integer then 'orders to a building'
                   when kind < x'0300'::integer then 'festivals, games and the rest of the government'
                   when kind < x'0400'::integer then 'industries and trade routes'
                   when kind >= x'4000'::integer then 'legions' end as what
               from city_commands, period where day >= first_day) c
         where what is not null group by what order by sum(times) desc, what",
    ),
    (
        "Who trades with whom?",
        ", deals as (select e.operation, e.amount, seller.owner as seller, buyer.owner as buyer,
                        seller.neighbour > 0 or buyer.neighbour > 0 as with_neighbour
                    from ledger_entries e join cities buyer on buyer.id = e.from_city join cities seller on seller.id = e.to_city, period
                    where e.commodity = 0 and e.from_kind = 2 and e.to_kind = 0 and e.from_city <> e.to_city and e.at >= since),
         rome as (select e.operation, e.amount from ledger_entries e, period
                  where e.commodity = 0 and e.operation like 'trade % with Rome' and e.at >= since)
         select format('between players: %s deals, %s Dn', count(*), coalesce(sum(amount), 0)) from deals
             where not with_neighbour and seller <> buyer
         union all select format('with neighbours: %s deals, %s Dn', count(*), coalesce(sum(amount), 0)) from deals where with_neighbour
         union all select format('with Rome: %s deals, %s Dn', count(*), coalesce(sum(amount), 0)) from rome",
    ),
    (
        "What did some sell to Rome while others bought it there?",
        ", trades as (select g.commodity, g.amount as loads, d.amount as denarii, g.from_kind = 0 as is_sale, c.owner
                      from ledger_entries g join ledger_entries d on d.operation = g.operation and d.commodity = 0
                      join cities c on c.id = case when g.from_kind = 0 then g.from_city else g.to_city end, period
                      where g.operation like 'trade % with Rome' and g.commodity <> 0 and g.at >= since),
         sums as (select commodity, sum(loads) filter (where is_sale) as sold, sum(denarii) filter (where is_sale) as earned,
                      sum(loads) filter (where not is_sale) as bought, sum(denarii) filter (where not is_sale) as paid
                  from trades t where exists (select 1 from trades o
                      where o.commodity = t.commodity and o.is_sale <> t.is_sale and o.owner <> t.owner) group by commodity)
         select format('%s: %s loads sold at %s, %s bought at %s', name, sold, round(earned / sold), bought, round(paid / bought))
         from sums join goods on id = commodity order by least(sold, bought) * (paid / bought - earned / sold) desc",
    ),
    (
        "Which requests of Rome are of use?",
        "select format('%s: %s given, %s fulfilled, %s exchanged, %s open for more than 3 days',
             (array['people', 'food', 'sell', 'buy', 'legions', 'culture', 'prosperity', 'partners', 'victory', 'taxes'])[kind + 1],
             count(*), count(*) filter (where state = 1), count(*) filter (where state = 2),
             count(*) filter (where state = 0 and given < now - 3 * 86400000::bigint))
         from goal_requests, period where given >= since or state = 0 group by kind order by kind",
    ),
    (
        "Who builds the great work?",
        ", gifts as (select season, stage, account, sum(value) as value from work_gifts where has_arrived group by 1, 2, 3)
         select format('season %s, stage %s: %s of %s governors gave %s Dn in goods and denarii, the first one %s %% of it, %s',
             s.season, s.stage, count(account), s.governors, coalesce(sum(value), 0),
             coalesce(round(100 * max(value) / nullif(sum(value), 0)), 0),
             case when s.finished is null then 'not ready' else format('ready after %s days', round((s.finished - s.opened) / 86400000.0, 1)) end)
         from period, work_stages s left join gifts g on g.season = s.season and g.stage = s.stage
         where s.finished is null or s.finished >= since group by s.season, s.stage order by s.season, s.stage",
    ),
];

/// The answers of the last days, without the names of the players. It changes nothing, and the empire goes on meanwhile.
pub async fn report(client: &mut Client, now: i64, days: i64) -> Result<String> {
    let tx = client.build_transaction().isolation_level(IsolationLevel::RepeatableRead).read_only(true).start().await?;
    tx.batch_execute("set local statement_timeout = '10min'").await?;
    let since = now - days * DAY;
    let (ids, names): (Vec<i16>, Vec<&str>) = GOODS.iter().map(|good| (i16::from(good.id), good.name)).unzip();
    let ticks = i64::from(TICKS_PER_SECOND);
    let mut text = format!("The last {days} days, in UTC\n");
    for (question, sql) in QUESTIONS {
        text += &format!("\n{question}\n");
        let rows = tx.query(&format!("{PERIOD}\n{sql}"), &[&since, &now, &ids, &names, &ticks]).await?;
        for row in &rows {
            text += &format!("  {}\n", row.get::<_, &str>(0));
        }
        if rows.is_empty() {
            text += "  nothing yet\n";
        }
    }
    Ok(text)
}

#[cfg(test)]
mod tests;
