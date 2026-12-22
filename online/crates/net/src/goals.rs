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
