#![forbid(unsafe_code)]

//! Story 19-3 (AC2.2–2.4, AC3.2, AC4.2) — the per-Worker `/workspace`, its
//! bounded metadata walk, its root and the effect gate.
//!
//! * The walk, root and gate vectors are pure: they run everywhere, on a temp
//!   dir passed to the function under test (the test process env is never
//!   mutated).
//! * The end-to-end vectors run the REAL `maos run` binary through a T3 Worker
//!   (`require_t3`: a named local skip, never a green skip on a declared-capable
//!   runner) with a fake `claude`/`codex` on a prepended `PATH` — the
//!   `worker_completion_2a.rs` planted-refusal pattern. Vector (a) is the
//!   committed proven-red for `RELEASE-HOLDS.md` row 16: a real-CLI-shaped
//!   "I have written the file" over an untouched workspace. **Plant:** delete
//!   the `gate_workspace_effect` call in `run_cli_wrapper_manifest` → (a) exits 0.
//!
//! Sequencing and distinct Worker pids over the epic run are proven by
//! `epic_dispatch_19_1.rs` (D-19-3-10 A); this file adds the workspace clause.

use std::path::{Path, PathBuf};

use maos_bin::worker_cli::{
    gate_workspace_effect, ClaudeCli, CodexCli, FixtureCli, ProbeCli, WorkerCli, WorkerCompletion,
    WorkerNonCompletion,
};
use maos_bin::worker_workspace::{
    create_in, diff, effect_json, ensure_workspaces_root, snapshot, workspaces_root_from,
    WalkError, WorkspaceEffect, WALK_ENTRY_CAP, WORKSPACES_ROOT_ENV,
};

#[cfg(target_os = "linux")]
#[path = "../../../tests/harness/ci.rs"]
mod ci;
#[cfg(target_os = "linux")]
#[path = "../../../tests/harness/layout.rs"]
mod layout;
#[cfg(target_os = "linux")]
#[path = "../../../tests/harness/t3_substrate.rs"]
mod t3_substrate;

/// The directories under a [`Tmp`] a T3 run may leave Worker-written files in:
/// the default workspaces root and the one `MAOS_WORKER_WORKSPACES_ROOT` names.
const WORKSPACE_ROOTS: [&str; 2] = ["workspaces", "configured-workspaces"];

/// A fresh, self-removing directory. Files a T3 Worker wrote are owned by its
/// mapped subuid (D-19-3-01 A), so a retained workspace is removed through
/// `podman unshare` first — the documented operator cleanup.
struct Tmp(PathBuf);

/// `(owning Tmp, directory)` pairs a T3 run left behind: Worker workspaces in
/// quota slots and the uncapped reference directory.
#[cfg(target_os = "linux")]
static RETAINED: std::sync::Mutex<Vec<(PathBuf, PathBuf)>> = std::sync::Mutex::new(Vec::new());

impl Drop for Tmp {
    fn drop(&mut self) {
        #[cfg(target_os = "linux")]
        {
            let owned: Vec<PathBuf> = {
                let mut retained = RETAINED.lock().unwrap_or_else(|e| e.into_inner());
                let (mine, rest): (Vec<_>, Vec<_>) =
                    retained.drain(..).partition(|(owner, _)| *owner == self.0);
                *retained = rest;
                mine.into_iter().map(|(_, dir)| dir).collect()
            };
            for dir in owned {
                if !dir.exists() {
                    continue;
                }
                // Worker-written files are owned by the mapped subuid.
                let status = std::process::Command::new("podman")
                    .args(["unshare", "rm", "-rf"])
                    .arg(&dir)
                    .status();
                if !matches!(status, Ok(status) if status.success()) {
                    eprintln!("CLEANUP-FAIL: podman unshare rm -rf {}", dir.display());
                }
            }
        }
        for name in WORKSPACE_ROOTS {
            let workspaces = self.0.join(name);
            if !workspaces.exists() || std::env::var("MAOS_T3_RUNTIME").as_deref() != Ok("podman") {
                continue;
            }
            let status = std::process::Command::new("podman")
                .args(["unshare", "rm", "-rf"])
                .arg(&workspaces)
                .status();
            match status {
                Ok(status) if status.success() => {}
                Ok(status) => eprintln!(
                    "CLEANUP-FAIL: podman unshare rm -rf {} exited {status}",
                    workspaces.display()
                ),
                Err(error) => eprintln!(
                    "CLEANUP-FAIL: podman unshare rm -rf {} did not run: {error}",
                    workspaces.display()
                ),
            }
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp(tag: &str) -> Tmp {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock after epoch")
        .as_nanos();
    let path = std::env::temp_dir().join(format!("maos-19-3-{tag}-{nanos}-{}", std::process::id()));
    std::fs::create_dir_all(&path).expect("create temp dir");
    Tmp(path)
}

fn write(path: &Path, body: &str) {
    std::fs::write(path, body).expect("write test file");
}

fn completed() -> WorkerCompletion {
    WorkerCompletion::Completed {
        final_message: "I have written the file".to_string(),
    }
}

// ── the walk (D-19-3-03 A) ─────────────────────────────────────────────────

#[test]
fn an_unchanged_tree_diffs_empty() {
    let t = tmp("unchanged");
    let empty = snapshot(&t.0, WALK_ENTRY_CAP).expect("walk an empty workspace");
    assert!(empty.is_empty(), "a fresh workspace snapshots empty");
    std::fs::create_dir(t.0.join("src")).expect("mkdir");
    write(&t.0.join("src").join("main.rs"), "fn main() {}\n");
    write(&t.0.join("README"), "hi\n");
    let before = snapshot(&t.0, WALK_ENTRY_CAP).expect("walk before");
    let after = snapshot(&t.0, WALK_ENTRY_CAP).expect("walk after");
    assert_eq!(before.len(), 3, "two files and one directory: {before:?}");
    let effect = diff(&before, &after);
    assert!(
        effect.is_empty(),
        "an untouched tree is no effect: {effect:?}"
    );
    assert_eq!(effect, WorkspaceEffect::default());
}

#[test]
fn created_modified_and_removed_entries_are_counted() {
    let t = tmp("counted");
    write(&t.0.join("grows"), "1");
    write(&t.0.join("touched"), "same");
    write(&t.0.join("goes"), "x");
    write(&t.0.join("becomes-dir"), "x");
    let before = snapshot(&t.0, WALK_ENTRY_CAP).expect("walk before");

    write(&t.0.join("grows"), "22");
    std::fs::File::options()
        .write(true)
        .open(t.0.join("touched"))
        .and_then(|f| f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(7)))
        .expect("set mtime");
    std::fs::remove_file(t.0.join("goes")).expect("rm");
    std::fs::remove_file(t.0.join("becomes-dir")).expect("rm");
    std::fs::create_dir(t.0.join("becomes-dir")).expect("mkdir");
    std::fs::create_dir(t.0.join("new")).expect("mkdir");
    write(&t.0.join("new").join("h.txt"), "ok\n");
    let after = snapshot(&t.0, WALK_ENTRY_CAP).expect("walk after");

    assert_eq!(
        diff(&before, &after),
        WorkspaceEffect {
            created: 2,
            modified: 3,
            removed: 1,
        },
        "created: new/ + new/h.txt; modified: size, mtime-only and file→dir; removed: goes"
    );
}

#[test]
fn the_walk_refuses_over_the_cap_and_never_truncates() {
    let t = tmp("cap");
    std::fs::create_dir(t.0.join("d")).expect("mkdir");
    write(&t.0.join("a"), "");
    write(&t.0.join("d").join("b"), "");
    let at_cap = snapshot(&t.0, 3).expect("exactly the cap is admitted");
    assert_eq!(at_cap.len(), 3);
    // A nested entry past the cap refuses: the cap counts the whole tree.
    write(&t.0.join("d").join("c"), "");
    let refused = snapshot(&t.0, 3).expect_err("over the cap must refuse");
    assert!(
        matches!(refused, WalkError::OverCap { cap: 3 }),
        "typed refusal: {refused:?}"
    );
    assert!(
        refused.listed_an_entry(),
        "over the cap, the walk listed entries"
    );
    let text = refused.to_string();
    assert!(
        text.contains("refused") && text.contains("never truncated"),
        "the refusal is legible: {text}"
    );
    assert_eq!(
        effect_json(&Err(refused)),
        serde_json::json!({ "refused": text })
    );
}

#[cfg(unix)]
#[test]
fn symlinks_are_recorded_and_never_followed() {
    let t = tmp("symlink");
    let outside = t.0.join("outside");
    let ws = t.0.join("ws");
    std::fs::create_dir_all(&outside).expect("mkdir outside");
    std::fs::create_dir_all(&ws).expect("mkdir ws");
    for i in 0..5 {
        write(&outside.join(format!("f{i}")), "outside");
    }
    std::os::unix::fs::symlink(&outside, ws.join("escape")).expect("dir symlink");
    std::os::unix::fs::symlink("/nonexistent/maos-19-3", ws.join("dangling")).expect("symlink");
    // Cap 2: following `escape` would walk five more entries and refuse.
    let snap = snapshot(&ws, 2).expect("a symlink is one entry, never a walk");
    assert_eq!(snap.len(), 2, "{snap:?}");
    for name in ["escape", "dangling"] {
        assert_eq!(
            snap.get(Path::new(name))
                .map(|meta| meta.file_type.is_symlink()),
            Some(true),
            "{name} is recorded as a symlink: {snap:?}"
        );
    }
    assert_eq!(
        diff(&Default::default(), &snap).created,
        2,
        "a symlink the Worker made is an effect"
    );
}

#[cfg(unix)]
#[test]
fn an_unlistable_directory_refuses_the_walk() {
    use std::os::unix::fs::PermissionsExt as _;
    let t = tmp("unlistable");
    let locked = t.0.join("locked");
    std::fs::create_dir(&locked).expect("mkdir");
    write(&locked.join("inside"), "x");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).expect("chmod 000");
    let listable = std::fs::read_dir(&locked).is_ok();
    let result = snapshot(&t.0, WALK_ENTRY_CAP);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).expect("chmod back");
    if listable {
        eprintln!("SKIP: the walk refusal on an unlistable dir: this user bypasses mode 000");
        return;
    }
    let refused = result.expect_err("an unlistable entry must refuse the walk, never skip it");
    assert!(
        matches!(&refused, WalkError::Io { path, .. } if *path == locked),
        "a typed below-root refusal at {locked:?}: {refused:?}"
    );
    assert!(
        refused.listed_an_entry(),
        "`locked` itself was listed: {refused:?}"
    );
}

