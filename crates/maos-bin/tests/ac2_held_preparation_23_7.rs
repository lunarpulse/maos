#![cfg(all(feature = "network", target_os = "linux"))]
#![forbid(unsafe_code)]

//! Story 23.7 (revision 3 §1.2–1.3, AC2(e)) — a HELD preparation does not hold the manifest, and
//! a publication prepared for a superseded declaration never lands.
//!
//! The production `LocalLeafReconciler` runs against a bound production `CohortManifestState`
//! and a real `TcpA2ATransport` bound to that state's admission authority. The only thing the
//! test chooses is a production input: the configured certificate path is a named pipe, so the
//! reconciler's off-lock preparation (`prepare_identity_from_pem`, a blocking file read) stops
//! inside the read until the test writes the PEM. A non-blocking open of the pipe's write end
//! succeeds only while a reader is inside that preparation, which is the deterministic signal
//! that the preparation is in flight; nothing is slept to establish it.
//!
//! While the preparation is held the test (a) reads the manifest and its declaration and
//! (b) applies a newer signed reissue that moves the declaration again. Both run under a bounded
//! deadline: a preparation that held the manifest guard would never return. After the release
//! the stale preparation must end in a typed `Refused` (the instance moved) with the old leaf
//! still serving, and fresh material for the NEW declaration publishes. No timer is ever
//! scheduled: publication runs in the reconciler task, never in a closer callback.
//!
//! Bugs this fails: preparation performed under the manifest guard (the reads/apply time out);
//! the guard not rechecking the declaration instance (the stale leaf would publish); publication
//! reachable from a closer (the timer would have a scheduled callback).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ed25519_dalek::SigningKey;
use maos_a2a_core::tofu::{DurableManifest, ManifestWriteError, PinPersistence, PinRecord};
use maos_a2a_core::{HandshakeRetryPolicy, PeerCertFingerprint, PeerId};
use maos_a2a_tcp::{
    PreparedIdentity, SanPolicy, TcpA2AConfig, TcpA2ATransport, TcpTimeouts, TransportOptions,
};
use maos_bin::cert_rotation::{LocalLeafReconciler, ReconcileOutcome};
use maos_cohort::{
    BootPolicy, CohortAuthority, CohortManifest, CohortManifestState, CohortMember, ConsentMatrix,
    ConsentTuple, InMemoryApplyAuditSink, InMemoryCohortAuditSink, ManifestPhase,
    ManifestSignature, PinnedAuthorityKeys, ReissueOutcome, RotationGraceTimer, COHORT_SCHEMA_V1,
    RESERVED_INTENT_HALT_RECEIPT, RESERVED_INTENT_REISSUE,
};
use maos_spirit_abi::identity::HostId;

const HOST: &str = "host-a";
/// A deadline for a bounded wait, never an assertion about elapsed time.
const WAIT: Duration = Duration::from_secs(30);

struct Minted {
    cert_pem: String,
    key_pem: String,
    fingerprint: PeerCertFingerprint,
}

fn mint() -> Minted {
    let key = rcgen::KeyPair::generate().expect("rcgen keypair");
    let params =
        rcgen::CertificateParams::new(vec!["127.0.0.1".to_string()]).expect("rcgen params");
    let cert = params.self_signed(&key).expect("rcgen self-signed");
    Minted {
        fingerprint: PeerCertFingerprint::from_cert_der(cert.der().as_ref()),
        cert_pem: cert.pem(),
        key_pem: key.serialize_pem(),
    }
}

fn signed(version: u64, signer: &SigningKey, declared: &PeerCertFingerprint) -> String {
    let tuple = |intent: &str| ConsentTuple {
        peer: HOST.into(),
        role: "worker".into(),
        intent: intent.into(),
    };
    let manifest = CohortManifest {
        schema_version: COHORT_SCHEMA_V1,
        cohort_id: "story-23-7-held-preparation".into(),
        version,
        authority: CohortAuthority {
            threshold: 1,
            keys: vec![hex::encode(signer.verifying_key().to_bytes())],
        },
        members: vec![CohortMember {
            host_id: HOST.into(),
            fingerprint: declared.wire(),
            roles: vec!["worker".into()],
            team: None,
        }],
        consent: ConsentMatrix {
            send: vec![tuple("readonly")],
            accept: vec![tuple("readonly")],
        },
        reserved_intents: vec![
            RESERVED_INTENT_REISSUE.into(),
            RESERVED_INTENT_HALT_RECEIPT.into(),
        ],
        t_stale_secs: 30,
        teams: None,
        signature: ManifestSignature { sig: String::new() },
        cross_team_consent: Vec::new(),
    }
    .signed_with(signer);
    toml::to_string(&manifest).expect("manifest serializes")
}

/// A durable pin port recording only complete manifest images (no failure injection).
#[derive(Default)]
struct FloorPort {
    floor: Mutex<Option<DurableManifest>>,
}

