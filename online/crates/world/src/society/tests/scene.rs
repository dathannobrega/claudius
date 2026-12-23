use crate::empire::Outgoing;
use crate::society;
use crate::war::tests::scene::Scene as War;
use claudius_protocol::{
    AccountId, Alliance, AllianceId, CityId, Conversation, Message, MessageId, Millis, Notice, Proposal, ProposalId,
    ReplyValue, RequestError, Resource, SocietyNotice, SocietyRequest, SocietyUpdate, WorldUpdate,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Deref, DerefMut};

/// The one of the war, with cities whose answers are chosen by the test, and with what the players see of each other.
pub struct Scene {
    war: War,
    /// Everything that the players heard since the beginning.
    views: BTreeMap<AccountId, View>,
    alliances: BTreeMap<AllianceId, Alliance>,
}

impl Deref for Scene {
    type Target = War;

    fn deref(&self) -> &War {
        &self.war
    }
}

impl DerefMut for Scene {
    fn deref_mut(&mut self) -> &mut War {
        &mut self.war
    }
}

impl Scene {
    pub async fn new() -> Scene {
        Scene::of(War::new().await)
    }

    pub fn of(war: War) -> Scene {
        Scene { war, views: BTreeMap::new(), alliances: BTreeMap::new() }
    }

    /// Governors with a city each, far enough from each other.
    pub async fn governors<const N: usize>(&self) -> [(AccountId, CityId); N] {
        let mut governors = [(0, 0); N];
        for (i, governor) in governors.iter_mut().enumerate() {
            let position = (100 + 80 * (i % 10) as i16, 200 + 300 * (i / 10) as i16);
            *governor = self.city(&format!("Governor {i}"), position).await;
        }
        governors
    }

    pub async fn ask(&self, account: AccountId, request: SocietyRequest) -> Result<(), RequestError> {
        let mut unit = self.unit().await;
        let reply = society::handle_request(&mut unit, account, &request).await.unwrap();
        // as the server does
        match reply {
            Ok(_) => unit.commit().await.unwrap(),
            Err(_) => unit.rollback().await.unwrap(),
        }
        reply.map(|value| assert_eq!(value, ReplyValue::Done))
    }

    pub async fn offer(&self, from: AccountId, to: AccountId) -> Result<(), RequestError> {
        self.ask(from, SocietyRequest::OfferPact { to }).await
    }

    pub async fn answer(&self, account: AccountId, proposal: ProposalId, accept: bool) -> Result<(), RequestError> {
        self.ask(account, SocietyRequest::Answer { proposal, accept }).await
    }

    pub async fn peace(&self, one: AccountId, other: AccountId) {
        self.offer(one, other).await.unwrap();
        self.offer(other, one).await.unwrap();
        assert!(self.are_at_peace(one, other).await);
    }

    /// The alliance of the first one, with all the others in it.
    pub async fn alliance(&mut self, name: &str, members: &[AccountId]) {
        self.ask(members[0], SocietyRequest::FoundAlliance { name: name.into() }).await.unwrap();
        for &member in &members[1..] {
            self.join(members[0], member).await.unwrap();
        }
    }

    /// Somebody is invited, and accepts.
    pub async fn join(&mut self, by: AccountId, account: AccountId) -> Result<(), RequestError> {
        self.ask(by, SocietyRequest::Invite { to: account }).await?;
        let invitation = self.invitation(by, account).await.expect("an invitation");
        self.answer(account, invitation, true).await
    }

    pub async fn invitation(&mut self, by: AccountId, account: AccountId) -> Option<ProposalId> {
        let view = self.snapshot(account).await;
        let mut proposals = view.proposals.into_values();
        proposals.find(|proposal| proposal.from == by && proposal.alliance.is_some()).map(|proposal| proposal.id)
    }

    /// The only offer that this player sees.
    pub async fn only_proposal(&self, account: AccountId) -> Proposal {
        let proposals: Vec<_> = self.snapshot(account).await.proposals.into_values().collect();
        assert_eq!(proposals.len(), 1, "{proposals:?}");
        proposals[0].clone()
    }

    pub async fn write(&self, from: AccountId, to: Conversation, text: &str) -> Result<(), RequestError> {
        self.ask(from, SocietyRequest::SendMessage { to, text: text.into() }).await
    }

