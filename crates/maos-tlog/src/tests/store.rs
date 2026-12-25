use std::cell::Cell;

use crate::schema::{
    CHECKPOINT_ROW_BYTES, GAP_ROW_BYTES, NODE_ROW_BYTES, ROW_OVERHEAD_BYTES, SALT_ROW_BYTES,
};
use crate::testkit::{FakeSigner, SeqSalts, TestHost};
use crate::{
    bump_mutation_epoch, bump_registry_generation, charge_row, consistency_proof, inclusion_proof,
    leaf_kind, locate, release_row, rewind, verify_consistency, verify_inclusion, CycleError,
    Cycler, ExpiredRange, Frontier, Gap, GapReason, Hash, LeafHashes, LeafKind, LeafSource,
    Located, StoreNodes,
};

/// A tree of 2,101 leaves: a reason-1 gap (ids 1 to 10), ids 11 to 1499, a reason-2 gap (id 1500),
/// ids 1501 to 2110. Two completed blocks are stored. Returns the host and every leaf hash.
fn two_block_store() -> (TestHost, Vec<Hash>) {
    let mut host = TestHost::dormant();
    host.insert_rows("transparency_log", (11..=1499).chain(1501..=2110));
    host.activate(2110);
    host.expired = vec![ExpiredRange {
        first_id: 1,
        last_id: 10,
        manifest_sha256: [7; 32],
    }];
    let mut cycler = Cycler::with_window_rows(700);
    let mut salts = SeqSalts::new(0, &host);
    let signer = FakeSigner::new(&host);
    let clock = host.clock.clone();
    cycler
        .run(&mut host, &signer, &*clock, &mut salts)
        .expect("cycle");
    let mut leaves = vec![Gap::new(0, 10, GapReason::ExpiredBeforeTree, [7; 32])
        .unwrap()
        .leaf()];
    for (row, salt) in host.rows_with_salts() {
        if row.insertion_id() == 1501 {
            leaves.push(
                Gap::new(1499, 1500, GapReason::Unexplained, [0; 32])
                    .unwrap()
                    .leaf(),
            );
        }
        leaves.push(row.leaf(&row.commitment(&salt.expect("salt"))));
    }
    assert_eq!(leaves.len(), 2101);
    (host, leaves)
}

/// What `store_bytes` must hold for the tables the cycle writes.
fn recounted(host: &TestHost) -> i64 {
    let rows = |table: &str| host.count(table);
    let notes: i64 = host
        .writer
        .query_row(
            "SELECT coalesce(sum(length(CAST(note AS BLOB))), 0) FROM tlog_checkpoint",
            [],
            |r| r.get(0),
        )
        .expect("notes");
    // The backfill receipt the cycle stores: kind, key, seq and the line.
    let receipts: i64 = host
        .writer
        .query_row(
            "SELECT coalesce(sum(length(kind) + 16 + length(CAST(body AS BLOB))), 0)
             FROM tlog_receipt",
            [],
            |r| r.get(0),
        )
        .expect("receipts");
    receipts
        + rows("tlog_receipt") * ROW_OVERHEAD_BYTES
        + rows("tlog_salt") * (SALT_ROW_BYTES + ROW_OVERHEAD_BYTES)
        + rows("tlog_node") * (NODE_ROW_BYTES + ROW_OVERHEAD_BYTES)
        + rows("tlog_gap") * (GAP_ROW_BYTES + ROW_OVERHEAD_BYTES)
        + rows("tlog_checkpoint") * (CHECKPOINT_ROW_BYTES + ROW_OVERHEAD_BYTES)
        + notes
}

fn frontier_of(leaves: &[Hash]) -> Frontier {
    let mut frontier = Frontier::new();
    for leaf in leaves {
        frontier.append_leaf(*leaf);
    }
    frontier
}

#[test]
fn the_counter_equals_what_the_cycle_wrote() {
    let (host, _) = two_block_store();
    assert_eq!(host.state().store_bytes, recounted(&host));
    assert_eq!((host.count("tlog_node"), host.count("tlog_gap")), (2, 2));
}

