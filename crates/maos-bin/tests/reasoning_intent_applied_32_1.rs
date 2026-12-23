#![cfg(feature = "network")]
#![forbid(unsafe_code)]

//! The reasoning breakdown is observed without a second billing, and the
//! attribution frame journals the intent the request asked for and what the
//! driver reports it applied. Real drivers, the real kernel inference adapter
//! (which journals the cost frame) and a real transparency log; only the wire
//! is a canned reply.
#[path = "../src/model_attribution.rs"]
mod model_attribution;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

use maos_domain::cost::{CostDimension, CostFrameBody};
use maos_domain::invariants::i1::{CapabilityToken, IntentClass, Scope, TokenId};
use maos_domain::invariants::i9::SandboxTier;
use maos_domain::ports::inference::{
    Applied, AppliedParams, Degradation, Effort, InferenceError, InferenceOptions, InferencePort,
    InferenceRequest, InferenceResponse, ModelObservation, ProviderAttribution, ReasoningIntent,
    StopReason, ThinkingApplied, TokenUsage, Unsatisfiable,
};
use maos_domain::ports::io_subsystem::IoError;
use maos_domain::ports::IoSubsystemPort;
use maos_kernel_core::capability::cap_policy::{
    decision::TrustTier, ManifestCapabilityScope, PolicyTable, PolicyTableInner,
};
use maos_kernel_core::capability::cap_tokens::{init_monotonic_base, Ed25519SigningKey};
use maos_kernel_core::capability::{CapabilityRegistryAdapter, WorkingMemoryStore};
use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind, TransparencyLogAdapter};
use maos_kernel_core::inference::{router::MultiProviderRouter, InferencePortAdapter};
use maos_kernel_core::security::RingCryptoProvider;
use maos_kernel_core::telemetry::{iac_rt::IacRtMetrics, TelemetryStreamAdapter};
use maos_providers::{AnthropicProvider, GeminiProvider, OpenAiProvider, Provider};
use serde_json::{json, Value};

const PID: u32 = 32;

/// Answers every POST with `reply`, recording the request bodies.
struct Canned {
    reply: Vec<u8>,
    bodies: Mutex<Vec<Value>>,
}

impl IoSubsystemPort for Canned {
    fn http_get(&self, _url: &str) -> Result<Vec<u8>, IoError> {
        unimplemented!("no GET on an inference exchange")
    }

    fn http_post(
        &self,
        _url: &str,
        body: &[u8],
        _headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, IoError> {
        self.bodies
            .lock()
            .unwrap()
            .push(serde_json::from_slice(body).unwrap());
        Ok(self.reply.clone())
    }
}

struct Run {
    result: Result<InferenceResponse, InferenceError>,
    log: Arc<TransparencyLogAdapter>,
    sent: Vec<Value>,
}

impl Run {
    fn attribution(&self) -> Value {
        let frames = self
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
        assert_eq!(ours.len(), 1, "one attribution frame per exchange");
        serde_json::from_slice(&ours[0].payload_redacted).unwrap()
    }

