//! Pacts, alliances and messages, as the server tells them.

use crate::abi::{CnAlliance, CnGovernor, CnMessage, CnSociety, EventType, PeaceCode, SocietyNoticeCode, NAME_SIZE};
use crate::client::Event;
use crate::text::{shorten, to_c};
use claudius_protocol::*;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// The server is not trusted with our memory. These are far beyond any real empire.
const MAX_ALLIANCES: usize = 20_000;
const MAX_PEOPLE: usize = 20_000;
const MAX_ROOMS: usize = 1000;
const MAX_MEMBERS: usize = 1000;
/// Of one conversation. The server does not keep more either.
const MAX_MESSAGES: usize = 200;
/// Between two questions about the same conversation.
const READ_PAUSE: Duration = Duration::from_secs(2);

/// A conversation where something was said.
#[derive(Default)]
struct Room {
    /// By id.
    messages: Vec<Message>,
    unread: i32,
    last: Millis,
    /// The messages from before we connected are here too.
    is_loaded: bool,
    /// The player has seen it since we asked the last time, and the server has to know.
    is_seen: bool,
    asked: Option<Instant>,
}

impl Room {
    fn put(&mut self, message: Message) {
        if let Err(index) = self.messages.binary_search_by_key(&message.id, |known| known.id) {
            self.messages.insert(index, message);
        }
        let extra = self.messages.len().saturating_sub(MAX_MESSAGES);
        self.messages.drain(..extra);
    }
}

/// Everybody with a city, in the order in which the game shows them.
#[derive(Default)]
pub struct Governors {
    pub list: Vec<CnGovernor>,
    index: BTreeMap<AccountId, usize>,
}

impl Governors {
    pub fn get(&self, account: AccountId) -> Option<&CnGovernor> {
        self.index.get(&account).map(|&index| &self.list[index])
    }

    fn name(&self, account: AccountId) -> [u8; NAME_SIZE] {
        self.get(account).map_or(to_c("?"), |governor| governor.name)
    }
}

pub struct Society {
    account: AccountId,
    rules: SocietyRules,
    pacts: BTreeMap<AccountId, Option<Millis>>,
    proposals: BTreeMap<ProposalId, Proposal>,
    alliances: BTreeMap<AllianceId, Alliance>,
    /// Of every member of one.
    alliance_of: BTreeMap<AccountId, AllianceId>,
    rooms: BTreeMap<Conversation, Room>,
    silenced: BTreeMap<AccountId, String>,
    day_ends: Millis,
    sent: i32,
    sent_to_allies: i32,
}

impl Society {
    pub fn new(account: AccountId) -> Self {
        Society {
            account,
            rules: SocietyRules::default(),
            pacts: BTreeMap::new(),
            proposals: BTreeMap::new(),
            alliances: BTreeMap::new(),
            alliance_of: BTreeMap::new(),
            rooms: BTreeMap::new(),
            silenced: BTreeMap::new(),
            day_ends: 0,
            sent: 0,
            sent_to_allies: 0,
        }
    }

