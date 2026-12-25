//! Story 36.3 — the byte forms of an evidence bundle against the contract's own check vectors and
//! the parsers of the verifier's grammar.

use std::io::Read;

use crate::bundle::{
    created_at, gap_record, index_signed_message, payload_json, pc_record, range_record,
    render_index, render_index_signature, salt_record, typed_json, ustar_header, ustar_padding,
    write_json_string, Index, IndexMember, UstarError, MAX_ARCHIVE_MEMBER_BYTES,
};
use crate::leaf::{ClearColumns, CommittedColumns, Gap, GapReason, RawRow};
use crate::receipt::hex;
use crate::value::Value;

const FRAME_ID: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 0xa, 0xb, 0xc, 0xd, 0xe, 0xf];
const SALT: [u8; 16] = [
    0xa0, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xab, 0xac, 0xad, 0xae, 0xaf,
];
const LEAF_HEX: &str = "ea8d37456a568f96df1b96e4e4322f7d5aa8cbd5850c9a53613242878ebc890e";
const PC_HEX: &str = "0800d6a51704c3236b4e5bffedb12282fe90c7635c4bfec6a5cbc654dc25d12f";

fn clear() -> ClearColumns<'static> {
    ClearColumns {
        frame_id: Value::Blob(&FRAME_ID),
        timestamp_ns: Value::Integer(1_700_000_000_000_000_000),
        spirit_pid: Value::Integer(7),
        boot_nonce: Value::Integer(42),
        kind: Value::Integer(3),
        origin: Value::Integer(1),
    }
}

fn committed(payload: &'static [u8]) -> CommittedColumns<'static> {
    CommittedColumns {
        from_spirit_id: Value::Text(b"alpha"),
        to_spirit_id: Value::Text(b""),
        capability_token: Value::Null,
        intent: Value::Text(b"delegate"),
        correlation_id: Value::Null,
        payload_redacted: Value::Blob(payload),
    }
}

fn leaf_of_vector() -> [u8; 32] {
    let row = RawRow::encode(101, &clear(), &committed(b"{\"k\":1}")).unwrap();
    row.leaf(&row.commitment(&SALT))
}

#[test]
fn the_salt_record_is_the_contract_check_line() {
    let leaf = leaf_of_vector();
    assert_eq!(hex(&leaf), LEAF_HEX);
    let mut line = Vec::new();
    salt_record(
        &mut line,
        1,
        101,
        &clear(),
        &committed(b"{\"k\":1}"),
        &leaf,
        &SALT,
    );
    let expected = format!(
        "{{\"t\":\"row\",\"index\":1,\"id\":101,\"frame_id\":{{\"hex\":\"000102030405060708090a0b0c0d0e0f\"}},\
\"timestamp_ns\":1700000000000000000,\"spirit_pid\":7,\"boot_nonce\":42,\"kind\":3,\"origin\":1,\
\"from_spirit_id\":\"alpha\",\"to_spirit_id\":\"\",\"capability_token\":null,\"intent\":\"delegate\",\
\"correlation_id\":null,\"payload\":\"eyJrIjoxfQ==\",\"leaf\":\"{LEAF_HEX}\",\
\"salt\":\"a0a1a2a3a4a5a6a7a8a9aaabacadaeaf\"}}\n"
    );
    assert_eq!(String::from_utf8(line).unwrap(), expected);
}

#[test]
fn the_pc_record_is_the_contract_check_line_and_ships_no_committed_column() {
    let leaf = leaf_of_vector();
    let mut pc = [0u8; 32];
    for (slot, pair) in pc.iter_mut().zip(PC_HEX.as_bytes().chunks(2)) {
        *slot = u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
    }
    let body = b"{\"redacted\":true}";
    let mut line = Vec::new();
    pc_record(&mut line, 1, 101, &clear(), &Value::Blob(body), &leaf, &pc);
    let expected = format!(
        "{{\"t\":\"row\",\"index\":1,\"id\":101,\"frame_id\":{{\"hex\":\"000102030405060708090a0b0c0d0e0f\"}},\
\"timestamp_ns\":1700000000000000000,\"spirit_pid\":7,\"boot_nonce\":42,\"kind\":3,\"origin\":1,\
\"payload\":\"eyJyZWRhY3RlZCI6dHJ1ZX0=\",\"leaf\":\"{LEAF_HEX}\",\"pc\":\"{PC_HEX}\"}}\n"
    );
    let text = String::from_utf8(line).unwrap();
    assert_eq!(text, expected);
    for column in [
        "from_spirit_id",
        "to_spirit_id",
        "capability_token",
        "intent",
        "salt",
    ] {
        assert!(!text.contains(column), "{column} on a pc record");
    }
}

#[test]
fn typed_values_take_their_one_form() {
    let render = |value: Value<'_>| {
        let mut out = Vec::new();
        typed_json(&mut out, &value);
        String::from_utf8(out).unwrap()
    };
    assert_eq!(render(Value::Null), "null");
    assert_eq!(render(Value::Integer(-7)), "-7");
    assert_eq!(
        render(Value::Real(1.0)),
        "{\"real_bits\":\"3ff0000000000000\"}"
    );
    assert_eq!(render(Value::Text("δelta".as_bytes())), "\"δelta\"");
    assert_eq!(
        render(Value::Text(&[0xff, 0xfe])),
        "{\"text_hex\":\"fffe\"}"
    );
    assert_eq!(render(Value::Blob(&[1, 2])), "{\"hex\":\"0102\"}");
    let mut payload = Vec::new();
    payload_json(&mut payload, &Value::Text(b"hi"));
    assert_eq!(
        String::from_utf8(payload).unwrap(),
        "{\"text_hex\":\"6869\"}"
    );
}

