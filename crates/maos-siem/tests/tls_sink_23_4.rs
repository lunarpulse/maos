#![cfg(all(feature = "tls-sink", not(feature = "siem-fault-inject")))]
#![forbid(unsafe_code)]

//! Story 23-4 — the syslog-over-TLS sink and the durable cursor, against an in-process fake
//! SIEM (a rustls server with a generated CA). AC1, AC2, AC3 (delivery), AC5 (bounds and
//! timeouts) and AC8 (the wire canary). No sleeps: waits are channel receives or gates.

#[path = "support/fake_siem.rs"]
mod fake_siem;

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fake_siem::{
    external_ids, id_set, octet_frames, Ca, Event, FakeSiem, Mode, Options, StubResolver,
};
use maos_audit::siem_cursor::cursor_path_for;
use maos_audit::AuditFilter;
use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::outbound::OutboundPolicy;
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};
use maos_siem::cursor::{Cursor, CursorStore};
use maos_siem::export::{
    run_tick, run_tick_cancellable, run_tick_live, BatchSink, Frame, IdleGuard, TickFailure,
    MAX_BATCH_BYTES, MAX_BATCH_FRAMES,
};
use maos_siem::tls_sink::{client_config, client_config_pinned, SetupError, Timeouts, TlsSink};
use maos_siem::Tick;
use tempfile::TempDir;

const HOST: &str = "siem.test";
const CANARY: &str = "AKIAIOSFODNN7EXAMPLE";

// ── fixtures ─────────────────────────────────────────────────────────────────

fn seed(db: &Path, count: usize, tag: &str) {
    let tl = TransparencyLogAdapter::open(db, 1).expect("open log");
    for n in 0..count {
        tl.insert_frame_event(
            FrameKind::CapabilityInvocation,
            1,
            None,
            "test.capability.invoke",
            format!("{tag} row {n}").as_bytes(),
            FrameOrigin::Kernel,
        );
    }
    drop(tl); // quiesce: no WAL left beside the file
}

