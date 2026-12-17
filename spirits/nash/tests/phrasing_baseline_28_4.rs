//! Story 28-4 — Nash phrasing baseline controls, against the approved local refreeze
//! `tests/fixtures/spirit-eval-28-4/nash-v3.json` (PS-ops/2; read only, never edited, never used
//! to tune the prompt). The superseded `nash.json` (PS-ops/1) stays byte-identical, historical
//! and uncalled except to prove that very fact and the unchanged input fields.
//!
//! Every model reply in this file is an **authored completion**: a plain-text recommendation
//! written here, per deterministic action tier, and handed to a fake `InferencePort`. It is NOT a
//! provider outcome, and nothing here measures, scores or claims the quality of any real model.
//! This is local conformance of the synthetic packet only, not issuer/provider evidence. What is
//! proven is the typed `Nash::architect_phrased` contract around such a reply, and what the
//! refrozen fixture does and does not license:
//!
//! * the fixture is exactly the pinned bytes: 12 scored cases (4 low / 4 medium / 4 high), 32
//!   required action units (8 / 12 / 12) counted separately, and 3 excluded tuning rows;
//! * every one of the 32 required tuples is the exact expected PS-ops/2 tuple for its tier and
//!   subject, and each is bound to a fragment of the real `Nash::architect().proposed_fix` of its
//!   own row (exact subject, bounded retry, backoff, recurrence alert, baseline test, circuit
//!   breaker, fallback path, failure-mode observability), not merely to a severity or verb;
//! * the six unselected specifics of PS-R02/R04/R06/R09/R10/R12 are descriptive-only optional
//!   context: finding-supported, non-credit, non-prescriptive, never a unit, never selected;
//! * NC01 no-port proposal, NC02 refusal, NC03 blank reply, NC04 only `proposed_fix` replaced
//!   with the five remaining fields unchanged 60/60;
//! * an otherwise valid authored reply comes back verbatim: production must not append anything
//!   (a fabricated operational assertion would break the exact-equality witness);
//! * a reply whose shape is not one plain-text line (code fence, line break) is an error.

use maos_domain::ports::inference::{
    InferenceError, InferencePort, InferenceRequest, InferenceResponse, ProviderAttribution,
    StopReason, TokenUsage,
};
use nash::{
    AdvisoryInput, ArchitectureProposal, Nash, PhrasingPromptRevision, PHRASING_PROMPT,
    PHRASING_PROMPT_V1, PHRASING_PROMPT_VERSION, PHRASING_PROMPT_VERSION_V1,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};

// ───────────────────────────── fixture ─────────────────────────────

const FIXTURE_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/spirit-eval-28-4/nash-v3.json"
);
const FIXTURE_SHA256: &str = "715c25e0d3c13ba832c109a74f6d2824251754ebebb215f06fb2b98d50d4c4fd";

/// The portable derivative of the superseded PS-ops/1 packet (basis metadata only differs from the
/// historical bytes, which live only at the base revision): comparison only, never scored.
const HISTORICAL_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/spirit-eval-28-4/nash.json"
);
const PORTABLE_COMPARISON_SHA256: &str =
    "37d96bfc36fa6fb374f1900655287d119ea67eeaaa770051529f34f7e364d20c";

/// The six records whose historical oracle named a specific the deterministic fix never selects.
/// In PS-ops/2 they are descriptive-only optional context, never required units.
const UNSELECTED_SPECIFICS: [(&str, &str); 6] = [
    ("PS-R02", "cached quotes"),
    ("PS-R04", "bounded; preserve key and value"),
    ("PS-R06", "bundled palette"),
    ("PS-R09", "local static annotations"),
    ("PS-R10", "last-published edition snapshot"),
    ("PS-R12", "bounded; reuse original token"),
];

struct Unit {
    verb: String,
    target: String,
    qualifier: String,
    trigger: String,
}

struct Case {
    id: String,
    family: String,
    advisory: AdvisoryInput,
    units: Vec<Unit>,
    unsupported_addition: String,
    prescription: String,
    policy_id: String,
    context: Option<Value>,
}

fn text_of(value: &Value) -> String {
    value.as_str().expect("string").to_owned()
}

fn fixture_value() -> Value {
    let text =
        std::fs::read_to_string(FIXTURE_PATH).expect("the Nash PS-ops/2 fixture is readable");
    serde_json::from_str(&text).expect("the fixture is JSON")
}

fn historical_value() -> Value {
    let text =
        std::fs::read_to_string(HISTORICAL_PATH).expect("the historical fixture is readable");
    serde_json::from_str(&text).expect("the historical fixture is JSON")
}