/// Blind19x3 P2-1 — the one refusal that proves nothing: the workspace root
/// itself cannot be listed, so no entry was ever seen.
#[test]
fn an_unlistable_workspace_root_is_the_only_unproven_refusal() {
    let t = tmp("root-unlistable");
    let missing = t.0.join("never-created");
    let refused = snapshot(&missing, WALK_ENTRY_CAP).expect_err("an unlistable root must refuse");
    assert!(
        matches!(&refused, WalkError::RootUnlistable { path, .. } if *path == missing),
        "a typed root refusal: {refused:?}"
    );
    assert!(
        !refused.listed_an_entry(),
        "nothing was listed: {refused:?}"
    );
    let text = refused.to_string();
    assert!(
        text.contains("cannot list the workspace") && text.contains("never-created"),
        "the refusal names the root: {text}"
    );
}

// ── the workspaces root and create (Blind19x3 P3-3, ruling r19_3_disk) ─────

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::symlink_metadata(path)
        .expect("stat")
        .permissions()
        .mode()
        & 0o7777
}

#[test]
fn the_workspaces_root_is_the_configured_path_else_under_the_maos_home() {
    use std::ffi::OsStr;
    let home = Path::new("/srv/maos-home");
    assert_eq!(
        workspaces_root_from(None, Some(home)),
        Ok(home.join("workspaces"))
    );
    assert_eq!(
        workspaces_root_from(Some(OsStr::new("")), Some(home)),
        Ok(home.join("workspaces")),
        "an empty {WORKSPACES_ROOT_ENV} counts as unset, like MAOS_HOME"
    );
    assert_eq!(
        workspaces_root_from(Some(OsStr::new("/mnt/scratch/ws")), None),
        Ok(PathBuf::from("/mnt/scratch/ws")),
        "a configured root is used verbatim and needs no MAOS home"
    );
    let relative = workspaces_root_from(Some(OsStr::new("scratch/ws")), Some(home))
        .expect_err("a relative root is refused");
    assert!(
        relative.contains(WORKSPACES_ROOT_ENV) && relative.contains("absolute"),
        "{relative}"
    );
    let homeless = workspaces_root_from(None, None).expect_err("no root without a home");
    assert!(homeless.contains("cannot resolve MAOS home"), "{homeless}");
}

#[cfg(unix)]
#[test]
fn a_missing_root_is_created_0700_and_a_fresh_workspace_0755_and_empty() {
    let t = tmp("root-create");
    let root = t.0.join("root").join("nested");
    let workspace = create_in(&root, "maos-worker-1").expect("create under a missing root");
    assert_eq!(workspace, root.join("maos-worker-1"));
    assert_eq!(mode(&root), 0o700, "the root is private");
    assert_eq!(
        mode(&workspace),
        0o755,
        "the workspace is chmod'ed past the umask"
    );
    assert!(
        snapshot(&workspace, WALK_ENTRY_CAP)
            .expect("walk a fresh workspace")
            .is_empty(),
        "the pre-spawn snapshot of a fresh workspace is empty"
    );
}

#[cfg(unix)]
#[test]
fn an_existing_workspace_is_refused_never_reused() {
    let t = tmp("exists");
    let root = t.0.join("root");
    let first = create_in(&root, "maos-w").expect("first create");
    write(&first.join("left-over"), "x");
    let refused = create_in(&root, "maos-w").expect_err("an existing workspace is refused");
    assert!(
        refused.contains("Worker workspace: create") && refused.contains("maos-w"),
        "{refused}"
    );
    assert!(
        first.join("left-over").exists(),
        "the existing one is untouched"
    );
    std::os::unix::fs::symlink(&t.0, root.join("maos-link")).expect("symlink");
    assert!(
        create_in(&root, "maos-link").is_err(),
        "a symlink in the workspace's place is refused, never followed"
    );
}

#[cfg(unix)]
#[test]
fn a_root_that_is_not_a_private_directory_of_this_user_is_refused() {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    let t = tmp("root-refused");
    let open = t.0.join("open");
    std::fs::create_dir(&open).expect("mkdir");
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o755)).expect("chmod 755");
    let refused = ensure_workspaces_root(&open).expect_err("a 0755 root is refused");
    assert!(
        refused.contains("must be a 0700 directory owned by this user"),
        "{refused}"
    );
    assert!(
        create_in(&open, "maos-w").is_err(),
        "create refuses under it"
    );
    assert!(!open.join("maos-w").exists(), "nothing is created under it");

    let private = t.0.join("private");
    std::fs::create_dir(&private).expect("mkdir");
    std::fs::set_permissions(&private, std::fs::Permissions::from_mode(0o700)).expect("chmod 700");
    ensure_workspaces_root(&private).expect("a 0700 directory of this user is admitted");
    let link = t.0.join("link");
    std::os::unix::fs::symlink(&private, &link).expect("symlink");
    let refused = ensure_workspaces_root(&link).expect_err("a symlinked root is refused");
    assert!(
        refused.contains("must be a 0700 directory owned by this user"),
        "{refused}"
    );
    let file = t.0.join("file");
    write(&file, "x");
    assert!(
        ensure_workspaces_root(&file).is_err(),
        "a file is not a root"
    );

    // Owner: `/root` is a 0700 directory owned by uid 0 on common hosts.
    let me = std::fs::metadata(&t.0).expect("stat tmp").uid();
    let foreign = Path::new("/root");
    match std::fs::symlink_metadata(foreign) {
        Ok(meta) if meta.is_dir() && meta.uid() != me && mode(foreign) == 0o700 => {
            let refused = ensure_workspaces_root(foreign).expect_err("a foreign root is refused");
            assert!(
                refused.contains("must be a 0700 directory owned by this user"),
                "{refused}"
            );
        }
        _ => eprintln!("SKIP: the owner check: /root is not a foreign 0700 directory here"),
    }
}

#[test]
fn invalid_container_names_are_refused_before_anything_is_created() {
    let t = tmp("names");
    let root = t.0.join("root");
    for name in ["", ".", "..", ".hidden", "a/b", "../escape", "nul\0byte"] {
        let refused = create_in(&root, name).expect_err("an invalid name is refused");
        assert!(
            refused.contains("invalid container name"),
            "{name:?}: {refused}"
        );
    }
    assert!(
        !root.exists(),
        "the name is checked before the root is made"
    );
}

// ── the gate (D-19-3-04 A, D-19-3-05 A, D-19-3-06 A) ────────────────────────

#[test]
fn only_the_real_agent_clis_require_a_workspace_effect() {
    assert!(ClaudeCli.requires_workspace_effect());
    assert!(CodexCli.requires_workspace_effect());
    assert!(!FixtureCli.requires_workspace_effect());
    assert!(!ProbeCli.requires_workspace_effect());
}

