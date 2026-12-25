//! Story 36.5 — the retention side of `maosctl audit status` (E36-REQ-42, -76, -128, -40).
//!
//! The status is composed here from conditions other stories produce, read as typed values:
//! [`EvidenceState`] (continuity, segment files, backfill, a failing checkpoint, the erasure
//! states), the registry, the legal holds and open erasures, the rotation blockers and the
//! read-only expiry outlook of `expiry.rs`. It writes nothing and takes no lock beyond a short
//! read of the adapter's connection, so it answers while a Host runs, while a rotation runs and
//! on a read-only disk.
//!
//! **Fail closed.** `retention_state` is `bounded` only when nothing is degraded and nothing
//! could not be read: a read that fails is listed in `unreadable` and reads `degraded_unreadable`
//! (a state this story adds to the contract's list, see the plan). `unbounded_unset` is reported
//! only when the key is unset and no cause that is independent of expiry applies.
//!
//! **The disk bound** is the formula of `docs/testing/e36-audit-baseline.md` with that record's
//! constants. Under a degraded condition no bound is promised: the status says so and shows the
//! observed figures.

// maos-control: audit_retention
// maos-control: checkpoint_coverage

use super::checkpoint::{BackfillProgress, SegmentFault};
use super::expiry::{Naming, EXPIRED_DIR_NAME};
use super::*;
use maos_tlog::continuity::{inspect, Inspection};
use maos_tlog::TreeState;
use std::path::PathBuf;

const DAY: u64 = 86_400_000_000_000;

/// Sealed bytes per row (`bytes.disk_bound_inputs.row_bytes_sealed`, median of the spike runs).
pub const BOUND_ROW_BYTES: f64 = 561.46;
/// `tlog_salt` bytes per salted row.
pub const BOUND_SALT_BYTES: f64 = 25.12;
/// Live file bytes left after a rotation (`live_bytes_floor_after_rotation`, spike).
pub const BOUND_LIVE_FLOOR_BYTES: f64 = 5_156_864.0;
/// Live bytes per row (`live_bytes_per_row`, spike).
pub const BOUND_LIVE_BYTES_PER_ROW: f64 = 669.43;
/// Manifest bytes per segment.
pub const BOUND_MANIFEST_BYTES: f64 = 816.0;
/// Tree-store bytes per salted row (`tree_store_bytes_per_salted_row`).
pub const BOUND_TREE_BYTES_PER_ROW: f64 = 0.3675;

/// The audit bytes the baseline formula allows:
/// `rows_per_day * (keep_days + observed_span_days) * (row_bytes + salt_bytes) + live_bytes +
/// manifests + tree_store`, with `live_bytes` the floor plus one rotation window of rows.
#[must_use]
pub fn disk_bound_bytes(
    rows_per_day: f64,
    keep_days: u64,
    observed_span_days: u64,
    rotate_days: u64,
) -> u64 {
    let retained_days = (keep_days + observed_span_days) as f64;
    let sealed = rows_per_day * retained_days * (BOUND_ROW_BYTES + BOUND_SALT_BYTES);
    let live =
        BOUND_LIVE_FLOOR_BYTES + rows_per_day * rotate_days as f64 * BOUND_LIVE_BYTES_PER_ROW;
    let segments = (retained_days / rotate_days.max(1) as f64).ceil() + 1.0;
    let manifests = BOUND_MANIFEST_BYTES * segments;
    let tree = BOUND_TREE_BYTES_PER_ROW * rows_per_day * retained_days;
    (sealed + live + manifests + tree).ceil() as u64
}

/// What the caller knows that the log does not.
#[derive(Debug, Clone)]
pub struct StatusInputs {
    /// The `audit_keep_days` policy as the process resolves it: `Ok(None)` unset, `Err` a value
    /// the policy refuses.
    pub keep_days: Result<Option<u64>, String>,
    /// The policy is not known to the caller (an offline status that found no Host file): the
    /// reason. The status then reads `degraded_unreadable`, never `unbounded_unset` or `bounded`.
    pub policy_unknown: Option<String>,
    /// `audit_rotate_bytes` and `audit_rotate_days`: when rotation is due decides whether a
    /// blocker holds it back, and the days enter the live-bytes term of the bound.
    pub rotate_bytes: u64,
    pub rotate_days: u64,
    /// The Host loop's gate period in seconds (a segment is due on two checks this far apart):
    /// a segment due for longer than this and still there is a degraded condition of its own.
    pub due_gate_secs: u64,
    pub now_ns: u64,
    /// Whether the audit key can be read now.
    pub key: Result<(), String>,
    /// Principals of the legal holds. `Err`: the holds cannot be read (fail closed).
    pub legal_holds: Result<Vec<String>, String>,
    /// A refusal the Host's rotation loop currently reports, other than a missing key.
    pub rotation_refusal: Option<String>,
}

/// One condition that prevents expiry, with its cause and the segments it concerns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Degraded {
    pub state: &'static str,
    pub cause: String,
    /// The first and last segment seq concerned, with the seqs between them that are.
    pub span: Option<(u64, u64)>,
    pub segments: Vec<u64>,
}

/// A rotation blocker and the insertion id it holds rotation below.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockerRow {
    pub blocker: &'static str,
    pub at_insertion_id: i64,
}

