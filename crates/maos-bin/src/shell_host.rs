#![forbid(unsafe_code)]

//! Story 16-2 / D-16-2-B — the production [`ShellHost`].
//!
//! Implements `maos_shell::ShellHost` over the daemon's REAL kernel objects:
//! the Transparency Log, the shared Lifecycle Journal, the halt registry, the
//! memory manager and the capability registry. Nothing here writes a kernel
//! byte — every API driven is `pub` in `maos-kernel-core` (the 16-0 pin stays
//! `changed == 0`).
//!
//! The halt is raised through the kernel's `invoke_halt` — the ONE owner of
//! the `epistemic.halt` TL row, the Lifecycle Journal `Halt` entry and the
//! registry insert — and the halt id is a ULID, the kernel's own halt-id
//! grammar (§15 R9: one registry, one id grammar; 26 Crockford-base32 chars,
//! inside the door's `[A-Za-z0-9._-]{1,128}` rule).

use std::sync::Arc;

use maos_control::{
    submit_and_wait, AdmissionRefusal, Assertion, AuthnFailure, CommandAdmission, OperatorCommand,
    OperatorCommandPort, OperatorOutcome, SubmitOutcome,
};
use maos_domain::frame::EpistemicHaltPayload;
use maos_domain::halt::{HaltId, HaltState};
use maos_domain::invariants::i1::{CapabilityToken, IntentClass, Scope};
use maos_domain::memory::{MemoryNamespace, MemoryTier, MemoryValue};
use maos_domain::ports::capability::CapError;
use maos_domain::ports::inference::{
    InferenceError, InferencePort, InferenceRequest, InferenceResponse,
};
use maos_domain::ports::{CapabilityRegistryPort, MemoryManagerPort};
use maos_kernel_core::capability::cap_policy::PolicyTable;
use maos_kernel_core::capability::CapabilityRegistryAdapter;
use maos_kernel_core::halt::{invoke_halt, HaltRegistry};
use maos_kernel_core::iac::TransparencyLogAdapter;
use maos_kernel_core::journal::JournalAdapter;
use maos_kernel_core::memory::MemoryManagerAdapter;

/// Bind hello's implicit requests to the provider its token names and, S1
/// (Q6), to the model its manifest pins for that provider (`None`: the
/// provider's default).
pub struct BoundInference<P> {
    pub inner: P,
    pub provider: String,
    pub model: Option<String>,
}

impl<P: std::borrow::Borrow<maos_kernel_core::inference::InferencePortAdapter>> InferencePort
    for BoundInference<P>
{
    fn complete(&self, mut req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        req.provider_id = Some(self.provider.clone());
        req.options.model_id.clone_from(&self.model);
        InferencePort::complete(self.inner.borrow(), req)
    }
}

/// The halt this shell raises, and the policy id the kernel journals it under.
pub const AMBIGUITY_TAG: &str = "task.acceptance_criterion.ambiguous";
const AMBIGUITY_POLICY_ID: &str = "hello-spirit.ambiguity";
const AMBIGUITY_DERIVED_FROM: &str = "shell.directive";
/// The Spirit whose halts this shell raises and resolves.
const SHELL_SPIRIT: &str = "hello-spirit";

/// The shell caller's credential: `Ok(None)` when none is supplied, `Err` when one is supplied
/// but unreadable or malformed (never a downgrade to "none").
type CredentialSource = Arc<dyn Fn() -> Result<Option<Assertion>, ()> + Send + Sync>;

/// The production credential channel: the protected assertion file named by
/// `MAOS_OPERATOR_ASSERTION_FILE`, the same channel `maosctl` reads for the same operator.
fn credential_from_environment() -> Result<Option<Assertion>, ()> {
    match maos_cli::door_client::resolve_assertion(None) {
        Ok(Some(assertion)) => Assertion::parse(assertion.expose()).map(Some).ok_or(()),
        Ok(None) => Ok(None),
        Err(_) => Err(()),
    }
}