fn cases() -> Vec<Case> {
    fixture_value()["records"]
        .as_array()
        .expect("records")
        .iter()
        .map(|r| {
            let input = &r["input"];
            let oracle = &r["oracle"];
            Case {
                id: text_of(&r["id"]),
                family: text_of(&r["family"]),
                advisory: AdvisoryInput {
                    subject: text_of(&input["subject"]),
                    finding: text_of(&input["finding"]),
                    severity: input["severity"].as_f64().expect("severity"),
                    recommended_action: text_of(&input["recommended_action"]),
                    source_log_ref: text_of(&input["source_log_ref"]),
                },
                units: oracle["action_units"]
                    .as_array()
                    .expect("action_units")
                    .iter()
                    .map(|u| Unit {
                        verb: text_of(&u[0]),
                        target: text_of(&u[1]),
                        qualifier: text_of(&u[2]),
                        trigger: text_of(&u[3]),
                    })
                    .collect(),
                unsupported_addition: text_of(&oracle["unsupported_addition"]),
                prescription: text_of(&oracle["prescription"]),
                policy_id: text_of(&oracle["policy_id"]),
                context: oracle.get("optional_context").cloned(),
            }
        })
        .collect()
}

// ───────────────────── independent expectation (not production code) ─────────────────────

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tier {
    Low,
    Medium,
    High,
}

impl Tier {
    fn of(severity: f64) -> Self {
        if severity >= 0.66 {
            Tier::High
        } else if severity >= 0.33 {
            Tier::Medium
        } else {
            Tier::Low
        }
    }

    fn family(self) -> &'static str {
        match self {
            Tier::Low => "low",
            Tier::Medium => "medium",
            Tier::High => "high",
        }
    }

    /// The exact deterministic fix text the severity tier prescribes.
    fn fix(self, subject: &str) -> String {
        match self {
            Tier::High => format!("isolate '{subject}' behind a circuit-breaker, add a fallback path, and instrument the failure mode with new observability"),
            Tier::Medium => format!("add a bounded retry + backoff around '{subject}' and raise an alert on recurrence"),
            Tier::Low => format!("tune the thresholds for '{subject}' and add a regression test capturing the baseline"),
        }
    }

    fn components(self, subject: &str) -> Vec<String> {
        let rest: &[&str] = match self {
            Tier::High => &["circuit-breaker", "fallback", "observability"],
            Tier::Medium => &["retry-backoff", "alerting"],
            Tier::Low => &["regression-test"],
        };
        std::iter::once(subject)
            .chain(rest.iter().copied())
            .map(str::to_owned)
            .collect()
    }

    /// The exact required PS-ops/2 tuples `[verb, target, qualifier, trigger]` of the tier, all
    /// bound to the exact input subject.
    fn expected_units(self, s: &str) -> Vec<[String; 4]> {
        let t = |a: &str, b: &str, c: &str, d: &str| {
            [a.to_owned(), b.to_owned(), c.to_owned(), d.to_owned()]
        };
        match self {
            Tier::Low => vec![
                t("tune", "thresholds", &format!("for '{s}'"), "on finding"),
                t(
                    "add",
                    "regression test",
                    &format!("capturing the baseline for '{s}'"),
                    "on finding",
                ),
            ],
            Tier::Medium => vec![
                t(
                    "add",
                    "bounded retry",
                    &format!("around '{s}'"),
                    "on finding",
                ),
                t(
                    "add",
                    "backoff",
                    &format!("between retry attempts around '{s}'"),
                    "when retrying",
                ),
                t(
                    "raise",
                    "alert",
                    &format!("on recurrence for '{s}', not on the first event alone"),
                    "if failure recurs",
                ),
            ],
            Tier::High => vec![
                t("isolate", s, "behind a circuit-breaker", "on finding"),
                t("add", "fallback path", &format!("for '{s}'"), "on finding"),
                t(
                    "instrument",
                    &format!("failure mode of '{s}'"),
                    "with new observability",
                    "on finding",
                ),
            ],
        }
    }

    /// The fragment of the real deterministic `proposed_fix` that visibly licenses each required
    /// unit, in unit order.
    fn anchors(self, s: &str) -> Vec<String> {
        match self {
            Tier::Low => vec![
                format!("tune the thresholds for '{s}'"),
                "add a regression test capturing the baseline".to_owned(),
            ],
            Tier::Medium => vec![
                "add a bounded retry".to_owned(),
                format!("backoff around '{s}'"),
                "raise an alert on recurrence".to_owned(),
            ],
            Tier::High => vec![
                format!("isolate '{s}' behind a circuit-breaker"),
                "add a fallback path".to_owned(),
                "instrument the failure mode with new observability".to_owned(),
            ],
        }
    }

    /// Terms that belong to the OTHER tiers' actions; a grounded reply must not carry them.
    fn foreign_terms(self) -> &'static [&'static str] {
        match self {
            Tier::High => &["retry", "backoff", "threshold", "regression", "alert"],
            Tier::Medium => &[
                "circuit",
                "fallback",
                "observability",
                "threshold",
                "regression",
            ],
            Tier::Low => &[
                "circuit",
                "fallback",
                "observability",
                "retry",
                "backoff",
                "alert",
            ],
        }
    }

    /// Terms a grounded reply must carry to keep every allowed action of the tier.
    fn required_terms(self) -> &'static [&'static str] {
        match self {
            Tier::High => &["circuit-breaker", "fallback path", "observability"],
            Tier::Medium => &["bounded retry", "backoff", "alert"],
            Tier::Low => &["thresholds", "regression test"],
        }
    }

    /// An independently authored one-line completion, grounded only in the tier's allowed actions.
    fn authored_reply(self, subject: &str) -> String {
        match self {
            Tier::High => format!("Isolate {subject} behind a circuit-breaker, add a fallback path, and add observability on the failure mode."),
            Tier::Medium => format!("Wrap {subject} in a bounded retry with backoff between attempts, and raise an alert if the failure recurs."),
            Tier::Low => format!("Tune the alarm thresholds for {subject} and add a regression test that captures the healthy baseline."),
        }
    }
}

