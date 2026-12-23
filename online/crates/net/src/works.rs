//! The great work of the empire, as the server tells it.

use crate::abi::{
    CnMonument, CnStanding, CnWork, CnWorkBoon, CnWorkNeed, EventType, WorkEvent, NAME_SIZE, WORK_BUILDERS,
};
use crate::client::Event;
use crate::text::to_c;
use claudius_protocol::{
    AccountId, Monument, Ranking, Standing, Work, WorkBoon, WorkNeed, WorkNotice, WorkShare, WorkUpdate,
};

// A server could try to fill the memory. These are more than a good one ever sends
const MAX_NEEDS: usize = 16;
const MAX_BUILDERS: usize = 20;
const MAX_BOONS: usize = 8;
const MAX_MONUMENTS: usize = 200;

pub struct Works {
    account: AccountId,
    work: Option<CnWork>,
    /// With what the player has given, however the two of them arrive.
    needs: Vec<CnWorkNeed>,
    shares: Vec<WorkShare>,
    /// Of the player: what he has given is worth so much, from how much on he is a builder, and what a stage is worth.
    own: (i64, i64, i32),
    builders: Vec<CnStanding>,
    boons: Vec<CnWorkBoon>,
    monuments: Vec<CnMonument>,
}

impl Works {
    pub fn new(account: AccountId) -> Self {
        Works {
            account,
            work: None,
            needs: Vec::new(),
            shares: Vec::new(),
            own: (0, 0, 0),
            builders: Vec::new(),
            boons: Vec::new(),
            monuments: Vec::new(),
        }
    }

    pub fn apply(&mut self, update: WorkUpdate) {
        match update {
            WorkUpdate::Work(work) => {
                if self.work.is_some_and(|old| (old.season, old.stage) != (work.season, work.stage.into())) {
                    // those were of another stage. The new ones come after it
                    self.shares.clear();
                    self.own.0 = 0;
                }
                self.needs = work.needs.iter().take(MAX_NEEDS).map(c_need).collect();
                self.builders =
                    work.builders.iter().take(MAX_BUILDERS).enumerate().map(|b| self.c_builder(b)).collect();
                self.work = Some(c_work(&work));
            }
            WorkUpdate::NoWork => {
                self.work = None;
                self.needs.clear();
                self.shares.clear();
                self.builders.clear();
            }
            WorkUpdate::Mine { mut shares, value, builder_from, boons, stage_percent } => {
                shares.truncate(MAX_NEEDS);
                self.shares = shares;
                self.own = (value, builder_from, stage_percent);
                self.boons = boons.iter().take(MAX_BOONS).map(c_boon).collect();
            }
            WorkUpdate::Monuments(monuments) => {
                self.monuments = monuments.iter().take(MAX_MONUMENTS).map(c_monument).collect();
            }
        }
        for need in &mut self.needs {
            let share = self.shares.iter().find(|share| i32::from(share.resource) == need.resource);
            (need.mine, need.on_way) = share.map_or((0, 0), |share| (share.given, share.on_way));
        }
        if let Some(work) = &mut self.work {
            (work.my_value, work.builder_from, work.stage_percent) = self.own;
        }
    }

    fn c_builder(&self, (index, standing): (usize, &Standing)) -> CnStanding {
        CnStanding {
            ranking: Ranking::Builders as i32,
            place: index as i32 + 1,
            mine: (standing.account == self.account).into(),
            value: standing.value,
            name: to_c(&standing.name),
        }
    }

    /// `None` if there is none in this season.
    pub fn work(&self) -> Option<CnWork> {
        self.work
    }

    pub fn needs(&self) -> &[CnWorkNeed] {
        &self.needs
    }

    pub fn builders(&self) -> &[CnStanding] {
        &self.builders
    }

    pub fn boons(&self) -> &[CnWorkBoon] {
        &self.boons
    }

    pub fn monuments(&self) -> &[CnMonument] {
        &self.monuments
    }
}

fn c_work(work: &Work) -> CnWork {
    CnWork {
        season: work.season,
        kind: work.kind as i32,
        x: work.x.into(),
        y: work.y.into(),
        stage: work.stage.into(),
        stages: work.stages.into(),
        opens: work.opens,
        limited_until: work.limited_until,
        ends: work.ends,
        my_value: 0,
        builder_from: 0,
        stage_percent: 0,
        place: to_c(&work.place),
    }
}

fn c_need(need: &WorkNeed) -> CnWorkNeed {
    let WorkNeed { resource, asked, given, most } = *need;
    CnWorkNeed { resource: resource.into(), asked, given, most, mine: 0, on_way: 0 }
}

fn c_boon(boon: &WorkBoon) -> CnWorkBoon {
    CnWorkBoon { kind: boon.kind as i32, percent: boon.percent, until: boon.until }
}

fn c_monument(monument: &Monument) -> CnMonument {
    let mut builders = [[0; NAME_SIZE]; WORK_BUILDERS];
    for (to, name) in builders.iter_mut().zip(&monument.builders) {
        *to = to_c(name);
    }
    CnMonument {
        season: monument.season,
        kind: monument.kind as i32,
        x: monument.x.into(),
        y: monument.y.into(),
        stages_done: monument.stages_done.into(),
        stages: monument.stages.into(),
        place: to_c(&monument.place),
        builders,
    }
}

