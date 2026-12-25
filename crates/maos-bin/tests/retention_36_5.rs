#![forbid(unsafe_code)]
#![cfg(feature = "network")]

//! E36 story 36.5 — the retention floor, the audit status and the disk bound, over a Host's audit
//! store composed the way the Host composes it (a log opened with its legal holds, the daemon
//! sealer, the policy task's entry points). Rows are aged with a raw connection before any
//! evidence store exists (the dormant path; the active-store cases are in
//! `crates/maos-cli/tests/retention_active_36_5.rs`).
//!
//! Each test names its planted red in its comment; the reds are run in the cargo session of the
//! story, not here.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use maos_bin::audit_rotation::RefusalTracker;
use maos_cli::audit_rotation::{
    explain_due, rotate_once, rotate_once_gated, skip_lines, DaemonSealer, DueGate, RotationPolicy,
    DUE_GATE_MIN_GAP,
};
use maos_domain::invariants::i3::FrameOrigin;
use maos_iac::adapter::transparency_log::{
    disk_bound_bytes, ExpirySkip, FrameKind, FrameRowWrite, RotationError, StatusInputs,
    TransparencyLogAdapter, KEEP_FLOOR_DAYS, ROTATION_REFUSED_INTENT,
};

const SEED: [u8; 32] = [0x65; 32];
const NONCE: u64 = 0x36_05;
const ALL: i64 = i64::MAX;
const DAY_NS: i64 = 86_400 * 1_000_000_000;
const PRINCIPAL: &str = "user:retention-36-5";

fn now_ns() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as i64
}

struct Fx {
    _dir: tempfile::TempDir,
    db: PathBuf,
    tl: Arc<TransparencyLogAdapter>,
}

impl Fx {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let audit = dir.path().join("audit");
        std::fs::create_dir_all(&audit).unwrap();
        let db = audit.join("transparency.sqlite");
        let tl = Arc::new(
            TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, NONCE).expect("open"),
        );
        tl.install_segment_sealer(Arc::new(DaemonSealer::new(SEED, None, None)))
            .expect("one sealer");
        Self { _dir: dir, db, tl }
    }

    fn put(&self, n: u32, body: &str) {
        let mut id = [0xEE; 16];
        id[..4].copy_from_slice(&n.to_be_bytes());
        let written = self
            .tl
            .insert_frame_event_with_id(
                Some(id),
                FrameKind::TaskAssign,
                7,
                "",
                "",
                None,
                &format!("test.frame.{n}"),
                body.as_bytes(),
                FrameOrigin::HumanAuthored,
            )
            .into_inner();
        assert_eq!(written, FrameRowWrite::Written, "frame {n}");
    }

    fn raw(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(&self.db).unwrap()
    }

    fn age(&self, rowids: &str, days: i64) {
        self.raw()
            .execute(
                &format!("UPDATE transparency_log SET timestamp_ns = ?1 WHERE rowid IN ({rowids})"),
                [now_ns() - days * DAY_NS],
            )
            .unwrap();
    }

    fn seal_all_but_newest(&self) {
        let policy = RotationPolicy {
            rotate_bytes: 1,
            rotate_days: 36_500,
            keep_days: None,
        };
        rotate_once(&self.tl, &policy, ALL, false, false).expect("rotation");
    }

    /// Rows 1 and 2 aged 200 days and sealed into segment 1; row 1 names `PRINCIPAL`.
    fn with_old_segment() -> Self {
        let fx = Self::new();
        fx.put(1, &format!(r#"{{"principal_id":"{PRINCIPAL}"}}"#));
        fx.put(2, "plain");
        fx.put(3, "newest, stays live");
        fx.age("1, 2", 200);
        fx.seal_all_but_newest();
        fx
    }

    fn status(&self, keep: Result<Option<u64>, String>) -> maos_iac::adapter::transparency_log::RetentionStatus {
        self.tl.retention_status(&self.inputs(keep))
    }

    fn inputs(&self, keep: Result<Option<u64>, String>) -> StatusInputs {
        StatusInputs {
            keep_days: keep,
            rotate_bytes: u64::MAX,
            rotate_days: 30,
            now_ns: now_ns() as u64,
            key: Ok(()),
            legal_holds: self.tl.legal_hold_principals(),
            rotation_refusal: None,
        }
    }
}

fn states(status: &maos_iac::adapter::transparency_log::RetentionStatus) -> Vec<&'static str> {
    status.degraded.iter().map(|d| d.state).collect()
}

