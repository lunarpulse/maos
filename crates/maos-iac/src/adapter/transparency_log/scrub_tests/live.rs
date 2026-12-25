//! The live scrub: one transaction that shreds, receipts, rewrites and marks.

use super::*;
use ring::signature::{UnparsedPublicKey, ED25519};

fn id_of(fx: &Fx, frame: &[u8; 16]) -> i64 {
    fx.reader()
        .query_row(
            "SELECT rowid FROM transparency_log WHERE frame_id = ?1",
            [frame.as_slice()],
            |r| r.get(0),
        )
        .expect("rowid")
}

fn salt_of(fx: &Fx, id: i64) -> Option<[u8; 16]> {
    fx.reader()
        .query_row(
            "SELECT salt FROM tlog_salt WHERE insertion_id = ?1",
            [id],
            |r| r.get::<_, Vec<u8>>(0),
        )
        .ok()
        .map(|s| s.try_into().expect("16 bytes"))
}

fn shred_of(fx: &Fx, id: i64) -> Option<Vec<u8>> {
    fx.reader()
        .query_row(
            "SELECT payload_commitment FROM tlog_shred WHERE insertion_id = ?1",
            [id],
            |r| r.get(0),
        )
        .ok()
}

fn raw_of(fx: &Fx, id: i64) -> RawRow {
    fx.all_rows()
        .into_iter()
        .find(|r| r.insertion_id() == id)
        .expect("row")
}

/// The constants a full-body scrub writes.
pub(super) fn assert_scrubbed(stored: &Stored) {
    assert_eq!(stored.from, "");
    assert_eq!(stored.to, "");
    assert_eq!(stored.token, None);
    assert_eq!(stored.correlation, None);
    assert_eq!(stored.intent, "frame.scrubbed");
    assert!(
        TransparencyLogAdapter::is_kernel_tombstone(&stored.payload),
        "{:?}",
        String::from_utf8_lossy(&stored.payload)
    );
}

#[test]
fn a_live_scrub_signs_in_its_transaction_and_leaves_the_tree_alone() {
    let fx = Fx::active();
    let rows: Vec<Row> = (1..=3).map(Row::sentinel).collect();
    for row in &rows {
        fx.put(row);
    }
    fx.cycle();
    let before = fx.state();
    assert_eq!((before.leaf_count, before.signed_size), (3, Some(3)));
    let root = before.signed_root.expect("signed root");
    let id = id_of(&fx, &rows[1].frame_id);
    let expected_pc = raw_of(&fx, id).commitment(&salt_of(&fx, id).expect("salt"));

    // At the moment the receipt is signed a second connection still sees the old row: the receipt
    // is signed in the scrub's own transaction, before it commits.
    let seen = Arc::new(AtomicBool::new(false));
    {
        let (db, seen) = (fx.db.clone(), seen.clone());
        *fx.signer.probe.lock().unwrap() = Some(Box::new(move || {
            let conn = open_log_connection(&db, LogRole::ReadOnly).unwrap();
            let one = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
            assert_eq!(
                one("SELECT count(*) FROM tlog_shred"),
                0,
                "the commitment is not committed yet"
            );
            assert_eq!(
                one("SELECT count(*) FROM tlog_salt WHERE insertion_id = 2"),
                1
            );
            assert_eq!(
                one(&format!(
                    "SELECT count(*) FROM transparency_log WHERE intent LIKE '{INTENT}.2'"
                )),
                1,
                "the row is not rewritten yet"
            );
            seen.store(true, Ordering::SeqCst);
        }));
    }
    scrub(&fx, &rows[1].frame_id, 3);
    assert!(
        seen.load(Ordering::SeqCst),
        "the signer was asked inside the transaction"
    );

    // The shred row, the shredded salt, the epoch and the rewritten row.
    assert_eq!(shred_of(&fx, id), Some(expected_pc.to_vec()));
    assert_eq!(fx.count("SELECT count(*) FROM tlog_shred"), 1);
    assert_eq!(salt_of(&fx, id), None);
    assert!(
        salt_of(&fx, 1).is_some() && salt_of(&fx, 3).is_some(),
        "other salts stay"
    );
    assert_eq!(fx.state().mutation_epoch, before.mutation_epoch + 1);
    let stored = fx.stored(&rows[1].frame_id);
    assert_scrubbed(&stored);
    assert_eq!(
        fx.stored(&rows[0].frame_id).from,
        format!("{FROM}-1"),
        "another row is untouched"
    );

    // The receipt binds the row, the commitment and the replacement.
    let receipts = fx.receipts(id);
    assert_eq!(receipts.len(), 1);
    let (line, fields) = &receipts[0];
    assert_eq!(fields["log_id"], maos_tlog::receipt::hex(&LOG_ID));
    assert_eq!(fields["insertion_id"], "2");
    assert_eq!(
        fields["frame_id"],
        maos_tlog::receipt::hex(&rows[1].frame_id)
    );
    assert_eq!(fields["scrub_seq"], "1");
    assert_eq!(fields["pc"], maos_tlog::receipt::hex(&expected_pc));
    assert_eq!(fields["replacement_sha256"], sha256_hex(&stored.payload));
    assert_eq!(fields["prev_replacement_sha256"], "none");
    assert_eq!(fields["signed_at_size"], "3");
    let json: serde_json::Value = serde_json::from_str(line).expect("a JSON line");
    let body = maos_tlog::receipt::body_of_line(line).expect("body");
    let signature: Vec<u8> = (0..128)
        .step_by(2)
        .map(|i| u8::from_str_radix(&json["signature"].as_str().unwrap()[i..i + 2], 16).unwrap())
        .collect();
    UnparsedPublicKey::new(&ED25519, fx.signer.public())
        .verify(body.as_bytes(), &signature)
        .expect("the receipt verifies under the evidence key");
    assert_eq!(
        json["key_id"],
        maos_tlog::receipt::key_id(&fx.signer.public())
    );

    // The marker, and the tree: no leaf and no signed head changed.
    assert_eq!(
        fx.count("SELECT count(*) FROM transparency_log WHERE intent = 'frame.redacted'"),
        1
    );
    let after = fx.state();
    assert_eq!(
        (after.leaf_count, after.signed_size, after.signed_root),
        (3, Some(3), Some(root))
    );
    assert_eq!(
        fx.recomputed_root(),
        root,
        "the root recomputed from the rows is the signed one"
    );
}

