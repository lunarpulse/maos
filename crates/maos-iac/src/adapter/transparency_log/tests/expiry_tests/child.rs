//! An expiry killed for real: a child process (this test binary run again on one `#[ignore]`d test)
//! stops at a step after writing a flag file, the parent SIGKILLs it, and a second adapter on the
//! same files finishes the expiry. Nothing here depends on timing beyond waiting for the flag.

use super::machine::assert_expired;
use super::*;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MODE: &str = "EXPIRY_TEST_CHILD_MODE";
const DB: &str = "EXPIRY_TEST_CHILD_DB";
const FLAG: &str = "EXPIRY_TEST_CHILD_FLAG";

/// The body of the child. It does nothing unless the parent set the environment.
#[test]
#[ignore = "the child process of the kill tests"]
fn child_process() {
    let Ok(mode) = std::env::var(MODE) else {
        return;
    };
    let db = PathBuf::from(std::env::var(DB).expect("db"));
    let flag = PathBuf::from(std::env::var(FLAG).expect("flag"));
    let step = match mode.as_str() {
        "after_receipted" => Step::AfterReceipted,
        "between_unlinks" => Step::BetweenUnlinks,
        other => panic!("unknown mode {other}"),
    };
    let log = open_adapter(&db, None);
    log.install_segment_sealer(TestSealer::new())
        .expect("sealer");
    log.install_evidence_signer(TestSigner::new(5))
        .expect("signer");
    let _hook = HookGuard::on(move |_, at| {
        if at == step {
            std::fs::write(&flag, "paused").expect("flag");
            std::thread::sleep(Duration::from_secs(300));
        }
        false
    });
    let _ = log.expire_segments(KEEP, NOW);
}

fn killed_then_finished_by_another_process(mode: &str, state_after_kill: &str) {
    let fx = one_block();
    let flag = fx.dir.path().join("paused");
    let name = format!(
        "{}::child_process",
        module_path!().split_once("::").map_or("", |(_, rest)| rest)
    );
    let mut child = Command::new(std::env::current_exe().expect("exe"))
        .args([
            name.as_str(),
            "--exact",
            "--ignored",
            "--test-threads=1",
            "--nocapture",
        ])
        .env(MODE, mode)
        .env(DB, &fx.db)
        .env(FLAG, &flag)
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("spawn");
    let started = Instant::now();
    while !flag.exists() {
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "the child never reached its step"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    child.kill().expect("kill");
    child.wait().expect("reaped");
    fx.assert_range_unbroken(1);
    assert_eq!(fx.state_of(1).as_deref(), Some(state_after_kill));
    let fx = fx.restart();
    assert_eq!(fx.expire().expect("the second process finishes"), vec![1]);
    assert_expired(&fx);
}

#[test]
fn a_process_killed_with_the_receipt_committed_is_finished_by_another_process() {
    killed_then_finished_by_another_process("after_receipted", "receipted");
}

#[test]
fn a_process_killed_between_the_two_unlinks_is_finished_by_another_process() {
    killed_then_finished_by_another_process("between_unlinks", "unlinking");
}
