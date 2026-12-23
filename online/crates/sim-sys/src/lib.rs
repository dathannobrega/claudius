//! Safe access to the Augustus engine. One city per process: the engine keeps its state in globals.

pub mod commands;
#[cfg(feature = "testkit")]
pub mod economy;
#[cfg(feature = "testkit")]
pub mod inspect;
#[cfg(feature = "testkit")]
pub mod script;
#[cfg(feature = "testkit")]
pub mod testkit;
mod types;
#[cfg(feature = "testkit")]
pub mod upkeep;

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub use types::*;

extern "C" {
    fn sim_build_id() -> *const c_char;
    fn sim_init_headless(work_dir: *const c_char) -> c_int;
    fn sim_new_city(map_path: *const c_char, rules: *const c_char, seed: u32) -> c_int;
    fn sim_save(out: *mut *mut u8, out_size: *mut usize) -> c_int;
    fn sim_load(data: *const u8, size: usize) -> c_int;
    fn sim_free(ptr: *mut c_void);
    fn sim_apply(input: *const RawInput) -> c_int;
    fn sim_step();
    fn sim_tick() -> u32;
    fn sim_hash() -> u64;
    fn sim_poll_event(out: *mut RawEvent) -> c_int;
    fn sim_get_summary(out: *mut RawSummary) -> c_int;
    fn sim_get_room(resource: c_int) -> c_int;
    fn sim_get_legions(out: *mut Legion, max: c_int) -> c_int;
    fn sim_hash_report(out: *mut c_char, max: usize) -> usize;
}

/// `sim_result` of the C API, without `SIM_OK`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SimError {
    #[error("unknown input")]
    UnknownInput,
    #[error("bad arguments")]
    BadArgs,
    #[error("not allowed now")]
    NotAllowed,
    #[error("refused by the rules of the game")]
    Rejected,
    #[error("reference already applied")]
    DuplicateRef,
    #[error("invalid snapshot")]
    BadSnapshot,
    #[error("snapshot of another version")]
    Version,
    #[error("no city loaded")]
    NoCity,
    #[error("map cannot be loaded")]
    BadMap,
    #[error("engine error {0}")]
    Other(i32),
}

impl SimError {
    pub fn code(self) -> i32 {
        match self {
            SimError::UnknownInput => 1,
            SimError::BadArgs => 2,
            SimError::NotAllowed => 3,
            SimError::Rejected => 4,
            SimError::DuplicateRef => 5,
            SimError::BadSnapshot => 6,
            SimError::Version => 7,
            SimError::NoCity => 8,
            SimError::BadMap => 9,
            SimError::Other(code) => code,
        }
    }

    fn check(code: c_int) -> Result<(), SimError> {
        Err(match code {
            0 => return Ok(()),
            1 => SimError::UnknownInput,
            2 => SimError::BadArgs,
            3 => SimError::NotAllowed,
            4 => SimError::Rejected,
            5 => SimError::DuplicateRef,
            6 => SimError::BadSnapshot,
            7 => SimError::Version,
            8 => SimError::NoCity,
            9 => SimError::BadMap,
            other => SimError::Other(other),
        })
    }
}

/// Identity of the simulation this binary was built from.
pub fn build_id() -> &'static str {
    // SAFETY: returns a static, NUL terminated string
    unsafe { CStr::from_ptr(sim_build_id()) }.to_str().expect("build id is ASCII")
}

static TAKEN: AtomicBool = AtomicBool::new(false);

/// The engine of this process. Not `Sync` nor `Send`-shared on purpose: every call goes through one owner.
pub struct Sim {
    _not_sync: std::marker::PhantomData<*mut ()>,
}