/// The effective posture spelled exactly as the manifest and `maosctl posture` spell it.
fn posture_spelling(posture: maos_manifest::Posture) -> &'static str {
    match posture {
        maos_manifest::Posture::Cautious => "cautious",
        maos_manifest::Posture::Assistive => "assistive",
        maos_manifest::Posture::AutonomousWithHalt => "autonomous-with-halt",
        maos_manifest::Posture::Autonomous => "autonomous",
    }
}

/// A disclosed text is representable only if it is non-empty and has no control character;
/// halt tags additionally may not contain `,` (the list separator of the disclosure prose).
fn exactly_representable(label: &str, text: &str, list_item: bool) -> Result<(), String> {
    if text.is_empty() || text.chars().any(char::is_control) || (list_item && text.contains(',')) {
        return Err(format!(
            "{label} {text:?} is not exactly representable in the turn disclosure"
        ));
    }
    Ok(())
}

/// The facts one turn may truthfully disclose, read from the admitted runtime: the scope the
/// issuer recorded for THIS token, the Spirit's effective policy posture right now, and the
/// halt tags the calling entry point can actually raise (`halt_tags`, supplied by the entry
/// point — never taken from a manifest declaration). Anything absent or not exactly
/// representable refuses; nothing is invented.
pub fn admitted_turn_facts(
    capability: &CapabilityRegistryAdapter,
    policy: &PolicyTable,
    token: &CapabilityToken,
    halt_tags: &[&str],
) -> Result<maos_shell::TurnFacts, String> {
    let issued_scope = capability
        .get_token_scope(&token.token_id)
        .ok_or_else(|| "the issuer holds no scope for this turn's token".to_string())?;
    let Scope::ProviderInfer { provider } = &issued_scope else {
        return Err(format!(
            "the turn token's issued scope {issued_scope:?} is not a provider-inference scope"
        ));
    };
    exactly_representable("provider", provider, false)?;
    let posture = policy
        .inner()
        .load_full()
        .spirit_postures
        .get(&token.spirit_pid)
        .map(|state| posture_spelling(state.current))
        .ok_or_else(|| format!("no effective posture state for pid {}", token.spirit_pid))?;
    for tag in halt_tags {
        exactly_representable("halt tag", tag, true)?;
    }
    Ok(maos_shell::TurnFacts {
        issued_scope,
        posture: posture.to_string(),
        halt_tags: halt_tags.iter().map(|tag| (*tag).to_string()).collect(),
    })
}

/// D-16-2-B — the shell's kernel-side port.
pub struct ShellHost {
    spirit_pid: u32,
    boot_nonce: u64,
    default_provider: String,
    capability: Arc<CapabilityRegistryAdapter>,
    transparency_log: Arc<TransparencyLogAdapter>,
    shared_journal: Arc<JournalAdapter>,
    halt_registry: Arc<HaltRegistry>,
    memory: Arc<MemoryManagerAdapter>,
    /// The SAME operator door `maosctl halt resolve` reaches (D-16-2-C):
    /// one mechanism, two surfaces.
    door: Arc<dyn OperatorCommandPort>,
    /// Story 24.1 — the daemon's operator admission: the shell authenticates its caller through
    /// it before every operator command. Unset, the shell refuses (it never invents a caller).
    operator: Option<Arc<crate::operator_wiring::OperatorAdmission>>,
    /// Story 24.1 — where the shell's caller credential comes from (read per command, so a
    /// rotated credential file is honoured and an expired one is refused).
    credential: CredentialSource,
    /// Story 20-14 — the boot's session principal, bound to every turn's task.
    session_principal: Option<String>,
    /// The policy table whose per-Spirit posture state the turn disclosure reads the effective
    /// posture from.
    policy: Arc<PolicyTable>,
    #[cfg(feature = "network")]
    installed: Option<(
        Arc<dyn crate::installed_spirits::InstalledTurns>,
        Arc<maos_iac::adapter::IacBusAdapter>,
    )>,
}

