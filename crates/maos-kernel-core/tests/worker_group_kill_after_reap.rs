#![forbid(unsafe_code)]
//! A Worker's process group is signalled only while its leader is unreaped: a reaped leader's
//! group id may be reused. The stand-in for a later member of that id is a `sleep` the test itself
//! puts into the leader's group: it keeps the group (so the id) alive after the leader is gone, and
//! it is outside the Worker's cgroup (a host with a writable one gives a T0 Worker its own, whose
//! `cgroup.kill` takes the Worker's own descendants), so only a group signal can reach it. The
//! sandbox guard (tier-independent drop) is the public seam; the bridge's reaper is in
//! `frame_bridge_poll_17_3c.rs`.
#![cfg(target_os = "linux")]

use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use maos_kernel_core::security::sandbox::{spawn_sandboxed, SandboxSpec, SandboxedChild};

fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit(')')
            .next()
            .is_some_and(|rest| !rest.trim_start().starts_with('Z'))
    })
}

/// A group-leader `sh` under a T0 guard that runs until its stdin closes, and a `sleep` of this
/// process placed in its group. Returns the guard and the sleeper.
fn leader_with_sleeper() -> (SandboxedChild, Child) {
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg("read _; exit 0")
        .stdin(Stdio::piped())
        .process_group(0);
    let spec = SandboxSpec::new_for_test(maos_domain::invariants::i9::SandboxTier::T0);
    let mut guard = spawn_sandboxed(&spec, &mut command).unwrap();
    let group = i32::try_from(guard.child_mut().id()).unwrap();
    let sleeper = Command::new("sleep")
        .arg("300")
        .process_group(group)
        .spawn()
        .expect("join the leader's group");
    (guard, sleeper)
}

fn end(mut sleeper: Child) {
    let _ = sleeper.kill();
    let _ = sleeper.wait();
}

#[test]
fn dropping_a_reaped_guard_signals_no_group() {
    let (mut guard, sleeper) = leader_with_sleeper();
    // The leader exits and is reaped (no group kill on this path): its id now names the sleeper's
    // group.
    drop(guard.child_mut().stdin.take());
    guard.wait().unwrap();
    drop(guard);
    // A signal is delivered asynchronously: give a wrong one time to land before judging.
    std::thread::sleep(Duration::from_millis(500));
    assert!(alive(sleeper.id()), "a reaped leader's group was signalled");
    end(sleeper);
}

#[test]
fn dropping_a_live_guard_kills_the_workers_group() {
    let (guard, sleeper) = leader_with_sleeper();
    assert!(alive(sleeper.id()));
    drop(guard);
    let until = Instant::now() + Duration::from_secs(10);
    while alive(sleeper.id()) {
        assert!(
            Instant::now() < until,
            "the Worker's group outlived its guard"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    end(sleeper);
}
