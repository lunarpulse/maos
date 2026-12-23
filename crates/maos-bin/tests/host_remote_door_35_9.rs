//! Story 35.9 (S2; D-35.9-01, -02, -06, -07, -08, -10) — `[host.remote_door]` is an opt-in whose
//! every invalid shape is the typed `host_config_remote_door` refusal, whose absence of SSO is
//! `host_config_remote_door_sso`, and whose absent form opens nothing.
#![cfg(all(feature = "network", feature = "online-adapters"))]
#![forbid(unsafe_code)]

use maos_bin::host_config::{HostConfig, HostConfigError, HostConfigKind};
use maos_bin::host_remote_door::RemoteDoorLimits;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

const SSO_FILE_KEYS: &str = "sso_issuers = [\"https://idp.example\"]\nsso_audience = \"maos-door\"\nsso_jwks_file = \"jwks.json\"\n";

struct Scratch {
    dir: tempfile::TempDir,
}

impl Scratch {
    /// A directory holding a certificate, a `0600` key and a JWKS file.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("door.pem"), b"cert").unwrap();
        let key = dir.path().join("door.key");
        std::fs::write(&key, b"key-material-never-echoed").unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::write(dir.path().join("jwks.json"), br#"{"keys":[]}"#).unwrap();
        Self { dir }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn write_host(&self, body: &str) -> PathBuf {
        let path = self.path().join("host.toml");
        std::fs::write(&path, body).unwrap();
        path
    }
}

/// `[host]` settings plus a `[host.remote_door]` table body.
fn host_file(settings: &str, table: &str) -> String {
    format!("[host]\n{settings}\n[host.remote_door]\n{table}")
}

const VALID_TABLE: &str =
    "bind = \"127.0.0.1:7601\"\ntls_cert = \"door.pem\"\ntls_key = \"door.key\"\n";

fn load(scratch: &Scratch, settings: &str, table: &str) -> Result<HostConfig, HostConfigError> {
    let path = scratch.write_host(&host_file(settings, table));
    HostConfig::load_with(&path, &|_| None)
}

fn refused(table: &str) -> HostConfigError {
    let scratch = Scratch::new();
    let error = load(&scratch, SSO_FILE_KEYS, table).expect_err(table);
    assert_eq!(error.kind, HostConfigKind::RemoteDoor, "{error}");
    assert_eq!(error.kind.as_str(), "host_config_remote_door");
    assert!(
        !error.detail.contains("key-material-never-echoed"),
        "a refusal never carries a file's content: {error}"
    );
    error
}

#[test]
fn a_valid_table_is_admitted_with_paths_resolved_from_the_host_file_directory() {
    let scratch = Scratch::new();
    let config = load(&scratch, SSO_FILE_KEYS, VALID_TABLE).expect("valid");
    let door = config.remote_door().expect("table present");
    assert_eq!(door.bind(), "127.0.0.1:7601".parse().unwrap());
    assert_eq!(door.tls_cert(), scratch.path().join("door.pem"));
    assert_eq!(door.tls_key(), scratch.path().join("door.key"));
    // Absent limits take the documented defaults: 16 / 5 s / 5 s.
    assert_eq!(
        door.limits(),
        RemoteDoorLimits {
            connections: 16,
            handshake_secs: 5,
            request_secs: 5
        }
    );
}

#[test]
fn an_absent_table_is_no_configuration() {
    let scratch = Scratch::new();
    let path = scratch.write_host("[host]\nregion = \"eu-west\"\n");
    assert!(HostConfig::load_with(&path, &|_| None)
        .unwrap()
        .remote_door()
        .is_none());
}

#[test]
fn a_malformed_table_is_refused_host_config_remote_door_before_any_store() {
    for table in [
        // an unknown key
        &format!("{VALID_TABLE}public_url = \"https://x\"\n"),
        // bind that is not ip:port, and port 0
        "bind = \"door.example:7601\"\ntls_cert = \"door.pem\"\ntls_key = \"door.key\"\n",
        "bind = \"127.0.0.1:0\"\ntls_cert = \"door.pem\"\ntls_key = \"door.key\"\n",
        // missing fields
        "tls_cert = \"door.pem\"\ntls_key = \"door.key\"\n",
        "bind = \"127.0.0.1:7601\"\ntls_key = \"door.key\"\n",
        "bind = \"127.0.0.1:7601\"\ntls_cert = \"door.pem\"\n",
        // empty and unreadable paths
        "bind = \"127.0.0.1:7601\"\ntls_cert = \"\"\ntls_key = \"door.key\"\n",
        "bind = \"127.0.0.1:7601\"\ntls_cert = \"door.pem\"\ntls_key = \"\"\n",
        "bind = \"127.0.0.1:7601\"\ntls_cert = \"nope.pem\"\ntls_key = \"door.key\"\n",
        "bind = \"127.0.0.1:7601\"\ntls_cert = \"door.pem\"\ntls_key = \"nope.key\"\n",
        // an unknown limits key
        &format!("{VALID_TABLE}[host.remote_door.limits]\nrate = 3\n"),
    ] {
        refused(table);
    }
}

#[test]
fn absent_limits_take_the_documented_defaults_and_out_of_bound_ones_are_refused() {
    let scratch = Scratch::new();
    let config = load(
        &scratch,
        SSO_FILE_KEYS,
        &format!("{VALID_TABLE}[host.remote_door.limits]\nconnections = 1000\nrequest_secs = 60\n"),
    )
    .expect("at the bounds");
    assert_eq!(
        config.remote_door().unwrap().limits(),
        RemoteDoorLimits {
            connections: 1000,
            handshake_secs: 5,
            request_secs: 60
        }
    );
    for limits in [
        "connections = 0",
        "connections = 1001",
        "connections = -1",
        "handshake_secs = 0",
        "handshake_secs = 61",
        "request_secs = 0",
        "request_secs = 61",
    ] {
        let error = refused(&format!(
            "{VALID_TABLE}[host.remote_door.limits]\n{limits}\n"
        ));
        let key = limits.split(' ').next().unwrap();
        // A bound refusal names the key; a negative one is a parse refusal of the table.
        assert!(
            error.detail.contains(key) || limits.contains('-'),
            "{limits}: {error}"
        );
    }
}

#[test]
fn a_key_that_is_a_symlink_or_group_readable_is_refused_naming_path_not_content() {
    let scratch = Scratch::new();
    let key = scratch.path().join("door.key");

    // Group-readable and world-readable.
    for mode in [0o640, 0o604, 0o644, 0o660] {
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(mode)).unwrap();
        let error = load(&scratch, SSO_FILE_KEYS, VALID_TABLE).expect_err("mode");
        assert_eq!(error.kind, HostConfigKind::RemoteDoor);
        assert!(error.detail.contains("tls_key"), "{error}");
        assert!(error.detail.contains(&key.display().to_string()), "{error}");
        assert!(!error.detail.contains("key-material"), "{error}");
    }
    // A private mode is admitted (0400 too).
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o400)).unwrap();
    load(&scratch, SSO_FILE_KEYS, VALID_TABLE).expect("0400");
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();

    // A symlink to a private regular file is refused all the same.
    let target = scratch.path().join("real.key");
    std::fs::rename(&key, &target).unwrap();
    std::os::unix::fs::symlink(&target, &key).unwrap();
    let error = load(&scratch, SSO_FILE_KEYS, VALID_TABLE).expect_err("symlink");
    assert_eq!(error.kind, HostConfigKind::RemoteDoor);
    assert!(error.detail.contains("tls_key"), "{error}");
    std::fs::remove_file(&key).unwrap();

    // A directory is not a key.
    std::fs::create_dir(&key).unwrap();
    let error = load(&scratch, SSO_FILE_KEYS, VALID_TABLE).expect_err("directory");
    assert_eq!(error.kind, HostConfigKind::RemoteDoor);
}