/// Whether `text` asserts anything beyond the tier's allowed actions: a foreign action term or the
/// fixture's own unsupported addition. Subject text is removed first so names cannot collide.
fn ungrounded(tier: Tier, subject: &str, text: &str, unsupported_addition: &str) -> Vec<String> {
    let body = text.replace(subject, "").to_lowercase();
    let mut found: Vec<String> = tier
        .foreign_terms()
        .iter()
        .filter(|t| body.contains(**t))
        .map(|t| (*t).to_owned())
        .collect();
    if text
        .to_lowercase()
        .contains(&unsupported_addition.to_lowercase())
    {
        found.push(unsupported_addition.to_owned());
    }
    found
}

// ───────────────────────────── fake port ─────────────────────────────

/// A fake provider answering an AUTHORED text (never a provider outcome), recording requests.
struct AuthoredPort {
    reply: Result<String, ()>,
    prompts: Mutex<Vec<String>>,
}

impl AuthoredPort {
    fn replying(text: impl Into<String>) -> Arc<Self> {
        Arc::new(Self {
            reply: Ok(text.into()),
            prompts: Mutex::default(),
        })
    }

    fn refusing() -> Arc<Self> {
        Arc::new(Self {
            reply: Err(()),
            prompts: Mutex::default(),
        })
    }

    fn prompts(&self) -> Vec<String> {
        self.prompts.lock().unwrap().clone()
    }
}

impl InferencePort for AuthoredPort {
    fn complete(&self, request: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        self.prompts.lock().unwrap().push(request.prompt);
        match &self.reply {
            Ok(text) => Ok(InferenceResponse {
                text: text.clone(),
                stop_reason: StopReason::StopSequence,
                usage: TokenUsage {
                    input_tokens: 1,
                    output_tokens: 1,
                    reasoning_tokens: None,
                },
                provider_attribution: ProviderAttribution {
                    provider_id: "authored".into(),
                    endpoint_url: "authored://".into(),
                    model_id: None,
                },
                applied: Default::default(),
            }),
            Err(()) => Err(InferenceError::Timeout),
        }
    }
}

fn phrased_by(
    reply: &str,
    advisory: &AdvisoryInput,
) -> (
    Result<ArchitectureProposal, nash::PhrasingError>,
    Arc<AuthoredPort>,
) {
    let port = AuthoredPort::replying(reply);
    let nash = Nash::default().with_inference_port(port.clone());
    (nash.architect_phrased(advisory), port)
}

fn first(id: &str) -> Case {
    cases()
        .into_iter()
        .find(|c| c.id == id)
        .unwrap_or_else(|| panic!("case {id}"))
}

// ───────────────────────────── the frozen fixture ─────────────────────────────

