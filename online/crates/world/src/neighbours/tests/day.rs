//! A day of an empire whose players play three hours each, with the rules of the server, its numbers and the lands of its
//! atlas. The cities are only numbers here: what `sim-sys/tests/livelihood.rs` and `sim-sys/examples/economy.rs` see in real
//! ones. The tables:
//! `cargo test --release -p claudius-world --lib neighbours::tests::day -- --ignored --nocapture`, with `a_day`, `an_empire`
//! (where the money comes from and goes to, with cities of every size) or `lands` instead of `day` for one of them

use super::*;
use crate::atlas;
use crate::config::Config;
use crate::economy::Quota;
use crate::testing::real_worker;
use crate::worker::Worker;
use std::path::Path;

/// Of the market and of the players, in seconds.
const STEP: i64 = 600;
const STEPS_PER_HOUR: usize = 6;
/// `simulation.absence_speed`
const ABSENCE_SPEED: f64 = 0.1;
/// Loads per hour of a mine, or of two workshops.
const MINE: f64 = 70.0;
/// Of each good that a house of this size uses: some 14 houses for 70 people, twice in each of the 90 months. Wine is for villas.
const HOUSEHOLD: f64 = 25.0;
/// What two workshops may make, and from what.
const CRAFTS: [(Resource, Resource); 4] = [(15, 6), (16, 7), (17, 8), (18, 9)];

/// What a city needs and makes in one hour.
struct Size {
    name: &'static str,
    wages: f64,
    taxes: f64,
    /// Of each good that its houses use.
    houses: &'static [(Resource, f64)],
    /// For its legions and monuments.
    upkeep: &'static [(Resource, f64)],
    /// Of the food that its own farms do not give.
    food: f64,
    /// How many goods it makes to sell, and how much of each. A mine gives as much.
    sells: usize,
    rate: f64,
    /// What it has when the day begins.
    denarii: f64,
}

impl Size {
    /// Then the workshops stop, because nothing more fits in the warehouses.
    fn full(&self) -> f64 {
        self.rate.max(MINE) * 6.0 / 7.0
    }
}

/// 1000 people. The taxes are half of what houses that need these goods pay at 7 %: not all of them see the collector.
const SMALL: Size = Size {
    name: "small",
    wages: 8000.0,
    taxes: 6000.0,
    houses: &[(15, HOUSEHOLD), (16, HOUSEHOLD), (17, HOUSEHOLD)],
    upkeep: &[],
    food: 40.0,
    sells: 2,
    rate: MINE,
    denarii: 5000.0,
};
/// The stages of `economy stages`, of 400, 2100 and 6100 people: four of five have work, and three of five pay taxes of 8 %.
const STAGES: [Size; 3] = [
    Size {
        name: "young",
        wages: 3500.0,
        taxes: 800.0,
        houses: &[],
        upkeep: &[],
        food: 0.0,
        sells: 1,
        rate: 36.0,
        denarii: 7000.0,
    },
    Size {
        name: "growing",
        wages: 18_500.0,
        taxes: 14_400.0,
        houses: &[(15, 34.0)],
        upkeep: &[(10, 3.75)],
        food: 100.0,
        sells: 3,
        rate: MINE,
        denarii: 10_000.0,
    },
    Size {
        name: "grown",
        wages: 56_000.0,
        taxes: 67_400.0,
        houses: &[(15, 146.0), (16, 88.0), (17, 88.0), (18, 18.0)],
        // three legions and two monuments
        upkeep: &[(10, 11.25), (11, 3.75)],
        food: 250.0,
        sells: 4,
        rate: 2.0 * MINE,
        denarii: 50_000.0,
    },
];
const FOODS: std::ops::RangeInclusive<Resource> = 1..=5;
/// The hours at which they come, one player after the other: most of them in the evening.
const ARRIVALS: [usize; 12] = [19, 20, 21, 18, 20, 12, 14, 19, 9, 21, 16, 22];

/// `TAXES=12` for taxes of 12 % in `an_empire`, that most of the people do not mind.
fn taxes_percent() -> f64 {
    std::env::var("TAXES").map_or(100.0, |rate| rate.parse::<f64>().expect("a number") * 100.0 / 8.0)
}

fn base(resource: Resource, percent: i32) -> i32 {
    GOODS.iter().find(|good| good.id == resource).unwrap().at(percent)
}