impl ShellHost {
    pub fn new(
        spirit_pid: u32,
        boot_nonce: u64,
        default_provider: String,
        capability: Arc<CapabilityRegistryAdapter>,
        transparency_log: Arc<TransparencyLogAdapter>,
        shared_journal: Arc<JournalAdapter>,
        halt_registry: Arc<HaltRegistry>,
        memory: Arc<MemoryManagerAdapter>,
        door: Arc<dyn OperatorCommandPort>,
        policy: Arc<PolicyTable>,
    ) -> Self {
        Self {
            spirit_pid,
            boot_nonce,
            default_provider,
            capability,
            transparency_log,
            shared_journal,
            halt_registry,
            memory,
            door,
            operator: None,
            credential: Arc::new(credential_from_environment),
            session_principal: None,
            policy,
            #[cfg(feature = "network")]
            installed: None,
        }
    }

    #[cfg(feature = "network")]
    pub fn with_installed(
        mut self,
        installed: Arc<dyn crate::installed_spirits::InstalledTurns>,
        iac: Arc<maos_iac::adapter::IacBusAdapter>,
    ) -> Self {
        self.installed = Some((installed, iac));
        self
    }

    /// Story 24.1 — authenticate the shell's caller through the daemon's operator admission.
    pub fn with_operator_admission(
        mut self,
        operator: Option<Arc<crate::operator_wiring::OperatorAdmission>>,
    ) -> Self {
        self.operator = operator;
        self
    }

    /// Story 24.1 — replace the caller-credential channel (tests).
    pub fn with_credential_source(
        mut self,
        credential: impl Fn() -> Result<Option<Assertion>, ()> + Send + Sync + 'static,
    ) -> Self {
        self.credential = Arc::new(credential);
        self
    }

    /// The verified principal of the shell's caller, or the typed refusal. Credentials are read
    /// and verified for EVERY command: a configured SSO host with no credential is refused, and
    /// an unverifiable one is never replaced by a rule identity.
    fn caller(&self) -> Result<maos_domain::ports::OperatorPrincipal, maos_shell::ResolveRefusal> {
        self.caller_with_assertion().map(|(principal, _)| principal)
    }

    /// [`Self::caller`] with the credential that verified it (`None` for the installed rule
    /// `shell` where SSO is off), read once so the identity and the carried assertion agree.
    fn caller_with_assertion(
        &self,
    ) -> Result<
        (maos_domain::ports::OperatorPrincipal, Option<Assertion>),
        maos_shell::ResolveRefusal,
    > {
        let refuse = |code: &str, detail: &str| maos_shell::ResolveRefusal {
            code: code.to_owned(),
            detail: detail.to_owned(),
        };
        let Some(operator) = &self.operator else {
            return Err(refuse(
                "operator_unavailable",
                "operator admission is not installed; nothing was changed",
            ));
        };
        let assertion = (self.credential)().map_err(|()| {
            refuse(
                "operator_unauthenticated",
                "the operator credential could not be read; nothing was changed",
            )
        })?;
        let principal = operator
            .authenticate_shell(assertion.as_ref())
            .map_err(|failure| match failure {
                AuthnFailure::Invalid => refuse(
                    "operator_unauthenticated",
                    "the shell caller is not authenticated; nothing was changed",
                ),
                AuthnFailure::Unavailable => refuse(
                    "operator_unavailable",
                    "the operator verifier cannot be consulted; nothing was changed",
                ),
            })?;
        Ok((principal, assertion))
    }

    /// Story 20-14 — bind the boot's session principal (FR64).
    pub fn with_session_principal(mut self, principal: Option<String>) -> Self {
        self.session_principal = principal;
        self
    }

    /// The context key the kernel's `KernelHaltResolver` writes the resolution
    /// text under (`resolver.rs` — the Story 4.3 delivery channel).
    fn context_key(halt_id: &str) -> String {
        format!("halt_context::{halt_id}")
    }
}

