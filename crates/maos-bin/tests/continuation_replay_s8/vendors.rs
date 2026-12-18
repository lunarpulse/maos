//! Digest-only replay of the vendor tool turns: each kind's recording keeps its kind, digest and
//! length and nothing else, is served strictly and offline, and its stand-in handle is refused
//! by every live path and every replay provider before a reservation or a transport call.

use super::*;

use maos_domain::ports::inference::InferenceOptions;

/// A live turn of `v` recorded as evidence, with the marker planted in the artifact.
struct VendorRecording {
    entries: Vec<ReplayEntry>,
    report: maos_bin::continuation_tracer::TurnReport,
    artifact: Vec<u8>,
}

const ARTIFACT_MARKER: &str = "ARTIFACT-MARKER-77c1";

fn recorded_turn(v: Vendor) -> VendorRecording {
    let world = World::new();
    let mut reply: Value = serde_json::from_str(v.first_reply()).unwrap();
    let artifact_of = |reply: &Value| match v {
        Vendor::OpenAi => reply["output"].clone(),
        Vendor::Gemini => reply["candidates"][0]["content"].clone(),
        Vendor::Kimi => reply["choices"][0]["message"].clone(),
    };
    match v {
        Vendor::OpenAi => reply["output"][0]["encrypted_content"] = json!(ARTIFACT_MARKER),
        Vendor::Gemini => {
            reply["candidates"][0]["content"]["parts"][0]["thoughtSignature"] =
                json!(ARTIFACT_MARKER)
        }
        Vendor::Kimi => {
            reply["choices"][0]["message"]["reasoning_content"] = json!(ARTIFACT_MARKER)
        }
    }
    let transport = Counting::with(&[&reply.to_string(), v.final_reply()]);
    let recorder = Arc::new(ContinuationRecorder::new(
        world.port_as(v.id(), v.driver(&transport)),
    ));
    let tracer = Tracer::new(
        recorder.clone(),
        registry_authority(Arc::clone(&world.registry)),
        Calendar::new(false),
    );
    let token = world.owned_token_for(v.id(), "alice", "task-1");
    let report = tracer.run(&v.spec(), &token).expect("the live turn");
    VendorRecording {
        entries: recorder.finish().expect("a whole record"),
        report,
        artifact: serde_json::to_vec(&artifact_of(&reply)).unwrap(),
    }
}

fn first_for(
    v: Vendor,
    entries: &[ReplayEntry],
) -> (Arc<ContinuationReplayPort>, InferenceRequest) {
    let port = replay_port(entries.to_vec());
    let tracer = offline_tracer(Arc::clone(&port));
    let first = tracer.first_request(&v.spec(), &replay_token()).unwrap();
    (port, first)
}

#[test]
fn vendor_replay_serves_the_recorded_turn_offline_and_matches_the_live_report() {
    for v in VENDORS {
        let recorded = recorded_turn(v);
        assert_eq!(recorded.entries.len(), 2, "{}", v.id());
        assert_eq!(recorded.report.held.kind, v.kind());
        let port = replay_port(recorded.entries.clone());
        let report = offline_tracer(Arc::clone(&port))
            .run(&v.spec(), &replay_token())
            .expect("the replayed turn");
        assert_eq!(
            report,
            recorded.report,
            "{}: replay reproduces the live turn",
            v.id()
        );
        assert_eq!(port.served(), 2);
    }
}

#[test]
fn vendor_replay_evidence_is_kind_digest_and_length_only() {
    for v in VENDORS {
        let recorded = recorded_turn(v);
        let digest: String = Sha256::digest(&recorded.artifact)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let first = recorded.entries[0].evidence_json();
        assert_eq!(first["outcome"], "tool_use");
        assert_eq!(
            first["produced"],
            json!({"kind": v.kind().as_str(), "sha256": digest, "len": recorded.artifact.len()}),
            "{}",
            v.id()
        );
        assert_eq!(first["sent"], Value::Null);
        let second = recorded.entries[1].evidence_json();
        assert_eq!(second["sent"], first["produced"], "{}", v.id());
        for entry in &recorded.entries {
            let shown = format!("{:?} {}", entry, entry.evidence_json());
            for secret in [
                ARTIFACT_MARKER,
                "SYNTHETIC-PLACEHOLDER",
                v.key(),
                "call_synthetic",
                "call-synthetic",
                "weather_synthetic",
            ] {
                assert!(
                    !shown.contains(secret),
                    "{}: evidence carries {secret}",
                    v.id()
                );
            }
        }
    }
}

