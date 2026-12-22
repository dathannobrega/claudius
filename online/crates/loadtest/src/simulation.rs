//! `claudius-sim-worker` as the simulation of a player.

use anyhow::{bail, Context, Result};
use claudius_ipc::{read_message, write_message, Request, Response};
use claudius_protocol::SimInput;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

pub struct Simulation {
    process: Child,
    requests: ChildStdin,
    responses: BufReader<ChildStdout>,
    directory: PathBuf,
}

impl Simulation {
    pub fn start(program: &Path, directory: PathBuf) -> Result<Simulation> {
        std::fs::create_dir_all(&directory)?;
        let mut process = Command::new(program)
            .arg(&directory)
            .current_dir(&directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("starting {}", program.display()))?;
        let requests = process.stdin.take().expect("piped");
        let responses = BufReader::new(process.stdout.take().expect("piped"));
        Ok(Simulation { process, requests, responses, directory })
    }

    fn call(&mut self, request: &Request) -> Result<Response> {
        write_message(&mut self.requests, request)?;
        match read_message(&mut self.responses)?.context("the simulation died")? {
            Response::Failed { code, message } => bail!("the simulation refused: {message} ({code})"),
            response => Ok(response),
        }
    }

    /// Returns the tick of the snapshot.
    pub fn load(&mut self, snapshot: Vec<u8>) -> Result<u32> {
        match self.call(&Request::Load { snapshot })? {
            Response::Ready { tick, .. } => Ok(tick),
            other => bail!("unexpected {other:?}"),
        }
    }

    /// Simulates until `until` and returns the hash, if wanted.
    pub fn run(&mut self, until: u32, inputs: Vec<(u32, SimInput)>, want_hash: bool) -> Result<Option<u64>> {
        match self.call(&Request::Run { until, inputs, want_hash })? {
            Response::Ran { hash, .. } => Ok(hash),
            other => bail!("unexpected {other:?}"),
        }
    }
}

impl Drop for Simulation {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        // only if it is empty
        let _ = std::fs::remove_dir(&self.directory);
    }
}

pub fn identify(program: &Path) -> Result<String> {
    let directory = std::env::temp_dir().join(format!("claudius-bots-{}", std::process::id()));
    match Simulation::start(program, directory)?.call(&Request::Identify)? {
        Response::Identity { sim_build } => Ok(sim_build),
        other => bail!("unexpected {other:?}"),
    }
}