/// Story 20-14 (FR64, D-20-14-01 A) — bind the composition root's attribution scope to a
/// freshly minted Inference Port token: the task is `<prefix>:<ulid>`, the session principal is
/// the boot's. Reachable only from the root; no Spirit, request or frame feeds either value.
pub fn bind_task_scope(
    capability: &CapabilityRegistryAdapter,
    token: &CapabilityToken,
    prefix: &str,
    session_principal: Option<&str>,
) {
    capability.bind_cost_scope(
        &token.token_id,
        maos_domain::cost::CostScope {
            task_ref: Some(format!("{prefix}:{}", ulid::Ulid::new())),
            session_principal: session_principal.map(str::to_owned),
        },
    );
}

/// Story 20-14 (D-20-14-04 A) — `MAOS_SESSION_PRINCIPAL` under the D-19-2-08 A rule: unset or
/// blank binds none; a set value has no `:`, control or invisible/bidirectional-format character
/// and at most 128 bytes; a non-UTF-8 or malformed value refuses the boot.
pub fn parse_session_principal(raw: Option<std::ffi::OsString>) -> Result<Option<String>, String> {
    let Some(raw) = raw else { return Ok(None) };
    let principal = raw
        .into_string()
        .map_err(|raw| format!("MAOS_SESSION_PRINCIPAL {raw:?} is not valid UTF-8"))?;
    let hidden = |c| {
        matches!(c, '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}')
            || matches!(c, '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
    };
    match principal {
        blank if blank.trim().is_empty() => Ok(None),
        bad if bad.len() > 128 || bad.chars().any(|c| c == ':' || c.is_control() || hidden(c)) => {
            Err(format!(
                "MAOS_SESSION_PRINCIPAL {bad:?} must be at most 128 bytes with no `:`, control, \
                 invisible or bidirectional-format character"
            ))
        }
        principal => Ok(Some(principal)),
    }
}

impl maos_shell::ShellHost for ShellHost {
    #[cfg(feature = "network")]
    fn dispatch_installed(&self, name: &str, message: &str) -> Option<maos_shell::InstalledReply> {
        use maos_shell::InstalledReply;
        let (installed, iac) = self.installed.as_ref()?;
        // The SAME admission as the door's ask route: authenticate the caller, authorize
        // `task.ask` on THIS Spirit, journal the decision. A refusal runs no turn. The verified
        // assertion then rides with the turn, as the HTTP ask carries its header assertion.
        let (principal, assertion) = match self.caller_with_assertion() {
            Ok(caller) => caller,
            Err(refusal) => return Some(InstalledReply::Refused(refusal)),
        };
        let ask = OperatorCommand::Ask {
            spirit_id: name.to_owned(),
            text: message.to_owned(),
            idempotency_key: None,
            assertion: assertion.clone(),
        };
        match self.door.admit(&principal, &ask) {
            CommandAdmission::Admitted(_) => {}
            CommandAdmission::Refused(refusal) => {
                return Some(InstalledReply::Refused(refusal_to_resolve(
                    refusal,
                    "ask this spirit",
                )))
            }
            // An unkeyed ask has no replay: anything else is not an admission.
            CommandAdmission::Replayed(_) => {
                return Some(InstalledReply::Refused(refusal_to_resolve(
                    AdmissionRefusal::Unavailable,
                    "ask this spirit",
                )))
            }
        }
        installed
            .dispatch(name, message, iac, assertion.as_ref())
            .map(|result| match result {
                Ok(answer) => InstalledReply::Answer(answer),
                Err(typed) => InstalledReply::Failed(typed),
            })
    }
    fn spirit_pid(&self) -> u32 {
        self.spirit_pid
    }

    fn issue_turn_token(&self) -> Result<CapabilityToken, CapError> {
        let token = self.capability.issue_with_mediation(
            self.spirit_pid,
            Scope::ProviderInfer {
                provider: self.default_provider.clone(),
            },
            60,        // ttl_secs
            [0u8; 32], // posture_hash (deterministic fallback)
            IntentClass::Standard,
        )?;
        // One shell turn is one task (FR64, D-20-14-01 A), bound at mint.
        bind_task_scope(
            &self.capability,
            &token,
            "shell.turn",
            self.session_principal.as_deref(),
        );
        Ok(token)
    }

    fn turn_facts(&self, token: &CapabilityToken) -> Result<maos_shell::TurnFacts, String> {
        let policy = self.policy.as_ref();
        // The shell's only executable halt is the ambiguity halt `raise_ambiguity_halt` raises.
        let facts = admitted_turn_facts(&self.capability, policy, token, &[AMBIGUITY_TAG])?;
        match &facts.issued_scope {
            Scope::ProviderInfer { provider } if *provider == self.default_provider => Ok(facts),
            other => Err(format!(
                "the turn token's issued scope {other:?} is not the shell's provider scope {:?}",
                self.default_provider
            )),
        }
    }

    fn record_turn(&self, token: &CapabilityToken, payload: &[u8]) -> Result<(), CapError> {
        // Passes `record_invocation`'s result through UNCHANGED — the single
        // swallow stays at the REPL call site (the site 16-5 AC1 cites).
        self.capability
            .record_invocation(token, "shell.turn".into(), payload)
    }

    fn raise_ambiguity_halt(
        &self,
        tag: &str,
        prompt: &str,
    ) -> Result<String, Box<dyn std::error::Error + Send + Sync>> {
        let halt_id = ulid::Ulid::new().to_string();
        let payload = EpistemicHaltPayload::new(
            halt_id.clone(),
            tag.to_string(),
            1.0,
            None,
            AMBIGUITY_POLICY_ID.to_string(),
            AMBIGUITY_DERIVED_FROM.to_string(),
        )?;
        invoke_halt(
            &self.transparency_log,
            &self.shared_journal,
            &self.halt_registry,
            payload,
            self.spirit_pid,
            "hello-spirit",
            self.boot_nonce,
        )?;
        // `prompt` is rendered by the REPL (after this Ok) — the kernel
        // payload carries the tag and provenance, not the REPL line.
        let _ = prompt;
        Ok(halt_id)
    }

    fn halt_state(&self, halt_id: &str) -> Option<HaltState> {
        let id = HaltId::new(halt_id.to_string()).ok()?;
        let state = self.halt_registry.lookup_state(&id)?;
        // The resolver publishes the terminal state BEFORE the door writes its approval row, and
        // a failed write rolls the registry back. A resolution is only observable here once that
        // row is durable, as the orchestrator gates its own resume: until then the halt is still
        // pending, so the shell can neither resume on it nor be left resumed by a rollback.
        let intent = match state {
            HaltState::PendingResolution => return Some(state),
            HaltState::Resumed => "provided_context",
            HaltState::Overridden => "authorized_override",
            HaltState::Terminated => "accepted_halt",
        };
        match self.transparency_log.query_approvals(None) {
            Ok(approvals)
                if crate::orchestrator_root::has_attributed_resolution_of(
                    &approvals,
                    &id,
                    intent,
                    SHELL_SPIRIT,
                ) =>
            {
                Some(state)
            }
            _ => Some(HaltState::PendingResolution),
        }
    }

    fn take_context(&self, halt_id: &str) -> Option<String> {
        match self.memory.read(
            self.spirit_pid,
            MemoryTier::Private,
            &MemoryNamespace::Default,
            &Self::context_key(halt_id),
        ) {
            Ok(Some(MemoryValue::Text(text))) => Some(text),
            _ => None,
        }
    }

    fn resolve_with_context(
        &self,
        halt_id: &str,
        text: &str,
    ) -> Result<(), maos_shell::ResolveRefusal> {
        // D-16-2-C — the SAME `OperatorDoor` submission `maosctl halt resolve`
        // performs, in-process: same validation, same `KernelHaltResolver`,
        // same approval-log row, same completion TL row. ONE submit-and-
        // withdraw implementation (§15 R4) — neither surface copies the CAS.
        let command = OperatorCommand::ResolveHalt {
            spirit_id: SHELL_SPIRIT.into(),
            halt_id: halt_id.to_string(),
            resolution: "provided_context".into(),
            rationale: Some(text.to_string()),
        };
        // D-24-1-04 A — the shell goes through the SAME admission as the door route: the REPL's
        // clarification is authorized (and its decision journaled) as the shell's AUTHENTICATED
        // caller: the verified operator, or the installed rule `shell` only where SSO is off.
        let principal = self.caller()?;
        match submit_and_wait(self.door.as_ref(), &principal, command) {
            SubmitOutcome::Completed(OperatorOutcome::Completed(_)) => Ok(()),
            // `HandlerStillRunning` means the port already CASed to STARTED:
            // the command WILL run and write its row, so the REPL's tick
            // observes the registry and renders (D-16-2-C) — nothing to say.
            SubmitOutcome::HandlerStillRunning { .. } => Ok(()),
            // `SpiritBusy` is the OPPOSITE: the withdraw CAS won, so the
            // command NEVER RAN (`maos_control::SubmitOutcome`) and the
            // registry will never flip — the tick has nothing to observe and
            // would render nothing, forever. Story 16-2 §A6 review: saying
            // nothing here silently consumes the operator's clarification.
            // §15 R8's rule ("say what happened to the text") applies to
            // this arm exactly as it does to `halt_already_resolved`.
            SubmitOutcome::SpiritBusy => Err(maos_shell::ResolveRefusal {
                code: "spirit_busy".into(),
                detail: "another operator command held hello-spirit past the route budget, \
                         so the clarification was withdrawn unrun — the halt is still \
                         pending; type it again"
                    .into(),
            }),
            SubmitOutcome::Completed(OperatorOutcome::NotFound { code, detail })
            | SubmitOutcome::Completed(OperatorOutcome::Conflict { code, detail })
            | SubmitOutcome::Completed(OperatorOutcome::Invalid { code, detail })
            | SubmitOutcome::Completed(OperatorOutcome::Failed { code, detail }) => {
                Err(maos_shell::ResolveRefusal { code, detail })
            }
            // The handler's own outcome is known: say it, and claim "applied" only for a handler
            // that completed. A clarification the handler refused is never reported as applied.
            SubmitOutcome::Completed(OperatorOutcome::ReceiptMissing {
                operation_id,
                handler_outcome,
            }) => Err(maos_shell::ResolveRefusal {
                code: "operator_audit_failed".into(),
                detail: if handler_outcome == "completed" {
                    format!(
                        "the clarification was applied but its receipt is not durable \
                         (operation {operation_id}); it was not retried"
                    )
                } else {
                    format!(
                        "the clarification did not complete (it ended as {handler_outcome}) and \
                         its receipt is not durable (operation {operation_id}); it was not retried"
                    )
                },
            }),
            SubmitOutcome::Refused(refusal) => Err(refusal_to_resolve(refusal, "resolve a halt")),
            SubmitOutcome::Internal => Err(maos_shell::ResolveRefusal {
                code: "internal".into(),
                detail: "the operator-door handler closed without delivering an outcome".into(),
            }),
        }
    }
}

/// The REPL's typed refusal for an admission refusal. Fixed words: nothing about the target.
fn refusal_to_resolve(refusal: AdmissionRefusal, what: &str) -> maos_shell::ResolveRefusal {
    let (code, detail) = match refusal {
        AdmissionRefusal::Forbidden { code } => (
            code.to_owned(),
            format!("this actor is not permitted to {what}; nothing was changed"),
        ),
        AdmissionRefusal::Unavailable => (
            "operator_unavailable".to_owned(),
            "operator policy is not provisioned or cannot be consulted; nothing was changed"
                .to_owned(),
        ),
        AdmissionRefusal::Malformed => (
            "operator_target_malformed".to_owned(),
            "the request names no valid target; nothing was changed".to_owned(),
        ),
        AdmissionRefusal::AuditFailed { operation_id } => (
            "operator_audit_failed".to_owned(),
            format!(
                "the decision could not be made durable (operation {operation_id}); \
                 nothing was changed"
            ),
        ),
        AdmissionRefusal::KeyReuse => (
            "idempotency_key_reused".to_owned(),
            "the idempotency key names a different request; nothing was changed".to_owned(),
        ),
    };
    maos_shell::ResolveRefusal { code, detail }
}

/// Story 16-2 / §15 R6 (D-16-2-D) — the shell session's closing act.
///
/// Called by `main` on BOTH arms of the shell body, in D-16-2-C's order —
/// AFTER the door is closed (`server.shutdown` + `drain_started_tasks`, so no
/// `maosctl halt resolve` races the drain) and immediately BEFORE the port
/// drop and the audit-writer drain. Takes `shell_result` and returns the
/// result `main` exits with, so the Err-arm exit contract is provable
/// in-process (`shell_host_16_2.rs`).
///
/// Story 16-3 (D-16-3-M) — the loop that used to live here is now
/// [`crate::supervision::unload_all_loaded`], the ONE unload function every
/// `maos run` root leaves through. The generalisation is a delegation, not a
/// rewrite: this function keeps its whole contract.
///
/// 1. Dry-run the Spirit's STILL-PENDING halts from the registry
///    (`drain_for_spirit_dry_run` — non-draining; the registry is the
///    evidence, no id has to survive a failed REPL).
/// 2. `scheduler.unload(pid)` — `terminate_spirit(PlannedUnload)` drains
///    every pending halt into a receipt row carrying its `halt_id` (NFR-Rel-11).
/// 3. Only for each dry-run id the registry no longer knows: print
///    `halt <id> closed by planned unload (no resolution)` — never before
///    the act.
pub async fn finish_shell_session(
    shell_result: Result<(), Box<dyn std::error::Error>>,
    scheduler: &maos_kernel_core::scheduler::SpiritSchedulerAdapter,
    halt_registry: &HaltRegistry,
    out: &mut impl std::io::Write,
) -> Result<(), Box<dyn std::error::Error>> {
    // If the shell never loaded the Spirit (pre-load error), there is nothing
    // to unload — the caller's result stands.
    if scheduler.resolve_pid("hello-spirit").is_none() {
        return shell_result;
    }
    let report = crate::supervision::unload_all_loaded(scheduler, halt_registry, None).await;
    // Story 16-2 §A6 review — the unload failure is REPORTED, never returned:
    // `shell_result` decides the exit, exactly as `main`'s own P13 invariant
    // demands ("the causal shell failure wins … never allowed to mask the
    // real cause").
    //
    // ⚠ Story 16-6 CORRECTED the reason. This used to say the unload ALWAYS
    // fails when `load` succeeded but `admit_spirit` did not, because
    // `is_transition_allowed` had no `(Loaded, Unloaded)` arm. It has one
    // now, so a `Loaded` SCB unloads cleanly and stops landing in
    // `report.failed` at all — and the extracted admission path rolls its
    // own partial load back before this sweep ever sees it. The rule stands
    // for the case it was really written for: a unload failure that IS real
    // (a failing `on_unload` hook) must not replace the causal shell error.
    for (pid, error) in &report.failed {
        eprintln!("maos shell: planned unload failed for pid {pid}: {error}");
    }
    if report.had_failures() {
        return shell_result;
    }
    for halt_id in &report.closed_halts {
        // Best-effort, like every other write on this seam: a closed
        // stdout (`maos shell | head`) must not panic out of the caller
        // and skip the audit-writer drain that follows.
        let _ = writeln!(
            out,
            "halt {halt_id} closed by planned unload (no resolution)"
        );
    }
    shell_result
}
