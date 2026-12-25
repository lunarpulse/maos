#![forbid(unsafe_code)]

//! Story 36.6: `maosctl audit replay` says which rows were verified. Every test replays a bundle
//! the production exporter wrote from a real Transparency Log (the rig), or a schema v1 file, and
//! reads the exit status, the stderr labels and the order in which entries were replayed.
//!
//! A bundle a Host would never write (a rewritten row, a tail record, a missing member) is made from
//! a real one: members are replaced and the index is signed again with the Host's own key, so the
//! only thing wrong with it is the thing the test names.

mod evidence_rig;

use std::path::{Path, PathBuf};
use std::process::Command;

use evidence_rig::{hex, Rig};
use maos_cli::audit_replay::{replay, Limits, Options, Outcome};
use serde_json::{json, Value};

/// Replay and record each `(frame id, words)` the moment an entry is replayed.
fn run(
    bundle: &Path,
    trust: Option<&Path>,
    accept_tail: bool,
    accept_legacy: bool,
) -> (Outcome, Vec<(String, String)>) {
    let mut seen = Vec::new();
    let outcome = replay(
        &Options {
            bundle: bundle.to_path_buf(),
            trust: trust.map(Path::to_path_buf),
            accept_tail,
            accept_legacy,
            limits: Limits::default(),
        },
        &mut |entry, words| seen.push((entry.frame_id_hex.clone(), words.to_owned())),
    );
    (outcome, seen)
}

fn said(outcome: &Outcome) -> String {
    outcome.labels.join("\n")
}

/// A Host over a fresh log with `rows` rows, every one under a signed head.
fn host_with_rows(rows: usize) -> (Rig, Vec<[u8; 16]>) {
    let rig = Rig::new();
    rig.start();
    rig.settle();
    let frames = rig.append(rows);
    rig.settle();
    (rig, frames)
}

fn entries_of(rig: &Rig, frames: &[[u8; 16]]) -> Vec<Value> {
    frames.iter().map(|f| rig.entry(f)).collect()
}

#[test]
fn a_clean_bundle_replays_each_entry_after_its_check_and_the_trace_is_unchanged() {
    let (rig, frames) = host_with_rows(6);
    let file = rig.entries_file("clean", &entries_of(&rig, &frames));
    let bundle = rig.export("bundle", Some(&file));
    let trust = rig.trust();

    let (outcome, seen) = run(&bundle, Some(&trust), false, false);
    assert_eq!(outcome.exit, 0, "{}", said(&outcome));
    assert_eq!(seen.len(), 6);
    for (n, (frame, words)) in seen.iter().enumerate() {
        assert_eq!(frame, &hex(&frames[n]), "entries replay in row order");
        assert!(
            words.starts_with("verified (original)"),
            "an entry is replayed only with the words that say how it verified: {words}"
        );
    }
    assert_eq!(
        outcome
            .labels
            .iter()
            .filter(|l| l.contains("verified (original)") && l.contains("(row "))
            .count(),
        6,
        "one line per entry, with its row index: {}",
        said(&outcome)
    );

    // The trace shape is what the command printed before this story for the same entries: the
    // legacy path replays the same file through the same code.
    let (legacy, _) = run(&file, None, false, true);
    assert_eq!(legacy.exit, 5);
    assert_eq!(
        outcome.trace, legacy.trace,
        "labels go beside the shape, never into it"
    );
    assert!(outcome.trace.is_some());
}

/// Flip one hex digit of the index signature.
fn damage_signature(bundle: &Path) {
    let path = bundle.join("evidence.json.sig");
    let mut file: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("sig")).expect("json");
    let signature = file["signature"].as_str().expect("signature").to_owned();
    let flipped = if signature.starts_with('0') { "1" } else { "0" };
    file["signature"] = json!(format!("{flipped}{}", &signature[1..]));
    std::fs::write(&path, serde_json::to_vec(&file).expect("json")).expect("write");
}

