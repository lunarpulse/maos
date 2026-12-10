//! Story 19-3 (AC2.2; D-19-3-01 A, D-19-3-02 A) — the per-Worker T3 workspace.
//!
//! Every Worker run gets a fresh directory at `<root>/<container_name>/`,
//! bind-mounted by the kernel at `/workspace` (`rw,U`) and set as the Worker's
//! working directory. `<root>` is [`WORKSPACES_ROOT_ENV`] when set, else
//! `<MAOS home>/workspaces`. The root is `0700` and owned by the daemon, so
//! other host users cannot reach a Worker's output; the workspace itself is
//! created `0755` and podman's `:U` chowns it to the Worker's mapped subuid. It
//! is RETAINED after the Worker exits — the work product is the point. Files
//! the Worker wrote are subuid-owned: remove a retained workspace with
//! `podman unshare rm -rf <dir>`.
//!
//! Story 26.4 (D-26.4-01 A, supersedes ruling r19_3_disk for T3): production
//! workspaces are created by [`create`] only inside host-provisioned XFS
//! project-quota slots (`<root>/slots/<slot>/<container_name>/`), under an
//! explicit positive `MAOS_WORKER_WORKSPACE_LIMIT_BYTES`; there is no uncapped
//! fallback. See the private `quota` module for the layout and the verified
//! prerequisites.

use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
mod quota;
#[cfg(target_os = "linux")]
pub(crate) use quota::mount_point_strictly_under;
#[cfg(target_os = "linux")]
pub use quota::{HEADROOM_RESERVE_BYTES, INVENTORY_HEADER, WORKSPACE_LIMIT_ENV};

/// Story 26.4 — the operator-owned read-only quota inventory, directly under
/// the workspaces root.
pub const INVENTORY_FILE: &str = "quota-inventory";
/// Story 26.4 — the directory of quota slot directories, directly under the
/// workspaces root.
pub const SLOTS_DIR: &str = "slots";

/// Story 19-3 (ruling r19_3_disk) — an absolute path used verbatim as the
/// workspaces root. Unset or empty: `<MAOS home>/workspaces`.
pub const WORKSPACES_ROOT_ENV: &str = "MAOS_WORKER_WORKSPACES_ROOT";

/// The configured workspaces root, from the environment, WITHOUT creating or
/// checking it: [`WORKSPACES_ROOT_ENV`], else `<MAOS home>/workspaces`.
pub fn resolve_workspaces_root() -> Result<PathBuf, String> {
    let home = maos_domain::operator_door::maos_home()
        .map_err(|error| format!("Worker workspace: cannot resolve MAOS home: {error}"))?;
    // The literal (not `WORKSPACES_ROOT_ENV`) so `check-env-contract` sees it.
    let configured = std::env::var_os("MAOS_WORKER_WORKSPACES_ROOT");
    workspaces_root_from(configured.as_deref(), home.as_deref())
}

/// [`resolve_workspaces_root`] over explicit inputs: `configured` is the value
/// of [`WORKSPACES_ROOT_ENV`] (empty counts as unset, like `MAOS_HOME`; a
/// relative path is refused), `maos_home` the resolved MAOS home.
pub fn workspaces_root_from(
    configured: Option<&std::ffi::OsStr>,
    maos_home: Option<&Path>,
) -> Result<PathBuf, String> {
    if let Some(configured) = configured.filter(|value| !value.is_empty()) {
        let root = PathBuf::from(configured);
        if !root.is_absolute() {
            return Err(format!(
                "Worker workspace: {WORKSPACES_ROOT_ENV} must be an absolute path, got {}",
                root.display()
            ));
        }
        return Ok(root);
    }
    let home = maos_home.ok_or_else(|| {
        format!(
            "Worker workspace: cannot resolve MAOS home (neither {WORKSPACES_ROOT_ENV}, \
             MAOS_HOME nor HOME is set)"
        )
    })?;
    Ok(home.join("workspaces"))
}

