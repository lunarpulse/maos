//! The call token `GovernedInference::complete` mints lives for the hook deadline plus the drain.
//! The policy table here is a throwaway for this test, never the daemon's table.

use super::*;
use maos_domain::invariants::i1::TokenId;
use maos_domain::invariants::i9::SandboxTier;
use maos_domain::ports::inference::InferenceResponse;
use maos_kernel_core::capability::cap_audit::CapAuditEvent;
use maos_kernel_core::capability::{
    cap_audit, cap_policy, cap_quota, cap_tokens, WorkingMemoryStore,
};

const PID: u32 = 7;

/// Hands the presented token's id to the test, then fails the call so no reply is built.
struct Capture(Arc<Mutex<Option<TokenId>>>);

impl InferencePort for Capture {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        *self.0.lock().unwrap() = Some(req.capability_token.token_id);
        Err(InferenceError::Timeout)
    }
}

struct Rig {
    inference: GovernedInference,
    seen: Arc<Mutex<Option<TokenId>>>,
    audit: tokio::sync::mpsc::Receiver<CapAuditEvent>,
}

impl Rig {
    fn new() -> Self {
        cap_tokens::init_monotonic_base();
        let mut policy = cap_policy::PolicyTableInner::default();
        policy.manifest_scopes.insert(
            PID,
            cap_policy::ManifestCapabilityScope {
                scopes: vec![Scope::ProviderInfer {
                    provider: "ollama".into(),
                }],
                declared_tier: SandboxTier(0),
                trust_tier: cap_policy::decision::TrustTier::Verified,
            },
        );
        let table = cap_policy::PolicyTable::new();
        table.update(policy);
        let (sender, audit) = cap_audit::channel();
        let capability = Arc::new(CapabilityRegistryAdapter::new(
            crate::crypto_provider::ring_provider(),
            cap_tokens::Ed25519SigningKey::new([9; 32]),
            1,
            Arc::new(table),
            sender,
            cap_quota::CapQuotaTracker::new(),
            Arc::new(WorkingMemoryStore::new()),
            Arc::default(),
        ));
        let seen = Arc::new(Mutex::new(None));
        let inference = GovernedInference {
            port: Arc::new(Capture(Arc::clone(&seen))),
            mode: InferenceMode::Live {
                max_calls: 10,
                providers: vec!["ollama".into()],
            },
            capability,
            enterprise: None,
            pdp: None,
            principal: None,
            meter: Default::default(),
        };
        Self {
            inference,
            seen,
            audit,
        }
    }

    /// The exact `ttl_secs` the issuer recorded for the token `complete` minted for one call.
    /// The issuer derives the token's expiry from this same value.
    fn minted_ttl_secs(&mut self) -> u32 {
        let catalog = Catalog::parse(
            &std::fs::read_to_string(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../examples/workflows/catalog-live.toml"
            ))
            .unwrap(),
        )
        .unwrap();
        let topology = Topology::parse(
            &std::fs::read_to_string(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../examples/workflows/invoice-evidence.toml"
            ))
            .unwrap(),
        )
        .unwrap();
        let plan = Plan::resolve(topology, &catalog, None).unwrap();
        let agent = &plan.agents["invoice-evidence-extractor"];
        let task = Task {
            invocation_id: "t".into(),
            input: json!({"excerpt": "PO-731"}),
        };
        *self.seen.lock().unwrap() = None;
        assert!(self.inference.complete(PID, agent, &task).is_err());
        let token_id = self.seen.lock().unwrap().expect("the port saw a token");
        let mut ttls = Vec::new();
        while let Ok(event) = self.audit.try_recv() {
            if let CapAuditEvent::Issue {
                token_id: id,
                ttl_secs,
                ..
            } = event
            {
                if id == token_id {
                    ttls.push(ttl_secs);
                }
            }
        }
        assert_eq!(ttls.len(), 1, "one issue event for the minted token");
        ttls[0]
    }
}

/// One test, in order, because the timing override is process-wide and set at most once.
#[test]
fn the_minted_call_token_lives_for_the_hook_deadline_plus_the_drain() {
    let shipped = CallTiming::SHIPPED;
    assert_eq!(shipped.hook_deadline_secs, 30);
    assert_eq!(shipped.drain_secs, 120);
    assert_eq!(shipped.token_ttl_secs(), 150);
    assert!(u64::from(shipped.token_ttl_secs()) >= shipped.hook_deadline_secs + shipped.drain_secs);

    let mut rig = Rig::new();

    // No override: the token a shipped binary mints lives exactly 150 s.
    assert_eq!(call_timing(), shipped);
    assert_eq!(rig.minted_ttl_secs(), 150);

    // On a shortened timing the lifetime follows exactly: deadline + drain, here 2 + 6.
    TIMING
        .set(CallTiming {
            hook_deadline_secs: 2,
            drain_secs: 6,
        })
        .unwrap();
    assert_eq!(rig.minted_ttl_secs(), 8);
}
