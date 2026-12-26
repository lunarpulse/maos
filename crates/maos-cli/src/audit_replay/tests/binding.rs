use std::collections::HashMap;

use maos_audit::AuditEntry;

use crate::audit_replay::binding::{bind, locate, Label, Place};
use crate::audit_replay::rows::{Fact, PayloadState, RowVerdict, Scan, Shown};
use crate::audit_replay::Code;

fn entry(frame: &str) -> AuditEntry {
    AuditEntry {
        frame_id_hex: frame.to_owned(),
        timestamp_ns: 1_000,
        spirit_pid: 7,
        boot_nonce: 42,
        capability_token_hex: None,
        kind: "task.assign".to_owned(),
        intent: "test.row".to_owned(),
        payload: "row".to_owned(),
        redaction: None,
    }
}

fn fact(index: u64, verdict: RowVerdict) -> Fact {
    Fact {
        index,
        verdict,
        shown: Shown {
            timestamp_ns: Some(1_000),
            spirit_pid: Some(7),
            boot_nonce: Some(42),
            kind: Some(0),
            intent: Some(b"test.row".to_vec()),
            payload: Some(b"row".to_vec()),
        },
    }
}

fn scan(rows: Vec<(&str, Fact)>, tail: Vec<(&str, u64)>) -> Scan {
    Scan {
        root_ok: true,
        rejected: Vec::new(),
        rows: rows
            .into_iter()
            .map(|(f, fact)| (f.to_owned(), fact))
            .collect::<HashMap<_, _>>(),
        tail: tail.into_iter().map(|(f, i)| (f.to_owned(), i)).collect(),
    }
}

fn original(index: u64) -> Fact {
    fact(index, RowVerdict::Verified(PayloadState::Original))
}

fn code_of<T>(result: Result<T, crate::audit_replay::Failure>) -> Code {
    match result {
        Err(failure) => failure.code,
        Ok(_) => panic!("the list was accepted"),
    }
}

#[test]
fn an_entry_without_a_row_is_missing_evidence_and_never_a_tail() {
    let scan = scan(vec![("aa", original(0))], vec![]);
    let entries = [entry("aa"), entry("bb")];
    assert_eq!(code_of(locate(&entries, &scan)), Code::EvidenceRowMissing);
}

#[test]
fn a_repeated_entry_and_a_descending_list_are_rejected_and_an_omission_is_reported() {
    let scan = scan(
        vec![
            ("aa", original(0)),
            ("bb", original(1)),
            ("cc", original(2)),
            ("dd", original(5)),
        ],
        vec![],
    );
    let repeated = [entry("aa"), entry("bb"), entry("bb")];
    assert_eq!(
        code_of(locate(&repeated, &scan)),
        Code::EvidenceEntryDuplicate
    );
    let descending = [entry("bb"), entry("aa")];
    assert_eq!(
        code_of(locate(&descending, &scan)),
        Code::EvidenceEntryOrder
    );

    let gappy = [entry("aa"), entry("cc"), entry("dd")];
    let (located, notes) = locate(&gappy, &scan).expect("a strictly increasing run");
    assert_eq!(located.len(), 3);
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes[0].contains("omit rows 1 to 1"), "{notes:?}");
    assert!(notes[1].contains("omit rows 3 to 4"), "{notes:?}");
}

#[test]
fn a_row_record_beyond_the_head_is_a_tail_place() {
    let scan = scan(vec![("aa", original(0))], vec![("tt", 9)]);
    let entries = [entry("aa"), entry("tt")];
    let (located, _) = locate(&entries, &scan).expect("located");
    assert!(matches!(located[0].place, Place::Row(_)));
    assert!(matches!(located[1].place, Place::Tail));
    assert_eq!(located[1].index, 9);
}

#[test]
fn an_original_row_binds_time_pid_boot_intent_and_payload() {
    let row = original(3);
    assert_eq!(bind(&entry("aa"), &row).expect("binds"), Label::Original);
    for (what, change) in [
        (
            "timestamp_ns",
            Box::new(|e: &mut AuditEntry| e.timestamp_ns += 1) as Box<dyn Fn(&mut AuditEntry)>,
        ),
        (
            "spirit_pid",
            Box::new(|e: &mut AuditEntry| e.spirit_pid += 1),
        ),
        (
            "boot_nonce",
            Box::new(|e: &mut AuditEntry| e.boot_nonce += 1),
        ),
        ("intent", Box::new(|e: &mut AuditEntry| e.intent.push('x'))),
        (
            "kind",
            Box::new(|e: &mut AuditEntry| e.kind = "task.complete".to_owned()),
        ),
        (
            "payload",
            Box::new(|e: &mut AuditEntry| e.payload.push('x')),
        ),
    ] {
        let mut changed = entry("aa");
        change(&mut changed);
        let failure = bind(&changed, &row).expect_err(what);
        assert_eq!(failure.code, Code::EvidenceEntryMismatch, "{what}");
        assert!(failure.detail.contains(what), "{what}: {}", failure.detail);
    }
}

#[test]
fn a_held_row_says_its_payload_may_be_a_pre_upgrade_redaction() {
    let row = fact(0, RowVerdict::Verified(PayloadState::HeldAtBackfill));
    let label = bind(&entry("aa"), &row).expect("binds");
    assert_eq!(label, Label::HeldAtBackfill);
    assert!(label.text().contains("held_at_backfill"));
    assert!(label.text().contains("pre-upgrade redaction"));
}

#[test]
fn an_erased_or_replaced_row_compares_clear_columns_only_and_names_intent_with_payload() {
    for verdict in [
        RowVerdict::Scrubbed,
        RowVerdict::Verified(PayloadState::Replaced),
    ] {
        let row = fact(1, verdict);
        let mut stale = entry("aa");
        stale.intent = "an intent the row cannot vouch for".to_owned();
        stale.payload = "a payload nobody can open".to_owned();
        let label = bind(&stale, &row).expect("intent and payload are not compared");
        assert!(matches!(label, Label::PayloadUnverifiable(_)));
        let text = label.text();
        assert!(text.starts_with("payload_unverifiable"), "{text}");
        assert!(text.contains("intent and payload"), "{text}");

        let mut late = entry("aa");
        late.timestamp_ns += 1;
        assert_eq!(
            bind(&late, &row).expect_err("time is still compared").code,
            Code::EvidenceEntryMismatch
        );
    }
}

#[test]
fn a_failed_row_stops_the_entry_with_the_code_of_what_failed() {
    let code = |class| {
        bind(&entry("aa"), &fact(2, RowVerdict::Failed(class)))
            .expect_err(class)
            .code
    };
    assert_eq!(code("row_mismatch"), Code::EvidenceRootMismatch);
    assert_eq!(code("format"), Code::EvidenceRootMismatch);
    assert_eq!(code("scrub_unrecorded"), Code::EvidenceSignatureFailed);
    assert_eq!(code("chain_link"), Code::EvidenceSignatureFailed);
}