#[test]
fn receipts_of_one_row_chain_and_the_commitment_is_recorded_once() {
    let fx = Fx::active();
    let first = Row::sentinel(1);
    fx.put(&first);
    fx.cycle();
    let expected_pc = raw_of(&fx, 1).commitment(&salt_of(&fx, 1).expect("salt"));
    scrub(&fx, &first.frame_id, 3);
    scrub(&fx, &first.frame_id, 3);
    let receipts = fx.receipts(1);
    assert_eq!(receipts.len(), 2);
    assert_eq!(receipts[0].1["scrub_seq"], "1");
    assert_eq!(receipts[1].1["scrub_seq"], "2");
    assert_eq!(receipts[0].1["prev_replacement_sha256"], "none");
    assert_eq!(
        receipts[1].1["prev_replacement_sha256"],
        receipts[0].1["replacement_sha256"]
    );
    for (_, fields) in &receipts {
        assert_eq!(
            fields["pc"],
            maos_tlog::receipt::hex(&expected_pc),
            "restated by every receipt"
        );
    }
    assert_eq!(
        fx.count("SELECT count(*) FROM tlog_shred"),
        1,
        "recorded once"
    );
    assert_scrubbed(&fx.stored(&first.frame_id));
}

#[test]
fn a_row_scrubbed_before_it_was_leafed_may_gain_a_commitment_later_and_never_lose_it() {
    let fx = Fx::active();
    fx.put(&Row::sentinel(1));
    fx.cycle();
    let late = Row::sentinel(2);
    fx.put(&late);
    // Not leafed yet: no salt and no commitment, so the receipt says `none`.
    scrub(&fx, &late.frame_id, 3);
    assert_eq!(fx.count("SELECT count(*) FROM tlog_shred"), 0);
    assert_eq!(fx.count("SELECT count(*) FROM tlog_unreceipted"), 0);
    let receipts = fx.receipts(2);
    assert_eq!(
        (
            receipts[0].1["pc"].as_str(),
            receipts[0].1["scrub_seq"].as_str()
        ),
        ("none", "1")
    );
    // The cycle leafs the row as the scrub left it, with a fresh salt.
    fx.cycle();
    let head = fx.state();
    assert_eq!(
        head.leaf_count, 3,
        "two rows and the marker of the first scrub"
    );
    assert_eq!(fx.recomputed_root(), head.signed_root.expect("head"));
    let expected_pc = raw_of(&fx, 2).commitment(&salt_of(&fx, 2).expect("fresh salt"));
    scrub(&fx, &late.frame_id, 3);
    scrub(&fx, &late.frame_id, 3);
    let receipts = fx.receipts(2);
    let pcs: Vec<&str> = receipts.iter().map(|(_, f)| f["pc"].as_str()).collect();
    assert_eq!(
        pcs,
        [
            "none",
            &maos_tlog::receipt::hex(&expected_pc),
            &maos_tlog::receipt::hex(&expected_pc)
        ],
        "none, then the commitment, restated; never the reverse"
    );
    assert_eq!(fx.count("SELECT count(*) FROM tlog_shred"), 1);
    assert_eq!(
        fx.recomputed_root(),
        head.signed_root.expect("head"),
        "no leaf moved"
    );
}

