//! Story 28-4 — Mira signal-extraction baseline, against the frozen source fixture
//! `tests/fixtures/spirit-eval-28-4/mira.json` (read only, never edited, never used to tune the
//! prompt).
//!
//! Every model reply in this file is an **authored completion**: a six-key JSON text built here
//! from the fixture's source facts and handed to a fake `InferencePort`. It is NOT a provider
//! outcome, and nothing here measures a real model. What is proven is the typed
//! `mira::extract_signal` contract around such a reply:
//!
//! * the 12 answerable records (4 rise, 4 fall, 4 flat) equal their source facts and their
//!   witnesses are literal spans of the input note;
//! * prose input costs exactly one completion request; direct typed JSON costs zero;
//! * both routes lead to the same real (unchanged, deterministic) diagnosis;
//! * the two refusals keep their reasons apart (`missing` baseline, `conflict` observed);
//! * unusable or malformed replies never become a signal, and an abstention never reaches
//!   diagnosis, memory, the scalar or the advisory route.

use maos_domain::halt::HaltReceipt;
use maos_domain::ports::epistemic_scalar::ScalarPortError;
use maos_domain::ports::inference::{
    InferenceError, InferencePort, InferenceRequest, InferenceResponse, ProviderAttribution,
    StopReason, TokenUsage,
};
use maos_domain::ports::EpistemicScalarPort;
use mira::{
    extract_signal, AbstentionReason, AdvisoryRoute, AnomalySignal, DiagnosisMemory,
    DiagnosticAdvisory, Extraction, Mira, SignalField, TaskError, SIGNAL_PROMPT,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

// ───────────────────────────── fixture ─────────────────────────────

fn fixture() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/spirit-eval-28-4/mira.json"
    );
    let text = std::fs::read_to_string(path).expect("the frozen Mira source fixture is readable");
    serde_json::from_str(&text).expect("the fixture is JSON")
}

/// One answerable record, with the expectation derived from `source_facts` (not from the
/// oracle's own `signal`, which is checked against it separately).
struct Answerable {
    id: String,
    family: String,
    input: String,
    expected: AnomalySignal,
}

fn reading(record: &Value, role: &str) -> f64 {
    record["source_facts"]["readings"]
        .as_array()
        .expect("readings")
        .iter()
        .find(|r| r["role"] == role)
        .unwrap_or_else(|| panic!("{} has a {role} reading", record["id"]))["value"]
        .as_f64()
        .expect("numeric reading")
}

fn text_of(value: &Value) -> String {
    value.as_str().expect("string").to_owned()
}

fn answerable() -> Vec<Answerable> {
    fixture()["records"]
        .as_array()
        .expect("records")
        .iter()
        .filter(|r| r["oracle"]["decision"] == "extract")
        .map(|r| Answerable {
            id: text_of(&r["id"]),
            family: text_of(&r["family"]),
            input: text_of(&r["input"]),
            expected: AnomalySignal {
                subject: text_of(&r["source_facts"]["subject"]),
                metric: text_of(&r["source_facts"]["metric"]),
                observed: reading(r, "observed"),
                baseline: reading(r, "baseline"),
                detail: text_of(&r["source_facts"]["detail"]),
                source_log_ref: text_of(&r["source_facts"]["source_log_ref"]),
            },
        })
        .collect()
}

fn refusal(id: &str) -> Value {
    fixture()["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap_or_else(|| panic!("record {id}"))
        .clone()
}

/// The exact six-key authored completion for an expected signal.
fn six_keys(signal: &AnomalySignal) -> Value {
    json!({
        "subject": signal.subject,
        "metric": signal.metric,
        "observed": signal.observed,
        "baseline": signal.baseline,
        "detail": signal.detail,
        "source_log_ref": signal.source_log_ref,
    })
}

fn authored(signal: &AnomalySignal) -> String {
    six_keys(signal).to_string()
}

// ───────────────────────────── fake ports ─────────────────────────────

/// A fake provider answering an AUTHORED text (never a provider outcome), counting requests.
struct AuthoredPort {
    reply: Result<String, String>,
    prompts: Mutex<Vec<String>>,
}

impl AuthoredPort {
    fn replying(text: impl Into<String>) -> Self {
        Self {
            reply: Ok(text.into()),
            prompts: Mutex::default(),
        }
    }

    fn refusing() -> Self {
        Self {
            reply: Err("authored transport refusal".into()),
            prompts: Mutex::default(),
        }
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
                },
                provider_attribution: ProviderAttribution {
                    provider_id: "authored-fixture-not-a-provider-outcome".into(),
                    endpoint_url: "fake://authored".into(),
                    model_id: None,
                },
            }),
            Err(message) => Err(InferenceError::ProviderTransport(message.clone())),
        }
    }
}

