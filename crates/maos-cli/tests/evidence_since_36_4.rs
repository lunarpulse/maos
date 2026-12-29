#![forbid(unsafe_code)]

//! Story 36.4: the auditor checks that this month extends last month. Every test exports from a real
//! Transparency Log with `--since` (the production exporter, over the production adapter) and runs
//! the unchanged standalone verifier, `tools/verify-evidence/verify.py`, with `--consistent-with`.
//! The notes an auditor would keep are written outside every bundle.
//!
//! What the verifier prints is what the verifier prints: its text says "consistency with an
//! auditor-held head was not checked" and "freshness is not established"; its JSON verdict says
//! `not_checked` and `freshness not established`. The tests read both.

mod evidence_rig;

use std::path::{Path, PathBuf};

use evidence_rig::{now_ns, Rig, DAY_NS, SEED};
use maos_audit::evidence_key::EvidenceKey;
use maos_audit::note::Note;
use maos_iac::adapter::transparency_log::{ExportError, FrameKind};
use maos_tlog::expiry::{decode_tiles, encode_tiles};
use maos_tlog::resume::{Abandon, ResumeHead};
use maos_tlog::tree::Frontier;
use serde_json::Value;

/// A Host with `rows` rows under a signed head.
fn host(rows: usize) -> (Rig, Vec<[u8; 16]>) {
    let rig = Rig::new();
    rig.start();
    rig.settle();
    let frames = rig.append(rows);
    rig.settle();
    (rig, frames)
}

/// Keep a note where an auditor keeps it: outside every bundle.
fn keep(rig: &Rig, name: &str, note: &[u8]) -> PathBuf {
    let dir = rig.dir.path().join("auditor");
    std::fs::create_dir_all(&dir).expect("auditor dir");
    let path = dir.join(name);
    std::fs::write(&path, note).expect("note");
    path
}

fn unhex(text: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).expect("hex");
    }
    out
}

fn refusal(
    result: Result<(PathBuf, maos_iac::adapter::transparency_log::ExportOutcome), ExportError>,
) -> ExportError {
    match result {
        Ok((path, _)) => panic!("the export was not refused: {}", path.display()),
        Err(error) => error,
    }
}

fn reason(error: &ExportError) -> &'static str {
    match error {
        ExportError::SinceUnavailable { reason, .. } => reason,
        other => panic!("not a since refusal: {other}"),
    }
}

fn nothing_left(rig: &Rig, name: &str) {
    assert!(!rig.dir.path().join(name).exists(), "no public bundle");
    assert!(
        !rig.dir.path().join(format!("{name}.partial")).exists(),
        "no partial bundle"
    );
}

/// A note of `origin`, `size` and `root` signed by the evidence key of `seed`.
fn signed_note(origin: &str, size: u64, root: &[u8; 32], seed: &[u8; 32]) -> Vec<u8> {
    let key = EvidenceKey::derive(seed).expect("an evidence key");
    Note::sign(origin, size, root, &[key.signing_key()]).expect("a signed note")
}

#[test]
fn a_head_saved_before_a_scrub_extends_into_the_bundle_that_shows_the_row_erased() {
    let (rig, frames) = host(5);
    let (note5, root5) = rig.head_note(5);
    let held = keep(&rig, "held.note", note5.as_bytes());
    rig.tl
        .scrub_frame_body(frames[1], FrameKind::TelemetryEvent as i64, "gdpr-forget")
        .expect("scrub");
    rig.append(3);
    rig.settle();

    let (bundle, outcome) = rig
        .export_with("extended", None, Some(note5.clone().into_bytes()))
        .expect("export --since");
    let proof: Value =
        serde_json::from_slice(&std::fs::read(bundle.join("consistency.json")).expect("proof"))
            .expect("json");
    assert_eq!(proof["earlier_size"], 5);
    assert_eq!(proof["head_size"], outcome.head_size);
    let nodes: Vec<[u8; 32]> = proof["proof"]
        .as_array()
        .expect("a proof")
        .iter()
        .map(|n| unhex(n.as_str().expect("hex")))
        .collect();
    assert!(
        maos_tlog::verify_consistency(5, outcome.head_size, &root5, &outcome.head_root, &nodes),
        "the Host's own check of the proof it ships"
    );
    assert_eq!(
        std::fs::read(bundle.join("earlier.note")).expect("earlier.note"),
        note5.as_bytes()
    );

    // The unchanged verifier, given the auditor's own note.
    let (exit, verdict, shown) = rig.verify(&bundle, Some(&held), false);
    assert_eq!(exit, 0, "the flag changes no verdict: {shown}");
    assert_eq!(verdict["consistency"], "consistent", "{shown}");
    assert_eq!(verdict["freshness"], "freshness not established", "{shown}");
    assert!(
        verdict["counts"]["scrubbed"].as_i64().unwrap_or(0) >= 1,
        "the row shows as erased: {shown}"
    );
    let (_, _, text) = rig.verify(&bundle, Some(&held), true);
    assert!(
        text.contains(&format!(
            "consistent: proof from size 5 to size {} verifies",
            outcome.head_size
        )),
        "{text}"
    );
    assert!(text.contains("freshness is not established"), "{text}");

    // Without the flag nothing is counted: a note that only travels in the bundle is no evidence.
    let (exit, verdict, shown) = rig.verify(&bundle, None, false);
    assert_eq!(exit, 0, "{shown}");
    assert_eq!(verdict["consistency"], "not_checked", "{shown}");
    let (_, _, text) = rig.verify(&bundle, None, true);
    assert!(
        text.contains("consistency with an auditor-held head was not checked"),
        "{text}"
    );

    // A note supplied from inside the bundle is refused.
    let (exit, verdict, shown) = rig.verify(&bundle, Some(&bundle.join("earlier.note")), false);
    assert_eq!(exit, 2, "{shown}");
    assert_eq!(
        verdict["classes"],
        serde_json::json!(["trust_inside_bundle"]),
        "{shown}"
    );
}