/// The audit status of one log.
#[derive(Debug, Clone)]
pub struct RetentionStatus {
    pub bytes_live: Option<u64>,
    pub bytes_segments: Option<u64>,
    pub bytes_tree_store: Option<u64>,
    pub oldest_retained_row_time: Option<i64>,
    pub floor_days: u64,
    pub audit_keep_days: Option<u64>,
    pub latest_checkpoint_size: Option<u64>,
    pub latest_checkpoint_signed_at: Option<i64>,
    pub tail_size: Option<u64>,
    pub retention_state: &'static str,
    pub observed_span_days_max: Option<u64>,
    pub retained_age_days_max: Option<u64>,
    pub rotation_blockers: Vec<BlockerRow>,
    pub backfill_progress: Option<BackfillProgress>,
    pub degraded: Vec<Degraded>,
    /// Segments due by age that stay, with the first reason each stays.
    pub kept_due: Vec<(u64, ExpirySkip)>,
    /// What could not be read. Never empty while the state reads `degraded_unreadable`.
    pub unreadable: Vec<String>,
    pub scrub_unreceipted: u64,
    pub running: bool,
    pub disk_bound: serde_json::Value,
    pub summary: Vec<String>,
}

const STATE_ORDER: [&str; 12] = [
    "degraded_erasure_recovery",
    "degraded_continuity",
    "degraded_segment_files",
    "degraded_key_missing",
    "degraded_backfill",
    "degraded_open_erasure",
    "degraded_hold",
    "degraded_rotation_blocked",
    "degraded_expiry_overdue",
    "degraded_over_bound",
    "scrub_wal_pending",
    "degraded_unreadable",
];
/// The causes that only matter once expiry is on.
const EXPIRY_ONLY: [&str; 5] = [
    "degraded_hold",
    "degraded_open_erasure",
    "degraded_backfill",
    "degraded_expiry_overdue",
    "degraded_over_bound",
];

impl RetentionStatus {
    /// `bounded` and nothing else.
    #[must_use]
    pub fn is_bounded(&self) -> bool {
        self.retention_state == "bounded"
    }

    /// The status as the contract's fields, plus the causes.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        let degraded: Vec<_> = self
            .degraded
            .iter()
            .map(|d| {
                serde_json::json!({
                    "state": d.state,
                    "cause": d.cause,
                    "segment_span": d.span.map(|(a, z)| serde_json::json!({"first_seq": a, "last_seq": z})),
                    "segments": d.segments,
                })
            })
            .collect();
        let kept: Vec<_> = self
            .kept_due
            .iter()
            .map(|(seq, skip)| {
                serde_json::json!({"seq": seq, "reason": skip.word(), "detail": skip.describe()})
            })
            .collect();
        let blockers: Vec<_> = self
            .rotation_blockers
            .iter()
            .map(
                |b| serde_json::json!({"blocker": b.blocker, "at_insertion_id": b.at_insertion_id}),
            )
            .collect();
        let backfill = self.backfill_progress.as_ref().map(|b| {
            serde_json::json!({
                "leafed_through_id": b.leafed_through_id,
                "backfill_target_id": b.backfill_target_id,
                "rows_done": b.rows_done,
                "rows_per_second": b.rows_per_second,
                "eta_secs": b.eta_secs,
            })
        });
        serde_json::json!({
            "schema": "maos.audit-status.v1",
            "bytes_live": self.bytes_live,
            "bytes_segments": self.bytes_segments,
            "bytes_tree_store": self.bytes_tree_store,
            "oldest_retained_row_time": self.oldest_retained_row_time,
            "floor_days": self.floor_days,
            "audit_keep_days": self.audit_keep_days,
            "latest_checkpoint_size": self.latest_checkpoint_size,
            "latest_checkpoint_signed_at": self.latest_checkpoint_signed_at,
            "tail_size": self.tail_size,
            "retention_state": self.retention_state,
            "observed_span_days_max": self.observed_span_days_max,
            "retained_age_days_max": self.retained_age_days_max,
            "rotation_blockers": blockers,
            "backfill_progress": backfill,
            "degraded": degraded,
            "segments_due_and_kept": kept,
            "unreadable": self.unreadable,
            "scrub_unreceipted": self.scrub_unreceipted,
            "process_runs_evidence": self.running,
            "disk_bound": self.disk_bound,
            "summary": self.summary,
        })
    }
}

/// The evidence conditions, read from a running adapter or (offline) from the files.
struct Facts {
    running: bool,
    continuity: Option<String>,
    segment_faults: Vec<SegmentFault>,
    backfill: Option<BackfillProgress>,
    failing: Option<(String, String)>,
    scrub_wal_pending: bool,
    forget_wal_pending: bool,
    scrub_unreceipted: u64,
    pending_scrub: Option<(u64, i64, i64, i64, String)>,
}

/// Which principals one retained segment holds a frame of.
struct SegmentNaming {
    seq: u64,
    matched: Vec<bool>,
    unreadable: Option<String>,
}

struct Live {
    bytes_live: u64,
    oldest: Option<i64>,
    newest: Option<i64>,
    rows: u64,
    tree: Option<TreeState>,
    checkpoint: Option<(u64, Option<i64>)>,
    unleafed: u64,
}

fn note(list: &mut Vec<String>, what: &str, why: String) {
    list.push(format!("{what}: {why}"));
}

fn span_of(segments: &[u64]) -> Option<(u64, u64)> {
    Some((*segments.iter().min()?, *segments.iter().max()?))
}

