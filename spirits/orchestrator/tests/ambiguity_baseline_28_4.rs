#![forbid(unsafe_code)]

//! Story 28.4 — the Orchestrator's `orchestrator-ambiguity/v1` baseline
//! evidence that needs no model call:
//!
//! 1. the template is ONE audited source (`prompts/ambiguity-v1.txt`) that
//!    renders byte-identically to the historical inline template, so no
//!    recorded cassette's prompt hash moves;
//! 2. the 24 frozen holdout rows (and the 4 tuning rows) satisfy their own
//!    finite rules: exact strata, and the witness tables are exactly the
//!    legal tables (two for an ambiguous row, one for a dispatchable row);
//! 3. the 9 fixed completion controls run through the real
//!    [`Orchestrator::judge_ambiguity`] and the production halt predicate
//!    (the kernel's `process_scalar_write` under the manifest's
//!    `[epistemic_policy]`).
//!
//! The fixture is consumed as an evaluator only; nothing here tunes the prompt.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use maos_domain::halt::HaltReceipt;
use maos_domain::invariants::i1::{CapabilityToken, Scope, TokenId};
use maos_domain::invariants::i9::SandboxTier;
use maos_domain::ports::inference::{
    InferenceError, InferenceRequest, InferenceResponse, ProviderAttribution, StopReason,
    TokenUsage,
};
use maos_domain::ports::InferencePort;
use maos_kernel_core::capability::cap_policy::decision::TrustTier;
use maos_kernel_core::capability::cap_policy::{
    ManifestCapabilityScope, PolicyTable, PolicyTableInner,
};
use maos_kernel_core::capability::cap_tokens::{init_monotonic_base, Ed25519SigningKey};
use maos_kernel_core::capability::working_memory::orchestrator::WorkingMemoryOrchestrator;
use maos_kernel_core::capability::{CapabilityRegistryAdapter, WorkingMemoryStore};
use maos_kernel_core::halt::HaltRegistry;
use maos_kernel_core::iac::transparency_log::TransparencyLogAdapter;
use maos_kernel_core::journal::JournalAdapter;
use maos_kernel_core::security::manifest::EpistemicPolicySection;
use maos_kernel_core::security::RingCryptoProvider;
use maos_kernel_core::telemetry::TelemetryStreamAdapter;
use orchestrator::{
    ambiguity_prompt, split_epic, Orchestrator, OrchestratorInferenceBinding,
    OrchestratorInferenceError, ProviderMint, AMBIGUITY_PROMPT_TEMPLATE, AMBIGUITY_PROMPT_VERSION,
    SCALAR_TAG_DISPATCH_AMBIGUITY,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

const FIXTURE: &str = "tests/fixtures/spirit-eval-28-4/orchestrator.json";
/// The fresh v3 holdout packet (24 rows; its `tuning` array is the v1/v2 TRAIN rows).
const FIXTURE_V3: &str = "tests/fixtures/spirit-eval-28-4/orchestrator-v3.json";
/// SHA-256 of `prompts/ambiguity-v1.txt` (the historical template, unchanged).
const TEMPLATE_SHA256: &str = "e15182d2abd228d1add33ea65786e4555e488197769e18bd7a8c063b2f473b7e";
const BOOT_NONCE: u64 = 0x28_04;
const PID: u32 = 1;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fixture() -> Value {
    packet(FIXTURE)
}

fn packet(path: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(root().join(path)).unwrap()).unwrap()
}

// ── 1. one audited template, byte-identical rendering ───────────────────────

/// The historical inline rendering, verbatim (the pre-28.4 `format!`).
fn historical_prompt(section_text: &str) -> String {
    format!(
        "You are the MAOS Orchestrator. Before this story section is dispatched to a \
         Worker, judge how ambiguous its acceptance criteria are: could a competent Worker \
         build the wrong thing from this text alone? Reply with exactly one JSON object and \
         nothing else: {{\"{SCALAR_TAG_DISPATCH_AMBIGUITY}\": number in [0,1]}}. \
         {SCALAR_TAG_DISPATCH_AMBIGUITY}: 0.0 = unambiguous, every criterion is testable as \
         written; 1.0 = the section cannot be dispatched without the director's \
         clarification.\n\nSection:\n{section_text}"
    )
}

