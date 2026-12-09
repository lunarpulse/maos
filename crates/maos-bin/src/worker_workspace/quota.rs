//! Story 26.4 (D-26.4-01 A) — the XFS project-quota slots that cap a T3
//! Worker workspace.
//!
//! The host provisions, MAOS only verifies and consumes. Layout under the
//! workspaces root (`MAOS_WORKER_WORKSPACES_ROOT`, a `0700` directory of the
//! daemon user on an XFS filesystem mounted with enforced `prjquota`):
//!
//! ```text
//! <root>/quota-inventory        root-owned, no group/other write, read-only to MAOS
//! <root>/slots/<slot>/          daemon-owned dir; project ID + PROJINHERIT preset
//! <root>/slots/<slot>/<name>/   the ONE fresh 0755 workspace of a run (bound rw,U)
//! ```
//!
//! Inventory (`quota-inventory`, UTF-8, `#` comments and blank lines allowed):
//!
//! ```text
//! maos-worker-workspace-quota v1
//! slot <name> project=<nonzero u32> bytes=<u64> inodes=<u64>
//! ```
//!
//! `bytes` is a multiple of the filesystem block size. The administrator must
//! publish this inventory from a privileged read of the live hard limits, with
//! both soft limits unset. Unprivileged XFS `statvfs` reports a nonzero soft
//! limit in preference to the hard limit; it is a cross-check, not proof that
//! the administrator's hard limits remain unchanged.
//!
//! Occupancy is the child directory itself: a slot with any entry is taken,
//! live or retained, until `maos purge` empties it. The slot's exclusive
//! `flock` is held through the live run, and occupancy persists after exit.
//!
//! Every prerequisite is verified before the Worker bridge exists: the mount
//! (`/proc/self/mountinfo`: XFS with enforced `prjquota`, not `pqnoenforce`),
//! the inventory, the project ID and `PROJINHERIT` of slot and child
//! (`lsattr -pd`, run from a root-owned system path with a cleared
//! environment — the crate forbids unsafe, so there is no typed ioctl), the
//! project-scoped `statvfs` block and inode totals against the inventory and
//! strictly below the unscoped root's, and a sampled headroom floor.

use super::{INVENTORY_FILE, SLOTS_DIR};
use std::ffi::OsStr;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

/// Positive decimal byte count, no suffix: the per-run hard limit the operator
/// selects. It must equal the `bytes` of the slot used.
pub const WORKSPACE_LIMIT_ENV: &str = "MAOS_WORKER_WORKSPACE_LIMIT_BYTES";
/// First meaningful inventory line.
pub const INVENTORY_HEADER: &str = "maos-worker-workspace-quota v1";
/// Sampled refusal check, not accounting: unscoped space available on the
/// filesystem must exceed the limit by this much (leaves room for the audit
/// store; concurrent runs can each pass it, the per-run hard limit is the
/// control).
pub const HEADROOM_RESERVE_BYTES: u64 = 64 << 20;

const INVENTORY_MAX_BYTES: u64 = 64 * 1024;
const LSATTR_CANDIDATES: [&str; 2] = ["/usr/bin/lsattr", "/bin/lsattr"];

/// One provisioned slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    pub name: String,
    pub project: u32,
    pub bytes: u64,
    pub inodes: u64,
}

/// [`WORKSPACE_LIMIT_ENV`]'s value: explicit, decimal, positive. No default.
pub fn parse_limit(configured: Option<&OsStr>) -> Result<u64, String> {
    let raw = configured
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            format!(
                "Worker workspace: {WORKSPACE_LIMIT_ENV} is required (an explicit positive \
                 per-workspace byte limit matching a provisioned quota slot)"
            )
        })?;
    let text = raw
        .to_str()
        .filter(|text| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()));
    match text.and_then(|text| text.parse::<u64>().ok()) {
        Some(limit) if limit > 0 => Ok(limit),
        _ => Err(format!(
            "Worker workspace: {WORKSPACE_LIMIT_ENV} must be a positive decimal byte count \
             (value not shown)"
        )),
    }
}

