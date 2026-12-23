use super::*;
use crate::testing::{self, TestDatabase};

const TODAY: i64 = 20_000;

fn month(population: i32, treasury: i32, food_months: i32) -> Month {
    let (culture, prosperity, unemployment, wages, legions) = (30, 20, 5, 30, 1);
    let (tax_rate, taxed, happiness, owed) = (9, if food_months > 0 { 10 } else { 9 }, 60, 700);
    Month {
        population,
        treasury,
        culture,
        prosperity,
        unemployment,
        food_months,
        wages,
        legions,
        tax_rate,
        taxed,
        happiness,
        owed,
    }
}

#[test]
fn the_limits_are_those_of_the_engine() {
    let source =
        |path: &str| std::fs::read_to_string(format!("{}/../../../src/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    assert!(source("city/finance.c").contains(&format!("return city_data.finance.treasury <= {STUCK};")));
    assert!(source("online/debt.c").contains(&format!("#define PERCENT_TAXED_TO_WARN {UNTAXED}\n")));
}

#[test]
fn only_the_commands_of_players_count() {
    let input = |kind| SimInput { kind, faction: 0, args: vec![] };
    let inputs = [input(0x0200), input(1), input(kinds::SYS_EXPORT), input(0x0200), input(kinds::SYS_SET_ABSENCE)];
    assert_eq!(commands(inputs.iter()), (vec![1, 0x0200], vec![1, 2]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_day_adds_up_its_months() {
    let database = TestDatabase::create().await;
    let empire = database.empire().await;
    let mut unit = empire.begin().await.unwrap();
    unit.set_now(TODAY * DAY + 5);
    let owner = testing::add_account(&unit, "Lucius").await.unwrap();
    let roma = testing::add_city(&unit, owner, "Roma", (500, 500)).await.unwrap();
    let village = testing::add_city(&unit, owner, "Vicus", (600, 500)).await.unwrap();
    unit.db().execute("update cities set governor_present = true where id = $1", &[&roma]).await.unwrap();
    unit.db().execute("update cities set neighbour = 1 where id = $1", &[&village]).await.unwrap();
    for (people, treasury, food) in [(500, 900, 3), (520, -1, 0), (510, -5000, 0), (515, -4999, 2)] {
        assert!(on_month(&unit, roma, &month(people, treasury, food)).await.unwrap());
        assert!(!on_month(&unit, village, &month(people, treasury, food)).await.unwrap());
    }
    // without him nothing gets worse, so it says nothing about the game
    unit.db().execute("update cities set governor_present = false where id = $1", &[&roma]).await.unwrap();
    on_month(&unit, roma, &month(515, -5000, 0)).await.unwrap();
    unit.set_now((TODAY + 1) * DAY);
    on_month(&unit, roma, &month(530, 40, 1)).await.unwrap();
    unit.commit().await.unwrap();

    let sql = "select population, treasury from cities order by id";
    let rows = database.client().await.query(sql, &[]).await.unwrap();
    let last: Vec<(i32, i32)> = rows.iter().map(|row| (row.get(0), row.get(1))).collect();
    assert_eq!(last, [(530, 40), (0, 0)]);
    let sql = "select city, day, months, months_away, months_in_debt, months_stuck, months_hungry, months_untaxed,
                   first_population, first_treasury, lowest_treasury, population, treasury, tax_rate, taxed, happiness, owed from city_days order by city, day";
    let rows = database.client().await.query(sql, &[]).await.unwrap();
    let numbers = |row: &tokio_postgres::Row| (1..17).map(|index| row.get(index)).collect::<Vec<i32>>();
    assert!(rows.iter().all(|row| row.get::<_, i64>(0) == roma));
    let today = TODAY as i32;
    assert_eq!(
        rows.iter().map(numbers).collect::<Vec<_>>(),
        [
            vec![today, 4, 1, 3, 1, 2, 2, 500, 900, -5000, 515, -5000, 9, 9, 60, 700],
            vec![today + 1, 0, 1, 0, 0, 0, 0, 530, 40, 40, 530, 40, 9, 10, 60, 700],
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn answers_without_names() {
    let database = TestDatabase::create().await;
    let empire = database.empire().await;
    let mut client = database.client().await;
    let now = TODAY * DAY + DAY / 2;
    // nobody has played yet
    let text = report(&mut client, now, 7).await.unwrap();
    assert!(text.contains("0 cities of players, 0 were visited"), "{text}");
    assert_eq!(text.matches("nothing yet").count(), 7, "{text}");

    let unit = empire.begin().await.unwrap();
    let mut cities = Vec::new();
    for (name, x) in [("Lucius", 100), ("Marcus", 200), ("Titus", 300)] {
        let owner = testing::add_account(&unit, name).await.unwrap();
        cities.push(testing::add_city(&unit, owner, &format!("Colonia {name}"), (x, 500)).await.unwrap());
    }
    unit.commit().await.unwrap();
    let [one, two, three] = cities[..] else { unreachable!() };
    assert_eq!([one, two, three], [1, 2, 3]);
    let (today, day) = (TODAY, format!("{DAY}::bigint"));
    client
        .batch_execute(&format!(
            "update cities set founded_at = to_timestamp(({today} - 8) * 86400.0), population = 1000, treasury = 700,
                 governor_left = to_timestamp(({today} - 7.5) * 86400.0);
             update cities set governor_left = to_timestamp(({today} - 0.5) * 86400.0) where id = 2;
             update cities set neighbour = 1 where id = 3;
             update cities set treasury = -9000 where id = 1;
             insert into city_days values
                 (1, {today} - 20, 500, 0, 0, 0, 0, 9, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1),
                 (1, {today} - 6, 40, 3, 10, 5, 2, 31, 600, 300, -8000, 620, -8000, 20, 5, 0, 0, 30, 0, 7, 2, 50, 0),
                 (1, {today} - 5, 10, 0, 10, 10, 0, 4, 620, -8000, -9000, 580, -9000, 21, 4, 1, 1, 28, 0, 12, 60, 45, 8200),
                 (2, {today} - 1, 20, 0, 0, 0, 0, 0, 900, 100, 90, 1000, 700, 40, 30, 6, 5, 32, 2, 9, 95, 70, 0);
             insert into visits (city, came, came_tick, came_population, came_treasury, ended, ended_tick) values
                 (1, ({today} - 6) * {day}, 0, 600, 300, ({today} - 6) * {day} + 1, 12000),
                 (2, ({today} - 5) * {day}, 0, 600, 300, ({today} - 5) * {day} + 1, 36000),
                 (2, ({today} - 1) * {day}, 36000, 600, 300, ({today} - 1) * {day} + 1, 108000),
                 (2, ({today} - 30) * {day}, 0, 600, 300, ({today} - 30) * {day} + 1, 100);
             insert into city_commands values (1, {today} - 6, 1, 50), (2, {today} - 1, 5, 7), (2, {today} - 1, 512, 3),
                 (1, {today} - 5, 524, 1), (2, {today} - 1, 1024, 9), (2, {today} - 9, 512, 100);
             insert into ledger_entries (operation, line, at, commodity, amount, from_kind, from_city, to_kind, to_city) values
                 ('order 1', 0, ({today} - 1) * {day}, 0, 500, 0, 1, 2, 1),
                 ('order 1', 1, ({today} - 1) * {day}, 0, 200, 2, 1, 0, 2),
                 ('order 1', 2, ({today} - 1) * {day}, 0, 100, 2, 1, 0, 3),
                 ('order 1', 3, ({today} - 1) * {day}, 0, 50, 2, 1, 0, 1),
                 ('trade 1 with Rome', 0, ({today} - 1) * {day}, 7, 80, 0, 2, 1, 0),
                 ('trade 1 with Rome', 1, ({today} - 1) * {day}, 0, 1360, 1, 0, 0, 2),
                 ('trade 2 with Rome', 0, ({today} - 1) * {day}, 0, 1000, 0, 1, 1, 0),
                 ('trade 2 with Rome', 1, ({today} - 1) * {day}, 7, 10, 1, 0, 4, 1),
                 ('trade 3 with Rome', 0, ({today} - 1) * {day}, 0, 600, 0, 1, 1, 0),
                 ('trade 3 with Rome', 1, ({today} - 1) * {day}, 14, 5, 1, 0, 4, 1),
                 ('trade 4 with Rome', 0, ({today} - 9) * {day}, 0, 900, 0, 1, 1, 0);
             insert into goal_requests (city, step, kind, resource, target, denarii, glory, given, state, closed) values
                 (1, 0, 6, 0, 50, 1, 1, ({today} - 4) * {day}, 0, null), (2, 0, 6, 0, 50, 1, 1, ({today} - 1) * {day}, 0, null),
                 (2, 0, 6, 0, 30, 1, 1, ({today} - 2) * {day}, 1, 1), (2, 0, 2, 0, 5, 1, 1, ({today} - 90) * {day}, 2, 1);
             insert into seasons values (1, 0, 1);
             insert into works values (1, 0, 'Ostia', 1, 1, 3, 1, 0, true, null);
             insert into work_stages values (1, 1, 100, 3, ({today} - 3) * {day}, null);
             insert into work_needs values (1, 1, 0, 1000, 400);
             insert into work_gifts (season, stage, resource, account, city, quantity, has_arrived, value, at) values
                 (1, 1, 0, 1, 1, 300, true, 300, 0), (1, 1, 0, 2, 2, 100, true, 100, 0), (1, 1, 0, 1, 1, 9, false, 9, 0)"
        ))
        .await
        .unwrap();
    let text = report(&mut client, now, 7).await.unwrap();
    let expected = "The last 7 days, in UTC

Who comes back?
  2 cities of players, 2 were visited, 1 of them on two days or more
  visits: 3, half of them shorter than 30 minutes
  1 of 2 cities founded 1 days ago or more saw their governor again after that time
  1 of 2 cities founded 7 days ago or more saw their governor again after that time

How do the cities go?
  city 1: 50 months played, 2 of them hungry, people 600 -> 580, treasury 300 -> -9000 Dn, culture 21, prosperity 4, happiness 45, unemployment 1 %, wages 28, legions 0
  city 2: 20 months played, 0 of them hungry, people 900 -> 1000, treasury 100 -> 700 Dn, culture 40, prosperity 30, happiness 70, unemployment 6 %, wages 32, legions 2

Who is in debt, and who gets out of it?
  1 of 2 cities were in debt, 1 of them could not build, 1 are in debt now
  city 1: 20 of 50 months in debt, 15 without being able to build, at worst -9000 Dn, now -9000 Dn, nobody came for 3 days

Who collects taxes, and who owes money to Rome?
  city 1: 12 % of taxes from 60 % of the people, happiness 45, 35 of 50 months without collectors, owes 8200 Dn to Rome
  city 2: 9 % of taxes from 95 % of the people, happiness 70, 0 of 20 months without collectors

What do governors decide?
  building: 57 times in 2 of 2 cities
  taxes: 3 times in 1 of 2 cities
  agreements with Rome: 1 times in 1 of 2 cities

Who trades with whom?
  between players: 1 deals, 200 Dn
  with neighbours: 1 deals, 100 Dn
  with Rome: 3 deals, 2960 Dn

What did some sell to Rome while others bought it there?
  timber: 80 loads sold at 17, 10 bought at 100

Which requests of Rome are of use?
  prosperity: 3 given, 1 fulfilled, 0 exchanged, 1 open for more than 3 days

Who builds the great work?
  season 1, stage 1: 2 of 3 governors gave 400 Dn in goods and denarii, the first one 75 % of it, not ready
";
    assert_eq!(text, expected, "{text}");
    for name in ["Lucius", "Marcus", "Colonia"] {
        assert!(!text.contains(name));
    }
}
