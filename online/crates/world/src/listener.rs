//! The network, seen from the server. The only file that knows `claudius_transport::Listener`.

use anyhow::{bail, Result};
use claudius_transport::Connection;
use claudius_world::config::Config;
use std::net::SocketAddr;

pub struct Listener {}

impl Listener {
    pub async fn bind(_config: &Config) -> Result<Listener> {
        bail!("this build has no network yet")
    }
    pub fn identity(&self) -> [u8; 32] {
        [0; 32]
    }
    pub fn address(&self) -> SocketAddr {
        SocketAddr::from(([0, 0, 0, 0], 0))
    }
    pub async fn accept(&self) -> Option<Connection> {
        None
    }
    pub async fn close(&self) {}
}
