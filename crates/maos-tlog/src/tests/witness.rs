//! Story 37.3 — the witness rows, the proof from a witness's size, the retention pin and the resume guard.
//!
//! **Plants:** delete the pin of `prune_checkpoints` → `a_size_a_witness_holds_outlives_the_prune`; drop
//! `tlog_witness` from `TABLES` → `new_origin_drops_the_rows_of_the_old_origin`; let `resume` skip the witness
//! check → `resume_refuses_to_abandon_a_witnessed_head`; write a claim into `cosigned_size` →
//! `a_claim_moves_no_pointer_and_two_keys_share_one_row`.
//!
//! Story 37.12 — one verified, monotonic write for both writers. **Plants:** drop the pointer check of
//! `store_cosigned` → `a_smaller_cosignature_moves_neither_note_nor_pointer`; count lines by text in `import` →
//! `a_line_imported_twice_is_stored_once_and_an_older_one_not_at_all`; keep a stored line whatever its signature in
//! `plan_attach` → `a_line_that_does_not_verify_never_displaces_one_that_does`; drop the request root from
//! `import` → `a_refused_import_leaves_the_database_as_it_was`; read `witnessed_above` before the transaction of
//! `resume` → `an_import_that_lands_while_resume_signs_is_not_abandoned`.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use ed25519_dalek::{Signature, Signer as _, SigningKey, Verifier as _, VerifyingKey};
use rusqlite::{Connection, TransactionBehavior};

use crate::activate::new_origin;
use crate::counted_used_bytes;
use crate::exchange::{store_cosigned, Stored, Witness};
use crate::expiry::{encode_nodes, encode_tiles, RangeTree};
use crate::leaves::StoreLeaves;
use crate::offline::{self, AnswerFor, OfflineError};
use crate::proof::{mth, verify_consistency};
use crate::prune::{prune_checkpoints, DAY_NS};
use crate::resume::{resume, Abandon, ResumeError, ResumeHead};
use crate::signer::{KeySignature, Purpose, SignedHead, Signer};
use crate::since::StoredCheckpoint;
use crate::store::LeafSource;
use crate::testkit::{HostRows, TestHost, LOG_ID};
use crate::tree::Hash;
use crate::witness::{
    checkpoint_of, ed25519_message, CosignatureType, SignatureLine, SignatureVerifier, WitnessKey,
};
use crate::witness_state::{
    append_note_lines, proof_from, record_claim, record_cosigned, record_outcome, record_sent,
    register, witness, witnesses, ProofFrom, WitnessState,
};
use crate::CycleError;

use super::evidence::{put_checkpoint, two_heads, FileSigner};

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

// ── story 37.12: one verified, monotonic write ──────────────────────────────

/// Ed25519 cosignatures only: all these witnesses sign with it.
struct Ed25519Only;

impl SignatureVerifier for Ed25519Only {
    fn verify(
        &self,
        kind: CosignatureType,
        public_key: &[u8],
        message: &[u8],
        signature: &[u8],
    ) -> bool {
        let (CosignatureType::Ed25519, Ok(key), Ok(signature)) = (
            kind,
            VerifyingKey::from_bytes(public_key.try_into().unwrap_or(&[0; 32])),
            Signature::from_slice(signature),
        ) else {
            return false;
        };
        key.verify(message, &signature).is_ok()
    }
}

/// One witness of one Ed25519 key, and its key.
fn cosigner() -> (SigningKey, Witness) {
    let key = SigningKey::from_bytes(&[0x37; 32]);
    let config = Witness {
        name: W.to_owned(),
        keys: vec![WitnessKey {
            name: W.to_owned(),
            kind: CosignatureType::Ed25519,
            public_key: key.verifying_key().to_bytes().to_vec(),
        }],
        url: "https://w.example/log".to_owned(),
        interval_secs: 300,
    };
    (key, config)
}

fn note_at(host: &TestHost, size: u64) -> String {
    host.writer
        .query_row(
            "SELECT note FROM tlog_checkpoint WHERE size = ?1",
            [size as i64],
            |r| r.get(0),
        )
        .expect("note")
}

