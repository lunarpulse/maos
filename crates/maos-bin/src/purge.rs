#![forbid(unsafe_code)]

//! Story 16-4 — authoritative enumeration of state MAOS writes.
//!
//! Paths come from their production resolvers. The explicit legacy leg is
//! `$HOME/.local/share/maos`: `maos-skill` still writes there even when
//! `XDG_DATA_HOME` points elsewhere, and the memory, registry, yank-cursor and
//! migration-plan stores resolve over the ranked data roots of
//! `maos_domain::data_root` (22-1), so data may still sit under it. That leg is
//! permanent; it is not a transitional compatibility alias.

use std::path::{Path, PathBuf};

use maos_domain::ports::SecretKey;

/// Reserved namespace for a durable OTLP checkpoint beside a Transparency Log.
pub const OTEL_CURSOR_PREFIX: &str = "otel-cursor.v1.";

/// Return the one OTLP checkpoint path for this database. A database in the
/// reserved checkpoint namespace is rejected rather than opened as a cursor.
pub fn otel_cursor_path(database: &Path) -> Option<PathBuf> {
    let name = database.file_name()?;
    if name
        .as_encoded_bytes()
        .starts_with(OTEL_CURSOR_PREFIX.as_bytes())
    {
        return None;
    }
    let mut tag = 0xcbf2_9ce4_8422_2325_u64;
    for byte in b"maos.otel-db.v1\0".iter().chain(name.as_encoded_bytes()) {
        tag = (tag ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    Some(database.with_file_name(format!("{OTEL_CURSOR_PREFIX}{tag:016x}")))
}

#[path = "purge_runtime.rs"]
mod runtime_residue;

const BINARY_REMOVAL_HINT: &str = "Remove package-owned binaries with your installer: dpkg -r maos; rpm -e maos; pacman -R maos; brew uninstall maos; or cargo uninstall maos-bin maos-cli maos-spirit-cli maos-registry";

/// Who authored a root entry. Purge may remove only [`WrittenBy::Maos`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WrittenBy {
    Maos,
    Operator,
}

/// Files and directories require different removal and empty-parent handling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RootKind {
    File,
    Directory,
    /// Story 19-3 — a Worker workspaces root. Podman's `:U` volume option
    /// hands each workspace to the Worker's mapped subuid, so the files a
    /// Worker wrote cannot be unlinked by this user: removal falls back to
    /// `podman unshare`, and a tree it cannot remove is reported residue.
    WorkerWorkspaces,
}

/// One resolved item in the MAOS footprint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaosRoot {
    pub label: &'static str,
    pub path: PathBuf,
    pub kind: RootKind,
    pub written_by: WrittenBy,
}

/// Enumerate every local root MAOS may write without touching the filesystem.
///
/// The result is sorted and deduplicated. Operator-authored config entries are
/// carried in the same type so deletion code cannot accidentally treat the
/// whole config directory as MAOS-owned.
pub fn maos_roots() -> Vec<MaosRoot> {
    let default_audit = maos_audit::default_transparency_log_path();
    let audit = maos_audit::transparency_log_path_for_tenant_mode(
        std::env::var_os("MAOS_LOOM_POSTGRES").is_some(),
        std::env::var("MAOS_LOOM_HOME_TEAM").ok().as_deref(),
    )
    .unwrap_or_else(|_| default_audit.clone());
    let journal = maos_audit::default_journal_path();
    let memory = maos_audit::default_memory_root();
    let proofs = maos_audit::default_erasure_proofs_dir();
    let archives = maos_audit::default_archive_dir();
    let audit_key = maos_domain::audit_key::default_audit_key_path();
    let config_dir = audit_key
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();

    let mut roots = Vec::with_capacity(20);
    if let Ok(Some(home)) = maos_domain::operator_door::maos_home() {
        push(
            &mut roots,
            "Worker workspaces",
            home.join("workspaces"),
            RootKind::WorkerWorkspaces,
            WrittenBy::Maos,
        );
        // Story 43.10 — named on their own so the listing and the receipt say the sealed tasks and their key are
        // gone, although the home holds both.
        push(
            &mut roots,
            "task store",
            home.join(maos_task_store::STORE_DIR),
            RootKind::Directory,
            WrittenBy::Maos,
        );
        push(
            &mut roots,
            "task store master key",
            home.join(maos_task_store::KEY_DIR)
                .join(maos_task_store::MASTER_KEY_FILE),
            RootKind::File,
            WrittenBy::Maos,
        );
        push(
            &mut roots,
            "MAOS home",
            home,
            RootKind::Directory,
            WrittenBy::Maos,
        );
    }
    // Story 19-3 — a relocated workspaces root (`MAOS_WORKER_WORKSPACES_ROOT`,
    // used verbatim, same rules as `worker_workspace`), kept off the audit
    // filesystem. `<home>/workspaces` stays enumerated: runs before the
    // relocation wrote there. A relative value is refused by
    // `validate_purge_roots`, as the daemon refuses it.
    if let Some(path) =
        std::env::var_os("MAOS_WORKER_WORKSPACES_ROOT").filter(|value| !value.is_empty())
    {
        push(
            &mut roots,
            "Worker workspaces override",
            PathBuf::from(path),
            RootKind::WorkerWorkspaces,
            WrittenBy::Maos,
        );
    }
    for (label, path, kind) in [
        ("Transparency Log", audit.clone(), RootKind::File),
        (
            "default Transparency Log and memory index",
            default_audit.clone(),
            RootKind::File,
        ),
        ("Lifecycle Journal", journal.clone(), RootKind::File),
        ("private memory", memory.clone(), RootKind::Directory),
        ("erasure proofs", proofs.clone(), RootKind::Directory),
        ("Spirit archives", archives.clone(), RootKind::Directory),
        // Story 22-6 (ADR-072): sealed audit segments sit beside their log.
        ("audit segments", segments_dir(&audit), RootKind::Directory),
        (
            "default audit segments",
            segments_dir(&default_audit),
            RootKind::Directory,
        ),
        (
            "certificate revocation lists",
            maos_domain::revocation::default_crl_dir(),
            RootKind::Directory,
        ),
    ] {
        push(&mut roots, label, path, kind, WrittenBy::Maos);
    }
    push(
        &mut roots,
        "audit signing key",
        audit_key,
        RootKind::File,
        WrittenBy::Maos,
    );
    push(
        &mut roots,
        "Spirit publisher signing key",
        config_dir.join("spirit-signing.key"),
        RootKind::File,
        WrittenBy::Operator,
    );
    push(
        &mut roots,
        "operator configuration",
        config_dir.join("operator.toml"),
        RootKind::File,
        WrittenBy::Operator,
    );

    // Explicit store overrides are enumerated independently of resolver
    // precedence: when MAOS_HOME is set it SHADOWS MAOS_AUDIT_DB /
    // MAOS_JOURNAL_PATH in the resolvers, but a database written under the
    // override before MAOS_HOME was set is still MAOS state. Dedup collapses
    // the leg when the override is the resolved path.
    for (var, label) in [
        ("MAOS_AUDIT_DB", "Transparency Log override"),
        ("MAOS_JOURNAL_PATH", "Lifecycle Journal override"),
    ] {
        if let Some(path) = std::env::var_os(var).filter(|value| !value.is_empty()) {
            push(
                &mut roots,
                label,
                PathBuf::from(path),
                RootKind::File,
                WrittenBy::Maos,
            );
        }
    }
    if let Some(path) = std::env::var_os("MAOS_AUDIT_DB").filter(|value| !value.is_empty()) {
        push(
            &mut roots,
            "audit segments override",
            segments_dir(Path::new(&path)),
            RootKind::Directory,
            WrittenBy::Maos,
        );
    }

    // Aggregate only the canonical XDG/HOME data tree. Explicit MAOS_* store
    // overrides remain scoped to the exact resolver outputs above: an override
    // such as `/work/maos/cache` must never widen deletion to `/work/maos`.
    for path in [&default_audit, &journal, &memory, &proofs, &archives] {
        if let Some(data_root) = resolved_maos_data_root(path) {
            push(
                &mut roots,
                "MAOS data tree",
                data_root,
                RootKind::Directory,
                WrittenBy::Maos,
            );
        }
    }

    // Permanent legacy policy-G leg. Registry and skill resolvers ignore XDG
    // and fall back to /tmp when HOME is unavailable. Resolution mirrors the
    // producers exactly (`std::env::var`, no empty filter): a set-but-empty
    // HOME yields the producers' relative path, which validate_purge_roots
    // then refuses loudly instead of enumerating a tree the producers never
    // wrote.
    let legacy_home = std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp"));
    push(
        &mut roots,
        "legacy registry and skills data tree",
        legacy_home.join(".local/share/maos"),
        RootKind::Directory,
        WrittenBy::Maos,
    );
    // 22-1 AC6 (D-22-1-10 A): the memory root, registry store (its yank cursor sits
    // inside) and migration plans resolve over ranked data roots, so a store can sit
    // under any of them. Enumerate every location a resolver can now return.
    for (label, rel) in [
        ("private memory", "memory"),
        ("registry store", "registry"),
        ("migration plans", "upgrade-plans"),
        // Story 23-5 (D-23-5-15 A): the A2A card-signing key and its public JWK.
        ("A2A card signing key", "a2a"),
    ] {
        for path in maos_domain::data_root::locations(rel) {
            push(
                &mut roots,
                label,
                path,
                RootKind::Directory,
                WrittenBy::Maos,
            );
        }
    }
    // Registry import-bundle scratch (`maos-registry/src/import.rs`): written
    // under `$HOME/.cache/maos/import` with the same HOME semantics, or under
    // MAOS_IMPORT_SCRATCH_ROOT when set.
    let import_scratch = std::env::var_os("MAOS_IMPORT_SCRATCH_ROOT")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| legacy_home.join(".cache/maos/import"));
    push(
        &mut roots,
        "registry import cache",
        import_scratch,
        RootKind::Directory,
        WrittenBy::Maos,
    );
    if let Some(cursor) =
        std::env::var_os("MAOS_REGISTRY_YANK_CURSOR_PATH").filter(|value| !value.is_empty())
    {
        push(
            &mut roots,
            "registry yank cursor",
            PathBuf::from(cursor),
            RootKind::File,
            WrittenBy::Maos,
        );
    }
    if let Some(holds) =
        std::env::var_os("MAOS_QUARANTINE_STORE_PATH").filter(|value| !value.is_empty())
    {
        push(
            &mut roots,
            "quarantine holds",
            PathBuf::from(holds),
            RootKind::File,
            WrittenBy::Maos,
        );
    }

    roots.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then(left.written_by.cmp(&right.written_by))
            .then(left.kind.cmp(&right.kind))
    });
    roots.dedup_by(|left, right| {
        left.path == right.path && left.written_by == right.written_by && left.kind == right.kind
    });
    roots
}

fn push(
    roots: &mut Vec<MaosRoot>,
    label: &'static str,
    path: PathBuf,
    kind: RootKind,
    written_by: WrittenBy,
) {
    roots.push(MaosRoot {
        label,
        path,
        kind,
        written_by,
    });
}

fn resolved_maos_data_root(path: &Path) -> Option<PathBuf> {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".local/share"))
        })
        .unwrap_or_else(|| PathBuf::from("/var/lib"));
    let root = data_home.join("maos");
    path.starts_with(&root).then_some(root)
}

/// MAOS-written siblings of an audit database that lives OUTSIDE every
/// aggregated tree (e.g. a relocated `MAOS_AUDIT_DB`): the team binding, the
/// CLI export cursor, the air-gap stub, and any leaked SIEM snapshot copies.
/// Reads the parent directory once — called from `run`, not from the pure
/// `maos_roots`.
fn audit_sidecar_roots(database: &Path) -> Vec<MaosRoot> {
    let mut roots = Vec::new();
    push(
        &mut roots,
        "audit team binding",
        maos_audit::transparency_log_team_binding_path(database),
        RootKind::File,
        WrittenBy::Maos,
    );
    let Some(dir) = database.parent() else {
        return roots;
    };
    for name in ["export-seq.json", "transparency.airgap-stub.log"] {
        push(
            &mut roots,
            "audit export residue",
            dir.join(name),
            RootKind::File,
            WrittenBy::Maos,
        );
    }
    let otel_checkpoint = otel_cursor_path(database);
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let name = entry.file_name();
            if let Some(checkpoint) = &otel_checkpoint {
                let lossy = name.to_string_lossy();
                let suffix = checkpoint
                    .file_name()
                    .and_then(|base| lossy.strip_prefix(base.to_str()?));
                if suffix.is_some_and(|suffix| {
                    suffix.is_empty()
                        || suffix.starts_with(".tmp-")
                        || suffix.starts_with(".corrupt-")
                }) {
                    push(
                        &mut roots,
                        "OTLP export residue",
                        entry.path(),
                        RootKind::File,
                        WrittenBy::Maos,
                    );
                }
            }
            if maos_audit::siem_cursor::is_generated_name(database, &name) {
                if !is_regular_non_sqlite_candidate(&entry.path()) {
                    continue;
                }
                push(
                    &mut roots,
                    "SIEM cursor residue",
                    entry.path(),
                    RootKind::File,
                    WrittenBy::Maos,
                );
            } else if maos_audit::siem_cursor::is_generated_snapshot_name(database, &name) {
                push(
                    &mut roots,
                    "leaked audit SIEM snapshot",
                    entry.path(),
                    RootKind::File,
                    WrittenBy::Maos,
                );
            }
        }
    }
    roots
}

