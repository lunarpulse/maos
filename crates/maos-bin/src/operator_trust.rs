//! Story 24.1 (D-24-1-06 A) — the installer-owned trust record for the two direct one-shots
//! (`legal-hold-release`, `collective-erase`).
//!
//! A one-shot launched straight from a shell has no daemon to ask. Its *expected* trust (which
//! door bearer, whether SSO is on, which issuer/audience/keys/algorithms, which Cedar policy) must
//! therefore come from something the bearer holder cannot choose. This module resolves the ACTUAL
//! opened store ([`StoreIdentity`]: the canonical path of the real directory plus its device and
//! inode, read from the open handle, never from home/config/argv text) against an installer-owned
//! registry and returns the [`TrustRecord`] pinned for that store. The caller supplies
//! credentials only.
//!
//! # No override
//! There is no function here that takes an environment value, a CLI flag or a user-chosen
//! path. [`OperatorTrust::resolve`] reads the installed registry location
//! ([`DEFAULT_TRUST_DIR`]) and nothing else. A launching environment that sets one of the
//! reserved override variables ([`OVERRIDE_ENV`]) is *refused* ([`TrustRefusal::CallerOverridden`]),
//! not silently ignored and never honored. [`OperatorTrust::resolve_under`] exists for installer
//! verification and tests; production callers must not derive its arguments from the environment,
//! config or argv.
//!
//! # Test-only trust directory (debug builds only)
//! A real child process cannot be given `/etc/maos/trust`, so in builds with
//! `debug_assertions` ONLY, [`OperatorTrust::resolve`] consults one extra variable,
//! `MAOS_TEST_ONLY_OPERATOR_TRUST_DIR`, and resolves that directory exactly like the installed one
//! (same protection checks: no symlink component, regular single-link files, not group/world
//! writable, owner = the invoking uid in this mode). The code sits under `#[cfg(debug_assertions)]`
//! with a `#[cfg(not(debug_assertions))]` twin that has no such read, so a release binary has
//! neither the variable name nor the branch. It is not an operator-facing override and must never
//! be documented as one; every variable in [`OVERRIDE_ENV`] is still refused.
//!
//! # Registry format
//! `<DEFAULT_TRUST_DIR>/registry.json` (JSON, unknown fields refused):
//! ```json
//! { "version": 1,
//!   "stores": [ {
//!     "store": "/var/lib/maos/store",          // canonical absolute path of the store directory
//!     "device": 64769, "inode": 1048577,       // REQUIRED pins; an entry lacking either is refused
//!     "database": "transparency.sqlite",       // REQUIRED bare file name of the database artifact
//!     "backend": { "host": "db.internal", "port": 5432, "database": "maos" },
//!                                              // REQUIRED for collective-erase when
//!                                              // MAOS_LOOM_POSTGRES is set; compared before any
//!                                              // connection, never printed
//!     "bearer_sha256": "<64 hex>",             // SHA-256 of the door bearer (never the bearer)
//!     "policy_file": "operator.cedar",         // file NAME inside the registry directory
//!     "sso": { "mode": "off" }                 // explicit off, or:
//!     // "sso": { "mode": "on", "issuers": ["https://idp"], "audience": "maos",
//!     //          "algorithms": ["RS256","ES256"],
//!     //          "jwks_file": "jwks.json"            // XOR "discovery_issuer": "https://idp"
//!     //          , "jwks_ttl_secs": 300, "jwks_min_refresh_secs": 30 }   // discovery only
//!   } ] }
//! ```
//! Policy and key sources are bare file names resolved inside the registry directory, so the
//! registry cannot point at a location the installer does not own.
//!
//! # Protection (every source: registry, policy, keys)
//! Refused unless: every ancestor directory is a real directory (no symlink component) owned by
//! root or the installer uid and not group/world-writable (a root-owned sticky directory such as
//! `/tmp` is accepted); the file is a regular, single-link file, opened with `O_NOFOLLOW`, owned by
//! root or the installer uid, with no setuid/setgid/sticky bits and not group/world-writable
//! (so 0600 and 0644 pass, 0664/0666 do not); and the opened descriptor is the inode the path
//! walk saw. The content is read from that one pinned descriptor (bounded), so a later rename
//! over the path cannot change what was loaded.

use std::ffi::OsString;
use std::fs::{File, Metadata};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

