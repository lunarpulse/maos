#![allow(dead_code)]
//! Shared harness of the continuation tests: the real kernel Inference Port
//! over the real Anthropic driver and a counting transport, with documented-shape
//! synthetic replies (see `crates/maos-providers/tests/fixtures/continuation/README.md`).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use maos_bin::continuation_tracer::{
    registry_authority, EventSource, EventSourceError, Tracer, TurnSpec,
};
use maos_domain::cost::CostScope;
use maos_domain::invariants::i1::{CapabilityToken, IntentClass, Scope};
use maos_domain::invariants::i9::SandboxTier;
use maos_domain::ports::continuation::ContinuationOwner;
use maos_domain::ports::crypto::{CryptoError, CryptoProvider};
use maos_domain::ports::io_subsystem::{HttpExchange, IoError};
use maos_domain::ports::IoSubsystemPort;
use maos_domain::ports::SecretKey;
use maos_kernel_core::capability::cap_audit;
use maos_kernel_core::capability::cap_policy::{
    decision::TrustTier, ManifestCapabilityScope, PolicyTable, PolicyTableInner,
};
use maos_kernel_core::capability::cap_quota::CapQuotaTracker;
use maos_kernel_core::capability::cap_tokens::{init_monotonic_base, Ed25519SigningKey};
use maos_kernel_core::capability::{CapabilityRegistryAdapter, WorkingMemoryStore};
use maos_kernel_core::iac::transparency_log::TransparencyLogAdapter;
use maos_kernel_core::inference::router::MultiProviderRouter;
use maos_kernel_core::inference::InferencePortAdapter;
use maos_kernel_core::telemetry::iac_rt::IacRtMetrics;
use maos_kernel_core::telemetry::TelemetryStreamAdapter;
use maos_providers::{AnthropicProvider, GeminiProvider, OpenAiProvider, Provider};
use serde_json::{json, Value};

pub const PID: u32 = 7;
pub const KEY: &str = "sk-ant-api03-ISOLATION-TEST-KEY-0123456789";
pub const ENDPOINT: &str = "https://api.anthropic.com";
pub const MARKER: &str = "ARTIFACT-MARKER-5d21";

pub const FIRST_REPLY: &str =
    include_str!("../../../maos-providers/tests/fixtures/continuation/first_reply.json");
pub const FIRST_REPLY_NO_THINKING: &str = include_str!(
    "../../../maos-providers/tests/fixtures/continuation/first_reply_no_thinking.json"
);
pub const FINAL_REPLY: &str =
    include_str!("../../../maos-providers/tests/fixtures/continuation/final_reply.json");
pub const FIRST_BODY: &str =
    include_str!("../../../maos-providers/tests/fixtures/continuation/first_request_body.json");
pub const SECOND_BODY: &str =
    include_str!("../../../maos-providers/tests/fixtures/continuation/second_request_body.json");
pub const SECOND_BODY_ERROR: &str = include_str!(
    "../../../maos-providers/tests/fixtures/continuation/second_request_body_error.json"
);
pub const SECOND_BODY_NO_THINKING: &str = include_str!(
    "../../../maos-providers/tests/fixtures/continuation/second_request_body_no_thinking.json"
);

pub struct MockCrypto;

impl CryptoProvider for MockCrypto {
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
    fn sign_capability_token(&self, _: &[u8], token_bytes: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let mut sig = [0u8; 64];
        for (i, b) in token_bytes.iter().enumerate() {
            sig[i % 64] ^= *b;
        }
        Ok(sig.to_vec())
    }
}

/// Answers each POST with the next canned `(status, body)` and keeps what was sent.
pub struct Counting {
    pub replies: Mutex<VecDeque<(u16, String)>>,
    pub bodies: Mutex<Vec<String>>,
    pub posts: AtomicUsize,
}

impl Counting {
    pub fn with(replies: &[&str]) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies.iter().map(|r| (200, (*r).to_owned())).collect()),
            bodies: Mutex::default(),
            posts: AtomicUsize::new(0),
        })
    }

    pub fn posts(&self) -> usize {
        self.posts.load(Ordering::SeqCst)
    }

    pub fn body(&self, index: usize) -> String {
        self.bodies.lock().unwrap()[index].clone()
    }
}

