//! Puts the files of a package in the place of those of the running game.
//!
//! A running program cannot be overwritten, but it can be renamed, on every system. So everything new is first unpacked
//! next to the old, in the same volume, and then each old file moves to `old` and the new one to its place. While this
//! happens there is a file `changing`: if it is there when the game starts, the last time was interrupted and what is in
//! `old` goes back.

use crate::Error;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

/// Of the packages for Windows. The player may have given another name to the program.
const WINDOWS_PROGRAM: &str = "augustus.exe";
const WORK_DIRECTORY: &str = ".claudius-update";
/// An antivirus may hold a new file for a moment.
const RENAME_TRIES: u32 = 20;
const RENAME_WAIT: Duration = Duration::from_millis(100);
/// Of what a package unpacks to.
const MAX_UNPACKED: u64 = 2 * 1024 * 1024 * 1024;

/// What there is to replace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Windows: the files of the package go to the directory of the program. Others that are there stay.
    Directory { program: PathBuf },
    /// macOS: the whole application.
    Bundle(PathBuf),
    /// Linux: a single file.
    AppImage(PathBuf),
}

impl Target {
    /// The game that is running. None if nobody knows how to replace it, such as one that the system installed.
    pub fn current() -> Result<Target, Error> {
        let program = std::env::current_exe().map_err(|_| Error::NotPossible)?;
        Target::of(&program, std::env::var_os("APPIMAGE"))
    }

    fn of(program: &Path, app_image: Option<OsString>) -> Result<Target, Error> {
        if cfg!(windows) {
            return Ok(Target::Directory { program: program.to_owned() });
        }
        if cfg!(target_os = "macos") {
            // macOS runs what was just downloaded from a random place where nothing can be written
            if program.components().any(|part| part.as_os_str() == "AppTranslocation") {
                return Err(Error::MoveTheGame);
            }
            let bundle = program.ancestors().nth(3).filter(|path| path.extension().is_some_and(|e| e == "app"));
            return bundle.map(|path| Target::Bundle(path.to_owned())).ok_or(Error::NotPossible);
        }
        app_image.map(|path| Target::AppImage(path.into())).ok_or(Error::NotPossible)
    }

    /// Directory that has what is replaced.
    fn parent(&self) -> Result<&Path, Error> {
        let (Target::Directory { program: path } | Target::Bundle(path) | Target::AppImage(path)) = self;
        path.parent().ok_or(Error::NotPossible)
    }

    fn work(&self) -> Result<PathBuf, Error> {
        Ok(self.parent()?.join(WORK_DIRECTORY))
    }

    /// Whether the game can write where it is. Better known before a long download than after it.
    /// @return where to put the package
    pub fn prepare(&self) -> Result<PathBuf, Error> {
        let work = self.work()?;
        remove(&work)?;
        fs::create_dir(&work).map_err(|error| match error.kind() {
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Error::MoveTheGame,
            _ => error.into(),
        })?;
        Ok(work.join("package"))
    }

