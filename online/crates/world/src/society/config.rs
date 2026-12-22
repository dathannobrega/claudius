use crate::config::seconds;
use anyhow::{ensure, Result};
use claudius_protocol::Millis;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// `[society]` in the configuration file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SocietyConfig {
    /// Peace still holds for so long after somebody ends a pact or leaves an alliance.
    #[serde(with = "seconds")]
    pub notice: Duration,
    pub max_members: u32,
    /// Offers and invitations that nobody answers disappear after this time.
    #[serde(with = "seconds")]
    pub proposal_lifetime: Duration,
    /// Offers and invitations of one player in a day...
    pub proposals_per_day: u32,
    /// ...and those of them that may be for the same person.
    pub proposals_to_one: u32,
    pub messages: MessagesConfig,
    pub goods: GoodsConfig,
}

/// `[society.messages]`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MessagesConfig {
    /// Of one player, without the chat of the empire, which has its own limit.
    pub per_minute: u32,
    /// Of one conversation.
    pub kept: u32,
    #[serde(with = "seconds")]
    pub lifetime: Duration,
    /// Lines of the chat of the empire, for whoever comes later.
    pub chat_kept: u32,
}

/// `[society.goods]`. Loads for the city of somebody else, for nothing. The days are those of UTC.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GoodsConfig {
    /// Loads that a player may send in a day...
    pub per_sender: i32,
    /// ...and receive, from everybody together: many accounts cannot feed one city.
    pub per_receiver: i32,
    /// The same between allies, counted apart.
    pub per_sender_allied: i32,
    pub per_receiver_allied: i32,
    /// However small they are.
    pub shipments_per_day: u32,
}

const DAY: u64 = 24 * 3600;

impl Default for SocietyConfig {
    fn default() -> Self {
        SocietyConfig {
            notice: Duration::from_secs(DAY),
            max_members: 10,
            proposal_lifetime: Duration::from_secs(7 * DAY),
            proposals_per_day: 20,
            proposals_to_one: 3,
            messages: MessagesConfig::default(),
            goods: GoodsConfig::default(),
        }
    }
}

impl Default for MessagesConfig {
    fn default() -> Self {
        MessagesConfig { per_minute: 20, kept: 200, lifetime: Duration::from_secs(60 * DAY), chat_kept: 50 }
    }
}

impl Default for GoodsConfig {
    fn default() -> Self {
        // a mine gives some 70 loads in an hour, and a warehouse stores 32: enough to help, too little to live on it
        GoodsConfig {
            per_sender: 100,
            per_receiver: 200,
            per_sender_allied: 300,
            per_receiver_allied: 600,
            shipments_per_day: 20,
        }
    }
}

impl SocietyConfig {
    pub fn check(&self) -> Result<()> {
        ensure!(self.notice >= Duration::from_secs(60), "society.notice must be at least a minute");
        ensure!((2..=50).contains(&self.max_members), "society.max_members must be from 2 to 50");
        ensure!(self.proposal_lifetime >= Duration::from_secs(60), "society.proposal_lifetime is too short");
        ensure!(self.proposals_per_day > 0, "society.proposals_per_day must be at least 1");
        ensure!(self.proposals_to_one > 0, "society.proposals_to_one must be at least 1");
        let messages = &self.messages;
        ensure!(messages.per_minute > 0, "society.messages.per_minute must be at least 1");
        ensure!((1..=1000).contains(&messages.kept), "society.messages.kept must be from 1 to 1000");
        ensure!(messages.chat_kept <= 100, "society.messages.chat_kept: the most is 100");
        ensure!(messages.lifetime >= Duration::from_secs(3600), "society.messages.lifetime is too short");
        let goods = &self.goods;
        for (name, loads) in [
            ("per_sender", goods.per_sender),
            ("per_receiver", goods.per_receiver),
            ("per_sender_allied", goods.per_sender_allied),
            ("per_receiver_allied", goods.per_receiver_allied),
        ] {
            ensure!((0..=100_000).contains(&loads), "society.goods.{name} must be from 0 to 100000");
        }
        Ok(())
    }
}

pub fn millis(duration: Duration) -> Millis {
    duration.as_millis() as Millis
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impossible_numbers_are_refused() {
        let refuses = |change: fn(&mut SocietyConfig)| {
            let mut config = SocietyConfig::default();
            config.check().unwrap();
            change(&mut config);
            config.check().unwrap_err().to_string()
        };
        assert!(refuses(|config| config.notice = Duration::ZERO).contains("a minute"));
        assert!(refuses(|config| config.max_members = 1).contains("max_members"));
        assert!(refuses(|config| config.messages.kept = 0).contains("kept"));
        assert!(refuses(|config| config.goods.per_receiver = -1).contains("per_receiver"));
    }
}
