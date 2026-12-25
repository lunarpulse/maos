//! Leaf bytes and the payload commitment against `leaf_and_tree.check_vector` and the encoding
//! rules: REAL as its bit pattern, the commitment as 32 raw bytes (E36-REQ-32, -168, -202).

use maos_tlog::{
    hash_leaf_data, ClearColumns, CommittedColumns, Gap, GapReason, LeafError, RawRow, Value,
};
use sha2::{Digest, Sha256};

const FRAME_ID: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
const SALT: [u8; 16] = [
    0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xab, 0xac, 0xad, 0xae, 0xaf,
];

fn unhex(hex: &str) -> Vec<u8> {
    hex::decode(hex).expect("hex")
}

fn clear(frame_id: &[u8]) -> ClearColumns<'_> {
    ClearColumns {
        frame_id: Value::Blob(frame_id),
        timestamp_ns: Value::Integer(1_700_000_000_000_000_000),
        spirit_pid: Value::Integer(7),
        boot_nonce: Value::Integer(42),
        kind: Value::Integer(3),
        origin: Value::Integer(1),
    }
}

fn check_vector_committed() -> CommittedColumns<'static> {
    CommittedColumns {
        from_spirit_id: Value::Text(b"alpha"),
        to_spirit_id: Value::Text(b""),
        capability_token: Value::Null,
        intent: Value::Text(b"delegate"),
        correlation_id: Value::Null,
        payload_redacted: Value::Blob(&[0x7b, 0x22, 0x6b, 0x22, 0x3a, 0x31, 0x7d]),
    }
}

#[test]
fn the_contract_check_vector_is_reproduced_byte_for_byte() {
    let row = RawRow::encode(101, &clear(&FRAME_ID), &check_vector_committed()).expect("row");
    // The 95-byte preimage of the commitment, as the contract prints it: tag, zero byte, salt,
    // then six typed values.
    let preimage = unhex(
        "6d616f732e746c6f672e7061796c6f61642e763100a0a1a2a3a4a5a6a7a8a9aaabacadaeaf0300000000000000\
         05616c7068610300000000000000000003000000000000000864656c6567617465000400000000000000077b22\
         6b223a317d",
    );
    assert_eq!(preimage.len(), 95);
    let pc_hex = "0800d6a51704c3236b4e5bffedb12282fe90c7635c4bfec6a5cbc654dc25d12f";
    assert_eq!(hex::encode(Sha256::digest(&preimage)), pc_hex);
    let pc = row.commitment(&SALT);
    assert_eq!(hex::encode(pc), pc_hex);

    let row_v1_hex =
        "4d414f53524f57310000000000000065040000000000000010000102030405060708090a0b0c0d0e0f\
        0117979cfe362a000001000000000000000701000000000000002a010000000000000003010000000000000001\
        0800d6a51704c3236b4e5bffedb12282fe90c7635c4bfec6a5cbc654dc25d12f";
    let row_v1 = row.row_v1(&pc);
    assert_eq!(hex::encode(&row_v1), row_v1_hex);
    assert_eq!(row_v1.len(), 118, "8 + 8 + 25 + 5 x 9 + 32");
    let leaf_hex = "ea8d37456a568f96df1b96e4e4322f7d5aa8cbd5850c9a53613242878ebc890e";
    assert_eq!(hex::encode(row.leaf(&pc)), leaf_hex);
    assert_eq!(hex::encode(hash_leaf_data(&row_v1)), leaf_hex);
}

#[test]
fn the_commitment_is_32_raw_bytes_with_no_tag_and_no_length() {
    let row = RawRow::encode(101, &clear(&FRAME_ID), &check_vector_committed()).expect("row");
    let pc = row.commitment(&SALT);
    let row_v1 = row.row_v1(&pc);
    // A BLOB tag and a length would make the row 9 bytes longer and give every row another leaf.
    assert_eq!(&row_v1[row_v1.len() - 32..], &pc[..]);
    assert_eq!(row_v1.len(), 118);
    assert_ne!(
        row_v1[row_v1.len() - 33],
        0x04,
        "no BLOB tag before the commitment"
    );
}

