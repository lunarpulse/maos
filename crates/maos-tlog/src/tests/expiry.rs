use crate::expiry::{
    decode_nodes, decode_tiles, encode_nodes, encode_tiles, nodes_sha256, ExpiryReceipt, RangeNode,
    RangeTree,
};
use crate::receipt::hex;
use crate::tree::{hash_leaf_data, hash_node, Hash};

fn hash(text: &str) -> Hash {
    let mut out = [0u8; 32];
    for (slot, pair) in out.iter_mut().zip(text.as_bytes().chunks(2)) {
        *slot = u8::from_str_radix(std::str::from_utf8(pair).expect("ascii"), 16).expect("hex");
    }
    out
}

/// The expiry receipt of the golden fixture's `pass_with_scrub_and_rotation_exit_0`: the contract's
/// fields in the contract's order, and the digest of the nodes of its range record.
#[test]
fn the_receipt_text_and_the_nodes_digest_are_the_contracts() {
    let nodes = [
        RangeNode {
            start: 1,
            size: 1,
            hash: hash("3acf22880cecde22ac02bf8efc86d49d5958efce2c274a031b1749f1f1ec5f75"),
        },
        RangeNode {
            start: 2,
            size: 2,
            hash: hash("e5f034228b6cd986e44cbe5c578f67bd81d4bda5060ec9f3a19feb2e0519bcc6"),
        },
        RangeNode {
            start: 4,
            size: 4,
            hash: hash("896df88890210723fe83305ca9e2414b95fc1d75fca70de129128e6260f3afa4"),
        },
    ];
    let nodes_digest = nodes_sha256(&nodes);
    assert_eq!(
        hex(&nodes_digest),
        "dcbe1cef9ba20363ac11ee88e861e7948c92fb492f1807ccb82e7dbbeaa4b5da"
    );
    let log_id = [
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff,
    ];
    let manifest = hash("a922379c6dfc39aad566a5c38b7d819fe6b7fd313fb1168fc7d4a351f534df3d");
    let body = ExpiryReceipt {
        log_id: &log_id,
        seq: 1,
        after_id: 1,
        first_id: 2,
        last_id: 8,
        row_count: 7,
        leaf_index: 1,
        leaf_count: 7,
        manifest_sha256: &manifest,
        nodes_sha256: &nodes_digest,
        keep_days: 365,
        now_ns: 1_734_128_002_000_000_352,
        signed_at_size: 8,
    }
    .body();
    assert_eq!(
        body,
        "maos.receipt.expiry.v1\nlog_id=00112233445566778899aabbccddeeff\nseq=1\nafter_id=1\n\
         first_id=2\nlast_id=8\nrow_count=7\nleaf_index=1\nleaf_count=7\n\
         manifest_sha256=a922379c6dfc39aad566a5c38b7d819fe6b7fd313fb1168fc7d4a351f534df3d\n\
         nodes_sha256=dcbe1cef9ba20363ac11ee88e861e7948c92fb492f1807ccb82e7dbbeaa4b5da\n\
         keep_days=365\nnow_ns=1734128002000000352\nsigned_at_size=8\n"
    );
}

fn leaves(start: u64, count: u64) -> Vec<Hash> {
    (start..start + count)
        .map(|i| hash_leaf_data(&i.to_be_bytes()))
        .collect()
}

#[test]
fn a_range_keeps_its_maximal_aligned_nodes_and_exact_tiles_around_a_retained_size() {
    let tree = RangeTree::new(1, leaves(1, 7));
    let shape: Vec<_> = tree.nodes().iter().map(|n| (n.start, n.size)).collect();
    assert_eq!(shape, vec![(1, 1), (2, 2), (4, 4)]);
    // The node over [2,4) is the node of its two leaves.
    let leaf = leaves(1, 7);
    assert_eq!(tree.nodes()[1].hash, hash_node(&leaf[1], &leaf[2]));
    let tiles: Vec<_> = tree.tiles(5).iter().map(|n| (n.start, n.size)).collect();
    assert_eq!(tiles, vec![(1, 1), (2, 2), (4, 1), (5, 1), (6, 2)]);
    // A tile that spans several leaves hashes the same leaves as the node it belongs to.
    assert_eq!(tree.tiles(5)[1].hash, tree.nodes()[1].hash);
}

#[test]
fn the_stored_forms_round_trip_and_a_torn_blob_is_refused() {
    let tree = RangeTree::new(0, leaves(0, 64));
    let nodes = tree.nodes();
    assert_eq!(decode_nodes(&encode_nodes(&nodes)).expect("nodes"), nodes);
    let tiles = vec![(3, tree.tiles(3)), (40, tree.tiles(40))];
    let blob = encode_tiles(&tiles);
    assert_eq!(decode_tiles(&blob).expect("tiles"), tiles);
    assert!(decode_tiles(&blob[..blob.len() - 1]).is_err());
    assert!(decode_nodes(&encode_nodes(&nodes)[1..]).is_err());
}
