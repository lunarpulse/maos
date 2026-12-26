//! Story 36.6-B — the forget rows name no principal. The id lives in the log's `forget_open`
//! table from the intent until the completion row, which deletes it in the same transaction.
//! Operator ruling 2026-12-25.

#![forbid(unsafe_code)]
#![cfg(debug_assertions)]

use std::path::PathBuf;
use std::sync::Arc;

use maos_domain::memory::{ForgetOutcome, MemoryNamespace, MemoryTier, MemoryValue};
use maos_domain::ports::MemoryManagerPort;
use maos_iac::adapter::transparency_log::{FrameFilter, FrameKind, TransparencyLogAdapter};
use maos_kernel_core::memory::spill_test_faults::{arm_failure, disarm, FailurePoint};
use maos_kernel_core::memory::{
    MemoryManagerAdapter, PrincipalNamespaceIndex, PrivateMemoryStore, SharedMemoryStore,
};
use tempfile::TempDir;

const PRINCIPAL: &str = "user:dora";
/// `PRINCIPAL` is a prefix of it.
const LONGER: &str = "user:dora2";

struct Fixture {
    _dir: TempDir,
    fs_root: PathBuf,
    db_path: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = TempDir::new().expect("create fixture directory");
        let fs_root = dir.path().join("memory");
        std::fs::create_dir_all(&fs_root).expect("create memory root");
        let db_path = dir.path().join("audit.sqlite");
        Self {
            _dir: dir,
            fs_root,
            db_path,
        }
    }

    /// (Re)open every store on the same directories and audit DB: a restart.
    fn open(&self) -> (MemoryManagerAdapter, Arc<TransparencyLogAdapter>) {
        let log = Arc::new(
            TransparencyLogAdapter::open_with_global_legal_holds(&self.db_path, &self.db_path, 1)
                .expect("open transparency log"),
        );
        let memory = MemoryManagerAdapter::new(
            Arc::new(PrivateMemoryStore::new(self.fs_root.clone(), 4 * 1024)),
            Arc::new(SharedMemoryStore::open(&self.db_path).expect("open shared store")),
            Arc::new(PrincipalNamespaceIndex::open(&self.db_path).expect("open index")),
            Arc::clone(&log),
        );
        (memory, log)
    }

    fn seed(&self, memory: &MemoryManagerAdapter, who: &str, pid: u32) {
        for key in ["a", "b"] {
            memory
                .write(
                    pid,
                    MemoryTier::Private,
                    &namespace(who),
                    key,
                    MemoryValue::Text(format!("value-{key}")),
                )
                .expect("seed private value");
        }
    }

    /// Rows of `forget_open`, read around the adapter.
    fn forget_open_rows(&self) -> i64 {
        rusqlite::Connection::open(&self.db_path)
            .expect("open raw")
            .query_row("SELECT count(*) FROM forget_open", [], |row| row.get(0))
            .expect("count forget_open")
    }

    /// Every `transparency_log` row (intent, payload) as text.
    fn rows(&self) -> Vec<(String, String)> {
        let conn = rusqlite::Connection::open(&self.db_path).expect("open raw");
        let mut stmt = conn
            .prepare("SELECT intent, payload_redacted FROM transparency_log")
            .expect("prepare");
        stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                String::from_utf8_lossy(&row.get::<_, Vec<u8>>(1)?).into_owned(),
            ))
        })
        .expect("query")
        .map(|row| row.expect("row"))
        .collect()
    }
}

fn namespace(principal_id: &str) -> MemoryNamespace {
    MemoryNamespace::Principal {
        principal_id: principal_id.into(),
        schema: "profile".into(),
    }
}

fn frames(log: &TransparencyLogAdapter, intent: &str) -> Vec<([u8; 16], serde_json::Value)> {
    log.query_frames(FrameFilter {
        intent: Some(intent.into()),
        ..Default::default()
    })
    .expect("query frames")
    .into_iter()
    .map(|f| {
        (
            f.frame_id,
            serde_json::from_slice(&f.payload_redacted).expect("json"),
        )
    })
    .collect()
}