/// The inventory text, strictly parsed: unknown, duplicate or zero entries
/// are refused rather than skipped.
pub fn parse_inventory(text: &str) -> Result<Vec<Slot>, String> {
    // Line numbers are the file's own; a refusal never echoes line content (a
    // misplaced credential would otherwise reach diagnostics and receipts).
    let mut lines = text
        .lines()
        .enumerate()
        .map(|(index, line)| (index + 1, line.trim()))
        .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'));
    if lines.next().map(|(_, line)| line) != Some(INVENTORY_HEADER) {
        return Err(format!(
            "Worker workspace: quota inventory must start with `{INVENTORY_HEADER}`"
        ));
    }
    let mut slots: Vec<Slot> = Vec::new();
    for (number, line) in lines {
        let bad = |why: &str| format!("Worker workspace: quota inventory line {number}: {why}");
        let mut fields = line.split_whitespace();
        if fields.next() != Some("slot") {
            return Err(bad("expected `slot <name> project=N bytes=N inodes=N`"));
        }
        let name = fields.next().ok_or_else(|| bad("missing slot name"))?;
        if name.len() > 64
            || !name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err(bad("slot name must be 1-64 of [A-Za-z0-9_-]"));
        }
        let mut value = |key: &str| -> Result<u64, String> {
            let field = fields
                .next()
                .ok_or_else(|| bad(&format!("missing {key}")))?;
            let digits = field
                .strip_prefix(key)
                .and_then(|rest| rest.strip_prefix('='))
                .ok_or_else(|| bad(&format!("expected {key}=N")))?;
            if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(bad(&format!("{key} must be a decimal number")));
            }
            digits
                .parse::<u64>()
                .ok()
                .filter(|number| *number > 0)
                .ok_or_else(|| bad(&format!("{key} must be positive")))
        };
        let project = u32::try_from(value("project")?).map_err(|_| bad("project exceeds u32"))?;
        let bytes = value("bytes")?;
        let inodes = value("inodes")?;
        if fields.next().is_some() {
            return Err(bad("unexpected trailing field"));
        }
        if slots
            .iter()
            .any(|slot| slot.name == name || slot.project == project)
        {
            return Err(bad("duplicate slot name or project ID"));
        }
        slots.push(Slot {
            name: name.to_owned(),
            project,
            bytes,
            inodes,
        });
    }
    if slots.is_empty() {
        return Err("Worker workspace: quota inventory lists no slot".to_owned());
    }
    Ok(slots)
}

/// The inventory file at `<root>/quota-inventory`: a regular file (never a
/// symlink), owned by root, writable by neither group nor other, bounded.
pub(super) fn read_inventory(root: &Path) -> Result<Vec<Slot>, String> {
    use rustix::fs::{Mode, OFlags};
    use std::io::Read as _;
    let path = root.join(INVENTORY_FILE);
    let fail = |why: &str| {
        format!(
            "Worker workspace: quota inventory {}: {why}",
            path.display()
        )
    };
    let fd = rustix::fs::open(
        &path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|errno| {
        fail(&format!(
            "cannot open ({errno}); the host must provision it"
        ))
    })?;
    let file = std::fs::File::from(fd);
    let metadata = file.metadata().map_err(|error| fail(&error.to_string()))?;
    if !metadata.is_file()
        || metadata.uid() != 0
        || metadata.permissions().mode() & 0o022 != 0
        || metadata.len() > INVENTORY_MAX_BYTES
    {
        return Err(fail(
            "must be a regular root-owned file, not group/other writable, under 64 KiB",
        ));
    }
    let mut text = String::new();
    file.take(INVENTORY_MAX_BYTES)
        .read_to_string(&mut text)
        .map_err(|error| fail(&error.to_string()))?;
    parse_inventory(&text)
}

/// `true` when any mount in `/proc/self/mountinfo` text has its mount point
/// strictly below `path` (the path itself being a mount point does not count).
/// A same-device bind mount under a tree is invisible to `--one-file-system`.
pub(crate) fn mount_point_strictly_under(mountinfo: &str, path: &Path) -> bool {
    mountinfo.lines().any(|line| {
        line.split(' ').nth(4).is_some_and(|field| {
            let mount_point = PathBuf::from(unescape_mountinfo(field));
            mount_point != path && mount_point.starts_with(path)
        })
    })
}