    pub async fn give(
        &self,
        (account, from): (AccountId, CityId),
        to: CityId,
        resource: Resource,
        quantity: i32,
    ) -> Result<(), RequestError> {
        self.ask(account, SocietyRequest::SendGoods { from, to, resource, quantity }).await
    }

    pub async fn are_at_peace(&self, one: AccountId, other: AccountId) -> bool {
        let unit = self.unit().await;
        let answer = society::are_at_peace(&unit, one, other).await.unwrap();
        assert_eq!(society::are_at_peace(&unit, other, one).await.unwrap(), answer, "it is mutual");
        answer
    }

    pub async fn members(&self, account: AccountId) -> Vec<AccountId> {
        let alliances = self.all_alliances().await;
        let own = alliances.into_values().find(|alliance| alliance.members.contains(&account));
        own.map_or(Vec::new(), |alliance| alliance.members)
    }

    pub async fn all_alliances(&self) -> BTreeMap<AllianceId, Alliance> {
        self.snapshot(0).await.alliances
    }

    /// Time passes with the server working, also for the society.
    pub async fn pass(&mut self, seconds: i64) {
        self.war.after(seconds).await;
        self.skip(0).await;
    }

    /// Time passes without the server.
    pub async fn skip(&mut self, seconds: i64) {
        self.war.stopped(seconds).await;
        let mut unit = self.unit().await;
        society::on_timer(&mut unit).await.unwrap();
        unit.commit().await.unwrap();
    }

    /// What somebody who connects now sees.
    pub async fn snapshot(&self, account: AccountId) -> View {
        let mut view = View { account, ..View::default() };
        for update in society::snapshot(&self.unit().await, account).await.unwrap() {
            let WorldUpdate::Society(update) = update else { panic!("{update:?}") };
            view.apply(update);
        }
        view.at(self.now)
    }

    /// Everybody hears what happened since the last time. Returns it.
    pub fn listen(&mut self) -> Vec<Outgoing> {
        let outgoing = self.war.outgoing();
        for what in &outgoing {
            match what {
                Outgoing::World(WorldUpdate::Society(update)) => {
                    match update {
                        SocietyUpdate::Alliance(alliance) => drop(self.alliances.insert(alliance.id, alliance.clone())),
                        SocietyUpdate::AllianceGone(id) => drop(self.alliances.remove(id)),
                        other => panic!("everybody hears {other:?}"),
                    }
                    for view in self.views.values_mut() {
                        view.apply(update.clone());
                    }
                }
                Outgoing::Private(account, WorldUpdate::Society(update)) => {
                    self.view_mut(*account).apply(update.clone());
                }
                _ => {}
            }
        }
        outgoing
    }

    fn view_mut(&mut self, account: AccountId) -> &mut View {
        let alliances = &self.alliances;
        let new = || View { account, alliances: alliances.clone(), ..View::default() };
        self.views.entry(account).or_insert_with(new)
    }

    /// Whoever was there all the time knows the same as somebody who comes now.
    pub async fn check_views(&mut self, accounts: &[AccountId]) {
        self.listen();
        let now = self.now;
        for &account in accounts {
            let known = self.view_mut(account).clone().at(now);
            assert_eq!(known, self.snapshot(account).await, "what {account} sees");
        }
    }

    /// Who hears what about the society since the last time, without messages about anything else.
    pub fn told(&mut self) -> Vec<(AccountId, SocietyNotice)> {
        let notice = |outgoing| match outgoing {
            Outgoing::Notice(account, Notice::Society(notice)) => Some((account, notice)),
            _ => None,
        };
        self.listen().into_iter().filter_map(notice).collect()
    }

    /// Who got something of their own since the last time.
    pub fn concerned(&mut self) -> BTreeSet<AccountId> {
        let account = |outgoing| match outgoing {
            Outgoing::Private(account, _) | Outgoing::Notice(account, _) => Some(account),
            _ => None,
        };
        self.listen().into_iter().filter_map(account).collect()
    }

    /// The messages that a player gets when asking for all of them.
    pub async fn read(&mut self, account: AccountId, with: Conversation) -> Result<Vec<String>, RequestError> {
        self.read_since(account, with, 0).await
    }

