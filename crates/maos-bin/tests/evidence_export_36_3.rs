#![forbid(unsafe_code)]

//! Story 36.3: a bundle exported from a real store verifies with the unchanged standalone verifier,
//! `tools/verify-evidence/verify.py`, for each shape a Host can produce: a fresh Host with two
//! generations of expiry, a scrub and live rows (exit 0), a log activated over existing rows (exit 3),
//! a pre-tree gap (exit 3), a resume (exit 3, the receipt in every later bundle), and the three
//! container forms. The store is the real adapter, the real sealer and the Host's real evidence
//! signer over a seed; the exporter is the production one, and the trust file is built the way
//! `maosctl audit trust-file` builds it, from the signer state.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use maos_audit::host_signer::{pins_from_state, HostEvidenceSigner};
use maos_audit::signature::SignaturePolicy;
use maos_audit::trust_file::TrustFile;
use maos_cli::audit_rotation::DaemonSealer;
use maos_domain::invariants::i3::FrameOrigin;
use maos_iac::adapter::transparency_log::{
    Abandon, EvidenceMode, EvidenceStart, ExportError, ExportOutcome, ExportRequest, FrameKind,
    ResumeHead, Stop, TransparencyLogAdapter,
};
use maos_tlog::signer::Signer;
use maos_tlog::{open_log_connection, origin_of, read_state, signer_state, LogRole};

const SEED: [u8; 32] = [0x36; 32];
const PRINCIPAL: &str = "principal-36-3@example.org";
const DAY_NS: u64 = 86_400_000_000_000;

struct Rig {
    dir: tempfile::TempDir,
    audit: PathBuf,
    db: PathBuf,
    tl: Arc<TransparencyLogAdapter>,
    signer: Arc<HostEvidenceSigner>,
}

fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos() as u64
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let audit = dir.path().join("audit");
        std::fs::create_dir_all(&audit).expect("audit dir");
        let db = audit.join("transparency.sqlite");
        let tl = Arc::new(
            TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, 0x36).expect("open"),
        );
        tl.install_segment_sealer(Arc::new(DaemonSealer::new(SEED, None, None)))
            .expect("sealer");
        let signer = Arc::new(HostEvidenceSigner::new(
            audit.clone(),
            None,
            Box::new(|| Ok(SEED)),
        ));
        Self {
            dir,
            audit,
            db,
            tl,
            signer,
        }
    }

    /// `count` rows, the frame ids returned.
    fn append(&self, count: usize, naming_principal: bool) -> Vec<[u8; 16]> {
        (0..count)
            .map(|n| {
                let payload = if naming_principal {
                    format!("row {n} names {PRINCIPAL}")
                } else {
                    format!("row {n}")
                };
                let _ = self.tl.insert_frame_event(
                    FrameKind::TelemetryEvent,
                    7,
                    None,
                    "test.row",
                    payload.as_bytes(),
                    FrameOrigin::Kernel,
                );
                self.tl.last_frame_id()
            })
            .collect()
    }

    fn start(&self) {
        let recorder = Arc::clone(&self.signer);
        match self
            .tl
            .start_evidence(
                EvidenceMode::Activate,
                Arc::clone(&self.signer) as Arc<dyn Signer + Send + Sync>,
                &move || recorder.record_keys(),
            )
            .expect("start")
        {
            EvidenceStart::Running { .. } => {}
            other => panic!("the evidence store did not start: {other:?}"),
        }
    }

    fn done(&self) -> bool {
        let conn = open_log_connection(&self.db, LogRole::ReadOnly).expect("reader");
        read_state(&conn)
            .expect("state")
            .is_some_and(|s| s.backfill_done)
    }

    /// Cycle until the backfill ended and the tree reaches every row.
    fn settle(&self) {
        for _ in 0..60 {
            let report = self.tl.run_cycle(&|| false).expect("cycle");
            if self.done() && !matches!(report.stop, Stop::AttemptsExhausted | Stop::Interrupted) {
                return;
            }
        }
        panic!("the backfill did not end");
    }

    fn export_checked(
        &self,
        out: &Path,
        check_signer: &HostEvidenceSigner,
    ) -> Result<ExportOutcome, ExportError> {
        let audit = self.audit.clone();
        let check = |note: &[u8]| maos_cli::evidence::check_own_head(check_signer, &audit, note);
        let mut request = ExportRequest::new(out.to_path_buf(), &check);
        request.wait = std::time::Duration::ZERO;
        self.tl.export_evidence(&request)
    }

    fn export(&self, name: &str) -> PathBuf {
        let out = self.dir.path().join(name);
        self.export_checked(&out, &self.signer)
            .unwrap_or_else(|e| panic!("export {name}: {} {e}", e.code()));
        out
    }

    /// The trust file of this Host, written where the bundle is not.
    fn trust(&self) -> PathBuf {
        let state = match signer_state::read(&self.audit) {
            signer_state::ReadOutcome::State(state) => state,
            other => panic!("{other:?}"),
        };
        let origin = origin_of(&state.log_id);
        let pins = pins_from_state(&origin, &state).expect("pins");
        let file = TrustFile::for_host(&origin, pins, &SignaturePolicy::default())
            .expect("trust file")
            .render()
            .expect("render");
        let outside = self.dir.path().join("auditor");
        std::fs::create_dir_all(&outside).expect("auditor dir");
        let path = outside.join("trust.json");
        std::fs::write(&path, file).expect("trust");
        path
    }

    fn verify(&self, bundle: &Path) -> (i32, serde_json::Value, String) {
        let script =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/verify-evidence/verify.py");
        let out = Command::new("python3")
            .arg(script)
            .arg("--trust")
            .arg(self.trust())
            .arg("--json")
            .arg(bundle)
            .output()
            .expect("python3 runs");
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let verdict = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
        (out.status.code().expect("an exit status"), verdict, text)
    }

    fn head_note(&self, size: i64) -> (String, [u8; 32]) {
        let conn = open_log_connection(&self.db, LogRole::ReadOnly).expect("reader");
        let (note, root): (String, Vec<u8>) = conn
            .query_row(
                "SELECT note, root FROM tlog_checkpoint WHERE size = ?1",
                [size],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("a stored head");
        (note, root.try_into().expect("32 bytes"))
    }
}

/// A fresh Host: two generations of expiry, one retained segment, live rows, one row scrubbed twice.
fn fresh_host_with_expiry_and_scrubs() -> (Rig, Vec<[u8; 16]>) {
    let rig = Rig::new();
    rig.start();
    rig.settle();
    rig.append(5, false);
    rig.settle();
    rig.tl
        .rotate_through(3, i64::MAX)
        .expect("first generation");
    rig.append(4, false);
    rig.settle();
    rig.tl
        .rotate_through(7, i64::MAX)
        .expect("second generation");
    rig.append(3, true);
    rig.settle();
    // Rotation never seals the newest row; this segment names the principal a hold protects.
    rig.tl.rotate_through(11, i64::MAX).expect("third segment");
    rig.tl
        .place_legal_hold(PRINCIPAL, "litigation", None, 1)
        .expect("hold");
    let live = rig.append(3, false);
    rig.settle();
    let expired = rig
        .tl
        .expire_segments(184, now_ns() + 400 * DAY_NS)
        .expect("expiry");
    assert_eq!(
        expired,
        vec![1, 2],
        "two generations expire, the held segment stays"
    );
    rig.settle();
    for _ in 0..2 {
        rig.tl
            .scrub_frame_body(live[1], FrameKind::TelemetryEvent as i64, "gdpr-forget")
            .expect("scrub");
    }
    (rig, live)
}