#[cfg(feature = "network")]
use maos_domain::ports::IdentityAssertionPort;
use maos_domain::ports::PolicyDecisionPort;
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[cfg(feature = "network")]
use crate::enterprise_identity::{build_sso_identity, DiscoveryWiring, SsoDownReason, SsoEnv};

/// The installer-controlled trust directory (same `/etc/maos` tree as the installed
/// `host.toml`, `docs/maos.dev/install.md`). Root-owned and root-writable only.
pub const DEFAULT_TRUST_DIR: &str = "/etc/maos/trust";
/// The registry file inside the trust directory.
pub const REGISTRY_FILE: &str = "registry.json";
/// Environment variables that try to choose expected trust. Present (even empty) = refusal.
/// DEBUG/TEST BUILDS ONLY: the one variable [`OperatorTrust::resolve`] consults to find a trust
/// directory other than [`DEFAULT_TRUST_DIR`]. The item does not exist in a release build.
#[cfg(debug_assertions)]
pub const TEST_ONLY_TRUST_DIR_ENV: &str = "MAOS_TEST_ONLY_OPERATOR_TRUST_DIR";
pub const OVERRIDE_ENV: &[&str] = &[
    "MAOS_SSO_JWKS",
    "MAOS_SSO_ISSUERS",
    "MAOS_SSO_AUDIENCE",
    "MAOS_SSO_ALGS",
    "MAOS_SSO_DISCOVERY_ISSUER",
    "MAOS_SSO_JWKS_TTL_SECS",
    "MAOS_SSO_JWKS_MIN_REFRESH_SECS",
    "MAOS_PDP_POLICY_FILE",
    "MAOS_PDP_POLICY_INLINE",
    "MAOS_PDP_POLICY",
    "MAOS_OPERATOR_TRUST_DIR",
    "MAOS_OPERATOR_TRUST_REGISTRY",
];
const MAX_SOURCE_BYTES: u64 = 1 << 20;
const REGISTRY_VERSION: u32 = 1;

/// Which protected source a refusal is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Registry,
    Policy,
    Keys,
}

/// Why a source is not protected from the bearer holder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unprotection {
    NotAbsolute,
    Symlink,
    NotRegularFile,
    NotDirectory,
    WrongOwner,
    /// Group/world-writable (or setuid/setgid/sticky) file or ancestor directory.
    UnsafeMode,
    HardLinked,
    TooLarge,
    /// The opened descriptor is not the inode the path walk saw.
    Replaced,
    BadName,
}

/// A typed trust refusal. Carries no path text, key or credential.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TrustRefusal {
    #[error("operator_trust_registry_missing")]
    RegistryMissing,
    #[error("operator_trust_source_missing: {0:?}")]
    SourceMissing(SourceKind),
    #[error("operator_trust_unprotected: {0:?}: {1:?}")]
    Unprotected(SourceKind, Unprotection),
    #[error("operator_trust_io: {0:?}")]
    Io(SourceKind),
    #[error("operator_trust_parse: {0:?}")]
    Parse(SourceKind),
    #[error("operator_trust_store_not_registered")]
    StoreNotRegistered,
    /// The path is registered but the opened directory is not the pinned device/inode.
    #[error("operator_trust_store_mismatch")]
    StoreMismatch,
    /// The registry entry does not pin BOTH device and inode: a bare path is not an identity.
    #[error("operator_trust_store_pin_missing")]
    StorePinMissing,
    #[error("operator_trust_store_ambiguous")]
    StoreAmbiguous,
    #[error("operator_trust_caller_override: {0}")]
    CallerOverridden(&'static str),
    #[error("operator_trust_store_unidentifiable")]
    StoreUnidentifiable,
    /// The registered store has a different database artifact than the one being opened.
    #[error("operator_trust_artifact_mismatch")]
    ArtifactMismatch,
    /// The opened artifact is not the file the directory handle names (replaced under the open).
    #[error("operator_trust_artifact_replaced")]
    ArtifactReplaced,
    /// The registry entry pins no backend identity for a collective erase.
    #[error("operator_trust_backend_pin_missing")]
    BackendPinMissing,
    /// The configured backend is not the pinned host, port and database.
    #[error("operator_trust_backend_mismatch")]
    BackendMismatch,
    /// The configured backend names no single host and database.
    #[error("operator_trust_backend_unidentifiable")]
    BackendUnidentifiable,
}

