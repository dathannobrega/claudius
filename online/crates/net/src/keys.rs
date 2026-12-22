//! Who we are, and which servers we know.

use crate::address::{parse_hex, to_hex};
use claudius_transport::secret_file;
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{Ed25519KeyPair, KeyPair};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// The account of the player. Whoever has the file is the player.
pub struct PlayerKey(Ed25519KeyPair);

impl PlayerKey {
    pub fn load_or_create(path: &Path) -> io::Result<Self> {
        let content = secret_file::load_or_create(path, || {
            let mut seed = [0; 32];
            SystemRandom::new().fill(&mut seed).map_err(|_| io::Error::other("no random numbers"))?;
            Ok(format!("{}\n", to_hex(&seed)).into_bytes())
        })?;
        let seed = std::str::from_utf8(&content).ok().and_then(|text| parse_hex(text.trim()));
        let pair = seed.and_then(|seed| Ed25519KeyPair::from_seed_unchecked(&seed).ok());
        // never replaced: the player would lose the cities
        pair.map(PlayerKey).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "damaged player key"))
    }

    pub fn public(&self) -> [u8; 32] {
        self.0.public_key().as_ref().try_into().expect("Ed25519 keys have 32 bytes")
    }

    /// The signature in two halves, as the protocol wants it.
    pub fn sign(&self, message: &[u8]) -> ([u8; 32], [u8; 32]) {
        let signature = self.0.sign(message);
        let (first, second) = signature.as_ref().split_at(32);
        (first.try_into().expect("64 bytes"), second.try_into().expect("64 bytes"))
    }
}

/// Key of every server that the player accepted, one `host:port key` per line.
pub struct KnownServers {
    path: PathBuf,
    keys: BTreeMap<String, [u8; 32]>,
}

impl KnownServers {
    pub fn load(path: PathBuf) -> io::Result<Self> {
        let content = match std::fs::read(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            result => result?,
        };
        let content = String::from_utf8_lossy(&content);
        let keys = content.lines().filter_map(|line| {
            let (name, key) = line.trim().split_once(' ')?;
            Some((name.to_owned(), parse_hex(key.trim())?))
        });
        Ok(KnownServers { keys: keys.collect(), path })
    }

    pub fn get(&self, name: &str) -> Option<[u8; 32]> {
        self.keys.get(name).copied()
    }

    pub fn insert(&mut self, name: String, key: [u8; 32]) -> io::Result<()> {
        if self.keys.insert(name, key) == Some(key) {
            return Ok(());
        }
        let lines: String = self.keys.iter().map(|(name, key)| format!("{name} {}\n", to_hex(key))).collect();
        secret_file::replace(&self.path, lines.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{UnparsedPublicKey, ED25519};

    #[test]
    fn keys_and_servers_are_remembered() {
        let directory = std::env::temp_dir().join(format!("claudius-keys-{}", std::process::id()));
        let path = directory.join("player.key");
        let key = PlayerKey::load_or_create(&path).unwrap();
        assert_eq!(PlayerKey::load_or_create(&path).unwrap().public(), key.public());
        let (first, second) = key.sign(b"message");
        UnparsedPublicKey::new(&ED25519, key.public()).verify(b"message", &[first, second].concat()).unwrap();
        std::fs::write(&path, "what?").unwrap();
        assert!(PlayerKey::load_or_create(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"what?");

        let path = directory.join("known_servers");
        let mut known = KnownServers::load(path.clone()).unwrap();
        known.insert("a:1".into(), [1; 32]).unwrap();
        known.insert("[::1]:2".into(), [2; 32]).unwrap();
        known.insert("a:1".into(), [3; 32]).unwrap();
        let known = KnownServers::load(path).unwrap();
        assert_eq!((known.get("a:1"), known.get("[::1]:2"), known.get("b:1")), (Some([3; 32]), Some([2; 32]), None));
        std::fs::remove_dir_all(directory).unwrap();
    }
}
