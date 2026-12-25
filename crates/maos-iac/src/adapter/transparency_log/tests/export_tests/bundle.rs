//! What an export writes: the members, the head over every row committed at its start, the three
//! container forms, the private artifacts, and the rows of an erased payload.

use super::super::scrub_tests::{CORRELATION, FROM, INTENT, PAYLOAD, PRINCIPAL, TO, TOKEN};
use super::*;
use std::cell::Cell;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;

fn sha256_hex(bytes: &[u8]) -> String {
    maos_tlog::receipt::hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777
}

#[test]
fn an_export_covers_every_row_committed_at_its_start_and_writes_the_contracts_members() {
    let ex = Ex::new();
    ex.put(1..=5);
    ex.fx.rotate(3);
    ex.start();
    ex.settle();
    assert_eq!(ex.fx.state().signed_size, Some(5));
    // Two rows committed after the last head and never leafed: the export must sign over them.
    ex.put(6..=7);
    assert_eq!(ex.fx.state().leaf_count, 5);

    let outcome = ex.export("bundle").expect("export");
    assert_eq!(
        outcome.head_size, 7,
        "the head is signed over every row committed when the export started"
    );
    assert_eq!(outcome.attempts, 1);
    let bundle = ex.bundle("bundle");
    assert_eq!(
        bundle.names(),
        [
            "checkpoint.note",
            "evidence.json",
            "evidence.json.sig",
            "manifests/0000000001.manifest.json",
            "receipts.jsonl",
            "rows.jsonl",
        ]
    );

    let index = bundle.index();
    assert_eq!(index["schema"], "maos.evidence-bundle.v1");
    assert_eq!(index["head_size"], 7);
    assert_eq!(index["checkpoint_required"], true);
    assert_eq!(index["backfill"]["leaf_count_at_backfill"], 5);
    assert_eq!(
        index["witness"],
        serde_json::json!([{"note": "checkpoint.note", "status": "not externally witnessed"}])
    );
    let listed: Vec<&str> = index["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|f| f["path"].as_str().expect("path"))
        .collect();
    assert_eq!(
        listed,
        [
            "checkpoint.note",
            "manifests/0000000001.manifest.json",
            "receipts.jsonl",
            "rows.jsonl"
        ],
        "the envelope files are outside the inventory, each other member is listed once, sorted"
    );
    for file in index["files"].as_array().expect("files") {
        let path = file["path"].as_str().expect("path");
        let bytes = bundle.bytes(path);
        assert_eq!(file["sha256"], sha256_hex(&bytes), "{path}");
        assert_eq!(file["bytes"], bytes.len() as u64, "{path}");
    }
    let signature: serde_json::Value =
        serde_json::from_slice(&bundle.bytes("evidence.json.sig")).expect("signature json");
    assert_eq!(signature["key_id"].as_str().map(str::len), Some(32));
    assert_eq!(signature["signature"].as_str().map(str::len), Some(128));
    assert!(bundle.text("evidence.json").ends_with("}\n"));
    assert!(bundle.text("checkpoint.note").starts_with("maos/tlog/v1/"));
    assert!(bundle.text("checkpoint.note").contains("\n7\n"));

    let rows = bundle.rows();
    assert_eq!(rows.len(), 7);
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(row["t"], "row");
        assert_eq!(row["index"], i as u64);
        assert_eq!(row["id"], i as u64 + 1);
        assert_eq!(
            row["salt"].as_str().map(str::len),
            Some(32),
            "a live row has its salt"
        );
    }
    let receipts = bundle.text("receipts.jsonl");
    assert_eq!(receipts.lines().count(), 1);
    assert!(receipts.starts_with("{\"type\":\"backfill\""));
    // The exporter changed nothing: the head it forced is the store's head.
    assert_eq!(ex.fx.state().signed_size, Some(7));
}