impl IoSubsystemPort for Counting {
    fn http_get(&self, _: &str) -> Result<Vec<u8>, IoError> {
        panic!("unexpected GET")
    }
    fn http_post(&self, _: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        panic!("the driver posts through the exchange")
    }
    fn http_post_exchange(
        &self,
        _: &str,
        body: &[u8],
        _: &[(&str, &str)],
        _: &str,
    ) -> Result<HttpExchange, IoError> {
        self.posts.fetch_add(1, Ordering::SeqCst);
        self.bodies
            .lock()
            .unwrap()
            .push(String::from_utf8(body.to_vec()).expect("utf-8"));
        let (status, reply) = self
            .replies
            .lock()
            .unwrap()
            .pop_front()
            .expect("a canned reply for every POST");
        Ok(HttpExchange {
            status,
            body: reply.into_bytes(),
            header: None,
        })
    }
}

/// The one owner a [`Calendar`] serves.
pub const CALENDAR_PRINCIPAL: &str = "alice";
pub const CALENDAR_TASK: &str = "task-1";

/// Whether `owner` is the one the single-owner test sources are configured for.
pub fn is_calendar_owner(owner: &ContinuationOwner) -> bool {
    owner.principal() == CALENDAR_PRINCIPAL && owner.task() == CALENDAR_TASK
}

/// A read-only calendar the tracer's operation runs against. It has one configured owner and
/// refuses every other before it records or reads anything.
pub struct Calendar {
    pub queries: Mutex<Vec<Value>>,
    pub fail: bool,
}

impl Calendar {
    pub fn new(fail: bool) -> Arc<Self> {
        Arc::new(Self {
            queries: Mutex::default(),
            fail,
        })
    }

    pub fn queries(&self) -> Vec<Value> {
        self.queries.lock().unwrap().clone()
    }
}

impl EventSource for Calendar {
    fn list_events_as(
        &self,
        owner: &ContinuationOwner,
        query: &Value,
    ) -> Result<Value, EventSourceError> {
        if !is_calendar_owner(owner) {
            return Err(EventSourceError::NotAuthorized);
        }
        self.queries.lock().unwrap().push(query.clone());
        if self.fail {
            return Err(EventSourceError::Unavailable);
        }
        let (Some(start), Some(end)) = (query["start"].as_str(), query["end"].as_str()) else {
            return Err(EventSourceError::InvalidQuery);
        };
        let events = [
            ("2026-12-19T09:30:00Z", "2026-12-19T10:00:00Z", "Standup"),
            ("2026-12-21T09:00:00Z", "2026-12-21T10:00:00Z", "Planning"),
        ];
        let matching: Vec<Value> = events
            .iter()
            .filter(|(s, _, _)| *s >= start && *s < end)
            .map(|(s, e, t)| json!({"end": e, "start": s, "title": t}))
            .collect();
        Ok(json!({ "events": matching }))
    }
}

pub struct World {
    pub registry: Arc<CapabilityRegistryAdapter>,
    pub log: Arc<TransparencyLogAdapter>,
    pub dir: tempfile::TempDir,
}

impl World {
    pub fn new() -> Self {
        init_monotonic_base();
        let policy = Arc::new(PolicyTable::new());
        let mut inner = PolicyTableInner::default();
        inner.manifest_scopes.insert(
            PID,
            ManifestCapabilityScope {
                scopes: ["anthropic", "openai", "gemini", "kimi", "ollama"]
                    .into_iter()
                    .map(|provider| Scope::ProviderInfer {
                        provider: provider.into(),
                    })
                    .collect(),
                declared_tier: SandboxTier(0),
                trust_tier: TrustTier::Verified,
            },
        );
        policy.update(inner);
        let (audit_tx, mut audit_rx) = cap_audit::channel();
        std::thread::spawn(move || while audit_rx.blocking_recv().is_some() {});
        let registry = Arc::new(CapabilityRegistryAdapter::new(
            Arc::new(MockCrypto) as Arc<dyn CryptoProvider>,
            Ed25519SigningKey::new([0u8; 32]),
            0xDEAD_BEEF,
            policy,
            audit_tx,
            CapQuotaTracker::new(),
            Arc::new(WorkingMemoryStore::new()),
            Arc::new(TelemetryStreamAdapter::default()),
        ));
        let dir = tempfile::tempdir().unwrap();
        let log = Arc::new(
            TransparencyLogAdapter::open(&dir.path().join("transparency.sqlite"), 0x34_01).unwrap(),
        );
        Self { registry, log, dir }
    }

    /// A port over `driver` registered as `anthropic`, sharing this world's registry and log.
    pub fn port(&self, driver: Arc<dyn Provider>) -> Arc<InferencePortAdapter> {
        self.port_as("anthropic", driver)
    }

