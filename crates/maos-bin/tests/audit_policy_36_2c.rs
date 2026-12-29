//! Story 36.2-C (E36-REQ-70, OD-6 A) — the Host keys `audit_accept_algorithms` and
//! `audit_required_signatures`: absent keys mean Ed25519 and one valid signature; a set key
//! reaches its registered name and the policy the Host applies when it verifies a checkpoint; an
//! unknown value or algorithm refuses the boot with `host_config_setting`.
#![cfg(feature = "network")]
#![forbid(unsafe_code)]

use maos_audit::signature::{Algorithm, SignaturePolicy};
use maos_bin::host_config::{HostConfig, HostConfigKind, HOST_SETTINGS};
use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "maos-policy-36-2c-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("create scratch");
    dir
}

fn load(dir: &Path, body: &str) -> Result<HostConfig, maos_bin::host_config::HostConfigError> {
    let path = dir.join("host.toml");
    std::fs::write(&path, body).expect("write host.toml");
    HostConfig::load_with(&path, &|_| None)
}

/// The policy the Host resolves from a Host file: the file's overlay is what the process
/// environment holds after boot, and `SignaturePolicy` reads that environment.
fn policy_of(config: &HostConfig) -> SignaturePolicy {
    let overlay = config.env_overlay(&|_| false);
    SignaturePolicy::from_lookup(&|name| {
        overlay
            .iter()
            .find(|(env, _)| *env == name)
            .map(|(_, value)| value.clone())
    })
    .expect("a loaded file holds a valid policy")
}

