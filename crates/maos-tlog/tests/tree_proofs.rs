//! The tree against a naive one: roots, frontier, completed nodes, inclusion and consistency
//! proofs for every size from 0 to 300, and the published RFC 6962 vectors of the fixture.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

use maos_tlog::{
    consistency_proof, empty_root, hash_leaf_data, hash_node, inclusion_proof, verify_consistency,
    verify_inclusion, Frontier, Hash, NodeSource,
};
use sha2::{Digest, Sha256};

fn leaf(i: u64) -> Hash {
    hash_leaf_data(&i.to_be_bytes())
}

/// RFC 6962 root by promotion, level by level: written differently from the library's recursion.
fn next_level(level: &[Hash]) -> Vec<Hash> {
    level
        .chunks(2)
        .map(|pair| match pair {
            [left, right] => hash_node(left, right),
            [odd] => *odd,
            _ => unreachable!(),
        })
        .collect()
}

fn naive_root(leaves: &[Hash]) -> Hash {
    if leaves.is_empty() {
        return Sha256::digest(b"").into();
    }
    let mut level = leaves.to_vec();
    while level.len() > 1 {
        level = next_level(&level);
    }
    level[0]
}

/// Every level of the naive tree, leaves first, so that one build serves all paths of a size.
fn naive_levels(leaves: &[Hash]) -> Vec<Vec<Hash>> {
    let mut levels = vec![leaves.to_vec()];
    while levels[levels.len() - 1].len() > 1 {
        let next = next_level(&levels[levels.len() - 1]);
        levels.push(next);
    }
    levels
}

fn naive_inclusion(levels: &[Vec<Hash>], index: usize) -> Vec<Hash> {
    levels
        .iter()
        .enumerate()
        .filter_map(|(height, level)| level.get((index >> height) ^ 1).copied())
        .collect()
}

struct Naive {
    leaves: Vec<Hash>,
    cache: RefCell<HashMap<(u64, u64), Hash>>,
}

impl NodeSource for Naive {
    type Error = ();

    fn subtree(&self, start: u64, len: u64) -> Result<Hash, ()> {
        let mut cache = self.cache.borrow_mut();
        let range = start as usize..(start + len) as usize;
        Ok(*cache
            .entry((start, len))
            .or_insert_with(|| naive_root(&self.leaves[range])))
    }
}

const MAX: u64 = 300;

#[test]
fn the_frontier_root_equals_the_naive_root_for_every_size_and_survives_storage() {
    let leaves: Vec<Hash> = (0..MAX).map(leaf).collect();
    let mut frontier = Frontier::new();
    assert_eq!((frontier.size(), frontier.root()), (0, empty_root()));
    for n in 1..=MAX {
        frontier.append_leaf(leaves[n as usize - 1]);
        assert_eq!(
            frontier.root(),
            naive_root(&leaves[..n as usize]),
            "size {n}"
        );
        let stored = Frontier::from_parts(n, &frontier.to_bytes()).expect("round trip");
        assert_eq!(stored, frontier);
        assert_eq!(frontier.to_bytes().len(), n.count_ones() as usize * 32);
    }
    assert!(
        Frontier::from_parts(5, &[0; 32]).is_err(),
        "5 leaves need two hashes"
    );
    assert!(
        Frontier::from_parts(4, &[0; 64]).is_err(),
        "4 leaves need one hash"
    );
}

#[test]
fn inclusion_proofs_match_the_naive_path_and_verify_for_every_leaf_of_every_size() {
    let leaves: Vec<Hash> = (0..MAX).map(leaf).collect();
    let source = Naive {
        leaves: leaves.clone(),
        cache: RefCell::default(),
    };
    let mut smaller_root = naive_root(&[]);
    for size in 1..=MAX {
        let levels = naive_levels(&leaves[..size as usize]);
        let root = levels[levels.len() - 1][0];
        for index in 0..size {
            let path = inclusion_proof(&source, index, size).expect("proof");
            assert_eq!(path, naive_inclusion(&levels, index as usize));
            assert!(verify_inclusion(
                index,
                size,
                &leaves[index as usize],
                &path,
                &root
            ));
            // Every way to break it is refused.
            let other = if index + 1 < size {
                index + 1
            } else {
                index.saturating_sub(1)
            };
            if other != index {
                assert!(!verify_inclusion(
                    other,
                    size,
                    &leaves[index as usize],
                    &path,
                    &root
                ));
            }
            assert!(!verify_inclusion(
                index,
                size,
                &leaves[index as usize],
                &path,
                &[0; 32]
            ));
            // The size is bound only through the root: an opaque last sibling (leaf 0 of 3 against 4)
            // legitimately verifies under both, as RFC 9162 states, so it is not asserted here.
            assert!(!verify_inclusion(
                index,
                size,
                &leaves[index as usize],
                &path,
                &smaller_root
            ));
            if let Some(first) = path.first() {
                let mut bad = path.clone();
                bad[0] = hash_node(first, first);
                assert!(!verify_inclusion(
                    index,
                    size,
                    &leaves[index as usize],
                    &bad,
                    &root
                ));
                assert!(!verify_inclusion(
                    index,
                    size,
                    &leaves[index as usize],
                    &path[1..],
                    &root
                ));
            }
            let mut longer = path.clone();
            longer.push([7; 32]);
            assert!(!verify_inclusion(
                index,
                size,
                &leaves[index as usize],
                &longer,
                &root
            ));
        }
        smaller_root = root;
    }
    assert!(
        inclusion_proof(&source, 3, 3).is_err(),
        "index must be below the size"
    );
}