    fn billed_output(&self) -> Vec<i64> {
        self.log
            .query_frames(FrameFilter {
                kind: Some(FrameKind::CostAttribution),
                ..Default::default()
            })
            .unwrap()
            .iter()
            .map(|frame| {
                let cost: CostFrameBody = serde_json::from_slice(&frame.payload_redacted).unwrap();
                cost.payload.dimensions[&CostDimension::TokensOut]
            })
            .collect()
    }
}

/// One exchange of `req` through the host wrapper over the kernel adapter and
/// the real driver `provider` built by `driver` on a canned `reply`.
fn exchange(
    provider: &str,
    driver: impl FnOnce(Arc<dyn IoSubsystemPort>) -> Arc<dyn Provider>,
    reply: Value,
    options: InferenceOptions,
    intent: Option<ReasoningIntent>,
) -> Run {
    let transport = Arc::new(Canned {
        reply: reply.to_string().into_bytes(),
        bodies: Mutex::default(),
    });
    let driver = driver(Arc::clone(&transport) as Arc<dyn IoSubsystemPort>);
    init_monotonic_base();
    let policy = Arc::new(PolicyTable::new());
    let scope = Scope::ProviderInfer {
        provider: provider.into(),
    };
    let mut admitted = PolicyTableInner::default();
    admitted.manifest_scopes.insert(
        PID,
        ManifestCapabilityScope {
            scopes: vec![scope.clone()],
            declared_tier: SandboxTier(0),
            trust_tier: TrustTier::Verified,
        },
    );
    policy.update(admitted);
    let (audit_tx, _audit_rx) = maos_kernel_core::capability::cap_audit::channel();
    let capabilities = Arc::new(CapabilityRegistryAdapter::new(
        Arc::new(RingCryptoProvider),
        Ed25519SigningKey::new([32; 32]),
        32,
        policy,
        audit_tx,
        maos_kernel_core::capability::cap_quota::CapQuotaTracker::new(),
        Arc::new(WorkingMemoryStore::new()),
        Arc::new(TelemetryStreamAdapter::default()),
    ));
    let token = capabilities
        .issue_with_mediation(PID, scope, 60, [0; 32], IntentClass::Standard)
        .unwrap();
    let log = Arc::new(TransparencyLogAdapter::open_in_memory(32));
    let router = Arc::new(MultiProviderRouter::new(
        BTreeMap::from([(provider.to_owned(), driver)]),
        Some(provider.into()),
    ));
    let kernel = InferencePortAdapter::new(
        router,
        capabilities,
        Arc::clone(&log),
        Arc::new(IacRtMetrics::new()),
    );
    let host = model_attribution::ModelAttributionPort::new(kernel, Arc::clone(&log));
    let mut req = InferenceRequest::new(
        PID,
        token,
        "hello".into(),
        options,
        Some(provider.into()),
        vec![],
    );
    if let Some(intent) = intent {
        req = req.with_reasoning(intent);
    }
    let result = host.complete(req);
    let sent = transport.bodies.lock().unwrap().clone();
    Run { result, log, sent }
}

fn openai(io: Arc<dyn IoSubsystemPort>) -> Arc<dyn Provider> {
    Arc::new(
        OpenAiProvider::with_api_key(
            maos_domain::outbound::fixture::policed(io),
            "https://test.invalid".into(),
            "gpt-4o-mini".into(),
            "fixture-key".into(),
        )
        .unwrap(),
    )
}

fn openai_reply(reasoning: Option<u64>) -> Value {
    let mut usage = json!({"prompt_tokens": 13, "completion_tokens": 80});
    if let Some(reasoning) = reasoning {
        usage["completion_tokens_details"] = json!({ "reasoning_tokens": reasoning });
    }
    json!({"model": "gpt-4o-mini", "usage": usage,
        "choices": [{"message": {"content": "answer"}, "finish_reason": "stop"}]})
}

#[test]
fn openai_reasoning_tokens_are_observed_inside_the_billed_output_once() {
    let run = exchange(
        "openai",
        openai,
        openai_reply(Some(50)),
        InferenceOptions::default(),
        None,
    );
    assert_eq!(run.result.as_ref().unwrap().text, "answer");
    assert_eq!(
        run.billed_output(),
        vec![80],
        "the kernel bills the vendor total, not total + breakdown"
    );
    let frame = run.attribution();
    assert_eq!(frame["output_tokens"], 80);
    assert_eq!(frame["reasoning_tokens"], 50);
    assert_eq!(
        run.billed_output().iter().sum::<i64>(),
        80,
        "the breakdown adds nothing to the billed output of the exchange"
    );
}

#[test]
fn gemini_thought_tokens_are_observed_inside_the_billed_output_once() {
    let driver = |io: Arc<dyn IoSubsystemPort>| -> Arc<dyn Provider> {
        Arc::new(
            GeminiProvider::with_api_key(
                maos_domain::outbound::fixture::policed(io),
                "https://test.invalid".into(),
                "gemini-3.5-flash-lite".into(),
                "fixture-key".into(),
            )
            .unwrap(),
        )
    };
    let reply = json!({"modelVersion": "gemini-3.5-flash-lite",
        "candidates": [{"content": {"parts": [{"text": "answer"}]}, "finishReason": "STOP"}],
        "usageMetadata": {"promptTokenCount": 13, "candidatesTokenCount": 30,
            "thoughtsTokenCount": 50}});
    let run = exchange("gemini", driver, reply, InferenceOptions::default(), None);
    assert_eq!(run.result.as_ref().unwrap().text, "answer");
    assert_eq!(run.billed_output(), vec![80]);
    let frame = run.attribution();
    assert_eq!(frame["output_tokens"], 80);
    assert_eq!(frame["reasoning_tokens"], 50);
}

#[test]
fn a_reply_without_a_breakdown_journals_null_not_zero() {
    let run = exchange(
        "openai",
        openai,
        openai_reply(None),
        InferenceOptions::default(),
        None,
    );
    run.result.as_ref().unwrap();
    assert_eq!(run.attribution()["reasoning_tokens"], Value::Null);
}

#[test]
fn a_breakdown_larger_than_the_billed_output_is_a_malformed_reply() {
    let run = exchange(
        "openai",
        openai,
        openai_reply(Some(81)),
        InferenceOptions::default(),
        None,
    );
    assert!(
        run.result.is_err(),
        "a breakdown above the total is refused"
    );
}

#[test]
fn the_frame_journals_the_default_intent_and_what_the_driver_applied() {
    let run = exchange(
        "openai",
        openai,
        openai_reply(None),
        InferenceOptions {
            max_tokens: 120,
            temperature: Some(0.0),
            model_id: None,
        },
        None,
    );
    run.result.as_ref().unwrap();
    let frame = run.attribution();
    assert_eq!(
        frame["intent"],
        json!({"effort": null, "if_unsatisfiable": "degrade_and_record",
            "determinism": {"kind": "prefer_greedy", "temperature": 0.0}})
    );
    assert_eq!(
        frame["applied"],
        json!({"model": "gpt-4o-mini", "effort": null, "thinking": "unknown",
            "greedy_applied": true, "wire_output_cap": 120, "degradations": [],
            "profile_source": "none", "profile_verified": null})
    );
    assert_eq!(run.sent[0]["temperature"], 0.0);
    assert_eq!(run.sent[0]["max_tokens"], 120);
}

#[test]
fn an_effort_the_driver_cannot_carry_is_journaled_as_a_degradation() {
    let run = exchange(
        "openai",
        openai,
        openai_reply(None),
        InferenceOptions {
            max_tokens: 120,
            temperature: Some(0.7),
            model_id: None,
        },
        Some(ReasoningIntent {
            effort: Some(Effort::High),
            if_unsatisfiable: Unsatisfiable::DegradeAndRecord,
        }),
    );
    run.result.as_ref().unwrap();
    let frame = run.attribution();
    assert_eq!(frame["intent"]["effort"], "high");
    assert_eq!(
        frame["intent"]["determinism"],
        json!({"kind": "explicit", "temperature": 0.7})
    );
    assert_eq!(
        frame["applied"]["degradations"],
        json!(["effort_not_carried"])
    );
    assert_eq!(frame["applied"]["greedy_applied"], false);
    let sent = run.sent[0]["temperature"].as_f64().unwrap();
    assert!((sent - 0.7).abs() < 1e-6, "{sent}");
}

#[test]
fn an_anthropic_model_that_rejects_sampling_journals_the_omission_with_its_review_date() {
    let driver = |io: Arc<dyn IoSubsystemPort>| -> Arc<dyn Provider> {
        Arc::new(
            AnthropicProvider::with_api_key(
                maos_domain::outbound::fixture::policed(io),
                "https://test.invalid".into(),
                "claude-sonnet-5-5".into(),
                "fixture-key".into(),
            )
            .unwrap(),
        )
    };
    let reply = json!({"model": "claude-sonnet-5-5", "stop_reason": "end_turn",
        "content": [{"type": "text", "text": "answer"}],
        "usage": {"input_tokens": 13, "output_tokens": 7}});
    let run = exchange(
        "anthropic",
        driver,
        reply,
        InferenceOptions {
            max_tokens: 64,
            temperature: Some(0.0),
            model_id: None,
        },
        Some(ReasoningIntent {
            effort: Some(Effort::Off),
            if_unsatisfiable: Unsatisfiable::DegradeAndRecord,
        }),
    );
    run.result.as_ref().unwrap();
    assert!(run.sent[0].get("temperature").is_none());
    assert_eq!(run.sent[0]["thinking"], json!({"type": "between_tools"}));
    let frame = run.attribution();
    assert_eq!(
        frame["applied"],
        json!({"model": "claude-sonnet-5-5", "effort": "off", "thinking": "off",
            "greedy_applied": false, "wire_output_cap": 64,
            "degradations": ["sampling_not_sent"],
            "profile_source": "xtask/model-profiles.toml", "profile_verified": "2026-12-18"})
    );
}

#[test]
fn a_thinking_only_reply_cut_off_at_the_cap_is_billed_and_journaled_with_no_text() {
    let driver = |io: Arc<dyn IoSubsystemPort>| -> Arc<dyn Provider> {
        Arc::new(
            AnthropicProvider::with_api_key(
                maos_domain::outbound::fixture::policed(io),
                "https://test.invalid".into(),
                "claude-sonnet-5-5".into(),
                "fixture-key".into(),
            )
            .unwrap(),
        )
    };
    let reply = json!({"model": "claude-sonnet-5-5", "stop_reason": "max_tokens",
        "content": [{"type": "thinking", "thinking": "", "signature": "sig"}],
        "usage": {"input_tokens": 5, "output_tokens": 8}});
    let run = exchange(
        "anthropic",
        driver,
        reply,
        InferenceOptions {
            max_tokens: 8,
            temperature: None,
            model_id: None,
        },
        None,
    );
    let response = run.result.as_ref().expect("the exchange is an answer");
    assert_eq!(response.text, "");
    assert_eq!(response.incomplete().map(|i| i.has_text), Some(false));
    assert_eq!(
        run.billed_output(),
        vec![8],
        "the kernel billed the exchange"
    );
    let frame = run.attribution();
    assert_eq!(frame["output_tokens"], 8);
    assert_eq!(frame["matches"], true);
}

/// An inner port that publishes whatever observation it is told to.
struct Publishing(Applied);

impl InferencePort for Publishing {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        assert!(req.publish_model_observation(ModelObservation {
            provider_id: "stub".into(),
            requested_model: "m".into(),
            returned_model: Some("m".into()),
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 2,
            },
            applied: self.0.clone(),
            reasoning_tokens: None,
        }));
        Ok(InferenceResponse {
            text: "t".into(),
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 2,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "stub".into(),
                endpoint_url: "stub://".into(),
                model_id: Some("m".into()),
            },
        })
    }
}