/// A cursor-family name is purge-owned only when it is a regular, readable file
/// that does not start with the SQLite header (the cursor runtime refuses a real
/// SQLite document there). Malformed ordinary cursors still qualify; unreadable or
/// non-regular entries are left for the operator.
fn is_regular_non_sqlite_candidate(path: &Path) -> bool {
    use std::io::Read;
    const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut head = Vec::with_capacity(SQLITE_HEADER.len());
    if file
        .take(SQLITE_HEADER.len() as u64)
        .read_to_end(&mut head)
        .is_err()
    {
        return false;
    }
    head != SQLITE_HEADER
}

/// Tenant Transparency Logs retained under `--keep-log` beyond the resolved
/// team's own: every `teams/<sibling>/transparency.sqlite` that exists.
fn sibling_team_logs(keep_log: bool, audit_path: &Path) -> Vec<PathBuf> {
    if !keep_log {
        return Vec::new();
    }
    let Some(team_dir) = audit_path.parent().filter(|parent| {
        parent
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name == "teams")
    }) else {
        return Vec::new();
    };
    let Some(entries) = team_dir
        .parent()
        .and_then(|teams| std::fs::read_dir(teams).ok())
    else {
        return Vec::new();
    };
    let mut logs: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path().join("transparency.sqlite"))
        .filter(|candidate| *candidate != audit_path && candidate.is_file())
        .collect();
    logs.sort();
    logs
}

/// Every MAOS-owned credential, from the closed `SecretKey::ALL` (Story 18-8
/// AC2: the eight MCP bearers ride the same list; Story 23-8: the KMS bearer;
/// Story 23-1: the eight MCP OAuth client secrets; Story 23-4: the SIEM client key).
fn known_secret_keys() -> [(SecretKey, &'static str); SecretKey::ALL.len()] {
    maos_domain::ports::SecretKey::ALL.map(|key| {
        let label = match key {
            maos_domain::ports::SecretKey::AnthropicApiKey => "Anthropic API credential",
            maos_domain::ports::SecretKey::OpenAiApiKey => "OpenAI API credential",
            maos_domain::ports::SecretKey::GeminiApiKey => "Gemini API credential",
            maos_domain::ports::SecretKey::KimiApiKey => "Kimi API credential",
            maos_domain::ports::SecretKey::KmsBearer => "KMS bearer credential",
            SecretKey::OtlpBearer => "OTLP bearer credential",
            SecretKey::SiemClientKey => "SIEM client private key",
            maos_domain::ports::SecretKey::McpBearer(_)
            | maos_domain::ports::SecretKey::McpClientSecret(_) => key.as_str(),
        };
        (key, label)
    })
}

// The keyring stack is unix-only in this build (air-gap doctrine, ADR-067):
// non-unix purge refuses at the lock gate before either helper is reachable.
#[cfg(unix)]
fn keyring_store() -> Option<maos_secrets::KeyringSecretStore> {
    maos_domain::operator_door::maos_home()
        .ok()
        .flatten()
        .map(|home| maos_secrets::KeyringSecretStore::for_home(&home))
}

fn secret_receipt_roots(disposition: &str) -> Vec<ReceiptRoot> {
    known_secret_keys()
        .into_iter()
        .map(|(key, _)| ReceiptRoot {
            path: format!("keyring://maos/{}", key.as_str()),
            written_by: WrittenBy::Maos,
            disposition: disposition.to_string(),
        })
        .collect()
}

#[cfg(unix)]
fn delete_known_secrets<F>(
    store: Option<&maos_secrets::KeyringSecretStore>,
    mut record: F,
) -> Result<Vec<(&'static str, String)>, PurgeError>
where
    F: FnMut(usize, &str) -> Result<(), PurgeError>,
{
    let mut dispositions = Vec::new();
    for (index, (key, label)) in known_secret_keys().into_iter().enumerate() {
        let disposition = match store {
            Some(store) => match maos_domain::ports::SecretStore::delete(store, key) {
                Ok(maos_domain::ports::SecretDeleteStatus::Removed) => "removed",
                Ok(maos_domain::ports::SecretDeleteStatus::Absent) => "absent",
                Err(_) => "backend-unavailable",
            },
            None => "backend-unavailable",
        };
        record(index, disposition)?;
        dispositions.push((label, disposition.to_string()));
    }
    Ok(dispositions)
}

#[derive(Debug)]
pub enum PurgeError {
    Usage(String),
    Configuration(String),
    ResidueRemaining(usize),
    StoreInUse(PathBuf),
    OfflineOperationInProgress(PathBuf),
    LockUnavailable {
        path: PathBuf,
        reason: String,
    },
    ReceiptRefused(String),
    Io {
        operation: &'static str,
        path: PathBuf,
        source: std::io::Error,
    },
    Audit(String),
}

impl PurgeError {
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::StoreInUse(_) | Self::OfflineOperationInProgress(_) => 69,
            Self::LockUnavailable { .. } | Self::ReceiptRefused(_) | Self::Configuration(_) => 78,
            Self::Usage(_) | Self::Io { .. } | Self::Audit(_) | Self::ResidueRemaining(_) => 1,
        }
    }
}

impl std::fmt::Display for PurgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Usage(message) => write!(
                f,
                "{message}\nUsage: maos purge [--yes] [--dry-run] [--keep-log] [--receipt <path>]"
            ),
            Self::Configuration(message) => write!(f, "purge configuration invalid: {message}"),
            Self::ResidueRemaining(left) => write!(f, "complete with residue: {left} left; inspect the receipt and reported removal commands"),
            Self::StoreInUse(path) => write!(
                f,
                "{} is held by a running MAOS process — StoreInUse, refusing to erase from a live store",
                path.display()
            ),
            Self::OfflineOperationInProgress(path) => write!(
                f,
                "an offline durable operation holds {} — OfflineOperationInProgress, refusing to boot a root into it",
                path.display()
            ),
            Self::LockUnavailable { path, reason } => write!(
                f,
                "cannot lock store directory {} ({reason}) — LockUnavailable",
                path.display()
            ),
            Self::ReceiptRefused(reason) => {
                write!(f, "purge receipt refused — ReceiptPathUnsafe: {reason}")
            }
            Self::Io {
                operation,
                path,
                source,
            } => write!(f, "{operation} {}: {source}", path.display()),
            Self::Audit(reason) => write!(f, "purge audit operation failed: {reason}"),
        }
    }
}

impl std::error::Error for PurgeError {}

#[derive(Debug)]
struct PurgeOptions {
    confirmed: bool,
    keep_log: bool,
    receipt: Option<PathBuf>,
}

impl PurgeOptions {
    fn parse(args: &[String]) -> Result<Self, PurgeError> {
        let mut options = Self {
            confirmed: false,
            keep_log: false,
            receipt: None,
        };
        let mut explicit_dry_run = false;
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--yes" => options.confirmed = true,
                "--dry-run" => explicit_dry_run = true,
                "--keep-log" => options.keep_log = true,
                "--receipt" => {
                    index += 1;
                    let path = args.get(index).ok_or_else(|| {
                        PurgeError::Usage("--receipt requires a path".to_string())
                    })?;
                    if path.is_empty() || path.starts_with('-') {
                        return Err(PurgeError::Usage(
                            "--receipt requires a non-option path".to_string(),
                        ));
                    }
                    options.receipt = Some(PathBuf::from(path));
                }
                unknown => {
                    return Err(PurgeError::Usage(format!(
                        "unknown purge option '{unknown}'"
                    )));
                }
            }
            index += 1;
        }
        if explicit_dry_run && options.confirmed {
            return Err(PurgeError::Usage(
                "--dry-run and --yes are mutually exclusive".to_string(),
            ));
        }
        Ok(options)
    }
}

#[derive(Debug)]
struct PlannedRoot {
    root: MaosRoot,
    initially_present: bool,
}

#[derive(Debug)]
struct FilesystemSnapshot {
    missing_paths: Vec<PathBuf>,
}

impl FilesystemSnapshot {
    fn capture(roots: &[MaosRoot]) -> Result<Self, PurgeError> {
        let mut missing_paths = Vec::new();
        for root in roots {
            let mut candidate = Some(root.path.as_path());
            while let Some(path) = candidate {
                match std::fs::symlink_metadata(path) {
                    Ok(_) => break,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        missing_paths.push(path.to_path_buf());
                        candidate = path.parent();
                    }
                    Err(source) => {
                        return Err(PurgeError::Io {
                            operation: "snapshot",
                            path: path.to_path_buf(),
                            source,
                        });
                    }
                }
            }
        }
        missing_paths.sort_by_key(|path| std::cmp::Reverse(path.components().count()));
        missing_paths.dedup();
        Ok(Self { missing_paths })
    }

    fn restore(&self) -> Result<(), PurgeError> {
        for path in &self.missing_paths {
            match std::fs::symlink_metadata(path) {
                Ok(metadata) if metadata.is_dir() => match std::fs::remove_dir(path) {
                    Ok(()) => {}
                    Err(error)
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::NotFound | std::io::ErrorKind::DirectoryNotEmpty
                        ) => {}
                    Err(source) => {
                        return Err(PurgeError::Io {
                            operation: "restore pre-lock filesystem",
                            path: path.clone(),
                            source,
                        });
                    }
                },
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(source) => {
                    return Err(PurgeError::Io {
                        operation: "inspect pre-lock filesystem",
                        path: path.clone(),
                        source,
                    });
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, serde::Serialize)]
struct ReceiptRoot {
    path: String,
    written_by: WrittenBy,
    disposition: String,
}

#[derive(serde::Serialize)]
struct ReceiptRecord<'a> {
    schema_version: u32,
    status: &'a str,
    timestamp_ns: u128,
    binary_version: &'static str,
    binary_path: String,
    root_count: usize,
    roots: &'a [ReceiptRoot],
    signature: Option<&'a str>,
    proof: Option<&'a str>,
    next_step: String,
}

struct ReceiptFile {
    path: PathBuf,
    parent: std::fs::File,
    file_name: std::ffi::OsString,
    file: std::fs::File,
    timestamp_ns: u128,
}

impl ReceiptFile {
    fn create(path: PathBuf, roots: &[ReceiptRoot]) -> Result<Self, PurgeError> {
        #[cfg(not(unix))]
        {
            let _ = (path, roots);
            return Err(PurgeError::ReceiptRefused(
                "secure receipt creation requires a unix platform".to_string(),
            ));
        }

        #[cfg(unix)]
        {
            use rustix::fs::{AtFlags, Mode, OFlags};
            let parent_path = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .ok_or_else(|| {
                    PurgeError::ReceiptRefused("receipt path has no parent directory".to_string())
                })?;
            let canonical_parent =
                std::fs::canonicalize(parent_path).map_err(|source| PurgeError::Io {
                    operation: "resolve receipt parent",
                    path: parent_path.to_path_buf(),
                    source,
                })?;
            let file_name = path
                .file_name()
                .ok_or_else(|| {
                    PurgeError::ReceiptRefused("receipt path has no file name".to_string())
                })?
                .to_os_string();
            let parent = std::fs::File::from(
                rustix::fs::open(
                    &canonical_parent,
                    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )
                .map_err(|errno| PurgeError::Io {
                    operation: "open receipt parent",
                    path: canonical_parent.clone(),
                    source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
                })?,
            );
            // Ruling S2/obligation (y): canonicalise both sides AND re-verify
            // by inode after open — the canonicalize→open window is a symlink
            // swap race. Mirrors remove_tree_selective and 16-1's lock set
            // (operator_door.rs).
            let opened = rustix::fs::fstat(&parent).map_err(|errno| PurgeError::Io {
                operation: "inspect opened receipt parent",
                path: canonical_parent.clone(),
                source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
            })?;
            let linked = rustix::fs::stat(&canonical_parent).map_err(|errno| PurgeError::Io {
                operation: "inspect linked receipt parent",
                path: canonical_parent.clone(),
                source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
            })?;
            if opened.st_dev != linked.st_dev || opened.st_ino != linked.st_ino {
                return Err(PurgeError::ReceiptRefused(format!(
                    "receipt parent changed during open: {}",
                    canonical_parent.display()
                )));
            }
            let canonical_path = canonical_parent.join(&file_name);
            let file = std::fs::File::from(
                rustix::fs::openat(
                    &parent,
                    &file_name,
                    OFlags::WRONLY
                        | OFlags::CREATE
                        | OFlags::EXCL
                        | OFlags::NOFOLLOW
                        | OFlags::CLOEXEC,
                    Mode::RUSR | Mode::WUSR,
                )
                .map_err(|errno| {
                    // Obligation (y)/S3: a pre-existing path (EEXIST) or a
                    // symlink (ELOOP) at the receipt path is a typed refusal,
                    // not a generic IO failure.
                    if matches!(errno, rustix::io::Errno::EXIST | rustix::io::Errno::LOOP) {
                        PurgeError::ReceiptRefused(format!(
                            "receipt path already exists or is a symbolic link: {}",
                            canonical_path.display()
                        ))
                    } else {
                        PurgeError::Io {
                            operation: "create receipt",
                            path: canonical_path.clone(),
                            source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
                        }
                    }
                })?,
            );
            let timestamp_ns = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let mut receipt = Self {
                path: canonical_path,
                parent,
                file_name,
                file,
                timestamp_ns,
            };
            if let Err(error) = Self::write_record(
                &mut receipt.file,
                &receipt.path,
                receipt.timestamp_ns,
                "in-progress",
                roots,
            ) {
                let _ = rustix::fs::unlinkat(&receipt.parent, &receipt.file_name, AtFlags::empty());
                return Err(error);
            }
            receipt.parent.sync_all().map_err(|source| PurgeError::Io {
                operation: "sync receipt parent",
                path: canonical_parent,
                source,
            })?;
            Ok(receipt)
        }
    }