#[test]
fn vendor_replay_a_changed_digest_plan_or_context_fails_strictly_without_advancing() {
    for v in VENDORS {
        let recorded = recorded_turn(v);
        let (port, first) = first_for(v, &recorded.entries);
        let mut other_prompt = first.clone();
        other_prompt.prompt.push('!');
        assert_eq!(
            drift_of(port.complete(other_prompt)),
            "continuation replay drift at seq 0: prompt"
        );
        let mut other_plan = first.clone();
        other_plan.options.max_tokens = 2048;
        assert_eq!(
            drift_of(port.complete(other_plan)),
            "continuation replay drift at seq 0: plan",
            "{}",
            v.id()
        );
        let mut tool = first.continuation().unwrap().tools()[0].clone();
        tool.description.push('!');
        let other_tools = InferenceRequest::new(
            PID,
            first.capability_token.clone(),
            first.prompt.clone(),
            first.options.clone(),
            first.provider_id.clone(),
            vec![],
        )
        .with_continuation(ContinuationRequest::first_turn(
            first.continuation().unwrap().owner().cloned(),
            None,
            vec![tool],
        ));
        assert_eq!(
            drift_of(port.complete(other_tools)),
            "continuation replay drift at seq 0: context"
        );
        assert_eq!(port.served(), 0, "no refusal advanced the cursor");
        port.complete(first.clone())
            .expect("the exact request is served first");

        let ContinuationOutcome::ToolUse { calls, held } = first
            .continuation()
            .and_then(ContinuationRequest::outcome)
            .cloned()
            .expect("the replay published the tool use")
        else {
            panic!("expected a tool use");
        };
        assert!(held.is_replay_only());
        assert_eq!(held.kind(), v.kind());
        let build = |held: HeldContinuation, content: &str| {
            let ctx = first.continuation().unwrap();
            InferenceRequest::new(
                PID,
                first.capability_token.clone(),
                first.prompt.clone(),
                first.options.clone(),
                first.provider_id.clone(),
                vec![],
            )
            .with_continuation(ContinuationRequest::resumed(
                ctx.owner().cloned(),
                None,
                ctx.tools().to_vec(),
                held,
                vec![ToolResult {
                    tool_use_id: calls[0].id.clone(),
                    content: content.into(),
                    is_error: false,
                }],
            ))
        };
        let recorded_results = r#"{"events":[{"end":"2026-12-19T10:00:00Z","start":"2026-12-19T09:30:00Z","title":"Standup"}]}"#;
        let evidence = held.evidence();
        let mut other_digest = evidence;
        other_digest.digest[0] ^= 1;
        let mut other_len = evidence;
        other_len.len += 1;
        let mut other_kind = evidence;
        other_kind.kind = if v.kind() == ContinuationKind::OpenAiOutputItems {
            ContinuationKind::KimiAssistantMessage
        } else {
            ContinuationKind::OpenAiOutputItems
        };
        for (label, stand_in) in [
            ("digest", other_digest),
            ("length", other_len),
            ("kind", other_kind),
        ] {
            assert_eq!(
                drift_of(port.complete(build(
                    HeldContinuation::replay_only(stand_in),
                    recorded_results
                ))),
                "continuation replay drift at seq 1: continuation evidence",
                "{} {label}",
                v.id()
            );
        }
        assert_eq!(
            drift_of(port.complete(build(held.clone(), "{}"))),
            "continuation replay drift at seq 1: context"
        );
        assert_eq!(port.served(), 1);
        port.complete(build(held, recorded_results))
            .expect("the recorded evidence and results are served");
        assert_eq!(port.served(), 2);
    }
}