/// A `VACUUM INTO` copy of the log (the daemon's quiesced export source).
fn snapshot(db: &Path) -> PathBuf {
    static SEQUENCE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let path = db.with_file_name(format!(
        "snapshot-{}.sqlite",
        SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    raw(db)
        .execute("VACUUM INTO ?1", [path.to_string_lossy().as_ref()])
        .expect("snapshot");
    path
}

fn raw(db: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open(db).expect("raw connection")
}

/// A row stamped `timestamp_ns` (a late insert carries an old stamp), with `payload` bytes.
fn raw_insert(db: &Path, timestamp_ns: i64, intent: &str, payload: &[u8]) {
    raw(db)
        .execute(
            "INSERT INTO transparency_log (frame_id, timestamp_ns, spirit_pid, boot_nonce, \
             kind, intent, payload_redacted, origin) \
             VALUES (randomblob(16), ?1, 1, 1, 4, ?2, ?3, 0)",
            rusqlite::params![timestamp_ns, intent, payload],
        )
        .expect("raw insert");
}

fn frame_ids(db: &Path) -> Vec<String> {
    maos_audit::query(db, AuditFilter::default())
        .expect("query")
        .into_iter()
        .map(|entry| entry.frame_id_hex)
        .collect()
}

fn dummy_frame() -> Frame {
    Frame {
        insertion_id: 1,
        frame_id_hex: "00".repeat(16),
        syslog: "<134>1 - - - - - - x".to_owned(),
    }
}

#[derive(Default)]
struct Journal(Mutex<Vec<(String, serde_json::Value)>>);

impl Journal {
    fn entries(&self) -> Vec<(String, serde_json::Value)> {
        self.0.lock().unwrap().clone()
    }
}

struct Rig {
    _dir: TempDir,
    db: PathBuf,
    ca: Ca,
    fake: FakeSiem,
    resolver: Arc<StubResolver>,
    journal: Journal,
}

impl Rig {
    fn new() -> Self {
        Self::with(Options::default())
    }

    fn with(options: Options) -> Self {
        Self::with_collector(|leaf| FakeSiem::start(leaf, options))
    }

    fn with_collector(start: impl FnOnce(&fake_siem::Leaf) -> FakeSiem) -> Self {
        let dir = TempDir::new().expect("tempdir");
        let db = dir.path().join("audit.sqlite");
        let ca = Ca::new("siem-test-ca");
        let fake = start(&ca.server(HOST));
        Self {
            _dir: dir,
            db,
            ca,
            fake,
            resolver: StubResolver::loopback(HOST),
            journal: Journal::default(),
        }
    }

    fn sink_with(&self, ca_pem: &str, client: Option<&fake_siem::Leaf>) -> TlsSink {
        let config = client_config(
            ca_pem.as_bytes(),
            client.map(|leaf| (leaf.cert_pem.as_bytes(), leaf.key_pem.as_bytes())),
        )
        .expect("client config");
        TlsSink::new(
            HOST,
            self.fake.addr.port(),
            config,
            OutboundPolicy::strict().allow_private(),
            self.resolver.clone(),
            Timeouts::default(),
        )
    }

    fn sink(&self) -> TlsSink {
        self.sink_with(&self.ca.pem, None)
    }

    fn store(&self) -> CursorStore {
        CursorStore::beside(&self.db, &self.sink().identity())
    }

    fn tick(&self, sink: &mut TlsSink, store: &CursorStore) -> Result<Tick, TickFailure> {
        // As the daemon does: export a quiesced snapshot, never the live file.
        let snapshot = snapshot(&self.db);
        let result = run_tick(&snapshot, store, sink, &|intent, payload| {
            self.journal
                .0
                .lock()
                .unwrap()
                .push((intent.to_owned(), payload));
            Ok(())
        });
        let _ = std::fs::remove_file(&snapshot);
        result
    }

    fn cursor_path(&self) -> PathBuf {
        cursor_path_for(&self.db).expect("an ordinary audit name has a cursor")
    }

    fn acked_frames(&self) -> Vec<String> {
        match self.fake.next_event() {
            Event::Acked { bytes, .. } => octet_frames(&bytes),
            other => panic!("expected an acknowledged batch, got {other:?}"),
        }
    }
}

// ── AC1 ──────────────────────────────────────────────────────────────────────

#[test]
fn every_row_arrives_octet_counted_and_is_the_legacy_file_line_plus_external_id() {
    let rig = Rig::new();
    seed(&rig.db, 3, "ac1a");
    let (mut sink, store) = (rig.sink(), rig.store());
    let tick = rig.tick(&mut sink, &store).expect("tick");
    assert_eq!(tick.delivered, 3);

    let frames = rig.acked_frames();
    // The bytes the REAL legacy file branch writes for the same rows.
    let sink_path = rig._dir.path().join("legacy-sink.log");
    let appended = maos_siem::forward_to_file(&rig.db, AuditFilter::default(), &sink_path)
        .expect("forward_to_file");
    assert_eq!(appended, 3);
    let mut file_lines: Vec<String> = std::fs::read_to_string(&sink_path)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    file_lines.sort();
    // The TLS frame is the file line plus the additive ` externalId=<frame id>` (TLS only).
    let mut wire: Vec<String> = frames
        .iter()
        .map(|frame| {
            frame
                .rsplit_once(" externalId=")
                .expect("every TLS frame carries externalId")
                .0
                .to_owned()
        })
        .collect();
    wire.sort();
    assert_eq!(
        wire, file_lines,
        "each SYSLOG-MSG must equal the legacy file branch's line for the same row"
    );
    assert!(
        file_lines.iter().all(|line| !line.contains("externalId")),
        "the file bytes carry no externalId"
    );
    assert_eq!(
        id_set(&external_ids(&frames)),
        id_set(&frame_ids(&rig.db)),
        "externalId is the frame id"
    );
}

#[test]
fn a_plaintext_listener_sees_a_client_hello_and_no_frame() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("plaintext listener");
    let port = listener.local_addr().unwrap().port();
    let (sender, received) = std::sync::mpsc::channel();
    let thread = std::thread::spawn(move || {
        use std::io::Read;
        let (mut stream, _) = listener.accept().expect("accept");
        stream.set_read_timeout(Some(fake_siem::OUTER)).unwrap();
        let mut captured = Vec::new();
        let mut buffer = [0_u8; 4096];
        // Read the first flight, then end OUR side (the client's handshake fails at once) and
        // keep reading until the client closes: whatever else it writes after the ClientHello,
        // in a separate write or not, is captured. The capture is bounded; a timeout or a read
        // error is reported to the test, which fails on it.
        let mut ended = false;
        let outcome = loop {
            match stream.read(&mut buffer) {
                Ok(0) => break Ok(()),
                Ok(n) => {
                    if n > (1 << 20) - captured.len() {
                        break Err("plaintext capture exceeded 1 MiB before EOF".to_owned());
                    }
                    captured.extend_from_slice(&buffer[..n]);
                    if !ended {
                        ended = true;
                        let _ = stream.shutdown(std::net::Shutdown::Write);
                    }
                }
                Err(error) => break Err(error.to_string()),
            }
        };
        let _ = sender.send((captured, outcome));
    });
    let rig = Rig::new();
    let mut sink = TlsSink::new(
        HOST,
        port,
        client_config(rig.ca.pem.as_bytes(), None).unwrap(),
        OutboundPolicy::strict().allow_private(),
        rig.resolver.clone(),
        Timeouts::default(),
    );
    let failure = sink.deliver(&[dummy_frame()]).expect_err("plaintext peer");
    assert_eq!(failure.code, "siem_sink_io");
    let (bytes, outcome) = received.recv_timeout(fake_siem::OUTER).expect("captured");
    assert_eq!(
        outcome,
        Ok(()),
        "the connection ended in a clean EOF, not a timeout"
    );
    thread.join().unwrap();
    assert_eq!(
        bytes.first(),
        Some(&0x16),
        "the first byte is a TLS handshake record"
    );
    assert!(
        !bytes
            .windows(4)
            .any(|window| window == b"CEF:" || window == b"<134"),
        "nothing is ever written in clear"
    );
}

#[test]
fn a_server_certificate_from_another_ca_is_refused_and_the_bundle_is_the_only_root() {
    let rig = Rig::new();
    let other = Ca::new("another-ca");
    let mut sink = rig.sink_with(&other.pem, None);
    let failure = sink.deliver(&[dummy_frame()]).expect_err("foreign CA");
    assert_eq!(failure.code, "siem_sink_tls_refused");
    assert!(
        !matches!(rig.fake.next_event(), Event::Acked { .. }),
        "the server never read a batch"
    );
    // An empty or unusable bundle builds no client at all: every server is refused.
    assert_eq!(client_config(b"", None).err(), Some(SetupError::CaInvalid));
    assert_eq!(
        client_config(b"not a pem bundle", None).err(),
        Some(SetupError::CaInvalid)
    );
}

#[test]
fn a_client_certificate_is_presented_when_configured() {
    let client_ca = Ca::new("client-ca");
    let rig = Rig::with(Options {
        require_client_ca: Some(client_ca.der()),
        ..Options::default()
    });
    let client = client_ca.client("maos-host");

    let mut with_cert = rig.sink_with(&rig.ca.pem, Some(&client));
    with_cert
        .deliver(&[dummy_frame()])
        .expect("a server requiring client auth accepts the client certificate");
    assert!(matches!(rig.fake.next_event(), Event::Acked { .. }));

    let mut without = rig.sink();
    without
        .deliver(&[dummy_frame()])
        .expect_err("without a client certificate the server refuses");
    assert!(!matches!(rig.fake.next_event(), Event::Acked { .. }));

    // A key that does not belong to the certificate is a setup refusal, never a connection.
    let stranger = client_ca.client("someone-else");
    assert_eq!(
        client_config(
            rig.ca.pem.as_bytes(),
            Some((client.cert_pem.as_bytes(), stranger.key_pem.as_bytes()))
        )
        .err(),
        Some(SetupError::ClientKeyInvalid)
    );
    assert_eq!(
        client_config(
            rig.ca.pem.as_bytes(),
            Some((client.cert_pem.as_bytes(), b"not a key"))
        )
        .err(),
        Some(SetupError::ClientKeyInvalid)
    );
}

fn sink_for(rig: &Rig, policy: OutboundPolicy, resolver: Arc<StubResolver>) -> TlsSink {
    TlsSink::new(
        HOST,
        rig.fake.addr.port(),
        client_config(rig.ca.pem.as_bytes(), None).unwrap(),
        policy,
        resolver,
        Timeouts::default(),
    )
}

#[test]
fn the_outbound_policy_gates_the_host_class_and_the_connection_binds_to_what_it_vetted() {
    let rig = Rig::new();
    let answer = |ip: [u8; 4]| StubResolver::new(HOST, vec![vec![IpAddr::from(ip)]]);
    let refused = |policy, ip| {
        sink_for(&rig, policy, answer(ip))
            .deliver(&[dummy_frame()])
            .expect_err("refused")
            .code
    };
    assert_eq!(
        refused(OutboundPolicy::strict(), [127, 0, 0, 1]),
        "outbound_loopback_refused"
    );
    assert_eq!(
        refused(OutboundPolicy::strict(), [10, 1, 2, 3]),
        "outbound_private_refused"
    );
    assert_eq!(
        refused(OutboundPolicy::strict(), [192, 168, 1, 1]),
        "outbound_private_refused"
    );
    assert_eq!(
        refused(
            OutboundPolicy::strict().allow_private(),
            [169, 254, 169, 254]
        ),
        "outbound_link_local_refused",
        "link-local is refused even when private ranges are admitted"
    );
    assert!(
        rig.fake.drain().is_empty(),
        "a refused host class never reaches the network"
    );

    // MAOS_SIEM_ALLOW_PRIVATE admits loopback: one resolution per connection, and the
    // connect goes to the address that resolution returned.
    let resolver = StubResolver::new(
        HOST,
        vec![
            vec![IpAddr::from([127, 0, 0, 1])],
            vec![IpAddr::from([127, 0, 0, 2])],
        ],
    );
    let mut sink = sink_for(
        &rig,
        OutboundPolicy::strict().allow_private(),
        resolver.clone(),
    );
    sink.deliver(&[dummy_frame()]).expect("first connection");
    assert_eq!(resolver.calls(), 1, "one resolution per connection");
    assert!(matches!(rig.fake.next_event(), Event::Acked { .. }));
    // The next connection is vetted again: the new answer (nothing listens there) is used,
    // never the earlier one.
    let failure = sink.deliver(&[dummy_frame()]).expect_err("second answer");
    assert_eq!(failure.code, "siem_sink_connect_failed");
    assert_eq!(resolver.calls(), 2);
}

/// Story 35.3 AC6: a `siem=tls://host:port` declaration alone admits a loopback collector (the
/// flag alone keeps its meaning, see above); it admits exactly that host and port, and an
/// undeclared collector is refused with the `outbound_*` code before any byte.
#[test]
fn a_siem_declaration_alone_admits_exactly_its_collector() {
    use maos_domain::outbound::Allowance;
    use maos_domain::outbound_declaration::{Declarations, OutboundClass};
    let rig = Rig::new();
    let port = rig.fake.addr.port();
    let sink = |declared: &str| {
        let declarations = if declared.is_empty() {
            Declarations::default()
        } else {
            Declarations::parse(declared).unwrap()
        };
        TlsSink::new(
            HOST,
            port,
            client_config(rig.ca.pem.as_bytes(), None).unwrap(),
            Allowance::new(
                OutboundPolicy::strict(),
                declarations.for_class(OutboundClass::Siem),
            ),
            rig.resolver.clone(),
            Timeouts::default(),
        )
    };
    // Undeclared, and a declaration for another port, another host or another class: refused.
    for declared in [
        String::new(),
        format!("siem=tls://{HOST}:{}", port.wrapping_add(1)),
        format!("siem=tls://other.test:{port}"),
        format!("cohort=tls://{HOST}:{port}"),
    ] {
        let failure = sink(&declared)
            .deliver(&[dummy_frame()])
            .expect_err("an undeclared loopback collector");
        assert_eq!(failure.code, "outbound_loopback_refused", "{declared:?}");
    }
    assert!(rig.fake.drain().is_empty(), "no connection was attempted");
    // Declared: the delivery reaches the collector and is acknowledged.
    sink(&format!("siem=tls://{HOST}:{port}"))
        .deliver(&[dummy_frame()])
        .expect("the declared collector");
    assert!(matches!(rig.fake.next_event(), Event::Acked { .. }));
}

/// Story 35.3 AC7: a refused connection stays `siem_sink_connect_failed` and no budget is
/// `siem_sink_timeout`, through `VettedAddrs::connect_std`.
#[test]
fn a_refused_connection_keeps_its_code_through_the_vetted_connect() {
    let rig = Rig::new();
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let failure = TlsSink::new(
        HOST,
        closed,
        client_config(rig.ca.pem.as_bytes(), None).unwrap(),
        OutboundPolicy::strict().allow_private(),
        rig.resolver.clone(),
        Timeouts::default(),
    )
    .deliver(&[dummy_frame()])
    .expect_err("nothing listens");
    assert_eq!(failure.code, "siem_sink_connect_failed");
}

#[test]
fn tls_13_and_tls_12_ecdhe_aes_128_gcm_negotiate() {
    let rig = Rig::new();
    rig.sink()
        .deliver(&[dummy_frame()])
        .expect("default server");
    match rig.fake.next_event() {
        Event::Acked { version, .. } => assert_eq!(version, "TLSv1_3"),
        other => panic!("{other:?}"),
    }

    let legacy = Rig::with(Options {
        tls12_ecdhe_gcm_only: true,
        ..Options::default()
    });
    legacy
        .sink()
        .deliver(&[dummy_frame()])
        .expect("TLS 1.2 server");
    match legacy.fake.next_event() {
        Event::Acked { version, suite, .. } => {
            assert_eq!(version, "TLSv1_2");
            assert_eq!(suite, "TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256");
        }
        other => panic!("{other:?}"),
    }
}

// ── AC2 / AC3 ────────────────────────────────────────────────────────────────

#[test]
fn a_restart_resends_nothing_and_delivers_exactly_the_rows_inserted_since() {
    let rig = Rig::new();
    seed(&rig.db, 4, "before");
    {
        let (mut sink, store) = (rig.sink(), rig.store());
        assert_eq!(rig.tick(&mut sink, &store).unwrap().delivered, 4);
        assert_eq!(rig.acked_frames().len(), 4);
    } // the exporter is dropped: a restart
    let before = id_set(&frame_ids(&rig.db));
    seed(&rig.db, 3, "after");
    let new_ids: Vec<String> = frame_ids(&rig.db)
        .into_iter()
        .filter(|id| !before.contains(id))
        .collect();
    assert_eq!(new_ids.len(), 3);

    let (mut sink, store) = (rig.sink(), rig.store());
    assert_eq!(rig.tick(&mut sink, &store).unwrap().delivered, 3);
    assert_eq!(id_set(&external_ids(&rig.acked_frames())), id_set(&new_ids));
    // Nothing left: the next tick opens no connection at all.
    assert_eq!(rig.tick(&mut sink, &store).unwrap().batches, 0);
    assert!(rig.fake.drain().is_empty());
}

#[test]
fn a_collector_that_closes_without_close_notify_does_not_move_the_cursor() {
    let rig = Rig::new();
    seed(&rig.db, 3, "older");
    let (mut sink, store) = (rig.sink(), rig.store());
    rig.tick(&mut sink, &store)
        .expect("older rows acknowledged");
    let older = rig.acked_frames();
    assert_eq!(older.len(), 3);

    seed(&rig.db, 2, "in-flight");
    rig.fake.set_mode(Mode::CloseWithoutNotify);
    let before = std::fs::read(rig.cursor_path()).expect("cursor file");
    let failure = rig.tick(&mut sink, &store).expect_err("no acknowledgement");
    assert_eq!(failure.code(), "siem_sink_no_close_notify");
    assert_eq!(
        failure.buffered(),
        Some(2),
        "the rows after the cursor are reported"
    );
    assert!(matches!(rig.fake.next_event(), Event::Unacked { .. }));
    assert_eq!(
        std::fs::read(rig.cursor_path()).unwrap(),
        before,
        "an unacknowledged batch leaves the cursor file as it was"
    );

    rig.fake.set_mode(Mode::Ack);
    assert_eq!(rig.tick(&mut sink, &store).unwrap().delivered, 2);
    let resent = external_ids(&rig.acked_frames());
    assert_eq!(
        resent.len(),
        2,
        "exactly the batch in flight, nothing older"
    );
    assert!(resent
        .iter()
        .all(|id| !id_set(&external_ids(&older)).contains(id)));
}

#[test]
fn a_failure_between_the_ack_and_the_cursor_write_resends_exactly_that_batch() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let rig = Rig::new();
    seed(&rig.db, 3, "batch");
    let fails = Arc::new(AtomicBool::new(true));
    let store = {
        let fails = Arc::clone(&fails);
        // The rename is refused before the cursor lands, until the test clears the failure.
        rig.store().with_rename(Arc::new(move |from, to| {
            if fails.load(Ordering::SeqCst) {
                Err(std::io::Error::other("injected pre-rename failure"))
            } else {
                std::fs::rename(from, to)
            }
        }))
    };
    let mut sink = rig.sink();
    let failure = rig.tick(&mut sink, &store).expect_err("cursor write fails");
    assert_eq!(failure.code(), "siem_cursor_io");
    let first = external_ids(&rig.acked_frames());
    assert_eq!(first.len(), 3, "the collector did acknowledge the batch");
    assert!(!rig.cursor_path().exists(), "no cursor was persisted");

    fails.store(false, Ordering::SeqCst);
    assert_eq!(rig.tick(&mut sink, &store).unwrap().delivered, 3);
    let second = external_ids(&rig.acked_frames());
    assert_eq!(
        id_set(&first),
        id_set(&second),
        "the duplicates carry the same externalId"
    );
}

