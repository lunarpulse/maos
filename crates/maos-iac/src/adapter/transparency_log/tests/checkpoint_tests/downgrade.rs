use super::*;
use std::time::Duration;

fn digest(path: &std::path::Path) -> Vec<u8> {
    match std::fs::read(path) {
        Ok(bytes) => ring::digest::digest(&ring::digest::SHA256, &bytes)
            .as_ref()
            .to_vec(),
        Err(_) => Vec::new(),
    }
}

fn old_binary(fx: &Fx) -> Connection {
    let conn = Connection::open(&fx.db).expect("an old binary opens the file");
    conn.busy_timeout(Duration::from_secs(5)).expect("timeout");
    conn
}

fn attach(fx: &Fx) -> (TransparencyLogAdapter, EvidenceState) {
    let log = TransparencyLogAdapter::open(&fx.db, 3).expect("adapter");
    log.install_segment_sealer(Arc::new(Sealer))
        .expect("sealer");
    let start = log
        .start_evidence(EvidenceMode::Attach, Arc::clone(&fx.key) as _, &|| Ok(()))
        .expect("start");
    assert!(matches!(start, EvidenceStart::Running { .. }), "{start:?}");
    let state = log.evidence_state().expect("state");
    (log, state)
}

/// Downgrade, append, mutate, upgrade (`signer_state.downgrade_outcomes`): each case ends where
/// the contract says, and a failed old statement is never taken as proof that files survived: the
/// digests of the files are compared.
#[test]
fn the_five_downgrade_cases_land_at_their_documented_detection_points() {
    let fx = Fx::new();
    fx.append(30);
    fx.rotate(15);
    fx.append(10);
    assert!(matches!(
        fx.start(EvidenceMode::Activate),
        EvidenceStart::Running { .. }
    ));
    fx.log.run_cycle(&|| false).expect("first head");
    let old = old_binary(&fx);

    // 1. Append only: not an event; the upgrade leafs the new row.
    old.execute(
        "INSERT INTO transparency_log (frame_id, timestamp_ns, spirit_pid, boot_nonce, kind,
             intent, payload_redacted, origin)
         VALUES (randomblob(16), 1, 1, 1, 4, 'old.append', X'7b7d', 1)",
        [],
    )
    .expect("an old binary appends");
    fx.log
        .run_cycle(&|| false)
        .expect("cycle after the downgrade");
    let state = fx.log.evidence_state().expect("state");
    assert!(state.degraded_continuity.is_none());
    assert_eq!(
        fx.state().leafed_through_id,
        fx.log.max_insertion_id().expect("high water")
    );

    // 2. A mutation the guard rejects, files unchanged.
    let segment = fx.log.segment_registry().expect("registry")[0].clone();
    let segment_file = fx
        .log
        .segments_dir()
        .expect("dir")
        .join(segment.file_name());
    let wal = fx.audit.join("transparency.sqlite-wal");
    let before = (digest(&segment_file), digest(&fx.db), digest(&wal));
    for sql in [
        "UPDATE transparency_log SET payload_redacted = X'00' WHERE rowid = 20",
        "DELETE FROM transparency_log WHERE rowid = 20",
        "UPDATE transparency_log_segments SET expired_at_ns = 1",
        "DELETE FROM transparency_log_segments",
    ] {
        assert!(old.execute(sql, []).is_err(), "{sql}");
    }
    assert_eq!(
        before,
        (digest(&segment_file), digest(&fx.db), digest(&wal)),
        "a rejected mutation changed a file"
    );
    fx.log.run_cycle(&|| false).expect("cycle");

    // 3. A covered row replaced: nothing stops it; the recompute at the signed size finds it.
    let original: Vec<u8> = fx
        .reader()
        .query_row(
            "SELECT payload_redacted FROM transparency_log WHERE rowid = 20",
            [],
            |r| r.get(0),
        )
        .expect("payload");
    let clean = fx
        .log
        .recompute_signed_root()
        .expect("recompute")
        .expect("a head");
    assert_eq!(clean.signed_root, clean.recomputed_root);
    old.execute(
        "INSERT OR REPLACE INTO transparency_log (rowid, frame_id, timestamp_ns, spirit_pid,
             boot_nonce, kind, intent, payload_redacted, origin)
         SELECT rowid, frame_id, timestamp_ns, spirit_pid, boot_nonce, kind, intent, X'ff', origin
         FROM transparency_log WHERE rowid = 20",
        [],
    )
    .expect("INSERT OR REPLACE is not stopped");
    let diverged = fx
        .log
        .recompute_signed_root()
        .expect("recompute")
        .expect("a head");
    assert_ne!(diverged.signed_root, diverged.recomputed_root);
    // The aware writer puts the row back for the cases that follow.
    open_log_connection(&fx.db, LogRole::Segment)
        .expect("aware writer")
        .execute(
            "UPDATE transparency_log SET payload_redacted = ?1 WHERE rowid = 20",
            [original],
        )
        .expect("restore");
    let healed = fx
        .log
        .recompute_signed_root()
        .expect("recompute")
        .expect("a head");
    assert_eq!(healed.signed_root, healed.recomputed_root);

    // 5. A legitimate rotation, then a crash: nothing is broken after the restart.
    fx.append(10);
    fx.log.run_cycle(&|| false).expect("cycle");
    fx.rotate(30);
    fx.log.release_cycle_lock();
    let (restarted, status) = attach(&fx);
    assert!(status.degraded_continuity.is_none());
    assert!(status.degraded_segment_files.is_none());

    // 4. An old expiry unlinked a file and failed its registry update: found at the next start as
    // `degraded_segment_files`, with continuity unbroken.
    std::fs::remove_file(&segment_file).expect("old expiry unlinks the file");
    restarted.release_cycle_lock();
    let (_third, status) = attach(&fx);
    assert!(status.degraded_segment_files.is_some());
    assert!(status.degraded_continuity.is_none());
}