/// `root` — created `0700` if missing, refused unless it is a directory (not a
/// symlink) owned by this user with mode `0700`.
pub fn ensure_workspaces_root(root: &Path) -> Result<(), String> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(root)
        .map_err(|error| format!("Worker workspace: create {}: {error}", root.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
        let metadata = std::fs::symlink_metadata(root)
            .map_err(|error| format!("Worker workspace: stat {}: {error}", root.display()))?;
        if !metadata.is_dir()
            || metadata.uid() != rustix::process::geteuid().as_raw()
            || metadata.permissions().mode() & 0o7777 != 0o700
        {
            return Err(format!(
                "Worker workspace: {} must be a 0700 directory owned by this user",
                root.display()
            ));
        }
    }
    Ok(())
}

/// Story 26.4 — the production workspace under the configured root: a fresh
/// child of a free, verified quota slot whose hard limit equals
/// `MAOS_WORKER_WORKSPACE_LIMIT_BYTES`. Refuses (naming the prerequisite,
/// leaving no new directory) when the limit, backend, slot or headroom is not
/// as provisioned.
#[cfg(target_os = "linux")]
pub fn create(container_name: &str) -> Result<(PathBuf, SlotLock), String> {
    let root = resolve_workspaces_root()?;
    // The literal (not `WORKSPACE_LIMIT_ENV`) so `check-env-contract` sees it.
    let configured = std::env::var_os("MAOS_WORKER_WORKSPACE_LIMIT_BYTES");
    let limit = quota::parse_limit(configured.as_deref())?;
    create_capped_in(&root, container_name, limit)
}

/// [`create`] over an explicit root and limit.
#[cfg(target_os = "linux")]
pub fn create_capped_in(
    root: &Path,
    container_name: &str,
    limit: u64,
) -> Result<(PathBuf, SlotLock), String> {
    check_container_name(container_name)?;
    quota::create_capped_in(root, container_name, limit)
}

/// The exclusive lock of a quota slot, held while a Worker runs in it. Dropping
/// it releases the lock; the child directory is the durable occupancy.
#[cfg(target_os = "linux")]
#[derive(Debug)]
pub struct SlotLock(std::os::fd::OwnedFd);

/// Non-Linux hosts have no project-quota backend: no slot is ever lockable.
#[cfg(not(target_os = "linux"))]
#[derive(Debug)]
pub struct SlotLock(());

/// Try the nonblocking exclusive `flock` of a slot directory (opened
/// `NOFOLLOW`, required on device `root_dev`). `Ok(None)`: held elsewhere.
#[cfg(target_os = "linux")]
pub fn lock_slot(slot: &Path, root_dev: u64) -> std::io::Result<Option<SlotLock>> {
    use rustix::fs::{FlockOperation, Mode, OFlags};
    let fd = rustix::fs::open(
        slot,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    match rustix::fs::flock(&fd, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => {}
        Err(rustix::io::Errno::WOULDBLOCK) => return Ok(None),
        Err(errno) => return Err(errno.into()),
    }
    let stat = rustix::fs::fstat(&fd)?;
    if u64::from(stat.st_dev) != root_dev {
        return Err(std::io::Error::other(
            "slot is on a different device than the workspaces root",
        ));
    }
    Ok(Some(SlotLock(fd)))
}

/// Unsupported hosts report an error, so callers treat the slot as unavailable.
#[cfg(not(target_os = "linux"))]
pub fn lock_slot(_slot: &Path, _root_dev: u64) -> std::io::Result<Option<SlotLock>> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "the XFS project-quota backend needs Linux",
    ))
}

/// Non-Linux hosts have no project-quota backend: refused, never uncapped.
#[cfg(not(target_os = "linux"))]
pub fn create(_container_name: &str) -> Result<(PathBuf, SlotLock), String> {
    Err("Worker workspace: the XFS project-quota backend needs Linux".to_owned())
}

fn check_container_name(container_name: &str) -> Result<(), String> {
    if container_name.is_empty()
        || container_name.starts_with('.')
        || container_name.contains(['/', '\0'])
    {
        return Err(format!(
            "Worker workspace: invalid container name {container_name:?}"
        ));
    }
    Ok(())
}