struct Player {
    size: &'static Size,
    governor: Governor,
    arrives: usize,
    /// The goods that it makes, with their raw materials and the loads per hour: two to sell, and what its houses use.
    crafts: Vec<(Resource, Resource, f64)>,
    /// What it takes from its land.
    mines: BTreeMap<Resource, f64>,
    /// Loads per hour that its people and workshops need.
    needs: BTreeMap<Resource, f64>,
    stored: BTreeMap<Resource, f64>,
    /// Bought and not here yet.
    coming: BTreeMap<Resource, f64>,
    treasury: f64,
    lowest: f64,
    income: f64,
    spent: f64,
    /// Loads that its workshops could have made with more raw materials or more room.
    idle: f64,
    missing: f64,
    /// Percentages of the price at which it sells and buys next time, if it haggles: less if nobody wanted it, more if somebody
    /// was too fast.
    asks: BTreeMap<Resource, i32>,
    bids: BTreeMap<Resource, i32>,
    /// What Rome took of its profit, and the profit since the last time.
    tribute: f64,
    profit: f64,
    /// Hours, at the normal speed.
    lived: f64,
    land: Vec<Resource>,
}

#[derive(Default)]
struct Rome {
    bought: i64,
    sold: i64,
    paid: f64,
    got: f64,
}

struct Day {
    scene: Scene,
    players: Vec<Player>,
    /// Whether the players look for their own prices, instead of taking those of the neighbours.
    haggles: bool,
    rome: Rome,
    /// Loads that players sold in the market, and what they got.
    sales: BTreeMap<Resource, (i64, i64)>,
    /// How many times somebody who plays looks at the market, and in how many the neighbours had nothing left of a good.
    looks: usize,
    sold_out: BTreeMap<(Resource, bool), usize>,
}

/// Every place of the atlas, with what the engine says that its land gives.
async fn add_the_atlas(scene: &Scene) {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let maps = std::path::absolute(repository.join("res/maps")).unwrap();
    let places = atlas::read(&repository.join("online/config/atlas.toml"), &maps).unwrap();
    let mut config = Config::default();
    config.simulation.worker = real_worker();
    config.simulation.maps = maps;
    let mut worker = Worker::spawn(&config.simulation, "atlas").unwrap();
    for place in places {
        atlas::found_with(&config, &mut worker, &place.map, place.seed).await.unwrap();
        let summary = atlas::summary(&mut worker).await.unwrap();
        let produces: Vec<i16> = summary.produces.iter().map(|&resource| resource.into()).collect();
        let sql =
            "insert into slots (id, name, x, y, map, seed, produces, coastal) values ($1, $2, $3, $4, $5, $6, $7, $8)";
        let position = (place.x as i16, place.y as i16);
        let args: [&(dyn tokio_postgres::types::ToSql + Sync); 8] =
            [&place.id, &place.name, &position.0, &position.1, &place.map, &place.seed, &produces, &summary.is_coastal];
        scene.client.execute(sql, &args).await.unwrap();
    }
}

impl Day {
    /// The neighbours settle around the first player, and then the others come to the places that are left.
    async fn new(count: usize, sizes: &'static [Size], haggles: bool) -> Day {
        let scene = Scene::new(0).await;
        add_the_atlas(&scene).await;
        let mut day = Day {
            scene,
            players: Vec::new(),
            haggles,
            rome: Rome::default(),
            sales: BTreeMap::new(),
            looks: 0,
            sold_out: BTreeMap::new(),
        };
        let is_free = "not exists (select 1 from cities c where c.slot = s.id)";
        for index in 0..count {
            // somewhere else each time, but always the same
            let sql = format!("select id, produces from slots s where {is_free} order by id * 7919 % 1009 limit 1");
            let row = day.scene.client.query_one(&sql, &[]).await.unwrap();
            let land = row.get::<_, Vec<i16>>(1).into_iter().map(|resource| resource as Resource).collect();
            let governor = day.scene.player(row.get(0)).await;
            // the first one is the largest
            let size = &sizes[(sizes.len() - 1 + index) % sizes.len()];
            let arrives = ARRIVALS[index % ARRIVALS.len()];
            let player = if haggles {
                day.specialise(size, governor, land, arrives)
            } else {
                day.plan(size, governor, land, arrives)
            };
            day.players.push(player);
            if index == 0 {
                day.scene.settle().await;
            }
        }
        day
    }

    /// Whoever comes makes what the fewest others make and is worth most.
    fn plan(&self, size: &'static Size, governor: Governor, land: Vec<Resource>, arrives: usize) -> Player {
        let mut crafts = CRAFTS.to_vec();
        let merit = |&(good, raw): &(Resource, Resource)| {
            let sells = |player: &&Player| player.crafts.iter().take(player.size.sells).any(|craft| craft.0 == good);
            let others = self.players.iter().filter(sells).count() as i32;
            let cost = if land.contains(&raw) { 0 } else { base(raw, 125) };
            -(base(good, 90) - cost) / (1 + others)
        };
        crafts.sort_by_key(merit);
        let used =
            |good: Resource| size.houses.iter().find(|(resource, _)| *resource == good).map_or(0.0, |need| need.1);
        let crafts: Vec<(Resource, Resource, f64)> = crafts
            .into_iter()
            .enumerate()
            .map(|(index, (good, raw))| (good, raw, if index < size.sells { size.rate } else { used(good) }))
            .filter(|(.., rate)| *rate > 0.0)
            .collect();
        let raws = crafts.iter().map(|(_, raw, _)| *raw).chain([10, 11, 12]);
        let mines = raws.filter(|raw| land.contains(raw)).map(|raw| (raw, size.rate)).collect();
        let mut needs = BTreeMap::new();
        for &(good, rate) in size.houses {
            needs.insert(good, rate);
        }
        for (_, raw, rate) in &crafts {
            needs.insert(*raw, *rate);
        }
        // its own farms give one of them
        if size.food > 0.0 && land.iter().filter(|resource| FOODS.contains(resource)).count() < 2 {
            needs.insert(FOODS.into_iter().find(|food| !land.contains(food)).unwrap(), size.food);
        }
        Player::new(size, governor, arrives, crafts, mines, needs)
    }