    fn update(&mut self, roots: &[ReceiptRoot]) -> Result<(), PurgeError> {
        self.replace("in-progress", roots)
    }

    fn finish_with(&mut self, status: &str, roots: &[ReceiptRoot]) -> Result<(), PurgeError> {
        self.replace(status, roots)
    }

    fn replace(&mut self, status: &str, roots: &[ReceiptRoot]) -> Result<(), PurgeError> {
        #[cfg(not(unix))]
        {
            let _ = (status, roots);
            return Err(PurgeError::ReceiptRefused(
                "secure receipt replacement requires a unix platform".to_string(),
            ));
        }

        #[cfg(unix)]
        {
            use rustix::fs::{AtFlags, Mode, OFlags};
            let temporary_name = std::ffi::OsString::from(format!(
                ".maos-purge-receipt-{}-{}.tmp",
                std::process::id(),
                self.timestamp_ns
            ));
            let mut replacement = std::fs::File::from(
                rustix::fs::openat(
                    &self.parent,
                    &temporary_name,
                    OFlags::WRONLY
                        | OFlags::CREATE
                        | OFlags::EXCL
                        | OFlags::NOFOLLOW
                        | OFlags::CLOEXEC,
                    Mode::RUSR | Mode::WUSR,
                )
                .map_err(|errno| PurgeError::Io {
                    operation: "create replacement receipt",
                    path: self.path.clone(),
                    source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
                })?,
            );
            if let Err(error) = Self::write_record(
                &mut replacement,
                &self.path,
                self.timestamp_ns,
                status,
                roots,
            ) {
                let _ = rustix::fs::unlinkat(&self.parent, &temporary_name, AtFlags::empty());
                return Err(error);
            }
            if let Err(errno) =
                rustix::fs::renameat(&self.parent, &temporary_name, &self.parent, &self.file_name)
            {
                let _ = rustix::fs::unlinkat(&self.parent, &temporary_name, AtFlags::empty());
                return Err(PurgeError::Io {
                    operation: "replace receipt",
                    path: self.path.clone(),
                    source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
                });
            }
            self.parent.sync_all().map_err(|source| PurgeError::Io {
                operation: "sync receipt parent",
                path: self.path.clone(),
                source,
            })?;
            self.file = replacement;
            Ok(())
        }
    }

    fn write_record(
        file: &mut std::fs::File,
        path: &Path,
        timestamp_ns: u128,
        status: &str,
        roots: &[ReceiptRoot],
    ) -> Result<(), PurgeError> {
        use std::io::Write;
        let record = ReceiptRecord {
            schema_version: 1,
            status,
            timestamp_ns,
            binary_version: env!("CARGO_PKG_VERSION"),
            binary_path: std::env::current_exe()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|_| "maos".to_string()),
            root_count: roots.len(),
            roots,
            signature: None,
            proof: None,
            next_step: format!(
                "{}. {BINARY_REMOVAL_HINT}",
                purge_summary(status, residue_count(roots))
            ),
        };
        serde_json::to_writer_pretty(&mut *file, &record).map_err(|error| PurgeError::Io {
            operation: "encode receipt",
            path: path.to_path_buf(),
            source: std::io::Error::other(error),
        })?;
        file.write_all(b"\n").map_err(|source| PurgeError::Io {
            operation: "write receipt",
            path: path.to_path_buf(),
            source,
        })?;
        file.sync_all().map_err(|source| PurgeError::Io {
            operation: "sync receipt",
            path: path.to_path_buf(),
            source,
        })
    }
}

pub fn run(args: &[String]) -> Result<(), PurgeError> {
    let options = PurgeOptions::parse(args)?;
    let user_home = required_user_home()?;
    // Fail closed when the home cannot be resolved: silently dropping the
    // home root would report a clean purge over a tree that still exists.
    let home = maos_domain::operator_door::maos_home()
        .map_err(|error| PurgeError::Configuration(format!("cannot resolve MAOS home: {error}")))?;
    let home_unresolvable = home.is_none();
    let mut roots = maos_roots();
    let audit_path = normalized_absolute(&resolved_audit_path()?)?;
    // A relocated audit database (MAOS_AUDIT_DB outside every aggregated
    // tree) drags MAOS-written siblings with it; enumerate them or purge
    // leaves a full copy of the Transparency Log behind un-named.
    let mut audit_databases = vec![
        audit_path.clone(),
        maos_audit::default_transparency_log_path(),
    ];
    if let Some(override_db) = std::env::var_os("MAOS_AUDIT_DB").filter(|value| !value.is_empty()) {
        audit_databases.push(PathBuf::from(override_db));
    }
    audit_databases.sort();
    audit_databases.dedup();
    for database in &audit_databases {
        let covered = resolved_maos_data_root(database).is_some()
            || home.as_ref().is_some_and(|home| database.starts_with(home));
        if !covered {
            roots.extend(audit_sidecar_roots(database));
        }
    }
    for root in &mut roots {
        root.path = normalized_absolute(&root.path)?;
    }
    roots.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then(left.written_by.cmp(&right.written_by))
            .then(left.kind.cmp(&right.kind))
    });
    roots.dedup_by(|left, right| {
        left.path == right.path && left.written_by == right.written_by && left.kind == right.kind
    });
    validate_purge_roots(&roots, &user_home)?;
    let snapshot = FilesystemSnapshot::capture(&roots)?;
    let planned: Vec<PlannedRoot> = roots
        .into_iter()
        .map(|root| {
            let initially_present = std::fs::symlink_metadata(&root.path).is_ok();
            PlannedRoot {
                root,
                initially_present,
            }
        })
        .collect();
    let locks = match crate::operator_door::acquire_store_lock_set(
        &audit_path,
        crate::operator_door::StoreLockRole::OfflineExclusive,
    ) {
        Ok(locks) => locks,
        Err(error) => {
            snapshot.restore()?;
            return Err(map_lock_error(error));
        }
    };

    if let Err(error) = reject_symlink_roots(&planned) {
        drop(locks);
        snapshot.restore()?;
        return Err(error);
    }
    let protected = protected_paths(options.keep_log, &audit_path, &planned);
    let sibling_logs = sibling_team_logs(options.keep_log, &audit_path);
    let runtime = match runtime_residue::Inventory::collect(&planned) {
        Ok(runtime) => runtime,
        Err(error) => {
            drop(locks);
            snapshot.restore()?;
            return Err(error);
        }
    };
    if !options.confirmed {
        let dry_run = print_dry_run(
            &planned,
            &protected,
            options.keep_log,
            &audit_path,
            &sibling_logs,
        );
        if let Err(error) = dry_run {
            drop(locks);
            snapshot.restore()?;
            return Err(error);
        }
        if home_unresolvable {
            println!("maos purge: unresolvable: MAOS home (neither MAOS_HOME nor HOME set)");
        }
        for (_, label) in known_secret_keys() {
            println!("maos purge: would remove credential: {label}");
        }
        runtime.dry_run();
        drop(locks);
        snapshot.restore()?;
        print_report_only_residue(&[]);
        return Ok(());
    }

    let preflight = (|| {
        let receipt_path = options.receipt.unwrap_or_else(default_receipt_path);
        let receipt_path = absolute_path(&receipt_path)?;
        let receipt_path = canonical_receipt_path(&receipt_path)?;
        validate_receipt_path(&receipt_path, &planned, &protected)?;
        if options.keep_log {
            let mut retained = vec![
                audit_path.clone(),
                maos_audit::default_transparency_log_path(),
            ];
            retained.extend(sibling_logs.iter().cloned());
            checkpoint_retained_databases(&retained)?;
        }

        let mut receipt_roots = planned_receipt_roots(&planned, &protected);
        receipt_roots.extend(sibling_logs.iter().map(|log| ReceiptRoot {
            path: log.display().to_string(),
            written_by: WrittenBy::Maos,
            disposition: "kept".to_string(),
        }));
        receipt_roots.extend(segment_disclosure(options.keep_log, &audit_path));
        receipt_roots.extend(secret_receipt_roots("pending"));
        // Secrets trail BOTH the filesystem rows and the kept sibling-log
        // rows; indexing them at filesystem_root_count would overwrite the
        // sibling dispositions.
        let secret_offset = receipt_roots.len() - known_secret_keys().len();
        receipt_roots.extend(runtime.receipt_rows());
        let receipt = ReceiptFile::create(receipt_path.clone(), &receipt_roots)?;
        Ok((receipt_path, receipt_roots, secret_offset, receipt))
    })();
    let (receipt_path, mut receipt_roots, secret_offset, mut receipt) = match preflight {
        Ok(preflight) => preflight,
        Err(error) => {
            drop(locks);
            snapshot.restore()?;
            return Err(error);
        }
    };
    #[cfg(unix)]
    let keyring = keyring_store();
    let mut left_files = Vec::new();
    let mut workspace_residue = Vec::new();
    let runtime_offset = secret_offset + known_secret_keys().len();
    let held_slots = runtime.remove(|index, disposition| {
        receipt_roots[runtime_offset + index].disposition = disposition.to_string();
        Ok(())
    })?;
    // A crash leaves honest `pending` rows. Batch volatile custody outcomes:
    // thousands of empty roots must not rewrite the entire receipt N times.
    receipt.update(&receipt_roots)?;
    let dispositions = remove_planned_roots(
        &planned,
        &protected,
        &mut left_files,
        &held_slots,
        &mut workspace_residue,
        |index, disposition| {
            receipt_roots[index].disposition = disposition.to_string();
            receipt.update(&receipt_roots)
        },
    )?;

    // Filesystem deletion is complete. Nothing below may skip credential
    // erasure, receipt finalization, or the report: every step degrades to a
    // stderr note, and the receipt is finalized `partial` when any note fired
    // so a handled error is distinguishable from a crash (in-progress).
    let mut clean = true;
    #[cfg(unix)]
    let secret_dispositions = delete_known_secrets(keyring.as_ref(), |index, disposition| {
        receipt_roots[secret_offset + index].disposition = disposition.to_string();
        if let Err(error) = receipt.update(&receipt_roots) {
            eprintln!("maos purge: note: receipt update failed: {error}");
            clean = false;
        }
        Ok(())
    })?;
    #[cfg(not(unix))]
    let secret_dispositions: Vec<(&'static str, String)> = Vec::new();
    if let Err(error) = remove_empty_audit_config_dir(&planned) {
        eprintln!("maos purge: note: {error}");
        clean = false;
    }
    if let Err(error) = snapshot.restore() {
        eprintln!("maos purge: note: {error}");
        clean = false;
    }
    let left = residue_count(&receipt_roots);
    let status = if clean { "complete" } else { "partial" };
    let mut finalize_error = None;
    if let Err(error) = receipt.finish_with(status, &receipt_roots) {
        eprintln!(
            "maos purge: could not finalize receipt at {}: {error}",
            receipt_path.display()
        );
        finalize_error = Some(error);
    }

    for (plan, disposition) in planned.iter().zip(dispositions.iter()) {
        println!(
            "maos purge: {disposition}: {} ({})",
            plan.root.label,
            leaf_name(&plan.root.path)
        );
    }
    for log in &sibling_logs {
        println!("maos purge: kept: sibling team log ({})", leaf_name(log));
    }
    if home_unresolvable {
        println!("maos purge: unresolvable: MAOS home (neither MAOS_HOME nor HOME set)");
    }
    for (label, disposition) in secret_dispositions {
        println!("maos purge: {disposition}: {label}");
    }
    for path in left_files {
        println!("maos purge: left behind: {}", leaf_name(&path));
    }
    println!("maos purge: receipt: {}", receipt_path.display());
    print_report_only_residue(&workspace_residue);
    println!("maos purge: {BINARY_REMOVAL_HINT}");
    println!("maos purge: {}", purge_summary(status, left));
    if let Some(error) = finalize_error {
        return Err(error);
    }
    if left > 0 {
        return Err(PurgeError::ResidueRemaining(left));
    }
    Ok(())
}

