//! Story 24.1 S4a (D-24-1-06 A) — the installer-owned trust record is resolved against the
//! ACTUAL opened store, from protected sources only, with no environment or CLI fallback.
//!
//! Negatives first. Ownership refusals run as the invoking uid: the fixture's "installer" is that
//! uid, and a wrong-owner case uses a different installer uid (skipped when running as root, where
//! every owner is accepted).
#![cfg(all(feature = "network", unix))]

use std::fs::{self, File};
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::Mutex;

use maos_bin::operator_trust::{
    OperatorTrust, SourceKind, SsoTrust, StoreIdentity, TrustRefusal, Unprotection, OVERRIDE_ENV,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// `resolve_under` reads the process environment (to refuse overrides): serialize every test.
static ENV: Mutex<()> = Mutex::new(());

const BEARER: &[u8] = b"installer-pinned-door-bearer";
const POLICY: &str = "permit(principal, action, resource);\n";
const JWKS: &str = r#"{"keys":[]}"#;
/// The database artifact the fixture's registry entry pins.
const DATABASE: &str = "transparency.sqlite";

struct Fixture {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    trust: PathBuf,
    store: PathBuf,
    uid: u32,
}

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let trust = root.join("trust");
        let store = root.join("store");
        fs::create_dir(&trust).unwrap();
        fs::create_dir(&store).unwrap();
        fs::set_permissions(&trust, fs::Permissions::from_mode(0o755)).unwrap();
        let uid = fs::metadata(&root).unwrap().uid();
        let fx = Self {
            _tmp: tmp,
            root,
            trust,
            store,
            uid,
        };
        fx.write("operator.cedar", POLICY, 0o644);
        fx.write("jwks.json", JWKS, 0o644);
        fx.registry(fx.entry(&json!({ "mode": "off" })));
        fx
    }

    fn write(&self, name: &str, text: &str, mode: u32) -> PathBuf {
        let path = self.trust.join(name);
        let _ = fs::remove_file(&path);
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        path
    }

    fn identity(&self) -> StoreIdentity {
        StoreIdentity::from_open_dir(&File::open(&self.store).unwrap())
            .unwrap()
            .with_database(std::path::Path::new(DATABASE))
    }

    fn entry(&self, sso: &Value) -> Value {
        json!({
            "database": DATABASE,
            "store": self.store,
            "device": fs::metadata(&self.store).unwrap().dev(),
            "inode": fs::metadata(&self.store).unwrap().ino(),
            "bearer_sha256": hex::encode(Sha256::digest(BEARER)),
            "policy_file": "operator.cedar",
            "sso": sso,
        })
    }

    fn registry(&self, entry: Value) {
        self.registry_entries(&[entry]);
    }

    fn registry_entries(&self, entries: &[Value]) {
        let body = json!({ "version": 1, "stores": entries }).to_string();
        self.write("registry.json", &body, 0o644);
    }

    fn resolve(&self) -> Result<maos_bin::operator_trust::TrustRecord, TrustRefusal> {
        self.resolve_as(self.uid)
    }

    fn resolve_as(&self, uid: u32) -> Result<maos_bin::operator_trust::TrustRecord, TrustRefusal> {
        OperatorTrust::resolve_under(&self.trust, uid, &self.identity())
    }

    fn on_sso(&self) -> Value {
        json!({ "mode": "on", "issuers": ["https://idp.example"], "audience": "maos",
                "algorithms": ["ES256"], "jwks_file": "jwks.json" })
    }
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    ENV.lock().unwrap_or_else(|poison| poison.into_inner())
}

// ---------------------------------------------------------------- negatives

#[test]
fn missing_registry_is_refused() {
    let _g = lock();
    let fx = Fixture::new();
    fs::remove_file(fx.trust.join("registry.json")).unwrap();
    assert_eq!(fx.resolve().unwrap_err(), TrustRefusal::RegistryMissing);
    // The installed location on a machine with no provisioning is the same refusal.
    let absent = fx.root.join("no-such-trust-dir");
    assert_eq!(
        OperatorTrust::resolve_under(&absent, fx.uid, &fx.identity()).unwrap_err(),
        TrustRefusal::RegistryMissing
    );
}