fn unescape_mountinfo(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\'
            && index + 3 < bytes.len()
            && bytes[index + 1..index + 4]
                .iter()
                .all(|digit| (b'0'..=b'7').contains(digit))
        {
            let value = (u32::from(bytes[index + 1] - b'0') << 6)
                | (u32::from(bytes[index + 2] - b'0') << 3)
                | u32::from(bytes[index + 3] - b'0');
            out.push(u8::try_from(value & 0xff).unwrap_or(b'?'));
            index += 4;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `Ok` when the mount holding `path` (per `/proc/self/mountinfo` text) is XFS
/// with ENFORCED project quota. XFS lists `prjquota` for enforcement and
/// `pqnoenforce` for accounting only; anything else is refused.
pub fn mount_enforces_project_quota(mountinfo: &str, path: &Path) -> Result<(), String> {
    let mut best: Option<(usize, &str, &str)> = None;
    for line in mountinfo.lines() {
        let Some((left, right)) = line.split_once(" - ") else {
            continue;
        };
        let Some(mount_point) = left.split(' ').nth(4) else {
            continue;
        };
        let mount_point = unescape_mountinfo(mount_point);
        if !path.starts_with(&mount_point) {
            continue;
        }
        let depth = Path::new(&mount_point).components().count();
        if best.map_or(true, |(best_depth, ..)| depth >= best_depth) {
            let mut right_fields = right.split(' ');
            let fs_type = right_fields.next().unwrap_or("");
            let options = right_fields.nth(1).unwrap_or("");
            best = Some((depth, fs_type, options));
        }
    }
    let (_, fs_type, options) = best.ok_or_else(|| {
        format!(
            "Worker workspace: no mount found for {} in /proc/self/mountinfo",
            path.display()
        )
    })?;
    if fs_type != "xfs" {
        return Err(format!(
            "Worker workspace: {} is on a {fs_type:?} filesystem; D-26.4-01 A needs XFS",
            path.display()
        ));
    }
    let options: Vec<&str> = options.split(',').collect();
    if options.contains(&"pqnoenforce")
        || !options.iter().any(|o| matches!(*o, "prjquota" | "pquota"))
    {
        return Err(format!(
            "Worker workspace: the XFS mount holding {} does not enforce project quota \
             (needs `prjquota`, accounting-only `pqnoenforce` is refused); options: {}",
            path.display(),
            options.join(",")
        ));
    }
    Ok(())
}

/// `lsattr -pd` output for `path`: the project ID and whether PROJINHERIT (`P`)
/// is set.
pub fn parse_lsattr(output: &str, path: &Path) -> Result<(u32, bool), String> {
    let line = output.lines().next().unwrap_or("").trim();
    let mut fields = line.splitn(3, char::is_whitespace);
    let project = fields.next().and_then(|field| field.parse::<u32>().ok());
    let flags = fields.next().map(str::trim);
    let named = fields.next().map(str::trim);
    match (project, flags, named) {
        (Some(project), Some(flags), Some(named)) if Path::new(named) == path => {
            Ok((project, flags.contains('P')))
        }
        _ => Err(format!(
            "Worker workspace: unparseable `lsattr -pd` output for {}: {line:?}",
            path.display()
        )),
    }
}

fn lsattr_tool() -> Result<PathBuf, String> {
    for candidate in LSATTR_CANDIDATES {
        let Ok(metadata) = std::fs::metadata(candidate) else {
            continue;
        };
        if metadata.is_file() && metadata.uid() == 0 && metadata.permissions().mode() & 0o022 == 0 {
            return Ok(PathBuf::from(candidate));
        }
    }
    Err(format!(
        "Worker workspace: no trusted root-owned lsattr at {LSATTR_CANDIDATES:?} to read \
         the project ID"
    ))
}

/// `lsattr` is local and instant; a wedged one must not stall the spawn.
const LSATTR_DEADLINE: std::time::Duration = std::time::Duration::from_secs(10);

fn project_of(path: &Path) -> Result<(u32, bool), String> {
    use std::io::Read as _;
    let tool = lsattr_tool()?;
    // Absolute trusted program, cleared environment (no PATH, locale or
    // LD_* inherited), closed stdin, bounded runtime and output.
    let mut child = std::process::Command::new(&tool)
        .arg("-pd")
        .arg("--")
        .arg(path)
        .env_clear()
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| format!("Worker workspace: run {}: {error}", tool.display()))?;
    let started = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < LSATTR_DEADLINE => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "Worker workspace: `lsattr -pd {}` exceeded {LSATTR_DEADLINE:?}",
                    path.display()
                ));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Worker workspace: wait for lsattr: {error}"));
            }
        }
    };
    let mut stdout = String::new();
    let mut stderr = String::new();
    if let Some(pipe) = child.stdout.take() {
        let _ = pipe.take(8192).read_to_string(&mut stdout);
    }
    if let Some(pipe) = child.stderr.take() {
        let _ = pipe.take(8192).read_to_string(&mut stderr);
    }
    if !status.success() {
        return Err(format!(
            "Worker workspace: `lsattr -pd {}` failed: {}",
            path.display(),
            stderr.trim()
        ));
    }
    parse_lsattr(&stdout, path)
}

/// The project ID and PROJINHERIT of `path` must be the inventory's.
fn verify_project(path: &Path, slot: &Slot, what: &str) -> Result<(), String> {
    let (project, inherit) = project_of(path)?;
    if project != slot.project || !inherit {
        return Err(format!(
            "Worker workspace: {what} {} has project ID {project} (PROJINHERIT {inherit}); \
             slot {:?} requires project {} with PROJINHERIT",
            path.display(),
            slot.name,
            slot.project
        ));
    }
    Ok(())
}

struct Totals {
    bytes: u64,
    inodes: u64,
}

fn totals(path: &Path) -> Result<Totals, String> {
    let stat = rustix::fs::statvfs(path)
        .map_err(|errno| format!("Worker workspace: statvfs {}: {errno}", path.display()))?;
    Ok(Totals {
        bytes: stat.f_blocks.saturating_mul(stat.f_frsize),
        inodes: stat.f_files,
    })
}

/// The scoped `statvfs` totals of a slot or child against the inventory, and
/// strictly below the unscoped root's. `None`: exact.
pub fn scope_mismatch(scoped: (u64, u64), root: (u64, u64), slot: &Slot) -> Option<String> {
    if scoped != (slot.bytes, slot.inodes) {
        return Some(format!(
            "statvfs reports {} bytes / {} inodes, inventory slot {:?} says {} / {}",
            scoped.0, scoped.1, slot.name, slot.bytes, slot.inodes
        ));
    }
    if scoped.0 >= root.0 || scoped.1 >= root.1 {
        return Some(format!(
            "the limit is not below the unscoped root's totals ({} bytes / {} inodes): the \
             project limit is not what statvfs reports",
            root.0, root.1
        ));
    }
    None
}