/// E36-REQ-41: an unset key expires nothing, however old the segment, and the status reads
/// `unbounded_unset`.
///
/// PLANTED RED: default the key to the floor in `RotationPolicy` or in the Host loop: the 200-day
/// segment expires and the first assertion fails.
#[test]
fn an_unset_keep_days_expires_nothing_and_the_status_reads_unbounded_unset() {
    let fx = Fx::with_old_segment();
    let unset = RotationPolicy {
        rotate_bytes: u64::MAX,
        rotate_days: 36_500,
        keep_days: None,
    };
    let report = rotate_once(&fx.tl, &unset, ALL, false, true).expect("the policy tick");
    assert!(report.expired.is_empty(), "{report:?}");
    let registry = fx.tl.segment_registry().unwrap();
    assert_eq!(registry.len(), 1);
    assert!(registry[0].expired_at_ns.is_none(), "the segment stays");
    assert!(fx.status(Ok(None)).retention_state == "unbounded_unset");
    let body = fx.status(Ok(None)).to_json();
    assert_eq!(body["retention_state"], "unbounded_unset");
    assert!(body["audit_keep_days"].is_null());
    assert_eq!(body["floor_days"], KEEP_FLOOR_DAYS);
    // A hold that only matters once expiry is on does not turn an unset key into a degraded one.
    fx.tl
        .place_legal_hold(PRINCIPAL, "litigation", None, 1)
        .unwrap();
    assert_eq!(fx.status(Ok(None)).retention_state, "unbounded_unset");
}

/// E36-REQ-36 at the library and the policy: a value below the floor is refused whichever way it
/// arrives, and the floor itself is accepted (one constant decides it).
///
/// PLANTED RED: leave `KEEP_FLOOR_DAYS` at 90: 183 and 89 are accepted and this fails.
#[test]
fn a_value_below_the_floor_is_refused_by_the_library_the_policy_and_the_environment() {
    assert_eq!(KEEP_FLOOR_DAYS, 184);
    let fx = Fx::with_old_segment();
    for days in [0, 1, 90, KEEP_FLOOR_DAYS - 1] {
        match fx.tl.expire_segments(days, now_ns() as u64) {
            Err(RotationError::KeepBelowFloor(refused)) => assert_eq!(refused, days),
            other => panic!("{days}: {other:?}"),
        }
        let policy = RotationPolicy {
            rotate_bytes: u64::MAX,
            rotate_days: 36_500,
            keep_days: Some(days),
        };
        assert!(
            rotate_once(&fx.tl, &policy, ALL, false, true).is_err(),
            "a policy struct is no way around the floor ({days})"
        );
    }
    assert_eq!(
        fx.tl.segment_registry().unwrap()[0].expired_at_ns,
        None,
        "nothing was deleted by a refused call"
    );
    for value in ["90", "183"] {
        let why = RotationPolicy::check("MAOS_AUDIT_KEEP_DAYS", value).unwrap_err();
        assert!(why.contains("184"), "{why}");
    }
    assert_eq!(
        RotationPolicy::check("MAOS_AUDIT_KEEP_DAYS", "184"),
        Ok(184)
    );
    let lookup = |name: &str| (name == "MAOS_AUDIT_KEEP_DAYS").then(|| "183".to_string());
    assert!(RotationPolicy::from_lookup(&lookup).is_err());
    assert_eq!(
        fx.tl.expire_segments(KEEP_FLOOR_DAYS, now_ns() as u64).unwrap(),
        vec![1],
        "the floor itself expires a 200-day segment"
    );
}

