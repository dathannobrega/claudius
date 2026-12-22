//! Prints the identity of the simulation, or writes it in a C header: `claudius-sim-id [header]`.
//!
//! The header is only touched when the identity changes, so that nothing is compiled again for nothing.

use std::path::Path;

fn main() -> std::io::Result<()> {
    let id = claudius_sim_id::simulation_id(&claudius_sim_id::repository_root(Path::new(env!("CARGO_MANIFEST_DIR"))));
    let Some(header) = std::env::args_os().nth(1) else {
        println!("{id}");
        return Ok(());
    };
    let header = Path::new(&header);
    let content = format!("#define SIM_BUILD_ID \"{id}\"\n");
    if std::fs::read_to_string(header).is_ok_and(|old| old == content) {
        return Ok(());
    }
    if let Some(directory) = header.parent() {
        std::fs::create_dir_all(directory)?;
    }
    std::fs::write(header, content)
}