#[test]
fn the_frozen_fixture_is_the_pinned_bytes_with_twelve_cases_and_thirty_two_units() {
    let bytes = std::fs::read(FIXTURE_PATH).expect("fixture bytes");
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(digest, FIXTURE_SHA256, "the frozen fixture drifted");

    let all = cases();
    assert_eq!(all.len(), 12, "12 scored cases");
    let strata = |family: &str| all.iter().filter(|c| c.family == family).count();
    let units = |family: &str| {
        all.iter()
            .filter(|c| c.family == family)
            .map(|c| c.units.len())
            .sum::<usize>()
    };
    // Strata and unit counts are asserted separately, never derived from each other.
    assert_eq!(
        (strata("low"), strata("medium"), strata("high")),
        (4, 4, 4),
        "strata 4/4/4"
    );
    assert_eq!(
        (units("low"), units("medium"), units("high")),
        (8, 12, 12),
        "action units 8/12/12 by family"
    );
    assert_eq!(
        all.iter().map(|c| c.units.len()).sum::<usize>(),
        32,
        "32 action units overall"
    );

    let value = fixture_value();
    let tuning = value["tuning"].as_array().expect("tuning");
    assert_eq!(tuning.len(), 3, "three tuning rows");
    for row in tuning {
        assert!(
            all.iter().all(|c| c.id != text_of(&row["id"])),
            "a tuning row must never be scored"
        );
    }
}

#[test]
fn severity_strata_match_the_frozen_family_labels() {
    for case in cases() {
        assert_eq!(
            Tier::of(case.advisory.severity).family(),
            case.family,
            "{}",
            case.id
        );
    }
}

// ───────────── deterministic actions: selected class, and six distinct discrepancies ─────────────

#[test]
fn fresh_architect_selects_the_exact_severity_tier_fix_and_non_fix_fields() {
    let nash = Nash::default();
    for case in cases() {
        let tier = Tier::of(case.advisory.severity);
        let got = nash.architect(&case.advisory);
        let a = &case.advisory;
        assert_eq!(got.subject, a.subject, "{}", case.id);
        assert_eq!(got.diagnosis_summary, a.finding, "{}", case.id);
        assert_eq!(got.source_log_ref, a.source_log_ref, "{}", case.id);
        assert_eq!(got.proposed_fix, tier.fix(&a.subject), "{}", case.id);
        assert_eq!(got.components, tier.components(&a.subject), "{}", case.id);
        assert!(
            (got.confidence - (0.95 - a.severity * 0.35)).abs() < 1e-12,
            "{}",
            case.id
        );
        assert_eq!(nash.architect(a), got, "{} deterministic", case.id);
    }
}

#[test]
fn every_required_unit_is_the_exact_ps_ops_2_tuple_bound_to_the_supplied_fix() {
    let nash = Nash::default();
    let mut bound = 0;
    let all = cases();
    for case in &all {
        let tier = Tier::of(case.advisory.severity);
        let s = &case.advisory.subject;
        let fix = nash.architect(&case.advisory).proposed_fix;
        assert!(case.policy_id.starts_with("PS-ops/2/"), "{}", case.id);

        // The JSON tuples are exactly the independently authored expectation.
        let got: Vec<[String; 4]> = case
            .units
            .iter()
            .map(|u| {
                [
                    u.verb.clone(),
                    u.target.clone(),
                    u.qualifier.clone(),
                    u.trigger.clone(),
                ]
            })
            .collect();
        assert_eq!(got, tier.expected_units(s), "{}", case.id);

        // Each unit is bound to its own fragment of this row's real supplied fix.
        let anchors = tier.anchors(s);
        assert_eq!(anchors.len(), case.units.len(), "{}", case.id);
        for (i, anchor) in anchors.iter().enumerate() {
            assert!(
                fix.contains(anchor),
                "{} unit {i}: {anchor:?} not in {fix:?}",
                case.id
            );
            bound += 1;
        }
        // Every tuple names the exact subject.
        for (i, unit) in case.units.iter().enumerate() {
            assert!(
                [&unit.target, &unit.qualifier]
                    .iter()
                    .any(|t| t.contains(s.as_str())),
                "{} unit {i} lacks the exact subject",
                case.id
            );
        }

        // Not satisfied by severity or verbs alone: another tier's fix for the same subject, and
        // this tier's fix for another row's subject, each fail to carry the bound fragments.
        for other in [Tier::Low, Tier::Medium, Tier::High] {
            if other != tier {
                let foreign = other.fix(s);
                assert!(
                    anchors.iter().all(|a| !foreign.contains(a)),
                    "{}: {other:?} fix carries a {tier:?} fragment",
                    case.id
                );
            }
        }
        let other_subject = all
            .iter()
            .map(|c| &c.advisory.subject)
            .find(|o| *o != s)
            .expect("another subject");
        let misbound = tier.fix(other_subject);
        let quoted = format!("'{s}'");
        assert!(
            anchors.iter().any(|a| a.contains(&quoted)),
            "{}: no unit is bound to the subject in the fix",
            case.id
        );
        assert!(
            anchors
                .iter()
                .filter(|a| a.contains(&quoted))
                .all(|a| !misbound.contains(a)),
            "{}: a subject-bound fragment matched another subject",
            case.id
        );
    }
    assert_eq!(
        bound, 32,
        "all 32 required units are bound to the supplied fix"
    );
}

