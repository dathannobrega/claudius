//! Seasons, rankings and what Rome asks for, as the server tells it.

use crate::abi::{CnGoals, CnRequestsState, CnRomanRequest, CnStanding, CnTitle, EventType, GoalEvent, NAME_SIZE};
use crate::client::Event;
use crate::text::to_c;
use claudius_protocol::{AccountId, CityId, GoalNotice, GoalUpdate, Ranking, RomanRequest, Standing, Title};
use std::collections::BTreeMap;

// A server could try to fill the memory. These are more than a good one ever sends
const MAX_CITIES: usize = 64;
const MAX_REQUESTS: usize = 16;
const MAX_TOP: usize = 50;
const MAX_TITLES: usize = 50;
const MAX_HALL: usize = 1000;

pub struct Goals {
    account: AccountId,
    season: Option<CnGoals>,
    cities: BTreeMap<CityId, (CnRequestsState, Vec<CnRomanRequest>)>,
    /// Those of all the cities.
    requests: Vec<CnRomanRequest>,
    rankings: [Vec<CnStanding>; Ranking::ALL.len()],
    /// Those of all the rankings.
    standings: Vec<CnStanding>,
    owners: Vec<AccountId>,
    titles: Vec<CnTitle>,
    hall: Vec<CnTitle>,
    glory: (i64, i64),
}

impl Goals {
    pub fn new(account: AccountId) -> Self {
        Goals {
            account,
            season: None,
            cities: BTreeMap::new(),
            requests: Vec::new(),
            rankings: Default::default(),
            standings: Vec::new(),
            owners: Vec::new(),
            titles: Vec::new(),
            hall: Vec::new(),
            glory: (0, 0),
        }
    }

    pub fn apply(&mut self, update: GoalUpdate) {
        match update {
            GoalUpdate::Season { number, ends } => {
                let (season_glory, total_glory) = self.glory;
                self.season = Some(CnGoals { season: number, ends, season_glory, total_glory });
            }
            GoalUpdate::Glory { season, total } => {
                self.glory = (season, total);
                if let Some(goals) = &mut self.season {
                    (goals.season_glory, goals.total_glory) = (season, total);
                }
            }
            GoalUpdate::Requests { city, requests, next, exchange, paid, most } => {
                if self.cities.len() < MAX_CITIES || self.cities.contains_key(&city) {
                    let state = CnRequestsState { city, next: next.unwrap_or(0), exchange, paid, most };
                    let requests = requests.iter().take(MAX_REQUESTS).map(|request| c_request(city, request)).collect();
                    self.cities.insert(city, (state, requests));
                    self.requests = self.cities.values().flat_map(|(_, requests)| requests).copied().collect();
                }
            }
            GoalUpdate::Titles(titles) => {
                self.owners = titles.iter().take(MAX_TITLES).map(|title| title.account).collect();
                self.titles = titles.into_iter().take(MAX_TITLES).map(|title| self.c_title(title)).collect();
            }
            GoalUpdate::HallOfFame(titles) => {
                self.hall = titles.into_iter().take(MAX_HALL).map(|title| self.c_title(title)).collect();
            }
            GoalUpdate::Ranking { ranking, top, place, value } => {
                let standing = |(index, Standing { account, name, value }): (usize, Standing)| CnStanding {
                    ranking: ranking as i32,
                    place: index as i32 + 1,
                    mine: (account == self.account).into(),
                    value,
                    name: to_c(&name),
                };
                let mut rows: Vec<CnStanding> = top.into_iter().take(MAX_TOP).enumerate().map(standing).collect();
                if place > 0 && !rows.iter().any(|row| row.mine != 0) {
                    rows.push(CnStanding { ranking: ranking as i32, place, mine: 1, value, name: [0; NAME_SIZE] });
                }
                self.rankings[ranking as usize] = rows;
                self.standings = self.rankings.iter().flatten().copied().collect();
            }
        }
    }

    fn c_title(&self, title: Title) -> CnTitle {
        CnTitle {
            season: title.season,
            ranking: title.ranking as i32,
            place: title.place.into(),
            mine: (title.account == self.account).into(),
            value: title.value,
            name: to_c(&title.name),
        }
    }

    /// `None` until the server has said something.
    pub fn season(&self) -> Option<CnGoals> {
        self.season
    }

    pub fn state_of(&self, city: CityId) -> Option<CnRequestsState> {
        self.cities.get(&city).map(|(state, _)| *state)
    }

    pub fn requests(&self) -> &[CnRomanRequest] {
        &self.requests
    }

    pub fn standings(&self) -> &[CnStanding] {
        &self.standings
    }

    pub fn titles(&self) -> &[CnTitle] {
        &self.titles
    }

    pub fn hall(&self) -> &[CnTitle] {
        &self.hall
    }

