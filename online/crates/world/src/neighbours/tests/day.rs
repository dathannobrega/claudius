//! A day of an empire whose players play three hours each, with the rules of the server, its numbers and the lands of its
//! atlas. The cities are only numbers here: what `sim-sys/tests/livelihood.rs` sees in a real one. The table:
//! `cargo test --release -p claudius-world --lib neighbours::tests::day -- --ignored --nocapture`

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
/// Loads per hour of a mine, or of two workshops.
const MINE: f64 = 70.0;
/// Of a city of 1000 people, per hour.
const WAGES: f64 = 8000.0;
/// Half of what houses that need these goods pay at 7 %: not all of them see the collector.
const TAXES: f64 = 6000.0;
/// Of each good that a house of this size uses: some 14 houses for 70 people, twice in each of the 90 months. Wine is for villas.
const HOUSEHOLD: f64 = 25.0;
const FOR_HOUSES: [Resource; 3] = [15, 16, 17];
const FOOD: f64 = 40.0;
/// What it has when the day begins.
const DENARII: f64 = 5000.0;
/// Then the workshops stop, because nothing more fits in the warehouses.
const FULL: f64 = 60.0;
/// What two workshops may make, and from what.
const CRAFTS: [(Resource, Resource); 4] = [(15, 6), (16, 7), (17, 8), (18, 9)];
const FOODS: std::ops::RangeInclusive<Resource> = 1..=5;
/// The hours at which they come, one player after the other: most of them in the evening.
const ARRIVALS: [usize; 12] = [19, 20, 21, 18, 20, 12, 14, 19, 9, 21, 16, 22];

fn base(resource: Resource, percent: i32) -> i32 {
    GOODS.iter().find(|good| good.id == resource).unwrap().at(percent)
}

struct Player {
    governor: Governor,
    arrives: usize,
    /// The goods that it makes, with their raw materials and the loads per hour: two to sell, and what its houses use.
    crafts: Vec<(Resource, Resource, f64)>,
    /// What it takes from its land.
    mines: Vec<Resource>,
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
}

#[derive(Default)]
struct Rome {
    bought: i64,
    sold: i64,
}

struct Day {
    scene: Scene,
    players: Vec<Player>,
    rome: Rome,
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
    async fn new(count: usize) -> Day {
        let scene = Scene::new(0).await;
        add_the_atlas(&scene).await;
        let mut day = Day { scene, players: Vec::new(), rome: Rome::default(), looks: 0, sold_out: BTreeMap::new() };
        let is_free = "not exists (select 1 from cities c where c.slot = s.id)";
        for index in 0..count {
            // somewhere else each time, but always the same
            let sql = format!("select id, produces from slots s where {is_free} order by id * 7919 % 1009 limit 1");
            let row = day.scene.client.query_one(&sql, &[]).await.unwrap();
            let land = row.get::<_, Vec<i16>>(1).into_iter().map(|resource| resource as Resource).collect();
            let governor = day.scene.player(row.get(0)).await;
            let player = day.plan(governor, land, ARRIVALS[index % ARRIVALS.len()]);
            day.players.push(player);
            if index == 0 {
                day.scene.settle().await;
            }
        }
        day
    }