fn token() -> CapabilityToken {
    CapabilityToken::new(TokenId([1; 16]), PID, 0, [0; 64])
}

fn request() -> InferenceRequest {
    InferenceRequest::new(
        PID,
        token(),
        "p".into(),
        InferenceOptions::default(),
        None,
        vec![],
    )
}

#[test]
fn an_unrecorded_observation_is_journaled_as_unrecorded_with_its_reason() {
    for (applied, expected) in [
        (Applied::NOT_CAPTURED, "unrecorded:not_captured"),
        (
            Applied::Unrecorded {
                why: maos_domain::ports::inference::UnrecordedWhy::PreS6Replay,
            },
            "unrecorded:pre_s6_replay",
        ),
    ] {
        let log = Arc::new(TransparencyLogAdapter::open_in_memory(33));
        let host =
            model_attribution::ModelAttributionPort::new(Publishing(applied), Arc::clone(&log));
        host.complete(request()).unwrap();
        let frames = log
            .query_frames(FrameFilter {
                kind: Some(FrameKind::TelemetryEvent),
                ..Default::default()
            })
            .unwrap();
        let frame: Value = serde_json::from_slice(&frames[0].payload_redacted).unwrap();
        assert_eq!(frame["applied"], expected);
    }
}

#[test]
fn a_request_with_no_capture_slot_journals_nothing() {
    let log = Arc::new(TransparencyLogAdapter::open_in_memory(34));
    let host = model_attribution::ModelAttributionPort::with_capture(
        NoSlotAllowed,
        Arc::clone(&log),
        false,
    );
    host.complete(request()).unwrap();
    let frames = log
        .query_frames(FrameFilter {
            kind: Some(FrameKind::TelemetryEvent),
            ..Default::default()
        })
        .unwrap();
    assert!(frames.is_empty());
}

