//! Helpers the file service tests share.

use super::*;
use crate::file_control::AnnouncedFile;

pub(super) fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "bubbleplay-file-test-{name}-{}-{}",
        std::process::id(),
        unix_ms()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

pub(super) fn meta(name: &str, size: u64) -> OfferMeta {
    OfferMeta {
        name: name.into(),
        size,
        mime: String::new(),
        mtime_ms: 0,
        purpose: Purpose::Save,
        batch_id: format!("{:032x}", 1),
        batch_index: 0,
        batch_count: 1,
        drop: None,
    }
}

pub(super) fn digest(bytes: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new().unwrap();
    hash.update(bytes);
    hash.finish()
}

/// What the viewer sends over the sealed control channel before the offers.
pub(super) fn announce(shared: &Mutex<Shared>, metas: &[OfferMeta], sha256: [u8; 32]) {
    let first = &metas[0];
    lock(shared)
        .auth
        .announce(
            BatchAnnouncement {
                batch_id: first.batch_id.clone(),
                purpose: first.purpose,
                drop: first.drop,
                files: metas
                    .iter()
                    .map(|m| AnnouncedFile {
                        name: m.name.clone(),
                        size: m.size,
                        mime: m.mime.clone(),
                        mtime_ms: m.mtime_ms,
                        sha256,
                    })
                    .collect(),
            },
            Instant::now(),
        )
        .unwrap();
}

pub(super) fn offer_packet(id: u32, meta: &OfferMeta) -> Vec<u8> {
    ft::encode(&Packet {
        transfer_id: id,
        seq: 0,
        body: Body::Offer(meta.clone()),
    })
}

pub(super) fn cancel_reason(client: &mut WebSocket<TcpStream>) -> String {
    match ft::decode(&read_packet(client)).unwrap().body {
        Body::Cancel(payload) => payload.reason,
        other => panic!("unexpected {other:?}"),
    }
}

pub(super) fn receiving(dir: &Path, name: &str, size: u64) -> Receiving {
    let meta = meta(name, size);
    let (file, partial) = create_partial(dir, 7, name).unwrap();
    Receiving {
        state: Incoming::new(7, &meta).unwrap(),
        meta,
        file: Some(file),
        partial,
        hasher: Some(Sha256::new().unwrap()),
        started: Instant::now(),
        announced: [0; 32],
        open: None,
    }
}

pub(super) fn native_test_session() -> (
    Session,
    Socket,
    WebSocket<TcpStream>,
    Mutex<Shared>,
    PathBuf,
) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let (server, _) = listener.accept().unwrap();
    let ws = WebSocket::from_raw_socket(
        MaybeTlsStream::Plain(server),
        tungstenite::protocol::Role::Server,
        None,
    );
    let client = WebSocket::from_raw_socket(client, tungstenite::protocol::Role::Client, None);
    static NEXT_NATIVE_TEST: std::sync::atomic::AtomicUsize =
        std::sync::atomic::AtomicUsize::new(1);
    let dir = scratch(&format!(
        "native-socket-{}",
        NEXT_NATIVE_TEST.fetch_add(1, Ordering::Relaxed)
    ));
    let session = Session::new(
        FileServiceConfig {
            downloads_dir: dir.clone(),
            sendto_dir: None,
            clipboard: false,
        },
        Bound {
            epoch: "test".into(),
            generation: 1,
        },
    );
    let shared = Mutex::new(Shared {
        epoch: Some("test".into()),
        generation: 1,
        rate_cap_bps: 0,
        offer: None,
        pending_batch: None,
        auth: Authorizations::default(),
        outbox: FileOutbox::default(),
        own_clipboard_seq: None,
        stats: FileStats::default(),
        connected: true,
        wire: sealed::Wire::Plain,
    });
    (session, ws, client, shared, dir)
}
pub(super) fn drop_meta(index: u32, count: u32) -> OfferMeta {
    OfferMeta {
        purpose: Purpose::Drop,
        batch_index: index,
        batch_count: count,
        drop: Some(ft::DropPoint {
            x: 12,
            y: 34,
            generation: 1,
            viewport_revision: 2,
        }),
        ..meta("synthetic.txt", 3)
    }
}
pub(super) fn read_packet(client: &mut WebSocket<TcpStream>) -> Vec<u8> {
    match client.read().unwrap() {
        Message::Binary(bytes) => bytes.to_vec(),
        other => panic!("unexpected {other:?}"),
    }
}
pub(super) fn read_non_ack(client: &mut WebSocket<TcpStream>) -> Vec<u8> {
    loop {
        let bytes = read_packet(client);
        if !matches!(ft::decode(&bytes).unwrap().body, Body::Ack(_)) {
            return bytes;
        }
    }
}