#[test]
fn strings_escape_only_the_quote_the_backslash_and_the_controls() {
    let mut out = Vec::new();
    write_json_string(&mut out, "a\"b\\c\n\r\t\u{8}\u{c}\u{1}/\u{7f}é");
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "\"a\\\"b\\\\c\\n\\r\\t\\b\\f\\u0001/\u{7f}é\""
    );
}

#[test]
fn gap_and_range_records_are_valid_json_in_the_contract_order() {
    let gap = Gap::new(0, 100, GapReason::ExpiredBeforeTree, [0u8; 32]).unwrap();
    let mut out = Vec::new();
    gap_record(&mut out, 0, &gap);
    let line = String::from_utf8(out).unwrap();
    assert_eq!(
        line,
        format!(
            "{{\"t\":\"gap\",\"index\":0,\"after_id\":0,\"last_id\":100,\"reason\":1,\"evidence\":\"{}\"}}\n",
            "0".repeat(64)
        )
    );
    let mut out = Vec::new();
    range_record(&mut out, 5, 3, 6, 8, &[(2, [1u8; 32]), (1, [2u8; 32])]);
    let value: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(value["count"], 3);
    assert_eq!(value["nodes"][0]["size"], 2);
    assert_eq!(value["nodes"][1]["hash"], "02".repeat(32));
    assert!(out.ends_with(b"]}\n"));
}

fn index<'a>(files: Vec<IndexMember>, notes: &'a [&'a str], root: &'a [u8; 32]) -> Index<'a> {
    Index {
        origin: "maos/tlog/v1/00112233445566778899aabbccddeeff",
        head_size: 14,
        head_root: root,
        head_signed_at_ns: 1_734_128_062_750_000_109,
        files,
        notes,
        leaf_count_at_backfill: 0,
        created_at: "2026-12-25T00:00:00Z",
        producer_version: "maos 0.0.0",
    }
}