fn resolved_audit_path() -> Result<PathBuf, PurgeError> {
    maos_audit::transparency_log_path_for_tenant_mode(
        std::env::var_os("MAOS_LOOM_POSTGRES").is_some(),
        std::env::var("MAOS_LOOM_HOME_TEAM").ok().as_deref(),
    )
    .map_err(|error| PurgeError::Configuration(error.to_string()))
}

fn map_lock_error(error: crate::operator_door::StoreLockError) -> PurgeError {
    match error {
        crate::operator_door::StoreLockError::StoreInUse { path } => PurgeError::StoreInUse(path),
        crate::operator_door::StoreLockError::OfflineOperationInProgress { path } => {
            PurgeError::OfflineOperationInProgress(path)
        }
        crate::operator_door::StoreLockError::LockUnavailable { path, source } => {
            PurgeError::LockUnavailable {
                path,
                reason: source.to_string(),
            }
        }
    }
}

fn normalized_absolute(path: &Path) -> Result<PathBuf, PurgeError> {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(PurgeError::Configuration(format!(
            "refusing non-absolute or parent-traversing path {}",
            path.display()
        )));
    }
    Ok(path.components().collect())
}

fn required_user_home() -> Result<PathBuf, PurgeError> {
    let home = std::env::var_os("HOME").ok_or_else(|| {
        PurgeError::Configuration(
            "HOME must be set to an absolute path; no shared /tmp fallback is purgeable".into(),
        )
    })?;
    normalized_absolute(Path::new(&home))
}

#[cfg(unix)]
fn validate_legacy_ancestors(path: &Path) -> Result<(), PurgeError> {
    use rustix::fs::{Mode, OFlags};
    use std::os::unix::fs::MetadataExt;
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut directory = std::fs::File::from(
        rustix::fs::open("/", flags, Mode::empty())
            .map_err(|e| PurgeError::Configuration(format!("cannot anchor legacy root: {e}")))?,
    );
    for component in path.parent().into_iter().flat_map(Path::components) {
        let std::path::Component::Normal(name) = component else {
            continue;
        };
        match rustix::fs::openat(&directory, name, flags, Mode::empty()) {
            Ok(opened) => directory = opened.into(),
            Err(rustix::io::Errno::NOENT) => return Ok(()),
            Err(error) => {
                return Err(PurgeError::Configuration(format!(
                    "refusing unsafe legacy ancestor of {}: {error}",
                    path.display()
                )))
            }
        }
        let metadata = directory.metadata().map_err(|e| {
            PurgeError::Configuration(format!("cannot inspect legacy ancestor: {e}"))
        })?;
        let uid = metadata.uid();
        let shared_sticky = uid == 0 && metadata.mode() & 0o1000 != 0;
        if (uid != 0 && uid != rustix::process::geteuid().as_raw())
            || (metadata.mode() & 0o022 != 0 && !shared_sticky)
        {
            return Err(PurgeError::Configuration(format!(
                "refusing untrusted legacy ancestor of {}",
                path.display()
            )));
        }
    }
    Ok(())
}

fn residue_count(roots: &[ReceiptRoot]) -> usize {
    roots
        .iter()
        .filter(|root| {
            root.written_by == WrittenBy::Maos
                && (root.disposition.starts_with("left")
                    || root.disposition == "partially-removed"
                    || root.disposition == "backend-unavailable")
        })
        .count()
}

fn purge_summary(status: &str, left: usize) -> String {
    if left > 0 {
        format!("{status} with residue: {left} left")
    } else {
        format!("{status}: 0 left")
    }
}

fn validate_purge_roots(roots: &[MaosRoot], user_home: &Path) -> Result<(), PurgeError> {
    #[cfg(unix)]
    for root in roots.iter().filter(|root| {
        matches!(
            root.label,
            "legacy registry and skills data tree" | "registry import cache"
        )
    }) {
        validate_legacy_ancestors(&root.path)?;
    }
    let canonical_home = canonicalize_allow_missing(user_home)?;
    for root in roots {
        if root.written_by != WrittenBy::Maos {
            continue;
        }
        let canonical_root = canonicalize_allow_missing(&root.path)?;
        if user_home.starts_with(&root.path) || canonical_home.starts_with(&canonical_root) {
            return Err(PurgeError::Configuration(format!(
                "refusing unsafe purge root {} (equal to HOME or an ancestor)",
                root.path.display()
            )));
        }
        let parent = root.path.parent();
        if !root.path.is_absolute()
            || parent.is_none()
            || parent.is_some_and(|parent| parent == Path::new("/"))
        {
            return Err(PurgeError::Configuration(format!(
                "refusing unsafe purge root {}",
                root.path.display()
            )));
        }
    }
    Ok(())
}

fn reject_symlink_roots(planned: &[PlannedRoot]) -> Result<(), PurgeError> {
    for plan in planned {
        if plan.root.written_by != WrittenBy::Maos || !plan.initially_present {
            continue;
        }
        let metadata =
            std::fs::symlink_metadata(&plan.root.path).map_err(|source| PurgeError::Io {
                operation: "inspect purge root",
                path: plan.root.path.clone(),
                source,
            })?;
        if metadata.file_type().is_symlink() {
            return Err(PurgeError::Configuration(format!(
                "refusing symbolic-link root {}",
                plan.root.path.display()
            )));
        }
    }
    Ok(())
}

fn protected_paths(keep_log: bool, audit_path: &Path, planned: &[PlannedRoot]) -> Vec<PathBuf> {
    let mut protected: Vec<PathBuf> = planned
        .iter()
        .filter(|plan| plan.root.written_by == WrittenBy::Operator)
        .map(|plan| plan.root.path.clone())
        .collect();
    if keep_log {
        let default = maos_audit::default_transparency_log_path();
        protected.extend([
            audit_path.to_path_buf(),
            maos_audit::transparency_log_team_binding_path(audit_path),
            default.clone(),
            maos_audit::transparency_log_team_binding_path(&default),
        ]);
        // The sealed segments are part of the log "as a unit".
        protected.extend([segments_dir(audit_path), segments_dir(&default)]);
        // `--keep-log` retains the Transparency Log as a unit — and the
        // retention contract does not stop at the team the caller happened
        // to resolve as. Sibling teams' logs are Art.17-relevant audit
        // records; protect the whole `teams/` subtree, disclosed per log in
        // the dry run and the receipt.
        if let Some(teams_dir) = audit_path.parent().and_then(|team| {
            team.parent()
                .filter(|parent| parent.file_name().is_some_and(|name| name == "teams"))
        }) {
            protected.push(teams_dir.to_path_buf());
        }
    }
    protected.sort();
    protected.dedup();
    protected
}

/// Where a Transparency Log keeps its sealed segments (ADR-072).
fn segments_dir(database: &Path) -> PathBuf {
    database
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(maos_iac::adapter::transparency_log::SEGMENTS_DIR_NAME)
}

/// The databases `--keep-log` retains, deduplicated.
fn retained_databases(audit_path: &Path) -> Vec<PathBuf> {
    let mut databases = vec![
        audit_path.to_path_buf(),
        maos_audit::default_transparency_log_path(),
    ];
    databases.sort();
    databases.dedup();
    databases
}

/// `(segment count, bytes)` of every sealed segment `--keep-log` retains.
fn retained_segment_footprint(audit_path: &Path) -> (u64, u64) {
    retained_databases(audit_path)
        .iter()
        .map(|database| maos_audit::segment::segment_footprint(database))
        .fold((0, 0), |(count, bytes), (c, b)| (count + c, bytes + b))
}

/// The receipt rows that disclose the segments `--keep-log` retains (count and bytes).
fn segment_disclosure(keep_log: bool, audit_path: &Path) -> Vec<ReceiptRoot> {
    if !keep_log {
        return Vec::new();
    }
    retained_databases(audit_path)
        .iter()
        .filter_map(|database| {
            let (count, bytes) = maos_audit::segment::segment_footprint(database);
            (count > 0).then(|| ReceiptRoot {
                path: format!(
                    "{} (segments={count}, bytes={bytes})",
                    segments_dir(database).display()
                ),
                written_by: WrittenBy::Maos,
                disposition: "kept".to_string(),
            })
        })
        .collect()
}

fn print_dry_run(
    planned: &[PlannedRoot],
    protected: &[PathBuf],
    keep_log: bool,
    audit_path: &Path,
    sibling_logs: &[PathBuf],
) -> Result<(), PurgeError> {
    println!("maos purge: dry run; pass --yes to remove MAOS-owned state");
    for plan in planned {
        let disposition = planned_disposition(plan, protected);
        println!(
            "maos purge: {disposition}: {} ({})",
            plan.root.label,
            leaf_name(&plan.root.path)
        );
    }
    if keep_log {
        let mut databases = vec![
            audit_path.to_path_buf(),
            maos_audit::default_transparency_log_path(),
        ];
        databases.sort();
        databases.dedup();
        let mut audit_rows = 0;
        let mut capability_tokens = 0;
        let mut shell_turns = 0;
        for database in databases {
            if !database.exists() {
                continue;
            }
            let entries = maos_audit::query(&database, maos_audit::AuditFilter::default())
                .map_err(|error| PurgeError::Audit(error.to_string()))?;
            audit_rows += entries.len();
            capability_tokens += entries
                .iter()
                .filter(|entry| entry.capability_token_hex.is_some())
                .count();
            shell_turns += entries
                .iter()
                .filter(|entry| entry.intent == "shell.turn")
                .count();
        }
        println!(
            "maos purge: --keep-log retains audit_rows={audit_rows} \
             capability_token_rows={capability_tokens} shell_turn_rows={shell_turns}"
        );
        let (segments, segment_bytes) = retained_segment_footprint(audit_path);
        println!(
            "maos purge: --keep-log retains audit_segments={segments} \
             audit_segment_bytes={segment_bytes}"
        );
        for log in sibling_logs {
            let entries = maos_audit::query(log, maos_audit::AuditFilter::default())
                .map_err(|error| PurgeError::Audit(error.to_string()))?;
            let team = log
                .parent()
                .and_then(Path::file_name)
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "unknown".to_string());
            println!(
                "maos purge: --keep-log retains sibling team log {team}: \
                 audit_rows={} capability_token_rows={} shell_turn_rows={}",
                entries.len(),
                entries
                    .iter()
                    .filter(|entry| entry.capability_token_hex.is_some())
                    .count(),
                entries
                    .iter()
                    .filter(|entry| entry.intent == "shell.turn")
                    .count(),
            );
        }
    }
    Ok(())
}

fn planned_disposition(plan: &PlannedRoot, protected: &[PathBuf]) -> &'static str {
    if !plan.initially_present {
        "absent"
    } else if plan.root.written_by == WrittenBy::Operator {
        "left (operator-authored)"
    } else if path_is_protected(&plan.root.path, protected) {
        "kept"
    } else if protected
        .iter()
        .filter(|path| std::fs::symlink_metadata(path).is_ok())
        .any(|path| path.starts_with(&plan.root.path))
    {
        // The root is entered and selectively emptied: it survives, most of
        // its contents do not.
        "would partially remove"
    } else if plan.root.kind == RootKind::WorkerWorkspaces {
        match classify_quota_layout(&plan.root.path) {
            QuotaLayout::Legacy => WORKSPACES_DRY_RUN,
            QuotaLayout::Quota(_) => QUOTA_WORKSPACES_DRY_RUN,
            QuotaLayout::Unverified(_) => "left (quota layout unverified)",
        }
    } else {
        "would remove"
    }
}

/// Dry-run disposition of a present Worker workspaces root.
const WORKSPACES_DRY_RUN: &str = "would remove (Worker-written files via podman unshare)";
const QUOTA_WORKSPACES_DRY_RUN: &str =
    "would empty Worker workspaces (keep quota inventory and slots)";
/// Disposition of a Worker workspaces root neither removal could take.
const WORKSPACES_RESIDUE: &str = "left (subuid-owned residue)";
/// Disposition of a quota root purge emptied but must keep (inventory, slots).
const QUOTA_SLOTS_EMPTIED: &str = "emptied (quota inventory and slots kept)";
/// Disposition of a directory root that survives only because it holds a quota
/// root purge emptied and verified, with nothing else left inside.
const QUOTA_SCAFFOLD_KEPT: &str = "emptied (operator quota scaffold kept)";

fn planned_receipt_roots(planned: &[PlannedRoot], protected: &[PathBuf]) -> Vec<ReceiptRoot> {
    planned
        .iter()
        .map(|plan| ReceiptRoot {
            path: plan.root.path.display().to_string(),
            written_by: plan.root.written_by,
            disposition: match planned_disposition(plan, protected) {
                "would remove"
                | "would partially remove"
                | WORKSPACES_DRY_RUN
                | QUOTA_WORKSPACES_DRY_RUN => "pending".to_string(),
                disposition => disposition.to_string(),
            },
        })
        .collect()
}

