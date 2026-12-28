//! Story 22-1 — the Host configuration file and the standing cast.
//!
//! AC1 boots a real `maos serve` root and reads the cast back through `maosctl agents`
//! after a SIGTERM drain and after a SIGKILL. AC2 holds the key table to the env
//! registry. AC3 refuses every invalid file with a stable kind and a non-zero exit, with
//! no cast serving.
#![cfg(feature = "network")]
#![forbid(unsafe_code)]

use maos_bin::host_config::{
    parse_serve_args, CastSpirit, HostConfig, HostConfigKind, HOST_SETTINGS,
};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const BUTLER_MANIFEST: &str = "spirits/butler/manifest.toml";
const REVIEWER_MANIFEST: &str = "spirits/reviewer/manifest.toml";
/// Topology members are deterministic class Spirits (nash, observer), not butler.
const NASH_MANIFEST: &str = "spirits/nash/manifest.toml";
const OBSERVER_MANIFEST: &str = "spirits/observer/manifest.toml";
const BUTLER_CASSETTE: &str = "crates/maos-journey-test/cassettes/j-butler/on-idle-halt.json";
const READY_TIMEOUT: Duration = Duration::from_secs(60);

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("crates/<crate> has a workspace root")
        .to_path_buf()
}

fn maos() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_maos"))
}

fn maosctl() -> PathBuf {
    let path = maos().with_file_name("maosctl");
    assert!(
        path.is_file(),
        "maosctl not found at {} — run `cargo build -p maos-cli --bin maosctl` first",
        path.display()
    );
    path
}

fn scratch(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "maos-host-22-1-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("create scratch");
    dir
}

fn manifest(rel: &str) -> String {
    workspace_root().join(rel).to_string_lossy().into_owned()
}

fn write_config(dir: &Path, body: &str) -> PathBuf {
    let path = dir.join("host.toml");
    std::fs::write(&path, body).expect("write host.toml");
    path
}

fn kind_of(body: &str) -> HostConfigKind {
    let dir = scratch("kind");
    let path = write_config(&dir, body);
    let error = HostConfig::load(&path).expect_err("the file must be refused");
    let _ = std::fs::remove_dir_all(&dir);
    error.kind
}