#[test]
fn a_store_that_is_not_registered_is_refused() {
    let _g = lock();
    let fx = Fixture::new();
    let other = fx.root.join("other-store");
    fs::create_dir(&other).unwrap();
    let identity = StoreIdentity::from_open_dir(&File::open(&other).unwrap()).unwrap();
    assert_eq!(
        OperatorTrust::resolve_under(&fx.trust, fx.uid, &identity).unwrap_err(),
        TrustRefusal::StoreNotRegistered
    );
}

#[test]
fn a_registered_path_text_cannot_stand_in_for_the_opened_store() {
    let _g = lock();
    let fx = Fixture::new();
    // The registry names the store through a symlink spelling; the opened store is the real dir.
    let alias = fx.root.join("alias");
    symlink(&fx.store, &alias).unwrap();
    let mut entry = fx.entry(&json!({ "mode": "off" }));
    entry["store"] = json!(alias);
    fx.registry(entry);
    assert_eq!(fx.resolve().unwrap_err(), TrustRefusal::StoreNotRegistered);
    // And opening the real store through the alias still identifies the real directory.
    let via_alias = StoreIdentity::from_open_dir(&File::open(&alias).unwrap())
        .unwrap()
        .with_database(std::path::Path::new(DATABASE));
    assert_eq!(via_alias, fx.identity());
}

#[test]
fn a_replaced_store_directory_at_the_registered_path_is_a_mismatch() {
    let _g = lock();
    let fx = Fixture::new();
    let mut entry = fx.entry(&json!({ "mode": "off" }));
    entry["inode"] = json!(fx.identity_inode() + 1);
    fx.registry(entry.clone());
    assert_eq!(fx.resolve().unwrap_err(), TrustRefusal::StoreMismatch);
    entry["inode"] = json!(fx.identity_inode());
    entry["device"] = json!(fs::metadata(&fx.store).unwrap().dev() + 1);
    fx.registry(entry);
    assert_eq!(fx.resolve().unwrap_err(), TrustRefusal::StoreMismatch);
}

/// R1 — a bare path is not an identity: an entry that does not pin BOTH device and inode is
/// refused, whichever one is missing, and a fully pinned entry still resolves.
///
/// **Plant (one site):** `operator_trust.rs`, the anchor
/// `        let (Some(device), Some(inode)) = (entry.device, entry.inode) else {` → replace the
/// `else { return Err(TrustRefusal::StorePinMissing); }` with accepting an absent pin (e.g.
/// `let (device, inode) = (entry.device.unwrap_or(opened_store.device), entry.inode.unwrap_or(opened_store.inode));`).
/// Red: this test.
#[test]
fn an_entry_without_both_pins_is_refused() {
    let _g = lock();
    let fx = Fixture::new();
    let pinned = fx.entry(&json!({ "mode": "off" }));
    for missing in [vec!["device"], vec!["inode"], vec!["device", "inode"]] {
        let mut entry = pinned.clone();
        for field in &missing {
            entry.as_object_mut().unwrap().remove(*field);
        }
        fx.registry(entry);
        assert_eq!(
            fx.resolve().unwrap_err(),
            TrustRefusal::StorePinMissing,
            "missing {missing:?}"
        );
    }
    fx.registry(pinned);
    assert!(fx.resolve().is_ok(), "a fully pinned entry resolves");
}

impl Fixture {
    fn identity_inode(&self) -> u64 {
        fs::metadata(&self.store).unwrap().ino()
    }
}