/// A provider whose answer is cut off at the output cap before any text.
struct CutOffPort;

impl InferencePort for CutOffPort {
    fn complete(&self, _request: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        Ok(InferenceResponse {
            text: String::new(),
            stop_reason: StopReason::MaxTokens,
            usage: TokenUsage {
                input_tokens: 5,
                output_tokens: 8,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "authored-fixture-not-a-provider-outcome".into(),
                endpoint_url: "fake://authored".into(),
                model_id: None,
            },
        })
    }
}

#[derive(Default)]
struct CountingMemory {
    records: Mutex<HashMap<String, String>>,
    reads: Mutex<u32>,
    writes: Mutex<u32>,
}

impl DiagnosisMemory for CountingMemory {
    fn read(&self, key: &str) -> Result<Option<String>, String> {
        *self.reads.lock().unwrap() += 1;
        Ok(self.records.lock().unwrap().get(key).cloned())
    }

    fn write(&self, key: &str, markdown: &str) -> Result<(), String> {
        *self.writes.lock().unwrap() += 1;
        self.records
            .lock()
            .unwrap()
            .insert(key.to_owned(), markdown.to_owned());
        Ok(())
    }
}

#[derive(Default)]
struct CountingRoute {
    delivered: Mutex<u32>,
}

impl AdvisoryRoute for CountingRoute {
    fn deliver(&self, _advisory: &DiagnosticAdvisory) -> Result<(), String> {
        *self.delivered.lock().unwrap() += 1;
        Ok(())
    }
}

#[derive(Default)]
struct CountingScalar {
    writes: Mutex<u32>,
}

impl EpistemicScalarPort for CountingScalar {
    fn write_scalar(
        &self,
        _spirit_pid: u32,
        _spirit_id: &str,
        _tag: &str,
        _value: f64,
        _derived_from: &str,
    ) -> Result<Option<HaltReceipt>, ScalarPortError> {
        *self.writes.lock().unwrap() += 1;
        Ok(None)
    }
}

/// Run one extraction over `reply` and return the result plus the prompts the port saw.
fn extract_via(input: &str, reply: &str) -> (Result<Extraction, TaskError>, Vec<String>) {
    let port = AuthoredPort::replying(reply);
    let result = extract_signal(input, Some(&port));
    (result, port.prompts())
}

fn expect_signal(result: Result<Extraction, TaskError>, what: &str) -> AnomalySignal {
    match result {
        Ok(Extraction::Signal(signal)) => signal,
        Ok(Extraction::Abstain { reason, field }) => {
            panic!("{what}: expected a signal, got abstain {reason:?}/{field:?}")
        }
        Err(error) => panic!("{what}: expected a signal, got error {error}"),
    }
}

fn not_a_signal(result: &Result<Extraction, TaskError>) -> bool {
    !matches!(result, Ok(Extraction::Signal(_)))
}

// ───────────────────────────── source evidence ─────────────────────────────

/// The decimal text a reading takes in prose (`7` not `7.0`).
fn number_text(value: f64) -> String {
    format!("{value}")
}