    /// A port over `driver` registered as `id`, sharing this world's registry and log.
    pub fn port_as(&self, id: &str, driver: Arc<dyn Provider>) -> Arc<InferencePortAdapter> {
        let router = Arc::new(MultiProviderRouter::new(
            [(id.to_owned(), driver)].into_iter().collect(),
            Some(id.into()),
        ));
        Arc::new(InferencePortAdapter::new(
            router,
            Arc::clone(&self.registry),
            Arc::clone(&self.log),
            Arc::new(IacRtMetrics::new()),
        ))
    }

    /// A token for the Spirit whose root-bound scope is `(principal, task)`.
    pub fn token(&self, scope: CostScope) -> CapabilityToken {
        self.token_for("anthropic", scope)
    }

    /// A token for `provider` whose root-bound scope is `scope`.
    pub fn token_for(&self, provider: &str, scope: CostScope) -> CapabilityToken {
        let token = self
            .registry
            .issue_with_mediation(
                PID,
                Scope::ProviderInfer {
                    provider: provider.into(),
                },
                300,
                [0u8; 32],
                IntentClass::Standard,
            )
            .expect("the declared scope is issuable");
        assert!(self.registry.bind_cost_scope(&token.token_id, scope));
        token
    }

    pub fn owned_token(&self, principal: &str, task: &str) -> CapabilityToken {
        self.token(CostScope {
            session_principal: Some(principal.into()),
            task_ref: Some(task.into()),
        })
    }

    pub fn owned_token_for(&self, provider: &str, principal: &str, task: &str) -> CapabilityToken {
        self.token_for(
            provider,
            CostScope {
                session_principal: Some(principal.into()),
                task_ref: Some(task.into()),
            },
        )
    }

    pub fn tracer(&self, port: Arc<InferencePortAdapter>, calendar: Arc<Calendar>) -> Tracer {
        Tracer::new(
            port,
            registry_authority(Arc::clone(&self.registry)),
            calendar,
        )
    }

    /// Every byte the transparency log wrote to disk, database and journal files.
    pub fn log_bytes(&self) -> Vec<u8> {
        let mut all = Vec::new();
        for entry in std::fs::read_dir(self.dir.path()).unwrap() {
            all.extend(std::fs::read(entry.unwrap().path()).unwrap());
        }
        all
    }
}

pub fn driver(transport: &Arc<Counting>) -> Arc<AnthropicProvider> {
    Arc::new(
        AnthropicProvider::with_api_key(
            maos_domain::outbound::fixture::policed(transport.clone()),
            ENDPOINT.into(),
            "claude-haiku-5-5".into(),
            KEY.into(),
        )
        .unwrap(),
    )
}

pub fn spec() -> TurnSpec {
    TurnSpec {
        system: Some(
            "You are a calendar assistant. Read the calendar with list_events and never invent \
             events."
                .into(),
        ),
        prompt: "What is on my calendar for 2026-12-19?".into(),
        provider_id: Some("anthropic".into()),
        model_id: None,
        max_tokens: 1024,
    }
}

/// The two bodies are the same JSON. Key order is the build's business here
/// (this crate links `serde_json` with ordered maps); the byte goldens are
/// checked in `maos-providers`.
pub fn assert_same_json(sent: &str, golden: &str) {
    let sent: Value = serde_json::from_str(sent).expect("the sent body is JSON");
    let golden: Value = serde_json::from_str(golden).expect("the golden is JSON");
    assert_eq!(sent, golden);
}

pub fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

/// One vendor that carries a tool turn, with its documented-shape synthetic replies.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Vendor {
    OpenAi,
    Gemini,
    Kimi,
}

pub const VENDORS: [Vendor; 3] = [Vendor::OpenAi, Vendor::Gemini, Vendor::Kimi];

macro_rules! fx {
    ($dir:literal, $file:literal) => {
        include_str!(concat!(
            "../../../maos-providers/tests/fixtures/continuation/",
            $dir,
            "/",
            $file
        ))
    };
}

