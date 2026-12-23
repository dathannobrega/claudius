//! A game that does nothing but look for a newer one of itself, for `tests/replace.rs`.
//!
//! Its number is at the end of its file, or in the resources of its application.

use claudius_update::{Settings, State, Updater};
use std::ffi::OsString;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

fn number(program: &Path) -> u32 {
    let resource = program.parent().unwrap().join("../Resources/number.txt");
    let text = std::fs::read_to_string(resource).unwrap_or_else(|_| {
        let content = std::fs::read(program).unwrap();
        String::from_utf8_lossy(&content[content.len() - 4..]).into_owned()
    });
    text.trim().parse().expect("a number at the end of the program")
}

fn main() {
    let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let [base, log, ..] = arguments.as_slice() else { panic!("usage: ADDRESS LOG") };
    let number = number(&std::env::current_exe().unwrap());
    let mut log = std::fs::OpenOptions::new().append(true).create(true).open(log).unwrap();
    let updater = Updater::new(Settings {
        base: base.to_str().unwrap().to_owned(),
        number,
        is_test: true,
        arguments: arguments.clone(),
        directory: std::env::current_dir().unwrap(),
    });
    let start = Instant::now();
    updater.check();
    loop {
        match updater.state() {
            State::Available => updater.install(),
            State::Latest | State::Ready | State::Failed(_) => break,
            _ => assert!(start.elapsed() < Duration::from_secs(60), "too slow"),
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    writeln!(log, "{number} {:?}", updater.state()).unwrap();
    updater.finish(true);
}