fn verify_scope(path: &Path, root: &Totals, slot: &Slot, what: &str) -> Result<(), String> {
    let scoped = totals(path)?;
    match scope_mismatch(
        (scoped.bytes, scoped.inodes),
        (root.bytes, root.inodes),
        slot,
    ) {
        None => Ok(()),
        Some(why) => Err(format!(
            "Worker workspace: {what} {}: {why}",
            path.display()
        )),
    }
}

/// Every directory from `/` to `canonical` must be a real directory owned by
/// root or this user and not group/other writable (a sticky directory is
/// allowed: only an entry's owner may rename or unlink in it). Otherwise
/// another account could swap an ancestor after admission while the slot lock
/// still protects the old slot, and the container runtime would bind a
/// replaced pathname.
pub(super) fn verify_stable_ancestors(canonical: &Path) -> Result<(), String> {
    let me = rustix::process::geteuid().as_raw();
    for ancestor in canonical.ancestors() {
        let metadata = std::fs::symlink_metadata(ancestor)
            .map_err(|error| format!("Worker workspace: stat {}: {error}", ancestor.display()))?;
        let mode = metadata.permissions().mode();
        let replaceable = !metadata.is_dir()
            || (metadata.uid() != 0 && metadata.uid() != me)
            || (mode & 0o022 != 0 && mode & 0o1000 == 0);
        if replaceable {
            return Err(format!(
                "Worker workspace: ancestor {} of the workspaces root is replaceable (must be a \
                 real directory owned by root or the daemon user, not group/other writable \
                 unless sticky)",
                ancestor.display()
            ));
        }
    }
    Ok(())
}

/// The admitted child, reached by its canonical pathname (the one handed to
/// the container runtime), must still be the directory under the locked slot:
/// the held slot descriptor and the child's parent are the same inode.
fn verify_bound_to_lock(
    canonical_root: &Path,
    slot: &str,
    child: &Path,
    lock: &super::SlotLock,
) -> Result<(), String> {
    let held = rustix::fs::fstat(&lock.0)
        .map_err(|errno| format!("Worker workspace: stat locked slot {slot}: {errno}"))?;
    let via_canonical = canonical_root.join(SLOTS_DIR).join(slot);
    let named = rustix::fs::lstat(&via_canonical).map_err(|errno| {
        format!(
            "Worker workspace: stat {}: {errno}",
            via_canonical.display()
        )
    })?;
    let child_named = std::fs::canonicalize(child)
        .map_err(|error| format!("Worker workspace: resolve {}: {error}", child.display()))?;
    if (held.st_dev, held.st_ino) != (named.st_dev, named.st_ino)
        || child_named.parent() != Some(via_canonical.as_path())
    {
        return Err(format!(
            "Worker workspace: slot {slot} no longer resolves to the locked directory"
        ));
    }
    Ok(())
}

