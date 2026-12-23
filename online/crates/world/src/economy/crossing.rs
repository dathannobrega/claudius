//! What goes in and out of the cities. A city answers when it can, maybe days later.

use super::MAX_AMOUNT;
use crate::empire::{Delivery, Unit};
use anyhow::{anyhow, bail, Result};
use claudius_protocol::kinds::*;
use claudius_protocol::{ref_args, CityId, MarchId, OrderId, Resource, SimInput, StreamKey};
use futures_util::future::try_join_all;

/// Who waits for the answer of a city.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Order(OrderId),
    /// `rome_trades.id`
    Rome(i64),
    Gates,
    /// The ships of a march.
    Fleet(MarchId),
    /// `gifts.id`
    Gift(i64),
    /// `work_gifts.id`
    Work(i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// Gives denarii to the city. It always works and has no answer.
    Credit,
    /// Takes denarii, all of them or none.
    Debit(Purpose),
    Export(Purpose, Resource),
    Import(Purpose, Resource, /* by sea */ bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crossing {
    pub city: CityId,
    pub what: Move,
    pub amount: i32,
}

impl Crossing {
    /// More than once if the amount is too large for the simulation.
    pub fn credits(city: CityId, denarii: i64) -> impl Iterator<Item = Crossing> {
        let largest = i64::from(MAX_AMOUNT);
        let parts = (denarii + largest - 1) / largest;
        let part = move |index: i64| (denarii - index * largest).min(largest) as i32;
        (0..parts).map(move |index| Crossing { city, what: Move::Credit, amount: part(index) })
    }

    fn purpose(&self) -> Option<(Purpose, Resource)> {
        match self.what {
            Move::Credit => None,
            Move::Debit(purpose) => Some((purpose, super::goods::DENARII)),
            Move::Export(purpose, resource) | Move::Import(purpose, resource, _) => Some((purpose, resource)),
        }
    }

    fn input(&self, reference: i64) -> SimInput {
        let [low, high] = ref_args(reference);
        let goods = |resource: Resource, by_sea: bool| [low, high, resource.into(), self.amount, by_sea.into()];
        match self.what {
            Move::Credit => SimInput::new(SYS_TREASURY_CREDIT, FACTION_CITY, [low, high, self.amount]),
            Move::Debit(_) => SimInput::new(SYS_TREASURY_DEBIT, FACTION_CITY, [low, high, self.amount]),
            Move::Export(_, resource) => SimInput::new(SYS_EXPORT, FACTION_CITY, goods(resource, false)),
            Move::Import(_, resource, by_sea) => SimInput::new(SYS_IMPORT, FACTION_CITY, goods(resource, by_sea)),
        }
    }
}

/// Sends everything at once to the cities, and remembers what has to be answered. A city of the server has no treasury to put
/// denarii in, and whoever wants to ask it for something answers for it: see `shipments::ask`.
pub async fn send(unit: &Unit, crossings: &[Crossing], delivery: Delivery) -> Result<()> {
    if crossings.is_empty() {
        return Ok(());
    }
    let sql = "select nextval('refs'), exists (select 1 from cities c where c.id = u.city and c.neighbour > 0)
               from unnest($1::bigint[]) with ordinality as u (city, n) order by n";
    let cities: Vec<CityId> = crossings.iter().map(|crossing| crossing.city).collect();
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&cities]).await?;
    let (mut refs, mut sent): (Vec<i64>, Vec<Crossing>) = (Vec::new(), Vec::new());
    for (crossing, row) in crossings.iter().zip(&rows) {
        if !row.get::<_, bool>(1) {
            refs.push(row.get(0));
            sent.push(*crossing);
        } else if crossing.purpose().is_some() {
            bail!("nobody in the city {} can answer {crossing:?}", crossing.city);
        }
    }
    let crossings = &sent[..];

    let (mut waiting, mut cities, mut purposes, mut subjects) = (vec![], vec![], vec![], vec![]);
    let (mut resources, mut amounts) = (vec![], vec![]);
    for (crossing, reference) in crossings.iter().zip(&refs) {
        let Some((purpose, resource)) = crossing.purpose() else { continue };
        let (kind, subject): (i16, i64) = match purpose {
            Purpose::Order(order) => (0, order),
            Purpose::Rome(trade) => (1, trade),
            Purpose::Gates => (2, 0),
            Purpose::Fleet(march) => (3, march),
            Purpose::Gift(gift) => (4, gift),
            Purpose::Work(gift) => (5, gift),
        };
        waiting.push(*reference);
        cities.push(crossing.city);
        purposes.push(kind);
        subjects.push(subject);
        resources.push(i16::from(resource));
        amounts.push(crossing.amount);
    }
    if !waiting.is_empty() {
        let sql = "insert into crossings (ref, city, purpose, subject, resource, amount, at)
                   select r, c, p, s, g, a, $1 from unnest($2::bigint[], $3::bigint[], $4::smallint[], $5::bigint[],
                       $6::smallint[], $7::int[]) as u (r, c, p, s, g, a)";
        let statement = unit.prepare(sql).await?;
        let now = unit.now();
        unit.db().execute(&statement, &[&now, &waiting, &cities, &purposes, &subjects, &resources, &amounts]).await?;
    }

    let inputs: Vec<(StreamKey, SimInput)> = crossings
        .iter()
        .zip(&refs)
        .map(|(crossing, reference)| (StreamKey::City(crossing.city), crossing.input(*reference)))
        .collect();
    // the first one prepares the statement, and the others go together without waiting for each other
    let mut pushes = inputs.iter().map(|(stage, input)| unit.push_input(*stage, input, delivery));
    if let Some(first) = pushes.next() {
        first.await?;
    }
    try_join_all(pushes).await?;
    Ok(())
}

/// What a city was asked for.
pub struct Asked {
    pub purpose: Purpose,
    pub resource: Resource,
    pub amount: i32,
}

/// `None` if nobody waits for this answer: it has already come.
pub async fn answered(unit: &Unit, city: CityId, reference: i64) -> Result<Option<Asked>> {
    let sql = "delete from crossings where ref = $1 and city = $2 returning purpose, subject, resource, amount";
    let statement = unit.prepare(sql).await?;
    let Some(row) = unit.db().query_opt(&statement, &[&reference, &city]).await? else { return Ok(None) };
    let purpose = match (row.get::<_, i16>(0), row.get(1)) {
        (0, order) => Purpose::Order(order),
        (1, trade) => Purpose::Rome(trade),
        (2, _) => Purpose::Gates,
        (3, march) => Purpose::Fleet(march),
        (4, gift) => Purpose::Gift(gift),
        (5, gift) => Purpose::Work(gift),
        (other, _) => bail!("unknown purpose {other} of the crossing {reference}"),
    };
    let resource = Resource::try_from(row.get::<_, i16>(2)).map_err(|_| anyhow!("resource of {reference}"))?;
    Ok(Some(Asked { purpose, resource, amount: row.get(3) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_credits_are_split() {
        let amounts = |denarii| Crossing::credits(1, denarii).map(|crossing| crossing.amount).collect::<Vec<_>>();
        assert_eq!(amounts(0), []);
        assert_eq!(amounts(5), [5]);
        assert_eq!(amounts(1_000_000), [1_000_000]);
        assert_eq!(amounts(2_000_001), [1_000_000, 1_000_000, 1]);
    }
}
