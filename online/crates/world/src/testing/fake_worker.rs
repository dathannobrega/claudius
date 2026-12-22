//! Speaks like `claudius-sim-worker`, with the simple city of `claudius_world::testing` inside. Only for tests.

use claudius_ipc::{serve, Engine, IpcError, Legion, Refusal, Summary};
use claudius_protocol::{SimEvent, SimInput};
use claudius_world::testing::{poison, FakeCity};
use std::io::{stdin, stdout, BufReader, BufWriter};

fn main() -> Result<(), IpcError> {
    let mut worker = Mortal(FakeCity::default());
    serve(&mut worker, &mut BufReader::new(stdin().lock()), &mut BufWriter::new(stdout().lock()))
}

/// A city that really crashes and hangs where the engine would have a bug.
struct Mortal(FakeCity);

impl Engine for Mortal {
    fn apply(&mut self, input: &SimInput) -> i32 {
        match input.kind {
            poison::CRASH => std::process::abort(),
            poison::HANG => loop {
                std::thread::park();
            },
            _ => self.0.apply(input),
        }
    }

    fn step(&mut self) {
        if self.0.is_doomed() {
            std::process::abort();
        }
        self.0.step();
    }

    fn build_id(&self) -> String {
        self.0.build_id()
    }

    fn new_city(&mut self, map_path: &str, rules: &str, seed: u32) -> Result<(), Refusal> {
        self.0.new_city(map_path, rules, seed)
    }

    fn load(&mut self, snapshot: &[u8]) -> Result<(), Refusal> {
        self.0.load(snapshot)
    }

    fn save(&mut self) -> Result<Vec<u8>, Refusal> {
        self.0.save()
    }

    fn tick(&self) -> u32 {
        self.0.tick()
    }

    fn hash(&mut self) -> u64 {
        self.0.hash()
    }

    fn poll_event(&mut self) -> Option<SimEvent> {
        self.0.poll_event()
    }

    fn summary(&mut self) -> Result<Summary, Refusal> {
        self.0.summary()
    }

    fn legions(&mut self) -> Vec<Legion> {
        self.0.legions()
    }
}