/// E36-REQ-42, -76, -128: every condition that prevents expiry reads its `degraded_*` state with
/// its cause and segment span, and `bounded` appears only in the clear case.
///
/// PLANTED RED: leave `degraded_hold` out of `retention_state` (report `bounded` under a hold): the
/// hold case fails.
#[test]
fn the_status_reads_bounded_only_when_nothing_prevents_expiry() {
    // Clear: a key is set, a 200-day segment would expire, nothing names it.
    let fx = Fx::with_old_segment();
    let clear = fx.status(Ok(Some(KEEP_FLOOR_DAYS)));
    assert_eq!(clear.retention_state, "bounded", "{:?}", clear.degraded);
    assert!(clear.degraded.is_empty() && clear.unreadable.is_empty());
    let body = clear.to_json();
    for field in [
        "bytes_live",
        "bytes_segments",
        "bytes_tree_store",
        "oldest_retained_row_time",
        "floor_days",
        "audit_keep_days",
        "latest_checkpoint_size",
        "latest_checkpoint_signed_at",
        "tail_size",
        "retention_state",
        "observed_span_days_max",
        "retained_age_days_max",
        "rotation_blockers",
        "backfill_progress",
    ] {
        assert!(body.get(field).is_some(), "{field} is missing: {body}");
    }
    assert!(body["bytes_segments"].as_u64().unwrap() > 0);
    assert_eq!(body["audit_keep_days"], KEEP_FLOOR_DAYS);
    assert!(body["retained_age_days_max"].as_u64().unwrap() >= 199);

    // A legal hold keeps the segment: degraded_hold, the cause and the span.
    fx.tl
        .place_legal_hold(PRINCIPAL, "litigation", None, 1)
        .unwrap();
    let held = fx.status(Ok(Some(KEEP_FLOOR_DAYS)));
    assert_eq!(held.retention_state, "degraded_hold");
    assert_eq!(held.degraded[0].segments, vec![1]);
    assert_eq!(held.degraded[0].span, Some((1, 1)));
    assert!(held.degraded[0].cause.contains("legal hold"));
    assert_eq!(held.kept_due, vec![(1, ExpirySkip::Held)]);
    let json = held.to_json();
    assert_eq!(json["degraded"][0]["segment_span"]["first_seq"], 1);
    assert_eq!(json["disk_bound"]["holds"], false, "no bound under a hold");
    assert!(json["disk_bound"]["bound_bytes"].is_null());
    fx.tl.release_legal_hold(PRINCIPAL).unwrap();
    assert_eq!(
        fx.status(Ok(Some(KEEP_FLOOR_DAYS))).retention_state,
        "bounded",
        "until every cause is gone"
    );

    // Holds that cannot be read keep every segment (fail closed).
    let mut unreadable_holds = fx.inputs(Ok(Some(KEEP_FLOOR_DAYS)));
    unreadable_holds.legal_holds = Err("the holds table cannot be read".into());
    let status = fx.tl.retention_status(&unreadable_holds);
    assert_eq!(status.retention_state, "degraded_hold");
    assert!(status.degraded[0].cause.contains("fail closed"));

    // A missing key.
    let mut no_key = fx.inputs(Ok(Some(KEEP_FLOOR_DAYS)));
    no_key.key = Err("operator audit key unavailable: no key file".into());
    let status = fx.tl.retention_status(&no_key);
    assert_eq!(status.retention_state, "degraded_key_missing");
    assert!(status.degraded[0].cause.contains("rotation is refused"));

    // A rotation refusal that is still current.
    let mut refused = fx.inputs(Ok(Some(KEEP_FLOOR_DAYS)));
    refused.rotation_refusal = Some("the segment directory is read-only".into());
    let status = fx.tl.retention_status(&refused);
    assert_eq!(status.retention_state, "degraded_rotation_blocked");
    assert!(status.degraded[0].cause.contains("read-only"));

    // A policy the process refuses is a refusal too, never a clear status.
    let status = fx.status(Err("MAOS_AUDIT_KEEP_DAYS = \"90\": below the retention floor".into()));
    assert_eq!(status.retention_state, "degraded_rotation_blocked");
}