    /// The best of those that a governor has, and the first ranking of several.
    pub fn title_of(&self, account: AccountId) -> Option<CnTitle> {
        let own = self.titles.iter().zip(&self.owners).filter(|(_, owner)| **owner == account);
        own.map(|(title, _)| *title).min_by_key(|title| (title.place, title.ranking))
    }
}

fn c_request(city: CityId, request: &RomanRequest) -> CnRomanRequest {
    CnRomanRequest {
        id: request.id,
        city,
        kind: request.kind as i32,
        resource: request.resource.into(),
        target: request.target,
        progress: request.progress,
        denarii: request.denarii,
        glory: request.glory,
        step: request.step.into(),
    }
}

pub fn event(notice: GoalNotice) -> Event {
    let event = |what: GoalEvent| Event { side: what as i32, ..Event::new(EventType::Goals) };
    match notice {
        GoalNotice::SeasonOver { number } => Event { value: number, ..event(GoalEvent::SeasonOver) },
        GoalNotice::Fulfilled { city, request, paid } => Event {
            city,
            value: paid,
            extra: request.glory,
            resource: request.resource.into(),
            request: request.step.into(),
            id: request.kind as i64,
            time: request.target.into(),
            ..event(GoalEvent::Fulfilled)
        },
        GoalNotice::Title { season, ranking, place } => {
            Event { value: place.into(), extra: ranking as i32, id: season.into(), ..event(GoalEvent::Title) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use claudius_protocol::RequestKind;

    fn request(id: i64) -> RomanRequest {
        let kind = RequestKind::People;
        RomanRequest { id, kind, resource: 0, target: 100, progress: 1, denarii: 1, glory: 1, step: 0 }
    }

    fn requests(city: CityId, count: i64) -> GoalUpdate {
        let requests = (0..count).map(request).collect();
        GoalUpdate::Requests { city, requests, next: Some(9), exchange: 0, paid: 0, most: 0 }
    }

    fn title(account: AccountId, ranking: Ranking, place: u8) -> Title {
        Title { season: 1, ranking, place, account, name: "é".repeat(500), value: i64::MAX }
    }

    #[test]
    fn a_server_that_says_too_much_does_not_fill_the_memory() {
        let mut goals = Goals::new(7);
        for city in 0..10_000 {
            goals.apply(requests(city, 100));
        }
        assert_eq!((goals.cities.len(), goals.requests().len()), (MAX_CITIES, MAX_CITIES * MAX_REQUESTS));
        // but the cities that it already has go on
        goals.apply(requests(3, 1));
        assert_eq!(goals.requests().len(), (MAX_CITIES - 1) * MAX_REQUESTS + 1);
        goals.apply(GoalUpdate::Titles((0..5000).map(|account| title(account, Ranking::War, 1)).collect()));
        goals.apply(GoalUpdate::HallOfFame((0..5000).map(|account| title(account, Ranking::War, 1)).collect()));
        assert_eq!((goals.titles().len(), goals.hall().len()), (MAX_TITLES, MAX_HALL));
        assert_eq!(goals.titles()[0].name[NAME_SIZE - 1], 0);
        let top = (0..5000).map(|account| Standing { account, name: String::new(), value: 1 }).collect();
        goals.apply(GoalUpdate::Ranking { ranking: Ranking::Trade, top, place: -4, value: 1 });
        assert_eq!(goals.standings().len(), MAX_TOP);
    }

    #[test]
    fn the_own_place_is_there_once() {
        let mut goals = Goals::new(7);
        let top = |accounts: &[AccountId]| -> Vec<Standing> {
            accounts.iter().map(|&account| Standing { account, name: "Livia".into(), value: 5 }).collect()
        };
        let mine = |goals: &Goals| -> Vec<(i32, i32)> {
            let own = goals.standings().iter().filter(|row| row.mine != 0);
            own.map(|row| (row.ranking, row.place)).collect()
        };
        goals.apply(GoalUpdate::Ranking { ranking: Ranking::War, top: top(&[1, 7]), place: 2, value: 5 });
        assert_eq!(mine(&goals), [(Ranking::War as i32, 2)]);
        goals.apply(GoalUpdate::Ranking { ranking: Ranking::War, top: top(&[1, 2]), place: 30, value: 1 });
        assert_eq!(mine(&goals), [(Ranking::War as i32, 30)]);
        // without points there is no place
        goals.apply(GoalUpdate::Ranking { ranking: Ranking::War, top: top(&[1, 2]), place: 0, value: 0 });
        assert_eq!((mine(&goals).len(), goals.standings().len()), (0, 2));
    }

    #[test]
    fn glory_may_come_before_the_season() {
        let mut goals = Goals::new(7);
        goals.apply(GoalUpdate::Glory { season: 4, total: 40 });
        assert_eq!(goals.season(), None);
        goals.apply(GoalUpdate::Season { number: 2, ends: 99 });
        assert_eq!(goals.season(), Some(CnGoals { season: 2, ends: 99, season_glory: 4, total_glory: 40 }));
    }
}
