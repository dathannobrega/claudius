use crate::config::seconds;
use crate::economy;
use anyhow::{ensure, Context, Result};
use claudius_protocol::{Resource, WorkKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

/// Loads of each good by its name, and `denarii`.
type Recipe = BTreeMap<String, i32>;

/// `[works]` in the configuration file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorksConfig {
    /// Every season has one. The one that is being built goes on in any case.
    pub enabled: bool,
    /// A stage lasts at least this long, also if everything is there before: the next one begins then. And for so long nobody
    /// can give more than `most_shares`.
    #[serde(with = "seconds")]
    pub stage_time: Duration,
    /// Of a stage, when it is divided equally among those who play. With three of them or fewer anybody can give everything.
    pub most_shares: i32,
    /// Who was in his city in this time counts as somebody who plays...
    #[serde(with = "seconds")]
    pub active_time: Duration,
    /// ...if so many people live in it.
    pub min_population: i32,
    /// A city with so many people makes a stage larger by its recipe, one with twice as many by two of them...
    pub share_population: i32,
    /// ...but never by less or more than this, in percent.
    pub smallest_share: i32,
    pub largest_share: i32,
    /// The next stage is larger if one is ready early in its `stage_time`, and smaller if it takes longer, by this much at
    /// most, in percent.
    pub grow_percent: i32,
    pub shrink_percent: i32,
    /// Who gives this percentage of an equal part is one of the builders of the stage.
    pub builder_percent: i32,
    /// Less time on the road for the goods of a builder, for each stage, until the end of the next season.
    pub boon_percent: i32,
    /// For an equal part of a stage. Half a part, half the glory, and nothing for what is beyond `most_shares`.
    pub glory: i32,
    /// What the stages need for each `share_population`.
    pub lighthouse: Vec<Recipe>,
    pub road: Vec<Recipe>,
    /// One for each season, in this order, and then again from the first.
    pub places: Vec<Site>,
}

/// `[[works.places]]`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    #[serde(with = "kind")]
    pub kind: WorkKind,
    pub name: String,
    /// In thousandths of the map.
    pub x: i16,
    pub y: i16,
}