/// No forget-intent or completion row carries `who` in clear, as plain hex or as the colon-grouped
/// hex the older intent rows used.
fn assert_forget_rows_name_no_one(fixture: &Fixture, who: &str) {
    let grouped = TransparencyLogAdapter::grouped_hex(who.as_bytes());
    let plain: String = who.bytes().map(|b| format!("{b:02x}")).collect();
    for (intent, body) in fixture.rows() {
        if intent == "principal.forget" || intent == "principal.forget.intent" {
            for needle in [who, grouped.as_str(), plain.as_str()] {
                assert!(
                    !body.contains(needle),
                    "{intent} row names the principal: {body}"
                );
            }
        }
    }
}

#[test]
fn a_kill_at_every_step_resumes_and_leaves_no_id_behind() {
    for point in [
        FailurePoint::ForgetAfterIntent,
        FailurePoint::ForgetAfterPrivateDelete,
        FailurePoint::ForgetAfterIndexDelete,
    ] {
        let fixture = Fixture::new();
        let (memory, log) = fixture.open();
        fixture.seed(&memory, PRINCIPAL, 7);
        arm_failure(point);
        let failed = memory.forget_with_reason(PRINCIPAL, Some("gdpr-36-6"));
        disarm();
        let error = failed
            .expect_err("the kill interrupts the forget")
            .to_string();
        assert!(!error.contains(PRINCIPAL), "{point:?}: {error}");

        // Killed with the intent durable: one open intent, its row names no one, its subject is
        // in forget_open.
        let intents = frames(&log, "principal.forget.intent");
        assert_eq!(intents.len(), 1, "{point:?}");
        assert!(
            intents[0].1.get("principal_hex").is_none() && intents[0].1["form"] == 2,
            "{point:?}: the row an older Host would read as malformed: {}",
            intents[0].1
        );
        assert_eq!(fixture.forget_open_rows(), 1, "{point:?}");
        drop((memory, log));

        // A restart finishes it, exactly once.
        let (memory, log) = fixture.open();
        assert_eq!(
            log.outstanding_forget_intents(Some(PRINCIPAL))
                .unwrap()
                .len(),
            1,
            "{point:?}: the restart still knows whom the intent is for"
        );
        assert_eq!(memory.complete_outstanding_forgets().unwrap(), (1, vec![]));
        assert!(memory.subject_access(PRINCIPAL).unwrap().is_empty());
        let done = frames(&log, "principal.forget");
        assert_eq!(done.len(), 1, "{point:?}");
        assert_eq!(
            done[0].1["completed_from_intent"],
            TransparencyLogAdapter::grouped_hex(&intents[0].0)
        );
        assert_eq!(
            fixture.forget_open_rows(),
            0,
            "{point:?}: the subject is gone"
        );
        assert_forget_rows_name_no_one(&fixture, PRINCIPAL);
        assert_eq!(memory.complete_outstanding_forgets().unwrap(), (0, vec![]));
        assert_eq!(frames(&log, "principal.forget").len(), 1, "{point:?}");
    }
}

#[test]
fn a_forget_that_completes_in_one_run_writes_and_clears_the_same_way() {
    let fixture = Fixture::new();
    let (memory, log) = fixture.open();
    fixture.seed(&memory, PRINCIPAL, 7);
    let ForgetOutcome::Erased { receipt, .. } = memory.forget_with_reason(PRINCIPAL, None).unwrap()
    else {
        panic!("the forget erases");
    };
    assert_eq!(receipt.deleted_entries, 2);
    assert_eq!(fixture.forget_open_rows(), 0);
    assert_eq!(frames(&log, "principal.forget.intent").len(), 1);
    assert_forget_rows_name_no_one(&fixture, PRINCIPAL);
}

