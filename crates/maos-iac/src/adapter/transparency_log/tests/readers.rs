//! The readers of `leaf_and_tree.scrub.lookups_after_scrub.audit_in_36_2_B`, one test each, at the
//! point where the reader meets the log: the adapter query it calls. A full-body-scrubbed row is
//! still found by frame id, insertion id, kind, pid, boot nonce and time, and no longer by intent,
//! correlation id, endpoint or token. A reader that selects by an erased column never meets the
//! row; a reader that selects by a kept column meets a row with the scrub constants. Each test
//! compares what the reader gets from a row scrubbed now with what it got before this story, when
//! only the body was replaced by the tombstone and the columns stayed.

use super::live::assert_scrubbed;
use super::*;

/// What a scrub did before this story: the body became the tombstone, the columns stayed.
fn legacy_tombstone(fx: &Fx, frame: &[u8; 16]) {
    let body = br#"{"redacted":true,"reason":"gdpr-forget","original_kind":3}"#;
    fx.log
        .inner
        .lock()
        .conn
        .execute(
            "UPDATE transparency_log SET payload_redacted = ?1 WHERE frame_id = ?2",
            rusqlite::params![body.as_slice(), frame.as_slice()],
        )
        .expect("legacy scrub");
}

fn by_correlation(fx: &Fx, correlation: &str) -> Vec<TransparencyLogEntry> {
    fx.log
        .query_frames(FrameFilter {
            correlation_id: Some(correlation.to_owned()),
            ..Default::default()
        })
        .expect("query")
}

