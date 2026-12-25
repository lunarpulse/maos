#![forbid(unsafe_code)]

//! Story 36.2-C (E36-REQ-62, -63, -70, -111) — `maosctl audit verify-bundle`,
//! `verify-segments` and `trust-file` through the real binary: an algorithm outside the accepted
//! list is refused, no key means no pass (OD-5 A), and the trust file the Host writes is one the
//! Rust loader accepts and the verifiers can use.
//!
//! Exit codes: 0 verified, 1 verification failed, 2 input or key error (or, for
//! `verify-segments`, no key to check signatures with).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

use maos_audit::evidence_key::EvidenceKey;
use maos_audit::sealed_export::{self, CoveredWindow, FreshnessMetadata};
use maos_audit::signature::{Algorithm, KeyUse};
use maos_audit::trust_file::TrustFile;
use maos_audit::AuditEntry;
use maos_cli::audit_rotation::DaemonSealer;
use maos_domain::invariants::i3::FrameOrigin;
use maos_iac::adapter::transparency_log::{FrameKind, RotationOutcome, TransparencyLogAdapter};
use tempfile::TempDir;

const SEED: [u8; 32] = [0x33; 32];
const ALL: i64 = i64::MAX;
const LOG_ID: &str = "00112233445566778899aabbccddeeff";

/// A HOME with no `operator.toml`: a regional file on the developer's machine must not change
/// the keys these tests seal and pin. Only the region test sets its own HOME.
fn empty_home() -> &'static Path {
    static HOME: std::sync::OnceLock<TempDir> = std::sync::OnceLock::new();
    HOME.get_or_init(|| TempDir::new().expect("tempdir")).path()
}

fn maosctl() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_maosctl"));
    command.env("HOME", empty_home());
    // The policy names must come from the test, never from the developer's shell.
    command
        .env_remove("MAOS_AUDIT_ACCEPT_ALGORITHMS")
        .env_remove("MAOS_AUDIT_REQUIRED_SIGNATURES")
        .env_remove("MAOS_REGION_HOME");
    command
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn fixture_trust(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../maos-eval/fixtures/evidence-core-v1/inputs/trust")
        .join(format!("{name}.json"))
}

fn write_key(path: &Path, seed: &[u8; 32]) {
    std::fs::write(path, hex::encode(seed)).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
}

struct Host {
    dir: TempDir,
    key: PathBuf,
}

impl Host {
    /// A log with three sealed segments of five or six rows each, sealed by the real sealer.
    fn with_three_segments() -> Self {
        let dir = TempDir::new().expect("tempdir");
        let key = dir.path().join("audit-signing.key");
        write_key(&key, &SEED);
        let audit = dir.path().join("audit");
        std::fs::create_dir_all(&audit).unwrap();
        let tl = TransparencyLogAdapter::open(&audit.join("transparency.sqlite"), 1).unwrap();
        tl.install_segment_sealer(Arc::new(DaemonSealer::new(SEED, None, None)))
            .unwrap();
        for batch in 0..3 {
            for n in 0..6 {
                tl.insert_frame_event(
                    FrameKind::TaskAssign,
                    7,
                    None,
                    &format!("batch.{batch}.{n}"),
                    format!("payload {batch}/{n}").as_bytes(),
                    FrameOrigin::HumanAuthored,
                );
            }
            match tl.rotate_through(ALL, ALL).unwrap() {
                RotationOutcome::Sealed(_) => {}
                other => panic!("{other:?}"),
            }
        }
        Self { dir, key }
    }

    fn segments(&self) -> PathBuf {
        self.dir.path().join("audit/segments")
    }

    fn manifest(&self, seq: u64) -> PathBuf {
        self.segments().join(format!("{seq:010}.manifest.json"))
    }

    fn verify_bundle(&self, manifest: &Path) -> Output {
        maosctl()
            .args(["audit", "verify-bundle"])
            .arg(manifest)
            .arg("--seed")
            .arg(&self.key)
            .output()
            .expect("run maosctl")
    }

