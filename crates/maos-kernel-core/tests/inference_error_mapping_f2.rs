#![forbid(unsafe_code)]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use maos_domain::invariants::i1::{IntentClass, Scope};
use maos_domain::invariants::i9::SandboxTier;
use maos_domain::ports::crypto::{CryptoError, CryptoProvider};
use maos_domain::ports::inference::{
    InferenceError, InferenceOptions, InferenceRequest, InferenceResponse,
};
use maos_domain::ports::io_subsystem::{HttpExchange, IoError, IoSubsystemPort};
use maos_domain::ports::InferencePort;
use maos_kernel_core::capability::cap_policy::{
    decision::TrustTier, ManifestCapabilityScope, PolicyTable, PolicyTableInner,
};
use maos_kernel_core::capability::cap_quota::{CapQuotaTracker, IssuanceQuota};
use maos_kernel_core::capability::cap_tokens::{init_monotonic_base, Ed25519SigningKey};
use maos_kernel_core::capability::{cap_audit, CapabilityRegistryAdapter, WorkingMemoryStore};
use maos_kernel_core::iac::transparency_log::{FrameFilter, FrameKind};
use maos_kernel_core::iac::{IacBusAdapter, TransparencyLogAdapter};
use maos_kernel_core::inference::router::MultiProviderRouter;
use maos_kernel_core::inference::InferencePortAdapter;
use maos_kernel_core::telemetry::iac_rt::IacRtMetrics;
use maos_kernel_core::telemetry::TelemetryStreamAdapter;
use maos_providers::{AnthropicProvider, Provider, ProviderError};

const PID: u32 = 7;
const MODEL: &str = "claude-haiku-5-5";
const KEY: &str = "sk-ant-test-secret-long-enough";

struct Crypto;
impl CryptoProvider for Crypto {
    fn verify_signature(&self, _: &[u8], _: &[u8], _: &[u8]) -> Result<(), CryptoError> {
        Ok(())
    }
    fn seal_for_export(
        &self,
        _: &[u8],
        _: &[u8],
        _: &[u8],
        p: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        Ok(p.to_vec())
    }
    fn sign_capability_token(&self, _: &[u8], bytes: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let mut sig = [0u8; 64];
        for (i, b) in bytes.iter().enumerate() {
            sig[i % 64] ^= *b;
        }
        Ok(sig.to_vec())
    }
}

struct Transport {
    replies: Mutex<VecDeque<HttpExchange>>,
    calls: AtomicUsize,
}
impl IoSubsystemPort for Transport {
    fn http_get(&self, _: &str) -> Result<Vec<u8>, IoError> {
        unreachable!()
    }
    fn http_post(&self, _: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        unreachable!()
    }
    fn http_post_exchange(
        &self,
        _: &str,
        _: &[u8],
        _: &[(&str, &str)],
        header: &str,
    ) -> Result<HttpExchange, IoError> {
        assert_eq!(header, "retry-after");
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(self
            .replies
            .lock()
            .unwrap()
            .pop_front()
            .expect("unexpected wire call"))
    }
}

struct CountingProvider {
    inner: AnthropicProvider,
    calls: AtomicUsize,
}
impl Provider for CountingProvider {
    fn complete(&self, req: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.complete(req)
    }
}

fn rig(
    replies: Vec<HttpExchange>,
    model: &str,
    fallback: bool,
) -> (
    InferencePortAdapter,
    Arc<TransparencyLogAdapter>,
    Arc<IacBusAdapter>,
    InferenceRequest,
    Arc<Transport>,
    Arc<CountingProvider>,
) {
    init_monotonic_base();
    let policy = Arc::new(PolicyTable::new());
    let mut inner = PolicyTableInner::default();
    let scope = Scope::ProviderInfer {
        provider: "anthropic".into(),
    };
    inner.manifest_scopes.insert(
        PID,
        ManifestCapabilityScope {
            scopes: vec![scope.clone()],
            declared_tier: SandboxTier(0),
            trust_tier: TrustTier::Verified,
        },
    );
    policy.update(inner);
    let (audit, mut drain) = cap_audit::channel();
    std::thread::spawn(move || while drain.blocking_recv().is_some() {});
    let registry = Arc::new(CapabilityRegistryAdapter::new(
        Arc::new(Crypto),
        Ed25519SigningKey::new([0x18; 32]),
        0x31_02,
        policy,
        audit,
        CapQuotaTracker::with_quota(IssuanceQuota {
            budget_per_window: 64,
            window: Duration::from_secs(3600),
        }),
        Arc::new(WorkingMemoryStore::new()),
        Arc::new(TelemetryStreamAdapter::default()),
    ));
    let token = registry
        .issue_with_mediation(PID, scope, 60, [0; 32], IntentClass::Standard)
        .unwrap();
    let transport = Arc::new(Transport {
        replies: Mutex::new(replies.into()),
        calls: AtomicUsize::new(0),
    });
    let provider = Arc::new(CountingProvider {
        inner: AnthropicProvider::with_api_key(
            maos_domain::outbound::fixture::policed(transport.clone()),
            "http://127.0.0.1:9".into(),
            MODEL.into(),
            KEY.into(),
        )
        .unwrap(),
        calls: AtomicUsize::new(0),
    });
    let router = Arc::new(MultiProviderRouter::new(
        [("anthropic".into(), provider.clone() as Arc<dyn Provider>)]
            .into_iter()
            .collect(),
        Some("anthropic".into()),
    ));
    let tl = Arc::new(TransparencyLogAdapter::open_in_memory(0x31_02));
    let iac = Arc::new(IacBusAdapter::new(
        Arc::new(maos_kernel_core::iac::Mailbox::new(Arc::new(
            IacRtMetrics::new(),
        ))),
        tl.clone(),
    ));
    let inference =
        InferencePortAdapter::new(router, registry, tl.clone(), Arc::new(IacRtMetrics::new()))
            .with_iac(iac.clone());
    let req = InferenceRequest::new(
        PID,
        token,
        "hello".into(),
        InferenceOptions {
            model_id: Some(model.into()),
            ..InferenceOptions::default()
        },
        Some("anthropic".into()),
        if fallback {
            vec!["anthropic".into()]
        } else {
            vec![]
        },
    );
    (inference, tl, iac, req, transport, provider)
}

