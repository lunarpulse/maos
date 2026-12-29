//! Story 36.2-D: activation, the signer-state comparison, resume, new origin, checkpoint
//! retention, the store-side `since` answer, the backfill receipt, the backlog pace and the
//! cycle's crash and interference cases, on a temporary database with a manual clock.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use rusqlite::Connection;
use sha2::{Digest, Sha256};

use crate::activate::{activate, install_triggers, missing_triggers, new_origin, Activation, Step};
use crate::continuity::{inspect, reconcile_ahead, BreakCase, Inspection};
use crate::cycle_lock::try_acquire;
use crate::prune::{prune_checkpoints, DAY_NS};
use crate::receipt::{body_of_line, hex};
use crate::resume::{resume, Abandon, ResumeError, ResumeHead};
use crate::schema::{CHECKPOINT_ROW_BYTES, ROW_OVERHEAD_BYTES};
use crate::signer_state::{self, Head, Phase, ReadOutcome, SignerState};
use crate::since::{answer, answer_for, Since, StoredCheckpoint, Unavailable};
use crate::testkit::{expected_root, FakeSigner, HostRows, SeqSalts, TestHost, LOG_ID};
use crate::{
    mark_backfill_done, open_log_connection, read_state, verify_consistency, CycleError,
    CycleReport, Cycler, ExpiredRange, Frontier, Hash, KeySignature, LeafSource, LogRole, Purpose,
    SignedHead, Signer, StoreLeaves,
};

// ── helpers ─────────────────────────────────────────────────────────────────

/// A signer that writes the signer state file the way the Host's does, and can be told to die
/// between the checkpoint transaction and that write.
pub(super) struct FileSigner {
    dir: PathBuf,
    fail_persist: Cell<bool>,
    receipts: RefCell<Vec<String>>,
}

impl FileSigner {
    pub(super) fn new(host: &TestHost) -> Self {
        Self {
            dir: host.dir.path().to_path_buf(),
            fail_persist: Cell::new(false),
            receipts: RefCell::new(Vec::new()),
        }
    }
}

impl Signer for FileSigner {
    fn sign(&self, purpose: Purpose<'_>, message: &[u8]) -> Result<Vec<KeySignature>, String> {
        if matches!(purpose, Purpose::Receipt { .. }) {
            self.receipts
                .borrow_mut()
                .push(String::from_utf8_lossy(message).into_owned());
        }
        Ok(vec![KeySignature {
            public_key: [9; 32],
            signature: [1; 64],
        }])
    }

    fn persist_state(&self, head: &SignedHead<'_>) -> Result<(), String> {
        if self.fail_persist.get() {
            return Err("killed before the signer state was written".into());
        }
        let ReadOutcome::State(mut state) = signer_state::read(&self.dir) else {
            return Err("no signer state".into());
        };
        state.phase = Phase::Active;
        state.last = Some(Head {
            size: head.size,
            root: *head.root,
            frontier: head.frontier.to_vec(),
        });
        signer_state::write(&self.dir, &state).map_err(|e| e.to_string())
    }
}

fn dir_of(host: &TestHost) -> PathBuf {
    host.dir.path().to_path_buf()
}

fn highest(host: &TestHost) -> i64 {
    host.writer
        .query_row(
            "SELECT coalesce(max(rowid), 0) FROM transparency_log",
            [],
            |r| r.get(0),
        )
        .expect("max id")
}

fn activate_with(
    host: &mut TestHost,
    id: [u8; 16],
    stop: Option<Step>,
) -> Result<Activation, CycleError> {
    let high = highest(host);
    let dir = dir_of(host);
    activate(&mut host.writer, &dir, id, &mut || Ok(high), &mut |step| {
        if Some(step) == stop {
            Err(CycleError::Host("killed".into()))
        } else {
            Ok(())
        }
    })
}

fn cycle(
    host: &mut TestHost,
    window_rows: usize,
    signer: &dyn Signer,
) -> Result<CycleReport, CycleError> {
    let mut cycler = Cycler::with_window_rows(window_rows);
    let mut salts = SeqSalts::new(0, host);
    let clock = host.clock.clone();
    cycler.run(host, signer, &*clock, &mut salts)
}

/// A store with `rows` rows, activated by the test kit with the signer marker written, and one
/// cycle done: a backfill receipt and a head of size `rows`.
fn built(rows: i64) -> (TestHost, FileSigner) {
    let mut host = TestHost::dormant();
    host.insert_rows("transparency_log", 1..=rows);
    host.activate(rows);
    signer_state::write(host.dir.path(), &SignerState::bootstrap(LOG_ID)).expect("marker");
    let signer = FileSigner::new(&host);
    cycle(&mut host, 10, &signer).expect("cycle");
    (host, signer)
}

/// A head that is internally consistent but is not the tree of any log in these tests.
fn fake_head(size: u64) -> Head {
    let mut frontier = Frontier::new();
    for i in 0..size {
        frontier.append_leaf([(i as u8) ^ 0x55; 32]);
    }
    Head {
        size,
        root: frontier.root(),
        frontier: frontier.to_bytes(),
    }
}

fn state_file(host: &TestHost) -> SignerState {
    match signer_state::read(host.dir.path()) {
        ReadOutcome::State(state) => state,
        other => panic!("{other:?}"),
    }
}

fn is_break(host: &TestHost, case: BreakCase) -> bool {
    matches!(
        inspect(&host.writer, host.dir.path()),
        Ok(Inspection::Broken(b)) if b.case == case
    )
}

struct NoLeaves;

impl LeafSource for NoLeaves {
    fn leaf_hashes(&self, _start: u64, _len: u64) -> Result<Vec<Hash>, CycleError> {
        Err(CycleError::Host("no leaves are read in this case".into()))
    }
}

// ── activation ──────────────────────────────────────────────────────────────

