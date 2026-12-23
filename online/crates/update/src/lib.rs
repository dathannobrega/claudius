//! The game looks for a newer release of itself, downloads it, takes its place and starts again.
//!
//! What is trusted: the certificate of the server with the releases, and the SHA-256 of each package in the manifest that it
//! gives. Nothing is installed without the player asking for it.

mod fetch;
mod install;
mod manifest;

pub use install::Target;
pub use manifest::{Manifest, Package};

use fetch::Fetcher;
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const LONGEST_INSTALLATION: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("the releases cannot be reached")]
    Network,
    #[error("what arrived is not what the release says")]
    Damaged,
    #[error("the game cannot write where it is")]
    MoveTheGame,
    #[error("the disk is full")]
    DiskFull,
    #[error("a file cannot be replaced")]
    File,
    #[error("this game cannot replace itself")]
    NotPossible,
    #[error("cancelled")]
    Cancelled,
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Error {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Error::DiskFull,
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Error::MoveTheGame,
            _ => Error::File,
        }
    }
}

/// Name of this computer in the manifest. None if there are no packages for it.
pub fn platform() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        Some("macos")
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        Some("windows-x64")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("linux-x64")
    } else {
        None
    }
}

/// In the browser of the player.
pub fn open_page(address: &str) {
    // it goes to another program
    if !address.starts_with("https://") {
        return;
    }
    let mut command = if cfg!(target_os = "macos") {
        std::process::Command::new("/usr/bin/open")
    } else if cfg!(windows) {
        let mut command = std::process::Command::new("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler");
        command
    } else {
        std::process::Command::new("xdg-open")
    };
    let _ = command.arg(address).spawn();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    /// Nobody has asked yet.
    #[default]
    Idle,
    Checking,
    /// There is nothing newer.
    Latest,
    /// There is a newer release.
    Available,
    Downloading,
    Installing,
    /// The new game is in place. It starts when this one ends.
    Ready,
    Failed(Error),
}

pub struct Settings {
    /// Where the files of the last release are.
    pub base: String,
    /// Of this game. 0 is a game that somebody compiled at home: it is never replaced.
    pub number: u32,
    /// Only for tests: without encryption, and the new game gets the variables of the test.
    pub is_test: bool,
    pub arguments: Vec<OsString>,
    pub directory: PathBuf,
}

#[derive(Default)]
struct Shared {
    state: State,
    manifest: Option<Manifest>,
    received: u64,
    /// A thread of an older attempt no longer changes anything.
    attempt: u64,
}