#[test]
fn a_bundle_directory_is_private_and_a_partial_one_is_private_and_never_public() {
    let ex = Ex::new();
    ex.put(1..=3);
    ex.start();
    ex.settle();
    let seen = Cell::new(0u32);
    let out = ex.out.clone();
    let observe = |stage: ExportStage, _attempt: u32| {
        let partial = out.join("bundle.partial");
        match stage {
            ExportStage::PartialWritten => {
                assert!(
                    !out.join("bundle").exists(),
                    "nothing is public before the rename"
                );
                assert_eq!(mode(&partial), 0o700, "the partial directory is private");
                assert_eq!(mode(&partial.join("rows.jsonl")), 0o600);
                assert_eq!(mode(&partial.join("evidence.json")), 0o600);
                seen.set(seen.get() + 1);
            }
            ExportStage::BeforeSharedLock | ExportStage::AfterSharedLock => {
                assert!(!out.join("bundle").exists());
                assert!(partial.exists());
                seen.set(seen.get() + 1);
            }
            ExportStage::Published => {
                assert!(out.join("bundle").is_dir());
                assert!(!partial.exists(), "the rename consumed the partial");
                seen.set(seen.get() + 1);
            }
            _ => {}
        }
    };
    ex.export_opts(
        "bundle",
        Opts {
            observer: Some(&observe),
            ..Opts::default()
        },
    )
    .expect("export");
    assert_eq!(
        seen.get(),
        4,
        "every stage between the write and the rename was observed"
    );
    assert_eq!(mode(&ex.out.join("bundle")), 0o700);
}

/// The members of a tar written by the export, in file order.
fn read_tar(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut members = Vec::new();
    let mut at = 0usize;
    while at + 512 <= bytes.len() {
        let header = &bytes[at..at + 512];
        if header.iter().all(|b| *b == 0) {
            break;
        }
        let name_end = header[..100].iter().position(|b| *b == 0).unwrap_or(100);
        let name = String::from_utf8(header[..name_end].to_vec()).expect("name");
        let size = usize::from_str_radix(
            std::str::from_utf8(&header[124..135]).expect("size digits"),
            8,
        )
        .expect("octal size");
        assert_eq!(header[156], b'0', "{name} is a regular file");
        assert_eq!(&header[257..263], b"ustar\0", "{name} is ustar");
        assert_eq!(&header[100..107], b"0000644", "{name} mode");
        assert_eq!(&header[136..147], b"00000000000", "{name} mtime is 0");
        assert!(
            header[265..329].iter().all(|b| *b == 0),
            "{name} has no user or group name"
        );
        members.push((name, bytes[at + 512..at + 512 + size].to_vec()));
        at += 512 + size.div_ceil(512) * 512;
    }
    assert!(bytes.len() - at >= 1024, "two zero blocks end the archive");
    assert!(bytes[at..].iter().all(|b| *b == 0));
    members
}

#[test]
fn a_tar_and_a_tar_gz_carry_the_directory_forms_members_in_the_contracts_order() {
    let ex = Ex::new();
    ex.put(1..=4);
    ex.fx.rotate(2);
    ex.start();
    ex.settle();
    ex.export("dir").expect("directory");
    ex.export("b.tar").expect("tar");
    ex.export("b.tar.gz").expect("tar.gz");
    let dir = ex.bundle("dir");

    let tar = std::fs::read(ex.out.join("b.tar")).expect("tar");
    let members = read_tar(&tar);
    let names: Vec<&str> = members.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "evidence.json",
            "evidence.json.sig",
            "checkpoint.note",
            "manifests/0000000001.manifest.json",
            "receipts.jsonl",
            "rows.jsonl"
        ],
        "the index, its signature, then the inventory by path"
    );
    for (name, bytes) in &members {
        if !name.starts_with("evidence.json") {
            assert_eq!(
                bytes,
                &dir.bytes(name),
                "{name} equals the directory form's member"
            );
        }
    }
    // The tar's index lists the members it carries, by digest.
    let index: serde_json::Value = serde_json::from_slice(&members[0].1).expect("index");
    for file in index["files"].as_array().expect("files") {
        let path = file["path"].as_str().expect("path");
        let member = members
            .iter()
            .find(|(n, _)| n == path)
            .expect("listed member");
        assert_eq!(file["sha256"], sha256_hex(&member.1), "{path}");
    }

    let gz = std::fs::read(ex.out.join("b.tar.gz")).expect("tar.gz");
    assert_eq!(&gz[..2], &[0x1f, 0x8b], "gzip magic");
    assert_eq!(gz[3], 0, "no file name in the header");
    assert_eq!(&gz[4..8], &[0, 0, 0, 0], "mtime 0");
    let mut unzipped = Vec::new();
    flate2::read::MultiGzDecoder::new(gz.as_slice())
        .read_to_end(&mut unzipped)
        .expect("gunzip");
    let isize = u32::from_le_bytes(gz[gz.len() - 4..].try_into().expect("4 bytes"));
    assert_eq!(
        isize,
        unzipped.len() as u32,
        "one member, the trailer states its size"
    );
    let inner = read_tar(&unzipped);
    assert_eq!(
        inner.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
        names,
        "a tar.gz is that tar"
    );
    assert_eq!(mode(&ex.out.join("b.tar")), 0o600);
}