#[test]
fn a_scrub_between_the_window_read_and_the_install_discards_the_window() {
    let fx = Fx::active();
    let rows: Vec<Row> = (1..=3).map(Row::sentinel).collect();
    for row in &rows[..2] {
        fx.put(row);
    }
    fx.cycle();
    fx.put(&rows[2]);
    let (leafed, unleafed) = (rows[1].frame_id, rows[2].frame_id);
    let fired = Arc::new(AtomicBool::new(false));
    let report = {
        let fired = fired.clone();
        fx.cycle_with(move |fx| {
            if !fired.swap(true, Ordering::SeqCst) {
                // Between read_window and the install transaction: the unleafed row, then a leafed one.
                scrub(fx, &unleafed, 3);
                scrub(fx, &leafed, 3);
            }
        })
    };
    assert!(
        report.discarded >= 1,
        "the window read before the scrubs is discarded"
    );
    // The unleafed row was leafed as the scrub left it, with a fresh salt and no commitment.
    let unleafed_id = 3;
    assert!(salt_of(&fx, unleafed_id).is_some());
    assert_eq!(shred_of(&fx, unleafed_id), None);
    assert_eq!(fx.receipts(unleafed_id)[0].1["pc"], "none");
    assert_scrubbed(&fx.stored(&unleafed));
    // The leafed row kept its leaf and carries a commitment receipt.
    assert_ne!(fx.receipts(2)[0].1["pc"], "none");
    assert!(fx.state().leaf_count >= 3);
    assert_eq!(fx.recomputed_root(), fx.state().signed_root.expect("head"));
}

#[test]
fn without_an_evidence_key_a_live_scrub_proceeds_and_is_listed_as_unreceipted() {
    for keyless in [true, false] {
        let fx = Fx::keyless_active();
        if !keyless {
            // The key is installed and then removed: the same as never having had it.
            fx.log
                .install_evidence_signer(fx.signer.clone())
                .expect("signer");
            fx.signer.available.store(false, Ordering::SeqCst);
        }
        let row = Row::sentinel(1);
        fx.put(&row);
        fx.put(&Row::sentinel(2));
        fx.cycle();
        let epoch = fx.state().mutation_epoch;
        let mut sweep = ErasureSweep::new(vec![PRINCIPAL.to_owned()], None);
        fx.log.sweep_erasure(&mut sweep).expect("sweep");
        assert_eq!(
            sweep.scrub_unreceipted.len(),
            2,
            "the erasure report names both rows"
        );
        assert_eq!(
            fx.count("SELECT count(*) FROM tlog_receipt"),
            0,
            "no receipt exists"
        );
        assert_eq!(fx.count("SELECT count(*) FROM tlog_unreceipted"), 2);
        assert_eq!(
            fx.count("SELECT count(*) FROM tlog_shred"),
            2,
            "the commitment is still recorded"
        );
        assert_eq!(
            fx.count("SELECT count(*) FROM tlog_salt"),
            0,
            "the salts are still shredded"
        );
        assert_eq!(fx.state().mutation_epoch, epoch + 2);
        assert_scrubbed(&fx.stored(&row.frame_id));
        assert_eq!(fx.log.erasure_state().expect("state").scrub_unreceipted, 2);
    }
}

#[test]
fn a_dormant_log_keeps_no_evidence_and_still_rewrites_the_columns() {
    let fx = Fx::dormant();
    let row = Row::sentinel(1);
    fx.put(&row);
    scrub(&fx, &row.frame_id, 3);
    assert_scrubbed(&fx.stored(&row.frame_id));
    assert_eq!(
        fx.count("SELECT count(*) FROM sqlite_master WHERE name LIKE 'tlog\\_%' ESCAPE '\\'"),
        0,
        "no tree-store table appears"
    );
    assert_eq!(
        fx.log.erasure_state().expect("state"),
        ErasureState::default()
    );
}