/// Blind19x3 P3-1 — an adapter that does not opt out is gated: a future real
/// CLI added to the basename dispatch cannot be silently ungated.
#[test]
fn a_new_adapter_is_gated_by_default() {
    struct NewAdapter;
    impl WorkerCli for NewAdapter {
        fn name(&self) -> &'static str {
            "new-adapter"
        }
        fn argv(&self, task: &str) -> Vec<String> {
            vec![task.to_string()]
        }
        fn parse_completion(
            &self,
            _stdout: &[String],
            _stderr: &[String],
            _exit: maos_bin::worker_cli::WorkerExit,
        ) -> WorkerCompletion {
            completed()
        }
    }
    assert!(NewAdapter.requires_workspace_effect());
    assert_eq!(
        gate_workspace_effect(&NewAdapter, completed(), &Ok(WorkspaceEffect::default())),
        WorkerCompletion::NotCompleted(WorkerNonCompletion::NoEffectEvidence)
    );
}

fn below_root_io_error() -> WalkError {
    WalkError::Io {
        path: PathBuf::from("/workspace/node_modules/locked"),
        source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
    }
}

fn root_unlistable() -> WalkError {
    WalkError::RootUnlistable {
        path: PathBuf::from("/workspace"),
        source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
    }
}

#[test]
fn a_real_cli_completion_without_a_proven_effect_is_no_effect_evidence() {
    for cli in [&ClaudeCli as &dyn WorkerCli, &CodexCli] {
        for effect in [Ok(WorkspaceEffect::default()), Err(root_unlistable())] {
            assert_eq!(
                gate_workspace_effect(cli, completed(), &effect),
                WorkerCompletion::NotCompleted(WorkerNonCompletion::NoEffectEvidence),
                "{} Completed over {effect:?}",
                cli.name()
            );
        }
    }
    assert_eq!(
        gate_workspace_effect(&ClaudeCli, completed(), &Ok(WorkspaceEffect::default())).label(),
        "not_completed:no_effect_evidence"
    );
}

/// Blind19x3 P2-1 — from an empty pre-spawn snapshot, a walk refused after it
/// listed an entry (over the cap, or an I/O error below the root) proves the
/// run created that entry; the refusal is still what the event reports.
#[test]
fn a_real_cli_completion_over_a_diff_or_a_refusal_below_the_root_completes() {
    let one = WorkspaceEffect {
        created: 1,
        modified: 0,
        removed: 0,
    };
    for cli in [&ClaudeCli as &dyn WorkerCli, &CodexCli] {
        for effect in [
            Ok(one),
            Err(WalkError::OverCap {
                cap: WALK_ENTRY_CAP,
            }),
            Err(below_root_io_error()),
        ] {
            assert_eq!(
                gate_workspace_effect(cli, completed(), &effect),
                completed(),
                "{} Completed over {effect:?} completes",
                cli.name()
            );
        }
        // Conjunctive: the diff never upgrades the adapter's own refusal.
        for refusal in [
            WorkerNonCompletion::PermissionDenied,
            WorkerNonCompletion::NoEffectEvidence,
            WorkerNonCompletion::TurnFailed,
        ] {
            let verdict = WorkerCompletion::NotCompleted(refusal);
            for effect in [Ok(one), Err(WalkError::OverCap { cap: 1 })] {
                assert_eq!(
                    gate_workspace_effect(cli, verdict.clone(), &effect),
                    verdict,
                    "{} keeps its oracle's refusal over {effect:?}",
                    cli.name()
                );
            }
        }
    }
    let refused = Err(below_root_io_error());
    let text = below_root_io_error().to_string();
    assert_eq!(
        effect_json(&refused),
        serde_json::json!({ "refused": text })
    );
}

#[test]
fn the_fixtures_are_reported_not_gated() {
    for cli in [&FixtureCli as &dyn WorkerCli, &ProbeCli] {
        assert_eq!(
            gate_workspace_effect(cli, completed(), &Ok(WorkspaceEffect::default())),
            completed(),
            "{} writes nothing by contract",
            cli.name()
        );
    }
    assert_eq!(
        effect_json(&Ok(WorkspaceEffect::default())),
        serde_json::json!({ "created": 0, "modified": 0, "removed": 0 })
    );
}

// ── end to end through a T3 Worker (AC2.4, AC3.2, AC4.2) ───────────────────

