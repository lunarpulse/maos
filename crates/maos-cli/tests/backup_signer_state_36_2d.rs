//! Story 36.2-D (E36-REQ-187): a backup saves the signer state file before it reads the database,
//! so a restore never finds the file ahead of the database.

use maos_iac::adapter::transparency_log::signer_state::SIGNER_STATE_NAME;

#[test]
fn the_signer_state_is_saved_before_the_database_is_read() {
    let dir = tempfile::tempdir().expect("dir");
    let live = dir.path().join("live");
    std::fs::create_dir_all(&live).expect("live dir");
    std::fs::write(live.join(SIGNER_STATE_NAME), b"the state of the signer").expect("state");
    // The database does not exist, so the copy of it fails: the state is saved or it never will be.
    let source = live.join("transparency.sqlite");
    let dest = dir.path().join("backup").join("copy.sqlite");
    assert!(maos_cli::backup::backup_transparency_log(&source, &dest).is_err());
    let saved = std::fs::read(dir.path().join("backup").join("copy.sqlite.signer-state"))
        .expect("the signer state was saved first");
    assert_eq!(saved, b"the state of the signer");
}

/// A backup may lie in the directory of a log. Its restore brings the state saved with it, not that log's present one.
#[test]
fn a_restore_takes_the_state_saved_with_the_backup() {
    use maos_iac::adapter::transparency_log::TransparencyLogAdapter;
    let dir = tempfile::tempdir().expect("dir");
    let source = dir.path().join("transparency.sqlite");
    drop(TransparencyLogAdapter::open(&source, 1).expect("a log"));
    let state = dir.path().join(SIGNER_STATE_NAME);
    std::fs::write(&state, b"when it was saved").expect("state");
    let backup = dir.path().join("copy.sqlite");
    maos_cli::backup::backup_transparency_log(&source, &backup).expect("backup");
    std::fs::write(&state, b"later").expect("state");

    let target = dir.path().join("elsewhere").join("restored.sqlite");
    maos_cli::backup::restore_transparency_log(&backup, &target).expect("restore");
    let restored = std::fs::read(target.with_file_name("restored.sqlite.signer-state"));
    assert_eq!(restored.expect("state"), b"when it was saved");
}