/// Y3 (round 7): the cursor file's rename succeeded but the directory sync failed, so the new
/// cursor is VISIBLE yet not durable. No later tick may trust it, send another batch (a power
/// loss could then roll the cursor back more than one batch), or report recovery (an idle tick
/// included) until the sync has succeeded; after it did, delivery resumes from the visible
/// cursor and sends exactly the rows after it.
#[test]
fn a_cursor_whose_directory_sync_failed_is_not_trusted_until_the_barrier_is_durable() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let rig = Rig::new();
    seed(&rig.db, 3, "barrier");
    let failing = Arc::new(AtomicBool::new(false));
    let calls = Arc::new(AtomicUsize::new(0));
    let store = {
        let (failing, calls) = (Arc::clone(&failing), Arc::clone(&calls));
        rig.store().with_dir_sync(Arc::new(move |file| {
            // Call 0 is the start-of-process barrier (it succeeds); then the directory refuses
            // until the test lets it through. Every success is a REAL directory sync.
            if calls.fetch_add(1, Ordering::SeqCst) > 0 && failing.load(Ordering::SeqCst) {
                Err(std::io::Error::other("injected directory sync failure"))
            } else {
                #[cfg(unix)]
                {
                    let dir = file.parent().filter(|dir| !dir.as_os_str().is_empty());
                    std::fs::File::open(dir.unwrap_or_else(|| std::path::Path::new(".")))?
                        .sync_all()
                }
                #[cfg(not(unix))]
                {
                    let _ = file;
                    Ok(())
                }
            }
        }))
    };
    let mut sink = rig.sink();
    failing.store(true, Ordering::SeqCst);

    // Tick 1: the batch is acknowledged, the rename happens, the sync fails.
    let failure = rig
        .tick(&mut sink, &store)
        .expect_err("sync fails after rename");
    assert_eq!(failure.code(), "siem_cursor_io");
    let first = external_ids(&rig.acked_frames());
    assert_eq!(first.len(), 3);
    assert!(rig.cursor_path().exists(), "the renamed cursor is visible");
    assert!(store.barrier_owed(), "the barrier is owed");

    // An IDLE tick (nothing after the cursor) must not announce recovery while it is owed.
    let syncs_before = calls.load(Ordering::SeqCst);
    let failure = rig
        .tick(&mut sink, &store)
        .expect_err("idle tick, barrier owed");
    assert_eq!(failure.code(), "siem_cursor_io");
    assert!(
        calls.load(Ordering::SeqCst) > syncs_before,
        "the idle tick retried the sync"
    );

    // New rows, barrier still owed: NOTHING is sent.
    raw_insert(&rig.db, 10, "later.one", b"one");
    raw_insert(&rig.db, 11, "later.two", b"two");
    let failure = rig.tick(&mut sink, &store).expect_err("still owed");
    assert_eq!(failure.code(), "siem_cursor_io");
    let reopened = rig.store().with_dir_sync(Arc::new(|_| {
        Err(std::io::Error::other(
            "injected fresh-store directory sync failure",
        ))
    }));
    let mut fresh_sink = rig.sink().with_close_hook(Arc::new(|_, stage| {
        assert_ne!(
            stage,
            CloseStage::BeforeHandshake,
            "a fresh store dispatched before its barrier"
        );
    }));
    let failure = rig
        .tick(&mut fresh_sink, &reopened)
        .expect_err("a new store must sync before trusting a visible cursor");
    assert_eq!(failure.code(), "siem_cursor_io");
    assert!(
        rig.fake.drain().is_empty(),
        "no batch went out on a cursor that is not durable"
    );

    // The directory recovers: the barrier settles, then ONLY the two new rows go out.
    failing.store(false, Ordering::SeqCst);
    let tick = rig.tick(&mut sink, &store).expect("barrier durable");
    assert_eq!(tick.delivered, 2);
    assert!(!store.barrier_owed());
    let second = external_ids(&rig.acked_frames());
    assert_eq!(second.len(), 2);
    assert!(
        second.iter().all(|id| !id_set(&first).contains(id)),
        "rows already acknowledged were not re-sent"
    );
}

#[test]
fn a_stray_temporary_file_is_ignored_at_start_and_the_cursor_is_written_atomically() {
    let rig = Rig::new();
    seed(&rig.db, 2, "tmp");
    let cursor = rig.cursor_path();
    std::fs::write(format!("{}.tmp", cursor.display()), b"{ half a cur").unwrap();
    std::fs::write(format!("{}.tmp-1-2-3", cursor.display()), b"{ half a cur").unwrap();
    let (mut sink, store) = (rig.sink(), rig.store());
    assert_eq!(rig.tick(&mut sink, &store).unwrap().delivered, 2);
    assert!(
        rig.journal.entries().is_empty(),
        "a stray tmp is not a reset"
    );
    let text = std::fs::read_to_string(rig.cursor_path()).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["version"], "maos.siem-cursor.v1");
    assert!(
        value["sink"].as_str().is_some_and(|hash| hash.len() == 64),
        "the sink identity is stored hashed: {text}"
    );
    assert!(!text.contains(HOST), "the endpoint is not stored in clear");
}

#[test]
fn a_row_inserted_late_with_an_older_stamp_is_delivered() {
    let rig = Rig::new();
    seed(&rig.db, 2, "ordered");
    let (mut sink, store) = (rig.sink(), rig.store());
    rig.tick(&mut sink, &store).unwrap();
    let _ = rig.acked_frames();

    raw_insert(&rig.db, 1, "late.row", b"stamped long ago");
    let tick = rig.tick(&mut sink, &store).unwrap();
    assert_eq!(
        tick.delivered, 1,
        "a timestamp watermark would skip this row"
    );
    let frames = rig.acked_frames();
    assert!(frames[0].contains("late.row"), "{frames:?}");
}

#[test]
fn a_live_scrub_during_tls_setup_discards_the_pending_batch() {
    use maos_siem::tls_sink::CloseStage;
    use std::sync::atomic::AtomicBool;

    let rig = Rig::new();
    let tl = Arc::new(
        TransparencyLogAdapter::open_with_global_legal_holds(&rig.db, &rig.db, 1).unwrap(),
    );
    let before = "local-proof-before-scrub";
    let marker = "local-proof-scrubbed";
    raw_insert(&rig.db, 1, "test.live.scrub", before.as_bytes());
    let frame: Vec<u8> = raw(&rig.db)
        .query_row("SELECT frame_id FROM transparency_log", [], |row| {
            row.get(0)
        })
        .unwrap();
    let frame: [u8; 16] = frame.try_into().unwrap();
    let mut sink = rig.sink().with_close_hook(Arc::new(move |_, stage| {
        if stage == CloseStage::BeforeHandshake {
            tl.scrub_frame_body(frame, 4, marker).unwrap();
        }
    }));
    let store = rig.store();
    let idle = IdleGuard::default();
    let cancel = AtomicBool::new(false);
    let journal = |_: &str, _: serde_json::Value| Ok(());
    let failure = run_tick_live(&rig.db, &store, &mut sink, &journal, &cancel, &idle)
        .expect_err("the completed scrub invalidates the batch already projected");
    assert_eq!(failure.code(), "siem_source_unavailable");
    assert!(!store.path().exists());
    assert!(matches!(rig.fake.next_event(), Event::Unacked { bytes } if bytes.is_empty()));

    run_tick_live(&rig.db, &store, &mut rig.sink(), &journal, &cancel, &idle).unwrap();
    assert!(
        store.path().exists(),
        "acknowledged retry advanced the cursor"
    );
    let frames = rig.acked_frames();
    // The scrub also writes a receipt. Identify the original by its stable frame ID.
    let original = hex::encode(frame);
    let mut copies = frames
        .iter()
        .zip(external_ids(&frames))
        .filter_map(|(wire, id)| (id == original).then_some(wire));
    assert!(copies.next().is_some_and(|wire| wire.contains(marker)));
    assert!(copies.next().is_none());
    assert!(frames.iter().all(|frame| !frame.contains(before)));
}

#[test]
fn a_cursor_that_does_not_match_the_log_takes_the_reset_path() {
    let rig = Rig::new();
    seed(&rig.db, 3, "anchor");
    let (mut sink, store) = (rig.sink(), rig.store());
    rig.tick(&mut sink, &store).unwrap();
    assert_eq!(rig.acked_frames().len(), 3);

    // A restore: the row at the cursor's insertion id is another row.
    raw(&rig.db)
        .execute(
            "UPDATE transparency_log SET frame_id = randomblob(16) \
             WHERE rowid = (SELECT max(rowid) FROM transparency_log)",
            [],
        )
        .unwrap();
    let tick = rig.tick(&mut sink, &store).unwrap();
    assert_eq!(tick.delivered, 3, "every retained row is re-sent");
    assert_eq!(rig.acked_frames().len(), 3);
    let journal = rig.journal.entries();
    assert_eq!(journal.len(), 1);
    assert_eq!(journal[0].0, "siem.cursor.reset");
    assert_eq!(journal[0].1["reason"], "siem_cursor_mismatch");
    assert!(
        tick.notes
            .iter()
            .any(|note| note.starts_with("siem_cursor_mismatch")),
        "{:?}",
        tick.notes
    );
    let corrupt_prefix = format!(
        "{}.corrupt-",
        rig.cursor_path().file_name().unwrap().to_string_lossy()
    );
    let aside = std::fs::read_dir(rig.db.parent().unwrap())
        .unwrap()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(&corrupt_prefix)
        })
        .count();
    assert_eq!(aside, 1, "the bad cursor is moved aside, not deleted");
}

