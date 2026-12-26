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