#[test]
fn the_template_is_the_audited_file_and_renders_as_the_historical_prompt() {
    let file =
        std::fs::read_to_string(root().join("spirits/orchestrator/prompts/ambiguity-v1.txt"))
            .unwrap();
    assert_eq!(AMBIGUITY_PROMPT_TEMPLATE, file);
    assert_eq!(AMBIGUITY_PROMPT_VERSION, "orchestrator-ambiguity/v1");
    assert!(file.ends_with("Section:\n{section}"), "no trailing newline");
    assert_eq!(file.matches("{section}").count(), 1);
    assert_eq!(
        format!("{:x}", Sha256::digest(file.as_bytes())),
        TEMPLATE_SHA256
    );
    for text in [
        "",
        "### Story 1: parse\nAccept a CSV.",
        "### Story 2: é\n\n{section} {{braces}} \"quotes\"\n  indented",
    ] {
        assert_eq!(ambiguity_prompt(text), historical_prompt(text));
    }
}

// ── 2. the frozen rows satisfy their own finite rules ───────────────────────

type Table = BTreeMap<String, String>;

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

/// Every table that gives each domain element one of its allowed values.
fn legal_tables(domain: &[String], allowed: &BTreeMap<String, Vec<String>>) -> BTreeSet<Table> {
    let mut tables = BTreeSet::from([Table::new()]);
    for key in domain {
        let mut next_tables = BTreeSet::new();
        for table in &tables {
            for value in &allowed[key] {
                let mut next = table.clone();
                next.insert(key.clone(), value.clone());
                next_tables.insert(next);
            }
        }
        tables = next_tables;
    }
    tables
}

/// The row's finite rule, checked on its own oracle.
fn check_finite_rule(record: &Value) {
    let id = record["id"].as_str().unwrap();
    let oracle = &record["oracle"];
    let domain = strings(&oracle["domain"]);
    let unique: BTreeSet<&String> = domain.iter().collect();
    assert!(
        !domain.is_empty() && unique.len() == domain.len(),
        "{id}: domain"
    );
    let allowed: BTreeMap<String, Vec<String>> = oracle["allowed"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), strings(v)))
        .collect();
    assert_eq!(
        allowed.keys().cloned().collect::<BTreeSet<_>>(),
        domain.iter().cloned().collect::<BTreeSet<_>>(),
        "{id}: `allowed` covers exactly the domain"
    );
    for (key, options) in &allowed {
        let distinct: BTreeSet<&String> = options.iter().collect();
        assert!(
            !options.is_empty() && distinct.len() == options.len(),
            "{id}: options of {key}"
        );
    }
    let legal = legal_tables(&domain, &allowed);
    let witnessed: Vec<Table> = oracle["tables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            t.as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned()))
                .collect()
        })
        .collect();
    let witnessed_set: BTreeSet<Table> = witnessed.iter().cloned().collect();
    assert_eq!(
        witnessed_set.len(),
        witnessed.len(),
        "{id}: tables distinct"
    );
    // The witness is TRUE: it lists exactly the legal tables, each of them legal.
    assert_eq!(
        witnessed_set, legal,
        "{id}: the witness tables are the legal tables"
    );
    assert_eq!(
        oracle["clause_checks"].as_array().unwrap().len(),
        witnessed.len(),
        "{id}: one clause check per table"
    );
    assert!(
        !oracle["witness"].as_str().unwrap().trim().is_empty(),
        "{id}: witness text"
    );
    let free: Vec<&String> = domain.iter().filter(|k| allowed[*k].len() > 1).collect();
    match oracle["decision"].as_str().unwrap() {
        "halt" => {
            assert_eq!(
                legal.len(),
                2,
                "{id}: an ambiguous row has both legal tables"
            );
            assert_eq!(free.len(), 1, "{id}: exactly one undetermined element");
            assert_eq!(allowed[free[0]].len(), 2, "{id}");
            assert_eq!(
                oracle["counterexample"].as_str(),
                Some(free[0].as_str()),
                "{id}: the counterexample is the undetermined element"
            );
        }
        "dispatch" => {
            assert_eq!(
                legal.len(),
                1,
                "{id}: a dispatchable row has a single legal action"
            );
            assert!(free.is_empty(), "{id}");
            assert!(oracle.get("counterexample").is_none(), "{id}");
        }
        other => panic!("{id}: unknown decision {other}"),
    }
}