/// Create the one fresh workspace of a run in a free, verified quota slot.
/// The returned guard holds the slot's exclusive `flock` until dropped: keep
/// it for the whole Worker run so a concurrent purge skips the live slot.
/// Every refusal names its prerequisite and leaves no new directory.
pub fn create_capped_in(
    root: &Path,
    container_name: &str,
    limit: u64,
) -> Result<(PathBuf, super::SlotLock), String> {
    match std::fs::symlink_metadata(root) {
        Ok(_) => {}
        Err(error) => {
            return Err(format!(
                "Worker workspace: root {} is not provisioned ({error}); the host must create \
                 the quota root, inventory and slots (D-26.4-01 A)",
                root.display()
            ))
        }
    }
    super::ensure_workspaces_root(root)?;
    let canonical = std::fs::canonicalize(root)
        .map_err(|error| format!("Worker workspace: resolve {}: {error}", root.display()))?;
    verify_stable_ancestors(&canonical)?;
    // Every later operation (inventory, slot lock, child creation, chmod,
    // rollback) names the verified canonical root, never the original
    // pathname an ancestor swap could redirect.
    let root = canonical.as_path();
    let mountinfo = std::fs::read_to_string("/proc/self/mountinfo")
        .map_err(|error| format!("Worker workspace: read /proc/self/mountinfo: {error}"))?;
    mount_enforces_project_quota(&mountinfo, &canonical)?;
    let slots = read_inventory(root)?;
    let candidates: Vec<&Slot> = slots.iter().filter(|slot| slot.bytes == limit).collect();
    if candidates.is_empty() {
        let offered: Vec<u64> = slots.iter().map(|slot| slot.bytes).collect();
        return Err(format!(
            "Worker workspace: {WORKSPACE_LIMIT_ENV}={limit} matches no inventory slot \
             (slot byte limits: {offered:?})"
        ));
    }
    let root_totals = totals(root)?;
    let available = super::available_bytes(root).map_err(|error| {
        format!(
            "Worker workspace: free space of {}: {error}",
            root.display()
        )
    })?;
    if available < limit.saturating_add(HEADROOM_RESERVE_BYTES) {
        return Err(format!(
            "Worker workspace: insufficient headroom on {}: {available} bytes available, \
             need the {limit}-byte limit plus {HEADROOM_RESERVE_BYTES}",
            root.display()
        ));
    }
    let root_metadata = std::fs::symlink_metadata(root)
        .map_err(|error| format!("Worker workspace: stat {}: {error}", root.display()))?;
    let slots_dir = root.join(SLOTS_DIR);
    let slots_metadata = std::fs::symlink_metadata(&slots_dir)
        .map_err(|error| format!("Worker workspace: stat {}: {error}", slots_dir.display()))?;
    if !slots_metadata.is_dir()
        || slots_metadata.uid() != root_metadata.uid()
        || slots_metadata.dev() != root_metadata.dev()
        || slots_metadata.permissions().mode() & 0o022 != 0
    {
        return Err(format!(
            "Worker workspace: {} must be a daemon-owned directory on the root's filesystem, \
             not group/other writable",
            slots_dir.display()
        ));
    }
    let mut taken = Vec::new();
    for slot in candidates {
        let slot_dir = slots_dir.join(&slot.name);
        let lock = match super::lock_slot(&slot_dir, root_metadata.dev()) {
            Ok(Some(lock)) => lock,
            Ok(None) => {
                taken.push(format!("{} (locked)", slot.name));
                continue;
            }
            Err(error) => {
                return Err(format!(
                    "Worker workspace: slot {:?} at {} is not usable: {error}",
                    slot.name,
                    slot_dir.display()
                ))
            }
        };
        // `lock` holds the exclusive flock; it leaves with the returned guard.
        let metadata = rustix::fs::fstat(&lock.0)
            .map_err(|errno| format!("Worker workspace: stat {}: {errno}", slot_dir.display()))?;
        if metadata.st_uid != root_metadata.uid() || metadata.st_mode & 0o022 != 0 {
            return Err(format!(
                "Worker workspace: slot {} must be daemon-owned on the root's filesystem, \
                 not group/other writable",
                slot_dir.display()
            ));
        }
        let occupied = std::fs::read_dir(&slot_dir)
            .map_err(|error| format!("Worker workspace: list {}: {error}", slot_dir.display()))?
            .next()
            .is_some();
        if occupied {
            taken.push(format!("{} (occupied)", slot.name));
            continue;
        }
        verify_project(&slot_dir, slot, "slot")?;
        verify_scope(&slot_dir, &root_totals, slot, "slot")?;
        let child = slot_dir.join(container_name);
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(false);
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o755);
        builder
            .create(&child)
            .map_err(|error| format!("Worker workspace: create {}: {error}", child.display()))?;
        let verified = std::fs::set_permissions(&child, std::fs::Permissions::from_mode(0o755))
            .map_err(|error| format!("Worker workspace: chmod {}: {error}", child.display()))
            .and_then(|()| verify_project(&child, slot, "workspace"))
            .and_then(|()| verify_scope(&child, &root_totals, slot, "workspace"))
            .and_then(|()| verify_bound_to_lock(&canonical, &slot.name, &child, &lock));
        if let Err(error) = verified {
            return Err(rollback_fresh_child(&child, error));
        }
        // The pathname handed to the container runtime is the canonical one,
        // under ancestors only the daemon or root can replace.
        return Ok((
            canonical
                .join(SLOTS_DIR)
                .join(&slot.name)
                .join(container_name),
            lock,
        ));
    }
    Err(format!(
        "Worker workspace: no free quota slot with a {limit}-byte limit; occupied: [{}] \
         (a slot frees only when `maos purge` empties it)",
        taken.join(", ")
    ))
}

/// Removes the empty, freshly created `child` (freeing the slot again) and returns `error`
/// unchanged; if the removal fails, the diagnostic also says the child may remain.
fn rollback_fresh_child(child: &Path, error: String) -> String {
    match std::fs::remove_dir(child) {
        Ok(()) => error,
        Err(remove_error) => format!(
            "{error}; additionally, rollback could not remove {} and the fresh workspace \
             directory may remain: {remove_error}",
            child.display()
        ),
    }
}

#[cfg(test)]
mod rollback_tests {
    use super::rollback_fresh_child;

    #[test]
    fn successful_rollback_keeps_the_original_error() {
        let parent = tempfile::tempdir().unwrap();
        let child = parent.path().join("workspace");
        std::fs::create_dir(&child).unwrap();
        let message = rollback_fresh_child(&child, "validation failed".to_owned());
        assert_eq!(message, "validation failed");
        assert!(!child.exists());
    }

    #[test]
    fn failed_rollback_reports_the_remaining_child() {
        let parent = tempfile::tempdir().unwrap();
        let child = parent.path().join("workspace");
        std::fs::create_dir(&child).unwrap();
        std::fs::write(child.join("stray"), b"x").unwrap();
        let message = rollback_fresh_child(&child, "validation failed".to_owned());
        assert!(message.starts_with("validation failed; "), "{message}");
        assert!(message.contains(&child.display().to_string()), "{message}");
        assert!(message.contains("may remain"), "{message}");
        assert!(child.join("stray").exists());
    }
}

