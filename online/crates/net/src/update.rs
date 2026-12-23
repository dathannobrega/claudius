//! The functions of `update.h`: the game replaces itself with its last release.

use crate::abi::{UpdateError, UpdateState};
use crate::ffi::{catch, string};
use claudius_update::{Error, Settings, State, Updater};
use std::ffi::{c_char, c_int};
use std::sync::{Mutex, PoisonError};

static UPDATER: Mutex<Option<Updater>> = Mutex::new(None);

fn with<R>(otherwise: R, action: impl FnOnce(&Updater) -> R) -> R {
    catch(None, || UPDATER.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map(action)).unwrap_or(otherwise)
}

/// # Safety
/// `address` must be NULL or a NUL terminated string.
#[no_mangle]
pub unsafe extern "C" fn cu_start(address: *const c_char, number: c_int, is_test: c_int) {
    catch((), || {
        let updater = Updater::new(Settings {
            base: unsafe { string(address) },
            number: number.try_into().unwrap_or(0),
            is_test: is_test != 0,
            arguments: std::env::args_os().skip(1).collect(),
            directory: std::env::current_dir().unwrap_or_default(),
        });
        *UPDATER.lock().unwrap_or_else(PoisonError::into_inner) = Some(updater);
    });
}

#[no_mangle]
pub extern "C" fn cu_is_release() -> c_int {
    with(0, |updater| updater.is_release().into())
}

#[no_mangle]
pub extern "C" fn cu_get_state() -> UpdateState {
    with(UpdateState::Idle, |updater| match updater.state() {
        State::Idle => UpdateState::Idle,
        State::Checking => UpdateState::Checking,
        State::Latest => UpdateState::Latest,
        State::Available => UpdateState::Available,
        State::Downloading => UpdateState::Downloading,
        State::Installing => UpdateState::Installing,
        State::Ready => UpdateState::Ready,
        State::Failed(_) => UpdateState::Failed,
    })
}

#[no_mangle]
pub extern "C" fn cu_get_error() -> UpdateError {
    let State::Failed(error) = with(State::Idle, Updater::state) else { return UpdateError::None };
    match error {
        Error::Network => UpdateError::Network,
        Error::Damaged => UpdateError::Damaged,
        Error::MoveTheGame => UpdateError::MoveTheGame,
        Error::DiskFull => UpdateError::DiskFull,
        Error::File => UpdateError::File,
        Error::NotPossible | Error::Cancelled => UpdateError::NotPossible,
    }
}

#[no_mangle]
pub extern "C" fn cu_number() -> c_int {
    with(0, |updater| updater.number().try_into().unwrap_or(0))
}

#[no_mangle]
pub extern "C" fn cu_newer_number() -> c_int {
    with(0, |updater| updater.newer().map_or(0, |(number, _)| number.try_into().unwrap_or(c_int::MAX)))
}

#[no_mangle]
pub extern "C" fn cu_size() -> i64 {
    with(0, |updater| updater.newer().map_or(0, |(_, size)| size.try_into().unwrap_or(i64::MAX)))
}

#[no_mangle]
pub extern "C" fn cu_received() -> i64 {
    with(0, |updater| updater.received().try_into().unwrap_or(i64::MAX))
}

#[no_mangle]
pub extern "C" fn cu_check() {
    with((), Updater::check);
}

#[no_mangle]
pub extern "C" fn cu_install() {
    with((), Updater::install);
}

#[no_mangle]
pub extern "C" fn cu_cancel() {
    with((), Updater::cancel);
}

/// # Safety
/// `address` must be NULL or a NUL terminated string.
#[no_mangle]
pub unsafe extern "C" fn cu_open_page(address: *const c_char) {
    catch((), || claudius_update::open_page(&unsafe { string(address) }));
}

#[no_mangle]
pub extern "C" fn cu_finish(can_restart: c_int) {
    with((), |updater| updater.finish(can_restart != 0));
}