    /// The same for somebody who knows what the others make and need: chooses what sells best, uses what the land gives and buys
    /// the rest. Of 5 hours each day, the 3 that it is played and what it does alone.
    fn specialise(&self, size: &'static Size, governor: Governor, land: Vec<Resource>, arrives: usize) -> Player {
        const HOURS: f64 = 5.0;
        let mut supply: BTreeMap<Resource, f64> = BTreeMap::new();
        let mut demand: BTreeMap<Resource, f64> = BTreeMap::new();
        for good in &GOODS {
            demand.insert(good.id, f64::from(config().goods[good.name].buys) * 24.0);
        }
        for player in &self.players {
            for (resource, need) in &player.needs {
                *demand.get_mut(resource).unwrap() += need * HOURS;
            }
            let crafts = player.crafts.iter().map(|&(good, _, rate)| (good, rate));
            for (resource, rate) in crafts.chain(player.mines.iter().map(|(&mine, &rate)| (mine, rate))) {
                *supply.entry(resource).or_default() += rate * HOURS;
            }
        }
        let sale = |resource: Resource| {
            let all = supply.get(&resource).unwrap_or(&0.0) + size.rate * HOURS;
            f64::from(base(resource, 90)) * (demand[&resource] / all).min(1.0)
        };
        let raws = (6..=14).filter(|raw| land.contains(raw)).map(|raw| (raw, 0, sale(raw)));
        let mut choices: Vec<(Resource, Resource, f64)> = CRAFTS
            .into_iter()
            .chain([(19, 10)])
            .map(|(good, raw)| {
                (good, raw, sale(good) - f64::from(base(raw, if land.contains(&raw) { 60 } else { 110 })))
            })
            .chain(raws)
            .collect();
        choices.sort_by(|a, b| b.2.total_cmp(&a.2));
        choices.truncate(size.sells);

        let mut crafts: BTreeMap<Resource, (Resource, f64)> = BTreeMap::new();
        let mut mines: BTreeMap<Resource, f64> = BTreeMap::new();
        for (good, raw, _) in choices {
            if raw == 0 {
                mines.insert(good, size.rate);
            } else {
                crafts.insert(good, (raw, size.rate));
            }
        }
        let mut needs = BTreeMap::new();
        for &(good, need) in size.houses {
            needs.insert(good, need);
            let raw = CRAFTS.iter().find(|craft| craft.0 == good).map(|craft| craft.1);
            if let Some(raw) = raw.filter(|raw| land.contains(raw) || crafts.contains_key(&good)) {
                crafts.entry(good).or_insert((raw, 0.0)).1 += need;
            }
        }
        for &(raw, rate) in crafts.values() {
            *needs.entry(raw).or_default() += rate;
        }
        for &(resource, need) in size.upkeep {
            *needs.entry(resource).or_default() += need;
        }
        for (&resource, need) in needs.iter().filter(|(resource, _)| (6..=14).contains(*resource)) {
            if land.contains(&resource) {
                *mines.entry(resource).or_default() += need;
            }
        }
        if size.food > 0.0 && land.iter().filter(|resource| FOODS.contains(resource)).count() < 2 {
            needs.insert(FOODS.into_iter().find(|food| !land.contains(food)).unwrap(), size.food);
        }
        let crafts = crafts.into_iter().map(|(good, (raw, rate))| (good, raw, rate)).collect();
        Player { land, ..Player::new(size, governor, arrives, crafts, mines, needs) }
    }
}

impl Player {
    fn new(
        size: &'static Size,
        governor: Governor,
        arrives: usize,
        crafts: Vec<(Resource, Resource, f64)>,
        mines: BTreeMap<Resource, f64>,
        needs: BTreeMap<Resource, f64>,
    ) -> Player {
        // as somebody who played yesterday left it
        let stored = needs.iter().map(|(resource, need)| (*resource, need / 2.0)).collect();
        Player {
            size,
            governor,
            arrives,
            crafts,
            mines,
            needs,
            stored,
            coming: BTreeMap::new(),
            treasury: size.denarii,
            lowest: size.denarii,
            income: 0.0,
            spent: 0.0,
            idle: 0.0,
            missing: 0.0,
            asks: BTreeMap::new(),
            bids: BTreeMap::new(),
            tribute: 0.0,
            profit: 0.0,
            lived: 0.0,
            land: Vec::new(),
        }
    }
}