    fn verify_segments(&self, extra: &[&std::ffi::OsStr]) -> Output {
        maosctl()
            .args(["audit", "verify-segments"])
            .arg(self.segments())
            .args(extra)
            .output()
            .expect("run maosctl")
    }

    fn edit_manifest(&self, seq: u64, edit: impl FnOnce(&mut serde_json::Value)) {
        let path = self.manifest(seq);
        let mut doc: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        edit(&mut doc);
        std::fs::write(&path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
    }
}

// ── E36-REQ-62: an algorithm outside the accepted list ──────────────────────

#[test]
fn verify_bundle_refuses_a_manifest_naming_an_algorithm_outside_the_accepted_list() {
    // The signature list names another algorithm.
    let host = Host::with_three_segments();
    host.edit_manifest(2, |doc| doc["signatures"][0]["algorithm"] = "Ed448".into());
    let out = host.verify_bundle(&host.manifest(2));
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("not in the accepted list") && stderr(&out).contains("Ed448"),
        "{}",
        stderr(&out)
    );

    // A schema v1 manifest (no list) whose block names another algorithm.
    let legacy = Host::with_three_segments();
    legacy.edit_manifest(2, |doc| {
        doc.as_object_mut().unwrap().remove("signatures");
        doc["signature_block"]["algorithm"] = "RSA-PSS".into();
    });
    let out = legacy.verify_bundle(&legacy.manifest(2));
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("not in the accepted list"),
        "{}",
        stderr(&out)
    );

    // The untouched manifests still verify.
    assert_eq!(host.verify_bundle(&host.manifest(1)).status.code(), Some(0));
    assert_eq!(
        legacy.verify_bundle(&legacy.manifest(1)).status.code(),
        Some(0)
    );
}