#[test]
fn consistency_proofs_verify_for_every_pair_of_sizes_and_nothing_else_does() {
    let leaves: Vec<Hash> = (0..MAX).map(leaf).collect();
    let roots: Vec<Hash> = (0..=MAX)
        .map(|n| naive_root(&leaves[..n as usize]))
        .collect();
    let source = Naive {
        leaves,
        cache: RefCell::default(),
    };
    for second in 0..=MAX {
        for first in 0..=second {
            let proof = consistency_proof(&source, first, second).expect("proof");
            let (r1, r2) = (&roots[first as usize], &roots[second as usize]);
            assert!(
                verify_consistency(first, second, r1, r2, &proof),
                "{first} to {second}"
            );
            if first == 0 || first == second {
                assert!(proof.is_empty());
                continue;
            }
            // Exactly the nodes needed: one fewer or one more is refused.
            assert!(!verify_consistency(
                first,
                second,
                r1,
                r2,
                &proof[..proof.len() - 1]
            ));
            let mut longer = proof.clone();
            longer.push([9; 32]);
            assert!(!verify_consistency(first, second, r1, r2, &longer));
            // A proof for another root, or another pair of sizes, is refused.
            assert!(!verify_consistency(
                first,
                second,
                r1,
                &roots[second as usize - 1],
                &proof
            ));
            assert!(!verify_consistency(
                first,
                second,
                &roots[first as usize - 1],
                r2,
                &proof
            ));
            let mut bad = proof.clone();
            bad[0] = hash_node(&bad[0], &bad[0]);
            assert!(!verify_consistency(first, second, r1, r2, &bad));
        }
    }
    assert!(consistency_proof(&source, 5, 4).is_err());
    assert!(
        !verify_consistency(0, 3, &[1; 32], &roots[3], &[]),
        "size 0 has the empty root"
    );
}

#[test]
fn completed_1024_leaf_nodes_are_the_roots_of_the_aligned_blocks() {
    let leaves: Vec<Hash> = (0..3000).map(leaf).collect();
    let mut frontier = Frontier::new();
    let mut nodes = Vec::new();
    for (i, hash) in leaves.iter().enumerate() {
        if let Some(done) = frontier.append_leaf(*hash) {
            assert_eq!(
                frontier.size(),
                (i as u64 + 1),
                "emitted at the append that completes it"
            );
            nodes.push(done);
        }
    }
    assert_eq!(nodes.len(), 2);
    for (k, node) in nodes.iter().enumerate() {
        assert_eq!(node.node_index, k as u64);
        assert_eq!(node.hash, naive_root(&leaves[1024 * k..1024 * (k + 1)]));
    }
}

#[test]
fn aligned_subtrees_splice_into_the_frontier_like_their_leaves() {
    let leaves: Vec<Hash> = (0..2060).map(leaf).collect();
    let mut whole = Frontier::new();
    for hash in &leaves {
        whole.append_leaf(*hash);
    }
    // 7 leaves, then the nodes of an expired range, then the rest: sizes 1, 8, 1024 and 1024
    // are aligned where they start.
    let mut spliced = Frontier::new();
    for hash in &leaves[..7] {
        spliced.append_leaf(*hash);
    }
    spliced.append_leaf(leaves[7]);
    let first_block = spliced.append_node(10, naive_root(&leaves[8..8 + 1024]));
    assert!(
        first_block.is_err(),
        "8 + 1024 does not start on a multiple of 1024"
    );

    let mut spliced = Frontier::new();
    for hash in &leaves[..8] {
        spliced.append_leaf(*hash);
    }
    spliced
        .append_node(3, naive_root(&leaves[8..16]))
        .expect("8 aligned at 8");
    spliced
        .append_node(4, naive_root(&leaves[16..32]))
        .expect("16 aligned at 16");
    for (start, level) in [(32, 5), (64, 6), (128, 7), (256, 8), (512, 9)] {
        spliced
            .append_node(level, naive_root(&leaves[start..start + (1 << level)]))
            .expect("aligned");
    }
    let done = spliced
        .append_node(10, naive_root(&leaves[1024..2048]))
        .expect("aligned")
        .expect("completes node 1");
    assert_eq!(done.node_index, 1);
    for hash in &leaves[2048..] {
        spliced.append_leaf(*hash);
    }
    assert_eq!(spliced.root(), whole.root());
    assert_eq!(spliced.size(), 2060);
    assert!(Frontier::new().append_node(64, [0; 32]).is_err());
}

// ── the fixture's published vectors ─────────────────────────────────────────