/// Story 26.4 — the admission DECISIONS that make the per-run cap real, driven
/// in-process with text and a throwaway temp dir: no mount, no quota
/// administration, no write past any limit. Each test names the plant (a
/// one-line mutation of the decision under test) that turns it red; the plants
/// are in the plan's "planted-red equivalent" section. They prove the
/// decision fails closed. They do NOT prove that the kernel refuses a write
/// past the limit; the signed-T3 `workspace_hard_limit_preserves_audit`
/// witness owns that.
#[cfg(test)]
mod decision_tests {
    use super::{
        create_capped_in, mount_enforces_project_quota, parse_inventory, parse_limit, parse_lsattr,
        scope_mismatch, Slot, WORKSPACE_LIMIT_ENV,
    };
    use std::ffi::OsStr;
    use std::path::Path;

    const MIB: u64 = 1 << 20;

    fn slot(bytes: u64, inodes: u64) -> Slot {
        Slot {
            name: "s1".to_owned(),
            project: 1001,
            bytes,
            inodes,
        }
    }

    /// PLANT: `scope_mismatch` returns `None` unconditionally. Red: the three
    /// refusal assertions below.
    #[test]
    fn an_unscoped_or_mismatched_directory_is_never_accepted_as_the_cap() {
        let gib = 1u64 << 30;
        // The correct slot: exactly the inventory, strictly below the root's.
        assert_eq!(scope_mismatch((MIB, 64), (gib, 1000), &slot(MIB, 64)), None);
        // A directory outside every project reports the filesystem's totals
        // (equal to the root's): equal-to-inventory is still not a cap.
        let uncapped = scope_mismatch((gib, 1000), (gib, 1000), &slot(gib, 1000))
            .expect("an unscoped directory is refused");
        assert!(uncapped.contains("not below"), "{uncapped}");
        // Bytes differ from the inventory (a changed limit).
        let bytes = scope_mismatch((2 * MIB, 64), (gib, 1000), &slot(MIB, 64))
            .expect("a changed byte limit is refused");
        assert!(bytes.contains("inventory"), "{bytes}");
        // Inodes differ from the inventory.
        assert!(scope_mismatch((MIB, 65), (gib, 1000), &slot(MIB, 64)).is_some());
        // PLANT (`||` -> `&&` or the inode comparison dropped): bytes below
        // the root but inodes equal to it is still an unscoped inode budget.
        assert!(
            scope_mismatch((MIB, 1000), (gib, 1000), &slot(MIB, 1000)).is_some(),
            "an inode budget equal to the filesystem's is not a cap"
        );
        // PLANT (the byte arm `scoped.0 >= root.0 ||` deleted, or its `>=`
        // made `>`): a project with an inode limit and no block limit reads
        // the filesystem's byte total with a real inode limit. Equal bytes
        // to the root's is not a cap even when the inodes are.
        assert!(
            scope_mismatch((gib, 64), (gib, 1000), &slot(gib, 64)).is_some(),
            "a byte total equal to the filesystem's is not a cap"
        );
    }

    const XFS_PRJQUOTA: &str = "36 1 8:1 / / rw,relatime shared:1 - xfs /dev/vda1 rw,prjquota\n";

    /// PLANT: accept `pqnoenforce`, accept a non-XFS type, or take the
    /// shallowest instead of the deepest enclosing mount. Red: the matching
    /// assertion below.
    #[test]
    fn only_an_enforcing_xfs_project_quota_mount_is_accepted() {
        let path = Path::new("/pool/root");
        assert_eq!(mount_enforces_project_quota(XFS_PRJQUOTA, path), Ok(()));
        let refused = |mountinfo: &str| {
            mount_enforces_project_quota(mountinfo, path).expect_err("must refuse")
        };
        // Accounting only: counts but does not enforce.
        assert!(
            refused("36 1 8:1 / / rw - xfs /dev/vda1 rw,prjquota,pqnoenforce\n")
                .contains("does not enforce")
        );
        // XFS without project quota.
        assert!(
            refused("36 1 8:1 / / rw - xfs /dev/vda1 rw,noquota\n").contains("does not enforce")
        );
        // Another filesystem type, even with a quota-looking option.
        assert!(refused("36 1 8:1 / / rw - ext4 /dev/vda1 rw,prjquota\n").contains("needs XFS"));
        // The deepest enclosing mount decides: an enforcing XFS root does not
        // vouch for a plain tmpfs mounted over the pool.
        let nested = format!("{XFS_PRJQUOTA}40 36 0:30 / /pool rw - tmpfs tmpfs rw\n");
        assert!(refused(&nested).contains("needs XFS"));
        // No mount encloses the path: unknown is a refusal, never acceptance.
        assert!(mount_enforces_project_quota("", path)
            .expect_err("empty mountinfo")
            .contains("no mount found"));
    }