/// An intent an older Host left open across the upgrade carries `principal_hex`; it completes, its
/// row stays as it was, and the completion row names no one.
#[test]
fn an_old_form_intent_left_open_across_the_upgrade_completes() {
    let fixture = Fixture::new();
    let (memory, log) = fixture.open();
    fixture.seed(&memory, PRINCIPAL, 7);
    let legacy = serde_json::json!({
        "principal_hex": TransparencyLogAdapter::grouped_hex(PRINCIPAL.as_bytes()),
        "reason": "written-by-the-old-host",
    });
    let intent = log.insert_kernel_event_returning_id(
        0,
        FrameKind::Decision,
        None,
        "principal.forget.intent",
        legacy.to_string().as_bytes(),
    );
    drop((memory, log));

    let (memory, log) = fixture.open();
    assert_eq!(memory.complete_outstanding_forgets().unwrap(), (1, vec![]));
    assert!(memory.subject_access(PRINCIPAL).unwrap().is_empty());
    let done = frames(&log, "principal.forget");
    assert_eq!(done.len(), 1);
    assert_eq!(
        done[0].1["completed_from_intent"],
        TransparencyLogAdapter::grouped_hex(&intent)
    );
    assert_eq!(done[0].1["reason"], "written-by-the-old-host");
    assert!(done[0].1.get("principal_id").is_none());
    assert_eq!(
        frames(&log, "principal.forget.intent")[0].1,
        legacy,
        "an existing row stays as it is"
    );
    assert!(log.outstanding_forget_intents(None).unwrap().is_empty());
    assert_eq!(fixture.forget_open_rows(), 0);
}

/// Two forgets open at once, one id a prefix of the other, the longer one under a hold: the
/// shorter one's forget touches nothing of the longer one, and the hold's open forget survives
/// until the hold is released.
#[test]
fn two_open_forgets_and_a_prefix_id_stay_apart() {
    let fixture = Fixture::new();
    let (memory, log) = fixture.open();
    fixture.seed(&memory, PRINCIPAL, 7);
    fixture.seed(&memory, LONGER, 8);
    // Two kills right after the intent: the intent is the commitment, nothing else was done.
    for who in [LONGER, PRINCIPAL] {
        log.begin_forget_intent(who, None).expect("journal intent");
    }
    let open_of = |who: &str| log.outstanding_forget_intents(Some(who)).unwrap();
    assert_eq!(open_of(PRINCIPAL).len(), 1);
    assert_eq!(open_of(LONGER).len(), 1);
    assert_ne!(open_of(PRINCIPAL)[0].0, open_of(LONGER)[0].0);
    assert!(open_of("user:dor").is_empty(), "no substring match");
    assert!(open_of("dora").is_empty(), "no substring match");
    assert_eq!(log.outstanding_forget_intents(None).unwrap().len(), 2);

    // The longer id is under a hold with its forget open: its erasure stays pending.
    log.place_legal_hold(LONGER, "legal-hold", None, 1)
        .expect("place hold");
    let (done, unfinished) = memory.complete_outstanding_forgets().unwrap();
    assert_eq!(done, 1, "only the principal that is not held");
    assert_eq!(unfinished.len(), 1);
    assert!(
        unfinished[0].ends_with("erasure pending") && !unfinished[0].contains("dora"),
        "{unfinished:?}"
    );
    assert!(memory.subject_access(PRINCIPAL).unwrap().is_empty());
    assert_eq!(memory.subject_access(LONGER).unwrap().len(), 2);
    assert_eq!(open_of(LONGER).len(), 1, "the held forget is still open");
    assert!(open_of(PRINCIPAL).is_empty());
    assert_eq!(fixture.forget_open_rows(), 1);

    assert!(log.release_legal_hold(LONGER).unwrap());
    assert_eq!(memory.complete_outstanding_forgets().unwrap(), (1, vec![]));
    assert!(memory.subject_access(LONGER).unwrap().is_empty());
    assert_eq!(fixture.forget_open_rows(), 0);
    let done = frames(&log, "principal.forget");
    assert_eq!(done.len(), 2);
    for who in [PRINCIPAL, LONGER] {
        assert_forget_rows_name_no_one(&fixture, who);
    }
}