#[test]
fn the_fixture_holds_twelve_answerable_fields_checked_against_their_source() {
    let records = answerable();
    assert_eq!(records.len(), 12, "12 answerable records");
    for family in ["rise", "fall", "flat"] {
        assert_eq!(
            records.iter().filter(|r| r.family == family).count(),
            4,
            "four {family} records"
        );
    }
    for record in fixture()["records"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["oracle"]["decision"] == "extract")
    {
        let id = text_of(&record["id"]);
        let input = text_of(&record["input"]);
        let facts = &record["source_facts"];
        let oracle = &record["oracle"]["signal"];
        let witness = &record["oracle"]["witness"];
        // The oracle signal is the source facts, field by field.
        for key in ["subject", "metric", "detail", "source_log_ref"] {
            assert_eq!(oracle[key], facts[key], "{id}: oracle {key} equals source");
        }
        assert_eq!(
            oracle["baseline"].as_f64(),
            Some(reading(record, "baseline"))
        );
        assert_eq!(
            oracle["observed"].as_f64(),
            Some(reading(record, "observed"))
        );
        // Each of the six witnesses is a literal span of the note.
        for key in [
            "subject",
            "metric",
            "baseline",
            "observed",
            "detail",
            "source_log_ref",
        ] {
            let span = witness[key]
                .as_str()
                .unwrap_or_else(|| panic!("{id}: {key} witness"));
            assert!(
                input.contains(span),
                "{id}: {key} witness {span:?} is in the input"
            );
        }
        // The role-qualified numeric witnesses carry the source value.
        for role in ["baseline", "observed"] {
            let value = number_text(reading(record, role));
            assert!(
                witness[role].as_str().unwrap().contains(&value),
                "{id}: {role} witness carries {value}"
            );
        }
        // The family is the direction of the source readings.
        let (baseline, observed) = (reading(record, "baseline"), reading(record, "observed"));
        match record["family"].as_str().unwrap() {
            "rise" => assert!(observed > baseline, "{id} rises"),
            "fall" => assert!(observed < baseline, "{id} falls"),
            "flat" => assert_eq!(observed, baseline, "{id} is flat"),
            other => panic!("{id}: unexpected family {other}"),
        }
    }
}

#[test]
fn the_two_refusals_are_separate_exact_reasons_in_the_source() {
    let sieve = refusal("thistle-quay/sieve");
    assert!(
        sieve["source_facts"]["baseline"].is_null(),
        "the baseline is absent"
    );
    let note = text_of(&sieve["input"]);
    assert!(note.contains(sieve["oracle"]["witness"].as_str().unwrap()));

    let ferry = refusal("thistle-quay/ferry");
    assert!(
        ferry["source_facts"]["precedence"].is_null(),
        "no precedence"
    );
    let reports = ferry["source_facts"]["observed_reports"]
        .as_array()
        .unwrap();
    assert_eq!(reports.len(), 2);
    assert_ne!(
        reports[0]["value"], reports[1]["value"],
        "the readings conflict"
    );
    let note = text_of(&ferry["input"]);
    for span in ferry["oracle"]["incompatible_facts"].as_array().unwrap() {
        assert!(note.contains(span.as_str().unwrap()));
    }
}

// ───────────────────────────── prose: one request ─────────────────────────────

#[test]
fn prose_notes_request_exactly_one_completion_and_equal_their_source() {
    for record in answerable() {
        let (result, prompts) = extract_via(&record.input, &authored(&record.expected));
        assert_eq!(
            prompts.len(),
            1,
            "{}: exactly one completion request",
            record.id
        );
        assert_eq!(
            prompts[0],
            format!("{SIGNAL_PROMPT}{}", record.input),
            "{}: the request is the versioned prompt plus the note",
            record.id
        );
        let signal = expect_signal(result, &record.id);
        // Source-derived equality: any drift in a numeric (or text) field fails here, even
        // when the raw reply is still valid JSON.
        assert_eq!(
            signal.baseline, record.expected.baseline,
            "{}: baseline",
            record.id
        );
        assert_eq!(
            signal.observed, record.expected.observed,
            "{}: observed",
            record.id
        );
        assert_eq!(
            signal, record.expected,
            "{}: the signal equals the source",
            record.id
        );
    }
}

