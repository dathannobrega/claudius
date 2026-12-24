//! Where the server calls the rules of the empire.
//!
//! [`EmpireRules`] is the real thing: `economy` and `war`. Tests of the server put their own rules here.

#[cfg(test)]
mod tests;

use crate::empire::Unit;
use crate::{economy, goals, neighbours, panels, society, war, works};
use anyhow::Result;
use claudius_protocol::{
    AccountId, BattleId, CityId, ClientMessage, ReplyValue, RequestError, SimEvent, StreamKey, WorldUpdate,
};
use std::future::Future;
use std::pin::Pin;

pub type RuleFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'a>>;

pub trait Rules: Send + Sync + 'static {
    /// A request about the market or the war. On a refusal the caller drops the unit.
    fn handle_request<'a>(
        &'a self,
        unit: &'a mut Unit,
        account: AccountId,
        request: &'a ClientMessage,
    ) -> RuleFuture<'a, Result<ReplyValue, RequestError>>;

    /// A city was founded in this unit.
    fn on_founding<'a>(&'a self, unit: &'a mut Unit, account: AccountId, city: CityId) -> RuleFuture<'a, ()>;

    /// Events from 0x100 on. Called once per event, in the same unit that marks it as seen.
    fn on_event<'a>(
        &'a self,
        unit: &'a mut Unit,
        stage: StreamKey,
        city: CityId,
        event: &'a SimEvent,
    ) -> RuleFuture<'a, ()>;

    /// Each one runs about once per second, in a unit of its own.
    fn timers(&self) -> &'static [Timer];

    fn snapshot<'a>(&'a self, unit: &'a Unit, account: AccountId) -> RuleFuture<'a, Vec<WorldUpdate>>;

    fn faction_of<'a>(&'a self, unit: &'a Unit, battle: BattleId, account: AccountId) -> RuleFuture<'a, Option<u8>>;
}

pub struct Timer {
    pub name: &'static str,
    pub run: for<'a> fn(&'a mut Unit) -> RuleFuture<'a, ()>,
}

pub struct EmpireRules;

impl Rules for EmpireRules {
    fn handle_request<'a>(
        &'a self,
        unit: &'a mut Unit,
        account: AccountId,
        request: &'a ClientMessage,
    ) -> RuleFuture<'a, Result<ReplyValue, RequestError>> {
        Box::pin(async move {
            match request {
                ClientMessage::PlaceOrder { .. }
                | ClientMessage::CancelOrder { .. }
                | ClientMessage::TradeWithRome { .. }
                | ClientMessage::TradeRules { .. } => economy::handle_request(unit, account, request).await,
                ClientMessage::Society { what, .. } => society::handle_request(unit, account, what).await,
                ClientMessage::Goals { what, .. } => goals::handle_request(unit, account, *what).await,
                ClientMessage::Works { what, .. } => works::handle_request(unit, account, *what).await,
                ClientMessage::Panel { request, what } => {
                    match panels::on_press(unit, account, *request, what).await? {
                        // never another panel
                        Ok(request) => self.handle_request(unit, account, &request).await,
                        Err(refusal) => Ok(Err(refusal)),
                    }
                }
                _ => war::handle_request(unit, account, request).await,
            }
        })
    }

    fn on_founding<'a>(&'a self, unit: &'a mut Unit, account: AccountId, city: CityId) -> RuleFuture<'a, ()> {
        Box::pin(goals::on_deed(unit, goals::Deed::Founded { city, owner: account }))
    }

    fn on_event<'a>(
        &'a self,
        unit: &'a mut Unit,
        stage: StreamKey,
        city: CityId,
        event: &'a SimEvent,
    ) -> RuleFuture<'a, ()> {
        Box::pin(async move {
            match event.kind {
                0x100..0x200 => economy::on_event(unit, city, event).await,
                _ => war::on_event(unit, stage, event).await,
            }
        })
    }

    fn timers(&self) -> &'static [Timer] {
        &[
            Timer { name: "economy", run: |unit| Box::pin(economy::on_timer(unit)) },
            Timer { name: "war", run: |unit| Box::pin(war::on_timer(unit)) },
            Timer { name: "neighbours", run: |unit| Box::pin(neighbours::on_timer(unit)) },
            Timer { name: "goals", run: |unit| Box::pin(goals::on_timer(unit)) },
            Timer { name: "society", run: |unit| Box::pin(society::on_timer(unit)) },
            Timer { name: "works", run: |unit| Box::pin(works::on_timer(unit)) },
        ]
    }

    fn snapshot<'a>(&'a self, unit: &'a Unit, account: AccountId) -> RuleFuture<'a, Vec<WorldUpdate>> {
        Box::pin(async move {
            let mut updates = economy::snapshot(unit, account).await?;
            updates.extend(neighbours::snapshot(unit).await?);
            updates.extend(war::snapshot(unit, account).await?);
            updates.extend(goals::snapshot(unit, account).await?);
            updates.extend(society::snapshot(unit, account).await?);
            updates.extend(works::snapshot(unit, account).await?);
            updates.extend(panels::snapshot());
            Ok(updates)
        })
    }

    fn faction_of<'a>(&'a self, unit: &'a Unit, battle: BattleId, account: AccountId) -> RuleFuture<'a, Option<u8>> {
        Box::pin(war::faction_of(unit, battle, account))
    }
}
