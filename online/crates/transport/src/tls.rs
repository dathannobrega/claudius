//! One connection over TLS on TCP, for networks that block UDP.
//!
//! Everything shares one stream of frames whose first byte tells what they are. Bulk transfers are cut in small pieces and
//! control messages go in between.

use crate::connection::{Inbox, Incoming, Pump};
use crate::FLUSH_TIMEOUT;
use bytes::Bytes;
use claudius_protocol::{FrameDecoder, MAX_BULK_FRAME, MAX_FRAME};
use std::collections::VecDeque;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadHalf};
use tokio::net::TcpStream;
use tokio::sync::{watch, Notify};
use tokio::time::{interval_at, sleep, timeout, Instant, MissedTickBehavior};

const CONTROL: u8 = 0;
/// `u32 id`, `u32 length`. The data follows in frames of type BULK_DATA.
const BULK_START: u8 = 1;
const BULK_DATA: u8 = 2;
const PING: u8 = 3;
const PONG: u8 = 4;

const HEADER: usize = 5;
/// A piece fits in one TLS record.
const PIECE: usize = 16 * 1024 - HEADER;
/// Bytes waiting in the kernel. Control messages queue behind them, so they must be few.
const KERNEL_BUFFER: u32 = 128 * 1024;

pub(crate) fn prepare(stream: &TcpStream) {
    let _ = stream.set_nodelay(true);
    let socket = socket2::SockRef::from(stream);
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let _ = socket.set_tcp_notsent_lowat(KERNEL_BUFFER);
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let _ = socket.set_send_buffer_size(KERNEL_BUFFER as usize);
}

struct Broken;

impl<E: std::error::Error> From<E> for Broken {
    fn from(_: E) -> Self {
        Broken
    }
}

struct Transfer {
    id: u32,
    data: Bytes,
    offset: usize,
    started: bool,
}

enum Step {
    Send(Incoming),
    Piece,
    Ping,
    Pong,
    /// Nothing else will be sent.
    Last,
}

/// Moves the bytes until the connection ends.
pub(crate) async fn run<S: AsyncRead + AsyncWrite>(stream: S, max_bulk: usize, idle_timeout: Duration, pump: Pump) {
    let Pump { mut outgoing, incoming, sent, closed } = pump;
    let (input, mut output) = tokio::io::split(stream);
    let mut is_closed = closed.subscribe();
    let must_answer = Notify::new();

    let writing = async {
        let mut is_closed = closed.subscribe();
        let mut transfers: VecDeque<Transfer> = VecDeque::new();
        let mut keep_alive = interval_at(Instant::now() + idle_timeout / 3, idle_timeout / 3);
        keep_alive.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut last = false;
        while !last || !transfers.is_empty() {
            let step = tokio::select! {
                biased;
                () = must_answer.notified() => Step::Pong,
                item = outgoing.recv(), if !last => item.map_or(Step::Last, Step::Send),
                () = std::future::ready(()), if !transfers.is_empty() => Step::Piece,
                _ = is_closed.wait_for(|closed| *closed) => Step::Last,
                _ = keep_alive.tick() => Step::Ping,
            };
            match step {
                Step::Send(Incoming::Control(message)) => {
                    write_frame(&mut output, CONTROL, &message).await?;
                    sent.control(message.len());
                }
                Step::Send(Incoming::Bulk { id, data }) => {
                    transfers.push_back(Transfer { id, data, offset: 0, started: false });
                }
                Step::Piece => {
                    let transfer = &mut transfers[0];
                    if !transfer.started {
                        let mut start = [0; 8];
                        start[..4].copy_from_slice(&transfer.id.to_le_bytes());
                        start[4..].copy_from_slice(&(transfer.data.len() as u32).to_le_bytes());
                        write_frame(&mut output, BULK_START, &start).await?;
                        transfer.started = true;
                    }
                    let end = transfer.data.len().min(transfer.offset + PIECE);
                    if end > transfer.offset {
                        write_frame(&mut output, BULK_DATA, &transfer.data[transfer.offset..end]).await?;
                        transfer.offset = end;
                    }
                    if end == transfer.data.len() {
                        sent.bulk(end);
                        transfers.pop_front();
                    }
                }
                Step::Ping => write_frame(&mut output, PING, &[]).await?,
                Step::Pong => write_frame(&mut output, PONG, &[]).await?,
                Step::Last => last = true,
            }
        }
        // also when every sender was dropped
        closed.send_replace(true);
        output.shutdown().await?;
        // Closing the socket with unread data would destroy what the peer has not read yet: wait for its end.
        std::future::pending::<Result<(), Broken>>().await
    };
    let reading = read(input, &incoming, &must_answer, max_bulk, idle_timeout, closed.subscribe());
    let out_of_time = async {
        let _ = is_closed.wait_for(|closed| *closed).await;
        sleep(FLUSH_TIMEOUT).await;
    };
    let gone = async {
        incoming.gone().await;
        closed.send_replace(true);
        std::future::pending::<()>().await;
    };
    tokio::pin!(reading);
    let result = tokio::select! {
        result = writing => {
            // most likely the peer closed: its last words may be waiting to be read
            let _ = timeout(FLUSH_TIMEOUT, reading).await;
            result
        }
        result = &mut reading => result,
        () = out_of_time => Ok(()),
        () = gone => Ok(()),
    };
    closed.send_replace(true);
    if result.is_ok() {
        let _ = timeout(Duration::from_millis(500), output.shutdown()).await;
    }
}