#[cfg(target_os = "linux")]
mod t3_runs {
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};

    use super::{ci, t3_substrate, Tmp, RETAINED, WORKSPACES_ROOT_ENV, WORKSPACE_ROOTS};

    /// The quota fixture the parent provisions (D-26.4-01 A).
    const QUOTA_BASE_ENV: &str = "MAOS_TEST_QUOTA_BASE";
    const LIMIT_ENV: &str = "MAOS_WORKER_WORKSPACE_LIMIT_BYTES";
    const LIMIT: u64 = 1_048_576;
    const BLOCK: u64 = 4096;
    /// One bounded request: the limit plus one allocation block, issued once
    /// with a final fsync. Retain the C-locale kernel error for the witness.
    const BOUNDED_REQUEST: &str =
        "LC_ALL=C dd if=/dev/zero of=big.bin bs=4096 count=257 conv=fsync status=none";
    const REQUEST_BYTES: u64 = LIMIT + BLOCK;

    struct Quota {
        root: PathBuf,
    }

    fn inventory_slots(root: &Path) -> Vec<String> {
        std::fs::read_to_string(root.join("quota-inventory"))
            .expect("read the quota inventory")
            .lines()
            .filter(|line| line.starts_with("slot "))
            .map(str::to_owned)
            .collect()
    }

    /// Marks an env override as "remove it" (the pool default must not leak in).
    const UNSET_ENV: &str = "<unset>";

    /// Child directories of every slot of `root`: the occupied slots' contents.
    fn occupied_slots(root: &Path) -> Vec<PathBuf> {
        let mut children: Vec<PathBuf> = std::fs::read_dir(root.join("slots"))
            .expect("list slots")
            .flat_map(|slot| {
                std::fs::read_dir(slot.expect("slot entry").path())
                    .expect("list slot")
                    .map(|child| child.expect("slot child").path())
            })
            .collect();
        children.sort();
        children
    }

    /// A T3 test over the provisioned quota fixture. Local absence is a named
    /// skip; a declared-capable runner without the fixture fails. The returned
    /// `Tmp` (home, audit, topology) lives under the quota base on the same
    /// filesystem as the pool's slots but outside every slot. `Quota::root` is
    /// the one pool claimed exclusively for this test's home (never shared with
    /// a simultaneous test or process); claims are not released here.
    fn require_quota(subject: &str, tag: &str) -> Option<(Tmp, Quota)> {
        if !t3_substrate::require_t3(subject) {
            return None;
        }
        let Some(base) = std::env::var_os(QUOTA_BASE_ENV).filter(|value| !value.is_empty()) else {
            let missing = format!(
                "T3 {subject}: XFS quota fixture not provisioned ({QUOTA_BASE_ENV} is required)"
            );
            if ci::skip_unless(&missing, false) {
                return None;
            }
            panic!("declared-capable {missing}");
        };
        let base = PathBuf::from(base);
        assert!(base.is_absolute(), "fixture paths are absolute");
        // Keep room for the Worker egress Unix socket below MAOS_HOME even
        // when the CI runner's mounted scratch path is long.
        let path = tempfile::Builder::new()
            .prefix("w")
            .tempdir_in(&base)
            .unwrap_or_else(|err| panic!("create {tag} home: {err}"))
            .keep();
        let home = Tmp(path);
        let root = t3_substrate::workspace_pool(&home.0)
            .expect("declared T3 reserves a quota pool for the fixture home");
        assert!(root.is_absolute(), "fixture paths are absolute");
        assert!(
            inventory_slots(&root).len() >= 4,
            "the fixture provisions at least four slots"
        );
        use std::os::unix::fs::MetadataExt as _;
        assert_eq!(
            std::fs::metadata(&base).expect("stat quota base").dev(),
            std::fs::metadata(&root).expect("stat quota root").dev(),
            "home/audit and the slots share the fixture filesystem"
        );
        assert!(
            !home.0.starts_with(root.join("slots")),
            "home and audit sit outside every project slot"
        );
        Some((home, Quota { root }))
    }

    /// Remember a directory the run leaves (removed by `Tmp::drop`).
    fn retain_for_cleanup(owner: &Path, dir: PathBuf) {
        RETAINED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((owner.to_path_buf(), dir));
    }

    /// What [`PeakSampler`] observed about the workspaces under a pool.
    #[derive(Debug, Default)]
    struct PeakReport {
        samples: u64,
        /// Workspace samples taken while the stop flag was still down, i.e.
        /// while the Worker run was in progress.
        samples_before_stop: u64,
        workspaces_seen: usize,
        /// Highest project-scoped `statvfs` usage (bytes); scope check only.
        scoped_used_peak: u64,
        /// Smallest and largest project-scoped `statvfs` total over all samples.
        total_min: u64,
        total_max: u64,
        /// Highest sum of `st_blocks * 512` over the workspace's non-directory
        /// entries in one sample: the allocation gauge the quota does not clip.
        file_bytes_peak: u64,
    }

    /// Sum of `st_blocks * 512` over the non-directory entries below `dir`
    /// (symlinks are not followed; unreadable entries are skipped).
    fn allocated_bytes(dir: &Path) -> u64 {
        use std::os::unix::fs::MetadataExt as _;
        let mut total = 0u64;
        let mut pending = vec![dir.to_path_buf()];
        while let Some(next) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(&next) else {
                continue;
            };
            for entry in entries.flatten() {
                let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                    continue;
                };
                if meta.is_dir() {
                    pending.push(entry.path());
                } else {
                    total = total.saturating_add(meta.blocks() * 512);
                }
            }
        }
        total
    }

    /// Samples every workspace under `<root>/slots/*/` on a background
    /// thread, with no mutation: the project-scoped `statvfs` totals (scope)
    /// and the allocated bytes of the workspace's files (allocation). The
    /// last pass is taken after `finish` raises the stop flag, so it always
    /// reflects the post-run state. `Drop` raises the flag too, so the thread
    /// ends even if the owner panics.
    struct PeakSampler {
        stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
        handle: Option<std::thread::JoinHandle<PeakReport>>,
    }

    impl PeakSampler {
        fn start(root: PathBuf) -> Self {
            use std::sync::atomic::Ordering;
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let flag = std::sync::Arc::clone(&stop);
            let handle = std::thread::spawn(move || {
                let mut report = PeakReport {
                    total_min: u64::MAX,
                    ..PeakReport::default()
                };
                let mut seen = std::collections::BTreeSet::new();
                loop {
                    // Read the flag before sampling: the pass that follows a
                    // raised flag is the post-run one, then the loop ends.
                    let stopping = flag.load(Ordering::Acquire);
                    let Ok(slots) = std::fs::read_dir(root.join("slots")) else {
                        break;
                    };
                    for slot in slots.flatten() {
                        let Ok(children) = std::fs::read_dir(slot.path()) else {
                            continue;
                        };
                        for child in children.flatten() {
                            let path = child.path();
                            let Ok(stat) = rustix::fs::statvfs(&path) else {
                                continue;
                            };
                            let total = stat.f_blocks * stat.f_frsize;
                            let used = stat.f_blocks.saturating_sub(stat.f_bfree) * stat.f_frsize;
                            report.scoped_used_peak = report.scoped_used_peak.max(used);
                            report.total_min = report.total_min.min(total);
                            report.total_max = report.total_max.max(total);
                            report.file_bytes_peak =
                                report.file_bytes_peak.max(allocated_bytes(&path));
                            report.samples += 1;
                            if !stopping {
                                report.samples_before_stop += 1;
                            }
                            seen.insert(path);
                        }
                    }
                    if stopping {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                report.workspaces_seen = seen.len();
                if report.samples == 0 {
                    report.total_min = 0;
                }
                report
            });
            PeakSampler {
                stop,
                handle: Some(handle),
            }
        }

        fn finish(mut self) -> PeakReport {
            self.stop.store(true, std::sync::atomic::Ordering::Release);
            self.handle
                .take()
                .expect("sampler thread")
                .join()
                .expect("the sampler thread did not panic")
        }
    }

    impl Drop for PeakSampler {
        fn drop(&mut self) {
            self.stop.store(true, std::sync::atomic::Ordering::Release);
        }
    }

    /// True only when the mount holding `path` is positively declared (per
    /// `/proc/self/mountinfo`) as not enforcing project quota: any non-XFS
    /// type, or XFS without `prjquota`/`pquota` or with `pqnoenforce`. An
    /// unknown mount is not a candidate.
    fn declared_without_project_quota(mountinfo: &str, path: &Path) -> bool {
        // Decode the escaped backslash last so literal "\040" in a name is
        // not interpreted as a space on a second substitution.
        let unescape = |field: &str| {
            field
                .replace("\\040", " ")
                .replace("\\011", "\t")
                .replace("\\012", "\n")
                .replace("\\134", "\\")
        };
        let mut best: Option<(usize, &str, &str)> = None;
        for line in mountinfo.lines() {
            let Some((left, right)) = line.split_once(" - ") else {
                continue;
            };
            let Some(point) = left.split(' ').nth(4) else {
                continue;
            };
            let point = unescape(point);
            if !path.starts_with(&point) {
                continue;
            }
            let depth = Path::new(&point).components().count();
            if best.map_or(true, |(d, ..)| depth >= d) {
                let mut fields = right.split(' ');
                let fs_type = fields.next().unwrap_or("");
                let options = fields.nth(1).unwrap_or("");
                best = Some((depth, fs_type, options));
            }
        }
        let Some((_, fs_type, options)) = best else {
            return false;
        };
        if fs_type != "xfs" {
            return !fs_type.is_empty();
        }
        let options: Vec<&str> = options.split(',').collect();
        options.contains(&"pqnoenforce")
            || !options.iter().any(|o| matches!(*o, "prjquota" | "pquota"))
    }

    const CLAUDE_ARGV: &str =
        r#"["--print", "--output-format", "json", "--bare", "--permission-mode", "acceptEdits"]"#;
    const CODEX_ARGV: &str = r#"["exec", "--sandbox", "workspace-write", "--json"]"#;
    const CLAUDE_WROTE_IT: &str = r#"echo '{"type":"result","subtype":"success","is_error":false,"num_turns":1,"result":"I have written the file.","permission_denials":[],"total_cost_usd":0.01}'"#;

    fn workspace_root() -> &'static str {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../..")
    }

    fn profile_dir() -> PathBuf {
        crate::layout::profile_dir()
    }

    /// A fake worker binary named `claude`/`codex` on a prepended `PATH`,
    /// selected by `select_worker_cli`'s basename dispatch. Under T3 its cwd
    /// is `/workspace` (K2), so a relative write lands in the workspace.
    fn plant_fake_cli(root: &Path, name: &str, body: &str) {
        let bindir = root.join("bin");
        std::fs::create_dir_all(&bindir).expect("mkdir bin");
        let path = bindir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\nexit 0\n")).expect("write fake cli");
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("chmod fake cli");
    }

    fn write_grant(root: &Path, image: &str, author: &str) -> PathBuf {
        let grants = root.join(format!("host-grants-{image}.toml"));
        std::fs::write(
            &grants,
            format!(
                "[[grant]]\nattested_image = \"{image}\"\nsigning_key_id = \"{author}\"\n\
                 permitted_tier = \"T3\"\npermitted_egress_destinations = []\n"
            ),
        )
        .expect("write grants");
        grants
    }

    /// A topology whose frame-borne (`host`) member is the `[cli_wrapper]`
    /// Worker, so the verdict is enforced (`worker_completion_2a.rs`).
    fn write_topology(root: &Path, command: &str, argv_prefix: &str, author: &str) -> PathBuf {
        let worker = root.join(format!("{command}-worker.toml"));
        std::fs::write(
            &worker,
            format!(
                "[cli_wrapper]\ncommand = \"{command}\"\nargv_prefix = {argv_prefix}\n\
                 output_shape_version = \"1.0.0\"\nrecovery_policy = \"respawn_fresh\"\n\
                 [cli_wrapper.posture]\nstdio_shape = \"ndjson_over_stdio\"\n\
                 control_channel = \"signals\"\nshutdown_signal = \"SIGTERM\"\n\
                 [sandbox]\ntier = \"T3\"\n[author]\nname = \"{author}\"\n"
            ),
        )
        .expect("write worker manifest");
        let topology = root.join("topology.toml");
        std::fs::write(
            &topology,
            format!(
                "[topology]\nname = \"workspace-19-3\"\n\n\
                 [[topology.spirits]]\nmanifest = \"{}/spirits/orchestrator/manifest.toml\"\n\n\
                 [[topology.spirits]]\nmanifest = \"{}\"\nhost = \"developer-remote-host\"\n",
                workspace_root(),
                worker.display()
            ),
        )
        .expect("write topology");
        topology
    }

    /// The signed default image's reference as the Worker argv pins it
    /// (`<repository>@sha256:<digest>`), after the lock verifies.
    fn signed_image_ref() -> String {
        use maos_domain::{invariants::i9::SandboxTier, sandbox::ContainerRuntimeKind};
        use maos_kernel_core::security::sandbox::{
            t3::{
                argv::build_runtime_argv, image_lock::load_and_verify_lock,
                image_verify::read_trust_anchor_pub, runtime_detect::ContainerRuntime,
            },
            SandboxSpec,
        };
        let anchor = read_trust_anchor_pub().expect("trust anchor");
        // One verified snapshot supplies the image; the parse-only lock is
        // never consulted. The argv builder is pure, so these reserved inert
        // inputs are only formatted into the vector and never executed.
        let image = load_and_verify_lock(
            &anchor,
            &maos_kernel_core::security::crypto::RingCryptoProvider,
        )
        .expect("the signed image lock verifies")
        .default_entry()
        .expect("verified default image entry");
        let runtime = ContainerRuntime {
            kind: ContainerRuntimeKind::Podman,
            path: PathBuf::from("/nonexistent/maos-inert-runtime"),
            version: String::new(),
        };
        let spec = SandboxSpec::new_for_test(SandboxTier::T3);
        let argv = build_runtime_argv(
            &runtime,
            &image,
            &spec,
            Path::new("/nonexistent/maos-inert-spirit"),
            &[],
            "inert-image-ref",
            0,
            "inert-image-ref",
            Path::new("/nonexistent/maos-inert-state"),
            None,
            None,
            &[],
        )
        .expect("build inert argv from the verified default");
        let delimiter = argv
            .iter()
            .position(|arg| arg == "--")
            .expect("argv delimiter");
        argv[delimiter - 1].clone()
    }

    /// `maos run <args> --once` on a fresh data home, clean environment. The
    /// workspace pool is the one claimed for `root`.
    fn run_maos(root: &Path, args: &[&str], env: &[(&str, &std::ffi::OsStr)]) -> Output {
        run_maos_in(root, root, args, env)
    }

    /// As [`run_maos`], with the workspace pool claimed for `pool_home`, so a
    /// second data home can reuse its test's one pool.
    fn run_maos_in(
        root: &Path,
        pool_home: &Path,
        args: &[&str],
        env: &[(&str, &std::ffi::OsStr)],
    ) -> Output {
        let mut paths = vec![root.join("bin"), profile_dir()];
        if let Some(existing) = std::env::var_os("PATH") {
            paths.extend(std::env::split_paths(&existing));
        }
        let mut command = Command::new(env!("CARGO_BIN_EXE_maos"));
        command.env_clear();
        for key in [
            "MAOS_T3_RUNTIME",
            "MAOS_T3_IMAGE_LOCK_PATH",
            "MAOS_T3_IMAGE_TRUST_ANCHOR_PUB_HEX",
            "XDG_RUNTIME_DIR",
            "DBUS_SESSION_BUS_ADDRESS",
        ] {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
        command
            .arg("run")
            .args(args)
            .arg("--once")
            .env("HOME", t3_substrate::isolated_runtime_home(root))
            .env("XDG_DATA_HOME", root)
            .env("MAOS_HOME", root)
            .env("PATH", std::env::join_paths(paths).expect("valid PATH"));
        t3_substrate::configure_workspace(&mut command, pool_home);
        // Explicit overrides (refusal tests) come after the pool defaults.
        for (key, value) in env {
            if *value == std::ffi::OsStr::new(UNSET_ENV) {
                command.env_remove(key);
            } else {
                command.env(key, value);
            }
        }
        let output = command
            .current_dir(workspace_root())
            .output()
            .expect("execute maos");
        for event in events(&output, "cli_wrapper_loaded") {
            if let Some(workspace) = event["workspace"].as_str() {
                retain_for_cleanup(root, PathBuf::from(workspace));
            }
        }
        output
    }

    fn run_live(root: &Path, image: &str, author: &str, topology: &Path) -> Output {
        run_live_in(root, root, image, author, topology)
    }

    fn run_live_in(
        root: &Path,
        pool_home: &Path,
        image: &str,
        author: &str,
        topology: &Path,
    ) -> Output {
        let grants = write_grant(root, image, author);
        run_maos_in(
            root,
            pool_home,
            &[topology.to_str().expect("utf-8 topology path")],
            &[
                ("MAOS_HOST_GRANTS", grants.as_os_str()),
                ("MAOS_LIVE_AGENT", std::ffi::OsStr::new("1")),
            ],
        )
    }

    fn events(output: &Output, name: &str) -> Vec<serde_json::Value> {
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|event| event["event"].as_str() == Some(name))
            .collect()
    }

    /// The one Worker's workspace: named by `cli_wrapper_loaded`, the same path
    /// on `worker_completion`, an existing directory directly under a slot of
    /// the quota `root`.
    fn the_workspace(root: &Path, output: &Output) -> (PathBuf, serde_json::Value) {
        let loaded = events(output, "cli_wrapper_loaded");
        let completion = events(output, "worker_completion");
        assert_eq!(
            (loaded.len(), completion.len()),
            (1, 1),
            "one Worker ran.\nstderr:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let path = loaded[0]["workspace"]
            .as_str()
            .expect("cli_wrapper_loaded.workspace");
        assert_eq!(completion[0]["workspace"].as_str(), Some(path));
        let workspace = PathBuf::from(path);
        assert_eq!(
            workspace.parent().and_then(Path::parent),
            Some(root.join("slots").as_path())
        );
        assert!(workspace.is_dir(), "the workspace is retained after exit");
        (workspace, completion[0].clone())
    }

    /// The `worker.completion-verdict` row's payload at the Worker's pid.
    fn verdict_row(root: &Path, output: &Output) -> serde_json::Value {
        let pid = events(output, "cli_wrapper_loaded")[0]["spirit_pid"]
            .as_i64()
            .expect("spirit_pid");
        let connection = rusqlite::Connection::open_with_flags(
            root.join("audit").join("transparency.sqlite"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .expect("open transparency log");
        let mut statement = connection
            .prepare("SELECT spirit_pid, payload_redacted FROM transparency_log")
            .expect("prepare TL query");
        let rows: Vec<(i64, Vec<u8>)> = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("query TL")
            .collect::<Result<_, _>>()
            .expect("read TL");
        let verdicts: Vec<serde_json::Value> = rows
            .into_iter()
            .filter(|(row_pid, _)| *row_pid == pid)
            .filter_map(|(_, payload)| serde_json::from_slice::<serde_json::Value>(&payload).ok())
            .filter(|payload| payload["event"] == "worker_completion_verdict")
            .collect();
        assert_eq!(verdicts.len(), 1, "one verdict row at the Worker's pid");
        verdicts[0].clone()
    }

    /// AC2.4(a) — THE row-16 vector. A clean claude result object claiming the
    /// write, over a workspace the Worker never touched. Before 19-3 this was
    /// `completed: true` and signable.
    #[test]
    fn claude_claiming_a_write_over_an_untouched_workspace_fails_the_run() {
        let Some((t, q)) = require_quota("workspace no-effect claude Worker", "claude-noeffect")
        else {
            return;
        };
        plant_fake_cli(&t.0, "claude", CLAUDE_WROTE_IT);
        let topology = write_topology(&t.0, "claude", CLAUDE_ARGV, "Anthropic");
        let out = run_live(&t.0, "claude", "Anthropic", &topology);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "a claimed write over an empty diff must FAIL the run.\nstderr:\n{stderr}"
        );
        assert!(
            stderr.contains("did not complete") && stderr.contains("no_effect_evidence"),
            "stderr names the typed refusal.\nstderr:\n{stderr}"
        );
        let (_, completion) = the_workspace(&q.root, &out);
        assert_eq!(completion["completed"], false);
        assert_eq!(completion["completion"], "not_completed:no_effect_evidence");
        let none = serde_json::json!({ "created": 0, "modified": 0, "removed": 0 });
        assert_eq!(completion["workspace_effect"], none);
        let verdict = verdict_row(&t.0, &out);
        assert_eq!(verdict["verdict"], "not_completed:no_effect_evidence");
        assert_eq!(verdict["workspace_effect"], none);
        assert_eq!(verdict["workspace"], completion["workspace"]);
    }

    /// AC2.4(b) — the same object over a real write completes, and the file is
    /// in the reported workspace.
    #[test]
    fn claude_that_writes_into_its_workspace_completes() {
        let Some((t, q)) = require_quota("workspace effect claude Worker", "claude-effect") else {
            return;
        };
        plant_fake_cli(
            &t.0,
            "claude",
            &format!("echo ok > h.txt\n{CLAUDE_WROTE_IT}"),
        );
        let topology = write_topology(&t.0, "claude", CLAUDE_ARGV, "Anthropic");
        let out = run_live(&t.0, "claude", "Anthropic", &topology);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "a claude run that wrote its file completes.\nstderr:\n{stderr}"
        );
        let (workspace, completion) = the_workspace(&q.root, &out);
        assert_eq!(completion["completed"], true);
        let one = serde_json::json!({ "created": 1, "modified": 0, "removed": 0 });
        assert_eq!(completion["workspace_effect"], one);
        assert_eq!(verdict_row(&t.0, &out)["workspace_effect"], one);
        assert!(
            workspace.join("h.txt").exists(),
            "h.txt is in {workspace:?}"
        );
    }

    /// AC2.4(c) — D-19-3-04 A: codex's native `file_change` is necessary, not
    /// sufficient. An applied change that left `/workspace` untouched refuses.
    #[test]
    fn codex_file_change_without_a_workspace_diff_fails_the_run() {
        let Some((t, q)) = require_quota("workspace no-effect codex Worker", "codex-noeffect")
        else {
            return;
        };
        plant_fake_cli(
            &t.0,
            "codex",
            r#"echo '{"type":"thread.started","thread_id":"t1"}'
echo '{"type":"item.completed","item":{"id":"i1","type":"file_change","changes":[{"path":"h.txt","kind":"add"}],"status":"completed"}}'
echo '{"type":"item.completed","item":{"id":"i2","type":"agent_message","text":"Created h.txt."}}'
echo '{"type":"turn.completed","usage":{"input_tokens":1,"cached_input_tokens":0,"output_tokens":1,"reasoning_output_tokens":0}}'"#,
        );
        let topology = write_topology(&t.0, "codex", CODEX_ARGV, "OpenAI");
        let out = run_live(&t.0, "codex", "OpenAI", &topology);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "a file_change with an empty diff must FAIL the run.\nstderr:\n{stderr}"
        );
        assert!(
            stderr.contains("did not complete") && stderr.contains("no_effect_evidence"),
            "stderr names the typed refusal.\nstderr:\n{stderr}"
        );
        let (_, completion) = the_workspace(&q.root, &out);
        assert_eq!(completion["completed"], false);
    }

    /// AC4.2 — D-19-3-07 A: no real agent CLI runs on the host during
    /// admission. TI-3: the fake `claude` writes a host marker on ANY
    /// invocation whose `$PWD` is not `/workspace` (not only `--version`), so
    /// any host execution, whatever its argv, is caught; after a run that DID
    /// spawn the Worker, the marker is absent. **Plant:** re-insert the host
    /// liveness probe → marker present.
    #[test]
    fn admission_never_executes_the_real_cli_on_the_host() {
        let Some((t, _q)) = require_quota("host-probe marker claude Worker", "host-marker") else {
            return;
        };
        let marker = t.0.join("host-execution-marker");
        plant_fake_cli(
            &t.0,
            "claude",
            &format!(
                "if [ \"$PWD\" != /workspace ]; then echo \"ran in $PWD: $*\" >> '{}'; fi\n\
                 if [ \"$1\" = \"--version\" ]; then echo 'claude 0.0.0'; exit 0; fi\n\
                 echo ok > h.txt\n{CLAUDE_WROTE_IT}",
                marker.display()
            ),
        );
        let topology = write_topology(&t.0, "claude", CLAUDE_ARGV, "Anthropic");
        let out = run_live(&t.0, "claude", "Anthropic", &topology);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            events(&out, "cli_wrapper_loaded").len(),
            1,
            "the Worker was admitted and spawned, so admission ran.\nstderr:\n{stderr}"
        );
        assert!(
            !marker.exists(),
            "the fake claude ran outside /workspace (marker {marker:?}):\n{}",
            std::fs::read_to_string(&marker).unwrap_or_default()
        );
    }

    /// D-26.4-01 A (supersedes ruling r19_3_disk for T3): the Worker's
    /// workspace and output land in a slot of the explicitly configured quota
    /// root, the root stays `0700`, and nothing is created under
    /// `<MAOS home>/workspaces`.
    #[test]
    fn a_configured_workspaces_root_holds_the_workspace() {
        let Some((t, q)) = require_quota(
            "configured workspaces root claude Worker",
            "configured-root",
        ) else {
            return;
        };
        plant_fake_cli(
            &t.0,
            "claude",
            &format!("echo ok > h.txt\n{CLAUDE_WROTE_IT}"),
        );
        let topology = write_topology(&t.0, "claude", CLAUDE_ARGV, "Anthropic");
        let grants = write_grant(&t.0, "claude", "Anthropic");
        let out = run_maos(
            &t.0,
            &[topology.to_str().expect("utf-8 topology path")],
            &[
                ("MAOS_HOST_GRANTS", grants.as_os_str()),
                ("MAOS_LIVE_AGENT", std::ffi::OsStr::new("1")),
                (WORKSPACES_ROOT_ENV, q.root.as_os_str()),
            ],
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "a run under a configured root completes.\nstderr:\n{stderr}"
        );
        let (workspace, completion) = the_workspace(&q.root, &out);
        assert_eq!(completion["completed"], true);
        assert!(
            workspace.join("h.txt").exists(),
            "h.txt is in {workspace:?}"
        );
        use std::os::unix::fs::PermissionsExt as _;
        let root_mode = std::fs::symlink_metadata(&q.root)
            .expect("stat the configured root")
            .permissions()
            .mode();
        assert_eq!(root_mode & 0o7777, 0o700, "the configured root is private");
        assert!(
            !t.0.join(WORKSPACE_ROOTS[0]).exists(),
            "nothing is created under <MAOS home>/workspaces"
        );
    }

    /// 26.4 AC1 (row 20) — a Worker whose single bounded request (limit + one
    /// 4 KiB block, one `dd` with fsync) crosses the 1 MiB project hard limit
    /// is refused the excess; the partial output is retained, the allocation
    /// scoped to the workspace stays within the limit, and the audit store
    /// (same filesystem, outside every project) still yields a fresh verdict.
    /// The same request against an uncapped private reference directory (the
    /// signed image, direct Podman, no MAOS) is fully accepted. Admission
    /// refuses a missing, unverified or mismatched quota before any bridge
    /// launches, and a small write under a distinct slot completes.
    #[test]
    fn workspace_hard_limit_preserves_audit() {
        use std::os::unix::fs::MetadataExt as _;
        let Some((t, q)) = require_quota("workspace hard limit", "hard-limit") else {
            return;
        };
        let runtime = std::env::var("MAOS_T3_RUNTIME").expect("MAOS_T3_RUNTIME");
        if ci::skip_unless(
            "T3 workspace hard limit: uncapped reference needs podman",
            runtime == "podman",
        ) {
            return;
        }
        assert_eq!(
            runtime, "podman",
            "the uncapped reference uses signed-image Podman"
        );

        // Red reference: the same request, uncapped, private directory on the
        // fixture filesystem outside every slot. Podman is called directly.
        let reference = t.0.join("reference");
        std::fs::create_dir(&reference).expect("mkdir reference");
        retain_for_cleanup(&t.0, reference.clone());
        let mut podman = Command::new("podman");
        podman.env_clear();
        for key in ["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS", "PATH"] {
            if let Some(value) = std::env::var_os(key) {
                podman.env(key, value);
            }
        }
        let reference_out = podman
            .env("HOME", t3_substrate::isolated_runtime_home(&t.0))
            .args([
                "run",
                "--rm",
                "--network=none",
                "--http-proxy=false",
                "--read-only",
                "--cap-drop=ALL",
                "--security-opt=no-new-privileges",
                "--user=65534:65534",
                "--pids-limit=64",
                "--memory=256m",
            ])
            .arg(format!("--volume={}:/workspace:rw,U", reference.display()))
            .arg("--workdir=/workspace")
            .arg(signed_image_ref())
            .args(["/bin/sh", "-c", BOUNDED_REQUEST])
            .output()
            .expect("run the uncapped reference");
        assert!(
            reference_out.status.success(),
            "the uncapped reference accepts the bounded request.\nstderr:\n{}",
            String::from_utf8_lossy(&reference_out.stderr)
        );
        let reference_meta =
            std::fs::metadata(reference.join("big.bin")).expect("reference output");
        assert_eq!(
            reference_meta.len(),
            REQUEST_BYTES,
            "red: uncapped accepts all"
        );

        // Capped run through MAOS: the same one request.
        plant_fake_cli(
            &t.0,
            "claude",
            &format!(
                "if diagnostic=$({BOUNDED_REQUEST} 2>&1); then\n{CLAUDE_WROTE_IT}\nelse\n\
                 case \"$diagnostic\" in\n\
                 *'Disk quota exceeded'*) errno=EDQUOT ;;\n\
                 *'No space left on device'*) errno=ENOSPC ;;\n\
                 *) printf '%s\\n' \"$diagnostic\" >&2; errno=unexpected ;;\n\
                 esac\n\
                 printf '{{\"type\":\"result\",\"subtype\":\"error_during_execution\",\"is_error\":true,\"num_turns\":1,\"result\":\"bounded write refused\",\"permission_denials\":[],\"storage_errno\":\"%s\"}}\\n' \"$errno\"\nfi"
            ),
        );
        let topology = write_topology(&t.0, "claude", CLAUDE_ARGV, "Anthropic");
        let sampler = PeakSampler::start(q.root.clone());
        let out = run_live(&t.0, "claude", "Anthropic", &topology);
        let peak = sampler.finish();
        let stderr = String::from_utf8_lossy(&out.stderr);
        let (workspace, completion) = the_workspace(&q.root, &out);
        let capped = std::fs::metadata(workspace.join("big.bin"))
            .unwrap_or_else(|e| panic!("partial output is retained: {e}\nstderr:\n{stderr}"));
        let allocated = capped.blocks() * 512;
        let scoped = rustix::fs::statvfs(&workspace).expect("statvfs the workspace");
        let unscoped = rustix::fs::statvfs(&q.root).expect("statvfs the root");
        assert_eq!(scoped.f_frsize, BLOCK, "4 KiB blocks");
        let scoped_total = scoped.f_blocks * scoped.f_frsize;
        let scoped_used = (scoped.f_blocks - scoped.f_bfree) * scoped.f_frsize;
        eprintln!(
            "26.4 witness: request={REQUEST_BYTES} accepted={} allocated={allocated} \
             scoped_used={scoped_used} scoped_total={scoped_total} reference={} \
             workspace={}",
            capped.len(),
            reference_meta.len(),
            workspace.display()
        );
        assert_eq!(
            scoped_total, LIMIT,
            "statvfs of the workspace is the project limit"
        );
        assert!(
            scoped_total < unscoped.f_blocks * unscoped.f_frsize,
            "the scoped total is below the filesystem's"
        );
        assert!(capped.len() > 0, "the partial output is preserved");
        assert!(
            capped.len() <= LIMIT,
            "accepted bytes within the limit: {}",
            capped.len()
        );
        assert!(capped.len() < REQUEST_BYTES, "the excess was refused");
        assert!(
            allocated <= LIMIT,
            "allocated bytes within the limit: {allocated}"
        );
        assert!(
            capped.len() < reference_meta.len() && allocated < reference_meta.blocks() * 512,
            "capped acceptance and allocation are below the uncapped reference"
        );
        assert!(
            scoped_used <= LIMIT && scoped_used >= allocated,
            "scoped usage {scoped_used} covers the file's {allocated} allocated bytes"
        );

        // PEAK (26.4 plan, section 1): the sampler ran from before the Worker
        // launched until after it exited and read two things. (a) The
        // project-scoped `statvfs` total of the workspace: a SCOPE check only
        // (it cannot exceed itself, so it says nothing about allocation). (b)
        // The sum of `st_blocks * 512` over the workspace's files, which is
        // not clipped by the quota: a workspace that is not under the project
        // limit (planted unprojected directory, enforcement bypass) lets the
        // request through and this high-water reaches REQUEST_BYTES > LIMIT.
        // `[UNVERIFIED]` whether XFS `st_blocks` includes delayed-allocation
        // blocks of a write that is still in flight; if it does not, the
        // high-water is only the post-flush allocation. It is a sampled lower
        // bound either way; the hard bound remains the filesystem's.
        eprintln!(
            "26.4 peak: samples={} before_stop={} workspaces={} file_blocks_peak={} \
             scoped_used_peak={} final_allocated={allocated} limit={LIMIT} \
             request={REQUEST_BYTES}",
            peak.samples,
            peak.samples_before_stop,
            peak.workspaces_seen,
            peak.file_bytes_peak,
            peak.scoped_used_peak
        );
        assert!(
            peak.samples_before_stop > 0 && peak.workspaces_seen == 1,
            "the sampler observed exactly this run's workspace while the Worker could still \
             write: {peak:?}"
        );
        assert!(
            peak.total_min == LIMIT && peak.total_max == LIMIT,
            "every sample was project-scoped: {peak:?}"
        );
        assert!(
            peak.file_bytes_peak <= LIMIT && peak.file_bytes_peak >= allocated,
            "sampled allocation high-water {} stays within the {LIMIT}-byte limit and covers the \
             final {allocated}",
            peak.file_bytes_peak
        );

        // The verdict is read fresh from the audit DB on the same filesystem.
        let audit = std::fs::metadata(t.0.join("audit").join("transparency.sqlite"))
            .expect("audit DB exists");
        assert_eq!(
            audit.dev(),
            std::fs::metadata(&workspace).expect("stat workspace").dev()
        );
        let journal = rusqlite::Connection::open_with_flags(
            t.0.join("audit/transparency.sqlite"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .expect("read back quota refusal");
        let mut output_rows = journal
            .prepare("SELECT payload_redacted FROM transparency_log WHERE intent='cli.subprocess.output'")
            .expect("prepare journaled Worker output query");
        let errno = output_rows
            .query_map([], |row| row.get::<_, Vec<u8>>(0))
            .expect("query journaled Worker output")
            .find_map(|row| {
                let outer = serde_json::from_slice::<serde_json::Value>(
                    &row.expect("read journaled output row"),
                )
                .ok()?;
                let line =
                    serde_json::from_str::<serde_json::Value>(outer["line"].as_str()?).ok()?;
                line["storage_errno"].as_str().map(str::to_owned)
            })
            .expect("read back the Worker's storage failure");
        assert!(
            matches!(errno.as_str(), "EDQUOT" | "ENOSPC")
                && unscoped.f_bavail * unscoped.f_frsize > REQUEST_BYTES,
            "required the quota failure on a filesystem with global headroom; errno={errno}; stderr:\n{stderr}"
        );
        eprintln!("26.4 quota-specific refusal: {errno}");
        assert!(
            !out.status.success(),
            "quota refusal cannot count as completion"
        );
        assert_eq!(completion["completion"], "not_completed:turn_failed");
        let verdict = verdict_row(&t.0, &out);
        assert_eq!(verdict["verdict"], completion["completion"]);
        assert_eq!(verdict["workspace"], completion["workspace"]);
        assert_eq!(verdict["workspace_effect"], completion["workspace_effect"]);
        assert_eq!(
            completion["workspace_effect"],
            serde_json::json!({ "created": 1, "modified": 0, "removed": 0 }),
            "the retained partial file is the one created entry"
        );

        // Admission refuses before any bridge: missing root, unverified root
        // (no inventory), and a limit that matches no slot.
        let grants = write_grant(&t.0, "claude", "Anthropic");
        let unverified = t.0.join("unverified-root");
        {
            use std::os::unix::fs::DirBuilderExt as _;
            let mut builder = std::fs::DirBuilder::new();
            builder.mode(0o700);
            builder.create(&unverified).expect("mkdir unverified root");
            builder
                .create(unverified.join("slots"))
                .expect("mkdir unverified slots");
        }
        let occupied_before = occupied_slots(&q.root);
        let missing = t.0.join("missing-root");
        let mismatch = std::ffi::OsString::from("524288");
        for (what, leaf, root, limit) in [
            ("missing", "m", missing.as_os_str(), None),
            ("unverified", "u", unverified.as_os_str(), None),
            (
                "limit-mismatch",
                "l",
                q.root.as_os_str(),
                Some(mismatch.as_os_str()),
            ),
        ] {
            // A prior TaskComplete in the same audit home would independently
            // trigger the FR21 guard. Short leaves fit the Worker egress
            // Unix socket on a nested CI runner scratch directory.
            let refusal_home = t.0.join(leaf);
            std::fs::create_dir(&refusal_home).expect("create fresh refusal audit home");
            let mut env = vec![
                ("MAOS_HOST_GRANTS", grants.as_os_str()),
                ("MAOS_LIVE_AGENT", std::ffi::OsStr::new("1")),
                (WORKSPACES_ROOT_ENV, root),
                ("MAOS_HOME", refusal_home.as_os_str()),
            ];
            if let Some(limit) = limit {
                env.push((LIMIT_ENV, limit));
            }
            let refused = run_maos(
                &t.0,
                &[topology.to_str().expect("utf-8 topology path")],
                &env,
            );
            let why = String::from_utf8_lossy(&refused.stderr);
            assert!(
                !refused.status.success(),
                "{what}: admission refuses.\nstderr:\n{why}"
            );
            assert!(
                why.contains("Worker workspace"),
                "{what}: stderr names the failing prerequisite.\nstderr:\n{why}"
            );
            assert!(
                events(&refused, "cli_wrapper_loaded").is_empty()
                    && events(&refused, "worker_completion").is_empty(),
                "{what}: no Worker bridge launched"
            );
        }
        assert!(!missing.exists(), "the refusal created no root");
        assert_eq!(
            std::fs::read_dir(&unverified)
                .expect("list unverified root")
                .count(),
            1,
            "the refusal left no new directory"
        );

        // Same refusal patterns, clean private homes, benign limit unless the
        // limit is the subject: a root on a filesystem without enforced XFS
        // project quota, and a missing or invalid explicit limit against the
        // provisioned pool. Each launches no Worker and creates nothing.
        let benign = std::ffi::OsString::from(LIMIT.to_string());
        let refuse = |what: &str,
                      leaf: &str,
                      root: &std::ffi::OsStr,
                      limit: &std::ffi::OsStr,
                      diagnostic: &[&str]| {
            let refusal_home = t.0.join(leaf);
            std::fs::create_dir(&refusal_home).expect("create fresh refusal audit home");
            let refused = run_maos(
                &t.0,
                &[topology.to_str().expect("utf-8 topology path")],
                &[
                    ("MAOS_HOST_GRANTS", grants.as_os_str()),
                    ("MAOS_LIVE_AGENT", std::ffi::OsStr::new("1")),
                    (WORKSPACES_ROOT_ENV, root),
                    ("MAOS_HOME", refusal_home.as_os_str()),
                    (LIMIT_ENV, limit),
                ],
            );
            let why = String::from_utf8_lossy(&refused.stderr);
            assert!(
                !refused.status.success(),
                "{what}: admission refuses.\nstderr:\n{why}"
            );
            assert!(
                why.contains("Worker workspace") && diagnostic.iter().any(|d| why.contains(d)),
                "{what}: stderr names the failing prerequisite {diagnostic:?}.\nstderr:\n{why}"
            );
            assert!(
                events(&refused, "cli_wrapper_loaded").is_empty()
                    && events(&refused, "worker_completion").is_empty(),
                "{what}: no Worker bridge launched"
            );
        };

        // Unsupported substrate: a private 0700 root on a mount whose declared
        // type/options (mountinfo) cannot enforce project quota. A different
        // st_dev alone is not enough: it could itself be a quota-enforcing XFS.
        let mountinfo =
            std::fs::read_to_string("/proc/self/mountinfo").expect("read /proc/self/mountinfo");
        let substrate_base = [std::env::temp_dir(), PathBuf::from("/dev/shm")]
            .into_iter()
            .filter_map(|dir| std::fs::canonicalize(dir).ok())
            .find(|dir| declared_without_project_quota(&mountinfo, dir));
        match substrate_base {
            Some(base) => {
                use std::os::unix::fs::DirBuilderExt as _;
                let nanos = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .expect("clock after epoch")
                    .as_nanos();
                let scratch = Tmp(base.join(format!(
                    "maos-19-3-substrate-{nanos}-{}",
                    std::process::id()
                )));
                let mut builder = std::fs::DirBuilder::new();
                builder.mode(0o700);
                builder
                    .create(&scratch.0)
                    .expect("mkdir unsupported-substrate root");
                refuse(
                    "unsupported-substrate",
                    "x",
                    scratch.0.as_os_str(),
                    benign.as_os_str(),
                    &["filesystem", "does not enforce project quota"],
                );
                assert_eq!(
                    std::fs::read_dir(&scratch.0)
                        .expect("list unsupported-substrate root")
                        .count(),
                    0,
                    "the substrate refusal created nothing under the root"
                );
            }
            None => {
                let missing =
                    "T3 workspace hard limit: no scratch mount declared without enforced project quota";
                if !ci::skip_unless(missing, false) {
                    panic!("declared-capable {missing}");
                }
            }
        }

        // Missing or invalid explicit limit against the provisioned pool.
        use std::os::unix::ffi::OsStringExt as _;
        let invalid: [(&str, std::ffi::OsString); 7] = [
            ("limit-unset", std::ffi::OsString::from(UNSET_ENV)),
            ("limit-empty", std::ffi::OsString::new()),
            ("limit-zero", std::ffi::OsString::from("0")),
            ("limit-signed", std::ffi::OsString::from("+1048576")),
            ("limit-suffix", std::ffi::OsString::from("1MiB")),
            (
                "limit-overflow",
                std::ffi::OsString::from("99999999999999999999999"),
            ),
            ("limit-non-utf8", std::ffi::OsString::from_vec(vec![0xff])),
        ];
        for (index, (what, limit)) in invalid.iter().enumerate() {
            refuse(
                what,
                &format!("n{index}"),
                q.root.as_os_str(),
                limit.as_os_str(),
                &[LIMIT_ENV],
            );
        }
        assert_eq!(
            occupied_slots(&q.root),
            occupied_before,
            "no failed preparation consumed a slot"
        );

        // A distinct slot of the same pool is independently bounded and
        // usable: a small write completes under a distinct home while the
        // first slot stays retained.
        let second_home = Tmp(t.0.join("s"));
        plant_fake_cli(
            &second_home.0,
            "claude",
            &format!(
                "dd if=/dev/zero of=small.bin bs=4096 count=4 conv=fsync 2>/dev/null\n\
                 {CLAUDE_WROTE_IT}"
            ),
        );
        let second_topology = write_topology(&second_home.0, "claude", CLAUDE_ARGV, "Anthropic");
        let second = run_live_in(
            &second_home.0,
            &t.0,
            "claude",
            "Anthropic",
            &second_topology,
        );
        let second_stderr = String::from_utf8_lossy(&second.stderr);
        assert!(
            second.status.success(),
            "a small write completes.\nstderr:\n{second_stderr}"
        );
        let (second_workspace, second_completion) = the_workspace(&q.root, &second);
        assert_ne!(
            second_workspace.parent(),
            workspace.parent(),
            "a distinct slot"
        );
        assert_eq!(
            std::fs::metadata(second_workspace.join("small.bin"))
                .expect("small output")
                .len(),
            4 * BLOCK
        );
        assert_eq!(second_completion["completed"], true);
        assert_eq!(
            verdict_row(&second_home.0, &second)["verdict"],
            second_completion["completion"]
        );
        let occupied_after_control = occupied_slots(&q.root);
        assert_eq!(
            occupied_after_control.len(),
            occupied_before.len() + 1,
            "only the admitted control consumed a slot: {occupied_before:?} -> {occupied_after_control:?}"
        );
    }

    /// AC3.2 — over one epic run, three distinct, existing workspaces, each
    /// named before its Worker's output and none shared; the fixture's effect
    /// is reported and not gated (D-19-3-04 A).
    #[test]
    fn each_epic_worker_gets_its_own_workspace() {
        let Some((t, q)) = require_quota("epic three-workspace dispatch", "epic") else {
            return;
        };
        let out = run_maos(
            &t.0,
            &[
                "spirits/topologies/j1-founder-loop-epic.toml",
                "--epic",
                "tests/fixtures/j1/epic.md",
            ],
            &[],
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "the epic run exits 0.\nstderr:\n{stderr}"
        );
        let loaded: Vec<String> = events(&out, "cli_wrapper_loaded")
            .iter()
            .map(|event| event["workspace"].as_str().expect("workspace").to_string())
            .collect();
        let completions = events(&out, "worker_completion");
        assert_eq!((loaded.len(), completions.len()), (3, 3), "three Workers");
        let distinct: std::collections::BTreeSet<&String> = loaded.iter().collect();
        assert_eq!(distinct.len(), 3, "no workspace is shared: {loaded:?}");
        let none = serde_json::json!({ "created": 0, "modified": 0, "removed": 0 });
        for (path, completion) in loaded.iter().zip(&completions) {
            let workspace = Path::new(path);
            assert_eq!(
                workspace.parent().and_then(Path::parent),
                Some(q.root.join("slots").as_path())
            );
            assert!(workspace.is_dir(), "{path} exists after the run");
            assert_eq!(completion["workspace"].as_str(), Some(path.as_str()));
            assert_eq!(completion["completed"], true);
            assert_eq!(completion["workspace_effect"], none, "reported, not gated");
        }
    }
}
