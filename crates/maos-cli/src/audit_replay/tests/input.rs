use serde_json::json;

use crate::audit_replay::input::{detect as detect_with, Input};
use crate::audit_replay::Limits;

fn detect(path: &std::path::Path) -> Result<Input, crate::audit_replay::input::Early> {
    detect_with(path, Limits::default())
}

fn write(dir: &std::path::Path, name: &str, value: serde_json::Value) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, serde_json::to_vec(&value).expect("json")).expect("write");
    path
}

#[test]
fn a_schema_v1_file_is_legacy_and_any_other_bundle_with_entries_is_plain() {
    let dir = tempfile::tempdir().expect("tempdir");
    let v1 = write(
        dir.path(),
        "v1.json",
        json!({"schema_version": "maos.audit-bundle.v1", "entries": []}),
    );
    let trajectory = write(
        dir.path(),
        "trajectory.json",
        json!({"schema_version": "maos.trajectory.v1", "entries": []}),
    );
    assert!(matches!(detect(&v1), Ok(Input::Legacy(_))));
    assert!(matches!(detect(&trajectory), Ok(Input::Plain(_))));
}

#[test]
fn the_index_of_an_evidence_bundle_is_not_a_bundle_and_a_missing_file_is_exit_2() {
    let dir = tempfile::tempdir().expect("tempdir");
    let index = write(
        dir.path(),
        "evidence.json",
        json!({"schema": "maos.evidence-bundle.v1"}),
    );
    let early = detect(&index).expect_err("the index alone is refused");
    assert_eq!(early.exit, 2);
    assert!(
        early.message.contains("bundle directory"),
        "{}",
        early.message
    );

    let early = detect(&dir.path().join("absent.json")).expect_err("no such file");
    assert_eq!(early.exit, 2);
    let early =
        detect(&write(dir.path(), "no-entries.json", json!({"a": 1}))).expect_err("no entries");
    assert_eq!(
        early.exit, 1,
        "as before: a bundle without entries is exit 1"
    );
}
