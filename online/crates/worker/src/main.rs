//! One city in one process. Started and driven by the world server, see `claudius-ipc`.

use anyhow::{Context, Result};
use claudius_ipc::{read_message, write_message, Legion, Request, Response, Summary};
use claudius_protocol::{SimEvent, SimInput};
use claudius_sim_sys::{RawEvent, RawInput, Sim, SimError};
use std::io::{stdin, stdout, BufReader, BufWriter};
use std::path::Path;

fn main() -> Result<()> {
    let work_dir = std::env::args().nth(1).context("usage: claudius-sim-worker <work dir>")?;
    let mut sim = Sim::init(Path::new(&work_dir)).context("starting the engine")?;
    let mut input = BufReader::new(stdin().lock());
    let mut output = BufWriter::new(stdout().lock());
    while let Some(request) = read_message(&mut input)? {
        let response = handle(&mut sim, request)
            .unwrap_or_else(|error| Response::Failed { code: error.code(), message: error.to_string() });
        write_message(&mut output, &response)?;
    }
    Ok(())
}

fn handle(sim: &mut Sim, request: Request) -> Result<Response, SimError> {
    Ok(match request {
        Request::New { map_path, rules, seed } => {
            sim.new_city(Path::new(&map_path), &rules, seed)?;
            ready(sim)
        }
        Request::Load { snapshot } => {
            sim.load(&snapshot)?;
            ready(sim)
        }
        Request::Run { until, inputs, want_hash } => run(sim, until, &inputs, want_hash),
        Request::Save => Response::Saved { tick: sim.tick(), snapshot: sim.save()? },
        Request::Summary => Response::Summary(summary(sim)?),
        Request::Legions => Response::Legions(sim.legions().iter().map(legion).collect()),
    })
}

fn ready(sim: &Sim) -> Response {
    Response::Ready { tick: sim.tick(), sim_build: claudius_sim_sys::build_id().into() }
}

fn run(sim: &mut Sim, until: u32, inputs: &[(u32, SimInput)], want_hash: bool) -> Response {
    let mut results = Vec::with_capacity(inputs.len());
    let mut events = Vec::new();
    let mut pending = inputs.iter().peekable();
    while sim.tick() < until {
        let next = sim.tick() + 1;
        while let Some((_, input)) = pending.next_if(|(tick, _)| *tick <= next) {
            results.push(sim.apply(&raw_input(input)).map_or_else(SimError::code, |()| 0));
        }
        sim.step();
        while let Some(event) = sim.poll_event() {
            events.push(sim_event(&event));
        }
    }
    // inputs beyond `until` were not applied, the caller made a mistake
    results.resize(inputs.len(), SimError::BadArgs.code());
    Response::Ran { tick: sim.tick(), results, events, hash: want_hash.then(|| sim.hash()) }
}

fn raw_input(input: &SimInput) -> RawInput {
    let mut raw = RawInput {
        kind: input.kind,
        faction: input.faction,
        argc: input.args.len().min(16) as u8,
        ..Default::default()
    };
    for (to, from) in raw.args.iter_mut().zip(&input.args) {
        *to = *from;
    }
    raw
}

fn sim_event(raw: &RawEvent) -> SimEvent {
    let args = raw.args[..usize::from(raw.argc).min(raw.args.len())].to_vec();
    SimEvent { tick: raw.tick, seq: raw.seq, kind: raw.kind, args }
}

fn summary(sim: &mut Sim) -> Result<Summary, SimError> {
    let raw = sim.summary()?;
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

fn legion(raw: &claudius_sim_sys::Legion) -> Legion {
    Legion {
        formation: raw.formation_id,
        faction: raw.faction as u8,
        figure_type: raw.figure_type,
        alive: raw.alive,
        max: raw.max,
        morale: raw.morale,
        in_city: raw.in_city != 0,
    }
}