pub fn event(notice: WorkNotice) -> Event {
    let event = |what: WorkEvent| Event { side: what as i32, ..Event::new(EventType::Works) };
    match notice {
        WorkNotice::StageBegins { kind, place, stage, stages } => Event {
            id: kind as i64,
            value: stage.into(),
            extra: stages.into(),
            name: place,
            ..event(WorkEvent::StageBegins)
        },
        WorkNotice::StageDone { kind, place, stage, stages, percent, until } => Event {
            id: kind as i64,
            value: stage.into(),
            extra: stages.into(),
            request: percent,
            time: until,
            name: place,
            ..event(WorkEvent::StageDone)
        },
        WorkNotice::Given { city, resource, quantity, glory } => {
            Event { city, resource: resource.into(), value: quantity, extra: glory, ..event(WorkEvent::Given) }
        }
        WorkNotice::Missing { city, resource } => {
            Event { city, resource: resource.into(), ..event(WorkEvent::Missing) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use claudius_protocol::WorkKind;

    fn work(stage: u8, needs: Vec<WorkNeed>) -> Work {
        let kind = WorkKind::Lighthouse;
        let (place, builders) = ("Ostia".to_owned(), Vec::new());
        let (opens, limited_until, ends) = (1, 2, 3);
        Work { season: 4, kind, place, x: 400, y: 450, stage, stages: 3, opens, limited_until, ends, needs, builders }
    }

    fn need(resource: u8) -> WorkNeed {
        WorkNeed { resource, asked: 100, given: 40, most: 60 }
    }

    fn mine(shares: Vec<WorkShare>) -> WorkUpdate {
        let boons = vec![WorkBoon { kind: WorkKind::Road, percent: 20, until: 9 }];
        WorkUpdate::Mine { shares, value: 500, builder_from: 1000, boons, stage_percent: 10 }
    }

    /// What the player gave of each good, and what is on its way.
    fn given(works: &Works) -> Vec<(i32, i32, i32)> {
        works.needs().iter().map(|need| (need.resource, need.mine, need.on_way)).collect()
    }

    #[test]
    fn the_own_part_is_beside_what_is_needed() {
        let mut works = Works::new(7);
        let share = WorkShare { resource: 14, given: 12, on_way: 3 };
        // when connecting nobody promises an order
        works.apply(mine(vec![share]));
        assert_eq!(works.work(), None);
        works.apply(WorkUpdate::Work(work(1, vec![need(14), need(0)])));
        assert_eq!(given(&works), [(14, 12, 3), (0, 0, 0)]);
        let seen = works.work().unwrap();
        assert_eq!((seen.my_value, seen.builder_from, seen.stage_percent), (500, 1000, 10));
        works.apply(mine(vec![WorkShare { resource: 0, given: 900, on_way: 0 }]));
        assert_eq!(given(&works), [(14, 0, 0), (0, 900, 0)]);

        // somebody else gives, and it is the same stage
        works.apply(WorkUpdate::Work(work(1, vec![need(14), need(0)])));
        assert_eq!(given(&works), [(14, 0, 0), (0, 900, 0)]);
        // the next one begins with nothing of his, but he keeps what he won
        works.apply(WorkUpdate::Work(work(2, vec![need(21), need(0)])));
        assert_eq!(given(&works), [(21, 0, 0), (0, 0, 0)]);
        assert_eq!((works.work().unwrap().my_value, works.boons().len()), (0, 1));

        works.apply(WorkUpdate::NoWork);
        assert_eq!((works.work(), works.needs().len(), works.boons().len()), (None, 0, 1));
    }

    #[test]
    fn a_server_that_says_too_much_does_not_fill_the_memory() {
        let mut works = Works::new(7);
        let standing = |account| Standing { account, name: "é".repeat(500), value: i64::MAX };
        let mut large = work(255, (0..5000).map(|index| need(index as u8)).collect());
        large.place = "é".repeat(5000);
        large.builders = (0..5000).map(standing).collect();
        works.apply(WorkUpdate::Work(large));
        assert_eq!((works.needs().len(), works.builders().len()), (MAX_NEEDS, MAX_BUILDERS));
        assert_eq!(works.work().unwrap().place[NAME_SIZE - 1], 0);
        assert_eq!((works.builders()[7].mine, works.builders()[8].mine), (1, 0));
        works.apply(mine((0..5000).map(|index| WorkShare { resource: index as u8, given: 1, on_way: 1 }).collect()));
        assert_eq!(works.shares.len(), MAX_NEEDS);
        let boon = WorkBoon { kind: WorkKind::Road, percent: i32::MIN, until: i64::MIN };
        let boons = vec![boon; 5000];
        works.apply(WorkUpdate::Mine { shares: vec![], value: -1, builder_from: 0, boons, stage_percent: i32::MAX });
        assert_eq!(works.boons().len(), MAX_BOONS);
        let (place, builders) = ("é".repeat(500), vec!["é".repeat(500); 500]);
        let kind = WorkKind::Road;
        let monument = Monument { season: 1, kind, place, x: 1, y: 1, stages_done: 1, stages: 3, builders };
        works.apply(WorkUpdate::Monuments(vec![monument; 5000]));
        assert_eq!(works.monuments().len(), MAX_MONUMENTS);
        assert_eq!(works.monuments()[0].builders[WORK_BUILDERS - 1][NAME_SIZE - 1], 0);
    }
}
