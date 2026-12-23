//! Governors who do whatever comes to their minds, with crashes in the middle.

use super::scene::{mine, Governor, Scene, DAY, DENARII, HOUR};
use crate::empire::Outgoing;
use crate::works;
use claudius_protocol::*;
use std::collections::HashMap;

struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }
}

/// What a player knows after hearing everything since he connected.
struct Listener {
    account: AccountId,
    known: HashMap<&'static str, WorkUpdate>,
}

impl Listener {
    fn hear(&mut self, update: WorkUpdate) {
        let what = match update {
            WorkUpdate::Work(_) | WorkUpdate::NoWork => "work",
            WorkUpdate::Mine { .. } => "mine",
            WorkUpdate::Monuments(_) => "monuments",
        };
        self.known.insert(what, update);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_and_everybody_knows_it() {
    let seed: u64 = std::env::var("CLAUDIUS_FUZZ_SEED").map_or(1, |seed| seed.parse().unwrap());
    let steps = std::env::var("CLAUDIUS_FUZZ_STEPS").map_or(700, |steps| steps.parse().unwrap());
    let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut scene = Scene::new().await;
    let mut governors: Vec<Governor> = Vec::new();
    for index in 0..6 {
        governors.push(scene.governor(&format!("Governor {index}"), 400 + index * 1500).await);
    }
    scene.after(1).await;
    scene.outgoing();
    let mut listeners = Vec::new();
    for (account, _) in &governors {
        let mut listener = Listener { account: *account, known: HashMap::new() };
        scene.snapshot(*account).await.into_iter().for_each(|update| listener.hear(update));
        listeners.push(listener);
    }
    let mut waiting = Vec::new();
    let mut gifts = 0;
    for step in 0..steps {
        let governor = governors[random.below(6) as usize];
        match random.below(12) {
            0..=5 => {
                let needs = scene.work().await.map(|work| work.needs).unwrap_or_default();
                let any = needs.get(random.below(4) as usize).map_or(1, |need| need.resource);
                let quantity = if any == DENARII { 40_000 } else { 200 };
                let quantity = random.below(quantity) as i32;
                if random.below(5) == 0 {
                    // the server dies before the commit
                    let mut unit = scene.unit().await;
                    let what = WorkRequest::Give { city: governor.1, resource: any, quantity };
                    let _ = works::handle_request(&mut unit, governor.0, what).await.unwrap();
                    drop(unit);
                } else {
                    gifts += scene.ask(governor, any, quantity).await.is_ok() as i32;
                }
                waiting.extend(scene.inbox(governor.1).await.into_iter().map(|input| (governor.1, input)));
            }
            6..=9 if !waiting.is_empty() => {
                let (city, input) = waiting.swap_remove(random.below(waiting.len() as u64) as usize);
                let is_debit = input.args.len() == 3;
                let amount = *input.args.get(if is_debit { 2 } else { 3 }).unwrap();
                // denarii are all or nothing
                let given = match random.below(6) {
                    0 => 0,
                    1 if !is_debit => random.below(amount as u64 + 1) as i32,
                    _ => amount,
                };
                let event = scene.answer(city, &input, given).await;
                if random.below(3) == 0 {
                    scene.event(city, &event).await;
                }
            }
            10 => scene.after(random.below(6 * HOUR as u64) as i64).await,
            11 => scene.after(random.below(3 * DAY as u64) as i64).await,
            _ => {}
        }
        for outgoing in scene.outgoing() {
            match outgoing {
                Outgoing::World(WorldUpdate::Works(update)) => {
                    listeners.iter_mut().for_each(|listener| listener.hear(update.clone()));
                }
                Outgoing::Private(account, WorldUpdate::Works(update)) => {
                    listeners.iter_mut().filter(|one| one.account == account).for_each(|one| one.hear(update.clone()));
                }
                _ => {}
            }
        }
        for listener in &listeners {
            for update in scene.snapshot(listener.account).await {
                match &update {
                    WorkUpdate::Mine { .. } => {
                        assert_eq!(mine(&listener.known["mine"]), mine(&update), "step {step} of the seed {seed}");
                    }
                    WorkUpdate::Monuments(_) => assert_eq!(listener.known["monuments"], update, "step {step}, {seed}"),
                    _ => assert_eq!(listener.known["work"], update, "step {step} of the seed {seed}"),
                }
            }
        }
        if step % 50 == 0 {
            scene.check().await;
        }
    }
    scene.check().await;
    let sql = "select count(*) filter (where finished is not null), count(*) from work_stages";
    let row = scene.client.query_one(sql, &[]).await.unwrap();
    println!("{gifts} gifts, {} of {} stages ready", row.get::<_, i64>(0), row.get::<_, i64>(1));
    assert!(steps < 700 || (row.get::<_, i64>(0) >= 3 && gifts > 50));
}