#[test]
fn activation_writes_marker_then_store_then_triggers_and_a_kill_after_each_continues_with_one_log_id(
) {
    for stop in [
        Step::MarkerDurable,
        Step::StoreCreated,
        Step::TriggersInstalled,
    ] {
        let mut host = TestHost::dormant();
        host.insert_rows("transparency_log", 1..=5);
        assert!(activate_with(&mut host, LOG_ID, Some(stop)).is_err());

        // What a kill after that step leaves: the marker always, the store from the second step
        // on, the triggers after the third.
        let marker = state_file(&host);
        assert_eq!((marker.phase, marker.log_id), (Phase::Bootstrap, LOG_ID));
        let store = read_state(&host.writer).expect("read").is_some();
        assert_eq!(store, stop != Step::MarkerDurable, "{stop:?}");
        let armed = missing_triggers(&host.writer).expect("triggers").is_empty();
        assert_eq!(armed, stop == Step::TriggersInstalled, "{stop:?}");
        assert!(matches!(
            inspect(&host.writer, host.dir.path()),
            Ok(Inspection::Interrupted {
                marker_durable: true,
                ..
            })
        ));

        // The restart offers another id and keeps the recorded one.
        let again = activate_with(&mut host, [9; 16], None).expect("continues");
        assert_eq!((again.log_id, again.continued), (LOG_ID, true));
        let state = host.state();
        assert_eq!(
            (state.log_id, state.backfill_target_id, state.signed_size),
            (LOG_ID, 5, None)
        );
        assert!(missing_triggers(&host.writer).expect("triggers").is_empty());
    }

    // A first activation, and one whose marker was lost before the store existed.
    let mut fresh = TestHost::dormant();
    let first = activate_with(&mut fresh, LOG_ID, None).expect("first activation");
    assert_eq!(
        (first.continued, first.backfill_target_id, first.log_id),
        (false, 0, LOG_ID)
    );
    let mut lost = TestHost::dormant();
    lost.activate(0);
    let restarted = activate_with(&mut lost, [3; 16], None).expect("marker first again");
    assert_eq!((restarted.log_id, restarted.continued), ([3; 16], true));
    assert_eq!(state_file(&lost).log_id, [3; 16]);
}

#[test]
fn the_first_head_promotes_bootstrap_to_active_and_a_database_ahead_of_the_file_is_settled() {
    let mut host = TestHost::dormant();
    host.insert_rows("transparency_log", 1..=300);
    host.activate(300);
    signer_state::write(host.dir.path(), &SignerState::bootstrap(LOG_ID)).expect("marker");
    let signer = FileSigner::new(&host);

    // A kill between the first head's transaction and the signer file write.
    signer.fail_persist.set(true);
    let outcome = cycle(&mut host, 100, &signer);
    assert!(matches!(
        outcome,
        Err(CycleError::SignerStatePending { .. })
    ));
    assert_eq!(host.state().signed_size, Some(300));
    assert_eq!(state_file(&host).phase, Phase::Bootstrap);

    let Ok(Inspection::DatabaseAhead { signer: file, db }) = inspect(&host.reader, host.dir.path())
    else {
        panic!("the database is ahead of the file");
    };
    let leaves = StoreLeaves {
        conn: &host.reader,
        rows: HostRows(&host.reader),
    };
    let next = reconcile_ahead(&host.reader, &file, &db, &leaves)
        .expect("reconcile")
        .expect("the database reproduces its head");
    assert_eq!(next.phase, Phase::Active);
    assert_eq!(next.last.as_ref().map(|h| h.size), Some(300));
    signer_state::write(host.dir.path(), &next).expect("advance the file");
    assert!(matches!(
        inspect(&host.reader, host.dir.path()),
        Ok(Inspection::Healthy(_))
    ));

    // A later head signs and records itself; the file always equals the database.
    signer.fail_persist.set(false);
    host.insert_rows("transparency_log", 301..=330);
    cycle(&mut host, 100, &signer).expect("steady cycle");
    assert_eq!(state_file(&host).last.map(|h| h.size), Some(330));
    assert_eq!(host.state().signed_size, Some(330));
}

#[test]
fn only_the_five_signer_cases_break_continuity_and_every_other_state_reconciles() {
    let healthy = || built(40).0;
    let dir_state = |host: &TestHost| host.dir.path().join(signer_state::SIGNER_STATE_NAME);

    // Healthy, and the database ahead of the file: nothing is broken.
    let host = healthy();
    assert!(matches!(
        inspect(&host.writer, host.dir.path()),
        Ok(Inspection::Healthy(_))
    ));
    let mut behind = state_file(&host);
    behind.last = Some(fake_head(20));
    signer_state::write(host.dir.path(), &behind).expect("older head");
    assert!(matches!(
        inspect(&host.writer, host.dir.path()),
        Ok(Inspection::DatabaseAhead { .. })
    ));

    // The signer ahead of the database.
    let host = healthy();
    let mut ahead = state_file(&host);
    ahead.last = Some(fake_head(80));
    signer_state::write(host.dir.path(), &ahead).expect("ahead");
    assert!(is_break(&host, BreakCase::SignerAhead));

    // The same size under another root.
    let host = healthy();
    let mut other = state_file(&host);
    other.last = Some(fake_head(40));
    signer_state::write(host.dir.path(), &other).expect("other root");
    assert!(is_break(&host, BreakCase::SameSizeOtherRoot));

    // The file absent, torn and corrupt.
    let host = healthy();
    std::fs::remove_file(dir_state(&host)).expect("remove");
    assert!(is_break(&host, BreakCase::SignerAbsent));
    let host = healthy();
    let text = std::fs::read_to_string(dir_state(&host)).expect("read");
    std::fs::write(
        dir_state(&host),
        text.replacen("last_size=40", "last_size=41", 1),
    )
    .expect("tear");
    assert!(is_break(&host, BreakCase::SignerTorn));
    let host = healthy();
    std::fs::write(dir_state(&host), "garbage\n").expect("corrupt");
    assert!(is_break(&host, BreakCase::SignerCorrupt));

    // The tree store gone while the signer is active: a break, and no second backfill.
    let mut host = healthy();
    host.writer
        .execute_batch("DROP TABLE tlog_state")
        .expect("reset the store");
    assert!(is_break(&host, BreakCase::StateAbsent));
    assert!(matches!(
        activate_with(&mut host, [5; 16], None),
        Err(CycleError::Continuity(_))
    ));
    assert!(read_state(&host.writer).expect("read").is_none());
    assert_eq!(state_file(&host).log_id, LOG_ID);
}

