//! One city in one process. Started and driven by the world server, see `claudius-ipc`.

use anyhow::{Context, Result};
use claudius_ipc::{serve, Engine, Legion, Refusal, Summary};
use claudius_protocol::{SimEvent, SimInput};
use claudius_sim_sys::{RawInput, Sim, SimError};
use std::io::{stdin, stdout, BufReader, BufWriter};
use std::path::Path;

fn main() -> Result<()> {
    let work_dir = std::env::args().nth(1).context("usage: claudius-sim-worker <work dir>")?;
    let mut augustus = Augustus(Sim::init(Path::new(&work_dir)).context("starting the engine")?);
    serve(&mut augustus, &mut BufReader::new(stdin().lock()), &mut BufWriter::new(stdout().lock()))?;
    Ok(())
}

struct Augustus(Sim);

fn refusal(error: SimError) -> Refusal {
    Refusal { code: error.code(), message: error.to_string() }
}

impl Engine for Augustus {
    fn build_id(&self) -> String {
        claudius_sim_sys::build_id().into()
    }

    fn new_city(&mut self, map_path: &str, rules: &str, seed: u32) -> Result<(), Refusal> {
        self.0.new_city(Path::new(map_path), rules, seed).map_err(refusal)
    }

    fn load(&mut self, snapshot: &[u8]) -> Result<(), Refusal> {
        self.0.load(snapshot).map_err(refusal)
    }

    fn save(&mut self) -> Result<Vec<u8>, Refusal> {
        self.0.save().map_err(refusal)
    }

    fn apply(&mut self, input: &SimInput) -> i32 {
        let mut raw = RawInput {
            kind: input.kind,
            faction: input.faction,
            argc: input.args.len().min(claudius_sim_sys::MAX_ARGS) as u8,
            ..Default::default()
        };
        for (to, from) in raw.args.iter_mut().zip(&input.args) {
            *to = *from;
        }
        self.0.apply(&raw).map_or_else(SimError::code, |()| 0)
    }

    fn step(&mut self) {
        self.0.step();
    }

    fn tick(&self) -> u32 {
        self.0.tick()
    }

    fn hash(&mut self) -> u64 {
        self.0.hash()
    }

    fn poll_event(&mut self) -> Option<SimEvent> {
        let raw = self.0.poll_event()?;
        let args = raw.args[..usize::from(raw.argc).min(raw.args.len())].to_vec();
        Some(SimEvent { tick: raw.tick, seq: raw.seq, kind: raw.kind, args })
    }

    fn summary(&mut self) -> Result<Summary, Refusal> {
        let raw = self.0.summary().map_err(refusal)?;
        let count = raw.resource_count.clamp(0, raw.stored.len() as i32) as usize;
        Ok(Summary {
            tick: raw.tick,
            year: raw.year,
            month: raw.month,
            day: raw.day,
            population: raw.population,
            treasury: raw.treasury,
            culture: raw.culture,
            prosperity: raw.prosperity,
            peace: raw.peace,
            favor: raw.favor,
            unemployment_percent: raw.unemployment_percent,
            num_legions: raw.num_legions,
            in_battle: raw.in_battle != 0,
            is_coastal: raw.is_coastal != 0,
            stored: raw.stored[..count].to_vec(),
            produces: (0..count).filter(|&r| raw.produces[r] != 0).map(|r| r as u8).collect(),
        })
    }

    fn legions(&mut self) -> Vec<Legion> {
        let legion = |raw: &claudius_sim_sys::Legion| Legion {
            formation: raw.formation_id,
            faction: raw.faction as u8,
            figure_type: raw.figure_type,
            alive: raw.alive,
            max: raw.max,
            morale: raw.morale,
            in_city: raw.in_city != 0,
        };
        self.0.legions().iter().map(legion).collect()
    }
}
