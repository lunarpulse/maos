//! Story 36.4 at the store: a proof from a head that lies inside an expired block is built from the
//! tiles stored at expiry, and from `tlog_node` alone it cannot be.

use super::*;
use maos_tlog::since::{advertised_head, answer_for, Since};
use maos_tlog::{consistency_proof, verify_consistency, LeafSource, StoreNodes};

/// The leaves of the rows the log still holds: nothing inside the expired block is asked for.
struct Tail(Vec<Hash>);

impl LeafSource for Tail {
    fn leaf_hashes(&self, start: u64, len: u64) -> Result<Vec<Hash>, CycleError> {
        if start < 1024 {
            return Err(CycleError::Host(format!(
                "leaf {start} lies in the expired block, whose leaves are gone"
            )));
        }
        Ok(self.0[start as usize..(start + len) as usize].to_vec())
    }
}

#[test]
fn a_size_inside_an_expired_block_is_proved_from_its_tiles_and_not_from_tlog_node_alone() {
    let fx = one_block();
    let leaves = fx.all_leaves();
    assert_eq!(fx.expire().expect("expiry"), vec![1]);
    let reader = fx.reader();
    let head = advertised_head(&reader)
        .expect("the heads")
        .expect("a head");
    assert_eq!(head.size, 1100);
    let tail = Tail(leaves);

    match answer_for(&reader, 3, None, head.clone(), &tail)
        .expect("the proof from the stored tiles")
    {
        Since::Proof {
            earlier,
            head: proved,
            consistency,
        } => {
            assert_eq!(earlier.size, 3);
            assert!(
                verify_consistency(3, proved.size, &earlier.root, &proved.root, &consistency),
                "the proof from size 3 inside the expired block verifies against both signed roots"
            );
        }
        other => panic!("{other:?}"),
    }

    // The same proof from `tlog_node` and the leaves alone: size 3 lies inside the block, so the
    // nodes of [0, 4) are asked of leaves that are gone.
    let alone = StoreNodes {
        conn: &reader,
        leaves: &tail,
    };
    assert!(
        consistency_proof(&alone, 3, head.size).is_err(),
        "a builder that ignores the tiles cannot answer"
    );

    // With the tiles gone the proof cannot be built either: an error, not a wrong proof.
    fx.log
        .inner
        .lock()
        .conn
        .execute("UPDATE tlog_expired SET tiles = NULL WHERE seq = 1", [])
        .expect("delete the tiles");
    assert!(
        answer_for(&reader, 3, None, head, &tail).is_err(),
        "the nodes of the expired block cannot be rebuilt without its tiles"
    );
}