/// The witness's cosignature over the stored head of `size`, dated `time`.
fn cosign(
    host: &TestHost,
    key: &SigningKey,
    config: &Witness,
    size: u64,
    time: u64,
) -> SignatureLine {
    let note = note_at(host, size);
    let text = checkpoint_of(&note).expect("a note").text;
    let mut payload = config.keys[0].key_id().to_vec();
    payload.extend_from_slice(&time.to_be_bytes());
    payload.extend_from_slice(&key.sign(&ed25519_message(time, text)).to_bytes());
    SignatureLine {
        name: W.to_owned(),
        payload,
    }
}

/// The line as it is when the signature is not the witness's.
fn forged(config: &Witness, time: u64) -> SignatureLine {
    let mut payload = config.keys[0].key_id().to_vec();
    payload.extend_from_slice(&time.to_be_bytes());
    payload.extend_from_slice(&[0x55; 64]);
    SignatureLine {
        name: W.to_owned(),
        payload,
    }
}

fn import(
    host: &TestHost,
    config: &Witness,
    answer: &str,
    of: AnswerFor<'_>,
) -> Result<Vec<String>, OfflineError> {
    let mut write = |f: &mut dyn FnMut(&Connection) -> Result<(), CycleError>| f(&host.writer);
    offline::import(
        &host.reader,
        &mut write,
        config,
        answer.as_bytes(),
        of,
        &Ed25519Only,
        7,
    )
}

fn lines_of_witness(note: &str) -> Vec<SignatureLine> {
    offline::lines_of(note)
        .into_iter()
        .filter(|line| line.name == W)
        .collect()
}

fn pointer(host: &TestHost) -> Option<(u64, Option<i64>)> {
    witness(&host.reader, W)
        .expect("row")
        .and_then(|row| row.cosigned.map(|(size, _)| (size, row.cosigned_unix)))
}