pub struct Updater {
    settings: Settings,
    target: Result<Target, Error>,
    fetcher: Arc<Fetcher>,
    shared: Arc<Mutex<Shared>>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Updater {
    pub fn new(settings: Settings) -> Updater {
        let target = Target::current();
        if let (Ok(target), true) = (&target, settings.number > 0) {
            target.clean_up();
        }
        let fetcher = Arc::new(Fetcher::new(&settings.base, settings.is_test));
        Updater { settings, target, fetcher, shared: Arc::default() }
    }

    /// Whether this game is one of the releases.
    pub fn is_release(&self) -> bool {
        self.settings.number > 0 && platform().is_some()
    }

    pub fn number(&self) -> u32 {
        self.settings.number
    }

    pub fn state(&self) -> State {
        lock(&self.shared).state
    }

    /// Number and size of the newer release.
    pub fn newer(&self) -> Option<(u32, u64)> {
        let shared = lock(&self.shared);
        let manifest = shared.manifest.as_ref()?;
        Some((manifest.number, manifest.package.as_ref()?.size))
    }

    pub fn received(&self) -> u64 {
        lock(&self.shared).received
    }

    /// Does nothing while something else goes on, or when the new game is already in place.
    pub fn check(&self) {
        let (Some(platform), true) = (platform(), self.is_release()) else { return };
        if matches!(self.state(), State::Checking | State::Downloading | State::Installing | State::Ready) {
            return;
        }
        let number = self.settings.number;
        self.run(State::Checking, move |fetcher, _| {
            let manifest = fetcher.manifest(platform)?;
            let is_newer = manifest.number > number && manifest.package.is_some();
            Ok((if is_newer { State::Available } else { State::Latest }, is_newer.then_some(manifest)))
        });
    }

    /// Downloads the newer release and puts it in the place of this one.
    pub fn install(&self) {
        let shared = lock(&self.shared);
        let is_busy = matches!(shared.state, State::Checking | State::Downloading | State::Installing | State::Ready);
        let Some(manifest) = shared.manifest.clone().filter(|_| !is_busy) else { return };
        drop(shared);
        let target = self.target.clone();
        self.run(State::Downloading, move |fetcher, attempt| {
            let target = target?;
            let package = manifest.package.as_ref().ok_or(Error::NotPossible)?;
            let path = target.prepare()?;
            let result = fetcher
                .package(package, &path, |received| attempt.set(|shared| shared.received = received))
                .and_then(|()| {
                    if !attempt.set(|shared| shared.state = State::Installing) {
                        return Err(Error::Cancelled);
                    }
                    target.install(&path)
                });
            if result.is_err() {
                target.clean_up();
            }
            result.map(|()| (State::Ready, Some(manifest)))
        });
    }

    /// Of a check or a download. What is being installed goes on.
    pub fn cancel(&self) {
        let mut shared = lock(&self.shared);
        if matches!(shared.state, State::Checking | State::Downloading) {
            shared.attempt += 1;
            shared.state = if shared.manifest.is_some() { State::Available } else { State::Idle };
        }
    }

    /// The last thing that the game does. Files that are being replaced are not left halfway.
    pub fn finish(&self, can_restart: bool) {
        let start = Instant::now();
        while self.state() == State::Installing && start.elapsed() < LONGEST_INSTALLATION {
            std::thread::sleep(Duration::from_millis(20));
        }
        if let (State::Ready, Ok(target), true) = (self.state(), &self.target, can_restart) {
            let is_of_the_test = |name: &OsString| {
                let name = name.to_string_lossy();
                let starts = ["CLAUDIUS_", "SDL_", "HOME", "CFFIXED_"];
                self.settings.is_test && starts.iter().any(|start| name.starts_with(start))
            };
            let environment: Vec<_> = std::env::vars_os().filter(|(name, _)| is_of_the_test(name)).collect();
            let _ = target.start(&self.settings.arguments, &self.settings.directory, &environment);
        }
    }

    fn run<F>(&self, state: State, work: F)
    where
        F: FnOnce(&Fetcher, &Attempt) -> Result<(State, Option<Manifest>), Error> + Send + 'static,
    {
        let mut shared = lock(&self.shared);
        shared.state = state;
        shared.received = 0;
        shared.attempt += 1;
        let attempt = Attempt { shared: self.shared.clone(), number: shared.attempt };
        let fetcher = self.fetcher.clone();
        drop(shared);
        let is_started = std::thread::Builder::new().name("update".into()).spawn({
            let attempt = attempt.clone();
            move || {
                let result = work(&fetcher, &attempt);
                attempt.set(|shared| match result {
                    Ok((state, manifest)) => (shared.state, shared.manifest) = (state, manifest),
                    Err(error) => shared.state = State::Failed(error),
                });
            }
        });
        if is_started.is_err() {
            attempt.set(|shared| shared.state = State::Failed(Error::NotPossible));
        }
    }
}

#[derive(Clone)]
struct Attempt {
    shared: Arc<Mutex<Shared>>,
    number: u64,
}

impl Attempt {
    /// @return false if this attempt was cancelled, and then nothing changes
    fn set(&self, change: impl FnOnce(&mut Shared)) -> bool {
        let mut shared = lock(&self.shared);
        let is_current = shared.attempt == self.number;
        if is_current {
            change(&mut shared);
        }
        is_current
    }
}