#[test]
fn a_head_a_resume_abandoned_is_never_proved_from_and_the_verifier_cannot_decide_it() {
    let (rig, _) = host(5);
    let (note5, root5) = rig.head_note(5);
    rig.append(3);
    rig.settle();
    let (note8, _) = rig.head_note(8);
    let abandoned = keep(&rig, "abandoned.note", note8.as_bytes());

    rig.tl
        .resume_evidence(
            &ResumeHead {
                log_id: rig.log_id(),
                size: 5,
                root: root5,
                note: &note5,
            },
            Abandon {
                later_heads: true,
                witnessed: false,
            },
            &*rig.signer,
        )
        .expect("resume");
    rig.append(3);
    rig.settle();
    let (bundle, outcome) = rig.export_with("rewritten", None, None).expect("export");
    assert!(
        outcome.head_size >= 8,
        "the log went on past the size of the abandoned head"
    );

    // The Host ships no proof from a head a resume gave up, so the verifier cannot decide: it never
    // says `consistent` for it. (A resume leaves the rows in place, so the later tree still contains
    // the abandoned one; what the Host refuses is to vouch for a head it abandoned. A tree that
    // really differs is `inconsistent_head`: see the equal-size test and the journey.)
    let (exit, verdict, shown) = rig.verify(&bundle, Some(&abandoned), false);
    assert_eq!(exit, 1, "{shown}");
    assert_eq!(verdict["consistency"], "undecided", "{shown}");

    // The Host's own answer for the same head.
    let error = refusal(rig.export_with("since-abandoned", None, Some(note8.into_bytes())));
    assert_eq!(error.code(), "evidence_since_unavailable", "{error}");
    assert_eq!(reason(&error), "abandoned");
    let said = error.to_string();
    assert!(
        said.contains("no proof will ever be issued") && said.contains("resume receipt"),
        "the refusal says what an abandoned head means: {said}"
    );
    nothing_left(&rig, "since-abandoned");
}

#[test]
fn a_head_the_host_cannot_prove_from_is_refused_with_its_reason_and_no_bundle() {
    let (rig, _) = host(3);
    let (note3, root3) = rig.head_note(3);
    rig.append(2);
    rig.settle();
    rig.append(2);
    rig.settle();

    // An origin that is not this Host's, signed by its key: refused before the signature counts.
    let foreign = format!("maos/tlog/v1/{}", "ab".repeat(16));
    let error = refusal(rig.export_with(
        "foreign",
        None,
        Some(signed_note(&foreign, 3, &root3, &SEED)),
    ));
    assert_eq!(error.code(), "evidence_since_unavailable");
    assert_eq!(reason(&error), "origin_mismatch");
    nothing_left(&rig, "foreign");

    // This Host's origin, signed by a key it does not pin.
    let error = refusal(rig.export_with(
        "stranger",
        None,
        Some(signed_note(&rig.origin(), 3, &root3, &[0x99; 32])),
    ));
    assert_eq!(reason(&error), "note_refused", "{error}");
    nothing_left(&rig, "stranger");

    // A head the retention job pruned: the real job, a month on, keeps the last head of the day.
    let mut conn = rig.writer();
    let month_on =
        i64::try_from(now_ns()).expect("clock") + 30 * i64::try_from(DAY_NS).expect("day");
    let pruned = maos_tlog::prune::prune_checkpoints(&mut conn, month_on).expect("prune");
    assert!(
        pruned >= 2,
        "the heads of size 3 and 5 are not the last of their day"
    );
    let error = refusal(rig.export_with("pruned", None, Some(note3.into_bytes())));
    assert_eq!(error.code(), "evidence_since_unavailable");
    assert_eq!(reason(&error), "unknown_or_pruned");
    nothing_left(&rig, "pruned");
}

