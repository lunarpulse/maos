#![forbid(unsafe_code)]

//! Story 36.6-B (operator ruling, 2026-12-25): a new `principal.uninstall.scope` row names no
//! principal; the principals are in `uninstall_open` until the `erased` terminal row deletes them
//! in its own transaction. A held or failed run keeps them; an old-form row still resumes.

use maos_iac::adapter::transparency_log::{FrameFilter, FrameKind, TransparencyLogAdapter};
use tempfile::TempDir;

const SPIRIT: &str = "hello-spirit";
const DORA: &str = "user:dora";
const DORA2: &str = "user:dora2";

fn open(dir: &TempDir) -> (TransparencyLogAdapter, std::path::PathBuf) {
    let db = dir.path().join("log.sqlite");
    let log = TransparencyLogAdapter::open_with_global_legal_holds(&db, &db, 1).expect("open");
    (log, db)
}

fn rows(log: &TransparencyLogAdapter, intent: &str) -> Vec<serde_json::Value> {
    log.query_frames(FrameFilter {
        intent: Some(intent.into()),
        ..Default::default()
    })
    .expect("query")
    .into_iter()
    .map(|f| serde_json::from_slice(&f.payload_redacted).expect("json"))
    .collect()
}

#[test]
fn a_new_scope_row_names_no_principal_and_the_run_resumes_from_the_table() {
    let dir = TempDir::new().unwrap();
    let (log, db) = open(&dir);
    let subjects = vec![DORA.to_string(), DORA2.to_string()];
    log.begin_uninstall_scope(SPIRIT, &subjects).unwrap();
    let scope = rows(&log, "principal.uninstall.scope");
    assert_eq!(scope.len(), 1);
    assert!(!scope[0].to_string().contains("dora"), "{}", scope[0]);
    assert_eq!(scope[0]["spirit_id"], SPIRIT);
    drop(log);

    // A restart reads the same subjects; another spirit's scope is not mixed in.
    let (log, _) = open(&dir);
    log.begin_uninstall_scope("other-spirit", &["user:x".to_string()])
        .unwrap();
    assert_eq!(
        maos_audit::uninstall_principal_scope(&db, SPIRIT).unwrap(),
        subjects
    );

    // A held or failed terminal row keeps the scope for the rerun.
    log.journal_uninstall_terminal(SPIRIT, "principal.uninstall.failed", b"{}", false)
        .unwrap();
    assert_eq!(
        maos_audit::uninstall_principal_scope(&db, SPIRIT).unwrap(),
        subjects
    );

    // The erased terminal row deletes it, for that spirit only.
    log.journal_uninstall_terminal(SPIRIT, "principal.uninstall.erased", b"{}", true)
        .unwrap();
    assert!(maos_audit::uninstall_principal_scope(&db, SPIRIT)
        .unwrap()
        .is_empty());
    assert_eq!(
        maos_audit::uninstall_principal_scope(&db, "other-spirit").unwrap(),
        ["user:x"]
    );
}

#[test]
fn an_uninstall_left_open_in_the_old_form_still_resumes() {
    let dir = TempDir::new().unwrap();
    let (log, db) = open(&dir);
    let old = serde_json::json!({"spirit_id": SPIRIT, "principal_ids": [DORA]});
    log.insert_kernel_event_returning_id(
        0,
        FrameKind::Decision,
        None,
        "principal.uninstall.scope",
        old.to_string().as_bytes(),
    );
    assert_eq!(
        maos_audit::uninstall_principal_scope(&db, SPIRIT).unwrap(),
        [DORA]
    );
    // The rerun writes a new-form scope; both forms are read, and the erased row finishes it.
    log.begin_uninstall_scope(SPIRIT, &[DORA.to_string(), DORA2.to_string()])
        .unwrap();
    assert_eq!(
        maos_audit::uninstall_principal_scope(&db, SPIRIT).unwrap(),
        [DORA, DORA2]
    );
    log.journal_uninstall_terminal(SPIRIT, "principal.uninstall.erased", b"{}", true)
        .unwrap();
    assert_eq!(
        rows(&log, "principal.uninstall.scope")[0],
        old,
        "an existing row stays as it is"
    );
}

/// After the erased terminal row no byte of the id is left in the database, its WAL or a copy.
#[test]
fn no_byte_of_a_principal_survives_a_finished_uninstall() {
    const WHO: &str = "canary-principal-5d2b8e40@example.org";
    let dir = TempDir::new().unwrap();
    let (log, db) = open(&dir);
    let wal = dir.path().join("log.sqlite-wal");
    let bytes = |path: &std::path::Path| std::fs::read(path).unwrap_or_default();
    let holds = |data: &[u8]| data.windows(WHO.len()).any(|w| w == WHO.as_bytes());
    log.begin_uninstall_scope(SPIRIT, &[WHO.to_string()])
        .unwrap();
    assert!(
        holds(&bytes(&db)) || holds(&bytes(&wal)),
        "positive control"
    );
    log.journal_uninstall_terminal(SPIRIT, "principal.uninstall.erased", b"{}", true)
        .unwrap();
    assert!(!holds(&bytes(&db)), "database file");
    assert!(!holds(&bytes(&wal)), "WAL file");
    let copy = dir.path().join("copy.sqlite");
    std::fs::copy(&db, &copy).unwrap();
    assert!(!holds(&bytes(&copy)), "a copy of the database");
}

/// A forget the running uninstall makes keeps only that spirit's `uninstall_open` rows (its rerun
/// needs them); the same person under any other spirit's unfinished uninstall is no longer owed
/// and goes with the forget's completion row. Once the run's terminal row is written, a later
/// forget clears the spirit's rows too.
///
/// PLANTED RED: skip the whole delete while any run is open (the old count): the other spirit's
/// row stays and the first assertion fails.
#[test]
fn a_forget_inside_an_uninstall_run_keeps_only_that_spirits_rows() {
    const WHO: &str = "user:forgotten-in-the-run";
    let dir = TempDir::new().unwrap();
    let (log, db) = open(&dir);
    let open_for = |spirit: &str| -> i64 {
        rusqlite::Connection::open(&db)
            .unwrap()
            .query_row(
                "SELECT count(*) FROM uninstall_open WHERE spirit_id = ?1 AND principal = ?2",
                rusqlite::params![spirit, WHO],
                |row| row.get(0),
            )
            .unwrap()
    };
    // Another spirit's uninstall was left unfinished; this spirit's run is open now.
    log.begin_uninstall_scope("other-spirit", &[WHO.to_string()])
        .unwrap();
    log.journal_uninstall_terminal("other-spirit", "principal.uninstall.failed", b"{}", false)
        .unwrap();
    log.begin_uninstall_scope(SPIRIT, &[WHO.to_string()])
        .unwrap();
    let intent = log.begin_forget_intent(WHO, None).unwrap();
    log.complete_forget_intent(&intent, b"{}").unwrap();
    assert_eq!(
        open_for("other-spirit"),
        0,
        "no longer owed to another spirit's rerun"
    );
    assert_eq!(
        open_for(SPIRIT),
        1,
        "the running spirit's rerun still needs its subject"
    );
    // The run finishes held: the row stays for the rerun (the case claim row 36-3.n states).
    log.journal_uninstall_terminal(SPIRIT, "principal.uninstall.held", b"{}", false)
        .unwrap();
    assert_eq!(open_for(SPIRIT), 1);
    // No run is open any more: a later forget of the person clears it.
    let again = log.begin_forget_intent(WHO, None).unwrap();
    log.complete_forget_intent(&again, b"{}").unwrap();
    assert_eq!(open_for(SPIRIT), 0);
}
