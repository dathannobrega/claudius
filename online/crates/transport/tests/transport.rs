//! Both transports over the loopback interface, with well behaved and with hostile peers.

mod common;

use bytes::Bytes;
use claudius_protocol::{frame, MAX_BULK_FRAME, MAX_FRAME};
use claudius_transport::{
    connect, connect_with, ConnectOptions, Connection, Incoming, Kind, Limits, Listener, SendError, ServerIdentity,
    TransportError, Trust,
};
use common::{soon, LossyProxy, NetworkPath, Server, TempDir};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::time::sleep;

const BOTH: [Kind; 2] = [Kind::Quic, Kind::Tls];

fn pattern(size: usize) -> Bytes {
    (0..size).map(|i| ((i * 31) >> 3) as u8).collect::<Vec<u8>>().into()
}

fn number(message: &Bytes) -> u64 {
    u64::from_le_bytes(message[..8].try_into().unwrap())
}

async fn control(connection: &mut Connection) -> Bytes {
    match soon(connection.receiver.recv()).await {
        Some(Incoming::Control(message)) => message,
        other => panic!("expected a control message, got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_keep_their_order_in_both_directions() {
    let server = Server::start(Limits::default()).await;
    for kind in BOTH {
        let (mut client, mut remote) = server.pair(kind).await;
        for i in 0..2000u64 {
            let mut message = i.to_le_bytes().to_vec();
            message.resize(8 + (i as usize * 37) % 1500, 7);
            client.sender.send(message.clone()).unwrap();
            remote.sender.send(message).unwrap();
        }
        client.sender.send(Bytes::new()).unwrap();
        client.sender.send(pattern(MAX_FRAME)).unwrap();
        for i in 0..2000u64 {
            for end in [&mut client, &mut remote] {
                let message = control(end).await;
                assert_eq!((number(&message), message.len()), (i, 8 + (i as usize * 37) % 1500));
            }
        }
        assert_eq!(control(&mut remote).await, Bytes::new());
        assert_eq!(control(&mut remote).await, pattern(MAX_FRAME));
        assert_eq!(client.sender.send(pattern(MAX_FRAME + 1)), Err(SendError::TooLarge));
    }
}

/// Sends a snapshot while messages go every 10 ms, and measures the worst delay of a message.
async fn latency_during_bulk(name: &str, size: usize, client: &mut Connection, server: Connection) -> Duration {
    let start = Instant::now();
    let data = pattern(size);
    server.sender.send_bulk(9, data.clone()).unwrap();
    let ticker = tokio::spawn(async move {
        loop {
            let now = start.elapsed().as_micros() as u64;
            if server.sender.send(now.to_le_bytes().to_vec()).is_err() {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
    });
    let mut worst = Duration::ZERO;
    let mut messages = 0;
    let mut took = None;
    loop {
        match soon(client.receiver.recv()).await.expect("still connected") {
            Incoming::Control(message) => {
                let sent = Duration::from_micros(number(&message));
                worst = worst.max(start.elapsed() - sent);
                messages += 1;
                // those that were sent during the transfer count even if they arrive after it
                if took.is_some_and(|took| sent > took) {
                    break;
                }
            }
            Incoming::Bulk { id, data: received } => {
                assert_eq!(id, 9);
                assert!(received == data, "the bulk transfer arrived damaged");
                took = Some(start.elapsed());
            }
        }
    }
    ticker.abort();
    println!("{name}: {} KiB in {:?}, worst delay of {messages} messages {worst:?}", size / 1024, took.unwrap());
    worst
}

#[tokio::test(flavor = "multi_thread")]
async fn bulk_does_not_delay_messages() {
    let server = Server::start(Limits::default()).await;
    for kind in BOTH {
        let (mut client, remote) = server.pair(kind).await;
        let worst = latency_during_bulk(&format!("{kind:?}"), MAX_BULK_FRAME, &mut client, remote).await;
        assert!(worst < Duration::from_millis(250), "{kind:?}: {worst:?}");
    }
}

/// 10 Mbit/s with a queue of 100 ms, as at home, and 1% loss on top of what the queue drops.
#[tokio::test(flavor = "multi_thread")]
async fn bulk_does_not_delay_messages_on_a_real_network() {
    let server = Server::start(Limits::default()).await;
    let clean = NetworkPath { bytes_per_second: 1_250_000, ..Default::default() };
    for path in [clean, NetworkPath { loss_percent: 1, ..clean }] {
        let proxy = LossyProxy::start(server.addr(), path).await;
        let (mut client, remote) = server.pair_through(Kind::Quic, proxy.port).await;
        let name = format!("10 Mbit/s, RTT 40 ms, {}% loss", path.loss_percent);
        let worst = latency_during_bulk(&name, 2 * 1024 * 1024, &mut client, remote).await;
        let lost = proxy.lost.load(Ordering::Relaxed);
        println!("{lost} packets lost");
        assert!(lost > 0);
        assert!(worst < Duration::from_millis(400), "{worst:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn several_bulks_and_what_was_queued_arrive_before_the_end() {
    let server = Server::start(Limits::default()).await;
    for kind in BOTH {
        let (mut client, remote) = server.pair(kind).await;
        for id in 0..3 {
            remote.sender.send_bulk(id, pattern(1_000_000 + id as usize)).unwrap();
        }
        remote.sender.send_bulk(3, Bytes::new()).unwrap();
        remote.sender.send(&b"goodbye"[..]).unwrap();
        remote.sender.close();
        assert_eq!(remote.sender.send(&b"late"[..]), Err(SendError::Closed));
        let mut sizes = Vec::new();
        let mut goodbye = false;
        while let Some(item) = soon(client.receiver.recv()).await {
            match item {
                Incoming::Control(message) => goodbye = message == b"goodbye"[..],
                Incoming::Bulk { id, data } => sizes.push((id, data.len())),
            }
        }
        assert!(goodbye, "{kind:?}");
        assert_eq!(sizes, [(0, 1_000_000), (1, 1_000_001), (2, 1_000_002), (3, 0)], "{kind:?}");
        assert!(client.sender.is_closed());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn goodbye_arrives_even_if_the_client_was_still_talking() {
    let server = Server::start(Limits::default()).await;
    for kind in BOTH {
        for _ in 0..20 {
            let (mut client, remote) = server.pair(kind).await;
            for _ in 0..200 {
                client.sender.send(pattern(1000)).unwrap();
            }
            remote.sender.send(&b"goodbye"[..]).unwrap();
            drop(remote);
            let last = soon(client.receiver.recv()).await;
            assert_eq!(last, Some(Incoming::Control(Bytes::from_static(b"goodbye"))), "{kind:?}");
            assert_eq!(soon(client.receiver.recv()).await, None);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn dropping_one_end_closes_the_other() {
    let server = Server::start(Limits::default()).await;
    for kind in BOTH {
        let (client, mut remote) = server.pair(kind).await;
        client.sender.send(&b"hello"[..]).unwrap();
        control(&mut remote).await;
        drop(client);
        assert_eq!(soon(remote.receiver.recv()).await, None, "{kind:?}");
        soon(remote.sender.closed()).await;
        let (mut client, remote) = server.pair(kind).await;
        drop(remote);
        assert_eq!(soon(client.receiver.recv()).await, None, "{kind:?}");
    }
    server.listener.close();
    soon(server.listener.drain()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_may_speak_first() {
    let server = Server::start(Limits::default()).await;
    for kind in BOTH {
        let (mut client, remote) = server.pair(kind).await;
        remote.sender.send(&b"the server is full"[..]).unwrap();
        drop(remote);
        assert_eq!(control(&mut client).await, b"the server is full"[..]);
        assert_eq!(soon(client.receiver.recv()).await, None);
    }
}

/// The peer disappears without a word: its packets stop.
#[tokio::test(flavor = "multi_thread")]
async fn silence_is_noticed() {
    let limits = Limits { idle_timeout: Duration::from_millis(900), ..Default::default() };
    let server = Server::start(limits).await;
    for kind in BOTH {
        // the client lives in its own runtime, which is then frozen
        let (port, key) = (server.addr().port(), server.key);
        let (frozen_tx, frozen_rx) = std::sync::mpsc::channel::<()>();
        let thread = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let connection = runtime.block_on(async {
                let options = ConnectOptions { only: Some(kind), ..Default::default() };
                let connected = connect_with("127.0.0.1", port, Trust::Pinned(key), options).await.unwrap();
                connected.connection.sender.send(&b"hello"[..]).unwrap();
                // longer than the timeout: what keeps the connection alive are the pings
                sleep(Duration::from_millis(2000)).await;
                connected.connection.sender.send(&b"still here"[..]).unwrap();
                sleep(Duration::from_millis(100)).await;
                connected.connection
            });
            let _ = frozen_rx.recv();
            std::mem::forget(connection);
        });
        let mut remote = server.accept().await;
        assert_eq!(control(&mut remote).await, b"hello"[..]);
        assert_eq!(control(&mut remote).await, b"still here"[..], "{kind:?}");
        let start = Instant::now();
        assert_eq!(soon(remote.receiver.recv()).await, None);
        let took = start.elapsed();
        assert!((500..2500).contains(&took.as_millis()), "{kind:?}: {took:?}");
        drop(frozen_tx);
        thread.join().unwrap();
    }
}

/// A server that is killed says nothing. The one that starts in its place does it, as soon as it hears from the client.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_starts_again_ends_the_old_connections() {
    let dir = TempDir::new();
    let start = |addr: std::net::SocketAddr| {
        let identity = ServerIdentity::load_or_create(&dir.0).unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let bind = async move {
            let listener = Listener::bind(addr, &identity, Limits::default()).await.unwrap();
            (Arc::new(listener), identity.spki_sha256())
        };
        let (listener, key) = std::thread::scope(|scope| scope.spawn(|| runtime.block_on(bind)).join().unwrap());
        (runtime, listener, key)
    };
    let (runtime, listener, key) = start("127.0.0.1:0".parse().unwrap());
    let address = listener.local_addr();
    let accepting = {
        let listener = listener.clone();
        runtime.spawn(async move { listener.accept().await })
    };
    let options = ConnectOptions { only: Some(Kind::Quic), ..Default::default() };
    let mut client =
        soon(connect_with("127.0.0.1", address.port(), Trust::Pinned(key), options)).await.unwrap().connection;
    let server = soon(accepting).await.unwrap().unwrap();
    server.sender.send(vec![1]).unwrap();
    assert_eq!(control(&mut client).await, vec![1]);
    // the end of its process: nobody closes anything. The next one starts when the system has taken the port back
    std::thread::scope(|scope| scope.spawn(|| runtime.shutdown_timeout(Duration::from_secs(10))).join().unwrap());

    let (runtime, _listener, _) = start(address);
    // on a slow machine a ping of the client was faster than this, and it knows already
    let _ = client.sender.send(vec![2]);
    let end = tokio::time::timeout(Duration::from_secs(4), client.receiver.recv()).await;
    assert_eq!(end.expect("the client still waits for the dead server"), None);
    drop((server, listener));
    runtime.shutdown_background();
}

#[tokio::test(flavor = "multi_thread")]
async fn falls_back_to_tcp_when_udp_does_not_answer() {
    let server = Server::start(Limits::default()).await;
    let front = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = front.local_addr().unwrap().port();
    let _black_hole = UdpSocket::bind(("127.0.0.1", port)).await.unwrap();
    let to = server.addr();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = front.accept().await {
            tokio::spawn(async move {
                let mut back = TcpStream::connect(to).await.unwrap();
                let _ = tokio::io::copy_bidirectional(&mut stream, &mut back).await;
            });
        }
    });
    let start = Instant::now();
    let connected = soon(connect("127.0.0.1", port, Trust::Pinned(server.key))).await.unwrap();
    println!("fallback took {:?}", start.elapsed());
    assert_eq!(connected.connection.kind, Kind::Tls);
    assert!((1400..3000).contains(&start.elapsed().as_millis()), "{:?}", start.elapsed());
    connected.connection.sender.send(&b"hello"[..]).unwrap();
    assert_eq!(control(&mut server.accept().await).await, b"hello"[..]);
}

#[tokio::test(flavor = "multi_thread")]
async fn quic_wins_when_both_work_and_names_are_resolved() {
    let server = Server::start(Limits::default()).await;
    // `localhost` may give ::1 first, where nobody listens
    let connected = soon(connect("localhost", server.addr().port(), Trust::FirstUse)).await.unwrap();
    assert_eq!(connected.connection.kind, Kind::Quic);
    assert_eq!(connected.server_spki_sha256, server.key);
    let error = connect("does-not-exist.invalid", 1, Trust::FirstUse).await.err().unwrap();
    assert!(matches!(error, TransportError::Resolve { .. }), "{error:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn dead_server_is_reported_quickly() {
    let port = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
    let start = Instant::now();
    let error = connect("127.0.0.1", port, Trust::FirstUse).await.err().unwrap();
    assert!(matches!(error, TransportError::Unreachable(_)), "{error:?}");
    assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn another_key_is_refused_and_reported() {
    let server = Server::start(Limits::default()).await;
    for kind in BOTH {
        let options = ConnectOptions { only: Some(kind), ..Default::default() };
        let port = server.addr().port();
        let error = soon(connect_with("127.0.0.1", port, Trust::Pinned([7; 32]), options)).await.err().unwrap();
        assert!(matches!(error, TransportError::WrongKey { found } if found == server.key), "{kind:?}: {error:?}");
    }
    let error = soon(connect("127.0.0.1", server.addr().port(), Trust::Pinned([7; 32]))).await.err().unwrap();
    assert!(matches!(error, TransportError::WrongKey { .. }), "{error:?}");
}

/// Shows the certificate of a server without having its key, as an attacker in the middle would do.
#[tokio::test(flavor = "multi_thread")]
async fn a_stolen_certificate_is_useless() {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    #[derive(Debug)]
    struct Impostor(std::sync::Arc<rustls::sign::CertifiedKey>);
    impl rustls::server::ResolvesServerCert for Impostor {
        fn resolve(&self, _: rustls::server::ClientHello<'_>) -> Option<std::sync::Arc<rustls::sign::CertifiedKey>> {
            Some(self.0.clone())
        }
    }
    let real = rcgen::generate_simple_self_signed(vec!["claudius".into()]).unwrap();
    let certificate: CertificateDer<'static> = real.cert.der().clone();
    let expected =
        ring::digest::digest(&ring::digest::SHA256, &rcgen::PublicKeyData::subject_public_key_info(&real.signing_key));
    let expected: [u8; 32] = expected.as_ref().try_into().unwrap();
    #[allow(deprecated)]
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());

    for (key, is_real) in [(rcgen::KeyPair::generate().unwrap(), false), (real.signing_key, true)] {
        let key = PrivateKeyDer::Pkcs8(key.serialize_der().into());
        let key = provider.key_provider.load_private_key(key).unwrap();
        let shown = Impostor(std::sync::Arc::new(rustls::sign::CertifiedKey::new(vec![certificate.clone()], key)));
        let mut config = rustls::ServerConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_no_client_auth()
            .with_cert_resolver(std::sync::Arc::new(shown));
        config.alpn_protocols = vec![claudius_protocol::ALPN.to_vec()];
        let config = std::sync::Arc::new(config);

        let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = tcp.local_addr().unwrap().port();
        let acceptor = tokio_rustls::TlsAcceptor::from(config.clone());
        tokio::spawn(async move {
            while let Ok((stream, _)) = tcp.accept().await {
                let handshake = acceptor.accept(stream);
                tokio::spawn(async move {
                    let _stream = handshake.await;
                    sleep(Duration::from_secs(20)).await;
                });
            }
        });
        let crypto = quinn::crypto::rustls::QuicServerConfig::try_from(config).unwrap();
        let quic_config = quinn::ServerConfig::with_crypto(std::sync::Arc::new(crypto));
        let endpoint = quinn::Endpoint::server(quic_config, ([127, 0, 0, 1], port).into()).unwrap();
        tokio::spawn(async move {
            while let Some(incoming) = endpoint.accept().await {
                tokio::spawn(async move {
                    if let Ok(connection) = incoming.await {
                        connection.closed().await;
                    }
                });
            }
        });
        for kind in BOTH {
            for trust in [Trust::Pinned(expected), Trust::FirstUse] {
                let options = ConnectOptions { only: Some(kind), ..Default::default() };
                let result = soon(connect_with("127.0.0.1", port, trust, options)).await;
                assert_eq!(result.is_ok(), is_real, "{kind:?} {trust:?}");
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn garbage_does_not_disturb_the_players() {
    let limits = Limits { handshake_timeout: Duration::from_millis(500), ..Default::default() };
    let server = Server::start(limits).await;
    let (mut client, mut remote) = server.pair(Kind::Quic).await;
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    for i in 0..500usize {
        let mut garbage = pattern(1 + i * 53 % 1400).to_vec();
        // some look like the first packet of QUIC
        if i % 3 == 0 {
            garbage[0] = 0xc0 | (i as u8 & 0x3f);
        }
        udp.send_to(&garbage, server.addr()).await.unwrap();
    }
    for i in 0..40usize {
        if let Ok(mut stream) = TcpStream::connect(server.addr()).await {
            let mut garbage = pattern(1 + i * 531 % 5000).to_vec();
            if i % 2 == 0 {
                garbage[0] = 22;
            }
            let _ = stream.write_all(&garbage).await;
        }
    }
    client.sender.send(&b"still fine"[..]).unwrap();
    assert_eq!(control(&mut remote).await, b"still fine"[..]);
    remote.sender.send(&b"same here"[..]).unwrap();
    assert_eq!(control(&mut client).await, b"same here"[..]);
    sleep(Duration::from_millis(700)).await;
    for kind in BOTH {
        server.pair(kind).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn slow_handshakes_expire_and_free_their_place() {
    let limits =
        Limits { handshake_timeout: Duration::from_millis(600), max_connections_per_ip: 4, ..Default::default() };
    let server = Server::start(limits).await;
    let mut silent = Vec::new();
    for _ in 0..4 {
        silent.push(TcpStream::connect(server.addr()).await.unwrap());
    }
    sleep(Duration::from_millis(100)).await;
    // the fifth is dropped at once
    let mut fifth = TcpStream::connect(server.addr()).await.unwrap();
    assert!(matches!(soon(fifth.read(&mut [0; 1])).await, Ok(0) | Err(_)));
    for stream in &mut silent {
        assert!(matches!(soon(stream.read(&mut [0; 1])).await, Ok(0) | Err(_)));
    }
    sleep(Duration::from_millis(100)).await;
    for kind in BOTH {
        server.pair(kind).await;
    }
}

/// A raw client that respects TLS but not our protocol.
async fn raw_tls(server: &Server) -> tokio_rustls::client::TlsStream<TcpStream> {
    let config = raw_config();
    let stream = TcpStream::connect(server.addr()).await.unwrap();
    let name = rustls::pki_types::ServerName::try_from("claudius").unwrap();
    tokio_rustls::TlsConnector::from(std::sync::Arc::new(config)).connect(name, stream).await.unwrap()
}

fn raw_config() -> rustls::ClientConfig {
    #[derive(Debug)]
    struct Anything(rustls::crypto::WebPkiSupportedAlgorithms);
    impl rustls::client::danger::ServerCertVerifier for Anything {
        fn verify_server_cert(
            &self,
            _: &rustls::pki_types::CertificateDer<'_>,
            _: &[rustls::pki_types::CertificateDer<'_>],
            _: &rustls::pki_types::ServerName<'_>,
            _: &[u8],
            _: rustls::pki_types::UnixTime,
        ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
            Ok(rustls::client::danger::ServerCertVerified::assertion())
        }
        fn verify_tls12_signature(
            &self,
            _: &[u8],
            _: &rustls::pki_types::CertificateDer<'_>,
            _: &rustls::DigitallySignedStruct,
        ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
            Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
        }
        fn verify_tls13_signature(
            &self,
            _: &[u8],
            _: &rustls::pki_types::CertificateDer<'_>,
            _: &rustls::DigitallySignedStruct,
        ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
            Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
        }
        fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
            self.0.supported_schemes()
        }
    }
    #[allow(deprecated)]
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let verifier = Anything(provider.signature_verification_algorithms);
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(std::sync::Arc::new(verifier))
        .with_no_client_auth();
    config.alpn_protocols = vec![claudius_protocol::ALPN.to_vec()];
    config
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_and_malformed_frames_end_the_connection() {
    let server = Server::start(Limits::default()).await;
    let record = |kind: u8, payload: &[u8]| frame(&[&[kind], payload].concat());
    let attacks: Vec<(&str, Vec<u8>)> = vec![
        ("length of a huge frame", (MAX_FRAME as u32 + 2).to_le_bytes().to_vec()),
        ("length of 4 GiB", vec![0xff; 4]),
        ("frame without type", frame(&[])),
        ("unknown type", record(99, b"?")),
        ("bulk from a client", record(1, &[1, 0, 0, 0, 1, 0, 0, 0])),
        ("bulk without header", record(1, &[1])),
        ("data without a transfer", record(2, b"data")),
    ];
    for (name, bytes) in attacks {
        let mut stream = raw_tls(&server).await;
        let mut remote = server.accept().await;
        stream.write_all(&record(0, b"hello")).await.unwrap();
        assert_eq!(control(&mut remote).await, b"hello"[..], "{name}");
        stream.write_all(&bytes).await.unwrap();
        assert_eq!(soon(remote.receiver.recv()).await, None, "{name}");
    }

    let mut endpoint = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
    let crypto = quinn::crypto::rustls::QuicClientConfig::try_from(raw_config()).unwrap();
    endpoint.set_default_client_config(quinn::ClientConfig::new(std::sync::Arc::new(crypto)));
    let quic = endpoint.connect(server.addr(), "claudius").unwrap().await.unwrap();
    let (mut send, _receive) = quic.open_bi().await.unwrap();
    let mut remote = server.accept().await;
    send.write_all(&[frame(b""), frame(b"hello")].concat()).await.unwrap();
    assert_eq!(control(&mut remote).await, b"hello"[..]);
    assert!(tokio::time::timeout(Duration::from_millis(200), quic.open_uni()).await.is_err(), "bulk is not allowed");
    assert!(tokio::time::timeout(Duration::from_millis(200), quic.open_bi()).await.is_err(), "only one stream");
    send.write_all(&(MAX_FRAME as u32 + 1).to_le_bytes()).await.unwrap();
    assert_eq!(soon(remote.receiver.recv()).await, None);
    soon(quic.closed()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn slow_reader_stops_the_sender() {
    let server = Server::start(Limits::default()).await;
    for kind in BOTH {
        let (mut client, remote) = server.pair(kind).await;
        let block = pattern(64 * 1024);
        let mut sent = 0;
        // the client does not read, so sooner or later the queue of the server is full
        let error = loop {
            match remote.sender.send(block.clone()) {
                Ok(()) => sent += 1,
                Err(error) => break error,
            }
            assert!(sent * block.len() < 64 * 1024 * 1024, "{kind:?}: nothing limits the memory");
            if sent % 16 == 0 {
                sleep(Duration::from_millis(5)).await;
            }
        };
        assert_eq!(error, SendError::TooSlow);
        println!("{kind:?}: too slow after {} KiB", sent * 64);
        // nothing was lost
        for _ in 0..sent {
            assert_eq!(control(&mut client).await.len(), block.len());
        }
        remote.sender.send(&b"again"[..]).unwrap();
        assert_eq!(control(&mut client).await, b"again"[..]);
        // closing with a peer that does not read takes a limited time
        while remote.sender.send(block.clone()).is_ok() {
            tokio::task::yield_now().await;
        }
        let start = Instant::now();
        drop(remote);
        soon(server.listener.drain()).await;
        assert!(start.elapsed() < Duration::from_secs(5), "{kind:?}: {:?}", start.elapsed());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn many_connections_at_once() {
    const CLIENTS: usize = 200;
    let limits = Limits { max_connections_per_ip: 1000, max_handshakes_in_progress: 500, ..Default::default() };
    let server = Server::start(limits).await;
    let listener = server.listener.clone();
    let echo = tokio::spawn(async move {
        while let Some(mut connection) = listener.accept().await {
            tokio::spawn(async move {
                while let Some(Incoming::Control(message)) = connection.receiver.recv().await {
                    connection.sender.send(message).unwrap();
                }
            });
        }
    });
    let start = Instant::now();
    let (port, key) = (server.addr().port(), server.key);
    let clients: Vec<_> = (0..CLIENTS as u64)
        .map(|i| {
            tokio::spawn(async move {
                let options = ConnectOptions { only: Some(BOTH[i as usize % 2]), ..Default::default() };
                let mut client = connect_with("127.0.0.1", port, Trust::Pinned(key), options).await.unwrap().connection;
                for j in 0..20u64 {
                    client.sender.send((i * 1000 + j).to_le_bytes().to_vec()).unwrap();
                }
                for j in 0..20u64 {
                    assert_eq!(number(&control(&mut client).await), i * 1000 + j);
                }
            })
        })
        .collect();
    for client in clients {
        client.await.unwrap();
    }
    println!("{CLIENTS} clients in {:?}", start.elapsed());
    server.listener.close();
    soon(server.listener.drain()).await;
    echo.await.unwrap();
}

/// With a limit of one per address the server is always "busy": it answers QUIC with a retry, that is, the client must
/// prove its address before the server keeps anything about it.
#[tokio::test(flavor = "multi_thread")]
async fn addresses_are_validated_under_load() {
    let server = Server::start(Limits { max_connections_per_ip: 1, ..Default::default() }).await;
    let (client, mut remote) = server.pair(Kind::Quic).await;
    client.sender.send(&b"hello"[..]).unwrap();
    assert_eq!(control(&mut remote).await, b"hello"[..]);
}

#[tokio::test(flavor = "multi_thread")]
async fn limits_per_address_and_in_total() {
    for (limits, name) in [
        (Limits { max_connections_per_ip: 3, ..Default::default() }, "per address"),
        (Limits { max_connections: 3, ..Default::default() }, "in total"),
    ] {
        let server = Server::start(limits).await;
        let mut pairs = Vec::new();
        for kind in [Kind::Quic, Kind::Tls, Kind::Quic] {
            pairs.push(server.pair(kind).await);
        }
        for kind in BOTH {
            let options = ConnectOptions { only: Some(kind), timeout: Duration::from_secs(3), ..Default::default() };
            let result = connect_with("127.0.0.1", server.addr().port(), Trust::FirstUse, options).await;
            assert!(result.is_err(), "{name} {kind:?}");
        }
        pairs.pop();
        sleep(Duration::from_millis(300)).await;
        server.pair(Kind::Quic).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_the_listener_keeps_the_connections() {
    let server = Server::start(Limits::default()).await;
    let mut pairs = Vec::new();
    for kind in BOTH {
        pairs.push(server.pair(kind).await);
    }
    server.listener.close();
    assert!(soon(server.listener.accept()).await.is_none());
    sleep(Duration::from_millis(100)).await;
    for (client, remote) in &mut pairs {
        client.sender.send(&b"hello"[..]).unwrap();
        assert_eq!(control(remote).await, b"hello"[..]);
    }
    let error = connect("127.0.0.1", server.addr().port(), Trust::FirstUse).await.err().unwrap();
    assert!(matches!(error, TransportError::Unreachable(_)), "{error:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn identity_survives_a_restart_and_is_not_replaced() {
    let dir = TempDir::new();
    let first = ServerIdentity::load_or_create(&dir.0).unwrap().spki_sha256();
    assert_eq!(ServerIdentity::load_or_create(&dir.0).unwrap().spki_sha256(), first);
    let path = dir.0.join("server-key.pem");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
    std::fs::write(&path, "damaged").unwrap();
    let error = ServerIdentity::load_or_create(&dir.0).err().unwrap();
    assert!(matches!(error, TransportError::Identity { .. }), "{error:?}");
    assert_eq!(std::fs::read(&path).unwrap(), b"damaged");
}

#[tokio::test(flavor = "multi_thread")]
async fn any_address_accepts_both_families() {
    let dir = TempDir::new();
    let identity = ServerIdentity::load_or_create(&dir.0).unwrap();
    let listener = Listener::bind("[::]:0".parse().unwrap(), &identity, Limits::default()).await.unwrap();
    for host in ["127.0.0.1", "::1"] {
        for kind in BOTH {
            let options = ConnectOptions { only: Some(kind), ..Default::default() };
            let trust = Trust::Pinned(identity.spki_sha256());
            let port = listener.local_addr().port();
            let (client, remote) = tokio::join!(connect_with(host, port, trust, options), listener.accept());
            client.unwrap();
            assert_eq!(remote.unwrap().peer.ip().to_string(), host);
        }
    }
}