    pub fn apply(&mut self, update: SocietyUpdate) {
        match update {
            SocietyUpdate::Rules(rules) => self.rules = rules,
            SocietyUpdate::Pact { with, ends } => put(&mut self.pacts, MAX_PEOPLE, with, ends),
            SocietyUpdate::PactGone { with } => drop(self.pacts.remove(&with)),
            SocietyUpdate::Proposal(proposal) => put(&mut self.proposals, MAX_PEOPLE, proposal.id, proposal),
            SocietyUpdate::ProposalGone(id) => drop(self.proposals.remove(&id)),
            SocietyUpdate::Alliance(mut alliance) => {
                alliance.name = shorten(alliance.name, NAME_SIZE - 1);
                alliance.members.truncate(MAX_MEMBERS);
                alliance.members.shrink_to_fit();
                self.forget_members(alliance.id);
                if self.alliances.len() < MAX_ALLIANCES || self.alliances.contains_key(&alliance.id) {
                    self.alliance_of.extend(alliance.members.iter().map(|&member| (member, alliance.id)));
                    self.alliances.insert(alliance.id, alliance);
                }
                self.forget_what_was_said();
            }
            SocietyUpdate::AllianceGone(id) => {
                self.forget_members(id);
                self.alliances.remove(&id);
                self.forget_what_was_said();
            }
            SocietyUpdate::Conversation { with, last: 0, .. } => drop(self.rooms.remove(&with)),
            SocietyUpdate::Conversation { with, unread, last } => {
                if let Some(room) = self.room(with) {
                    (room.unread, room.last) = (unread.max(0), last);
                    // it always comes after the messages that we asked for
                    room.is_loaded |= room.asked.is_some();
                }
            }
            SocietyUpdate::Message(message) => {
                let is_mine = message.author == self.account;
                if let Some(room) = self.room(message.with) {
                    room.unread = if is_mine { 0 } else { room.unread.saturating_add(1) };
                    room.last = message.at;
                    room.put(message);
                }
            }
            SocietyUpdate::History(messages) => {
                for message in messages {
                    if let Some(room) = self.room(message.with) {
                        room.last = room.last.max(message.at);
                        room.put(message);
                    }
                }
            }
            SocietyUpdate::Silenced { account, name, silent } => {
                let inside = self.rooms.get_mut(&Conversation::Alliance);
                if silent {
                    put(&mut self.silenced, MAX_PEOPLE, account, shorten(name, NAME_SIZE - 1));
                    if let Some(room) = inside {
                        room.messages.retain(|message| message.author != account);
                    }
                } else {
                    self.silenced.remove(&account);
                    if let Some(room) = inside {
                        // what they said meanwhile
                        (room.is_loaded, room.asked) = (false, None);
                    }
                }
            }
            SocietyUpdate::GoodsSent { day_ends, loads, to_allies } => {
                (self.day_ends, self.sent, self.sent_to_allies) = (day_ends, loads, to_allies);
            }
        }
    }

    fn forget_members(&mut self, id: AllianceId) {
        for member in self.alliances.get(&id).map_or(&[][..], |alliance| &alliance.members) {
            self.alliance_of.remove(member);
        }
    }

    /// Whoever is in no alliance any more does not read what is said there.
    fn forget_what_was_said(&mut self) {
        if !self.alliance_of.contains_key(&self.account) {
            self.rooms.remove(&Conversation::Alliance);
        }
    }

    fn room(&mut self, with: Conversation) -> Option<&mut Room> {
        if self.rooms.len() >= MAX_ROOMS && !self.rooms.contains_key(&with) {
            return None;
        }
        Some(self.rooms.entry(with).or_default())
    }

    /// Whether the player does not want to hear this one in the chat of the empire, where there are only names.
    pub fn is_silenced(&self, name: &str) -> bool {
        self.silenced.values().any(|silenced| silenced == name)
    }

    // ---------------------------------------------------------------- reading

    /// The player sees this conversation now. Returns whether there was something new in it.
    pub fn see(&mut self, with: Conversation) -> bool {
        let Some(room) = self.rooms.get_mut(&with) else { return false };
        room.is_seen |= room.unread > 0 || !room.is_loaded;
        std::mem::take(&mut room.unread) > 0
    }

    /// Conversations that the player has seen, with the last message that we have: what to ask the server now.
    pub fn what_to_ask(&mut self, now: Instant) -> Vec<(Conversation, MessageId)> {
        let is_due = |room: &Room| room.is_seen && room.asked.is_none_or(|asked| now - asked >= READ_PAUSE);
        let due = self.rooms.iter_mut().filter(|(_, room)| is_due(room));
        due.map(|(with, room)| {
            (room.is_seen, room.asked) = (false, Some(now));
            (*with, room.messages.last().filter(|_| room.is_loaded).map_or(0, |message| message.id))
        })
        .collect()
    }

    // ---------------------------------------------------------------- for C