#[test]
fn verify_bundle_refuses_an_audit_bundle_whose_block_names_an_algorithm_outside_the_list() {
    let dir = TempDir::new().unwrap();
    let key = dir.path().join("audit-signing.key");
    write_key(&key, &SEED);
    let entries = vec![AuditEntry {
        frame_id_hex: "aa11".to_string(),
        timestamp_ns: 1_000,
        spirit_pid: 1,
        boot_nonce: 42,
        capability_token_hex: None,
        kind: "task.assign".to_string(),
        intent: "dev.delegate".to_string(),
        payload: String::new(),
        redaction: None,
    }];
    let freshness = FreshnessMetadata {
        export_timestamp_ns: 2000,
        covered_window: CoveredWindow {
            since_ns: 0,
            until_ns: 2000,
        },
        export_seq: 1,
    };
    let unsigned = sealed_export::build_bundle(entries, vec![], vec![], freshness);
    let bundle = sealed_export::sign_bundle(unsigned, &SEED).expect("sign");
    let path = dir.path().join("bundle.json");
    std::fs::write(&path, serde_json::to_vec(&bundle).unwrap()).unwrap();

    let verify = |path: &Path| {
        maosctl()
            .args(["audit", "verify-bundle"])
            .arg(path)
            .arg("--seed")
            .arg(&key)
            .output()
            .expect("run maosctl")
    };
    let out = verify(&path);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));

    let mut doc: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    doc["signature_block"]["algorithm"] = "RSA-PSS".into();
    std::fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
    let out = verify(&path);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("not in the accepted list"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn verify_segments_refuses_a_segment_whose_signature_names_an_algorithm_outside_the_list() {
    let host = Host::with_three_segments();
    // The last manifest, so no successor names its digest.
    host.edit_manifest(3, |doc| doc["signatures"][0]["algorithm"] = "Ed448".into());
    let out = host.verify_segments(&[std::ffi::OsStr::new("--seed"), host.key.as_os_str()]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("segment 3") && stderr(&out).contains("not in the accepted list"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn an_accepted_list_from_a_trust_file_applies_and_a_trust_file_inside_the_artifact_is_refused() {
    let host = Host::with_three_segments();
    let keyed = [std::ffi::OsStr::new("--seed"), host.key.as_os_str()];

    // accept_algorithms = []: the file loads and every signature fails the policy.
    let none = fixture_trust("accept-none");
    let args = [
        keyed[0],
        keyed[1],
        std::ffi::OsStr::new("--trust"),
        none.as_os_str(),
    ];
    let out = host.verify_segments(&args);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("not in the accepted list"),
        "{}",
        stderr(&out)
    );
    // The same with a matching manifest pin, so only the algorithm can refuse.
    let written = trust_file(&host, &[]);
    assert_eq!(written.status.code(), Some(0), "{}", stderr(&written));
    let mut doc: serde_json::Value = serde_json::from_slice(&written.stdout).unwrap();
    doc["accept_algorithms"] = serde_json::json!([]);
    let outside = TempDir::new().unwrap();
    let empty_accept = outside.path().join("trust.json");
    std::fs::write(&empty_accept, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
    let out = maosctl()
        .args(["audit", "verify-bundle"])
        .arg(host.manifest(1))
        .arg("--seed")
        .arg(&host.key)
        .arg("--trust")
        .arg(&empty_accept)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("not in the accepted list") && !stderr(&out).contains("not pinned"),
        "{}",
        stderr(&out)
    );

    // The golden trust file accepts Ed25519 but pins the golden Host's keys, not this Host's:
    // the key the operator gave must be a manifest pin of that file.
    let standard = fixture_trust("standard");
    let args = [
        keyed[0],
        keyed[1],
        std::ffi::OsStr::new("--trust"),
        standard.as_os_str(),
    ];
    let out = host.verify_segments(&args);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("not pinned for use manifest"),
        "{}",
        stderr(&out)
    );

    // A trust file delivered inside the segment directory is refused before anything is checked.
    let inside = host.segments().join("trust.json");
    std::fs::copy(&standard, &inside).unwrap();
    let args = [
        keyed[0],
        keyed[1],
        std::ffi::OsStr::new("--trust"),
        inside.as_os_str(),
    ];
    let out = host.verify_segments(&args);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("trust_inside_bundle"),
        "{}",
        stderr(&out)
    );

    // A trust file the loader refuses is exit 2.
    let broken = fixture_trust("duplicate-key");
    let args = [
        keyed[0],
        keyed[1],
        std::ffi::OsStr::new("--trust"),
        broken.as_os_str(),
    ];
    let out = host.verify_segments(&args);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("input_unreadable"),
        "{}",
        stderr(&out)
    );
}

// ── E36-REQ-63: no key, no pass ─────────────────────────────────────────────

