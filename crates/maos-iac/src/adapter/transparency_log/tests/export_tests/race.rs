//! Publication against a scrub from another process, and what a killed exporter leaves behind.
//!
//! The exporter runs in this process and stops, through the observer, immediately before and
//! immediately after it takes the shared erasure flock; the scrub runs in a child process (this test
//! binary run again on one `#[ignore]`d test, which does nothing unless the parent set the
//! environment) so the two really are two processes. A killed holder releases its flock with its
//! process, so no waiter hangs.

use super::super::scrub_tests::{open_adapter, PAYLOAD};
use super::*;
use std::cell::RefCell;
use std::os::unix::fs::PermissionsExt;
use std::process::{Child, Command, Stdio};
use std::time::Instant;

const MODE: &str = "EXPORT_TEST_MODE";
const DB: &str = "EXPORT_TEST_DB";
const FLAG: &str = "EXPORT_TEST_FLAG";
const FRAME: &str = "EXPORT_TEST_FRAME";
const OUT: &str = "EXPORT_TEST_OUT";
const STAGE: &str = "EXPORT_TEST_STAGE";

/// The body of every child. Run only by [`spawn`].
#[test]
#[ignore = "a child process of the export race tests"]
fn child_process() {
    let Ok(mode) = std::env::var(MODE) else {
        return;
    };
    let db = PathBuf::from(std::env::var(DB).expect("db"));
    match mode.as_str() {
        "scrub" => {
            let frame: u8 = std::env::var(FRAME)
                .expect("frame")
                .parse()
                .expect("number");
            let log = open_adapter(&db);
            log.scrub_frame_body([frame; 16], 3, "gdpr-forget")
                .expect("scrub");
        }
        "export" => {
            let flag = PathBuf::from(std::env::var(FLAG).expect("flag"));
            let dir = db.parent().expect("dir").to_path_buf();
            let log = open_adapter(&db);
            match log
                .start_evidence(EvidenceMode::Attach, Key::new(&dir), &|| Ok(()))
                .expect("attach")
            {
                EvidenceStart::Running { .. } => {}
                other => panic!("the child could not attach: {other:?}"),
            }
            let at = match std::env::var(STAGE).expect("stage").as_str() {
                "partial" => ExportStage::PartialWritten,
                "locked" => ExportStage::AfterSharedLock,
                other => panic!("unknown stage {other}"),
            };
            let pause = move |stage: ExportStage, _attempt: u32| {
                if stage == at {
                    std::fs::write(&flag, "paused").expect("flag");
                    std::thread::sleep(Duration::from_secs(300));
                }
            };
            let check_db = db.clone();
            let check = move |note: &[u8]| check_from_store(&check_db, note);
            let mut request =
                ExportRequest::new(PathBuf::from(std::env::var(OUT).expect("out")), &check);
            request.wait = Duration::ZERO;
            request.observer = Some(&pause);
            let _ = log.export_evidence(&request);
        }
        other => panic!("unknown mode {other}"),
    }
}

fn spawn(mode: &str, db: &Path, envs: &[(&str, String)]) -> Child {
    let name = format!(
        "{}::child_process",
        module_path!().split_once("::").map_or("", |(_, rest)| rest)
    );
    let mut command = Command::new(std::env::current_exe().expect("exe"));
    command
        .args([
            name.as_str(),
            "--exact",
            "--ignored",
            "--test-threads=1",
            "--nocapture",
        ])
        .env(MODE, mode)
        .env(DB, db)
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    for (key, value) in envs {
        command.env(key, value);
    }
    command.spawn().expect("spawn")
}