/// R2 — the directory pin does not distinguish two database files in it: the entry names the
/// artifact, an entry that does not is refused, and any other file in the same pinned directory
/// (or an identity that names none) is a mismatch.
///
/// **Plant (one site):** `operator_trust.rs`, the anchor
/// `        if opened_store.database.as_deref() != Some(std::ffi::OsStr::new(database)) {` →
/// replace the condition with `false`. Red: this test.
#[test]
fn the_registry_pins_the_database_artifact_not_just_the_directory() {
    let _g = lock();
    let fx = Fixture::new();
    let pinned = fx.entry(&json!({ "mode": "off" }));
    let mut entry = pinned.clone();
    entry.as_object_mut().unwrap().remove("database");
    fx.registry(entry);
    assert_eq!(fx.resolve().unwrap_err(), TrustRefusal::StorePinMissing);
    fx.registry(pinned.clone());
    for other in [
        "memory.sqlite",
        "transparency.sqlite-wal",
        "Transparency.sqlite",
    ] {
        let identity = fx.identity().with_database(std::path::Path::new(other));
        assert_eq!(
            OperatorTrust::resolve_under(&fx.trust, fx.uid, &identity).unwrap_err(),
            TrustRefusal::ArtifactMismatch,
            "{other}"
        );
    }
    let nameless = StoreIdentity::from_open_dir(&File::open(&fx.store).unwrap()).unwrap();
    assert_eq!(
        OperatorTrust::resolve_under(&fx.trust, fx.uid, &nameless).unwrap_err(),
        TrustRefusal::ArtifactMismatch
    );
    // A pinned name that is not a bare file name is a malformed registry, never a path.
    for bad in ["../x.sqlite", "a/b.sqlite", ""] {
        let mut entry = pinned.clone();
        entry["database"] = json!(bad);
        fx.registry(entry);
        assert_eq!(
            fx.resolve().unwrap_err(),
            TrustRefusal::Parse(SourceKind::Registry),
            "{bad:?}"
        );
    }
    fx.registry(pinned);
    assert!(fx.resolve().is_ok());
}

/// R2 — a collective erase's PostgreSQL backend is compared with the installer's pin (host, port,
/// database) before any connection: no pin, a different host (the same database name on another
/// server), port or database, or a string that names no backend is a typed refusal; the same
/// backend spelled as a URI or as keywords resolves. Nothing is connected to and the connection
/// string is not in the refusal.
///
/// **Plant (one site):** `operator_trust.rs`, `verify_backend`, the anchor
/// `        if pin.host == host.to_ascii_lowercase() && pin.port == port && pin.database == database {`
/// → delete `pin.host == host.to_ascii_lowercase() &&`. Red: this test (the same-database-name,
/// other-server case).
#[test]
fn the_pinned_backend_identity_is_host_port_and_database() {
    let _g = lock();
    let fx = Fixture::new();
    let record = fx.resolve().unwrap();
    assert_eq!(
        record
            .verify_backend("postgres://u:secret-pw@db.internal:5433/maos")
            .unwrap_err(),
        TrustRefusal::BackendPinMissing,
        "an entry with no backend pin refuses an erase"
    );

    let mut entry = fx.entry(&json!({ "mode": "off" }));
    entry["backend"] = json!({ "host": "DB.internal", "port": 5433, "database": "maos" });
    fx.registry(entry);
    let record = fx.resolve().unwrap();
    for same in [
        "postgres://u:secret-pw@db.internal:5433/maos",
        "postgresql://other-user@db.INTERNAL:5433/maos?connect_timeout=3",
        "host=db.internal port=5433 dbname=maos user=x password=y",
    ] {
        record
            .verify_backend(same)
            .unwrap_or_else(|e| panic!("{same}: {e}"));
    }
    for different in [
        // The same database name on another server.
        "postgres://u:secret-pw@evil.internal:5433/maos",
        "postgres://u:secret-pw@db.internal:5432/maos",
        "postgres://u:secret-pw@db.internal:5433/other",
        "host=db.internal dbname=maos",
    ] {
        let error = record.verify_backend(different).unwrap_err();
        assert_eq!(error, TrustRefusal::BackendMismatch, "{different}");
        assert!(!error.to_string().contains("secret-pw"));
    }
    for unidentifiable in ["", "not a connection string ((", "postgres://"] {
        assert_eq!(
            record.verify_backend(unidentifiable).unwrap_err(),
            TrustRefusal::BackendUnidentifiable,
            "{unidentifiable:?}"
        );
    }
    assert_eq!(
        TrustRefusal::BackendMismatch.code(),
        "operator_trust_backend_mismatch"
    );

    // An unknown field inside the pin is a malformed registry.
    let mut entry = fx.entry(&json!({ "mode": "off" }));
    entry["backend"] = json!({ "host": "h", "port": 1, "database": "d", "user": "u" });
    fx.registry(entry);
    assert_eq!(
        fx.resolve().unwrap_err(),
        TrustRefusal::Parse(SourceKind::Registry)
    );
}