mod kind {
    use claudius_protocol::WorkKind;
    use serde::{de::Error, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(kind: &WorkKind, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(match kind {
            WorkKind::Lighthouse => "lighthouse",
            WorkKind::Road => "road",
        })
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<WorkKind, D::Error> {
        match &String::deserialize(deserializer)?[..] {
            "lighthouse" => Ok(WorkKind::Lighthouse),
            "road" => Ok(WorkKind::Road),
            other => Err(D::Error::custom(format!("`{other}` is neither a lighthouse nor a road"))),
        }
    }
}

const DAY: u64 = 24 * 3600;
const DENARII: &str = "denarii";

impl Default for WorksConfig {
    fn default() -> Self {
        let recipe = |needs: &[(&str, i32)]| needs.iter().map(|(name, amount)| ((*name).into(), *amount)).collect();
        let site = |kind, name: &str, x, y| Site { kind, name: name.into(), x, y };
        WorksConfig {
            enabled: true,
            stage_time: Duration::from_secs(7 * DAY),
            most_shares: 3,
            active_time: Duration::from_secs(7 * DAY),
            min_population: 500,
            share_population: 2000,
            smallest_share: 25,
            largest_share: 400,
            grow_percent: 50,
            shrink_percent: 60,
            builder_percent: 50,
            boon_percent: 10,
            glory: 40,
            lighthouse: vec![
                recipe(&[(DENARII, 6000), ("stone", 60), ("timber", 40)]),
                recipe(&[(DENARII, 8000), ("bricks", 30), ("sand", 50)]),
                recipe(&[(DENARII, 10_000), ("marble", 15), ("oil", 20)]),
            ],
            road: vec![
                recipe(&[(DENARII, 6000), ("sand", 70), ("stone", 50)]),
                recipe(&[(DENARII, 8000), ("stone", 60), ("bricks", 25)]),
                recipe(&[(DENARII, 10_000), ("marble", 12), ("iron", 60)]),
            ],
            places: vec![
                site(WorkKind::Lighthouse, "Ostia", 407, 452),
                site(WorkKind::Road, "Brundisium", 497, 457),
                site(WorkKind::Lighthouse, "Alexandria", 729, 736),
                site(WorkKind::Road, "Dyrrachium", 595, 454),
                site(WorkKind::Lighthouse, "Gades", 70, 601),
                site(WorkKind::Road, "Londinium", 188, 165),
            ],
        }
    }
}

impl WorksConfig {
    pub fn check(&self) -> Result<()> {
        ensure!(self.stage_time >= Duration::from_secs(1), "works.stage_time must be at least 1 second");
        ensure!(self.min_population >= 0, "works.min_population must not be negative");
        ensure!(self.share_population > 0, "works.share_population must be at least 1");
        ensure!(self.most_shares > 0, "works.most_shares must be at least 1, or nobody could give anything");
        ensure!(
            (1..=10_000).contains(&self.smallest_share) && (self.smallest_share..=10_000).contains(&self.largest_share),
            "works.smallest_share and works.largest_share must be from 1 to 10000, and the largest one not less"
        );
        ensure!((0..=300).contains(&self.grow_percent), "works.grow_percent must be from 0 to 300");
        ensure!((0..=90).contains(&self.shrink_percent), "works.shrink_percent must be from 0 to 90");
        ensure!((1..=100).contains(&self.builder_percent), "works.builder_percent must be from 1 to 100");
        ensure!((0..=1000).contains(&self.glory), "works.glory must be from 0 to 1000");
        ensure!(
            !self.enabled || !self.places.is_empty(),
            "works.places is empty: works.enabled = false turns them off"
        );
        for site in &self.places {
            let is_on_map = (0..=1000).contains(&site.x) && (0..=1000).contains(&site.y);
            ensure!(is_on_map && !site.name.trim().is_empty(), "works.places: `{}` is nowhere", site.name);
        }
        for kind in WorkKind::ALL {
            let stages = self.recipes(kind);
            ensure!((1..=10).contains(&stages.len()), "works: a {kind:?} must have from 1 to 10 stages");
            let most = self.boon_percent.checked_mul(stages.len() as i32);
            ensure!(
                self.boon_percent > 0 && most.is_some_and(|most| most <= 75),
                "works.boon_percent: 75 is the most for all the stages together, and 1 the least for one"
            );
            for stage in 1..=stages.len() {
                self.needs(kind, stage as i16)?;
            }
        }
        Ok(())
    }

    fn recipes(&self, kind: WorkKind) -> &[Recipe] {
        match kind {
            WorkKind::Lighthouse => &self.lighthouse,
            WorkKind::Road => &self.road,
        }
    }

    pub fn stages(&self, kind: WorkKind) -> i16 {
        self.recipes(kind).len() as i16
    }

    /// The goods in their order, and then the denarii. Empty if there is no such stage: the file has changed.
    pub fn needs(&self, kind: WorkKind, stage: i16) -> Result<Vec<(Resource, i32)>> {
        let recipe = usize::try_from(stage - 1).ok().and_then(|index| self.recipes(kind).get(index));
        let Some(recipe) = recipe else { return Ok(Vec::new()) };
        ensure!(!recipe.is_empty(), "works: the stage {stage} of the {kind:?} needs nothing");
        let mut needs = Vec::new();
        for (name, &amount) in recipe {
            let good = economy::GOODS.iter().find(|good| good.name == name).map(|good| good.id);
            let resource = good.or((name == DENARII).then_some(economy::DENARII));
            let resource = resource.with_context(|| format!("works: `{name}` cannot be built with"))?;
            ensure!((1..=1_000_000).contains(&amount), "works: {name} must be from 1 to 1000000");
            needs.push((resource, amount));
        }
        needs.sort_by_key(|(resource, _)| (*resource == economy::DENARII, *resource));
        Ok(needs)
    }

    /// The one of a season.
    pub fn site(&self, season: i32) -> Option<&Site> {
        self.places.get((season - 1).max(0) as usize % self.places.len().max(1))
    }
}
