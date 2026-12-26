#![forbid(unsafe_code)]
//! A Worker's process group is signalled only while its leader is unreaped: a reaped leader's
//! group id may be reused. The stand-in for the process that reuses the id is the leader's own
//! forked `sleep`, which keeps the group (so the id) alive after the leader is gone. The sandbox
//! guard (tier-independent drop) is the public seam; the bridge's reaper is in
//! `frame_bridge_poll_17_3c.rs`.
#![cfg(target_os = "linux")]

use std::os::unix::process::CommandExt;
use std::process::Command;
use std::time::{Duration, Instant};

use maos_kernel_core::security::sandbox::{spawn_sandboxed, SandboxSpec, SandboxedChild};

fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit(')')
            .next()
            .is_some_and(|rest| !rest.trim_start().starts_with('Z'))
    })
}

/// A group-leader `sh` under a T0 guard that forked a `sleep` into its group, running `tail`
/// afterwards; returns the guard and the sleeper's pid.
fn leader_with_sleeper(dir: &std::path::Path, tail: &str) -> (SandboxedChild, u32) {
    let pid_file = dir.join("sleeper.pid");
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(format!(
            "sleep 300 & echo $! > '{}'; {tail}",
            pid_file.display()
        ))
        .process_group(0);
    let spec = SandboxSpec::new_for_test(maos_domain::invariants::i9::SandboxTier::T0);
    let guard = spawn_sandboxed(&spec, &mut command).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(pid) = std::fs::read_to_string(&pid_file)
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok())
        {
            return (guard, pid);
        }
        assert!(Instant::now() < until, "the leader never forked");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn end(sleeper: u32) {
    let pid = rustix::process::Pid::from_raw(i32::try_from(sleeper).unwrap()).unwrap();
    let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
}

#[test]
fn dropping_a_reaped_guard_signals_no_group() {
    let dir = tempfile::tempdir().unwrap();
    let (mut guard, sleeper) = leader_with_sleeper(dir.path(), "exit 0");
    // Reaped (no group kill on this path): the leader's id now names the sleeper's group.
    guard.wait().unwrap();
    drop(guard);
    // A signal is delivered asynchronously: give a wrong one time to land before judging.
    std::thread::sleep(Duration::from_millis(500));
    assert!(alive(sleeper), "a reaped leader's group was signalled");
    end(sleeper);
}

#[test]
fn dropping_a_live_guard_kills_the_workers_group() {
    let dir = tempfile::tempdir().unwrap();
    let (guard, sleeper) = leader_with_sleeper(dir.path(), "wait");
    assert!(alive(sleeper));
    drop(guard);
    let until = Instant::now() + Duration::from_secs(10);
    while alive(sleeper) {
        assert!(
            Instant::now() < until,
            "the guard's drop left the group running"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}