fn exchange(status: u16, body: &str, header: Option<&str>) -> HttpExchange {
    HttpExchange {
        status,
        body: body.as_bytes().to_vec(),
        header: header.map(str::to_owned),
    }
}
fn rows(
    tl: &TransparencyLogAdapter,
    kind: FrameKind,
) -> Vec<maos_kernel_core::iac::transparency_log::TransparencyLogEntry> {
    tl.query_frames(FrameFilter {
        kind: Some(kind),
        ..Default::default()
    })
    .unwrap()
}

#[test]
fn refused_pin_is_typed_terminal_and_absent_from_legacy_intent() {
    let pin = "private pin with spaces";
    let (inference, tl, _, req, transport, provider) = rig(vec![], pin, true);
    let err = inference.complete(req).unwrap_err();
    assert!(matches!(err, InferenceError::ModelPinRefused), "{err:?}");
    assert!(!err.to_string().contains(pin));
    assert!(!format!("{err:?}").contains(pin));
    assert_eq!(provider.calls.load(Ordering::SeqCst), 1, "no fallback");
    assert_eq!(transport.calls.load(Ordering::SeqCst), 0, "no transport");
    let calls = rows(&tl, FrameKind::InferenceCall);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].intent, "infer:anthropic->unknown:default");
    assert!(!calls[0].intent.contains(pin));
}

#[test]
fn malformed_response_is_not_a_pin_refusal() {
    let (inference, tl, _, req, transport, provider) =
        rig(vec![exchange(200, "not-json", None)], MODEL, true);
    let err = inference.complete(req).unwrap_err();
    assert!(
        matches!(err, InferenceError::MalformedResponse(_)),
        "{err:?}"
    );
    assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
    assert_eq!(transport.calls.load(Ordering::SeqCst), 1);
    let calls = rows(&tl, FrameKind::InferenceCall);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].intent, "infer:anthropic->unknown:default");
}

async fn terminal_429(header: Option<&str>, expected: u64) {
    let (inference, tl, iac, req, transport, _) = rig(
        vec![exchange(429, r#"{"retry_after":9}"#, header)],
        MODEL,
        false,
    );
    let mut mailbox = iac
        .register_spirit_typed(&maos_spirit_abi::identity::SpiritId::from(format!(
            "spirit:{PID}"
        )))
        .unwrap();
    let err = inference.complete(req).unwrap_err();
    assert!(
        matches!(err, InferenceError::RateLimited { retry_after_ms } if retry_after_ms == expected),
        "{err:?}"
    );
    assert_eq!(transport.calls.load(Ordering::SeqCst), 1);
    let (kind, frame) = tokio::time::timeout(Duration::from_secs(5), mailbox.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(kind, maos_spirit_abi::identity::FrameKind::RateLimited);
    let maos_domain::frame::FramePayload::RateLimited(payload) = frame.payload else {
        panic!("wrong payload")
    };
    assert_eq!(payload.retry_after_ms, expected);
    let entries = rows(&tl, FrameKind::RateLimited);
    assert_eq!(entries.len(), 1);
    let payload: maos_domain::frame::FramePayload =
        serde_json::from_slice(&entries[0].payload_redacted).unwrap();
    let maos_domain::frame::FramePayload::RateLimited(payload) = payload else {
        panic!("wrong journal payload")
    };
    assert_eq!(payload.retry_after_ms, expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn header_delay_is_delivered_and_journaled_not_body_delay() {
    terminal_429(Some("2"), 2000).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn missing_header_uses_default_not_body_delay() {
    terminal_429(None, 5000).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn successful_fallback_does_not_emit_terminal_rate_limit() {
    let success = r#"{"model":"claude-haiku-5-5","content":[{"type":"text","text":"fallback"}],"stop_reason":"end_turn","usage":{"input_tokens":1,"output_tokens":1}}"#;
    let (inference, tl, iac, req, transport, provider) = rig(
        vec![
            exchange(429, r#"{"retry_after":9}"#, Some("2")),
            exchange(200, success, None),
        ],
        MODEL,
        true,
    );
    let mut mailbox = iac
        .register_spirit_typed(&maos_spirit_abi::identity::SpiritId::from(format!(
            "spirit:{PID}"
        )))
        .unwrap();
    assert_eq!(inference.complete(req).unwrap().text, "fallback");
    assert_eq!(transport.calls.load(Ordering::SeqCst), 2);
    assert_eq!(provider.calls.load(Ordering::SeqCst), 2);
    assert!(
        tokio::time::timeout(Duration::from_millis(100), mailbox.recv())
            .await
            .is_err()
    );
    assert!(rows(&tl, FrameKind::RateLimited).is_empty());
}