fn remove_planned_roots<F>(
    planned: &[PlannedRoot],
    protected: &[PathBuf],
    left_files: &mut Vec<PathBuf>,
    held_slots: &[PathBuf],
    workspace_residue: &mut Vec<PathBuf>,
    mut record: F,
) -> Result<Vec<String>, PurgeError>
where
    F: FnMut(usize, &str) -> Result<(), PurgeError>,
{
    let mut order: Vec<usize> = (0..planned.len()).collect();
    order.sort_by_key(|index| std::cmp::Reverse(planned[*index].root.path.components().count()));
    let mut dispositions = vec![String::new(); planned.len()];
    // Protected paths plus every workspaces tree left as residue: deepest
    // first, so a residue tree is skipped by the walk of the root holding it
    // instead of failing it on a subuid-owned file.
    let mut skip = protected.to_vec();
    // Quota roots purge verified (inventory validated, no unknown entry, no
    // retained slot, no residue): the only survivors that are not residue.
    let mut emptied_quota_roots: Vec<PathBuf> = Vec::new();
    for index in order {
        let plan = &planned[index];
        if !plan.initially_present {
            dispositions[index] = "absent".to_string();
            record(index, &dispositions[index])?;
            continue;
        }
        if plan.root.written_by == WrittenBy::Operator {
            dispositions[index] = "left (operator-authored)".to_string();
            if plan.root.kind == RootKind::File {
                left_files.push(plan.root.path.clone());
            } else {
                collect_leaf_files(&plan.root.path, left_files);
            }
            record(index, &dispositions[index])?;
            continue;
        }
        if path_is_protected(&plan.root.path, protected) {
            dispositions[index] = "kept".to_string();
            collect_leaf_files(&plan.root.path, left_files);
            record(index, &dispositions[index])?;
            continue;
        }
        let metadata =
            std::fs::symlink_metadata(&plan.root.path).map_err(|source| PurgeError::Io {
                operation: "inspect purge root",
                path: plan.root.path.clone(),
                source,
            })?;
        let matches_kind = match plan.root.kind {
            RootKind::File => metadata.is_file(),
            RootKind::Directory | RootKind::WorkerWorkspaces => metadata.is_dir(),
        };
        if !matches_kind {
            dispositions[index] = "left (type mismatch)".to_string();
            collect_leaf_files(&plan.root.path, left_files);
            record(index, &dispositions[index])?;
            continue;
        }
        match plan.root.kind {
            RootKind::File => remove_file_nofollow(&plan.root.path)?,
            RootKind::Directory => {
                remove_tree_selective(&plan.root.path, &skip, left_files)?;
            }
            RootKind::WorkerWorkspaces => {
                let residue = match classify_quota_layout(&plan.root.path) {
                    QuotaLayout::Unverified(reason) => {
                        // An incomplete or unreadable quota layout is never
                        // treated as legacy: nothing under it is touched, and
                        // an ancestor purge must not delete it either.
                        skip.push(plan.root.path.clone());
                        left_files.push(plan.root.path.clone());
                        dispositions[index] =
                            format!("left (quota layout unverified: {reason}; nothing removed)");
                        record(index, &dispositions[index])?;
                        continue;
                    }
                    QuotaLayout::Quota(slots) => {
                        // Whatever the outcome, an ancestor purge (the MAOS home)
                        // must not delete the operator's inventory and slots.
                        let outcome = remove_quota_workspaces(
                            &plan.root.path,
                            &slots,
                            &skip,
                            held_slots,
                            left_files,
                        );
                        skip.push(plan.root.path.clone());
                        if outcome.residue.is_empty() {
                            dispositions[index] = if outcome.kept.is_empty() {
                                emptied_quota_roots.push(plan.root.path.clone());
                                QUOTA_SLOTS_EMPTIED.to_string()
                            } else {
                                quota_kept_disposition(&plan.root.path, &outcome.kept)
                            };
                            record(index, &dispositions[index])?;
                            continue;
                        }
                        outcome.residue
                    }
                    QuotaLayout::Legacy => {
                        remove_worker_workspaces(&plan.root.path, &skip, left_files)?
                    }
                };
                if !residue.is_empty() {
                    skip.extend(residue.iter().cloned());
                    workspace_residue.extend(residue);
                    dispositions[index] = WORKSPACES_RESIDUE.to_string();
                    record(index, &dispositions[index])?;
                    continue;
                }
            }
        }
        dispositions[index] = if std::fs::symlink_metadata(&plan.root.path).is_err() {
            "removed".to_string()
        } else if plan.root.kind == RootKind::Directory
            && only_quota_scaffold_remains(&plan.root.path, &emptied_quota_roots)
        {
            QUOTA_SCAFFOLD_KEPT.to_string()
        } else {
            // The root directory survives because protected or foreign
            // content remains inside it — `kept` would overstate what the
            // operator still has.
            "partially-removed".to_string()
        };
        record(index, &dispositions[index])?;
    }
    // A residue tree is reported once, with its removal command — not as
    // every leaf the later walks collected beneath it.
    left_files.retain(|file| !workspace_residue.iter().any(|root| file.starts_with(root)));
    Ok(dispositions)
}

/// True when `root` survives only as real, same-device directories leading to
/// verified-emptied quota roots (which are not entered). Any other entry —
/// unknown file, symlink, other-device directory, unreadable listing — is not
/// scaffold, so the caller keeps the residue verdict.
fn only_quota_scaffold_remains(root: &Path, emptied: &[PathBuf]) -> bool {
    fn walk(dir: &Path, dev: u64, emptied: &[PathBuf]) -> bool {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        for entry in entries {
            let Ok(entry) = entry else {
                return false;
            };
            let path = entry.path();
            if emptied.contains(&path) {
                continue;
            }
            if !emptied.iter().any(|quota| quota.starts_with(&path)) {
                return false;
            }
            let Ok(metadata) = std::fs::symlink_metadata(&path) else {
                return false;
            };
            if !metadata.is_dir()
                || metadata.file_type().is_symlink()
                || device_of(&metadata) != dev
            {
                return false;
            }
            if !walk(&path, dev, emptied) {
                return false;
            }
        }
        true
    }
    if !emptied.iter().any(|quota| quota.starts_with(root)) {
        return false;
    }
    match std::fs::symlink_metadata(root) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
            walk(root, device_of(&metadata), emptied)
        }
        _ => false,
    }
}

/// Story 26.4 — what a Worker workspaces root is. Only a root with neither a
/// `quota-inventory` nor a `slots/` entry is legacy (flat) and may be walked
/// whole; a verified quota root is emptied of recognized workspaces only; any
/// other combination is unverified and left untouched.
#[derive(Debug)]
enum QuotaLayout {
    Legacy,
    /// The slot names the operator's inventory lists.
    Quota(Vec<String>),
    Unverified(String),
}

fn classify_quota_layout(root: &Path) -> QuotaLayout {
    use crate::worker_workspace::{INVENTORY_FILE, SLOTS_DIR};
    let inventory = std::fs::symlink_metadata(root.join(INVENTORY_FILE));
    let slots = std::fs::symlink_metadata(root.join(SLOTS_DIR));
    let absent = |probe: &std::io::Result<std::fs::Metadata>| {
        probe
            .as_ref()
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    };
    if absent(&inventory) && absent(&slots) {
        return QuotaLayout::Legacy;
    }
    match inventory {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return QuotaLayout::Unverified(format!("{INVENTORY_FILE} is not a regular file"));
        }
        Err(error) => {
            return QuotaLayout::Unverified(format!("{INVENTORY_FILE} unavailable: {error}"));
        }
    }
    match slots {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return QuotaLayout::Unverified(format!("{SLOTS_DIR} is not a real directory")),
        Err(error) => {
            return QuotaLayout::Unverified(format!("{SLOTS_DIR} unavailable: {error}"));
        }
    }
    match crate::worker_workspace::provisioned_quota_slots(root) {
        Ok(names) => QuotaLayout::Quota(names),
        Err(error) => QuotaLayout::Unverified(format!("{INVENTORY_FILE} unverified: {error}")),
    }
}

/// What emptying a verified quota root left.
struct QuotaOutcome {
    /// Workspaces neither the walk nor `podman unshare` removed.
    residue: Vec<PathBuf>,
    /// Entries kept in place: unrecognized names, locked or unverifiable slots,
    /// workspaces holding a protected path.
    kept: Vec<PathBuf>,
}

fn keep_quota_entry(outcome: &mut QuotaOutcome, left_files: &mut Vec<PathBuf>, path: PathBuf) {
    left_files.push(path.clone());
    outcome.kept.push(path);
}

fn quota_kept_disposition(root: &Path, kept: &[PathBuf]) -> String {
    let shown: Vec<String> = kept
        .iter()
        .take(8)
        .map(|path| {
            path.strip_prefix(root)
                .unwrap_or(path)
                .display()
                .to_string()
        })
        .collect();
    format!(
        "left (quota root kept {} entries not verified as removable workspaces: {}{})",
        kept.len(),
        shown.join(", "),
        if kept.len() > shown.len() {
            ", ..."
        } else {
            ""
        }
    )
}

/// Story 26.4 — remove the retained workspaces of a verified quota root and
/// nothing else: canonical workspace directories directly under the root (the
/// pre-migration flat layout) and under each inventory-listed, flock-held slot
/// (a live Worker holds that lock, whatever audit home started it). The root,
/// inventory, `slots/`, slot directories, unlisted slots and every unexpected
/// name stay and are reported; any listing or lock failure keeps rather than
/// empties.
fn remove_quota_workspaces(
    root: &Path,
    slots: &[String],
    skip: &[PathBuf],
    held_slots: &[PathBuf],
    left_files: &mut Vec<PathBuf>,
) -> QuotaOutcome {
    match crate::worker_workspace::retained_workspace_paths(root) {
        Ok(recognized) => {
            remove_quota_workspaces_in(root, slots, &recognized, skip, held_slots, left_files)
        }
        Err(_) => {
            let mut outcome = QuotaOutcome {
                residue: Vec::new(),
                kept: Vec::new(),
            };
            keep_quota_entry(&mut outcome, left_files, root.to_path_buf());
            outcome
        }
    }
}

/// [`remove_quota_workspaces`] over the already-recognized workspace paths.
/// A slot in `held_slots` (its container not confirmed absent) is kept.
fn remove_quota_workspaces_in(
    root: &Path,
    slots: &[String],
    recognized: &[PathBuf],
    skip: &[PathBuf],
    held_slots: &[PathBuf],
    left_files: &mut Vec<PathBuf>,
) -> QuotaOutcome {
    use crate::worker_workspace::{INVENTORY_FILE, SLOTS_DIR};
    let mut outcome = QuotaOutcome {
        residue: Vec::new(),
        kept: Vec::new(),
    };
    let Ok(root_metadata) = std::fs::symlink_metadata(root) else {
        keep_quota_entry(&mut outcome, left_files, root.to_path_buf());
        return outcome;
    };
    let root_dev = device_of(&root_metadata);
    // Every directory opened below the root must be on the ROOT's mount, not
    // merely its parent's: a bind at `slots/` or a slot gives parent and child
    // the same foreign mount ID.
    let Ok(root_mount) = mount_id_of(root) else {
        keep_quota_entry(&mut outcome, left_files, root.to_path_buf());
        return outcome;
    };
    match std::fs::read_dir(root) {
        Err(_) => keep_quota_entry(&mut outcome, left_files, root.to_path_buf()),
        Ok(entries) => {
            for entry in entries {
                let Ok(entry) = entry else {
                    keep_quota_entry(&mut outcome, left_files, root.to_path_buf());
                    continue;
                };
                let name = entry.file_name();
                if name == INVENTORY_FILE || name == SLOTS_DIR {
                    continue;
                }
                let path = entry.path();
                if recognized.contains(&path) {
                    remove_quota_workspace(
                        &path,
                        &root_metadata,
                        root_mount,
                        skip,
                        left_files,
                        &mut outcome,
                    );
                } else {
                    keep_quota_entry(&mut outcome, left_files, path);
                }
            }
        }
    }
    let slots_dir = root.join(SLOTS_DIR);
    if !on_root_mount(&slots_dir, root_mount) {
        keep_quota_entry(&mut outcome, left_files, slots_dir);
        return outcome;
    }
    let Ok(entries) = std::fs::read_dir(&slots_dir) else {
        keep_quota_entry(&mut outcome, left_files, slots_dir);
        return outcome;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            keep_quota_entry(&mut outcome, left_files, slots_dir.clone());
            continue;
        };
        let slot = entry.path();
        let listed = entry
            .file_name()
            .to_str()
            .is_some_and(|name| slots.iter().any(|known| known == name));
        if !listed
            || held_slots.contains(&slot)
            || !std::fs::symlink_metadata(&slot).is_ok_and(|m| m.is_dir())
            || !on_root_mount(&slot, root_mount)
        {
            keep_quota_entry(&mut outcome, left_files, slot);
            continue;
        }
        let _slot_lock = match crate::worker_workspace::lock_slot(&slot, root_dev) {
            Ok(Some(lock)) => lock,
            Ok(None) | Err(_) => {
                keep_quota_entry(&mut outcome, left_files, slot);
                continue;
            }
        };
        let (Ok(slot_metadata), Ok(children)) =
            (std::fs::symlink_metadata(&slot), std::fs::read_dir(&slot))
        else {
            keep_quota_entry(&mut outcome, left_files, slot);
            continue;
        };
        for child in children {
            let Ok(child) = child else {
                keep_quota_entry(&mut outcome, left_files, slot.clone());
                continue;
            };
            let path = child.path();
            if recognized.contains(&path) {
                remove_quota_workspace(
                    &path,
                    &slot_metadata,
                    root_mount,
                    skip,
                    left_files,
                    &mut outcome,
                );
            } else {
                keep_quota_entry(&mut outcome, left_files, path);
            }
        }
    }
    outcome
}