    /// Nothing changes if there is an error.
    pub fn install(&self, package: &Path) -> Result<(), Error> {
        let work = self.work()?;
        let new = work.join("new");
        match self {
            Target::Directory { program } => {
                unzip(package, &new)?;
                let name = program.file_name().ok_or(Error::NotPossible)?;
                if name != WINDOWS_PROGRAM && !new.join(name).exists() {
                    fs::rename(new.join(WINDOWS_PROGRAM), new.join(name)).map_err(|_| Error::Damaged)?;
                }
                let mut files = Vec::new();
                list(&new, Path::new(""), &mut files)?;
                // the program last: until then whatever happens leaves one that starts
                files.sort_by_key(|file| file == Path::new(name));
                if files.last().is_none_or(|file| file != Path::new(name)) {
                    return Err(Error::Damaged);
                }
                replace(&work, self.parent()?, &files)
            }
            Target::Bundle(bundle) => {
                unpack_bundle(package, &new)?;
                let application = only_child(&new)?;
                let name = bundle.file_name().ok_or(Error::NotPossible)?;
                if application.file_name() != Some(name) {
                    fs::rename(&application, new.join(name))?;
                }
                if !new.join(name).join("Contents/MacOS").is_dir() {
                    return Err(Error::Damaged);
                }
                replace(&work, self.parent()?, &[PathBuf::from(name)])
            }
            Target::AppImage(image) => {
                let name = image.file_name().ok_or(Error::NotPossible)?;
                fs::create_dir_all(&new)?;
                fs::copy(package, new.join(name))?;
                #[cfg(unix)]
                fs::set_permissions(new.join(name), std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
                replace(&work, self.parent()?, &[PathBuf::from(name)])
            }
        }
    }

    /// When the game starts: finishes or undoes what the last update left.
    pub fn clean_up(&self) {
        let Ok(work) = self.work() else { return };
        if !work.is_dir() {
            return;
        }
        if work.join("changing").exists() {
            if let Ok(parent) = self.parent() {
                let mut files = Vec::new();
                let _ = match self {
                    Target::Directory { .. } => list(&work.join("old"), Path::new(""), &mut files),
                    Target::Bundle(path) | Target::AppImage(path) => {
                        files.extend(path.file_name().map(PathBuf::from));
                        Ok(())
                    }
                };
                put_back(&work, parent, &files);
            }
        }
        let _ = remove(&work);
    }

    /// The program with the arguments that it had.
    /// @param environment Variables that the system would not give to an application
    pub fn start(
        &self,
        arguments: &[OsString],
        directory: &Path,
        environment: &[(OsString, OsString)],
    ) -> io::Result<()> {
        let mut command = match self {
            Target::Bundle(bundle) => {
                // through the system, so that the new game has a place in the dock and is in front
                let mut command = std::process::Command::new("/usr/bin/open");
                command.arg("-n").arg("-a").arg(bundle);
                for (name, value) in environment {
                    let mut variable = name.clone();
                    variable.push("=");
                    variable.push(value);
                    command.arg("--env").arg(variable);
                }
                if !arguments.is_empty() {
                    command.arg("--args");
                }
                command
            }
            Target::Directory { program: path } | Target::AppImage(path) => std::process::Command::new(path),
        };
        command.args(arguments).current_dir(directory).spawn().map(drop)
    }
}

/// Moves each file to its place, and all of them back if one fails.
fn replace(work: &Path, parent: &Path, files: &[PathBuf]) -> Result<(), Error> {
    let marker = work.join("changing");
    File::create(&marker)?.sync_all()?;
    for (index, file) in files.iter().enumerate() {
        if let Err(error) = replace_one(work, parent, file) {
            put_back(work, parent, &files[..=index]);
            let _ = fs::remove_file(&marker);
            return Err(error.into());
        }
    }
    fs::remove_file(&marker)?;
    Ok(())
}

fn replace_one(work: &Path, parent: &Path, file: &Path) -> io::Result<()> {
    let (current, old, new) = (parent.join(file), work.join("old").join(file), work.join("new").join(file));
    if same_file(&current, &new) {
        return Ok(());
    }
    for path in [&current, &old] {
        fs::create_dir_all(path.parent().expect("inside a directory"))?;
    }
    if fs::symlink_metadata(&current).is_ok() {
        rename(&current, &old)?;
    }
    rename(&new, &current)
}

fn put_back(work: &Path, parent: &Path, files: &[PathBuf]) {
    for file in files.iter().rev() {
        let (current, old) = (parent.join(file), work.join("old").join(file));
        if fs::symlink_metadata(&old).is_ok() {
            // a running program can be renamed but not deleted
            let _ = fs::create_dir_all(work.join("failed").join(file).parent().expect("inside a directory"));
            let _ = rename(&current, &work.join("failed").join(file));
            let _ = rename(&old, &current);
        }
    }
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match fs::rename(from, to) {
            Err(error) if cfg!(windows) && error.kind() != io::ErrorKind::NotFound && tries < RENAME_TRIES => {
                tries += 1;
                std::thread::sleep(RENAME_WAIT);
            }
            result => return result,
        }
    }
}