#[test]
fn a_duplicate_registration_is_ambiguous() {
    let _g = lock();
    let fx = Fixture::new();
    let entry = fx.entry(&json!({ "mode": "off" }));
    fx.registry_entries(&[entry.clone(), entry]);
    assert_eq!(fx.resolve().unwrap_err(), TrustRefusal::StoreAmbiguous);
}

#[test]
fn a_symlinked_registry_is_refused() {
    let _g = lock();
    let fx = Fixture::new();
    let real = fx.root.join("elsewhere.json");
    fs::rename(fx.trust.join("registry.json"), &real).unwrap();
    symlink(&real, fx.trust.join("registry.json")).unwrap();
    assert_eq!(
        fx.resolve().unwrap_err(),
        TrustRefusal::Unprotected(SourceKind::Registry, Unprotection::Symlink)
    );
}

#[test]
fn a_symlinked_policy_or_key_source_is_refused() {
    let _g = lock();
    let fx = Fixture::new();
    let real = fx.root.join("replacement.cedar");
    fs::write(&real, POLICY).unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o644)).unwrap();
    fs::remove_file(fx.trust.join("operator.cedar")).unwrap();
    symlink(&real, fx.trust.join("operator.cedar")).unwrap();
    assert_eq!(
        fx.resolve().unwrap_err(),
        TrustRefusal::Unprotected(SourceKind::Policy, Unprotection::Symlink)
    );

    let fx = Fixture::new();
    fx.registry(fx.entry(&fx.on_sso()));
    let real = fx.root.join("keys.json");
    fs::write(&real, JWKS).unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o644)).unwrap();
    fs::remove_file(fx.trust.join("jwks.json")).unwrap();
    symlink(&real, fx.trust.join("jwks.json")).unwrap();
    assert_eq!(
        fx.resolve().unwrap_err(),
        TrustRefusal::Unprotected(SourceKind::Keys, Unprotection::Symlink)
    );
}

#[test]
fn a_symlinked_trust_directory_component_is_refused() {
    let _g = lock();
    let fx = Fixture::new();
    let alias = fx.root.join("trust-alias");
    symlink(&fx.trust, &alias).unwrap();
    let got = OperatorTrust::resolve_under(&alias, fx.uid, &fx.identity()).unwrap_err();
    assert_eq!(
        got,
        TrustRefusal::Unprotected(SourceKind::Registry, Unprotection::Symlink)
    );
}

#[test]
fn group_or_world_writable_sources_are_refused() {
    let _g = lock();
    for mode in [0o664, 0o666, 0o620, 0o602] {
        let fx = Fixture::new();
        fx.write(
            "registry.json",
            &std::fs::read_to_string(fx.trust.join("registry.json")).unwrap(),
            mode,
        );
        assert_eq!(
            fx.resolve().unwrap_err(),
            TrustRefusal::Unprotected(SourceKind::Registry, Unprotection::UnsafeMode),
            "registry {mode:o}"
        );
        let fx = Fixture::new();
        fx.write("operator.cedar", POLICY, mode);
        assert_eq!(
            fx.resolve().unwrap_err(),
            TrustRefusal::Unprotected(SourceKind::Policy, Unprotection::UnsafeMode),
            "policy {mode:o}"
        );
        let fx = Fixture::new();
        fx.registry(fx.entry(&fx.on_sso()));
        fx.write("jwks.json", JWKS, mode);
        assert_eq!(
            fx.resolve().unwrap_err(),
            TrustRefusal::Unprotected(SourceKind::Keys, Unprotection::UnsafeMode),
            "keys {mode:o}"
        );
    }
    // setuid/sticky bits are never acceptable on a source either.
    let fx = Fixture::new();
    fx.write("operator.cedar", POLICY, 0o4644);
    assert_eq!(
        fx.resolve().unwrap_err(),
        TrustRefusal::Unprotected(SourceKind::Policy, Unprotection::UnsafeMode)
    );
}

#[test]
fn a_writable_ancestor_directory_is_refused() {
    let _g = lock();
    let fx = Fixture::new();
    fs::set_permissions(&fx.trust, fs::Permissions::from_mode(0o775)).unwrap();
    assert_eq!(
        fx.resolve().unwrap_err(),
        TrustRefusal::Unprotected(SourceKind::Registry, Unprotection::UnsafeMode)
    );
    fs::set_permissions(&fx.trust, fs::Permissions::from_mode(0o757)).unwrap();
    assert_eq!(
        fx.resolve().unwrap_err(),
        TrustRefusal::Unprotected(SourceKind::Registry, Unprotection::UnsafeMode)
    );
}

