#![cfg(feature = "network")]
//! Story 35.3 AC11 — the offline-verify leg `claim.hole1.outbound`: the production factory and the
//! stream vetting refuse an undeclared private answer for every class and admit it once declared;
//! the Host's declarations are counted per class and never judged or echoed.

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
        .find(|spec| spec.id == "claim.hole1.outbound")
        .expect("the leg is in SPECS")
}

#[test]
fn the_leg_is_listed_and_passes_on_any_host() {
    assert!(leg_ids().contains(&"claim.hole1.outbound"));
    let scratch = tempfile::tempdir().unwrap();
    let measured = (leg().produce)(scratch.path(), &settings(&[])).expect("measurable");
    assert_eq!(measured.judged, Ok(()), "{}", measured.evidence);
    assert!(
        measured
            .evidence
            .contains("8 HTTP classes and 4 stream classes")
            && measured
                .evidence
                .contains("8 through outbound_io::for_class or registry_port")
            && measured.evidence.contains("this Host declares none"),
        "{}",
        measured.evidence
    );
}

#[test]
fn the_hosts_declarations_are_counted_per_class_and_never_echoed_or_judged() {
    let scratch = tempfile::tempdir().unwrap();
    let measured = (leg().produce)(
        scratch.path(),
        &settings(&[(
            "MAOS_OUTBOUND_PRIVATE",
            "provider=http://127.0.0.1:11434,provider=https://secret-host.example:8443,cohort=tls://10.9.9.9:9443",
        )]),
    )
    .expect("measurable");
    assert_eq!(measured.judged, Ok(()));
    assert!(
        measured
            .evidence
            .contains("this Host declares provider 2, cohort 1"),
        "{}",
        measured.evidence
    );
    assert!(
        !measured.evidence.contains("secret-host") && !measured.evidence.contains("10.9.9.9"),
        "{}",
        measured.evidence
    );
    // A Host whose declarations are refused at boot is reported, not judged: the leg still passes.
    let refused = (leg().produce)(
        scratch.path(),
        &settings(&[("MAOS_OUTBOUND_PRIVATE", "provider=http://localhost:1")]),
    )
    .expect("measurable");
    assert_eq!(refused.judged, Ok(()));
    assert!(
        refused.evidence.contains("refused at boot"),
        "{}",
        refused.evidence
    );
}
