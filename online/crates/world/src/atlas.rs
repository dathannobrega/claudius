//! The places of the empire, and the cities that are founded there.

use crate::config::Config;
use crate::empire::{self, Unit};
use crate::goals::{self, Deed};
use crate::neighbours;
use crate::stage::snapshot::Snapshot;
use crate::worker::{Worker, WorkerError};
use crate::world::World;
use anyhow::{bail, ensure, Context, Result};
use claudius_ipc::{Request, Response, Summary};
use claudius_protocol::{AccountId, CityId, RequestError, Slot, SlotId, WorldUpdate};
use serde::Deserialize;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Component, Path};
use std::sync::Arc;
use std::time::Duration;
use tokio_postgres::error::SqlState;

/// Loading a map the first time may be slow on a busy machine.
pub const FOUNDING_TIMEOUT: Duration = Duration::from_secs(60);

/// Before the name of a land that the simulation makes for the city, see `src/online/land.h`. Any other `map` is a file.
const LAND_PREFIX: &str = "land:";

const CHANGED: &str = "the program of the workers changed, the server must be restarted";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Atlas {
    #[serde(rename = "place")]
    places: Vec<Place>,
}

/// One entry of `atlas.toml`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// Never reuse the number of another place.
    pub id: SlotId,
    pub name: String,
    /// Thousandths of the width and height of the empire map.
    pub x: u16,
    pub y: u16,
    /// `land:` and a kind of land, or a file of `simulation.maps`.
    pub map: String,
    /// The same map with another seed is another land. A file has the same terrain, but produces other things.
    pub seed: i32,
}

pub fn read(path: &Path, maps: &Path) -> Result<Vec<Place>> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let atlas: Atlas = toml::from_str(&text).with_context(|| format!("in {}", path.display()))?;
    let (mut ids, mut names, mut positions) = (HashSet::new(), HashSet::new(), HashSet::new());
    for place in &atlas.places {
        let Place { id, name, x, y, map, .. } = place;
        ensure!(*id > 0 && ids.insert(*id), "atlas: number {id} is used twice or is not positive");
        ensure!(claudius_protocol::is_valid_name(name), "atlas: `{name}` is not a good name");
        ensure!(names.insert(name.to_lowercase()), "atlas: there are two places called {name}");
        ensure!(*x <= 1000 && *y <= 1000, "atlas: {name} is outside of the map");
        ensure!(positions.insert((*x, *y)), "atlas: {name} is in the same position as another place");
        // whether the simulation knows the kind of land is seen when it is asked about it
        let is_plain = Path::new(map).components().all(|part| matches!(part, Component::Normal(_)));
        ensure!(
            map.starts_with(LAND_PREFIX) || is_plain && maps.join(map).is_file(),
            "atlas: {name} needs the map `{map}`, which does not exist"
        );
    }
    Ok(atlas.places)
}

/// What the simulation says about a land.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Land {
    produces: Vec<i16>,
    coastal: bool,
}

/// Brings the table of places up to date with the file. A place where somebody lives keeps its land for ever.
pub async fn load(world: &Arc<World>, places: &[Place]) -> Result<()> {
    let lands = survey(world, places).await?;
    let mut client = world.pool.get().await?;
    let tx = client.transaction().await?;
    let taken: HashSet<SlotId> = tx.query("select slot from cities", &[]).await?.iter().map(|row| row.get(0)).collect();
    for place in places {
        let (x, y) = (place.x as i16, place.y as i16);
        if taken.contains(&place.id) {
            let sql = "update slots set name = $2, x = $3, y = $4 where id = $1";
            tx.execute(sql, &[&place.id, &place.name, &x, &y]).await?;
            continue;
        }
        let land = &lands[&(place.map.clone(), place.seed)];
        let sql = "insert into slots (id, name, x, y, map, seed, produces, coastal) values ($1, $2, $3, $4, $5, $6, $7, $8)
                   on conflict (id) do update set name = excluded.name, x = excluded.x, y = excluded.y, map = excluded.map,
                   seed = excluded.seed, produces = excluded.produces, coastal = excluded.coastal";
        let (map, seed, produces) = (&place.map, &place.seed, &land.produces);
        tx.execute(sql, &[&place.id, &place.name, &x, &y, map, seed, produces, &land.coastal]).await?;
    }
    let ids: Vec<SlotId> = places.iter().map(|place| place.id).collect();
    let sql = "delete from slots s where id <> all($1) and not exists (select 1 from cities c where c.slot = s.id)";
    let removed = tx.execute(sql, &[&ids]).await?;
    tx.commit().await?;
    tracing::info!(places = places.len(), removed, taken = taken.len(), "atlas ready");
    Ok(())
}