/// One recognized workspace: the selective walk, then `podman unshare` for what
/// the walk cannot unlink. A workspace on another device, or holding a skipped
/// path, is kept.
fn remove_quota_workspace(
    workspace: &Path,
    parent: &std::fs::Metadata,
    root_mount: u64,
    skip: &[PathBuf],
    left_files: &mut Vec<PathBuf>,
    outcome: &mut QuotaOutcome,
) {
    let metadata = match std::fs::symlink_metadata(workspace) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return, // already gone
        // Anything but proven absence is residue: no "emptied" without proof.
        Err(_) => {
            outcome.residue.push(workspace.to_path_buf());
            return;
        }
    };
    // A workspace that is, or lies under, an already-skipped path (a nested
    // protected or unverified quota root) is never walked: refuse before any
    // unlink. A skipped path strictly below it is the descendant case, handled
    // by the selective walk below. A workspace on another device or on any
    // MOUNT but the ROOT's (a bind mount of the same device) is never entered.
    if !metadata.is_dir()
        || !same_device(parent, &metadata)
        || !on_root_mount(workspace, root_mount)
        || skip.iter().any(|kept| workspace.starts_with(kept))
    {
        keep_quota_entry(outcome, left_files, workspace.to_path_buf());
        return;
    }
    let collected = left_files.len();
    // Any failure leaves the tree in place; the checks below decide what it is.
    let _ = remove_tree_selective(workspace, skip, left_files);
    if confirmed_absent(workspace) {
        return;
    }
    if skip.iter().any(|kept| kept.starts_with(workspace)) {
        outcome.kept.push(workspace.to_path_buf()); // the walk reported what it left
        return;
    }
    left_files.truncate(collected);
    if !podman_unshare_remove(workspace) || !confirmed_absent(workspace) {
        outcome.residue.push(workspace.to_path_buf());
    }
}

/// `true` only when the path is PROVEN gone (`NotFound`). A permission or I/O
/// error proves nothing about what remains.
fn confirmed_absent(path: &Path) -> bool {
    matches!(
        std::fs::symlink_metadata(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound
    )
}

/// The kernel mount ID of `path` itself (never through a final symlink). A
/// bind mount of the same filesystem shares the device number and differs in
/// this ID, so a device check alone does not see the crossing.
#[cfg(target_os = "linux")]
pub(crate) fn mount_id_of(path: &Path) -> std::io::Result<u64> {
    mount_id_at(
        &rustix::fs::CWD,
        path.as_os_str(),
        rustix::fs::AtFlags::SYMLINK_NOFOLLOW,
    )
}

#[cfg(target_os = "linux")]
fn mount_id_at(
    dir: &impl std::os::fd::AsFd,
    name: &std::ffi::OsStr,
    flags: rustix::fs::AtFlags,
) -> std::io::Result<u64> {
    let stat = rustix::fs::statx(dir, name, flags, rustix::fs::StatxFlags::MNT_ID)
        .map_err(|errno| std::io::Error::from_raw_os_error(errno.raw_os_error()))?;
    if stat.stx_mask & rustix::fs::StatxFlags::MNT_ID.bits() == 0 {
        return Err(std::io::Error::other(
            "the kernel reports no mount ID (statx STATX_MNT_ID needs Linux 5.8)",
        ));
    }
    Ok(stat.stx_mnt_id)
}

/// Non-Linux hosts have no mount-ID probe; the device check stands alone.
#[cfg(all(unix, not(target_os = "linux")))]
fn mount_id_at(
    _dir: &impl std::os::fd::AsFd,
    _name: &std::ffi::OsStr,
    _flags: rustix::fs::AtFlags,
) -> std::io::Result<u64> {
    Ok(0)
}

/// Flags that inspect an already-open directory itself. `AT_EMPTY_PATH` is
/// Linux-only; other Unix hosts have no mount-ID probe (see above), so the
/// flags are not consulted there.
#[cfg(target_os = "linux")]
const OPEN_DIRECTORY_FLAGS: rustix::fs::AtFlags = rustix::fs::AtFlags::EMPTY_PATH;
#[cfg(all(unix, not(target_os = "linux")))]
const OPEN_DIRECTORY_FLAGS: rustix::fs::AtFlags = rustix::fs::AtFlags::empty();

/// Non-Linux hosts have no mount-ID probe; the device check stands alone.
#[cfg(not(target_os = "linux"))]
pub(crate) fn mount_id_of(_path: &Path) -> std::io::Result<u64> {
    Ok(0)
}

/// `path` is provably on the quota ROOT's mount (an unreadable mount ID is not).
fn on_root_mount(path: &Path, root_mount: u64) -> bool {
    matches!(mount_id_of(path), Ok(id) if id == root_mount)
}

/// `child` is not provably on `parent`'s mount: another mount, or an unreadable
/// mount ID, counts as crossing (fails closed).
fn crosses_mount(parent: &Path, child: &Path) -> bool {
    !matches!((mount_id_of(parent), mount_id_of(child)), (Ok(a), Ok(b)) if a == b)
}

/// Any mount strictly below `path` (or an unreadable mount table): the
/// `--one-file-system` fallback only stops at other DEVICES, so a same-device
/// bind mount under the tree would be emptied. Refused, never attempted.
fn tree_holds_mount(path: &Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        match (
            std::fs::canonicalize(path),
            std::fs::read_to_string("/proc/self/mountinfo"),
        ) {
            (Ok(canonical), Ok(mountinfo)) => {
                crate::worker_workspace::mount_point_strictly_under(&mountinfo, &canonical)
            }
            _ => true,
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        false
    }
}

#[cfg(unix)]
fn device_of(metadata: &std::fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt as _;
    metadata.dev()
}

/// A `rustix` device number as the `u64` `MetadataExt::dev()` reports; the
/// type is signed and narrower on some Unix hosts.
#[cfg(unix)]
fn device_bits(device: rustix::fs::Dev) -> u64 {
    #[allow(clippy::unnecessary_cast)]
    {
        device as u64
    }
}

#[cfg(not(unix))]
fn device_of(_metadata: &std::fs::Metadata) -> u64 {
    0
}

/// Story 19-3 — remove one Worker workspaces root. The ordinary walk runs
/// first: it takes operator-owned entries and the empty workspaces of fixture
/// runs without touching podman. What it cannot unlink — files a Worker wrote
/// under its mapped subuid — goes to `podman unshare`, inside the user
/// namespace that owns them. A root holding a skipped path (a `--keep-log`
/// audit database, a deeper residue tree) is never handed to `rm -rf`: the
/// fallback then runs per child holding none. `Ok`: the trees left as residue
/// for the operator, never a purge failure — empty when none survive.
/// A legacy root (no quota inventory, no `slots/`) is walked whole.
fn remove_worker_workspaces(
    path: &Path,
    skip: &[PathBuf],
    left_files: &mut Vec<PathBuf>,
) -> Result<Vec<PathBuf>, PurgeError> {
    let collected = left_files.len();
    match remove_tree_selective(path, skip, left_files) {
        Ok(()) | Err(PurgeError::Io { .. }) => {}
        Err(error) => return Err(error),
    }
    if confirmed_absent(path) {
        return Ok(Vec::new());
    }
    // The walk's leaves under this root are removed below, covered by the
    // residue line, or collected again by the second walk.
    left_files.truncate(collected);
    if !skip.iter().any(|kept| kept.starts_with(path)) {
        if podman_unshare_remove(path) && confirmed_absent(path) {
            return Ok(Vec::new());
        }
        return Ok(vec![path.to_path_buf()]);
    }
    let residue = podman_unshare_remove_children(path, skip);
    // What survives outside the residue is skipped or foreign content: the
    // second walk reports it as left files, and the root as partially removed.
    let mut kept = skip.to_vec();
    kept.extend(residue.iter().cloned());
    match remove_tree_selective(path, &kept, left_files) {
        Ok(()) | Err(PurgeError::Io { .. }) => {}
        Err(error) => return Err(error),
    }
    Ok(residue)
}

/// The fallback for a root holding a skipped path: `podman unshare` per child
/// directory of `root` that holds no skipped path and sits on the root's
/// device — a mount passed as its own argument is what `--one-file-system`
/// would empty. Returns the children that survived it.
fn podman_unshare_remove_children(root: &Path, skip: &[PathBuf]) -> Vec<PathBuf> {
    let (Ok(root_metadata), Ok(entries)) =
        (std::fs::symlink_metadata(root), std::fs::read_dir(root))
    else {
        return Vec::new();
    };
    let mut residue = Vec::new();
    for entry in entries.flatten() {
        let child = entry.path();
        if skip.iter().any(|kept| kept.starts_with(&child)) {
            continue;
        }
        let metadata = match std::fs::symlink_metadata(&child) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                residue.push(child);
                continue;
            }
        };
        if !metadata.is_dir() || !same_device(&root_metadata, &metadata) {
            continue;
        }
        if crosses_mount(root, &child) {
            continue;
        }
        if !podman_unshare_remove(&child) || !confirmed_absent(&child) {
            residue.push(child);
        }
    }
    residue
}

/// The removal run inside podman's user namespace — and, verbatim, the
/// command a residue line hands the operator. `--one-file-system` keeps the
/// walk's device boundary: a mount under a workspace is never emptied.
fn workspace_removal_command(path: &Path) -> String {
    format!("podman unshare rm -rf --one-file-system {}", path.display())
}

