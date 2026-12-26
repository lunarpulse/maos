//! Story 43.0 — the kill primitives stop a real process at a named point and never report a point that
//! did not come. The child is `sh`, so no Host and no feature is needed.
#![cfg(unix)]

use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::time::Duration;

use maos_eval::task_crash::kill::{announce, kill_at_crash_point, kill_when, KillError};

fn sh(script: &str) -> std::process::Child {
    Command::new("sh")
        .arg("-c")
        .arg(script)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn sh")
}

const POINT: &str = "terminal.after_commit";

#[test]
fn a_child_that_announces_the_point_is_stopped_by_sigkill() {
    // `exec` keeps the shell the process that holds the pipe, so the kill ends the pipe too.
    let mut child = sh(&format!("echo '{}'; exec sleep 30", announce(POINT)));
    let killed = kill_at_crash_point(&mut child, POINT, Duration::from_secs(20)).unwrap();
    assert_eq!(killed.status.signal(), Some(9), "{:?}", killed.status);
    assert_eq!(killed.line, announce(POINT));
}

#[test]
fn another_point_is_skipped_and_the_named_one_is_waited_for() {
    let script = format!(
        "echo '{}'; echo '{}'; exec sleep 30",
        announce("accept.after_marker"),
        announce(POINT)
    );
    let mut child = sh(&script);
    let killed = kill_at_crash_point(&mut child, POINT, Duration::from_secs(20)).unwrap();
    assert_eq!(killed.line, announce(POINT));
}

#[test]
fn a_child_that_exits_before_the_point_is_an_error_not_a_kill() {
    let mut child = sh(&format!(
        "echo '{}'; exit 0",
        announce("accept.after_marker")
    ));
    let err = kill_at_crash_point(&mut child, POINT, Duration::from_secs(20)).unwrap_err();
    assert!(matches!(err, KillError::ExitedEarly(_)), "{err}");
}

#[test]
fn a_point_that_never_comes_times_out_and_leaves_no_process_behind() {
    let mut child = sh("exec sleep 30");
    let err = kill_at_crash_point(&mut child, POINT, Duration::from_millis(300)).unwrap_err();
    assert!(matches!(err, KillError::Timeout(_)), "{err}");
    assert!(
        child.try_wait().unwrap().is_some(),
        "the child is reaped after a failed attempt"
    );
}

#[test]
fn a_child_without_a_piped_stdout_cannot_be_watched() {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg("exec sleep 30")
        .spawn()
        .unwrap();
    let err = kill_at_crash_point(&mut child, POINT, Duration::from_secs(1)).unwrap_err();
    assert!(matches!(err, KillError::NoStdout), "{err}");
    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn a_watched_condition_kills_when_it_turns_true_and_reports_an_early_exit() {
    let mut child = sh("exec sleep 30");
    let mut polls = 0;
    let killed = kill_when(&mut child, Duration::from_secs(20), || {
        polls += 1;
        polls >= 3
    })
    .unwrap();
    assert_eq!(killed.status.signal(), Some(9));

    let mut child = sh("exit 3");
    let err = kill_when(&mut child, Duration::from_secs(20), || false).unwrap_err();
    assert!(matches!(err, KillError::ExitedEarly(_)), "{err}");
}

#[test]
fn a_fault_point_is_observed_and_the_child_is_left_running() {
    use maos_eval::task_crash::kill::wait_for_fault_point;
    // The child announces the fault point, keeps printing afterwards, and exits by itself: it must still be
    // alive when the announce line is seen and must never have been signalled.
    let script = format!(
        "echo '{}'; sleep 1; echo after; exit 0",
        announce("terminal.sync_fault")
    );
    let mut child = sh(&script);
    let line =
        wait_for_fault_point(&mut child, "terminal.sync_fault", Duration::from_secs(20)).unwrap();
    assert_eq!(line, announce("terminal.sync_fault"));
    assert!(
        child.try_wait().unwrap().is_none(),
        "a fault point is not killed"
    );
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(0), "{status:?}: it exited on its own");
    assert_eq!(status.signal(), None);
}