#[test]
fn a_rewind_over_two_blocks_and_a_gap_lets_the_cycle_leaf_them_again() {
    let (mut host, leaves) = two_block_store();
    let finished = host.state();
    // Resume at 1,400: below block 1 and below the reason-2 gap at leaf 1,490. The caller lowers
    // the signed head in the same step.
    let size = 1400;
    let LeafKind::Row { insertion_id } = leaf_kind(&host.writer, size - 1).expect("kind") else {
        panic!("leaf 1399 is a row");
    };
    rewind(
        &mut host.writer,
        size,
        &frontier_of(&leaves[..size as usize]),
        insertion_id,
    )
    .expect("rewind");
    assert_eq!((host.count("tlog_node"), host.count("tlog_gap")), (1, 1));
    assert_eq!(
        host.state().store_bytes,
        recounted(&host),
        "released what it deleted"
    );

    // Without lowering the signed head the cycle leafs again but will not sign below it.
    let mut cycler = Cycler::with_window_rows(100);
    let mut salts = SeqSalts::new(1000, &host);
    let signer = FakeSigner::new(&host);
    let clock = host.clock.clone();
    let windows = std::cell::Cell::new(0);
    let stop = || {
        windows.set(windows.get() + 1);
        windows.get() > 2
    };
    let outcome = cycler.run_until(&mut host, &signer, &*clock, &mut salts, &stop);
    assert!(
        matches!(outcome, Err(CycleError::Continuity(_))),
        "{outcome:?}"
    );
    assert_eq!(signer.messages.borrow().len(), 0);

    // The resume lowers the signed head and moves the heads above it; then the rest follows.
    host.writer
        .execute_batch(
            "UPDATE tlog_state SET signed_size = NULL, signed_root = NULL, signed_frontier = NULL;
             DELETE FROM tlog_checkpoint",
        )
        .expect("resume");
    cycler
        .run(&mut host, &signer, &*clock, &mut salts)
        .expect("redo");
    assert_eq!(host.state().leaf_count, 2101);
    assert_eq!(
        salts.next, 1000,
        "no fresh salt: every leaf was redone from its stored salt"
    );
    assert_eq!(host.state().frontier.root(), finished.frontier.root());
    assert_eq!(
        (host.count("tlog_node"), host.count("tlog_gap")),
        (2, 2),
        "no UNIQUE conflict"
    );
}

#[test]
fn a_rewind_must_name_a_frontier_of_its_own_size() {
    let (mut host, leaves) = two_block_store();
    let wrong = frontier_of(&leaves[..10]);
    assert!(matches!(
        rewind(&mut host.writer, 11, &wrong, 5),
        Err(CycleError::Corrupt(_))
    ));
}

#[test]
fn leaf_positions_and_insertion_ids_map_both_ways() {
    let (host, _) = two_block_store();
    let c = &host.writer;
    let gap1 = LeafKind::Gap {
        after_id: 0,
        last_id: 10,
        reason: 1,
    };
    let gap2 = LeafKind::Gap {
        after_id: 1499,
        last_id: 1500,
        reason: 2,
    };
    assert_eq!(leaf_kind(c, 0).unwrap(), gap1);
    assert_eq!(leaf_kind(c, 1).unwrap(), LeafKind::Row { insertion_id: 11 });
    assert_eq!(
        leaf_kind(c, 1489).unwrap(),
        LeafKind::Row { insertion_id: 1499 }
    );
    assert_eq!(leaf_kind(c, 1490).unwrap(), gap2);
    assert_eq!(
        leaf_kind(c, 1491).unwrap(),
        LeafKind::Row { insertion_id: 1501 }
    );
    assert_eq!(
        leaf_kind(c, 2100).unwrap(),
        LeafKind::Row { insertion_id: 2110 }
    );
    assert_eq!(locate(c, 5).unwrap(), Located::InGap { leaf_index: 0 });
    assert_eq!(locate(c, 11).unwrap(), Located::Row { leaf_index: 1 });
    assert_eq!(
        locate(c, 1500).unwrap(),
        Located::InGap { leaf_index: 1490 }
    );
    assert_eq!(locate(c, 1501).unwrap(), Located::Row { leaf_index: 1491 });
    assert_eq!(locate(c, 2110).unwrap(), Located::Row { leaf_index: 2100 });
    for index in 0..2101u64 {
        if let LeafKind::Row { insertion_id } = leaf_kind(c, index).unwrap() {
            assert_eq!(
                locate(c, insertion_id).unwrap(),
                Located::Row { leaf_index: index }
            );
        }
    }
}

