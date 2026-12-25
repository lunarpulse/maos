//! The registry of an exporter's private artifacts (story 36.3).

use crate::partials::{remove_stale, Registration, EXPORTS_DIR};

#[test]
fn a_dead_exporters_artifacts_are_removed_and_a_live_ones_are_not() {
    let dir = tempfile::tempdir().unwrap();
    let live = dir.path().join("live.tar.partial");
    let dead = dir.path().join("dead.tar.partial");
    let dead_dir = dir.path().join("dead.tar.partial.d");
    std::fs::write(&live, b"x").unwrap();
    std::fs::write(&dead, b"x").unwrap();
    std::fs::create_dir(&dead_dir).unwrap();
    std::fs::write(dead_dir.join("rows.jsonl"), b"x").unwrap();

    let keep = Registration::register(dir.path(), std::slice::from_ref(&live)).unwrap();
    // A dead exporter: a marker nobody holds.
    let marker = dir.path().join(EXPORTS_DIR).join("1-1-1.marker");
    std::fs::write(
        &marker,
        format!("{}\n{}\n", dead.display(), dead_dir.display()),
    )
    .unwrap();

    assert_eq!(remove_stale(dir.path()).unwrap(), 1);
    assert!(live.exists(), "a live exporter's artifact stays");
    assert!(!dead.exists() && !dead_dir.exists() && !marker.exists());
    drop(keep);
    assert_eq!(remove_stale(dir.path()).unwrap(), 0);
    assert!(
        live.exists(),
        "the exporter's own cleanup is not the registry's"
    );
}

#[test]
fn a_marker_never_removes_a_path_that_is_not_an_export_artifact() {
    let dir = tempfile::tempdir().unwrap();
    let precious = dir.path().join("precious.db");
    std::fs::write(&precious, b"x").unwrap();
    std::fs::create_dir(dir.path().join(EXPORTS_DIR)).unwrap();
    std::fs::write(
        dir.path().join(EXPORTS_DIR).join("2-2-2.marker"),
        format!("{}\n", precious.display()),
    )
    .unwrap();
    remove_stale(dir.path()).unwrap();
    assert!(precious.exists());
}