/// Asserts that no capture slot reaches it.
struct NoSlotAllowed;

impl InferencePort for NoSlotAllowed {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        assert!(req.model_observation().is_none());
        assert!(!req.captures_model_observation());
        Ok(InferenceResponse {
            text: "t".into(),
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 2,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "stub".into(),
                endpoint_url: "stub://".into(),
                model_id: None,
            },
        })
    }
}

/// An inner port that publishes the observation it was built with and answers.
struct Observing(ModelObservation);

impl InferencePort for Observing {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        assert!(req.publish_model_observation(self.0.clone()));
        Ok(InferenceResponse {
            text: "t".into(),
            stop_reason: StopReason::StopSequence,
            usage: self.0.usage,
            provider_attribution: ProviderAttribution {
                provider_id: "stub".into(),
                endpoint_url: "stub://".into(),
                model_id: self.0.returned_model.clone(),
            },
        })
    }
}

fn recorded_observation(returned: &str) -> ModelObservation {
    ModelObservation {
        provider_id: "stub".into(),
        requested_model: "m".into(),
        returned_model: Some(returned.into()),
        usage: TokenUsage {
            input_tokens: 1,
            output_tokens: 2,
        },
        applied: Applied::Recorded(AppliedParams {
            model: "m".into(),
            effort: None,
            thinking: ThinkingApplied::Off,
            greedy_applied: false,
            wire_output_cap: 64,
            degradations: vec![Degradation::SamplingNotSent],
            profile_source: "none".into(),
            profile_verified: None,
        }),
        reasoning_tokens: None,
    }
}