#[test]
fn a_database_that_does_not_reproduce_its_signed_root_is_not_reconciled() {
    let mut host = TestHost::dormant();
    host.insert_rows("transparency_log", 1..=300);
    host.activate(300);
    signer_state::write(host.dir.path(), &SignerState::bootstrap(LOG_ID)).expect("marker");
    let signer = FileSigner::new(&host);
    signer.fail_persist.set(true);
    assert!(cycle(&mut host, 100, &signer).is_err());

    // A covered row replaced behind the Host's back.
    host.writer
        .execute(
            "UPDATE transparency_log SET payload_redacted = x'00' WHERE rowid = 2",
            [],
        )
        .expect("replace a row");
    let Ok(Inspection::DatabaseAhead { signer: file, db }) = inspect(&host.reader, host.dir.path())
    else {
        panic!("the database is ahead of the file");
    };
    let leaves = StoreLeaves {
        conn: &host.reader,
        rows: HostRows(&host.reader),
    };
    let refused = reconcile_ahead(&host.reader, &file, &db, &leaves)
        .expect("reconcile runs")
        .expect_err("a changed row does not reproduce the root");
    assert_eq!(refused.case, BreakCase::NotAnExtension);
}

// ── resume and new origin ───────────────────────────────────────────────────

pub(super) fn two_heads() -> (TestHost, FileSigner, Hash, String) {
    let mut host = TestHost::dormant();
    host.insert_rows("transparency_log", 1..=2100);
    host.activate(2100);
    signer_state::write(host.dir.path(), &SignerState::bootstrap(LOG_ID)).expect("marker");
    let signer = FileSigner::new(&host);
    let mut cycler = Cycler::with_window_rows(500);
    let mut salts = SeqSalts::new(0, &host);
    let clock = host.clock.clone();
    let calls = Cell::new(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() > 3
    };
    cycler
        .run_until(&mut host, &signer, &*clock, &mut salts, &stop)
        .expect("three windows");
    cycler
        .run(&mut host, &signer, &*clock, &mut salts)
        .expect("the rest");
    assert_eq!(host.checkpoint_sizes(), vec![1500, 2100]);
    let (root, note): (Vec<u8>, String) = host
        .writer
        .query_row(
            "SELECT root, note FROM tlog_checkpoint WHERE size = 1500",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("head 1500");
    (
        host,
        signer,
        Hash::try_from(root.as_slice()).expect("32"),
        note,
    )
}

#[test]
fn resume_rewinds_abandons_and_the_next_cycle_leafs_the_same_positions_again() {
    let (mut host, signer, root, note) = two_heads();
    let old_root = host.state().frontier.root();
    let dir = dir_of(&host);
    let head = ResumeHead {
        log_id: LOG_ID,
        size: 1500,
        root,
        note: &note,
    };
    let leaves = StoreLeaves {
        conn: &host.reader,
        rows: HostRows(&host.reader),
    };

    // Below the latest signed size it refuses without the flag, and changes nothing.
    let refused = resume(
        &mut host.writer,
        &dir,
        &head,
        Abandon {
            later_heads: false,
            witnessed: false,
        },
        &leaves,
        &signer,
        5,
    );
    assert!(matches!(
        refused,
        Err(ResumeError::WouldAbandon {
            resumed: 1500,
            latest: 2100
        })
    ));
    assert_eq!(host.state().leaf_count, 2100);

    let done = resume(
        &mut host.writer,
        &dir,
        &head,
        Abandon {
            later_heads: true,
            witnessed: false,
        },
        &leaves,
        &signer,
        5,
    )
    .expect("resume");
    assert_eq!((done.resumed_size, done.abandoned), (1500, 1));
    assert_eq!(done.last_abandoned.map(|(size, _)| size), Some(2100));
    assert_eq!(host.checkpoint_sizes(), vec![1500]);
    let abandoned: i64 = host
        .writer
        .query_row("SELECT size FROM tlog_checkpoint_abandoned", [], |r| {
            r.get(0)
        })
        .expect("abandoned head");
    assert_eq!(abandoned, 2100);
    let state = host.state();
    assert_eq!(
        (state.leaf_count, state.signed_size, host.count("tlog_node")),
        (1500, Some(1500), 1)
    );
    let file = state_file(&host);
    assert_eq!(
        (file.phase, file.last.map(|h| h.size)),
        (Phase::Active, Some(1500))
    );

    // The signed receipt binds the resumed and the last abandoned head.
    let line: String = host
        .writer
        .query_row(
            "SELECT body FROM tlog_receipt WHERE kind = 'resume'",
            [],
            |r| r.get(0),
        )
        .expect("receipt");
    let body = body_of_line(&line).expect("body");
    assert!(body.starts_with("maos.receipt.resume.v1\n"), "{body}");
    assert!(body.contains("resumed_size=1500\n") && body.contains("abandoned_size=2100\n"));
    assert!(body.contains("signed_at_size=1500\n"));

    // The next cycle leafs the same positions again from the stored salts: no UNIQUE error, no
    // fresh salt, the same root, and the head above the resume is signed anew.
    let mut cycler = Cycler::with_window_rows(500);
    let mut salts = SeqSalts::new(10_000, &host);
    let clock = host.clock.clone();
    cycler
        .run(&mut host, &signer, &*clock, &mut salts)
        .expect("redo");
    assert_eq!(salts.next, 10_000);
    assert_eq!(host.state().frontier.root(), old_root);
    assert_eq!(host.checkpoint_sizes(), vec![1500, 2100]);
}

#[test]
fn a_forged_or_unreachable_head_is_refused() {
    let (mut host, signer) = built(30);
    let dir = dir_of(&host);
    let leaves = StoreLeaves {
        conn: &host.reader,
        rows: HostRows(&host.reader),
    };
    let forged = ResumeHead {
        log_id: LOG_ID,
        size: 20,
        root: [7; 32],
        note: "forged",
    };
    assert!(matches!(
        resume(
            &mut host.writer,
            &dir,
            &forged,
            Abandon {
                later_heads: true,
                witnessed: false
            },
            &leaves,
            &signer,
            1
        ),
        Err(ResumeError::NotReproduced(_))
    ));
    let beyond = ResumeHead {
        log_id: LOG_ID,
        size: 500,
        root: [7; 32],
        note: "beyond",
    };
    assert!(matches!(
        resume(
            &mut host.writer,
            &dir,
            &beyond,
            Abandon {
                later_heads: true,
                witnessed: false
            },
            &leaves,
            &signer,
            1
        ),
        Err(ResumeError::NotReproduced(_))
    ));
    assert_eq!(host.state().leaf_count, 30);
}

#[test]
fn new_origin_keeps_and_marks_the_old_state_and_mints_a_new_log_id() {
    let (mut host, signer) = built(30);
    let dir = dir_of(&host);
    let done = new_origin(&mut host.writer, &dir, [7; 16], &mut || Ok(30), &mut |_| {
        Ok(())
    })
    .expect("new origin");
    assert_eq!(done.old_log_id, Some(LOG_ID));
    assert_ne!(done.activation.log_id, LOG_ID);

    let retired = signer_state::read_path(&dir.join(signer_state::retired_name(&LOG_ID)));
    assert!(matches!(
        &retired,
        ReadOutcome::State(s) if s.retired && s.last.as_ref().map(|h| h.size) == Some(30)
    ));
    let marker = state_file(&host);
    assert_eq!((marker.phase, marker.log_id), (Phase::Bootstrap, [7; 16]));
    let state = host.state();
    assert_eq!(
        (state.log_id, state.backfill_done, state.leaf_count),
        ([7; 16], false, 0)
    );

    // The old origin cannot be minted again.
    assert!(new_origin(
        &mut host.writer,
        &dir,
        [7; 16],
        &mut || Ok(30),
        &mut |_| Ok(())
    )
    .is_err());

    // The backfill runs under the new id with a new receipt.
    cycle(&mut host, 10, &signer).expect("backfill");
    assert_eq!(host.count("tlog_receipt"), 1);
    let note: String = host
        .writer
        .query_row("SELECT note FROM tlog_checkpoint", [], |r| r.get(0))
        .expect("note");
    assert!(note.starts_with(&format!("maos/tlog/v1/{}\n", hex(&[7; 16]))));
}

// ── retention and the store-side answer ─────────────────────────────────────

pub(super) fn put_checkpoint(host: &TestHost, size: i64, signed_at_ns: i64) {
    host.writer
        .execute(
            "INSERT INTO tlog_checkpoint (size, root, note, signed_at_ns)
             VALUES (?1, zeroblob(32), 'n', ?2)",
            [size, signed_at_ns],
        )
        .expect("checkpoint");
}

#[test]
fn checkpoints_are_kept_for_seven_days_then_one_per_utc_day() {
    let host = TestHost::active(0, 0);
    let day = DAY_NS;
    let now = 100 * day;
    // Two on day 80 and one on day 81 (old); three inside the last 7 days.
    for (size, at) in [
        (1, 80 * day + 3_600_000_000_000),
        (2, 80 * day + 7_200_000_000_000),
        (3, 81 * day),
        (4, 95 * day),
        (5, 96 * day),
        (6, 99 * day),
    ] {
        put_checkpoint(&host, size, at);
    }
    host.writer
        .execute("UPDATE tlog_state SET store_bytes = 10000", [])
        .expect("counter");
    let mut host = host;
    assert_eq!(prune_checkpoints(&mut host.writer, now).expect("prune"), 1);
    assert_eq!(host.checkpoint_sizes(), vec![2, 3, 4, 5, 6]);
    assert_eq!(
        host.state().store_bytes,
        10_000 - (CHECKPOINT_ROW_BYTES + 1 + ROW_OVERHEAD_BYTES)
    );
    assert_eq!(prune_checkpoints(&mut host.writer, now).expect("again"), 0);
}

#[test]
fn the_store_answers_a_request_for_proof_or_says_why_it_cannot() {
    let mut host = TestHost::dormant();
    host.insert_rows("transparency_log", 1..=60);
    host.activate(60);
    signer_state::write(host.dir.path(), &SignerState::bootstrap(LOG_ID)).expect("marker");
    let signer = FileSigner::new(&host);
    let mut cycler = Cycler::with_window_rows(20);
    let mut salts = SeqSalts::new(0, &host);
    let clock = host.clock.clone();
    let calls = Cell::new(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() > 1
    };
    cycler
        .run_until(&mut host, &signer, &*clock, &mut salts, &stop)
        .expect("one window");
    cycler
        .run(&mut host, &signer, &*clock, &mut salts)
        .expect("the rest");
    assert_eq!(host.checkpoint_sizes(), vec![20, 60]);
    host.writer
        .execute(
            "INSERT INTO tlog_checkpoint_abandoned (size, root, note, signed_at_ns)
             VALUES (30, zeroblob(32), 'n', 1)",
            [],
        )
        .expect("abandoned");

    let leaves = StoreLeaves {
        conn: &host.reader,
        rows: HostRows(&host.reader),
    };
    match answer(&host.reader, 20, &leaves).expect("answer") {
        Since::Proof {
            earlier,
            head,
            consistency,
        } => {
            assert_eq!((earlier.size, head.size), (20, 60));
            assert!(verify_consistency(
                20,
                60,
                &earlier.root,
                &head.root,
                &consistency
            ));
        }
        other => panic!("{other:?}"),
    }
    let why = |size| match answer(&host.reader, size, &NoLeaves).expect("answer") {
        Since::Unavailable(why) => why,
        other => panic!("{other:?}"),
    };
    assert_eq!(why(30), Unavailable::Abandoned);
    assert_eq!(
        why(7),
        Unavailable::UnknownOrPruned,
        "a size no table holds"
    );
    assert_eq!(why(25), Unavailable::UnknownOrPruned, "a size never signed");
    assert_eq!(why(61), Unavailable::UnknownOrPruned, "above the head");
}

// ── the cycle: receipt, pace, faults ────────────────────────────────────────

#[test]
fn a_backfill_signs_exactly_one_receipt_and_ends_in_the_same_transaction() {
    let mut host = TestHost::dormant();
    host.insert_rows("transparency_log", 11..=30);
    host.activate(30);
    host.expired = vec![ExpiredRange {
        first_id: 1,
        last_id: 10,
        manifest_sha256: [7; 32],
    }];
    let signer = FakeSigner::new(&host);
    let mut cycler = Cycler::with_window_rows(8);
    let mut salts = SeqSalts::new(0, &host);
    let clock = host.clock.clone();
    let report = cycler
        .run(&mut host, &signer, &*clock, &mut salts)
        .expect("backfill");
    assert!(report.backfill_receipt);
    assert_eq!(host.count("tlog_receipt"), 1);
    assert!(host.state().backfill_done);

    // One gap leaf (ids 1 to 10) and 20 rows: 21 leaves, and the digest of the one reason-1 gap.
    let mut digest = Sha256::new();
    digest.update(0u64.to_be_bytes());
    digest.update(0u64.to_be_bytes());
    digest.update(10u64.to_be_bytes());
    digest.update([1u8]);
    digest.update([7u8; 32]);
    let gaps: Hash = digest.finalize().into();
    assert_eq!(
        signer.receipts.borrow().as_slice(),
        [format!(
            "maos.receipt.backfill.v1\nlog_id={}\nleaf_count_at_backfill=21\ngaps_sha256={}\n\
             signed_at_size=21\n",
            hex(&LOG_ID),
            hex(&gaps)
        )]
    );
    // A second cycle signs no second receipt.
    host.insert_row("transparency_log", 31, "late");
    let again = cycler
        .run(&mut host, &signer, &*clock, &mut salts)
        .expect("steady");
    assert!(!again.backfill_receipt);
    assert_eq!(host.count("tlog_receipt"), 1);
    assert_eq!(signer.violations.get(), 0);
}

#[test]
fn a_steady_backlog_of_more_than_16_windows_paces_by_the_backfill_gap() {
    let sleeps = |rows: i64| {
        let mut host = TestHost::active(rows, 0);
        mark_backfill_done(&host.writer).expect("done");
        host.read_cost = Duration::from_millis(5);
        let signer = FakeSigner::new(&host);
        let mut cycler = Cycler::with_window_rows(2);
        let mut salts = SeqSalts::new(0, &host);
        let clock = host.clock.clone();
        cycler
            .run(&mut host, &signer, &*clock, &mut salts)
            .expect("cycle");
        let waited = host.clock.sleeps.borrow().clone();
        waited
    };
    // 20 windows of 2 ids: the backlog is 38, 36 and 34 ids (more than 16 windows of 2) before
    // windows 2, 3 and 4, which keep the backfill gap (200 ms after the end of the window); from
    // the fifth the backlog is 32 ids, 16 windows, and the steady gap (20 ms start to start, 15
    // ms after a window of 5 ms) applies.
    let mut expected = vec![Duration::from_millis(200); 3];
    expected.extend(vec![Duration::from_millis(15); 16]);
    assert_eq!(sleeps(40), expected);
    // A backlog of exactly 16 windows never leaves the steady gap.
    assert_eq!(sleeps(32), vec![Duration::from_millis(15); 15]);
}

#[test]
fn a_full_disk_at_a_window_keeps_the_previous_head_and_advertises_no_new_one() {
    let mut host = TestHost::active(1500, 0);
    mark_backfill_done(&host.writer).expect("done");
    let signer = FakeSigner::new(&host);
    let clock = host.clock.clone();
    let mut cycler = Cycler::new();
    let mut salts = SeqSalts::new(0, &host);
    cycler
        .run(&mut host, &signer, &*clock, &mut salts)
        .expect("first head");
    assert_eq!(host.checkpoint_sizes(), vec![1500]);

    host.insert_rows("transparency_log", 1501..=3000);
    let pages: i64 = host
        .writer
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .expect("pages");
    host.writer
        .execute_batch(&format!("PRAGMA max_page_count = {pages}"))
        .expect("cap the file");
    let outcome = cycler.run(&mut host, &signer, &*clock, &mut salts);
    assert!(matches!(outcome, Err(CycleError::Sqlite(_))), "{outcome:?}");
    assert_eq!(host.checkpoint_sizes(), vec![1500]);
    assert_eq!(host.state().signed_size, Some(1500));
    assert_eq!(
        host.state().leaf_count,
        1500,
        "the failed window left no leaf"
    );

    host.writer
        .execute_batch("PRAGMA max_page_count = 1073741823")
        .expect("lift the cap");
    cycler
        .run(&mut host, &signer, &*clock, &mut salts)
        .expect("the next tick carries on");
    assert_eq!(host.checkpoint_sizes(), vec![1500, 3000]);
    assert_eq!(host.state().frontier.root(), expected_root(&host));
}

fn append_after_each_read(host: &mut TestHost, writer_path: PathBuf) {
    let second = Connection::open(writer_path).expect("second writer");
    second
        .busy_timeout(Duration::from_secs(5))
        .expect("busy timeout");
    host.after_read = Some(Box::new(move |_host_writer: &Connection| {
        second
            .execute(
                "INSERT INTO transparency_log (rowid, frame_id, timestamp_ns, spirit_pid,
                     boot_nonce, kind, intent, payload_redacted, origin)
                 VALUES ((SELECT max(rowid) + 1 FROM transparency_log), randomblob(16), 1, 1, 1,
                     1, 'x', X'00', 1)",
                [],
            )
            .expect("an append from another connection");
    }));
}

