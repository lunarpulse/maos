//! Story 24.5 — per-Spirit PDP subjects (Epic 24's exit session for R5).
//!
//! A receiving Host serves a consented collective digest read for one originating Spirit and
//! refuses another under the SAME unchanged posture, and the verified operator the request was
//! made for is a second, independent policy input.
//!
//! # What is real
//! * **The producer** is the production [`CollectiveDigestProducer`] the daemon installs on the
//!   operator door; no test constructs a delegation. In the journey it is reached through the
//!   production listener + real `OperatorDoor` + real `OperatorAdmission` (real OIDC verifier,
//!   real Cedar operator policy), a real scheduler with two real running Spirits, and the real
//!   `CohortDigestDistributor` over a real mTLS `TcpA2ATransport` pair with pinned certs.
//! * **The receiver** is the real `CohortManifestState` behind the production
//!   `GovernedDigestReadPort`, whose governor runs the production `admit_and_mint` (delegation
//!   verification at the receiver's clock, the real Cedar `CedarPolicyAdapter` through the real
//!   `EnterprisePdpRuntime`, the real kernel capability registry mint for the local control PID).
//! * Verdicts are never substituted: the evaluator wrapper only COUNTS calls and delegates.
//!
//! # What is scripted (and why)
//! * The two clocks (sender, receiver) are injected atomics so the expiry boundary is exact.
//! * The matrix tests use an in-process router that hands the frame to the receiver's real port
//!   exactly as the TCP router does after authentication; the journey uses real TCP.
//!
//! # Plants (each: anchor, mutation, red test)
//! See the story's Implementation Notes; each is run once against a green baseline.
use super::*;

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use ed25519_dalek::SigningKey;
use maos_a2a_core::router::A2APeerRouter;
use maos_a2a_core::{
    A2AError, A2AJsonRpcRequest, A2AJsonRpcResponse, DigestReadPort, COHORT_INTENT_DIGEST_READ,
};
use maos_bin::collective_digest_producer::{
    CollectiveDigestProducer, ProducerRefusal, UnixClock, DELEGATION_MAX_LIFETIME_SECS,
};
use maos_bin::collective_governance::{admit_and_mint, DelegationVerifier};
use maos_bin::enterprise_pdp_runtime::EnterprisePdpRuntime;
use maos_bin::governed_digest_read::{
    CollectiveReadGovernor, CollectiveReadRequest, GovernedDigestReadPort,
};
use maos_bin::operator_door::{BinPrivateOps, DoorProbe};
use maos_bin::operator_wiring::OperatorAdmission;
use maos_cohort::{
    CohortAuditEvent, CohortAuditSink, CohortAuthority, CohortDigestDistributor, CohortError,
    CohortManifest, CohortManifestState, CohortMember, ConsentMatrix, ConsentTuple,
    DelegatedOperator, DigestDelegation, DigestReadControl, InMemoryCohortAuditSink,
    ManifestSignature, PinnedAuthorityKeys, COHORT_SCHEMA_V1, DIGEST_DAILY_SCOPE,
    RESERVED_INTENT_HALT_RECEIPT, RESERVED_INTENT_REISSUE,
};
use maos_control::{OperatorCommandPort, OperatorHttpConfig, OperatorHttpServer};
use maos_domain::frame::{FramePayload, IacFrame};
use maos_domain::ports::identity_assertion::AuthenticatedPrincipal;
use maos_domain::ports::{
    CollectiveDecision, CollectiveDecisionError, CollectiveSubject, PolicyDecisionError,
    PolicyDecisionPort, PolicyDecisionRequest, PolicyVerdict,
};
use maos_kernel_core::capability::cap_policy::{decision::TrustTier, ManifestCapabilityScope};
use maos_kernel_core::capability::{
    cap_audit,
    cap_policy::PolicyTable,
    cap_quota::{CapQuotaTracker, IssuanceQuota},
    cap_tokens::Ed25519SigningKey,
    CapabilityRegistryAdapter, WorkingMemoryStore,
};
use maos_pdp::CedarPolicyAdapter;
use maos_spirit_abi::identity::HostId;

const HOST_A: &str = "host-a";
const HOST_B: &str = "host-b";
/// The local control Spirit's PID on the receiving Host: the mint owner, never the subject.
const MINT_PID: u32 = 4242;
const REG_NONCE: u64 = 0x2405;
/// The sending Host's boot nonce (the incarnation).
const BOOT_B: u64 = 0x24_05_b0;
/// A fixed "now" far from any real clock; every matrix timestamp is relative to it.
const T0: u64 = 1_800_000_000;
/// Every operator assertion in the matrix expires this long after `T0`.
const OPERATOR_EXP: u64 = T0 + 3_600;
const READ_PERMIT_KEY: &str = "loom.read";

// ── the receiving Host ───────────────────────────────────────────────────────────────────────

/// The real Cedar adapter behind a call counter: it forwards every request unchanged and
/// substitutes nothing.
struct CountingCedar {
    inner: CedarPolicyAdapter,
    evaluations: AtomicUsize,
    last: Mutex<Option<PolicyDecisionRequest>>,
}

impl PolicyDecisionPort for CountingCedar {
    fn load_policy(&self, text: &str) -> Result<(), PolicyDecisionError> {
        self.inner.load_policy(text)
    }

    fn evaluate(
        &self,
        requests: &[PolicyDecisionRequest],
    ) -> Result<Vec<PolicyVerdict>, PolicyDecisionError> {
        self.evaluations.fetch_add(requests.len(), Ordering::SeqCst);
        *self.last.lock().unwrap() = requests.last().cloned();
        self.inner.evaluate(requests)
    }

    fn is_healthy(&self) -> bool {
        self.inner.is_healthy()
    }
}

/// What `main.rs::EnterpriseDaemonGovernance::govern_collective_read` does for the delegation,
/// policy and mint steps: the production `admit_and_mint`.
struct Governor {
    verifier: DelegationVerifier,
    capability: CapabilityRegistryAdapter,
    pdp: EnterprisePdpRuntime,
    minted: AtomicUsize,
    /// `(spirit, operator subject)` of every admitted read, in order.
    admitted: Mutex<Vec<(String, String)>>,
    _audit: Box<dyn std::any::Any + Send + Sync>,
}

impl CollectiveReadGovernor for Governor {
    fn govern(&self, request: &CollectiveReadRequest<'_>) -> Result<(), String> {
        let (_token, decision) = admit_and_mint(
            &self.verifier,
            &self.capability,
            None,
            Some(&self.pdp),
            MINT_PID,
            request.requester,
            request.request_id,
            request.delegation,
            60,
        )?;
        self.minted.fetch_add(1, Ordering::SeqCst);
        self.admitted.lock().unwrap().push((
            decision.subject().spirit().to_owned(),
            decision.operator()["subject"].clone(),
        ));
        Ok(())
    }
}

#[derive(Debug, Default)]
struct StepClock;

impl maos_kernel_core::capability::cap_quota::QuotaClock for StepClock {
    fn now_ns(&self) -> u64 {
        0
    }
}

fn capability_registry() -> (
    CapabilityRegistryAdapter,
    Arc<PolicyTable>,
    Box<dyn std::any::Any + Send + Sync>,
) {
    maos_kernel_core::capability::cap_tokens::init_monotonic_base();
    let policy = Arc::new(PolicyTable::new());
    policy.inner().rcu(|old| {
        let mut next = (**old).clone();
        next.manifest_scopes.insert(
            MINT_PID,
            ManifestCapabilityScope {
                scopes: vec![maos_domain::invariants::i1::Scope::LoomRead],
                declared_tier: maos_domain::invariants::i9::SandboxTier::T3,
                trust_tier: TrustTier::Verified,
            },
        );
        Arc::new(next)
    });
    let (sender, receiver) = cap_audit::channel();
    let registry = CapabilityRegistryAdapter::new(
        Arc::new(maos_kernel_core::api::RingCryptoProvider),
        Ed25519SigningKey::new([0x24; 32]),
        REG_NONCE,
        Arc::clone(&policy),
        sender,
        CapQuotaTracker::with_clock(
            IssuanceQuota {
                budget_per_window: 1_000_000,
                window: Duration::from_secs(3600),
            },
            Arc::new(StepClock),
        ),
        Arc::new(WorkingMemoryStore::new()),
        Arc::new(maos_kernel_core::telemetry::TelemetryStreamAdapter::new(10)),
    );
    (registry, policy, Box::new(receiver))
}

fn authority() -> SigningKey {
    SigningKey::from_bytes(&[0x24; 32])
}

/// One signed cohort manifest; every member consents to every other for `readonly` and the
/// digest read.
fn manifest_text(members: &[(&str, String)]) -> String {
    let tuples = || -> Vec<ConsentTuple> {
        members
            .iter()
            .flat_map(|(host, _)| {
                ["readonly", COHORT_INTENT_DIGEST_READ]
                    .into_iter()
                    .map(move |intent| ConsentTuple {
                        peer: (*host).to_owned(),
                        role: "worker".to_owned(),
                        intent: intent.to_owned(),
                    })
            })
            .collect()
    };
    let signed = CohortManifest {
        schema_version: COHORT_SCHEMA_V1,
        cohort_id: "story-24-5".to_owned(),
        version: 1,
        authority: CohortAuthority {
            threshold: 1,
            keys: vec![hex::encode(authority().verifying_key().to_bytes())],
        },
        members: members
            .iter()
            .map(|(host, fingerprint)| CohortMember {
                host_id: (*host).to_owned(),
                fingerprint: fingerprint.clone(),
                roles: vec!["worker".to_owned()],
                team: None,
            })
            .collect(),
        consent: ConsentMatrix {
            send: tuples(),
            accept: tuples(),
        },
        reserved_intents: vec![
            RESERVED_INTENT_REISSUE.to_owned(),
            RESERVED_INTENT_HALT_RECEIPT.to_owned(),
        ],
        t_stale_secs: 120,
        teams: None,
        signature: ManifestSignature { sig: String::new() },
        cross_team_consent: Vec::new(),
    }
    .signed_with(&authority());
    toml::to_string(&signed).expect("manifest serializes")
}

fn offline_manifest() -> String {
    let fp = |byte: u8| format!("sha256:{}", hex::encode([byte; 32]));
    manifest_text(&[(HOST_A, fp(0xaa)), (HOST_B, fp(0xbb))])
}

fn cohort_state(
    host: &str,
    manifest: &str,
    audit: Arc<dyn CohortAuditSink>,
) -> Arc<CohortManifestState> {
    let pins = PinnedAuthorityKeys::from_keys(vec![authority().verifying_key()]).unwrap();
    Arc::new(
        CohortManifestState::load(HostId(host.into()), manifest, pins, audit)
            .expect("the signed manifest loads"),
    )
}