/// `maos-<spirit>-<nonce>`: the container name of a Worker run.
pub(crate) fn is_retained_workspace_name(name: &std::ffi::OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    name.strip_prefix("maos-")
        .and_then(|rest| rest.rsplit_once('-'))
        .is_some_and(|(spirit, nonce)| {
            !spirit.is_empty()
                && !nonce.is_empty()
                && nonce.bytes().all(|byte| byte.is_ascii_digit())
        })
}

/// Read only the names in the administrator's quota inventory. Untrusted or
/// malformed layouts confer no purge authority.
pub(crate) fn provisioned_quota_slots(root: &Path) -> std::io::Result<Vec<String>> {
    #[cfg(target_os = "linux")]
    {
        quota::read_inventory(root)
            .map(|slots| slots.into_iter().map(|slot| slot.name).collect())
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = root;
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "XFS project quota inventory requires Linux",
        ))
    }
}

/// The retained workspace directories under `root`, symlinks never followed:
/// canonical `maos-<spirit>-<nonce>` directories directly under it (the
/// pre-26.4 flat layout) and, only when the root holds a real regular
/// `quota-inventory` and a real `slots/` directory, the same under each real
/// `slots/<slot>/`. A missing root is empty; a root that is a symlink or not a
/// directory, or any other read error, is returned as an error.
pub fn retained_workspace_paths(root: &Path) -> std::io::Result<Vec<PathBuf>> {
    retained_workspace_paths_inner(root, false, &crate::purge::mount_id_of, &|root| {
        provisioned_quota_slots(root)
    })
}

/// [`retained_workspace_paths`] for read-only accounting that attests absence:
/// additionally, any entry under `slots/` that the quota inventory does not
/// list (a real unknown slot, or a mis-shaped one that might hide a workspace)
/// is `InvalidData` with the stable diagnostic `unlisted quota slot`, rather
/// than being silently dropped. Purge keeps the lenient variant.
pub fn retained_workspace_paths_complete(root: &Path) -> std::io::Result<Vec<PathBuf>> {
    retained_workspace_paths_inner(root, true, &crate::purge::mount_id_of, &|root| {
        provisioned_quota_slots(root)
    })
}

/// The shared inventory walk. `mount_of` is the kernel mount ID of a path and `inventory` the
/// listed slot names (both injectable so the mount boundary has a hermetic witness). `slots/`
/// and every listed slot must be on the ROOT's mount BEFORE it is listed or its children are
/// stat'ed: a bind-mounted slot is never read through (fail closed with `InvalidData`).
fn retained_workspace_paths_inner(
    root: &Path,
    complete: bool,
    mount_of: &dyn Fn(&Path) -> std::io::Result<u64>,
    inventory: &dyn Fn(&Path) -> std::io::Result<Vec<String>>,
) -> std::io::Result<Vec<PathBuf>> {
    let on_root_mount = |path: &Path, root_mount: u64| -> std::io::Result<()> {
        if mount_of(path)? == root_mount {
            Ok(())
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "{} is on another mount than the quota root {}",
                    path.display(),
                    root.display()
                ),
            ))
        }
    };
    fn entries(dir: &Path) -> std::io::Result<Vec<(PathBuf, std::fs::Metadata)>> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            let metadata = std::fs::symlink_metadata(&path)?;
            found.push((path, metadata));
        }
        Ok(found)
    }
    fn workspaces_in(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for (path, metadata) in entries(dir)? {
            if metadata.is_dir() && path.file_name().is_some_and(is_retained_workspace_name) {
                out.push(path);
            }
        }
        Ok(())
    }
    match std::fs::symlink_metadata(root) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{} is not a real directory", root.display()),
            ))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    }
    let root_mount = mount_of(root)?;
    let mut retained = Vec::new();
    workspaces_in(root, &mut retained)?;
    let slots = root.join(SLOTS_DIR);
    match std::fs::symlink_metadata(&slots) {
        Ok(metadata) if metadata.is_dir() => {
            on_root_mount(&slots, root_mount)?;
            let listed = inventory(root)?;
            if complete {
                for (path, _) in entries(&slots)? {
                    let known = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| listed.iter().any(|slot| slot == name));
                    if !known {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!("unlisted quota slot {}", path.display()),
                        ));
                    }
                }
            }
            for name in listed {
                let slot = slots.join(name);
                if !std::fs::symlink_metadata(&slot)?.is_dir() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("quota slot {} is not a real directory", slot.display()),
                    ));
                }
                on_root_mount(&slot, root_mount)?;
                workspaces_in(&slot, &mut retained)?;
            }
        }
        Ok(_) => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "quota slots are not a real directory",
            ))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if std::fs::symlink_metadata(root.join(INVENTORY_FILE)).is_ok() {
                return Err(error);
            }
        }
        Err(error) => return Err(error),
    }
    retained.sort();
    Ok(retained)
}