    pub fn governors<'a>(&self, cities: impl Iterator<Item = &'a City>) -> Governors {
        let mut all: BTreeMap<AccountId, CnGovernor> = BTreeMap::new();
        for city in cities.filter(|city| city.neighbour == 0) {
            // the first city is the oldest one
            let governor = all.entry(city.owner).or_insert_with(|| self.governor(city));
            governor.population = governor.population.saturating_add(city.population);
        }
        for proposal in self.proposals.values() {
            let is_mine = proposal.from == self.account;
            let other = if is_mine { proposal.to } else { proposal.from };
            if let Some(governor) = all.get_mut(&other) {
                *match (proposal.alliance, is_mine) {
                    (None, false) => &mut governor.offer_to_me,
                    (None, true) => &mut governor.offer_by_me,
                    (Some(_), false) => &mut governor.invitation_to_me,
                    (Some(_), true) => &mut governor.invitation_by_me,
                } = proposal.id;
            }
        }
        let mut list: Vec<CnGovernor> = all.into_values().collect();
        list.sort_by_cached_key(|governor| {
            let is_waiting = governor.offer_to_me > 0 || governor.invitation_to_me > 0;
            let name = String::from_utf8_lossy(&governor.name).to_lowercase();
            (Reverse(governor.is_me), Reverse(is_waiting), Reverse(governor.peace), name, governor.account)
        });
        let index = list.iter().enumerate().map(|(index, governor)| (governor.account, index)).collect();
        Governors { list, index }
    }

    fn governor(&self, city: &City) -> CnGovernor {
        let account = city.owner;
        let alliance = self.alliance_of.get(&account).copied().unwrap_or(0);
        let is_me = account == self.account;
        let is_ally = !is_me && alliance > 0 && self.alliance_of.get(&self.account) == Some(&alliance);
        let (peace, peace_ends) = match self.pacts.get(&account) {
            _ if is_ally => (PeaceCode::Allied, 0),
            Some(None) => (PeaceCode::Pact, 0),
            Some(&Some(ends)) => (PeaceCode::Ending, ends),
            None => (PeaceCode::None, 0),
        };
        let room = self.rooms.get(&Conversation::Player(account));
        CnGovernor {
            account,
            city: city.id,
            alliance,
            peace_ends,
            last_message: room.map_or(0, |room| room.last),
            offer_to_me: 0,
            offer_by_me: 0,
            invitation_to_me: 0,
            invitation_by_me: 0,
            is_me: is_me.into(),
            peace: peace as i32,
            online: city.online.into(),
            population: 0,
            silenced: self.silenced.contains_key(&account).into(),
            unread: room.map_or(0, |room| room.unread),
            name: to_c(&city.owner_name),
            alliance_name: self.alliances.get(&alliance).map_or([0; NAME_SIZE], |alliance| to_c(&alliance.name)),
        }
    }

    /// The own one first, then the largest ones.
    pub fn alliances(&self, governors: &Governors) -> Vec<CnAlliance> {
        let mine = self.alliance_of.get(&self.account);
        let mut sorted: Vec<&Alliance> = self.alliances.values().collect();
        sorted.sort_by_cached_key(|alliance| {
            (Some(&alliance.id) != mine, Reverse(alliance.members.len()), alliance.name.to_lowercase())
        });
        let c_alliance = |alliance: &Alliance| CnAlliance {
            id: alliance.id,
            founder: alliance.founder,
            mine: (Some(&alliance.id) == mine).into(),
            members: alliance.members.len() as i32,
            name: to_c(&alliance.name),
            founder_name: governors.name(alliance.founder),
        };
        sorted.into_iter().map(c_alliance).collect()
    }

    /// The oldest one first.
    pub fn members(&self, alliance: AllianceId) -> &[AccountId] {
        self.alliances.get(&alliance).map_or(&[], |alliance| &alliance.members)
    }

    pub fn message_count(&self, with: Conversation) -> usize {
        self.rooms.get(&with).map_or(0, |room| room.messages.len())
    }

    /// The oldest one first.
    pub fn message(&self, with: Conversation, index: usize, governors: &Governors) -> Option<CnMessage> {
        let message = self.rooms.get(&with)?.messages.get(index)?;
        Some(CnMessage {
            id: message.id,
            author: message.author,
            time: message.at,
            mine: (message.author == self.account).into(),
            author_name: governors.name(message.author),
            text: to_c(&message.text),
        })
    }

    pub fn summary(&self, now: Millis) -> CnSociety {
        let alliance = self.alliance_of.get(&self.account).copied().unwrap_or(0);
        let inside = self.rooms.get(&Conversation::Alliance);
        // yesterday does not count
        let (sent, to_allies) = if now < self.day_ends { (self.sent, self.sent_to_allies) } else { (0, 0) };
        let unread = self.rooms.values().fold(0, |sum: i32, room| sum.saturating_add(room.unread));
        CnSociety {
            alliance,
            peace_notice: self.rules.notice,
            last_alliance_message: inside.map_or(0, |room| room.last),
            is_founder: self.alliances.get(&alliance).is_some_and(|mine| mine.founder == self.account).into(),
            waiting: self.proposals.values().filter(|proposal| proposal.to == self.account).count() as i32,
            unread,
            unread_alliance: inside.map_or(0, |room| room.unread),
            max_members: self.rules.max_members,
            goods_left: self.rules.goods.saturating_sub(sent).max(0),
            goods_left_to_allies: self.rules.goods_to_allies.saturating_sub(to_allies).max(0),
            largest_shipment: self.rules.largest_shipment,
        }
    }

    // ---------------------------------------------------------------- notices

    pub fn event(&self, notice: SocietyNotice, governors: &Governors) -> Event {
        let mut event = Event::new(EventType::Society);
        let mut say = |kind: SocietyNoticeCode, account: AccountId| {
            event.value = kind as i32;
            if let Some(governor) = governors.get(account) {
                event.city = governor.city;
                event.name = text(&governor.name);
            }
            event.id = account;
        };
        match notice {
            SocietyNotice::PactOffered { by, .. } => say(SocietyNoticeCode::PactOffered, by),
            SocietyNotice::PactMade { with } => say(SocietyNoticeCode::PactMade, with),
            SocietyNotice::PactEnding { with, ends } => {
                say(SocietyNoticeCode::PactEnding, with);
                event.time = ends;
            }
            SocietyNotice::PactOver { with } => say(SocietyNoticeCode::PactOver, with),
            SocietyNotice::Invited { by, alliance, .. } => {
                say(SocietyNoticeCode::Invited, by);
                event.text = self.alliances.get(&alliance).map_or(String::new(), |alliance| alliance.name.clone());
            }
            SocietyNotice::Declined { by } => say(SocietyNoticeCode::Declined, by),
            SocietyNotice::MemberJoined { account } => say(SocietyNoticeCode::MemberJoined, account),
            SocietyNotice::MemberLeft { account } => say(SocietyNoticeCode::MemberLeft, account),
            SocietyNotice::Removed { alliance } => {
                say(SocietyNoticeCode::Removed, 0);
                event.text = shorten(alliance, NAME_SIZE - 1);
            }
            SocietyNotice::Founder => say(SocietyNoticeCode::Founder, 0),
            SocietyNotice::Message { with, by } => {
                say(SocietyNoticeCode::Message, by);
                event.extra = (with == Conversation::Alliance).into();
                let said = self.rooms.get(&with).and_then(|room| room.messages.last());
                event.text = said.filter(|said| said.author == by).map_or(String::new(), |said| said.text.clone());
            }
            SocietyNotice::GoodsLeft { from, to, resource, quantity, arrives } => {
                event = goods_event(SocietyNoticeCode::GoodsLeft, from, to, resource, quantity);
                event.time = arrives;
            }
            SocietyNotice::GoodsArrived { from, to, resource, quantity } => {
                event = goods_event(SocietyNoticeCode::GoodsArrived, from, to, resource, quantity);
            }
            SocietyNotice::GoodsMissing { from, to, resource } => {
                event = goods_event(SocietyNoticeCode::GoodsMissing, from, to, resource, 0);
            }
        }
        event
    }
}

