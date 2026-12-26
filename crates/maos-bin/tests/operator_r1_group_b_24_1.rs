//! Story 24.1 review R1, group B — the interactive shell's caller, the halt decision's own
//! attribution, incomplete ask receipts across retries and restarts, and typed verifier errors.
//!
//! Real pieces: the production `OperatorDoor` over a real scheduler and stores, the real
//! `OperatorAdmission` with a REAL Cedar policy file, the real `ShellHost` and, for asks, a
//! directed-task registry over the REAL Transparency Log (`ask_task_host_24_1`). Scripted (the
//! only ones): the assertion verifier and the door probe's completion-append fault.
//!
//! **Plants (one site each; each is red against its test below):**
//! * `shell_host.rs`, `caller()`: `let principal = self.caller()?;` → `let principal =
//!   OperatorPrincipal::policy_rule(TrustedRuleLoader::installed().admit_rule("shell").unwrap());`
//!   — red: `a_shell_without_a_credential_on_an_sso_host_is_refused_before_admission`.
//! * `operator_door.rs`, `resolve_halt_command`: `halt_flow.submit_resolution_attributed(` call →
//!   `halt_flow.submit_resolution(` (drops actor and operation id) — red:
//!   `the_halt_resolution_row_names_the_authenticated_actor_and_the_operation`.
//! * `operator_door.rs`, `replayed_ask`: `if !receipt.receipt_complete {` → `if false {`
//!   — red: `a_keyed_ask_whose_receipt_failed_is_replayed_by_its_own_row_live_and_after_restart`.
//! * `shell_host.rs`, the `ReceiptMissing` arm: `if handler_outcome == "completed" {` → `if true {`
//!   — red: `a_rejected_clarification_with_a_missing_receipt_is_not_reported_as_applied`.
//! * `operator_wiring.rs`, `RuntimeVerifier::verify`: `OperatorVerifyFailure::Unavailable =>
//!   VerifierFailure::Unavailable` → `... => VerifierFailure::Invalid` — red:
//!   `a_verifier_outage_after_a_healthy_start_is_unavailable_not_invalid`.

#[cfg(all(feature = "network", unix))]
#[path = "support/operator_trust_fixture_24_1.rs"]
mod operator_trust_fixture_24_1;
#[path = "support/shell_world_16_2.rs"]
mod shell_world;

use std::sync::atomic::Ordering;
use std::sync::Arc;

use maos_bin::operator_wiring::{OperatorVerifier, VerifierFailure};
use maos_bin::shell_host::{ShellHost, AMBIGUITY_TAG};
use maos_control::{
    Assertion, CommandAdmission, OperatorCommand, OperatorCommandPort, OperatorOutcome,
    SubmitOutcome,
};
use maos_domain::ports::ActorProjection;
use maos_shell::ShellHost as _;

#[path = "support/operator_plane_support_24.rs"]
mod operator_plane_support_24;
use operator_plane_support_24::*;
#[path = "support/ask_task_host_24_1.rs"]
mod ask_task_host_24_1;
use ask_task_host_24_1::*;

fn permit_action(actor: &maos_domain::ports::OperatorPrincipal, action: &str) -> String {
    format!(
        "permit(principal == Operator::Actor::\"{}\", action == Operator::Action::\"{action}\", \
         resource);\n",
        actor.key()
    )
}

fn shell_rule_key() -> String {
    ActorProjection::PolicyRule {
        rule_id: "shell".into(),
    }
    .key()
}