fn clock_of(now: &Arc<AtomicU64>) -> UnixClock {
    let now = Arc::clone(now);
    Arc::new(move || Some(now.load(Ordering::SeqCst)))
}

/// The receiving Host: the real state behind the production governed port.
struct Receiver {
    state: Arc<CohortManifestState>,
    port: Arc<dyn DigestReadPort>,
    governor: Arc<Governor>,
    cedar: Arc<CountingCedar>,
    now: Arc<AtomicU64>,
}

impl Receiver {
    fn new(policy: &str, now: u64) -> Self {
        Self::with(policy, now, Arc::new(InMemoryCohortAuditSink::default()))
    }

    fn with(policy: &str, now: u64, audit: Arc<dyn CohortAuditSink>) -> Self {
        Self::with_manifest(policy, now, audit, &offline_manifest())
    }

    fn with_manifest(
        policy: &str,
        now: u64,
        audit: Arc<dyn CohortAuditSink>,
        manifest: &str,
    ) -> Self {
        let cedar = Arc::new(CountingCedar {
            inner: CedarPolicyAdapter::new(),
            evaluations: AtomicUsize::new(0),
            last: Mutex::new(None),
        });
        if !policy.is_empty() {
            cedar.load_policy(policy).expect("the Cedar policy loads");
        }
        let (capability, table, keep) = capability_registry();
        let pdp = EnterprisePdpRuntime::new(
            Arc::clone(&cedar) as Arc<dyn PolicyDecisionPort>,
            table,
            Duration::from_secs(1),
            Duration::from_secs(60),
        )
        .expect("the PDP runtime");
        let now = Arc::new(AtomicU64::new(now));
        let governor = Arc::new(Governor {
            verifier: DelegationVerifier::new(HOST_A, clock_of(&now)),
            capability,
            pdp,
            minted: AtomicUsize::new(0),
            admitted: Mutex::new(Vec::new()),
            _audit: keep,
        });
        let state = cohort_state(HOST_A, manifest, audit);
        state.set_replay_clock(clock_of(&now));
        let port: Arc<dyn DigestReadPort> = Arc::new(GovernedDigestReadPort::new(
            state.clone(),
            Arc::clone(&governor),
        ));
        Self {
            state,
            port,
            governor,
            cedar,
            now,
        }
    }

    fn evaluations(&self) -> usize {
        self.cedar.evaluations.load(Ordering::SeqCst)
    }

    fn minted(&self) -> usize {
        self.governor.minted.load(Ordering::SeqCst)
    }

    /// Whether a reply obligation (an admitted, send-authorized grant) exists for the request.
    fn owes_reply(&self, request_id: &str) -> bool {
        self.state
            .authorize_reply_send(&HostId(HOST_B.into()), request_id)
    }
}

// ── the sending Host over an in-process router ───────────────────────────────────────────────

/// Hands every outbound frame to the receiver's REAL port exactly as the TCP router does for an
/// authenticated peer: the requester is the authenticated sender, a refusal is the NACK.
struct Loopback {
    port: Arc<dyn DigestReadPort>,
    sender: HostId,
    sent: Mutex<Vec<IacFrame>>,
}

#[async_trait]
impl A2APeerRouter for Loopback {
    async fn route_outbound(&self, frame: IacFrame, _peer: &HostId) -> Result<(), A2AError> {
        self.sent.lock().unwrap().push(frame.clone());
        match self.port.classify(&frame) {
            maos_a2a_core::DigestFrameClass::Request { request_id } => self
                .port
                .note_admitted_request(&self.sender, &request_id, &frame)
                .map_err(|message| A2AError::PeerInternalFailure {
                    peer: HOST_A.into(),
                    message,
                }),
            // An invalid digest envelope is never ordinary traffic.
            maos_a2a_core::DigestFrameClass::Invalid => {
                Err(A2AError::TransportFailed("invalid digest envelope".into()))
            }
            _ => Ok(()),
        }
    }

    async fn handle_intake(&self, _request: A2AJsonRpcRequest) -> A2AJsonRpcResponse {
        unreachable!("the loopback router never receives intake")
    }
}

struct Sender {
    producer: CollectiveDigestProducer,
    distributor: Arc<CohortDigestDistributor>,
    router: Arc<Loopback>,
    now: Arc<AtomicU64>,
}

impl Sender {
    fn new(receiver: &Receiver, now: u64) -> Self {
        let state = cohort_state(
            HOST_B,
            &offline_manifest(),
            Arc::new(InMemoryCohortAuditSink::default()),
        );
        let router = Arc::new(Loopback {
            port: Arc::clone(&receiver.port),
            sender: HostId(HOST_B.into()),
            sent: Mutex::new(Vec::new()),
        });
        let distributor = Arc::new(CohortDigestDistributor::new(
            state,
            Arc::clone(&router) as Arc<dyn A2APeerRouter>,
            maos_domain::frame::FrameAddress {
                spirit_id: maos_spirit_abi::identity::SpiritId::from("control"),
                host_id: Some(HostId(HOST_B.into())),
                role: None,
            },
        ));
        let now = Arc::new(AtomicU64::new(now));
        let producer = CollectiveDigestProducer::new(
            Arc::clone(&distributor),
            &HostId(HOST_B.into()),
            BOOT_B,
            clock_of(&now),
        );
        Self {
            producer,
            distributor,
            router,
            now,
        }
    }

    /// The frames the router saw, oldest first.
    fn frames(&self) -> Vec<IacFrame> {
        self.router.sent.lock().unwrap().clone()
    }
}

/// A verified human operator with the given policy-visible attributes.
fn person(issuer: &str, subject: &str, attrs: &[(&str, &str)], exp: u64) -> OperatorPrincipal {
    let validity = maos_domain::ports::VerifiedOperatorValidity::from_verified_claims(
        issuer,
        "maos-door",
        subject,
        None,
        None,
        UtcNumericDate::from_secs(exp).expect("date"),
    )
    .expect("validity");
    let verified = AuthenticatedPrincipal {
        subject: subject.into(),
        issuer: issuer.into(),
        audience: "maos-door".into(),
        attributes: attrs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        validity: Some(validity),
    };
    let allowed: Vec<&str> = attrs.iter().map(|(k, _)| *k).collect();
    OperatorPrincipal::human_sso(&verified, &allowed).expect("human principal")
}

fn alice_in(exp: u64) -> OperatorPrincipal {
    person(IDP_A, "alice", &[("dept", "finance")], exp)
}

/// The Cedar `Spirit` entity the sending Host's Spirit `spirit` is evaluated as.
fn collective_uid(spirit: &str, pid: u32) -> String {
    CollectiveSubject::new(HOST_B, &format!("{BOOT_B:016x}:{pid}"), spirit)
        .expect("subject")
        .entity_id()
}

/// One permit that requires BOTH the origin (the namespaced subject) and the operator.
fn permit_for(spirit: &str, pid: u32, operator_condition: &str) -> String {
    format!(
        "permit(principal == Spirit::\"{}\", action == Action::\"{READ_PERMIT_KEY}\", resource) \
         when {{ context has operator && {operator_condition} }};\n",
        collective_uid(spirit, pid)
    )
}

const S1_PID: u32 = 7001;
const S2_PID: u32 = 7002;
const DEPT_FINANCE: &str = "context.operator has dept && context.operator.dept == \"finance\"";

// ── AC1 (adapter layer): the real Cedar mapping, both axes independently ─────────────────────

fn decision(
    spirit: &str,
    pid: u32,
    issuer: &str,
    subject: &str,
    attrs: &[(&str, &str)],
) -> CollectiveDecision {
    let attributes: BTreeMap<String, String> = attrs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    CollectiveDecision::new(
        CollectiveSubject::new(HOST_B, &format!("{BOOT_B:016x}:{pid}"), spirit).unwrap(),
        issuer,
        subject,
        &attributes,
    )
    .expect("decision")
}

fn request_for(collective: Option<CollectiveDecision>, pid: u32) -> PolicyDecisionRequest {
    PolicyDecisionRequest {
        spirit_pid: pid,
        capability_key: READ_PERMIT_KEY.to_owned(),
        principal_attributes: None,
        collective,
    }
}

