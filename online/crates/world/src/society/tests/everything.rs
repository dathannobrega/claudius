//! Some players, thousands of random requests, sensible and not, and whoever was there all the time knows the same as somebody
//! who connects now, and nothing that is not for them.
//!
//! `CLAUDIUS_FUZZ_SEED` repeats one run and `CLAUDIUS_FUZZ_STEPS` makes it longer.

use super::Scene;
use crate::empire::Outgoing;
use crate::society::config;
use crate::war::tests::scene::{Governor, DAY, HOUR};
use claudius_protocol::{AccountId, Conversation, SocietyRequest, SocietyUpdate, WorldUpdate};
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};
use std::collections::BTreeMap;

const PLAYERS: usize = 6;

struct World {
    scene: Scene,
    random: StdRng,
    governors: [Governor; PLAYERS],
    /// Requests of each kind that were done, by the name of the request.
    done: BTreeMap<String, u32>,
    refused: u32,
}

impl World {
    /// Mostly somebody who exists.
    fn anybody(&mut self) -> AccountId {
        match self.random.random_range(0..30) {
            0 => 0,
            1 => -1,
            2 => self.random.random(),
            _ => self.governors[self.random.random_range(0..PLAYERS)].0,
        }
    }

    fn any_conversation(&mut self) -> Conversation {
        match self.random.random_ratio(1, 3) {
            true => Conversation::Alliance,
            false => Conversation::Player(self.anybody()),
        }
    }

    /// With who made it and who got it. Not always an open one.
    async fn any_proposal(&mut self) -> (i64, AccountId, AccountId) {
        let sql = "select id, sender, receiver from proposals order by closed <> $1, md5(id::text || $2) limit 1";
        let (closed, order) = (self.random.random_ratio(1, 10), self.random.random::<u32>().to_string());
        let row = self.scene.client.query_opt(sql, &[&closed, &order]).await.unwrap();
        row.map_or((7, 7, 7), |row| (row.get(0), row.get(1), row.get(2)))
    }

    /// Who asks for it is the right one more often than not.
    async fn request(&mut self) -> (AccountId, SocietyRequest) {
        let mut by = self.governors[self.random.random_range(0..PLAYERS)].0;
        let is_right = self.random.random_ratio(3, 4);
        let account = self.anybody();
        let request = match self.random.random_range(0..100) {
            0..15 => SocietyRequest::OfferPact { to: account },
            15..19 => SocietyRequest::EndPact { with: account },
            19..42 => {
                let (proposal, _, receiver) = self.any_proposal().await;
                by = if is_right { receiver } else { by };
                SocietyRequest::Answer { proposal, accept: self.random.random_ratio(4, 5) }
            }
            42..44 => {
                let (proposal, sender, _) = self.any_proposal().await;
                by = if is_right { sender } else { by };
                SocietyRequest::Withdraw { proposal }
            }
            44..50 => SocietyRequest::FoundAlliance { name: format!("Pax {}", self.random.random_range(0..4)) },
            50..64 => SocietyRequest::Invite { to: account },
            64..67 => SocietyRequest::LeaveAlliance,
            67..70 => {
                let alliances = self.scene.all_alliances().await;
                let large = alliances.values().find(|alliance| alliance.members.len() > 1).filter(|_| is_right);
                let Some(alliance) = large else { return (by, SocietyRequest::RemoveMember { account }) };
                let member = alliance.members.iter().find(|member| **member != alliance.founder);
                by = alliance.founder;
                SocietyRequest::RemoveMember { account: *member.unwrap() }
            }
            70..84 => {
                let text = if self.random.random_ratio(1, 20) { "\u{200b}" } else { "ave" };
                SocietyRequest::SendMessage { to: self.any_conversation(), text: text.into() }
            }
            84..90 => {
                let known = if self.random.random() { 0 } else { self.random.random_range(-5..500) };
                SocietyRequest::ReadMessages { with: self.any_conversation(), known }
            }
            90..94 => SocietyRequest::Silence { account, silent: self.random.random_ratio(1, 3) },
            _ => {
                let [(owner, from), (_, to)] = [(); 2].map(|()| self.governors[self.random.random_range(0..PLAYERS)]);
                by = if is_right { owner } else { by };
                SocietyRequest::SendGoods { from, to, resource: 1, quantity: self.random.random_range(0..50) }
            }
        };
        (by, request)
    }

