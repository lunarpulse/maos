//! What expiry checks before it deletes and what it keeps: the whole-range recomputation, the
//! archived manifest, the exact tiles and two generations of expiry.

use super::machine::{assert_expired, nothing_was_touched};
use super::*;
use maos_tlog::expiry::{decode_nodes, decode_tiles};
use maos_tlog::{consistency_proof, verify_consistency, ExpiredNodes, LeafSource, NodeSource};

fn exec(fx: &Fx, sql: &str) {
    fx.log.inner.lock().conn.execute(sql, []).expect(sql);
}

fn at_unlinking() -> Fx {
    let fx = small();
    let hook = HookGuard::stop_at(Step::AfterUnlinkingState);
    assert!(fx.expire().is_err());
    drop(hook);
    fx.restart()
}

fn assert_nodes_mismatch(fx: &Fx) {
    match fx.expire() {
        Err(RotationError::Retention { code, seq, .. }) => {
            assert_eq!(code, "retention_nodes_mismatch");
            assert_eq!(seq, Some(1));
        }
        other => panic!("expected retention_nodes_mismatch, got {other:?}"),
    }
}

#[test]
fn a_missing_source_manifest_is_accepted_only_because_the_archive_matches() {
    let fx = at_unlinking();
    std::fs::remove_file(fx.source_manifest(1)).expect("remove the source");
    assert_eq!(fx.expire().expect("expiry"), vec![1]);
    assert_expired(&fx);
}

#[test]
fn a_missing_or_altered_archive_prevents_both_unlinks() {
    let removed = at_unlinking();
    std::fs::remove_file(removed.archive(1)).expect("remove the archive");
    let altered = at_unlinking();
    let mut bytes = std::fs::read(altered.archive(1)).expect("archive");
    bytes[10] ^= 1;
    std::fs::write(altered.archive(1), bytes).expect("alter one byte");
    let both_gone = at_unlinking();
    std::fs::remove_file(both_gone.archive(1)).expect("remove the archive");
    std::fs::remove_file(both_gone.source_manifest(1)).expect("remove the source");
    for fx in [removed, altered, both_gone] {
        assert!(matches!(fx.expire(), Err(RotationError::Archive(1, _))));
        assert!(fx.segment_file_exists(1), "the segment file stays");
        assert_eq!(fx.state_of(1).as_deref(), Some("unlinking"));
        assert_eq!(
            fx.count(
                "SELECT count(*) FROM transparency_log_segments WHERE expired_at_ns IS NOT NULL"
            ),
            0
        );
    }
    let removed = at_unlinking();
    std::fs::remove_file(removed.archive(1)).expect("remove the archive");
    assert!(removed.expire().is_err());
    assert!(
        removed.source_manifest(1).exists(),
        "the original manifest stays"
    );
}

#[test]
fn a_source_manifest_the_registry_does_not_name_or_a_signature_that_fails_unlinks_nothing() {
    let fx = small();
    let mut bytes = std::fs::read(fx.source_manifest(1)).expect("manifest");
    bytes[5] ^= 1;
    std::fs::write(fx.source_manifest(1), bytes).expect("alter");
    assert!(matches!(fx.expire(), Err(RotationError::Archive(1, _))));
    nothing_was_touched(&fx);

    let fx = small();
    fx.sealer.reject.store(true, Ordering::SeqCst);
    assert!(matches!(fx.expire(), Err(RotationError::Archive(1, _))));
    nothing_was_touched(&fx);
    fx.sealer.reject.store(false, Ordering::SeqCst);
    assert_eq!(fx.expire().expect("with a verifying signature"), vec![1]);
}

#[test]
fn a_damaged_salt_a_missing_salt_or_a_damaged_node_ends_in_nodes_mismatch_before_either_unlink() {
    for damage in [
        "UPDATE tlog_salt SET salt = zeroblob(16) WHERE insertion_id = 5",
        "UPDATE tlog_salt SET salt = zeroblob(16) WHERE insertion_id = 1",
        "UPDATE tlog_salt SET salt = zeroblob(16) WHERE insertion_id = 10",
        "DELETE FROM tlog_salt WHERE insertion_id = 7",
        "UPDATE tlog_checkpoint SET root = zeroblob(32) WHERE size = 11",
    ] {
        let fx = small();
        exec(&fx, damage);
        assert_nodes_mismatch(&fx);
        nothing_was_touched(&fx);
    }
}

