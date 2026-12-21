//! The vendor tool turns (OpenAI Responses, Gemini, Kimi) through the same real
//! kernel port, drivers and counting transport as the first kind, and Ollama's
//! refusal: who may use each kind of artifact, the guard order, and that no
//! artifact, argument, result, credential or vendor rejection text reaches a
//! sink but the wire. The replies are documented-shape synthetics, not vendor
//! captures.

use super::*;

use maos_domain::ports::continuation::ToolCall;
use maos_domain::ports::inference::InferenceOptions;

const FINAL_ANSWER: &str = "You have a standup at 09:30.";

/// The request that sends `held` back with one result per call, owned by whoever
/// the registry authenticates `token` as.
fn resumed_for(
    world: &World,
    v: Vendor,
    token: &CapabilityToken,
    prompt: &str,
    sent: &InferenceRequest,
    outcome: &ContinuationOutcome,
) -> InferenceRequest {
    let ContinuationOutcome::ToolUse { calls, held } = outcome else {
        panic!("expected a tool use, got {outcome:?}");
    };
    let owner = registry_authority(Arc::clone(&world.registry)).owner_of(token);
    let ctx = sent.continuation().expect("a continuation");
    InferenceRequest::new(
        PID,
        token.clone(),
        prompt.into(),
        InferenceOptions {
            max_tokens: 1024,
            temperature: None,
            model_id: None,
        },
        Some(v.id().into()),
        vec![],
    )
    .with_continuation(ContinuationRequest::resumed(
        owner,
        ctx.system().map(str::to_owned),
        ctx.tools().to_vec(),
        held.clone(),
        calls
            .iter()
            .map(|call: &ToolCall| ToolResult {
                tool_use_id: call.id.clone(),
                content: "{}".into(),
                is_error: false,
            })
            .collect(),
    ))
}

fn first_for(
    port: &InferencePortAdapter,
    tracer: &Tracer,
    v: Vendor,
    token: &CapabilityToken,
) -> (InferenceRequest, ContinuationOutcome) {
    let first = tracer.first_request(&v.spec(), token).unwrap();
    let sent = first.clone();
    port.complete(first).expect("first turn");
    let outcome = sent
        .continuation()
        .and_then(ContinuationRequest::outcome)
        .cloned()
        .expect("outcome");
    (sent, outcome)
}

fn dropped(port: &InferencePortAdapter, req: InferenceRequest, label: &str) {
    let sent = req.clone();
    let error = port.complete(req).expect_err(label);
    assert!(
        matches!(&error, InferenceError::MalformedResponse(m) if m == "request refused: continuation binding_mismatch"),
        "{label}: {error:?}"
    );
    assert!(
        matches!(
            sent.continuation().and_then(ContinuationRequest::outcome),
            Some(ContinuationOutcome::Dropped(
                ContinuationRefusal::BindingMismatch
            ))
        ),
        "{label}"
    );
}

#[test]
fn vendor_isolation_the_tracer_completes_a_tool_turn_of_every_kind_and_runs_the_real_operation() {
    for v in VENDORS {
        let world = World::new();
        let transport = Counting::with(&[v.first_reply(), v.final_reply()]);
        let calendar = Calendar::new(false);
        let tracer = world.tracer(
            world.port_as(v.id(), v.driver(&transport)),
            Arc::clone(&calendar),
        );
        let token = world.owned_token_for(v.id(), "alice", "task-1");

        let report = tracer.run(&v.spec(), &token).expect("the turn completes");

        assert_eq!(report.answer, FINAL_ANSWER, "{}", v.id());
        assert_eq!(report.calls, [LIST_EVENTS]);
        assert_eq!(report.held.kind, v.kind());
        assert_eq!(transport.posts(), 2);
        assert_same_json(&transport.body(0), v.first_body());
        assert_same_json(&transport.body(1), v.second_body());
        assert_eq!(
            calendar.queries(),
            [json!({"start": "2026-12-19T00:00:00Z", "end": "2026-12-20T00:00:00Z"})]
        );
        // What the kernel journals is the question alone.
        let journaled = world.log_bytes();
        assert!(contains(&journaled, &v.spec().prompt));
        assert!(!contains(&journaled, "SYNTHETIC-PLACEHOLDER"), "{}", v.id());
        assert!(!contains(&journaled, v.key()));
    }
}

