#![cfg(all(feature = "network", unix))]
#![forbid(unsafe_code)]

//! Story 23-7 / AC7 — the boot admission of the durable floor over the REAL pin file
//! (`FilePinStore`), with the boot policy derived from the file exactly as the daemon's
//! composition root does (`main.rs`: `Absent → Fresh`, `V1 → Upgrade`, `V2 → Normal`).
//!
//! A daemon process cannot be made to fail only the floor write by file permissions: transport
//! bind rewrites the pin file first, so a permission fault would refuse startup one step
//! earlier for a different reason. This test therefore performs the same steps the daemon does
//! (open the file, read its backing, restore pins, flush, install the apply sink and rotation,
//! `boot_admit`), and injects the fault at the one write the story requires: the floor image.
//! "Process" boundaries are drops: the next `start` sees only what is on disk.

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use ed25519_dalek::SigningKey;
use maos_a2a_core::tofu::PinPersistence;
use maos_a2a_core::{
    A2APeerConfig, A2ARouterCore, InMemoryTofuPinStore, PeerCertFingerprint, PeerId, TofuPinStore,
};
use maos_cohort::{
    BootPolicy, CohortApplyAuditSink, CohortAuditSink, CohortAuthority, CohortError,
    CohortManifest, CohortManifestState, CohortMember, ConsentMatrix, ConsentTuple,
    InMemoryApplyAuditSink, InMemoryCohortAuditSink, ManifestPhase, ManifestSignature,
    PinnedAuthorityKeys, RotationGraceTimer, COHORT_SCHEMA_V1, RESERVED_INTENT_HALT_RECEIPT,
    RESERVED_INTENT_REISSUE,
};
use maos_persistence::{FilePinStore, PinBacking};
use maos_spirit_abi::identity::HostId;

const LOCAL: &str = "host-a";
const PEER: &str = "host-b";

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = std::task::Waker::noop();
    let mut context = Context::from_waker(waker);
    let mut future = Box::pin(future);
    match future.as_mut().poll(&mut context) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("in-memory pin-store futures never pend"),
    }
}

fn fingerprint(seed: u8) -> PeerCertFingerprint {
    PeerCertFingerprint::parse(&format!("sha256:{}", format!("{seed:02x}").repeat(32)))
        .expect("fixture fingerprint")
}

fn authority() -> SigningKey {
    SigningKey::from_bytes(&[7_u8; 32])
}

fn manifest(version: u64) -> String {
    let members = [(LOCAL, fingerprint(0xf0)), (PEER, fingerprint(0xb1))];
    let tuples = || -> Vec<ConsentTuple> {
        members
            .iter()
            .map(|(host, _)| ConsentTuple {
                peer: (*host).into(),
                role: "worker".into(),
                intent: "readonly".into(),
            })
            .collect()
    };
    let signed = CohortManifest {
        schema_version: COHORT_SCHEMA_V1,
        cohort_id: "story-23-7".into(),
        version,
        authority: CohortAuthority {
            threshold: 1,
            keys: vec![hex::encode(authority().verifying_key().to_bytes())],
        },
        members: members
            .iter()
            .map(|(host, fp)| CohortMember {
                host_id: (*host).into(),
                fingerprint: fp.wire(),
                roles: vec!["worker".into()],
                team: None,
            })
            .collect(),
        consent: ConsentMatrix {
            send: tuples(),
            accept: tuples(),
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
    .signed_with(&authority());
    toml::to_string(&signed).expect("manifest serializes")
}

struct NoTimer;

impl RotationGraceTimer for NoTimer {
    fn schedule(&self, _grace: Duration, _on_expiry: Box<dyn FnOnce() + Send>) {}
}

struct Process {
    state: Arc<CohortManifestState>,
    pins: Arc<InMemoryTofuPinStore>,
    backing: PinBacking,
}

/// The daemon's boot-time mapping from the actual backing file to the boot policy.
fn policy(backing: PinBacking) -> BootPolicy {
    match backing {
        PinBacking::Absent => BootPolicy::Fresh,
        PinBacking::V1 => BootPolicy::Upgrade,
        PinBacking::V2 => BootPolicy::Normal,
    }
}

/// One process start over `path`, stopping just before `boot_admit`.
fn start(path: &Path) -> Process {
    let store = Arc::new(FilePinStore::open(path).expect("open the pin file"));
    let backing = store.backing();
    let port: Arc<dyn PinPersistence> = store;
    let pins = Arc::new(InMemoryTofuPinStore::new().with_persistence(Arc::clone(&port)));
    let stored = port.load();
    if stored.is_empty() {
        block_on(pins.pin_first_contact(
            &PeerId::new(PEER),
            &fingerprint(0xb1),
            &fingerprint(0xb1),
            11,
        ))
        .expect("first-contact pin");
    } else {
        for record in stored {
            pins.restore(record).expect("restored pin");
        }
    }
    // Transport bind rewrites the file before boot admission.
    pins.flush().expect("bind-time flush");

    let state = Arc::new(
        CohortManifestState::load(
            HostId(LOCAL.into()),
            &manifest(1),
            PinnedAuthorityKeys::from_keys(vec![authority().verifying_key()])
                .expect("pinned authority"),
            Arc::new(InMemoryCohortAuditSink::default()) as Arc<dyn CohortAuditSink>,
        )
        .expect("signed manifest loads"),
    );
    let tofu: Arc<dyn TofuPinStore> = pins.clone();
    let core = Arc::new(
        A2ARouterCore::try_new(
            vec![A2APeerConfig {
                peer_id: PeerId::new(PEER),
                endpoint: format!("tls://{PEER}:7443"),
                cert_fingerprint: fingerprint(0xb1),
                profile: maos_a2a_core::A2AProfile::CrossHost,
                allowlists: maos_a2a_core::ConsentAllowlists {
                    send_allowlist: Vec::new(),
                    accept_allowlist: Vec::new(),
                },
                partition_timeout_secs: 30,
                consent_ttl_secs: 300,
            }],
            tofu,
        )
        .expect("peer config")
        .with_local_leaf_fingerprint(fingerprint(0xe0)),
    );
    state
        .install_apply_audit(
            Arc::new(InMemoryApplyAuditSink::default()) as Arc<dyn CohortApplyAuditSink>
        )
        .expect("apply sink installs once");
    state
        .install_cert_rotation(
            Arc::clone(&pins),
            core,
            Arc::new(NoTimer),
            Duration::from_secs(5),
        )
        .expect("rotation installs");
    Process {
        state,
        pins,
        backing,
    }
}

fn lock_len(path: &Path) -> u64 {
    let mut name = path.file_name().unwrap().to_os_string();
    name.push(".lock");
    fs::metadata(path.with_file_name(name)).unwrap().len()
}

fn on_disk_version(path: &Path) -> u64 {
    let body: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    body["version"].as_u64().unwrap()
}

/// Runs `attempt` with `dir` unwritable. `None` on a privileged runner, where permissions
/// cannot inject the failure (the same skip the 21-3 pin-file tests use).
fn with_unwritable_directory<T>(dir: &Path, attempt: impl FnOnce() -> T) -> Option<T> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o500)).unwrap();
    let writable_anyway = fs::File::create(dir.join("probe")).is_ok();
    let outcome = attempt();
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    (!writable_anyway).then_some(outcome)
}