#[test]
fn a_hard_linked_source_is_refused() {
    let _g = lock();
    let fx = Fixture::new();
    fs::hard_link(fx.trust.join("operator.cedar"), fx.root.join("second-name")).unwrap();
    assert_eq!(
        fx.resolve().unwrap_err(),
        TrustRefusal::Unprotected(SourceKind::Policy, Unprotection::HardLinked)
    );
}

#[test]
fn a_source_owned_by_someone_else_is_refused() {
    let _g = lock();
    let fx = Fixture::new();
    if fx.uid == 0 {
        return; // root accepts every owner; nothing to witness
    }
    // Same files, but the installer is a different uid: the bearer holder (us) owns them.
    assert_eq!(
        fx.resolve_as(fx.uid + 1).unwrap_err(),
        TrustRefusal::Unprotected(SourceKind::Registry, Unprotection::WrongOwner)
    );
}

#[test]
fn policy_and_key_sources_are_bare_names_inside_the_trust_directory() {
    let _g = lock();
    for name in [
        "../operator.cedar",
        "/etc/passwd",
        "sub/operator.cedar",
        "..",
        "",
    ] {
        let fx = Fixture::new();
        let mut entry = fx.entry(&json!({ "mode": "off" }));
        entry["policy_file"] = json!(name);
        fx.registry(entry);
        assert_eq!(
            fx.resolve().unwrap_err(),
            TrustRefusal::Unprotected(SourceKind::Policy, Unprotection::BadName),
            "{name:?}"
        );
    }
    let fx = Fixture::new();
    let mut sso = fx.on_sso();
    sso["jwks_file"] = json!("../jwks.json");
    fx.registry(fx.entry(&sso));
    assert_eq!(
        fx.resolve().unwrap_err(),
        TrustRefusal::Unprotected(SourceKind::Keys, Unprotection::BadName)
    );
}

#[test]
fn a_missing_policy_or_key_file_is_a_typed_refusal() {
    let _g = lock();
    let fx = Fixture::new();
    fs::remove_file(fx.trust.join("operator.cedar")).unwrap();
    assert_eq!(
        fx.resolve().unwrap_err(),
        TrustRefusal::SourceMissing(SourceKind::Policy)
    );
    let fx = Fixture::new();
    fx.registry(fx.entry(&fx.on_sso()));
    fs::remove_file(fx.trust.join("jwks.json")).unwrap();
    assert_eq!(
        fx.resolve().unwrap_err(),
        TrustRefusal::SourceMissing(SourceKind::Keys)
    );
}