/// Most of the pictures and sounds are the same in every release.
fn same_file(a: &Path, b: &Path) -> bool {
    let size = |path| fs::symlink_metadata(path).ok().filter(|data| data.is_file()).map(|data| data.len());
    size(a).is_some() && size(a) == size(b) && matches!((fs::read(a), fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

fn remove(directory: &Path) -> io::Result<()> {
    match fs::remove_dir_all(directory) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            // On Windows the old program still runs for a moment after it started the new one
            std::thread::sleep(RENAME_WAIT);
            fs::remove_dir_all(directory)
        }
        _ => Ok(()),
    }
}

fn list(directory: &Path, relative: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = relative.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            list(&entry.path(), &path, files)?;
        } else {
            files.push(path);
        }
    }
    Ok(())
}

fn only_child(directory: &Path) -> Result<PathBuf, Error> {
    let mut entries = fs::read_dir(directory)?.collect::<io::Result<Vec<_>>>()?;
    entries.retain(|entry| entry.path().extension().is_some_and(|extension| extension == "app"));
    match entries.as_slice() {
        [entry] => Ok(entry.path()),
        _ => Err(Error::Damaged),
    }
}

/// With the tool of macOS: an application has links and attributes that its signature covers.
fn unpack_bundle(package: &Path, to: &Path) -> Result<(), Error> {
    let status = std::process::Command::new("/usr/bin/ditto").arg("-x").arg("-k").arg(package).arg(to).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::Damaged)
    }
}