/// Every table a refused import could touch, as text.
fn dump(host: &TestHost) -> Vec<String> {
    let mut out = Vec::new();
    for table in ["tlog_checkpoint", "tlog_witness", "tlog_state"] {
        let mut statement = host
            .reader
            .prepare(&format!("SELECT * FROM {table} ORDER BY 1"))
            .expect("table");
        let columns = statement.column_count();
        let rows = statement
            .query_map([], |r| {
                (0..columns)
                    .map(|i| {
                        r.get::<_, rusqlite::types::Value>(i)
                            .map(|v| format!("{v:?}"))
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .expect("rows");
        for row in rows {
            out.push(format!("{table}: {}", row.expect("row").join("|")));
        }
    }
    out
}

#[test]
fn a_smaller_cosignature_moves_neither_note_nor_pointer() {
    let (host, ..) = two_heads();
    let (key, config) = cosigner();
    let big = cosign(&host, &key, &config, 2100, 1000).encode();
    assert_eq!(
        import(&host, &config, &big, AnswerFor::Size(2100))
            .expect("import")
            .len(),
        1
    );
    let (held_note, held_pointer) = (note_at(&host, 1500), pointer(&host));
    assert_eq!(held_pointer.map(|p| p.0), Some(2100));

    // The import refuses the smaller head, and nothing of it is written.
    let small = cosign(&host, &key, &config, 1500, 2000).encode();
    let refused = import(&host, &config, &small, AnswerFor::Size(1500));
    assert!(matches!(
        refused,
        Err(OfflineError::Stale {
            size: 1500,
            cosigned: 2100
        })
    ));
    assert_eq!(note_at(&host, 1500), held_note);
    assert_eq!(pointer(&host), held_pointer);

    // The worker's writer is the same function: it refuses in the same way.
    let line = SignatureLine::parse(small.trim_end()).expect("line");
    let note = note_at(&host, 1500);
    let sent = checkpoint_of(&note).expect("note");
    let head = StoredCheckpoint {
        size: 1500,
        root: sent.root,
        note: note.clone(),
        signed_at_ns: 0,
    };
    let stored = store_cosigned(
        &host.writer,
        &config,
        &Ed25519Only,
        &head,
        &sent,
        &[(&config.keys[0], 2000, line)],
        Some(8),
        false,
        8,
    )
    .expect("store");
    assert_eq!(stored, Stored::Stale { cosigned: 2100 });
    assert_eq!(note_at(&host, 1500), held_note);
    assert_eq!(pointer(&host), held_pointer);
    // And the pointer writer itself never goes down.
    assert!(record_cosigned(&host.writer, W, 1500, &sent.root, 1, None, 9).is_err());
    assert_eq!(pointer(&host), held_pointer);
}

#[test]
fn a_line_imported_twice_is_stored_once_and_an_older_one_not_at_all() {
    let (host, ..) = two_heads();
    let (key, config) = cosigner();
    let at = |time| cosign(&host, &key, &config, 2100, time).encode();
    let of = AnswerFor::Size(2100);
    assert_eq!(
        import(&host, &config, &at(1000), of).expect("first").len(),
        1
    );
    assert_eq!(
        import(&host, &config, &at(1000), of).expect("again").len(),
        0
    );
    assert_eq!(lines_of_witness(&note_at(&host, 2100)).len(), 1);

    // An older line: stored nowhere, counted nowhere, and the time does not move back.
    let held = note_at(&host, 2100);
    assert_eq!(
        import(&host, &config, &at(900), of).expect("older").len(),
        0
    );
    assert_eq!(note_at(&host, 2100), held);
    assert_eq!(pointer(&host), Some((2100, Some(1000))));

    // A later one replaces it; a response that holds one line twice stores one.
    let doubled = format!("{}{}", at(1100), at(1100));
    assert_eq!(
        import(&host, &config, &doubled, of).expect("later").len(),
        1
    );
    let lines = lines_of_witness(&note_at(&host, 2100));
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].encode(), at(1100));
    assert_eq!(pointer(&host), Some((2100, Some(1100))));
}

#[test]
fn a_line_that_does_not_verify_never_displaces_one_that_does() {
    let (host, ..) = two_heads();
    let (key, config) = cosigner();
    let of = AnswerFor::Size(2100);
    // An operator's note as `resume` stores it: a line under the witness's name that nobody verified.
    let held = note_at(&host, 2100);
    let with_forgery = format!("{held}{}", forged(&config, 9999).encode());
    host.writer
        .execute(
            "UPDATE tlog_checkpoint SET note = ?1 WHERE size = 2100",
            [&with_forgery],
        )
        .expect("note");
    let good = cosign(&host, &key, &config, 2100, 1000).encode();
    assert_eq!(import(&host, &config, &good, of).expect("import").len(), 1);
    let lines = lines_of_witness(&note_at(&host, 2100));
    assert_eq!(lines.len(), 1, "the forgery is gone");
    assert_eq!(lines[0].encode(), good);
    // The time the pointer keeps is the verified line's, not the forgery's.
    assert_eq!(pointer(&host), Some((2100, Some(1000))));
}

#[test]
fn a_refused_import_leaves_the_database_as_it_was() {
    let (host, ..) = two_heads();
    let (key, config) = cosigner();
    let good = cosign(&host, &key, &config, 2100, 1000).encode();
    import(&host, &config, &good, AnswerFor::Size(2100)).expect("first");
    let before = dump(&host);

    // A lost checkpoint: no head of that size.
    let lost = import(&host, &config, &good, AnswerFor::Size(1700));
    assert!(matches!(lost, Err(OfflineError::UnknownSize(1700))));
    // An older checkpoint than the witness holds.
    let older = cosign(&host, &key, &config, 1500, 2000).encode();
    assert!(matches!(
        import(&host, &config, &older, AnswerFor::Size(1500)),
        Err(OfflineError::Stale { .. })
    ));
    // A request whose root is not the stored root of its size.
    let leaves = StoreLeaves {
        conn: &host.reader,
        rows: HostRows(&host.reader),
    };
    let request = offline::request(&host.reader, &leaves, W, Some(0)).expect("request");
    let at = request.find("\n\n").expect("blank") + 2;
    let mut lines: Vec<&str> = request[at..].lines().collect();
    let other = {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode([7u8; 32])
    };
    lines[2] = &other;
    let tampered = format!("{}{}\n", &request[..at], lines.join("\n"));
    assert!(matches!(
        import(&host, &config, &good, AnswerFor::Request(&tampered)),
        Err(OfflineError::UnknownSize(2100))
    ));
    assert_eq!(dump(&host), before);
}

/// Lands a witnessed head from another connection while `resume` signs: after its early check and before
/// its write transaction.
struct LandsWitnessedHead<'a> {
    inner: &'a FileSigner,
    db: PathBuf,
    root: Hash,
}

impl Signer for LandsWitnessedHead<'_> {
    fn sign(&self, purpose: Purpose<'_>, message: &[u8]) -> Result<Vec<KeySignature>, String> {
        if matches!(purpose, Purpose::Receipt { .. }) {
            let other = Connection::open(&self.db).map_err(|e| e.to_string())?;
            register(&other, W, "k", 0).map_err(|e| e.to_string())?;
            record_cosigned(&other, W, 2100, &self.root, 0, None, 0).map_err(|e| e.to_string())?;
        }
        self.inner.sign(purpose, message)
    }

    fn persist_state(&self, head: &SignedHead<'_>) -> Result<(), String> {
        self.inner.persist_state(head)
    }
}