#[test]
fn a_refusal_repeats_on_every_pass_until_the_damage_is_gone() {
    let fx = small();
    exec(
        &fx,
        "UPDATE tlog_salt SET salt = zeroblob(16) WHERE insertion_id = 3",
    );
    assert_nodes_mismatch(&fx);
    let report = fx.report();
    assert!(matches!(
        report.skipped[..],
        [(1, ExpirySkip::NodesMismatch(_))]
    ));
    nothing_was_touched(&fx);
}

#[test]
fn a_damaged_or_missing_stored_block_node_ends_in_nodes_mismatch() {
    for damage in [
        "UPDATE tlog_node SET hash = zeroblob(32) WHERE node_index = 0",
        "DELETE FROM tlog_node WHERE node_index = 0",
    ] {
        let fx = one_block();
        exec(&fx, damage);
        assert_nodes_mismatch(&fx);
        nothing_was_touched(&fx);
    }
}

/// Heads at 3, 9, 14, 22, 26 and 30. Segment 1 holds leaves 0 to 13 and segment 2 leaves 14 to 25,
/// so each has ragged edges and the second is verified over the first's nodes.
fn two_generations() -> Fx {
    let fx = Fx::active();
    fx.plain(3);
    fx.cycle();
    fx.plain(6);
    fx.cycle();
    fx.plain(5);
    fx.cycle();
    // Rotation never seals the newest row, so one more row exists before each seal; it is leafed
    // by the next head, so the head sizes stay as listed.
    fx.plain(1);
    fx.rotate(14);
    fx.plain(7);
    fx.cycle();
    fx.plain(4);
    fx.cycle();
    fx.plain(1);
    fx.rotate(26);
    fx.plain(3);
    fx.cycle();
    fx
}

#[test]
fn the_second_expiry_builds_the_covering_root_from_the_first_ones_stored_nodes() {
    let fx = two_generations();
    let leaves = fx.all_leaves();
    assert_eq!(fx.expire().expect("both generations"), vec![1, 2]);
    let reader = fx.reader();
    let root_of = |size: i64| -> Hash {
        let root: Vec<u8> = reader
            .query_row(
                "SELECT root FROM tlog_checkpoint WHERE size = ?1",
                [size],
                |r| r.get(0),
            )
            .expect("head");
        root.as_slice().try_into().expect("32 bytes")
    };
    // Every retained head inside either range rebuilds from the stored data alone: the leaf source
    // is asked for nothing below 26.
    struct Tail(Vec<Hash>);
    impl LeafSource for Tail {
        fn leaf_hashes(&self, start: u64, len: u64) -> Result<Vec<Hash>, CycleError> {
            assert!(start >= 26, "leaf {start} lies in an expired range");
            Ok(self.0[start as usize..(start + len) as usize].to_vec())
        }
    }
    let source = ExpiredNodes::load(&reader, Tail(leaves)).expect("source");
    for size in [3_u64, 9, 14, 22, 26, 30] {
        assert_eq!(
            source.subtree(0, size).expect("rebuilt"),
            root_of(size as i64),
            "head {size}"
        );
    }
    for (first, second) in [(3_u64, 30_u64), (9, 22), (9, 30), (22, 30), (14, 26)] {
        let proof = consistency_proof(&source, first, second).expect("proof");
        assert!(
            verify_consistency(
                first,
                second,
                &root_of(first as i64),
                &root_of(second as i64),
                &proof
            ),
            "{first} to {second}"
        );
    }
}

#[test]
fn a_damaged_stored_ragged_edge_of_the_first_expiry_stops_the_second() {
    let fx = two_generations();
    // Expire only the first generation: segment 2 is made too young for this pass.
    let young = {
        let registry = fx.log.segment_registry().expect("registry");
        registry[1].max_timestamp_ns as u64 + 184 * 86_400_000_000_000 - 1
    };
    assert_eq!(
        fx.log.expire_segments(KEEP, young).expect("first only"),
        vec![1]
    );
    // Flip one byte of the hash of a stored ragged-edge node.
    let (nodes,): (Vec<u8>,) = fx
        .reader()
        .query_row("SELECT nodes FROM tlog_expired WHERE seq = 1", [], |r| {
            Ok((r.get(0)?,))
        })
        .expect("nodes");
    let mut damaged = nodes.clone();
    let ragged = decode_nodes(&nodes)
        .expect("nodes")
        .iter()
        .position(|n| n.start == 8)
        .expect("the ragged node at 8");
    damaged[ragged * 48 + 20] ^= 1;
    fx.log
        .inner
        .lock()
        .conn
        .execute(
            "UPDATE tlog_expired SET nodes = ?1 WHERE seq = 1",
            [damaged],
        )
        .expect("damage");
    match fx.log.expire_segments(KEEP, NOW) {
        Err(RotationError::Retention { code, seq, .. }) => {
            assert_eq!(code, "retention_nodes_mismatch");
            assert_eq!(seq, Some(2));
        }
        other => panic!("expected retention_nodes_mismatch, got {other:?}"),
    }
    assert!(fx.segment_file_exists(2));
    assert!(fx.source_manifest(2).exists());
    assert!(
        !fx.archive(2).exists(),
        "the archived copy of the failed segment is removed"
    );
    assert_eq!(fx.state_of(2), None);
}