fn unzip(package: &Path, to: &Path) -> Result<(), Error> {
    let mut archive = zip::ZipArchive::new(File::open(package)?).map_err(|_| Error::Damaged)?;
    let mut unpacked = 0;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|_| Error::Damaged)?;
        // nothing goes outside of the directory
        let name = entry.enclosed_name().ok_or(Error::Damaged)?;
        if !name.components().all(|part| matches!(part, Component::Normal(_))) || entry.is_symlink() {
            return Err(Error::Damaged);
        }
        let path = to.join(name);
        if entry.is_dir() {
            fs::create_dir_all(path)?;
            continue;
        }
        fs::create_dir_all(path.parent().ok_or(Error::Damaged)?)?;
        let expected = entry.size();
        unpacked += expected;
        if unpacked > MAX_UNPACKED {
            return Err(Error::Damaged);
        }
        let mut file = File::create(path)?;
        if io::copy(&mut entry.by_ref().take(expected + 1), &mut file)? != expected {
            return Err(Error::Damaged);
        }
        file.sync_all()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    struct Game {
        directory: tempfile::TempDir,
        target: Target,
    }

    fn game(program: &str) -> Game {
        let directory = tempfile::tempdir().unwrap();
        let target = Target::Directory { program: directory.path().join(program) };
        let game = Game { directory, target };
        game.write(program, "old program");
        game.write("assets/a.png", "same");
        game.write("assets/b.png", "old picture");
        game.write("c3.sg2", "of the player");
        game
    }

    impl Game {
        fn write(&self, name: &str, text: &str) {
            let path = self.directory.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.directory.path().join(name)).unwrap_or_default()
        }

        fn files(&self) -> usize {
            let mut files = Vec::new();
            list(self.directory.path(), Path::new(""), &mut files).unwrap();
            files.len()
        }

        fn install(&self, files: &[(&str, &str)]) -> Result<(), Error> {
            let package = self.target.prepare().unwrap();
            let mut zip = zip::ZipWriter::new(File::create(&package).unwrap());
            for (name, text) in files {
                zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
                zip.write_all(text.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
            let result = self.target.install(&package);
            self.target.clean_up();
            result
        }

        fn assert_unchanged(&self, program: &str) {
            assert_eq!(self.read(program), "old program");
            assert_eq!(self.read("assets/a.png"), "same");
            assert_eq!(self.read("assets/b.png"), "old picture");
            assert_eq!(self.read("c3.sg2"), "of the player");
        }
    }

    const RELEASE: [(&str, &str); 4] = [
        ("augustus.exe", "new program"),
        ("assets/a.png", "same"),
        ("assets/b.png", "new picture"),
        ("assets/new/c.png", "another"),
    ];

    #[test]
    fn replaces_its_files_and_keeps_the_others() {
        for program in ["augustus.exe", "my game.exe"] {
            let game = game(program);
            game.install(&RELEASE).unwrap();
            assert_eq!(game.read(program), "new program");
            assert_eq!(game.read("assets/b.png"), "new picture");
            assert_eq!(game.read("assets/new/c.png"), "another");
            assert_eq!(game.read("c3.sg2"), "of the player");
            assert_eq!(game.files(), 5, "nothing of the update is left");
        }
    }

    #[test]
    fn puts_everything_back_if_one_file_fails() {
        let game = game("augustus.exe");
        // there is no directory with this name, and there cannot be one
        game.write("maps", "a file");
        let mut release = RELEASE.to_vec();
        release.push(("maps/a.map", "map"));
        assert!(game.install(&release).is_err());
        game.assert_unchanged("augustus.exe");
        assert_eq!(game.read("maps"), "a file");
    }

    #[test]
    fn refuses_packages_that_are_not_the_game() {
        let game = game("augustus.exe");
        assert_eq!(game.install(&RELEASE[1..]), Err(Error::Damaged), "without the program");
        assert_eq!(game.install(&[RELEASE[0], ("../outside.txt", "x")]), Err(Error::Damaged));
        assert!(!game.directory.path().parent().unwrap().join("outside.txt").exists());
        let package = game.target.prepare().unwrap();
        fs::write(&package, "not a zip").unwrap();
        assert_eq!(game.target.install(&package), Err(Error::Damaged));
        game.assert_unchanged("augustus.exe");
    }

    #[test]
    fn goes_back_after_an_interruption() {
        let game = game("augustus.exe");
        game.write(".claudius-update/changing", "");
        game.write(".claudius-update/old/assets/b.png", "old picture");
        game.write("assets/b.png", "new picture");
        game.write(".claudius-update/new/augustus.exe", "new program");
        game.target.clean_up();
        game.assert_unchanged("augustus.exe");
        assert_eq!(game.files(), 4);
    }

    #[test]
    fn an_app_image_is_one_file() {
        let directory = tempfile::tempdir().unwrap();
        let image = directory.path().join("Claudius.AppImage");
        fs::write(&image, "old").unwrap();
        let target = Target::AppImage(image.clone());
        let package = target.prepare().unwrap();
        fs::write(&package, "new").unwrap();
        target.install(&package).unwrap();
        target.clean_up();
        assert_eq!(fs::read_to_string(&image).unwrap(), "new");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
        #[cfg(unix)]
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&image).unwrap().permissions()) & 0o777,
            0o755
        );
    }

    #[cfg(unix)]
    #[test]
    fn says_when_it_cannot_write() {
        use std::os::unix::fs::PermissionsExt;
        let game = game("augustus.exe");
        fs::set_permissions(game.directory.path(), fs::Permissions::from_mode(0o555)).unwrap();
        // root can write everywhere
        let is_root = fs::write(game.directory.path().join("x"), "").is_ok();
        let result = game.target.prepare();
        fs::set_permissions(game.directory.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(is_root || result == Err(Error::MoveTheGame));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn finds_the_application() {
        let of = |path: &str| Target::of(Path::new(path), None);
        let bundle = Target::Bundle("/Applications/Claudius.app".into());
        assert_eq!(of("/Applications/Claudius.app/Contents/MacOS/augustus"), Ok(bundle));
        assert_eq!(of("/Users/me/build/augustus"), Err(Error::NotPossible));
        let random = "/private/var/folders/x/T/AppTranslocation/1-2/d/augustus.app/Contents/MacOS/augustus";
        assert_eq!(of(random), Err(Error::MoveTheGame));
    }
}