#[test]
fn a_fresh_hosts_bundle_with_two_generations_of_expiry_and_a_scrub_verifies_with_exit_0() {
    let (rig, _) = fresh_host_with_expiry_and_scrubs();
    let out = rig.export("bundle");
    let (exit, verdict, text) = rig.verify(&out);
    assert_eq!(exit, 0, "the verifier refused the bundle: {text}");
    assert_eq!(verdict["classes"], serde_json::json!([]), "{text}");
    assert_eq!(verdict["counts"]["failed"], 0, "{text}");
    assert_eq!(
        verdict["counts"]["expired"], 7,
        "ids 1 to 7 are two ranges: {text}"
    );
    assert_eq!(verdict["counts"]["scrubbed"], 1, "{text}");
    assert_eq!(verdict["counts"]["unaccounted"], 0, "{text}");
    assert!(
        verdict["shares"]["of_head"]["percent"].is_string(),
        "{text}"
    );
    assert_eq!(
        verdict["shares"]["of_accounted"]["percent"], "100.0000",
        "100% of the denominator: {text}"
    );
    // The retained segment's manifest ships beside the two archived ones.
    for name in [
        "manifests/0000000001.manifest.json",
        "manifests/0000000002.manifest.json",
        "manifests/0000000003.manifest.json",
    ] {
        assert!(out.join(name).is_file(), "{name}");
    }
}

#[test]
fn every_container_form_of_the_same_bundle_verifies() {
    let (rig, _) = fresh_host_with_expiry_and_scrubs();
    for name in ["form-dir", "form.tar", "form.tar.gz"] {
        let out = rig.export(name);
        let (exit, verdict, text) = rig.verify(&out);
        assert_eq!(exit, 0, "{name}: {text}");
        assert_eq!(verdict["counts"]["expired"], 7, "{name}: {text}");
    }
}

#[test]
fn a_log_activated_over_existing_rows_exports_a_bundle_that_verifies_with_exit_3() {
    let rig = Rig::new();
    rig.append(6, false);
    rig.tl.rotate_through(3, i64::MAX).expect("segment");
    rig.start();
    rig.settle();
    rig.append(2, false);
    let out = rig.export("bundle");
    let (exit, verdict, text) = rig.verify(&out);
    assert_eq!(exit, 3, "history was backfilled: {text}");
    assert_eq!(verdict["classes"], serde_json::json!([]), "{text}");
    assert_eq!(verdict["counts"]["failed"], 0, "{text}");
    let index: serde_json::Value =
        serde_json::from_slice(&std::fs::read(out.join("evidence.json")).expect("index"))
            .expect("json");
    assert_eq!(index["backfill"]["leaf_count_at_backfill"], 6);
}

#[test]
fn a_pre_tree_gap_is_a_signed_gap_record_and_the_verifier_exits_3() {
    let rig = Rig::new();
    rig.append(4, false);
    rig.tl.rotate_through(2, i64::MAX).expect("segment");
    rig.append(2, false);
    // A dormant Host expires as it always did and builds no tree.
    assert_eq!(
        rig.tl
            .expire_segments(184, now_ns() + 400 * DAY_NS)
            .expect("dormant expiry"),
        vec![1]
    );
    rig.start();
    rig.settle();
    let out = rig.export("bundle");
    let (exit, verdict, text) = rig.verify(&out);
    assert_eq!(exit, 3, "{text}");
    assert_eq!(verdict["counts"]["gap"], 1, "{text}");
    assert_eq!(verdict["classes"], serde_json::json!([]), "{text}");
    assert_eq!(
        verdict["shares"]["of_accounted"]["percent"], "100.0000",
        "{text}"
    );
}