#[test]
fn malformed_or_inconsistent_registry_content_is_a_parse_refusal() {
    let _g = lock();
    let fx = Fixture::new();
    fx.write("registry.json", "{ not json", 0o644);
    assert_eq!(
        fx.resolve().unwrap_err(),
        TrustRefusal::Parse(SourceKind::Registry)
    );
    let fx = Fixture::new();
    fx.write("registry.json", r#"{"version":2,"stores":[]}"#, 0o644);
    assert_eq!(
        fx.resolve().unwrap_err(),
        TrustRefusal::Parse(SourceKind::Registry)
    );

    let parse = |mutate: &dyn Fn(&mut Value)| {
        let fx = Fixture::new();
        let mut entry = fx.entry(&fx.on_sso());
        mutate(&mut entry);
        fx.registry(entry);
        fx.resolve().unwrap_err()
    };
    let bad = TrustRefusal::Parse(SourceKind::Registry);
    assert_eq!(parse(&|e| e["unknown"] = json!(1)), bad, "unknown field");
    assert_eq!(
        parse(&|e| e["bearer_sha256"] = json!("ab")),
        bad,
        "short pin"
    );
    assert_eq!(
        parse(&|e| e["sso"]["audience"] = Value::Null),
        bad,
        "audience"
    );
    assert_eq!(parse(&|e| e["sso"]["issuers"] = json!([])), bad, "issuers");
    assert_eq!(
        parse(&|e| e["sso"]["algorithms"] = json!([])),
        bad,
        "algorithms"
    );
    assert_eq!(
        parse(&|e| e["sso"]["discovery_issuer"] = json!("https://idp.example")),
        bad,
        "both key sources"
    );
    assert_eq!(
        parse(&|e| e["sso"]["jwks_file"] = Value::Null),
        bad,
        "no key source"
    );
    // "off" with any "on" field is not an explicit off.
    let fx = Fixture::new();
    fx.registry(fx.entry(&json!({ "mode": "off", "audience": "maos" })));
    assert_eq!(fx.resolve().unwrap_err(), bad);
    // A non-UTF-8 policy is a parse refusal, not a lossy load.
    let fx = Fixture::new();
    fs::write(fx.trust.join("operator.cedar"), [0xff, 0xfe]).unwrap();
    assert_eq!(
        fx.resolve().unwrap_err(),
        TrustRefusal::Parse(SourceKind::Policy)
    );
}

#[test]
fn an_environment_override_is_refused_not_honored() {
    let _g = lock();
    let fx = Fixture::new();
    // A permissive caller policy / caller-chosen verifier / caller-chosen trust root.
    for name in OVERRIDE_ENV {
        std::env::set_var(name, "/tmp/attacker-chosen");
        let got = fx.resolve();
        std::env::remove_var(name);
        assert_eq!(
            got.unwrap_err(),
            TrustRefusal::CallerOverridden(name),
            "{name}"
        );
    }
    // Home/config indirection is not a trust input: the installed record resolves unchanged.
    std::env::set_var("HOME", fx.root.join("fake-home"));
    std::env::set_var("XDG_CONFIG_HOME", fx.root.join("fake-config"));
    let got = fx.resolve();
    std::env::remove_var("HOME");
    std::env::remove_var("XDG_CONFIG_HOME");
    assert_eq!(got.unwrap().policy_text(), POLICY);
}

#[test]
fn the_test_only_trust_directory_exists_only_under_debug_assertions() {
    let source = include_str!("../src/operator_trust.rs");
    let production = source.split("#[cfg(test)]").next().unwrap();
    let lines: Vec<&str> = production.lines().collect();
    let name = "MAOS_TEST_ONLY_OPERATOR_TRUST_DIR";
    // The variable name appears once in code (the constant) and the constant is debug-only.
    let code_hits: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.trim_start().starts_with("//") && l.contains(name))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(code_hits.len(), 1, "{code_hits:?}");
    assert_eq!(lines[code_hits[0] - 1].trim(), "#[cfg(debug_assertions)]");
    // The only other read of it goes through that constant, inside the debug-only fn.
    let uses: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.trim_start().starts_with("//") && l.contains("TEST_ONLY_TRUST_DIR_ENV"))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(uses.len(), 2, "constant + its single use: {uses:?}");
    let use_line = uses[1];
    let fn_line = (0..use_line)
        .rev()
        .find(|i| lines[*i].contains("fn trust_location"))
        .unwrap();
    assert_eq!(lines[fn_line - 1].trim(), "#[cfg(debug_assertions)]");
    // A release twin exists and reads nothing.
    let twin = lines
        .iter()
        .position(|l| l.trim() == "#[cfg(not(debug_assertions))]")
        .expect("release twin");
    assert!(lines[twin + 1].contains("fn trust_location"));
    assert!(!lines[twin..twin + 5].iter().any(|l| l.contains("env")));
    assert!(
        !production.contains("cfg!(debug_assertions)"),
        "no runtime branch"
    );
    // The reserved override list still refuses every other variable and does not list the seam.
    assert!(!OVERRIDE_ENV.contains(&name));
}

#[test]
fn the_production_resolver_environment_reads_are_the_refusal_scan_and_the_debug_seam() {
    let source = include_str!("../src/operator_trust.rs");
    let production = source.split("#[cfg(test)]").next().unwrap();
    let code: String = production
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    // Two reads: the refusal scan, and the debug-only test seam (see the test below).
    assert_eq!(
        code.matches("std::env::").count(),
        2,
        "refusal scan + debug-only seam"
    );
    assert!(code.contains("override_name(|name| std::env::var_os(name))"));
    assert!(!code.contains("env::args"), "no CLI read");
    assert!(!code.contains("current_dir"), "no cwd-relative trust");
    // Nothing public takes a path, a string or an OS string except the explicit provisioning
    // entry, which is not an override channel for production callers.
    let public: Vec<&str> = code
        .lines()
        .filter(|l| l.trim_start().starts_with("pub fn"))
        .collect();
    assert!(
        !public
            .iter()
            .any(|l| l.contains("env") || l.contains("OsStr")),
        "{public:?}"
    );
}

