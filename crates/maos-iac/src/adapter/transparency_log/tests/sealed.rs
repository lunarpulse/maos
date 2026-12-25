//! The sealed scrub: refusal without keys, the receipted replacement, and what it never touches.

use super::live::assert_scrubbed;
use super::*;

pub(super) const OTHER: &str = "other-principal-41aa@example.org";

/// One segment holding four rows and a live row after it: the forget intent of `PRINCIPAL`.
pub(super) struct Sealed {
    pub fx: Fx,
    /// Kind 3 body naming the principal: a full-body scrub.
    pub full: Row,
    /// Kind 11 distillate naming the principal: a full-body scrub and a redistill request.
    pub distillate: Row,
    /// Kind 3 body naming nobody: untouched.
    pub kept: Row,
    /// Kind 29 naming the principal and another principal: a dimensional scrub.
    pub dimensional: Row,
    pub intent: Row,
}

impl Sealed {
    /// The same files under a restarted Host.
    pub fn restart(self) -> Self {
        self.restart_as(true, true)
    }

    /// As [`Self::restart`], with the sealer and the evidence key installed or not.
    pub fn restart_as(self, with_sealer: bool, with_signer: bool) -> Self {
        let Sealed {
            fx,
            full,
            distillate,
            kept,
            dimensional,
            intent,
        } = self;
        Sealed {
            fx: fx.restart_as(with_sealer, with_signer),
            full,
            distillate,
            kept,
            dimensional,
            intent,
        }
    }
}

pub(super) fn with_segment(active: bool) -> Sealed {
    let fx = if active { Fx::active() } else { Fx::dormant() };
    let full = Row::sentinel(1);
    let distillate = Row::sentinel(2).kind(11).payload(&format!(
        r#"{{"summary":"about {PRINCIPAL}","source_log_ref":[]}}"#
    ));
    let kept = Row::sentinel(3).payload("nothing about anyone");
    let dimensional = Row::sentinel(4).kind(29).payload(&format!(
        r#"{{"principal_id":"{PRINCIPAL}","task_ref":"{OTHER}","provider":"p","model":"m"}}"#
    ));
    let intent = Row {
        kind: FrameKind::Decision as i64,
        ..Row::sentinel(5)
            .intent("principal.forget.intent")
            .payload(&format!(
                r#"{{"principal_hex":"{}","reason":"test"}}"#,
                TransparencyLogAdapter::grouped_hex(PRINCIPAL.as_bytes())
            ))
            .kernel()
    };
    for row in [&full, &distillate, &kept, &dimensional, &intent] {
        fx.put(row);
    }
    if active {
        fx.cycle();
    }
    fx.rotate(4);
    Sealed {
        fx,
        full,
        distillate,
        kept,
        dimensional,
        intent,
    }
}

/// Everything a refused sealed scrub must leave exactly as it was.
#[allow(clippy::type_complexity)]
fn untouched_snapshot(fx: &Fx) -> (Vec<(String, Vec<u8>)>, Vec<String>, Vec<i64>) {
    let counts = if fx.count("SELECT count(*) FROM sqlite_master WHERE name = 'tlog_state'") == 1 {
        let state = fx.state();
        vec![
            state.mutation_epoch,
            state.registry_generation,
            state.store_bytes,
            fx.count("SELECT count(*) FROM tlog_receipt"),
            fx.count("SELECT count(*) FROM tlog_shred"),
            fx.count("SELECT count(*) FROM tlog_salt"),
            fx.count("SELECT count(*) FROM tlog_unreceipted"),
        ]
    } else {
        Vec::new()
    };
    (fx.segment_files(), fx.live_dump(), counts)
}