impl Vendor {
    pub fn id(self) -> &'static str {
        match self {
            Vendor::OpenAi => "openai",
            Vendor::Gemini => "gemini",
            Vendor::Kimi => "kimi",
        }
    }

    pub fn model(self) -> &'static str {
        match self {
            Vendor::OpenAi => "gpt-6-sol",
            Vendor::Gemini => "gemini-3.5-flash-lite",
            Vendor::Kimi => "kimi-k3.1-pro",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Vendor::OpenAi => "sk-OPENAI-ISOLATION-KEY-0123456789",
            Vendor::Gemini => "AIzaGEMINI-ISOLATION-KEY-0123456789",
            Vendor::Kimi => "sk-KIMI-ISOLATION-KEY-0123456789",
        }
    }

    pub fn kind(self) -> maos_domain::ports::continuation::ContinuationKind {
        use maos_domain::ports::continuation::ContinuationKind as K;
        match self {
            Vendor::OpenAi => K::OpenAiOutputItems,
            Vendor::Gemini => K::GeminiModelContent,
            Vendor::Kimi => K::KimiAssistantMessage,
        }
    }

    pub fn first_reply(self) -> &'static str {
        match self {
            Vendor::OpenAi => fx!("openai", "first_reply.json"),
            Vendor::Gemini => fx!("gemini", "first_reply.json"),
            Vendor::Kimi => fx!("kimi", "first_reply.json"),
        }
    }

    pub fn final_reply(self) -> &'static str {
        match self {
            Vendor::OpenAi => fx!("openai", "final_reply.json"),
            Vendor::Gemini => fx!("gemini", "final_reply.json"),
            Vendor::Kimi => fx!("kimi", "final_reply.json"),
        }
    }

    pub fn first_body(self) -> &'static str {
        match self {
            Vendor::OpenAi => fx!("openai", "first_request_body.json"),
            Vendor::Gemini => fx!("gemini", "first_request_body.json"),
            Vendor::Kimi => fx!("kimi", "first_request_body.json"),
        }
    }

    pub fn second_body(self) -> &'static str {
        match self {
            Vendor::OpenAi => fx!("openai", "second_request_body.json"),
            Vendor::Gemini => fx!("gemini", "second_request_body.json"),
            Vendor::Kimi => fx!("kimi", "second_request_body.json"),
        }
    }

    pub fn driver_with(
        self,
        transport: &Arc<Counting>,
        endpoint: &str,
        key: &str,
    ) -> Arc<dyn Provider> {
        match self {
            Vendor::OpenAi => Arc::new(
                OpenAiProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(transport.clone()),
                    endpoint.into(),
                    self.model().into(),
                    key.into(),
                )
                .unwrap(),
            ),
            Vendor::Gemini => Arc::new(
                GeminiProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(transport.clone()),
                    endpoint.into(),
                    self.model().into(),
                    key.into(),
                )
                .unwrap(),
            ),
            Vendor::Kimi => Arc::new(
                OpenAiProvider::compatible(
                    "kimi",
                    SecretKey::KimiApiKey,
                    maos_domain::outbound::fixture::policed(transport.clone()),
                    endpoint.into(),
                    self.model().into(),
                    Some(Arc::new(KeyStore(key.into()))),
                )
                .unwrap(),
            ),
        }
    }

    /// The vendor's own plain https origin: the only one a tool turn is carried on.
    pub fn endpoint(self) -> &'static str {
        match self {
            Vendor::OpenAi => "https://api.openai.com",
            Vendor::Gemini => "https://generativelanguage.googleapis.com",
            Vendor::Kimi => "https://api.moonshot.ai",
        }
    }

    pub fn driver(self, transport: &Arc<Counting>) -> Arc<dyn Provider> {
        self.driver_with(transport, self.endpoint(), self.key())
    }

    /// The turn of this vendor: no system prompt, since none of these wires has a
    /// documented place for one.
    pub fn spec(self) -> TurnSpec {
        TurnSpec {
            system: None,
            provider_id: Some(self.id().into()),
            ..spec()
        }
    }
}

/// A secret store holding one value for any key.
pub struct KeyStore(pub String);

impl maos_domain::ports::SecretStore for KeyStore {
    fn get(&self, _: SecretKey) -> Result<Option<String>, maos_domain::ports::SecretStoreError> {
        Ok(Some(self.0.clone()))
    }
    fn put(&self, _: SecretKey, _: &str) -> Result<(), maos_domain::ports::SecretStoreError> {
        Ok(())
    }
    fn delete(
        &self,
        _: SecretKey,
    ) -> Result<maos_domain::ports::SecretDeleteStatus, maos_domain::ports::SecretStoreError> {
        Ok(maos_domain::ports::SecretDeleteStatus::Absent)
    }
    fn is_healthy(&self) -> bool {
        true
    }
}