#[test]
fn an_earlier_head_of_the_bundles_own_size_needs_no_proof_and_another_root_is_inconsistent() {
    let (rig, _) = host(4);
    let (note4, root4) = rig.head_note(4);
    let held = keep(&rig, "held.note", note4.as_bytes());
    let (bundle, outcome) = rig
        .export_with("equal", None, Some(note4.into_bytes()))
        .expect("export --since the head itself");
    assert_eq!(outcome.head_size, 4);
    assert!(bundle.join("earlier.note").is_file());
    assert!(
        !bundle.join("consistency.json").exists(),
        "equal sizes: the verifier compares the two roots, and a proof file would be refused"
    );
    let (exit, verdict, shown) = rig.verify(&bundle, Some(&held), false);
    assert_eq!(exit, 0, "{shown}");
    assert_eq!(verdict["consistency"], "consistent", "{shown}");

    // A note of the same size under another root, signed over the same origin.
    let mut other = root4;
    other[0] ^= 0xff;
    let rewritten = keep(
        &rig,
        "rewritten.note",
        &signed_note(&rig.origin(), 4, &other, &SEED),
    );
    let (exit, verdict, shown) = rig.verify(&bundle, Some(&rewritten), false);
    assert_eq!(exit, 1, "{shown}");
    assert_eq!(
        verdict["classes"],
        serde_json::json!(["inconsistent_head"]),
        "{shown}"
    );
}

/// 1,100 rows with signed heads of size 3, 1,024 and 1,100; the block of 1,024 sealed and expired.
fn expired_block() -> (Rig, Vec<u8>) {
    let (rig, _) = host(3);
    let (note3, _) = rig.head_note(3);
    rig.append(1021);
    rig.settle();
    rig.append(76);
    rig.settle();
    rig.tl
        .rotate_through(1024, i64::MAX)
        .expect("seal the block");
    rig.settle();
    let expired = rig
        .tl
        .expire_segments(184, now_ns() + 400 * DAY_NS)
        .expect("expiry");
    assert_eq!(expired, vec![1], "the block expires");
    rig.settle();
    (rig, note3.into_bytes())
}

fn tiles_of(rig: &Rig) -> Vec<u8> {
    rig.writer()
        .query_row("SELECT tiles FROM tlog_expired WHERE seq = 1", [], |r| {
            r.get(0)
        })
        .expect("the stored tiles")
}

fn set_tiles(rig: &Rig, tiles: Option<&[u8]>) {
    rig.writer()
        .execute("UPDATE tlog_expired SET tiles = ?1 WHERE seq = 1", [tiles])
        .expect("update the tiles");
}

#[test]
fn a_head_inside_an_expired_block_is_proved_from_the_stored_tiles_and_damaged_tiles_refuse_the_export(
) {
    let (rig, note3) = expired_block();
    let held = keep(&rig, "held.note", &note3);

    let (bundle, outcome) = rig
        .export_with("tiles", None, Some(note3.clone()))
        .expect("the proof is built from the tiles stored at expiry");
    assert!(outcome.head_size >= 1100, "{}", outcome.head_size);
    let (exit, verdict, shown) = rig.verify(&bundle, Some(&held), false);
    assert_eq!(exit, 0, "{shown}");
    assert_eq!(verdict["consistency"], "consistent", "{shown}");
    assert_eq!(verdict["counts"]["expired"], 1024, "{shown}");

    // A wrong node in a tile: the Host's own check of the proof fails and nothing is published.
    let good = tiles_of(&rig);
    let mut tiles = decode_tiles(&good).expect("tiles");
    let node = tiles
        .iter_mut()
        .flat_map(|(_, nodes)| nodes.iter_mut())
        .find(|n| n.start == 3 && n.size == 1)
        .expect("the tile of the leaf at position 3");
    node.hash[0] ^= 0xff;
    set_tiles(&rig, Some(&encode_tiles(&tiles)));
    let error = refusal(rig.export_with("wrong-node", None, Some(note3.clone())));
    assert_eq!(error.code(), "evidence_store_diverged", "{error}");
    nothing_left(&rig, "wrong-node");

    // The tiles gone: the nodes of the expired block cannot be rebuilt. An internal error, no bundle.
    set_tiles(&rig, None);
    let error = refusal(rig.export_with("no-tiles", None, Some(note3.clone())));
    assert_eq!(error.code(), "checkpoint_store_unreadable", "{error}");
    nothing_left(&rig, "no-tiles");

    // Put them back and the same request is answered again.
    set_tiles(&rig, Some(&good));
    rig.export_with("restored", None, Some(note3))
        .expect("answered again");
}