#[test]
fn an_unreadable_wrong_sink_or_future_cursor_resets_and_resends_everything() {
    for (case, reason) in [
        ("junk", "siem_cursor_unreadable"),
        ("sink", "siem_cursor_sink_changed"),
        ("ahead", "siem_cursor_ahead_of_log"),
    ] {
        let rig = Rig::new();
        seed(&rig.db, 2, case);
        let (mut sink, store) = (rig.sink(), rig.store());
        match case {
            "junk" => std::fs::write(rig.cursor_path(), b"\0not json").unwrap(),
            "sink" => CursorStore::at(rig.cursor_path(), "tls://another.collector:6514")
                .save(&Cursor {
                    insertion_id: 1,
                    frame_id: None,
                })
                .unwrap(),
            _ => store
                .save(&Cursor {
                    insertion_id: 9_999,
                    frame_id: None,
                })
                .unwrap(),
        }
        let tick = rig.tick(&mut sink, &store).unwrap();
        assert_eq!(
            tick.delivered, 2,
            "{case}: a reset costs duplicates, never a hole"
        );
        let journal = rig.journal.entries();
        assert_eq!(journal.len(), 1, "{case}");
        assert_eq!(journal[0].1["reason"], reason, "{case}");
    }
}

// ── AC5: bounds and timeouts ─────────────────────────────────────────────────

#[test]
fn a_backlog_goes_out_in_bounded_batches_within_one_tick() {
    let rig = Rig::new();
    seed(&rig.db, 1, "schema");
    {
        let mut connection = raw(&rig.db);
        let transaction = connection.transaction().unwrap();
        for n in 0..1_099 {
            transaction
                .execute(
                    "INSERT INTO transparency_log (frame_id, timestamp_ns, spirit_pid, boot_nonce, \
                     kind, intent, payload_redacted, origin) \
                     VALUES (randomblob(16), ?1, 1, 1, 4, 'bulk.row', X'', 0)",
                    [n],
                )
                .unwrap();
        }
        transaction.commit().unwrap();
    }
    let (mut sink, store) = (rig.sink(), rig.store());
    let tick = rig.tick(&mut sink, &store).unwrap();
    assert_eq!((tick.delivered, tick.batches), (1_100, 3));
    let sizes: Vec<usize> = (0..3).map(|_| rig.acked_frames().len()).collect();
    assert_eq!(
        sizes,
        vec![
            MAX_BATCH_FRAMES,
            MAX_BATCH_FRAMES,
            1_100 - 2 * MAX_BATCH_FRAMES
        ]
    );

    // The byte bound: ten 150 kB rows cannot share one 1 MiB batch.
    let big = vec![b'a'; 150_000];
    for _ in 0..10 {
        raw_insert(&rig.db, 5, "big.row", &big);
    }
    let tick = rig.tick(&mut sink, &store).unwrap();
    assert_eq!(tick.delivered, 10);
    assert!(tick.batches >= 2);
    for _ in 0..tick.batches {
        let frames = rig.acked_frames();
        let bytes: usize = frames.iter().map(String::len).sum();
        assert!(
            bytes <= MAX_BATCH_BYTES,
            "a batch holds at most 1 MiB of frames"
        );
    }
}

#[test]
fn every_wait_is_bounded_and_a_held_collector_never_moves_the_cursor() {
    let rig = Rig::with(Options {
        hold_ack: true,
        ..Options::default()
    });
    seed(&rig.db, 2, "held");
    let short = Timeouts {
        connect: Duration::from_millis(300),
        handshake: Duration::from_millis(300),
        write: Duration::from_millis(300),
        close: Duration::from_millis(300),
    };
    let make = |rig: &Rig| {
        TlsSink::new(
            HOST,
            rig.fake.addr.port(),
            client_config(rig.ca.pem.as_bytes(), None).unwrap(),
            OutboundPolicy::strict().allow_private(),
            rig.resolver.clone(),
            short,
        )
    };
    let store = rig.store();

    // The handshake never completes: the connection is accepted and then ignored.
    rig.fake.set_mode(Mode::HoldHandshake);
    let failure = rig
        .tick(&mut make(&rig), &store)
        .expect_err("handshake held");
    assert_eq!(failure.code(), "siem_sink_timeout");
    assert_eq!(failure.buffered(), Some(2));
    assert!(matches!(rig.fake.next_event(), Event::Held));
    rig.fake.handshake_gate.open();
    assert!(matches!(rig.fake.next_event(), Event::Unacked { .. }));

    // The collector reads the batch but holds its close_notify.
    rig.fake.set_mode(Mode::Ack);
    let failure = rig.tick(&mut make(&rig), &store).expect_err("ack held");
    assert_eq!(failure.code(), "siem_sink_no_close_notify");
    assert!(!rig.cursor_path().exists(), "no acknowledgement, no cursor");
    rig.fake.ack_gate.open();
    let stale = external_ids(&rig.acked_frames());

    // Released: the same two rows, now acknowledged.
    assert_eq!(rig.tick(&mut make(&rig), &store).unwrap().delivered, 2);
    assert_eq!(id_set(&external_ids(&rig.acked_frames())), id_set(&stale));
}

// ── AC8: redaction on the wire ───────────────────────────────────────────────

#[test]
fn the_secret_canary_never_reaches_the_collector() {
    let rig = Rig::new();
    let tl = TransparencyLogAdapter::open(&rig.db, 1).unwrap();
    tl.insert_frame_event(
        FrameKind::CapabilityInvocation,
        1,
        None,
        "test.capability.invoke",
        format!("invocation notes key={CANARY} endpoint=prod").as_bytes(),
        FrameOrigin::Kernel,
    );
    drop(tl);
    let (mut sink, store) = (rig.sink(), rig.store());
    assert_eq!(rig.tick(&mut sink, &store).unwrap().delivered, 1);
    let Event::Acked { bytes, .. } = rig.fake.next_event() else {
        panic!("no batch");
    };
    let wire = String::from_utf8_lossy(&bytes);
    assert!(
        !wire.contains(CANARY),
        "the canary reached the wire: {wire}"
    );
    assert!(
        wire.contains("REDACTED"),
        "the redaction marker is on the wire: {wire}"
    );
}

// ── review round 1 ───────────────────────────────────────────────────────────

/// A collector that closes first (its close_notify and FIN arrive with the last handshake
/// flight, before it read the batch) is NOT an acknowledgement: counting that close_notify
/// would move the cursor past rows it never saw. TLS 1.2 is the deterministic case (the
/// server's `close_notify` shares a flight with its Finished); the TLS 1.3 ordering depends on
/// when the server's post-handshake record lands and is not asserted (see the README).
#[test]
fn a_collector_that_closes_first_is_not_an_acknowledgement() {
    let rig = Rig::with(Options {
        tls12_ecdhe_gcm_only: true,
        ..Options::default()
    });
    rig.fake.set_mode(Mode::CloseFirst);
    seed(&rig.db, 3, "closed-first");
    let (mut sink, store) = (rig.sink(), rig.store());
    let failure = rig
        .tick(&mut sink, &store)
        .expect_err("a close that came first");
    assert_eq!(failure.code(), "siem_sink_no_close_notify");
    assert!(matches!(rig.fake.next_event(), Event::Unacked { .. }));
    assert!(!rig.cursor_path().exists(), "the cursor did not move");

    // The same collector answering properly is acknowledged and the same rows go.
    rig.fake.set_mode(Mode::Ack);
    assert_eq!(rig.tick(&mut sink, &store).unwrap().delivered, 3);
}

/// Every handshake step re-checks the deadline: a peer that hands over one byte and then
/// goes quiet (a trickle held by a gate, not a sleep) ends the phase with a timeout.
#[test]
fn a_trickling_peer_cannot_stretch_the_handshake() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("trickle listener");
    let port = listener.local_addr().unwrap().port();
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let thread = std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut stream, _) = listener.accept().expect("accept");
        let mut hello = [0_u8; 4096];
        let _ = stream.read(&mut hello);
        let _ = stream.write_all(&[0x16]); // one byte of a handshake record header
        let _ = gate.recv_timeout(fake_siem::OUTER); // then nothing until released
    });
    let rig = Rig::new();
    let mut sink = TlsSink::new(
        HOST,
        port,
        client_config(rig.ca.pem.as_bytes(), None).unwrap(),
        OutboundPolicy::strict().allow_private(),
        rig.resolver.clone(),
        Timeouts {
            handshake: Duration::from_millis(400),
            ..Timeouts::default()
        },
    );
    let failure = sink
        .deliver(&[dummy_frame()])
        .expect_err("trickled handshake");
    assert_eq!(failure.code, "siem_sink_timeout");
    release.send(()).unwrap();
    thread.join().unwrap();
}

/// Shutdown reaches a blocking export: with the collector holding the handshake, raising the
/// flag ends the tick at its next read slice, and nothing is left behind (the tick can run
/// again at once, the cursor never moved).
#[test]
fn a_cancel_stops_an_export_stuck_in_a_held_handshake() {
    let rig = Rig::new();
    seed(&rig.db, 2, "cancel");
    rig.fake.set_mode(Mode::HoldHandshake);
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut sink = rig.sink();
    sink.set_cancel(Arc::clone(&cancel));
    let store = rig.store();
    let snapshot = snapshot(&rig.db);
    let flag = Arc::clone(&cancel);
    let (done, finished) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let outcome = run_tick_cancellable(&snapshot, &store, &mut sink, &|_, _| Ok(()), &flag);
        let _ = done.send(outcome);
    });
    assert!(matches!(rig.fake.next_event(), Event::Held));
    cancel.store(true, std::sync::atomic::Ordering::SeqCst);
    let outcome = finished.recv_timeout(Duration::from_secs(10));
    if outcome.is_err() {
        rig.fake.handshake_gate.open();
    }
    let failure = outcome
        .expect("the cancel did not end the held export in time")
        .expect_err("cancelled");
    worker.join().unwrap();
    assert_eq!(failure.code(), "siem_export_cancelled");
    assert_eq!(
        failure.buffered(),
        None,
        "a stopping worker does not scan the backlog"
    );
    rig.fake.handshake_gate.open();
    assert!(matches!(rig.fake.next_event(), Event::Unacked { .. }));
    assert!(!rig.cursor_path().exists());
}

