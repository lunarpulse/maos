//! The one lock order: the erasure flock, the rotation gate, `erasure_holds`, the adapter mutex,
//! a SQLite write. Holders of a lock are killed, a second process waits, and an inverted order is
//! caught in a test build.
//!
//! The child processes are this test binary run again on one `#[ignore]`d test named below; it does
//! nothing unless the parent set the environment.

use super::*;
use maos_tlog::erasure_lock::{self, Mode};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const MODE: &str = "MAOS_SCRUB_TEST_MODE";
const DB: &str = "MAOS_SCRUB_TEST_DB";
const FLAG: &str = "MAOS_SCRUB_TEST_FLAG";

/// The body of every child. Run only by [`spawn`].
#[test]
#[ignore = "a child process of the lock tests"]
fn child_process() {
    let Ok(mode) = std::env::var(MODE) else {
        return;
    };
    let db = PathBuf::from(std::env::var(DB).expect("db"));
    let flag = PathBuf::from(std::env::var(FLAG).expect("flag"));
    let dir = db.parent().expect("dir").to_path_buf();
    match mode.as_str() {
        "hold_flock" => {
            let _lock = erasure_lock::acquire(&dir, Mode::Exclusive).expect("flock");
            std::fs::write(&flag, "held").expect("flag");
            std::thread::sleep(Duration::from_secs(120));
        }
        "hold_write" => {
            let conn = open_log_connection(&db, LogRole::Live).expect("open");
            conn.execute_batch("BEGIN IMMEDIATE").expect("begin");
            std::fs::write(&flag, "held").expect("flag");
            std::thread::sleep(Duration::from_secs(120));
        }
        "scrub_live" => {
            let log = open_adapter(&db);
            log.scrub_frame_body([1; 16], 3, "gdpr-forget")
                .expect("scrub");
        }
        "scrub_sealed" => {
            let log = open_adapter(&db);
            log.install_segment_sealer(TestSealer::new())
                .expect("sealer");
            log.scrub_forget_frames(PRINCIPAL).expect("forget");
        }
        "pause_work_copy" | "pause_between_renames" => {
            let log = open_adapter(&db);
            log.install_segment_sealer(TestSealer::new())
                .expect("sealer");
            let step = if mode == "pause_work_copy" {
                scrub_protocol::Step::AfterWorkCopy
            } else {
                scrub_protocol::Step::BetweenRenames
            };
            log.pause_at(step, flag);
            let _ = log.scrub_forget_frames(PRINCIPAL);
        }
        "recover" => {
            let log = open_adapter(&db);
            log.install_segment_sealer(TestSealer::new())
                .expect("sealer");
            let report = log.recover_interrupted_scrubs().expect("recover");
            assert!(report.stalled.is_empty(), "{:?}", report.stalled);
            assert_eq!(report.completed.len(), 1);
        }
        other => panic!("unknown mode {other}"),
    }
}

fn spawn(mode: &str, db: &Path, flag: &Path) -> Child {
    // `module_path!()` begins with the crate name; the harness names a test without it.
    let name = format!(
        "{}::child_process",
        module_path!().split_once("::").map_or("", |(_, rest)| rest)
    );
    Command::new(std::env::current_exe().expect("exe"))
        .args([
            name.as_str(),
            "--exact",
            "--ignored",
            "--test-threads=1",
            "--nocapture",
        ])
        .env(MODE, mode)
        .env(DB, db)
        .env(FLAG, flag)
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("spawn")
}