/// The five columns and the body change in one `UPDATE`: a trigger records every statement that
/// touches the row and sees all six values change together.
#[test]
fn the_columns_and_the_body_change_in_one_statement_and_a_dimensional_scrub_keeps_them() {
    let fx = Fx::active();
    let full = Row::sentinel(1);
    let dimensional = Row::sentinel(2).kind(29).payload(&format!(
        r#"{{"principal_id":"{PRINCIPAL}","provider":"p","model":"m"}}"#
    ));
    for row in [&full, &dimensional] {
        fx.put(row);
    }
    fx.cycle();
    fx.log
        .inner
        .lock()
        .conn
        .execute_batch(
            "CREATE TABLE seen_updates(frame_id BLOB, row TEXT);
             CREATE TRIGGER seen AFTER UPDATE ON transparency_log BEGIN
               INSERT INTO seen_updates VALUES (NEW.frame_id,
                 NEW.from_spirit_id || '|' || NEW.to_spirit_id || '|' || CASE WHEN NEW.capability_token IS NULL THEN 'NULL' ELSE hex(NEW.capability_token) END
                 || '|' || NEW.intent || '|' || ifnull(NEW.correlation_id, 'NULL'));
             END;",
        )
        .expect("trigger");
    // The dimensional row needs a subject, so both go through the sweep; the repeat is direct.
    let mut sweep = ErasureSweep::new(vec![PRINCIPAL.to_owned()], None);
    fx.log.sweep_erasure(&mut sweep).expect("sweep");
    scrub(&fx, &full.frame_id, 3);
    let seen = |frame: &[u8; 16]| -> Vec<String> {
        let conn = fx.reader();
        let mut statement = conn
            .prepare("SELECT row FROM seen_updates WHERE frame_id = ?1")
            .unwrap();
        statement
            .query_map([frame.as_slice()], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    };
    assert_eq!(
        seen(&full.frame_id),
        ["||NULL|frame.scrubbed|NULL", "||NULL|frame.scrubbed|NULL"],
        "one statement per scrub, the same constants every time"
    );
    let kept = format!(
        "{FROM}-2|{TO}-2|{}|{INTENT}.2|{CORRELATION}-2",
        maos_tlog::receipt::hex(&[TOKEN, &[2]].concat()).to_uppercase()
    );
    assert_eq!(
        seen(&dimensional.frame_id),
        [kept],
        "a dimensional scrub keeps the five columns"
    );
    let stored = fx.stored(&dimensional.frame_id);
    assert_eq!(
        (stored.from.as_str(), stored.intent.as_str()),
        (format!("{FROM}-2").as_str(), format!("{INTENT}.2").as_str())
    );
    assert!(!String::from_utf8_lossy(&stored.payload).contains(PRINCIPAL));
    assert_eq!(fx.recomputed_root(), fx.state().signed_root.expect("head"));
}

/// The rows that record a forget, and the uninstall trail, are never rewritten, by the sweep or by
/// a direct call, and they do not keep certification open.
#[test]
fn a_forget_record_is_never_a_live_scrub_target() {
    let fx = Fx::dormant();
    fx.put(&Row::sentinel(1));
    let protected: Vec<Row> = [
        "principal.forget",
        "principal.forget.held",
        "principal.forget.intent",
        "distillate.redacted",
        "principal.uninstall.frame_sweep_complete",
    ]
    .iter()
    .enumerate()
    .map(|(i, intent)| Row::sentinel(10 + i as u8).intent(intent))
    .collect();
    for row in &protected {
        fx.put(row);
    }
    fx.log.scrub_forget_frames(PRINCIPAL).expect("forget");
    assert_scrubbed(&fx.stored(&[1; 16]));
    for row in &protected {
        let stored = fx.stored(&row.frame_id);
        assert_eq!(stored.intent, row.intent, "{}", row.intent);
        assert_eq!(stored.payload, row.payload);
        assert!(
            fx.log
                .scrub_frame_body(row.frame_id, 3, "gdpr-forget")
                .is_err(),
            "{}",
            row.intent
        );
        assert_eq!(fx.stored(&row.frame_id).payload, row.payload);
    }
    // Certification passes over them, and fails for an ordinary row that names the principal.
    let mut sweep = ErasureSweep::new(vec![PRINCIPAL.to_owned()], None);
    fx.log.sweep_erasure(&mut sweep).expect("sweep");
    assert!(fx.log.certify_erasure(&mut sweep).expect("certify"));
    fx.put(&Row::sentinel(40));
    let mut later = ErasureSweep::new(vec![PRINCIPAL.to_owned()], None);
    assert!(!fx.log.certify_erasure(&mut later).expect("certify"));
}