/// F07: a parsed, valid collector close that is accepted by the sink, but loses to a stop
/// raised before the authoritative cursor commit, does not advance the real cursor. The
/// result is the typed cancellation, and the next run resends exactly the same batch.
#[test]
fn a_parsed_peer_close_that_loses_to_cancellation_does_not_advance_the_cursor() {
    let rig = Rig::new();
    seed(&rig.db, 3, "f07");
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let raised = Arc::clone(&cancel);
    let mut sink = rig.sink().with_close_hook(Arc::new(move |_, stage| {
        if stage == CloseStage::PeerCloseAccepted {
            raised.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }));
    sink.set_cancel(Arc::clone(&cancel));
    let store = rig.store();
    let snapshot = snapshot(&rig.db);
    let failure = run_tick_cancellable(&snapshot, &store, &mut sink, &|_, _| Ok(()), &cancel)
        .expect_err("the stop won before the cursor commit");
    assert_eq!(failure.code(), "siem_export_cancelled");
    assert_eq!(failure.buffered(), None);
    assert!(
        !rig.cursor_path().exists(),
        "a cancelled acknowledgement moved the cursor"
    );
    let first = rig.acked_frames();
    assert_eq!(first.len(), 3, "the collector did get the batch");

    // Nothing was committed, so a fresh run resends exactly that batch and then commits.
    let mut fresh = rig.sink();
    let tick = rig.tick(&mut fresh, &rig.store()).expect("resend");
    assert_eq!(tick.delivered, 3);
    assert_eq!(rig.acked_frames(), first);
    assert!(rig.cursor_path().exists());
}

/// F07, the sink's own guard: a stop raised right after the collector's close is parsed (before
/// the sink classifies it) must win over the close. `PeerCloseAccepted` never fires and no cursor
/// is written. The export-level recheck would also stop the cursor, so the proof that the SINK
/// guard holds is the unseen `PeerCloseAccepted`.
///
/// Named bug: deleting `self.check_cancel()?` before the `if peer_closed` accept branch in
/// `TlsSink::send` (`crates/maos-siem/src/tls_sink.rs`, just above the close-deadline check)
/// lets the parsed close be accepted; this test then fails on the `accepted` assertion.
#[test]
fn a_stop_raised_after_the_peer_close_is_parsed_never_accepts_the_close() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let rig = Rig::new();
    seed(&rig.db, 3, "f07-parsed-cancel");
    let cancel = Arc::new(AtomicBool::new(false));
    let raised = Arc::clone(&cancel);
    let parsed = Arc::new(AtomicBool::new(false));
    let accepted = Arc::new(AtomicBool::new(false));
    let (hook_parsed, hook_accepted) = (Arc::clone(&parsed), Arc::clone(&accepted));
    let mut sink = rig
        .sink()
        .with_close_hook(Arc::new(move |_, stage| match stage {
            CloseStage::PeerCloseParsed => {
                hook_parsed.store(true, Ordering::SeqCst);
                raised.store(true, Ordering::SeqCst);
            }
            CloseStage::PeerCloseAccepted => hook_accepted.store(true, Ordering::SeqCst),
            _ => {}
        }));
    sink.set_cancel(Arc::clone(&cancel));
    let store = rig.store();
    let snapshot = snapshot(&rig.db);
    let failure = run_tick_cancellable(&snapshot, &store, &mut sink, &|_, _| Ok(()), &cancel)
        .expect_err("the stop won after the close was parsed");
    assert_eq!(failure.code(), "siem_export_cancelled");
    assert!(
        parsed.load(Ordering::SeqCst),
        "the collector's close was never parsed, so no race was exercised"
    );
    assert!(
        !accepted.load(Ordering::SeqCst),
        "a parsed close was accepted although a stop was already raised"
    );
    assert!(
        !rig.cursor_path().exists(),
        "a cancelled acknowledgement moved the cursor"
    );
    let first = rig.acked_frames();
    assert_eq!(first.len(), 3, "the collector did get the batch");

    let mut fresh = rig.sink();
    let tick = rig.tick(&mut fresh, &rig.store()).expect("resend");
    assert_eq!(tick.delivered, 3);
    assert_eq!(rig.acked_frames(), first);
    assert!(rig.cursor_path().exists());
}

/// F07 deadline race: the collector's close_notify is PARSED, and only then does the
/// close-notify deadline expire, before the sink classifies the close. The delivery must fail
/// typed, the durable cursor must never be written for a batch whose close missed its deadline,
/// and nothing leaves the backlog: a fresh run resends every frame.
///
/// Deterministic by construction: the close phase reads an injected clock (no sleeping, no
/// elapsed-time assertion). The clock returns a fixed base until the `PeerCloseParsed` hook
/// fires (right after the parse, before cancellation/deadline classification) and one hour
/// later afterwards, so expiry lands exactly between the parse and the classification. Bounded:
/// the tick runs on a worker awaited with a timeout, so a stuck sink fails instead of hanging.
///
/// Named bug: "the cursor advances although the deadline expired mid-send". In
/// `TlsSink::send` (`crates/maos-siem/src/tls_sink.rs`), removing the
/// `if close <= self.close_now()` check, or moving it after the `if peer_closed` branch, makes
/// the loop return `Ok` after the parsed close (`PeerCloseAccepted` fires), the tick commits the
/// cursor, and this test fails on the code, the accept flag and the cursor-absence assertions.
#[test]
fn a_close_deadline_that_expires_mid_send_does_not_advance_the_cursor() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let rig = Rig::new();
    seed(&rig.db, 3, "f07-deadline");
    let base = std::time::Instant::now();
    let parsed = Arc::new(AtomicBool::new(false));
    let accepted = Arc::new(AtomicBool::new(false));
    let (clock_parsed, hook_parsed, hook_accepted) = (
        Arc::clone(&parsed),
        Arc::clone(&parsed),
        Arc::clone(&accepted),
    );
    let mut sink = rig
        .sink()
        .with_close_clock(Arc::new(move || {
            if clock_parsed.load(Ordering::SeqCst) {
                base + Duration::from_secs(3600)
            } else {
                base
            }
        }))
        .with_close_hook(Arc::new(move |_, stage| match stage {
            CloseStage::PeerCloseParsed => hook_parsed.store(true, Ordering::SeqCst),
            CloseStage::PeerCloseAccepted => hook_accepted.store(true, Ordering::SeqCst),
            _ => {}
        }));
    let store = rig.store();
    let snapshot = snapshot(&rig.db);
    let (done, finished) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let outcome = run_tick(&snapshot, &store, &mut sink, &|_, _| Ok(()));
        let _ = done.send(outcome);
    });
    let outcome = finished.recv_timeout(Duration::from_secs(20));
    let failure = outcome
        .expect("the expired deadline did not end the delivery in time")
        .expect_err("the deadline expired after the close was parsed");
    worker.join().unwrap();
    assert_eq!(failure.code(), "siem_sink_no_close_notify");
    assert_eq!(
        failure.buffered(),
        Some(3),
        "the backlog after a missed close deadline must be exactly the three unacknowledged rows"
    );
    assert!(
        parsed.load(Ordering::SeqCst),
        "the collector's close was never parsed, so no race was exercised"
    );
    assert!(
        !accepted.load(Ordering::SeqCst),
        "a close that lost to the deadline was still accepted as the acknowledgement"
    );
    assert!(
        !rig.cursor_path().exists(),
        "the cursor advanced for a batch whose close missed its deadline"
    );
    let first = rig.acked_frames();
    assert_eq!(first.len(), 3, "the collector did get the batch");

    // Nothing was dropped from the backlog: a fresh run resends the same frames, then commits.
    let mut fresh = rig.sink();
    let tick = rig.tick(&mut fresh, &rig.store()).expect("resend");
    assert_eq!(tick.delivered, 3);
    assert_eq!(rig.acked_frames(), first);
    assert!(rig.cursor_path().exists());
}

/// Negative control for the CA-only witness: a client whose root store is WIDENED with the
/// foreign collector's CA accepts that collector, which is exactly what
/// `a_server_certificate_from_another_ca_is_refused...` must be able to see. The shipped
/// `client_config` built from the operator's bundle alone still refuses it.
#[test]
fn a_widened_root_store_is_detected_by_the_ca_only_witness() {
    let rig = Rig::new();
    let foreign = Ca::new("foreign-collector-ca");
    let foreign_fake = FakeSiem::start(&foreign.server(HOST), Options::default());
    let sink_for = |config| {
        TlsSink::new(
            HOST,
            foreign_fake.addr.port(),
            config,
            OutboundPolicy::strict().allow_private(),
            rig.resolver.clone(),
            Timeouts::default(),
        )
    };

    let mut roots = rustls::RootCertStore::empty();
    roots.add(rig.ca.der()).unwrap();
    roots.add(foreign.der()).unwrap();
    let widened = Arc::new(
        rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth(),
    );
    sink_for(widened)
        .deliver(&[dummy_frame()])
        .expect("a widened root store accepts the foreign collector (the control)");
    assert!(matches!(foreign_fake.next_event(), Event::Acked { .. }));

    let only = client_config(rig.ca.pem.as_bytes(), None).unwrap();
    let failure = sink_for(only)
        .deliver(&[dummy_frame()])
        .expect_err("the CA-only config refuses it");
    assert_eq!(failure.code, "siem_sink_tls_refused");
}

/// A tick that fails does not leave a snapshot or a lock: the next tick runs at once.
#[test]
fn the_gap_note_survives_a_sink_failure_in_the_same_tick() {
    let rig = Rig::new();
    seed(&rig.db, 3, "notes");
    let (mut sink, store) = (rig.sink(), rig.store());
    // An unreadable cursor is reset (journaled, noted), then the sink fails: the typed line
    // of the reset must travel with the failure.
    std::fs::write(rig.cursor_path(), b"\0junk").unwrap();
    rig.fake.set_mode(Mode::CloseWithoutNotify);
    let failure = rig
        .tick(&mut sink, &store)
        .expect_err("sink fails after the reset");
    assert_eq!(failure.code(), "siem_sink_no_close_notify");
    assert!(
        failure
            .tick
            .notes
            .iter()
            .any(|note| note.starts_with("siem_cursor_unreadable")),
        "{:?}",
        failure.tick.notes
    );
    assert_eq!(rig.journal.entries().len(), 1);
}