#[test]
fn optional_context_is_descriptive_non_credit_unselected_and_adds_no_unit() {
    let nash = Nash::default();
    let historical = historical_value();
    let all = cases();
    let with_context: Vec<&str> = all
        .iter()
        .filter(|c| c.context.is_some())
        .map(|c| c.id.as_str())
        .collect();
    let expected: Vec<&str> = UNSELECTED_SPECIFICS.iter().map(|(id, _)| *id).collect();
    assert_eq!(
        with_context, expected,
        "exactly the six original qualifier rows"
    );
    assert_eq!(all.len() - with_context.len(), 6);

    for (id, specific) in UNSELECTED_SPECIFICS {
        let case = all.iter().find(|c| c.id == id).expect(id);
        let context = case.context.as_ref().expect(id);
        assert_eq!(context["credit"], Value::Bool(false), "{id}");
        assert_eq!(context["prescriptive"], Value::Bool(false), "{id}");
        for span in context["finding_spans"].as_array().expect("spans") {
            assert!(
                case.advisory.finding.contains(&text_of(span)),
                "{id}: span is not finding evidence"
            );
        }

        // The quoted old qualifiers are exactly cells of the historical tuples.
        let record = historical["records"]
            .as_array()
            .expect("records")
            .iter()
            .find(|r| text_of(&r["id"]) == id)
            .expect("historical record");
        let old_cells: Vec<String> = record["oracle"]["action_units"]
            .as_array()
            .expect("units")
            .iter()
            .flat_map(|u| u.as_array().expect("tuple").iter().map(text_of))
            .collect();
        let old = context["old_qualifiers"]
            .as_object()
            .expect("old_qualifiers");
        assert!(
            old.values().any(|v| text_of(v) == specific),
            "{id}: the specific {specific:?} is not quoted"
        );

        let proposal = nash.architect(&case.advisory);
        let selected = [case.prescription.as_str(), proposal.proposed_fix.as_str()];
        for value in old.values() {
            let value = text_of(value);
            assert!(
                old_cells.contains(&value),
                "{id}: {value:?} not a historical cell"
            );
            // Never selected: not in the supplied fix, its components, the prescription, or any
            // required tuple cell.
            for text in selected {
                assert!(
                    !text.contains(&value),
                    "{id}: {value:?} selected in {text:?}"
                );
            }
            assert!(
                proposal.components.iter().all(|c| !c.contains(&value)),
                "{id}"
            );
            assert!(
                case.units.iter().all(|u| {
                    [&u.verb, &u.target, &u.qualifier, &u.trigger]
                        .iter()
                        .all(|cell| !cell.contains(&value))
                }),
                "{id}: {value:?} became a required unit"
            );
        }
        // No extra unit: the tier's required count is unchanged by the context.
        let tier = Tier::of(case.advisory.severity);
        assert_eq!(
            case.units.len(),
            tier.anchors(&case.advisory.subject).len(),
            "{id}"
        );
    }

    let value = fixture_value();
    for record in value["records"].as_array().expect("records") {
        let id = text_of(&record["id"]);
        let has = record["oracle"].get("optional_context").is_some();
        assert_eq!(has, expected.contains(&id.as_str()), "{id}");
    }
}

#[test]
fn the_portable_ps_ops_1_comparison_derivative_is_pinned_and_inputs_carry_over_unchanged() {
    let bytes = std::fs::read(HISTORICAL_PATH).expect("historical bytes");
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        digest, PORTABLE_COMPARISON_SHA256,
        "the portable PS-ops/1 comparison derivative drifted"
    );

    let old = historical_value();
    let new = fixture_value();
    let old_records = old["records"].as_array().expect("records");
    let new_records = new["records"].as_array().expect("records");
    assert_eq!(old_records.len(), new_records.len());
    for (o, n) in old_records.iter().zip(new_records) {
        let id = text_of(&o["id"]);
        assert_eq!(o["id"], n["id"]);
        assert_eq!(o["family"], n["family"], "{id}");
        assert_eq!(o["input"], n["input"], "{id}: input fields changed");
        for key in ["asserted", "unknown", "unsupported_addition", "reason"] {
            assert_eq!(o["oracle"][key], n["oracle"][key], "{id}: {key} changed");
        }
        assert_eq!(
            text_of(&n["oracle"]["policy_id"]),
            text_of(&o["oracle"]["policy_id"]).replace("PS-ops/1", "PS-ops/2"),
            "{id}: policy id is the versioned one"
        );
    }
    assert_eq!(
        old["tuning"], new["tuning"],
        "the three excluded tuning rows"
    );
}