/// An open erasure and a rotation blocker, each with its cause: the intent row holds rotation
/// below it and the principal's frames keep their segment.
///
/// PLANTED RED: drop the blockers from the status (leave `rotation_blockers` empty): the blocker
/// assertions fail.
#[test]
fn an_open_erasure_and_its_rotation_blocker_read_degraded_with_their_cause() {
    let fx = Fx::with_old_segment();
    fx.tl.begin_forget_intent(PRINCIPAL, None).expect("intent");
    // A one-byte limit makes rotation due, so the open intent is what holds it back.
    let mut due = fx.inputs(Ok(Some(KEEP_FLOOR_DAYS)));
    due.rotate_bytes = 1;
    let status = fx.tl.retention_status(&due);
    assert_eq!(status.retention_state, "degraded_open_erasure");
    let all = states(&status);
    assert!(all.contains(&"degraded_open_erasure"), "{all:?}");
    assert!(all.contains(&"degraded_rotation_blocked"), "{all:?}");
    assert!(
        status
            .rotation_blockers
            .iter()
            .any(|b| b.blocker == "open_forget_intent"),
        "{:?}",
        status.rotation_blockers
    );
    let erasure = status
        .degraded
        .iter()
        .find(|d| d.state == "degraded_open_erasure")
        .unwrap();
    assert_eq!(erasure.segments, vec![1]);
    assert_eq!(erasure.span, Some((1, 1)));
    // The status never names the principal.
    let text = status.to_json().to_string();
    assert!(!text.contains(PRINCIPAL), "{text}");
}

/// A condition the status could not read never reads `bounded` or healthy.
///
/// PLANTED RED: ignore the segment-size error in `segment_bytes`: the state reads `bounded` and
/// this fails.
#[test]
fn something_the_status_could_not_read_is_never_bounded() {
    let fx = Fx::with_old_segment();
    let segment = fx.tl.segments_dir().unwrap().join("0000000001.sqlite");
    std::fs::remove_file(&segment).unwrap();
    let status = fx.status(Ok(Some(KEEP_FLOOR_DAYS)));
    assert_ne!(status.retention_state, "bounded");
    assert_eq!(status.retention_state, "degraded_unreadable");
    assert!(!status.unreadable.is_empty());
    assert!(status.bytes_segments.is_none(), "no invented figure");
    assert!(!status.is_bounded());
}

/// The Host loop and `audit rotate` tell why a due segment did not expire: the report of an
/// expiry pass carries the skip, and the outlook of the manual verb names the same cause.
///
/// PLANTED RED: drop the skips in `rotate_once_gated` (return `expire_segments_with`'s list): the
/// report is empty and this fails.
#[test]
fn a_due_segment_that_stays_says_why() {
    let fx = Fx::with_old_segment();
    fx.tl
        .place_legal_hold(PRINCIPAL, "litigation", None, 1)
        .unwrap();
    let on = RotationPolicy {
        rotate_bytes: u64::MAX,
        rotate_days: 36_500,
        keep_days: Some(KEEP_FLOOR_DAYS),
    };
    let report = rotate_once(&fx.tl, &on, ALL, false, true).expect("expiry pass");
    assert!(report.expired.is_empty());
    assert_eq!(report.skipped, vec![(1, ExpirySkip::Held)]);
    let lines = skip_lines(&report.skipped);
    assert_eq!(lines.len(), 1);
    assert!(
        lines[0].contains("audit segment 1 is due and stays") && lines[0].contains("legal hold"),
        "{lines:?}"
    );
    // `audit rotate` seals and does not expire; it explains from the outlook.
    let holds = fx.tl.legal_hold_principals();
    let kept = explain_due(&fx.tl, &on, &holds).expect("outlook");
    assert_eq!(kept, vec![(1, ExpirySkip::Held)]);
    let json = {
        let mut report = report;
        report.skipped = kept;
        report.to_json()
    };
    assert_eq!(json["segments_due_and_kept"][0]["reason"], "held");
    // Unset key: nothing is due, nothing to explain.
    let off = RotationPolicy {
        keep_days: None,
        ..on
    };
    assert!(explain_due(&fx.tl, &off, &holds).unwrap().is_empty());
}

