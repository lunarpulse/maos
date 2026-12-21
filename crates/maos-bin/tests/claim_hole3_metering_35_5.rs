//! Story 35.5 AC23 — the offline-verify leg `claim.hole3.metering`: the production start gate, the
//! router guard and the Worker meter each refuse (an unbudgeted Spirit under `refuse`, a zero
//! budget, an over-budget Worker attempt), the Host's own policy is named and never judged, and
//! under `warn` the evidence says so. The inner judge's failing cases (a rule that admits the
//! halted subject) are the lib tests of `verify_exercises`.

use maos_bin::effective_settings::EffectiveSettings;
use maos_bin::verify::leg_ids;
use maos_bin::verify_exercises::SPECS;

fn settings(vars: &[(&str, &str)]) -> EffectiveSettings {
    EffectiveSettings::from_vars(
        vars.iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    )
}

fn leg() -> &'static maos_bin::verify_exercises::Spec {
    SPECS
        .iter()
        .find(|spec| spec.id == "claim.hole3.metering")
        .expect("the leg is in SPECS")
}

#[test]
fn the_leg_is_listed_and_passes_with_or_without_a_policy_file() {
    assert!(leg_ids().contains(&"claim.hole3.metering"));
    let scratch = tempfile::tempdir().unwrap();
    for host in [
        settings(&[]),
        settings(&[("MAOS_BUDGET_POLICY_FILE", "/nonexistent/budget-policy.json")]),
    ] {
        let measured = (leg().produce)(scratch.path(), &host).expect("measurable");
        assert_eq!(measured.judged, Ok(()), "{}", measured.evidence);
    }
}

#[test]
fn under_warn_the_evidence_says_this_host_does_not_refuse_unbudgeted_spirits() {
    let scratch = tempfile::tempdir().unwrap();
    for host in [settings(&[]), settings(&[("MAOS_BUDGET_REFUSAL", "warn")])] {
        let measured = (leg().produce)(scratch.path(), &host).expect("measurable");
        assert_eq!(measured.judged, Ok(()));
        assert!(
            measured.evidence.starts_with(
                "this Host does not refuse unbudgeted Spirits (budget_refusal = warn, the v1.2.0 default)"
            ),
            "{}",
            measured.evidence
        );
    }
    let refuse = (leg().produce)(
        scratch.path(),
        &settings(&[("MAOS_BUDGET_REFUSAL", "refuse")]),
    )
    .expect("measurable");
    assert!(
        refuse
            .evidence
            .starts_with("this Host refuses unbudgeted Spirits (budget_refusal = refuse)"),
        "{}",
        refuse.evidence
    );
    // The Host's own policy path is named, never echoed.
    let named = (leg().produce)(
        scratch.path(),
        &settings(&[("MAOS_BUDGET_POLICY_FILE", "/secret/path/policy.json")]),
    )
    .expect("measurable");
    assert!(
        named.evidence.contains("names a budget policy file") && !named.evidence.contains("secret"),
        "{}",
        named.evidence
    );
}

#[cfg(all(feature = "network", unix))]
#[test]
fn the_network_build_runs_all_three_rules() {
    let scratch = tempfile::tempdir().unwrap();
    let measured = (leg().produce)(scratch.path(), &settings(&[])).expect("measurable");
    assert!(
        measured.evidence.contains(
            "1 zero budget refused budget_zero, 1 over-budget Worker attempt refused budget_halted"
        ),
        "{}",
        measured.evidence
    );
}