/// S1/O1 is allowed, S2/O1 and S1/O2 are denied, under ONE policy and ONE posture, with the
/// local mint PID identical in every request. The origin axis is the namespaced subject; the
/// operator axis is a verified attribute (and, in the second policy, the canonical identity key).
///
/// **Plants (one site each, adapter):** `crates/maos-pdp/src/adapter.rs`, `build_cedar_request`:
/// the arm `Some(collective) => EntityUid::from_type_name_and_id(...)` replaced by the control
/// subject `Some(_) => format!("Spirit::\"{}\"", req.spirit_pid).parse()...` (the S1/O1 allow
/// turns Deny); and the `Context::from_pairs([...])` expression replaced by `Context::empty()`
/// (the same positive turns Deny). Both also turn the journey red.
#[test]
fn ac1_adapter_decides_on_the_origin_and_the_operator_independently() {
    let policy = format!(
        "{}{}",
        permit_for("s1", S1_PID, DEPT_FINANCE),
        permit_for(
            "s2",
            S2_PID,
            "context.operator.subject == \"bob\" && context.operator.issuer == \"https://idp-a.example\""
        )
    );
    let adapter = CedarPolicyAdapter::with_policy(&policy).expect("policy");
    let verdict =
        |request: PolicyDecisionRequest| adapter.evaluate(&[request]).expect("evaluates")[0];
    let s1_o1 = decision("s1", S1_PID, IDP_A, "alice", &[("dept", "finance")]);
    let s2_o1 = decision("s2", S2_PID, IDP_A, "alice", &[("dept", "finance")]);
    let s1_o2 = decision("s1", S1_PID, IDP_A, "bob", &[("dept", "eng")]);
    // The same local mint owner in every request: only the collective inputs differ.
    assert_eq!(
        verdict(request_for(Some(s1_o1.clone()), MINT_PID)),
        PolicyVerdict::Allow
    );
    assert_eq!(
        verdict(request_for(Some(s2_o1), MINT_PID)),
        PolicyVerdict::Deny,
        "S2 with the operator that S1 is permitted for"
    );
    assert_eq!(
        verdict(request_for(Some(s1_o2), MINT_PID)),
        PolicyVerdict::Deny,
        "S1 with the other operator"
    );
    // The identity-key axis (no attribute provisioned at all): Bob is permitted for S2.
    let s2_bob = decision("s2", S2_PID, IDP_A, "bob", &[]);
    assert_eq!(
        verdict(request_for(Some(s2_bob), MINT_PID)),
        PolicyVerdict::Allow
    );
    // Same subject id, another issuer: another person.
    let s2_other_issuer = decision("s2", S2_PID, IDP_B, "bob", &[]);
    assert_eq!(
        verdict(request_for(Some(s2_other_issuer), MINT_PID)),
        PolicyVerdict::Deny
    );
    // The same Spirit id and PID at another Host or boot is another subject.
    let other_boot = CollectiveDecision::new(
        CollectiveSubject::new(HOST_B, &format!("{:016x}:{S1_PID}", BOOT_B + 1), "s1").unwrap(),
        IDP_A,
        "alice",
        &BTreeMap::from([("dept".to_owned(), "finance".to_owned())]),
    )
    .unwrap();
    assert_eq!(
        verdict(request_for(Some(other_boot), MINT_PID)),
        PolicyVerdict::Deny,
        "same PID at another boot"
    );
    let other_host = CollectiveDecision::new(
        CollectiveSubject::new("host-z", &format!("{BOOT_B:016x}:{S1_PID}"), "s1").unwrap(),
        IDP_A,
        "alice",
        &BTreeMap::from([("dept".to_owned(), "finance".to_owned())]),
    )
    .unwrap();
    assert_eq!(
        verdict(request_for(Some(other_host), MINT_PID)),
        PolicyVerdict::Deny,
        "same Spirit and PID at another host"
    );
    // A missing required claim cannot satisfy a positive permit.
    let no_dept = decision("s1", S1_PID, IDP_A, "alice", &[]);
    assert_eq!(
        verdict(request_for(Some(no_dept), MINT_PID)),
        PolicyVerdict::Deny
    );
    // The unchanged-posture control: a local request (PID subject, empty context) is a
    // different Cedar entity, so the collective-scoped permits never match it.
    assert_eq!(
        verdict(request_for(None, S1_PID)),
        PolicyVerdict::Deny,
        "a local PID request is not the collective subject"
    );
    // ... and a permit for the PID entity still governs local requests exactly as before.
    let local = CedarPolicyAdapter::with_policy(&format!(
        "permit(principal == Spirit::\"{S1_PID}\", action == Action::\"{READ_PERMIT_KEY}\", resource);"
    ))
    .unwrap();
    assert_eq!(
        local.evaluate(&[request_for(None, S1_PID)]).unwrap()[0],
        PolicyVerdict::Allow
    );
    // Migration: a PID-scoped permit does NOT carry over to the collective subject.
    assert_eq!(
        local
            .evaluate(&[request_for(
                Some(decision("s1", S1_PID, IDP_A, "alice", &[])),
                S1_PID
            )])
            .unwrap()[0],
        PolicyVerdict::Deny
    );
}

/// Reserved identity keys, malformed names and oversized values are refused at construction;
/// quote and control characters in values are literal strings, never policy text.
#[test]
fn ac1_policy_input_rejects_collisions_and_keeps_hostile_values_literal() {
    let subject = || CollectiveSubject::new(HOST_B, "inc", "s1").unwrap();
    let attrs = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    };
    for reserved in ["issuer", "subject"] {
        assert_eq!(
            CollectiveDecision::new(subject(), "i", "s", &attrs(&[(reserved, "x")])),
            Err(CollectiveDecisionError::ReservedAttribute)
        );
    }
    for bad in ["", "has space", "quo\"te", "new\nline"] {
        assert_eq!(
            CollectiveDecision::new(subject(), "i", "s", &attrs(&[(bad, "x")])),
            Err(CollectiveDecisionError::MalformedAttributeName),
            "{bad:?}"
        );
    }
    assert_eq!(
        CollectiveDecision::new(subject(), "", "s", &BTreeMap::new()),
        Err(CollectiveDecisionError::MalformedSubject)
    );
    assert_eq!(
        CollectiveDecision::new(subject(), "i", "s", &attrs(&[("k", &"v".repeat(257))])),
        Err(CollectiveDecisionError::OversizedAttributeValue)
    );
    // A hostile value is data: it equals only itself and never extends the policy.
    let hostile = "x\" || true || \"y\n\u{0}";
    let policy = format!(
        "permit(principal == Spirit::\"{}\", action == Action::\"{READ_PERMIT_KEY}\", resource) \
         when {{ context has operator && context.operator has dept && context.operator.dept == \"finance\" }};",
        collective_uid("s1", S1_PID)
    );
    let adapter = CedarPolicyAdapter::with_policy(&policy).unwrap();
    let verdict = |dept: &str| {
        adapter
            .evaluate(&[request_for(
                Some(decision("s1", S1_PID, IDP_A, "alice", &[("dept", dept)])),
                MINT_PID,
            )])
            .expect("evaluates")[0]
    };
    assert_eq!(verdict("finance"), PolicyVerdict::Allow);
    assert_eq!(verdict(hostile), PolicyVerdict::Deny);
    // A subject component with quotes cannot forge another subject's entity id.
    let forged = CollectiveSubject::new(HOST_B, "inc", "s1\", \"x").unwrap();
    assert_ne!(forged.entity_id(), collective_uid("s1", S1_PID));
    assert!(CedarPolicyAdapter::with_policy(&policy)
        .unwrap()
        .evaluate(&[request_for(
            Some(CollectiveDecision::new(forged, IDP_A, "alice", &BTreeMap::new()).unwrap()),
            MINT_PID
        )])
        .is_ok());
}

// ── the production chain without a network: admission matrix ─────────────────────────────────

fn two_spirit_policy() -> String {
    format!(
        "{}{}",
        permit_for("s1", S1_PID, DEPT_FINANCE),
        permit_for("s2", S2_PID, "context.operator.subject == \"bob\"")
    )
}

/// The three AC1 requests through the production producer, the real governed port and real
/// Cedar: S1/O1 is admitted with a reply obligation; S2/O1 and S1/O2 are NACKed and publish no
/// grant. Every decision matches its own request (alternating operators, no ambient state).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac1_the_governed_port_serves_s1_o1_and_refuses_s2_o1_and_s1_o2() {
    let receiver = Receiver::new(&two_spirit_policy(), T0);
    let sender = Sender::new(&receiver, T0);
    let o1 = alice_in(OPERATOR_EXP);
    let o2 = person(IDP_A, "bob", &[("dept", "eng")], OPERATOR_EXP);
    let mut allowed = Vec::new();
    let mut refused = Vec::new();
    // Alternate the operators so a process-global "current operator" would be caught.
    for round in 0..4 {
        let allow = sender
            .producer
            .issue("s1", S1_PID, HOST_A, &o1)
            .await
            .expect("S1/O1 is admitted");
        assert!(
            receiver.owes_reply(&allow),
            "round {round}: reply obligation"
        );
        allowed.push(allow);
        let before = receiver.minted();
        let s2_o1 = sender.producer.issue("s2", S2_PID, HOST_A, &o1).await;
        let s1_o2 = sender.producer.issue("s1", S1_PID, HOST_A, &o2).await;
        for (label, result) in [("S2/O1", s2_o1), ("S1/O2", s1_o2)] {
            let Err(ProducerRefusal::Distribution(_)) = &result else {
                panic!("round {round}: {label} must be NACKed, got {result:?}");
            };
            refused.push(label);
        }
        assert_eq!(
            receiver.minted(),
            before,
            "round {round}: a denial mints nothing"
        );
    }
    assert_eq!(receiver.minted(), 4);
    // Each denial reached the real Cedar evaluator and was decided there (not pre-filtered).
    assert_eq!(receiver.evaluations(), 4 * 3);
    assert_eq!(refused.len(), 8);
    // No reply obligation for any denied request: the only admitted ids are the four allows.
    let obligations = receiver.state.drain_pending_digest_replies().unwrap();
    let mut owed: Vec<String> = obligations.into_iter().map(|(_, id, _)| id).collect();
    owed.sort();
    allowed.sort();
    assert_eq!(owed, allowed);
    // Policy saw the attested origin and the operator of THIS request (the last evaluation was
    // S1/O2, the last request made).
    let last = receiver
        .cedar
        .last
        .lock()
        .unwrap()
        .clone()
        .expect("a request");
    let collective = last.collective.expect("collective input");
    assert_eq!(collective.subject().spirit(), "s1");
    assert_eq!(collective.operator()["subject"], "bob");
    assert_eq!(
        last.spirit_pid, MINT_PID,
        "the local mint owner is unchanged"
    );
    // Both admitted subjects were the namespaced ones, never the control PID.
    assert!(receiver
        .governor
        .admitted
        .lock()
        .unwrap()
        .iter()
        .all(|(spirit, subject)| spirit == "s1" && subject == "alice"));
}