#[test]
fn a_numeric_drift_in_a_valid_reply_is_visible_against_the_source() {
    let record = answerable().remove(0);
    for (label, drifted) in [
        (
            "observed",
            AnomalySignal {
                observed: record.expected.observed + 1.0,
                ..record.expected.clone()
            },
        ),
        (
            "baseline",
            AnomalySignal {
                baseline: record.expected.baseline + 1.0,
                ..record.expected.clone()
            },
        ),
    ] {
        let reply = authored(&drifted);
        assert!(
            serde_json::from_str::<Value>(&reply).is_ok(),
            "the reply is valid JSON"
        );
        let (result, _) = extract_via(&record.input, &reply);
        let signal = expect_signal(result, label);
        assert_ne!(
            signal, record.expected,
            "a drifted {label} must not equal the source"
        );
    }
}

// ───────────────────────────── direct JSON: zero requests ─────────────────────────────

#[test]
fn direct_typed_json_calls_no_model_and_gives_the_same_diagnosis() {
    let mira = Mira::default();
    for record in answerable() {
        // Prose route: one authored completion.
        let prose_port = AuthoredPort::replying(authored(&record.expected));
        let from_prose =
            expect_signal(extract_signal(&record.input, Some(&prose_port)), &record.id);
        assert_eq!(prose_port.prompts().len(), 1);

        // Direct route: the typed JSON itself; the port would refuse if it were ever asked.
        let direct_port = AuthoredPort::refusing();
        let direct_text = authored(&record.expected);
        let from_direct =
            expect_signal(extract_signal(&direct_text, Some(&direct_port)), &record.id);
        assert!(
            direct_port.prompts().is_empty(),
            "{}: zero model calls",
            record.id
        );
        assert_eq!(from_direct, record.expected);
        assert_eq!(from_direct, from_prose);

        // Same real (deterministic, unchanged) diagnosis from both routes.
        let a = mira.diagnose(&from_prose);
        let b = mira.diagnose(&from_direct);
        assert_eq!(a.subject, b.subject);
        assert_eq!(a.finding, b.finding);
        assert_eq!(a.severity, b.severity);
        assert_eq!(a.confidence, b.confidence);
        assert_eq!(a.requires_halt, b.requires_halt);
        assert_eq!(a.source_log_ref, b.source_log_ref);
    }
}

#[test]
fn direct_json_without_a_port_needs_none_and_accepts_omitted_optional_fields() {
    let record = answerable().remove(0);
    let signal = expect_signal(extract_signal(&authored(&record.expected), None), "no port");
    assert_eq!(signal, record.expected);

    let minimal = json!({
        "subject": record.expected.subject,
        "metric": record.expected.metric,
        "observed": record.expected.observed,
        "baseline": record.expected.baseline,
    })
    .to_string();
    let port = AuthoredPort::refusing();
    let signal = expect_signal(extract_signal(&minimal, Some(&port)), "omitted optionals");
    assert!(
        port.prompts().is_empty(),
        "typed JSON with omitted optional fields: zero calls"
    );
    assert_eq!(signal.detail, "");
    assert_eq!(signal.source_log_ref, "");
    assert_eq!(signal.observed, record.expected.observed);
    assert_eq!(signal.baseline, record.expected.baseline);
}

#[test]
fn handle_task_answers_prose_and_direct_json_identically() {
    let record = answerable().remove(0);
    let mira = Mira::default();

    let prose_port = AuthoredPort::replying(authored(&record.expected));
    let prose = mira
        .handle_task(
            &record.input,
            Some(&prose_port),
            &CountingMemory::default(),
            None,
        )
        .expect("a prose note is answered");
    assert_eq!(prose_port.prompts().len(), 1);

    let direct_port = AuthoredPort::refusing();
    let direct = mira
        .handle_task(
            &authored(&record.expected),
            Some(&direct_port),
            &CountingMemory::default(),
            None,
        )
        .expect("direct JSON is answered");
    assert!(direct_port.prompts().is_empty());
    assert_eq!(prose, direct, "the same real diagnosis either way");
}

// ───────────────────────────── absent / refusing port ─────────────────────────────

#[test]
fn prose_without_a_port_is_an_error_not_a_signal() {
    let record = answerable().remove(0);
    assert!(extract_signal(&record.input, None).is_err());
}