#[test]
fn a_second_writer_and_a_pinned_wal_reader_do_not_stop_the_cycle() {
    let mut host = TestHost::active(600, 0);
    mark_backfill_done(&host.writer).expect("done");
    let pinned = Connection::open(host.path()).expect("reader");
    pinned
        .execute_batch("BEGIN; SELECT count(*) FROM transparency_log;")
        .expect("pin a snapshot");
    let path = host.path();
    append_after_each_read(&mut host, path);
    let signer = FakeSigner::new(&host);
    let mut cycler = Cycler::with_window_rows(100);
    let mut salts = SeqSalts::new(0, &host);
    let clock = host.clock.clone();
    let report = cycler
        .run(&mut host, &signer, &*clock, &mut salts)
        .expect("cycle");
    assert_eq!(
        report.heads.iter().map(|h| h.size).collect::<Vec<_>>(),
        vec![600]
    );
    assert!(highest(&host) > 600, "the second writer kept appending");
    drop(pinned);
}

#[test]
fn a_head_covers_the_captured_target_under_a_saturating_append_load() {
    let mut host = TestHost::active(100, 0);
    mark_backfill_done(&host.writer).expect("done");
    let path = host.path();
    append_after_each_read(&mut host, path);
    let signer = FakeSigner::new(&host);
    let mut cycler = Cycler::with_window_rows(10);
    let mut salts = SeqSalts::new(0, &host);
    let clock = host.clock.clone();
    let first = cycler
        .run(&mut host, &signer, &*clock, &mut salts)
        .expect("cycle");
    // Newer rows wait for the next tick: the head is at the leaf count of the captured target.
    assert_eq!(
        first.heads.iter().map(|h| h.size).collect::<Vec<_>>(),
        vec![100]
    );
    assert_eq!(host.state().leafed_through_id, 100);
    let captured = highest(&host);
    let second = cycler
        .run(&mut host, &signer, &*clock, &mut salts)
        .expect("cycle");
    let head = second.heads.last().expect("a head");
    assert_eq!(host.state().leafed_through_id, captured);
    assert_eq!(head.size, host.state().leaf_count);
    assert_eq!(head.size, u64::try_from(captured).expect("id"));
    assert_eq!(signer.violations.get(), 0);
}