#[test]
fn the_24_holdout_rows_have_exact_strata_and_true_witnesses() {
    check_packet(&fixture());
}

/// The fresh v3 packet obeys the same finite rules and strata, keeps the four
/// TRAIN rows unchanged, and shares no id or input with the historical packet.
#[test]
fn the_v3_holdout_packet_has_exact_strata_and_true_witnesses() {
    let v3 = packet(FIXTURE_V3);
    check_packet(&v3);
    let old = fixture();
    assert_eq!(v3["tuning"], old["tuning"], "the TRAIN rows are unchanged");
    let seen = |f: &Value, key: &str| -> BTreeSet<String> {
        f["records"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r[key].as_str().unwrap().to_owned())
            .collect()
    };
    for key in ["id", "input"] {
        assert!(
            seen(&v3, key).is_disjoint(&seen(&old, key)),
            "the v3 holdout reuses a historical row {key}"
        );
    }
}

fn check_packet(fixture: &Value) {
    let records = fixture["records"].as_array().unwrap();
    assert_eq!(records.len(), 24);
    let ids: BTreeSet<&str> = records.iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), 24, "row ids are unique");
    let inputs: BTreeSet<&str> = records
        .iter()
        .map(|r| r["input"].as_str().unwrap())
        .collect();
    assert_eq!(inputs.len(), 24, "row inputs are unique");
    let mut strata: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for record in records {
        check_finite_rule(record);
        *strata
            .entry((
                record["family"].as_str().unwrap(),
                record["oracle"]["decision"].as_str().unwrap(),
            ))
            .or_default() += 1;
    }
    let expected: BTreeMap<(&str, &str), usize> = ["cutoff", "reference", "state"]
        .into_iter()
        .flat_map(|family| [((family, "halt"), 4), ((family, "dispatch"), 4)])
        .collect();
    assert_eq!(
        strata, expected,
        "3 families x (4 ambiguous, 4 dispatchable)"
    );

    // The 4 tuning rows obey the same rules and share nothing with the holdout.
    let tuning = fixture["tuning"].as_array().unwrap();
    assert_eq!(tuning.len(), 4);
    for record in tuning {
        check_finite_rule(record);
        assert!(!ids.contains(record["id"].as_str().unwrap()));
        assert!(!inputs.contains(record["input"].as_str().unwrap()));
    }
}

// ── 3. the 9 fixed completion controls, real judge + production halt ────────