#[test]
fn the_claim_row_says_extension_is_not_freshness_and_names_e37_for_a_truncated_tail() {
    let holds = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../RELEASE-HOLDS.md"),
    )
    .expect("RELEASE-HOLDS.md");
    let row = holds
        .lines()
        .find(|line| line.starts_with("| 36-3.b |"))
        .expect("the claim row of story 36.3 that states what a head attests");
    for sentence in [
        "Extension is not freshness.",
        "shows that a later head contains an earlier one the auditor held",
        "it shows nothing about the present, and a truncated tail is E37's",
        "A Host able to rewrite its own history and every head it ever issued is outside this check.",
    ] {
        assert!(row.contains(sentence), "the row lacks `{sentence}`");
    }
    // An abandoned head is never answered with `inconsistent_head`: no proof is issued from it.
    let resume = holds
        .lines()
        .find(|line| line.starts_with("| 36-3.g |"))
        .expect("the resume row");
    assert!(
        resume.contains("evidence_since_unavailable")
            && !resume.contains("sees `inconsistent_head`"),
        "the resume row must say what an auditor holding an abandoned head is told"
    );
}

/// E36-REQ-30 on a log that was really rewritten: a covered row is changed in the bundle's rows, the
/// head over the changed history is signed again with the same origin and key, and the proof the
/// honest Host built for the old history is all the rewriter has. The auditor's saved head is
/// older than the rewrite.
#[test]
fn a_covered_row_rewritten_and_the_head_signed_again_is_inconsistent_with_the_saved_head() {
    let (rig, _) = host(4);
    let (note4, _) = rig.head_note(4);
    let held = keep(&rig, "saved.note", note4.as_bytes());
    rig.append(3);
    rig.settle();
    let (bundle, outcome) = rig
        .export_with("rewritten", None, Some(note4.into_bytes()))
        .expect("export --since the saved head");
    let (exit, verdict, shown) = rig.verify(&bundle, Some(&held), false);
    assert_eq!(exit, 0, "{shown}");
    assert_eq!(verdict["consistency"], "consistent", "{shown}");

    // Row 1 (covered by the saved head) changes; the new history's root is signed again.
    let rows = std::fs::read_to_string(bundle.join("rows.jsonl")).expect("rows");
    let mut lines: Vec<String> = rows.lines().map(str::to_owned).collect();
    let mut frontier = Frontier::new();
    for (n, line) in lines.iter_mut().enumerate() {
        let mut record: Value = serde_json::from_str(line).expect("a record");
        let mut leaf = unhex(record["leaf"].as_str().expect("a leaf"));
        if n == 1 {
            leaf[0] ^= 0xff;
            record["leaf"] =
                serde_json::json!(leaf.iter().map(|b| format!("{b:02x}")).collect::<String>());
            *line = serde_json::to_string(&record).expect("json");
        }
        frontier.append_leaf(leaf);
    }
    let note = signed_note(&rig.origin(), outcome.head_size, &frontier.root(), &SEED);
    let index_path = bundle.join("evidence.json");
    let mut index: Value =
        serde_json::from_slice(&std::fs::read(&index_path).expect("index")).expect("json");
    index["head_root"] = serde_json::json!(frontier
        .root()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>());
    std::fs::write(&index_path, serde_json::to_vec(&index).expect("json")).expect("index");
    rig.rewrite(
        &bundle,
        &[
            ("rows.jsonl", format!("{}\n", lines.join("\n")).into_bytes()),
            ("checkpoint.note", note),
        ],
    );
    let (exit, verdict, shown) = rig.verify(&bundle, Some(&held), false);
    assert_eq!(exit, 1, "{shown}");
    let classes = verdict["classes"].as_array().expect("classes");
    assert!(
        classes.iter().any(|c| c == "inconsistent_head"),
        "the rewritten history does not extend the saved head: {shown}"
    );
    assert_ne!(verdict["consistency"], "consistent", "{shown}");
}

/// `--since` names a file the auditor holds: a link, a relative path or a FIFO is refused, not read.
#[test]
fn an_earlier_note_that_is_a_link_or_relative_or_not_a_file_is_refused_before_it_is_read() {
    let (rig, _) = host(3);
    let (note, _) = rig.head_note(3);
    let held = keep(&rig, "held.note", note.as_bytes());
    let link = held.with_file_name("link.note");
    std::os::unix::fs::symlink(&held, &link).expect("a link");
    for path in [
        link.as_path(),
        Path::new("held.note"),
        held.parent().expect("dir"),
    ] {
        let error =
            maos_iac::adapter::transparency_log::read_earlier_note(path).expect_err("refused");
        assert_eq!(reason(&error), "note_refused", "{}", path.display());
    }
    assert_eq!(
        maos_iac::adapter::transparency_log::read_earlier_note(&held).expect("a regular file"),
        note.as_bytes()
    );
}