impl TransparencyLogAdapter {
    /// The audit status. Nothing is written or locked for long; every read that fails is listed
    /// and keeps the state from reading `bounded`.
    #[must_use]
    pub fn retention_status(&self, inputs: &StatusInputs) -> RetentionStatus {
        let mut unreadable: Vec<String> = Vec::new();
        let mut degraded: Vec<Degraded> = Vec::new();

        if let Some(why) = &inputs.policy_unknown {
            note(&mut unreadable, "the retention policy", why.clone());
        }
        let keep = match &inputs.keep_days {
            Ok(keep) => *keep,
            Err(why) => {
                degraded.push(Degraded {
                    state: "degraded_rotation_blocked",
                    cause: format!("the retention policy is refused: {why}"),
                    span: None,
                    segments: Vec::new(),
                });
                None
            }
        };

        let registry = match self.segment_registry() {
            Ok(registry) => registry,
            Err(error) => {
                note(&mut unreadable, "the segment registry", error.to_string());
                Vec::new()
            }
        };
        let retained: Vec<&SegmentRef> = registry
            .iter()
            .filter(|segment| segment.expired_at_ns.is_none())
            .collect();

        // The aggregates are read on a read-only connection of their own: no adapter mutex is
        // taken for a scan, so a status never stalls an append.
        let reader = match self.status_reader() {
            Ok(reader) => Some(reader),
            Err(why) => {
                note(&mut unreadable, "the log", why);
                None
            }
        };
        let live = match reader.as_ref().map(Self::read_live) {
            Some(Ok(live)) => Some(live),
            Some(Err(why)) => {
                note(&mut unreadable, "the live log", why);
                None
            }
            None => None,
        };
        let tree = live.as_ref().and_then(|l| l.tree.clone());

        let facts = match self.read_facts(tree.as_ref(), reader.as_ref()) {
            Ok(facts) => Some(facts),
            Err(why) => {
                note(&mut unreadable, "the evidence state", why);
                None
            }
        };

        // Bytes of the segments and of the archived manifests.
        let bytes_segments = match self.segment_bytes(&retained) {
            Ok(bytes) => Some(bytes),
            Err(why) => {
                note(&mut unreadable, "the segment files", why);
                None
            }
        };

        // Rotation blockers.
        let mut blockers = Vec::new();
        match self.rotation_blocker_rowids() {
            Ok(rowids) => {
                for (blocker, at) in [
                    ("open_forget_intent", rowids.open_forget_intent),
                    (
                        "outstanding_redistill_request",
                        rowids.outstanding_redistill_request,
                    ),
                    ("completed_forget_marker", rowids.completed_forget_marker),
                ] {
                    if let Some(at_insertion_id) = at {
                        blockers.push(BlockerRow {
                            blocker,
                            at_insertion_id,
                        });
                    }
                }
            }
            Err(error) => note(&mut unreadable, "the rotation blockers", error.to_string()),
        }
        // A blocker is listed always; it reads degraded only while rotation is due and the cut
        // reaches it (a completed-forget marker, for one, stays in the log for good).
        if let Some(lowest) = blockers.iter().map(|b| b.at_insertion_id).min() {
            let due = match reader.as_ref() {
                Some(conn) => Self::rotation_cut(
                    conn,
                    Some(inputs.rotate_bytes),
                    Some(inputs.rotate_days),
                    inputs.now_ns,
                ),
                None => Ok(None),
            };
            match due {
                Ok(Some(cut)) if cut >= lowest => {
                    let names: Vec<String> = blockers
                        .iter()
                        .map(|b| {
                            format!(
                                "{} (holds rotation below insertion id {})",
                                b.blocker, b.at_insertion_id
                            )
                        })
                        .collect();
                    degraded.push(Degraded {
                        state: "degraded_rotation_blocked",
                        cause: format!("a due rotation is held back by: {}", names.join("; ")),
                        span: None,
                        segments: Vec::new(),
                    });
                }
                Ok(_) => {}
                Err(error) => note(&mut unreadable, "when rotation is due", error.to_string()),
            }
        }
        if let Some(why) = &inputs.rotation_refusal {
            degraded.push(Degraded {
                state: "degraded_rotation_blocked",
                cause: format!("rotation was refused: {why}"),
                span: None,
                segments: Vec::new(),
            });
        }

        // The key.
        let active = tree.is_some();
        if let Err(why) = &inputs.key {
            degraded.push(Degraded {
                state: "degraded_key_missing",
                cause: format!(
                    "the audit key cannot be read ({why}); rotation is refused{}",
                    if active || keep.is_some() {
                        " and no segment can expire (retention_key_missing)"
                    } else {
                        ""
                    }
                ),
                span: None,
                segments: Vec::new(),
            });
        }

        // Evidence conditions.
        let mut scrub_unreceipted = 0;
        let mut running = false;
        let mut backfill_progress = None;
        if let Some(facts) = &facts {
            running = facts.running;
            scrub_unreceipted = facts.scrub_unreceipted;
            backfill_progress.clone_from(&facts.backfill);
            if let Some(pending) = &facts.pending_scrub {
                degraded.push(Degraded {
                    state: "degraded_erasure_recovery",
                    cause: format!(
                        "a sealed scrub of segment {} is unfinished (operation {}, ids {}..={}, phase {}); export refuses and expiry waits",
                        pending.0, pending.1, pending.2, pending.3, pending.4
                    ),
                    span: Some((pending.0, pending.0)),
                    segments: vec![pending.0],
                });
            }
            if let Some(why) = &facts.continuity {
                degraded.push(Degraded {
                    state: "degraded_continuity",
                    cause: format!("checkpoint continuity is broken: {why}; no head is signed and nothing expires"),
                    span: span_of(&retained.iter().map(|s| s.seq).collect::<Vec<_>>()),
                    segments: retained.iter().map(|s| s.seq).collect(),
                });
            }
            if !facts.segment_faults.is_empty() {
                let seqs: Vec<u64> = facts.segment_faults.iter().map(|f| f.seq).collect();
                let what: Vec<String> = facts
                    .segment_faults
                    .iter()
                    .map(|f| format!("segment {} ({}): {}", f.seq, f.file, f.problem))
                    .collect();
                degraded.push(Degraded {
                    state: "degraded_segment_files",
                    cause: format!(
                        "registered segment files are damaged: {}; export refuses and expiry waits",
                        what.join("; ")
                    ),
                    span: span_of(&seqs),
                    segments: seqs,
                });
            }
            if let Some(progress) = &facts.backfill {
                degraded.push(Degraded {
                    state: "degraded_backfill",
                    cause: format!(
                        "the backfill is not finished: {} of {} insertion ids leafed; no segment expires until it is",
                        progress.leafed_through_id, progress.backfill_target_id
                    ),
                    span: span_of(&retained.iter().map(|s| s.seq).collect::<Vec<_>>()),
                    segments: retained.iter().map(|s| s.seq).collect(),
                });
            }
            if let Some((code, message)) = &facts.failing {
                if code == "checkpoint_key_unavailable" && inputs.key.is_ok() {
                    degraded.push(Degraded {
                        state: "degraded_key_missing",
                        cause: format!(
                            "the last checkpoint failed for want of the key ({message})"
                        ),
                        span: None,
                        segments: Vec::new(),
                    });
                } else if code == "checkpoint_key_unavailable" {
                    // Already named by the key probe.
                } else {
                    degraded.push(Degraded {
                        state: "degraded_continuity",
                        cause: format!("a checkpoint failure is open ({code}): {message}"),
                        span: None,
                        segments: Vec::new(),
                    });
                }
            }
            if facts.scrub_wal_pending || facts.forget_wal_pending {
                let which = match (facts.scrub_wal_pending, facts.forget_wal_pending) {
                    (true, true) => "a scrub and a forget or uninstall",
                    (true, false) => "a scrub",
                    _ => "a forget or an uninstall",
                };
                degraded.push(Degraded {
                    state: "scrub_wal_pending",
                    cause: format!("the WAL truncate after {which} did not finish; erased bytes or ids may remain in the WAL until it does"),
                    span: None,
                    segments: Vec::new(),
                });
            }
        }

        // Legal holds and open erasures: which segments they keep. The principals of both are
        // looked for in ONE scan of each retained segment.
        let hold_principals: Vec<String> = inputs.legal_holds.clone().unwrap_or_default();
        let mut erasure_principals: Vec<String> = Vec::new();
        let mut subject_unreadable = false;
        let mut erasures_read = true;
        match reader
            .as_ref()
            .map(|conn| Self::outstanding_forget_intents_on(conn, None))
        {
            Some(Ok(intents)) => {
                for (_, principal, _) in intents {
                    match principal {
                        Some(principal) => erasure_principals.push(principal),
                        None => subject_unreadable = true,
                    }
                }
            }
            Some(Err(error)) => {
                erasures_read = false;
                let text = error.to_string();
                let hint = if text.contains("no such table") {
                    " (this log was never opened read-write by this version: start the Host once)"
                } else {
                    ""
                };
                note(
                    &mut unreadable,
                    "the open erasures",
                    format!("{text}{hint}"),
                );
            }
            None => erasures_read = false,
        }
        let mut everyone = hold_principals.clone();
        everyone.extend(erasure_principals.iter().cloned());
        let scan = self.naming_scan(&retained, &everyone);
        for entry in &scan {
            if let Some(why) = &entry.unreadable {
                note(&mut unreadable, "a segment checked for holds", why.clone());
            }
        }
        let keeps = |range: std::ops::Range<usize>| -> Vec<u64> {
            scan.iter()
                .filter(|e| e.matched[range.clone()].iter().any(|m| *m))
                .map(|e| e.seq)
                .collect()
        };
        match &inputs.legal_holds {
            Ok(principals) => {
                let seqs = keeps(0..hold_principals.len());
                if !seqs.is_empty() {
                    degraded.push(Degraded {
                        state: "degraded_hold",
                        cause: format!(
                            "{} legal hold(s) keep {} segment(s)",
                            principals.len(),
                            seqs.len()
                        ),
                        span: span_of(&seqs),
                        segments: seqs,
                    });
                }
            }
            Err(why) => {
                let seqs: Vec<u64> = retained.iter().map(|s| s.seq).collect();
                degraded.push(Degraded {
                    state: "degraded_hold",
                    cause: format!("the legal holds cannot be read ({why}); every segment is kept (fail closed)"),
                    span: span_of(&seqs),
                    segments: seqs,
                });
            }
        }
        if subject_unreadable {
            let seqs: Vec<u64> = retained.iter().map(|s| s.seq).collect();
            degraded.push(Degraded {
                state: "degraded_open_erasure",
                cause: "an erasure is open whose subject cannot be read; every segment is kept (fail closed)".into(),
                span: span_of(&seqs),
                segments: seqs,
            });
        } else if !erasure_principals.is_empty() {
            let seqs = keeps(hold_principals.len()..everyone.len());
            // An erasure that names no sealed segment prevents nothing yet.
            if !seqs.is_empty() {
                degraded.push(Degraded {
                    state: "degraded_open_erasure",
                    cause: format!(
                        "{} open erasure(s); {} segment(s) hold a frame of the principal",
                        erasure_principals.len(),
                        seqs.len()
                    ),
                    span: span_of(&seqs),
                    segments: seqs,
                });
            }
        }
        let naming = if inputs.legal_holds.is_err() || subject_unreadable || !erasures_read {
            Naming::Unreadable
        } else {
            Naming::Segments(
                scan.iter()
                    .filter(|e| e.matched.iter().any(|m| *m))
                    .map(|e| e.seq)
                    .collect(),
            )
        };

        // What an expiry pass would do with the segments due by age.
        let mut kept_due = Vec::new();
        if let Some(days) = keep {
            if days >= KEEP_FLOOR_DAYS {
                match self.expiry_outlook(days, inputs.now_ns, &naming) {
                    Ok(list) => {
                        for (seq, skip) in &list {
                            let state = match skip {
                                ExpirySkip::ScrubPending | ExpirySkip::ErasureRecovery => {
                                    Some("degraded_erasure_recovery")
                                }
                                ExpirySkip::ContinuityBroken => Some("degraded_continuity"),
                                ExpirySkip::SegmentFiles => Some("degraded_segment_files"),
                                ExpirySkip::KeyMissing if inputs.key.is_ok() => {
                                    Some("degraded_key_missing")
                                }
                                ExpirySkip::BackfillIncomplete => Some("degraded_backfill"),
                                ExpirySkip::NodesMismatch(_) | ExpirySkip::ArchiveUnusable(_) => {
                                    Some("degraded_rotation_blocked")
                                }
                                // Named above, or the normal wait of the pipeline.
                                ExpirySkip::Held
                                | ExpirySkip::KeyMissing
                                | ExpirySkip::NoCoveringHead
                                | ExpirySkip::NotDue
                                | ExpirySkip::NotYetAdmitted => None,
                            };
                            if let Some(state) = state {
                                if !degraded
                                    .iter()
                                    .any(|d| d.state == state && d.segments.contains(seq))
                                {
                                    degraded.push(Degraded {
                                        state,
                                        cause: format!("segment {seq} stays: {}", skip.describe()),
                                        span: Some((*seq, *seq)),
                                        segments: vec![*seq],
                                    });
                                }
                            }
                        }
                        kept_due = list;
                    }
                    Err(error) => note(&mut unreadable, "the expiry outlook", error.to_string()),
                }
                // A segment due for longer than one gate period still stands: whatever the cause
                // (a covering head that never comes, a Host that is stopped), nothing is expiring.
                let gate_ns = i64::try_from(inputs.due_gate_secs.saturating_mul(1_000_000_000))
                    .unwrap_or(i64::MAX);
                let threshold = inputs.now_ns.saturating_sub(days.saturating_mul(DAY)) as i64;
                let mut overdue: std::collections::BTreeMap<String, Vec<u64>> = Default::default();
                for segment in retained.iter().filter(|s| {
                    s.max_timestamp_ns < threshold && threshold - s.max_timestamp_ns > gate_ns
                }) {
                    if degraded.iter().any(|d| {
                        d.segments.contains(&segment.seq) && d.state != "degraded_unreadable"
                    }) {
                        continue;
                    }
                    let why = kept_due
                        .iter()
                        .find(|(seq, _)| *seq == segment.seq)
                        .map_or_else(
                            || "nothing prevents it, but the Host's policy task has not expired it (the Host is stopped, or its task is not reaching it)".to_owned(),
                            |(_, skip)| skip.describe(),
                        );
                    overdue.entry(why).or_default().push(segment.seq);
                }
                for (why, seqs) in overdue {
                    degraded.push(Degraded {
                        state: "degraded_expiry_overdue",
                        cause: format!(
                            "{} segment(s) have been due for more than {} s and still stay: {why}",
                            seqs.len(),
                            inputs.due_gate_secs
                        ),
                        span: span_of(&seqs),
                        segments: seqs,
                    });
                }
            }
        }

        if !unreadable.is_empty() {
            degraded.push(Degraded {
                state: "degraded_unreadable",
                cause: format!("could not be read: {}", unreadable.join("; ")),
                span: None,
                segments: Vec::new(),
            });
        }

        // Fields from the registry and the live log.
        let oldest_segment = retained.iter().map(|s| s.min_timestamp_ns).min();
        let newest_segment = retained.iter().map(|s| s.max_timestamp_ns).max();
        let oldest = [oldest_segment, live.as_ref().and_then(|l| l.oldest)]
            .into_iter()
            .flatten()
            .min();
        let newest = [newest_segment, live.as_ref().and_then(|l| l.newest)]
            .into_iter()
            .flatten()
            .max();
        let observed_span_days_max = retained
            .iter()
            .map(|s| ((s.max_timestamp_ns - s.min_timestamp_ns).max(0) as u64).div_ceil(DAY))
            .max()
            .or(Some(0))
            .filter(|_| live.is_some());
        let retained_age_days_max =
            oldest.map(|t| inputs.now_ns.saturating_sub(t.max(0) as u64) / DAY);
        let disk_bound = self.bound_report(
            inputs,
            keep,
            &degraded,
            &retained,
            live.as_ref(),
            (oldest, newest),
            observed_span_days_max.unwrap_or(0),
            (live.as_ref().map(|l| l.bytes_live), bytes_segments),
        );
        // Under the stated conditions the bound is a promise: bytes above it are a degraded
        // condition of their own.
        if disk_bound["holds"] == true && disk_bound["within_bound"] == false {
            degraded.push(Degraded {
                state: "degraded_over_bound",
                cause: format!(
                    "the audit store holds {} bytes, above the {} bytes the baseline formula allows under the stated conditions",
                    disk_bound["observed"]["audit_bytes_total"], disk_bound["bound_bytes"]
                ),
                span: None,
                segments: Vec::new(),
            });
        }
        let state = self.state_of(&degraded, keep);
        let summary = summarise(
            state,
            keep,
            &degraded,
            &kept_due,
            tree.as_ref(),
            &inputs.key,
        );

        RetentionStatus {
            bytes_live: live.as_ref().map(|l| l.bytes_live),
            bytes_segments,
            bytes_tree_store: live.as_ref().map(|l| {
                l.tree
                    .as_ref()
                    .map_or(0, |t| u64::try_from(t.store_bytes).unwrap_or(0))
            }),
            oldest_retained_row_time: oldest,
            floor_days: KEEP_FLOOR_DAYS,
            audit_keep_days: keep,
            latest_checkpoint_size: live.as_ref().and_then(|l| l.checkpoint.map(|c| c.0)),
            latest_checkpoint_signed_at: live.as_ref().and_then(|l| l.checkpoint.and_then(|c| c.1)),
            tail_size: live.as_ref().and_then(|l| {
                l.tree
                    .as_ref()
                    .map(|t| t.leaf_count.saturating_sub(t.signed_size.unwrap_or(0)) + l.unleafed)
            }),
            retention_state: state,
            observed_span_days_max,
            retained_age_days_max,
            rotation_blockers: blockers,
            backfill_progress,
            degraded,
            kept_due,
            unreadable,
            scrub_unreceipted,
            running,
            disk_bound,
            summary,
        }
    }

