//! The texts of the online game exist, and are well written, in the three languages: see `test/translation/check.sh`.
//! It is here because this crate needs nothing else, so that the test takes a second.

#![cfg(unix)]

use std::path::Path;
use std::process::Command;

#[test]
fn every_text_is_right_in_the_three_languages() {
    let root = claudius_sim_id::repository_root(Path::new(env!("CARGO_MANIFEST_DIR")));
    let check = Command::new("sh").arg(root.join("test/translation/check.sh")).output().expect("a shell");
    assert!(
        check.status.success(),
        "{}{}",
        String::from_utf8_lossy(&check.stdout),
        String::from_utf8_lossy(&check.stderr)
    );
}