#[test]
fn a_row_with_a_shred_entry_ships_a_pc_record_and_never_its_committed_columns() {
    let ex = Ex::new();
    let full = Row::sentinel(1);
    // Kind 29 is scrubbed dimensionally: its five columns stay in the database.
    let dimensional = Row::sentinel(2).kind(29).payload(&format!(
        r#"{{"principal_id":"{PRINCIPAL}","provider":"p","model":"m"}}"#
    ));
    let kept = Row::sentinel(3).payload("a payload that names nobody");
    for row in [&full, &dimensional, &kept] {
        ex.fx.put(row);
    }
    ex.start();
    ex.settle();
    let mut sweep = ErasureSweep::new(vec![PRINCIPAL.to_owned()], None);
    ex.fx.log.sweep_erasure(&mut sweep).expect("sweep");
    // The precondition that makes the test mean something: the database still holds the five
    // columns of the dimensionally scrubbed row.
    assert_eq!(
        ex.fx.stored(&dimensional.frame_id).from,
        format!("{FROM}-2")
    );
    assert_eq!(ex.fx.count("SELECT count(*) FROM tlog_shred"), 2);

    ex.export("bundle").expect("export");
    let bundle = ex.bundle("bundle");
    let everything = bundle.everything();
    for n in [1u8, 2] {
        for sentinel in [
            format!("{FROM}-{n}"),
            format!("{TO}-{n}"),
            format!("{INTENT}.{n}"),
            format!("{CORRELATION}-{n}"),
            maos_tlog::receipt::hex(&[TOKEN, &[n]].concat()),
            format!("{PAYLOAD}-{n}"),
            PRINCIPAL.to_owned(),
        ] {
            assert!(
                !contains(&everything, &sentinel),
                "`{sentinel}` of the erased row {n} is in the bundle"
            );
        }
    }
    let rows = bundle.rows();
    for id in [1u64, 2] {
        let row = rows.iter().find(|r| r["id"] == id).expect("row");
        assert!(
            row.get("pc").is_some() && row.get("salt").is_none(),
            "row {id}"
        );
        for column in [
            "from_spirit_id",
            "to_spirit_id",
            "capability_token",
            "intent",
            "correlation_id",
        ] {
            assert!(row.get(column).is_none(), "row {id} ships {column}");
        }
    }
    let kept_row = rows.iter().find(|r| r["id"] == 3).expect("row 3");
    assert_eq!(kept_row["from_spirit_id"], format!("{FROM}-3"));
    assert!(kept_row.get("salt").is_some());
    // The scrub receipts of both rows ship, by id.
    let receipts = bundle.text("receipts.jsonl");
    assert_eq!(
        receipts
            .lines()
            .filter(|l| l.contains("\"type\":\"scrub\""))
            .count(),
        2
    );
}

#[test]
fn an_export_never_changes_a_leaf_a_receipt_or_a_row() {
    let ex = Ex::new();
    ex.put(1..=3);
    ex.start();
    ex.settle();
    scrub_row(&ex, &Row::sentinel(2));
    let before = (
        ex.fx.live_dump(),
        ex.fx.count("SELECT count(*) FROM tlog_receipt"),
        ex.fx.count("SELECT count(*) FROM tlog_salt"),
    );
    ex.export("bundle").expect("export");
    let after = (
        ex.fx.live_dump(),
        ex.fx.count("SELECT count(*) FROM tlog_receipt"),
        ex.fx.count("SELECT count(*) FROM tlog_salt"),
    );
    // The forced checkpoint may leaf the marker row the scrub appended and sign a head; it adds
    // no receipt and rewrites no row.
    assert_eq!(before.0, after.0[..before.0.len()].to_vec());
    assert_eq!(before.1, after.1, "no receipt is added");
    assert!(
        after.2 >= before.2,
        "salts are only added, for rows the head now covers"
    );
}
