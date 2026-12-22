//! Who has what, while it is not inside of a city. Double entry: whatever leaves an account enters another one.

use crate::empire::Unit;
use anyhow::{ensure, Result};
use claudius_protocol::{CityId, Resource};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Account {
    /// What a city received from the empire, minus what it gave. May be negative.
    City(CityId),
    /// Makes and destroys denarii and goods. May be negative.
    Rome,
    /// Denarii of the buy orders of a city.
    Escrow(CityId),
    /// Goods of the sell orders of a city.
    Market(CityId),
    /// Goods on their way to a city, waiting at its gates, or gathered as tribute for it.
    Transit(CityId),
}

impl Account {
    pub fn key(self) -> (i16, CityId) {
        match self {
            Account::City(city) => (0, city),
            Account::Rome => (1, 0),
            Account::Escrow(city) => (2, city),
            Account::Market(city) => (3, city),
            Account::Transit(city) => (4, city),
        }
    }
}

/// Everything that one operation moves.
pub struct Posting {
    /// Its name, unique for ever.
    operation: String,
    moves: BTreeMap<(Account, Account, Resource), i64>,
}

impl Posting {
    pub fn new(operation: String) -> Posting {
        Posting { operation, moves: BTreeMap::new() }
    }

    pub fn transfer(&mut self, commodity: Resource, amount: i64, from: Account, to: Account) {
        if amount != 0 {
            *self.moves.entry((from, to, commodity)).or_default() += amount;
        }
    }

    pub fn with(mut self, commodity: Resource, amount: i64, from: Account, to: Account) -> Posting {
        self.transfer(commodity, amount, from, to);
        self
    }
}

/// An operation that was already posted is an error, and so is taking from an account what it does not have.
pub async fn post(unit: &Unit, postings: &[Posting]) -> Result<()> {
    let lines: usize = postings.iter().map(|posting| posting.moves.len()).sum();
    let posted = insert(unit, postings).await?;
    ensure!(posted == lines, "{posted} of {lines} entries are new, the first is `{}`", postings[0].operation);
    Ok(())
}

/// `false` if it was already posted.
pub async fn post_once(unit: &Unit, posting: &Posting) -> Result<bool> {
    let posted = insert(unit, std::slice::from_ref(posting)).await?;
    ensure!(posted == 0 || posted == posting.moves.len(), "`{}` was half posted", posting.operation);
    Ok(posted > 0)
}

async fn insert(unit: &Unit, postings: &[Posting]) -> Result<usize> {
    let (mut operations, mut lines) = (Vec::new(), Vec::new());
    let (mut commodities, mut amounts) = (Vec::new(), Vec::new());
    let (mut from_kinds, mut from_cities, mut to_kinds, mut to_cities) = (vec![], vec![], vec![], vec![]);
    for posting in postings {
        for (line, ((from, to, commodity), amount)) in posting.moves.iter().enumerate() {
            operations.push(&posting.operation[..]);
            lines.push(line as i16);
            commodities.push(i16::from(*commodity));
            amounts.push(*amount);
            let ((from_kind, from_city), (to_kind, to_city)) = (from.key(), to.key());
            from_kinds.push(from_kind);
            from_cities.push(from_city);
            to_kinds.push(to_kind);
            to_cities.push(to_city);
        }
    }
    if operations.is_empty() {
        return Ok(0);
    }
    let sql = "insert into ledger_entries
                   (operation, line, at, commodity, amount, from_kind, from_city, to_kind, to_city)
               select o, l, $1, c, a, fk, fc, tk, tc
               from unnest($2::text[], $3::smallint[], $4::smallint[], $5::bigint[],
                           $6::smallint[], $7::bigint[], $8::smallint[], $9::bigint[]) as u (o, l, c, a, fk, fc, tk, tc)
               on conflict (operation, line) do nothing";
    let statement = unit.prepare(sql).await?;
    let now = unit.now();
    let inserted = unit
        .db()
        .execute(
            &statement,
            &[&now, &operations, &lines, &commodities, &amounts, &from_kinds, &from_cities, &to_kinds, &to_cities],
        )
        .await?;
    Ok(inserted as usize)
}
