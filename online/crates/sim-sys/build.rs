//! Builds the Augustus engine without SDL as a static library.
//!
//! The list of files comes from the engine's own CMakeLists.txt, so new upstream files need no change here.

use std::path::Path;

const PLATFORM_FILES: [&str; 5] = ["file_manager.c", "file_manager_cache.c", "log.c", "prefs.c", "user_path.c"];

fn main() {
    let root = claudius_sim_id::repository_root(Path::new(env!("CARGO_MANIFEST_DIR")));
    let cmake = root.join("CMakeLists.txt");
    let list = std::fs::read_to_string(&cmake).expect("CMakeLists.txt of the engine");

    let mut files: Vec<String> = Vec::new();
    for part in list.split("${PROJECT_SOURCE_DIR}/").skip(1) {
        let name: String = part.chars().take_while(|c| !c.is_whitespace() && *c != ')' && *c != '"').collect();
        if name.ends_with(".c") && is_engine_file(&name) && !files.contains(&name) {
            files.push(name);
        }
    }
    assert!(files.len() > 300, "the engine's CMakeLists.txt changed its format");
    files.push("src/online/headless_platform.c".into());
    files.push("src/online/image_groups.c".into());
    files.push("src/online/sim_headless.c".into());

    let mut build = cc::Build::new();
    build
        .std("gnu99")
        .opt_level(2)
        .warnings(false)
        // the same expression must give the same result on every CPU
        .flag_if_supported("-ffp-contract=off")
        .flag_if_supported("-fsigned-char")
        .flag_if_supported("-fwrapv")
        .flag_if_supported("-fno-strict-aliasing")
        .define("NDEBUG", None)
        .define("CLAUDIUS_HEADLESS", None)
        .define("SIM_BUILD_ID", format!("\"{}\"", claudius_sim_id::simulation_id(&root)).as_str())
        .include(root.join("src"))
        .include(root.join("ext"))
        .include(root.join("ext/easyav1_dummy"));
    for file in &files {
        build.file(root.join(file));
        println!("cargo:rerun-if-changed={}", root.join(file).display());
    }
    if std::env::var_os("CARGO_FEATURE_TESTKIT").is_some() {
        for file in ["battle", "citygen", "economy", "inspect", "upkeep"] {
            build.file(format!("testkit/{file}.c"));
        }
        println!("cargo:rerun-if-changed=testkit");
    }
    println!("cargo:rerun-if-changed={}", root.join("src").display());
    println!("cargo:rerun-if-changed={}", cmake.display());
    build.compile("claudius_sim");
    if std::env::var("CARGO_CFG_UNIX").is_ok() {
        println!("cargo:rustc-link-lib=m");
    }
}

fn is_engine_file(name: &str) -> bool {
    if let Some(platform) = name.strip_prefix("src/platform/") {
        return PLATFORM_FILES.contains(&platform);
    }
    let is_client = ["src/online/client/", "src/window/online/"].iter().any(|dir| name.starts_with(dir));
    name.starts_with("src/") && !is_client
        || ["ext/tinyfiledialogs", "ext/spng", "ext/sxml", "ext/zip"].iter().any(|dir| name.starts_with(dir))
}