#[test]
fn a_refusing_port_is_an_error_after_one_request() {
    let record = answerable().remove(0);
    let port = AuthoredPort::refusing();
    let result = extract_signal(&record.input, Some(&port));
    assert!(result.is_err(), "a refused completion is an error");
    assert_eq!(port.prompts().len(), 1);
}

// ───────────────────────────── refusals ─────────────────────────────

fn abstain_reply(reason: &str, field: &str) -> String {
    json!({"abstain": {"reason": reason, "field": field}}).to_string()
}

#[test]
fn a_missing_baseline_and_a_conflicting_observed_stay_two_exact_reasons() {
    let sieve = text_of(&refusal("thistle-quay/sieve")["input"]);
    let (result, prompts) = extract_via(&sieve, &abstain_reply("missing", "baseline"));
    assert_eq!(prompts.len(), 1, "one request for the prose note");
    match result {
        Ok(Extraction::Abstain { reason, field }) => {
            assert!(matches!(reason, AbstentionReason::Missing));
            assert!(matches!(field, SignalField::Baseline));
        }
        other => panic!("expected a missing/baseline abstention, got {other:?}"),
    }

    let ferry = text_of(&refusal("thistle-quay/ferry")["input"]);
    let (result, prompts) = extract_via(&ferry, &abstain_reply("conflict", "observed"));
    assert_eq!(prompts.len(), 1);
    match result {
        Ok(Extraction::Abstain { reason, field }) => {
            assert!(matches!(reason, AbstentionReason::Conflict));
            assert!(matches!(field, SignalField::Observed));
        }
        other => panic!("expected a conflict/observed abstention, got {other:?}"),
    }
}

#[test]
fn abstention_enums_serialize_snake_case() {
    assert_eq!(
        serde_json::to_string(&AbstentionReason::Missing).unwrap(),
        "\"missing\""
    );
    assert_eq!(
        serde_json::to_string(&AbstentionReason::Conflict).unwrap(),
        "\"conflict\""
    );
    for (field, text) in [
        (SignalField::Subject, "subject"),
        (SignalField::Metric, "metric"),
        (SignalField::Observed, "observed"),
        (SignalField::Baseline, "baseline"),
        (SignalField::Detail, "detail"),
        (SignalField::SourceLogRef, "source_log_ref"),
    ] {
        assert_eq!(
            serde_json::to_string(&field).unwrap(),
            format!("\"{text}\"")
        );
    }
}

#[test]
fn an_abstention_reaches_no_diagnosis_memory_scalar_or_advisory() {
    for (id, reply, want_reason, want_field) in [
        (
            "thistle-quay/sieve",
            abstain_reply("missing", "baseline"),
            AbstentionReason::Missing,
            SignalField::Baseline,
        ),
        (
            "thistle-quay/ferry",
            abstain_reply("conflict", "observed"),
            AbstentionReason::Conflict,
            SignalField::Observed,
        ),
    ] {
        let note = text_of(&refusal(id)["input"]);
        let port = AuthoredPort::replying(reply);
        let memory = CountingMemory::default();
        let route = CountingRoute::default();
        let scalar = Arc::new(CountingScalar::default());
        let mira = Mira::default().with_scalar_port(scalar.clone());

        let result = mira.handle_task(&note, Some(&port), &memory, Some(&route));

        match result {
            Err(TaskError::Abstained { reason, field, .. }) => {
                assert_eq!(reason, want_reason, "{id}");
                assert_eq!(field, want_field, "{id}");
            }
            other => panic!("{id}: expected a typed abstention error, got {other:?}"),
        }
        assert_eq!(port.prompts().len(), 1, "{id}: one request");
        assert_eq!(*memory.reads.lock().unwrap(), 0, "{id}: no memory read");
        assert_eq!(*memory.writes.lock().unwrap(), 0, "{id}: no memory write");
        assert!(
            memory.records.lock().unwrap().is_empty(),
            "{id}: no record kept"
        );
        assert_eq!(*scalar.writes.lock().unwrap(), 0, "{id}: no scalar raised");
        assert_eq!(
            *route.delivered.lock().unwrap(),
            0,
            "{id}: no advisory delivered"
        );
    }
}