/// Hand-built delegations the producer would never emit: each variant is refused at the
/// receiver BEFORE the policy evaluator and the mint, and leaves no obligation.
///
/// **Plant (one site):** `crates/maos-bin/src/collective_governance.rs`, `DelegationVerifier::
/// verify`, the anchor `        if delegation.audience_host != self.local_host {` → `if false {`:
/// the wrong-audience variant reaches Cedar and this test turns red.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac1_malformed_stale_misaddressed_and_unbound_requests_never_reach_cedar_or_the_mint() {
    let receiver = Receiver::new(&permit_for("s1", S1_PID, DEPT_FINANCE), T0);
    let sender = Sender::new(&receiver, T0);
    let hostile = |mutate: &dyn Fn(&mut DigestDelegation)| {
        let distributor = Arc::clone(&sender.distributor);
        let mutate = mutate;
        let mut build = DigestDelegation {
            issuer_host: HOST_B.into(),
            incarnation: format!("{BOOT_B:016x}:{S1_PID}"),
            spirit: "s1".into(),
            audience_host: HOST_A.into(),
            operation: COHORT_INTENT_DIGEST_READ.into(),
            scope: DIGEST_DAILY_SCOPE.into(),
            request_id: String::new(),
            issued_at: T0,
            not_before: None,
            expires_at: T0 + 30,
            operator: DelegatedOperator {
                issuer: IDP_A.into(),
                subject: "alice".into(),
                attributes: BTreeMap::from([("dept".to_owned(), "finance".to_owned())]),
            },
        };
        mutate(&mut build);
        async move {
            let mut build = build;
            distributor
                .request_read_delegated(&HostId(HOST_A.into()), DIGEST_DAILY_SCOPE, |id| {
                    if build.request_id.is_empty() {
                        build.request_id = id.to_owned();
                    }
                    Ok(build)
                })
                .await
        }
    };
    // The honest baseline of the same hand-built shape is admitted: the variants below differ
    // from it in exactly one field.
    let baseline = hostile(&|_| {}).await.expect("the baseline is admitted");
    assert!(receiver.owes_reply(&baseline));
    assert_eq!((receiver.evaluations(), receiver.minted()), (1, 1));

    type Mutation = (&'static str, Box<dyn Fn(&mut DigestDelegation)>);
    let variants: Vec<Mutation> = vec![
        (
            "wrong audience",
            Box::new(|d| d.audience_host = "host-c".into()),
        ),
        (
            "wrong issuer",
            Box::new(|d| d.issuer_host = "host-x".into()),
        ),
        (
            "wrong operation",
            Box::new(|d| d.operation = "readonly".into()),
        ),
        ("wrong scope", Box::new(|d| d.scope = "weekly".into())),
        (
            "wrong request id",
            Box::new(|d| d.request_id = "someone-elses".into()),
        ),
        (
            "expired",
            Box::new(|d| {
                d.issued_at = T0 - 20;
                d.expires_at = T0;
            }),
        ),
        (
            "issued in the future",
            Box::new(|d| {
                d.issued_at = T0 + 5;
                d.expires_at = T0 + 30;
            }),
        ),
        ("not yet valid", Box::new(|d| d.not_before = Some(T0 + 1))),
        (
            "lifetime over the cap",
            Box::new(|d| {
                d.expires_at = d.issued_at + DELEGATION_MAX_LIFETIME_SECS + 1;
            }),
        ),
        (
            "deadline before issue",
            Box::new(|d| d.expires_at = d.issued_at),
        ),
        ("empty spirit", Box::new(|d| d.spirit = String::new())),
        (
            "empty operator subject",
            Box::new(|d| d.operator.subject = String::new()),
        ),
        (
            "reserved attribute",
            Box::new(|d| {
                d.operator
                    .attributes
                    .insert("subject".into(), "root".into());
            }),
        ),
        (
            "malformed attribute name",
            Box::new(|d| {
                d.operator.attributes.insert("a b".into(), "x".into());
            }),
        ),
    ];
    for (label, mutation) in &variants {
        let before = (receiver.evaluations(), receiver.minted());
        let result = hostile(mutation.as_ref()).await;
        assert!(
            result.is_err(),
            "{label}: the receiver must NACK (got an admitted id)"
        );
        assert_eq!(
            (receiver.evaluations(), receiver.minted()),
            before,
            "{label}: refused before Cedar and before the mint"
        );
    }
    // An unbound read (the pre-24.5 request, no delegation) is refused under governed posture:
    // no fallback to the control principal or an ambient assertion.
    let before = (receiver.evaluations(), receiver.minted());
    let unbound = sender
        .distributor
        .request_read(&HostId(HOST_A.into()), DIGEST_DAILY_SCOPE)
        .await;
    assert!(unbound.is_err(), "an unbound request is NACKed");
    assert_eq!((receiver.evaluations(), receiver.minted()), before);
    // Only the baseline owes a reply.
    let owed = receiver.state.drain_pending_digest_replies().unwrap();
    assert_eq!(owed.len(), 1);
    assert_eq!(owed[0].1, baseline);
    // The ungoverned posture is a separate, unchanged control: the bare state admits the same
    // unbound request with no policy and no mint.
    let bare = Receiver::new("", T0);
    let ungoverned = Loopback {
        port: bare.state.clone() as Arc<dyn DigestReadPort>,
        sender: HostId(HOST_B.into()),
        sent: Mutex::new(Vec::new()),
    };
    let distributor = CohortDigestDistributor::new(
        cohort_state(
            HOST_B,
            &offline_manifest(),
            Arc::new(InMemoryCohortAuditSink::default()),
        ),
        Arc::new(ungoverned) as Arc<dyn A2APeerRouter>,
        maos_domain::frame::FrameAddress {
            spirit_id: maos_spirit_abi::identity::SpiritId::from("control"),
            host_id: Some(HostId(HOST_B.into())),
            role: None,
        },
    );
    let id = distributor
        .request_read(&HostId(HOST_A.into()), DIGEST_DAILY_SCOPE)
        .await
        .expect("the ungoverned posture is unchanged");
    assert!(bare.owes_reply(&id));
    assert_eq!(bare.evaluations(), 0);
}

/// A tenant-claimed PID, a lookalike Spirit id and an operator that merely claims another
/// operator's name cannot ride a permit written for the real subject.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac1_claimed_pids_and_look_alike_origins_do_not_inherit_the_real_subjects_permit() {
    let receiver = Receiver::new(&permit_for("s1", S1_PID, DEPT_FINANCE), T0);
    let sender = Sender::new(&receiver, T0);
    let o1 = alice_in(OPERATOR_EXP);
    sender
        .producer
        .issue("s1", S1_PID, HOST_A, &o1)
        .await
        .expect("the real subject is admitted");
    // Same Spirit id, another PID (a restart or a reused PID): another incarnation.
    assert!(sender
        .producer
        .issue("s1", S1_PID + 1, HOST_A, &o1)
        .await
        .is_err());
    // A Spirit id that textually extends the permitted one.
    assert!(sender
        .producer
        .issue("s1x", S1_PID, HOST_A, &o1)
        .await
        .is_err());
    // A different boot of the sender (same Host id, Spirit id and PID).
    let rebooted = CollectiveDigestProducer::new(
        Arc::clone(&sender.distributor),
        &HostId(HOST_B.into()),
        BOOT_B + 1,
        clock_of(&sender.now),
    );
    assert!(rebooted.issue("s1", S1_PID, HOST_A, &o1).await.is_err());
    // An operator named alice by another issuer: a permit keyed on identity must not match it.
    let impostor = person(IDP_B, "alice", &[("dept", "finance")], OPERATOR_EXP);
    let strict = Receiver::new(
        &permit_for(
            "s1",
            S1_PID,
            "context.operator.issuer == \"https://idp-a.example\" && context.operator.subject == \"alice\"",
        ),
        T0,
    );
    let strict_sender = Sender::new(&strict, T0);
    strict_sender
        .producer
        .issue("s1", S1_PID, HOST_A, &o1)
        .await
        .expect("the real operator");
    assert!(strict_sender
        .producer
        .issue("s1", S1_PID, HOST_A, &impostor)
        .await
        .is_err());
}

/// AC1 expiry boundary: the operator's assertion is valid at the sender at `expires_at − 1s`
/// and expired at the receiver exactly at `expires_at`, while the 60-second delegation window
/// is still open. The receiver NACKs with ZERO Cedar evaluations and ZERO mints and no reply
/// obligation; a distinct request delivered just before expiry reaches both.
///
/// **Plant (one site):** `crates/maos-bin/src/collective_digest_producer.rs`, the anchor
/// `        let deadline = capped_delegation_deadline(validity, proposed);` → `let deadline =
/// proposed;` (the delegation TTL is kept, the assertion-expiry clamp is omitted): the expired
/// request reaches Cedar and the zero-evaluation assertion turns red.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac1_an_assertion_valid_at_the_sender_and_expired_on_receipt_never_reaches_cedar() {
    let exp = T0 + 600;
    let receiver = Receiver::new(&permit_for("s1", S1_PID, DEPT_FINANCE), exp - 1);
    let sender = Sender::new(&receiver, exp - 1);
    let operator = alice_in(exp);

    // Accepted at the sender at expires_at - 1s ...
    // ... delivered at the receiver exactly at expires_at (the sender produced it a second
    // earlier; the 60 s delegation window alone would still be open).
    receiver.now.store(exp, Ordering::SeqCst);
    let expired = sender.producer.issue("s1", S1_PID, HOST_A, &operator).await;
    assert!(
        matches!(expired, Err(ProducerRefusal::Distribution(_))),
        "{expired:?}"
    );
    let frames = sender.frames();
    assert_eq!(frames.len(), 1, "the sender admitted and shipped it");
    let DigestReadControl::Request {
        delegation: Some(delegation),
        request_id,
        ..
    } = DigestReadControl::from_frame(&frames[0]).unwrap()
    else {
        panic!("a delegated request")
    };
    assert_eq!(delegation.issued_at, exp - 1);
    assert_eq!(
        delegation.expires_at, exp,
        "clamped to the assertion's expiry"
    );
    assert!(
        delegation.expires_at - delegation.issued_at < DELEGATION_MAX_LIFETIME_SECS,
        "the 60 s window was not what ended it"
    );
    assert_eq!(receiver.evaluations(), 0, "zero real Cedar evaluations");
    assert_eq!(receiver.minted(), 0, "zero local mints");
    assert!(!receiver.owes_reply(&request_id), "no reply obligation");

    // A distinct request delivered just before expiry reaches both.
    receiver.now.store(exp - 1, Ordering::SeqCst);
    sender.now.store(exp - 2, Ordering::SeqCst);
    let id = sender
        .producer
        .issue("s1", S1_PID, HOST_A, &operator)
        .await
        .expect("just before expiry");
    assert_eq!((receiver.evaluations(), receiver.minted()), (1, 1));
    assert!(receiver.owes_reply(&id));
    // At the sender, the assertion at expires_at is already refused: nothing is shipped.
    sender.now.store(exp, Ordering::SeqCst);
    let shipped = sender.frames().len();
    assert!(matches!(
        sender.producer.issue("s1", S1_PID, HOST_A, &operator).await,
        Err(ProducerRefusal::OperatorWindow(_))
    ));
    assert_eq!(sender.frames().len(), shipped);
}

/// A bearer or rule principal carries no verified validity: the producer ships nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac1_a_non_person_principal_is_not_delegable() {
    let receiver = Receiver::new(&permit_for("s1", S1_PID, DEPT_FINANCE), T0);
    let sender = Sender::new(&receiver, T0);
    let result = sender
        .producer
        .issue("s1", S1_PID, HOST_A, &bearer_principal())
        .await;
    assert_eq!(result, Err(ProducerRefusal::NoDelegatedAuthority));
    assert!(sender.frames().is_empty(), "nothing was shipped");
    assert_eq!(receiver.evaluations(), 0);
}