#[test]
fn the_certificate_is_not_held_to_the_private_file_rule() {
    let scratch = Scratch::new();
    let cert = scratch.path().join("door.pem");
    std::fs::set_permissions(&cert, std::fs::Permissions::from_mode(0o644)).unwrap();
    load(&scratch, SSO_FILE_KEYS, VALID_TABLE).expect("a certificate is public");
}

#[test]
fn the_table_without_sso_refuses_host_config_remote_door_sso() {
    let scratch = Scratch::new();
    // Neither a file key nor an environment name.
    let error = load(&scratch, "", VALID_TABLE).expect_err("no SSO");
    assert_eq!(error.kind, HostConfigKind::RemoteDoorSso);
    assert_eq!(error.kind.as_str(), "host_config_remote_door_sso");

    // An unrelated environment name is not SSO.
    let path = scratch.write_host(&host_file("", VALID_TABLE));
    let error = HostConfig::load_with(&path, &|name| {
        (name == "MAOS_REGION_HOME").then(|| "eu-west".to_owned())
    })
    .expect_err("unrelated environment");
    assert_eq!(error.kind, HostConfigKind::RemoteDoorSso);

    // A MAOS_SSO_* name in the environment is SSO configured (down or not: the door binds and
    // answers 503, D-35.9-07 A).
    let config = HostConfig::load_with(&path, &|name| {
        (name == "MAOS_SSO_AUDIENCE").then(|| "maos-door".to_owned())
    })
    .expect("environment SSO name");
    assert!(config.remote_door().is_some());

    // A file key is SSO configured.
    load(&scratch, SSO_FILE_KEYS, VALID_TABLE).expect("file SSO keys");
}