impl Sim {
    /// Starts the engine. Panics when called twice in the same process.
    pub fn init(work_dir: &Path) -> Result<Sim, SimError> {
        assert!(!TAKEN.swap(true, Ordering::SeqCst), "the engine supports one city per process");
        let dir = path_to_c(work_dir)?;
        // SAFETY: valid string, and the flag above guarantees a single caller
        if unsafe { sim_init_headless(dir.as_ptr()) } == 0 {
            return Err(SimError::BadArgs);
        }
        Ok(Sim { _not_sync: std::marker::PhantomData })
    }

    /// `map` is a file, or the name of a land that the engine makes, see `map_path`.
    pub fn new_city(&mut self, map: &Path, rules: &str, seed: u32) -> Result<(), SimError> {
        let map = path_to_c(map)?;
        let rules = CString::new(rules).map_err(|_| SimError::BadArgs)?;
        // SAFETY: valid strings that outlive the call
        SimError::check(unsafe { sim_new_city(map.as_ptr(), rules.as_ptr(), seed) })
    }

    pub fn save(&mut self) -> Result<Vec<u8>, SimError> {
        let mut data = std::ptr::null_mut();
        let mut size = 0;
        // SAFETY: on success the engine returns `size` readable bytes that we release right after copying
        unsafe {
            SimError::check(sim_save(&mut data, &mut size))?;
            let copy = std::slice::from_raw_parts(data, size).to_vec();
            sim_free(data.cast());
            Ok(copy)
        }
    }

    pub fn load(&mut self, snapshot: &[u8]) -> Result<(), SimError> {
        // SAFETY: the engine only reads the given range
        SimError::check(unsafe { sim_load(snapshot.as_ptr(), snapshot.len()) })
    }

    pub fn apply(&mut self, input: &RawInput) -> Result<(), SimError> {
        // SAFETY: plain data with the layout of the C struct
        SimError::check(unsafe { sim_apply(input) })
    }

    pub fn step(&mut self) {
        // SAFETY: no arguments
        unsafe { sim_step() }
    }

    pub fn tick(&self) -> u32 {
        // SAFETY: no arguments
        unsafe { sim_tick() }
    }

    pub fn hash(&mut self) -> u64 {
        // SAFETY: no arguments
        unsafe { sim_hash() }
    }

    pub fn poll_event(&mut self) -> Option<RawEvent> {
        let mut event = RawEvent::default();
        // SAFETY: `event` is writable
        (unsafe { sim_poll_event(&mut event) } != 0).then_some(event)
    }

    pub fn summary(&mut self) -> Result<RawSummary, SimError> {
        let mut summary = RawSummary::default();
        // SAFETY: `summary` is writable
        SimError::check(unsafe { sim_get_summary(&mut summary) })?;
        Ok(summary)
    }

    /// Loads of a resource that the city would take in now.
    pub fn room(&mut self, resource: i32) -> i32 {
        // SAFETY: any number is good
        unsafe { sim_get_room(resource) }
    }

    pub fn legions(&mut self) -> Vec<Legion> {
        let mut legions = [Legion::default(); 64];
        // SAFETY: the engine writes at most `len` entries
        let count = unsafe { sim_get_legions(legions.as_mut_ptr(), legions.len() as c_int) };
        legions[..count.max(0) as usize].to_vec()
    }

    pub fn hash_report(&mut self) -> String {
        let mut text = vec![0u8; 64 * 1024];
        // SAFETY: the engine writes at most `len` bytes
        let size = unsafe { sim_hash_report(text.as_mut_ptr().cast(), text.len()) };
        text.truncate(size);
        String::from_utf8_lossy(&text).into_owned()
    }
}

/// What the engine needs to find the map that a person wrote: it works in another folder, so a file needs its whole path.
/// The name of a land (`land:valley`, see `src/online/land.h`) is not a file.
pub fn map_path(name: &str) -> std::io::Result<PathBuf> {
    if name.starts_with("land:") {
        return Ok(name.into());
    }
    std::fs::canonicalize(name)
}

fn path_to_c(path: &Path) -> Result<CString, SimError> {
    CString::new(path.to_str().ok_or(SimError::BadArgs)?).map_err(|_| SimError::BadArgs)
}