/// Asks the simulation once for every map and seed, and remembers the answer as long as neither the map nor the
/// simulation change.
async fn survey(world: &Arc<World>, places: &[Place]) -> Result<HashMap<(String, i32), Land>> {
    let mut hashes: HashMap<&str, i64> = HashMap::new();
    for place in places {
        if !hashes.contains_key(&place.map[..]) {
            let mut hasher = DefaultHasher::new();
            // the version of the simulation already says how it makes lands
            if !place.map.starts_with(LAND_PREFIX) {
                std::fs::read(world.config.simulation.maps.join(&place.map))?.hash(&mut hasher);
            }
            hashes.insert(&place.map, hasher.finish() as i64);
        }
    }
    let client = world.pool.get().await?;
    let sql = "select map, seed, map_hash, produces, coastal from lands where sim_build = $1";
    let rows = client.query(sql, &[&world.sim_build]).await?;
    let mut lands: HashMap<(String, i32), Land> = rows
        .iter()
        .filter(|row| hashes.get(row.get::<_, &str>(0)) == Some(&row.get(2)))
        .map(|row| ((row.get(0), row.get(1)), Land { produces: row.get(3), coastal: row.get(4) }))
        .collect();
    let mut missing: Vec<(String, i32)> = places.iter().map(|place| (place.map.clone(), place.seed)).collect();
    missing.retain(|key| !lands.contains_key(key));
    missing.sort();
    missing.dedup();
    if missing.is_empty() {
        if let Some(place) = places.first() {
            try_founding(&world.config, place).await?;
        }
        return Ok(lands);
    }

    tracing::info!(lands = missing.len(), "looking at the lands of the atlas");
    let share = missing.len().div_ceil(world.config.simulation.parallel_starts);
    let mut tasks = tokio::task::JoinSet::new();
    for part in missing.chunks(share) {
        tasks.spawn(look_at(world.clone(), part.to_vec()));
    }
    while let Some(found) = tasks.join_next().await {
        for ((map, seed), land) in found?? {
            let sql = "insert into lands (map, map_hash, seed, sim_build, produces, coastal) values ($1, $2, $3, $4, $5, $6)
                       on conflict (map, seed) do update set map_hash = excluded.map_hash, sim_build = excluded.sim_build,
                       produces = excluded.produces, coastal = excluded.coastal";
            let hash = hashes[&map[..]];
            client.execute(sql, &[&map, &hash, &seed, &world.sim_build, &land.produces, &land.coastal]).await?;
            lands.insert((map, seed), land);
        }
    }
    Ok(lands)
}

/// Whether the simulation accepts the map and the rules of the configuration. Nothing is kept.
pub async fn try_founding(config: &Config, place: &Place) -> Result<()> {
    let mut worker = Worker::spawn(&config.simulation, "test")?;
    found_with(config, &mut worker, &place.map, place.seed).await.context("founding a city as a test")?;
    Ok(())
}

async fn look_at(world: Arc<World>, lands: Vec<(String, i32)>) -> Result<Vec<((String, i32), Land)>> {
    let mut worker = Worker::spawn(&world.config.simulation, "atlas")?;
    let mut found = Vec::new();
    for (map, seed) in lands {
        let build = found_with(&world.config, &mut worker, &map, seed).await.with_context(|| format!("map {map}"))?;
        ensure!(build == world.sim_build, CHANGED);
        let summary = summary(&mut worker).await?;
        let produces = summary.produces.iter().map(|&resource| resource.into()).collect();
        found.push(((map, seed), Land { produces, coastal: summary.is_coastal }));
    }
    Ok(found)
}