#[test]
fn an_entry_that_fails_its_check_stops_replay_before_it_with_a_typed_code() {
    let (rig, frames) = host_with_rows(5);
    let entries = entries_of(&rig, &frames);
    let trust = rig.trust();

    // A payload byte of the third row changed, the index signed again: the row no longer matches
    // the leaf the head covers. The first two entries had been replayed, after they verified.
    let file = rig.entries_file("all", &entries);
    let flipped = rig.export("flipped", Some(&file));
    let rows = std::fs::read_to_string(flipped.join("rows.jsonl")).expect("rows");
    let mut lines: Vec<String> = rows.lines().map(str::to_owned).collect();
    let mut record: Value = serde_json::from_str(&lines[2]).expect("a row record");
    assert_ne!(
        record["payload"], "AAAA",
        "the third row carries a payload of its own"
    );
    record["payload"] = json!("AAAA");
    lines[2] = serde_json::to_string(&record).expect("json");
    rig.rewrite(
        &flipped,
        &[("rows.jsonl", format!("{}\n", lines.join("\n")).into_bytes())],
    );
    let (outcome, seen) = run(&flipped, Some(&trust), false, false);
    assert_eq!(outcome.exit, 1, "{}", said(&outcome));
    assert!(
        said(&outcome).contains("evidence_root_mismatch"),
        "{}",
        said(&outcome)
    );
    assert_eq!(
        seen.len(),
        2,
        "replay stopped before the failing entry, after the two that verified"
    );
    assert!(
        outcome.trace.is_none(),
        "a stopped replay prints no trace shape"
    );

    // An entry whose spirit_pid is not the row's.
    let mut wrong = entries.clone();
    wrong[2]["spirit_pid"] = json!(wrong[2]["spirit_pid"].as_i64().expect("pid") + 1);
    let file = rig.entries_file("wrong-pid", &wrong);
    let bundle = rig.export("wrong-pid", Some(&file));
    let (outcome, seen) = run(&bundle, Some(&trust), false, false);
    assert_eq!(outcome.exit, 1, "{}", said(&outcome));
    assert!(
        said(&outcome).contains("evidence_entry_mismatch"),
        "{}",
        said(&outcome)
    );
    assert_eq!(seen.len(), 2);

    // A damaged index signature stops replay before any entry.
    let bundle = rig.export("bad-signature", Some(&file));
    damage_signature(&bundle);
    let (outcome, seen) = run(&bundle, Some(&trust), false, false);
    assert_eq!(outcome.exit, 1, "{}", said(&outcome));
    assert!(
        said(&outcome).contains("evidence_signature_failed"),
        "{}",
        said(&outcome)
    );
    assert!(
        seen.is_empty(),
        "the head is checked before the first entry"
    );
}

#[test]
fn entries_beyond_the_head_are_an_unverified_tail_refused_with_4_and_replayed_with_6() {
    let (rig, frames) = host_with_rows(5);
    let first = rig.entries_file("first", &entries_of(&rig, &frames));
    let short = rig.export("short", Some(&first));
    let more = rig.append(2);
    let all: Vec<[u8; 16]> = frames.iter().chain(&more).copied().collect();
    let seven = rig.entries_file("seven", &entries_of(&rig, &all));
    let long = rig.export("long", Some(&seven));

    // The short bundle's head (5 leaves) with the two later records shipped beyond it.
    let mut rows = std::fs::read_to_string(short.join("rows.jsonl")).expect("rows");
    let later = std::fs::read_to_string(long.join("rows.jsonl")).expect("rows");
    for line in later.lines().skip(5) {
        rows.push_str(line);
        rows.push('\n');
    }
    rig.rewrite(
        &short,
        &[
            ("rows.jsonl", rows.into_bytes()),
            (
                "audit-bundle.v1.json",
                std::fs::read(&seven).expect("entries"),
            ),
        ],
    );
    let trust = rig.trust();

    let (refused, seen) = run(&short, Some(&trust), false, false);
    assert_eq!(refused.exit, 4, "{}", said(&refused));
    assert!(
        said(&refused).contains("unverified_tail"),
        "{}",
        said(&refused)
    );
    assert_eq!(seen.len(), 5, "nothing past the head replays");
    assert!(refused.trace.is_none());

    let (accepted, seen) = run(&short, Some(&trust), true, false);
    assert_eq!(accepted.exit, 6, "{}", said(&accepted));
    assert_eq!(seen.len(), 7);
    assert!(seen[5].1.starts_with("unverified_tail") && seen[6].1.starts_with("unverified_tail"));
    assert!(accepted.trace.is_some());
}

