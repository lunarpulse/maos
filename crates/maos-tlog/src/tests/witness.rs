//! Story 37.3 — the witness rows, the proof from a witness's size, the retention pin and the resume guard.
//!
//! **Plants:** delete the pin of `prune_checkpoints` → `a_size_a_witness_holds_outlives_the_prune`; drop
//! `tlog_witness` from `TABLES` → `new_origin_drops_the_rows_of_the_old_origin`; let `resume` skip the witness
//! check → `resume_refuses_to_abandon_a_witnessed_head`; write a claim into `cosigned_size` →
//! `a_claim_moves_no_pointer_and_two_keys_share_one_row`.

use crate::activate::new_origin;
use crate::counted_used_bytes;
use crate::expiry::{encode_nodes, encode_tiles, RangeTree};
use crate::leaves::StoreLeaves;
use crate::proof::{mth, verify_consistency};
use crate::prune::{prune_checkpoints, DAY_NS};
use crate::resume::{resume, Abandon, ResumeError, ResumeHead};
use crate::since::StoredCheckpoint;
use crate::store::LeafSource;
use crate::testkit::{HostRows, TestHost, LOG_ID};
use crate::tree::Hash;
use crate::witness_state::{
    append_note_lines, proof_from, record_claim, record_cosigned, record_outcome, record_sent,
    register, witness, witnesses, ProofFrom, WitnessState,
};
use crate::CycleError;

use super::evidence::{put_checkpoint, two_heads};

const W: &str = "witness.example/w1";

/// The leaf hashes of the whole tree of a host, and a source that has forgotten those below `expired`.
struct Kept {
    leaves: Vec<Hash>,
    expired: u64,
}

impl LeafSource for Kept {
    fn leaf_hashes(&self, start: u64, len: u64) -> Result<Vec<Hash>, CycleError> {
        if start < self.expired {
            return Err(CycleError::Host(format!("leaf {start} is expired")));
        }
        Ok(self.leaves[start as usize..(start + len) as usize].to_vec())
    }
}

fn all_leaves(host: &TestHost, size: u64) -> Vec<Hash> {
    StoreLeaves {
        conn: &host.reader,
        rows: HostRows(&host.reader),
    }
    .leaf_hashes(0, size)
    .expect("leaves")
}

fn checkpoint(size: u64, leaves: &[Hash]) -> StoredCheckpoint {
    StoredCheckpoint {
        size,
        root: mth(&leaves[..size as usize]),
        note: "n".into(),
        signed_at_ns: 1,
    }
}

fn store_checkpoint(host: &TestHost, at: &StoredCheckpoint) {
    host.writer
        .execute(
            "INSERT OR REPLACE INTO tlog_checkpoint (size, root, note, signed_at_ns) VALUES (?1, ?2, 'n', 1)",
            rusqlite::params![at.size as i64, &at.root[..]],
        )
        .expect("checkpoint");
}

fn assert_proves(host: &TestHost, old: u64, head: &StoredCheckpoint, leaves: &Kept) {
    let root = mth(&leaves.leaves[..old as usize]);
    match proof_from(&host.reader, old, Some(&root), head.clone(), leaves).expect("proof") {
        ProofFrom::Proof(lines) => assert!(
            verify_consistency(old, head.size, &root, &head.root, &lines),
            "{old} to {}",
            head.size
        ),
        other => panic!("{old} to {}: {other:?}", head.size),
    }
}

#[test]
fn the_proof_from_a_held_size_verifies_at_every_place_in_a_block() {
    let (host, ..) = two_heads();
    let leaves = Kept {
        leaves: all_leaves(&host, 2100),
        expired: 0,
    };
    let head = checkpoint(2100, &leaves.leaves);
    for old in [3, 1024, 1025, 1500, 2047, 2048] {
        store_checkpoint(&host, &checkpoint(old, &leaves.leaves));
        assert_proves(&host, old, &head, &leaves);
    }
    assert_eq!(
        proof_from(&host.reader, 0, None, head, &leaves).expect("none"),
        ProofFrom::Proof(Vec::new())
    );
}

