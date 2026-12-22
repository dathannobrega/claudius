//! `/metrics` and `/healthz`, on a private address.

use crate::world::World;
use anyhow::{Context, Result};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;

const MAX_REQUEST: usize = 8 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_CONNECTIONS: usize = 32;

/// Returns the address, which is new when the port was 0.
pub async fn serve(address: SocketAddr, world: Arc<World>) -> Result<SocketAddr> {
    let listener = TcpListener::bind(address).await.with_context(|| format!("listening on {address}"))?;
    let address = listener.local_addr()?;
    let connections = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    tokio::spawn(async move {
        loop {
            let Ok(permit) = connections.clone().acquire_owned().await else { return };
            let Ok((stream, _)) = listener.accept().await else {
                // out of file descriptors, probably
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };
            let world = world.clone();
            tokio::spawn(async move {
                let _ = tokio::time::timeout(TIMEOUT, answer(stream, &world)).await;
                drop(permit);
            });
        }
    });
    Ok(address)
}

async fn answer(mut stream: TcpStream, world: &World) -> std::io::Result<()> {
    let mut request = Vec::new();
    while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
        if request.len() > MAX_REQUEST || stream.read_buf(&mut request).await? == 0 {
            return Ok(());
        }
    }
    let line = request.split(|&byte| byte == b'\r').next().unwrap_or_default();
    let (status, body) = match line.strip_suffix(b" HTTP/1.1").or(line.strip_suffix(b" HTTP/1.0")) {
        Some(b"GET /metrics") => ("200 OK", world.metrics().render()),
        Some(b"GET /healthz") => match health(world).await {
            Ok(()) => ("200 OK", "ok\n".into()),
            Err(error) => ("503 Service Unavailable", format!("{error:#}\n")),
        },
        _ => ("404 Not Found", "not found\n".into()),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; version=0.0.4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    stream.shutdown().await
}

async fn health(world: &World) -> Result<()> {
    let check = async {
        world.pool.get().await?.batch_execute("select 1").await?;
        // units are the heart of the empire: one that never ends stops everything
        world.empire.begin().await?.rollback().await
    };
    tokio::time::timeout(Duration::from_secs(3), check).await.context("the database does not answer")?
}