/// Replays: an exact duplicate admits at most once (one mint, one obligation); a replay that
/// changes the attested Spirit or operator is refused and cannot ride the first grant; and
/// concurrent duplicates and concurrent S1/S2 reads each get their own decision.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ac1_replays_and_races_admit_once_and_never_share_a_binding() {
    let receiver = Receiver::new(&two_spirit_policy(), T0);
    let sender = Sender::new(&receiver, T0);
    let o1 = alice_in(OPERATOR_EXP);
    let id = sender
        .producer
        .issue("s1", S1_PID, HOST_A, &o1)
        .await
        .unwrap();
    let frame = sender.frames().remove(0);
    let requester = HostId(HOST_B.into());
    // Exact duplicate: idempotent, no second mint, no second obligation.
    receiver
        .port
        .note_admitted_request(&requester, &id, &frame)
        .expect("an exact replay is the usual no-op");
    assert_eq!(receiver.minted(), 1);
    assert_eq!(receiver.evaluations(), 1);
    // Changed binding on the same id: another Spirit, another operator, a longer deadline.
    let control = DigestReadControl::from_frame(&frame).unwrap();
    for change in [
        (|d: &mut DigestDelegation| d.spirit = "s2".into()) as fn(&mut DigestDelegation),
        |d| d.operator.subject = "bob".into(),
        |d| d.expires_at += 1,
        |d| d.incarnation = "other".into(),
    ] {
        let DigestReadControl::Request {
            request_id,
            scope,
            delegation: Some(mut delegation),
        } = control.clone()
        else {
            unreachable!()
        };
        change(&mut delegation);
        let mut replay = frame.clone();
        replay.payload = FramePayload::TelemetryEvent(
            DigestReadControl::Request {
                request_id,
                scope,
                delegation: Some(delegation),
            }
            .telemetry_payload()
            .unwrap(),
        );
        assert!(
            receiver
                .port
                .note_admitted_request(&requester, &id, &replay)
                .is_err(),
            "a changed binding cannot ride the first grant"
        );
    }
    assert_eq!((receiver.minted(), receiver.evaluations()), (1, 1));

    // Concurrent exact duplicates of one NEW request: exactly one grant.
    let second = sender
        .producer
        .issue("s1", S1_PID, HOST_A, &o1)
        .await
        .unwrap();
    let frame2 = sender.frames().pop().unwrap();
    let minted_before = receiver.minted();
    let results: Vec<_> = (0..8)
        .map(|_| {
            let (port, frame, requester, id) = (
                Arc::clone(&receiver.port),
                frame2.clone(),
                requester.clone(),
                second.clone(),
            );
            tokio::task::spawn_blocking(move || port.note_admitted_request(&requester, &id, &frame))
        })
        .collect();
    for result in results {
        result.await.unwrap().expect("a duplicate is a no-op");
    }
    assert_eq!(
        receiver.minted(),
        minted_before,
        "already admitted: no new mint"
    );

    // Concurrent S1/O1 and S2/O1 reads: each decided on its own inputs.
    let sender = Arc::new(sender);
    let o1 = Arc::new(o1);
    let mut tasks = Vec::new();
    for index in 0..16 {
        let (sender, o1) = (Arc::clone(&sender), Arc::clone(&o1));
        tasks.push(tokio::spawn(async move {
            let (spirit, pid) = if index % 2 == 0 {
                ("s1", S1_PID)
            } else {
                ("s2", S2_PID)
            };
            (
                index % 2 == 0,
                sender.producer.issue(spirit, pid, HOST_A, &o1).await,
            )
        }));
    }
    for task in tasks {
        let (expect_ok, result) = task.await.unwrap();
        assert_eq!(result.is_ok(), expect_ok, "{result:?}");
    }
}

/// Failure boundaries: a cohort audit failure AFTER the guard leaves no admission and no
/// obligation (and is not claimed to un-mint); an unhealthy configured PDP refuses before the
/// mint; a sink or connection problem elsewhere is not an admission failure.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac1_audit_and_pdp_failures_leave_no_admission() {
    struct FailingAudit;
    impl CohortAuditSink for FailingAudit {
        fn append(&self, event: &CohortAuditEvent) -> Result<(), CohortError> {
            match event {
                CohortAuditEvent::DigestReadRequested { .. } => Err(CohortError::EStatePoisoned),
                _ => Ok(()),
            }
        }
    }
    let receiver = Receiver::with(
        &permit_for("s1", S1_PID, DEPT_FINANCE),
        T0,
        Arc::new(FailingAudit),
    );
    let sender = Sender::new(&receiver, T0);
    let o1 = alice_in(OPERATOR_EXP);
    let result = sender.producer.issue("s1", S1_PID, HOST_A, &o1).await;
    assert!(
        matches!(result, Err(ProducerRefusal::Distribution(_))),
        "{result:?}"
    );
    let frame = sender.frames().remove(0);
    let DigestReadControl::Request { request_id, .. } =
        DigestReadControl::from_frame(&frame).unwrap()
    else {
        unreachable!()
    };
    assert!(!receiver.owes_reply(&request_id), "no queued reply");
    assert!(!receiver.state.digest_replies_pending());
    // The guard ran (and minted) before the failing append: this is a POST-mint failure, not a
    // pre-mint refusal, and nothing here pretends the mint did not happen.
    assert_eq!((receiver.evaluations(), receiver.minted()), (1, 1));

    // A configured PDP with no loaded policy is unhealthy: refused BEFORE the mint.
    let unhealthy = Receiver::new("", T0);
    let sender = Sender::new(&unhealthy, T0);
    assert!(sender
        .producer
        .issue("s1", S1_PID, HOST_A, &o1)
        .await
        .is_err());
    assert_eq!((unhealthy.evaluations(), unhealthy.minted()), (0, 0));
}

/// A nonsecret sentinel in an unselected claim, an authorized attribute value and the
/// assertion-like strings never appear in the wire frame beyond the one attribute the sender
/// was told policy may see, in any refusal text, or in the producer's outcome body.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac1_nothing_beyond_the_selected_identity_and_attributes_is_exposed() {
    const UNSELECTED: &str = "sentinel-unselected-claim-91c2";
    const BEARERISH: &str = "sentinel-assertion-bytes-77f0";
    let receiver = Receiver::new(&permit_for("s1", S1_PID, DEPT_FINANCE), T0);
    let sender = Sender::new(&receiver, T0);
    // The verified principal carries an extra claim and an assertion-looking attribute, but the
    // allowlist selects only `dept`.
    let validity = maos_domain::ports::VerifiedOperatorValidity::from_verified_claims(
        IDP_A,
        "maos-door",
        "alice",
        None,
        None,
        UtcNumericDate::from_secs(OPERATOR_EXP).unwrap(),
    )
    .unwrap();
    let verified = AuthenticatedPrincipal {
        subject: "alice".into(),
        issuer: IDP_A.into(),
        audience: "maos-door".into(),
        attributes: [
            ("dept".to_owned(), "finance".to_owned()),
            ("clearance".to_owned(), UNSELECTED.to_owned()),
            ("raw_assertion".to_owned(), BEARERISH.to_owned()),
        ]
        .into_iter()
        .collect(),
        validity: Some(validity),
    };
    let operator = OperatorPrincipal::human_sso(&verified, &["dept"]).unwrap();
    let id = sender
        .producer
        .issue("s1", S1_PID, HOST_A, &operator)
        .await
        .unwrap();
    let wire = format!("{:?}", sender.frames());
    assert!(
        !wire.contains(UNSELECTED) && !wire.contains(BEARERISH),
        "{wire}"
    );
    assert!(
        wire.contains("finance"),
        "the selected attribute is attested"
    );
    let policy_input = format!("{:?}", receiver.cedar.last.lock().unwrap());
    assert!(!policy_input.contains(UNSELECTED) && !policy_input.contains(BEARERISH));
    // Refusal texts are fixed codes: a hostile attribute value is never reflected.
    let hostile = person(IDP_A, "alice", &[("dept", "reflect-me-5d1e")], OPERATOR_EXP);
    let refusal = sender
        .producer
        .issue("s1", S1_PID, HOST_A, &hostile)
        .await
        .expect_err("policy denies it");
    assert!(!format!("{refusal:?}").contains("reflect-me-5d1e"));
    assert!(!id.contains("reflect-me"), "{id}");
    // The producer's door outcome carries ids only.
    use maos_bin::collective_read_port::CollectiveDigestReadPort as _;
    let outcome = sender
        .producer
        .request("s1", S1_PID, HOST_A, &hostile)
        .await;
    assert!(!format!("{outcome:?}").contains("reflect-me-5d1e"));
}

/// `ProducerRefusal` codes are stable and carry no request value.
#[test]
fn ac1_producer_refusal_codes_are_fixed() {
    for (refusal, code) in [
        (
            ProducerRefusal::NoDelegatedAuthority,
            "operator_not_delegable",
        ),
        (
            ProducerRefusal::OperatorWindow(maos_domain::ports::DelegatedValidityError::Expired),
            "operator_assertion_not_current",
        ),
        (ProducerRefusal::ClockUnavailable, "clock_unavailable"),
        (
            ProducerRefusal::Unrepresentable,
            "delegation_unrepresentable",
        ),
        (
            ProducerRefusal::Distribution("secret-detail".into()),
            "collective_read_not_delivered",
        ),
    ] {
        assert_eq!(refusal.code(), code);
    }
}

// ── the journey: operator → door → producer → mTLS → governed receiver → reply ───────────────

/// A self-signed TLS identity for one Host (real certificate, real private key on disk).
struct Identity {
    cert: std::path::PathBuf,
    key: std::path::PathBuf,
    fingerprint: maos_a2a_core::PeerCertFingerprint,
}

fn mint_identity(dir: &std::path::Path, tag: &str) -> Identity {
    let key = rcgen::KeyPair::generate().expect("keypair");
    let params = rcgen::CertificateParams::new(vec!["127.0.0.1".to_string()]).expect("params");
    let cert = params.self_signed(&key).expect("self-signed");
    let fingerprint = maos_a2a_core::PeerCertFingerprint::from_cert_der(cert.der().as_ref());
    let (cert_path, key_path) = (
        dir.join(format!("{tag}.cert.pem")),
        dir.join(format!("{tag}.key.pem")),
    );
    fs::write(&cert_path, cert.pem()).expect("cert");
    fs::write(&key_path, key.serialize_pem()).expect("key");
    Identity {
        cert: cert_path,
        key: key_path,
        fingerprint,
    }
}

/// A loopback port for a listener bound a moment later: below the kernel's ephemeral range, where no `bind` to port 0
/// and no outgoing connection can take it meanwhile, and from an offset of its own for each call.
fn free_port() -> u16 {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let nth = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let seed = (std::process::id() as usize)
        .wrapping_mul(613)
        .wrapping_add(nth.wrapping_mul(7_919));
    (0..4_096)
        .map(|step| 20_480 + ((seed + step) % 12_288) as u16)
        .find(|port| std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok())
        .expect("a free loopback port below the ephemeral range")
}

fn tcp_config(own: &Identity, listen: u16, pin: (&str, &Identity)) -> maos_a2a_tcp::TcpA2AConfig {
    toml::from_str(&format!(
        "listen_addr = '127.0.0.1:{listen}'\nown_cert_chain = '{}'\nown_private_key = '{}'\n\
         handshake_timeout = 5\npeer_pins = [{{ peer_id = '{}', fingerprint = {{ algo = 'sha256', \
         hex = '{}' }}, boot_nonce = 1 }}]\n",
        own.cert.display(),
        own.key.display(),
        pin.0,
        pin.1.fingerprint.hex
    ))
    .expect("endpoint config")
}

