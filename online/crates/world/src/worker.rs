//! One `claudius-sim-worker` process, seen from here.

use crate::config::SimulationConfig;
use anyhow::{Context, Result};
use claudius_ipc::{decode, encode, Request, Response, MAX_FRAME};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::mpsc;

#[derive(Debug, thiserror::Error)]
pub enum WorkerError {
    #[error("the worker died: {0}")]
    Died(Ending),
    #[error("the worker does not answer")]
    Hung,
    #[error("the simulation refused: {message} ({code})")]
    Refused { code: i32, message: String },
    #[error("unexpected answer of the worker")]
    Unexpected,
}

/// How a process ended.
#[derive(Debug)]
pub struct Ending {
    text: String,
    /// By a signal that a program cannot give to itself by mistake: an operator, or the system without memory.
    pub killed: bool,
}

impl std::fmt::Display for Ending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

/// Requests are answered in order. Dropping it kills the process.
pub struct Worker {
    requests: mpsc::UnboundedSender<Vec<u8>>,
    responses: mpsc::Receiver<Response>,
    child: Child,
    // after `child`, so that the process is told to die before its files go away
    _work_dir: tempfile::TempDir,
}

impl Worker {
    pub fn spawn(config: &SimulationConfig, label: &str) -> Result<Worker> {
        let work_dir = tempfile::Builder::new().prefix("claudius-worker-").tempdir()?;
        let mut command = Command::new(&config.worker);
        command
            .arg(work_dir.path())
            .current_dir(work_dir.path())
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        confine(&mut command, config);
        let mut child = command.spawn().with_context(|| format!("starting {}", config.worker.display()))?;

        let (requests, requests_rx) = mpsc::unbounded_channel();
        let (responses_tx, responses) = mpsc::channel(64);
        tokio::spawn(write_requests(child.stdin.take().expect("piped"), requests_rx));
        tokio::spawn(read_responses(child.stdout.take().expect("piped"), responses_tx));
        tokio::spawn(log_output(child.stderr.take().expect("piped"), label.to_owned()));
        Ok(Worker { requests, responses, child, _work_dir: work_dir })
    }

    /// Does not wait. If the worker is dead, [`Worker::receive`] says so.
    pub fn send(&self, request: &Request) {
        let _ = self.requests.send(encode(request));
    }

    /// The next answer. `None` once the worker is dead. May be cancelled without losing anything.
    pub async fn receive(&mut self) -> Option<Response> {
        self.responses.recv().await
    }

    /// Asks and waits for the answer. Only when no other answer is on its way.
    pub async fn call(&mut self, request: &Request, timeout: Duration) -> Result<Response, WorkerError> {
        self.send(request);
        match tokio::time::timeout(timeout, self.receive()).await {
            Ok(Some(Response::Failed { code, message })) => Err(WorkerError::Refused { code, message }),
            Ok(Some(response)) => Ok(response),
            Ok(None) => Err(WorkerError::Died(self.ending().await)),
            Err(_) => Err(WorkerError::Hung),
        }
    }

    pub async fn ending(&mut self) -> Ending {
        match tokio::time::timeout(Duration::from_secs(1), self.child.wait()).await {
            Ok(Ok(status)) => {
                #[cfg(unix)]
                let killed = std::os::unix::process::ExitStatusExt::signal(&status) == Some(libc::SIGKILL);
                #[cfg(not(unix))]
                let killed = false;
                Ending { text: status.to_string(), killed }
            }
            Ok(Err(error)) => Ending { text: error.to_string(), killed: false },
            Err(_) => Ending { text: "it closed its pipe but still runs".into(), killed: false },
        }
    }

    pub fn process_id(&self) -> Option<u32> {
        self.child.id()
    }
}

#[cfg(unix)]
fn confine(command: &mut Command, config: &SimulationConfig) {
    let nice = config.worker_nice;
    #[cfg(target_os = "linux")]
    let memory = config.worker_memory_mb.saturating_mul(1024 * 1024);
    let prepare = move || {
        // Ctrl-C and the stop signal of a service reach the whole group. The server saves the cities first, and then
        // closes the pipe of each worker
        // SAFETY: only async-signal-safe calls between fork and exec
        unsafe {
            libc::signal(libc::SIGINT, libc::SIG_IGN);
            libc::signal(libc::SIGTERM, libc::SIG_IGN);
            libc::setpriority(libc::PRIO_PROCESS as _, 0, nice);
            #[cfg(target_os = "linux")]
            if memory > 0 {
                let limit = libc::rlimit { rlim_cur: memory, rlim_max: memory };
                if libc::setrlimit(libc::RLIMIT_AS, &limit) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
        }
        Ok(())
    };
    // SAFETY: see above
    unsafe { command.pre_exec(prepare) };
}

async fn write_requests(mut pipe: ChildStdin, mut requests: mpsc::UnboundedReceiver<Vec<u8>>) {
    while let Some(frame) = requests.recv().await {
        if pipe.write_all(&frame).await.is_err() {
            return; // dead, the reader notices too
        }
    }
}

async fn read_responses(pipe: ChildStdout, responses: mpsc::Sender<Response>) {
    let mut pipe = BufReader::new(pipe);
    loop {
        let Ok(length) = pipe.read_u32_le().await else { return };
        let length = length as usize;
        if length > MAX_FRAME {
            tracing::error!(length, "a worker sent a frame that is too large");
            return;
        }
        let mut payload = vec![0; length];
        if pipe.read_exact(&mut payload).await.is_err() {
            return;
        }
        let Ok(response) = decode(&payload) else {
            tracing::error!("a worker sent something unreadable: was it built from another version?");
            return;
        };
        if responses.send(response).await.is_err() {
            return;
        }
    }
}

/// The engine may repeat the same complaint every tick.
async fn log_output(pipe: ChildStderr, label: String) {
    const LINES: u32 = 20;
    const PERIOD: Duration = Duration::from_secs(10);
    const LONGEST_LINE: u64 = 1000;
    let mut pipe = BufReader::new(pipe);
    let mut line = Vec::new();
    let (mut since, mut count) = (Instant::now(), 0u32);
    loop {
        line.clear();
        match (&mut pipe).take(LONGEST_LINE).read_until(b'\n', &mut line).await {
            Ok(1..) => {}
            _ => return,
        }
        if since.elapsed() > PERIOD {
            if count > LINES {
                tracing::warn!(worker = label, lines = count - LINES, "output of the worker left out");
            }
            (since, count) = (Instant::now(), 0);
        }
        count += 1;
        if count > LINES {
            continue;
        }
        let text = String::from_utf8_lossy(&line);
        match text.trim_end().strip_prefix("INFO ") {
            Some(text) => tracing::debug!(worker = label, "{text}"),
            None => tracing::warn!(worker = label, "{}", text.trim_end()),
        }
    }
}