#[test]
fn an_import_that_lands_while_resume_signs_is_not_abandoned() {
    let (mut host, signer, root, note) = two_heads();
    let dir = host.dir.path().to_path_buf();
    let head_2100 = checkpoint(2100, &all_leaves(&host, 2100));
    let lands = LandsWitnessedHead {
        inner: &signer,
        db: host.path(),
        root: head_2100.root,
    };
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
        &lands,
        5,
    );
    assert!(matches!(
        refused,
        Err(ResumeError::WouldAbandonWitnessed { resumed: 1500, cosigned: 2100, ref witness }) if witness == W
    ));
    assert_eq!(host.state().leaf_count, 2100, "nothing was rewound");
    assert_eq!(host.checkpoint_sizes(), vec![1500, 2100]);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Writer {
    /// `store_cosigned`, as the worker's write runs it.
    Online,
    /// `offline::import`.
    Offline,
}

/// One writer of size `size` on connections of its own. With `hold`, it says when its transaction has applied
/// and waits to be told to commit. Whether it stored its line.
fn write_as(
    kind: Writer,
    db: &Path,
    config: &Witness,
    size: u64,
    answer: &str,
    hold: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
) -> bool {
    let mut writer = Connection::open(db).expect("writer");
    let reader = Connection::open(db).expect("reader");
    for conn in [&writer, &reader] {
        conn.busy_timeout(Duration::from_secs(20)).expect("timeout");
    }
    let mut write = |f: &mut dyn FnMut(&Connection) -> Result<(), CycleError>| {
        let tx = writer.transaction_with_behavior(TransactionBehavior::Immediate)?;
        f(&tx)?;
        if let Some((applied, release)) = &hold {
            applied.send(()).expect("applied");
            release.recv().expect("release");
        }
        Ok(tx.commit()?)
    };
    match kind {
        Writer::Offline => offline::import(
            &reader,
            &mut write,
            config,
            answer.as_bytes(),
            AnswerFor::Size(size),
            &Ed25519Only,
            7,
        )
        .is_ok(),
        Writer::Online => {
            let (root, note): (Vec<u8>, String) = reader
                .query_row(
                    "SELECT root, note FROM tlog_checkpoint WHERE size = ?1",
                    [size as i64],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .expect("head");
            let head = StoredCheckpoint {
                size,
                root: Hash::try_from(root.as_slice()).expect("32"),
                note,
                signed_at_ns: 0,
            };
            let sent = checkpoint_of(&head.note).expect("note");
            let line = SignatureLine::parse(answer.trim_end()).expect("line");
            let mut stored = false;
            write(&mut |conn| {
                stored = matches!(
                    store_cosigned(
                        conn,
                        config,
                        &Ed25519Only,
                        &head,
                        &sent,
                        &[(&config.keys[0], 1000, line.clone())],
                        Some(8),
                        false,
                        8,
                    )?,
                    Stored::Attached { .. }
                );
                Ok(())
            })
            .expect("write");
            stored
        }
    }
}

/// The writer of the larger head has applied and not yet committed when the writer of the smaller one starts:
/// the smaller one waits for the lock, then finds the larger pointer and writes nothing.
fn overlap(larger: Writer, smaller: Writer) {
    let (host, ..) = two_heads();
    let (key, config) = cosigner();
    let big = cosign(&host, &key, &config, 2100, 1000).encode();
    let small = cosign(&host, &key, &config, 1500, 2000).encode();
    let held_small = note_at(&host, 1500);
    let db = host.path();
    let (applied_tx, applied_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            write_as(
                larger,
                &db,
                &config,
                2100,
                &big,
                Some((applied_tx, release_rx)),
            )
        });
        applied_rx.recv().expect("the larger has applied");
        let second = scope.spawn(|| write_as(smaller, &db, &config, 1500, &small, None));
        // The smaller writer is blocked on the lock the larger one holds.
        std::thread::sleep(Duration::from_millis(400));
        release_tx.send(()).expect("release");
        (first.join().expect("first"), second.join().expect("second"))
    });
    assert!(first, "{larger:?} stored the larger head");
    assert!(!second, "{smaller:?} stored a smaller one");
    assert_eq!(note_at(&host, 1500), held_small);
    assert_eq!(lines_of_witness(&note_at(&host, 2100)).len(), 1);
    assert_eq!(pointer(&host), Some((2100, Some(1000))));
}