/// E36-REQ-59: with no audit key rotation is refused, one row per distinct reason, and the log
/// keeps growing.
///
/// PLANTED RED: write a row per tick (ignore `needs_row`): the count after three ticks is 3.
#[test]
fn a_rotation_refusal_writes_one_row_per_distinct_reason_and_the_log_keeps_growing() {
    let fx = Fx::new();
    let count = || -> i64 {
        fx.raw()
            .query_row(
                "SELECT count(*) FROM transparency_log WHERE intent = ?1",
                [ROTATION_REFUSED_INTENT],
                |row| row.get(0),
            )
            .unwrap()
    };
    let mut tracker = RefusalTracker::default();
    let no_key = "operator audit key unavailable: no key file";
    for tick in 0..3 {
        tracker.record(&fx.tl, no_key);
        fx.put(100 + tick, "the log keeps growing");
    }
    assert_eq!(count(), 1, "three ticks, one reason, one row");
    assert!(tracker.record(&fx.tl, "the segment directory is read-only"));
    assert_eq!(count(), 2, "a new reason is a new row");
    assert!(!tracker.record(&fx.tl, "the segment directory is read-only"));
    assert_eq!(count(), 2);
    // The refusal ends and comes back: it is said again.
    tracker.clear();
    assert!(tracker.record(&fx.tl, no_key));
    assert_eq!(count(), 3);
    let before: i64 = fx
        .raw()
        .query_row("SELECT count(*) FROM transparency_log", [], |r| r.get(0))
        .unwrap();
    fx.put(101, "still appending");
    let after: i64 = fx
        .raw()
        .query_row("SELECT count(*) FROM transparency_log", [], |r| r.get(0))
        .unwrap();
    assert_eq!(after, before + 1);
    let body: String = fx
        .raw()
        .query_row(
            "SELECT CAST(payload_redacted AS TEXT) FROM transparency_log WHERE intent = ?1 ORDER BY rowid LIMIT 1",
            [ROTATION_REFUSED_INTENT],
            |r| r.get(0),
        )
        .unwrap();
    assert!(body.contains("audit_key_unavailable"), "{body}");
}

/// The formula of the baseline record with its constants: the worked example of section 5.
#[test]
fn the_bound_formula_reproduces_the_baseline_records_worked_example() {
    let bound = disk_bound_bytes(1_000_000.0, 90, 30, 30);
    let record = 90_521_819_933_i64;
    assert!(
        (bound as i64 - record).abs() < 1_000_000,
        "{bound} against the record's {record}"
    );
    // The constants are the record's, as text.
    let text = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/testing/e36-audit-baseline.md"),
    )
    .unwrap();
    for constant in ["561.46", "25.12", "5,156,864", "669.43", "816", "0.3675"] {
        assert!(text.contains(constant), "the record no longer says {constant}");
    }
}

