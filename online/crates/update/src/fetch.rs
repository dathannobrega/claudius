//! Downloads from the page of the releases.

use crate::manifest::{self, Manifest, Package};
use crate::Error;
use ring::digest;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;
use ureq::tls::{RootCerts, TlsConfig};
use ureq::Agent;

const CHUNK: usize = 64 * 1024;

pub struct Fetcher {
    agent: Agent,
    /// Ends without a slash.
    base: String,
}

impl Fetcher {
    pub fn new(base: &str, allow_http: bool) -> Fetcher {
        // The certificates that the system trusts, as the browser of the player does: some antivirus programs add theirs
        let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build();
        let agent = Agent::config_builder()
            .https_only(!allow_http)
            .tls_config(tls)
            .user_agent("claudius")
            .timeout_resolve(Some(Duration::from_secs(10)))
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_recv_body(Some(Duration::from_secs(3600)))
            .build()
            .into();
        Fetcher { agent, base: base.trim_end_matches('/').to_owned() }
    }

    pub fn manifest(&self, platform: &str) -> Result<Manifest, Error> {
        let mut text = String::new();
        let body = self.open(manifest::FILE_NAME)?;
        body.take(manifest::MAX_SIZE).read_to_string(&mut text).map_err(|_| Error::Network)?;
        Manifest::parse(&text, platform)
    }

    /// Writes the package to `path`. What does not have the size and the digest of the manifest is an error.
    /// `progress` is told how much has arrived and answers whether to go on.
    pub fn package(&self, package: &Package, path: &Path, progress: impl Fn(u64) -> bool) -> Result<(), Error> {
        let mut body = self.open(&package.name)?.take(package.size + 1);
        let mut file = File::create(path)?;
        let mut digest = digest::Context::new(&digest::SHA256);
        let mut buffer = vec![0; CHUNK];
        let mut received = 0;
        loop {
            let length = body.read(&mut buffer).map_err(|_| Error::Network)?;
            if length == 0 {
                break;
            }
            received += length as u64;
            digest.update(&buffer[..length]);
            file.write_all(&buffer[..length])?;
            if !progress(received) {
                return Err(Error::Cancelled);
            }
        }
        file.sync_all()?;
        if received < package.size {
            return Err(Error::Network);
        }
        if received != package.size || digest.finish().as_ref() != package.sha256 {
            return Err(Error::Damaged);
        }
        Ok(())
    }

    fn open(&self, name: &str) -> Result<impl Read, Error> {
        let response = self.agent.get(format!("{}/{name}", self.base)).call().map_err(|_| Error::Network)?;
        Ok(response.into_body().into_reader())
    }
}
