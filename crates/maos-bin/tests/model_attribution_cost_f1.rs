#![cfg(feature = "network")]
#![forbid(unsafe_code)]

//! Real provider, kernel accounting and host refusal over a one-request loopback server.
#[path = "../src/model_attribution.rs"]
mod model_attribution;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use maos_bin::cassette_replay::{CassetteRecordProvider, CassetteRecorder, FlushOutcome};
use maos_domain::cost::{CostDimension, CostFrameBody};
use maos_domain::invariants::i1::{IntentClass, Scope};
use maos_domain::invariants::i9::SandboxTier;
use maos_domain::ports::inference::{InferenceOptions, InferenceRequest};
use maos_domain::ports::InferencePort;
use maos_kernel_core::api::IoSubsystemAdapter;
use maos_kernel_core::capability::cap_policy::{
    decision::TrustTier, ManifestCapabilityScope, PolicyTable, PolicyTableInner,
};
use maos_kernel_core::capability::cap_tokens::{init_monotonic_base, Ed25519SigningKey};
use maos_kernel_core::capability::{CapabilityRegistryAdapter, WorkingMemoryStore};
use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind, TransparencyLogAdapter};
use maos_kernel_core::inference::{router::MultiProviderRouter, InferencePortAdapter};
use maos_kernel_core::security::RingCryptoProvider;
use maos_kernel_core::telemetry::{iac_rt::IacRtMetrics, TelemetryStreamAdapter};
use maos_providers::{GeminiProvider, OpenAiProvider, Provider};
use serde_json::{json, Value};

const PID: u32 = 31;
const ANSWER: &str = "answer-must-not-escape";

fn server(reply: Value) -> (String, thread::JoinHandle<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let task = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(5);
        let (mut stream, _) = loop {
            match listener.accept() {
                Ok(connection) => break connection,
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        && Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("loopback request not received: {error}"),
            }
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut request_line = String::new();
        reader.read_line(&mut request_line).unwrap();
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = n.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let payload = reply.to_string();
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", payload.len(), payload).unwrap();
        (request_line, serde_json::from_slice(&body).unwrap())
    });
    (url, task)
}