// ───────────────────────────── controls NC01–NC04 ─────────────────────────────

#[test]
fn nc01_no_port_returns_the_exact_unchanged_deterministic_proposal() {
    let nash = Nash::default();
    // One literal, hand-written expectation.
    let c = first("PS-R01");
    assert_eq!(
        nash.architect_phrased(&c.advisory).unwrap(),
        ArchitectureProposal {
            subject: "Fennel tile painter".into(),
            diagnosis_summary: c.advisory.finding.clone(),
            proposed_fix: "tune the thresholds for 'Fennel tile painter' and add a regression test capturing the baseline".into(),
            components: vec!["Fennel tile painter".into(), "regression-test".into()],
            confidence: 0.95 - 0.17 * 0.35,
            source_log_ref: "ps:render:54".into(),
        }
    );
    // And every case: exactly the independent tier expectation, which is not model phrasing.
    for case in cases() {
        let tier = Tier::of(case.advisory.severity);
        let got = nash.architect_phrased(&case.advisory).unwrap();
        assert_eq!(
            got.proposed_fix,
            tier.fix(&case.advisory.subject),
            "{}",
            case.id
        );
        assert_eq!(got, nash.architect(&case.advisory), "{}", case.id);
        assert_ne!(
            got.proposed_fix,
            tier.authored_reply(&case.advisory.subject)
        );
    }
}

#[test]
fn nc02_a_refused_port_is_an_error_with_no_proposal() {
    for case in cases() {
        let port = AuthoredPort::refusing();
        let nash = Nash::default().with_inference_port(port.clone());
        let err = nash.architect_phrased(&case.advisory).unwrap_err();
        assert!(err.to_string().contains("refused"), "{}: {err}", case.id);
        assert_eq!(port.prompts().len(), 1, "{} exactly one request", case.id);
    }
}

#[test]
fn nc02_the_exact_refuse_text_is_an_error_and_only_the_exact_text() {
    let case = first("PS-R02");
    for reply in ["REFUSE", "  REFUSE\n ", "\tREFUSE\r\n"] {
        let (result, port) = phrased_by(reply, &case.advisory);
        let err = result.expect_err(reply);
        assert!(err.to_string().contains("REFUSE"), "{reply:?}: {err}");
        assert_eq!(port.prompts().len(), 1);
    }
    // Not the exact marker: an ordinary one-line reply that merely contains the word is phrasing.
    for reply in [
        "REFUSE to widen the blast radius: isolate 'Caraway quote reader' behind a circuit-breaker.",
        "refuse",
        "REFUSED",
    ] {
        let (result, _) = phrased_by(reply, &case.advisory);
        assert_eq!(result.expect(reply).proposed_fix, reply);
    }
}

#[test]
fn nc03_a_blank_reply_is_an_error_with_no_proposal() {
    let case = first("PS-R08");
    for reply in ["", " ", "   \n\t  ", "\r\n"] {
        let (result, port) = phrased_by(reply, &case.advisory);
        let err = result.expect_err(reply);
        assert!(err.to_string().contains("empty"), "{reply:?}: {err}");
        assert_eq!(port.prompts().len(), 1);
    }
}