/// UNCAPPED fixture primitive (no quota): the red reference of the 26.4
/// witness and the hermetic walk tests. Production never calls it —
/// [`create`] is the only spawn-path entry. A fresh workspace named by its
/// container name under `root`; an existing directory is refused.
pub fn create_in(root: &Path, container_name: &str) -> Result<PathBuf, String> {
    if container_name.is_empty()
        || container_name.starts_with('.')
        || container_name.contains(['/', '\0'])
    {
        return Err(format!(
            "Worker workspace: invalid container name {container_name:?}"
        ));
    }
    ensure_workspaces_root(root)?;
    let dir = root.join(container_name);
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(false); // fresh: an existing workspace is an error
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o755);
    builder
        .create(&dir)
        .map_err(|error| format!("Worker workspace: create {}: {error}", dir.display()))?;
    // The umask may have narrowed the create mode; the Worker's subuid owns it
    // after `:U`, and the daemon reads it by metadata only.
    #[cfg(unix)]
    std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .map_err(|error| format!("Worker workspace: chmod {}: {error}", dir.display()))?;
    Ok(dir)
}

/// Blind19x3 P3-2 — remove the workspace of a run whose spawn failed before
/// the Worker ran, so failed retries leave no unnamed directories. `remove_dir`,
/// never recursive: a non-empty workspace is a Worker's output and is kept
/// (named on stderr). The daemon owns the root, so this works after `:U`.
pub fn remove_unused(dir: &Path) {
    if let Err(error) = std::fs::remove_dir(dir) {
        eprintln!(
            "maos run: Worker workspace {} kept after a failed spawn: {error}",
            dir.display()
        );
    }
}

/// Bytes available to this user on the filesystem holding `path`.
#[cfg(target_os = "linux")]
fn available_bytes(path: &Path) -> std::io::Result<u64> {
    let stat = rustix::fs::statvfs(path)?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

/// D-19-3-03 A — the walk's entry cap. Over it the walk is REFUSED, never
/// truncated: a truncated walk could miss the one entry that is the effect.
pub const WALK_ENTRY_CAP: usize = 10_000;

/// One entry's fingerprint (D-19-3-03 A), by `lstat` — metadata only, since the
/// Worker's subuid-owned files may be `0600` (D-19-3-01 A). A symlink is
/// recorded as itself, never followed. A directory is fingerprinted by type
/// alone: its size and mtime move with its children, which are walked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryMeta {
    pub file_type: std::fs::FileType,
    pub size: u64,
    pub mtime: Option<std::time::SystemTime>,
}

/// A workspace snapshot, keyed by path relative to its root (not an entry).
pub type Snapshot = std::collections::BTreeMap<PathBuf, EntryMeta>;

/// Why a walk was refused. Blind19x3 P2-1: walked from an EMPTY start (a fresh
/// [`create_in`] workspace), a walk refused after it listed an entry still
/// proves that entry was created ([`WalkError::listed_an_entry`]); only a root
/// that could not be listed proves nothing.
#[derive(Debug, thiserror::Error)]
pub enum WalkError {
    /// More than `cap` entries were listed.
    #[error("workspace walk refused: more than {cap} entries (never truncated)")]
    OverCap { cap: usize },
    /// The workspace root could not be listed before any entry was.
    #[error("workspace walk refused: cannot list the workspace {}: {source}", path.display())]
    RootUnlistable {
        path: PathBuf,
        source: std::io::Error,
    },
    /// An entry below the root could not be listed or stat'ed.
    #[error("workspace walk refused at {}: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl WalkError {
    /// The walk listed at least one entry before it was refused: every refusal
    /// but [`WalkError::RootUnlistable`].
    pub fn listed_an_entry(&self) -> bool {
        !matches!(self, Self::RootUnlistable { .. })
    }
}

