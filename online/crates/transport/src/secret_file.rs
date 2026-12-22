//! Files that only their owner may read, created once and never replaced by accident.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// Reads the file, or creates it with what `create` returns. If two processes do it at once, both get the same content.
pub fn load_or_create(path: &Path, create: impl FnOnce() -> io::Result<Vec<u8>>) -> io::Result<Vec<u8>> {
    match read(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        result => return result,
    }
    let temporary = write_temporary(path, &create()?)?;
    let linked = fs::hard_link(&temporary, path);
    let result = match linked {
        Ok(()) => read(path),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => read(path),
        // no hard links in this file system
        Err(_) => fs::rename(&temporary, path).and_then(|()| read(path)),
    };
    let _ = fs::remove_file(&temporary);
    sync_directory(path);
    result
}

/// Replaces the content at once: a crash leaves either the old one or the new one.
pub fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    let temporary = write_temporary(path, content)?;
    fs::rename(&temporary, path).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })?;
    sync_directory(path);
    Ok(())
}

fn read(path: &Path) -> io::Result<Vec<u8>> {
    let content = fs::read(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(path)?.permissions().mode() & 0o077 != 0 {
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        }
    }
    Ok(content)
}

fn write_temporary(path: &Path, content: &[u8]) -> io::Result<PathBuf> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    if let Some(directory) = path.parent().filter(|directory| !directory.as_os_str().is_empty()) {
        fs::create_dir_all(directory)?;
    }
    let mut name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_owned();
    name.push(format!(".{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let temporary = path.with_file_name(name);
    // left behind by a crash of a process with the same number
    let _ = fs::remove_file(&temporary);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&temporary)?;
    file.write_all(content).and_then(|()| file.sync_all()).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })?;
    Ok(temporary)
}

fn sync_directory(path: &Path) {
    #[cfg(unix)]
    if let Some(directory) = path.parent().and_then(|directory| fs::File::open(directory).ok()) {
        let _ = directory.sync_all();
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_created_once_and_only_for_the_owner() {
        let directory = std::env::temp_dir().join(format!("claudius-secret-{}", std::process::id()));
        let path = directory.join("deep").join("key");
        let first = load_or_create(&path, || Ok(b"one".to_vec())).unwrap();
        let second = load_or_create(&path, || panic!("it exists")).unwrap();
        assert_eq!((first.as_slice(), second.as_slice()), (&b"one"[..], &b"one"[..]));
        replace(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            load_or_create(&path, || panic!("it exists")).unwrap();
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1, "no temporary files are left");
        fs::remove_dir_all(&directory).unwrap();
    }
}