#[test]
fn the_index_is_sorted_carries_the_marker_and_lists_each_note_unwitnessed() {
    let root = [9u8; 32];
    let member = |path: &str| IndexMember {
        path: path.to_owned(),
        sha256: [1u8; 32],
        bytes: 3,
    };
    let bytes = render_index(&index(
        vec![
            member("rows.jsonl"),
            member("checkpoint.note"),
            member("manifests/0000000001.manifest.json"),
        ],
        &["checkpoint.note"],
        &root,
    ));
    assert!(bytes.ends_with(b"}\n"));
    let text = String::from_utf8(bytes.clone()).unwrap();
    let order: Vec<usize> = [
        "\"schema\"",
        "\"origin\"",
        "\"head_size\"",
        "\"head_root\"",
        "\"head_signed_at_ns\"",
        "\"files\"",
        "\"checkpoint_required\":true",
        "\"witness\"",
        "\"backfill\"",
        "\"created_at\"",
        "\"producer_version\"",
    ]
    .iter()
    .map(|key| text.find(key).unwrap_or_else(|| panic!("{key} missing")))
    .collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let paths: Vec<&str> = value["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        [
            "checkpoint.note",
            "manifests/0000000001.manifest.json",
            "rows.jsonl"
        ]
    );
    assert_eq!(value["witness"][0]["status"], "not externally witnessed");
    assert_eq!(value["backfill"]["leaf_count_at_backfill"], 0);
    let message = index_signed_message(&bytes);
    assert_eq!(message.len(), 55);
    assert!(message.starts_with(b"maos.evidence-index.v1\n"));
    let sig = render_index_signature(&"ab".repeat(16), &[7u8; 64]);
    let value: serde_json::Value = serde_json::from_slice(&sig).unwrap();
    assert_eq!(value["key_id"], "ab".repeat(16));
    assert_eq!(value["signature"].as_str().unwrap().len(), 128);
}

#[test]
fn the_time_is_rfc_3339_to_the_second_across_a_leap_day_and_a_century_year() {
    assert_eq!(created_at(0), "1970-01-01T00:00:00Z");
    assert_eq!(created_at(1_798_156_800), "2026-12-25T00:00:00Z");
    assert_eq!(created_at(1_709_210_096), "2024-02-29T12:34:56Z");
    assert_eq!(created_at(951_868_801), "2000-03-01T00:00:01Z");
    assert_eq!(created_at(946_684_799), "1999-12-31T23:59:59Z");
    assert_eq!(created_at(-5).len(), 20);
}

#[test]
fn a_member_is_a_ustar_entry_in_the_form_the_export_writes() {
    let data = b"hello";
    let mut archive = Vec::new();
    archive.extend_from_slice(&ustar_header("manifests/0000000001.manifest.json", 5).unwrap());
    archive.extend_from_slice(data);
    archive.extend(std::iter::repeat_n(0u8, ustar_padding(5)));
    archive.extend(std::iter::repeat_n(0u8, 1024));
    assert_eq!(archive.len() % 512, 0);
    let mut reader = tar::Archive::new(archive.as_slice());
    let mut entries = reader.entries().unwrap();
    let mut entry = entries.next().unwrap().unwrap();
    assert_eq!(
        entry.path().unwrap().to_str().unwrap(),
        "manifests/0000000001.manifest.json"
    );
    assert_eq!(entry.header().mode().unwrap(), 0o644);
    assert_eq!(entry.header().mtime().unwrap(), 0);
    assert_eq!(entry.header().uid().unwrap(), 0);
    assert_eq!(entry.header().entry_type(), tar::EntryType::Regular);
    assert_eq!(entry.header().username().unwrap(), Some(""));
    let mut body = String::new();
    entry.read_to_string(&mut body).unwrap();
    assert_eq!(body, "hello");
    assert!(entries.next().is_none());
}

#[test]
fn a_member_above_eight_gib_minus_one_is_refused() {
    assert!(ustar_header("rows.jsonl", MAX_ARCHIVE_MEMBER_BYTES).is_ok());
    assert_eq!(
        ustar_header("rows.jsonl", MAX_ARCHIVE_MEMBER_BYTES + 1),
        Err(UstarError::TooLarge {
            bytes: MAX_ARCHIVE_MEMBER_BYTES + 1
        })
    );
    assert_eq!(
        ustar_header(&"x".repeat(101), 1),
        Err(UstarError::NameTooLong)
    );
    assert_eq!(MAX_ARCHIVE_MEMBER_BYTES, 8 * 1024 * 1024 * 1024 - 1);
}
