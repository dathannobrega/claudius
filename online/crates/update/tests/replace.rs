//! A program that runs replaces itself, on the system where the test runs, and the new one starts.

use ring::digest;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const PLATFORM: &str = if cfg!(windows) {
    "windows-x64"
} else if cfg!(target_os = "macos") {
    "macos"
} else {
    "linux-x64"
};

struct World {
    directory: tempfile::TempDir,
    address: String,
}

impl World {
    fn new() -> World {
        let directory = tempfile::tempdir().unwrap();
        for name in ["web", "game", "build"] {
            fs::create_dir(directory.path().join(name)).unwrap();
        }
        let address = serve(directory.path().join("web"));
        World { directory, address }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    /// The program as a game of this system would be, in `directory`.
    fn create(&self, directory: &str, number: u32) -> PathBuf {
        let example = Path::new(env!("CARGO_BIN_EXE_claudius-update-example"));
        let directory = self.path(directory);
        if cfg!(target_os = "macos") {
            let contents = directory.join("Example.app/Contents");
            for name in ["MacOS", "Resources"] {
                fs::create_dir_all(contents.join(name)).unwrap();
            }
            let program = contents.join("MacOS/example");
            fs::copy(example, &program).unwrap();
            fs::write(contents.join("Resources/number.txt"), number.to_string()).unwrap();
            fs::write(
                contents.join("Info.plist"),
                "<plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>example</string>\
                 <key>CFBundleIdentifier</key><string>claudius.update.example</string>\
                 <key>LSUIElement</key><true/></dict></plist>",
            )
            .unwrap();
            return program;
        }
        let program = directory.join(if cfg!(windows) { "augustus.exe" } else { "Example.AppImage" });
        let mut content = fs::read(example).unwrap();
        content.extend(format!("{number:4}").into_bytes());
        fs::write(&program, content).unwrap();
        #[cfg(unix)]
        fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        program
    }

    fn publish(&self, number: u32) {
        let program = self.create("build", number);
        let package = self.path("web/package");
        if cfg!(target_os = "macos") {
            let bundle = self.path("build/Example.app");
            let mut ditto = Command::new("/usr/bin/ditto");
            ditto.args(["-c", "-k", "--keepParent"]).arg(bundle).arg(&package);
            assert!(ditto.status().unwrap().success());
        } else if cfg!(windows) {
            let mut zip = zip::ZipWriter::new(fs::File::create(&package).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            for (name, content) in [("augustus.exe", fs::read(program).unwrap()), ("assets/new.txt", b"new".to_vec())] {
                zip.start_file(name, options).unwrap();
                zip.write_all(&content).unwrap();
            }
            zip.finish().unwrap();
        } else {
            fs::copy(program, &package).unwrap();
        }
        let content = fs::read(&package).unwrap();
        let sha256: String =
            digest::digest(&digest::SHA256, &content).as_ref().iter().map(|b| format!("{b:02x}")).collect();
        let size = content.len();
        let manifest = format!("claudius-update 1\nnumber {number}\nfile {PLATFORM} {size} {sha256} package\n");
        fs::write(self.path("web/claudius-update.txt"), manifest).unwrap();
    }

    /// @return what the games wrote when they ended
    fn play(&self, program: &Path, lines: usize) -> String {
        let log = self.path("log");
        let _ = fs::remove_file(&log);
        let mut command = Command::new(program);
        command.arg(&self.address).arg(&log).env("APPIMAGE", program);
        assert!(command.status().unwrap().success());
        let start = Instant::now();
        loop {
            let text = fs::read_to_string(&log).unwrap_or_default();
            if text.lines().count() >= lines || start.elapsed() > Duration::from_secs(40) {
                return text;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Files of a directory, one connection after another.
fn serve(directory: PathBuf) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
            let request = lines.next().unwrap_or_default();
            lines.take_while(|line| !line.is_empty()).for_each(drop);
            let name = request.split(' ').nth(1).unwrap_or_default().trim_start_matches('/').to_owned();
            let _ = match fs::read(directory.join(name)) {
                Ok(content) => {
                    let head =
                        format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", content.len());
                    stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&content))
                }
                Err(_) => stream.write_all(b"HTTP/1.1 404 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
            };
        }
    });
    address
}

#[test]
fn a_running_program_replaces_itself() {
    let world = World::new();
    let program = world.create("game", 1);
    world.publish(2);
    assert_eq!(world.play(&program, 2), "1 Ready\n2 Latest\n");
    if cfg!(windows) {
        assert_eq!(fs::read_to_string(world.path("game/assets/new.txt")).unwrap(), "new");
    }
    // the new one, started again, leaves nothing of the update
    assert_eq!(world.play(&program, 1), "2 Latest\n");
    assert!(!world.path("game/.claudius-update").exists());
}

#[test]
fn a_damaged_package_changes_nothing() {
    let world = World::new();
    let program = world.create("game", 1);
    world.publish(2);
    let mut package = fs::read(world.path("web/package")).unwrap();
    let middle = package.len() / 2;
    package[middle] ^= 1;
    fs::write(world.path("web/package"), &package).unwrap();
    assert_eq!(world.play(&program, 1), "1 Failed(Damaged)\n");
    fs::write(world.path("web/package"), &package[..middle]).unwrap();
    assert_eq!(world.play(&program, 1), "1 Failed(Network)\n");
    fs::remove_file(world.path("web/claudius-update.txt")).unwrap();
    assert_eq!(world.play(&program, 1), "1 Failed(Network)\n");
    assert!(!world.path("game/.claudius-update").exists());
}