/// Returns the version of the simulation.
pub async fn found_with(config: &Config, worker: &mut Worker, map: &str, seed: i32) -> Result<String> {
    let map_path = if map.starts_with(LAND_PREFIX) {
        map.to_owned()
    } else {
        let path = std::path::absolute(config.simulation.maps.join(map))?;
        path.to_str().context("the path of the maps is not UTF-8")?.to_owned()
    };
    let request = Request::New { map_path, rules: config.rules_text(), seed: seed as u32 };
    match worker.call(&request, FOUNDING_TIMEOUT).await? {
        Response::Ready { sim_build, .. } => Ok(sim_build),
        _ => bail!(WorkerError::Unexpected),
    }
}

pub(crate) async fn summary(worker: &mut Worker) -> Result<Summary> {
    match worker.call(&Request::Summary, FOUNDING_TIMEOUT).await? {
        Response::Summary(summary) => Ok(summary),
        _ => bail!(WorkerError::Unexpected),
    }
}

const SLOTS: &str = "select s.id, s.name, s.x, s.y, s.produces, s.coastal, c.id
                     from slots s left join cities c on c.slot = s.id";

fn read_slot(row: &tokio_postgres::Row) -> Slot {
    Slot {
        id: row.get(0),
        name: row.get(1),
        x: row.get::<_, i16>(2) as u16,
        y: row.get::<_, i16>(3) as u16,
        produces: row.get::<_, Vec<i16>>(4).into_iter().map(|resource| resource as u8).collect(),
        coastal: row.get(5),
        city: row.get(6),
    }
}

pub async fn slots(unit: &Unit) -> Result<Vec<Slot>> {
    let statement = unit.prepare(&format!("{SLOTS} order by s.id")).await?;
    Ok(unit.db().query(&statement, &[]).await?.iter().map(read_slot).collect())
}

pub async fn slot(unit: &Unit, id: SlotId) -> Result<Slot> {
    let statement = unit.prepare(&format!("{SLOTS} where s.id = $1")).await?;
    Ok(read_slot(&unit.db().query_one(&statement, &[&id]).await?))
}

/// Letters of any alphabet, digits, and what real names have between them. Nothing that cannot be seen.
pub fn is_good_name(name: &str) -> bool {
    claudius_protocol::is_valid_name(name)
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '\'' | '.' | '_'))
        && name.chars().any(char::is_alphanumeric)
        && !name.chars().any(is_filler)
        && !name.contains("  ")
}

/// Letters for Unicode, but there is nothing to see: with one of them anybody could have the name of somebody else.
pub fn is_filler(c: char) -> bool {
    matches!(c, '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}')
}