    /// Whoever comes makes what the fewest others make and is worth most.
    fn plan(&self, governor: Governor, land: Vec<Resource>, arrives: usize) -> Player {
        let mut crafts = CRAFTS.to_vec();
        let merit = |&(good, raw): &(Resource, Resource)| {
            let sells = |player: &&Player| player.crafts.contains(&(good, raw, MINE));
            let others = self.players.iter().filter(sells).count() as i32;
            let cost = if land.contains(&raw) { 0 } else { base(raw, 125) };
            -(base(good, 90) - cost) / (1 + others)
        };
        crafts.sort_by_key(merit);
        let is_sold = |index: usize| index < 2;
        let crafts: Vec<(Resource, Resource, f64)> = crafts
            .into_iter()
            .enumerate()
            .filter(|(index, (good, _))| is_sold(*index) || FOR_HOUSES.contains(good))
            .map(|(index, (good, raw))| (good, raw, if is_sold(index) { MINE } else { HOUSEHOLD }))
            .collect();
        let mut mines: Vec<Resource> =
            crafts.iter().map(|(_, raw, _)| *raw).filter(|raw| land.contains(raw)).chain([10, 11, 12]).collect();
        mines.retain(|resource| land.contains(resource));
        let mut needs = BTreeMap::new();
        for good in FOR_HOUSES {
            needs.insert(good, HOUSEHOLD);
        }
        for (_, raw, rate) in &crafts {
            needs.insert(*raw, *rate);
        }
        // its own farms give one of them
        if land.iter().filter(|resource| FOODS.contains(resource)).count() < 2 {
            needs.insert(FOODS.into_iter().find(|food| !land.contains(food)).unwrap(), FOOD);
        }
        // as somebody who played yesterday left it
        let stored = needs.iter().map(|(resource, need)| (*resource, need / 2.0)).collect();
        Player {
            governor,
            arrives,
            crafts,
            mines,
            needs,
            stored,
            coming: BTreeMap::new(),
            treasury: DENARII,
            lowest: DENARII,
            income: 0.0,
            spent: 0.0,
            idle: 0.0,
            missing: 0.0,
        }
    }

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
                    continue;
                }
                SYS_TREASURY_DEBIT => {
                    player.treasury -= f64::from(args[2]);
                    player.spent += f64::from(args[2]);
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
        let name = GOODS.iter().find(|good| good.id == resource).unwrap().name;
        let Quota { buys, sells } = rome.quota(&rome.goods[name], row.get(0));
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
        quantity
    }

    /// Ten minutes of somebody who plays.
    async fn play(&mut self, index: usize) {
        self.answer(index).await;
        let part = 1.0 / STEPS_PER_HOUR as f64;
        let player = &mut self.players[index];
        player.treasury += (TAXES - WAGES) * part;
        for &mine in &player.mines {
            let stored = player.stored.entry(mine).or_default();
            *stored = FULL.min(*stored + MINE * part).max(*stored);
        }
        for &(good, raw, rate) in &player.crafts {
            let room = FULL - player.stored.get(&good).unwrap_or(&0.0);
            let has = player.stored.entry(raw).or_default();
            let made = (rate * part).min(*has).min(room.max(0.0));
            *has -= made;
            player.idle += rate * part - made;
            *player.stored.entry(good).or_default() += made;
        }
        let is_raw = |resource: &Resource| player.crafts.iter().any(|(_, raw, _)| raw == resource);
        for (resource, need) in player.needs.iter().filter(|(resource, _)| !is_raw(resource)) {
            let stored = player.stored.entry(*resource).or_default();
            let used = (need * part).min(*stored);
            *stored -= used;
            player.missing += need * part - used;
        }
        let needs = player.needs.clone();
        let goods: Vec<Resource> = player.stored.keys().copied().collect();
        let city = player.governor.1;

        // what others want and offer, at the prices that somebody without patience takes
        let mut others: BTreeMap<(Resource, bool), i64> = BTreeMap::new();
        let sql = "select resource, is_sell, unit_price, remaining from orders where is_open and city <> $1";
        for row in self.scene.client.query(sql, &[&city]).await.unwrap() {
            let (resource, is_sell, price) = (row.get::<_, i16>(0) as Resource, row.get(1), row.get::<_, i32>(2));
            if if is_sell { price <= base(resource, 125) } else { price >= base(resource, 90) } {
                *others.entry((resource, is_sell)).or_default() += i64::from(row.get::<_, i32>(3));
            }
        }
        for resource in goods {
            let kept = needs.get(&resource).map_or(0.0, |need| need * 0.75);
            let mut spare = (self.players[index].stored[&resource] - kept) as i32;
            let wanted = others.get(&(resource, false)).copied().unwrap_or(0) as i32;
            if spare >= 4 && wanted > 0 {
                self.order(index, Side::Sell, resource, spare.min(wanted), 90).await;
                spare -= spare.min(wanted);
            }
            if spare >= 4 {
                spare -= self.rome(index, Side::Sell, resource, spare).await;
            }
            let sql = "select count(*) from orders where city = $1 and resource = $2";
            let row = self.scene.client.query_one(sql, &[&city, &i16::from(resource)]).await.unwrap();
            if spare >= 20 && row.get::<_, i64>(0) == 0 {
                self.order(index, Side::Sell, resource, 20, 110).await;
            }
        }
        for (resource, need) in needs {
            let player = &self.players[index];
            if player.mines.contains(&resource) || player.crafts.iter().any(|(good, ..)| *good == resource) {
                continue;
            }
            let has = player.stored.get(&resource).unwrap_or(&0.0) + player.coming.get(&resource).unwrap_or(&0.0);
            let mut short = (need * 0.75 - has).ceil() as i32;
            let offered = others.get(&(resource, true)).copied().unwrap_or(0) as i32;
            let bought = short.min(offered).min((player.treasury / f64::from(base(resource, 125))) as i32);
            if bought > 0 {
                *self.players[index].coming.entry(resource).or_default() += f64::from(bought);
                self.order(index, Side::Buy, resource, bought, 125).await;
                short -= bought;
            }
            if short > 0 && self.players[index].treasury > f64::from(short * base(resource, 200)) {
                let bought = self.rome(index, Side::Buy, resource, short).await;
                *self.players[index].coming.entry(resource).or_default() += f64::from(bought);
            }
        }
        let player = &mut self.players[index];
        player.lowest = player.lowest.min(player.treasury);
    }

    async fn pass(&mut self) {
        for step in 0..24 * STEPS_PER_HOUR {
            let hour = step / STEPS_PER_HOUR;
            let mut is_played = false;
            for index in 0..self.players.len() {
                if (0..3).any(|played| (self.players[index].arrives + played) % 24 == hour) {
                    self.play(index).await;
                    is_played = true;
                }
            }
            if is_played {
                self.look().await;
            }
            self.scene.after(STEP, 120).await;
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
            "denarii: {:.0} from sales, {TAXES:.0} from taxes, {:.0} for purchases, {WAGES:.0} for wages. {} of {count} have more than at first, \
             the poorest once had {:.0}",
            mean(|player| player.income),
            mean(|player| player.spent),
            self.players.iter().filter(|player| player.treasury > DENARII).count(),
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
    let mut day = Day::new(2).await;
    day.pass().await;
    day.report().await;
    for player in &day.players {
        assert!(player.treasury > DENARII && player.lowest > 0.0, "{} denarii", player.treasury);
        assert!(player.idle < MINE, "{} loads not made", player.idle);
        assert!(player.missing < HOUSEHOLD, "{} loads missing", player.missing);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement, it takes some minutes"]
async fn a_day() {
    for count in [2, 10, 60] {
        let mut day = Day::new(count).await;
        day.pass().await;
        day.report().await;
    }
}