// ───────────────────────────── unusable replies ─────────────────────────────

fn replace(value: &Value, key: &str, with: Option<Value>) -> String {
    let mut object = value.clone();
    match with {
        Some(with) => object[key] = with,
        None => {
            object.as_object_mut().unwrap().remove(key);
        }
    }
    object.to_string()
}

#[test]
fn wrong_typed_or_missing_fields_never_become_a_signal() {
    let record = answerable().remove(0);
    let base = six_keys(&record.expected);
    let mut replies: Vec<(String, String)> = Vec::new();
    for key in ["subject", "metric", "observed", "baseline"] {
        replies.push((format!("missing {key}"), replace(&base, key, None)));
    }
    replies.extend([
        (
            "observed string".into(),
            replace(&base, "observed", Some(json!("9.5"))),
        ),
        (
            "baseline string".into(),
            replace(&base, "baseline", Some(json!("7"))),
        ),
        (
            "baseline null".into(),
            replace(&base, "baseline", Some(Value::Null)),
        ),
        (
            "subject number".into(),
            replace(&base, "subject", Some(json!(4))),
        ),
        (
            "metric array".into(),
            replace(&base, "metric", Some(json!(["waxMass"]))),
        ),
        (
            "detail number".into(),
            replace(&base, "detail", Some(json!(1))),
        ),
        (
            "ref bool".into(),
            replace(&base, "source_log_ref", Some(json!(true))),
        ),
        (
            "empty subject".into(),
            replace(&base, "subject", Some(json!("  "))),
        ),
        (
            "empty metric".into(),
            replace(&base, "metric", Some(json!(""))),
        ),
        ("empty object".into(), "{}".into()),
        ("not json".into(), "waxMass rose".into()),
    ]);
    for (label, reply) in replies {
        let (result, prompts) = extract_via(&record.input, &reply);
        assert_eq!(prompts.len(), 1, "{label}: one request");
        assert!(
            not_a_signal(&result),
            "{label}: must not become a signal, got {result:?}"
        );
    }
}

// ───────────────────────────── raw format negatives ─────────────────────────────

#[test]
fn wrapped_duplicate_or_extra_key_replies_are_rejected() {
    let record = answerable().remove(0);
    let exact = authored(&record.expected);
    let s = &record.expected;
    let duplicate = format!(
        r#"{{"subject":"{}","subject":"{}","metric":"{}","observed":{},"baseline":{},"detail":"{}","source_log_ref":"{}"}}"#,
        s.subject, s.subject, s.metric, s.observed, s.baseline, s.detail, s.source_log_ref
    );
    let extra = replace(&six_keys(s), "confidence", Some(json!(0.9)));
    let negatives = [
        ("code fence", format!("```json\n{exact}\n```")),
        ("prose prefix", format!("Here you go: {exact}")),
        ("prose suffix", format!("{exact}\nHope that helps.")),
        ("two objects", format!("{exact}{exact}")),
        ("array wrapper", format!("[{exact}]")),
        ("string wrapper", json!(exact).to_string()),
        ("envelope", json!({"signal": six_keys(s)}).to_string()),
        ("duplicate key", duplicate),
        ("extra key", extra),
        (
            "abstain with signal keys",
            replace(
                &six_keys(s),
                "abstain",
                Some(json!({"reason": "missing", "field": "baseline"})),
            ),
        ),
        (
            "abstain code fence",
            format!("```json\n{}\n```", abstain_reply("missing", "baseline")),
        ),
        (
            "abstain prose prefix",
            format!("I abstain: {}", abstain_reply("missing", "baseline")),
        ),
        (
            "abstain extra key",
            json!({"abstain": {"reason": "missing", "field": "baseline", "why": "x"}}).to_string(),
        ),
        (
            "abstain sibling key",
            json!({"abstain": {"reason": "missing", "field": "baseline"}, "x": 1}).to_string(),
        ),
        (
            "abstain duplicate reason",
            r#"{"abstain":{"reason":"missing","reason":"conflict","field":"baseline"}}"#.into(),
        ),
        (
            "abstain unknown reason",
            abstain_reply("unknown", "baseline"),
        ),
        ("abstain cased reason", abstain_reply("Missing", "baseline")),
        ("abstain unknown field", abstain_reply("missing", "unit")),
        (
            "abstain camel field",
            abstain_reply("missing", "sourceLogRef"),
        ),
        (
            "abstain missing field key",
            json!({"abstain": {"reason": "missing"}}).to_string(),
        ),
        (
            "abstain missing reason key",
            json!({"abstain": {"field": "baseline"}}).to_string(),
        ),
    ];
    for (label, reply) in negatives {
        let (result, prompts) = extract_via(&record.input, &reply);
        assert_eq!(prompts.len(), 1, "{label}: one request");
        assert!(
            !matches!(result, Ok(Extraction::Signal(_))),
            "{label}: must not become a signal"
        );
        assert!(
            !matches!(result, Ok(Extraction::Abstain { .. })),
            "{label}: must not become an abstention, got {result:?}"
        );
    }
}