// ── review round 3 ───────────────────────────────────────────────────────────

use std::io::{Cursor as IoCursor, Read, Write};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

use maos_siem::tls_sink::{drain_pending, drive_handshake, CloseStage, StepIo, MAX_DRAIN_READS};
use rustls::pki_types::ServerName;
use rustls::{ClientConnection, ServerConnection};

/// A client and a server joined in memory, handshake complete and every flight delivered.
fn memory_pair(options: &Options) -> (ClientConnection, ServerConnection) {
    let ca = Ca::new("memory-ca");
    let leaf = ca.server(HOST);
    let mut client = ClientConnection::new(
        client_config(ca.pem.as_bytes(), None).unwrap(),
        ServerName::try_from(HOST).unwrap(),
    )
    .unwrap();
    let mut server = ServerConnection::new(FakeSiem::server_config(&leaf, options)).unwrap();
    loop {
        let mut moved = false;
        let mut bytes = Vec::new();
        while client.wants_write() {
            client.write_tls(&mut bytes).unwrap();
        }
        if !bytes.is_empty() {
            moved = true;
            let mut input = IoCursor::new(bytes);
            while (input.position() as usize) < input.get_ref().len() {
                server.read_tls(&mut input).unwrap();
                server.process_new_packets().unwrap();
            }
        }
        let mut bytes = Vec::new();
        while server.wants_write() {
            server.write_tls(&mut bytes).unwrap();
        }
        if !bytes.is_empty() {
            moved = true;
            let mut input = IoCursor::new(bytes);
            while (input.position() as usize) < input.get_ref().len() {
                client.read_tls(&mut input).unwrap();
                client.process_new_packets().unwrap();
            }
        }
        if !moved {
            break;
        }
    }
    assert!(!client.is_handshaking() && !server.is_handshaking());
    (client, server)
}

/// What the server puts on the wire for one application record.
fn data_record(server: &mut ServerConnection) -> Vec<u8> {
    server.writer().write_all(b"x").unwrap();
    let mut out = Vec::new();
    while server.wants_write() {
        server.write_tls(&mut out).unwrap();
    }
    out
}

fn alert_record(server: &mut ServerConnection) -> Vec<u8> {
    server.send_close_notify();
    let mut out = Vec::new();
    while server.wants_write() {
        server.write_tls(&mut out).unwrap();
    }
    out
}

/// A scripted non-blocking source: one queued TLS record per read, then `WouldBlock`.
struct Script(std::collections::VecDeque<Vec<u8>>);

impl Read for Script {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self.0.pop_front() {
            Some(record) => {
                buf[..record.len()].copy_from_slice(&record);
                Ok(record.len())
            }
            None => Err(std::io::ErrorKind::WouldBlock.into()),
        }
    }
}

fn script(server: &mut ServerConnection, data: usize, alert: bool) -> Script {
    let mut records = std::collections::VecDeque::new();
    for _ in 0..data {
        records.push_back(data_record(server));
    }
    if alert {
        records.push_back(alert_record(server));
    }
    Script(records)
}

fn far() -> Instant {
    Instant::now() + Duration::from_secs(3600)
}

/// R3-4: the drain boundary, with a scripted record source (no flood that rustls could refuse
/// first). 63 records then dry => the batch may be closed; 64 records => exhausted, whatever
/// is queued behind them (here: the collector's alert) => NOT acknowledgeable.
#[test]
fn the_drain_proceeds_at_63_records_and_refuses_at_exhaustion_with_an_alert_queued_behind() {
    assert_eq!(MAX_DRAIN_READS, 64);
    for tls12 in [false, true] {
        let options = Options {
            tls12_ecdhe_gcm_only: tls12,
            ..Options::default()
        };
        let (mut client, mut server) = memory_pair(&options);
        let mut source = script(&mut server, 63, false);
        drain_pending(&mut client, &mut source, far(), &Instant::now, &|| false).unwrap_or_else(
            |failure| panic!("63 records then dry proceeds (tls12={tls12}): {failure}"),
        );

        let (mut client, mut server) = memory_pair(&options);
        let mut source = script(&mut server, 64, true);
        let failure = drain_pending(&mut client, &mut source, far(), &Instant::now, &|| false)
            .expect_err("64 records then an alert behind them");
        assert_eq!(failure.code, "siem_sink_drain_exhausted", "tls12={tls12}");
        assert_eq!(
            source.0.len(),
            1,
            "the alert was never read: exhaustion is not success"
        );

        let (mut client, mut server) = memory_pair(&options);
        let mut source = script(&mut server, 64, false);
        let failure = drain_pending(&mut client, &mut source, far(), &Instant::now, &|| false)
            .expect_err("64 records is exhaustion even when the source then runs dry");
        assert_eq!(failure.code, "siem_sink_drain_exhausted");

        let (mut client, mut server) = memory_pair(&options);
        let mut source = script(&mut server, 3, true);
        let failure = drain_pending(&mut client, &mut source, far(), &Instant::now, &|| false)
            .expect_err("an alert within the cap is a close");
        assert_eq!(failure.code, "siem_sink_no_close_notify");
    }
}

/// R3-6: the drain checks the cancel flag and the deadline on EVERY read: a flag raised
/// mid-drain and a clock that passes the deadline mid-drain both stop it before the cap.
#[test]
fn the_drain_checks_cancellation_and_the_deadline_at_every_read() {
    let (mut client, mut server) = memory_pair(&Options::default());
    let mut source = script(&mut server, 40, false);
    let calls = AtomicUsize::new(0);
    let failure = drain_pending(&mut client, &mut source, far(), &Instant::now, &|| {
        calls.fetch_add(1, Ordering::SeqCst) >= 7
    })
    .expect_err("cancelled mid-drain");
    assert_eq!(failure.code, "siem_export_cancelled");
    assert_eq!(
        source.0.len(),
        40 - 7,
        "seven reads happened, then the flag stopped it"
    );

    let (mut client, mut server) = memory_pair(&Options::default());
    let mut source = script(&mut server, 100, false);
    let base = Instant::now();
    let ticks = AtomicU64::new(0);
    let clock = || base + Duration::from_secs(ticks.fetch_add(1, Ordering::SeqCst));
    let failure = drain_pending(
        &mut client,
        &mut source,
        base + Duration::from_secs(5),
        &clock,
        &|| false,
    )
    .expect_err("the deadline passes mid-drain");
    assert_eq!(failure.code, "siem_sink_timeout");
    assert!(
        source.0.len() > 100 - MAX_DRAIN_READS,
        "stopped before the cap"
    );
}

/// A client stream in memory: the server answers in lockstep, `chunk` bytes per read, every
/// read succeeds (none ever times out), and the INJECTED clock advances `step` per read.
struct Lockstep {
    server: ServerConnection,
    outbox: std::collections::VecDeque<u8>,
    chunk: usize,
    clock_ms: Arc<AtomicU64>,
    step_ms: u64,
    reads: usize,
    timeouts: usize,
}

impl Read for Lockstep {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.clock_ms.fetch_add(self.step_ms, Ordering::SeqCst);
        if self.outbox.is_empty() {
            self.timeouts += 1;
            return Err(std::io::ErrorKind::WouldBlock.into());
        }
        self.reads += 1;
        let take = self.chunk.min(buf.len()).min(self.outbox.len());
        for slot in &mut buf[..take] {
            *slot = self.outbox.pop_front().unwrap();
        }
        Ok(take)
    }
}

impl Write for Lockstep {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut input = IoCursor::new(buf);
        while (input.position() as usize) < buf.len() {
            self.server.read_tls(&mut input)?;
            self.server
                .process_new_packets()
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        }
        let mut out = Vec::new();
        while self.server.wants_write() {
            self.server.write_tls(&mut out)?;
        }
        self.outbox.extend(out);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl StepIo for Lockstep {
    fn bound(&mut self, _left: Duration) -> std::io::Result<()> {
        Ok(())
    }
}

fn lockstep() -> (ClientConnection, Lockstep, Arc<AtomicU64>) {
    let ca = Ca::new("lockstep-ca");
    let leaf = ca.server(HOST);
    let client = ClientConnection::new(
        client_config(ca.pem.as_bytes(), None).unwrap(),
        ServerName::try_from(HOST).unwrap(),
    )
    .unwrap();
    let clock = Arc::new(AtomicU64::new(0));
    let io = Lockstep {
        server: ServerConnection::new(FakeSiem::server_config(&leaf, &Options::default())).unwrap(),
        outbox: Default::default(),
        chunk: 1,
        clock_ms: Arc::clone(&clock),
        step_ms: 10,
        reads: 0,
        timeouts: 0,
    };
    (client, io, clock)
}

/// R3-6 (replaces the relay witness): N steps of progress, each read succeeding within its
/// own timeout, whose total exceeds the phase deadline on the INJECTED clock, end in
/// `siem_sink_timeout`. The old whole-handshake `complete_io` loop never consults the clock
/// and lets the same peer finish.
#[test]
fn steady_progress_beyond_the_handshake_deadline_is_a_timeout_on_an_injected_clock() {
    let base = Instant::now();
    let (mut client, mut io, clock) = lockstep();
    let now = {
        let clock = Arc::clone(&clock);
        move || base + Duration::from_millis(clock.load(Ordering::SeqCst))
    };
    let failure = drive_handshake(
        &mut client,
        &mut io,
        Duration::from_millis(100),
        &now,
        &|| false,
    )
    .expect_err("progress beyond the phase deadline is still a timeout");
    assert_eq!(failure.code, "siem_sink_timeout");
    assert!(
        io.reads >= 5,
        "the peer was making progress: {} reads",
        io.reads
    );
    assert_eq!(io.timeouts, 0, "no single read ever timed out");

    // The same peer inside a generous budget completes: the witness is not trivially red.
    let (mut client, mut io, clock) = lockstep();
    let now = {
        let clock = Arc::clone(&clock);
        move || base + Duration::from_millis(clock.load(Ordering::SeqCst))
    };
    drive_handshake(
        &mut client,
        &mut io,
        Duration::from_secs(3600),
        &now,
        &|| false,
    )
    .expect("within the budget the handshake completes");
    assert_eq!(io.timeouts, 0);
}

/// The close_notify record on the wire: 5 header + 2 plaintext + 1 content type + 16 tag in TLS
/// 1.3, 5 + 8 explicit nonce + 2 + 16 tag in TLS 1.2 (AES-128-GCM).
const TLS13_ALERT_LEN: usize = 24;
const TLS12_ALERT_LEN: usize = 31;

/// Waits until the collector's WHOLE close_notify record (`len` bytes of the negotiated
/// version) is readable on `tcp`. EOF with fewer bytes is NOT proof (those bytes were consumed
/// or never sent), so it is `false`. With no TLS 1.3 tickets the alert is the only thing the
/// collector sends after the handshake. Loopback delivery can lag the sender's `write` under
/// CPU load, so a single `peek` proves nothing; this polls until the bytes are there.
fn alert_is_queued(tcp: &std::net::TcpStream, len: usize) -> bool {
    let mut buffer = [0_u8; 256];
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    let original = tcp.read_timeout().expect("read timeout of test connection");
    let queued = loop {
        let Some(remaining) = deadline.checked_duration_since(std::time::Instant::now()) else {
            break false;
        };
        if remaining.is_zero() {
            break false;
        }
        tcp.set_read_timeout(Some(remaining.min(Duration::from_millis(25))))
            .expect("cap the test peek");
        match tcp.peek(&mut buffer) {
            Ok(0) => break false,
            Ok(n) if n >= len => break true,
            Ok(_) => std::thread::yield_now(),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::yield_now();
            }
            Err(error) if error.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => break false,
        }
    };
    tcp.set_read_timeout(original)
        .expect("restore the transport timeout");
    queued
}