/// Reader 1: the admission owner map of the forget sweep (`erasure_sweep.rs`, `load_admissions`).
/// A scrubbed kind 7 `lifecycle.load` row keeps its intent (contract v1.6.1), so the map still
/// meets it and answers as it did for a tombstone body.
#[test]
fn the_admission_owner_map_keeps_meeting_a_scrubbed_load_row() {
    let load = |kind: i64, intent: &str| Row {
        token: None,
        ..Row::sentinel(1)
            .kind(kind)
            .intent(intent)
            .payload(r#"{"lifecycle_event":"Load","spirit_id":"spirit-a","spirit_pid":7}"#)
    };
    let distillate = Row::sentinel(2)
        .kind(11)
        .payload(r#"{"summary":"x","source_log_ref":[]}"#);
    let answer = |fx: &Fx| {
        let (frames, gaps) = fx
            .log
            .distillates_written_by_identity("spirit-a")
            .expect("owner");
        (frames.len(), gaps)
    };
    let legacy = |kind: i64, intent: &str| {
        let fx = Fx::dormant();
        let row = load(kind, intent);
        fx.put(&row);
        fx.put(&distillate);
        legacy_tombstone(&fx, &row.frame_id);
        answer(&fx)
    };
    // 1. The columns are the constants, the intent stays, the body is the tombstone.
    let fx = Fx::dormant();
    let admission = load(7, "lifecycle.load");
    fx.put(&admission);
    fx.put(&distillate);
    assert_eq!(
        answer(&fx).0,
        1,
        "before any scrub the spirit owns the distillate"
    );
    fx.log
        .scrub_frame_body(admission.frame_id, 7, "gdpr-forget")
        .expect("scrub");
    let stored = fx.stored(&admission.frame_id);
    assert_eq!((stored.from.as_str(), stored.to.as_str()), ("", ""));
    assert_eq!(
        (stored.token.clone(), stored.correlation.clone()),
        (None, None)
    );
    assert_eq!(stored.intent, "lifecycle.load");
    assert!(TransparencyLogAdapter::is_kernel_tombstone(&stored.payload));
    // 2. The owner map meets it, as it met a tombstone body: no gap, and the forget completes.
    assert_eq!(answer(&fx), legacy(7, "lifecycle.load"));
    assert_eq!(answer(&fx), (0, vec![]));
    fx.log
        .scrub_forget_frames(PRINCIPAL)
        .expect("the forget completes");
    // A row of the same kind and intent that carries a token is no admission row, before or after a scrub.
    let fx_token = Fx::dormant();
    let tokened = Row {
        token: Some(vec![7; 16]),
        ..load(7, "lifecycle.load")
    };
    fx_token.put(&tokened);
    fx_token.put(&distillate);
    let before = answer(&fx_token);
    fx_token
        .log
        .scrub_frame_body(tokened.frame_id, 7, "gdpr-forget")
        .expect("scrub");
    assert_eq!(fx_token.stored(&tokened.frame_id).intent, "frame.scrubbed");
    assert_eq!(answer(&fx_token), before);
    // 3. Kind 19 behaves as before.
    let fx19 = Fx::dormant();
    let admitted = load(19, "spirit.admitted");
    fx19.put(&admitted);
    fx19.put(&distillate);
    fx19.log
        .scrub_frame_body(admitted.frame_id, 19, "gdpr-forget")
        .expect("scrub");
    assert_eq!(answer(&fx19), legacy(19, "spirit.admitted"));
    // 4. Another kind 7 row gets the constant and is not met by the map.
    let fx7 = Fx::dormant();
    let other = load(7, "capability.use");
    fx7.put(&other);
    fx7.log
        .scrub_frame_body(other.frame_id, 7, "gdpr-forget")
        .expect("scrub");
    assert_eq!(fx7.stored(&other.frame_id).intent, "frame.scrubbed");
    fx7.put(&distillate);
    assert_eq!(answer(&fx7).0, 0);
    // 5. A repeat scrub writes the same values, and no sentinel is left in the row's bytes.
    let before = fx.stored(&admission.frame_id);
    fx.log
        .scrub_frame_body(admission.frame_id, 7, "gdpr-forget")
        .expect("again");
    assert_eq!(fx.stored(&admission.frame_id), before);
    let bytes = std::fs::read(&fx.db).expect("file");
    for needle in [
        format!("{FROM}-1"),
        format!("{TO}-1"),
        format!("{CORRELATION}-1"),
    ] {
        assert!(
            !bytes.windows(needle.len()).any(|w| w == needle.as_bytes()),
            "{needle}"
        );
    }
}

/// Reader 2: delegation recovery (`maos-bin delegation.rs` `seen_by_id`): the recovery row first,
/// the log row second.
#[test]
fn delegation_recovery_answers_from_its_own_table_and_the_log_row_alone_no_longer_authorises() {
    let fx = Fx::dormant();
    let routed = Row {
        kind: FrameKind::TaskAssign as i64,
        from: "origin-spirit".into(),
        to: "dest-spirit".into(),
        correlation: Some("maos-delegation:v1:outgoing:route".into()),
        ..Row::sentinel(1)
    };
    fx.put(&routed);
    fx.log
        .inner
        .lock()
        .conn
        .execute(
            DELEGATION_RECOVERY_INSERT_SQL,
            rusqlite::params![
                routed.frame_id.as_slice(),
                42_i64,
                routed.from,
                routed.to,
                "outgoing",
                routed.correlation,
                routed.kind,
                routed.origin
            ],
        )
        .expect("recovery row");
    let before = fx
        .log
        .query_delegation_recovery_by_id(routed.frame_id)
        .expect("row");
    fx.log
        .scrub_frame_body(routed.frame_id, routed.kind, "gdpr-forget")
        .expect("scrub");
    let after = fx
        .log
        .query_delegation_recovery_by_id(routed.frame_id)
        .expect("row");
    assert_eq!(before, after, "the recovery table is outside the scrub");
    assert_eq!(
        after.expect("kept").correlation_id,
        "maos-delegation:v1:outgoing:route"
    );
    let log_row = fx
        .log
        .query_frame_by_id(routed.frame_id)
        .expect("lookup")
        .expect("row");
    assert_eq!(
        (log_row.from_spirit_id.as_str(), log_row.correlation_id),
        ("", None)
    );
}

/// Reader 3: task and ask threads (`maos-bin directed_task.rs` `read_back`, `find_key`): rows by
/// correlation id, then the body.
#[test]
fn a_task_thread_finds_no_record_for_a_scrubbed_row_as_it_finds_none_for_a_tombstone() {
    let accepted = |fx: &Fx| -> Option<String> {
        by_correlation(fx, "task:T1")
            .into_iter()
            .find(|row| row.intent == "task.T1:accepted")
            .and_then(|row| serde_json::from_slice::<serde_json::Value>(&row.payload_redacted).ok())
            .and_then(|body| body["spirit_id"].as_str().map(str::to_owned))
    };
    for new_scrub in [false, true] {
        let fx = Fx::dormant();
        let row = Row {
            correlation: Some("task:T1".into()),
            ..Row::sentinel(1)
                .intent("task.T1:accepted")
                .payload(&format!(
                    r#"{{"spirit_id":"spirit-a","note":"{PRINCIPAL}"}}"#
                ))
        };
        fx.put(&row);
        assert_eq!(accepted(&fx).as_deref(), Some("spirit-a"));
        if new_scrub {
            fx.log
                .scrub_frame_body(row.frame_id, 3, "gdpr-forget")
                .expect("scrub");
            assert!(
                by_correlation(&fx, "task:T1").is_empty(),
                "the row is not found by its old correlation"
            );
        } else {
            legacy_tombstone(&fx, &row.frame_id);
        }
        assert_eq!(
            accepted(&fx),
            None,
            "no record either way (new scrub: {new_scrub})"
        );
    }
}

/// Reader 4: the forget replay key and the A2A send owner (`operator_door.rs`): the completion row
/// by correlation id. The row keeps its key while nothing scrubs it, and once a forget does, the
/// lookup finds nothing and the forget runs again.
#[test]
fn the_forget_replay_lookup_finds_the_completion_row_until_another_forget_scrubs_it() {
    let fx = Fx::dormant();
    let completion = Row {
        correlation: Some("operator.forget.replay:abc123".into()),
        ..Row::sentinel(1)
            .intent("operator.forget.op1:completed")
            .payload(&format!(
                r#"{{"status":"erased","also":"{}"}}"#,
                super::sealed::OTHER
            ))
    };
    fx.put(&completion);
    // The forget of PRINCIPAL does not select it: its body does not name PRINCIPAL.
    fx.log.scrub_forget_frames(PRINCIPAL).expect("forget");
    assert_eq!(
        by_correlation(&fx, "operator.forget.replay:abc123").len(),
        1,
        "the replay still answers"
    );
    assert_eq!(
        fx.stored(&completion.frame_id).intent,
        "operator.forget.op1:completed"
    );
    // A forget of the other principal selects it; its key is gone and the forget would run again.
    fx.log
        .scrub_forget_frames(super::sealed::OTHER)
        .expect("forget");
    assert_scrubbed(&fx.stored(&completion.frame_id));
    assert!(by_correlation(&fx, "operator.forget.replay:abc123").is_empty());
}

/// Reader 5: cohort digest reconciliation by correlation (`reconcile_correlated_frames`).
#[test]
fn a_scrubbed_row_drops_out_of_a_correlated_timeline_and_a_tombstone_stayed_in_it() {
    let team = maos_domain::team::TeamId::new("team-a").expect("team");
    let timeline = |fx: &Fx| {
        reconcile_correlated_frames(&[(&team, &fx.log)], "digest:42")
            .expect("reconcile")
            .len()
    };
    let row = Row {
        correlation: Some("digest:42".into()),
        ..Row::sentinel(1)
    };
    let fx = Fx::dormant();
    fx.put(&row);
    fx.put(&Row {
        correlation: Some("digest:42".into()),
        ..Row::sentinel(2).payload("nobody")
    });
    assert_eq!(timeline(&fx), 2);
    fx.log
        .scrub_frame_body(row.frame_id, 3, "gdpr-forget")
        .expect("scrub");
    assert_eq!(
        timeline(&fx),
        1,
        "the scrubbed row is not met; the other row is"
    );
}

/// Reader 6: retract authority by `from_spirit_id` (`spirit_session.rs`).
#[test]
fn a_retract_of_a_scrubbed_frame_finds_no_author() {
    let author = |new_scrub: bool| -> String {
        let fx = Fx::dormant();
        let row = Row::sentinel(1);
        fx.put(&row);
        if new_scrub {
            fx.log
                .scrub_frame_body(row.frame_id, 3, "gdpr-forget")
                .expect("scrub");
        } else {
            legacy_tombstone(&fx, &row.frame_id);
        }
        fx.log
            .query_frame_by_id(row.frame_id)
            .expect("lookup")
            .expect("still found by frame id")
            .from_spirit_id
    };
    assert_eq!(
        author(false),
        format!("{FROM}-1"),
        "before: the author stayed on a tombstone"
    );
    assert_eq!(
        author(true),
        "",
        "now: no spirit is the author, so no spirit may retract it"
    );
}

/// Reader 7: the readers that select by intent (`launch_preflight.rs` yank rows, `purge.rs` counts,
/// `main.rs` smoke, `cross_team_crossing.rs` provenance, `iac_source.rs` projection).
#[test]
fn a_reader_that_selects_by_intent_never_meets_a_scrubbed_row() {
    let by_intent = |fx: &Fx, intent: &str| {
        fx.log
            .query_frames(FrameFilter {
                intent: Some(intent.to_owned()),
                ..Default::default()
            })
            .expect("query")
            .len()
    };
    let fx = Fx::dormant();
    let yank = Row::sentinel(1)
        .intent("registry-yank-policy")
        .kind(FrameKind::SpiritRevoked as i64);
    let shell = Row::sentinel(2).intent("shell.turn");
    fx.put(&yank);
    fx.put(&shell);
    assert_eq!(
        (
            by_intent(&fx, "registry-yank-policy"),
            by_intent(&fx, "shell.turn")
        ),
        (1, 1)
    );
    fx.log
        .scrub_frame_body(
            yank.frame_id,
            FrameKind::SpiritRevoked as i64,
            "gdpr-forget",
        )
        .expect("scrub");
    fx.log
        .scrub_frame_body(shell.frame_id, 3, "gdpr-forget")
        .expect("scrub");
    assert_eq!(
        (
            by_intent(&fx, "registry-yank-policy"),
            by_intent(&fx, "shell.turn")
        ),
        (0, 0)
    );
    // By kind they are still there, with the scrub constants and a tombstone body.
    let rows = fx
        .log
        .query_frames(FrameFilter {
            kind: Some(FrameKind::SpiritRevoked),
            ..Default::default()
        })
        .expect("query");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].intent, "frame.scrubbed");
    assert!(TransparencyLogAdapter::is_kernel_tombstone(
        &rows[0].payload_redacted
    ));
    assert_eq!(rows[0].capability_token, None);
}

/// A principal id that occurs only in a header column triggers no scrub.
#[test]
fn a_principal_only_in_a_header_column_is_not_scrubbed() {
    let fx = Fx::dormant();
    let header_only = Row {
        from: PRINCIPAL.to_owned(),
        ..Row::sentinel(1).payload("a body that names nobody")
    };
    fx.put(&header_only);
    fx.log.scrub_forget_frames(PRINCIPAL).expect("forget");
    let stored = fx.stored(&header_only.frame_id);
    assert_eq!(stored.from, PRINCIPAL, "the id stays in the database");
    assert_eq!(stored.payload, header_only.payload);
}