    async fn step(&mut self) {
        if self.random.random_ratio(1, 12) {
            let longest = if self.random.random_ratio(1, 4) { 2 * DAY } else { HOUR };
            let seconds = self.random.random_range(0..longest);
            self.scene.skip(seconds).await;
        } else {
            let (account, request) = self.request().await;
            let name = format!("{request:?}");
            let name = name.split([' ', '{']).next().unwrap().to_string();
            match self.scene.ask(account, request).await {
                Ok(()) => *self.done.entry(name).or_default() += 1,
                Err(_) => self.refused += 1,
            }
        }
        self.check_secrets().await;
    }

    /// Whoever got a message is in its conversation.
    async fn check_secrets(&mut self) {
        for outgoing in self.scene.listen() {
            let (account, messages) = match outgoing {
                Outgoing::Private(account, WorldUpdate::Society(SocietyUpdate::Message(message))) => {
                    (account, vec![message])
                }
                Outgoing::Private(account, WorldUpdate::Society(SocietyUpdate::History(messages))) => {
                    (account, messages)
                }
                _ => continue,
            };
            for message in messages {
                let sql = "select one, other, author from messages where id = $1";
                let row = self.scene.client.query_one(sql, &[&message.id]).await.unwrap();
                let (one, other, author): (i64, i64, i64) = (row.get(0), row.get(1), row.get(2));
                assert_eq!(message.author, author);
                match message.with {
                    Conversation::Player(with) => assert_eq!((one, other), (account.min(with), account.max(with))),
                    Conversation::Alliance => {
                        assert_eq!(one, 0);
                        let alliance = self.scene.all_alliances().await.remove(&other).expect("an alliance");
                        assert!(alliance.members.contains(&account), "{account} is not in {alliance:?}");
                    }
                }
            }
        }
    }

    /// What must be true whatever they do.
    async fn check(&mut self) {
        let accounts = self.governors.map(|(account, _)| account);
        self.scene.check_views(&accounts).await;
        for alliance in self.scene.all_alliances().await.into_values() {
            assert!(alliance.members.contains(&alliance.founder), "{alliance:?}");
            assert!(alliance.members.len() <= config().max_members as usize);
            for pair in alliance.members.windows(2) {
                assert!(self.scene.are_at_peace(pair[0], pair[1]).await);
            }
        }
        let sql = "select count(*) from proposals p where not closed and alliance is not null and not exists
                       (select 1 from alliance_members m where m.account = p.sender and m.alliance = p.alliance)";
        assert_eq!(self.scene.number(sql).await, 0, "invitations of nobody");
        self.scene.check().await;
    }
}

async fn run(default_seed: u64) {
    let number = |name: &str| std::env::var(name).ok().map(|text| text.parse::<u64>().expect("a number"));
    let seed = number("CLAUDIUS_FUZZ_SEED").unwrap_or(default_seed);
    let steps = number("CLAUDIUS_FUZZ_STEPS").unwrap_or(2000);
    println!("seed {seed}, {steps} steps");
    let scene = Scene::new().await;
    let governors = scene.governors().await;
    let random = StdRng::seed_from_u64(seed);
    let mut world = World { scene, random, governors, done: BTreeMap::new(), refused: 0 };
    for step in 0..steps {
        world.step().await;
        if step % 20 == 0 {
            world.check().await;
        }
    }
    world.check().await;
    println!("{:?}, {} refused", world.done, world.refused);
    if steps >= 2000 {
        assert_eq!(world.done.len(), 12, "some requests were always refused");
        assert!(world.done.values().all(|times| *times >= 5), "nothing happened");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn everybody_knows_what_concerns_them_1() {
    run(1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn everybody_knows_what_concerns_them_2() {
    run(2).await;
}