impl PinPersistence for FloorPort {
    fn load(&self) -> Vec<PinRecord> {
        Vec::new()
    }
    fn store(&self, _records: &[PinRecord]) -> Result<(), String> {
        Ok(())
    }
    fn fence(&self) -> Result<(), String> {
        Ok(())
    }
    fn load_manifest(&self) -> Option<DurableManifest> {
        self.floor.lock().unwrap().clone()
    }
    fn commit_manifest_image(
        &self,
        _records: &[PinRecord],
        next: &DurableManifest,
        _covers: u64,
    ) -> Result<(), ManifestWriteError> {
        *self.floor.lock().unwrap() = Some(next.clone());
        Ok(())
    }
    fn records_promotion_marker(&self) -> bool {
        true
    }
}

/// Counts every closer the production state would schedule. The scene has no peer, so any
/// scheduled callback would have to come from the publication path itself.
#[derive(Default)]
struct CountingTimer {
    scheduled: AtomicUsize,
}

impl RotationGraceTimer for CountingTimer {
    fn schedule(&self, _grace: Duration, _on_expiry: Box<dyn FnOnce() + Send>) {
        self.scheduled.fetch_add(1, Ordering::SeqCst);
    }
}

fn install_regular(cert: &Path, key: &Path, material: &Minted) {
    std::fs::write(key, &material.key_pem).expect("write key");
    std::fs::write(cert, &material.cert_pem).expect("write cert");
}