#[test]
fn vendor_replay_releases_a_recording_only_to_its_owner_provider_and_pid() {
    for v in VENDORS {
        let recorded = recorded_turn(v);
        for (label, principal, task) in [
            ("another principal", "bob", "task-1"),
            ("another task", "alice", "task-2"),
        ] {
            let port = replay_port_for(recorded.entries.clone(), principal, task);
            let error = offline_tracer_for(Arc::clone(&port), principal, task)
                .run(&v.spec(), &replay_token())
                .expect_err(label);
            assert!(
                matches!(&error, maos_bin::continuation_tracer::TracerError::Port(InferenceError::MalformedResponse(m))
                    if m == "continuation replay drift at seq 0: owner"),
                "{} {label}: {error:?}",
                v.id()
            );
            assert_eq!(port.served(), 0);
        }
        let port = replay_port(recorded.entries.clone());
        let tracer = offline_tracer(Arc::clone(&port));
        let mut other_provider = v.spec();
        other_provider.provider_id = Some("another".into());
        let request = tracer
            .first_request(&other_provider, &replay_token())
            .unwrap();
        assert_eq!(
            drift_of(port.complete(request)),
            "continuation replay drift at seq 0: owner"
        );
        let mut other_pid = tracer.first_request(&v.spec(), &replay_token()).unwrap();
        other_pid.spirit_pid = PID + 1;
        assert_eq!(
            drift_of(port.complete(other_pid)),
            "continuation replay: the request's owner is not authenticated"
        );
        assert_eq!(port.served(), 0);
    }
}

#[test]
fn vendor_replay_only_stand_ins_are_refused_by_every_live_path_before_the_wire() {
    for v in VENDORS {
        let recorded = recorded_turn(v);
        let (port, first) = first_for(v, &recorded.entries);
        port.complete(first.clone())
            .expect("replayed first exchange");
        let ContinuationOutcome::ToolUse { calls, held } = first
            .continuation()
            .and_then(ContinuationRequest::outcome)
            .cloned()
            .unwrap()
        else {
            panic!("expected a tool use");
        };
        assert!(held.is_replay_only());
        assert!(held.bytes().is_empty(), "a stand-in has no bytes");

        let world = World::new();
        let transport = Counting::with(&[]);
        let live = v.driver(&transport);
        let token = world.owned_token_for(v.id(), "alice", "task-1");
        let owner = registry_authority(Arc::clone(&world.registry)).owner_of(&token);
        let ctx = first.continuation().unwrap();
        let build = || {
            InferenceRequest::new(
                PID,
                token.clone(),
                v.spec().prompt,
                InferenceOptions {
                    max_tokens: 1024,
                    ..Default::default()
                },
                Some(v.id().into()),
                vec![],
            )
            .with_continuation(ContinuationRequest::resumed(
                owner.clone(),
                None,
                ctx.tools().to_vec(),
                held.clone(),
                vec![ToolResult {
                    tool_use_id: calls[0].id.clone(),
                    content: "{}".into(),
                    is_error: false,
                }],
            ))
        };
        let req = build();
        match live.check_intent(&req) {
            Err(ProviderError::Serde(message)) => {
                assert_eq!(
                    message,
                    "request refused: continuation replay_only",
                    "{}",
                    v.id()
                )
            }
            other => panic!(
                "{}: expected the replay-only refusal, got {other:?}",
                v.id()
            ),
        }
        assert!(matches!(
            req.continuation().and_then(ContinuationRequest::outcome),
            Some(ContinuationOutcome::Dropped(
                ContinuationRefusal::ReplayOnly
            ))
        ));
        let port = world.port_as(v.id(), live);
        let error = port.complete(build()).expect_err("refused at the port");
        assert!(
            matches!(&error, InferenceError::MalformedResponse(m) if m == "request refused: continuation replay_only"),
            "{} {error:?}",
            v.id()
        );
        assert_eq!(transport.posts(), 0, "{}: nothing was sent", v.id());
    }
}