/// A hold request over a principal with an open forget completes the forget first; when it cannot,
/// the refusal and every line the Host prints name the intent, never the principal.
#[test]
fn a_hold_on_a_principal_with_an_open_forget_prints_no_id() {
    let fixture = Fixture::new();
    let (memory, log) = fixture.open();
    fixture.seed(&memory, PRINCIPAL, 7);
    arm_failure(FailurePoint::ForgetAfterIntent);
    assert!(memory.forget_with_reason(PRINCIPAL, None).is_err());
    disarm();

    arm_failure(FailurePoint::ForgetAfterIntent);
    let refused = memory
        .forget_with_reason(PRINCIPAL, Some("legal-hold:case-36-6"))
        .expect_err("the unfinished erasure refuses the hold")
        .to_string();
    disarm();
    assert!(
        refused.contains("hold not recorded") && refused.contains("intent "),
        "{refused}"
    );
    assert!(!refused.contains("dora"), "{refused}");
    assert!(!log.is_under_legal_hold(PRINCIPAL).unwrap());

    let held = memory
        .forget_with_reason(PRINCIPAL, Some("legal-hold:case-36-6"))
        .unwrap();
    assert!(matches!(held, ForgetOutcome::Suspended { .. }));
    assert_eq!(fixture.forget_open_rows(), 0, "completed before the hold");
    assert_forget_rows_name_no_one(&fixture, PRINCIPAL);
}

fn file_bytes(path: &std::path::Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_default()
}

fn holds(bytes: &[u8], needle: &str) -> bool {
    bytes
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

/// The `strings` check: while the forget is open the id is in the database or its WAL (the
/// positive control); once the completion row is written, no byte of it is left in the database
/// file (free pages included: a backup copies every page), in its WAL, or in a plain copy of the
/// two taken afterwards.
#[test]
fn no_byte_of_the_id_survives_the_completion_in_the_database_its_wal_or_a_copy() {
    const WHO: &str = "canary-principal-7f3a9c1e@example.org";
    let dir = TempDir::new().expect("create fixture directory");
    let db = dir.path().join("log.sqlite");
    let wal = dir.path().join("log.sqlite-wal");
    let log = TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, 1).expect("open log");

    let intent = log.begin_forget_intent(WHO, None).expect("journal intent");
    assert!(
        holds(&file_bytes(&db), WHO) || holds(&file_bytes(&wal), WHO),
        "positive control: the open forget keeps the id in the database or its WAL"
    );

    log.complete_forget_intent(
        &intent,
        br#"{"deleted_entries":0,"completed_from_intent":"x"}"#,
    )
    .expect("complete");
    let (database, journal) = (file_bytes(&db), file_bytes(&wal));
    assert!(!holds(&database, WHO), "database file, free pages included");
    assert!(!holds(&journal, WHO), "WAL file");

    let copy = dir.path().join("copy.sqlite");
    std::fs::copy(&db, &copy).expect("copy database");
    if wal.exists() {
        std::fs::copy(&wal, dir.path().join("copy.sqlite-wal")).expect("copy wal");
    }
    assert!(!holds(&file_bytes(&copy), WHO), "a copy of the database");
}

/// Both held rows (the request and the later forget blocked by the prior hold) name the hold.
#[test]
fn a_held_row_names_the_hold_not_the_principal() {
    let fixture = Fixture::new();
    let (memory, log) = fixture.open();
    for reason in [Some("legal-hold:case-36-6-b"), None] {
        let held = memory.forget_with_reason(PRINCIPAL, reason).unwrap();
        assert!(matches!(held, ForgetOutcome::Suspended { .. }));
    }
    let hold = TransparencyLogAdapter::grouped_hex(&log.legal_hold_id(PRINCIPAL).unwrap().unwrap());
    let rows = frames(&log, "principal.forget.held");
    assert_eq!(rows.len(), 2);
    for (_, body) in rows {
        assert_eq!(body["hold_id"], hold);
        assert!(!body.to_string().contains("dora"), "{body}");
    }
}