impl TrustRefusal {
    /// Stable machine code (the `Display` text up to the first `:`).
    #[must_use]
    pub fn code(&self) -> String {
        let text = self.to_string();
        text.split(':').next().unwrap_or_default().to_owned()
    }
}

/// The actual opened store: canonical path, device and inode taken from the open directory
/// handle. Cannot be built from path text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreIdentity {
    path: PathBuf,
    device: u64,
    inode: u64,
    database: Option<OsString>,
}

impl StoreIdentity {
    /// Identify the directory the process actually holds open.
    ///
    /// # Errors
    /// [`TrustRefusal::StoreUnidentifiable`] when the handle is not a directory or its real path
    /// cannot be read from the kernel (non-Linux Unix: refused, never guessed).
    pub fn from_open_dir(dir: &File) -> Result<Self, TrustRefusal> {
        use std::os::fd::AsRawFd;
        let meta = dir
            .metadata()
            .map_err(|_| TrustRefusal::StoreUnidentifiable)?;
        if !meta.is_dir() {
            return Err(TrustRefusal::StoreUnidentifiable);
        }
        let path = std::fs::read_link(format!("/proc/self/fd/{}", dir.as_raw_fd()))
            .map_err(|_| TrustRefusal::StoreUnidentifiable)?;
        if !path.is_absolute() {
            return Err(TrustRefusal::StoreUnidentifiable);
        }
        Ok(Self {
            path,
            device: meta.dev(),
            inode: meta.ino(),
            database: None,
        })
    }