#[test]
fn vendor_isolation_a_failed_unknown_cut_off_and_repeated_turn_never_reports_success_wrongly() {
    for v in VENDORS {
        let world = World::new();
        let token = world.owned_token_for(v.id(), "alice", "task-1");
        // A failed operation is told to the model and the turn completes.
        let transport = Counting::with(&[v.first_reply(), v.final_reply()]);
        let calendar = Calendar::new(true);
        let tracer = world.tracer(
            world.port_as(v.id(), v.driver(&transport)),
            Arc::clone(&calendar),
        );
        tracer.run(&v.spec(), &token).expect("completes");
        assert_eq!(calendar.queries().len(), 1);
        assert!(transport.body(1).contains("calendar unavailable"));

        // An unknown tool name runs nothing and is never reported by name.
        let unknown = v.first_reply().replace("list_events", "delete_events");
        let transport = Counting::with(&[&unknown, v.final_reply()]);
        let calendar = Calendar::new(false);
        let tracer = world.tracer(
            world.port_as(v.id(), v.driver(&transport)),
            Arc::clone(&calendar),
        );
        let report = tracer.run(&v.spec(), &token).expect("completes");
        assert_eq!(report.calls, ["unknown"]);
        assert!(calendar.queries().is_empty());
        assert!(transport.body(1).contains("unknown tool"));

        // Cut off, no tool call, a second round and a blank answer are not completions.
        type Case = (&'static str, Vec<String>, fn(&TracerError) -> bool);
        let capped = {
            let mut reply: Value = serde_json::from_str(v.first_reply()).unwrap();
            match v {
                Vendor::OpenAi => {
                    reply["status"] = json!("incomplete");
                    reply["incomplete_details"] = json!({"reason": "max_output_tokens"});
                }
                Vendor::Gemini => reply["candidates"][0]["finishReason"] = json!("MAX_TOKENS"),
                Vendor::Kimi => reply["choices"][0]["finish_reason"] = json!("length"),
            }
            reply.to_string()
        };
        let blank = v.final_reply().replace(FINAL_ANSWER, "   ");
        let cases: [Case; 4] = [
            ("cut off", vec![capped], |e| {
                matches!(e, TracerError::Refused(ContinuationRefusal::OutputCapped))
            }),
            ("no tool call", vec![v.final_reply().to_owned()], |e| {
                matches!(e, TracerError::NoToolCall)
            }),
            (
                "second round",
                vec![v.first_reply().to_owned(), v.first_reply().to_owned()],
                |e| matches!(e, TracerError::Refused(ContinuationRefusal::ToolLoop)),
            ),
            (
                "blank answer",
                vec![v.first_reply().to_owned(), blank],
                |e| matches!(e, TracerError::EmptyAnswer),
            ),
        ];
        for (label, replies, expected) in cases {
            let refs: Vec<&str> = replies.iter().map(String::as_str).collect();
            let transport = Counting::with(&refs);
            let tracer = world.tracer(
                world.port_as(v.id(), v.driver(&transport)),
                Calendar::new(false),
            );
            let error = tracer.run(&v.spec(), &token).expect_err(label);
            assert!(expected(&error), "{} {label}: {error:?}", v.id());
        }
    }
}

#[test]
fn vendor_isolation_another_principal_task_or_pid_cannot_use_the_state_of_any_kind() {
    for v in VENDORS {
        let world = World::new();
        let transport = Counting::with(&[v.first_reply()]);
        let port = world.port_as(v.id(), v.driver(&transport));
        let alice = world.owned_token_for(v.id(), "alice", "task-1");
        let tracer = world.tracer(Arc::clone(&port), Calendar::new(false));
        let (sent, outcome) = first_for(&port, &tracer, v, &alice);
        for (label, token) in [
            (
                "another principal",
                world.owned_token_for(v.id(), "bob", "task-1"),
            ),
            (
                "another task",
                world.owned_token_for(v.id(), "alice", "task-2"),
            ),
            (
                "another principal and task",
                world.owned_token_for(v.id(), "bob", "task-2"),
            ),
        ] {
            let req = resumed_for(&world, v, &token, &v.spec().prompt, &sent, &outcome);
            dropped(&port, req, &format!("{} {label}", v.id()));
        }
        assert_eq!(
            transport.posts(),
            1,
            "{}: no other owner reached the wire",
            v.id()
        );

        // The pid of the request is the token's: a foreign pid is refused at admission
        // and mints no handle.
        let mut foreign = tracer.first_request(&v.spec(), &alice).unwrap();
        foreign.spirit_pid = PID + 1;
        let probe = foreign.clone();
        assert!(port.complete(foreign).is_err());
        assert!(!matches!(
            probe.continuation().and_then(ContinuationRequest::outcome),
            Some(ContinuationOutcome::ToolUse { .. })
        ));
        assert_eq!(transport.posts(), 1);
    }
}

#[test]
fn vendor_isolation_a_reloaded_or_rotated_credential_with_a_colliding_fingerprint_cannot_use_the_state(
) {
    for v in VENDORS {
        let world = World::new();
        let transport_a = Counting::with(&[v.first_reply(), v.final_reply()]);
        let transport_b = Counting::with(&[]);
        let (a, reloaded) = (v.driver(&transport_a), v.driver(&transport_b));
        assert_eq!(
            a.credential_fingerprint(),
            reloaded.credential_fingerprint()
        );
        let rotated = v.driver_with(
            &transport_b,
            v.endpoint(),
            &format!("{}-ROTATED-0123456789", v.key()),
        );
        assert_ne!(a.credential_fingerprint(), rotated.credential_fingerprint());
        let forced = 0x34_02;
        let (port_a, port_reloaded, port_rotated) = (
            world.port_as(v.id(), Arc::new(ForcedFingerprint(a, forced))),
            world.port_as(v.id(), Arc::new(ForcedFingerprint(reloaded, forced))),
            world.port_as(v.id(), Arc::new(ForcedFingerprint(rotated, forced))),
        );
        let token = world.owned_token_for(v.id(), "alice", "task-1");
        let tracer = world.tracer(Arc::clone(&port_a), Calendar::new(false));
        let (sent, outcome) = first_for(&port_a, &tracer, v, &token);
        for (label, port) in [("reloaded", &port_reloaded), ("rotated", &port_rotated)] {
            let req = resumed_for(&world, v, &token, &v.spec().prompt, &sent, &outcome);
            dropped(port, req, &format!("{} {label}", v.id()));
        }
        assert_eq!(transport_b.posts(), 0, "{}", v.id());
        // The issuing driver takes it back.
        let req = resumed_for(&world, v, &token, &v.spec().prompt, &sent, &outcome);
        port_a.complete(req).expect("the issuing driver");
        assert_eq!(transport_a.posts(), 2);
    }
}

#[test]
fn vendor_isolation_a_mismatch_in_a_fallback_chain_is_refused_once_and_a_fresh_turn_never_starts_elsewhere(
) {
    for v in VENDORS {
        let world = World::new();
        let transport = Counting::with(&[v.first_reply()]);
        let provider = v.driver(&transport);
        let port = world.port_as(v.id(), provider.clone());
        let token = world.owned_token_for(v.id(), "alice", "task-1");
        let tracer = world.tracer(Arc::clone(&port), Calendar::new(false));
        let (sent, outcome) = first_for(&port, &tracer, v, &token);
        let router = MultiProviderRouter::new(
            [(v.id().to_owned(), provider)].into_iter().collect(),
            Some(v.id().into()),
        );
        let req = resumed_for(&world, v, &token, "another question", &sent, &outcome);
        let error = router
            .dispatch_with_fallback(v.id(), &[v.id().to_owned()], &req)
            .expect_err("a changed context is refused");
        assert!(
            matches!(&error, ProviderError::Serde(m) if m == "request refused: continuation binding_mismatch"),
            "{} {error:?}",
            v.id()
        );
        assert_eq!(
            transport.posts(),
            1,
            "{}: the refusal is not retriable",
            v.id()
        );

        // A primary that fails never hands the turn to a driver without the kind.
        let failing = Counting::with(&[]);
        failing
            .replies
            .lock()
            .unwrap()
            .push_back((503, r#"{"error":"down"}"#.into()));
        let other = Counting::with(&[]);
        let router = MultiProviderRouter::new(
            [
                (v.id().to_owned(), v.driver(&failing)),
                (
                    "ollama".to_owned(),
                    Arc::new(
                        OllamaProvider::new(
                            maos_domain::outbound::fixture::policed(other.clone()),
                            ENDPOINT.into(),
                            "llama3.1:8b".into(),
                        )
                        .unwrap(),
                    ) as Arc<dyn Provider>,
                ),
            ]
            .into_iter()
            .collect(),
            Some(v.id().into()),
        );
        let first = tracer.first_request(&v.spec(), &token).unwrap();
        let error = router
            .dispatch_with_fallback(v.id(), &["ollama".to_owned()], &first)
            .expect_err("the fallback refuses a continuation");
        assert!(
            matches!(&error, ProviderError::Serde(m) if m == "request refused: continuation provider_unsupported"),
            "{} {error:?}",
            v.id()
        );
        assert_eq!(failing.posts(), 1);
        assert_eq!(
            other.posts(),
            0,
            "{}: no fresh turn on the fallback",
            v.id()
        );
    }
}

#[test]
fn vendor_isolation_a_token_revoked_while_the_model_answers_runs_no_operation() {
    for v in VENDORS {
        let world = World::new();
        let transport = Counting::with(&[v.first_reply(), v.final_reply()]);
        let calendar = Calendar::new(false);
        let port = Arc::new(RevokingPort {
            inner: world.port_as(v.id(), v.driver(&transport)),
            registry: Arc::clone(&world.registry),
            after: 1,
            calls: Default::default(),
        });
        let tracer = Tracer::new(
            port,
            registry_authority(Arc::clone(&world.registry)),
            Arc::clone(&calendar) as Arc<dyn maos_bin::continuation_tracer::EventSource>,
        );
        let token = world.owned_token_for(v.id(), "alice", "task-1");
        let error = tracer.run(&v.spec(), &token).expect_err("revoked");
        assert!(
            matches!(error, TracerError::Revoked),
            "{} {error:?}",
            v.id()
        );
        assert!(calendar.queries().is_empty());
        assert_eq!(transport.posts(), 1, "no result was sent");
    }
}

#[test]
fn vendor_isolation_a_reply_over_the_call_limit_runs_no_operation_and_a_large_result_is_told_as_a_failure(
) {
    for v in VENDORS {
        let world = World::new();
        let many = {
            let mut reply: Value = serde_json::from_str(v.first_reply()).unwrap();
            // Nine calls where eight are allowed.
            let call = |n: usize| json!({"start": "a", "end": "b", "n": n});
            match v {
                Vendor::OpenAi => {
                    reply["output"] = Value::Array(
                        (1..=9)
                            .map(|n| json!({"type": "function_call", "id": format!("fc{n}"),
                                "call_id": format!("c{n}"), "name": "list_events",
                                "arguments": call(n).to_string()}))
                            .collect(),
                    )
                }
                Vendor::Gemini => {
                    reply["candidates"][0]["content"]["parts"] = Value::Array(
                        (1..=9)
                            .map(|n| {
                                let mut part = json!({"functionCall": {"name": "list_events",
                                    "id": format!("c{n}"), "args": call(n)}});
                                if n == 1 {
                                    part["thoughtSignature"] = json!("SYNTHETIC-PLACEHOLDER");
                                }
                                part
                            })
                            .collect(),
                    )
                }
                Vendor::Kimi => {
                    reply["choices"][0]["message"]["tool_calls"] = Value::Array(
                        (1..=9)
                            .map(|n| json!({"id": format!("c{n}"), "type": "function",
                                "function": {"name": "list_events", "arguments": call(n).to_string()}}))
                            .collect(),
                    )
                }
            }
            reply.to_string()
        };
        let transport = Counting::with(&[&many]);
        let calendar = Calendar::new(false);
        let tracer = world.tracer(
            world.port_as(v.id(), v.driver(&transport)),
            Arc::clone(&calendar),
        );
        let token = world.owned_token_for(v.id(), "alice", "task-1");
        let error = tracer.run(&v.spec(), &token).expect_err("refused");
        assert!(
            matches!(error, TracerError::Refused(ContinuationRefusal::Malformed)),
            "{} {error:?}",
            v.id()
        );
        assert!(
            calendar.queries().is_empty(),
            "{}: no operation ran",
            v.id()
        );
        assert_eq!(transport.posts(), 1);

        // A result over the per-result limit is told to the model as a failure, never sent.
        struct Huge;
        impl maos_bin::continuation_tracer::EventSource for Huge {
            fn list_events_as(
                &self,
                owner: &maos_domain::ports::continuation::ContinuationOwner,
                _: &Value,
            ) -> Result<Value, EventSourceError> {
                if !is_calendar_owner(owner) {
                    return Err(EventSourceError::NotAuthorized);
                }
                Ok(json!({ "events": "x".repeat(40 * 1024) }))
            }
        }
        let transport = Counting::with(&[v.first_reply(), v.final_reply()]);
        let tracer = Tracer::new(
            world.port_as(v.id(), v.driver(&transport)),
            registry_authority(Arc::clone(&world.registry)),
            Arc::new(Huge),
        );
        tracer.run(&v.spec(), &token).expect("completes");
        let sent = transport.body(1);
        assert!(sent.contains("result too large"), "{}", v.id());
        assert!(!sent.contains(&"x".repeat(1024)));
    }
}

#[test]
fn vendor_isolation_a_returned_model_reaches_no_frame_and_mints_no_handle() {
    let canary = "echo-CANARY-MODEL-6b21";
    for v in VENDORS {
        for (label, model, class) in [
            ("mismatch", Some(canary), "mismatch"),
            ("missing", None, "missing"),
        ] {
            let world = World::new();
            let mut reply: Value = serde_json::from_str(v.first_reply()).unwrap();
            let key = if v == Vendor::Gemini {
                "modelVersion"
            } else {
                "model"
            };
            match model {
                Some(model) => reply[key] = json!(model),
                None => {
                    reply.as_object_mut().unwrap().remove(key);
                }
            }
            let transport = Counting::with(&[&reply.to_string()]);
            let host = Arc::new(model_attribution::ModelAttributionPort::new(
                Shared(world.port_as(v.id(), v.driver(&transport))),
                Arc::clone(&world.log),
            ));
            let tracer = Tracer::new(
                host.clone(),
                registry_authority(Arc::clone(&world.registry)),
                Calendar::new(false),
            );
            let token = world.owned_token_for(v.id(), "alice", "task-1");
            let first = tracer.first_request(&v.spec(), &token).unwrap();
            let sent = first.clone();
            let error = host.complete(first).expect_err(label);
            assert!(!format!("{error:?}").contains(canary), "{} {label}", v.id());
            assert!(
                matches!(
                    sent.continuation().and_then(ContinuationRequest::outcome),
                    Some(ContinuationOutcome::Refused(
                        ContinuationRefusal::ReturnedModelMismatch
                            | ContinuationRefusal::ReturnedModelMissing
                    ))
                ),
                "{} {label}: no handle may be published",
                v.id()
            );
            let frames = world
                .log
                .query_frames(FrameFilter {
                    kind: Some(FrameKind::TelemetryEvent),
                    ..Default::default()
                })
                .unwrap();
            let ours: Vec<_> = frames
                .iter()
                .filter(|f| f.intent == "inference:model-attribution:v1")
                .collect();
            assert_eq!(ours.len(), 1, "{} {label}", v.id());
            let frame: Value = serde_json::from_slice(&ours[0].payload_redacted).unwrap();
            assert_eq!(frame["requested_model"], v.model(), "{} {label}", v.id());
            assert_eq!(frame["returned_model"], Value::Null);
            assert_eq!(frame["matches"], false);
            assert_eq!(frame["continuation_model"], class, "{} {label}", v.id());
            assert_eq!(frame["input_tokens"], 11, "usage is still accounted");
            assert!(!contains(&world.log_bytes(), canary), "{} {label}", v.id());
        }
    }
}

/// Markers planted in the artifact, the signature, a tool argument, a tool result, the
/// prompt, the credential and the vendor's rejection text reach no sink but the wire.
#[test]
fn vendor_isolation_secrecy_no_marker_reaches_any_sink_but_the_wire() {
    const ARTIFACT: &str = "ARTIFACT-MARKER-5d21";
    const CALL: &str = "CALL-ARGUMENT-MARKER-8e04";
    const RESULT: &str = "RESULT-MARKER-3c77";
    const REJECTION: &str = "REJECTION-MARKER-9b10";
    for v in VENDORS {
        let world = World::new();
        let mut reply: Value = serde_json::from_str(v.first_reply()).unwrap();
        match v {
            Vendor::OpenAi => {
                reply["output"][0]["encrypted_content"] = json!(ARTIFACT);
                reply["output"][0]["id"] = json!(ARTIFACT);
                reply["output"][1]["arguments"] =
                    json!(json!({"start": CALL, "end": "2026-12-20T00:00:00Z"}).to_string());
            }
            Vendor::Gemini => {
                reply["candidates"][0]["content"]["parts"][0]["thoughtSignature"] = json!(ARTIFACT);
                reply["candidates"][0]["content"]["parts"][0]["functionCall"]["args"]["start"] =
                    json!(CALL);
            }
            Vendor::Kimi => {
                reply["choices"][0]["message"]["reasoning_content"] = json!(ARTIFACT);
                reply["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"] =
                    json!(json!({"start": CALL, "end": "2026-12-20T00:00:00Z"}).to_string());
            }
        }
        let reply = reply.to_string();
        let transport = Counting::with(&[&reply, v.final_reply(), &reply, v.final_reply(), &reply]);
        transport.replies.lock().unwrap().push_back((
            400,
            format!("rejected: {ARTIFACT} {CALL} {RESULT} {REJECTION}"),
        ));
        let port = world.port_as(v.id(), v.driver(&transport));
        let tracer = world.tracer(Arc::clone(&port), Calendar::new(false));
        let token = world.owned_token_for(v.id(), "alice", "task-1");

        let report = tracer.run(&v.spec(), &token).expect("the whole turn");
        let (sent, outcome) = first_for(&port, &tracer, v, &token);
        let ContinuationOutcome::ToolUse { calls, held } = outcome.clone() else {
            panic!("expected a tool use");
        };
        let refused = resumed_for(&world, v, &token, "a different question", &sent, &outcome);
        let refusal = port
            .complete(refused.clone())
            .expect_err("binding mismatch");
        let accepted = resumed_for(&world, v, &token, &v.spec().prompt, &sent, &outcome);
        let completed = port.complete(accepted.clone()).expect("second turn");
        // A third exchange the vendor rejects with its own text.
        let (sent3, outcome3) = first_for(&port, &tracer, v, &token);
        let rejected = {
            let mut req = resumed_for(&world, v, &token, &v.spec().prompt, &sent3, &outcome3);
            let ctx = req.continuation().unwrap();
            let ContinuationOutcome::ToolUse { calls, held } = &outcome3 else {
                panic!("expected a tool use");
            };
            let results = calls
                .iter()
                .map(|call| ToolResult {
                    tool_use_id: call.id.clone(),
                    content: RESULT.into(),
                    is_error: false,
                })
                .collect();
            req = InferenceRequest::new(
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
                registry_authority(Arc::clone(&world.registry)).owner_of(&token),
                ctx.system().map(str::to_owned),
                ctx.tools().to_vec(),
                held.clone(),
                results,
            ));
            req
        };
        let rejection = port.complete(rejected).expect_err("rejected by the vendor");
        assert_eq!(transport.posts(), 6);

        // Positive controls: the markers are on the wire and in the held state, and the
        // scan does read the journaled prompt.
        assert!(contains(held.bytes(), ARTIFACT), "{}", v.id());
        assert!(contains(transport.body(1).as_bytes(), ARTIFACT));
        assert!(contains(transport.body(1).as_bytes(), CALL));
        assert!(contains(transport.body(5).as_bytes(), RESULT));
        assert_eq!(calls[0].input["start"], CALL);
        let journal = world.log_bytes();
        assert!(contains(&journal, &v.spec().prompt));

        let sinks: Vec<(&str, String)> = vec![
            (
                "transparency log and attribution frames",
                String::from_utf8_lossy(&journal).into_owned(),
            ),
            ("kernel-logged prompt", v.spec().prompt),
            ("second response", format!("{completed:?}")),
            ("refusal error", format!("{refusal:?} {refusal}")),
            (
                "vendor rejection error",
                format!("{rejection:?} {rejection}"),
            ),
            (
                "request debug",
                format!("{sent:?} {refused:?} {accepted:?}"),
            ),
            ("outcome debug", format!("{outcome:?}")),
            ("held debug", format!("{held:?}")),
            (
                "continuation debug",
                format!("{:?} {:?}", sent.continuation(), accepted.continuation()),
            ),
            ("calls", format!("{calls:?} {:?}", calls[0])),
            (
                "results and tools",
                format!(
                    "{:?} {:?}",
                    accepted.continuation().unwrap().results(),
                    accepted.continuation().unwrap().tools()
                ),
            ),
            ("turn spec", format!("{:?}", v.spec())),
            ("tracer report", format!("{report:?}")),
        ];
        for (name, text) in sinks {
            for secret in [ARTIFACT, CALL, RESULT, REJECTION, v.key()] {
                assert!(
                    !text.contains(secret),
                    "{}: {secret} reached {name}",
                    v.id()
                );
            }
        }
    }
}

/// Ollama has no admitted artifact kind: any continuation is refused through the real port
/// before a reservation or a transport call, and an ordinary request is served.
#[test]
fn vendor_isolation_ollama_refuses_any_continuation_and_serves_ordinary_requests() {
    let world = World::new();
    let transport = Counting::with(&[
        r#"{"model":"llama3.1:8b","message":{"content":"hello"},"done_reason":"stop","prompt_eval_count":3,"eval_count":2}"#,
    ]);
    let driver = Arc::new(
        OllamaProvider::new(
            maos_domain::outbound::fixture::policed(transport.clone()),
            ENDPOINT.into(),
            "llama3.1:8b".into(),
        )
        .unwrap(),
    );
    let port = world.port_as("ollama", driver);
    let token = world.owned_token_for("ollama", "alice", "task-1");
    let spec = TurnSpec {
        provider_id: Some("ollama".into()),
        ..Vendor::OpenAi.spec()
    };
    let tracer = world.tracer(Arc::clone(&port), Calendar::new(false));
    let error = tracer.run(&spec, &token).expect_err("refused");
    assert!(
        matches!(
            error,
            TracerError::Refused(ContinuationRefusal::ProviderUnsupported)
        ),
        "{error:?}"
    );
    assert_eq!(transport.posts(), 0);
    let ordinary = InferenceRequest::new(
        PID,
        token,
        "a question".into(),
        InferenceOptions {
            max_tokens: 64,
            ..Default::default()
        },
        Some("ollama".into()),
        vec![],
    );
    assert_eq!(port.complete(ordinary).expect("served").text, "hello");
    assert_eq!(transport.posts(), 1);
}

/// `reply` of `v` with `edit` applied.
fn edited_reply(v: Vendor, edit: impl Fn(&mut Value)) -> String {
    let mut reply: Value = serde_json::from_str(v.first_reply()).unwrap();
    edit(&mut reply);
    reply.to_string()
}

#[test]
fn vendor_isolation_a_call_the_driver_cannot_keep_whole_runs_no_operation() {
    let repeated = r#"{"start":"2026-12-19T00:00:00Z","start":"2026-12-25T00:00:00Z","end":"2026-12-26T00:00:00Z"}"#;
    let cases: Vec<(&str, Vendor, String)> = vec![
        (
            "gemini call without args",
            Vendor::Gemini,
            edited_reply(Vendor::Gemini, |r| {
                r["candidates"][0]["content"]["parts"][0]["functionCall"]
                    .as_object_mut()
                    .unwrap()
                    .remove("args");
            }),
        ),
        (
            "openai arguments with a repeated member",
            Vendor::OpenAi,
            edited_reply(Vendor::OpenAi, |r| {
                r["output"][1]["arguments"] = json!(repeated)
            }),
        ),
        (
            "kimi arguments with a repeated member",
            Vendor::Kimi,
            edited_reply(Vendor::Kimi, |r| {
                r["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"] =
                    json!(repeated)
            }),
        ),
    ];
    for (label, v, reply) in cases {
        let world = World::new();
        let transport = Counting::with(&[&reply]);
        let calendar = Calendar::new(false);
        let tracer = world.tracer(
            world.port_as(v.id(), v.driver(&transport)),
            Arc::clone(&calendar),
        );
        let token = world.owned_token_for(v.id(), "alice", "task-1");
        let error = tracer.run(&v.spec(), &token).expect_err(label);
        assert!(
            matches!(&error, maos_bin::continuation_tracer::TracerError::Refused(why)
                if *why == ContinuationRefusal::Malformed),
            "{label}: {error:?}"
        );
        assert!(calendar.queries().is_empty(), "{label}: an operation ran");
        assert_eq!(transport.posts(), 1, "{label}");
    }
}

#[test]
fn vendor_isolation_a_signed_final_reply_keeps_its_signature_as_evidence_beside_the_answer() {
    let world = World::new();
    let v = Vendor::Gemini;
    let transport = Counting::with(&[v.first_reply(), v.final_reply()]);
    let tracer = world.tracer(
        world.port_as(v.id(), v.driver(&transport)),
        Calendar::new(false),
    );
    let token = world.owned_token_for(v.id(), "alice", "task-1");
    let report = tracer.run(&v.spec(), &token).expect("the turn");
    let kept = report.completion.expect("the final signature is kept");
    assert_eq!(kept.kind, v.kind());
    let reply: Value = serde_json::from_str(v.final_reply()).unwrap();
    let content = reply["candidates"][0]["content"].to_string();
    assert!(
        kept.len > 0 && kept.len >= content.len() - 8,
        "{}",
        kept.len
    );
    assert_ne!(
        kept, report.held,
        "the final content is not the tool turn's state"
    );

    // An unsigned final reply keeps nothing.
    let transport = Counting::with(&[
        v.first_reply(),
        include_str!(
            "../../../maos-providers/tests/fixtures/continuation/gemini/final_reply_no_signature.json"
        ),
    ]);
    let tracer = world.tracer(
        world.port_as(v.id(), v.driver(&transport)),
        Calendar::new(false),
    );
    let report = tracer.run(&v.spec(), &token).expect("the turn");
    assert!(report.completion.is_none());
}