#[test]
fn a_sealed_scrub_without_its_keys_is_refused_before_any_change() {
    for case in ["no sealer", "no evidence key", "evidence key removed"] {
        let Sealed { mut fx, .. } = with_segment(true);
        match case {
            "no sealer" => fx = fx.restart_as(false, true),
            "no evidence key" => fx = fx.restart_as(true, false),
            _ => fx.signer.available.store(false, Ordering::SeqCst),
        }
        let before = untouched_snapshot(&fx);
        let refused = fx.log.scrub_forget_frames(PRINCIPAL);
        assert!(refused.is_err(), "{case}: the sealed scrub is refused");
        assert_eq!(untouched_snapshot(&fx), before, "{case}: nothing changed");
        assert_eq!(
            fx.count("SELECT count(*) FROM transparency_log WHERE intent IN ('distillate.redistill.requested', 'distillate.redacted', 'frame.redacted')"),
            0,
            "{case}: no request and no marker"
        );
        assert_eq!(
            fx.count("SELECT count(*) FROM sqlite_master WHERE name = 'tlog_op'"),
            1
        );
        assert_eq!(
            fx.count("SELECT count(*) FROM tlog_op"),
            0,
            "{case}: no operation record"
        );
        assert!(
            !fx.segment_files()
                .iter()
                .any(|(name, _)| name.contains("resealing")),
            "{case}: no staged file"
        );
    }
    // A dormant log needs no evidence key, only the sealer.
    let Sealed { fx, .. } = with_segment(false);
    let fx = fx.restart_as(false, false);
    let before = untouched_snapshot(&fx);
    assert!(fx.log.scrub_forget_frames(PRINCIPAL).is_err());
    assert_eq!(untouched_snapshot(&fx), before);
    assert_eq!(
        fx.count("SELECT count(*) FROM sqlite_master WHERE name LIKE 'tlog\\_%' ESCAPE '\\'"),
        0
    );
}

/// Every claim of a finished sealed scrub of the `with_segment` fixture.
pub(super) fn assert_finished(s: &Sealed, root: [u8; 32]) {
    let fx = &s.fx;
    // The file holds the receipted replacement of each target and the old values of nothing else.
    for (row, id) in [(&s.full, 1), (&s.distillate, 2)] {
        assert_scrubbed(&fx.stored(&row.frame_id));
        let receipts = fx.receipts(id);
        assert_eq!(receipts.len(), 1, "row {id}");
        assert_eq!(
            receipts[0].1["replacement_sha256"],
            sha256_hex(&fx.stored(&row.frame_id).payload)
        );
        assert_eq!(receipts[0].1["scrub_seq"], "1");
        assert_ne!(
            receipts[0].1["pc"], "none",
            "a leafed row carries its commitment"
        );
    }
    let dimensional = fx.stored(&s.dimensional.frame_id);
    let body = String::from_utf8_lossy(&dimensional.payload).into_owned();
    assert!(!body.contains(PRINCIPAL) && body.contains(OTHER), "{body}");
    assert_eq!(
        dimensional.from, s.dimensional.from,
        "a dimensional scrub keeps the columns"
    );
    assert_eq!(dimensional.intent, s.dimensional.intent);
    assert_eq!(
        fx.receipts(4)[0].1["replacement_sha256"],
        sha256_hex(&dimensional.payload)
    );
    let kept = fx.stored(&s.kept.frame_id);
    assert_eq!(
        (kept.from.as_str(), kept.payload.as_slice()),
        (s.kept.from.as_str(), s.kept.payload.as_slice())
    );
    assert!(fx.receipts(3).is_empty());
    // The registry, the manifest and the file agree.
    let segment = fx.log.segment_registry().expect("registry").remove(0);
    let dir = fx.log.segments_dir.clone().expect("dir");
    let manifest = std::fs::read(dir.join(segment.manifest_name())).expect("manifest");
    assert_eq!(segment.manifest_sha256, sha256_hex(&manifest));
    let file = std::fs::read(dir.join(segment.file_name())).expect("segment");
    let named: serde_json::Value = serde_json::from_slice(&manifest).expect("json");
    assert_eq!(
        named["file_sha256"],
        sha256_hex(&file),
        "the manifest names this file"
    );
    assert_eq!(
        named["scrubbed_frame_ids"].as_array().map(Vec::len),
        Some(3)
    );
    // The operation record is gone, the request and the markers are there exactly once.
    assert_eq!(fx.count("SELECT count(*) FROM tlog_op"), 0);
    assert_eq!(
        fx.count(
            "SELECT count(*) FROM transparency_log WHERE intent = 'distillate.redistill.requested'"
        ),
        1
    );
    assert_eq!(
        fx.count("SELECT count(*) FROM transparency_log WHERE intent = 'frame.redacted'"),
        2
    );
    assert_eq!(
        fx.count("SELECT count(*) FROM transparency_log WHERE intent = 'distillate.redacted'"),
        1
    );
    assert!(!fx
        .segment_files()
        .iter()
        .any(|(name, _)| name.contains("resealing")));
    // The tree did not move.
    assert_eq!(fx.recomputed_root(), root);
    let state = fx.state();
    assert_eq!(state.signed_root, Some(root));
}