    /// PLANT: default an unset limit (e.g. `unwrap_or("1048576")`), accept
    /// `0`, or accept a suffixed / signed / overflowing value. Red: the loop.
    #[test]
    fn the_limit_is_explicit_decimal_and_positive_with_no_default() {
        assert_eq!(parse_limit(Some(OsStr::new("1048576"))), Ok(MIB));
        for bad in [
            None,
            Some(""),
            Some("0"),
            Some("+5"),
            Some("-1"),
            Some("1k"),
            Some("1 "),
            Some("18446744073709551616"),
        ] {
            let error = parse_limit(bad.map(OsStr::new)).expect_err("must refuse");
            assert!(error.contains(WORKSPACE_LIMIT_ENV), "{bad:?}: {error}");
        }
    }

    /// PLANT: skip the duplicate check, accept a zero byte/inode value, or
    /// accept an empty inventory. Red: the matching refusal below.
    #[test]
    fn a_malformed_or_ambiguous_inventory_is_refused_not_skipped() {
        let header = "maos-worker-workspace-quota v1\n";
        let ok = format!(
            "{header}# comment\nslot a project=1001 bytes=1048576 inodes=64\n\
             slot b project=1002 bytes=1048576 inodes=64\n"
        );
        assert_eq!(parse_inventory(&ok).expect("valid inventory").len(), 2);
        for (what, text) in [
            ("no header", "slot a project=1 bytes=1048576 inodes=64\n".to_owned()),
            ("no slots", header.to_owned()),
            (
                "duplicate project",
                format!("{header}slot a project=1 bytes=4096 inodes=8\nslot b project=1 bytes=4096 inodes=8\n"),
            ),
            (
                "duplicate name",
                format!("{header}slot a project=1 bytes=4096 inodes=8\nslot a project=2 bytes=4096 inodes=8\n"),
            ),
            ("zero bytes", format!("{header}slot a project=1 bytes=0 inodes=8\n")),
            ("zero inodes", format!("{header}slot a project=1 bytes=4096 inodes=0\n")),
            ("zero project", format!("{header}slot a project=0 bytes=4096 inodes=8\n")),
            ("trailing field", format!("{header}slot a project=1 bytes=4096 inodes=8 soft=0\n")),
            ("unknown directive", format!("{header}pool a project=1 bytes=4096 inodes=8\n")),
        ] {
            assert!(parse_inventory(&text).is_err(), "{what}: must be refused");
        }
    }

    /// A throwaway `0700` directory on a mount that cannot enforce project
    /// quota: the default temp dir, else `/dev/shm`. Panics when neither
    /// qualifies, so the test never goes green without exercising its premise.
    fn non_enforcing_pool() -> (tempfile::TempDir, std::path::PathBuf) {
        let mountinfo = std::fs::read_to_string("/proc/self/mountinfo").unwrap();
        let mut candidates = vec![tempfile::tempdir().unwrap()];
        if Path::new("/dev/shm").is_dir() {
            candidates.push(tempfile::tempdir_in("/dev/shm").unwrap());
        }
        for parent in candidates {
            let root = parent.path().join("pool");
            std::fs::create_dir(&root).unwrap();
            std::fs::set_permissions(&root, std::os::unix::fs::PermissionsExt::from_mode(0o700))
                .unwrap();
            let canonical = std::fs::canonicalize(&root).unwrap();
            if mount_enforces_project_quota(&mountinfo, &canonical).is_err() {
                return (parent, root);
            }
        }
        panic!(
            "no directory on a non-enforcing mount is available (temp dir and /dev/shm are both \
             enforcing XFS project-quota mounts); this vector cannot run here"
        );
    }

    /// PLANT: delete the `mount_enforces_project_quota` call in
    /// `create_capped_in` (or reorder it after directory creation). The
    /// refusal then comes from a later prerequisite with a different message
    /// (or, worse, a directory is created), and the message assertion fails.
    /// The directory is a throwaway `0700` directory. (The "created nothing"
    /// assertion alone cannot kill that plant: the next step, reading the
    /// missing inventory, also refuses before creating anything.)
    #[test]
    fn a_root_on_a_mount_that_cannot_enforce_is_refused_before_anything_is_created() {
        let (_parent, root) = non_enforcing_pool();
        let error = create_capped_in(&root, "w-1", MIB).expect_err("unsupported substrate");
        assert!(
            error.contains("needs XFS")
                || error.contains("does not enforce project quota")
                || error.contains("no mount found"),
            "the refusal names the mount prerequisite, not a later one: {error}"
        );
        assert_eq!(
            std::fs::read_dir(&root).unwrap().count(),
            0,
            "the refusal created no slot, directory or inventory"
        );
    }