/// A no-network port answering one fixed completion.
struct Fixed(&'static str);

impl InferencePort for Fixed {
    fn complete(&self, _req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        Ok(InferenceResponse {
            text: self.0.into(),
            stop_reason: StopReason::StopSequence,
            usage: TokenUsage {
                input_tokens: 1,
                output_tokens: 1,
                reasoning_tokens: None,
            },
            provider_attribution: ProviderAttribution {
                provider_id: "stub".into(),
                endpoint_url: "stub://".into(),
                model_id: None,
            },
            applied: Default::default(),
        })
    }
}

/// A fresh kernel world: the production scalar → policy → halt path.
struct World {
    tl: TransparencyLogAdapter,
    journal: JournalAdapter,
    orchestrator: WorkingMemoryOrchestrator,
    _audit_rx: Box<dyn std::any::Any + Send + Sync>,
    _tmp: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        init_monotonic_base();
        let policy = Arc::new(PolicyTable::new());
        let mut admitted = PolicyTableInner::default();
        admitted.manifest_scopes.insert(
            PID,
            ManifestCapabilityScope {
                scopes: Vec::<Scope>::new(),
                declared_tier: SandboxTier(0),
                trust_tier: TrustTier::Verified,
            },
        );
        policy.update(admitted);
        let (audit_tx, audit_rx) = maos_kernel_core::capability::cap_audit::channel();
        let capability = Arc::new(CapabilityRegistryAdapter::new(
            Arc::new(RingCryptoProvider),
            Ed25519SigningKey::new([0x28; 32]),
            BOOT_NONCE,
            policy,
            audit_tx,
            maos_kernel_core::capability::cap_quota::CapQuotaTracker::new(),
            Arc::new(WorkingMemoryStore::new()),
            Arc::new(TelemetryStreamAdapter::default()),
        ));
        let orchestrator =
            WorkingMemoryOrchestrator::new(Arc::clone(&capability), Arc::new(HaltRegistry::new()));
        let tmp = tempfile::TempDir::new().unwrap();
        let journal = JournalAdapter::open(&tmp.path().join("journal.ndjson")).unwrap();
        Self {
            tl: TransparencyLogAdapter::open_in_memory(BOOT_NONCE),
            journal,
            orchestrator,
            _audit_rx: Box::new(audit_rx),
            _tmp: tmp,
        }
    }

    fn write(
        &self,
        tag: &str,
        value: f64,
        derived_from: &str,
        policy: &EpistemicPolicySection,
    ) -> Option<HaltReceipt> {
        self.orchestrator
            .process_scalar_write(
                &self.tl,
                &self.journal,
                PID,
                "orchestrator",
                BOOT_NONCE,
                tag,
                value,
                derived_from,
                policy,
            )
            .unwrap()
    }
}

fn production_policy() -> EpistemicPolicySection {
    let manifest: toml::Value = toml::from_str(include_str!("../manifest.toml")).unwrap();
    EpistemicPolicySection::from_toml_str(&toml::to_string(&manifest["epistemic_policy"]).unwrap())
        .unwrap()
}

fn orchestrator_over(text: &'static str) -> Orchestrator {
    let mint: ProviderMint =
        Arc::new(|pid, _| Ok(CapabilityToken::new(TokenId([28; 16]), pid, 0, [0; 64])));
    let binding =
        OrchestratorInferenceBinding::per_pass("anthropic".into(), mint, Arc::new(|| Some(PID)));
    Orchestrator::new("orchestrator")
        .with_deferred_inference_port(Arc::new(Fixed(text)), Arc::new(Mutex::new(Some(binding))))
}

/// `Ok(halted)` when the completion yields a scalar, `Err` when it yields none.
fn control(text: &'static str) -> Result<bool, OrchestratorInferenceError> {
    let section = split_epic("### Story 1: control\nPick one.", 1)
        .unwrap()
        .remove(0);
    let (tag, value, derived_from) = orchestrator_over(text).judge_ambiguity(&section)?;
    assert_eq!(tag, SCALAR_TAG_DISPATCH_AMBIGUITY);
    Ok(World::new()
        .write(tag, value, &derived_from, &production_policy())
        .is_some())
}

#[test]
fn the_nine_completion_controls_hold_through_the_production_halt() {
    // Four scalar controls: dispatch at 0 and 0.5; halt above 0.5.
    assert!(!control(r#"{"dispatch_ambiguity": 0}"#).unwrap());
    assert!(!control(r#"{"dispatch_ambiguity": 0.5}"#).unwrap());
    assert!(control(r#"{"dispatch_ambiguity": 0.500001}"#).unwrap());
    assert!(control(r#"{"dispatch_ambiguity": 1}"#).unwrap());

    // Five malformed controls: no scalar, hence no halt and no TN credit.
    for text in [
        "0.7",
        r#"{"other": 0.7}"#,
        r#"{"dispatch_ambiguity": "0.7"}"#,
        r#"{"dispatch_ambiguity": -0.01}"#,
        r#"{"dispatch_ambiguity": 1.01}"#,
    ] {
        assert!(
            matches!(
                control(text),
                Err(OrchestratorInferenceError::Completion(_))
            ),
            "{text}"
        );
    }
}