/// Open the pipe's write end without blocking. It succeeds only while a reader holds the pipe
/// open, i.e. while the reconciler's preparation is inside its blocking read.
fn open_writer_when_a_reader_is_waiting(path: &Path) -> std::fs::File {
    use std::os::unix::fs::OpenOptionsExt;
    // Linux values: O_NONBLOCK = 0o4000, ENXIO = 6 (no reader yet).
    const O_NONBLOCK: i32 = 0o4000;
    const ENXIO: i32 = 6;
    let deadline = Instant::now() + WAIT;
    loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(O_NONBLOCK)
            .open(path)
        {
            Ok(file) => return file,
            Err(error) if error.raw_os_error() == Some(ENXIO) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => panic!("the preparation never reached the held read: {error}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_preparation_leaves_the_manifest_live_and_a_stale_one_never_publishes() {
    let dir = tempfile::Builder::new()
        .prefix("maos-23-7-held-")
        .tempdir()
        .expect("scratch dir");
    let cert_path: PathBuf = dir.path().join("own.cert.pem");
    let key_path: PathBuf = dir.path().join("own.key.pem");
    let (old, first, second) = (mint(), mint(), mint());
    install_regular(&cert_path, &key_path, &old);

    // The production state: bound, then the transport bound to ITS authority, then rotation.
    let signer = SigningKey::from_bytes(&[0x23; 32]);
    let state = Arc::new(
        CohortManifestState::load(
            HostId(HOST.into()),
            &signed(1, &signer, &old.fingerprint),
            PinnedAuthorityKeys::from_keys(vec![signer.verifying_key()]).expect("authority pin"),
            Arc::new(InMemoryCohortAuditSink::default()) as Arc<dyn maos_cohort::CohortAuditSink>,
        )
        .expect("v1 loads"),
    );
    state
        .install_apply_audit(Arc::new(InMemoryApplyAuditSink::default()))
        .expect("apply sink installs once");
    let tcp: TcpA2AConfig = toml::from_str(&format!(
        "listen_addr = '127.0.0.1:0'\nown_cert_chain = '{}'\nown_private_key = '{}'\nhandshake_timeout = 5\npeer_pins = []\n",
        cert_path.display(),
        key_path.display()
    ))
    .expect("transport config");
    let boot = PreparedIdentity::from_pem_files(&cert_path, &key_path).expect("boot identity");
    let transport = Arc::new(
        TcpA2ATransport::bind_with_options(
            tcp.clone(),
            Vec::new(),
            7001,
            TcpTimeouts::production(Duration::from_secs(5)),
            HandshakeRetryPolicy::default(),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(Arc::new(FloorPort::default()) as Arc<dyn PinPersistence>),
            TransportOptions {
                boot_identity: Some(boot),
                authority: Some(state.authority()),
                local_peer_id: Some(PeerId::new(HOST)),
                ..TransportOptions::default()
            },
        )
        .await
        .map(|transport| {
            transport.with_outbound(maos_domain::outbound::fixture::private_stream_policy())
        })
        .expect("the authority-bound transport binds"),
    );
    let timer = Arc::new(CountingTimer::default());
    state
        .install_cert_rotation(
            transport.pins(),
            transport.core(),
            Arc::clone(&timer) as Arc<dyn RotationGraceTimer>,
            Duration::from_secs(5),
        )
        .expect("rotation installs");
    assert_eq!(
        state.boot_admit(BootPolicy::Fresh).expect("fresh boot"),
        ManifestPhase::Ready
    );
    assert_eq!(
        state.local_declaration(),
        None,
        "boot constructs the declared leaf"
    );

    let reconciler = Arc::new(LocalLeafReconciler::new(
        Arc::clone(&state),
        Arc::clone(&transport),
        &tcp,
        SanPolicy::default(),
    ));
    let cancel = tokio_util::sync::CancellationToken::new();
    let task = tokio::spawn(Arc::clone(&reconciler).run(cancel.clone()));

    // v2 moves the declaration to `first`. The key is `first`'s; the certificate path becomes a
    // pipe, so the reconciler's preparation will block reading it.
    assert_eq!(
        state
            .apply_reissue(&signed(2, &signer, &first.fingerprint))
            .expect("v2 applies"),
        ReissueOutcome::Applied { version: 2 }
    );
    let held_declaration = state.local_declaration().expect("declared != serving");
    assert_eq!(held_declaration.fingerprint, first.fingerprint);
    std::fs::remove_file(&cert_path).expect("remove the installed certificate");
    let made = std::process::Command::new("mkfifo")
        .arg(&cert_path)
        .status()
        .expect("mkfifo runs");
    assert!(made.success(), "mkfifo created the pipe");
    std::fs::write(&key_path, &first.key_pem).expect("write the matching key");
    reconciler.observe_declaration();

    let fifo = cert_path.clone();
    let mut writer =
        tokio::task::spawn_blocking(move || open_writer_when_a_reader_is_waiting(&fifo))
            .await
            .expect("join the writer wait");

    // HELD: the preparation is inside its blocking read. The manifest is readable and a newer
    // signed reissue applies, both under a bounded deadline.
    let reads = {
        let state = Arc::clone(&state);
        tokio::time::timeout(
            WAIT,
            tokio::task::spawn_blocking(move || {
                (
                    state.version().expect("version"),
                    state.local_declaration(),
                    state.confirmation_interval().expect("interval"),
                    state.phase(),
                )
            }),
        )
        .await
        .expect("a held preparation must not hold the manifest: the read returned")
        .expect("join the reads")
    };
    assert_eq!(reads.0, 2);
    assert_eq!(reads.1, Some(held_declaration.clone()));
    assert_eq!(reads.3, ManifestPhase::Ready);
    let applied = {
        let state = Arc::clone(&state);
        let v3 = signed(3, &signer, &second.fingerprint);
        tokio::time::timeout(
            WAIT,
            tokio::task::spawn_blocking(move || state.apply_reissue(&v3)),
        )
        .await
        .expect("a held preparation must not hold the manifest: the reissue applied")
        .expect("join the apply")
        .expect("v3 applies")
    };
    assert_eq!(applied, ReissueOutcome::Applied { version: 3 });
    let moved = state.local_declaration().expect("declared != serving");
    assert_eq!(moved.fingerprint, second.fingerprint);
    assert_ne!(moved.instance, held_declaration.instance);
    assert_eq!(
        reconciler.last_outcome(),
        ReconcileOutcome::Idle,
        "the held pass has not ended"
    );

    // RELEASE: the stale preparation completes with `first`'s certificate, now superseded.
    writer
        .write_all(first.cert_pem.as_bytes())
        .expect("deliver the certificate");
    drop(writer);
    let deadline = Instant::now() + WAIT;
    let stale = loop {
        match reconciler.last_outcome() {
            ReconcileOutcome::Idle => {
                assert!(Instant::now() < deadline, "the stale pass never ended");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            other => break other,
        }
    };
    match stale {
        ReconcileOutcome::Refused { instance, detail } => {
            assert_eq!(instance, held_declaration.instance);
            assert!(
                detail.contains("declaration instance changed"),
                "typed reason: {detail}"
            );
        }
        other => panic!("a superseded preparation must be refused, not {other:?}"),
    }
    assert_eq!(
        transport
            .current_identity()
            .expect("cell")
            .leaf_fingerprint(),
        &old.fingerprint,
        "the stale preparation published nothing"
    );

    // FRESH material for the NEW declaration publishes against the fresh instance.
    std::fs::remove_file(&cert_path).expect("remove the pipe");
    install_regular(&cert_path, &key_path, &second);
    reconciler.observe_declaration();
    let deadline = Instant::now() + WAIT;
    loop {
        if reconciler.last_outcome()
            == (ReconcileOutcome::Published {
                instance: moved.instance,
            })
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the fresh declaration never published: {:?}",
            reconciler.last_outcome()
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        transport
            .current_identity()
            .expect("cell")
            .leaf_fingerprint(),
        &second.fingerprint
    );
    assert_eq!(state.local_declaration(), None, "served == declared");
    assert_eq!(
        timer.scheduled.load(Ordering::SeqCst),
        0,
        "no closer was scheduled: publication runs in the reconciler, never in a timer callback"
    );
    cancel.cancel();
    task.await.expect("the reconciler task ends");
}