struct Counting<'a> {
    leaves: &'a [Hash],
    requested: Cell<u64>,
}

impl LeafSource for Counting<'_> {
    fn leaf_hashes(&self, start: u64, len: u64) -> Result<Vec<Hash>, CycleError> {
        self.requested.set(self.requested.get() + len);
        Ok(self.leaves[start as usize..(start + len) as usize].to_vec())
    }
}

#[test]
fn proofs_from_the_store_equal_proofs_from_the_leaves_and_skip_stored_blocks() {
    let (host, leaves) = two_block_store();
    let source = Counting {
        leaves: &leaves,
        requested: Cell::new(0),
    };
    let nodes = StoreNodes {
        conn: &host.writer,
        leaves: source,
    };
    let direct = LeafHashes(&leaves);
    for (index, size) in [
        (5u64, 2101u64),
        (1500, 2101),
        (2100, 2101),
        (0, 1024),
        (1030, 2048),
        (1500, 1501),
    ] {
        let from_store = inclusion_proof(&nodes, index, size).expect("store proof");
        assert_eq!(
            from_store,
            inclusion_proof(&direct, index, size).expect("direct")
        );
        let root = frontier_of(&leaves[..size as usize]).root();
        assert!(verify_inclusion(
            index,
            size,
            &leaves[index as usize],
            &from_store,
            &root
        ));
    }
    for (first, second) in [
        (1400u64, 2101u64),
        (1024, 2101),
        (2048, 2101),
        (700, 1500),
        (1, 2),
    ] {
        let from_store = consistency_proof(&nodes, first, second).expect("store proof");
        assert_eq!(
            from_store,
            consistency_proof(&direct, first, second).expect("direct")
        );
        let (r1, r2) = (
            frontier_of(&leaves[..first as usize]).root(),
            frontier_of(&leaves[..second as usize]).root(),
        );
        assert!(verify_consistency(first, second, &r1, &r2, &from_store));
    }
    // A proof of leaf 5 in 2,101 reads the 1,023 leaves of its own block below the stored node
    // and the 53 past the second block; it never reads a leaf of block 1.
    let fresh = Counting {
        leaves: &leaves,
        requested: Cell::new(0),
    };
    let nodes = StoreNodes {
        conn: &host.writer,
        leaves: fresh,
    };
    inclusion_proof(&nodes, 5, 2101).expect("proof");
    assert_eq!(nodes.leaves.requested.get(), 1023 + 53);
}

#[test]
fn every_evidence_row_kind_charges_and_releases_the_counter_and_a_missing_row_is_an_error() {
    let host = TestHost::active(0, 0);
    let c = &host.writer;
    charge_row(c, crate::SHRED_ROW_BYTES).unwrap();
    charge_row(c, 100).unwrap();
    assert_eq!(host.state().store_bytes, 48 + 100 + 2 * ROW_OVERHEAD_BYTES);
    release_row(c, 100).unwrap();
    assert_eq!(host.state().store_bytes, 48 + ROW_OVERHEAD_BYTES);
    release_row(c, 1_000_000).unwrap();
    assert_eq!(host.state().store_bytes, 0, "it stops at zero");
    bump_mutation_epoch(c).unwrap();
    bump_mutation_epoch(c).unwrap();
    bump_registry_generation(c).unwrap();
    let state = host.state();
    assert_eq!((state.mutation_epoch, state.registry_generation), (2, 1));
    c.execute("DELETE FROM tlog_state", []).unwrap();
    assert!(matches!(charge_row(c, 1), Err(CycleError::StateAbsent)));
    assert!(matches!(
        bump_mutation_epoch(c),
        Err(CycleError::StateAbsent)
    ));
}