// ── the lock and the interlock ──────────────────────────────────────────────

#[test]
fn the_cycle_lock_excludes_a_second_runner_and_a_killed_owner_frees_it() {
    let dir = tempfile::tempdir().expect("dir");
    let first = try_acquire(dir.path())
        .expect("lock")
        .expect("first runner");
    assert!(try_acquire(dir.path()).expect("lock").is_none());
    drop(first);
    assert!(try_acquire(dir.path()).expect("lock").is_some());

    // A real process holds it and is killed.
    let mut child = Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--exact",
            "tests::evidence::lock_holder",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("TLOG_CYCLE_LOCK_DIR", dir.path())
        .spawn()
        .expect("child");
    let flag = dir.path().join("held");
    for _ in 0..1000 {
        if flag.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(flag.exists(), "the child never took the lock");
    assert!(try_acquire(dir.path()).expect("lock").is_none());
    child.kill().expect("kill");
    child.wait().expect("reaped");
    assert!(
        try_acquire(dir.path()).expect("lock").is_some(),
        "the lock is free after its owner died"
    );
}

/// The entry of the child process of the test above: it does nothing unless the test started it.
#[test]
fn lock_holder() {
    let Ok(dir) = std::env::var("TLOG_CYCLE_LOCK_DIR") else {
        return;
    };
    let _lock = try_acquire(Path::new(&dir)).expect("lock").expect("free");
    std::fs::write(Path::new(&dir).join("held"), "held").expect("flag");
    std::thread::sleep(Duration::from_secs(120));
}

#[test]
fn the_interlock_triggers_abort_a_connection_that_lacks_the_writer_function() {
    let host = TestHost::dormant();
    host.writer
        .execute_batch(
            "CREATE TABLE transparency_log_segments (seq INTEGER PRIMARY KEY, expired_at_ns INTEGER);
             INSERT INTO transparency_log_segments VALUES (1, NULL);",
        )
        .expect("registry");
    host.insert_rows("transparency_log", 1..=3);
    install_triggers(&host.writer).expect("triggers");
    assert!(missing_triggers(&host.writer).expect("check").is_empty());

    // An old binary: it can append and read; every guarded statement fails.
    host.insert_row("transparency_log", 4, "append-only is no event");
    for sql in [
        "UPDATE transparency_log SET payload_redacted = x'00' WHERE rowid = 2",
        "DELETE FROM transparency_log WHERE rowid = 2",
        "UPDATE transparency_log_segments SET expired_at_ns = 1",
        "DELETE FROM transparency_log_segments",
    ] {
        assert!(host.writer.execute(sql, []).is_err(), "{sql}");
    }
    let unchanged: i64 = host
        .writer
        .query_row(
            "SELECT count(*) FROM transparency_log WHERE payload_redacted = x'00'",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(unchanged, 0);

    // A connection from the opener carries the function and may mutate.
    let aware = open_log_connection(&host.path(), LogRole::Segment).expect("opener");
    aware
        .execute(
            "UPDATE transparency_log SET payload_redacted = x'00' WHERE rowid = 2",
            [],
        )
        .expect("an aware writer");
    // The documented limit: a replaced row is not stopped, it is found at the recompute.
    host.writer
        .execute(
            "INSERT OR REPLACE INTO transparency_log (rowid, frame_id, timestamp_ns, spirit_pid,
                 boot_nonce, kind, intent, payload_redacted, origin)
             SELECT rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, intent,
                 x'01', origin FROM transparency_log WHERE rowid = 3",
            [],
        )
        .expect("INSERT OR REPLACE succeeds on an old binary");
}

// ── review findings 2, 3, 4 and 11: no second history without the command ───

#[test]
fn a_bootstrap_marker_of_another_id_never_makes_a_signed_store_be_rebuilt() {
    let (host, _signer) = built(30);
    let dir = dir_of(&host);
    assert_eq!(host.state().signed_size, Some(30));

    // A marker of another origin (an early backup restored, a file from another home): the signed
    // store is not dropped and not backfilled again under the marker's id.
    signer_state::write(&dir, &SignerState::bootstrap([0x42; 16])).expect("stale marker");
    assert!(is_break(&host, BreakCase::LogIdMismatch));
    let mut host = host;
    let refused = activate_with(&mut host, [0x43; 16], None);
    assert!(
        matches!(&refused, Err(CycleError::Continuity(why)) if why.contains("log_id_mismatch")),
        "{refused:?}"
    );
    assert_eq!(host.state().log_id, LOG_ID);
    assert_eq!(host.state().signed_size, Some(30));

    // The same marker is an interrupted `new-origin` once the Host's own id was retired.
    signer_state::keep_retired(&dir, &state_of_signed(&host)).expect("retired copy");
    assert!(matches!(
        inspect(&host.writer, &dir),
        Ok(Inspection::Interrupted {
            marker_durable: true,
            ..
        })
    ));
}

fn state_of_signed(host: &TestHost) -> SignerState {
    let db = host.state();
    SignerState {
        phase: Phase::Active,
        retired: false,
        log_id: db.log_id,
        last: Some(Head {
            size: db.signed_size.expect("signed"),
            root: db.signed_root.expect("root"),
            frontier: db.signed_frontier.expect("frontier").to_bytes(),
        }),
        keys: Vec::new(),
    }
}

#[test]
fn new_origin_keeps_the_nodes_the_receipts_and_the_heads_of_the_origin_it_ends() {
    let (mut host, _signer) = built(2100);
    let dir = dir_of(&host);
    let counts = |conn: &Connection| -> Vec<i64> {
        ["tlog_node", "tlog_checkpoint", "tlog_receipt", "tlog_state"]
            .iter()
            .map(|t| {
                conn.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get(0))
                    .expect("count")
            })
            .collect()
    };
    let before = counts(&host.writer);
    assert!(before.iter().all(|n| *n > 0), "{before:?}");
    let root_before = host.state().signed_root.expect("signed");

    new_origin(
        &mut host.writer,
        &dir,
        [7; 16],
        &mut || Ok(2100),
        &mut |_| Ok(()),
    )
    .expect("new");
    assert_eq!(host.count("tlog_node"), 0, "the live store starts again");

    let retired = dir.join(crate::retired_store::retired_store_name(&LOG_ID));
    let kept = open_log_connection(&retired, LogRole::ReadOnly).expect("the retired store");
    assert_eq!(counts(&kept), before);
    let root: Vec<u8> = kept
        .query_row("SELECT signed_root FROM tlog_state", [], |r| r.get(0))
        .expect("root");
    assert_eq!(root, root_before.to_vec());

    // A second run (a repeat after a kill) leaves the kept store as it was.
    new_origin(
        &mut host.writer,
        &dir,
        [8; 16],
        &mut || Ok(2100),
        &mut |_| Ok(()),
    )
    .expect("again");
    let kept = open_log_connection(&retired, LogRole::ReadOnly).expect("still there");
    assert_eq!(counts(&kept), before);
}

