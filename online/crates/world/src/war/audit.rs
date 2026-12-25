//! Whether every army, every siege and every blockade has a way to its end. Nothing here changes anything.

use anyhow::Result;
use tokio_postgres::{Client, IsolationLevel};

/// Every query returns one line of text for each problem.
const CHECKS: &[(&str, &str)] = &[
    (
        "a city is frozen without a battle, or a battle has no city",
        "select format('city %s in the battle %s, battle %s in the city %s', c.id, c.battle, b.id, b.city)
         from (select * from cities where battle is not null) c
         full join (select * from battles where state < 2) b on b.id = c.battle and b.city = c.id
         where c.id is null or b.id is null",
    ),
    (
        "a battle that nobody simulates, or a simulation of nothing",
        "select format('battle %s, stage %s', b.id, s.id)
         from (select * from battles where state < 2) b
         full join (select * from stages where kind = 1) s on s.id = b.id and s.city = b.city
         where b.id is null or s.id is null",
    ),
    (
        "an army fights without a battle, or the other way around",
        "select format('march %s, battle %s', m.id, b.id)
         from (select * from marches where state = 3) m
         full join (select * from battles where state < 2) b on b.march = m.id and b.city = m.target
         where m.id is null or b.id is null",
    ),
    (
        "an army that nobody will ever move",
        "select format('march %s in the state %s', m.id, m.state) from marches m
         where m.due is null and (m.state in (1, 2, 6) or (m.state in (0, 4)
             and not exists (select 1 from legions l where l.march = m.id and l.state in (0, 2))))",
    ),
    (
        "soldiers on the road without an army",
        "select format('legion %s in the state %s, march %s in the state %s', l.ref, l.state, m.id, m.state)
         from legions l join marches m on m.id = l.march
         where (l.state = 1 and (m.state = 5 or (m.state = 4 and m.due is null)))
             or (l.state = 0 and m.state not in (0, 4))",
    ),
    (
        "an army for a revenge that has nobody behind it, or that a city of the server sent for something else",
        "select format('march %s from %s to %s in the state %s', m.id, m.origin, m.target, m.state)
         from marches m left join cities c on c.id = m.origin
         where m.is_revenge <> (coalesce(c.neighbour, 0) > 0) or (m.is_revenge and (m.mission <> 0 or m.state not in (1, 2, 3, 5)))",
    ),
    (
        "a revenge that did more than it may",
        "select format('battle %s: loot %s, %s goods, %s denarii', b.id, (select count(*) from battle_loot l where l.battle = b.id),
                       b.goods_percent, b.denarii_percent)
         from battles b join marches m on m.id = b.march and m.is_revenge
         where b.goods_percent > 0 or b.denarii_percent > 0 or exists (select 1 from battle_loot l where l.battle = b.id)",
    ),
    (
        // one that is still called does not count: if it left late with an army that was given up, its city says that it is out
        "a legion is in two armies",
        "select format('formation %s of the city %s: %s times', l.formation, m.origin, count(*))
         from legions l join marches m on m.id = l.march where l.state in (1, 2)
         group by l.formation, m.origin having count(*) > 1",
    ),
    (
        "a port is closed without a fleet, or a fleet closes nothing",
        "select format('blockade %s of the port %s, march %s to %s', b.id, b.port, m.id, m.target)
         from (select * from blockades where finished is null) b
         full join (select * from marches where state = 6 and mission = 1) m
             on m.id = b.march and m.target = b.port and m.origin = b.origin and m.owner = b.owner
         where b.id is null or m.id is null",
    ),
    (
        "a closed port that is not a port, or whose own governor closed it",
        "select format('blockade %s of the port %s', b.id, b.port)
         from blockades b join cities c on c.id = b.port join slots s on s.id = c.slot
         where b.finished is null and (not s.coastal or c.owner = b.owner)",
    ),
    (
        "an escort and a blockade are in the same port",
        "select format('march %s and blockade %s in the port %s', m.id, b.id, b.port)
         from blockades b join marches m on m.target = b.port and m.state = 6 and m.mission = 2
         where b.finished is null",
    ),
    (
        "two blockades of a port at the same time",
        "select format('blockades %s and %s of the port %s', a.id, b.id, a.port)
         from blockades a join blockades b on b.port = a.port and b.id > a.id
         where b.started < coalesce(a.finished, a.ends)",
    ),
    (
        "the losses of a battle are not those of its legions",
        "select format('battle %s: %s instead of %s', b.id, b.attacker_losses, sum(r.initial - r.alive))
         from battles b join battle_legions r on r.battle = b.id and r.faction = 2 where b.state = 2
         group by b.id having sum(r.initial - r.alive) <> b.attacker_losses
         union all
         select format('battle %s: %s allies instead of %s', b.id, b.ally_losses, sum(h.losses))
         from battles b join battle_helpers h on h.battle = b.id where b.state = 2
         group by b.id having sum(h.losses) <> b.ally_losses",
    ),
    (
        "allies fight without a battle, or the other way around",
        "select format('march %s, battle %s', m.id, b.id)
         from (select * from marches where helps is not null) m
         full join (select distinct b.id, b.city, h.march from battles b join battle_helpers h on h.battle = b.id
                    where b.state < 2) b on b.id = m.helps and b.city = m.target and b.march = m.id
         where m.id is null or b.id is null",
    ),
    (
        "soldiers in the city of somebody who is not an ally",
        "select format('march %s of %s in the city %s', m.id, m.owner, m.target)
         from marches m left join cities c on c.id = m.target
         where m.mission = 3 and m.state in (0, 1, 7) and m.helps is null and not exists (
             select 1 from alliance_members a join alliance_members b using (alliance)
             where a.account = m.owner and b.account = c.owner and a.account <> b.account)",
    ),
    (
        "soldiers of an ally were lost twice, or not at all",
        "select format('legion %s: %s left, %s are alive, %s fell', l.ref, l.departed, l.alive, coalesce(f.fallen, 0))
         from legions l join marches m on m.id = l.march and m.mission = 3
         left join (select a.legion, sum(r.initial - r.alive) as fallen from battle_allies a
                    join battles b on b.id = a.battle and b.state = 2
                    join battle_legions r on r.battle = a.battle and r.faction = 3 and r.slot = a.slot
                    group by a.legion) f on f.legion = l.ref
         where l.departed - l.alive <> coalesce(f.fallen, 0)",
    ),
    (
        "goods that were outside went to somebody else than the winner of the siege, or were lost without one",
        "select format('%s: from %s of the city %s to %s of the city %s', e.operation, e.from_kind, e.from_city, e.to_kind,
                       e.to_city)
         from ledger_entries e left join battles b on b.id = substr(e.operation, 6)::bigint
         where e.operation like 'sack %' and (b.id is null or not b.attacker_won or e.from_city <> b.city
             or e.from_kind not in (3, 4) or not (e.to_kind = 1 or (e.to_kind = 4 and e.to_city = b.origin)))",
    ),
];

/// Compares the armies with the battles, the cities and the simulations. Empty if everything is right.
pub async fn audit(client: &mut Client) -> Result<Vec<String>> {
    let tx = client.build_transaction().isolation_level(IsolationLevel::RepeatableRead).read_only(true).start().await?;
    let mut problems = Vec::new();
    for (problem, sql) in CHECKS {
        for row in tx.query(*sql, &[]).await? {
            problems.push(format!("{problem}: {}", row.get::<_, &str>(0)));
        }
    }
    Ok(problems)
}