#[test]
fn absent_keys_mean_ed25519_and_one_valid_signature() {
    let dir = scratch("absent");
    let config = load(&dir, "[host]\nregion = 'eu-west'\n").expect("loads");
    let overlay = config.env_overlay(&|_| false);
    assert!(
        overlay
            .iter()
            .all(|(name, _)| !name.starts_with("MAOS_AUDIT_ACCEPT")
                && !name.starts_with("MAOS_AUDIT_REQUIRED")),
        "an absent key sets nothing: {overlay:?}"
    );
    let policy = policy_of(&config);
    assert_eq!(policy.accept_algorithms, vec![Algorithm::Ed25519]);
    assert_eq!(policy.required_signatures, 1);
    assert_eq!(policy, SignaturePolicy::default());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn set_keys_reach_their_registered_names_and_become_the_policy() {
    let dir = scratch("set");
    let config = load(
        &dir,
        "[host]\naudit_accept_algorithms = ['Ed25519']\naudit_required_signatures = 1\n",
    )
    .expect("loads");
    let overlay = config.env_overlay(&|_| false);
    assert!(overlay.contains(&("MAOS_AUDIT_ACCEPT_ALGORITHMS", "Ed25519".to_string())));
    assert!(overlay.contains(&("MAOS_AUDIT_REQUIRED_SIGNATURES", "1".to_string())));
    let policy = policy_of(&config);
    assert_eq!(policy.required_signatures, 1);
    assert_eq!(policy.accept_algorithms, vec![Algorithm::Ed25519]);

    // The number may be written as a string, as the other numeric keys allow.
    let config = load(&dir, "[host]\naudit_required_signatures = '1'\n").expect("loads");
    assert_eq!(policy_of(&config).required_signatures, 1);

    // A set variable wins over the key and is never overwritten.
    let config = load(&dir, "[host]\naudit_required_signatures = 1\n").expect("loads");
    assert!(config
        .env_overlay(&|name| name == "MAOS_AUDIT_REQUIRED_SIGNATURES")
        .is_empty());

    let keys: Vec<&str> = HOST_SETTINGS.iter().map(|(key, _, _)| *key).collect();
    assert!(
        keys.contains(&"audit_accept_algorithms") && keys.contains(&"audit_required_signatures")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unknown_value_or_algorithm_refuses_the_boot_with_host_config_setting() {
    let dir = scratch("refuse");
    for (body, why) in [
        (
            "audit_accept_algorithms = ['Ed448']",
            "an unknown algorithm",
        ),
        (
            "audit_accept_algorithms = ['ed25519']",
            "algorithm names are case sensitive",
        ),
        (
            "audit_accept_algorithms = ['Ed25519', 'Ed25519']",
            "a repeated algorithm",
        ),
        ("audit_accept_algorithms = []", "an empty array"),
        ("audit_accept_algorithms = ['']", "an empty element"),
        (
            "audit_accept_algorithms = 'Ed25519'",
            "a bare string where an array belongs",
        ),
        (
            "audit_accept_algorithms = ['Ed25519,Ed448']",
            "an element holding a comma",
        ),
        ("audit_required_signatures = 0", "zero"),
        ("audit_required_signatures = 17", "above sixteen"),
        ("audit_required_signatures = -1", "negative"),
        ("audit_required_signatures = 'two'", "not a number"),
        ("audit_required_signatures = ['1']", "an array"),
    ] {
        let error = load(&dir, &format!("[host]\n{body}\n")).expect_err(why);
        assert_eq!(error.kind, HostConfigKind::Setting, "{why}: {error}");
        assert_eq!(error.kind.as_str(), "host_config_setting");
        let key = body.split(' ').next().expect("key");
        assert!(
            error.detail.contains(key),
            "{why}: the refusal names {key}: {error}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn serve(dir: &Path, body: &str, env: &[(&str, &str)]) -> std::process::Output {
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let path = dir.join("host.toml");
    std::fs::write(&path, body).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_maos"));
    command
        .args(["serve", "--config"])
        .arg(&path)
        .env("HOME", dir)
        .env("MAOS_HOME", &home)
        .env("XDG_DATA_HOME", dir.join("xdg"))
        .env_remove("MAOS_AUDIT_ACCEPT_ALGORITHMS")
        .env_remove("MAOS_AUDIT_REQUIRED_SIGNATURES");
    for (name, value) in env {
        command.env(name, value);
    }
    // A boot that was not refused keeps serving: bound the wait so a broken rule fails the test
    // instead of hanging it.
    let mut child = command
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("run maos serve");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while child.try_wait().expect("poll").is_none() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let _ = child.kill();
    child.wait_with_output().expect("collect output")
}

#[test]
fn the_binary_refuses_a_bad_policy_key_with_exit_78() {
    let dir = scratch("binary");
    let out = serve(&dir, "[host]\naudit_accept_algorithms = ['Ed448']\n", &[]);
    assert_eq!(out.status.code(), Some(78));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("host_config_setting"), "{stderr}");
    assert!(stderr.contains("audit_accept_algorithms"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A value that only the environment holds is checked too: the boot resolves the policy once.
#[test]
fn the_binary_refuses_a_bad_policy_name_set_only_in_the_environment() {
    let dir = scratch("binary-env");
    let out = serve(&dir, "[host]\n", &[("MAOS_AUDIT_REQUIRED_SIGNATURES", "0")]);
    assert_eq!(
        out.status.code(),
        Some(78),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("host_config_setting"), "{stderr}");
    assert!(
        stderr.contains("MAOS_AUDIT_REQUIRED_SIGNATURES"),
        "{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ── the policy lives in the Host's config state and is applied to heads ─────

const ORIGIN: &str = "maos/tlog/v1/00112233445566778899aabbccddeeff";

fn trust_for(
    seeds: &[u8],
    required: u8,
) -> (
    maos_audit::trust_file::TrustFile,
    Vec<ed25519_dalek::SigningKey>,
) {
    let signers: Vec<ed25519_dalek::SigningKey> = seeds
        .iter()
        .map(|seed| ed25519_dalek::SigningKey::from_bytes(&[*seed; 32]))
        .collect();
    let pins = signers
        .iter()
        .map(|key| {
            maos_audit::signature::PinnedKey::new(
                ORIGIN,
                key.verifying_key().to_bytes(),
                vec![maos_audit::signature::KeyUse::Checkpoint],
            )
            .expect("pin")
        })
        .collect();
    let policy = SignaturePolicy {
        accept_algorithms: vec![Algorithm::Ed25519],
        required_signatures: required,
        required_algorithms: Vec::new(),
    };
    (
        maos_audit::trust_file::TrustFile::for_host(ORIGIN, pins, &policy).expect("trust file"),
        signers,
    )
}

/// The Host's policy reaches `verify_head` and the origin is compared first.
#[test]
fn the_host_applies_its_policy_when_it_verifies_a_head() {
    use maos_audit::note::{HeadVerifyError, Note};
    let dir = scratch("verify-head");
    let config = load(&dir, "[host]\naudit_required_signatures = 1\n").expect("loads");
    let (trust, signers) = trust_for(&[1, 2], 1);
    let root = [0x21; 32];
    let one = Note::sign(ORIGIN, 4, &root, &[&signers[0]]).expect("note");
    let head = config
        .verify_head(&one, &trust)
        .expect("one signature meets the policy");
    assert_eq!(head.size, 4);
    assert_eq!(head.signers.len(), 1);
    let (other, _) = trust_for(&[1], 1);
    let other = maos_audit::trust_file::TrustFile {
        origin: "maos/tlog/v1/ffeeddccbbaa99887766554433221100".into(),
        ..other
    };
    assert_eq!(
        config.verify_head(&one, &other),
        Err(HeadVerifyError::OriginMismatch)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A policy this Host can never meet is refused at boot: it signs with one checkpoint key, so a
/// threshold above one would fail every head it verifies.
#[test]
fn a_threshold_above_the_hosts_checkpoint_keys_refuses_the_boot() {
    let dir = scratch("threshold");
    for value in ["2", "3", "16"] {
        let error = load(
            &dir,
            &format!("[host]\naudit_required_signatures = {value}\n"),
        )
        .expect_err(value);
        assert_eq!(error.kind, HostConfigKind::Setting, "{value}: {error}");
        assert!(error.detail.contains("checkpoint key"), "{error}");
    }
    // An environment override above the limit is refused the same way.
    let path = dir.join("host.toml");
    std::fs::write(&path, "[host]\n").unwrap();
    let error = HostConfig::load_with(&path, &|name| {
        (name == "MAOS_AUDIT_REQUIRED_SIGNATURES").then(|| "2".to_owned())
    })
    .expect_err("override above the limit");
    assert_eq!(error.kind, HostConfigKind::Setting);
    // The verifier-side policy still takes 2: a trust file for several keys is meaningful.
    assert_eq!(
        maos_audit::signature::SignaturePolicy::parse_required("2"),
        Ok(2)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A held environment name overrides the key; an empty one is refused and never lowers the file's
/// threshold to the default.
#[test]
fn an_environment_override_wins_and_an_empty_one_is_refused() {
    let dir = scratch("override");
    let path = dir.join("host.toml");
    std::fs::write(&path, "[host]\naudit_accept_algorithms = ['Ed25519']\n").unwrap();
    let overridden = HostConfig::load_with(&path, &|name| {
        (name == "MAOS_AUDIT_REQUIRED_SIGNATURES").then(|| "1".to_owned())
    })
    .expect("loads");
    assert_eq!(overridden.signature_policy().required_signatures, 1);
    for name in [
        "MAOS_AUDIT_REQUIRED_SIGNATURES",
        "MAOS_AUDIT_ACCEPT_ALGORITHMS",
    ] {
        let refused = HostConfig::load_with(&path, &|asked| (asked == name).then(String::new))
            .expect_err("an empty override is refused");
        assert_eq!(refused.kind, HostConfigKind::Setting);
        assert!(refused.detail.contains(name), "{refused}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_binary_refuses_an_empty_policy_variable() {
    let dir = scratch("binary-empty");
    let out = serve(
        &dir,
        "[host]\naudit_required_signatures = 1\n",
        &[("MAOS_AUDIT_REQUIRED_SIGNATURES", "")],
    );
    assert_eq!(
        out.status.code(),
        Some(78),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_binary_refuses_a_threshold_the_host_cannot_meet_from_the_environment_alone() {
    let dir = scratch("binary-threshold");
    let out = serve(&dir, "[host]\n", &[("MAOS_AUDIT_REQUIRED_SIGNATURES", "2")]);
    assert_eq!(
        out.status.code(),
        Some(78),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