fn fixture_vectors() -> serde_json::Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../maos-eval/fixtures/evidence-core-v1/inputs/vectors/rfc6962.json");
    serde_json::from_slice(&std::fs::read(path).expect("fixture file")).expect("json")
}

fn hash_of(value: &serde_json::Value) -> Hash {
    let mut out = [0u8; 32];
    out.copy_from_slice(&hex::decode(value.as_str().expect("hex string")).expect("hex"));
    out
}

fn hashes_of(value: &serde_json::Value) -> Vec<Hash> {
    value
        .as_array()
        .expect("array")
        .iter()
        .map(hash_of)
        .collect()
}

#[test]
fn the_rfc6962_vectors_of_the_fixture_are_reproduced_and_the_negative_ones_refused() {
    let vectors = fixture_vectors();
    let leaf_data: Vec<Vec<u8>> = vectors["leaves_hex"]
        .as_array()
        .expect("leaves")
        .iter()
        .map(|v| hex::decode(v.as_str().expect("hex")).expect("hex"))
        .collect();
    let leaves: Vec<Hash> = leaf_data.iter().map(|d| hash_leaf_data(d)).collect();
    assert_eq!(leaves, hashes_of(&vectors["leaf_hashes"]));

    let mut roots = HashMap::new();
    for entry in vectors["roots"].as_array().expect("roots") {
        let size = entry["size"].as_u64().expect("size");
        let mut frontier = Frontier::new();
        for hash in &leaves[..size as usize] {
            frontier.append_leaf(*hash);
        }
        assert_eq!(
            frontier.root(),
            hash_of(&entry["root"]),
            "root of {size} leaves"
        );
        roots.insert(size, hash_of(&entry["root"]));
    }

    let source = Naive {
        leaves: leaves.clone(),
        cache: RefCell::default(),
    };
    for entry in vectors["inclusion"].as_array().expect("inclusion") {
        let (index, size) = (
            entry["index"].as_u64().expect("i"),
            entry["size"].as_u64().expect("n"),
        );
        let want = hashes_of(&entry["path"]);
        assert_eq!(inclusion_proof(&source, index, size).expect("proof"), want);
        assert!(verify_inclusion(
            index,
            size,
            &leaves[index as usize],
            &want,
            &roots[&size]
        ));
    }
    for entry in vectors["consistency"].as_array().expect("consistency") {
        let (first, second) = (
            entry["first"].as_u64().expect("m"),
            entry["second"].as_u64().expect("n"),
        );
        let want = hashes_of(&entry["proof"]);
        assert_eq!(
            consistency_proof(&source, first, second).expect("proof"),
            want
        );
        assert!(verify_consistency(
            first,
            second,
            &roots[&first],
            &roots[&second],
            &want
        ));
    }
    let negatives = vectors["negative"].as_array().expect("negative");
    assert!(!negatives.is_empty());
    for entry in negatives {
        assert_eq!(entry["valid"], false);
        let path = hashes_of(if entry["kind"] == "inclusion" {
            &entry["path"]
        } else {
            &entry["proof"]
        });
        let accepted = if entry["kind"] == "inclusion" {
            let (index, size) = (
                entry["index"].as_u64().expect("i"),
                entry["size"].as_u64().expect("n"),
            );
            verify_inclusion(index, size, &leaves[index as usize], &path, &roots[&size])
        } else {
            let (first, second) = (
                entry["first"].as_u64().expect("m"),
                entry["second"].as_u64().expect("n"),
            );
            verify_consistency(first, second, &roots[&first], &roots[&second], &path)
        };
        assert!(!accepted, "a negative vector was accepted: {entry}");
    }
}

// ── aligned decomposition ───────────────────────────────────────────────────

#[test]
fn the_aligned_decomposition_is_the_canonical_maximal_cover() {
    use maos_tlog::{aligned_decomposition, AlignedNode};
    let sizes = |a, b| {
        aligned_decomposition(a, b)
            .iter()
            .map(|n| (n.start, n.size))
            .collect::<Vec<_>>()
    };
    // The contract's example: size 3 inside an aligned 1,024 block.
    assert_eq!(sizes(0, 3), vec![(0, 2), (2, 1)]);
    assert_eq!(
        sizes(3, 1024),
        vec![
            (3, 1),
            (4, 4),
            (8, 8),
            (16, 16),
            (32, 32),
            (64, 64),
            (128, 128),
            (256, 256),
            (512, 512)
        ]
    );
    assert_eq!(sizes(0, 1024), vec![(0, 1024)]);
    assert_eq!(sizes(7, 7), vec![]);
    for a in 0..160u64 {
        for b in a..200u64 {
            let nodes = aligned_decomposition(a, b);
            let mut at = a;
            for AlignedNode { start, size } in &nodes {
                assert_eq!(*start, at, "contiguous");
                assert!(size.is_power_of_two() && start % size == 0, "aligned");
                at += size;
            }
            assert_eq!(at, b, "covers exactly [{a}, {b})");
            for pair in nodes.windows(2) {
                let mergeable =
                    pair[0].size == pair[1].size && pair[0].start % (2 * pair[0].size) == 0;
                assert!(!mergeable, "maximal: {pair:?} could be one node");
            }
        }
    }
}