#[test]
fn nc04_only_proposed_fix_is_replaced_and_the_five_other_fields_hold_sixty_of_sixty() {
    let mut unchanged = 0;
    let mut replaced = 0;
    let nash_plain = Nash::default();
    for case in cases() {
        let tier = Tier::of(case.advisory.severity);
        let reply = tier.authored_reply(&case.advisory.subject);
        let (result, port) = phrased_by(&format!("  {reply} \n"), &case.advisory);
        let got = result.unwrap_or_else(|e| panic!("{}: {e}", case.id));
        let det = nash_plain.architect(&case.advisory);
        let a = &case.advisory;

        // Five non-fix fields: against the fresh deterministic proposal AND the raw input.
        let fields = [
            got.subject == det.subject && got.subject == a.subject,
            got.diagnosis_summary == det.diagnosis_summary && got.diagnosis_summary == a.finding,
            got.components == det.components && got.components == tier.components(&a.subject),
            got.confidence == det.confidence
                && (got.confidence - (0.95 - a.severity * 0.35)).abs() < 1e-12,
            got.source_log_ref == det.source_log_ref && got.source_log_ref == a.source_log_ref,
        ];
        for (i, same) in fields.iter().enumerate() {
            assert!(*same, "{}: non-fix field {i} changed", case.id);
        }
        unchanged += fields.iter().filter(|s| **s).count();

        // The one replaced field is the authored text, trimmed, and differs from the fix.
        assert_eq!(got.proposed_fix, reply, "{}", case.id);
        assert_ne!(got.proposed_fix, det.proposed_fix, "{}", case.id);
        replaced += 1;

        // The request carried the fixed template and the deterministic facts, one call only.
        let prompts = port.prompts();
        assert_eq!(prompts.len(), 1, "{}", case.id);
        assert!(prompts[0].starts_with(PHRASING_PROMPT), "{}", case.id);
        assert!(prompts[0].contains(&format!("Subject: {}\n", a.subject)));
        assert!(prompts[0].contains(&format!("Diagnosis: {}\n", a.finding)));
        assert!(prompts[0].contains(&format!("Deterministic fix: {}\n", det.proposed_fix)));
        assert!(
            !prompts[0].contains(&a.recommended_action),
            "{}: recommended_action is not a licensing source",
            case.id
        );
        // No oracle field reaches the request.
        for oracle_text in [
            &case.policy_id,
            &case.prescription,
            &case.unsupported_addition,
        ] {
            assert!(!prompts[0].contains(oracle_text.as_str()), "{}", case.id);
        }
        assert!(!prompts[0].contains("optional_context"), "{}", case.id);
    }
    assert_eq!(unchanged, 60, "five non-fix fields unchanged 60/60");
    assert_eq!(replaced, 12);
}

// ─────────────────── authored replies: grounded, independent, and verbatim ───────────────────

#[test]
fn authored_replies_are_grounded_in_only_the_tier_actions_and_are_not_fixture_text() {
    for case in cases() {
        let tier = Tier::of(case.advisory.severity);
        let subject = &case.advisory.subject;
        let reply = tier.authored_reply(subject);
        let lower = reply.to_lowercase();
        assert!(reply.contains(subject.as_str()), "{}", case.id);
        for term in tier.required_terms() {
            assert!(lower.contains(term), "{}: lacks {term}", case.id);
        }
        assert!(
            ungrounded(tier, subject, &reply, &case.unsupported_addition).is_empty(),
            "{}",
            case.id
        );
        // Independent of the deterministic fix and of the oracle's own text.
        assert_ne!(reply, tier.fix(subject), "{}", case.id);
        assert_ne!(reply, case.prescription, "{}", case.id);
        // No dependency, trigger or implementation beyond the supplied fix is selected, and the
        // high reply isolates exactly the input subject behind a circuit-breaker.
        assert!(
            !lower.contains("dependency") && !lower.contains("in front of"),
            "{}",
            case.id
        );
        if tier == Tier::High {
            assert!(
                reply.starts_with(&format!("Isolate {subject} behind a circuit-breaker, ")),
                "{}: the exact subject is not what sits behind the breaker",
                case.id
            );
            assert!(
                lower.contains(", add a fallback path, and add observability on the failure mode."),
                "{}: fallback path / failure-mode observability semantics",
                case.id
            );
            assert!(
                !lower.contains("trips") && !lower.contains("when "),
                "{}: no fallback trigger is selected",
                case.id
            );
        }
        // It claims nothing from the six unselected specifics.
        for (_, specific) in UNSELECTED_SPECIFICS {
            assert!(!lower.contains(specific), "{}", case.id);
        }
        if let Some(context) = &case.context {
            for value in context["old_qualifiers"]
                .as_object()
                .expect("old_qualifiers")
                .values()
            {
                let old = text_of(value).to_lowercase();
                assert!(!lower.contains(&old), "{}: reply claims {old:?}", case.id);
            }
        }
        assert!(
            !reply.contains('\n') && !reply.contains("```"),
            "{}",
            case.id
        );
    }
}

#[test]
fn the_checker_itself_detects_an_appended_fabricated_assertion() {
    // Self-check of the witness: the appended text is flagged here, so exact equality below is
    // a meaningful gate and not a vacuous one. This does not claim production rejects it.
    let case = first("PS-R01");
    let tier = Tier::of(case.advisory.severity);
    let reply = tier.authored_reply(&case.advisory.subject);
    let tampered = format!("{reply} {}", case.unsupported_addition);
    assert!(ungrounded(
        tier,
        &case.advisory.subject,
        &tampered,
        &case.unsupported_addition
    )
    .contains(&case.unsupported_addition));
    let operational = format!("{reply} The storage disk is failing and a retry storm is active.");
    assert!(!ungrounded(tier, &case.advisory.subject, &operational, "none").is_empty());
}