#[test]
fn a_real_value_is_hashed_as_its_8_byte_big_endian_bit_pattern() {
    let mut clear_cols = clear(&FRAME_ID);
    clear_cols.timestamp_ns = Value::Real(1.5);
    let mut committed = check_vector_committed();
    committed.correlation_id = Value::Real(-0.0);
    let row = RawRow::encode(101, &clear_cols, &committed).expect("row");

    // The expected bytes are written out by hand from the contract: 0x02, then the bits.
    let mut want_commitment = Vec::new();
    want_commitment.extend_from_slice(b"maos.tlog.payload.v1");
    want_commitment.push(0);
    want_commitment.extend_from_slice(&SALT);
    want_commitment.extend_from_slice(&unhex("030000000000000005616c706861"));
    want_commitment.extend_from_slice(&unhex("030000000000000000"));
    want_commitment.push(0x00);
    want_commitment.extend_from_slice(&unhex("03000000000000000864656c6567617465"));
    want_commitment.extend_from_slice(&unhex("028000000000000000"));
    want_commitment.extend_from_slice(&unhex("0400000000000000077b226b223a317d"));
    let pc = row.commitment(&SALT);
    assert_eq!(pc[..], Sha256::digest(&want_commitment)[..]);

    let row_v1 = row.row_v1(&pc);
    // frame_id (25 bytes) then the REAL timestamp: 0x02 and 0x3FF8000000000000.
    assert_eq!(
        hex::encode(&row_v1[16 + 25..16 + 25 + 9]),
        "023ff8000000000000"
    );
    assert_eq!(
        row_v1.len(),
        118,
        "a REAL takes the same 9 bytes an INTEGER does"
    );
}

#[test]
fn the_storage_class_the_database_holds_decides_the_bytes() {
    let leaf_with = |timestamp: Value<'_>, intent: Value<'_>| {
        let mut c = clear(&FRAME_ID);
        c.timestamp_ns = timestamp;
        let mut m = check_vector_committed();
        m.intent = intent;
        let row = RawRow::encode(1, &c, &m).expect("row");
        let pc = row.commitment(&SALT);
        (pc, row.leaf(&pc))
    };
    let base = leaf_with(Value::Integer(1), Value::Text(b"1"));
    assert_ne!(
        base,
        leaf_with(Value::Real(1.0), Value::Text(b"1")),
        "REAL 1.0 is not INTEGER 1"
    );
    assert_ne!(
        base,
        leaf_with(Value::Text(b"1"), Value::Text(b"1")),
        "TEXT is not INTEGER"
    );
    assert_ne!(
        base.0,
        leaf_with(Value::Integer(1), Value::Integer(1)).0,
        "INTEGER is not TEXT"
    );
    assert_ne!(
        base.0,
        leaf_with(Value::Integer(1), Value::Blob(b"1")).0,
        "BLOB is not TEXT"
    );
    // TEXT is raw bytes: SQLite does not promise UTF-8 and the leaf does not repair it.
    let (pc, _) = leaf_with(Value::Integer(1), Value::Text(&[0xff, 0xfe]));
    assert_ne!(pc, base.0);
}

#[test]
fn a_row_that_cannot_be_a_leaf_is_refused() {
    let committed = check_vector_committed();
    let mut wrong_class = clear(&FRAME_ID);
    wrong_class.frame_id = Value::Text(&FRAME_ID);
    assert_eq!(
        RawRow::encode(1, &wrong_class, &committed),
        Err(LeafError::FrameId)
    );
    assert_eq!(
        RawRow::encode(1, &clear(&FRAME_ID[..15]), &committed),
        Err(LeafError::FrameId)
    );
    assert_eq!(
        RawRow::encode(-1, &clear(&FRAME_ID), &committed),
        Err(LeafError::InsertionId(-1))
    );
}

#[test]
fn the_gap_leaf_of_the_contract_is_reproduced() {
    let gap = Gap::new(0, 100, GapReason::ExpiredBeforeTree, [0; 32]).expect("gap");
    assert_eq!(gap.leaf_data().len(), 57);
    assert_eq!(
        hex::encode(gap.leaf()),
        "bcb8df70623ff66500d0f8f49c5f3816d1a6445d73797ac0e3535cbe86688d69"
    );
    let unexplained = Gap::new(2, 4, GapReason::Unexplained, [0; 32]).expect("gap");
    assert_eq!(unexplained.leaf_data()[24], 2);
    assert!(Gap::new(5, 5, GapReason::Unexplained, [0; 32]).is_err());
    assert!(Gap::new(-1, 5, GapReason::Unexplained, [0; 32]).is_err());
}