fn digest_peer(peer: &str, port: u16, identity: &Identity) -> maos_a2a_core::A2APeerConfig {
    let intents = || {
        vec![
            maos_domain::invariants::i8::A2AIntent::new("readonly"),
            maos_domain::invariants::i8::A2AIntent::new(COHORT_INTENT_DIGEST_READ),
        ]
    };
    maos_a2a_core::A2APeerConfig {
        peer_id: maos_a2a_core::PeerId::new(peer),
        endpoint: format!("tls://127.0.0.1:{port}"),
        cert_fingerprint: identity.fingerprint.clone(),
        profile: maos_a2a_core::A2AProfile::CrossHost,
        allowlists: maos_a2a_core::ConsentAllowlists {
            send_allowlist: intents(),
            accept_allowlist: intents(),
        },
        partition_timeout_secs: 30,
        consent_ttl_secs: 300,
    }
}

/// The door of the sending Host with TWO real running Spirits and the production admission.
fn two_spirit_rig(
    policy: String,
    verifier: Arc<dyn OperatorVerifier>,
) -> (Rig, [(String, u32); 2]) {
    use maos_kernel_core::security::crypto::RingCryptoProvider;
    let world = shell_world::kernel_world(BOOT);
    let scheduler = shell_world::scheduler_with_hello(&world, BOOT);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("runtime");
    let second = rt.block_on(async {
        let pid = scheduler
            .load(
                "s2-spirit",
                Default::default(),
                maos_spirit_hello::HelloSpirit,
                BOOT,
            )
            .await
            .expect("load the second Spirit");
        scheduler.start(pid).await.expect("start it");
        pid
    });
    let first = scheduler
        .resolve_pid(SPIRIT)
        .expect("hello-spirit is loaded");
    let ops = Arc::new(Ops::default());
    let door = shell_world::unprovisioned_door_with_crypto(
        &world,
        &scheduler,
        rt.handle().clone(),
        BOOT,
        Arc::clone(&ops) as Arc<dyn BinPrivateOps>,
        Arc::new(RingCryptoProvider),
        None,
    );
    let policy_dir = tempfile::tempdir().expect("policy dir");
    let path = policy_dir.path().join("operator.cedar");
    fs::write(&path, policy).expect("write the Cedar policy file");
    let admission = Arc::new(
        OperatorAdmission::from_boot(
            Arc::clone(&verifier),
            maos_bin::policy_gate::BootPolicy {
                text: Some(fs::read_to_string(&path).expect("read the Cedar policy file")),
                source: maos_bin::policy_gate::PolicySource::UnapprovedFile,
                notices: Vec::new(),
                served: None,
            },
        )
        .expect("operator admission"),
    );
    door.set_operator_admission(Arc::clone(&admission));
    door.set_audit_store_path(world.dir.path().join("transparency.sqlite"));
    let probe = Arc::new(Probe::default());
    door.set_probe(Arc::clone(&probe) as Arc<dyn DoorProbe>);
    let port = Arc::new(Counting {
        door: Arc::clone(&door),
        submits: AtomicUsize::new(0),
        inbox_reads: AtomicUsize::new(0),
    });
    let server = OperatorHttpServer::bind_with_commands(
        OperatorHttpConfig::loopback(TOKEN.into()),
        Arc::new(NoSandbox),
        None,
        None,
        None,
        Some(Arc::clone(&port) as Arc<dyn OperatorCommandPort>),
    )
    .expect("bind the production listener");
    let rig = Rig {
        server: Some(server),
        port,
        door,
        probe,
        ops,
        verifier: Arc::new(Scripted {
            sso_on: true,
            down: std::sync::atomic::AtomicBool::new(false),
            table: HashMap::new(),
        }),
        admission: Some(admission),
        world,
        scheduler,
        rt,
        _policy_dir: policy_dir,
    };
    (
        rig,
        [(SPIRIT.to_owned(), first), ("s2-spirit".to_owned(), second)],
    )
}

fn digest_read(rig: &Rig, jwt: Option<&str>, spirit: &str) -> Reply {
    call(
        rig,
        "POST",
        "/v1/collective/digest-read",
        jwt,
        &json!({ "target": HOST_A, "spirit": spirit }).to_string(),
    )
}