/// R3-7: the collector's alert is on the wire BEFORE our pre-close look (the fake proves it
/// has written it; the client proves it can read it), so it is refused, in TLS 1.3 and 1.2.
#[test]
fn an_alert_readable_before_our_pre_close_look_is_refused_in_tls_13_and_12() {
    for tls12 in [false, true] {
        let rig = Rig::with(Options {
            tls12_ecdhe_gcm_only: tls12,
            no_tickets: true,
            ..Options::default()
        });
        rig.fake.set_mode(Mode::CloseWithoutReading);
        // The alert is held until the hook releases it, AFTER the handshake has completed on
        // both sides, so the client's handshake reads can never swallow it (TLS 1.2 too).
        rig.fake.alert_hold.close();
        let (hold, sent) = (rig.fake.alert_hold.clone(), rig.fake.alert_sent.clone());
        let alert_len = if tls12 {
            TLS12_ALERT_LEN
        } else {
            TLS13_ALERT_LEN
        };
        let mut sink = rig.sink().with_close_hook(Arc::new(move |tcp, stage| {
            if stage == CloseStage::BeforeEarlyCheck {
                hold.open();
                assert!(sent.wait_open(), "the collector never sent its alert");
                assert!(
                    alert_is_queued(tcp, alert_len),
                    "the collector's alert never became readable"
                );
            }
        }));
        let failure = sink
            .deliver(&[dummy_frame()])
            .expect_err("a close that is already readable is not an acknowledgement");
        assert_eq!(failure.code, "siem_sink_no_close_notify", "tls12={tls12}");
        match rig.fake.next_event() {
            Event::Unacked { bytes } => assert!(bytes.is_empty(), "the collector read nothing"),
            other => panic!("{other:?}"),
        }
    }
}

/// R3-7, the DOCUMENTED RESIDUAL, precisely: a collector that reads NOTHING and whose alert
/// becomes readable only AFTER our pre-close look (it crosses our close) is accepted as the
/// acknowledgement, in TLS 1.3 and 1.2. What is refused: an alert readable before the look
/// (test above). What is accepted: one that arrives later, whatever the collector did with
/// the batch (RELEASE-HOLDS 23-4.i, D-23-4-16).
#[test]
fn an_alert_that_arrives_after_our_pre_close_look_is_accepted_though_nothing_was_read() {
    for tls12 in [false, true] {
        let rig = Rig::with(Options {
            tls12_ecdhe_gcm_only: tls12,
            no_tickets: true,
            ..Options::default()
        });
        rig.fake.set_mode(Mode::CloseWithoutReading);
        rig.fake.alert_hold.close();
        let (hold, sent) = (rig.fake.alert_hold.clone(), rig.fake.alert_sent.clone());
        let alert_len = if tls12 {
            TLS12_ALERT_LEN
        } else {
            TLS13_ALERT_LEN
        };
        let mut sink = rig.sink().with_close_hook(Arc::new(move |tcp, stage| {
            if stage == CloseStage::AfterEarlyCheck {
                // The look found nothing; only now does the collector's alert leave.
                hold.open();
                assert!(sent.wait_open(), "the collector never sent its alert");
                assert!(
                    alert_is_queued(tcp, alert_len),
                    "the collector's alert never became readable"
                );
            }
        }));
        sink.deliver(&[dummy_frame()]).unwrap_or_else(|failure| {
            panic!("the crossed alert is accepted (tls12={tls12}): {failure}")
        });
        match rig.fake.next_event() {
            Event::Unacked { bytes } => assert!(bytes.is_empty(), "the collector read nothing"),
            other => panic!("{other:?}"),
        }
    }
}

/// R2-8 (a), documented residual: a collector that completes a normal TLS close after OUR
/// close_notify without having kept the batch is indistinguishable from an acknowledging one,
/// so the batch counts as acknowledged (RELEASE-HOLDS 23-4.i, D-23-4-16).
#[test]
fn a_collector_that_closes_after_ours_without_keeping_the_batch_is_acknowledged() {
    let rig = Rig::new();
    rig.fake.set_mode(Mode::DiscardThenAck);
    rig.sink()
        .deliver(&[dummy_frame()])
        .expect("indistinguishable from an acknowledgement: the documented residual");
    match rig.fake.next_event() {
        Event::Acked { bytes, .. } => assert!(bytes.is_empty(), "the collector kept nothing"),
        other => panic!("{other:?}"),
    }
}

// ── review round 4 (AC5) ─────────────────────────────────────────────────────

/// AC5 / D-23-4-17 A: an exactly 1 MiB syslog message is delivered alone. A following
/// message that exceeds the cap after CEF escaping is not sent, and the cursor stays.
#[test]
fn the_singleton_ceiling_is_inclusive_and_an_oversize_frame_stops_the_cursor() {
    let rig = Rig::new();
    seed(&rig.db, 1, "schema");
    raw_insert(&rig.db, 1, "small.before", b"a");
    raw_insert(&rig.db, 2, "huge.row", b"");
    raw_insert(&rig.db, 2, "huge.row", b"");
    raw_insert(&rig.db, 3, "small.after", b"c");
    let base = maos_siem::export_from_tl(
        &rig.db,
        AuditFilter {
            tag: Some("huge.row".to_owned()),
            ..AuditFilter::default()
        },
    )
    .unwrap();
    let overhead = base[0].rfc5424.len() + " externalId=".len() + 32;
    let exact = MAX_BATCH_BYTES - overhead;
    let conn = raw(&rig.db);
    let set_body = |rowid: i64, body: &[u8]| {
        conn.execute(
            "UPDATE transparency_log SET payload_redacted = ?1 WHERE rowid = ?2",
            rusqlite::params![body, rowid],
        )
        .unwrap();
    };
    set_body(3, &vec![b'b'; exact]);
    // One raw space escapes to two bytes: this message is exactly one byte over.
    let mut too_large = vec![b'b'; exact];
    too_large[0] = b' ';
    set_body(4, &too_large);
    drop(conn);

    let (mut sink, store) = (rig.sink(), rig.store());
    let failure = rig.tick(&mut sink, &store).expect_err("oversize frame");
    assert_eq!(failure.code(), "siem_frame_too_large");
    assert_eq!(
        failure.buffered(),
        Some(2),
        "the refused row and the one behind it remain after the cursor"
    );
    assert_eq!((failure.tick.delivered, failure.tick.batches), (3, 2));
    assert_eq!(rig.acked_frames().len(), 2, "the two small rows go first");
    let singleton = rig.acked_frames();
    assert_eq!(singleton.len(), 1, "only the exact-ceiling frame goes next");
    assert_eq!(singleton[0].len(), MAX_BATCH_BYTES);
    let cursor = std::fs::read(store.path()).unwrap();
    let failure = rig
        .tick(&mut sink, &store)
        .expect_err("frame still blocked");
    assert_eq!(failure.code(), "siem_frame_too_large");
    assert_eq!(
        failure.buffered(),
        Some(2),
        "the refused cursor did not advance"
    );
    assert_eq!((failure.tick.delivered, failure.tick.batches), (0, 0));
    assert_eq!(std::fs::read(store.path()).unwrap(), cursor);
    assert!(
        rig.fake.drain().is_empty(),
        "nothing was sent past the ceiling"
    );
}

/// AC5: the CONNECT phase is bounded by its own budget: an exhausted budget is a typed timeout
/// and no connection is attempted (D-35.3-05 B: observed at the collector, not at a connector).
/// The nonzero-budget bound is proved against a saturated accept queue by
/// `the_production_connect_deadline_ends_a_connect_that_never_completes`.
#[test]
fn the_connect_phase_has_its_own_bound() {
    let rig = Rig::new();
    let sink = |connect: Duration| {
        TlsSink::new(
            HOST,
            rig.fake.addr.port(),
            client_config(rig.ca.pem.as_bytes(), None).unwrap(),
            OutboundPolicy::strict().allow_private(),
            rig.resolver.clone(),
            Timeouts {
                connect,
                ..Timeouts::default()
            },
        )
    };
    let reached = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&reached);
    let failure = sink(Duration::ZERO)
        .with_close_hook(Arc::new(move |_, stage| {
            if stage == CloseStage::BeforeHandshake {
                counter.fetch_add(1, Ordering::SeqCst);
            }
        }))
        .deliver(&[dummy_frame()])
        .expect_err("no connect budget");
    assert_eq!(failure.code, "siem_sink_timeout");
    assert_eq!(reached.load(Ordering::SeqCst), 0, "no socket was opened");
    assert!(rig.fake.drain().is_empty(), "nothing connected");
}