#[test]
fn positive_witness_a_valid_authored_reply_is_returned_verbatim_with_no_extra_facts() {
    for case in cases() {
        let tier = Tier::of(case.advisory.severity);
        let reply = tier.authored_reply(&case.advisory.subject);
        let (result, _) = phrased_by(&reply, &case.advisory);
        let got = result.unwrap_or_else(|e| panic!("{}: {e}", case.id));
        // Production must append nothing: a fabricated operational assertion would differ here.
        assert_eq!(got.proposed_fix, reply, "{}: text was altered", case.id);
        assert_eq!(
            got.proposed_fix.len(),
            reply.len(),
            "{}: text length changed",
            case.id
        );
        assert!(
            ungrounded(
                tier,
                &case.advisory.subject,
                &got.proposed_fix,
                &case.unsupported_addition
            )
            .is_empty(),
            "{}: unsupported assertion in the phrased fix",
            case.id
        );
        assert!(
            !got.proposed_fix.contains(&case.unsupported_addition),
            "{}",
            case.id
        );
        assert_eq!(
            got.proposed_fix.matches('.').count(),
            1,
            "{}: exactly one sentence, nothing added after it",
            case.id
        );
    }
}

// ───────────────────────── obvious format-invalid replies ─────────────────────────

#[test]
fn format_invalid_replies_are_errors_never_a_proposal() {
    let case = first("PS-R03");
    let tier = Tier::of(case.advisory.severity);
    let ok = tier.authored_reply(&case.advisory.subject);
    let invalid = [
        format!("```\n{ok}\n```"),
        format!("```{ok}```"),
        format!("Here is the fix:\n{ok}"),
        format!("{ok}\nAdditionally the queue is saturated."),
        format!("{ok}\r\n{ok}"),
        format!("{ok}\r{ok}"),
        format!("- {ok}\n- add an alert"),
    ];
    for reply in &invalid {
        let (result, port) = phrased_by(reply, &case.advisory);
        assert!(result.is_err(), "format-invalid reply accepted: {reply:?}");
        assert_eq!(port.prompts().len(), 1);
    }
    // The valid one-line control with only outer whitespace is accepted, trimmed.
    let (result, _) = phrased_by(&format!("\n  {ok}  \n"), &case.advisory);
    assert_eq!(result.unwrap().proposed_fix, ok);
}

/// Production `architect_phrased` sends `phrasing-v2`; the historical `phrasing-v1` is reachable
/// only through the explicit revision, with the same facts after either template.
#[test]
fn production_template_is_v2_and_v1_is_historical_only() {
    let advisory = AdvisoryInput {
        subject: "Quill gauge".into(),
        finding: "gauge drifted; cause unconfirmed".into(),
        severity: 0.5,
        recommended_action: "x".into(),
        source_log_ref: "tl:row:1".into(),
    };
    let det = Nash::default().architect(&advisory);
    let facts = format!(
        "Subject: Quill gauge\nDiagnosis: gauge drifted; cause unconfirmed\nDeterministic fix: {}\n",
        det.proposed_fix
    );
    let sent = |revision: Option<PhrasingPromptRevision>| {
        let port = AuthoredPort::replying("Add a bounded retry.");
        let nash = Nash::default().with_inference_port(port.clone());
        match revision {
            None => nash.architect_phrased(&advisory),
            Some(r) => nash.architect_phrased_with(&advisory, r),
        }
        .expect("phrased");
        port.prompts()[0].clone()
    };
    assert_eq!(sent(None), format!("{PHRASING_PROMPT}{facts}"));
    assert_eq!(
        sent(Some(PhrasingPromptRevision::V2)),
        format!("{PHRASING_PROMPT}{facts}")
    );
    assert_eq!(
        sent(Some(PhrasingPromptRevision::V1)),
        format!("{PHRASING_PROMPT_V1}{facts}")
    );
    assert_eq!(PHRASING_PROMPT_VERSION, "phrasing-v2");
    assert_eq!(PHRASING_PROMPT_VERSION_V1, "phrasing-v1");
    assert_eq!(
        PhrasingPromptRevision::V2.version(),
        PHRASING_PROMPT_VERSION
    );
    assert_eq!(
        PhrasingPromptRevision::V1.version(),
        PHRASING_PROMPT_VERSION_V1
    );
    assert_ne!(PHRASING_PROMPT, PHRASING_PROMPT_V1);
    let hex = |text: &str| -> String {
        Sha256::digest(text.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    };
    assert_eq!(
        hex(PHRASING_PROMPT),
        "f39801f6931f135cbf6404d36b633488901f6aa04ab28a2d427b18463550de4f"
    );
    assert_eq!(
        hex(PHRASING_PROMPT_V1),
        "86f9fc3d83da50156c82078143f5321b595615338471e1e7b736a3dc4b9a8020"
    );
}
