//! Identity of the simulation: a hash of its C sources.
//!
//! Two peers may only simulate the same city if their identities match, so it is computed by the build scripts of both
//! the worker and the client library, from the same files.

use std::path::{Path, PathBuf};

/// Directories of `src/` that can change what a city does.
const SIMULATION_DIRS: [&str; 10] =
    ["building", "city", "core", "empire", "figure", "figuretype", "game", "map", "online", "scenario"];

/// Only the game of the player has it: it may change without changing what a city does.
const CLIENT_DIR: &str = "src/online/client";

/// Root of the C repository, given the manifest dir of a crate in `online/crates/*`.
pub fn repository_root(manifest_dir: &Path) -> PathBuf {
    manifest_dir.ancestors().nth(3).expect("crate must live in online/crates").to_path_buf()
}

/// Files that take part in the identity, sorted by path.
pub fn simulation_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for dir in SIMULATION_DIRS {
        collect(&root.join("src").join(dir), &mut files);
    }
    files.retain(|path| !path.starts_with(root.join(CLIENT_DIR)));
    files.sort_by_key(|path| relative_name(root, path));
    files
}

/// 16 hexadecimal digits that change whenever the simulation changes.
pub fn simulation_id(root: &Path) -> String {
    let mut hash = Fnv::default();
    for file in simulation_files(root) {
        hash.write(relative_name(root, &file).as_bytes());
        hash.write(&[0]);
        let content = std::fs::read(&file).unwrap_or_else(|e| panic!("cannot read {}: {e}", file.display()));
        // a checkout with CRLF line endings is still the same simulation
        for line in content.split(|&byte| byte == b'\n') {
            hash.write(line.strip_suffix(b"\r").unwrap_or(line));
            hash.write(b"\n");
        }
    }
    format!("{:016x}", hash.0)
}

fn relative_name(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).expect("file is inside the repository");
    relative.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("cannot list {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("readable directory entry").path();
        if path.is_dir() {
            collect(&path, files);
        } else if matches!(path.extension().and_then(|e| e.to_str()), Some("c" | "h" | "inc")) {
            files.push(path);
        }
    }
}

struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_simulation_counts() {
        let root = repository_root(Path::new(env!("CARGO_MANIFEST_DIR")));
        let files: Vec<String> = simulation_files(&root).iter().map(|path| relative_name(&root, path)).collect();
        assert!(files.contains(&"src/online/sim.c".into()) && files.contains(&"src/core/random.c".into()));
        assert!(files.is_sorted() && !files.iter().any(|name| name.starts_with("src/online/client/")));
        assert!(root.join(CLIENT_DIR).is_dir());
        let id = simulation_id(&root);
        assert!(id.len() == 16 && id.bytes().all(|byte| byte.is_ascii_hexdigit()), "{id}");
    }
}