impl Day {
    /// The city does what the empire asked it.
    async fn answer(&mut self, index: usize) {
        let city = self.players[index].governor.1;
        for input in self.scene.inbox(StreamKey::City(city)).await {
            let player = &mut self.players[index];
            let args = &input.args;
            let resource = args[2] as Resource;
            let (kind, given) = match input.kind {
                SYS_TREASURY_CREDIT => {
                    player.treasury += f64::from(args[2]);
                    player.income += f64::from(args[2]);
                    player.profit += f64::from(args[2]);
                    continue;
                }
                SYS_TREASURY_DEBIT => {
                    player.treasury -= f64::from(args[2]);
                    player.spent += f64::from(args[2]);
                    player.profit -= f64::from(args[2]);
                    let report = [args[0], args[1], args[2], args[2]];
                    self.scene.event(StreamKey::City(city), EVT_TREASURY_DEBITED, &report).await;
                    continue;
                }
                SYS_EXPORT => (EVT_EXPORTED, -args[3]),
                SYS_IMPORT => (EVT_IMPORTED, args[3]),
                _ => continue,
            };
            *player.stored.entry(resource).or_default() += f64::from(given);
            if given > 0 {
                *player.coming.entry(resource).or_default() -= f64::from(given);
            }
            let report = [args[0], args[1], args[2], args[3], args[3]];
            self.scene.event(StreamKey::City(city), kind, &report).await;
        }
    }

    /// Asks for a deal, and the city gives at once what it needs.
    async fn ask(&mut self, index: usize, request: ClientMessage) -> bool {
        let account = self.players[index].governor.0;
        let is_done = self.scene.request(account, request).await.is_ok();
        self.answer(index).await;
        is_done
    }

    async fn order(&mut self, index: usize, side: Side, resource: Resource, quantity: i32, percent: i32) {
        let city = self.players[index].governor.1;
        let unit_price = base(resource, percent);
        self.ask(index, ClientMessage::PlaceOrder { request: 1, city, side, resource, quantity, unit_price }).await;
    }

    /// As much as Rome still wants or gives. Returns how much it was.
    async fn rome(&mut self, index: usize, side: Side, resource: Resource, wanted: i32) -> i32 {
        let city = self.players[index].governor.1;
        let sql = "select q.cities, q.buys - q.bought, q.sells - q.sold, coalesce(u.bought, 0), coalesce(u.sold, 0)
                   from rome_quotas q left join rome_used u on u.resource = q.resource and u.city = $2 where q.resource = $1";
        let row = self.scene.client.query_one(sql, &[&i16::from(resource), &city]).await.unwrap();
        let rome = &economy::config().rome;
        let good = GOODS.iter().find(|good| good.id == resource).unwrap();
        let Quota { buys, sells } = rome.quota(&rome.goods[good.name], row.get(0));
        let left = match side {
            Side::Sell => row.get::<_, i32>(1).min(buys - row.get::<_, i32>(3)),
            Side::Buy => row.get::<_, i32>(2).min(sells - row.get::<_, i32>(4)),
        };
        let quantity = wanted.min(left);
        if quantity <= 0 {
            return 0;
        }
        let trade = ClientMessage::TradeWithRome { request: 1, city, side, resource, quantity };
        if !self.ask(index, trade).await {
            return 0;
        }
        *(if side == Side::Sell { &mut self.rome.bought } else { &mut self.rome.sold }) += i64::from(quantity);
        let (pays, asks) = rome.prices(good, row.get(0));
        match side {
            Side::Sell => {
                self.rome.paid += f64::from(quantity * pays);
                // it is told like any other sale
                let (loads, denarii) = self.sales.entry(resource).or_default();
                *loads -= i64::from(quantity);
                *denarii -= i64::from(quantity * pays);
            }
            Side::Buy => self.rome.got += f64::from(quantity * asks),
        }
        quantity
    }