#[test]
fn missing_evidence_in_a_current_bundle_is_never_a_tail_whatever_the_flag() {
    let (rig, frames) = host_with_rows(4);
    let entries = entries_of(&rig, &frames);
    let file = rig.entries_file("entries", &entries);
    let trust = rig.trust();

    for (member, code) in [
        ("checkpoint.note", "evidence_checkpoint_missing"),
        ("rows.jsonl", "evidence_row_missing"),
        ("evidence.json.sig", "evidence_index_unreadable"),
    ] {
        let bundle = rig.export(&format!("without-{member}"), Some(&file));
        std::fs::remove_file(bundle.join(member)).expect("remove the member");
        let (outcome, seen) = run(&bundle, Some(&trust), true, false);
        assert_eq!(outcome.exit, 1, "{member}: {}", said(&outcome));
        assert!(
            said(&outcome).contains(code),
            "{member}: {}",
            said(&outcome)
        );
        assert!(
            seen.is_empty(),
            "{member}: rejected before any entry, with --accept-tail too"
        );
    }

    // An entry whose row the bundle does not ship (an expired range, a gap, a foreign log).
    let mut foreign = entries.clone();
    let mut stray = entries[0].clone();
    stray["frame_id"] = json!("ff".repeat(16));
    foreign.push(stray);
    let file = rig.entries_file("foreign", &foreign);
    let bundle = rig.export("foreign", Some(&file));
    let (outcome, seen) = run(&bundle, Some(&trust), true, false);
    assert_eq!(outcome.exit, 1, "{}", said(&outcome));
    assert!(
        said(&outcome).contains("evidence_row_missing"),
        "{}",
        said(&outcome)
    );
    assert!(
        seen.is_empty(),
        "the four entries that do have rows are not replayed either"
    );
}

fn legacy_file(dir: &Path, schema: &str) -> PathBuf {
    let entry = |n: u32| {
        json!({
            "frame_id": format!("{n:032x}"),
            "timestamp_ns": 1_000 + u64::from(n),
            "spirit_pid": 1,
            "boot_nonce": 42,
            "kind": "task.assign",
            "intent": "legacy.row",
            "payload": "p",
        })
    };
    let path = dir.join(format!("{schema}.json"));
    let bundle = json!({
        "schema_version": schema,
        "entries": [entry(1), entry(2), entry(3)],
        "i12_digest_refs": [],
        "i11_distilled_content": [],
    });
    std::fs::write(&path, serde_json::to_vec(&bundle).expect("json")).expect("bundle");
    path
}

#[test]
fn a_schema_v1_bundle_is_refused_as_legacy_replays_with_its_flag_and_a_trajectory_is_unchanged() {
    let dir = tempfile::tempdir().expect("tempdir");
    let v1 = legacy_file(dir.path(), "maos.audit-bundle.v1");

    let (refused, seen) = run(&v1, None, false, false);
    assert_eq!(refused.exit, 3, "{}", said(&refused));
    assert!(seen.is_empty());
    assert_eq!(
        refused
            .labels
            .iter()
            .filter(|l| l.contains("legacy"))
            .count(),
        3,
        "every entry is refused as legacy: {}",
        said(&refused)
    );
    assert!(refused.trace.is_none());

    let (accepted, seen) = run(&v1, None, false, true);
    assert_eq!(accepted.exit, 5, "{}", said(&accepted));
    assert_eq!(seen.len(), 3);
    assert!(accepted.trace.is_some());

    let trajectory = legacy_file(dir.path(), "maos.trajectory.v1");
    let (plain, seen) = run(&trajectory, None, false, false);
    assert_eq!(plain.exit, 0, "{}", said(&plain));
    assert_eq!(seen.len(), 3);
    assert_eq!(
        plain.labels.len(),
        1,
        "a trajectory bundle says on stderr that nothing is verified: {}",
        said(&plain)
    );
    assert!(said(&plain).contains("nothing in it is verified"));

    // Editing the schema string of a bundle never turns it into a pass.
    let renamed = dir.path().join("renamed.json");
    let text = std::fs::read_to_string(&v1)
        .expect("v1")
        .replace("maos.audit-bundle.v1", "maos.unknown");
    std::fs::write(&renamed, text).expect("write");
    let (refused, seen) = run(&renamed, None, false, false);
    assert_eq!(refused.exit, 3, "{}", said(&refused));
    assert!(seen.is_empty());

    // The flags that mean a signed head are refused on a file that has none.
    for (trust, tail) in [(Some(renamed.as_path()), false), (None, true)] {
        let (outcome, seen) = run(&v1, trust, tail, true);
        assert_eq!(outcome.exit, 2, "{}", said(&outcome));
        assert!(seen.is_empty());
    }
}

