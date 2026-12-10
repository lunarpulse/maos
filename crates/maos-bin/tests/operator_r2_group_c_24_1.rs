//! Story 24.1 review R2, group C — the installed-Spirit shell turn is admitted exactly as the
//! door's ask is, and a halt resolution is observable by the shell only once its approval row is
//! durable.
//!
//! Real pieces: the production `OperatorDoor` over real stores, the real `OperatorAdmission` with
//! a REAL Cedar policy file, the real `ShellHost`. Scripted (the only ones): the assertion
//! verifier and the installed-Spirit turn runner (a recorder: a wasm guest adds nothing to what
//! is asserted, which is whether and with which assertion the turn is dispatched).
//!
//! **Plants (one site each; each is red against the tests named):**
//! * `shell_host.rs`, `dispatch_installed`: `match self.door.admit(&principal, &ask) {` →
//!   `match CommandAdmission::Admitted(AdmittedCommand::new(principal.clone(), Admission::Permit {
//!   action: OperatorAction::TaskAsk, target: String::new(), correlation: String::new() })
//!   .unwrap()) {` (admits without consulting policy) — red:
//!   `a_valid_actor_the_policy_denies_this_spirit_gets_a_refusal_line_no_turn_and_a_denial_row`.
//! * `shell_host.rs`, `dispatch_installed`: `.dispatch(name, message, iac, assertion.as_ref())` →
//!   `.dispatch(name, message, iac, None)` — red:
//!   `a_permitted_actor_dispatches_with_its_own_assertion`.
//! * `shell_host.rs`, `dispatch_installed`: `match self.caller_with_assertion() {` →
//!   `match Ok::<_, maos_shell::ResolveRefusal>((OperatorPrincipal::policy_rule(
//!   TrustedRuleLoader::installed().admit_rule("shell").unwrap()), None)) {` — red:
//!   `an_sso_host_with_no_credential_refuses_the_installed_turn_before_dispatch`.
//! * `shell_host.rs`, `halt_state`: the guard `if crate::orchestrator_root::has_attributed_resolution_of(
//!   &approvals, &id, intent, SHELL_SPIRIT) =>` → `if true =>` — red:
//!   `the_shell_does_not_see_a_resolution_while_its_approval_write_is_outstanding`.

#[cfg(all(feature = "network", unix))]
#[path = "support/operator_trust_fixture_24_1.rs"]
mod operator_trust_fixture_24_1;
#[path = "support/shell_world_16_2.rs"]
mod shell_world;

use std::sync::{Arc, Mutex};

use maos_bin::installed_spirits::InstalledTurns;
use maos_bin::shell_host::{ShellHost, AMBIGUITY_TAG};
use maos_control::{Assertion, OperatorCommandPort};
use maos_domain::halt::{HaltId, HaltState};
use maos_iac::adapter::{IacBusAdapter, Mailbox};
use maos_kernel_core::telemetry::iac_rt::IacRtMetrics;
use maos_shell::{InstalledReply, ShellHost as _};

#[path = "support/operator_plane_support_24.rs"]
mod operator_plane_support_24;
use operator_plane_support_24::*;

const ALLOWED: &str = "installed-allowed";
const OTHER: &str = "installed-other";

/// The installed-Spirit turn runner: records each dispatched turn and answers.
#[derive(Default)]
struct Recorder {
    turns: Mutex<Vec<(String, String, Option<String>)>>,
}

impl InstalledTurns for Recorder {
    fn dispatch(
        &self,
        name: &str,
        message: &str,
        _iac: &IacBusAdapter,
        assertion: Option<&Assertion>,
    ) -> Option<Result<String, String>> {
        self.turns.lock().unwrap().push((
            name.to_owned(),
            message.to_owned(),
            assertion.map(|a| a.expose().to_owned()),
        ));
        Some(Ok(format!("{name} answers")))
    }
}

impl Recorder {
    fn turns(&self) -> Vec<(String, String, Option<String>)> {
        self.turns.lock().unwrap().clone()
    }
}

fn shell(rig: &Rig, credential: Option<&'static str>, recorder: &Arc<Recorder>) -> ShellHost {
    let pid = rig.door.spirit_status(SPIRIT).expect("loaded").pid;
    let iac = Arc::new(IacBusAdapter::new(
        Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new()))),
        Arc::clone(&rig.world.transparency_log),
    ));
    ShellHost::new(
        pid,
        BOOT,
        "anthropic".into(),
        Arc::clone(&rig.world.capability),
        Arc::clone(&rig.world.transparency_log),
        Arc::clone(&rig.world.journal),
        Arc::clone(&rig.world.halt_registry),
        Arc::clone(&rig.world.memory),
        Arc::clone(&rig.port) as Arc<dyn OperatorCommandPort>,
        Arc::clone(&rig.world.policy),
    )
    .with_installed(Arc::clone(recorder) as Arc<dyn InstalledTurns>, iac)
    .with_operator_admission(rig.admission.clone())
    .with_credential_source(move || Ok(credential.and_then(Assertion::parse)))
}