fn goods_event(kind: SocietyNoticeCode, from: CityId, to: CityId, resource: Resource, quantity: i32) -> Event {
    Event {
        value: kind as i32,
        id: from,
        city: to,
        resource: resource.into(),
        extra: quantity,
        ..Event::new(EventType::Society)
    }
}

fn put<K: Ord, V>(map: &mut BTreeMap<K, V>, max: usize, key: K, value: V) {
    if map.len() < max || map.contains_key(&key) {
        map.insert(key, value);
    }
}

/// Back from what `to_c` makes.
fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// How C names it: 0 is the alliance. `None` if it is nobody.
pub fn conversation(with: i64) -> Option<Conversation> {
    match with {
        0 => Some(Conversation::Alliance),
        1.. => Some(Conversation::Player(with)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: AccountId = 1;

    fn message(id: MessageId, with: Conversation, author: AccountId) -> Message {
        Message { id, with, author, text: format!("message {id}"), at: id * 1000 }
    }

    fn alliance(id: AllianceId, members: &[AccountId]) -> SocietyUpdate {
        SocietyUpdate::Alliance(Alliance { id, name: "Pax".into(), founder: members[0], members: members.to_vec() })
    }

    fn unread(society: &Society, with: Conversation) -> i32 {
        society.rooms.get(&with).map_or(0, |room| room.unread)
    }

    #[test]
    fn a_conversation_is_read_once() {
        let (mut society, start) = (Society::new(ME), Instant::now());
        let with = Conversation::Player(2);
        // nothing was said yet, so there is nothing to ask
        society.see(with);
        assert_eq!(society.what_to_ask(start), []);

        society.apply(SocietyUpdate::Conversation { with, unread: 3, last: 9000 });
        assert_eq!(society.what_to_ask(start), [], "nobody has seen it");
        society.see(with);
        assert_eq!((unread(&society, with), society.what_to_ask(start)), (0, vec![(with, 0)]));
        society.apply(SocietyUpdate::History((7..=9).map(|id| message(id, with, 2)).collect()));
        society.apply(SocietyUpdate::Conversation { with, unread: 0, last: 9000 });
        society.see(with);
        assert_eq!(society.what_to_ask(start + READ_PAUSE), []);

        // it is on the screen while the other one goes on writing
        for id in 10..13 {
            society.apply(SocietyUpdate::Message(message(id, with, 2)));
            assert_eq!(unread(&society, with), 1);
            society.see(with);
            assert_eq!(society.what_to_ask(start + READ_PAUSE / 2), [], "not so often");
        }
        assert_eq!(society.what_to_ask(start + READ_PAUSE), [(with, 12)]);
        assert_eq!(society.message_count(with), 6);
        // whoever answers has read it
        society.apply(SocietyUpdate::Message(message(13, with, 2)));
        society.apply(SocietyUpdate::Message(message(14, with, ME)));
        assert_eq!(unread(&society, with), 0);
        society.apply(SocietyUpdate::Conversation { with, unread: 0, last: 0 });
        assert_eq!(society.message_count(with), 0);
    }

    #[test]
    fn whoever_leaves_an_alliance_forgets_what_was_said() {
        let mut society = Society::new(ME);
        let with = Conversation::Alliance;
        society.apply(alliance(5, &[2, ME, 3]));
        society.apply(SocietyUpdate::Message(message(1, with, 2)));
        society.apply(SocietyUpdate::Message(message(2, with, 3)));
        assert_eq!(society.summary(0).unread_alliance, 2);
        society.apply(SocietyUpdate::Silenced { account: 2, name: "Lucius".into(), silent: true });
        assert_eq!(society.message_count(with), 1);
        assert!(society.is_silenced("Lucius") && !society.is_silenced("Marcus"));
        society.apply(alliance(5, &[2, 3]));
        assert_eq!((society.message_count(with), society.summary(0).alliance), (0, 0));
        society.apply(SocietyUpdate::AllianceGone(5));
        assert!(society.alliance_of.is_empty());
    }

    #[test]
    fn a_server_cannot_fill_our_memory() {
        let mut society = Society::new(ME);
        for id in 1..2000 {
            society.apply(SocietyUpdate::Message(message(id, Conversation::Player(2), 2)));
            society.apply(SocietyUpdate::Message(message(id, Conversation::Player(id), id)));
        }
        assert_eq!(society.message_count(Conversation::Player(2)), MAX_MESSAGES);
        assert_eq!(society.rooms.len(), MAX_ROOMS);
        society.apply(alliance(1, &(1..5000).collect::<Vec<_>>()));
        assert_eq!(society.members(1).len(), MAX_MEMBERS);
    }

    #[test]
    fn goods_of_yesterday_do_not_count() {
        let mut society = Society::new(ME);
        let rules = SocietyRules { goods: 100, goods_to_allies: 300, ..SocietyRules::default() };
        society.apply(SocietyUpdate::Rules(rules));
        society.apply(SocietyUpdate::GoodsSent { day_ends: 1000, loads: 90, to_allies: 400 });
        let left = |now| (society.summary(now).goods_left, society.summary(now).goods_left_to_allies);
        assert_eq!((left(999), left(1000)), ((10, 0), (100, 300)));
    }
}