#[test]
fn the_maosctl_command_exits_3_for_legacy_and_5_with_the_flag() {
    let dir = tempfile::tempdir().expect("tempdir");
    let v1 = legacy_file(dir.path(), "maos.audit-bundle.v1");
    let run = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_maosctl"))
            .args(["audit", "replay"])
            .arg(&v1)
            .args(extra)
            .output()
            .expect("maosctl runs")
    };
    let refused = run(&[]);
    assert_eq!(refused.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("legacy"));
    assert!(
        refused.stdout.is_empty(),
        "no trace shape for a refused bundle"
    );
    let accepted = run(&["--accept-legacy"]);
    assert_eq!(accepted.status.code(), Some(5));
    let shape: Value = serde_json::from_slice(&accepted.stdout).expect("the trace shape");
    assert_eq!(shape["schema_version"], "maos.trace-shape.v1");
    assert_eq!(shape["frame_count"], 3);
}

#[test]
fn an_erased_row_is_payload_unverifiable_and_its_time_pid_and_boot_are_still_compared() {
    let (rig, frames) = host_with_rows(4);
    let entries = entries_of(&rig, &frames);
    rig.tl
        .scrub_frame_body(
            frames[1],
            maos_iac::adapter::transparency_log::FrameKind::TelemetryEvent as i64,
            "gdpr-forget",
        )
        .expect("scrub");
    let trust = rig.trust();

    let mut stale = entries.clone();
    stale[1]["intent"] = json!("whatever the old entry said");
    stale[1]["payload"] = json!("and its payload");
    let file = rig.entries_file("erased", &stale);
    let bundle = rig.export("erased", Some(&file));
    let (outcome, seen) = run(&bundle, Some(&trust), false, false);
    assert_eq!(outcome.exit, 0, "{}", said(&outcome));
    assert_eq!(seen.len(), 4);
    assert!(
        seen[1].1.starts_with("payload_unverifiable"),
        "{}",
        seen[1].1
    );
    assert!(
        seen[1].1.contains("intent and payload"),
        "the label names intent with the payload: {}",
        seen[1].1
    );
    assert!(seen[0].1.starts_with("verified"));

    // The clear columns of the erased row are still compared.
    let mut moved = stale;
    moved[1]["timestamp_ns"] = json!(moved[1]["timestamp_ns"].as_i64().expect("ts") + 1);
    let file = rig.entries_file("erased-moved", &moved);
    let bundle = rig.export("erased-moved", Some(&file));
    let (outcome, seen) = run(&bundle, Some(&trust), false, false);
    assert_eq!(outcome.exit, 1, "{}", said(&outcome));
    assert!(
        said(&outcome).contains("evidence_entry_mismatch"),
        "{}",
        said(&outcome)
    );
    assert_eq!(seen.len(), 1);
}

#[test]
fn entries_that_are_not_a_strictly_increasing_run_reject_the_bundle_before_any_replay() {
    let (rig, frames) = host_with_rows(4);
    let e = entries_of(&rig, &frames);
    let trust = rig.trust();
    let bundle_of = |name: &str, entries: &[Value]| {
        let file = rig.entries_file(name, entries);
        rig.export(name, Some(&file))
    };

    let swapped = bundle_of("swapped", &[e[1].clone(), e[0].clone(), e[2].clone()]);
    let (outcome, seen) = run(&swapped, Some(&trust), false, false);
    assert_eq!(outcome.exit, 1, "{}", said(&outcome));
    assert!(
        said(&outcome).contains("evidence_entry_order"),
        "{}",
        said(&outcome)
    );
    assert!(
        seen.is_empty(),
        "sorted, not rejected, would replay entries"
    );

    let repeated = bundle_of(
        "repeated",
        &[e[0].clone(), e[1].clone(), e[1].clone(), e[2].clone()],
    );
    let (outcome, seen) = run(&repeated, Some(&trust), false, false);
    assert_eq!(outcome.exit, 1, "{}", said(&outcome));
    assert!(
        said(&outcome).contains("evidence_entry_duplicate"),
        "{}",
        said(&outcome)
    );
    assert!(seen.is_empty());

    let gappy = bundle_of("gappy", &[e[0].clone(), e[3].clone()]);
    let (outcome, seen) = run(&gappy, Some(&trust), false, false);
    assert_eq!(
        outcome.exit,
        0,
        "an omission is reported, not refused: {}",
        said(&outcome)
    );
    assert_eq!(seen.len(), 2);
    assert!(
        said(&outcome).contains("omit rows 1 to 2"),
        "the omission inside the span is reported: {}",
        said(&outcome)
    );
}