#[test]
fn a_size_inside_expired_blocks_is_proven_from_their_tiles() {
    let (host, ..) = two_heads();
    let mut leaves = Kept {
        leaves: all_leaves(&host, 2100),
        expired: 0,
    };
    let head = checkpoint(2100, &leaves.leaves);
    for old in [3, 1500] {
        store_checkpoint(&host, &checkpoint(old, &leaves.leaves));
    }
    // Two generations: the first block, then the second, each keeping the tiles of the held size inside it.
    for (seq, start, retained) in [(1i64, 0u64, 3u64), (2, 1024, 1500)] {
        let tree = RangeTree::new(
            start,
            leaves.leaves[start as usize..(start + 1024) as usize].to_vec(),
        );
        host.writer
            .execute(
                "INSERT INTO tlog_expired (seq, leaf_index, leaf_count, nodes, tiles, state)
                 VALUES (?1, ?2, 1024, ?3, ?4, 'done')",
                rusqlite::params![
                    seq,
                    start as i64,
                    encode_nodes(&tree.nodes()),
                    encode_tiles(&[(retained, tree.tiles(retained))])
                ],
            )
            .expect("expired range");
        leaves.expired = start + 1024;
        for old in [3, 1500] {
            assert_proves(&host, old, &head, &leaves);
        }
    }
}

#[test]
fn an_abandoned_size_conflicts_and_a_forgotten_one_cannot_be_proven() {
    let (host, ..) = two_heads();
    // Nothing was kept of the first block: no record of it in `tlog_expired`, no leaves.
    let leaves = Kept {
        leaves: all_leaves(&host, 2100),
        expired: 1024,
    };
    let head = checkpoint(2100, &leaves.leaves);
    host.writer
        .execute(
            "INSERT INTO tlog_checkpoint_abandoned (size, root, note, signed_at_ns)
             VALUES (30, zeroblob(32), 'n', 1)",
            [],
        )
        .expect("abandoned");
    let from = |old| proof_from(&host.reader, old, None, head.clone(), &leaves).expect("answer");
    assert_eq!(from(30), ProofFrom::Conflict);
    assert_eq!(from(31), ProofFrom::Unprovable);
    assert_eq!(from(2101), ProofFrom::Unprovable);
}

#[test]
fn a_size_a_witness_holds_outlives_the_prune() {
    let mut host = TestHost::active(0, 0);
    let day = DAY_NS;
    for (size, at) in [
        (1, day),
        (2, day + 1),
        (3, day + 2),
        (4, day + 3),
        (5, 99 * day),
    ] {
        put_checkpoint(&host, size, at);
    }
    register(&host.writer, W, "k", 0).expect("register");
    record_cosigned(&host.writer, W, 1, &[0; 32], 0, None, 0).expect("cosigned");
    record_sent(&host.writer, W, 2).expect("sent");
    host.writer
        .execute("UPDATE tlog_state SET store_bytes = 10000", [])
        .expect("counter");
    // 1 is cosigned, 2 is being sent, 4 is the last of its day; 3 goes.
    assert_eq!(
        prune_checkpoints(&mut host.writer, 100 * day).expect("prune"),
        1
    );
    assert_eq!(host.checkpoint_sizes(), vec![1, 2, 4, 5]);
}

