//! Story 24.1 — install operator trust for a REAL child process through the debug-build-only
//! seam `MAOS_TEST_ONLY_OPERATOR_TRUST_DIR` (`operator_trust::TEST_ONLY_TRUST_DIR_ENV`).
//!
//! Writes an installer-layout trust directory (registry + Cedar policy, SSO off, a bearer HASH
//! only) mode 0600 under a 0700 directory owned by the invoking uid, pinned to the store
//! directory the child will actually open.
#![allow(dead_code)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

pub const TRUST_DIR_ENV: &str = "MAOS_TEST_ONLY_OPERATOR_TRUST_DIR";
pub const BEARER_ENV: &str = "MAOS_OPERATOR_BEARER_TOKEN";

/// A trust directory pinned to one store, with the bearer its operator presents.
pub struct InstalledTrust {
    dir: PathBuf,
    bearer: String,
}

/// The database artifact every registry entry pins (the audit / hold database's file name).
pub const DATABASE: &str = "transparency.sqlite";

/// Cedar text permitting the SHARED BEARER operator exactly one action on exactly one target
/// (`resource` is the canonical `kind:id`, e.g. `legal_hold:alice` or
/// `collective:(team-b,7,default,key)`).
pub fn permit_single_bearer(action: &str, resource: &str) -> String {
    format!(
        "permit(principal == Operator::Actor::\"operator:single-bearer\", \
         action == Operator::Action::\"{action}\", \
         resource == Operator::Resource::\"{resource}\");\n"
    )
}

impl InstalledTrust {
    /// Install under `<root>/operator-trust` for `store_dir` (an existing directory).
    pub fn install(root: &Path, store_dir: &Path, bearer: &str, policy: &str) -> Self {
        let dir = root.join("operator-trust");
        std::fs::create_dir_all(&dir).expect("create trust dir");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
            .expect("protect trust dir");
        let store = store_dir.canonicalize().expect("canonical store dir");
        write_protected(&dir.join("operator.cedar"), policy);
        let registry = serde_json::json!({ "version": 1, "stores": [{
            "store": store,
            "device": pin(&store).0,
            "inode": pin(&store).1,
            "database": DATABASE,
            "bearer_sha256": hex::encode(Sha256::digest(bearer.as_bytes())),
            "policy_file": "operator.cedar",
            "sso": { "mode": "off" },
        }]});
        write_protected(&dir.join("registry.json"), &registry.to_string());
        Self {
            dir,
            bearer: bearer.to_owned(),
        }
    }

    /// Several registered stores, each with its OWN policy (`operator-<n>.cedar`), all pinned by
    /// device and inode and sharing one bearer, SSO off. For tenant-mode proofs where the shard
    /// directory and the Host-global directory are different stores.
    pub fn install_stores(root: &Path, stores: &[(&Path, &str)], bearer: &str) -> Self {
        let dir = root.join("operator-trust");
        std::fs::create_dir_all(&dir).expect("create trust dir");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
            .expect("protect trust dir");
        let entries: Vec<serde_json::Value> = stores
            .iter()
            .enumerate()
            .map(|(n, (store_dir, policy))| {
                let store = store_dir.canonicalize().expect("canonical store dir");
                let file = format!("operator-{n}.cedar");
                write_protected(&dir.join(&file), policy);
                serde_json::json!({
                    "store": store,
                    "device": pin(&store).0,
                    "inode": pin(&store).1,
                    "database": DATABASE,
                    "bearer_sha256": hex::encode(Sha256::digest(bearer.as_bytes())),
                    "policy_file": file,
                    "sso": { "mode": "off" },
                })
            })
            .collect();
        let registry = serde_json::json!({ "version": 1, "stores": entries });
        write_protected(&dir.join("registry.json"), &registry.to_string());
        Self {
            dir,
            bearer: bearer.to_owned(),
        }
    }

    /// [`Self::install`] with SSO ON: the installer pins `issuers`, the `audience`, ES256 and a
    /// static key set (`jwks_json`, written as `jwks.json` beside the registry, same protection).
    pub fn install_with_sso(
        root: &Path,
        store_dir: &Path,
        bearer: &str,
        policy: &str,
        issuers: &[&str],
        audience: &str,
        jwks_json: &str,
    ) -> Self {
        let dir = root.join("operator-trust");
        std::fs::create_dir_all(&dir).expect("create trust dir");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
            .expect("protect trust dir");
        let store = store_dir.canonicalize().expect("canonical store dir");
        write_protected(&dir.join("operator.cedar"), policy);
        write_protected(&dir.join("jwks.json"), jwks_json);
        let registry = serde_json::json!({ "version": 1, "stores": [{
            "store": store,
            "device": pin(&store).0,
            "inode": pin(&store).1,
            "database": DATABASE,
            "bearer_sha256": hex::encode(Sha256::digest(bearer.as_bytes())),
            "policy_file": "operator.cedar",
            "sso": { "mode": "on", "issuers": issuers, "audience": audience,
                     "algorithms": ["ES256"], "jwks_file": "jwks.json" },
        }]});
        write_protected(&dir.join("registry.json"), &registry.to_string());
        Self {
            dir,
            bearer: bearer.to_owned(),
        }
    }

    /// Point `command` at this trust and present `bearer` (the installed one, or any other).
    pub fn apply(&self, command: &mut Command, bearer: &str) {
        command
            .env(TRUST_DIR_ENV, &self.dir)
            .env(BEARER_ENV, bearer);
    }

    /// [`Self::apply`] with the installed bearer.
    pub fn apply_installed(&self, command: &mut Command) {
        let bearer = self.bearer.clone();
        self.apply(command, &bearer);
    }

    /// Pin the PostgreSQL backend `connection_string` names (host, port, database) on EVERY
    /// registry entry: what an installer records for a collective erase.
    pub fn pin_backend_of(&self, connection_string: &str) {
        let (host, port, database) = maos_loom_lite::store::backend_identity(connection_string)
            .expect("a connection string that names its backend");
        self.pin_backend(&host, port, &database);
    }

    /// Pin an explicit backend identity on every registry entry.
    pub fn pin_backend(&self, host: &str, port: u16, database: &str) {
        let path = self.dir.join("registry.json");
        let mut registry: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).expect("read registry")).unwrap();
        for entry in registry["stores"].as_array_mut().expect("stores") {
            entry["backend"] = serde_json::json!({
                "host": host, "port": port, "database": database,
            });
        }
        write_protected(&path, &registry.to_string());
    }
}

/// `(device, inode)` of the directory at `store`: the pins every registry entry carries.
fn pin(store: &Path) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(store).expect("stat store dir");
    (meta.dev(), meta.ino())
}

fn write_protected(path: &Path, text: &str) {
    let _ = std::fs::remove_file(path);
    std::fs::write(path, text).expect("write trust source");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .expect("protect trust source");
}