/// Walk `root` depth-first, refusing past `cap` entries or on any entry the
/// daemon cannot list or stat (never skipped).
pub fn snapshot(root: &Path, cap: usize) -> Result<Snapshot, WalkError> {
    let mut entries = Snapshot::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(rel) = pending.pop() {
        let dir = root.join(&rel);
        // The root is listed first; any later directory is an entry already
        // recorded, so "nothing recorded yet" means "still at the root".
        let listing = std::fs::read_dir(&dir).map_err(|e| io_at(&dir, e, entries.is_empty()))?;
        for entry in listing {
            let entry = entry.map_err(|e| io_at(&dir, e, entries.is_empty()))?;
            if entries.len() >= cap {
                return Err(WalkError::OverCap { cap });
            }
            let path = entry.path();
            let meta = std::fs::symlink_metadata(&path).map_err(|e| io_at(&path, e, false))?;
            let file_type = meta.file_type();
            let rel_path = rel.join(entry.file_name());
            let (size, mtime) = if file_type.is_dir() {
                pending.push(rel_path.clone());
                (0, None)
            } else {
                (meta.len(), meta.modified().ok())
            };
            entries.insert(
                rel_path,
                EntryMeta {
                    file_type,
                    size,
                    mtime,
                },
            );
        }
    }
    Ok(entries)
}

fn io_at(path: &Path, source: std::io::Error, at_root: bool) -> WalkError {
    let path = path.to_path_buf();
    if at_root {
        WalkError::RootUnlistable { path, source }
    } else {
        WalkError::Io { path, source }
    }
}

/// What a Worker run did to its workspace: entries created, modified (same
/// path, different type, size or mtime) and removed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct WorkspaceEffect {
    pub created: usize,
    pub modified: usize,
    pub removed: usize,
}

impl WorkspaceEffect {
    /// No entry created, modified or removed — the tree is unchanged.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Compare two snapshots of one workspace.
pub fn diff(before: &Snapshot, after: &Snapshot) -> WorkspaceEffect {
    let mut effect = WorkspaceEffect::default();
    for (path, meta) in after {
        match before.get(path) {
            None => effect.created += 1,
            Some(old) if old != meta => effect.modified += 1,
            Some(_) => {}
        }
    }
    effect.removed = before.keys().filter(|p| !after.contains_key(*p)).count();
    effect
}

/// The `workspace_effect` field of the `worker_completion` event and the
/// `worker.completion-verdict` row: the counts, or the walk's refusal.
pub fn effect_json(effect: &Result<WorkspaceEffect, WalkError>) -> serde_json::Value {
    match effect {
        Ok(effect) => serde_json::json!(effect),
        Err(error) => serde_json::json!({ "refused": error.to_string() }),
    }
}

/// The purge fallback's in-namespace guard script, driven with a fake mount
/// table (the real namespace needs rootless Podman). Lives here because purge
/// sources may not spawn processes.
#[cfg(all(test, unix))]
mod purge_guard_tests {
    use crate::purge::NAMESPACE_GUARDED_REMOVE;
    use std::path::Path;

    fn guarded_remove(target: &Path, table: &str) -> (i32, bool) {
        let table_file = target.parent().unwrap().join("mountinfo.fake");
        std::fs::write(&table_file, table).unwrap();
        let status = std::process::Command::new("sh")
            .args(["-c", NAMESPACE_GUARDED_REMOVE, "maos-purge"])
            .arg(target)
            .arg(&table_file)
            .status()
            .unwrap();
        (status.code().unwrap_or(-1), target.exists())
    }