#[test]
fn appended_note_lines_and_witness_rows_are_charged_to_the_counter() {
    let (host, ..) = two_heads();
    let before_bytes = host.state().store_bytes;
    let before_used = counted_used_bytes(&host.writer).expect("used");
    register(&host.writer, W, "key-one\nkey-two", 0).expect("register");
    let row = host.state().store_bytes - before_bytes;
    assert!(row > 0, "the row is charged");
    let (root, mut note): (Vec<u8>, String) = host
        .writer
        .query_row(
            "SELECT root, note FROM tlog_checkpoint WHERE size = 1500",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("head");
    let root = Hash::try_from(root.as_slice()).expect("32");
    let original = note.len();
    for _ in 0..4 {
        let longer = format!("{note}{}\n", "x".repeat(250_000));
        assert!(append_note_lines(&host.writer, 1500, &root, &note, &longer).expect("append"));
        note = longer;
    }
    let appended = (note.len() - original) as i64;
    assert!(appended > 1_000_000);
    assert_eq!(host.state().store_bytes - before_bytes - row, appended);
    let used = counted_used_bytes(&host.writer).expect("used");
    assert!(
        used < before_used + 64 * 1024,
        "a million note bytes are evidence, not log: {before_used} -> {used}"
    );
    // A note that changed since it was read is left alone.
    assert!(!append_note_lines(&host.writer, 1500, &root, "stale", "stale+").expect("stale"));
}

#[test]
fn a_claim_moves_no_pointer_and_two_keys_share_one_row() {
    let (host, ..) = two_heads();
    register(&host.writer, W, "ed25519-vkey", 1).expect("register");
    register(&host.writer, W, "ed25519-vkey\nmldsa-vkey", 2).expect("second key");
    assert_eq!(witnesses(&host.reader).expect("rows").len(), 1);
    record_claim(&host.writer, W, 4000).expect("claim");
    let held = witness(&host.reader, W).expect("row").expect("one");
    assert_eq!((held.cosigned, held.claimed_size), (None, Some(4000)));
    record_cosigned(&host.writer, W, 1500, &[9; 32], 7, None, 3).expect("cosigned");
    record_sent(&host.writer, W, 2100).expect("sent");
    record_claim(&host.writer, W, 9000).expect("claim");
    record_outcome(
        &host.writer,
        W,
        WitnessState::Conflict,
        Some("witness_conflict"),
        2,
        Some(5),
        4,
    )
    .expect("outcome");
    let held = witness(&host.reader, W).expect("row").expect("one");
    assert_eq!(held.cosigned, Some((1500, [9; 32])), "the pointer stays");
    assert_eq!(
        (
            held.sent_size,
            held.claimed_size,
            held.state,
            held.state_since_ns,
            held.failures
        ),
        (None, Some(9000), WitnessState::Conflict, 4, 2)
    );
    assert!(record_claim(&host.writer, "never registered", 1).is_err());
}

#[test]
fn resume_refuses_to_abandon_a_witnessed_head() {
    let (mut host, signer, root, note) = two_heads();
    let dir = host.dir.path().to_path_buf();
    let head_2100 = checkpoint(2100, &all_leaves(&host, 2100));
    register(&host.writer, W, "k", 0).expect("register");
    record_cosigned(&host.writer, W, 2100, &head_2100.root, 0, None, 0).expect("cosigned");
    let head = ResumeHead {
        log_id: LOG_ID,
        size: 1500,
        root,
        note: &note,
    };
    let leaves = StoreLeaves {
        conn: &host.reader,
        rows: HostRows(&host.reader),
    };
    let refused = resume(
        &mut host.writer,
        &dir,
        &head,
        Abandon {
            later_heads: true,
            witnessed: false,
        },
        &leaves,
        &signer,
        5,
    );
    assert!(matches!(
        refused,
        Err(ResumeError::WouldAbandonWitnessed { resumed: 1500, cosigned: 2100, ref witness }) if witness == W
    ));
    assert_eq!(host.state().leaf_count, 2100, "nothing changed");
    let done = resume(
        &mut host.writer,
        &dir,
        &head,
        Abandon {
            later_heads: true,
            witnessed: true,
        },
        &leaves,
        &signer,
        5,
    )
    .expect("resume");
    assert_eq!(done.witnessed_abandoned, Some((W.to_owned(), 2100)));
    // The head the witness holds is given up: no proof leads from it any more.
    let at_1500 = StoredCheckpoint {
        size: 1500,
        root,
        note: note.clone(),
        signed_at_ns: 5,
    };
    assert_eq!(
        proof_from(&host.reader, 2100, Some(&head_2100.root), at_1500, &leaves).expect("answer"),
        ProofFrom::Conflict
    );
}

#[test]
fn new_origin_drops_the_rows_of_the_old_origin() {
    let (mut host, ..) = two_heads();
    let dir = host.dir.path().to_path_buf();
    register(&host.writer, W, "k", 0).expect("register");
    new_origin(
        &mut host.writer,
        &dir,
        [7; 16],
        &mut || Ok(2100),
        &mut |_| Ok(()),
    )
    .expect("origin");
    assert!(witnesses(&host.reader).expect("rows").is_empty());
}
