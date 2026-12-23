//! How long the works take with few and with many governors, for docs/online/ECONOMY.md:
//! `cargo test --release -p claudius-world --lib works::tests::months -- --ignored --nocapture`

use super::scene::{Governor, Scene, DAY, DENARII};

struct Player {
    governor: Governor,
    /// What he can give in a day, in denarii: half of it in goods.
    daily: i64,
    helps: bool,
    purse: i64,
}

/// Every governor who helps spends a part of what is left over in his city, day after day, until the stage is ready.
async fn seasons(count: usize, helping_percent: usize, seasons: usize) -> Vec<String> {
    let mut scene = Scene::new().await;
    let mut players = Vec::new();
    for index in 0..count {
        // from villages to grown cities, and what is left over in each one grows faster than its people
        let population = [700, 1500, 2500, 4000, 6000][index % 5];
        let governor = scene.governor(&format!("Governor {index}"), population).await;
        let daily = [800, 2500, 6000, 12_000, 25_000][index % 5];
        // spread evenly
        let helps = (index * helping_percent) / 100 != ((index + 1) * helping_percent) / 100 || helping_percent == 100;
        players.push(Player { governor, daily: daily / 3, helps, purse: 0 });
    }
    let mut lines = Vec::new();
    for _ in 0..seasons {
        for day in 0..28 {
            scene.after(if day == 0 { 1 } else { DAY }).await;
            for player in players.iter_mut().filter(|player| player.helps) {
                player.purse += player.daily;
                let Some(work) = scene.work().await else { continue };
                let mut needs = work.needs.clone();
                needs.retain(|need| need.asked > need.given);
                for need in &needs {
                    let price = super::super::stages::price(need.resource);
                    let quantity = (player.purse / needs.len() as i64 / price).min(1_000_000) as i32;
                    if quantity < 1 || need.resource == DENARII && quantity < 100 {
                        continue;
                    }
                    if let Ok(given) = scene.give(player.governor, need.resource, quantity).await {
                        player.purse -= i64::from(given) * price;
                    }
                }
            }
        }
        scene.after(DAY - 1).await;
    }
    let sql = "select s.season, s.stage, s.size, round((s.finished - s.opened) / 86400000.0, 1)::float8,
                   (select sum(n.asked * case n.resource when 0 then 1 else 0 end) from work_needs n
                    where n.season = s.season and n.stage = s.stage)::bigint
               from work_stages s order by 1, 2";
    for row in scene.client.query(sql, &[]).await.unwrap() {
        let took = row.get::<_, Option<f64>>(3).map_or("never".into(), |days| format!("{days} days"));
        let (season, stage, size, denarii): (i32, i16, i32, i64) = (row.get(0), row.get(1), row.get(2), row.get(4));
        lines.push(format!("season {season} stage {stage}: size {size} %, {denarii} Dn, {took}"));
    }
    scene.check().await;
    lines
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement"]
async fn measure() {
    let empires = [(1, 100), (2, 50), (2, 100), (5, 60), (10, 20), (10, 60), (30, 50), (100, 30)];
    // each one has its own database
    let running = empires.map(|(count, helping)| (count, helping, tokio::spawn(seasons(count, helping, 2))));
    for (count, helping, lines) in running {
        println!("\n{count} governors, {helping} % of them help");
        for line in lines.await.unwrap() {
            println!("  {line}");
        }
    }
}