// Fails if `boot_admit` reports Ready (or anything but `Err`) when the REQUIRED floor image
// could not be written to the real pin file, if the failed attempt leaves a torn file or a
// fence behind, or if the boot policy stops following the file (Absent → Fresh, then a v1
// image → Upgrade, then the v2 image → Normal, each of which must install or verify the
// same exact floor).
#[test]
fn a_failed_required_floor_write_on_the_real_pin_file_refuses_startup_then_every_policy_boots() {
    let dir = tempfile::tempdir().unwrap();
    let path: PathBuf = dir.path().join("a2a-pins-test.json");

    // Process 1: no pin file, so Fresh; the floor write fails.
    let first = start(&path);
    assert_eq!(first.backing, PinBacking::Absent);
    assert_eq!(policy(first.backing), BootPolicy::Fresh);
    let v1_image = fs::read(&path).expect("the bind-time flush wrote the pins");
    let Some(result) =
        with_unwritable_directory(dir.path(), || first.state.boot_admit(policy(first.backing)))
    else {
        return; // privileged runner
    };
    assert!(
        matches!(result, Err(CohortError::EManifestFloorNotDurable(_))),
        "{result:?}"
    );
    assert_eq!(first.state.phase(), ManifestPhase::Booting);
    assert_eq!(first.pins.durable_manifest(), None);
    assert_eq!(
        fs::read(&path).unwrap(),
        v1_image,
        "no torn or advanced image"
    );
    assert_eq!(lock_len(&path), 0, "the attempt's own pre-fence is dropped");
    drop(first);

    // Process 2: the file is a version-1 image, so Upgrade installs the floor.
    let second = start(&path);
    assert_eq!(second.backing, PinBacking::V1);
    assert_eq!(policy(second.backing), BootPolicy::Upgrade);
    assert_eq!(
        second.state.boot_admit(policy(second.backing)).unwrap(),
        ManifestPhase::Ready
    );
    let floor = second
        .pins
        .durable_manifest()
        .expect("the floor is installed");
    assert_eq!(floor.floor.version, 1);
    assert_eq!(
        on_disk_version(&path),
        2,
        "the floor makes the file schema 2"
    );
    drop(second);

    // Process 3: the file carries the floor, so Normal verifies the exact same floor.
    let third = start(&path);
    assert_eq!(third.backing, PinBacking::V2);
    assert_eq!(policy(third.backing), BootPolicy::Normal);
    assert_eq!(
        third.state.boot_admit(policy(third.backing)).unwrap(),
        ManifestPhase::Ready
    );
    assert_eq!(third.pins.durable_manifest(), Some(floor));
}