#[test]
fn vendor_replay_a_billable_refused_exchange_is_recorded_and_reproduced() {
    for v in VENDORS {
        let world = World::new();
        let mut capped: Value = serde_json::from_str(v.first_reply()).unwrap();
        match v {
            Vendor::OpenAi => {
                capped["status"] = json!("incomplete");
                capped["incomplete_details"] = json!({"reason": "max_output_tokens"});
            }
            Vendor::Gemini => capped["candidates"][0]["finishReason"] = json!("MAX_TOKENS"),
            Vendor::Kimi => capped["choices"][0]["finish_reason"] = json!("length"),
        }
        for (label, replies, expected, count) in [
            (
                "output cap",
                vec![capped.to_string()],
                ContinuationRefusal::OutputCapped,
                1usize,
            ),
            (
                "second round",
                vec![v.first_reply().to_owned(), v.first_reply().to_owned()],
                ContinuationRefusal::ToolLoop,
                2usize,
            ),
        ] {
            let refs: Vec<&str> = replies.iter().map(String::as_str).collect();
            let transport = Counting::with(&refs);
            let recorder = Arc::new(ContinuationRecorder::new(
                world.port_as(v.id(), v.driver(&transport)),
            ));
            let tracer = Tracer::new(
                recorder.clone(),
                registry_authority(Arc::clone(&world.registry)),
                Calendar::new(false),
            );
            let token = world.owned_token_for(v.id(), "alice", "task-1");
            let live = tracer.run(&v.spec(), &token).expect_err(label);
            assert!(
                matches!(&live, maos_bin::continuation_tracer::TracerError::Refused(why) if *why == expected),
                "{} {label}: {live:?}",
                v.id()
            );
            let entries = recorder.finish().expect("a whole record");
            assert_eq!(entries.len(), count, "{} {label}", v.id());
            let last = entries.last().unwrap().evidence_json();
            assert_eq!(last["outcome"], "refused");
            assert_eq!(last["refusal"], expected.as_str());
            let port = replay_port(entries);
            let replayed = offline_tracer(Arc::clone(&port))
                .run(&v.spec(), &replay_token())
                .expect_err(label);
            assert!(
                matches!(&replayed, maos_bin::continuation_tracer::TracerError::Refused(why) if *why == expected),
                "{} {label}: {replayed:?}",
                v.id()
            );
            assert_eq!(port.served(), count);
        }
    }
}

#[test]
fn vendor_replay_a_cassette_cannot_record_or_replay_a_continuation_of_any_kind() {
    let committed = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../maos-journey-test/cassettes/j0/shell-intro.json");
    let before = std::fs::read(&committed).unwrap();
    for v in VENDORS {
        let world = World::new();
        let token = world.owned_token_for(v.id(), "alice", "task-1");
        let tracer = world.tracer(
            world.port_as(v.id(), v.driver(&Counting::with(&[]))),
            Calendar::new(false),
        );
        let req = tracer.first_request(&v.spec(), &token).unwrap();

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recording.json");
        let recorder = Arc::new(CassetteRecorder::new(
            path.clone(),
            "spirit".into(),
            "s".into(),
        ));
        let transport = Counting::with(&[v.first_reply()]);
        let provider = CassetteRecordProvider::new(v.driver(&transport), Arc::clone(&recorder));
        match provider.complete(&req) {
            Err(ProviderError::Serde(m)) => {
                assert_eq!(
                    m,
                    "cassette refused: continuation recording_unsupported",
                    "{}",
                    v.id()
                )
            }
            other => panic!("{}: expected the recording refusal, got {other:?}", v.id()),
        }
        let again = tracer.first_request(&v.spec(), &token).unwrap();
        assert!(provider.check_recording(&again).is_err());
        let again = tracer.first_request(&v.spec(), &token).unwrap();
        assert!(provider.check_intent(&again).is_err());
        assert_eq!(transport.posts(), 0);
        assert!(recorder.flush().is_err() && !path.exists());

        let replay = CassetteReplayProvider::from_file(&committed, true).unwrap();
        let again = tracer.first_request(&v.spec(), &token).unwrap();
        match replay.complete(&again) {
            Err(ProviderError::Serde(m)) => {
                assert_eq!(
                    m,
                    "cassette refused: continuation provider_unsupported",
                    "{}",
                    v.id()
                )
            }
            other => panic!("{}: expected the replay refusal, got {other:?}", v.id()),
        }
        let again = tracer.first_request(&v.spec(), &token).unwrap();
        assert!(replay.check_intent(&again).is_err());
        let served = replay.served_plan_coverage();
        assert_eq!(
            (served.recorded, served.unrecorded_v1, served.seed),
            (0, 0, 0)
        );
        assert_eq!(std::fs::read(&committed).unwrap(), before);
    }
}