fn wait_for(path: &Path) {
    let started = Instant::now();
    while !path.exists() {
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "the child never reached {}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_exit(child: &mut Child, within: Duration) -> bool {
    let started = Instant::now();
    loop {
        if child.try_wait().expect("wait").is_some() {
            return true;
        }
        if started.elapsed() >= within {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A scrub of frame `[n; 16]` in another process, to its end.
fn scrub_in_child(db: &Path, n: u8) {
    let mut child = spawn("scrub", db, &[(FRAME, n.to_string())]);
    assert!(
        wait_exit(&mut child, Duration::from_secs(60)),
        "the scrub did not finish"
    );
    assert!(child.wait().expect("status").success(), "the scrub failed");
}

fn started(n: u8) -> Ex {
    let ex = Ex::new();
    ex.put(1..=n);
    ex.start();
    ex.settle();
    ex
}

#[test]
fn a_scrub_that_completes_before_the_shared_lock_discards_the_bundle_and_the_retry_ships_the_scrub()
{
    let ex = started(4);
    let db = ex.fx.db.clone();
    let observe = |stage: ExportStage, attempt: u32| {
        if stage == ExportStage::BeforeSharedLock && attempt == 1 {
            scrub_in_child(&db, 2);
        }
    };
    let outcome = ex
        .export_opts(
            "bundle",
            Opts {
                observer: Some(&observe),
                ..Opts::default()
            },
        )
        .expect("export");
    assert_eq!(outcome.attempts, 2, "the first bundle was discarded");
    let bundle = ex.bundle("bundle");
    let row = bundle
        .rows()
        .into_iter()
        .find(|r| r["id"] == 2)
        .expect("row 2");
    assert!(
        row.get("pc").is_some() && row.get("salt").is_none(),
        "{row}"
    );
    assert!(
        !contains(&bundle.everything(), &format!("{PAYLOAD}-2")),
        "no pre-scrub payload is published after the scrub completed"
    );
    assert!(!ex.out.join("bundle.partial").exists());
}

#[test]
fn two_erasures_in_a_row_end_in_raced_erasure_and_no_bundle() {
    let ex = started(4);
    let db = ex.fx.db.clone();
    let observe = |stage: ExportStage, attempt: u32| {
        if stage == ExportStage::BeforeSharedLock {
            scrub_in_child(&db, u8::try_from(attempt).expect("attempt") + 1);
        }
    };
    let error = ex
        .export_opts(
            "bundle",
            Opts {
                observer: Some(&observe),
                ..Opts::default()
            },
        )
        .expect_err("raced twice");
    assert_eq!(error.code(), "evidence_export_raced_erasure", "{error}");
    ex.assert_nothing_left();
}

#[test]
fn a_sealed_operation_that_becomes_pending_before_the_lock_discards_the_bundle() {
    let ex = started(4);
    let db = ex.fx.db.clone();
    let observe = |stage: ExportStage, attempt: u32| {
        if stage == ExportStage::BeforeSharedLock && attempt == 1 {
            let conn = open_log_connection(&db, LogRole::Segment).expect("writer");
            maos_tlog::op::insert_op(
                &conn,
                &maos_tlog::op::NewOp {
                    seq: 1,
                    first_id: 1,
                    last_id: 2,
                    intent_id: None,
                    replacements: b"x",
                    staged_names: "a\nb\nc",
                    started_ns: 0,
                },
            )
            .expect("a pending sealed operation");
        }
    };
    let error = ex
        .export_opts(
            "bundle",
            Opts {
                observer: Some(&observe),
                ..Opts::default()
            },
        )
        .expect_err("the operation is pending when the lock is taken");
    assert!(
        matches!(
            error.code(),
            "evidence_export_raced_erasure" | "evidence_export_erasure_open"
        ),
        "{error}"
    );
    ex.assert_nothing_left();
}

#[test]
fn a_scrub_that_starts_after_the_lock_waits_for_the_rename_and_the_bundle_holds_the_pre_scrub_row()
{
    let ex = started(4);
    let db = ex.fx.db.clone();
    let child: RefCell<Option<Child>> = RefCell::new(None);
    let observe = |stage: ExportStage, _attempt: u32| {
        if stage == ExportStage::AfterSharedLock {
            let mut scrub = spawn("scrub", &db, &[(FRAME, "2".to_owned())]);
            // It needs the flock exclusively and the exporter holds it shared: it waits.
            assert!(
                !wait_exit(&mut scrub, Duration::from_millis(1500)),
                "a scrub ran while the exporter held the publication lock"
            );
            *child.borrow_mut() = Some(scrub);
        }
        if stage == ExportStage::Published {
            assert!(ex.out.join("bundle").is_dir(), "the rename came first");
        }
    };
    let outcome = ex
        .export_opts(
            "bundle",
            Opts {
                observer: Some(&observe),
                ..Opts::default()
            },
        )
        .expect("export");
    assert_eq!(outcome.attempts, 1);
    let bundle = ex.bundle("bundle");
    let row = bundle
        .rows()
        .into_iter()
        .find(|r| r["id"] == 2)
        .expect("row 2");
    assert!(
        row.get("salt").is_some(),
        "the bundle holds the pre-scrub row: {row}"
    );
    let mut scrub = child.borrow_mut().take().expect("the scrub was started");
    assert!(
        wait_exit(&mut scrub, Duration::from_secs(60)),
        "the scrub did not follow the rename"
    );
    assert!(scrub.wait().expect("status").success());
    assert!(
        !String::from_utf8_lossy(&ex.fx.stored(&[2; 16]).payload).contains(PAYLOAD),
        "and then the scrub ran"
    );
}

#[test]
fn a_killed_exporter_holding_the_lock_does_not_hang_a_scrub_and_its_partial_is_removed() {
    let ex = started(4);
    // The exporter in the child process takes the cycle lock itself.
    ex.fx.log.release_cycle_lock();
    let flag = ex.fx.dir.path().join("paused");
    let mut exporter = spawn(
        "export",
        &ex.fx.db,
        &[
            (FLAG, flag.display().to_string()),
            (OUT, ex.out.join("bundle").display().to_string()),
            (STAGE, "locked".to_owned()),
        ],
    );
    wait_for(&flag);
    let partial = ex.out.join("bundle.partial");
    assert_eq!(
        std::fs::metadata(&partial)
            .expect("partial")
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    let mut scrub = spawn("scrub", &ex.fx.db, &[(FRAME, "3".to_owned())]);
    assert!(
        !wait_exit(&mut scrub, Duration::from_millis(1000)),
        "the scrub waits for the exporter"
    );
    exporter.kill().expect("kill the exporter");
    exporter.wait().expect("reaped");
    assert!(
        wait_exit(&mut scrub, Duration::from_secs(60)),
        "a killed holder left a waiter hanging"
    );
    assert!(!ex.out.join("bundle").exists(), "nothing was ever public");
    assert!(
        partial.exists(),
        "the dead exporter's partial is still there"
    );
    assert_eq!(ex.fx.log.remove_stale_export_partials().expect("clean"), 1);
    ex.assert_nothing_left();
}

#[test]
fn a_killed_exporters_tar_partial_is_private_and_the_next_export_removes_it() {
    let ex = started(3);
    ex.fx.log.release_cycle_lock();
    let flag = ex.fx.dir.path().join("paused");
    let mut exporter = spawn(
        "export",
        &ex.fx.db,
        &[
            (FLAG, flag.display().to_string()),
            (OUT, ex.out.join("dead.tar").display().to_string()),
            (STAGE, "partial".to_owned()),
        ],
    );
    wait_for(&flag);
    exporter.kill().expect("kill");
    exporter.wait().expect("reaped");
    let partial = ex.out.join("dead.tar.partial");
    assert_eq!(
        std::fs::metadata(&partial)
            .expect("partial")
            .permissions()
            .mode()
            & 0o777,
        0o600,
        "the dead exporter's file was never readable by anyone else"
    );
    assert!(!ex.out.join("dead.tar").exists());
    // The next export (a new process takes the cycle lock again) removes what the dead one left.
    ex.start();
    ex.export("next").expect("the next export");
    assert!(
        !partial.exists(),
        "the stale partial survived the next export"
    );
    assert!(ex.out.join("next").is_dir());
}

#[test]
fn a_live_exporters_partial_is_not_removed_by_a_cleaner() {
    let ex = started(3);
    let observe = |stage: ExportStage, _attempt: u32| {
        if stage == ExportStage::PartialWritten {
            assert_eq!(
                ex.fx.log.remove_stale_export_partials().expect("clean"),
                0,
                "a running exporter's artifacts are not stale"
            );
            assert!(ex.out.join("bundle.partial").exists());
        }
    };
    ex.export_opts(
        "bundle",
        Opts {
            observer: Some(&observe),
            ..Opts::default()
        },
    )
    .expect("export");
}