    /// Its own orders that are still in the market: nobody liked their price, so the next one is better. The others are gone.
    async fn haggle(&mut self, index: usize) {
        let (account, city) = self.players[index].governor;
        let sql = "select id, resource, is_sell from orders where city = $1 and is_open order by id";
        let rows = self.scene.client.query(sql, &[&city]).await.unwrap();
        let mut waiting: BTreeSet<(Resource, bool)> = BTreeSet::new();
        for row in &rows {
            waiting.insert((row.get::<_, i16>(1) as Resource, row.get(2)));
            let _ = self.scene.request(account, ClientMessage::CancelOrder { request: 1, order: row.get(0) }).await;
        }
        let player = &mut self.players[index];
        for (&resource, percent) in &mut player.asks {
            *percent += if waiting.contains(&(resource, true)) { -10 } else { 5 };
            *percent = (*percent).clamp(55, 400);
        }
        for (&resource, percent) in &mut player.bids {
            *percent += if waiting.contains(&(resource, false)) { 5 } else { -5 };
            *percent = (*percent).clamp(60, 195);
        }
        self.answer(index).await;
    }

    /// What the market told since the last time.
    fn hear(&mut self) {
        loop {
            match self.scene.updates.try_recv() {
                Ok(batch) => {
                    for outgoing in batch.iter() {
                        let Outgoing::Notice(account, notice) = outgoing else { continue };
                        let Notice::TradeDone { side, resource, quantity, unit_price, .. } = notice else { continue };
                        let Some(player) = self.players.iter_mut().find(|player| player.governor.0 == *account) else {
                            continue;
                        };
                        if *side == Side::Buy {
                            if self.haggles {
                                *player.coming.entry(*resource).or_default() += f64::from(*quantity);
                            }
                            continue;
                        }
                        let (loads, denarii) = self.sales.entry(*resource).or_default();
                        *loads += i64::from(*quantity);
                        *denarii += i64::from(*quantity) * i64::from(*unit_price);
                    }
                }
                Err(broadcast::error::TryRecvError::Lagged(lost)) => panic!("{lost} updates lost"),
                Err(_) => return,
            }
        }
    }

    /// So many hours of the life of a city.
    fn live(&mut self, index: usize, part: f64, is_away: bool) {
        let player = &mut self.players[index];
        let Size { taxes, wages, .. } = *player.size;
        let full = player.size.full();
        // whoever is away loses nothing
        let gain = (taxes * taxes_percent() / 100.0 - wages) * part;
        let gain = if is_away { gain.max(0.0) } else { gain };
        player.treasury += gain;
        player.profit += gain;
        player.lived += part;
        for (&mine, &rate) in &player.mines {
            let stored = player.stored.entry(mine).or_default();
            *stored = full.min(*stored + rate * part).max(*stored);
        }
        for &(good, raw, rate) in &player.crafts {
            let room = full - player.stored.get(&good).unwrap_or(&0.0);
            let has = player.stored.entry(raw).or_default();
            let made = (rate * part).min(*has).min(room.max(0.0));
            *has -= made;
            player.idle += rate * part - made;
            *player.stored.entry(good).or_default() += made;
        }
        for (resource, need) in &player.needs {
            // what the workshops take was counted above
            let taken: f64 = player.crafts.iter().filter(|craft| craft.1 == *resource).map(|craft| craft.2).sum();
            let need = (need - taken).max(0.0);
            let stored = player.stored.entry(*resource).or_default();
            let used = (need * part).min(*stored);
            *stored -= used;
            player.missing += need * part - used;
        }
    }