    /// The one state the list of causes reads as.
    fn state_of(&self, degraded: &[Degraded], keep: Option<u64>) -> &'static str {
        let first = STATE_ORDER
            .iter()
            .copied()
            .find(|state| degraded.iter().any(|d| d.state == *state));
        match (first, keep) {
            (None, None) => "unbounded_unset",
            (None, Some(_)) => "bounded",
            (Some(_), None) if degraded.iter().all(|d| EXPIRY_ONLY.contains(&d.state)) => {
                "unbounded_unset"
            }
            (Some(state), _) => state,
        }
    }

    /// A read-only connection to the live log, opened for one status call.
    fn status_reader(&self) -> Result<Connection, String> {
        let path = self
            .inner
            .lock()
            .conn
            .path()
            .map(PathBuf::from)
            .filter(|path| !path.as_os_str().is_empty())
            .ok_or_else(|| "the log is not a file".to_owned())?;
        open_log_connection(&path, LogRole::ReadOnly).map_err(|e| e.to_string())
    }

    /// The live figures. Row counts are the span of insertion ids (rotation removes a prefix, so
    /// the live ids are contiguous), and the oldest and newest times are those of the first and
    /// the last row by insertion order: nothing here scans the table.
    fn read_live(conn: &Connection) -> Result<Live, String> {
        let text = |e: rusqlite::Error| e.to_string();
        let bytes_live = maos_tlog::counted_used_bytes(conn).map_err(text)?;
        let (first, last): (Option<i64>, Option<i64>) = conn
            .query_row(
                "SELECT min(rowid), max(rowid) FROM transparency_log",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(text)?;
        let at = |sql: &str| -> Result<Option<i64>, String> {
            conn.query_row(sql, [], |row| row.get(0))
                .optional()
                .map_err(text)
        };
        let oldest = at("SELECT timestamp_ns FROM transparency_log ORDER BY rowid LIMIT 1")?;
        let newest = at("SELECT timestamp_ns FROM transparency_log ORDER BY rowid DESC LIMIT 1")?;
        let rows = match (first, last) {
            (Some(a), Some(z)) => u64::try_from(z - a + 1).unwrap_or(0),
            _ => 0,
        };
        let tree = maos_tlog::read_state(conn).map_err(|e| e.to_string())?;
        let (checkpoint, unleafed) = match (&tree, last) {
            (Some(state), last) => {
                let checkpoint: Option<(i64, Option<i64>)> = conn
                    .query_row(
                        "SELECT size, signed_at_ns FROM tlog_checkpoint ORDER BY size DESC LIMIT 1",
                        [],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()
                    .map_err(text)?;
                let behind = (last.unwrap_or(0) - state.leafed_through_id).max(0);
                (
                    checkpoint.map(|(size, at)| (u64::try_from(size).unwrap_or(0), at)),
                    u64::try_from(behind).unwrap_or(0),
                )
            }
            (None, _) => (None, 0),
        };
        Ok(Live {
            bytes_live,
            oldest,
            newest,
            rows,
            tree,
            checkpoint,
            unleafed,
        })
    }

    /// The evidence conditions: a Host that runs the store knows them in memory; any other
    /// process reads them from the files (the signer file against the database, the segment
    /// files, `tlog_state`).
    fn read_facts(
        &self,
        tree: Option<&TreeState>,
        reader: Option<&Connection>,
    ) -> Result<Facts, String> {
        let state = self.evidence_state().map_err(|e| e.to_string())?;
        let pending_scrub = state
            .erasure
            .degraded_erasure_recovery
            .as_ref()
            .map(|p| (p.seq, p.op_id, p.first_id, p.last_id, p.phase.to_owned()));
        let mut facts = Facts {
            running: state.running,
            continuity: state.degraded_continuity.as_ref().map(ToString::to_string),
            segment_faults: state.degraded_segment_files.clone().unwrap_or_default(),
            backfill: state.degraded_backfill.clone(),
            failing: state
                .failing
                .as_ref()
                .map(|f| (f.code.to_owned(), f.message.clone())),
            scrub_wal_pending: state.erasure.scrub_wal_pending,
            forget_wal_pending: self.inner.lock().forget_truncate_pending,
            scrub_unreceipted: state.erasure.scrub_unreceipted,
            pending_scrub,
        };
        let Some(tree) = tree else {
            return Ok(facts);
        };
        if state.running {
            return Ok(facts);
        }
        // Not this process's store: read what a start would find.
        let dir = self
            .audit_dir()
            .map(Path::to_path_buf)
            .ok_or_else(|| "the log is not a file with an audit directory".to_owned())?;
        let conn = reader.ok_or_else(|| "the log cannot be read".to_owned())?;
        let inspection = inspect(conn, &dir).map_err(|e| e.to_string())?;
        match inspection {
            Inspection::Broken(broken) => facts.continuity = Some(broken.to_string()),
            Inspection::Interrupted { .. } => {
                facts.continuity = Some(
                    "the evidence store was activated but its first head was never signed".into(),
                );
            }
            Inspection::Dormant | Inspection::Healthy(_) | Inspection::DatabaseAhead { .. } => {}
        }
        facts.segment_faults = self.check_segment_files().map_err(|e| e.to_string())?;
        if !tree.backfill_done {
            let left = (tree.backfill_target_id - tree.leafed_through_id).max(0);
            facts.backfill = Some(BackfillProgress {
                leafed_through_id: tree.leafed_through_id,
                backfill_target_id: tree.backfill_target_id,
                rows_done: tree.leafed_through_id,
                rows_per_second: None,
                eta_secs: (left == 0).then_some(0),
            });
        }
        let failing: i64 = conn
            .query_row("SELECT failing FROM tlog_state WHERE id = 1", [], |r| {
                r.get(0)
            })
            .map_err(|e| e.to_string())?;
        if failing != 0 && facts.failing.is_none() {
            facts.failing = Some((
                "checkpoint_store_unreadable".into(),
                "a checkpoint failure episode is open in the log (checkpoint.failed)".into(),
            ));
        }
        Ok(facts)
    }

    /// Sizes of the retained segment files and manifests and of the archived manifests.
    fn segment_bytes(&self, retained: &[&SegmentRef]) -> Result<u64, String> {
        let Some(dir) = self.segments_dir.as_deref() else {
            return Ok(0);
        };
        let mut total = 0u64;
        for segment in retained {
            for name in [segment.file_name(), segment.manifest_name()] {
                let meta =
                    std::fs::metadata(dir.join(&name)).map_err(|e| format!("{name}: {e}"))?;
                total = total.saturating_add(meta.len());
            }
        }
        match std::fs::read_dir(dir.join(EXPIRED_DIR_NAME)) {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry.map_err(|e| e.to_string())?;
                    let meta = entry.metadata().map_err(|e| e.to_string())?;
                    if meta.is_file() {
                        total = total.saturating_add(meta.len());
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("the archive of expired manifests: {error}")),
        }
        Ok(total)
    }

    /// For each of `segments`, which of `principals` it holds a frame of, read in ONE scan of the
    /// segment for all of them. A segment that cannot be opened or read counts as holding every
    /// one (fail closed) and says why.
    fn naming_scan(&self, segments: &[&SegmentRef], principals: &[String]) -> Vec<SegmentNaming> {
        segments
            .iter()
            .map(|segment| {
                let mut entry = SegmentNaming {
                    seq: segment.seq,
                    matched: vec![false; principals.len()],
                    unreadable: None,
                };
                if principals.is_empty() {
                    return entry;
                }
                let scanned = self
                    .open_segment(segment)
                    .map_err(|e| e.to_string())
                    .and_then(|sealed| {
                        let mut statement = sealed
                            .prepare("SELECT kind, payload_redacted FROM transparency_log")
                            .map_err(|e| e.to_string())?;
                        let mut rows = statement.query([]).map_err(|e| e.to_string())?;
                        while let Some(row) = rows.next().map_err(|e| e.to_string())? {
                            let kind: i64 = row.get(0).map_err(|e| e.to_string())?;
                            let body: Vec<u8> = row.get(1).map_err(|e| e.to_string())?;
                            for (index, principal) in principals.iter().enumerate() {
                                if entry.matched[index] || principal.is_empty() {
                                    continue;
                                }
                                let may = matches!(kind, 28 | 29)
                                    || body
                                        .windows(principal.len())
                                        .any(|window| window == principal.as_bytes());
                                if may && Self::subject_in_frame(kind, &body, principal) {
                                    entry.matched[index] = true;
                                }
                            }
                            if entry.matched.iter().all(|m| *m) {
                                break;
                            }
                        }
                        Ok(())
                    });
                if let Err(why) = scanned {
                    entry.matched = vec![true; principals.len()];
                    entry.unreadable = Some(format!("segment {}: {why}", segment.seq));
                }
                entry
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn bound_report(
        &self,
        inputs: &StatusInputs,
        keep: Option<u64>,
        degraded: &[Degraded],
        retained: &[&SegmentRef],
        live: Option<&Live>,
        (oldest, newest): (Option<i64>, Option<i64>),
        span_days: u64,
        (bytes_live, bytes_segments): (Option<u64>, Option<u64>),
    ) -> serde_json::Value {
        let sealed_rows: u64 = retained.iter().map(|s| s.row_count).sum();
        let rows = sealed_rows + live.map_or(0, |l| l.rows);
        let days = match (oldest, newest) {
            (Some(a), Some(z)) if z > a => ((z - a) as f64 / DAY as f64).max(1.0),
            _ => 1.0,
        };
        let rows_per_day = rows as f64 / days;
        let tree = live
            .and_then(|l| l.tree.as_ref())
            .map_or(0, |t| u64::try_from(t.store_bytes).unwrap_or(0));
        let total = match (bytes_live, bytes_segments) {
            (Some(a), Some(b)) => Some(a.saturating_add(b).saturating_add(tree)),
            _ => None,
        };
        let unmet: Vec<&str> = if inputs.policy_unknown.is_some() {
            vec!["policy_unknown"]
        } else if keep.is_none() {
            vec!["unbounded_unset"]
        } else {
            let mut states: Vec<&str> = degraded.iter().map(|d| d.state).collect();
            states.sort_unstable();
            states.dedup();
            states
        };
        let observed = serde_json::json!({
            "rows": rows,
            "rows_per_day": rows_per_day,
            "observed_span_days": span_days,
            "audit_bytes_total": total,
        });
        let constants = serde_json::json!({
            "record": "docs/testing/e36-audit-baseline.md",
            "row_bytes": BOUND_ROW_BYTES,
            "salt_bytes": BOUND_SALT_BYTES,
            "live_floor_bytes": BOUND_LIVE_FLOOR_BYTES,
            "live_bytes_per_row": BOUND_LIVE_BYTES_PER_ROW,
            "manifest_bytes_per_segment": BOUND_MANIFEST_BYTES,
            "tree_bytes_per_row": BOUND_TREE_BYTES_PER_ROW,
        });
        match (keep, unmet.is_empty()) {
            (Some(keep), true) => {
                let bound = disk_bound_bytes(rows_per_day, keep, span_days, inputs.rotate_days);
                serde_json::json!({
                    "holds": true,
                    "bound_bytes": bound,
                    "within_bound": total.map(|t| t <= bound),
                    "observed": observed,
                    "constants": constants,
                })
            }
            _ => serde_json::json!({
                "holds": false,
                "unmet_conditions": unmet,
                "bound_bytes": null,
                "formula_bytes": keep.map(|keep| disk_bound_bytes(rows_per_day, keep, span_days, inputs.rotate_days)),
                "note": "no bound is promised: a hold, an open erasure, a missing key, an unset key, a rotation blocker or an unfinished backfill keeps the audit store from shrinking",
                "observed": observed,
                "constants": constants,
            }),
        }
    }

    /// The principals a status passes to the expiry outlook, read from this adapter's bound
    /// legal-hold authority (a Host's own adapter).
    pub fn legal_hold_principals(&self) -> Result<Vec<String>, String> {
        let inner = self.inner.lock();
        let authority = inner
            .legal_hold_authority
            .ok_or_else(|| AuditError::LegalHoldAuthorityUnbound.to_string())?;
        Self::read_legal_holds(&inner.conn, authority)
            .map(|holds| holds.into_iter().map(|h| h.principal_id).collect())
            .map_err(|e| e.to_string())
    }

    /// Why each segment that is due by age under `keep_days` would stay, read without touching
    /// anything: what `maosctl audit rotate` prints and what the status lists. `holds` are the
    /// principals of the legal holds as the caller read them (`Err`: unreadable, which keeps
    /// every segment).
    ///
    /// # Errors
    /// The registry, the open erasures or the tree state cannot be read.
    pub fn kept_due_segments(
        &self,
        keep_days: u64,
        now_ns: u64,
        holds: &Result<Vec<String>, String>,
    ) -> Result<Vec<(u64, ExpirySkip)>, RotationError> {
        let naming = match holds {
            Err(_) => Naming::Unreadable,
            Ok(principals) => {
                let open = {
                    let inner = self.inner.lock();
                    Self::outstanding_forget_intents_on(&inner.conn, None)?
                };
                if open.iter().any(|(_, principal, _)| principal.is_none()) {
                    Naming::Unreadable
                } else {
                    let mut all = principals.clone();
                    all.extend(open.into_iter().filter_map(|(_, principal, _)| principal));
                    let threshold = now_ns.saturating_sub(keep_days.saturating_mul(DAY)) as i64;
                    let registry = self.segment_registry()?;
                    let due: Vec<&SegmentRef> = registry
                        .iter()
                        .filter(|s| s.expired_at_ns.is_none() && s.max_timestamp_ns < threshold)
                        .collect();
                    let scan = self.naming_scan(&due, &all);
                    Naming::Segments(
                        scan.iter()
                            .filter(|e| e.matched.iter().any(|m| *m))
                            .map(|e| e.seq)
                            .collect(),
                    )
                }
            }
        };
        self.expiry_outlook(keep_days, now_ns, &naming)
    }

    /// Write the rotation-refused row, once per distinct `reason` the caller tracks (E36-REQ-59).
    /// A telemetry row, never evidence; it may itself expire. `false`: the row could not be
    /// written (a full or read-only disk) and the caller tries again at the next refusal.
    pub fn journal_rotation_refused(&self, code: &str, reason: &str) -> bool {
        self.try_journal(
            ROTATION_REFUSED_INTENT,
            serde_json::json!({ "code": code, "reason": reason }),
        )
    }
}

/// Intent of the row written once per distinct reason rotation is refused.
pub const ROTATION_REFUSED_INTENT: &str = "audit.rotation.refused";

fn summarise(
    state: &str,
    keep: Option<u64>,
    degraded: &[Degraded],
    kept_due: &[(u64, ExpirySkip)],
    tree: Option<&TreeState>,
    key: &Result<(), String>,
) -> Vec<String> {
    let mut lines = Vec::new();
    match (state, keep) {
        ("unbounded_unset", _) => lines.push(
            "Retention is unbounded: audit_keep_days is not set, so no segment ever expires."
                .to_owned(),
        ),
        ("bounded", Some(days)) => lines.push(format!(
            "Retention is bounded: segments expire {days} days after their newest row (never before {KEEP_FLOOR_DAYS} days) and nothing prevents it."
        )),
        _ => lines.push(format!(
            "Retention is not bounded: the state is {state}; see the causes below."
        )),
    }
    let backfill_open = degraded.iter().any(|d| d.state == "degraded_backfill")
        || tree.is_some_and(|t| !t.backfill_done);
    if key.is_err() && (backfill_open || tree.is_some()) {
        lines.push(
            "Nothing expires: this Host has no evidence key, so its backfill cannot end and no head can be signed, and expiry needs both. Install the audit key (MAOS_AUDIT_KEY or the default key file) and restart the Host."
                .to_owned(),
        );
    }
    for d in degraded {
        lines.push(format!("{}: {}", d.state, d.cause));
    }
    for (seq, skip) in kept_due {
        lines.push(format!(
            "segment {seq} is due and stays: {}",
            skip.describe()
        ));
    }
    lines
}