fn refused(reply: Option<InstalledReply>) -> maos_shell::ResolveRefusal {
    match reply {
        Some(InstalledReply::Refused(refusal)) => refusal,
        other => panic!("expected an admission refusal, got {other:?}"),
    }
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// Finding 1 — the installed-Spirit shell turn is admitted like the door's ask
// ═════════════════════════════════════════════════════════════════════════════════════════════

#[test]
fn an_sso_host_with_no_credential_refuses_the_installed_turn_before_dispatch() {
    // Policy permits Alice and the shell rule: the refusal must come from authentication.
    let rig = sso_rig(format!(
        "{}{}",
        permit(&alice(), "task.ask", &format!("spirit:{ALLOWED}")),
        format!(
            "permit(principal == Operator::Actor::\"{}\", action == Operator::Action::\"task.ask\", \
             resource == Operator::Resource::\"spirit:{ALLOWED}\");\n",
            maos_domain::ports::ActorProjection::PolicyRule {
                rule_id: "shell".into()
            }
            .key()
        )
    ));
    let recorder = Arc::new(Recorder::default());
    let host = shell(&rig, None, &recorder);

    let refusal = refused(host.dispatch_installed(ALLOWED, "hello"));
    assert_eq!(refusal.code, "operator_unauthenticated");
    assert!(recorder.turns().is_empty(), "no turn was dispatched");
    assert!(
        rig.decisions().is_empty(),
        "no decision row, not even a denial"
    );
    assert_eq!(rig.submits(), 0);
}

#[test]
fn a_valid_actor_the_policy_denies_this_spirit_gets_a_refusal_line_no_turn_and_a_denial_row() {
    let rig = sso_rig(permit(&alice(), "task.ask", &format!("spirit:{ALLOWED}")));
    let recorder = Arc::new(Recorder::default());
    let host = shell(&rig, Some("alice-assertion"), &recorder);

    let refusal = refused(host.dispatch_installed(OTHER, "hello"));
    assert_eq!(refusal.code, "operator_forbidden");
    assert!(!refusal.detail.contains(OTHER), "{refusal:?}");
    assert!(recorder.turns().is_empty(), "no turn was dispatched");
    let decisions = rig.decisions();
    assert_eq!(decisions.len(), 1, "{decisions:?}");
    assert!(!decisions[0].allowed, "a denial row");
    assert_eq!(decisions[0].action, "task.ask");
    assert_eq!(decisions[0].actor.key(), alice().key());
}

#[test]
fn a_permitted_actor_dispatches_with_its_own_assertion() {
    let rig = sso_rig(format!(
        "{}{}",
        permit(&alice(), "task.ask", &format!("spirit:{ALLOWED}")),
        permit(&bob(), "task.ask", &format!("spirit:{ALLOWED}"))
    ));
    let recorder = Arc::new(Recorder::default());

    let alice_host = shell(&rig, Some("alice-assertion"), &recorder);
    assert_eq!(
        alice_host.dispatch_installed(ALLOWED, "first"),
        Some(InstalledReply::Answer(format!("{ALLOWED} answers")))
    );
    let bob_host = shell(&rig, Some("bob-assertion"), &recorder);
    assert_eq!(
        bob_host.dispatch_installed(ALLOWED, "second"),
        Some(InstalledReply::Answer(format!("{ALLOWED} answers")))
    );

    assert_eq!(
        recorder.turns(),
        vec![
            (
                ALLOWED.to_owned(),
                "first".to_owned(),
                Some("alice-assertion".to_owned())
            ),
            (
                ALLOWED.to_owned(),
                "second".to_owned(),
                Some("bob-assertion".to_owned())
            ),
        ],
        "each turn carries the assertion of the actor that was admitted"
    );
    let decisions = rig.decisions();
    assert_eq!(decisions.len(), 2);
    assert!(decisions
        .iter()
        .all(|d| d.allowed && d.action == "task.ask"));
    assert_eq!(decisions[0].actor.key(), alice().key());
    assert_eq!(decisions[1].actor.key(), bob().key());
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// Finding 10 — the shell resumes only on a committed resolution
// ═════════════════════════════════════════════════════════════════════════════════════════════

fn resolver_policy() -> String {
    format!(
        "permit(principal == Operator::Actor::\"{}\", action == Operator::Action::\"halt.resolve\", \
         resource);\n",
        alice().key()
    )
}

fn halt_rows(rig: &Rig) -> usize {
    rig.approvals()
        .iter()
        .filter(|row| {
            row.capability == "halt.resolve"
                && row
                    .reasoning
                    .as_deref()
                    .is_some_and(|reasoning| reasoning.starts_with("halt="))
        })
        .count()
}

#[test]
fn a_failing_approval_write_leaves_the_shell_unresumed_and_the_registry_rolled_back() {
    let rig = sso_rig(resolver_policy());
    let recorder = Arc::new(Recorder::default());
    let host = shell(&rig, Some("alice-assertion"), &recorder);
    let halt = host.raise_ambiguity_halt(AMBIGUITY_TAG, "p").expect("halt");
    let id = HaltId::new(halt.clone()).expect("id");
    let metadata_before = rig.world.halt_registry.lookup_pending_metadata(&id);
    assert!(metadata_before.is_some());

    rig.db()
        .execute_batch(
            "CREATE TRIGGER fail_halt_row BEFORE INSERT ON approval_decision_log \
             WHEN NEW.reasoning LIKE 'halt=%' \
             BEGIN SELECT RAISE(ABORT, 'injected approval write failure'); END;",
        )
        .expect("install the fault");

    let refusal = host
        .resolve_with_context(&halt, "a clarification")
        .expect_err("the approval write failed");
    assert_ne!(
        refusal.code, "operator_forbidden",
        "the refusal is the write failure, not policy: {refusal:?}"
    );
    assert_eq!(halt_rows(&rig), 0, "no resolution row exists");
    assert_eq!(
        rig.world.halt_registry.lookup_state(&id),
        Some(HaltState::PendingResolution),
        "the registry is rolled back"
    );
    assert_eq!(
        host.halt_state(&halt),
        Some(HaltState::PendingResolution),
        "the shell sees a pending halt, so it never resumes"
    );
    assert_eq!(
        rig.world.halt_registry.lookup_pending_metadata(&id),
        metadata_before,
        "the pending halt is intact: nothing was consumed"
    );

    // The same halt is still resolvable: the failed attempt consumed nothing.
    rig.db()
        .execute_batch("DROP TRIGGER fail_halt_row;")
        .expect("remove the fault");
    host.resolve_with_context(&halt, "a clarification")
        .expect("the retry resolves");
    assert_eq!(halt_rows(&rig), 1);
    assert_eq!(host.halt_state(&halt), Some(HaltState::Resumed));
}

#[test]
fn the_shell_does_not_see_a_resolution_while_its_approval_write_is_outstanding() {
    use maos_domain::halt::{HaltResolver, Resolution};
    use maos_kernel_core::capability::working_memory::orchestrator::WorkingMemoryOrchestrator;
    use maos_kernel_core::halt::{KernelHaltResolver, OutputMarkerRegistry};

    let rig = sso_rig(resolver_policy());
    let recorder = Arc::new(Recorder::default());
    let host = shell(&rig, Some("alice-assertion"), &recorder);
    let halt = host.raise_ambiguity_halt(AMBIGUITY_TAG, "p").expect("halt");
    let id = HaltId::new(halt.clone()).expect("id");

    // The door's own order: the kernel resolver publishes the terminal state and delivers the
    // context FIRST; the approval row follows. Stop between the two — the window in which the
    // write is outstanding (and may yet fail and roll the registry back).
    let resolver = KernelHaltResolver::new(
        Arc::clone(&rig.world.halt_registry),
        Arc::clone(&rig.world.transparency_log),
        Arc::new(OutputMarkerRegistry::new()),
        Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new()))),
        BOOT,
        Arc::clone(&rig.world.memory),
        Arc::new(WorkingMemoryOrchestrator::new(
            Arc::clone(&rig.world.capability),
            Arc::clone(&rig.world.halt_registry),
        )),
    );
    resolver
        .resolve(
            &id,
            Resolution::provided_context("a clarification").expect("valid"),
        )
        .expect("the resolver publishes");
    assert_eq!(
        rig.world.halt_registry.lookup_state(&id),
        Some(HaltState::Resumed),
        "the registry is published"
    );
    assert_eq!(halt_rows(&rig), 0, "the approval row is not written yet");
    assert_eq!(
        host.halt_state(&halt),
        Some(HaltState::PendingResolution),
        "the registry is resumed but the approval row is not durable: the shell must wait"
    );
}

#[test]
fn a_committed_resolution_is_observed_by_the_shell() {
    let rig = sso_rig(resolver_policy());
    let recorder = Arc::new(Recorder::default());
    let host = shell(&rig, Some("alice-assertion"), &recorder);
    let halt = host.raise_ambiguity_halt(AMBIGUITY_TAG, "p").expect("halt");
    host.resolve_with_context(&halt, "a clarification")
        .expect("alice may resolve");
    assert_eq!(halt_rows(&rig), 1);
    assert_eq!(host.halt_state(&halt), Some(HaltState::Resumed));
}