#[test]
fn verify_segments_with_no_key_exits_non_zero_and_says_signatures_were_not_checked() {
    let host = Host::with_three_segments();
    let out = host.verify_segments(&[]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    let text = stderr(&out);
    assert!(text.contains("signatures not checked"), "{text}");
    assert!(!text.contains("OK ("), "no pass line without a key: {text}");
    assert!(
        text.contains("3 segments"),
        "the chain was still checked and is reported: {text}"
    );

    // A trust file with manifest pins is a key source (its pins are tried); the golden file pins
    // another Host's key, so nothing signed: refused, not passed.
    let standard = fixture_trust("standard");
    let out = host.verify_segments(&[std::ffi::OsStr::new("--trust"), standard.as_os_str()]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));

    // With a key the same directory passes, with each way of giving one.
    let out = host.verify_segments(&[std::ffi::OsStr::new("--seed"), host.key.as_os_str()]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("signatures verified"),
        "{}",
        stderr(&out)
    );
    let pubkey = hex::encode(sealed_export::derive_pubkey(&SEED));
    let out = host.verify_segments(&[
        std::ffi::OsStr::new("--pubkey"),
        std::ffi::OsStr::new(&pubkey),
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
}

#[test]
fn a_broken_chain_without_a_key_is_still_reported_as_broken() {
    let host = Host::with_three_segments();
    std::fs::remove_file(host.manifest(2)).unwrap();
    std::fs::remove_file(host.segments().join("0000000002.sqlite")).unwrap();
    let out = host.verify_segments(&[]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("segment 2 is missing"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn a_dual_written_manifest_sealed_by_the_host_verifies_alone_and_in_the_chain() {
    let host = Host::with_three_segments();
    for seq in 1..=3 {
        let doc: serde_json::Value =
            serde_json::from_slice(&std::fs::read(host.manifest(seq)).unwrap()).unwrap();
        assert!(
            doc["signature_block"].is_object(),
            "the schema v1 block stays"
        );
        assert_eq!(doc["signatures"].as_array().map(Vec::len), Some(1));
        assert_eq!(doc["signatures"][0]["algorithm"], "Ed25519");
        assert_eq!(
            doc["signatures"][0]["signature"], doc["signature_block"]["signature"],
            "one signature in both forms"
        );
        assert_eq!(
            host.verify_bundle(&host.manifest(seq)).status.code(),
            Some(0)
        );
    }
    let out = host.verify_segments(&[std::ffi::OsStr::new("--seed"), host.key.as_os_str()]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
}

// ── the producer: maosctl audit trust-file ──────────────────────────────────

fn trust_file(host: &Host, args: &[&str]) -> Output {
    maosctl()
        .args(["audit", "trust-file", "--log-id", LOG_ID, "--seed"])
        .arg(&host.key)
        .args(args)
        .output()
        .expect("run maosctl")
}

#[test]
fn trust_file_writes_the_evidence_key_the_base_key_and_the_default_policy() {
    let host = Host::with_three_segments();
    let path = host.dir.path().join("trust.json");
    let out = trust_file(&host, &["--output", path.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));

    let file = TrustFile::load(&path).expect("the loader accepts the Host's own file");
    assert_eq!(file.origin, format!("maos/tlog/v1/{LOG_ID}"));
    assert_eq!(file.required_signatures, 1, "OD-6 A");
    assert_eq!(file.accept_algorithms, vec![Algorithm::Ed25519], "OD-6 A");
    assert_eq!(file.keys.len(), 2);
    let evidence = EvidenceKey::for_host(&SEED, None).unwrap();
    assert_eq!(file.keys[0].public_key, evidence.public_key());
    assert_eq!(file.keys[0].uses, vec![KeyUse::Checkpoint, KeyUse::Receipt]);
    assert_eq!(file.keys[1].public_key, sealed_export::derive_pubkey(&SEED));
    assert_eq!(file.keys[1].uses, vec![KeyUse::Manifest]);
    assert_ne!(file.keys[0].public_key, file.keys[1].public_key);

    // Every pinned key is reported with its key id.
    let text = stderr(&out);
    for key in &file.keys {
        assert!(text.contains(&key.key_id), "{text}");
    }

    // Without --output the same bytes go to standard output.
    let out = trust_file(&host, &[]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(out.stdout, std::fs::read(&path).unwrap());

    // The verifiers take the file the Host wrote.
    let out = host.verify_segments(&[
        std::ffi::OsStr::new("--seed"),
        host.key.as_os_str(),
        std::ffi::OsStr::new("--trust"),
        path.as_os_str(),
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
}

#[test]
fn trust_file_writes_the_host_policy_from_flags_and_from_the_host_names() {
    let host = Host::with_three_segments();
    // An explicit, repeated-free list is written as given.
    let out = trust_file(
        &host,
        &[
            "--accept-algorithms",
            "Ed25519",
            "--required-signatures",
            "1",
        ],
    );
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let file = TrustFile::parse(&out.stdout).expect("loads");
    assert_eq!(file.accept_algorithms, vec![Algorithm::Ed25519]);

    // The Host's environment names are read when no flag is given; a flag overrides them.
    let out = maosctl()
        .args(["audit", "trust-file", "--log-id", LOG_ID, "--seed"])
        .arg(&host.key)
        .env("MAOS_AUDIT_REQUIRED_SIGNATURES", "2")
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(2),
        "two signatures from one checkpoint key: {}",
        stderr(&out)
    );
    assert!(
        stderr(&out).contains("required_signatures"),
        "{}",
        stderr(&out)
    );
    let out = maosctl()
        .args([
            "audit",
            "trust-file",
            "--log-id",
            LOG_ID,
            "--required-signatures",
            "1",
            "--seed",
        ])
        .arg(&host.key)
        .env("MAOS_AUDIT_REQUIRED_SIGNATURES", "2")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
}

#[test]
fn trust_file_refuses_what_the_host_would_refuse() {
    let host = Host::with_three_segments();
    for (why, args) in [
        ("unknown algorithm", vec!["--accept-algorithms", "Ed448"]),
        ("empty element", vec!["--accept-algorithms", "Ed25519,"]),
        ("zero signatures", vec!["--required-signatures", "0"]),
        ("above sixteen", vec!["--required-signatures", "17"]),
        ("not a number", vec!["--required-signatures", "two"]),
        (
            "more signatures than checkpoint keys",
            vec!["--required-signatures", "2"],
        ),
    ] {
        let out = trust_file(&host, &args);
        assert_eq!(out.status.code(), Some(2), "{why}: {}", stderr(&out));
        assert!(out.stdout.is_empty(), "{why}: nothing is written");
    }
    let out = maosctl()
        .args([
            "audit",
            "trust-file",
            "--log-id",
            "00112233445566778899AABBCCDDEEFF",
            "--seed",
        ])
        .arg(&host.key)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    let out = maosctl()
        .args(["audit", "trust-file", "--log-id", LOG_ID, "--seed"])
        .arg(host.dir.path().join("absent.key"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    let out = maosctl()
        .args(["audit", "trust-file", "--log-id", LOG_ID, "--seed"])
        .arg(&host.key)
        .env("MAOS_AUDIT_ACCEPT_ALGORITHMS", "Ed448")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("MAOS_AUDIT_ACCEPT_ALGORITHMS"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn trust_file_keys_follow_the_region_derivation() {
    let host = Host::with_three_segments();
    let out = trust_file(&host, &["--region", "eu-west"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let file = TrustFile::parse(&out.stdout).expect("loads");
    let evidence = EvidenceKey::for_host(&SEED, Some("eu-west")).unwrap();
    assert_eq!(file.keys[0].public_key, evidence.public_key());
    assert_eq!(
        file.keys[1].public_key,
        maos_audit::segment::expected_pubkey(&SEED, Some("eu-west")).unwrap()
    );
    assert_ne!(file.keys[1].public_key, sealed_export::derive_pubkey(&SEED));
}

// ── regressions ─────────────────────────────────────────────────────────────

/// `--output` naming the signing seed must refuse, never truncate it to public JSON.
#[test]
fn trust_file_never_overwrites_the_seed_or_any_existing_file() {
    let host = Host::with_three_segments();
    let before = std::fs::read(&host.key).unwrap();
    let out = trust_file(&host, &["--output", host.key.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert_eq!(
        std::fs::read(&host.key).unwrap(),
        before,
        "the seed is untouched"
    );
    // Through a symbolic link the result is the same.
    #[cfg(unix)]
    {
        let link = host.dir.path().join("link.json");
        std::os::unix::fs::symlink(&host.key, &link).unwrap();
        let out = trust_file(&host, &["--output", link.to_str().unwrap()]);
        assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
        assert_eq!(std::fs::read(&host.key).unwrap(), before);
    }
}

/// With the home region set only in `operator.toml` the sealer signs with regional keys; the
/// trust file must pin the same ones.
#[test]
fn trust_file_follows_the_region_in_operator_toml() {
    let host = Host::with_three_segments();
    let home = TempDir::new().unwrap();
    let config = home.path().join(".config/maos");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("operator.toml"),
        "[region]\nhome_region = \"eu-west\"\n",
    )
    .unwrap();
    let out = maosctl()
        .args(["audit", "trust-file", "--log-id", LOG_ID, "--seed"])
        .arg(&host.key)
        .env("HOME", home.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let file = TrustFile::parse(&out.stdout).expect("loads");
    assert_eq!(
        file.keys[1].public_key,
        maos_audit::segment::expected_pubkey(&SEED, Some("eu-west")).unwrap()
    );
    assert_eq!(
        file.keys[0].public_key,
        EvidenceKey::for_host(&SEED, Some("eu-west"))
            .unwrap()
            .public_key()
    );
}

/// A valid list does not excuse a legacy block that names an unsupported algorithm.
#[test]
fn a_block_naming_another_algorithm_is_refused_beside_a_valid_list() {
    let host = Host::with_three_segments();
    host.edit_manifest(3, |doc| {
        doc["signature_block"]["algorithm"] = "RSA-PSS".into()
    });
    let out = host.verify_bundle(&host.manifest(3));
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("RSA-PSS"), "{}", stderr(&out));
    let out = host.verify_segments(&[std::ffi::OsStr::new("--seed"), host.key.as_os_str()]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("RSA-PSS"), "{}", stderr(&out));
}

/// With no key and no manifest that parses, the report still says signatures were not checked.
#[test]
fn no_key_and_no_parsable_manifest_still_reports_signatures_not_checked() {
    let dir = TempDir::new().unwrap();
    let segments = dir.path().join("segments");
    std::fs::create_dir_all(&segments).unwrap();
    std::fs::write(segments.join("0000000001.manifest.json"), b"not json").unwrap();
    let out = maosctl()
        .args(["audit", "verify-segments"])
        .arg(&segments)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("signatures not checked"),
        "{}",
        stderr(&out)
    );
}

/// `--trust` says which keys it vouches for: a pin that is retired, or pinned for another use,
/// is not the operator's key.
#[test]
fn a_trust_file_pin_must_be_an_eligible_manifest_key() {
    let host = Host::with_three_segments();
    let written = trust_file(&host, &[]);
    assert_eq!(written.status.code(), Some(0), "{}", stderr(&written));
    let outside = TempDir::new().unwrap();
    let run = |edit: &dyn Fn(&mut serde_json::Value)| {
        let mut doc: serde_json::Value = serde_json::from_slice(&written.stdout).unwrap();
        edit(&mut doc);
        let path = outside.path().join("trust.json");
        std::fs::write(&path, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
        let segments = host.verify_segments(&[
            std::ffi::OsStr::new("--seed"),
            host.key.as_os_str(),
            std::ffi::OsStr::new("--trust"),
            path.as_os_str(),
        ]);
        let bundle = maosctl()
            .args(["audit", "verify-bundle"])
            .arg(host.manifest(1))
            .arg("--seed")
            .arg(&host.key)
            .arg("--trust")
            .arg(&path)
            .output()
            .unwrap();
        (segments, bundle)
    };
    let (segments, bundle) = run(&|_| {});
    assert_eq!(segments.status.code(), Some(0), "{}", stderr(&segments));
    assert_eq!(bundle.status.code(), Some(0), "{}", stderr(&bundle));
    let (segments, bundle) = run(&|doc| doc["keys"][1]["retired"] = true.into());
    assert_eq!(segments.status.code(), Some(1), "{}", stderr(&segments));
    assert_eq!(bundle.status.code(), Some(1), "{}", stderr(&bundle));
    let (segments, bundle) = run(&|doc| doc["keys"][1]["use"] = serde_json::json!(["receipt"]));
    assert_eq!(segments.status.code(), Some(1), "{}", stderr(&segments));
    assert_eq!(bundle.status.code(), Some(1), "{}", stderr(&bundle));
    assert!(
        stderr(&segments).contains("not pinned for use manifest"),
        "{}",
        stderr(&segments)
    );
}

// ── regressions: the trust file beside a single-file bundle, and `--trust` alone ────

fn write_signed_audit_bundle(path: &Path) {
    let entries = vec![AuditEntry {
        frame_id_hex: "aa11".to_string(),
        timestamp_ns: 1_000,
        spirit_pid: 1,
        boot_nonce: 42,
        capability_token_hex: None,
        kind: "task.assign".to_string(),
        intent: "dev.delegate".to_string(),
        payload: String::new(),
        redaction: None,
    }];
    let freshness = FreshnessMetadata {
        export_timestamp_ns: 2000,
        covered_window: CoveredWindow {
            since_ns: 0,
            until_ns: 2000,
        },
        export_seq: 1,
    };
    let unsigned = sealed_export::build_bundle(entries, vec![], vec![], freshness);
    let bundle = sealed_export::sign_bundle(unsigned, &SEED).expect("sign");
    std::fs::write(path, serde_json::to_vec(&bundle).unwrap()).unwrap();
}

/// A trust file in the same directory as a single-file audit bundle is fine: the rule is about
/// a directory artifact. Python applies it only to a bundle directory.
#[test]
fn a_trust_file_beside_a_single_file_bundle_is_accepted() {
    let host = Host::with_three_segments();
    let written = trust_file(&host, &[]);
    assert_eq!(written.status.code(), Some(0), "{}", stderr(&written));
    let dir = TempDir::new().unwrap();
    let bundle = dir.path().join("bundle.json");
    let trust = dir.path().join("trust.json");
    write_signed_audit_bundle(&bundle);
    std::fs::write(&trust, &written.stdout).unwrap();
    let out = maosctl()
        .args(["audit", "verify-bundle"])
        .arg(&bundle)
        .arg("--seed")
        .arg(&host.key)
        .arg("--trust")
        .arg(&trust)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
}

/// `--trust` alone: the file's eligible manifest pins are the keys. Several pins are all tried.
#[test]
fn trust_alone_uses_every_eligible_manifest_pin() {
    let host = Host::with_three_segments();
    let written = trust_file(&host, &[]);
    assert_eq!(written.status.code(), Some(0), "{}", stderr(&written));
    // Put another manifest pin first: the one that signed is the second.
    let other = maos_audit::sealed_export::derive_pubkey(&[0x77; 32]);
    let origin = format!("maos/tlog/v1/{LOG_ID}");
    let other_pin =
        maos_audit::signature::PinnedKey::new(&origin, other, vec![KeyUse::Manifest]).unwrap();
    let mut doc: serde_json::Value = serde_json::from_slice(&written.stdout).unwrap();
    doc["keys"].as_array_mut().unwrap().insert(
        0,
        serde_json::json!({"vkey": other_pin.vkey(), "use": ["manifest"]}),
    );
    let outside = TempDir::new().unwrap();
    let trust = outside.path().join("trust.json");
    std::fs::write(&trust, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();

    let out = host.verify_segments(&[std::ffi::OsStr::new("--trust"), trust.as_os_str()]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("signatures verified"),
        "{}",
        stderr(&out)
    );
    let out = maosctl()
        .args(["audit", "verify-bundle"])
        .arg(host.manifest(2))
        .arg("--trust")
        .arg(&trust)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));

    // The audit bundle path takes the pins too.
    let bundle = outside.path().join("bundle.json");
    write_signed_audit_bundle(&bundle);
    let out = maosctl()
        .args(["audit", "verify-bundle"])
        .arg(&bundle)
        .arg("--trust")
        .arg(&trust)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));

    // No pin that signed: refused, not passed.
    let mut wrong = doc.clone();
    wrong["keys"].as_array_mut().unwrap().remove(2);
    let trust_wrong = outside.path().join("wrong.json");
    std::fs::write(&trust_wrong, serde_json::to_vec_pretty(&wrong).unwrap()).unwrap();
    let out = host.verify_segments(&[std::ffi::OsStr::new("--trust"), trust_wrong.as_os_str()]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));

    // A trust file with no manifest pin gives no key: no pass.
    let mut none = doc;
    none["keys"] = serde_json::json!([none["keys"][1].clone()]);
    none["keys"][0]["use"] = serde_json::json!(["checkpoint"]);
    let trust_none = outside.path().join("none.json");
    std::fs::write(&trust_none, serde_json::to_vec_pretty(&none).unwrap()).unwrap();
    let out = host.verify_segments(&[std::ffi::OsStr::new("--trust"), trust_none.as_os_str()]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("signatures not checked"),
        "{}",
        stderr(&out)
    );
}