/// AC5: the WRITE phase is bounded: a collector that completes the handshake and then stops
/// reading (a full window) turns a large batch into `siem_sink_timeout`; the cursor stays.
#[test]
fn a_collector_that_stops_reading_turns_the_write_phase_into_a_timeout() {
    let rig = Rig::with_collector(|leaf| {
        let listener = loopback_listener(8, Some(16 * 1024));
        FakeSiem::start_on(listener, leaf, Options::default())
    });
    seed(&rig.db, 1, "schema");
    // A legal-sized row deliberately exceeds the tuned socket windows.
    raw(&rig.db)
        .execute("DELETE FROM transparency_log", [])
        .unwrap();
    raw_insert(&rig.db, 1, "large.row", &vec![b'x'; 900 * 1024]);
    rig.fake.set_mode(Mode::StopReading);
    rig.fake.alert_hold.close();
    let sink = TlsSink::new(
        HOST,
        rig.fake.addr.port(),
        client_config(rig.ca.pem.as_bytes(), None).unwrap(),
        OutboundPolicy::strict().allow_private(),
        rig.resolver.clone(),
        Timeouts {
            // Generous: the proof is the OBSERVED blocked write, not elapsed time.
            write: Duration::from_secs(2),
            ..Timeouts::default()
        },
    );
    let blocked = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = Arc::clone(&blocked);
    let mut sink = sink.with_close_hook(Arc::new(move |tcp, stage| {
        // The post-connect hook (D-35.3-05 B): shrink the send window before any byte is written.
        if stage == CloseStage::BeforeHandshake {
            socket2::SockRef::from(tcp)
                .set_send_buffer_size(16 * 1024)
                .unwrap();
        }
        if stage == CloseStage::WriteBlocked {
            seen.store(true, Ordering::SeqCst);
        }
    }));
    let store = rig.store();
    // Through the EXPORTER: nothing is acknowledged (the collector never reads), so the cursor
    // must not exist afterwards.
    let failure = rig.tick(&mut sink, &store).expect_err("the write blocks");
    assert_eq!(failure.code(), "siem_sink_timeout");
    assert!(
        blocked.load(Ordering::SeqCst),
        "the timeout came from a socket write that was observed BLOCKED"
    );
    assert!(!rig.cursor_path().exists(), "the cursor stayed");
    assert_eq!(failure.buffered(), Some(1));
    // The collector signalled that the handshake COMPLETED and that it stopped reading.
    assert!(
        matches!(rig.fake.next_event(), Event::Held),
        "handshake done, reads stopped"
    );
    drop(sink);
    rig.fake.alert_hold.open();
    assert!(matches!(rig.fake.next_event(), Event::Unacked { .. }));
}

fn loopback_listener(backlog: i32, recv_buffer: Option<usize>) -> std::net::TcpListener {
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
    if let Some(bytes) = recv_buffer {
        socket.set_recv_buffer_size(bytes).unwrap();
    }
    let addr = "127.0.0.1:0".parse::<std::net::SocketAddr>().unwrap();
    socket.bind(&addr.into()).unwrap();
    socket.listen(backlog).unwrap();
    socket.into()
}

/// AC5, the PRODUCTION connect deadline (no seam): against a listener whose
/// accept queue is full, the kernel drops our SYN and a plain `connect` hangs for minutes. The
/// sink's own `connect_timeout` ends it with `siem_sink_timeout`. Linux only (the saturation
/// behaviour is the kernel's): the test does not exist elsewhere, and on Linux a host that
/// cannot saturate the queue FAILS the test (missing evidence is a failure, never a green
/// skip). The delivery runs on its own thread under an outer deadline: a connect that is not
/// bounded by the sink FAILS the test at that deadline instead of hanging for the SYN retries.
#[cfg(target_os = "linux")]
#[test]
fn the_production_connect_deadline_ends_a_connect_that_never_completes() {
    let listener = loopback_listener(1, None);
    let addr = listener.local_addr().unwrap();
    let mut held = Vec::new();
    let setup_deadline = Instant::now() + Duration::from_secs(5);
    let mut consecutive = 0;
    while let Some(left) = setup_deadline.checked_duration_since(Instant::now()) {
        if left.is_zero() {
            break;
        }
        match std::net::TcpStream::connect_timeout(&addr, left.min(Duration::from_millis(250))) {
            Ok(stream) => {
                consecutive = 0;
                held.push(stream);
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) =>
            {
                consecutive += 1;
                if consecutive == 3 {
                    break;
                }
            }
            Err(error) => panic!("the saturation probe failed: {error}"),
        }
    }
    assert!(
        !held.is_empty() && consecutive == 3,
        "accept queue not saturated"
    );
    let rig = Rig::new();
    let timeouts = Timeouts::default();
    assert_eq!(timeouts.connect, Duration::from_secs(5));
    let handshake = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let entered = Arc::clone(&handshake);
    let mut sink = TlsSink::new(
        HOST,
        addr.port(),
        client_config(rig.ca.pem.as_bytes(), None).unwrap(),
        OutboundPolicy::strict().allow_private(),
        rig.resolver.clone(),
        timeouts,
    )
    .with_close_hook(Arc::new(move |_, stage| {
        if stage == CloseStage::BeforeHandshake {
            entered.store(true, Ordering::SeqCst);
        }
    }));
    let (done, finished) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        let began = Instant::now();
        let outcome = sink.deliver(&[dummy_frame()]);
        let _ = done.send((began.elapsed(), outcome));
    });
    // Allow scheduling slack, not an entire handshake or an oversized connect budget.
    let outer = Duration::from_secs(7);
    let outcome = finished.recv_timeout(outer);
    drop(listener);
    drop(held);
    assert!(
        !handshake.load(Ordering::SeqCst),
        "the production TCP attempt connected and reached the TLS handshake"
    );
    let (elapsed, result) =
        outcome.expect("the production connect was NOT bounded by the connect budget");
    assert!(
        elapsed <= outer,
        "connect took {elapsed:?}, budget {outer:?}"
    );
    let failure = result.expect_err("the connect never completes");
    worker.join().unwrap();
    assert_eq!(failure.code, "siem_sink_timeout");
}

/// AC1c (offline witness): the sink's root store holds EXACTLY the anchors of the configured
/// bundle, so system or bundled (webpki) roots added to it would change the count. The
/// positive control (`a_widened_root_store_is_detected_by_the_ca_only_witness`) shows a widened
/// store verifies a server the bundle does not name; this one pins the store's contents.
#[test]
fn the_root_store_holds_exactly_the_anchors_of_the_configured_bundle() {
    let one = Ca::new("anchor-one");
    let two = Ca::new("anchor-two");
    // The store handed to the VERIFIER of the built configuration (client_config_pinned returns
    // the same immutable Arc the verifier was built from), for one and for two anchors.
    let (_, roots) = client_config_pinned(one.pem.as_bytes(), None).unwrap();
    assert_eq!(roots.roots.len(), 1);
    let both = format!("{}{}", one.pem, two.pem);
    let (_, roots) = client_config_pinned(both.as_bytes(), None).unwrap();
    assert_eq!(
        roots.roots.len(),
        2,
        "exactly the two anchors, nothing added"
    );
}

// ── review round 8 (Y4) ──────────────────────────────────────────────────────

/// A connected loopback pair whose server side never reads (held until dropped).
fn silent_peer() -> (std::net::TcpStream, std::net::TcpStream) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (server, _) = listener.accept().unwrap();
    (client, server)
}

fn fresh_client_connection() -> (Rig, ClientConnection) {
    let rig = Rig::new();
    let config = client_config(rig.ca.pem.as_bytes(), None).unwrap();
    let tls = ClientConnection::new(config, ServerName::try_from(HOST).unwrap()).unwrap();
    assert!(tls.wants_write(), "the ClientHello is owed to the socket");
    (rig, tls)
}

/// Y4: a write deadline that is already over BEFORE any socket write was attempted, against a
/// socket that accepts bytes, is a timeout and NOT a blocked write: the collector is not
/// shown to be backpressuring anything.
#[test]
fn an_expired_write_deadline_alone_is_not_reported_as_a_blocked_write() {
    let (mut tcp, _server) = silent_peer();
    let (_rig, mut tls) = fresh_client_connection();
    let blocked = std::sync::atomic::AtomicBool::new(false);
    let failure = maos_siem::tls_sink::flush(&mut tls, &mut tcp, Instant::now(), &|_| {
        blocked.store(true, Ordering::SeqCst);
    })
    .expect_err("the deadline is over");
    assert_eq!(failure.code, "siem_sink_timeout");
    assert!(
        !blocked.load(Ordering::SeqCst),
        "no socket write blocked: nothing may be reported as backpressure"
    );
}

/// Y4: even against a socket whose send buffer is already full, a deadline that is over before
/// the write is a timeout with NO write started and nothing reported as backpressure.
#[test]
fn an_expired_write_deadline_over_a_full_socket_starts_no_write_and_reports_no_block() {
    let (mut tcp, _server) = silent_peer();
    fill_send_buffer(&mut tcp);
    let (_rig, mut tls) = fresh_client_connection();
    let blocked = std::sync::atomic::AtomicBool::new(false);
    let failure = maos_siem::tls_sink::flush(&mut tls, &mut tcp, Instant::now(), &|_| {
        blocked.store(true, Ordering::SeqCst);
    })
    .expect_err("the deadline is over");
    assert_eq!(failure.code, "siem_sink_timeout");
    assert!(
        !blocked.load(Ordering::SeqCst),
        "no write started after the deadline: nothing is backpressure"
    );
}

fn fill_send_buffer(tcp: &mut std::net::TcpStream) {
    tcp.set_nonblocking(true).unwrap();
    let chunk = [0_u8; 65_536];
    loop {
        match Write::write(tcp, &chunk) {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(error) => panic!("filling the send buffer: {error}"),
        }
    }
    tcp.set_nonblocking(false).unwrap();
}

/// Y7: the fixture's teardown ABORTS a held acknowledgement; it never releases it as one. (A
/// gate that times out or aborts yields `GateTimedOut` / `Aborted`, never `Acked` or
/// `Unacked`, so no test can accept a released ack by accident.)
#[test]
fn tearing_the_fixture_down_never_releases_a_held_acknowledgement() {
    let rig = Rig::with(Options {
        hold_ack: true,
        ..Options::default()
    });
    seed(&rig.db, 1, "abort");
    let mut sink = TlsSink::new(
        HOST,
        rig.fake.addr.port(),
        client_config(rig.ca.pem.as_bytes(), None).unwrap(),
        OutboundPolicy::strict().allow_private(),
        rig.resolver.clone(),
        Timeouts {
            close: Duration::from_millis(300),
            ..Timeouts::default()
        },
    );
    let store = rig.store();
    let failure = rig.tick(&mut sink, &store).expect_err("the ack is held");
    assert_eq!(failure.code(), "siem_sink_no_close_notify");
    rig.fake.ack_gate.abort();
    assert!(
        matches!(rig.fake.next_event(), Event::Aborted),
        "an aborted gate must not release the held acknowledgement"
    );
}