#[test]
fn vendor_replay_a_turn_the_driver_could_not_keep_whole_is_billable_recorded_and_reproduced() {
    let repeated = r#"{"start":"a","start":"b","end":"c"}"#;
    for v in VENDORS {
        let world = World::new();
        let mut reply: Value = serde_json::from_str(v.first_reply()).unwrap();
        match v {
            Vendor::OpenAi => reply["output"][1]["arguments"] = json!(repeated),
            Vendor::Gemini => {
                reply["candidates"][0]["content"]["parts"][0]["functionCall"]
                    .as_object_mut()
                    .unwrap()
                    .remove("args");
            }
            Vendor::Kimi => {
                reply["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"] =
                    json!(repeated)
            }
        }
        let transport = Counting::with(&[&reply.to_string()]);
        let recorder = Arc::new(ContinuationRecorder::new(
            world.port_as(v.id(), v.driver(&transport)),
        ));
        let tracer = Tracer::new(
            recorder.clone(),
            registry_authority(Arc::clone(&world.registry)),
            Calendar::new(false),
        );
        let token = world.owned_token_for(v.id(), "alice", "task-1");
        let request = tracer.first_request(&v.spec(), &token).unwrap();
        // The recorder keeps the exchange: it was spent and billable, not an error.
        let live = recorder
            .complete(request.clone())
            .expect("a billable reply");
        assert_eq!(live.usage.input_tokens, 11, "{}", v.id());
        assert!(live.usage.output_tokens > 0, "{}", v.id());
        assert!(live.text.is_empty(), "{}", v.id());
        let entries = recorder.finish().expect("a whole record");
        assert_eq!(entries.len(), 1, "{}", v.id());
        let evidence = entries[0].evidence_json();
        assert_eq!(evidence["outcome"], "refused");
        assert_eq!(evidence["refusal"], "malformed");
        assert_eq!(evidence["produced"], Value::Null);
        // Replay reproduces the billable reply, usage included, with no handle.
        let port = replay_port(entries);
        let replayed_request = offline_tracer(Arc::clone(&port))
            .first_request(&v.spec(), &replay_token())
            .unwrap();
        let replayed = port
            .complete(replayed_request.clone())
            .expect("the recorded reply");
        assert_eq!(replayed.usage, live.usage, "{}", v.id());
        assert!(matches!(
            replayed_request
                .continuation()
                .and_then(ContinuationRequest::outcome),
            Some(ContinuationOutcome::Refused(ContinuationRefusal::Malformed))
        ));
    }
}

#[test]
fn vendor_replay_a_signed_final_reply_is_recorded_as_evidence_only_and_reproduced() {
    let v = Vendor::Gemini;
    let recorded = recorded_turn(v);
    let kept = recorded
        .report
        .completion
        .expect("the final signature is kept");
    let last = recorded.entries[1].evidence_json();
    assert_eq!(last["outcome"], "completed");
    assert_eq!(last["produced"]["kind"], v.kind().as_str());
    assert_eq!(last["produced"]["sha256"], kept.digest_hex());
    assert_eq!(last["produced"]["len"], kept.len);
    let shown = format!("{:?} {last}", recorded.entries[1]);
    assert!(!shown.contains("SYNTHETIC-PLACEHOLDER"), "{shown}");
    let port = replay_port(recorded.entries.clone());
    let report = offline_tracer(Arc::clone(&port))
        .run(&v.spec(), &replay_token())
        .expect("the replayed turn");
    assert_eq!(
        report, recorded.report,
        "replay reproduces the signed final"
    );
}