#[test]
fn new_origin_over_an_unreadable_signer_file_still_retires_the_id_it_ends() {
    let (mut host, _signer) = built(30);
    let dir = dir_of(&host);
    std::fs::remove_file(dir.join(signer_state::SIGNER_STATE_NAME)).expect("lose the file");
    assert!(is_break(&host, BreakCase::SignerAbsent));
    new_origin(&mut host.writer, &dir, [9; 16], &mut || Ok(30), &mut |_| {
        Ok(())
    })
    .expect("new");
    let retired = signer_state::read_path(&dir.join(signer_state::retired_name(&LOG_ID)));
    assert!(matches!(
        &retired,
        ReadOutcome::State(s) if s.retired && s.last.as_ref().map(|h| h.size) == Some(30)
    ));
}

#[test]
fn resume_reads_the_signers_last_head_and_abandons_it_with_the_receipt_naming_it() {
    let (mut host, signer, root, note) = two_heads();
    let dir = dir_of(&host);
    // The signer file is ahead of a database restored to size 1500: the file says 2100.
    host.writer
        .execute("DELETE FROM tlog_checkpoint WHERE size = 2100", [])
        .expect("restore");
    let leaves = StoreLeaves {
        conn: &host.reader,
        rows: HostRows(&host.reader),
    };
    let frontier = crate::continuity::recompute_frontier(&host.reader, &leaves, 1500)
        .expect("frontier")
        .to_bytes();
    host.writer
        .execute(
            "UPDATE tlog_state SET signed_size = 1500, signed_root = ?1, signed_frontier = ?2
             WHERE id = 1",
            rusqlite::params![&root[..], frontier],
        )
        .expect("restore the state row");
    let signer_head = state_file(&host).last.expect("the file holds a head");
    assert_eq!(signer_head.size, 2100);
    let head = ResumeHead {
        log_id: LOG_ID,
        size: 1500,
        root,
        note: &note,
    };
    // Only the database's own rows are compared, so it needs no flag: the signer's head counts.
    let refused = resume(
        &mut host.writer,
        &dir,
        &head,
        Abandon {
            later_heads: false,
            witnessed: false,
        },
        &leaves,
        &signer,
        5,
    );
    assert!(
        matches!(refused, Err(ResumeError::WouldAbandon { latest: 2100, .. })),
        "{refused:?}"
    );
    let done = resume(
        &mut host.writer,
        &dir,
        &head,
        Abandon {
            later_heads: true,
            witnessed: false,
        },
        &leaves,
        &signer,
        6,
    )
    .expect("resume");
    assert_eq!(done.last_abandoned.map(|(size, _)| size), Some(2100));
    assert_eq!(done.abandoned, 1);
    let body = body_of_line(&done.receipt_line).expect("body");
    assert!(body.contains("abandoned_size=2100\n"), "{body}");
    assert!(body.contains(&format!("abandoned_root={}\n", hex(&signer_head.root))));
    match answer(&host.reader, 2100, &NoLeaves).expect("answer") {
        Since::Unavailable(why) => assert_eq!(why, Unavailable::Abandoned),
        other => panic!("{other:?}"),
    }
}