#[test]
fn a_row_held_at_backfill_is_labelled_and_a_later_row_is_original() {
    let rig = Rig::new();
    let before = rig.append(4);
    rig.start();
    rig.settle();
    let after = rig.append(2);
    rig.settle();
    let file = rig.entries_file("held", &[rig.entry(&before[0]), rig.entry(&after[0])]);
    let bundle = rig.export("bundle", Some(&file));
    let (outcome, seen) = run(&bundle, Some(&rig.trust()), false, false);
    assert_eq!(outcome.exit, 0, "{}", said(&outcome));
    assert!(seen[0].1.contains("held_at_backfill"), "{}", seen[0].1);
    assert!(
        seen[0].1.contains("pre-upgrade redaction"),
        "the label says the bytes may not be the original: {}",
        seen[0].1
    );
    assert!(
        seen[1].1.starts_with("verified (original)"),
        "{}",
        seen[1].1
    );
}

#[test]
fn an_evidence_bundle_without_a_trust_file_is_refused_with_2_and_replays_nothing() {
    let (rig, frames) = host_with_rows(3);
    let file = rig.entries_file("entries", &entries_of(&rig, &frames));
    let bundle = rig.export("bundle", Some(&file));
    let (outcome, seen) = run(&bundle, None, true, true);
    assert_eq!(outcome.exit, 2, "{}", said(&outcome));
    assert!(
        said(&outcome).contains("No signature was checked"),
        "the refusal says signatures were not checked: {}",
        said(&outcome)
    );
    assert!(seen.is_empty());
}

#[test]
fn an_evidence_bundle_without_entries_has_nothing_to_replay() {
    let (rig, _) = host_with_rows(3);
    let bundle = rig.export("bundle", None);
    let (outcome, seen) = run(&bundle, Some(&rig.trust()), false, false);
    assert_eq!(outcome.exit, 2, "{}", said(&outcome));
    assert!(
        said(&outcome).contains("nothing to replay"),
        "{}",
        said(&outcome)
    );
    assert!(seen.is_empty());
}

#[test]
fn the_tar_and_tar_gz_forms_replay_like_the_directory() {
    let (rig, frames) = host_with_rows(4);
    let file = rig.entries_file("entries", &entries_of(&rig, &frames));
    let trust = rig.trust();
    let dir = rig.export("form-dir", Some(&file));
    let (reference, _) = run(&dir, Some(&trust), false, false);
    assert_eq!(reference.exit, 0, "{}", said(&reference));
    for name in ["form.tar", "form.tar.gz"] {
        let archive = rig.export(name, Some(&file));
        let (outcome, seen) = run(&archive, Some(&trust), false, false);
        assert_eq!(outcome.exit, 0, "{name}: {}", said(&outcome));
        assert_eq!(seen.len(), 4, "{name}");
        assert_eq!(outcome.trace, reference.trace, "{name}");
    }
}

#[test]
fn a_bundle_over_an_input_limit_is_refused_with_input_limit_before_any_entry() {
    let (rig, frames) = host_with_rows(3);
    let file = rig.entries_file("entries", &entries_of(&rig, &frames));
    let bundle = rig.export("bundle", Some(&file));
    let trust = rig.trust();
    let tight = |limits: Limits| {
        let mut seen = 0;
        let outcome = replay(
            &Options {
                bundle: bundle.clone(),
                trust: Some(trust.clone()),
                accept_tail: false,
                accept_legacy: false,
                limits,
            },
            &mut |_, _| seen += 1,
        );
        (outcome, seen)
    };
    for (what, limits) in [
        (
            "json_depth",
            Limits {
                json_depth: 1,
                ..Limits::default()
            },
        ),
        (
            "member_bytes",
            Limits {
                member_bytes: 64,
                ..Limits::default()
            },
        ),
        (
            "receipts",
            Limits {
                receipts: 0,
                ..Limits::default()
            },
        ),
        (
            "tar_members",
            Limits {
                tar_members: 2,
                ..Limits::default()
            },
        ),
        (
            "line_bytes",
            Limits {
                line_bytes: 8,
                ..Limits::default()
            },
        ),
    ] {
        let (outcome, seen) = tight(limits);
        assert_eq!(outcome.exit, 2, "{what}: {}", said(&outcome));
        assert!(
            said(&outcome).contains("input_limit"),
            "{what}: {}",
            said(&outcome)
        );
        assert_eq!(seen, 0, "{what}");
    }
}