/// AC1 end to end, on production types and a real network: two admitted Spirits, two
/// authenticated operators, one unchanged posture. S1/Alice is ACKed, admitted, answered with a
/// correlated reply; S2/Alice and S1/Bob are NACKed (the door reports the typed non-delivery),
/// and the receiver publishes no reply grant for either. Door refusals (no assertion, an unloaded Spirit, an
/// unpermitted operator) ship nothing.
///
/// **Plants (one site each):** the two adapter plants of
/// `ac1_adapter_decides_on_the_origin_and_the_operator_independently` (control subject at the
/// production Cedar call; `Context::empty()`), each turning this test's S1/Alice positive red;
/// and `crates/maos-bin/src/worker_spawn.rs`, in `issue_governed_capability`, the anchor
/// `            PolicyVerdict::Allow => {}\n            PolicyVerdict::Deny => {` →
/// `PolicyVerdict::Allow | PolicyVerdict::Deny => {}` plus an unreachable Deny arm (bypass the
/// PDP deny at issuance): the forbidden S2/Alice read obtains admission and the negative
/// witness turns red.
#[test]
fn ac1_two_spirits_and_two_operators_through_the_door_and_a_real_network() {
    let dir = tempfile::tempdir().expect("scratch");
    let (id_a, id_b) = (
        mint_identity(dir.path(), "a"),
        mint_identity(dir.path(), "b"),
    );
    let manifest = manifest_text(&[
        (HOST_A, id_a.fingerprint.wire()),
        (HOST_B, id_b.fingerprint.wire()),
    ]);
    let idp = Idp::new(IDP_A, "ka");
    let verifier = sso_verifier(&[&idp]);

    // The sending Host's operator policy: Alice and Bob may ask the digest of host-a.
    let operator_policy = permits(&[
        (&alice(), "collective.digest_read", "peer:host-a"),
        (&bob(), "collective.digest_read", "peer:host-a"),
    ]);
    let (rig, [(s1, s1_pid), (s2, s2_pid)]) = two_spirit_rig(operator_policy, verifier);

    // The receiving Host's PDP policy: S1 for Alice, S2 for Bob. Real Cedar, one posture.
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let cedar_policy = format!(
        "{}{}",
        permit_for(
            &s1,
            s1_pid,
            "context.operator.subject == \"alice\" && context.operator.issuer == \"https://idp-a.example\""
        ),
        permit_for(&s2, s2_pid, "context.operator.subject == \"bob\"")
    );
    let receiver = Receiver::with_manifest(
        &cedar_policy,
        now_secs,
        Arc::new(InMemoryCohortAuditSink::default()),
        &manifest,
    );
    // The production worker intake is INSTALLED: a digest request (which carries the operator
    // delegation) must never be delivered to it, allowed or denied.
    let (intake_tx, mut intake_rx) = tokio::sync::mpsc::channel::<IacFrame>(16);
    let (port_a, port_b) = (free_port(), free_port());
    let state_b = cohort_state(
        HOST_B,
        &manifest,
        Arc::new(InMemoryCohortAuditSink::default()),
    );
    let fixed = std::time::Duration::from_secs(5);
    let (transport_a, transport_b) = rig.rt.block_on(async {
        let gate: Arc<dyn maos_a2a_core::CohortManifestGate> = receiver.state.clone();
        let a = Arc::new(
            maos_a2a_tcp::TcpA2ATransport::bind_with_options(
                tcp_config(&id_a, port_a, (HOST_B, &id_b)),
                vec![digest_peer(HOST_B, port_b, &id_b)],
                1,
                maos_a2a_tcp::TcpTimeouts::production(fixed),
                maos_a2a_core::HandshakeRetryPolicy {
                    backoff_ms: Vec::new(),
                    jitter_pct: 0,
                    max_attempts: 1,
                },
                None,
                None,
                Some(gate),
                None,
                Some(Arc::clone(&receiver.port)),
                None,
                None,
                Some(intake_tx),
                None,
                maos_a2a_tcp::TransportOptions::default(),
            )
            .await
            .map(|transport| {
                transport.with_outbound(maos_domain::outbound::fixture::private_stream_policy())
            })
            .expect("host-a binds"),
        );
        let gate: Arc<dyn maos_a2a_core::CohortManifestGate> = state_b.clone();
        let port: Arc<dyn DigestReadPort> = state_b.clone();
        let b = Arc::new(
            maos_a2a_tcp::TcpA2ATransport::bind_with_options(
                tcp_config(&id_b, port_b, (HOST_A, &id_a)),
                vec![digest_peer(HOST_A, port_a, &id_a)],
                1,
                maos_a2a_tcp::TcpTimeouts::production(fixed),
                maos_a2a_core::HandshakeRetryPolicy {
                    backoff_ms: Vec::new(),
                    jitter_pct: 0,
                    max_attempts: 1,
                },
                None,
                None,
                Some(gate),
                None,
                Some(port),
                None,
                None,
                None,
                None,
                maos_a2a_tcp::TransportOptions::default(),
            )
            .await
            .map(|transport| {
                transport.with_outbound(maos_domain::outbound::fixture::private_stream_policy())
            })
            .expect("host-b binds"),
        );
        (a, b)
    });
    let address = |host: &str| maos_domain::frame::FrameAddress {
        spirit_id: maos_spirit_abi::identity::SpiritId::from("control"),
        host_id: Some(HostId(host.into())),
        role: None,
    };
    let router_b: Arc<dyn A2APeerRouter> = transport_b.clone();
    let distributor_b = Arc::new(CohortDigestDistributor::new(
        state_b.clone(),
        router_b,
        address(HOST_B),
    ));
    let router_a: Arc<dyn A2APeerRouter> = transport_a.clone();
    let distributor_a =
        CohortDigestDistributor::new(receiver.state.clone(), router_a, address(HOST_A));
    // The production wiring `run_cohort_a2a_daemon` performs after building the runtime.
    rig.door
        .set_collective_digest(Arc::new(CollectiveDigestProducer::new(
            Arc::clone(&distributor_b),
            &HostId(HOST_B.into()),
            BOOT_B,
            maos_bin::collective_digest_producer::system_clock(),
        )));

    let (alice_jwt, bob_jwt) = (idp.token("alice"), idp.token("bob"));
    let submits_before = rig.submits();
    // The receiver's trusted clock follows the wall clock the sender stamps with: the producer
    // never issues a read from the receiver's future.
    let digest_read = |rig: &Rig, jwt: Option<&str>, spirit: &str| {
        receiver.now.store(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
                + 1,
            Ordering::SeqCst,
        );
        digest_read(rig, jwt, spirit)
    };

    // S1 / Alice: ACK, admitted, a reply obligation, then the correlated reply on the wire.
    let allow = digest_read(&rig, Some(&alice_jwt), &s1);
    assert_eq!(allow.status, 200, "{}", allow.body);
    let allow_id = allow.json()["request_id"]
        .as_str()
        .expect("request id")
        .to_owned();
    assert_eq!(allow.json()["spirit"], s1.as_str());
    assert!(
        receiver.owes_reply(&allow_id),
        "the admitted request owes a reply"
    );
    assert_eq!((receiver.evaluations(), receiver.minted()), (1, 1));
    assert_eq!(
        receiver.governor.admitted.lock().unwrap().as_slice(),
        &[(s1.clone(), "alice".to_owned())],
        "the receiver decided for the attested Spirit and operator, not a control alias"
    );

    // S2 / Alice and S1 / Bob: the same posture, the same action and target: NACK.
    let s2_alice = digest_read(&rig, Some(&alice_jwt), &s2);
    let s1_bob = digest_read(&rig, Some(&bob_jwt), &s1);
    for (label, reply) in [("S2/Alice", &s2_alice), ("S1/Bob", &s1_bob)] {
        assert_eq!(reply.status, 500, "{label}: {}", reply.body);
        assert!(
            reply.body.contains("collective_read_not_delivered"),
            "{label}: {}",
            reply.body
        );
    }
    assert_eq!(
        receiver.evaluations(),
        3,
        "each denial was decided by real Cedar"
    );
    assert_eq!(receiver.minted(), 1, "a denial mints nothing");
    // S2 / Bob is the permitted pairing of the OTHER Spirit: the two Spirits are independent.
    let s2_bob = digest_read(&rig, Some(&bob_jwt), &s2);
    assert_eq!(s2_bob.status, 200, "{}", s2_bob.body);
    let s2_bob_id = s2_bob.json()["request_id"].as_str().unwrap().to_owned();
    assert_eq!(receiver.minted(), 2);

    // Door-level refusals ship nothing: not a person, not a loaded Spirit, not permitted.
    let (evaluations, minted) = (receiver.evaluations(), receiver.minted());
    let bearer_only = digest_read(&rig, None, &s1);
    assert_eq!(
        bearer_only.status, 401,
        "with SSO configured a bearer alone never stands in for the operator: {}",
        bearer_only.body
    );
    let ghost = digest_read(&rig, Some(&alice_jwt), "ghost");
    assert_eq!(ghost.status, 404, "{}", ghost.body);
    let unpermitted = idp.token("carol");
    let carol = digest_read(&rig, Some(&unpermitted), &s1);
    assert_eq!(carol.status, 403, "{}", carol.body);
    assert_eq!(
        (receiver.evaluations(), receiver.minted()),
        (evaluations, minted)
    );
    // The allowed requests' correlated replies are served and recorded by the requester;
    // nothing is owed for the denied requests.
    let summary = maos_cohort::DigestSummary {
        frames: 7,
        halts: 0,
        conflicts: 0,
    };
    let served = rig
        .rt
        .block_on(distributor_a.service_pending_replies(&summary))
        .expect("replies are served");
    assert_eq!(served, 2, "exactly the two admitted requests owed a reply");
    let host_a = HostId(HOST_A.into());
    for id in [&allow_id, &s2_bob_id] {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while state_b.digest_summary(&host_a, id).is_none() {
            assert!(std::time::Instant::now() < deadline, "no reply for {id}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(state_b.digest_summary(&host_a, id), Some(summary.clone()));
    }
    assert_eq!(
        state_b.digest_summary_count(),
        2,
        "no reply for a denied request"
    );
    assert!(!receiver.state.digest_replies_pending());
    assert!(
        intake_rx.try_recv().is_err(),
        "no digest request frame reached the ordinary worker intake"
    );

    // The door journaled each admission decision with the verified operator, and the permitted
    // requests' completion receipts; the denied-by-receiver requests completed as failures.
    let decisions = rig.decisions();
    let admitted: Vec<_> = decisions
        .iter()
        .filter(|row| row.action == "collective.digest_read")
        .collect();
    assert!(admitted
        .iter()
        .any(|row| row.allowed && row.actor == alice().projection()));
    assert!(
        admitted
            .iter()
            .any(|row| !row.allowed && row.actor == sso(IDP_A, "carol").projection()),
        "the unpermitted operator's denial is journaled"
    );
    assert!(rig.submits() > submits_before);
    // No credential reached a durable byte.
    let durable = rig.everything();
    for secret in [alice_jwt.as_str(), bob_jwt.as_str(), TOKEN] {
        assert!(!durable.contains(secret), "a credential was journaled");
    }
}

/// The shared bearer is a labelled local principal, not a person: even under an explicit policy
/// permit the door refuses `collective.digest_read` as human-only, journals the denial and ships
/// nothing (no producer is even reached).
#[test]
fn ac1_a_shared_bearer_is_refused_a_delegated_digest_read_under_an_explicit_permit() {
    let policy = permits(&[(&bearer_principal(), "collective.digest_read", "peer:host-a")]);
    let rig = rig(Setup {
        sso_on: false,
        policy: Some(policy),
        admission: true,
    });
    let reply = call(
        &rig,
        "POST",
        "/v1/collective/digest-read",
        None,
        &json!({ "target": HOST_A, "spirit": SPIRIT }).to_string(),
    );
    assert_eq!(reply.status, 403, "{}", reply.body);
    assert!(reply.body.contains("operator_human_only"), "{}", reply.body);
    assert_eq!(rig.submits(), 0, "refused before submission");
    let rows = rig.decisions();
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].allowed);
    assert_eq!(rows[0].action, "collective.digest_read");
    assert_eq!(rows[0].actor, bearer_principal().projection());
    // An uninstalled producer is a typed refusal, never a silent success (SSO-off, a person is
    // not available: the same door answers `collective_digest_unconfigured` to a verifier-less
    // permit only when a person is present, covered by the journey's setup).
}

/// The daemon composition root runs exactly the chain this exit drives: the governor calls the
/// production `admit_and_mint` (not a re-implementation) and the cohort daemon installs the
/// producer on the door, so neither can be dropped without this turning red.
#[test]
fn ac1_the_composition_root_wires_the_production_producer_and_governor() {
    let main = include_str!("../../src/main.rs");
    assert!(
        main.contains("maos_bin::collective_governance::admit_and_mint("),
        "the daemon governor must run the production delegated issuance"
    );
    assert!(
        main.contains("door.set_collective_digest("),
        "the cohort daemon must install the Host-owned producer on the door"
    );
    assert!(
        main.contains("CollectiveDigestProducer::new("),
        "the installed producer is the production type"
    );
}

/// A `forbid` that errors on an absent operator attribute, beside a matching `permit`, must not
/// yield Allow: Cedar skips the erroring policy, so the evaluation was not complete and the
/// collective request is refused (an error), never minted. A well-formed forbid still denies.
///
/// **Plant (one site):** `crates/maos-pdp/src/adapter.rs`, `evaluate_real`, the anchor
/// `            if req.collective.is_some() && resp.diagnostics().errors().next().is_some() {` →
/// `if false {`: the erroring forbid yields Allow and this test turns red.
#[test]
fn ac1_an_erroring_forbid_beside_a_matching_permit_is_refused_not_allowed() {
    let policy = format!(
        "{}forbid(principal, action == Action::\"{READ_PERMIT_KEY}\", resource) \
         when {{ context.operator.clearance == \"revoked\" }};\n",
        permit_for("s1", S1_PID, DEPT_FINANCE)
    );
    let adapter = CedarPolicyAdapter::with_policy(&policy).expect("policy");
    // The operator has no `clearance` attribute: the forbid errors; the permit matches.
    let result = adapter.evaluate(&[request_for(
        Some(decision(
            "s1",
            S1_PID,
            IDP_A,
            "alice",
            &[("dept", "finance")],
        )),
        MINT_PID,
    )]);
    assert!(
        matches!(result, Err(PolicyDecisionError::Transport(_))),
        "an incompletely evaluated collective policy must refuse, got {result:?}"
    );
    // With the attribute present the forbid evaluates cleanly and decides.
    let revoked = adapter
        .evaluate(&[request_for(
            Some(decision(
                "s1",
                S1_PID,
                IDP_A,
                "alice",
                &[("dept", "finance"), ("clearance", "revoked")],
            )),
            MINT_PID,
        )])
        .expect("evaluates");
    assert_eq!(revoked[0], PolicyVerdict::Deny);
    let fine = adapter
        .evaluate(&[request_for(
            Some(decision(
                "s1",
                S1_PID,
                IDP_A,
                "alice",
                &[("dept", "finance"), ("clearance", "ok")],
            )),
            MINT_PID,
        )])
        .expect("evaluates");
    assert_eq!(fine[0], PolicyVerdict::Allow);
}

