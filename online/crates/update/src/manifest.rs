//! `claudius-update.txt`: what a release has. Written by `.github/workflows/release.yml`.
//!
//! ```text
//! claudius-update 1
//! number 2012
//! commit 66dd3ecd0
//! protocol 7
//! simulation 375c91c7fca9ec00
//! file windows-x64 30123456 <sha256> claudius-windows-x64.zip
//! ```
//! Lines with a word that is not known are skipped, so that a later release can say more.

use crate::Error;

pub const FILE_NAME: &str = "claudius-update.txt";
/// A longer one is not a manifest.
pub const MAX_SIZE: u64 = 64 * 1024;
/// Ten times what a package has today.
const MAX_PACKAGE_SIZE: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub number: u32,
    /// For this computer. None if the release has nothing for it.
    pub package: Option<Package>,
}

impl Manifest {
    pub fn parse(text: &str, platform: &str) -> Result<Manifest, Error> {
        let mut lines = text.lines();
        if lines.next().map(str::trim_end) != Some("claudius-update 1") {
            return Err(Error::Damaged);
        }
        let mut number = None;
        let mut package = None;
        for line in lines {
            let words: Vec<&str> = line.split_whitespace().collect();
            match words[..] {
                ["number", value] => number = Some(value.parse().map_err(|_| Error::Damaged)?),
                ["file", system, size, sha256, name] if system == platform => {
                    package = Some(Package::parse(size, sha256, name).ok_or(Error::Damaged)?);
                }
                _ => {}
            }
        }
        Ok(Manifest { number: number.ok_or(Error::Damaged)?, package })
    }
}

impl Package {
    fn parse(size: &str, sha256: &str, name: &str) -> Option<Package> {
        let size = size.parse().ok().filter(|size| (1..=MAX_PACKAGE_SIZE).contains(size))?;
        // it becomes the end of an address and the name of a file
        let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        if name.starts_with('.') || !name.chars().all(is_plain) {
            return None;
        }
        if sha256.len() != 64 || !sha256.is_ascii() {
            return None;
        }
        let mut digest = [0; 32];
        for (byte, digits) in digest.iter_mut().zip(sha256.as_bytes().chunks(2)) {
            *byte = u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
        }
        Some(Package { name: name.to_owned(), size, sha256: digest })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    fn text(file: &str) -> String {
        format!("claudius-update 1\nnumber 12\ncommit abc\nfuture word of some kind\n{file}\n")
    }

    #[test]
    fn finds_the_package_of_this_computer() {
        let text = text(&format!("file macos 5 {DIGEST} a.zip\r\nfile linux-x64 7 {DIGEST} b.AppImage"));
        let manifest = Manifest::parse(&text, "linux-x64").unwrap();
        let package = manifest.package.unwrap();
        assert_eq!((manifest.number, package.size, package.name.as_str()), (12, 7, "b.AppImage"));
        assert_eq!(package.sha256[..3], [0, 0x11, 0x22]);
        assert_eq!(Manifest::parse(&text, "windows-x64").unwrap().package, None);
    }

    #[test]
    fn refuses_what_is_not_a_manifest() {
        for text in ["", "<html>", "claudius-update 2\nnumber 1", "claudius-update 1\n", "claudius-update 1\nnumber x"]
        {
            assert!(Manifest::parse(text, "macos").is_err(), "{text}");
        }
        for file in [
            format!("file macos 0 {DIGEST} a.zip"),
            format!("file macos 99999999999 {DIGEST} a.zip"),
            format!("file macos 5 {DIGEST} ../a.zip"),
            format!("file macos 5 {DIGEST} .zip"),
            format!("file macos 5 {DIGEST} a?b"),
            format!("file macos 5 {} a.zip", &DIGEST[1..]),
            format!("file macos 5 {} a.zip", DIGEST.replace('f', "g")),
        ] {
            assert!(Manifest::parse(&text(&file), "macos").is_err(), "{file}");
        }
    }
}