/// A Host file (or a directory above it) the installer rule would reject, that sets a key which can
/// weaken a control, is reported by key name and never by value; a protected file is not.
#[test]
fn an_unprotected_host_file_that_sets_a_weakening_key_is_reported_by_key_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("exposure");
    let path = write_config(
        &dir,
        "[host]\naudit_keep_days = 4711\nhome = \"/srv/exposure-home\"\n",
    );
    let set = |mode: u32| std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode));
    let set_dir = |mode: u32| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode));
    set_dir(0o700).unwrap();
    set(0o600).unwrap();
    let config = HostConfig::load(&path).unwrap();
    assert_eq!(config.exposure(), None, "a protected file is not reported");
    set(0o666).unwrap();
    let exposure = config
        .exposure()
        .expect("a world-writable file is reported");
    assert_eq!(
        exposure.keys,
        ["home", "audit_keep_days"],
        "`home` moves the data root, with its holds and audit log"
    );
    let line = exposure.line();
    assert!(line.contains("audit_keep_days"), "{line}");
    assert!(
        !line.contains("4711") && !line.contains("exposure-home"),
        "{line}"
    );
    // A writable directory above a private file is the same exposure.
    set(0o600).unwrap();
    set_dir(0o777).unwrap();
    assert!(config.exposure().is_some(), "a writable ancestor");
    set_dir(0o700).unwrap();
    // A file that sets nothing which weakens a control is never reported.
    set(0o666).unwrap();
    std::fs::write(&path, "[host]\naudit_rotate_days = 7\n").unwrap();
    assert_eq!(HostConfig::load(&path).unwrap().exposure(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

// ── AC3: invalid files are typed refusals ───────────────────────────────────

#[test]
fn every_invalid_file_is_a_typed_refusal() {
    let butler = manifest(BUTLER_MANIFEST);
    let dir = scratch("ac3");
    let topology = dir.join("topology.toml");
    std::fs::write(
        &topology,
        "[topology]\n[[topology.spirits]]\nmanifest = \"x\"\n",
    )
    .unwrap();
    let no_section = dir.join("empty.toml");
    std::fs::write(&no_section, "name = \"x\"\n").unwrap();

    let missing = HostConfig::load(&dir.join("absent.toml")).expect_err("missing file");
    assert_eq!(missing.kind, HostConfigKind::Missing);
    assert_eq!(missing.kind.as_str(), "host_config_missing");

    let cases: Vec<(&str, String, HostConfigKind)> = vec![
        ("toml parse error", "[host\n".into(), HostConfigKind::Parse),
        (
            "unknown top-level key",
            "[host]\n[other]\n".into(),
            HostConfigKind::Parse,
        ),
        (
            "unknown host key",
            "[host]\nport = 1\n".into(),
            HostConfigKind::Parse,
        ),
        (
            "unknown cast key",
            format!("[[host.spirits]]\nmanifest = '{butler}'\nweight = 3\n"),
            HostConfigKind::Parse,
        ),
        (
            "a host key in a cast entry",
            format!("[[host.spirits]]\nmanifest = '{butler}'\nhost = 'b'\n"),
            HostConfigKind::CastHostKey,
        ),
        (
            "manifest and installed together",
            format!("[[host.spirits]]\nmanifest = '{butler}'\ninstalled = 'x'\n"),
            HostConfigKind::CastEntry,
        ),
        (
            "an empty cast entry",
            "[[host.spirits]]\n".into(),
            HostConfigKind::CastEntry,
        ),
        (
            "an unreadable manifest",
            "[[host.spirits]]\nmanifest = '/nonexistent/manifest.toml'\n".into(),
            HostConfigKind::CastEntry,
        ),
        (
            "a topology manifest as a member",
            format!("[[host.spirits]]\nmanifest = '{}'\n", topology.display()),
            HostConfigKind::CastEntry,
        ),
        (
            "a manifest with no class",
            format!("[[host.spirits]]\nmanifest = '{}'\n", no_section.display()),
            HostConfigKind::CastEntry,
        ),
        (
            "a relative home",
            "[host]\nhome = 'relative/home'\n".into(),
            HostConfigKind::Setting,
        ),
        (
            "a non-loopback door",
            "[host]\ndoor_bind = '0.0.0.0:7600'\n".into(),
            HostConfigKind::Setting,
        ),
        (
            "an invalid region",
            "[host]\nregion = 'EU WEST!'\n".into(),
            HostConfigKind::Setting,
        ),
        (
            "an unknown crypto provider",
            "[host]\ncrypto_provider = 'rot13'\n".into(),
            HostConfigKind::Setting,
        ),
        (
            "an unknown inference mode",
            "[host]\ninference_mode = 'guess'\n".into(),
            HostConfigKind::Setting,
        ),
    ];
    for (label, body, expected) in cases {
        let body = if body.starts_with("[[host.spirits]]") {
            // Entries live under `[host]`; the bare array form keeps each case one line.
            format!("[host]\n{body}")
        } else {
            body
        };
        assert_eq!(kind_of(&body), expected, "{label}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_valid_file_loads_its_cast_in_order() {
    let dir = scratch("valid");
    let body = format!(
        "[host]\nregion = 'eu-west'\ninference_mode = 'replay'\n\n\
         [[host.spirits]]\nmanifest = '{}'\n\n[[host.spirits]]\npath = '{}'\n\n\
         [[host.spirits]]\ninstalled = 'researcher'\n",
        manifest(BUTLER_MANIFEST),
        manifest(REVIEWER_MANIFEST)
    );
    let config = HostConfig::load(&write_config(&dir, &body)).expect("a valid file loads");
    let cast = config.cast();
    assert_eq!(cast.len(), 3);
    assert!(matches!(&cast[0], CastSpirit::Manifest(p) if p.ends_with("butler/manifest.toml")));
    assert!(matches!(&cast[1], CastSpirit::Manifest(p) if p.ends_with("reviewer/manifest.toml")));
    assert_eq!(cast[2], CastSpirit::Installed("researcher".into()));
    assert_eq!(
        config.manifest_entries().len(),
        2,
        "only manifest members are topology entries"
    );
    assert!(config.manifest_entries().iter().all(|e| e.host.is_none()));
    let topology = config.topology_toml();
    assert!(topology.contains("[[topology.spirits]]") && topology.contains("butler"));

    // Installed members come from the registry inventory; a missing name is a typed refusal.
    let inventory = vec![(
        "researcher".to_string(),
        PathBuf::from("/inventory/researcher"),
    )];
    assert_eq!(config.select_installed(inventory).unwrap().len(), 1);
    let error = config
        .select_installed(Vec::new())
        .expect_err("not installed");
    assert_eq!(error.kind, HostConfigKind::InstalledMissing);
    // A cast member boot refused refuses the whole Host.
    let refused = config.installed_refusal(&|name| (name == "researcher").then_some("signature"));
    assert_eq!(refused.unwrap_err().kind, HostConfigKind::InstalledRefused);
    assert!(config.installed_refusal(&|_| None).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn serve_args_take_exactly_one_config() {
    let args = |parts: &[&str]| parts.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        parse_serve_args(&args(&["--config", "h.toml"])).unwrap(),
        PathBuf::from("h.toml")
    );
    for bad in [
        &[][..],
        &["--config"],
        &["h.toml"],
        &["--config", "--x"],
        &["--config", "a", "b"],
    ] {
        assert!(parse_serve_args(&args(bad)).is_err(), "{bad:?}");
    }
}

// ── AC2: one documented key, one registered name ─────────────────────────────

#[test]
fn every_key_maps_to_one_registered_env_name_and_one_documented_key() {
    let registry =
        std::fs::read_to_string(workspace_root().join("crates/maos-bin/src/env_contract.rs"))
            .expect("env_contract.rs");
    let docs = std::fs::read_to_string(workspace_root().join("docs/maos.dev/run-maos.md"))
        .expect("run-maos.md");
    let mut seen_keys = std::collections::BTreeSet::new();
    let mut seen_envs = std::collections::BTreeSet::new();
    for (key, env, _) in HOST_SETTINGS {
        assert!(
            seen_keys.insert(*key) && seen_envs.insert(*env),
            "one key per name: {key}"
        );
        assert!(
            registry.contains(&format!("name: \"{env}\"")),
            "{key} maps to {env}, which env_contract.rs does not register"
        );
        assert!(
            docs.contains(&format!("`{key}`")) && docs.contains(&format!("`{env}`")),
            "run-maos.md must document the key `{key}` beside `{env}`"
        );
    }
}

#[test]
fn the_environment_overrides_a_key_and_never_stands_in_for_the_file() {
    let dir = scratch("env");
    let path = write_config(
        &dir,
        "[host]\nhome = '/srv/maos'\nregion = 'eu-west'\ninference_mode = 'replay'\n",
    );
    let config = HostConfig::load(&path).unwrap();
    let overlay = config.env_overlay(&|name| name == "MAOS_REGION_HOME");
    let names: Vec<&str> = overlay.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        ["MAOS_HOME", "MAOS_INFERENCE_MODE"],
        "a set name is never overwritten"
    );
    assert!(config.env_overlay(&|_| true).is_empty());

    // The environment cannot rescue a missing or invalid file.
    let bad = write_config(&dir, "[host]\nregion = 'EU WEST!'\n");
    let out = Command::new(maos())
        .args(["serve", "--config"])
        .arg(&bad)
        .env("HOME", &dir)
        .env("MAOS_HOME", dir.join("home"))
        .env("MAOS_REGION_HOME", "eu-west")
        .output()
        .expect("run maos serve");
    assert_eq!(out.status.code(), Some(78));
    assert!(String::from_utf8_lossy(&out.stderr).contains("host_config_setting"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_older_file_that_disagrees_refuses_the_boot() {
    let dir = scratch("older");
    let path = write_config(
        &dir,
        "[host]\nregion = 'eu-west'\ncrypto_provider = 'ring'\n",
    );
    let config = HostConfig::load(&path).unwrap();
    let env = |_: &str| None;
    let operator = |tag: &str| format!("[region]\nhome_region = \"{tag}\"\n");
    assert!(config
        .reconcile_older_files(&env, Some(&operator("EU-West")), None)
        .is_ok());
    assert!(config.reconcile_older_files(&env, None, None).is_ok());
    let error = config
        .reconcile_older_files(&env, Some(&operator("us-east")), None)
        .expect_err("operator.toml disagrees");
    assert_eq!(error.kind, HostConfigKind::OlderFile);
    let recorded = "[crypto]\nprovider = \"other\"\n";
    let error = config
        .reconcile_older_files(&env, None, Some(recorded))
        .expect_err("config.toml records another provider");
    assert_eq!(error.kind, HostConfigKind::OlderFile);

    // The same through the binary: the boot is refused before anything serves.
    let home = dir.join("home");
    std::fs::create_dir_all(dir.join(".config/maos")).unwrap();
    std::fs::write(dir.join(".config/maos/operator.toml"), operator("us-east")).unwrap();
    let out = Command::new(maos())
        .args(["serve", "--config"])
        .arg(&path)
        .env("HOME", &dir)
        .env("MAOS_HOME", &home)
        .env_remove("MAOS_REGION_HOME")
        .output()
        .expect("run maos serve");
    assert_eq!(out.status.code(), Some(78));
    assert!(String::from_utf8_lossy(&out.stderr).contains("host_config_older_file_disagrees"));
    let _ = std::fs::remove_dir_all(&dir);
}

// ── AC3 through the binary: exit code, stable kind, nothing serving ───────────

#[test]
fn the_binary_refuses_bad_files_with_a_kind_and_serves_nothing() {
    let dir = scratch("bin");
    let butler = manifest(BUTLER_MANIFEST);
    let cases = [
        ("host_config_missing", None),
        ("host_config_parse", Some("[host\n".to_string())),
        (
            "host_config_cast_host_key",
            Some(format!("[host]\n[[host.spirits]]\nmanifest = '{butler}'\nhost = 'b'\n")),
        ),
        // A valid first member followed by a failing one: no partial cast is left serving.
        (
            "host_config_cast_entry",
            Some(format!(
                "[host]\n[[host.spirits]]\nmanifest = '{butler}'\n[[host.spirits]]\nmanifest = '/nonexistent.toml'\n"
            )),
        ),
        (
            "host_config_installed_missing",
            Some("[host]\n[[host.spirits]]\ninstalled = 'not-installed'\n".to_string()),
        ),
    ];
    for (kind, body) in cases {
        let home = dir.join(format!("home-{kind}"));
        std::fs::create_dir_all(&home).unwrap();
        let path = match body {
            Some(body) => write_config(&dir, &body),
            None => dir.join("absent.toml"),
        };
        let mut child = Command::new(maos())
            .args(["serve", "--config"])
            .arg(&path)
            .env("HOME", &dir)
            .env("MAOS_HOME", &home)
            .env("XDG_DATA_HOME", dir.join("xdg"))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn maos serve");
        let deadline = Instant::now() + Duration::from_secs(30);
        let status = loop {
            if let Some(status) = child.try_wait().expect("poll") {
                break status;
            }
            assert!(
                Instant::now() < deadline,
                "{kind}: the refusal must be prompt, not a serve"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut stderr = String::new();
        child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut stderr)
            .unwrap();
        assert_eq!(status.code(), Some(78), "{kind}: {stderr}");
        assert!(
            stderr.contains(&format!("maos serve: {kind}")),
            "{kind}: {stderr}"
        );
        assert!(
            !stderr.contains("continuous serving loop"),
            "{kind}: a cast must not serve"
        );
        assert!(
            !home.join("control.json").exists(),
            "{kind}: no door may be published for a refused file"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// ── Story 22-6 (D-22-6-08 A): the audit-store policy keys ───────────────────

#[test]
fn audit_policy_keys_reach_their_registered_names_and_keep_days_has_a_floor() {
    let dir = scratch("audit-policy");
    let path = write_config(
        &dir,
        "[host]\naudit_rotate_bytes = 1048576\naudit_rotate_days = '7'\naudit_keep_days = 184\n",
    );
    let config = HostConfig::load(&path).expect("integers and strings are both accepted");
    let overlay = config.env_overlay(&|_| false);
    assert_eq!(
        overlay,
        [
            ("MAOS_AUDIT_ROTATE_BYTES", "1048576".to_string()),
            ("MAOS_AUDIT_ROTATE_DAYS", "7".to_string()),
            ("MAOS_AUDIT_KEEP_DAYS", "184".to_string()),
        ]
    );
    assert!(
        config
            .env_overlay(&|name| name == "MAOS_AUDIT_ROTATE_BYTES")
            .iter()
            .all(|(name, _)| *name != "MAOS_AUDIT_ROTATE_BYTES"),
        "a set name is never overwritten"
    );
    for (body, why) in [
        ("audit_keep_days = 183", "one day under the 184-day floor"),
        ("audit_keep_days = 89", "the old 90-day floor is gone"),
        ("audit_keep_days = 0", "zero"),
        ("audit_rotate_bytes = 0", "zero"),
        ("audit_rotate_days = -1", "negative"),
        ("audit_rotate_days = 'soon'", "not a number"),
    ] {
        assert_eq!(
            kind_of(&format!("[host]\n{body}\n")),
            HostConfigKind::Setting,
            "{why}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_keep_days_below_the_floor_refuses_the_binary_with_host_config_setting() {
    let dir = scratch("keep-floor");
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let path = write_config(&dir, "[host]\naudit_keep_days = 30\n");
    let out = Command::new(maos())
        .args(["serve", "--config"])
        .arg(&path)
        .env("HOME", &dir)
        .env("MAOS_HOME", &home)
        .env("XDG_DATA_HOME", dir.join("xdg"))
        .env_remove("MAOS_AUDIT_KEEP_DAYS")
        .output()
        .expect("run maos serve");
    assert_eq!(out.status.code(), Some(78));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("host_config_setting"), "{stderr}");
    assert!(stderr.contains("audit_keep_days"), "{stderr}");
    assert!(
        stderr.contains("184"),
        "the refusal names the floor: {stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// E36-REQ-36 (story 36.5): 183 refuses to boot naming the key and 184; 184 boots; the same two
/// values arrive through `MAOS_AUDIT_KEEP_DAYS`, and a held variable below the floor refuses a
/// file that is itself fine (a Host upgraded with the variable set).
///
/// PLANTED RED: leave `KEEP_FLOOR_DAYS` at 90: the 183 cases boot and this test fails.
#[test]
fn the_retention_floor_is_184_in_the_file_and_in_the_environment() {
    let dir = scratch("floor-184");
    let no_env = |_: &str| None::<String>;
    let held = |value: &'static str| {
        move |name: &str| (name == "MAOS_AUDIT_KEEP_DAYS").then(|| value.to_string())
    };
    let file = |body: &str| write_config(&dir, body);

    for value in [0u64, 90, 183] {
        let path = file(&format!("[host]\naudit_keep_days = {value}\n"));
        let error = HostConfig::load_with(&path, &no_env).expect_err("below the floor");
        assert_eq!(error.kind, HostConfigKind::Setting, "{value}");
        if value != 0 {
            let text = error.to_string();
            assert!(text.contains("audit_keep_days"), "{text}");
            assert!(text.contains("184"), "{text}");
        }
    }
    let path = file("[host]\naudit_keep_days = 184\n");
    HostConfig::load_with(&path, &no_env).expect("184 boots");
    let path = file("[host]\n");
    HostConfig::load_with(&path, &no_env).expect("unset boots and keeps everything");

    // The environment: the same rule, whether the file is silent or itself fine.
    for body in ["[host]\n", "[host]\naudit_keep_days = 365\n"] {
        let path = file(body);
        for value in ["90", "183"] {
            let error = HostConfig::load_with(&path, &held(value))
                .expect_err("a held variable below the floor");
            assert_eq!(error.kind, HostConfigKind::Setting, "{body} {value}");
            assert!(error.to_string().contains("184"), "{error}");
        }
        HostConfig::load_with(&path, &held("184")).expect("184 in the environment boots");
        HostConfig::load_with(&path, &held("")).expect("an empty variable is unset");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A Host upgraded with the variable at 90 and a fine file refuses to start.
#[test]
fn a_held_keep_days_below_the_floor_refuses_the_binary_even_with_a_fine_file() {
    let dir = scratch("keep-env-floor");
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let path = write_config(&dir, "[host]\naudit_keep_days = 365\n");
    let out = Command::new(maos())
        .args(["serve", "--config"])
        .arg(&path)
        .env("HOME", &dir)
        .env("MAOS_HOME", &home)
        .env("XDG_DATA_HOME", dir.join("xdg"))
        .env("MAOS_AUDIT_KEEP_DAYS", "90")
        .output()
        .expect("run maos serve");
    assert_eq!(out.status.code(), Some(78));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("host_config_setting"), "{stderr}");
    assert!(stderr.contains("184"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

// ── AC1: the same cast after SIGTERM and after SIGKILL ──────────────────────

struct Host {
    dir: PathBuf,
    home: PathBuf,
    config: PathBuf,
    child: Option<Child>,
}

impl Host {
    fn new() -> Self {
        let dir = scratch("serve");
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let init = Command::new(maos())
            .arg("init")
            .env("HOME", &dir)
            .env("MAOS_HOME", &home)
            .env("XDG_DATA_HOME", dir.join("xdg"))
            .current_dir(workspace_root())
            .output()
            .expect("run maos init");
        assert!(
            init.status.success(),
            "{}",
            String::from_utf8_lossy(&init.stderr)
        );
        let config = write_config(
            &dir,
            &format!(
                "[host]\ninference_mode = 'replay'\n\n[[host.spirits]]\nmanifest = '{}'\n\n\
                 [[host.spirits]]\nmanifest = '{}'\n",
                manifest(NASH_MANIFEST),
                manifest(OBSERVER_MANIFEST)
            ),
        );
        Self {
            dir,
            home,
            config,
            child: None,
        }
    }

    fn command(&self, program: PathBuf) -> Command {
        let mut command = Command::new(program);
        command
            .env("HOME", &self.dir)
            .env("MAOS_HOME", &self.home)
            .env("XDG_DATA_HOME", self.dir.join("xdg"))
            .env("MAOS_NOTIFY_DISABLE", "1")
            .env(
                "MAOS_OPERATOR_POLICY_FILE",
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/tests/fixtures/operator-permit-all.cedar"
                ),
            )
            .env_remove("MAOS_INFERENCE_MODE")
            .current_dir(workspace_root());
        command
    }

    fn boot(&mut self) {
        let child = self
            .command(maos())
            .args(["serve", "--config"])
            .arg(&self.config)
            .env("MAOS_REPLAY_CASSETTE", BUTLER_CASSETTE)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn maos serve");
        self.child = Some(child);
    }

    /// `maosctl agents` lines, sorted: the operator's read-back of the cast.
    fn agents(&self) -> Vec<String> {
        let out = self
            .command(maosctl())
            .arg("agents")
            .output()
            .expect("run maosctl");
        if !out.status.success() {
            return Vec::new();
        }
        // Story 22-5 widened the line to `id pid state form originator task age spend`; the
        // 22-1 read-back is the id and the state (the pid and age change across a restart).
        let mut lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|line| {
                let mut fields = line.split('\t');
                format!(
                    "{}\t{}",
                    fields.next().unwrap_or_default(),
                    fields.nth(1).unwrap_or_default()
                )
            })
            .collect();
        lines.sort();
        lines
    }

    fn await_cast(&mut self) -> Vec<String> {
        let deadline = Instant::now() + READY_TIMEOUT;
        while Instant::now() < deadline {
            let agents = self.agents();
            if agents.len() == 2 && agents.iter().all(|line| line.ends_with("\tRunning")) {
                return agents;
            }
            if let Some(status) = self
                .child
                .as_mut()
                .and_then(|c| c.try_wait().ok().flatten())
            {
                panic!("maos serve exited early: {status}");
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        panic!(
            "the cast never came up Running; last read-back: {:?}",
            self.agents()
        );
    }

    fn stop(&mut self, signal: &str) {
        let mut child = self.child.take().expect("a running host");
        Command::new("kill")
            .args([signal, &child.id().to_string()])
            .status()
            .unwrap();
        let _ = child.wait();
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn serve_brings_the_declared_cast_back_after_sigterm_and_after_sigkill() {
    let mut host = Host::new();
    host.boot();
    let first = host.await_cast();
    assert_eq!(
        first
            .iter()
            .map(|l| l.split('\t').next().unwrap())
            .collect::<Vec<_>>(),
        ["nash", "observer"],
        "exactly the file's cast: {first:?}"
    );

    host.stop("-TERM");
    assert!(host.agents().is_empty(), "a drained Host answers no agents");
    host.boot();
    assert_eq!(
        host.await_cast(),
        first,
        "the same cast after a SIGTERM drain"
    );

    host.stop("-KILL");
    host.boot();
    assert_eq!(host.await_cast(), first, "the same cast after a SIGKILL");
    host.stop("-TERM");
}

// ── E35 A0 (R6-3..6, R7-1): lists, SSO modes, the budget policy key, one effective view ─────────

mod e35_settings {
    use super::*;
    use maos_bin::budget_policy::BudgetPolicy;
    use maos_bin::effective_settings::EffectiveSettings;
    use maos_bin::enterprise_identity::{build_sso_identity, SsoDownReason, SsoEnv};
    use std::ffi::OsString;
    use std::os::unix::fs::{symlink, PermissionsExt};

    /// ES256 fixture (P-256, `kid` k1) the existing SSO tests use.
    const JWKS: &str = r#"{"keys":[{"kty":"EC","crv":"P-256","kid":"k1","alg":"ES256","use":"sig","x":"ST8AiSRibQ2P4pD20pTvInCuo0kq20KbfcxSquutngk","y":"qQ6YLd3Wq-QnErsX4PAyl_3-UH134w7pm9UetwzHR6M"}]}"#;
    const ISSUER: &str = "https://idp.example";

    fn env_of<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_string())
        }
    }

    fn load(dir: &Path, body: &str, env: &[(&str, &str)]) -> Result<HostConfig, HostConfigKind> {
        let path = write_config(dir, body);
        HostConfig::load_with(&path, &env_of(env)).map_err(|error| error.kind)
    }

    fn refusal(
        dir: &Path,
        body: &str,
        env: &[(&str, &str)],
    ) -> maos_bin::host_config::HostConfigError {
        let path = write_config(dir, body);
        HostConfig::load_with(&path, &env_of(env)).expect_err("the file is refused")
    }

    fn view(config: &HostConfig, env: &[(&str, &str)]) -> EffectiveSettings {
        config.effective_settings(EffectiveSettings::from_vars(
            env.iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string())),
        ))
    }

    fn sso_env(view: &EffectiveSettings) -> SsoEnv {
        SsoEnv::from_lookup(|name| view.get(name).map(OsString::from))
    }

    fn build_ok(env: &SsoEnv) {
        build_sso_identity(env, &|| {
            Err(SsoDownReason::Outbound("no discovery in this test"))
        })
        .map(|_| ())
        .expect("the verifier builds");
    }

    /// R6-3: every key carries one class, `warn` appears nowhere yet, and the new keys are `closed`
    /// or `default` as the C-2 table says (the exhaustive table is the unit test in `host_config`).
    #[test]
    fn r6_3_absent_classes_cover_every_key() {
        use maos_bin::host_config::Absent;
        let class_of = |key: &str| HOST_SETTINGS.iter().find(|s| s.0 == key).map(|s| s.2);
        for key in [
            "door_bind",
            "budget_policy_file",
            "sso_issuers",
            "sso_audience",
            "sso_jwks_file",
            "sso_discovery_issuer",
        ] {
            assert_eq!(class_of(key), Some(Absent::Closed), "{key}");
        }
        assert_eq!(class_of("sso_algs"), Some(Absent::Default("RS256,ES256")));
        // Story 35.4: `budget_refusal` is the one `warn` key (SQ-4).
        assert_eq!(class_of("budget_refusal"), Some(Absent::Warn));
        assert!(HOST_SETTINGS
            .iter()
            .all(|s| s.2 != Absent::Warn || s.0 == "budget_refusal"));
    }

    /// AC1 and AC2 (load): the key reaches `MAOS_BUDGET_REFUSAL`, a set variable wins, and a value
    /// other than `warn` or `refuse`, or an empty one, is refused as `host_config_setting`.
    #[test]
    fn budget_refusal_reaches_its_name_the_variable_wins_and_a_bad_value_is_refused() {
        let dir = scratch("refusal-key");
        let body = "[host]\nbudget_refusal = 'refuse'\n";
        let config = load(&dir, body, &[]).unwrap();
        assert_eq!(
            view(&config, &[]).get("MAOS_BUDGET_REFUSAL"),
            Some("refuse")
        );
        let env = [("MAOS_BUDGET_REFUSAL", "warn")];
        assert_eq!(
            view(&load(&dir, body, &env).unwrap(), &env).get("MAOS_BUDGET_REFUSAL"),
            Some("warn"),
            "the variable beats the key"
        );
        for bad in ["", "Refuse", "off", "warn "] {
            assert_eq!(
                load(&dir, &format!("[host]\nbudget_refusal = {bad:?}\n"), &[]).unwrap_err(),
                HostConfigKind::Setting,
                "{bad:?}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// AC2 and AC12 (boot): an invalid or empty `MAOS_BUDGET_REFUSAL`, and `refuse` with no budget
    /// policy file (key and variable both absent), refuse `maos serve` with a typed 78 before any
    /// store opens; under `maos run` the same invalid value refuses the run.
    #[test]
    fn an_invalid_switch_or_refuse_without_a_policy_refuses_the_boot_before_any_store() {
        let dir = scratch("refusal-boot");
        let plain = write_config(&dir, "[host]\n");
        let refuse = write_config(&dir, "[host]\nbudget_refusal = 'refuse'\n");
        let serve = |config: &Path, var: Option<&str>| {
            let mut command = Command::new(maos());
            command
                .args(["serve", "--config"])
                .arg(config)
                .env("HOME", &dir)
                .env("MAOS_HOME", dir.join("home"))
                .env_remove("MAOS_BUDGET_POLICY_FILE");
            match var {
                Some(value) => command.env("MAOS_BUDGET_REFUSAL", value),
                None => command.env_remove("MAOS_BUDGET_REFUSAL"),
            };
            command.output().expect("run maos serve")
        };
        for (config, var) in [(&plain, Some("bogus")), (&plain, Some("")), (&refuse, None)] {
            let out = serve(config, var);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert_eq!(out.status.code(), Some(78), "{var:?}: {stderr}");
            assert!(stderr.contains("host_config_setting"), "{var:?}: {stderr}");
            assert!(!dir.join("home").exists(), "{var:?}: no store opened");
        }
        let out = Command::new(maos())
            .arg("run")
            .arg(workspace_root().join(BUTLER_MANIFEST))
            .env("HOME", &dir)
            .env("MAOS_HOME", dir.join("home"))
            .env_remove("MAOS_BUDGET_POLICY_FILE")
            .env("MAOS_BUDGET_REFUSAL", "bogus")
            .output()
            .expect("run maos run");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{stderr}");
        assert!(stderr.contains("MAOS_BUDGET_REFUSAL"), "{stderr}");
        assert!(!dir.join("home").exists(), "maos run opened no store");
        let out = Command::new(maos())
            .arg("run")
            .arg(workspace_root().join(BUTLER_MANIFEST))
            .env("HOME", &dir)
            .env("MAOS_HOME", dir.join("home"))
            .env_remove("MAOS_BUDGET_POLICY_FILE")
            .env("MAOS_BUDGET_REFUSAL", "refuse")
            .output()
            .expect("run maos run");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{stderr}");
        assert!(stderr.contains("MAOS_BUDGET_POLICY_FILE"), "{stderr}");
        assert!(
            !dir.join("home").exists(),
            "refuse without a policy opened no store"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R6-4: a list reaches its name joined with `,` in order; a comma element, an empty array,
    /// an empty element and a bare string are each refused with `host_config_setting`.
    #[test]
    fn r6_4_a_list_key_is_joined_in_order_and_a_comma_element_is_refused() {
        let dir = scratch("list");
        let body = format!(
            "[host]\nsso_issuers = ['{ISSUER}', 'https://b.example']\nsso_audience = 'a'\nsso_jwks_file = 'jwks.json'\n"
        );
        std::fs::write(dir.join("jwks.json"), JWKS).unwrap();
        let config = load(&dir, &body, &[]).expect("loads");
        let overlay = config.env_overlay(&|_| false);
        let issuers = overlay.iter().find(|(name, _)| *name == "MAOS_SSO_ISSUERS");
        assert_eq!(
            issuers.map(|(_, value)| value.as_str()),
            Some("https://idp.example,https://b.example")
        );
        for bad in [
            "sso_issuers = ['a,b']",
            "sso_issuers = []",
            "sso_issuers = ['']",
            "sso_issuers = 'a'",
            "sso_algs = 'RS256'",
            "audit_keep_days = ['90']",
        ] {
            let body = format!("[host]\n{bad}\nsso_audience = 'a'\nsso_jwks_file = 'jwks.json'\n");
            assert_eq!(
                load(&dir, &body, &[]).unwrap_err(),
                HostConfigKind::Setting,
                "{bad}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R6-5: disabled, static, discovery; the effective verifier configuration equals the one
    /// the `MAOS_SSO_*` names give, and the environment wins.
    #[test]
    fn r6_5_the_effective_sso_configuration_equals_the_environment_driven_one() {
        let dir = scratch("sso");
        std::fs::write(dir.join("jwks.json"), JWKS).unwrap();

        // disabled: no sso_* key; nothing reaches an SSO name, and an env-only setup is untouched.
        let none = load(
            &dir,
            "[host]\nregion = 'eu-west'\n",
            &[("MAOS_SSO_ISSUERS", ISSUER)],
        )
        .expect("a file with no sso_* key never judges the SSO environment");
        assert!(view(&none, &[]).get("MAOS_SSO_ISSUERS").is_none());

        // static: file keys against the same values given as environment names.
        let body = format!(
            "[host]\nsso_issuers = ['{ISSUER}']\nsso_audience = 'maos'\nsso_jwks_file = 'jwks.json'\n"
        );
        let from_file = view(&load(&dir, &body, &[]).unwrap(), &[]);
        let from_env = EffectiveSettings::from_vars([
            ("MAOS_SSO_ISSUERS".to_string(), ISSUER.to_string()),
            ("MAOS_SSO_AUDIENCE".to_string(), "maos".to_string()),
            ("MAOS_SSO_JWKS".to_string(), JWKS.to_string()),
        ]);
        let (file_sso, env_sso) = (sso_env(&from_file), sso_env(&from_env));
        assert_eq!(format!("{file_sso:?}"), format!("{env_sso:?}"));
        assert!(
            file_sso.algs.is_none(),
            "absent algs: the verifier's RS256,ES256"
        );
        build_ok(&file_sso);
        build_ok(&env_sso);

        // discovery: the tuning knobs reach their names; the verifier is not started here.
        let body = format!(
            "[host]\nsso_issuers = ['{ISSUER}']\nsso_audience = 'maos'\nsso_discovery_issuer = '{ISSUER}'\nsso_jwks_ttl_secs = 600\nsso_algs = ['ES256']\n"
        );
        let from_file = view(&load(&dir, &body, &[]).unwrap(), &[]);
        let from_env = EffectiveSettings::from_vars([
            ("MAOS_SSO_ISSUERS".to_string(), ISSUER.to_string()),
            ("MAOS_SSO_AUDIENCE".to_string(), "maos".to_string()),
            ("MAOS_SSO_DISCOVERY_ISSUER".to_string(), ISSUER.to_string()),
            ("MAOS_SSO_JWKS_TTL_SECS".to_string(), "600".to_string()),
            ("MAOS_SSO_ALGS".to_string(), "ES256".to_string()),
        ]);
        assert_eq!(
            format!("{:?}", sso_env(&from_file)),
            format!("{:?}", sso_env(&from_env))
        );

        // a set variable beats its key, and fills what the file leaves out.
        let body = "[host]\nsso_issuers = ['https://file.example']\nsso_audience = 'file'\nsso_jwks_file = 'jwks.json'\n";
        let env = [("MAOS_SSO_AUDIENCE", "env"), ("MAOS_SSO_ISSUERS", ISSUER)];
        let config = load(&dir, body, &env).unwrap();
        let effective = view(&config, &env);
        assert_eq!(effective.get("MAOS_SSO_AUDIENCE"), Some("env"));
        assert_eq!(effective.get("MAOS_SSO_ISSUERS"), Some(ISSUER));
        assert_eq!(effective.get("MAOS_SSO_JWKS"), Some(JWKS));
        let partial = "[host]\nsso_audience = 'maos'\nsso_jwks_file = 'jwks.json'\n";
        load(&dir, partial, &[("MAOS_SSO_ISSUERS", ISSUER)]).expect("env supplies the issuers");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R6-5 (refusals): every other combination, a JWKS file that is too large, not JSON or
    /// missing, and an empty or non-numeric value each refuse with `host_config_setting`.
    #[test]
    fn r6_5_invalid_sso_combinations_and_jwks_files_refuse_the_boot() {
        let dir = scratch("sso-bad");
        std::fs::write(dir.join("jwks.json"), JWKS).unwrap();
        std::fs::write(dir.join("notjson.json"), "not json").unwrap();
        let pad = "x".repeat(64 * 1024 + 1);
        std::fs::write(
            dir.join("big.json"),
            format!("{{\"keys\":[],\"pad\":\"{pad}\"}}"),
        )
        .unwrap();
        let issuers = format!("sso_issuers = ['{ISSUER}']");
        let jwks = "sso_jwks_file = 'jwks.json'";
        let discovery = format!("sso_discovery_issuer = '{ISSUER}'");
        for (body, expect, why) in [
            (issuers.clone(), "MAOS_SSO_JWKS absent", "issuers only"),
            (
                "sso_audience = 'a'".to_string(),
                "MAOS_SSO_JWKS absent",
                "audience only",
            ),
            (
                format!("{issuers}\nsso_audience = 'a'"),
                "MAOS_SSO_JWKS absent",
                "no key source",
            ),
            (
                format!("{issuers}\nsso_audience = 'a'\n{jwks}\n{discovery}"),
                "sso_key_sources_exclusive",
                "both key sources",
            ),
            (
                format!("{issuers}\nsso_audience = 'a'\n{jwks}\nsso_jwks_ttl_secs = 60"),
                "sso_tuning_without_discovery",
                "tuning without discovery",
            ),
            (
                format!("sso_audience = 'a'\n{jwks}"),
                "MAOS_SSO_ISSUERS absent",
                "no issuers",
            ),
            (
                format!("{issuers}\n{jwks}"),
                "MAOS_SSO_AUDIENCE absent",
                "no audience",
            ),
            (
                format!("{issuers}\nsso_audience = 'a'\nsso_jwks_file = 'big.json'"),
                "larger than",
                "jwks over 64 KiB",
            ),
            (
                format!("{issuers}\nsso_audience = 'a'\nsso_jwks_file = 'notjson.json'"),
                "not JSON",
                "jwks not json",
            ),
            (
                format!("{issuers}\nsso_audience = 'a'\nsso_jwks_file = 'absent.json'"),
                "cannot read",
                "jwks missing",
            ),
            (
                format!("{issuers}\nsso_audience = ''\n{jwks}"),
                "must not be empty",
                "empty audience",
            ),
            (
                format!("sso_audience = 'a'\n{issuers}\n{discovery}\nsso_jwks_ttl_secs = 'soon'"),
                "whole number of seconds",
                "non-numeric tuning",
            ),
        ] {
            let error = refusal(&dir, &format!("[host]\n{body}\n"), &[]);
            assert_eq!(error.kind, HostConfigKind::Setting, "{why}");
            assert!(error.detail.contains(expect), "{why}: {}", error.detail);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R6-6: the key gives `MAOS_BUDGET_POLICY_FILE` the same value, the set name wins, an empty
    /// path is refused at load, and the protections of the one reader still apply to what it names.
    #[test]
    fn r6_6_budget_policy_file_reaches_its_name_and_keeps_the_reader_protections() {
        let dir = scratch("budget");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let policy = dir.join("budget.json");
        std::fs::write(
            &policy,
            serde_json::json!({
                "version": 1, "delta_ms": 1000, "max_admissions": 2, "max_outstanding": 1,
                "max_attempt_micro_usd": 1000,
                "prices": [{"provider":"local","model":"m","in_micro_per_1k":7,"out_micro_per_1k":13,"max_input_tokens":1000,"default":true}],
                "budgets": [{"spirit":"s1","limit_micro_usd":100}],
            })
            .to_string(),
        )
        .unwrap();
        std::fs::set_permissions(&policy, std::fs::Permissions::from_mode(0o600)).unwrap();

        let config = load(&dir, "[host]\nbudget_policy_file = 'budget.json'\n", &[]).unwrap();
        let effective = view(&config, &[]);
        let named = effective.get("MAOS_BUDGET_POLICY_FILE").expect("filled");
        assert_eq!(
            Path::new(named),
            policy,
            "a relative path resolves from the Host file"
        );
        let read = |value: &str| BudgetPolicy::from_var(Some(OsString::from(value)));
        assert!(read(named).expect("protected").is_some());

        // The same file named by the variable reads the same policy.
        let env = [("MAOS_BUDGET_POLICY_FILE", "/nonexistent/policy.json")];
        let over = view(
            &load(&dir, "[host]\nbudget_policy_file = 'budget.json'\n", &env).unwrap(),
            &env,
        );
        assert_eq!(
            over.get("MAOS_BUDGET_POLICY_FILE"),
            Some("/nonexistent/policy.json")
        );
        assert!(
            load(&dir, "[host]\nbudget_policy_file = 'budget.json'\n", &env)
                .unwrap()
                .env_overlay(&|name| name == "MAOS_BUDGET_POLICY_FILE")
                .is_empty()
        );

        assert_eq!(
            load(&dir, "[host]\nbudget_policy_file = ''\n", &[]).unwrap_err(),
            HostConfigKind::Setting
        );
        assert_eq!(
            load(&dir, "[host]\nbudget_policy_file = ['a']\n", &[]).unwrap_err(),
            HostConfigKind::Parse
        );

        std::fs::set_permissions(&policy, std::fs::Permissions::from_mode(0o666)).unwrap();
        assert!(read(named).is_err(), "world-writable");
        std::fs::set_permissions(&policy, std::fs::Permissions::from_mode(0o660)).unwrap();
        assert!(read(named).is_err(), "group-writable");
        std::fs::set_permissions(&policy, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.join("link.json");
        symlink(&policy, &link).unwrap();
        assert!(read(link.to_str().unwrap()).is_err(), "symlink");
        let big = dir.join("big.json");
        std::fs::write(&big, vec![b' '; 256 * 1024 + 1]).unwrap();
        std::fs::set_permissions(&big, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(read(big.to_str().unwrap()).is_err(), "oversize");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R7-1 (view): the view a leg receives is the process environment with the boot overlay
    /// applied: applying the overlay to a map of the environment gives exactly the view.
    #[test]
    fn r7_1_the_effective_view_equals_the_environment_after_the_boot_overlay() {
        let dir = scratch("view");
        let config = load(
            &dir,
            "[host]\nhome = '/srv/maos'\nregion = 'eu-west'\ninference_mode = 'replay'\n",
            &[],
        )
        .unwrap();
        let env = [
            ("MAOS_REGION_HOME", "us-east"),
            ("MAOS_OTHER_SET", "1"),
            ("PATH", "/bin"),
        ];
        let mut applied: std::collections::BTreeMap<String, String> = env
            .iter()
            .filter(|(name, _)| name.starts_with("MAOS_"))
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        for (name, value) in config.env_overlay(&|name| applied.contains_key(name)) {
            applied.insert(name.to_string(), value);
        }
        assert_eq!(view(&config, &env), EffectiveSettings::from_vars(applied));
        assert_eq!(view(&config, &env).get("MAOS_REGION_HOME"), Some("us-east"));
        assert_eq!(view(&config, &env).get("MAOS_HOME"), Some("/srv/maos"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every sso key: the file value alone reaches its `MAOS_SSO_*` name, and a set variable wins.
    #[test]
    fn r6_5_every_sso_key_reaches_its_name_and_a_set_variable_wins() {
        let dir = scratch("sso-keys");
        std::fs::write(dir.join("jwks.json"), JWKS).unwrap();
        let static_body = format!(
            "[host]\nsso_issuers = ['{ISSUER}']\nsso_audience = 'maos'\nsso_jwks_file = 'jwks.json'\nsso_algs = ['ES256']\n"
        );
        let discovery_body = format!(
            "[host]\nsso_issuers = ['{ISSUER}']\nsso_audience = 'maos'\nsso_discovery_issuer = '{ISSUER}'\nsso_jwks_ttl_secs = 600\nsso_jwks_min_refresh_secs = 20\n"
        );
        for (body, name, from_file) in [
            (&static_body, "MAOS_SSO_ISSUERS", ISSUER),
            (&static_body, "MAOS_SSO_AUDIENCE", "maos"),
            (&static_body, "MAOS_SSO_JWKS", JWKS),
            (&static_body, "MAOS_SSO_ALGS", "ES256"),
            (&discovery_body, "MAOS_SSO_DISCOVERY_ISSUER", ISSUER),
            (&discovery_body, "MAOS_SSO_JWKS_TTL_SECS", "600"),
            (&discovery_body, "MAOS_SSO_JWKS_MIN_REFRESH_SECS", "20"),
        ] {
            let config = load(&dir, body, &[]).unwrap();
            assert_eq!(
                view(&config, &[]).get(name),
                Some(from_file),
                "{name} from the file"
            );
            let env = [(name, "from-env")];
            let config = load(&dir, body, &env).unwrap();
            assert_eq!(
                view(&config, &env).get(name),
                Some("from-env"),
                "{name} from the variable"
            );
            assert!(config
                .env_overlay(&|n| n == name)
                .iter()
                .all(|(n, _)| *n != name));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A relative `--config` path still gives the protected readers an absolute path.
    #[test]
    fn a_relative_config_path_resolves_path_keys_to_absolute_paths() {
        let rel = PathBuf::from(format!("e35-rel-{}", std::process::id()));
        std::fs::create_dir_all(&rel).unwrap();
        std::fs::write(rel.join("budget.json"), "{}").unwrap();
        let host = rel.join("host.toml");
        std::fs::write(&host, "[host]\nbudget_policy_file = 'budget.json'\n").unwrap();
        let config = HostConfig::load_with(&host, &|_| None).unwrap();
        let value = view(&config, &[])
            .get("MAOS_BUDGET_POLICY_FILE")
            .map(PathBuf::from);
        let expected = std::env::current_dir()
            .unwrap()
            .join(&rel)
            .join("budget.json");
        let _ = std::fs::remove_dir_all(&rel);
        assert_eq!(value, Some(expected));
    }

    /// A NUL byte in any value would panic `set_var`; it is a `host_config_setting` refusal.
    #[test]
    fn a_nul_byte_in_a_value_is_refused() {
        let dir = scratch("nul");
        for body in [
            "home = \"/a\\u0000b\"",
            "sso_issuers = [\"a\\u0000b\"]\nsso_audience = 'a'\nsso_discovery_issuer = 'x'",
        ] {
            assert_eq!(
                load(&dir, &format!("[host]\n{body}\n"), &[]).unwrap_err(),
                HostConfigKind::Setting,
                "{body}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A budget policy that is missing is a typed refusal, exit 78, before any store opens.
    #[test]
    fn a_missing_budget_policy_refuses_serve_with_a_typed_78() {
        let dir = scratch("budget-boot");
        let path = write_config(&dir, "[host]\nbudget_policy_file = 'absent.json'\n");
        let out = Command::new(maos())
            .args(["serve", "--config"])
            .arg(&path)
            .env("HOME", &dir)
            .env("MAOS_HOME", dir.join("home"))
            .output()
            .expect("run maos serve");
        assert_eq!(out.status.code(), Some(78));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("host_config_setting"), "{stderr}");
        assert!(!dir.join("home").exists(), "no store opened");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Story 35.6 AC1: `publisher_pins_file` reaches `MAOS_PUBLISHER_PINS_FILE` (a relative path
    /// resolved against the Host file's directory), a set variable wins, and an empty path is
    /// refused `host_config_setting`.
    #[test]
    fn publisher_pins_file_reaches_its_name_resolved_the_variable_wins_and_empty_is_refused() {
        let dir = scratch("pins-key");
        let body = "[host]\npublisher_pins_file = 'pins/anchors.json'\n";
        let config = load(&dir, body, &[]).unwrap();
        let expected = dir.join("pins/anchors.json");
        assert_eq!(
            view(&config, &[]).get("MAOS_PUBLISHER_PINS_FILE"),
            expected.to_str()
        );
        let env = [("MAOS_PUBLISHER_PINS_FILE", "/etc/maos/other.json")];
        assert_eq!(
            view(&load(&dir, body, &env).unwrap(), &env).get("MAOS_PUBLISHER_PINS_FILE"),
            Some("/etc/maos/other.json"),
            "the variable beats the key"
        );
        let refused = refusal(&dir, "[host]\npublisher_pins_file = ''\n", &[]);
        assert_eq!(refused.kind, HostConfigKind::Setting);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Story 35.6 AC2 and AC3: a pins file that is unprotected (group-writable, a symlink) or not
    /// valid (garbage, missing, unknown field) refuses `maos serve` with a typed 78 before any store
    /// opens, the `publisher_pins_*` code in the text, and refuses `maos shell` with the same code.
    #[test]
    fn a_bad_pins_file_refuses_serve_and_shell_before_any_store() {
        let dir = scratch("pins-boot");
        let good = r#"{"version":1,"pins":[]}"#;
        let write = |name: &str, text: &str, mode: u32| {
            let path = dir.join(name);
            std::fs::write(&path, text).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            path
        };
        let writable = write("writable.json", good, 0o666);
        write("target.json", good, 0o600);
        symlink(dir.join("target.json"), dir.join("link.json")).unwrap();
        let cases = [
            (writable, "publisher_pins_unprotected"),
            (dir.join("link.json"), "publisher_pins_unprotected"),
            (
                write("garbage.json", "not json", 0o600),
                "publisher_pins_invalid",
            ),
            (
                write(
                    "unknown.json",
                    r#"{"version":1,"pins":[],"extra":1}"#,
                    0o600,
                ),
                "publisher_pins_invalid",
            ),
            (dir.join("absent.json"), "publisher_pins_invalid"),
        ];
        for (pins, code) in cases {
            let config = write_config(
                &dir,
                &format!("[host]\npublisher_pins_file = '{}'\n", pins.display()),
            );
            let out = Command::new(maos())
                .args(["serve", "--config"])
                .arg(&config)
                .env("HOME", &dir)
                .env("MAOS_HOME", dir.join("home"))
                .env_remove("MAOS_PUBLISHER_PINS_FILE")
                .output()
                .expect("run maos serve");
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert_eq!(out.status.code(), Some(78), "{code}: {stderr}");
            assert!(
                stderr.contains(&format!("host_config_setting: {code}")),
                "{code}: {stderr}"
            );
            assert!(!dir.join("home").exists(), "{code}: no store opened");
            let out = Command::new(maos())
                .args(["shell", "--plain"])
                .env("HOME", &dir)
                .env("MAOS_HOME", dir.join("home"))
                .env("MAOS_PUBLISHER_PINS_FILE", &pins)
                .stdin(Stdio::null())
                .output()
                .expect("run maos shell");
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(!out.status.success(), "{code}: {stderr}");
            assert!(stderr.contains(code), "{code}: {stderr}");
            assert!(!dir.join("home").exists(), "{code}: shell opened no store");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Story 35.2 AC1 (load): `outbound_private` is a closed list key; it reaches
    /// `MAOS_OUTBOUND_PRIVATE` joined with `,` in order, a set variable wins over the key, and each
    /// refused element (class, port, path, userinfo, scheme, `localhost` over http, a comma, an
    /// empty array, an empty element, a bare string) is `host_config_setting` that never echoes
    /// the element.
    #[test]
    fn outbound_private_reaches_its_name_the_variable_wins_and_a_bad_element_is_refused() {
        use maos_bin::host_config::Absent;
        let setting = HOST_SETTINGS
            .iter()
            .find(|s| s.0 == "outbound_private")
            .expect("outbound_private is a Host setting");
        assert_eq!(
            (setting.1, setting.2),
            ("MAOS_OUTBOUND_PRIVATE", Absent::Closed)
        );
        let dir = scratch("outbound-key");
        let body = "[host]\noutbound_private = ['provider=http://127.0.0.1:11434', 'mcp=https://mcp.corp.example:8443']\n";
        let config = load(&dir, body, &[]).unwrap();
        assert_eq!(
            view(&config, &[]).get("MAOS_OUTBOUND_PRIVATE"),
            Some("provider=http://127.0.0.1:11434,mcp=https://mcp.corp.example:8443")
        );
        let env = [("MAOS_OUTBOUND_PRIVATE", "kms=https://kms.example:443")];
        assert_eq!(
            view(&load(&dir, body, &env).unwrap(), &env).get("MAOS_OUTBOUND_PRIVATE"),
            Some("kms=https://kms.example:443"),
            "the variable beats the key"
        );
        assert_eq!(
            view(&load(&dir, "[host]\n", &[]).unwrap(), &[]).get("MAOS_OUTBOUND_PRIVATE"),
            None,
            "absent stays absent: nothing is declared"
        );
        for bad in [
            "['nope=https://a.example:1']",
            "['mcp=https://a.example']",
            "['mcp=https://a.example:1/v1']",
            "['mcp=https://user:s3cret@a.example:1']",
            "['mcp=ftp://a.example:1']",
            "['provider=http://localhost:11434']",
            "['provider=http://10.0.0.5:11434']",
            "['mcp=https://a.example:1,kms=https://b.example:2']",
            "['']",
            "[]",
            "'mcp=https://a.example:1'",
        ] {
            let refused = refusal(&dir, &format!("[host]\noutbound_private = {bad}\n"), &[]);
            assert_eq!(refused.kind, HostConfigKind::Setting, "{bad}");
            let text = refused.to_string();
            assert!(text.contains("outbound_private"), "{bad}: {text}");
            assert!(
                !text.contains("s3cret"),
                "{bad}: the refusal echoes the element: {text}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Story 35.2 AC1 (boot): an invalid or empty `MAOS_OUTBOUND_PRIVATE` refuses `maos serve` with
    /// a typed 78 before any store opens (naming the setting), an invalid key in the file does the
    /// same, and under `maos run` the same invalid value is a typed error naming the variable.
    #[test]
    fn an_invalid_declaration_refuses_serve_and_run_before_any_store() {
        let dir = scratch("outbound-boot");
        let plain = write_config(&dir, "[host]\n");
        let keyed = write_config(
            &dir,
            "[host]\noutbound_private = ['provider=http://localhost:11434']\n",
        );
        let hermetic = |command: &mut Command| {
            command
                .env("HOME", &dir)
                .env("MAOS_HOME", dir.join("home"))
                .env_remove("MAOS_BUDGET_POLICY_FILE")
                .env_remove("MAOS_BUDGET_REFUSAL")
                .env_remove("MAOS_PUBLISHER_PINS_FILE")
                .env_remove("MAOS_OUTBOUND_PRIVATE");
        };
        let serve = |config: &Path, var: Option<&str>| {
            let mut command = Command::new(maos());
            command.args(["serve", "--config"]).arg(config);
            hermetic(&mut command);
            if let Some(value) = var {
                command.env("MAOS_OUTBOUND_PRIVATE", value);
            }
            command.output().expect("run maos serve")
        };
        for (config, var, named) in [
            (
                &plain,
                Some("provider=http://localhost:11434"),
                "outbound_private",
            ),
            (&plain, Some("nope=https://a.example:1"), "outbound_private"),
            (&plain, Some(""), "outbound_private"),
            (&keyed, None, "outbound_private"),
        ] {
            let out = serve(config, var);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert_eq!(out.status.code(), Some(78), "{var:?}: {stderr}");
            assert!(stderr.contains("host_config_setting"), "{var:?}: {stderr}");
            assert!(
                stderr.to_lowercase().contains(named),
                "{var:?}: the refusal names the setting: {stderr}"
            );
            assert!(!dir.join("home").exists(), "{var:?}: no store opened");
        }
        let mut command = Command::new(maos());
        command
            .arg("run")
            .arg(workspace_root().join(BUTLER_MANIFEST));
        hermetic(&mut command);
        let out = command
            .env("MAOS_OUTBOUND_PRIVATE", "mcp=https://a.example")
            .output()
            .expect("run maos run");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{stderr}");
        assert!(stderr.contains("MAOS_OUTBOUND_PRIVATE"), "{stderr}");
        assert!(!dir.join("home").exists(), "maos run opened no store");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