fn attribution_frames(log: &TransparencyLogAdapter) -> usize {
    log.query_frames(FrameFilter {
        kind: Some(FrameKind::TelemetryEvent),
        ..Default::default()
    })
    .unwrap()
    .len()
}

#[test]
fn a_caller_installed_slot_receives_the_observation() {
    let observed = recorded_observation("m");
    let log = Arc::new(TransparencyLogAdapter::open_in_memory(35));
    let host =
        model_attribution::ModelAttributionPort::new(Observing(observed.clone()), Arc::clone(&log));
    let slot = Arc::new(OnceLock::new());
    host.complete(request().with_model_observation(Arc::clone(&slot)))
        .unwrap();
    assert_eq!(attribution_frames(&log), 1, "the frame is still journaled");
    assert_eq!(slot.get(), Some(&observed));
}

#[test]
fn a_caller_slot_receives_the_observation_of_a_refused_mismatch() {
    let observed = recorded_observation("another-model");
    let log = Arc::new(TransparencyLogAdapter::open_in_memory(36));
    let host =
        model_attribution::ModelAttributionPort::new(Observing(observed.clone()), Arc::clone(&log));
    let slot = Arc::new(OnceLock::new());
    let result = host.complete(request().with_model_observation(Arc::clone(&slot)));
    assert!(
        matches!(result, Err(InferenceError::MalformedResponse(_))),
        "the answer of another model is refused"
    );
    assert_eq!(attribution_frames(&log), 1);
    assert_eq!(slot.get(), Some(&observed));
}