    /// Name the database artifact (a bare file name inside the directory) the caller is about to
    /// open: the registry pins it, so two databases in one directory are distinguishable.
    #[must_use]
    pub fn with_database(mut self, database: &Path) -> Self {
        self.database = Some(database.as_os_str().to_owned());
        self
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Resolved SSO mode for a store.
#[derive(Debug, Clone)]
pub enum SsoTrust {
    /// Explicitly off: only a valid bearer is required, labelled `single-bearer`.
    Off,
    /// On: the exact verifier configuration, in the type `enterprise_identity` already builds from.
    /// A build without the `network` feature has no SSO adapter: it keeps the pinned fact that
    /// SSO is on (never reading it as off) but carries no verifier configuration.
    On(#[cfg(feature = "network")] SsoEnv),
}

/// The installer-pinned PostgreSQL authority for a collective erase.
#[derive(Debug, Clone)]
struct BackendPin {
    host: String,
    port: u16,
    database: String,
}

/// What the installer pinned for one store. Data plus constructors; holds no bearer.
#[derive(Debug, Clone)]
pub struct TrustRecord {
    store: StoreIdentity,
    bearer_sha256: [u8; 32],
    sso: SsoTrust,
    policy_text: String,
    backend: Option<BackendPin>,
}

impl TrustRecord {
    #[must_use]
    pub fn store(&self) -> &StoreIdentity {
        &self.store
    }

    /// Verify the PostgreSQL backend a collective erase is about to use against the installer's
    /// pin: host, port and database, compared BEFORE any connection or schema initialization.
    /// The connection string is parsed, never printed or returned.
    ///
    /// # Errors
    /// [`TrustRefusal::BackendUnidentifiable`] when the string names no single backend,
    /// [`TrustRefusal::BackendPinMissing`] when the installer pinned none and
    /// [`TrustRefusal::BackendMismatch`] when it differs.
    pub fn verify_backend(&self, connection_string: &str) -> Result<(), TrustRefusal> {
        let (host, port, database) = maos_loom_lite::store::backend_identity(connection_string)
            .map_err(|_| TrustRefusal::BackendUnidentifiable)?;
        let pin = self
            .backend
            .as_ref()
            .ok_or(TrustRefusal::BackendPinMissing)?;
        if pin.host == host.to_ascii_lowercase() && pin.port == port && pin.database == database {
            Ok(())
        } else {
            Err(TrustRefusal::BackendMismatch)
        }
    }

    /// Constant-time check of a presented door bearer against the pinned verifier.
    #[must_use]
    pub fn bearer_matches(&self, presented: &[u8]) -> bool {
        let digest = Sha256::digest(presented);
        // Both sides are fixed-length digests; fold every byte so no early exit.
        digest
            .iter()
            .zip(&self.bearer_sha256)
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
    }

    #[must_use]
    pub fn sso(&self) -> &SsoTrust {
        &self.sso
    }

    /// The pinned Cedar policy source text.
    #[must_use]
    pub fn policy_text(&self) -> &str {
        &self.policy_text
    }

    /// Build the SSO verifier from the pinned configuration: `Ok(None)` only for explicit off.
    ///
    /// # Errors
    /// The [`SsoDownReason`] when the pinned configuration cannot be built (fail closed).
    #[cfg(feature = "network")]
    pub fn build_sso_identity(
        &self,
        discovery: &dyn Fn() -> Result<DiscoveryWiring, SsoDownReason>,
    ) -> Result<Option<Arc<dyn IdentityAssertionPort>>, SsoDownReason> {
        match &self.sso {
            SsoTrust::Off => Ok(None),
            SsoTrust::On(env) => build_sso_identity(env, discovery).map(Some),
        }
    }

    /// Load the pinned policy into the existing Cedar adapter.
    ///
    /// # Errors
    /// [`TrustRefusal::Parse`] (`Policy`) when the pinned text does not load.
    pub fn cedar_adapter(&self) -> Result<Arc<maos_pdp::CedarPolicyAdapter>, TrustRefusal> {
        let adapter = Arc::new(maos_pdp::CedarPolicyAdapter::new());
        adapter
            .load_policy(&self.policy_text)
            .map_err(|_| TrustRefusal::Parse(SourceKind::Policy))?;
        Ok(adapter)
    }
}

/// The resolver. No state, no override.
pub struct OperatorTrust;

impl OperatorTrust {
    /// Resolve the opened store against the installed registry ([`DEFAULT_TRUST_DIR`], owner root).
    ///
    /// # Errors
    /// A [`TrustRefusal`]; the caller must refuse before any effect.
    pub fn resolve(opened_store: &StoreIdentity) -> Result<TrustRecord, TrustRefusal> {
        let (trust_dir, installer_uid) = Self::trust_location()?;
        Self::resolve_under(&trust_dir, installer_uid, opened_store)
    }

    /// DEBUG/TEST BUILDS ONLY — never present in a release binary, not an operator-facing
    /// override. See the module docs ("Test-only trust directory").
    #[cfg(debug_assertions)]
    fn trust_location() -> Result<(PathBuf, u32), TrustRefusal> {
        match std::env::var_os(TEST_ONLY_TRUST_DIR_ENV) {
            Some(dir) => {
                let uid = std::fs::metadata("/proc/self")
                    .map_err(|_| TrustRefusal::StoreUnidentifiable)?
                    .uid();
                Ok((PathBuf::from(dir), uid))
            }
            None => Ok((PathBuf::from(DEFAULT_TRUST_DIR), 0)),
        }
    }

    /// Release twin: the installed location only, no environment read.
    #[cfg(not(debug_assertions))]
    fn trust_location() -> Result<(PathBuf, u32), TrustRefusal> {
        Ok((PathBuf::from(DEFAULT_TRUST_DIR), 0))
    }

    /// [`Self::resolve`] over an explicit trust directory and installer uid (root is always an
    /// accepted owner). For installer verification and tests ONLY: never feed it from the
    /// environment, configuration or argv.
    ///
    /// # Errors
    /// A [`TrustRefusal`].
    pub fn resolve_under(
        trust_dir: &Path,
        installer_uid: u32,
        opened_store: &StoreIdentity,
    ) -> Result<TrustRecord, TrustRefusal> {
        if let Some(name) = override_name(|name| std::env::var_os(name)) {
            return Err(TrustRefusal::CallerOverridden(name));
        }
        let owner = Owner { installer_uid };
        let raw = read_protected(&trust_dir.join(REGISTRY_FILE), owner, MAX_SOURCE_BYTES)
            .map_err(|fault| fault.refusal(SourceKind::Registry, TrustRefusal::RegistryMissing))?;
        let registry: RegistryFile =
            serde_json::from_slice(&raw).map_err(|_| TrustRefusal::Parse(SourceKind::Registry))?;
        if registry.version != REGISTRY_VERSION {
            return Err(TrustRefusal::Parse(SourceKind::Registry));
        }
        let mut matching = registry
            .stores
            .into_iter()
            .filter(|entry| entry.store == opened_store.path);
        let entry = matching.next().ok_or(TrustRefusal::StoreNotRegistered)?;
        if matching.next().is_some() {
            return Err(TrustRefusal::StoreAmbiguous);
        }
        let (Some(device), Some(inode)) = (entry.device, entry.inode) else {
            return Err(TrustRefusal::StorePinMissing);
        };
        if device != opened_store.device || inode != opened_store.inode {
            return Err(TrustRefusal::StoreMismatch);
        }
        // The directory pin does not distinguish two database files in it: the installer names
        // the artifact too, and it must be the one the caller is about to open.
        let Some(database) = entry.database.as_deref() else {
            return Err(TrustRefusal::StorePinMissing);
        };
        if sibling(Path::new("/"), database).is_err() {
            return Err(TrustRefusal::Parse(SourceKind::Registry));
        }
        if opened_store.database.as_deref() != Some(std::ffi::OsStr::new(database)) {
            return Err(TrustRefusal::ArtifactMismatch);
        }
        let bearer_sha256 = parse_sha256(&entry.bearer_sha256)?;
        let source = |name: &str, kind: SourceKind| -> Result<Vec<u8>, TrustRefusal> {
            let path = sibling(trust_dir, name).map_err(|u| TrustRefusal::Unprotected(kind, u))?;
            read_protected(&path, owner, MAX_SOURCE_BYTES)
                .map_err(|fault| fault.refusal(kind, TrustRefusal::SourceMissing(kind)))
        };
        let text =
            |bytes: Vec<u8>, kind| String::from_utf8(bytes).map_err(|_| TrustRefusal::Parse(kind));
        let policy_text = text(
            source(&entry.policy_file, SourceKind::Policy)?,
            SourceKind::Policy,
        )?;
        let sso = match entry.sso.mode {
            SsoMode::Off => {
                if entry.sso.any_on_field() {
                    return Err(TrustRefusal::Parse(SourceKind::Registry));
                }
                SsoTrust::Off
            }
            SsoMode::On => {
                let keys = match (&entry.sso.jwks_file, &entry.sso.discovery_issuer) {
                    (Some(file), None) => {
                        Some(text(source(file, SourceKind::Keys)?, SourceKind::Keys)?)
                    }
                    (None, Some(_)) => None,
                    _ => return Err(TrustRefusal::Parse(SourceKind::Registry)),
                };
                let algorithms = entry.sso.algorithms.as_deref().unwrap_or_default();
                if entry.sso.issuers.is_empty() || algorithms.is_empty() {
                    return Err(TrustRefusal::Parse(SourceKind::Registry));
                }
                let audience = entry
                    .sso
                    .audience
                    .clone()
                    .ok_or(TrustRefusal::Parse(SourceKind::Registry))?;
                #[cfg(feature = "network")]
                {
                    SsoTrust::On(SsoEnv {
                        jwks: keys,
                        issuers: Some(entry.sso.issuers.join(",")),
                        audience: Some(audience),
                        algs: Some(algorithms.join(",")),
                        discovery_issuer: entry.sso.discovery_issuer.clone(),
                        jwks_ttl_secs: entry.sso.jwks_ttl_secs.map(|n| n.to_string()),
                        jwks_min_refresh_secs: entry
                            .sso
                            .jwks_min_refresh_secs
                            .map(|n| n.to_string()),
                        invalid: None,
                    })
                }
                // No SSO adapter in this build: the pinned entry was still fully validated and
                // its key source still read under the protection checks, and the record says SSO
                // is on, so the caller refuses; it is never read as off.
                #[cfg(not(feature = "network"))]
                {
                    let _ = (keys, audience);
                    SsoTrust::On()
                }
            }
        };
        Ok(TrustRecord {
            store: opened_store.clone(),
            backend: entry.backend.map(|backend| BackendPin {
                host: backend.host.to_ascii_lowercase(),
                port: backend.port,
                database: backend.database,
            }),
            bearer_sha256,
            sso,
            policy_text,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RegistryFile {
    version: u32,
    stores: Vec<StoreEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoreEntry {
    store: PathBuf,
    device: Option<u64>,
    inode: Option<u64>,
    /// The bare file name of the database artifact inside the store directory.
    database: Option<String>,
    /// The PostgreSQL authority a `collective.erase` against this store may use.
    backend: Option<BackendEntry>,
    bearer_sha256: String,
    policy_file: String,
    sso: SsoEntry,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct BackendEntry {
    host: String,
    port: u16,
    database: String,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum SsoMode {
    Off,
    On,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SsoEntry {
    mode: SsoMode,
    #[serde(default)]
    issuers: Vec<String>,
    audience: Option<String>,
    algorithms: Option<Vec<String>>,
    jwks_file: Option<String>,
    discovery_issuer: Option<String>,
    jwks_ttl_secs: Option<u64>,
    jwks_min_refresh_secs: Option<u64>,
}

impl SsoEntry {
    fn any_on_field(&self) -> bool {
        !self.issuers.is_empty()
            || self.audience.is_some()
            || self.algorithms.is_some()
            || self.jwks_file.is_some()
            || self.discovery_issuer.is_some()
            || self.jwks_ttl_secs.is_some()
            || self.jwks_min_refresh_secs.is_some()
    }
}

fn parse_sha256(hex_text: &str) -> Result<[u8; 32], TrustRefusal> {
    hex::decode(hex_text)
        .ok()
        .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
        .ok_or(TrustRefusal::Parse(SourceKind::Registry))
}

/// The first reserved override variable present in the launching environment.
fn override_name(get: impl Fn(&str) -> Option<OsString>) -> Option<&'static str> {
    OVERRIDE_ENV
        .iter()
        .copied()
        .find(|name| get(name).is_some())
}

/// `trust_dir/name` for a bare file name only.
fn sibling(trust_dir: &Path, name: &str) -> Result<PathBuf, Unprotection> {
    let mut parts = Path::new(name).components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(only)), None) if only == name && !name.contains('\0') => {
            Ok(trust_dir.join(name))
        }
        _ => Err(Unprotection::BadName),
    }
}

#[derive(Clone, Copy)]
struct Owner {
    installer_uid: u32,
}

impl Owner {
    fn accepts(self, uid: u32) -> bool {
        uid == 0 || uid == self.installer_uid
    }
}

enum Fault {
    Missing,
    Unprotected(Unprotection),
    Io,
}

impl Fault {
    fn refusal(self, kind: SourceKind, missing: TrustRefusal) -> TrustRefusal {
        match self {
            Self::Missing => missing,
            Self::Unprotected(why) => TrustRefusal::Unprotected(kind, why),
            Self::Io => TrustRefusal::Io(kind),
        }
    }
}

fn fault_of(error: &std::io::Error) -> Fault {
    match error.kind() {
        std::io::ErrorKind::NotFound => Fault::Missing,
        _ if error.raw_os_error() == Some(rustix::io::Errno::LOOP.raw_os_error()) => {
            Fault::Unprotected(Unprotection::Symlink)
        }
        _ => Fault::Io,
    }
}

fn check_ancestors(file: &Path, owner: Owner) -> Result<(), Fault> {
    if !file.is_absolute() {
        return Err(Fault::Unprotected(Unprotection::NotAbsolute));
    }
    let mut current = PathBuf::new();
    for component in file.parent().unwrap_or(file).components() {
        match component {
            Component::RootDir => current.push("/"),
            Component::Normal(part) => current.push(part),
            _ => return Err(Fault::Unprotected(Unprotection::NotAbsolute)),
        }
        let meta = std::fs::symlink_metadata(&current).map_err(|e| fault_of(&e))?;
        if meta.file_type().is_symlink() {
            return Err(Fault::Unprotected(Unprotection::Symlink));
        }
        if !meta.is_dir() {
            return Err(Fault::Unprotected(Unprotection::NotDirectory));
        }
        if !owner.accepts(meta.uid()) {
            return Err(Fault::Unprotected(Unprotection::WrongOwner));
        }
        // A root-owned sticky directory (`/tmp`) lets nobody replace another user's entry.
        let sticky_root = meta.mode() & 0o1000 != 0 && meta.uid() == 0;
        if meta.mode() & 0o022 != 0 && !sticky_root {
            return Err(Fault::Unprotected(Unprotection::UnsafeMode));
        }
    }
    Ok(())
}

fn check_file(meta: &Metadata, owner: Owner, limit: u64) -> Result<(), Fault> {
    if !meta.is_file() {
        return Err(Fault::Unprotected(Unprotection::NotRegularFile));
    }
    if !owner.accepts(meta.uid()) {
        return Err(Fault::Unprotected(Unprotection::WrongOwner));
    }
    if meta.mode() & 0o7022 != 0 {
        return Err(Fault::Unprotected(Unprotection::UnsafeMode));
    }
    if meta.nlink() != 1 {
        return Err(Fault::Unprotected(Unprotection::HardLinked));
    }
    if meta.len() > limit {
        return Err(Fault::Unprotected(Unprotection::TooLarge));
    }
    Ok(())
}

/// Load one protected source: ancestor walk, `O_NOFOLLOW` open, checks on the opened descriptor,
/// identity against the walk, bounded read from that one descriptor.
fn read_protected(path: &Path, owner: Owner, limit: u64) -> Result<Vec<u8>, Fault> {
    check_ancestors(path, owner)?;
    let walked = std::fs::symlink_metadata(path).map_err(|e| fault_of(&e))?;
    if walked.file_type().is_symlink() {
        return Err(Fault::Unprotected(Unprotection::Symlink));
    }
    let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(flags.bits() as i32)
        .open(path)
        .map_err(|e| fault_of(&e))?;
    let opened = file.metadata().map_err(|_| Fault::Io)?;
    check_file(&opened, owner, limit)?;
    if (opened.dev(), opened.ino()) != (walked.dev(), walked.ino()) {
        return Err(Fault::Unprotected(Unprotection::Replaced));
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Fault::Io)?;
    if bytes.len() as u64 > limit {
        return Err(Fault::Unprotected(Unprotection::TooLarge));
    }
    Ok(bytes)
}

/// Story 24.4 — one installer-owned source OUTSIDE the trust registry (the containment rules
/// file): the same protection as every registry source (trusted owner and ancestors, safe modes,
/// no symlink substitution, a bounded read from the one verified descriptor). The trusted owner
/// is root; in a debug build only, also the invoking uid (the same affordance
/// [`OperatorTrust::resolve`] gives the test trust directory, absent from a release binary).
///
/// # Errors
/// The typed [`Unprotection`], or `None` inside `Err` for a missing or unreadable file.
pub(crate) fn read_installer_file(
    path: &Path,
    limit: u64,
) -> Result<Vec<u8>, Option<Unprotection>> {
    read_protected(
        path,
        Owner {
            installer_uid: installer_uid(),
        },
        limit,
    )
    .map_err(|fault| match fault {
        Fault::Unprotected(why) => Some(why),
        Fault::Missing | Fault::Io => None,
    })
}

/// Why a file the installer rule governs would be rejected, judged without reading it: the same
/// ancestor walk and file checks [`read_installer_file`] runs. `None` when it passes, and when it
/// cannot be judged (missing or unreadable: the reader reports that itself).
pub(crate) fn installer_protection(path: &Path) -> Option<Unprotection> {
    let owner = Owner {
        installer_uid: installer_uid(),
    };
    let judged = check_ancestors(path, owner).and_then(|()| {
        let meta = std::fs::symlink_metadata(path).map_err(|e| fault_of(&e))?;
        if meta.file_type().is_symlink() {
            return Err(Fault::Unprotected(Unprotection::Symlink));
        }
        check_file(&meta, owner, u64::MAX)
    });
    match judged {
        Err(Fault::Unprotected(why)) => Some(why),
        Ok(()) | Err(Fault::Missing | Fault::Io) => None,
    }
}

#[cfg(debug_assertions)]
fn installer_uid() -> u32 {
    std::fs::metadata("/proc/self").map_or(0, |meta| meta.uid())
}

#[cfg(not(debug_assertions))]
fn installer_uid() -> u32 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reserved_override_variable_is_refused_by_name() {
        for name in OVERRIDE_ENV {
            let hit = override_name(|candidate| (candidate == *name).then(OsString::new));
            assert_eq!(hit, Some(*name));
        }
        assert_eq!(override_name(|_| None), None);
    }

    #[test]
    fn only_a_bare_file_name_is_a_source() {
        let dir = Path::new("/trust");
        assert!(sibling(dir, "policy.cedar").is_ok());
        for bad in ["", ".", "..", "../x", "a/b", "/etc/passwd", "a/"] {
            assert_eq!(sibling(dir, bad), Err(Unprotection::BadName), "{bad:?}");
        }
    }

    #[test]
    fn sha256_pin_must_be_exactly_32_hex_bytes() {
        assert!(parse_sha256(&"ab".repeat(32)).is_ok());
        assert!(parse_sha256(&"ab".repeat(31)).is_err());
        assert!(parse_sha256("zz").is_err());
    }
}