#[test]
fn resume_refuses_a_head_of_another_origin_and_notes_a_lost_key_list() {
    let (mut host, signer, root, note) = two_heads();
    let dir = dir_of(&host);
    let leaves = StoreLeaves {
        conn: &host.reader,
        rows: HostRows(&host.reader),
    };
    let foreign = ResumeHead {
        log_id: [0xEE; 16],
        size: 1500,
        root,
        note: &note,
    };
    assert!(matches!(
        resume(
            &mut host.writer,
            &dir,
            &foreign,
            Abandon {
                later_heads: true,
                witnessed: false
            },
            &leaves,
            &signer,
            1
        ),
        Err(ResumeError::ForeignOrigin)
    ));
    assert_eq!(host.checkpoint_sizes(), vec![1500, 2100], "nothing moved");

    std::fs::write(dir.join(signer_state::SIGNER_STATE_NAME), b"garbage").expect("tear the file");
    let head = ResumeHead {
        log_id: LOG_ID,
        size: 1500,
        root,
        note: &note,
    };
    let done = resume(
        &mut host.writer,
        &dir,
        &head,
        Abandon {
            later_heads: true,
            witnessed: false,
        },
        &leaves,
        &signer,
        2,
    )
    .expect("resume");
    assert!(done.keys_lost);
    assert_eq!(state_file(&host).last.map(|h| h.size), Some(1500));
}