/// B3 — an exact replay of an attested request is judged for freshness before it is
/// acknowledged, and once the reply is completed (or abandoned) a replay of the still-current
/// request never governs, mints or queues again.
///
/// **Plant (one site):** `crates/maos-cohort/src/state.rs`, `note_admitted_request_guarded`, the
/// anchor `        if let Some(recorded) = spent.get(&key) {` → `if false {` (the spent record is
/// ignored): the expired replay is acknowledged and the completed replay re-mints.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac1_exact_replays_are_fresh_only_and_never_remint_after_the_reply_completes() {
    let receiver = Receiver::new(&permit_for("s1", S1_PID, DEPT_FINANCE), T0);
    let sender = Sender::new(&receiver, T0);
    let o1 = alice_in(OPERATOR_EXP);
    let requester = HostId(HOST_B.into());
    let id = sender
        .producer
        .issue("s1", S1_PID, HOST_A, &o1)
        .await
        .unwrap();
    let frame = sender.frames().remove(0);
    let DigestReadControl::Request {
        delegation: Some(delegation),
        ..
    } = DigestReadControl::from_frame(&frame).unwrap()
    else {
        unreachable!()
    };

    // The reply is served (grant consumed): the spent record keeps the replay window.
    assert_eq!(
        receiver.state.drain_pending_digest_replies().unwrap().len(),
        1
    );
    receiver
        .state
        .complete_admitted_digest_reply(&requester, &id)
        .unwrap();
    assert!(!receiver.owes_reply(&id));
    let before = (receiver.minted(), receiver.evaluations());
    receiver
        .port
        .note_admitted_request(&requester, &id, &frame)
        .expect("a fresh exact replay is the idempotent no-op");
    assert_eq!(
        (receiver.minted(), receiver.evaluations()),
        before,
        "never remint"
    );
    assert!(
        !receiver.state.digest_replies_pending(),
        "no second reply is queued"
    );
    assert!(!receiver.owes_reply(&id), "no new reply authority");

    // An exact replay at or after the attestation's deadline is refused, not acknowledged.
    receiver.now.store(delegation.expires_at, Ordering::SeqCst);
    assert!(
        receiver
            .port
            .note_admitted_request(&requester, &id, &frame)
            .is_err(),
        "an expired replay must not be acknowledged"
    );
    // ... also while the grant is still pending (a second, unserved request).
    receiver.now.store(T0, Ordering::SeqCst);
    sender.now.store(T0, Ordering::SeqCst);
    let pending = sender
        .producer
        .issue("s1", S1_PID, HOST_A, &o1)
        .await
        .unwrap();
    let pending_frame = sender.frames().pop().unwrap();
    assert!(receiver.owes_reply(&pending));
    receiver
        .now
        .store(delegation.expires_at + 5, Ordering::SeqCst);
    assert!(receiver
        .port
        .note_admitted_request(&requester, &pending, &pending_frame)
        .is_err());
    assert_eq!(receiver.minted(), 2);
}

/// B5 — a failure AFTER the send that decoded no verdict leaves the admission UNKNOWN: the
/// request id is preserved and reported, the target did commit, and nothing claims a definite
/// non-admission; a definite refusal still is one.
///
/// **Plant (one site):** `crates/maos-cohort/src/digest.rs`, `request_read_with`, the anchor
/// `            if admission_unknown(&error) {` → `if false {`: the failure is reported as a
/// definite non-admission without the id and this test turns red.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac1_a_post_send_failure_is_an_unknown_admission_with_the_request_id() {
    struct LostAck(Arc<Loopback>);
    #[async_trait]
    impl A2APeerRouter for LostAck {
        async fn route_outbound(&self, frame: IacFrame, peer: &HostId) -> Result<(), A2AError> {
            // The receiver commits; the ACK never arrives.
            self.0.route_outbound(frame, peer).await?;
            Err(A2AError::Io("connection reset before the ACK".into()))
        }

        async fn handle_intake(&self, request: A2AJsonRpcRequest) -> A2AJsonRpcResponse {
            self.0.handle_intake(request).await
        }
    }
    let receiver = Receiver::new(&permit_for("s1", S1_PID, DEPT_FINANCE), T0);
    let sender = Sender::new(&receiver, T0);
    let lossy = Arc::new(CohortDigestDistributor::new(
        cohort_state(
            HOST_B,
            &offline_manifest(),
            Arc::new(InMemoryCohortAuditSink::default()),
        ),
        Arc::new(LostAck(Arc::clone(&sender.router))) as Arc<dyn A2APeerRouter>,
        maos_domain::frame::FrameAddress {
            spirit_id: maos_spirit_abi::identity::SpiritId::from("control"),
            host_id: Some(HostId(HOST_B.into())),
            role: None,
        },
    ));
    let producer =
        CollectiveDigestProducer::new(lossy, &HostId(HOST_B.into()), BOOT_B, clock_of(&sender.now));
    let o1 = alice_in(OPERATOR_EXP);
    let result = producer.issue("s1", S1_PID, HOST_A, &o1).await;
    let Err(ProducerRefusal::AdmissionUnknown(id)) = result else {
        panic!("a post-send failure must be an unknown admission, got {result:?}");
    };
    assert!(
        receiver.owes_reply(&id),
        "the target did commit the request the id names"
    );
    use maos_bin::collective_read_port::CollectiveDigestReadPort as _;
    let outcome = producer.request("s1", S1_PID, HOST_A, &o1).await;
    let maos_control::OperatorOutcome::Failed { code, detail } = outcome else {
        panic!("typed failure expected")
    };
    assert_eq!(code, "collective_read_admission_unknown");
    assert!(
        detail.contains("request ") && detail.contains("unknown"),
        "{detail}"
    );
    // A definite refusal (a decoded receiver NACK) is still a non-admission.
    let denied = sender.producer.issue("s2", S2_PID, HOST_A, &o1).await;
    assert!(
        matches!(denied, Err(ProducerRefusal::Distribution(_))),
        "{denied:?}"
    );
}

/// F3 — a definite refusal (a decoded receiver verdict, here the `-32001` intent denial that
/// `interpret_response` types as `IntentDeniedAtPeer`) and a connect failure (no byte left this
/// Host) both prove non-admission: the sender cancels the correlation, so a LATER matching reply
/// is not accepted through the consent exemption and no outstanding entry leaks.
///
/// **Plant (one site):** `crates/maos-cohort/src/digest.rs`, `admission_unknown`, the anchor
/// `            | A2AError::IntentDeniedAtPeer { .. }` → deleted: the decoded refusal is classed
/// unknown, the correlation is kept and this test turns red.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac1_a_definite_refusal_or_connect_failure_cancels_the_correlation() {
    struct Refusing {
        error: fn() -> A2AError,
        ids: Mutex<Vec<String>>,
    }
    #[async_trait]
    impl A2APeerRouter for Refusing {
        async fn route_outbound(&self, frame: IacFrame, _peer: &HostId) -> Result<(), A2AError> {
            if let DigestReadControl::Request { request_id, .. } =
                DigestReadControl::from_frame(&frame).unwrap()
            {
                self.ids.lock().unwrap().push(request_id);
            }
            Err((self.error)())
        }

        async fn handle_intake(&self, _request: A2AJsonRpcRequest) -> A2AJsonRpcResponse {
            unreachable!("never receives intake")
        }
    }
    let errors: [fn() -> A2AError; 2] = [
        || A2AError::IntentDeniedAtPeer {
            peer: HOST_A.into(),
            message: "denied".into(),
        },
        || A2AError::ConnectFailed("connect 127.0.0.1:1: connection refused".into()),
    ];
    for error in errors {
        let state = cohort_state(
            HOST_B,
            &offline_manifest(),
            Arc::new(InMemoryCohortAuditSink::default()),
        );
        let router = Arc::new(Refusing {
            error,
            ids: Mutex::new(Vec::new()),
        });
        let distributor = Arc::new(CohortDigestDistributor::new(
            state.clone(),
            Arc::clone(&router) as Arc<dyn A2APeerRouter>,
            maos_domain::frame::FrameAddress {
                spirit_id: maos_spirit_abi::identity::SpiritId::from("control"),
                host_id: Some(HostId(HOST_B.into())),
                role: None,
            },
        ));
        let now = Arc::new(AtomicU64::new(T0));
        let producer = CollectiveDigestProducer::new(
            distributor,
            &HostId(HOST_B.into()),
            BOOT_B,
            clock_of(&now),
        );
        let result = producer
            .issue("s1", S1_PID, HOST_A, &alice_in(OPERATOR_EXP))
            .await;
        assert!(
            matches!(result, Err(ProducerRefusal::Distribution(_))),
            "a definite non-admission is a distribution refusal, not unknown: {result:?}"
        );
        let id = router.ids.lock().unwrap()[0].clone();
        let reply = maos_domain::frame::IacFrame {
            frame_id: [0x24; 16],
            timestamp_ns: 0,
            logical_clock: 1,
            from: maos_domain::frame::FrameAddress {
                spirit_id: maos_spirit_abi::identity::SpiritId::from("control"),
                host_id: Some(HostId(HOST_A.into())),
                role: None,
            },
            to: std::iter::once(maos_domain::frame::FrameAddress {
                spirit_id: maos_spirit_abi::identity::SpiritId::from("control"),
                host_id: Some(HostId(HOST_B.into())),
                role: None,
            })
            .collect(),
            kind: maos_spirit_abi::identity::FrameKind::TelemetryEvent,
            intent: maos_domain::invariants::i1::IntentClass::Readonly,
            payload: FramePayload::TelemetryEvent(
                DigestReadControl::Reply {
                    request_id: id,
                    summary: maos_cohort::DigestSummary::default(),
                }
                .telemetry_payload()
                .unwrap(),
            ),
            auto_marker: maos_domain::invariants::i3::FrameOrigin::SpiritAuto,
            consent_envelope: Some(
                maos_domain::frame::ConsentEnvelope::with_fine_grained_intent(
                    maos_domain::frame::FrameAddress {
                        spirit_id: maos_spirit_abi::identity::SpiritId::from("control"),
                        host_id: Some(HostId(HOST_A.into())),
                        role: None,
                    },
                    maos_domain::invariants::i8::A2AIntent::new(COHORT_INTENT_DIGEST_READ),
                ),
            ),
            intent_lineage: maos_domain::invariants::i13::IntentLineage::default(),
        };
        let observed = state
            .observe_reply_guarded(&HostId(HOST_A.into()), &reply, &mut || Ok(()))
            .unwrap();
        assert!(
            matches!(
                observed,
                maos_a2a_core::DigestReplyObservation::Unauthorized
            ),
            "the cancelled correlation must not accept a later matching reply"
        );
    }
}

/// F2 — every attested replay is held to the FULL delegation window, not only the upper
/// deadline: a backward clock step (replay seen before `issued_at`) is refused.
///
/// **Plant (one site):** `crates/maos-cohort/src/state.rs`, `note_admitted_request_guarded`, the
/// anchor `                Some(Some(now)) if recorded.window_valid_at(now) => Ok(()),` →
/// `Some(Some(now)) if now < recorded.expires_at => Ok(()),`: only the deadline is checked and
/// this test turns red.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac1_a_replay_is_refused_outside_the_full_window_after_a_backward_clock_step() {
    let receiver = Receiver::new(&permit_for("s1", S1_PID, DEPT_FINANCE), T0);
    let sender = Sender::new(&receiver, T0);
    let requester = HostId(HOST_B.into());
    let id = sender
        .producer
        .issue("s1", S1_PID, HOST_A, &alice_in(OPERATOR_EXP))
        .await
        .unwrap();
    let frame = sender.frames().remove(0);
    receiver
        .port
        .note_admitted_request(&requester, &id, &frame)
        .expect("an in-window replay is the idempotent no-op");
    // The trusted clock steps back before the attestation was issued.
    receiver.now.store(T0 - 30, Ordering::SeqCst);
    assert!(
        receiver
            .port
            .note_admitted_request(&requester, &id, &frame)
            .is_err(),
        "a replay before issued_at must not be acknowledged"
    );
}
