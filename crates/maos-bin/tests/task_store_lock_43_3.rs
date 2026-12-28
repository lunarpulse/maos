//! Story 43.3 review, finding 1 — the task store's lifetime lock belongs to the root that serves intake, with real
//! processes: a root that serves no intake never opens the store, so it never takes intake from (or creates a store
//! beside) the daemon of its home; a daemon started while its predecessor still holds the store waits for it to let go;
//! and a daemon whose store stays locked fails its start naming the lock, never serving with intake off.
//!
//! The lock holder is `flock(1)` on the store's own lock file: the same advisory `flock` another root takes.
#![cfg(all(target_os = "linux", feature = "network", feature = "wasm-host"))]
#![forbid(unsafe_code)]

#[path = "../../../tests/harness/registry_20_1.rs"]
mod support;

#[path = "support/task_crash_host.rs"]
mod host;

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use host::{Cast, Host, ID};

fn installed() -> Cast {
    Cast {
        installed: true,
        native: false,
    }
}

/// `flock -x <store>/task-store.lock sleep <seconds>`: another opener holds the store for that long.
fn hold_store(host: &Host, seconds: u64) -> Child {
    let dir = host.store_dir();
    std::fs::create_dir_all(&dir).expect("the store directory");
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).expect("mode");
    }
    let holder = Command::new("flock")
        .arg("-x")
        .arg(dir.join("task-store.lock"))
        .args(["sleep", &seconds.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn flock");
    // The lock file exists once the holder has opened it; give it the moment it needs to take the lock.
    let until = Instant::now() + Duration::from_secs(5);
    while !dir.join("task-store.lock").exists() {
        assert!(Instant::now() < until, "the holder never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(300));
    holder
}

/// A one-shot root of the same home: it exits and leaves no task store, no master key, and the daemon's intake alone.
#[test]
fn a_one_shot_root_opens_no_task_store_and_leaves_the_daemons_intake_alone() {
    let mut host = Host::new(installed());
    let home = host.scratch.0.join("home/.maos");
    let one_shot = host
        .command(std::path::Path::new(env!("CARGO_BIN_EXE_maos")))
        .env("MAOS_ONE_SHOT", "smoke-a2a-loopback-6-3")
        .output()
        .expect("run the one-shot");
    let printed = host::text(&one_shot);
    assert!(
        !printed.contains("task store"),
        "a one-shot says nothing of a task store:\n{printed}"
    );
    assert!(
        !home.join("tasks").exists() && !home.join("secrets/task-store-master.key").exists(),
        "a one-shot created the task store or its key:\n{printed}"
    );

    // The daemon, started after it, owns intake: an ask is accepted and answered.
    host.boot();
    let id = host.ask(&["hello", "--key", "after-the-one-shot"]);
    assert!(
        host.finished(&id)["state"].is_string(),
        "the daemon serves its ask"
    );

    // A one-shot started beside the running daemon neither refuses nor disturbs it.
    let beside = host
        .command(std::path::Path::new(env!("CARGO_BIN_EXE_maos")))
        .env("MAOS_ONE_SHOT", "smoke-a2a-loopback-6-3")
        .output()
        .expect("run the one-shot beside the daemon");
    let printed = host::text(&beside);
    assert!(
        !printed.contains("task_store_locked"),
        "a one-shot beside the daemon met the store lock:\n{printed}"
    );
    let again = host.ask(&["again", "--key", "beside-the-one-shot"]);
    assert_ne!(id, again);
}

/// A daemon started while its predecessor still holds the store waits for it, then serves.
#[test]
fn a_daemon_waits_for_a_predecessor_that_is_still_exiting() {
    let mut host = Host::new(installed());
    let mut holder = hold_store(&host, 4);
    host.boot_armed(None, false);
    holder.wait().expect("the holder exits");
    host.await_running();
    let id = host.ask(&["served after the wait"]);
    assert_eq!(id.len(), 26);
}

/// A store that stays locked past the wait fails the daemon's start, naming the lock; it never serves with intake off.
#[test]
fn a_daemon_whose_store_stays_locked_fails_its_start_naming_the_lock() {
    let mut host = Host::new(installed());
    let mut holder = hold_store(&host, 40);
    host.boot_armed(None, false);
    let mut child = host.child.take().expect("the daemon");
    let until = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll the daemon") {
            break status;
        }
        if Instant::now() >= until {
            let _ = child.kill();
            let _ = holder.kill();
            panic!("the daemon neither started nor failed:\n{}", host.stderr());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let _ = holder.kill();
    let _ = holder.wait();
    let stderr = host.stderr();
    assert_eq!(status.code(), Some(75), "{stderr}");
    assert!(stderr.contains("task_store_locked"), "{stderr}");
    assert!(
        !stderr.contains(&format!("{ID}\tRunning")),
        "it never served with intake off"
    );
}

/// Whether the task store's file exists in the host's home.
fn store_exists(host: &Host) -> bool {
    host.store_dir().join("task-store.sqlite3").exists()
}

/// A cast of installed members only, and a cast of a native Spirit only, each open the store once at boot.
#[test]
fn an_installed_only_and_a_native_only_cast_each_open_the_store_once() {
    for cast in [
        installed(),
        Cast {
            installed: false,
            native: true,
        },
    ] {
        let mut host = Host::new(cast);
        host.boot();
        assert!(store_exists(&host), "the daemon opened no store");
        let opened = host
            .stderr()
            .lines()
            .filter(|line| line.starts_with("maos: task store:"))
            .count();
        assert_eq!(opened, 1, "{}", host.stderr());
    }
}

/// A root with no operator door (no `control.json`) and no A2A listener serves no intake and opens no store, however
/// long it runs.
#[test]
fn a_root_with_no_door_and_no_a2a_opens_no_store() {
    let mut host = Host::new(installed());
    let control = host.scratch.0.join("home/.maos/control.json");
    std::fs::remove_file(&control).expect("remove the door's control file");
    host.boot_armed(None, false);
    let until = Instant::now() + Duration::from_secs(60);
    while !host.stderr().contains("operator door disabled") {
        assert!(
            Instant::now() < until,
            "the root never booted:\n{}",
            host.stderr()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_secs(10));
    assert!(
        host.child
            .as_mut()
            .expect("the root")
            .try_wait()
            .expect("poll")
            .is_none(),
        "the root is still up:\n{}",
        host.stderr()
    );
    assert!(
        !host.store_dir().exists()
            && !host
                .scratch
                .0
                .join("home/.maos/secrets/task-store-master.key")
                .exists(),
        "a root with no door created the task store"
    );
}

/// An ask with a key writes no row that carries the key's hash: not the old `task.key.*` rows, not the
/// `operator.ask.replay:` correlation, and no digest of the key in any row.
#[test]
fn a_keyed_ask_leaves_no_key_digest_in_any_log_row() {
    let mut host = Host::new(installed());
    host.boot();
    let id = host.ask(&["scanned", "--key", "scan-key"]);
    host.finished(&id);
    let digest = hex::encode(maos_bin::directed_task::ask_replay_digest(
        "operator:single-bearer",
        ID,
        "scan-key",
    ));
    let conn = host.journal();
    let mut statement = conn
        .prepare(
            "SELECT intent, COALESCE(correlation_id, ''), payload_redacted FROM transparency_log",
        )
        .expect("prepare");
    let rows: Vec<(String, String, Vec<u8>)> = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .expect("query")
        .filter_map(Result::ok)
        .collect();
    assert!(
        rows.iter()
            .any(|(intent, ..)| *intent == format!("task.{id}:accepted")),
        "the scan saw the task's accept row"
    );
    for (intent, correlation, payload) in &rows {
        assert!(!intent.starts_with("task.key."), "{intent}");
        assert!(
            !correlation.starts_with("operator.ask.replay:"),
            "{correlation}"
        );
        let payload = String::from_utf8_lossy(payload);
        for field in [intent.as_str(), correlation.as_str(), payload.as_ref()] {
            assert!(
                !field.contains(&digest),
                "a row carries the key's digest: {intent}"
            );
        }
    }
}
