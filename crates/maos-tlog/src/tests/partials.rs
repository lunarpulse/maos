//! The registry of an exporter's private artifacts (story 36.3).

use crate::partials::{clean_marker, remove_stale, Registration, EXPORTS_DIR};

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

/// A cleaner that opened a dead marker and was slow: by the time its flock succeeds, another cleaner
/// has removed the marker and a live exporter has registered the same names under a new marker at the
/// same path. The first cleaner holds a lock on an unlinked inode and must not touch those names.
#[test]
fn a_cleaner_holding_an_unlinked_marker_never_removes_a_live_exporters_partial() {
    let dir = tempfile::tempdir().unwrap();
    let partial = dir.path().join("out.tar.partial");
    let exports = dir.path().join(EXPORTS_DIR);
    std::fs::create_dir(&exports).unwrap();
    let marker = exports.join("3-3-3.marker");
    std::fs::write(&marker, format!("{}\n", partial.display())).unwrap();
    let opened = std::fs::File::open(&marker).unwrap();
    // The other cleaner removes the dead marker; a live exporter takes the name and a marker.
    std::fs::remove_file(&marker).unwrap();
    std::fs::write(&partial, b"the live exporter's bytes").unwrap();
    let live = Registration::register(dir.path(), std::slice::from_ref(&partial)).unwrap();
    // The live exporter's marker is not at `marker`, but a new file is: the same path, a new inode.
    std::fs::write(&marker, format!("{}\n", partial.display())).unwrap();
    let mut failed = None;
    assert!(!clean_marker(&marker, opened, &mut failed).unwrap());
    assert!(partial.exists(), "the live exporter's partial stays");
    assert!(failed.is_none());
    drop(live);
}