    /// Ten minutes of somebody who plays.
    async fn play(&mut self, index: usize) {
        self.answer(index).await;
        if self.haggles {
            self.haggle(index).await;
        }
        self.hear();
        self.live(index, 1.0 / STEPS_PER_HOUR as f64, false);
        let player = &mut self.players[index];
        if self.haggles {
            // more than a year has gone by
            let tribute = (player.profit * 0.25).max(0.0);
            player.treasury -= tribute;
            player.tribute += tribute;
            player.profit = 0.0;
        }
        let needs = player.needs.clone();
        let goods: Vec<Resource> = player.stored.keys().copied().collect();
        let city = player.governor.1;
        let haggles = self.haggles;
        if haggles {
            goods.iter().for_each(|&resource| {
                player.asks.entry(resource).or_insert(110);
            });
            needs.keys().for_each(|&resource| {
                player.bids.entry(resource).or_insert(100);
            });
        }
        let (asks, bids) = (player.asks.clone(), player.bids.clone());
        // without haggling, the prices that somebody without patience takes
        let ask = |resource: Resource| if haggles { asks[&resource] } else { 90 };
        let bid = |resource: Resource| if haggles { bids[&resource] } else { 125 };

        let mut others: BTreeMap<(Resource, bool), i64> = BTreeMap::new();
        let sql = "select resource, is_sell, unit_price, remaining from orders where is_open and city <> $1";
        for row in self.scene.client.query(sql, &[&city]).await.unwrap() {
            let (resource, is_sell, price) = (row.get::<_, i16>(0) as Resource, row.get(1), row.get::<_, i32>(2));
            let buy_at = bids.get(&resource).copied().unwrap_or(125);
            let sell_at = asks.get(&resource).copied().unwrap_or(90);
            if if is_sell { price <= base(resource, buy_at) } else { price >= base(resource, sell_at) } {
                *others.entry((resource, is_sell)).or_default() += i64::from(row.get::<_, i32>(3));
            }
        }
        for resource in goods {
            let kept = needs.get(&resource).map_or(0.0, |need| need * 0.75);
            let mut spare = (self.players[index].stored[&resource] - kept) as i32;
            let wanted = others.get(&(resource, false)).copied().unwrap_or(0) as i32;
            if spare >= 4 && wanted > 0 {
                self.order(index, Side::Sell, resource, spare.min(wanted), ask(resource)).await;
                spare -= spare.min(wanted);
            }
            if spare >= 4 {
                spare -= self.rome(index, Side::Sell, resource, spare).await;
            }
            let sql = "select count(*) from orders where city = $1 and resource = $2";
            let row = self.scene.client.query_one(sql, &[&city, &i16::from(resource)]).await.unwrap();
            if haggles && spare >= 4 {
                self.order(index, Side::Sell, resource, spare.min(200), ask(resource)).await;
            } else if spare >= 20 && row.get::<_, i64>(0) == 0 {
                self.order(index, Side::Sell, resource, 20, 110).await;
            }
        }
        for (resource, need) in needs {
            let player = &self.players[index];
            if player.mines.contains_key(&resource) || player.crafts.iter().any(|(good, ..)| *good == resource) {
                continue;
            }
            let has = player.stored.get(&resource).unwrap_or(&0.0) + player.coming.get(&resource).unwrap_or(&0.0);
            let mut short = (need * 0.75 - has).ceil() as i32;
            let offered = others.get(&(resource, true)).copied().unwrap_or(0) as i32;
            let offered = if haggles { 200 } else { offered };
            let bought = short.min(offered).min((player.treasury / f64::from(base(resource, bid(resource)))) as i32);
            if haggles && bought > 0 {
                // Rome is dear: only for what is missing now
                self.order(index, Side::Buy, resource, bought, bid(resource)).await;
                short = (need * 0.25 - has).ceil() as i32;
            } else if bought > 0 {
                *self.players[index].coming.entry(resource).or_default() += f64::from(bought);
                self.order(index, Side::Buy, resource, bought, 125).await;
                short -= bought;
            }
            if short > 0 && self.players[index].treasury > f64::from(short * base(resource, 200)) {
                let bought = self.rome(index, Side::Buy, resource, short).await;
                if !haggles {
                    *self.players[index].coming.entry(resource).or_default() += f64::from(bought);
                }
            }
        }
        let player = &mut self.players[index];
        player.lowest = player.lowest.min(player.treasury);
        self.hear();
    }

    async fn pass(&mut self) {
        for step in 0..24 * STEPS_PER_HOUR {
            let hour = step / STEPS_PER_HOUR;
            let mut is_played = false;
            for index in 0..self.players.len() {
                if (0..3).any(|played| (self.players[index].arrives + played) % 24 == hour) {
                    self.play(index).await;
                    is_played = true;
                } else if self.haggles {
                    self.live(index, ABSENCE_SPEED / STEPS_PER_HOUR as f64, true);
                }
            }
            if is_played {
                self.look().await;
            }
            self.scene.after(STEP, 120).await;
            self.hear();
        }
        for index in 0..self.players.len() {
            self.answer(index).await;
        }
        self.scene.check().await;
    }

    async fn look(&mut self) {
        self.looks += 1;
        let sql = "select distinct resource, is_sell from orders o join cities c on c.id = o.city
                   where c.neighbour > 0 and o.is_open";
        let rows = self.scene.client.query(sql, &[]).await.unwrap();
        let left: BTreeSet<(Resource, bool)> =
            rows.iter().map(|row| (row.get::<_, i16>(0) as Resource, row.get(1))).collect();
        for good in &GOODS {
            for key in [(good.id, false), (good.id, true)] {
                *self.sold_out.entry(key).or_default() += usize::from(!left.contains(&key));
            }
        }
    }

    /// Loads that the neighbours bought and sold.
    async fn neighbours(&self, resource: Resource) -> (i64, i64) {
        let sql = "select coalesce(sum(greatest(moved, 0)), 0)::bigint, coalesce(sum(greatest(-moved, 0)), 0)::bigint
                   from (select sum(balance) as moved from ledger_accounts l join cities c on c.id = l.city
                         where c.neighbour > 0 and l.kind in (0, 3, 4) and l.commodity = $1 group by c.id) a";
        let row = self.scene.client.query_one(sql, &[&i16::from(resource)]).await.unwrap();
        (row.get(0), row.get(1))
    }