    /// PLANT: delete the `while ... done` mount scan from
    /// `NAMESPACE_GUARDED_REMOVE`. Red: a tree with a mount below it (in the
    /// namespace doing the removal) is emptied.
    #[test]
    fn the_namespace_removal_refuses_a_mount_in_its_own_table() {
        let scratch = tempfile::tempdir().unwrap();
        let target = scratch.path().join("space ws");
        std::fs::create_dir_all(target.join("inner")).unwrap();
        std::fs::write(target.join("inner/file"), b"x").unwrap();
        let canonical = std::fs::canonicalize(&target).unwrap();
        let escaped = canonical.display().to_string().replace(' ', "\\040");
        let unrelated = "30 1 8:1 / /other rw - ext4 /dev/sda1 rw\n";
        let below = format!("{unrelated}31 30 8:1 /x {escaped}/inner rw - ext4 /dev/sda1 rw\n");
        assert_eq!(guarded_remove(&target, &below), (3, true));
        let itself = format!("{unrelated}31 30 8:1 /x {escaped} rw - ext4 /dev/sda1 rw\n");
        assert_eq!(guarded_remove(&target, &itself), (3, true));
        assert_eq!(guarded_remove(&target, unrelated), (0, false));
    }

    /// PLANT: capture `realpath` with a bare `$(...)` again. The substitution strips a trailing
    /// newline, so a child named `ws<newline>` resolves to its sibling `ws`, which `rm` removes.
    #[test]
    fn a_trailing_newline_never_redirects_the_removal_to_a_sibling() {
        let scratch = tempfile::tempdir().unwrap();
        let sibling = scratch.path().join("ws");
        let newline_named = scratch.path().join("ws\n");
        std::fs::create_dir_all(&sibling).unwrap();
        std::fs::create_dir_all(&newline_named).unwrap();
        // The argument itself ends in a newline.
        let (code, _) = guarded_remove(&newline_named, "");
        assert_eq!(code, 2);
        assert!(sibling.exists(), "the sibling must survive");
        assert!(newline_named.exists());
        // A symlink whose CANONICAL target ends in a newline.
        let link = scratch.path().join("link");
        std::os::unix::fs::symlink(&newline_named, &link).unwrap();
        let (code, _) = guarded_remove(&link, "");
        assert_eq!(code, 2);
        assert!(
            sibling.exists(),
            "the sibling must survive a canonical newline"
        );
        assert!(newline_named.exists());
    }
}

/// Story 29.5 fix round — the inventory walk refuses a slot (or `slots/`) on another mount
/// before listing or stat'ing anything inside it.
#[cfg(all(test, unix))]
mod walk_mount_tests {
    use super::retained_workspace_paths_inner;
    use std::path::Path;

    fn fixture() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for dir in ["slots/a/maos-w-1", "slots/b/maos-w-2", "maos-flat-3"] {
            std::fs::create_dir_all(root.path().join(dir)).unwrap();
        }
        root
    }

    fn walk(root: &Path, foreign: &'static str) -> std::io::Result<Vec<std::path::PathBuf>> {
        let mount_of = move |path: &Path| -> std::io::Result<u64> {
            Ok(if path.ends_with(foreign) { 9 } else { 1 })
        };
        let inventory =
            |_: &Path| -> std::io::Result<Vec<String>> { Ok(vec!["a".into(), "b".into()]) };
        retained_workspace_paths_inner(root, false, &mount_of, &inventory)
    }

    /// PLANT: drop the per-slot (or `slots/`) mount check. A bind-mounted slot is then read.
    #[test]
    fn a_slot_or_slots_dir_on_another_mount_is_refused_before_it_is_read() {
        let root = fixture();
        for foreign in ["slots/b", "slots"] {
            let error = walk(root.path(), foreign).expect_err("a foreign mount is refused");
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidData, "{foreign}");
            assert!(error.to_string().contains("another mount"), "{error}");
        }
        // Same mount everywhere: every retained workspace is listed.
        let all = walk(root.path(), "nothing-matches").expect("one mount walks");
        assert_eq!(all.len(), 3, "{all:?}");
    }
}