    pub async fn read_since(
        &mut self,
        account: AccountId,
        with: Conversation,
        known: MessageId,
    ) -> Result<Vec<String>, RequestError> {
        self.listen();
        self.ask(account, SocietyRequest::ReadMessages { with, known }).await?;
        let mut texts = Vec::new();
        for outgoing in self.listen() {
            match outgoing {
                Outgoing::Private(to, WorldUpdate::Society(SocietyUpdate::History(messages))) => {
                    assert_eq!(to, account);
                    assert!(messages.iter().all(|message| message.with == with));
                    texts.extend(messages.into_iter().map(|message| message.text));
                }
                Outgoing::Private(
                    to,
                    WorldUpdate::Society(SocietyUpdate::Conversation { with: other, unread, .. }),
                ) => {
                    assert_eq!((to, other, unread), (account, with, 0));
                }
                other => panic!("{other:?}"),
            }
        }
        Ok(texts)
    }

    pub async fn check(&self) {
        self.war.audit().await;
        let books = crate::economy::audit(&mut self.database.client().await).await.unwrap();
        assert_eq!(books.problems, [""; 0]);
    }
}

/// What a player knows about the others, put together from the updates as a client does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub account: AccountId,
    pub pacts: BTreeMap<AccountId, Option<Millis>>,
    pub proposals: BTreeMap<ProposalId, Proposal>,
    pub alliances: BTreeMap<AllianceId, Alliance>,
    /// Unread messages and the time of the last one.
    pub conversations: BTreeMap<Conversation, (i32, Millis)>,
    pub silenced: BTreeSet<AccountId>,
    /// Until when, for others and for allies.
    pub sent: (Millis, i32, i32),
}

impl View {
    pub fn unread(&self, with: Conversation) -> i32 {
        self.conversations.get(&with).map_or(0, |(unread, _)| *unread)
    }

    fn apply(&mut self, update: SocietyUpdate) {
        match update {
            SocietyUpdate::Rules(_) | SocietyUpdate::History(_) => {}
            SocietyUpdate::Pact { with, ends } => drop(self.pacts.insert(with, ends)),
            SocietyUpdate::PactGone { with } => drop(self.pacts.remove(&with).expect("a pact that was known")),
            SocietyUpdate::Proposal(proposal) => {
                assert!(self.account == proposal.from || self.account == proposal.to, "{proposal:?}");
                self.proposals.insert(proposal.id, proposal);
            }
            SocietyUpdate::ProposalGone(id) => drop(self.proposals.remove(&id).expect("a proposal that was known")),
            SocietyUpdate::Alliance(alliance) => {
                self.alliances.insert(alliance.id, alliance);
                self.forget_the_alliance();
            }
            SocietyUpdate::AllianceGone(id) => {
                self.alliances.remove(&id);
                self.forget_the_alliance();
            }
            SocietyUpdate::Conversation { with, last: 0, .. } => drop(self.conversations.remove(&with)),
            SocietyUpdate::Conversation { with, unread, last } => {
                self.conversations.insert(with, (unread, last));
            }
            SocietyUpdate::Message(Message { with, author, at, .. }) => {
                let (unread, last) = self.conversations.entry(with).or_default();
                *unread = if author == self.account { 0 } else { *unread + 1 };
                *last = at;
            }
            SocietyUpdate::Silenced { account, silent: true, .. } => drop(self.silenced.insert(account)),
            SocietyUpdate::Silenced { account, .. } => drop(self.silenced.remove(&account)),
            SocietyUpdate::GoodsSent { day_ends, loads, to_allies } => self.sent = (day_ends, loads, to_allies),
        }
    }

    fn forget_the_alliance(&mut self) {
        if !self.alliances.values().any(|alliance| alliance.members.contains(&self.account)) {
            self.conversations.remove(&Conversation::Alliance);
        }
    }

    /// Every day begins with nothing sent.
    fn at(mut self, now: Millis) -> View {
        let day = 24 * 3_600_000;
        if self.sent.0 <= now {
            self.sent = ((now / day + 1) * day, 0, 0);
        }
        self
    }
}