    async fn report(&self) {
        let count = self.players.len() as f64;
        let hours = count * 3.0;
        let mean = |value: fn(&Player) -> f64| self.players.iter().map(value).sum::<f64>() / hours;
        println!("== {count} cities of players, each hour that one of them is played ==");
        println!(
            "denarii: {:.0} from sales, {:.0} from taxes, {:.0} for purchases, {:.0} for wages. {} of {count} have more than at first, \
             the poorest once had {:.0}",
            mean(|player| player.income),
            mean(|player| player.size.taxes * 3.0),
            mean(|player| player.spent),
            mean(|player| player.size.wages * 3.0),
            self.players.iter().filter(|player| player.treasury > player.size.denarii).count(),
            self.players.iter().map(|player| player.lowest).fold(f64::MAX, f64::min),
        );
        println!(
            "workshops idle {:.0} %, needs of the houses not met {:.0} loads",
            mean(|player| player.idle / player.crafts.iter().map(|(.., rate)| rate).sum::<f64>()) * 100.0,
            mean(|player| player.missing)
        );
        for player in self.players.iter().take(3) {
            let Player { crafts, mines, treasury, lowest, income, spent, idle, missing, .. } = player;
            println!(
                "  makes {crafts:?} from {mines:?}: {treasury:.0} denarii, never less than {lowest:.0}, {income:.0} in, \
                 {spent:.0} out, {idle:.0} not made, {missing:.0} missing"
            );
        }
        println!("Rome bought {} loads and sold {}", self.rome.bought, self.rome.sold);
        let net = "select sum(balance)::bigint from ledger_accounts l join cities c on c.id = l.city
                   where c.neighbour > 0 and l.kind in (0, 2) and l.commodity = 0";
        println!("denarii that the neighbours brought into the empire: {}", -self.scene.number(net).await);
        for good in &GOODS {
            let (bought, sold) = self.neighbours(good.id).await;
            let quota = config().goods[good.name];
            let share = |moved: i64, quota: i32, is_sell: bool| match quota {
                0 => "-".to_owned(),
                _ => {
                    let nothing = self.sold_out[&(good.id, is_sell)] * 100 / self.looks;
                    format!("{moved} ({} %), nothing left {nothing} %", moved * 100 / (24 * i64::from(quota)))
                }
            };
            let (bought, sold) = (share(bought, quota.buys, false), share(sold, quota.sells, true));
            println!("{:>12}: they buy {bought:>32}, sell {sold:>32}", good.name);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn two_players_can_live() {
    let mut day = Day::new(2, std::slice::from_ref(&SMALL), false).await;
    day.pass().await;
    day.report().await;
    for player in &day.players {
        assert!(player.treasury > SMALL.denarii && player.lowest > 0.0, "{} denarii", player.treasury);
        assert!(player.idle < MINE, "{} loads not made", player.idle);
        assert!(player.missing < HOUSEHOLD, "{} loads missing", player.missing);
    }
}

/// Where the denarii of an empire come from and go to in a day, and who gets them.
impl Day {
    async fn books(&self) {
        let sum = |value: fn(&Player) -> f64| self.players.iter().map(value).sum::<f64>();
        let count = self.players.len();
        let each = |denarii: f64| (denarii / count as f64).round();
        let net = "select sum(balance)::bigint from ledger_accounts l join cities c on c.id = l.city
                   where c.neighbour > 0 and l.kind in (0, 2) and l.commodity = 0";
        let neighbours = -self.scene.number(net).await as f64;
        let people = sum(|player| (player.size.taxes * taxes_percent() / 100.0 - player.size.wages) * 3.0)
            + sum(|player| {
                let away = player.lived - 3.0;
                ((player.size.taxes * taxes_percent() / 100.0 - player.size.wages) * away).max(0.0)
            });
        let tribute = sum(|player| player.tribute);
        println!(
            "\n{count} cities, denarii that each one had more in a day: {:.0} = {:.0} from its people, {:.0} from the neighbours, \
             {:.0} from Rome, less {:.0} of tribute",
            each(people + neighbours + self.rome.paid - self.rome.got - tribute),
            each(people),
            each(neighbours),
            each(self.rome.paid - self.rome.got),
            each(tribute),
        );
        let (mut sold, mut to_neighbours) = (0.0, 0.0);
        let mut deals = String::new();
        for good in &GOODS {
            let (loads, denarii) = self.sales.get(&good.id).copied().unwrap_or_default();
            let (bought, _) = self.neighbours(good.id).await;
            let mean = |of: fn(&Player) -> &BTreeMap<Resource, i32>| {
                let all: Vec<i32> =
                    self.players.iter().filter_map(|player| of(player).get(&good.id).copied()).collect();
                match all.len() as i32 {
                    0 => "-".to_owned(),
                    count => (all.iter().sum::<i32>() / count).to_string(),
                }
            };
            if loads > 0 {
                let price = denarii as f64 / loads as f64;
                sold += denarii as f64;
                to_neighbours += bought as f64 * price;
                deals += &format!(
                    "\n    {:>10}: {loads:6} loads sold at {:3.0} % of the price, {:3.0} % of them to other players. At the end sellers \
                     ask {} % and buyers offer {} %",
                    good.name,
                    price * 100.0 / f64::from(good.price),
                    (loads - bought) as f64 * 100.0 / loads as f64,
                    mean(|player| &player.asks),
                    mean(|player| &player.bids),
                );
            }
        }
        println!(
            "  players sold for {:.0} each in the market, {:.0} % of it to other players. {:.0} % of what the workshops can make was \
             not made{deals}",
            each(sold),
            (sold - to_neighbours) * 100.0 / f64::max(sold, 1.0),
            each(sum(|player| {
                player.idle * 100.0 / player.crafts.iter().map(|(.., rate)| rate * player.lived).sum::<f64>().max(1.0)
            })),
        );
        for size in STAGES.iter().filter(|size| self.players.iter().any(|player| player.size.name == size.name)) {
            let mut gains: Vec<(f64, &Player)> = (self.players.iter())
                .filter(|player| player.size.name == size.name)
                .map(|player| (player.treasury - size.denarii, player))
                .collect();
            gains.sort_by(|a, b| a.0.total_cmp(&b.0));
            let has = |resources: &[Resource]| {
                let (with, without): (Vec<_>, Vec<_>) =
                    gains.iter().partition(|(_, player)| resources.iter().any(|r| player.land.contains(r)));
                let mean = |list: &[&(f64, &Player)]| list.iter().map(|gain| gain.0).sum::<f64>() / list.len() as f64;
                match (with.len(), without.len()) {
                    (0, _) | (_, 0) => "-".to_owned(),
                    (some, others) => format!("{:.0} ({some}) / {:.0} ({others})", mean(&with), mean(&without)),
                }
            };
            println!(
                "  {:>7} cities have {:.0} to {:.0} more, half of them more than {:.0}. With / without iron {}, marble {}, gold {}",
                size.name,
                gains[0].0,
                gains[gains.len() - 1].0,
                gains[gains.len() / 2].0,
                has(&[10]),
                has(&[11]),
                has(&[12]),
            );
        }
    }
}

/// Cities of every stage, whose players look for their own prices. For other numbers of them: `CITIES=1,2,5`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, it takes some minutes"]
async fn an_empire() {
    let counts = std::env::var("CITIES").unwrap_or_else(|_| "1,2,5,10,30,100".to_owned());
    for count in counts.split(',') {
        let mut day = Day::new(count.parse().expect("a number"), &STAGES, true).await;
        day.pass().await;
        day.books().await;
    }
}

/// What each land of the atlas gives, and what all that the neighbours and Rome buy of it is worth.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement"]
async fn lands() {
    let scene = Scene::new(0).await;
    add_the_atlas(&scene).await;
    let quota = config();
    type Kind = (Vec<(f64, f64)>, BTreeMap<Resource, usize>);
    let mut kinds: BTreeMap<String, Kind> = BTreeMap::new();
    for row in scene.client.query("select map, produces from slots", &[]).await.unwrap() {
        let kind = row.get::<_, &str>(0).trim_start_matches("land:").split('-').next().unwrap().to_owned();
        let land: Vec<Resource> = row.get::<_, Vec<i16>>(1).into_iter().map(|resource| resource as Resource).collect();
        let bought = |resource: Resource| {
            let good = GOODS.iter().find(|good| good.id == resource).unwrap();
            f64::from(quota.goods[good.name].buys * good.at(quota.buys_at_percent))
        };
        let raw: f64 = land.iter().map(|&resource| bought(resource)).sum();
        let crafts: f64 = CRAFTS.iter().filter(|(_, raw)| land.contains(raw)).map(|&(good, _)| bought(good)).sum();
        let (values, resources) = kinds.entry(kind).or_default();
        values.push((raw, crafts));
        land.iter().for_each(|&resource| *resources.entry(resource).or_default() += 1);
    }
    println!("land       places | denarii per hour that the neighbours pay for its raw materials, and for what is made of them");
    for (kind, (values, resources)) in kinds {
        let count = values.len();
        let mean = |value: fn(&(f64, f64)) -> f64| values.iter().map(value).sum::<f64>() / count as f64;
        let places = GOODS.iter().filter_map(|good| Some((good.name, resources.get(&good.id)?)));
        let names: Vec<String> = places.map(|(name, places)| format!("{name} {} %", places * 100 / count)).collect();
        println!(
            "{kind:10} {count:6} | {:6.0} {:6.0} | {}",
            mean(|value| value.0),
            mean(|value| value.1),
            names.join(", ")
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, it takes some minutes"]
async fn a_day() {
    for count in [2, 10, 60] {
        let mut day = Day::new(count, std::slice::from_ref(&SMALL), false).await;
        day.pass().await;
        day.report().await;
    }
}