/// The city exists only when its first snapshot is stored, all at once: a crash leaves nothing.
pub async fn found_city(
    world: &World,
    account: AccountId,
    slot_id: SlotId,
    name: &str,
) -> Result<Result<CityId, RequestError>> {
    if !is_good_name(name) {
        return Ok(Err(RequestError::Invalid));
    }
    let (map, seed) = {
        let client = world.pool.get().await?;
        let sql = format!(
            "select s.map, s.seed, {}, (select count(*) from cities where owner = $3) from slots s where s.id = $1",
            neighbours::is_taken()
        );
        let Some(row) = client.query_opt(&sql, &[&slot_id, &empire::now(), &account]).await? else {
            return Ok(Err(RequestError::NotFound));
        };
        if row.get(2) {
            return Ok(Err(RequestError::Taken));
        }
        if row.get::<_, i64>(3) >= world.config.server.cities_per_account as i64 {
            return Ok(Err(RequestError::LimitReached));
        }
        (row.get::<_, String>(0), row.get::<_, i32>(1))
    };

    let (snapshot, summary) = {
        let _start = world.starts.acquire().await.expect("never closed");
        let mut worker = Worker::spawn(&world.config.simulation, "founding")?;
        world.metrics().worker_starts_total.inc();
        let build = found_with(&world.config, &mut worker, &map, seed).await?;
        ensure!(build == world.sim_build, CHANGED);
        let summary = summary(&mut worker).await?;
        match worker.call(&Request::Save, FOUNDING_TIMEOUT).await? {
            Response::Saved { tick, snapshot } => {
                (Snapshot::compress(tick, world.sim_build.clone(), snapshot).await?, summary)
            }
            _ => bail!(WorkerError::Unexpected),
        }
    };

    let mut unit = world.empire.begin().await?;
    neighbours::make_way(&mut unit, slot_id).await?;
    // somebody may have been faster, and the atlas may have changed
    let sql = "insert into cities (slot, owner, name, population, treasury)
               select s.id, $2, $3, $4, $5 from slots s
               where s.id = $1 and s.map = $6 and s.seed = $7
                   and (select count(*) from cities where owner = $2) < $8
               returning id";
    let max_cities = world.config.server.cities_per_account as i64;
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 8] =
        [&slot_id, &account, &name, &summary.population, &summary.treasury, &map, &seed, &max_cities];
    let city: CityId = match unit.db().query_opt(sql, &args).await {
        Ok(Some(row)) => row.get(0),
        Ok(None) => return Ok(Err(RequestError::LimitReached)),
        Err(error) if error.code() == Some(&SqlState::UNIQUE_VIOLATION) => return Ok(Err(RequestError::Taken)),
        Err(error) => return Err(error.into()),
    };
    let tick = i64::from(snapshot.tick);
    unit.db()
        .execute("insert into stages (kind, id, city, confirmed_tick) values (0, $1, $1, $2)", &[&city, &tick])
        .await?;
    unit.db()
        .execute(
            "insert into snapshots (kind, stage, tick, sim_build, data) values (0, $1, $2, $3, $4)",
            &[&city, &tick, &snapshot.sim_build, &&snapshot.data[..]],
        )
        .await?;
    crate::war::protect_new_city(&unit, city).await?;
    goals::on_deed(&mut unit, Deed::Founded { city, owner: account }).await?;
    unit.publish_city(city).await?;
    let slot = slot(&unit, slot_id).await?;
    unit.publish(WorldUpdate::Slot(slot));
    unit.commit().await?;
    tracing::info!(city, slot = slot_id, account, "city founded");
    Ok(Ok(city))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for good in ["Roma", "Colonia Agrippina", "Lutetia-2", "São Paulo", "Ἀθῆναι", "L'Aquila"] {
            assert!(is_good_name(good), "{good}");
        }
        for bad in ["", "ab", " Roma", "Ro\u{200b}ma", "Roma\u{202e}", "Ro\nma", "---", "Ro  ma", "<b>Roma</b>"] {
            assert!(!is_good_name(bad), "{bad}");
        }
        assert!(!is_good_name(&"a".repeat(33)));
        for filler in ['\u{115f}', '\u{1160}', '\u{3164}', '\u{ffa0}'] {
            assert!(!is_good_name(&format!("Lucius{filler}")), "a letter that nobody sees: {filler:?}");
        }
    }

    #[test]
    fn maps() {
        let dir = tempfile::tempdir().unwrap();
        let (atlas, maps) = (dir.path().join("atlas.toml"), dir.path().join("maps"));
        std::fs::create_dir(&maps).unwrap();
        std::fs::write(maps.join("Roma.map"), "").unwrap();
        let read = |map: &str| {
            let text = format!("[[place]]\nid = 1\nname = \"Roma\"\nx = 1\ny = 1\nmap = {map:?}\nseed = 1\n");
            std::fs::write(&atlas, text).unwrap();
            super::read(&atlas, &maps)
        };
        for good in ["Roma.map", "land:valley", "land:coast-northern"] {
            assert_eq!(read(good).unwrap()[0].map, good);
        }
        for bad in ["", "Capua.map", "../atlas.toml", "Land:valley"] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }
}