async fn write_frame<W: AsyncWrite + Unpin>(output: &mut W, kind: u8, payload: &[u8]) -> Result<(), Broken> {
    let mut header = [kind; HEADER];
    header[..4].copy_from_slice(&(payload.len() as u32 + 1).to_le_bytes());
    if payload.len() <= PIECE {
        let mut whole = Vec::with_capacity(HEADER + payload.len());
        whole.extend_from_slice(&header);
        whole.extend_from_slice(payload);
        output.write_all(&whole).await?;
    } else {
        output.write_all(&header).await?;
        output.write_all(payload).await?;
    }
    output.flush().await?;
    Ok(())
}

async fn read<S: AsyncRead + AsyncWrite>(
    mut input: ReadHalf<S>,
    inbox: &Inbox,
    must_answer: &Notify,
    max_bulk: usize,
    idle_timeout: Duration,
    mut is_closed: watch::Receiver<bool>,
) -> Result<(), Broken> {
    let mut decoder = FrameDecoder::new(MAX_FRAME + 1);
    let mut buffer = vec![0; 32 * 1024];
    let mut bulk = None;
    loop {
        let size = timeout(idle_timeout, input.read(&mut buffer)).await??;
        if size == 0 {
            return Ok(());
        }
        if *is_closed.borrow() {
            continue;
        }
        decoder.push(&buffer[..size]);
        while let Some(mut content) = decoder.next_frame()?.map(Bytes::from) {
            if content.is_empty() {
                return Err(Broken);
            }
            let kind = content.split_to(1)[0];
            match kind {
                CONTROL => tokio::select! {
                    _ = inbox.control(content) => {}
                    // keep on reading, or closing the socket would destroy what we sent
                    _ = is_closed.wait_for(|closed| *closed) => {}
                },
                BULK_START => {
                    let header: [u8; 8] = content.as_ref().try_into()?;
                    let id = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
                    let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
                    if bulk.is_some() || length > max_bulk.min(MAX_BULK_FRAME) {
                        return Err(Broken);
                    }
                    let room = inbox.reserve_bulk(length).await;
                    if length == 0 {
                        let _ = inbox.bulk(id, Bytes::new(), room);
                    } else {
                        bulk = Some((id, length, Vec::new(), room));
                    }
                }
                BULK_DATA => {
                    let Some((id, length, mut data, room)) = bulk.take() else { return Err(Broken) };
                    if content.is_empty() || data.len() + content.len() > length {
                        return Err(Broken);
                    }
                    data.extend_from_slice(&content);
                    if data.len() == length {
                        let _ = inbox.bulk(id, data.into(), room);
                    } else {
                        bulk = Some((id, length, data, room));
                    }
                }
                PING => must_answer.notify_one(),
                PONG => {}
                _ => return Err(Broken),
            }
        }
    }
}