/// Run INSIDE podman's user namespace, so the mount table it checks is the
/// one `rm` runs in (a bind visible only there is not in the daemon's table,
/// and `--one-file-system` stops only at other devices). Refuses (exit 3) when
/// the resolved path or anything below it is a mount point in that table, and
/// when the table is unreadable (exit 4); only then removes. `$2` overrides
/// the table for the host-independent witness. A newline in the argument or in the canonical
/// path refuses (exit 2): command substitution would strip trailing newlines, so the sentinel
/// `x` keeps the canonical bytes exact and only `realpath`'s own terminator is removed.
pub(crate) const NAMESPACE_GUARDED_REMOVE: &str = r#"set -u
case $1 in *'
'*) exit 2;; esac
q=$(realpath -e -- "$1" && printf x) || exit 2
q=${q%x}
p=${q%'
'}
case $p in *'
'*) exit 2;; esac
m=${2:-/proc/self/mountinfo}
[ -r "$m" ] || exit 4
e=$(printf '%s' "$p" | sed -e 's/\\/\\134/g' -e 's/ /\\040/g' -e 's/	/\\011/g')
while IFS=' ' read -r _ _ _ _ mp _; do
  case $mp in "$e"|"$e"/*) exit 3;; esac
done <"$m"
exec rm -rf --one-file-system -- "$p"
"#;

/// `podman unshare` running [`NAMESPACE_GUARDED_REMOVE`] with a hard deadline:
/// a wedged runtime must not stall purge after the receipt is written. `false`
/// on a missing runtime, a refusal, a failed removal or the deadline.
fn podman_unshare_remove(path: &Path) -> bool {
    let Some(path) = path.to_str() else {
        return false;
    };
    if tree_holds_mount(Path::new(path)) {
        return false;
    }
    matches!(
        runtime_residue::podman(
            &["unshare", "sh", "-c", NAMESPACE_GUARDED_REMOVE, "maos-purge", path],
            120
        ),
        maos_kernel_core::security::sandbox::t3::spawn::Invocation::Exited { status, .. } if status.success()
    )
}

#[cfg(unix)]
fn remove_file_nofollow(path: &Path) -> Result<(), PurgeError> {
    use rustix::fs::AtFlags;
    let (parent, name) = open_parent(path)?;
    rustix::fs::unlinkat(&parent, &name, AtFlags::empty()).map_err(|errno| PurgeError::Io {
        operation: "remove file",
        path: path.to_path_buf(),
        source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
    })
}

#[cfg(not(unix))]
fn remove_file_nofollow(path: &Path) -> Result<(), PurgeError> {
    std::fs::remove_file(path).map_err(|source| PurgeError::Io {
        operation: "remove file",
        path: path.to_path_buf(),
        source,
    })
}

#[cfg(unix)]
fn remove_tree_selective(
    path: &Path,
    protected: &[PathBuf],
    left_files: &mut Vec<PathBuf>,
) -> Result<(), PurgeError> {
    use rustix::fs::{AtFlags, Mode, OFlags};
    let (parent, name) = open_parent(path)?;
    let directory = rustix::fs::openat(
        &parent,
        &name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|errno| PurgeError::Io {
        operation: "open purge root",
        path: path.to_path_buf(),
        source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
    })?;
    let opened = rustix::fs::fstat(&directory).map_err(|errno| PurgeError::Io {
        operation: "inspect opened purge root",
        path: path.to_path_buf(),
        source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
    })?;
    let linked =
        rustix::fs::statat(&parent, &name, AtFlags::SYMLINK_NOFOLLOW).map_err(|errno| {
            PurgeError::Io {
                operation: "inspect linked purge root",
                path: path.to_path_buf(),
                source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
            }
        })?;
    if opened.st_dev != linked.st_dev || opened.st_ino != linked.st_ino {
        return Err(PurgeError::Configuration(format!(
            "purge root changed during open: {}",
            path.display()
        )));
    }
    // A mount ID is compared with the opened directory's own, so a bind
    // mounted workspace cannot be entered through the replaced link either.
    let opened_mount = mount_id_at(&directory, std::ffi::OsStr::new(""), OPEN_DIRECTORY_FLAGS)
        .map_err(|source| PurgeError::Io {
            operation: "inspect purge root mount",
            path: path.to_path_buf(),
            source,
        })?;
    let linked_mount =
        mount_id_at(&parent, &name, AtFlags::SYMLINK_NOFOLLOW).map_err(|source| {
            PurgeError::Io {
                operation: "inspect linked purge root mount",
                path: path.to_path_buf(),
                source,
            }
        })?;
    if opened_mount != linked_mount {
        return Err(PurgeError::Configuration(format!(
            "purge root changed during open: {}",
            path.display()
        )));
    }
    remove_directory_contents_on(
        &directory,
        path,
        opened.st_dev,
        opened_mount,
        protected,
        left_files,
    )?;
    match rustix::fs::unlinkat(&parent, &name, AtFlags::REMOVEDIR) {
        Ok(()) => Ok(()),
        Err(rustix::io::Errno::NOTEMPTY) => {
            collect_leaf_files(path, left_files);
            Ok(())
        }
        Err(errno) => Err(PurgeError::Io {
            operation: "remove empty directory",
            path: path.to_path_buf(),
            source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
        }),
    }
}

#[cfg(unix)]
fn open_parent(path: &Path) -> Result<(std::fs::File, std::ffi::OsString), PurgeError> {
    use rustix::fs::{Mode, OFlags};
    let parent_path = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| {
            PurgeError::Configuration(format!("path has no parent: {}", path.display()))
        })?;
    let canonical_parent = std::fs::canonicalize(parent_path).map_err(|source| PurgeError::Io {
        operation: "resolve purge parent",
        path: parent_path.to_path_buf(),
        source,
    })?;
    let name = path
        .file_name()
        .ok_or_else(|| PurgeError::Configuration(format!("path has no name: {}", path.display())))?
        .to_os_string();
    let parent = std::fs::File::from(
        rustix::fs::open(
            &canonical_parent,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|errno| PurgeError::Io {
            operation: "open purge parent",
            path: canonical_parent,
            source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
        })?,
    );
    Ok((parent, name))
}

#[cfg(unix)]
fn remove_directory_contents(
    directory: &impl std::os::fd::AsFd,
    logical_path: &Path,
    // `dev_t`: u64 on Linux, i32 on macOS — never hard-code the width.
    root_device: rustix::fs::Dev,
    protected: &[PathBuf],
    left_files: &mut Vec<PathBuf>,
) -> Result<(), PurgeError> {
    let root_mount = mount_id_at(directory, std::ffi::OsStr::new(""), OPEN_DIRECTORY_FLAGS)
        .map_err(|source| PurgeError::Io {
            operation: "inspect purge directory mount",
            path: logical_path.to_path_buf(),
            source,
        })?;
    remove_directory_contents_on(
        directory,
        logical_path,
        root_device,
        root_mount,
        protected,
        left_files,
    )
}

/// The walk proper: an entry on another device OR another mount than the root
/// is reported, never entered (a same-device bind mount differs only in mount
/// ID).
#[cfg(unix)]
fn remove_directory_contents_on(
    directory: &impl std::os::fd::AsFd,
    logical_path: &Path,
    root_device: rustix::fs::Dev,
    root_mount: u64,
    protected: &[PathBuf],
    left_files: &mut Vec<PathBuf>,
) -> Result<(), PurgeError> {
    use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags};
    use std::os::unix::ffi::OsStrExt;
    let entries = Dir::read_from(directory).map_err(|errno| PurgeError::Io {
        operation: "read directory",
        path: logical_path.to_path_buf(),
        source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
    })?;
    for entry in entries {
        let entry = entry.map_err(|errno| PurgeError::Io {
            operation: "read directory entry",
            path: logical_path.to_path_buf(),
            source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
        })?;
        let name_bytes = entry.file_name().to_bytes();
        if name_bytes == b"." || name_bytes == b".." {
            continue;
        }
        let name = std::ffi::OsStr::from_bytes(name_bytes);
        let child = logical_path.join(name);
        if path_is_protected(&child, protected) {
            // A protected child may itself be another device or mount (a bind mount of the
            // same filesystem): only its mount point is reported, never the names inside.
            collect_leaf_files_within(&child, left_files, &|path| {
                let Ok(metadata) = std::fs::symlink_metadata(path) else {
                    return true;
                };
                device_of(&metadata) != device_bits(root_device)
                    || !matches!(mount_id_of(path), Ok(id) if id == root_mount)
            });
            continue;
        }
        let stat =
            rustix::fs::statat(directory, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|errno| {
                PurgeError::Io {
                    operation: "inspect directory entry",
                    path: child.clone(),
                    source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
                }
            })?;
        if FileType::from_raw_mode(stat.st_mode).is_dir() {
            let entry_mount =
                mount_id_at(directory, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|source| {
                    PurgeError::Io {
                        operation: "inspect directory entry mount",
                        path: child.clone(),
                        source,
                    }
                })?;
            if stat.st_dev != root_device || entry_mount != root_mount {
                // Another device or mount: report the mount point, never
                // enumerate (or enter) the foreign tree.
                left_files.push(child);
                continue;
            }
            let child_directory = rustix::fs::openat(
                directory,
                name,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(|errno| PurgeError::Io {
                operation: "open purge directory entry",
                path: child.clone(),
                source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
            })?;
            let opened = rustix::fs::fstat(&child_directory).map_err(|errno| PurgeError::Io {
                operation: "inspect opened directory entry",
                path: child.clone(),
                source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
            })?;
            if opened.st_dev != stat.st_dev || opened.st_ino != stat.st_ino {
                return Err(PurgeError::Configuration(format!(
                    "purge directory changed during open: {}",
                    child.display()
                )));
            }
            let opened_mount = mount_id_at(
                &child_directory,
                std::ffi::OsStr::new(""),
                OPEN_DIRECTORY_FLAGS,
            )
            .map_err(|source| PurgeError::Io {
                operation: "inspect opened directory entry mount",
                path: child.clone(),
                source,
            })?;
            if opened_mount != root_mount {
                return Err(PurgeError::Configuration(format!(
                    "purge directory changed mount during open: {}",
                    child.display()
                )));
            }
            remove_directory_contents_on(
                &child_directory,
                &child,
                root_device,
                root_mount,
                protected,
                left_files,
            )?;
            match rustix::fs::unlinkat(directory, name, AtFlags::REMOVEDIR) {
                Ok(()) => {}
                Err(rustix::io::Errno::NOTEMPTY) => collect_leaf_files(&child, left_files),
                Err(errno) => {
                    return Err(PurgeError::Io {
                        operation: "remove empty directory",
                        path: child,
                        source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
                    });
                }
            }
        } else {
            rustix::fs::unlinkat(directory, name, AtFlags::empty()).map_err(|errno| {
                PurgeError::Io {
                    operation: "remove file",
                    path: child,
                    source: std::io::Error::from_raw_os_error(errno.raw_os_error()),
                }
            })?;
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn remove_tree_selective(
    path: &Path,
    protected: &[PathBuf],
    left_files: &mut Vec<PathBuf>,
) -> Result<(), PurgeError> {
    let root_metadata = std::fs::metadata(path).map_err(|source| PurgeError::Io {
        operation: "inspect directory",
        path: path.to_path_buf(),
        source,
    })?;
    for entry in std::fs::read_dir(path).map_err(|source| PurgeError::Io {
        operation: "read directory",
        path: path.to_path_buf(),
        source,
    })? {
        let entry = entry.map_err(|source| PurgeError::Io {
            operation: "read directory entry",
            path: path.to_path_buf(),
            source,
        })?;
        let child = entry.path();
        if path_is_protected(&child, protected) {
            collect_leaf_files(&child, left_files);
            continue;
        }
        let metadata = std::fs::symlink_metadata(&child).map_err(|source| PurgeError::Io {
            operation: "inspect directory entry",
            path: child.clone(),
            source,
        })?;
        if metadata.is_dir() && !metadata.file_type().is_symlink() {
            if !same_device(&root_metadata, &metadata) {
                collect_leaf_files(&child, left_files);
                continue;
            }
            remove_tree_selective(&child, protected, left_files)?;
        } else {
            remove_file_nofollow(&child)?;
        }
    }
    match std::fs::remove_dir(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::DirectoryNotEmpty => {
            collect_leaf_files(path, left_files);
            Ok(())
        }
        Err(source) => Err(PurgeError::Io {
            operation: "remove empty directory",
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Leaf files under `path`. A directory on another device or mount is NEVER
/// entered: only its mount-point path is recorded (names inside a foreign
/// tree must not reach purge output).
fn collect_leaf_files(path: &Path, files: &mut Vec<PathBuf>) {
    collect_leaf_files_bounded(path, files, &|parent, child| {
        let (Ok(a), Ok(b)) = (
            std::fs::symlink_metadata(parent),
            std::fs::symlink_metadata(child),
        ) else {
            return true;
        };
        !same_device(&a, &b) || crosses_mount(parent, child)
    });
}

/// [`collect_leaf_files`] for a path expected to sit on the walk root's device and mount:
/// when `foreign` says the path itself is elsewhere, only the path is recorded.
fn collect_leaf_files_within(
    path: &Path,
    files: &mut Vec<PathBuf>,
    foreign: &dyn Fn(&Path) -> bool,
) {
    let is_directory = std::fs::symlink_metadata(path)
        .is_ok_and(|metadata| metadata.is_dir() && !metadata.file_type().is_symlink());
    if is_directory && foreign(path) {
        files.push(path.to_path_buf());
    } else {
        collect_leaf_files(path, files);
    }
}

fn collect_leaf_files_bounded(
    path: &Path,
    files: &mut Vec<PathBuf>,
    crosses: &dyn Fn(&Path, &Path) -> bool,
) {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return;
    };
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        files.push(path.to_path_buf());
        return;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let child = entry.path();
        let is_directory =
            std::fs::symlink_metadata(&child).is_ok_and(|child_metadata| child_metadata.is_dir());
        if is_directory && crosses(path, &child) {
            files.push(child);
            continue;
        }
        collect_leaf_files_bounded(&child, files, crosses);
    }
}

fn remove_empty_audit_config_dir(planned: &[PlannedRoot]) -> Result<(), PurgeError> {
    let Some(parent) = planned
        .iter()
        .find(|plan| {
            plan.root.written_by == WrittenBy::Maos
                && plan.root.kind == RootKind::File
                && plan
                    .root
                    .path
                    .file_name()
                    .is_some_and(|name| name == "audit-signing.key")
        })
        .and_then(|plan| plan.root.path.parent())
        .filter(|parent| parent.file_name().is_some_and(|name| name == "maos"))
    else {
        return Ok(());
    };
    // Cosmetic only — the caller treats every error as a note. Never follow
    // a symlink here: deletion of the key already went through the resolved
    // parent, and remove_dir on a symlink is ENOTDIR on unix.
    match std::fs::symlink_metadata(parent) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
        Ok(_) => return Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(source) => {
            return Err(PurgeError::Io {
                operation: "inspect MAOS config directory",
                path: parent.to_path_buf(),
                source,
            });
        }
    }
    match std::fs::remove_dir(parent) {
        Ok(()) => Ok(()),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound
                    | std::io::ErrorKind::DirectoryNotEmpty
                    | std::io::ErrorKind::NotADirectory
                    | std::io::ErrorKind::PermissionDenied
            ) =>
        {
            Ok(())
        }
        Err(source) => Err(PurgeError::Io {
            operation: "remove empty MAOS config directory",
            path: parent.to_path_buf(),
            source,
        }),
    }
}

fn checkpoint_retained_databases(databases: &[PathBuf]) -> Result<(), PurgeError> {
    let mut databases = databases.to_vec();
    databases.sort();
    databases.dedup();
    for database in databases {
        if !database.exists() {
            continue;
        }
        let connection = maos_iac::adapter::transparency_log::open_log_connection(
            &database,
            maos_iac::adapter::transparency_log::LogRole::Segment,
        )
        .map_err(|error| PurgeError::Audit(error.to_string()))?;
        connection
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(|error| PurgeError::Audit(error.to_string()))?;
        drop(connection);
        for suffix in ["-wal", "-shm"] {
            let sidecar = append_suffix(&database, suffix);
            if sidecar.exists() {
                return Err(PurgeError::Audit(format!(
                    "retained database sidecar still exists after checkpoint: {}",
                    sidecar.display()
                )));
            }
        }
    }
    Ok(())
}

fn canonical_receipt_path(receipt: &Path) -> Result<PathBuf, PurgeError> {
    let parent = receipt.parent().ok_or_else(|| {
        PurgeError::ReceiptRefused("receipt path has no parent directory".to_string())
    })?;
    let canonical_parent = std::fs::canonicalize(parent).map_err(|source| PurgeError::Io {
        operation: "resolve receipt parent",
        path: parent.to_path_buf(),
        source,
    })?;
    let file_name = receipt
        .file_name()
        .ok_or_else(|| PurgeError::ReceiptRefused("receipt path has no file name".to_string()))?;
    Ok(canonical_parent.join(file_name))
}

fn validate_receipt_path(
    receipt: &Path,
    planned: &[PlannedRoot],
    protected: &[PathBuf],
) -> Result<(), PurgeError> {
    let parent = receipt.parent().ok_or_else(|| {
        PurgeError::ReceiptRefused("receipt path has no parent directory".to_string())
    })?;
    let canonical_parent = std::fs::canonicalize(parent).map_err(|source| PurgeError::Io {
        operation: "resolve receipt parent",
        path: parent.to_path_buf(),
        source,
    })?;
    let canonical_receipt =
        canonical_parent.join(receipt.file_name().ok_or_else(|| {
            PurgeError::ReceiptRefused("receipt path has no file name".to_string())
        })?);
    for plan in planned {
        if plan.root.written_by != WrittenBy::Maos
            || plan.root.kind == RootKind::File
            || path_is_protected(&plan.root.path, protected)
        {
            continue;
        }
        let canonical_root = canonicalize_allow_missing(&plan.root.path)?;
        if canonical_receipt.starts_with(&canonical_root) {
            return Err(PurgeError::ReceiptRefused(format!(
                "{} resolves inside deleted root {}",
                receipt.display(),
                plan.root.path.display()
            )));
        }
    }
    Ok(())
}

fn canonicalize_allow_missing(path: &Path) -> Result<PathBuf, PurgeError> {
    let mut cursor = path;
    let mut suffix = Vec::new();
    loop {
        match std::fs::canonicalize(cursor) {
            Ok(mut canonical) => {
                for component in suffix.iter().rev() {
                    canonical.push(component);
                }
                return Ok(canonical);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let name = cursor.file_name().ok_or_else(|| PurgeError::Io {
                    operation: "resolve purge root",
                    path: path.to_path_buf(),
                    source: error,
                })?;
                suffix.push(name.to_os_string());
                cursor = cursor.parent().ok_or_else(|| PurgeError::Io {
                    operation: "resolve purge root",
                    path: path.to_path_buf(),
                    source: std::io::Error::from(std::io::ErrorKind::NotFound),
                })?;
            }
            Err(source) => {
                return Err(PurgeError::Io {
                    operation: "resolve purge root",
                    path: path.to_path_buf(),
                    source,
                });
            }
        }
    }
}
fn default_receipt_path() -> PathBuf {
    let timestamp_ns = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    PathBuf::from(format!(
        "maos-purge-receipt-{}-{timestamp_ns}.json",
        std::process::id()
    ))
}

fn absolute_path(path: &Path) -> Result<PathBuf, PurgeError> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .map_err(|source| PurgeError::Io {
                operation: "resolve current directory for receipt",
                path: path.to_path_buf(),
                source,
            })
    }
}

#[cfg(unix)]
fn same_device(parent: &std::fs::Metadata, child: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    parent.dev() == child.dev()
}

#[cfg(not(unix))]
fn same_device(_parent: &std::fs::Metadata, _child: &std::fs::Metadata) -> bool {
    false
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut value = path.as_os_str().to_os_string();
    value.push(suffix);
    value.into()
}

fn path_is_protected(path: &Path, protected: &[PathBuf]) -> bool {
    protected.iter().any(|protected| protected == path)
}

fn leaf_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// `workspace_residue`: Worker workspaces trees neither the walk nor
/// `podman unshare` removed (Story 19-3), each with its exact command.
fn print_report_only_residue(workspace_residue: &[PathBuf]) {
    let mut printed_heading = false;
    for root in workspace_residue {
        if !printed_heading {
            println!("maos purge: residue MAOS cannot remove for you:");
            printed_heading = true;
        }
        println!(
            "  Worker workspaces ({}): files owned by a Worker's subuid remain; run `{}`",
            leaf_name(root),
            workspace_removal_command(root)
        );
    }
}

/// `podman ps` INITIALISES rootless storage on first use, so probing a host
/// where podman is installed but never ran for this user would create
/// `$XDG_DATA_HOME/containers/storage` — and a `--dry-run` would stop being
/// inert (measured on the CI runner 2026-09-24; `maos_uninstall_16_4` caught
/// it). No storage means podman never ran as this user, so no `maos-`
/// container can exist and there is nothing to report. Story 17-7 AC4.7: an
/// explicit user `containers/storage.conf` names a configured store, which
/// counts too — otherwise a relocated store would hide retained containers.
fn podman_storage_exists() -> bool {
    #[cfg(unix)]
    if rustix::process::geteuid().is_root() {
        return Path::new("/var/lib/containers/storage").exists();
    }
    let dir = |key: &str, fallback: &str| {
        std::env::var_os(key)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|value| !value.is_empty())
                    .map(|home| PathBuf::from(home).join(fallback))
            })
    };
    dir("XDG_DATA_HOME", ".local/share")
        .is_some_and(|data| data.join("containers/storage").exists())
        || dir("XDG_CONFIG_HOME", ".config")
            .is_some_and(|config| config.join("containers/storage.conf").exists())
}

/// Story 26.4 correction round 1: host-independent witnesses (temp dirs and
/// the live mount table; no privilege, no quota substrate).
#[cfg(all(test, target_os = "linux"))]
mod round1_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    fn outcome() -> QuotaOutcome {
        QuotaOutcome {
            residue: Vec::new(),
            kept: Vec::new(),
        }
    }

    /// PLANT: delete `held_slots.contains(&slot) ||` in
    /// `remove_quota_workspaces_in`. Red: the held slot is emptied.
    #[test]
    fn a_slot_whose_container_is_not_confirmed_absent_is_never_emptied() {
        let root = tempfile::tempdir().unwrap();
        let free = root.path().join("slots/s2/maos-w-2");
        let held = root.path().join("slots/s1/maos-w-1");
        for workspace in [&free, &held] {
            std::fs::create_dir_all(workspace).unwrap();
            std::fs::write(workspace.join("output"), b"x").unwrap();
        }
        let slot = root.path().join("slots/s1");
        let mut left = Vec::new();
        let result = remove_quota_workspaces_in(
            root.path(),
            &["s1".to_owned(), "s2".to_owned()],
            &[free.clone(), held.clone()],
            &[],
            std::slice::from_ref(&slot),
            &mut left,
        );
        assert!(held.join("output").exists(), "held slot content survives");
        assert!(!free.exists(), "the unheld slot is purged");
        assert!(result.kept.contains(&slot), "{:?}", result.kept);
        assert!(result.residue.is_empty());
    }

    /// PLANT: restore `let Ok(metadata) = ... else { return }` (any metadata
    /// error read as absence), or `confirmed_absent` -> `.is_err()`.
    #[test]
    fn a_metadata_error_that_is_not_not_found_is_residue_never_absence() {
        if rustix::process::geteuid().is_root() {
            return; // root reads through mode 0: the vector cannot be built
        }
        let slot = tempfile::tempdir().unwrap();
        let workspace = slot.path().join("maos-w-1");
        std::fs::create_dir(&workspace).unwrap();
        let parent = std::fs::symlink_metadata(slot.path()).unwrap();
        std::fs::set_permissions(slot.path(), std::fs::Permissions::from_mode(0)).unwrap();
        let mut left = Vec::new();
        let mut result = outcome();
        let root_mount = mount_id_of(slot.path()).unwrap();
        remove_quota_workspace(&workspace, &parent, root_mount, &[], &mut left, &mut result);
        let absent = confirmed_absent(&workspace);
        std::fs::set_permissions(slot.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(!absent, "an unreadable path is not proven absent");
        assert_eq!(result.residue, vec![workspace.clone()]);
        assert!(workspace.exists());
        // A truly missing workspace is the only absence.
        std::fs::remove_dir(&workspace).unwrap();
        assert!(confirmed_absent(&workspace));
        let mut gone = outcome();
        remove_quota_workspace(&workspace, &parent, root_mount, &[], &mut left, &mut gone);
        assert!(gone.residue.is_empty() && gone.kept.is_empty());
    }

    /// PLANT: `crosses_mount` compares device numbers (or returns false). Red
    /// where the host has two mounts of one device (bind mounts), e.g. a
    /// container's `/etc/hosts`; otherwise this vector cannot run and says so.
    #[test]
    fn a_same_device_bind_mount_is_a_mount_crossing() {
        let table = std::fs::read_to_string("/proc/self/mountinfo").unwrap();
        let mut seen: Vec<(String, String, PathBuf)> = Vec::new();
        let mut pair = None;
        for line in table.lines() {
            let fields: Vec<&str> = line.split(' ').collect();
            if fields.len() < 5 {
                continue;
            }
            let point = PathBuf::from(fields[4]);
            if !point.is_dir() {
                continue;
            }
            if let Some(other) = seen
                .iter()
                .find(|(id, dev, _)| dev == fields[2] && id != fields[0])
            {
                pair = Some((other.2.clone(), point));
                break;
            }
            seen.push((fields[0].to_owned(), fields[2].to_owned(), point));
        }
        let scratch = tempfile::tempdir().unwrap();
        let inner = scratch.path().join("inner");
        std::fs::create_dir(&inner).unwrap();
        assert!(!crosses_mount(scratch.path(), &inner), "same mount");
        let Some((first, second)) = pair else {
            eprintln!("SKIP: no same-device second mount on this host");
            return;
        };
        let (Ok(a), Ok(b)) = (std::fs::metadata(&first), std::fs::metadata(&second)) else {
            eprintln!("SKIP: the second mount is not readable");
            return;
        };
        if !same_device(&a, &b) {
            eprintln!("SKIP: the mounts do not share a stat device here");
            return;
        }
        assert!(crosses_mount(&first, &second), "{first:?} vs {second:?}");
    }

    /// PLANT: make `tree_holds_mount` return `false` (the refusal in `podman_unshare_remove`).
    /// Red: `/` reports no mount below it. Never invokes the removal itself.
    #[test]
    fn the_fallback_refuses_a_tree_with_a_mount_below_it() {
        // `/proc` is always a mount: the root `/` holds a mount; an ordinary
        // directory without one does not.
        assert!(tree_holds_mount(Path::new("/")));
        let plain = tempfile::tempdir().unwrap();
        std::fs::create_dir(plain.path().join("ws")).unwrap();
        let table = std::fs::read_to_string("/proc/self/mountinfo").unwrap();
        let canonical = std::fs::canonicalize(plain.path()).unwrap();
        if !crate::worker_workspace::mount_point_strictly_under(&table, &canonical) {
            assert!(!tree_holds_mount(plain.path()));
        }
    }

    /// PLANT: `collect_leaf_files_within` skips the top-level `foreign` check (a protected
    /// child that is itself a bind mount is enumerated). Red: its inner names reach the output.
    #[test]
    fn a_protected_child_on_another_mount_is_reported_by_its_mount_point_only() {
        let tree = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tree.path().join("mnt")).unwrap();
        std::fs::write(tree.path().join("mnt/secret-name"), b"x").unwrap();
        let mut files = Vec::new();
        collect_leaf_files_within(&tree.path().join("mnt"), &mut files, &|path| {
            path.file_name().is_some_and(|name| name == "mnt")
        });
        assert_eq!(files, vec![tree.path().join("mnt")]);
        // On the expected mount the tree is enumerated as before.
        let mut files = Vec::new();
        collect_leaf_files_within(&tree.path().join("mnt"), &mut files, &|_| false);
        assert_eq!(files, vec![tree.path().join("mnt/secret-name")]);
    }

    /// PLANT: `collect_leaf_files_bounded` drops the `crosses` branch (descends
    /// into the foreign tree). Red: a name inside the mount reaches the output.
    #[test]
    fn a_mount_crossing_is_recorded_by_its_mount_point_and_never_enumerated() {
        let tree = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tree.path().join("foreign")).unwrap();
        std::fs::write(tree.path().join("foreign/secret-name"), b"x").unwrap();
        std::fs::write(tree.path().join("plain"), b"x").unwrap();
        let mut files = Vec::new();
        collect_leaf_files_bounded(tree.path(), &mut files, &|_, child| {
            child.file_name().is_some_and(|name| name == "foreign")
        });
        files.sort();
        assert_eq!(
            files,
            vec![tree.path().join("foreign"), tree.path().join("plain")]
        );
    }
}