#[test]
fn a_size_abandoned_and_signed_again_is_not_answered_with_a_proof() {
    let (host, _signer, _root, _note) = two_heads();
    host.writer
        .execute(
            "INSERT INTO tlog_checkpoint_abandoned (size, root, note, signed_at_ns,
                 abandoned_at_ns, resume_receipt_seq)
             VALUES (1500, zeroblob(32), 'older', 1, 2, 1)",
            [],
        )
        .expect("an abandoned head of the same size");
    match answer(&host.reader, 1500, &NoLeaves).expect("answer") {
        Since::Unavailable(why) => assert_eq!(why, Unavailable::Abandoned),
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_abandoned_answer_needs_the_root_of_the_head_the_auditor_holds() {
    let (host, _signer, root, _note) = two_heads();
    host.writer
        .execute(
            "INSERT INTO tlog_checkpoint_abandoned (size, root, note, signed_at_ns,
                 abandoned_at_ns, resume_receipt_seq)
             VALUES (1500, zeroblob(32), 'older', 1, 2, 1)",
            [],
        )
        .expect("an abandoned head of the same size");
    let head = stored_head(&host, 2100);
    let leaves = StoreLeaves {
        conn: &host.reader,
        rows: HostRows(&host.reader),
    };
    // The auditor holds the head the store signed again: a proof, though another head of the size
    // was abandoned.
    match answer_for(&host.reader, 1500, Some(&root), head.clone(), &leaves).expect("answer") {
        Since::Proof { earlier, .. } => assert_eq!(earlier.root, root),
        other => panic!("{other:?}"),
    }
    // The auditor holds the abandoned head: refused as abandoned.
    match answer_for(&host.reader, 1500, Some(&[0u8; 32]), head.clone(), &leaves).expect("answer") {
        Since::Unavailable(why) => assert_eq!(why, Unavailable::Abandoned),
        other => panic!("{other:?}"),
    }
    // A root the store never held for that size is no abandoned head of it.
    match answer_for(&host.reader, 1500, Some(&[9u8; 32]), head, &leaves).expect("answer") {
        Since::Unavailable(why) => assert_eq!(why, Unavailable::UnknownOrPruned),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_steady_backlog_signs_heads_while_it_reads_and_a_hole_is_counted_in_the_report() {
    let mut host = TestHost::dormant();
    for id in (1..=120).filter(|id| *id != 60) {
        host.insert_row("transparency_log", id, "x");
    }
    host.activate(0);
    mark_backfill_done(&host.writer).expect("done");
    let signer = FakeSigner::new(&host);
    let report = cycle(&mut host, 1, &signer).expect("cycle");
    let heads: Vec<u64> = report.heads.iter().map(|h| h.size).collect();
    // The hole is a gap leaf of its own: 100 windows are 101 leaves.
    assert_eq!(
        heads,
        vec![101, 120],
        "one head after 100 windows and one at the end"
    );
    assert_eq!(report.unexplained_gaps, 1);
}

fn stored_head(host: &TestHost, size: i64) -> StoredCheckpoint {
    host.reader
        .query_row(
            "SELECT size, root, note, signed_at_ns FROM tlog_checkpoint WHERE size = ?1",
            [size],
            |r| {
                let root: Vec<u8> = r.get(1)?;
                Ok(StoredCheckpoint {
                    size: r.get::<_, i64>(0)? as u64,
                    root: root.as_slice().try_into().expect("32 bytes"),
                    note: r.get(2)?,
                    signed_at_ns: r.get(3)?,
                })
            },
        )
        .expect("a stored head")
}

#[test]
fn a_proof_is_built_to_the_head_it_is_given_and_never_to_one_past_it() {
    let mut host = TestHost::dormant();
    host.insert_rows("transparency_log", 1..=60);
    host.activate(60);
    signer_state::write(host.dir.path(), &SignerState::bootstrap(LOG_ID)).expect("marker");
    let signer = FileSigner::new(&host);
    let mut cycler = Cycler::with_window_rows(20);
    let mut salts = SeqSalts::new(0, &host);
    let clock = host.clock.clone();
    for _ in 0..2 {
        let calls = Cell::new(0);
        let stop = || {
            calls.set(calls.get() + 1);
            calls.get() > 1
        };
        cycler
            .run_until(&mut host, &signer, &*clock, &mut salts, &stop)
            .expect("one window");
    }
    cycler
        .run(&mut host, &signer, &*clock, &mut salts)
        .expect("the rest");
    let sizes = host.checkpoint_sizes();
    assert!(sizes.len() >= 3, "three heads: {sizes:?}");
    let (first, middle, last) = (
        sizes[0] as u64,
        sizes[1] as u64,
        sizes[sizes.len() - 1] as u64,
    );

    // An export proves extension to the head it ships, which a later head may already have passed.
    let leaves = StoreLeaves {
        conn: &host.reader,
        rows: HostRows(&host.reader),
    };
    let head = stored_head(&host, sizes[1]);
    match answer_for(&host.reader, first, None, head.clone(), &leaves).expect("answer") {
        Since::Proof {
            earlier,
            head: proved,
            consistency,
        } => {
            assert_eq!(
                proved.size, middle,
                "the head it was given, not the newest ({last})"
            );
            assert!(verify_consistency(
                first,
                middle,
                &earlier.root,
                &proved.root,
                &consistency
            ));
        }
        other => panic!("{other:?}"),
    }
    // A size above that head is not answered with a proof, though the store holds a head of it.
    match answer_for(&host.reader, last, None, head, &NoLeaves).expect("answer") {
        Since::Unavailable(why) => assert_eq!(why, Unavailable::UnknownOrPruned),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_sidecar_that_is_not_the_live_store_is_kept_and_a_new_one_is_written() {
    let (mut host, signer) = built(30);
    let dir = dir_of(&host);
    // A `new-origin` killed after its rename leaves a sidecar of 30 leaves; the Host then goes on.
    crate::retired_store::keep_retired_store(&host.writer, &dir, &LOG_ID).expect("first copy");
    host.insert_rows("transparency_log", 31..=60);
    cycle(&mut host, 10, &signer).expect("more heads");
    assert_eq!(host.state().signed_size, Some(60));

    new_origin(&mut host.writer, &dir, [7; 16], &mut || Ok(60), &mut |_| {
        Ok(())
    })
    .expect("new");
    let signed_size = |name: String| -> i64 {
        open_log_connection(&dir.join(name), LogRole::ReadOnly)
            .expect("sidecar")
            .query_row("SELECT signed_size FROM tlog_state", [], |r| r.get(0))
            .expect("state")
    };
    let first = crate::retired_store::retired_store_name(&LOG_ID);
    let second = first.replace(".sqlite", ".2.sqlite");
    assert_eq!(signed_size(first), 30, "the stale copy stays as it was");
    assert_eq!(signed_size(second), 60, "what was signed since is kept too");
}

#[test]
fn a_marker_of_an_id_that_was_itself_retired_is_a_break() {
    let (host, _signer) = built(30);
    let dir = dir_of(&host);
    signer_state::write(&dir, &SignerState::bootstrap([0x42; 16])).expect("marker");
    signer_state::keep_retired(&dir, &state_of_signed(&host)).expect("retired database id");
    assert!(matches!(
        inspect(&host.writer, &dir),
        Ok(Inspection::Interrupted { .. })
    ));
    // The marker's own id was retired too: it is an old marker beside an older database.
    signer_state::keep_retired(&dir, &SignerState::bootstrap([0x42; 16])).expect("retired marker");
    assert!(is_break(&host, BreakCase::LogIdMismatch));
}