/// The production `ShellHost` over the rig's kernel world and its real door, with the caller's
/// credential scripted (`None`: the caller supplies none).
fn shell(rig: &Rig, credential: Option<&'static str>) -> ShellHost {
    let pid = rig.door.spirit_status(SPIRIT).expect("loaded").pid;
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
    .with_operator_admission(rig.admission.clone())
    .with_credential_source(move || Ok(credential.and_then(Assertion::parse)))
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// The shell authenticates its caller
// ═════════════════════════════════════════════════════════════════════════════════════════════

#[test]
fn a_shell_without_a_credential_on_an_sso_host_is_refused_before_admission() {
    // Policy permits Alice AND the shell rule: the refusal must come from authentication, not
    // from policy, and the shell rule must never be reached on an SSO host.
    let rig = sso_rig(format!(
        "{}{}",
        permit_action(&alice(), "halt.resolve"),
        format!(
            "permit(principal == Operator::Actor::\"{}\", action == Operator::Action::\"halt.resolve\", resource);\n",
            shell_rule_key()
        )
    ));
    let host = shell(&rig, None);
    let halt = host.raise_ambiguity_halt(AMBIGUITY_TAG, "p").expect("halt");

    let refusal = host
        .resolve_with_context(&halt, "some clarification")
        .expect_err("no credential, SSO configured: refused");
    assert_eq!(refusal.code, "operator_unauthenticated");
    assert_eq!(rig.submits(), 0, "nothing submitted");
    assert!(
        rig.decisions().is_empty(),
        "no decision row, not even a denial"
    );
    assert_eq!(
        host.halt_state(&halt),
        Some(maos_domain::halt::HaltState::PendingResolution),
        "the halt is untouched"
    );
}

#[test]
fn a_forged_or_unverifiable_shell_credential_is_refused_and_an_outage_is_unavailable() {
    let rig = sso_rig(permit_action(&alice(), "halt.resolve"));
    let forged = shell(&rig, Some("forged-assertion"));
    let halt = forged
        .raise_ambiguity_halt(AMBIGUITY_TAG, "p")
        .expect("halt");
    assert_eq!(
        forged.resolve_with_context(&halt, "x").unwrap_err().code,
        "operator_unauthenticated"
    );

    rig.verifier.down.store(true, Ordering::SeqCst);
    let valid = shell(&rig, Some("alice-assertion"));
    assert_eq!(
        valid.resolve_with_context(&halt, "x").unwrap_err().code,
        "operator_unavailable",
        "a verifier that cannot be consulted is never a rule identity"
    );
    assert_eq!(rig.submits(), 0);
    assert!(rig.decisions().is_empty());
}

#[test]
fn the_shell_acts_as_the_verified_caller_and_the_halt_row_names_that_actor() {
    // Policy permits ONLY Alice: had the shell used its own rule, it would be denied.
    let rig = sso_rig(permit_action(&alice(), "halt.resolve"));
    let host = shell(&rig, Some("alice-assertion"));
    let halt = host.raise_ambiguity_halt(AMBIGUITY_TAG, "p").expect("halt");
    host.resolve_with_context(&halt, "the clarification")
        .expect("alice may resolve");

    let decisions = rig.decisions();
    assert_eq!(decisions.len(), 1);
    assert_eq!(decisions[0].actor.key(), alice().key());
    let operation = decisions[0].join_key.clone();
    let resolution = rig
        .approvals()
        .into_iter()
        .find(|row| {
            row.capability == "halt.resolve"
                && row
                    .reasoning
                    .as_deref()
                    .is_some_and(|r| r.starts_with("halt="))
        })
        .expect("the halt resolution row");
    assert_eq!(resolution.actor, alice().key());
    assert!(
        resolution
            .reasoning
            .as_deref()
            .is_some_and(|reasoning| reasoning.ends_with(&format!(": operation={operation}"))),
        "{resolution:?}"
    );
}

#[test]
fn with_sso_off_the_shell_is_the_installed_rule_and_a_presented_assertion_is_never_ignored() {
    let rig = rig(Setup {
        sso_on: false,
        policy: Some(format!(
            "permit(principal == Operator::Actor::\"{}\", action == Operator::Action::\"halt.resolve\", resource);\n",
            shell_rule_key()
        )),
        admission: true,
    });
    let host = shell(&rig, None);
    let halt = host.raise_ambiguity_halt(AMBIGUITY_TAG, "p").expect("halt");
    host.resolve_with_context(&halt, "ok")
        .expect("the rule `shell` is permitted");
    assert_eq!(rig.decisions()[0].actor.key(), shell_rule_key());

    // An assertion the host cannot verify (SSO off) is refused, never replaced by the rule.
    let with_assertion = shell(&rig, Some("alice-assertion"));
    let second = with_assertion
        .raise_ambiguity_halt(AMBIGUITY_TAG, "p")
        .expect("halt");
    assert_eq!(
        with_assertion
            .resolve_with_context(&second, "x")
            .unwrap_err()
            .code,
        "operator_unauthenticated"
    );
}

#[test]
fn a_rejected_clarification_with_a_missing_receipt_is_not_reported_as_applied() {
    let rig = sso_rig(permit_action(&alice(), "halt.resolve"));
    let host = shell(&rig, Some("alice-assertion"));
    rig.probe.fail_completion.store(true, Ordering::SeqCst);
    // No such halt: the handler answers `halt_not_pending`, then its receipt append fails.
    let refusal = host
        .resolve_with_context("01ARZ3NDEKTSV4RRFFQ69G5FAV", "text")
        .expect_err("the clarification was not applied");
    assert_eq!(refusal.code, "operator_audit_failed");
    assert!(
        refusal.detail.contains("halt_not_pending"),
        "the handler's own outcome is named: {}",
        refusal.detail
    );
    assert!(
        !refusal.detail.contains("was applied"),
        "a refused clarification is never reported as applied: {}",
        refusal.detail
    );
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// The halt decision's own row
// ═════════════════════════════════════════════════════════════════════════════════════════════

#[test]
fn the_halt_resolution_row_names_the_authenticated_actor_and_the_operation() {
    let rig = sso_rig(permit_action(&alice(), "halt.resolve"));
    let host = shell(&rig, Some("alice-assertion"));
    let halt = host.raise_ambiguity_halt(AMBIGUITY_TAG, "p").expect("halt");
    let outcome = maos_control::submit_and_wait(
        &*rig.port,
        &alice(),
        OperatorCommand::ResolveHalt {
            spirit_id: SPIRIT.into(),
            halt_id: halt.clone(),
            resolution: "accepted_halt".into(),
            rationale: None,
        },
    );
    assert!(
        matches!(
            outcome,
            SubmitOutcome::Completed(OperatorOutcome::Completed(_))
        ),
        "{outcome:?}"
    );
    let operation = rig.decisions()[0].join_key.clone();
    let rows: Vec<_> = rig
        .approvals()
        .into_iter()
        .filter(|row| row.capability == "halt.resolve" && row.target == SPIRIT)
        .collect();
    let resolution = rows
        .iter()
        .find(|row| {
            row.reasoning
                .as_deref()
                .is_some_and(|r| r.starts_with("halt="))
        })
        .expect("the resolution row");
    assert_ne!(resolution.actor, "director", "never the literal label");
    assert_eq!(resolution.actor, alice().key());
    assert_eq!(
        resolution.reasoning.as_deref(),
        Some(format!("halt={halt}: accepted_halt: operation={operation}").as_str())
    );
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// Incomplete ask receipts across retries and restarts
// ═════════════════════════════════════════════════════════════════════════════════════════════

fn ask(key: &str) -> OperatorCommand {
    OperatorCommand::Ask {
        spirit_id: SPIRIT.into(),
        text: "do it".into(),
        idempotency_key: Some(key.into()),
        assertion: None,
    }
}

#[test]
fn a_keyed_ask_whose_receipt_failed_is_replayed_by_its_own_row_live_and_after_restart() {
    let rig = sso_rig(permit(&alice(), "task.ask", &format!("spirit:{SPIRIT}")));
    let (first_tasks, first_turns) = install_log_tasks(&rig);

    // The task is accepted and runs; its completion receipt cannot be appended.
    rig.probe.fail_completion.store(true, Ordering::SeqCst);
    let SubmitOutcome::Completed(OperatorOutcome::ReceiptMissing { operation_id, .. }) =
        maos_control::submit_and_wait(&*rig.port, &alice(), ask("k-1"))
    else {
        panic!("the failed append is the typed incomplete-receipt failure");
    };
    rig.probe.fail_completion.store(false, Ordering::SeqCst);
    wait_for("the one accepted task's turn", || {
        first_turns.runs.load(Ordering::SeqCst) == 1
    });
    rig.drain();
    // Design change (Story 43.3): the store, not the audit trail, owns the key, so a retry no longer
    // repeats the missing-receipt failure. It is a replay of the ORIGINAL task and operation, it
    // writes its own completion row, and it never queues a second task.
    let check = |outcome: SubmitOutcome, path: &str| {
        let SubmitOutcome::Completed(OperatorOutcome::Completed(replayed)) = outcome else {
            panic!("{path}: the retry is a replay, got {outcome:?}");
        };
        assert_eq!(replayed["replayed"], true, "{path}");
        assert_eq!(replayed["operation_id"], operation_id.as_str(), "{path}");
    };
    check(
        maos_control::submit_and_wait(&*rig.port, &alice(), ask("k-1")),
        "live",
    );
    assert_eq!(first_turns.runs.load(Ordering::SeqCst), 1);

    // After a restart (a registry that remembers nothing) the same key still finds its task.
    first_tasks.shutdown();
    let (_second_tasks, second_turns) = install_log_tasks(&rig);
    check(
        maos_control::submit_and_wait(&*rig.port, &alice(), ask("k-1")),
        "restart",
    );
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(
        second_turns.runs.load(Ordering::SeqCst),
        0,
        "no second task for the same request"
    );
}

#[test]
fn a_completed_ask_replays_with_its_state_and_original_operation_live_and_after_restart() {
    let rig = sso_rig(permit(&alice(), "task.ask", &format!("spirit:{SPIRIT}")));
    let (first_tasks, first_turns) = install_log_tasks(&rig);
    let SubmitOutcome::Completed(OperatorOutcome::Completed(first)) =
        maos_control::submit_and_wait(&*rig.port, &alice(), ask("k-2"))
    else {
        panic!("the first ask is accepted");
    };
    let task_id = first["task_id"].as_str().expect("task id").to_owned();
    let operation = rig.decisions()[0].join_key.clone();
    wait_for("the turn", || first_turns.runs.load(Ordering::SeqCst) == 1);
    rig.drain();

    let check = |replayed: &serde_json::Value, path: &str| {
        assert_eq!(replayed["task_id"], task_id.as_str(), "{path}");
        assert_eq!(replayed["replayed"], true, "{path}");
        assert_eq!(replayed["operation_id"], operation.as_str(), "{path}");
        assert!(
            replayed["state"].is_string(),
            "{path}: state field: {replayed}"
        );
    };
    let SubmitOutcome::Completed(OperatorOutcome::Completed(live)) =
        maos_control::submit_and_wait(&*rig.port, &alice(), ask("k-2"))
    else {
        panic!("live replay");
    };
    check(&live, "live");

    first_tasks.shutdown();
    let (_second_tasks, second_turns) = install_log_tasks(&rig);
    let SubmitOutcome::Completed(OperatorOutcome::Completed(restarted)) =
        maos_control::submit_and_wait(&*rig.port, &alice(), ask("k-2"))
    else {
        panic!("restart replay");
    };
    check(&restarted, "restart");
    assert_eq!(second_turns.runs.load(Ordering::SeqCst), 0);
}

// ═════════════════════════════════════════════════════════════════════════════════════════════
// Typed verifier errors
// ═════════════════════════════════════════════════════════════════════════════════════════════

#[cfg(feature = "network")]
#[test]
fn a_verifier_outage_after_a_healthy_start_is_unavailable_not_invalid() {
    use maos_bin::enterprise_identity::{EnterpriseConfig, EnterpriseRuntime};
    use maos_bin::operator_wiring::RuntimeVerifier;
    use maos_domain::ports::identity_assertion::{
        AuthenticatedPrincipal, IdentityAssertionPort, IdentityError,
    };

    /// Healthy at start (the health check passes), then every verification fails with `error`.
    struct Port(IdentityError);
    impl IdentityAssertionPort for Port {
        fn verify(&self, _assertion: &str) -> Result<AuthenticatedPrincipal, IdentityError> {
            Err(self.0.clone())
        }
        fn is_healthy(&self) -> bool {
            true
        }
    }

    let verdict = |error: IdentityError| {
        let runtime = EnterpriseRuntime::from_ports(
            EnterpriseConfig::empty().with_sso_available(),
            Some(Arc::new(Port(error))),
            None,
            None,
            None,
            None,
            None,
            0,
        );
        RuntimeVerifier(Arc::new(runtime)).verify("a.b.c", &[])
    };
    // The key material the verifier relies on went away: not the caller's fault.
    assert_eq!(
        verdict(IdentityError::JwksUnavailable),
        Err(VerifierFailure::Unavailable)
    );
    assert_eq!(
        verdict(IdentityError::ClockUnavailable),
        Err(VerifierFailure::Unavailable)
    );
    // The assertion itself is bad.
    for error in [
        IdentityError::SignatureInvalid,
        IdentityError::Expired,
        IdentityError::IssuerUntrusted,
        IdentityError::MalformedAssertion,
    ] {
        assert_eq!(verdict(error), Err(VerifierFailure::Invalid));
    }
}