/// E36-REQ-40, scaled: a log of 1,200 days at 80 rows a day, sealed in 30-day segments and
/// expired under `audit_keep_days = 184`, stays at or under the bound of the baseline formula;
/// the same log never expired is over it; with a hold the status says the bound does not hold.
///
/// PLANTED RED: never expire (skip the `expire_segments` call): the retained bytes pass the bound
/// and the second assertion of the first half fails.
#[test]
fn a_scaled_run_stays_under_the_bound_and_a_hold_says_the_bound_does_not_hold() {
    const PER_DAY: i64 = 80;
    const DAYS: i64 = 1_200;
    let fx = Fx::new();
    let start = now_ns() - DAYS * DAY_NS;
    {
        let mut conn = fx.raw();
        let tx = conn.transaction().unwrap();
        {
            let mut insert = tx
                .prepare(
                    "INSERT INTO transparency_log (frame_id, timestamp_ns, spirit_pid, from_spirit_id, \
                     to_spirit_id, boot_nonce, capability_token, kind, intent, correlation_id, \
                     payload_redacted, origin) VALUES (?1, ?2, 7, '', '', ?3, NULL, 0, 'scaled.row', NULL, ?4, ?5)",
                )
                .unwrap();
            let payload = vec![b'x'; 160];
            for n in 0..(PER_DAY * DAYS) {
                let mut id = [0xAB; 16];
                id[..8].copy_from_slice(&(n as u64).to_be_bytes());
                let at = start + n * (DAY_NS / PER_DAY);
                insert
                    .execute(rusqlite::params![
                        &id[..],
                        at,
                        NONCE as i64,
                        &payload,
                        FrameOrigin::Kernel as i64
                    ])
                    .unwrap();
            }
        }
        tx.commit().unwrap();
    }
    // One segment per 30 days, the newest 30 days stay live.
    for window in 1..(DAYS / 30) {
        let cut = window * 30 * PER_DAY;
        fx.tl.rotate_through(cut, ALL).expect("seal one window");
    }
    let registry = fx.tl.segment_registry().unwrap();
    assert!(registry.len() >= 38, "{} segments", registry.len());

    let keep = KEEP_FLOOR_DAYS;
    // Never expired: the retained history is far beyond keep + span, so the bytes pass the bound.
    let before = fx.status(Ok(Some(keep))).to_json();
    assert_eq!(before["disk_bound"]["holds"], true, "{before}");
    assert_eq!(
        before["disk_bound"]["within_bound"], false,
        "1,200 days kept under a 184-day setting must exceed the bound: {}",
        before["disk_bound"]
    );

    // Expired: the same log, now.
    let expired = fx.tl.expire_segments(keep, now_ns() as u64).expect("expiry");
    assert!(expired.len() >= 30, "{} expired", expired.len());
    let after = fx.status(Ok(Some(keep))).to_json();
    assert_eq!(after["retention_state"], "bounded", "{after}");
    assert_eq!(after["disk_bound"]["holds"], true);
    assert_eq!(
        after["disk_bound"]["within_bound"], true,
        "bytes {} against bound {}",
        after["disk_bound"]["observed"]["audit_bytes_total"], after["disk_bound"]["bound_bytes"]
    );
    assert!(after["retained_age_days_max"].as_u64().unwrap() <= keep + 31);
    assert!(after["observed_span_days_max"].as_u64().unwrap() <= 31);

    // With a hold the status does not promise the bound.
    fx.raw()
        .execute(
            "UPDATE transparency_log SET payload_redacted = ?1 WHERE rowid = (SELECT max(rowid) - 5 FROM transparency_log)",
            [format!(r#"{{"principal_id":"{PRINCIPAL}"}}"#).as_bytes()],
        )
        .unwrap();
    fx.tl
        .place_legal_hold(PRINCIPAL, "litigation", None, 1)
        .unwrap();
    fx.tl.rotate_through(ALL, ALL).expect("seal the live window");
    let held = fx.status(Ok(Some(keep))).to_json();
    assert_ne!(held["retention_state"], "bounded", "{held}");
    assert_eq!(held["disk_bound"]["holds"], false);
    assert!(held["disk_bound"]["bound_bytes"].is_null());
}

/// A wall clock that jumps authorises nothing by itself: the Host loop's gate admits a segment to
/// expiry only when it was due on two checks an hour apart by a monotonic clock, on a Host with no
/// evidence store as on one with. The monotonic clock is injected, so the test waits for nothing.
///
/// PLANTED RED: ignore `options.admit` in `expire_dormant`: the first pass expires the segment.
#[test]
fn a_step_of_the_wall_clock_expires_nothing_before_the_second_check_an_hour_later() {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    let fx = Fx::with_old_segment();
    let base = Instant::now();
    let elapsed = Arc::new(AtomicU64::new(0));
    let seen = Arc::clone(&elapsed);
    let gate = DueGate::with_clock(
        Box::new(move || base + Duration::from_secs(seen.load(Ordering::SeqCst))),
        DUE_GATE_MIN_GAP,
    );
    let on = RotationPolicy {
        rotate_bytes: u64::MAX,
        rotate_days: 36_500,
        keep_days: Some(KEEP_FLOOR_DAYS),
    };
    let first = rotate_once_gated(&fx.tl, &on, ALL, false, true, Some(&gate)).unwrap();
    assert!(first.expired.is_empty(), "{first:?}");
    assert_eq!(first.skipped, vec![(1, ExpirySkip::NotYetAdmitted)]);
    assert!(skip_lines(&first.skipped)[0].contains("second check"));
    elapsed.store(3599, Ordering::SeqCst);
    let early = rotate_once_gated(&fx.tl, &on, ALL, false, true, Some(&gate)).unwrap();
    assert!(early.expired.is_empty(), "59 minutes is not an hour");
    elapsed.store(3600, Ordering::SeqCst);
    let second = rotate_once_gated(&fx.tl, &on, ALL, false, true, Some(&gate)).unwrap();
    assert_eq!(second.expired, vec![1]);
}