fn witness(provider: &str, returned: Option<&str>, observed: Option<&str>, record: bool) {
    let requested = if provider == "gemini" {
        "gemini-3.5-flash-lite"
    } else {
        "gpt-4o-mini"
    };
    let reply = if provider == "gemini" {
        let mut reply = json!({"candidates": [{"content": {"parts": [{"text": ANSWER}]}, "finishReason": "STOP"}],
            "usageMetadata": {"promptTokenCount": 13, "candidatesTokenCount": 7, "thoughtsTokenCount": 5}});
        if let Some(model) = returned {
            reply["modelVersion"] = json!(model);
        }
        reply
    } else {
        let mut reply = json!({"choices": [{"message": {"content": ANSWER}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 13, "completion_tokens": 7}});
        if let Some(model) = returned {
            reply["model"] = json!(model);
        }
        reply
    };
    let (url, server) = server(reply);
    let transport = Arc::new(IoSubsystemAdapter::new());
    let driver: Arc<dyn Provider> = if provider == "gemini" {
        Arc::new(
            GeminiProvider::with_api_key(
                maos_domain::outbound::fixture::policed(transport),
                url,
                requested.into(),
                "fixture-key".into(),
            )
            .unwrap(),
        )
    } else {
        Arc::new(
            OpenAiProvider::with_api_key(
                maos_domain::outbound::fixture::policed(transport),
                url,
                requested.into(),
                "fixture-key".into(),
            )
            .unwrap(),
        )
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recorded.json");
    let recorder = record.then(|| {
        Arc::new(CassetteRecorder::new(
            path.clone(),
            "witness".into(),
            "attribution".into(),
        ))
    });
    let driver: Arc<dyn Provider> = match &recorder {
        Some(recorder) => Arc::new(CassetteRecordProvider::new(driver, Arc::clone(recorder))),
        None => driver,
    };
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
        Ed25519SigningKey::new([31; 32]),
        31,
        policy,
        audit_tx,
        maos_kernel_core::capability::cap_quota::CapQuotaTracker::new(),
        Arc::new(WorkingMemoryStore::new()),
        Arc::new(TelemetryStreamAdapter::default()),
    ));
    let token = capabilities
        .issue_with_mediation(PID, scope, 60, [0; 32], IntentClass::Standard)
        .unwrap();
    let token_id = token.token_id.0;
    let tl = Arc::new(TransparencyLogAdapter::open_in_memory(31));
    let router = Arc::new(MultiProviderRouter::new(
        BTreeMap::from([(provider.to_owned(), driver)]),
        Some(provider.into()),
    ));
    let kernel = InferencePortAdapter::new(
        router,
        capabilities,
        Arc::clone(&tl),
        Arc::new(IacRtMetrics::new()),
    );
    let host = model_attribution::ModelAttributionPort::new(kernel, Arc::clone(&tl));
    let result = host.complete(InferenceRequest::new(
        PID,
        token,
        "hello".into(),
        InferenceOptions::default(),
        Some(provider.into()),
        vec![],
    ));
    let (request_line, body) = server.join().unwrap();
    if provider == "gemini" {
        assert!(
            request_line.contains(&format!("/models/{requested}:generateContent")),
            "{request_line}"
        );
    } else {
        assert_eq!(body["model"], requested);
    }
    if observed == Some(requested) {
        assert_eq!(result.unwrap().text, ANSWER);
    } else {
        assert!(
            result.is_err(),
            "mismatched or absent identity must not expose the answer"
        );
    }
    if let Some(recorder) = recorder {
        if observed == Some(requested) {
            assert_eq!(
                recorder.flush().unwrap(),
                FlushOutcome::Written { entries: 1 }
            );
            let cassette: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(cassette["entries"][0]["response"]["text"], ANSWER);
        } else {
            let error = recorder.flush().unwrap_err();
            assert!(
                error.contains("zero successful inference responses"),
                "{error}"
            );
            assert!(
                !path.exists(),
                "a refused response must not become a cassette"
            );
        }
    }
    let events = tl
        .query_frames(FrameFilter {
            kind: Some(FrameKind::TelemetryEvent),
            ..Default::default()
        })
        .unwrap();
    let pairs: Vec<_> = events
        .iter()
        .filter(|f| f.intent == "inference:model-attribution:v1")
        .collect();
    assert_eq!(pairs.len(), 1, "one observed pair per exchange");
    assert_eq!(&pairs[0].capability_token.unwrap()[..16], &token_id);
    let pair: Value = serde_json::from_slice(&pairs[0].payload_redacted).unwrap();
    let output = if provider == "gemini" { 12 } else { 7 };
    assert_eq!(pair["provider_id"], provider);
    assert_eq!(pair["requested_model"], requested);
    assert_eq!(pair["returned_model"], json!(observed));
    assert_eq!(pair["input_tokens"], 13);
    assert_eq!(pair["output_tokens"], output);
    let costs = tl
        .query_frames(FrameFilter {
            kind: Some(FrameKind::CostAttribution),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(costs.len(), 1, "one kernel cost frame per paid exchange");
    let cost: CostFrameBody = serde_json::from_slice(&costs[0].payload_redacted).unwrap();
    assert_eq!(cost.payload.provider, provider);
    assert_eq!(cost.payload.model, observed.unwrap_or(""));
    assert_eq!(cost.payload.dimensions[&CostDimension::TokensIn], 13);
    assert_eq!(cost.payload.dimensions[&CostDimension::TokensOut], output);
}

#[test]
fn openai_model_identity_is_accounted_before_refusal() {
    for (returned, observed) in [
        (Some("gpt-4o-mini"), Some("gpt-4o-mini")),
        (Some("gpt-4o"), Some("gpt-4o")),
        (None, None),
        (Some("bad model"), None),
    ] {
        witness("openai", returned, observed, false);
    }
}

#[test]
fn gemini_model_identity_and_thought_tokens_are_accounted_before_refusal() {
    for (returned, observed) in [
        (Some("gemini-3.5-flash-lite"), Some("gemini-3.5-flash-lite")),
        (Some("gemini-2.5-pro"), Some("gemini-2.5-pro")),
        (None, None),
    ] {
        witness("gemini", returned, observed, false);
    }
}

#[test]
fn captured_recording_keeps_only_attributed_successes() {
    witness("openai", Some("gpt-4o-mini"), Some("gpt-4o-mini"), true);
    witness("openai", Some("gpt-4o"), Some("gpt-4o"), true);
    witness("openai", None, None, true);
}