fn wait_for(path: &Path) {
    let start = Instant::now();
    while !path.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "the child never took its lock"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_exit(child: &mut Child, within: Duration) -> bool {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().expect("wait") {
            return status.success();
        }
        assert!(start.elapsed() < within, "the child did not finish");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_killed_holder_of_the_flock_does_not_leave_a_waiter_hanging() {
    let fx = Fx::dormant();
    let dir = fx.db.parent().expect("dir").to_path_buf();
    let flag = fx.dir.path().join("flag");
    let mut child = spawn("hold_flock", &fx.db, &flag);
    wait_for(&flag);
    assert!(erasure_lock::try_acquire(&dir, Mode::Exclusive)
        .expect("try")
        .is_none());
    child.kill().expect("kill");
    child.wait().expect("reaped");
    let started = Instant::now();
    let lock = erasure_lock::acquire(&dir, Mode::Exclusive).expect("flock after the kill");
    assert!(started.elapsed() < Duration::from_secs(5));
    drop(lock);
}

#[test]
fn a_killed_holder_of_a_write_transaction_does_not_hold_up_a_scrub() {
    let fx = Fx::dormant();
    let row = Row::sentinel(1);
    fx.put(&row);
    let flag = fx.dir.path().join("flag");
    let mut child = spawn("hold_write", &fx.db, &flag);
    wait_for(&flag);
    std::thread::scope(|scope| {
        let scrubbing = scope.spawn(|| fx.log.scrub_frame_body(row.frame_id, 3, "gdpr-forget"));
        std::thread::sleep(Duration::from_millis(300));
        assert!(!scrubbing.is_finished(), "the scrub waits for the writer");
        child.kill().expect("kill");
        child.wait().expect("reaped");
        scrubbing
            .join()
            .expect("thread")
            .expect("the scrub proceeds once the writer is gone");
    });
    assert_scrubbed_row(&fx, &row);
}

fn assert_scrubbed_row(fx: &Fx, row: &Row) {
    super::live::assert_scrubbed(&fx.stored(&row.frame_id));
}

/// While another process holds the flock a scrub in a separate process waits, then proceeds.
#[test]
fn a_live_and_a_sealed_scrub_in_another_process_wait_for_the_flock_and_then_proceed() {
    // Live.
    let fx = Fx::dormant();
    let row = Row::sentinel(1);
    fx.put(&row);
    let dir = fx.db.parent().expect("dir").to_path_buf();
    let shared = erasure_lock::acquire(&dir, Mode::Shared).expect("shared");
    let mut child = spawn("scrub_live", &fx.db, &fx.dir.path().join("unused"));
    std::thread::sleep(Duration::from_millis(1500));
    assert!(
        child.try_wait().expect("wait").is_none(),
        "the scrub waits behind the shared flock"
    );
    drop(shared);
    assert!(wait_exit(&mut child, Duration::from_secs(60)));
    assert_scrubbed_row(&fx, &row);

    // Sealed.
    let s = super::sealed::with_segment(false);
    let dir = s.fx.db.parent().expect("dir").to_path_buf();
    let held = erasure_lock::acquire(&dir, Mode::Exclusive).expect("exclusive");
    let mut child = spawn("scrub_sealed", &s.fx.db, &s.fx.dir.path().join("unused"));
    std::thread::sleep(Duration::from_millis(1500));
    assert!(child.try_wait().expect("wait").is_none());
    assert_eq!(
        s.fx.stored(&s.full.frame_id).payload,
        s.full.payload,
        "nothing was written meanwhile"
    );
    drop(held);
    assert!(wait_exit(&mut child, Duration::from_secs(60)));
    assert_scrubbed_row(&s.fx, &s.full);
}

/// The sealed sweep waits for the flock BEFORE it takes the rotation gate: while it waits, the
/// gate is free. Taking the gate first would hold it behind the flock for as long as the flock
/// is held.
#[test]
fn the_sealed_sweep_waits_for_the_flock_without_holding_the_gate() {
    let s = super::sealed::with_segment(false);
    let dir = s.fx.db.parent().expect("dir").to_path_buf();
    let held = erasure_lock::acquire(&dir, Mode::Exclusive).expect("exclusive");
    std::thread::scope(|scope| {
        let forgetting = scope.spawn(|| s.fx.log.scrub_forget_frames(PRINCIPAL));
        std::thread::sleep(Duration::from_millis(400));
        assert!(!forgetting.is_finished(), "the sweep waits for the flock");
        assert!(
            s.fx.log.rotation_gate.try_lock().is_ok(),
            "and holds nothing that ranks after it while it waits"
        );
        drop(held);
        forgetting.join().expect("thread").expect("forget");
    });
}

#[test]
#[should_panic(expected = "lock order")]
fn taking_the_gate_before_the_flock_is_caught_in_a_test_build() {
    let fx = Fx::dormant();
    let _gate = fx.log.gate();
    let _ = fx.log.erasure_flock();
}

/// A sealed scrub is killed (SIGKILL, nothing runs after it) at `mode`'s step; a fresh process
/// finishes it from what the dead one left on disk.
fn killed_then_recovered_by_another_process(mode: &str) {
    let s = super::sealed::with_segment(false);
    let flag = s.fx.dir.path().join("paused");
    let mut child = spawn(mode, &s.fx.db, &flag);
    wait_for(&flag);
    child.kill().expect("kill");
    child.wait().expect("reaped");
    assert_eq!(
        maos_tlog::op::pending_ops(&s.fx.reader())
            .expect("ops")
            .len(),
        1,
        "the dead process left its operation"
    );
    let mut recovery = spawn("recover", &s.fx.db, &s.fx.dir.path().join("unused"));
    assert!(
        wait_exit(&mut recovery, Duration::from_secs(120)),
        "recovery"
    );
    assert_eq!(s.fx.count("SELECT count(*) FROM tlog_op"), 0);
    let segment = s.fx.log.segment_registry().expect("registry").remove(0);
    let dir = s.fx.log.segments_dir.clone().expect("dir");
    let manifest = std::fs::read(dir.join(segment.manifest_name())).expect("manifest");
    let file = std::fs::read(dir.join(segment.file_name())).expect("segment");
    assert_eq!(segment.manifest_sha256, super::sha256_hex(&manifest));
    let named: serde_json::Value = serde_json::from_slice(&manifest).expect("json");
    assert_eq!(named["file_sha256"], super::sha256_hex(&file));
    super::live::assert_scrubbed(&s.fx.stored(&s.full.frame_id));
    super::live::assert_scrubbed(&s.fx.stored(&s.distillate.frame_id));
    assert_eq!(s.fx.stored(&s.kept.frame_id).payload, s.kept.payload);
    for name in std::fs::read_dir(&dir).expect("dir").flatten() {
        assert!(
            !name.file_name().to_string_lossy().contains("resealing"),
            "no staged leftover: {:?}",
            name.file_name()
        );
    }
}

#[test]
fn a_process_killed_with_the_work_copy_made_is_finished_by_another_process() {
    killed_then_recovered_by_another_process("pause_work_copy");
}

#[test]
fn a_process_killed_between_the_renames_is_finished_by_another_process() {
    killed_then_recovered_by_another_process("pause_between_renames");
}
