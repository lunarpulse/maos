//! Story 43.3 closure (N1) — a root that is not the one the Host file describes leaves the daemon's acknowledged tasks
//! alone. `maos serve` accepts a task and is stopped before the task starts; `maos shell`, `maos run <manifest>` and
//! `maos run --once <manifest>` then start and stop on that home; the next `maos serve` runs the task exactly once.
//!
//! Needs the crash points (the daemon is killed after its answer and before the task is queued):
//! `cargo test -p maos-bin --features crash-points --test task_adhoc_root_43_3`.
#![cfg(all(
    target_os = "linux",
    feature = "network",
    feature = "wasm-host",
    feature = "crash-points"
))]
#![forbid(unsafe_code)]

#[path = "../../../tests/harness/registry_20_1.rs"]
mod support;

#[path = "support/task_crash_host.rs"]
mod host;

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use host::{Cast, Host};

const POINT: &str = "accept.after_response";

fn state_of(host: &Host, id: &str) -> Option<(String, Option<String>)> {
    let conn = rusqlite::Connection::open_with_flags(
        host.store_dir().join("task-store.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .expect("the store opens read-only");
    conn.busy_timeout(Duration::from_secs(5)).unwrap();
    conn.query_row(
        "SELECT state, reason FROM task WHERE task_id = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .ok()
}

/// Start a root of the same home with `args`; with `until` wait for that stderr line, then stop it with SIGTERM.
/// Returns its stderr.
fn ad_hoc_root(host: &Host, envs: &[(&str, &str)], args: &[&str], until: Option<&str>) -> String {
    let errors = host.scratch.0.join(format!(
        "adhoc-{}.stderr",
        args.join("_").replace(['/', '.'], "-")
    ));
    let mut command = host.command(std::path::Path::new(env!("CARGO_BIN_EXE_maos")));
    command
        .args(args)
        .envs(envs.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(&errors).expect("stderr file"));
    let mut child = command.spawn().expect("spawn the ad-hoc root");
    let limit = Instant::now() + Duration::from_secs(90);
    loop {
        let said = std::fs::read_to_string(&errors).unwrap_or_default();
        let exited = child.try_wait().expect("poll").is_some();
        let ready = until.is_some_and(|line| said.contains(line));
        if exited || ready {
            break;
        }
        assert!(
            Instant::now() < limit,
            "the root neither exited nor reached {until:?}:\n{said}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    if child.try_wait().expect("poll").is_none() {
        // Let it finish its boot (the slotless settlement runs after the cast loads), then stop it.
        std::thread::sleep(Duration::from_secs(8));
        let _ = Command::new("kill")
            .args(["-TERM", &child.id().to_string()])
            .status();
    }
    let limit = Instant::now() + Duration::from_secs(60);
    while child.try_wait().expect("poll").is_none() {
        if Instant::now() > limit {
            let _ = child.kill();
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.wait();
    std::fs::read_to_string(&errors).unwrap_or_default()
}

#[test]
fn an_ad_hoc_root_leaves_the_daemons_acknowledged_task_for_the_daemon() {
    let mut host = Host::new(Cast {
        installed: true,
        native: false,
    });
    host.boot_armed(Some(POINT), true);
    let ask = host.ask_start(&["adhoc"]);
    assert!(
        host.wait_announce(POINT, Duration::from_secs(60)),
        "the point never came"
    );
    let answered = ask.wait_with_output().expect("the ask");
    let id = String::from_utf8_lossy(&answered.stdout).trim().to_owned();
    assert_eq!(
        id.len(),
        26,
        "the caller holds the acknowledgement: {}",
        host::text(&answered)
    );
    host.kill_at_point(POINT)
        .expect("kill the daemon at the point");
    assert_eq!(
        state_of(&host, &id).map(|(state, _)| state).as_deref(),
        Some("accepted"),
        "the task is committed and queued, not started"
    );

    // A root with the installed cast of the home (`maos shell`): it shares the Spirit and must not run the task.
    let pins = host.pins.display().to_string();
    let shell = ad_hoc_root(
        &host,
        &[("MAOS_PUBLISHER_PINS_FILE", pins.as_str())],
        &[],
        Some("maos: task store:"),
    );
    assert!(
        !shell.contains("refused at boot"),
        "the shell root shares the probe Spirit with the daemon:\n{shell}"
    );
    assert!(
        shell.contains("maos: task store:"),
        "the shell root opened intake:\n{shell}"
    );
    assert_eq!(
        state_of(&host, &id).map(|(state, _)| state).as_deref(),
        Some("accepted"),
        "{shell}"
    );

    // The same root without the daemon's publisher pins refuses the Spirit at boot: the task names a Spirit this root
    // did not load. It says so and leaves the task alone.
    let bare = ad_hoc_root(&host, &[], &[], Some("maos: task store:"));
    assert!(
        bare.contains("left for the Host that accepted them"),
        "the root did not report the task it left (the task reads {:?}):\n--- pinned shell ---\n{shell}\n--- bare ---\n{bare}",
        state_of(&host, &id)
    );
    assert!(!bare.contains("ended spirit_unloaded"), "{bare}");
    assert_eq!(
        state_of(&host, &id).map(|(state, _)| state).as_deref(),
        Some("accepted"),
        "{bare}"
    );

    // A root of another manifest (the Spirit of the task is not in its cast): it must not end the task.
    let other = host.scratch.0.join("other.toml");
    std::fs::copy(support::root().join("spirits/nash/manifest.toml"), &other).expect("a manifest");
    let run = ad_hoc_root(
        &host,
        &[],
        &["run", other.to_str().expect("utf-8 path")],
        Some("maos: task store:"),
    );
    assert!(run.contains("maos: task store:"), "{run}");
    assert_eq!(
        state_of(&host, &id).map(|(state, _)| state).as_deref(),
        Some("accepted"),
        "{run}"
    );
    assert!(
        !run.contains("ended spirit_unloaded"),
        "an ad-hoc root ended a task it did not accept:\n{run}"
    );

    // `--once` serves no intake at all.
    let once = ad_hoc_root(
        &host,
        &[],
        &["run", "--once", other.to_str().expect("utf-8 path")],
        None,
    );
    assert!(
        !once.contains("maos: task store:"),
        "a `--once` root opened intake:\n{once}"
    );
    assert_eq!(
        state_of(&host, &id).map(|(state, _)| state).as_deref(),
        Some("accepted"),
        "{once}"
    );

    // The daemon starts again: the task runs, once.
    host.boot_armed(None, true);
    let done = host.finished(&id);
    assert_eq!(done["state"], "completed", "{done}");
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(host.runner_deliveries(&id), 1, "the task ran exactly once");
}