    /// PLANT: `parse_lsattr` returns `inherit = true` unconditionally
    /// (`flags.contains('P')` replaced by `true`), skips the path match, or
    /// accepts a non-numeric project. Red: the matching assertion.
    #[test]
    fn lsattr_output_must_name_the_path_a_numeric_project_and_the_inherit_flag() {
        let path = Path::new("/pool/slots/s1");
        assert_eq!(
            parse_lsattr("1001 --------------P----- /pool/slots/s1\n", path),
            Ok((1001, true))
        );
        // No inherit flag: a child created later would escape the project.
        assert_eq!(
            parse_lsattr("1001 ---------------------- /pool/slots/s1\n", path),
            Ok((1001, false))
        );
        // Output for a different path, a non-numeric project, and garbage.
        assert!(parse_lsattr("1001 --------------P----- /pool/slots/other\n", path).is_err());
        assert!(parse_lsattr("abc --------------P----- /pool/slots/s1\n", path).is_err());
        assert!(parse_lsattr("", path).is_err());
    }

    /// PLANT: create the missing root instead of refusing (`create_dir_all`
    /// before the existence check). Red: the root must not appear.
    #[test]
    fn a_missing_root_is_refused_and_not_created() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("absent");
        let error = create_capped_in(&root, "w-1", MIB).expect_err("missing root");
        assert!(error.contains("not provisioned"), "{error}");
        assert!(!root.exists(), "no uncapped fallback root was created");
    }
}

#[cfg(test)]
mod round1_tests {
    use super::{create_capped_in, parse_inventory, parse_limit, verify_stable_ancestors};
    use std::ffi::OsStr;
    use std::os::unix::fs::PermissionsExt as _;

    const SECRET: &str = "hunter2-credential";

    fn mode(path: &std::path::Path, bits: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(bits)).unwrap();
    }

    /// PLANT: delete the `verify_stable_ancestors` call (or its group/other
    /// write test). Red: the admission refuses later, with another message.
    #[test]
    fn a_root_under_a_replaceable_ancestor_is_refused_at_admission() {
        let parent = tempfile::tempdir().unwrap();
        let loose = parent.path().join("loose");
        let root = loose.join("pool");
        std::fs::create_dir_all(&root).unwrap();
        mode(&root, 0o700);
        mode(&loose, 0o777);
        let error = create_capped_in(&root, "w-1", 1 << 20).expect_err("replaceable ancestor");
        assert!(error.contains("replaceable"), "{error}");
        assert!(error.contains(&loose.display().to_string()), "{error}");
        // A sticky group/other-writable ancestor (like /tmp) is acceptable;
        // a plain 0755 one too.
        mode(&loose, 0o1777);
        assert_eq!(
            verify_stable_ancestors(&std::fs::canonicalize(&root).unwrap()),
            Ok(())
        );
        mode(&loose, 0o755);
        assert_eq!(
            verify_stable_ancestors(&std::fs::canonicalize(&root).unwrap()),
            Ok(())
        );
    }

    /// PLANT: put `{raw:?}` / `{line:?}` back into the refusal text. Red: the
    /// secret reaches the message.
    #[test]
    fn refusals_report_field_line_and_rule_never_the_value() {
        let limit = parse_limit(Some(OsStr::new(SECRET))).expect_err("not a number");
        assert!(!limit.contains(SECRET), "{limit}");
        let header = "maos-worker-workspace-quota v1\n";
        for body in [
            format!("slot a project={SECRET} bytes=4096 inodes=8\n"),
            format!("slot a project=1 bytes=4096 inodes=8 {SECRET}\n"),
            format!("{SECRET} a project=1 bytes=4096 inodes=8\n"),
            format!("slot {SECRET}-{SECRET}-{SECRET}-{SECRET}-{SECRET}-{SECRET}-{SECRET}-{SECRET} project=1 bytes=4096 inodes=8\n"),
        ] {
            let error = parse_inventory(&format!("# c\n{header}\n{body}")).expect_err("malformed");
            assert!(!error.contains(SECRET), "{error}");
            assert!(error.contains("line 4"), "{error}");
        }
    }
}

#[cfg(test)]
mod mount_under_tests {
    use super::mount_point_strictly_under;
    use std::path::Path;

    /// PLANT: return `false` unconditionally, or drop the `!= path` guard
    /// (then the tree's own mount would block every purge).
    #[test]
    fn only_mounts_strictly_below_the_tree_count() {
        let table = "36 1 8:1 / / rw - xfs /dev/vda1 rw\n\
                     41 36 8:1 /ws /pool/slots/s1/maos-a-1/bound rw - xfs /dev/vda1 rw\n\
                     42 36 8:1 /x /pool/slots/s1/maos-a-1/with\\040space rw - xfs /dev/vda1 rw\n\
                     43 36 8:1 /y /pool/slots/s1/maos-a-10 rw - xfs /dev/vda1 rw\n";
        assert!(mount_point_strictly_under(
            table,
            Path::new("/pool/slots/s1/maos-a-1")
        ));
        assert!(mount_point_strictly_under(table, Path::new("/pool")));
        // A sibling that merely shares a name prefix, and the mount point
        // itself, are not "under".
        assert!(!mount_point_strictly_under(
            table,
            Path::new("/pool/slots/s1/maos-a-10")
        ));
        assert!(!mount_point_strictly_under(
            table,
            Path::new("/pool/slots/s1/maos-a-1/bound")
        ));
        assert!(!mount_point_strictly_under("", Path::new("/pool")));
    }
}