#[test]
fn a_resume_receipt_ships_in_every_later_bundle_and_the_verifier_shows_it() {
    let rig = Rig::new();
    rig.start();
    rig.settle();
    let first = rig.append(5, false);
    rig.settle();
    let (note5, root5) = rig.head_note(5);
    rig.append(3, false);
    rig.settle();
    let log_id = match signer_state::read(&rig.audit) {
        signer_state::ReadOutcome::State(state) => state.log_id,
        other => panic!("{other:?}"),
    };
    rig.tl
        .resume_evidence(
            &ResumeHead {
                log_id,
                size: 5,
                root: root5,
                note: &note5,
            },
            Abandon {
                later_heads: true,
                witnessed: false,
            },
            &*rig.signer,
        )
        .expect("resume");

    let one = rig.export("first");
    let (exit, verdict, text) = rig.verify(&one);
    assert_eq!(exit, 3, "a resume turns exit 0 into 3: {text}");
    assert_eq!(
        verdict["resumed"].as_array().map(Vec::len),
        Some(1),
        "{text}"
    );

    rig.tl
        .scrub_frame_body(first[0], FrameKind::TelemetryEvent as i64, "gdpr-forget")
        .expect("scrub");
    let two = rig.export("second");
    let (exit, verdict, text) = rig.verify(&two);
    assert_eq!(exit, 3, "{text}");
    assert_eq!(
        verdict["resumed"].as_array().map(Vec::len),
        Some(1),
        "the second bundle carries the resume receipt too: {text}"
    );
    for out in [&one, &two] {
        let receipts = std::fs::read_to_string(out.join("receipts.jsonl")).expect("receipts");
        assert_eq!(
            receipts
                .lines()
                .filter(|l| l.starts_with("{\"type\":\"resume\""))
                .count(),
            1
        );
    }
}

#[test]
fn a_bundle_without_its_checkpoint_note_fails_the_verifier() {
    let rig = Rig::new();
    rig.start();
    rig.settle();
    rig.append(3, false);
    let out = rig.export("bundle");
    assert_eq!(rig.verify(&out).0, 0);
    std::fs::remove_file(out.join("checkpoint.note")).expect("remove the note");
    let (exit, verdict, text) = rig.verify(&out);
    assert_ne!(exit, 0, "{text}");
    assert!(
        verdict["classes"]
            .as_array()
            .expect("classes")
            .iter()
            .any(|c| c == "evidence_required_missing"),
        "{text}"
    );
}

#[test]
fn a_head_that_does_not_verify_under_the_hosts_key_is_never_exported() {
    let rig = Rig::new();
    rig.start();
    rig.settle();
    rig.append(3, false);
    // The check is made with another seed: the head the store holds is not signed by it.
    let other = HostEvidenceSigner::new(rig.audit.clone(), None, Box::new(|| Ok([0x99; 32])));
    let out = rig.dir.path().join("bundle");
    // And no recorded pins either: the signer state of this Host would pin the real key.
    let empty = tempfile::tempdir().expect("an empty audit directory");
    let check = |note: &[u8]| maos_cli::evidence::check_own_head(&other, empty.path(), note);
    let mut request = ExportRequest::new(out.clone(), &check);
    request.wait = std::time::Duration::ZERO;
    let error = rig
        .tl
        .export_evidence(&request)
        .expect_err("the head does not verify");
    assert_eq!(error.code(), "checkpoint_key_unavailable", "{error}");
    assert!(!out.exists());
    assert!(!rig.dir.path().join("bundle.partial").exists());
}

#[test]
fn activation_before_the_first_row_refuses_while_a_scrub_recovery_is_pending_and_never_stops_the_host(
) {
    let refused = Rig::new();
    let conn = open_log_connection(&refused.db, LogRole::Segment).expect("writer");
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
    drop(conn);
    assert!(
        !maos_bin::evidence_cycle::activate_empty_log_with(
            &refused.tl,
            Arc::clone(&refused.signer)
        ),
        "a pending scrub recovery refuses the activation"
    );
    assert!(
        !matches!(
            signer_state::read(&refused.audit),
            signer_state::ReadOutcome::State(_)
        ),
        "and nothing was written for it"
    );

    let allowed = Rig::new();
    assert!(
        maos_bin::evidence_cycle::activate_empty_log_with(&allowed.tl, Arc::clone(&allowed.signer)),
        "an empty log with nothing pending activates"
    );
    allowed.append(1, false);
    assert!(
        !maos_bin::evidence_cycle::activate_empty_log_with(
            &allowed.tl,
            Arc::clone(&allowed.signer)
        ),
        "a log that holds a row is left to the cycle task"
    );
}