#[test]
fn a_sealed_scrub_leaves_exactly_the_replacement_its_receipts_name() {
    let s = with_segment(true);
    let before = s.fx.state();
    let root = before.signed_root.expect("head");
    let (distillates, frames, requests, held, malformed) =
        s.fx.log.scrub_forget_frames(PRINCIPAL).expect("forget");
    assert_eq!((distillates.len(), frames.len(), requests.len()), (1, 2, 1));
    assert!(held.is_empty() && malformed.is_empty());
    assert_finished(&s, root);
    let after = s.fx.state();
    // One bump for each of the three rows in the first transaction, one at the end.
    assert_eq!(after.mutation_epoch, before.mutation_epoch + 4);
    assert_eq!(after.registry_generation, before.registry_generation + 1);
    // The marker of the distillate names the forget intent, never the principal (OD-14 A).
    let marker: String = s.fx
        .reader()
        .query_row(
            "SELECT CAST(payload_redacted AS TEXT) FROM transparency_log WHERE intent = 'distillate.redacted'",
            [],
            |r| r.get(0),
        )
        .expect("marker");
    let marker: serde_json::Value = serde_json::from_str(&marker).expect("json");
    assert!(marker.get("principal_id").is_none(), "{marker}");
    let intent_id =
        s.fx.reader()
            .query_row(
                "SELECT frame_id FROM transparency_log WHERE intent = 'principal.forget.intent'",
                [],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .expect("intent");
    assert_eq!(
        marker["forget_intent_id"],
        format_frame_id_hex(&intent_id.try_into().expect("16 bytes"))
    );
    // The windows after the scrub leaf the same tree.
    s.fx.cycle();
    assert_eq!(
        s.fx.recomputed_root(),
        s.fx.state().signed_root.expect("head")
    );
}

/// The forget's own records survive a sealed scrub that finds their text, and the ordinary row
/// next to them does not.
#[test]
fn a_forget_record_is_never_a_sealed_scrub_target() {
    let fx = Fx::dormant();
    let ordinary = Row::sentinel(1);
    let protected: Vec<Row> = [
        "principal.forget",
        "principal.forget.held",
        "distillate.redacted",
        "principal.uninstall.frame_sweep_complete",
    ]
    .iter()
    .enumerate()
    .map(|(i, intent)| Row::sentinel(10 + i as u8).intent(intent))
    .collect();
    fx.put(&ordinary);
    for row in &protected {
        fx.put(row);
    }
    fx.rotate(5);
    fx.log.scrub_forget_frames(PRINCIPAL).expect("forget");
    assert_scrubbed(&fx.stored(&ordinary.frame_id));
    for row in &protected {
        let stored = fx.stored(&row.frame_id);
        assert_eq!(
            (stored.intent.as_str(), stored.payload.as_slice()),
            (row.intent.as_str(), row.payload.as_slice())
        );
    }
}

#[test]
fn a_dormant_sealed_scrub_is_complete_and_leaves_no_tree_store_but_the_operation_record_table() {
    let s = with_segment(false);
    s.fx.log.scrub_forget_frames(PRINCIPAL).expect("forget");
    assert_scrubbed(&s.fx.stored(&s.full.frame_id));
    assert_scrubbed(&s.fx.stored(&s.distillate.frame_id));
    let names: Vec<String> = {
        let conn = s.fx.reader();
        let mut st = conn
            .prepare("SELECT name FROM sqlite_master WHERE name LIKE 'tlog\\_%' ESCAPE '\\' ORDER BY name")
            .unwrap();
        st.query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    };
    assert_eq!(
        names,
        ["tlog_op"],
        "tlog_op alone (story_rulings_v1_6_0.r2_dormant_tlog_op)"
    );
    assert_eq!(s.fx.count("SELECT count(*) FROM tlog_op"), 0);
    assert_eq!(
        s.fx.count("SELECT count(*) FROM transparency_log WHERE intent = 'frame.redacted'"),
        2
    );
}