#[test]
fn a_malformed_table_is_refused_before_the_missing_sso_is_reported() {
    let scratch = Scratch::new();
    let error = load(&scratch, "", "bind = \"nope\"\n").expect_err("malformed");
    assert_eq!(error.kind, HostConfigKind::RemoteDoor);
}

#[test]
fn a_loopback_bind_is_admitted_and_so_is_a_wildcard() {
    for bind in ["127.0.0.1:7601", "[::1]:7601", "0.0.0.0:7601", "[::]:7601"] {
        let scratch = Scratch::new();
        let table = format!("bind = \"{bind}\"\ntls_cert = \"door.pem\"\ntls_key = \"door.key\"\n");
        let config = load(&scratch, SSO_FILE_KEYS, &table).expect(bind);
        assert_eq!(config.remote_door().unwrap().bind(), bind.parse().unwrap());
    }
}

/// AC8: the key admitted is the key loaded. The table carries the bytes read from the descriptor
/// that passed the private-file rule; a swap at the path afterwards (another file, a symlink, a
/// world-readable copy) changes nothing the listener will load.
#[test]
fn a_swap_at_the_key_path_after_admission_does_not_change_the_admitted_key() {
    let scratch = Scratch::new();
    let config = load(&scratch, SSO_FILE_KEYS, VALID_TABLE).expect("valid");
    let door = config.remote_door().expect("table");
    assert_eq!(door.tls_key_pem().bytes(), b"key-material-never-echoed");
    let key = scratch.path().join("door.key");
    std::fs::remove_file(&key).unwrap();
    std::fs::write(&key, b"attacker-key").unwrap();
    assert_eq!(door.tls_key_pem().bytes(), b"key-material-never-echoed");
    std::fs::remove_file(&key).unwrap();
    std::os::unix::fs::symlink(scratch.path().join("jwks.json"), &key).unwrap();
    assert_eq!(door.tls_key_pem().bytes(), b"key-material-never-echoed");
    assert!(
        !format!("{door:?}").contains("key-material"),
        "the key bytes never print"
    );
    // A new admission of the swapped path is refused by the open itself.
    let error = load(&scratch, SSO_FILE_KEYS, VALID_TABLE).expect_err("a symlink is refused");
    assert_eq!(error.kind, HostConfigKind::RemoteDoor, "{error}");
    assert!(error.detail.contains("symlink"), "{error}");
}