#[test]
fn the_worker_and_the_import_attaching_at_once_leave_the_larger_head() {
    overlap(Writer::Offline, Writer::Online);
    overlap(Writer::Online, Writer::Offline);
    overlap(Writer::Online, Writer::Online);
    overlap(Writer::Offline, Writer::Offline);
}

#[test]
fn a_head_the_store_does_not_hold_writes_nothing() {
    let (host, ..) = two_heads();
    let (key, config) = cosigner();
    let line = cosign(&host, &key, &config, 2100, 1000);
    let note = note_at(&host, 2100);
    let sent = checkpoint_of(&note).expect("note");
    // The text is the stored head's, the root is not any stored head's.
    let head = StoredCheckpoint {
        size: 2100,
        root: [0x42; 32],
        note: note.clone(),
        signed_at_ns: 0,
    };
    let before = dump(&host);
    let stored = store_cosigned(
        &host.writer,
        &config,
        &Ed25519Only,
        &head,
        &sent,
        &[(&config.keys[0], 1000, line)],
        None,
        true,
        9,
    )
    .expect("store");
    assert_eq!(stored, Stored::Gone);
    assert_eq!(dump(&host), before, "no witness row, no note, no pointer");
}

#[test]
fn an_import_that_adds_nothing_leaves_the_state_of_the_worker_alone() {
    let (host, ..) = two_heads();
    let (key, config) = cosigner();
    let good = cosign(&host, &key, &config, 2100, 1000).encode();
    let of = AnswerFor::Size(2100);
    import(&host, &config, &good, of).expect("first");
    // The worker has a request out, a claim and a backoff.
    record_sent(&host.writer, W, 2100).expect("sent");
    record_claim(&host.writer, W, 9000).expect("claim");
    record_outcome(
        &host.writer,
        W,
        WitnessState::Conflict,
        Some("witness_conflict"),
        3,
        Some(99),
        4,
    )
    .expect("outcome");
    let before = dump(&host);
    assert_eq!(import(&host, &config, &good, of).expect("again").len(), 0);
    assert_eq!(dump(&host), before);
}