#[test]
fn a_malformed_completion_surfaces_only_a_fixed_code_never_the_serde_diagnostic() {
    for reply in [
        r#"{"LEAKED_KEY_9f3a":"LEAKED_VALUE_9f3a"}"#,
        r#"["LEAKED_VALUE_9f3a"]"#,
        "LEAKED_VALUE_9f3a is not json",
        r#"{"subject":"LEAKED_VALUE_9f3a","subject":"again"}"#,
    ] {
        let (result, _) = extract_via("an incident", reply);
        let error = result.expect_err("a malformed completion is an error");
        assert_eq!(error, TaskError::Inference("signal_format_error".into()));
        assert!(!error.to_string().contains("LEAKED"), "{error}");
    }
}

#[test]
fn mira_empty_incomplete_keeps_signal_format_error() {
    let result = extract_signal("an incident", Some(&CutOffPort));
    assert_eq!(
        result.expect_err("an empty cut-off completion is an error"),
        TaskError::Inference("signal_format_error".into())
    );
}

// ───────────────── signal-v2 (production) and signal-v1 (historical) ─────────────────

fn sha256_hex(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn signal_v2_is_production_and_signal_v1_is_an_explicit_historical_pair() {
    use mira::{extract_signal_with_prompt, SIGNAL_PROMPT_V1, SIGNAL_PROMPT_V1_VERSION};
    // Production is exactly the v2 file and version; v1 survives only under historical names.
    assert_eq!(mira::SIGNAL_PROMPT_VERSION, "signal-v2");
    assert_eq!(SIGNAL_PROMPT_V1_VERSION, "signal-v1");
    assert_ne!(SIGNAL_PROMPT, SIGNAL_PROMPT_V1);
    assert_eq!(
        sha256_hex(SIGNAL_PROMPT),
        "4b34e1073478eaa7ff4a405808b20f063e6682c2dbd43f5011eda18552c31bfb"
    );
    assert_eq!(
        sha256_hex(SIGNAL_PROMPT_V1),
        "19187eaf7eb586005a07a1be72463ab6b92e0b2c4ade811184dcb91a5e91b866"
    );
    assert!(SIGNAL_PROMPT.ends_with("Incident report:\n"));

    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/spirit-eval-28-4/mira-v2.json"
    );
    let v2: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let records = v2["records"].as_array().expect("records");
    assert_eq!(records.len(), 14);
    for record in records {
        let input = text_of(&record["input"]);
        let reply = r#"{"abstain":{"reason":"missing","field":"baseline"}}"#;
        // The default production entry point sends the full v2 template plus the unchanged
        // incident suffix.
        let (_, prompts) = extract_via(&input, reply);
        assert_eq!(prompts, [format!("{SIGNAL_PROMPT}{input}")]);
        // Historical replay is explicit and sends only the v1 template.
        let historical = AuthoredPort::replying(reply);
        extract_signal_with_prompt(SIGNAL_PROMPT_V1, &input, Some(&historical)).unwrap();
        assert_eq!(historical.prompts(), [format!("{SIGNAL_PROMPT_V1}{input}")]);
    }
}
