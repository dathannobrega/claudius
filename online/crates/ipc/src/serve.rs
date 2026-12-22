use crate::{read_message, write_message, IpcError, Legion, Request, Response, Summary};
use claudius_protocol::{SimEvent, SimInput};
use std::io::{Read, Write};

/// `sim_result` and what it means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub code: i32,
    pub message: String,
}

const BAD_ARGS: i32 = 2;
const NO_CITY: i32 = 8;

/// A simulation of one city, the C engine or the one of the tests.
pub trait Engine {
    fn build_id(&self) -> String;
    fn new_city(&mut self, map_path: &str, rules: &str, seed: u32) -> Result<(), Refusal>;
    fn load(&mut self, snapshot: &[u8]) -> Result<(), Refusal>;
    fn save(&mut self) -> Result<Vec<u8>, Refusal>;
    /// Returns a `sim_result`.
    fn apply(&mut self, input: &SimInput) -> i32;
    fn step(&mut self);
    fn tick(&self) -> u32;
    fn hash(&mut self) -> u64;
    fn poll_event(&mut self) -> Option<SimEvent>;
    fn summary(&mut self) -> Result<Summary, Refusal>;
    fn legions(&mut self) -> Vec<Legion>;
}

/// The whole life of a worker: answers requests until the other side closes the pipe.
pub fn serve(engine: &mut impl Engine, input: &mut impl Read, output: &mut impl Write) -> Result<(), IpcError> {
    let mut has_city = false;
    while let Some(request) = read_message(input)? {
        let response = handle(engine, &mut has_city, request)
            .unwrap_or_else(|refusal| Response::Failed { code: refusal.code, message: refusal.message });
        write_message(output, &response)?;
    }
    Ok(())
}

fn handle(engine: &mut impl Engine, has_city: &mut bool, request: Request) -> Result<Response, Refusal> {
    let founds = matches!(request, Request::New { .. } | Request::Load { .. });
    if !*has_city && !founds && request != Request::Identify {
        return Err(Refusal { code: NO_CITY, message: "no city loaded".into() });
    }
    if founds {
        *has_city = false;
    }
    Ok(match request {
        Request::New { map_path, rules, seed } => {
            engine.new_city(&map_path, &rules, seed)?;
            *has_city = true;
            Response::Ready { tick: engine.tick(), sim_build: engine.build_id() }
        }
        Request::Load { snapshot } => {
            engine.load(&snapshot)?;
            *has_city = true;
            Response::Ready { tick: engine.tick(), sim_build: engine.build_id() }
        }
        Request::Run { until, inputs, want_hash } => run(engine, until, &inputs, want_hash),
        Request::Save => Response::Saved { tick: engine.tick(), snapshot: engine.save()? },
        Request::Summary => Response::Summary(engine.summary()?),
        Request::Legions => Response::Legions(engine.legions()),
        Request::Identify => Response::Identity { sim_build: engine.build_id() },
        Request::Apply { input } => Response::Applied { result: engine.apply(&input) },
    })
}

fn run(engine: &mut impl Engine, until: u32, inputs: &[(u32, SimInput)], want_hash: bool) -> Response {
    let mut results = Vec::with_capacity(inputs.len());
    let mut events = Vec::new();
    let mut pending = inputs.iter().peekable();
    while engine.tick() < until {
        let next = engine.tick() + 1;
        while let Some((_, input)) = pending.next_if(|(tick, _)| *tick <= next) {
            results.push(engine.apply(input));
        }
        engine.step();
        while let Some(event) = engine.poll_event() {
            events.push(event);
        }
    }
    // inputs beyond `until` were not applied, the caller made a mistake
    results.resize(inputs.len(), BAD_ARGS);
    Response::Ran { tick: engine.tick(), results, events, hash: want_hash.then(|| engine.hash()) }
}