// ---------------------------------------------------------------- positives

#[test]
fn resolves_explicit_off_with_pinned_bearer_and_policy() {
    let _g = lock();
    let fx = Fixture::new();
    let record = fx.resolve().unwrap();
    assert!(matches!(record.sso(), SsoTrust::Off));
    assert_eq!(record.policy_text(), POLICY);
    assert_eq!(record.store(), &fx.identity());
    assert!(record.bearer_matches(BEARER));
    assert!(!record.bearer_matches(b"another-bearer"));
    assert!(!record.bearer_matches(b""));
    assert!(record
        .build_sso_identity(&|| unreachable!())
        .unwrap()
        .is_none());
    record.cedar_adapter().expect("pinned policy loads");
    // 0600 is as acceptable as 0644.
    fx.write("operator.cedar", POLICY, 0o600);
    assert!(fx.resolve().is_ok());
}

#[test]
fn resolves_the_store_opened_through_a_symlink_spelling() {
    let _g = lock();
    let fx = Fixture::new();
    let alias = fx.root.join("alias");
    symlink(&fx.store, &alias).unwrap();
    let via_alias = StoreIdentity::from_open_dir(&File::open(&alias).unwrap())
        .unwrap()
        .with_database(std::path::Path::new(DATABASE));
    assert!(OperatorTrust::resolve_under(&fx.trust, fx.uid, &via_alias).is_ok());
}

#[test]
fn resolves_sso_on_with_static_keys_and_pins() {
    let _g = lock();
    let fx = Fixture::new();
    let mut entry = fx.entry(&fx.on_sso());
    entry["inode"] = json!(fx.identity_inode());
    entry["device"] = json!(fs::metadata(&fx.store).unwrap().dev());
    fx.registry(entry);
    let record = fx.resolve().unwrap();
    let SsoTrust::On(env) = record.sso() else {
        panic!("sso must be on");
    };
    assert_eq!(env.jwks.as_deref(), Some(JWKS));
    assert_eq!(env.issuers.as_deref(), Some("https://idp.example"));
    assert_eq!(env.audience.as_deref(), Some("maos"));
    assert_eq!(env.algs.as_deref(), Some("ES256"));
    assert!(env.discovery_issuer.is_none() && env.invalid.is_none());
}

#[test]
fn resolves_sso_on_with_discovery_and_tuning() {
    let _g = lock();
    let fx = Fixture::new();
    fx.registry(fx.entry(&json!({
        "mode": "on", "issuers": ["https://a", "https://b"], "audience": "maos",
        "algorithms": ["RS256", "ES256"], "discovery_issuer": "https://a",
        "jwks_ttl_secs": 300, "jwks_min_refresh_secs": 30
    })));
    let record = fx.resolve().unwrap();
    let SsoTrust::On(env) = record.sso() else {
        panic!("sso must be on");
    };
    assert!(env.jwks.is_none());
    assert_eq!(env.issuers.as_deref(), Some("https://a,https://b"));
    assert_eq!(env.algs.as_deref(), Some("RS256,ES256"));
    assert_eq!(env.discovery_issuer.as_deref(), Some("https://a"));
    assert_eq!(env.jwks_ttl_secs.as_deref(), Some("300"));
    assert_eq!(env.jwks_min_refresh_secs.as_deref(), Some("30"));
}

#[test]
fn only_the_matching_store_resolves_among_several() {
    let _g = lock();
    let fx = Fixture::new();
    let other = fx.root.join("other-store");
    fs::create_dir(&other).unwrap();
    let mut theirs = fx.entry(&json!({ "mode": "off" }));
    theirs["store"] = json!(other);
    theirs["bearer_sha256"] = json!(hex::encode(Sha256::digest(b"their-bearer")));
    fx.registry_entries(&[theirs, fx.entry(&json!({ "mode": "off" }))]);
    let record = fx.resolve().unwrap();
    assert!(record.bearer_matches(BEARER));
    assert!(!record.bearer_matches(b"their-bearer"));
}