/// The reading rules of the standalone verifier hold in replay: an archive or a member it refuses
/// is refused here, as an input that cannot be run (exit 2), before any entry.
#[test]
fn an_archive_or_member_the_verifier_refuses_is_refused_by_replay_before_any_entry() {
    let (rig, frames) = host_with_rows(4);
    let file = rig.entries_file("entries", &entries_of(&rig, &frames));
    let trust = rig.trust();

    // Bytes after the end of the archive, and a member name nobody listed.
    let clean = rig.export("strict.tar", Some(&file));
    let mut bytes = std::fs::read(&clean).expect("tar");
    bytes.extend_from_slice(b"trailing data");
    let trailing = rig.dir.path().join("trailing.tar");
    std::fs::write(&trailing, &bytes).expect("write");
    let (outcome, seen) = run(&trailing, Some(&trust), false, false);
    assert_eq!(outcome.exit, 2, "{}", said(&outcome));
    assert!(
        said(&outcome).contains("after the end"),
        "{}",
        said(&outcome)
    );
    assert!(seen.is_empty());

    let mut unknown = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_ustar();
    header.set_size(1);
    header.set_mode(0o644);
    header.set_cksum();
    unknown
        .append_data(&mut header, "stray.txt", &b"x"[..])
        .expect("append");
    let stray = rig.dir.path().join("stray.tar");
    std::fs::write(&stray, unknown.into_inner().expect("tar")).expect("write");
    let (outcome, seen) = run(&stray, Some(&trust), false, false);
    assert_eq!(outcome.exit, 2, "{}", said(&outcome));
    assert!(seen.is_empty());

    // A pax extended header is not a regular file: the walker refuses it without reading it whole.
    let mut pax = tar::Builder::new(Vec::new());
    pax.append_pax_extensions([("path", &b"long"[..])])
        .expect("pax");
    let pax_path = rig.dir.path().join("pax.tar");
    std::fs::write(&pax_path, pax.into_inner().expect("tar")).expect("write");
    let (outcome, seen) = run(&pax_path, Some(&trust), false, false);
    assert_eq!(outcome.exit, 2, "{}", said(&outcome));
    assert!(seen.is_empty());

    // A key repeated in a signed member is refused where the verifier refuses it.
    let dir = rig.export("dup-key", Some(&file));
    let rows = std::fs::read_to_string(dir.join("rows.jsonl")).expect("rows");
    let first = rows.lines().next().expect("a row");
    let doubled = first.replacen("{\"", "{\"index\":0,\"index\":0,\"", 1);
    let rewritten = rows.replacen(first, &doubled, 1);
    rig.rewrite(&dir, &[("rows.jsonl", rewritten.into_bytes())]);
    let (outcome, seen) = run(&dir, Some(&trust), false, false);
    assert_eq!(outcome.exit, 2, "{}", said(&outcome));
    assert!(
        said(&outcome).contains("repeated object key"),
        "{}",
        said(&outcome)
    );
    assert!(seen.is_empty());
}

/// Two more reading rules of the verifier: a line of `unreceipted.jsonl` is exactly `{"id": n}`, and
/// the zero padding after the end of an archive is bounded by the total-bytes limit.
#[test]
fn an_unreceipted_line_with_another_key_and_unbounded_padding_are_refused() {
    let (rig, frames) = host_with_rows(4);
    let file = rig.entries_file("entries", &entries_of(&rig, &frames));
    let trust = rig.trust();

    let dir = rig.export("extra-key", Some(&file));
    rig.rewrite(
        &dir,
        &[("unreceipted.jsonl", b"{\"id\":1,\"extra\":2}\n".to_vec())],
    );
    let (outcome, seen) = run(&dir, Some(&trust), false, false);
    assert_eq!(outcome.exit, 1, "{}", said(&outcome));
    assert!(
        said(&outcome).contains("evidence_index_unreadable"),
        "{}",
        said(&outcome)
    );
    assert!(seen.is_empty());

    let tar = rig.export("padded.tar", Some(&file));
    let mut bytes = std::fs::read(&tar).expect("tar");
    bytes.extend(std::iter::repeat(0u8).take(3 << 20));
    let padded = rig.dir.path().join("padded-long.tar");
    std::fs::write(&padded, bytes).expect("write");
    let limits = Limits {
        total_bytes: 1 << 20,
        ..Limits::default()
    };
    let outcome = replay(
        &Options {
            bundle: padded,
            trust: Some(trust),
            accept_tail: false,
            accept_legacy: false,
            limits,
        },
        &mut |_, _| {},
    );
    assert_eq!(outcome.exit, 2, "{}", said(&outcome));
    assert!(said(&outcome).contains("input_limit"), "{}", said(&outcome));
}