#[test]
fn damage_at_the_ragged_edges_of_a_range_is_caught() {
    for damage in [
        "UPDATE tlog_salt SET salt = zeroblob(16) WHERE insertion_id = 14",
        "UPDATE tlog_salt SET salt = zeroblob(16) WHERE insertion_id = 15",
        "UPDATE tlog_salt SET salt = zeroblob(16) WHERE insertion_id = 26",
    ] {
        let fx = two_generations();
        exec(&fx, damage);
        match fx.log.expire_segments(KEEP, NOW) {
            Err(RotationError::Retention { code, .. }) => {
                assert_eq!(code, "retention_nodes_mismatch", "{damage}");
            }
            other => panic!("{damage}: expected retention_nodes_mismatch, got {other:?}"),
        }
    }
}

#[test]
fn the_tiles_of_a_retained_head_inside_an_aligned_block_are_exact_and_uncapped() {
    let fx = one_block();
    let leaves = fx.all_leaves();
    assert_eq!(fx.expire().expect("expiry"), vec![1]);
    let reader = fx.reader();
    let (nodes, tiles): (Vec<u8>, Vec<u8>) = reader
        .query_row(
            "SELECT nodes, tiles FROM tlog_expired WHERE seq = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("row");
    let nodes = decode_nodes(&nodes).expect("nodes");
    assert_eq!(
        nodes.iter().map(|n| (n.start, n.size)).collect::<Vec<_>>(),
        vec![(0, 1024)]
    );
    let tiles = decode_tiles(&tiles).expect("tiles");
    assert_eq!(
        tiles.len(),
        1,
        "only the head of size 3 lies inside the range"
    );
    let (m, pieces) = &tiles[0];
    assert_eq!(*m, 3);
    let shape: Vec<(u64, u64)> = pieces.iter().map(|n| (n.start, n.size)).collect();
    assert_eq!(
        shape,
        vec![
            (0, 2),
            (2, 1),
            (3, 1),
            (4, 4),
            (8, 8),
            (16, 16),
            (32, 32),
            (64, 64),
            (128, 128),
            (256, 256),
            (512, 512)
        ],
        "[0,2) [2] [3] [4,8) [8,16) ... [512,1024)"
    );
    // The root of the size-3 head and a consistency proof to later heads rebuild from stored data
    // alone: the leaf source is asked for nothing inside the expired range.
    struct Tail(Vec<Hash>);
    impl LeafSource for Tail {
        fn leaf_hashes(&self, start: u64, len: u64) -> Result<Vec<Hash>, CycleError> {
            assert!(start >= 1024, "leaf {start} lies in the expired range");
            Ok(self.0[start as usize..(start + len) as usize].to_vec())
        }
    }
    let source = ExpiredNodes::load(&reader, Tail(leaves)).expect("source");
    let root_of = |size: i64| -> Hash {
        let root: Vec<u8> = reader
            .query_row(
                "SELECT root FROM tlog_checkpoint WHERE size = ?1",
                [size],
                |r| r.get(0),
            )
            .expect("head");
        root.as_slice().try_into().expect("32 bytes")
    };
    assert_eq!(source.subtree(0, 3).expect("rebuilt"), root_of(3));
    for (first, second) in [(3_u64, 1024_u64), (3, 1100), (1024, 1100)] {
        let proof = consistency_proof(&source, first, second).expect("proof");
        assert!(verify_consistency(
            first,
            second,
            &root_of(first as i64),
            &root_of(second as i64),
            &proof
        ));
    }
    // The receipt's digest is the digest of the stored nodes.
    let stored = maos_tlog::nodes_sha256(
        &decode_nodes(
            &reader
                .query_row::<Vec<u8>, _, _>(
                    "SELECT nodes FROM tlog_expired WHERE seq = 1",
                    [],
                    |r| r.get(0),
                )
                .expect("nodes"),
        )
        .expect("nodes"),
    );
    let line: Vec<u8> = reader
        .query_row("SELECT receipt FROM tlog_expired WHERE seq = 1", [], |r| {
            r.get(0)
        })
        .expect("receipt");
    let body =
        maos_tlog::receipt::body_of_line(&String::from_utf8(line).expect("text")).expect("body");
    assert!(body.contains(&format!(
        "nodes_sha256={}\n",
        maos_tlog::receipt::hex(&stored)
    )));
    assert!(body.contains("leaf_index=0\nleaf_count=1024\n"));
    assert!(body.contains("keep_days=184\nnow_ns=1800000000000000000\n"));
}

#[test]
fn scrubbed_rows_of_the_range_verify_from_their_saved_commitment_and_need_no_salt() {
    let fx = Fx::active();
    fx.plain(3);
    fx.cycle();
    fx.plain(7);
    fx.cycle();
    for n in [1_u32, 5, 10] {
        let mut frame_id = [0xEE; 16];
        frame_id[12..].copy_from_slice(&n.to_be_bytes());
        fx.log
            .scrub_frame_body(frame_id, 3, "gdpr-forget")
            .expect("scrub");
    }
    assert_eq!(fx.count("SELECT count(*) FROM tlog_shred"), 3);
    assert_eq!(
        fx.count("SELECT count(*) FROM tlog_salt WHERE insertion_id IN (1, 5, 10)"),
        0
    );
    fx.cycle();
    fx.plain(2);
    fx.rotate(10);
    fx.cycle();
    assert_eq!(fx.expire().expect("expiry"), vec![1]);
    assert_eq!(
        fx.count("SELECT count(*) FROM tlog_shred WHERE insertion_id <= 10"),
        0
    );
    assert_eq!(
        fx.count("SELECT count(*) FROM tlog_receipt WHERE kind = 'scrub' AND key <= 10"),
        0,
        "the scrub receipts of the range leave with it"
    );
    assert_eq!(
        fx.count("SELECT count(*) FROM tlog_receipt WHERE kind = 'expiry'"),
        1
    );
}

#[test]
fn a_row_with_neither_salt_nor_commitment_is_a_mismatch_not_a_pass() {
    let fx = small();
    exec(&fx, "DELETE FROM tlog_salt WHERE insertion_id = 6");
    assert_nodes_mismatch(&fx);
    nothing_was_touched(&fx);
}

#[test]
fn the_expiry_leaves_every_leaf_and_every_signed_head_as_they_were() {
    let fx = one_block();
    let before = tree_state(&fx);
    let heads: Vec<(i64, Vec<u8>, String)> = {
        let reader = fx.reader();
        let mut statement = reader
            .prepare("SELECT size, root, note FROM tlog_checkpoint ORDER BY size")
            .expect("prepare");
        statement
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .expect("query")
            .map(|r| r.expect("row"))
            .collect()
    };
    assert_eq!(fx.expire().expect("expiry"), vec![1]);
    let after = tree_state(&fx);
    assert_eq!(after.leaf_count, before.leaf_count);
    assert_eq!(after.signed_root, before.signed_root);
    assert_eq!(after.signed_size, before.signed_size);
    assert_eq!(
        after.registry_generation,
        before.registry_generation + 2,
        "the receipt (an export reads it) and the finish each discard a window in flight"
    );
    let reader = fx.reader();
    let mut statement = reader
        .prepare("SELECT size, root, note FROM tlog_checkpoint ORDER BY size")
        .expect("prepare");
    let now: Vec<(i64, Vec<u8>, String)> = statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .expect("query")
        .map(|r| r.expect("row"))
        .collect();
    assert_eq!(
        now, heads,
        "a head signed before the expiry is the same after it"
    );
    assert_eq!(
        fx.count("SELECT count(*) FROM tlog_node"),
        1,
        "the node of the block is kept for ever"
    );
}

#[test]
fn a_partially_backfilled_segment_is_not_expired() {
    let fx = Fx::active();
    fx.plain(50);
    fx.cycle();
    fx.plain(50);
    fx.rotate(100);
    exec(&fx, "UPDATE tlog_state SET backfill_done = 0");
    assert_eq!(
        fx.report().skipped,
        vec![(1, ExpirySkip::BackfillIncomplete)]
    );
    nothing_was_touched(&fx);
}
