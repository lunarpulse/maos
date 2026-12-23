#![cfg(feature = "network")]
#![forbid(unsafe_code)]

//! The OpenAI default is `gpt-6-luna`: served through Responses, priced, admitted
//! and pinned by every live manifest, while the historical identities stay.
//!
//! Real pieces: the embedded profile and currency data, the shipped price book
//! and manifests, the production `GuardedProvider` over a real ledger, the real
//! OpenAI driver and the committed cassette replay provider. Scripted: a counting
//! transport, so "no request" is a counter.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use maos_bin::budget_control::{guard_providers, BudgetControl, Resolver};
use maos_bin::budget_deny::DenyPublisher;
use maos_bin::budget_policy::BudgetPolicy;
use maos_bin::model_profiles::parse;
use maos_domain::approval_hold::HoldClock;
use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{
    Effort, InferenceOptions, InferenceRequest, ReasoningIntent, Unsatisfiable,
};
use maos_domain::ports::io_subsystem::{HttpExchange, IoError};
use maos_domain::ports::IoSubsystemPort;
use maos_kernel_core::capability::cap_policy::PolicyTable;
use maos_kernel_core::iac::transparency_log::TransparencyLogAdapter;
use maos_providers::model_profiles::PROFILE_TOML;
use maos_providers::request_plan::{
    continuation_kind, responses, serviceable, serviceable_at, RESPONSES_MIN_OUTPUT_TOKENS,
};
use maos_providers::{OpenAiProvider, Provider, ProviderError};
use serde_json::json;
use sha2::{Digest, Sha256};

const LUNA: &str = "gpt-6-luna";
const OLD_DEFAULT: &str = "gpt-4o-mini";
const SNAPSHOT: &str = "gpt-4o-mini-2024-07-18";
const SPIRIT: &str = "luna-spirit";
const PID: u32 = 1;
const WINDOW: &str = "2023-11";
const KEY: &str = "sk-LUNA-DEFAULT-KEY-0123456789";

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn sha256(path: &str) -> String {
    hex::encode(Sha256::digest(
        std::fs::read(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}")),
    ))
}

// ---------------------------------------------------------------------------
// The default and every surface that reads it.

#[test]
fn the_default_is_luna_and_every_surface_reads_it() {
    let default = maos_bin::model_profiles::default_model("openai").expect("openai default");
    assert_eq!(default, LUNA);
    maos_bin::admission::check_currency_data().expect("currency data");
    let admitted = maos_bin::admission::admitted_models("openai", Some(default));
    assert_eq!(admitted.first().map(String::as_str), Some(LUNA));
    // An explicit pin still wins: the retiring ids stay admitted as pins.
    for pin in [OLD_DEFAULT, SNAPSHOT, "gpt-6-sol", "gpt-5.6-luna"] {
        assert!(
            admitted.iter().any(|m| m == pin),
            "{pin} no longer admitted"
        );
    }
    // The other vendors' defaults are not touched.
    assert_eq!(
        maos_bin::model_profiles::default_model("anthropic").unwrap(),
        "claude-haiku-5-5"
    );
    assert_eq!(
        maos_bin::model_profiles::default_model("gemini").unwrap(),
        "gemini-3.5-flash-lite"
    );
    assert_eq!(
        maos_bin::model_profiles::default_model("kimi").unwrap(),
        "kimi-k3.1-pro"
    );
    assert_eq!(
        maos_bin::model_profiles::default_model("ollama").unwrap(),
        "llama3.1:8b"
    );
    // The default is served through Responses within the reviewed cap range.
    let plan = responses(LUNA).expect("selected for Responses");
    assert_eq!(plan.max_output_tokens, 128_000);
    assert!(serviceable("openai", LUNA));
    assert!(serviceable_at("openai", LUNA, RESPONSES_MIN_OUTPUT_TOKENS));
    assert!(serviceable_at("openai", LUNA, 128_000));
    for cap in [0, 1, 8, 15, 128_001] {
        assert!(!serviceable_at("openai", LUNA, cap), "cap {cap}");
    }
    assert!(continuation_kind("openai", LUNA).is_some());
}

/// The reviewed profile and the driver agree on the Luna ids: 6.0 is selected for
/// Responses with the sampling and usage facts of that dialect, and every other
/// Luna spelling (5.6, 6.1, later versions) resolves without a dialect, is not
/// selected, carries no tool turn and keeps its Chat request.
#[test]
fn only_the_declared_luna_id_is_selected_for_responses() {
    let profiles = parse(PROFILE_TOML).expect("profile");
    let luna = profiles.resolve("openai", LUNA).expect("resolves");
    assert_eq!(luna.facts["dialect"], "responses");
    assert_eq!(luna.facts["sampling"], "omitted");
    assert_eq!(
        luna.facts["usage_reasoning_key"],
        "output_tokens_details.reasoning_tokens"
    );
    assert_eq!(luna.facts["continuation"], "opaque-items");
    assert_eq!(luna.facts["max_output_tokens"], 128_000);
    assert_eq!(luna.facts["thinking"]["default_on"], true);
    assert_eq!(luna.facts["thinking"]["off"]["value"], "none");
    assert_eq!(
        luna.facts["effort"],
        json!({"levels": ["none", "low", "medium", "high", "xhigh", "max"], "default": "medium"})
    );
    assert!(luna.snapshot_date.is_none());
    for id in [
        "gpt-5.6-luna",
        "gpt-6.1-luna",
        "gpt-6.2-luna",
        "gpt-7-luna",
        "gpt-6-luna-20261001",
    ] {
        let resolved = profiles.resolve("openai", id);
        assert!(
            resolved
                .as_ref()
                .map_or(true, |p| p.facts.get("dialect").is_none()),
            "{id}: a dialect was inherited"
        );
        assert!(responses(id).is_none(), "{id}");
        assert!(continuation_kind("openai", id).is_none(), "{id}");
        assert!(serviceable("openai", id), "{id}");
    }
}

// ---------------------------------------------------------------------------
// Price book and shipped pins.

fn price_rows() -> BTreeMap<String, (u64, u64)> {
    let doc: toml::Table = read("xtask/provider-pricing.toml")
        .parse()
        .expect("price book");
    doc["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .filter(|row| row["provider"].as_str() == Some("openai"))
        .map(|row| {
            (
                row["model"].as_str().expect("model").to_owned(),
                (
                    row["input_price_micro_per_1k"].as_integer().expect("in") as u64,
                    row["output_price_micro_per_1k"].as_integer().expect("out") as u64,
                ),
            )
        })
        .collect()
}

/// The reviewed row carries the dearest documented text input charge (a long
/// context 12h cache write) and the long output rate; the budget policy floor
/// is that same row.
#[test]
fn luna_is_priced_at_the_reviewed_bound_and_history_keeps_its_prices() {
    let rows = price_rows();
    assert_eq!(rows[LUNA], (500, 750));
    let floor = maos_bin::budget_policy::REVIEWED_PRICE_FLOORS
        .iter()
        .find(|(provider, model, ..)| (*provider, *model) == ("openai", LUNA))
        .expect("a floor for the reviewed row");
    assert_eq!((floor.2, floor.3), rows[LUNA]);
    assert_eq!(rows[OLD_DEFAULT], (150, 600));
    assert_eq!(rows[SNAPSHOT], (150, 600));
}

/// Every `openai.<model>` pin the shipped manifests declare is a model the driver
/// serves and the currency table allows, and none is a retiring id; the Spirits
/// that pin the default declare exactly the default.
#[test]
fn every_shipped_live_openai_pin_is_the_default_served_and_allowed() {
    let mut found = Vec::new();
    for dir in ["spirits", "tests/fixtures", "templates", "examples"] {
        scan_manifests(&root().join(dir), &mut found);
    }
    let default = maos_bin::model_profiles::default_model("openai").unwrap();
    let admitted = maos_bin::admission::admitted_models("openai", Some(default));
    let mut pins = 0usize;
    for (path, pin) in &found {
        assert_eq!(pin, LUNA, "{path}: a live pin other than the default");
        assert!(admitted.iter().any(|m| m == pin), "{path}");
        assert!(serviceable("openai", pin), "{path}");
        assert!(price_rows().contains_key(pin), "{path}: unpriced");
        pins += 1;
    }
    assert!(pins >= 4, "{found:?}");
    for path in [
        "spirits/hello-spirit/manifest.toml",
        "spirits/orchestrator/manifest.toml",
        "spirits/researcher/manifest.toml",
        "tests/fixtures/researcher-no-skill/manifest.toml",
    ] {
        assert!(found.iter().any(|(p, _)| p.ends_with(path)), "{path}");
    }
}

fn scan_manifests(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            scan_manifests(&path, out);
        } else if path.file_name().is_some_and(|n| n == "manifest.toml") {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(doc) = text.parse::<toml::Table>() else {
                continue;
            };
            let pins = doc
                .get("capabilities")
                .and_then(|c| c.get("required"))
                .and_then(|r| r.get("provider"))
                .and_then(|p| p.get("complete"))
                .and_then(toml::Value::as_array);
            for pin in pins.into_iter().flatten().filter_map(toml::Value::as_str) {
                if let Some(model) = pin.strip_prefix("openai.") {
                    out.push((path.display().to_string(), model.to_owned()));
                }
            }
        }
    }
}

/// The historical identities are untouched: the holdout pin, the recorded
/// archives and the committed baseline reports keep their bytes.
#[test]
fn historical_identities_and_evidence_bytes_are_unchanged() {
    assert_eq!(
        maos_bench::spirit_replay::ORCHESTRATOR_OPENAI_EVAL_MODEL,
        SNAPSHOT
    );
    for (path, digest) in HISTORICAL {
        assert_eq!(sha256(path), *digest, "{path} changed");
    }
    let currency = read("xtask/model-currency.toml");
    assert!(currency.contains("\"gpt-4o-mini\",") && currency.contains(SNAPSHOT));
    assert!(currency.contains("2027-01-14") && currency.contains("2026-10-14"));
}

/// SHA-256 of the committed historical evidence the migration must not touch.
const HISTORICAL: &[(&str, &str)] = &[
    (
        "tests/fixtures/spirit-eval-28-4/hello.json",
        "96a55aa9161559175a17c5919a9b66bc52f5e54800230375edec5c48d12f9e10",
    ),
    (
        "tests/fixtures/spirit-eval-28-4/hello-v2.json",
        "23cef61047a5792298a489f8f71557958913ceacd9a25dfb73c6392de82f7064",
    ),
    (
        "crates/maos-bench/src/spirit_replay/testdata/baseline_hello_report.json",
        "383c462ca4542e2e1689d8e619037c0114fffb2965a500911db748d59f4677c1",
    ),
    (
        "crates/maos-bench/src/spirit_replay/testdata/baseline_orchestrator_report.json",
        "6e8756626911246ff913b48d3682af8f93bd291af5402e51f61b651b0a5482b7",
    ),
];

// ---------------------------------------------------------------------------
// Guard order through the real guard, over priced within-budget requests.

struct Fixed;

impl HoldClock for Fixed {
    fn mono_ns(&self) -> u64 {
        0
    }
    fn wall_ns(&self) -> u64 {
        1_700_000_000_000_000_000
    }
}

/// What the scripted vendor answers with: a status, a body and a `retry-after` value.
type Scripted = (u16, String, Option<String>);

/// Counts every POST, remembers the last URL and body, and answers with a reply
/// naming `reply_model` in the shape of the route it was posted to; an armed
/// `rejection` answers every POST instead.
struct Wire {
    posts: AtomicUsize,
    reply_model: Mutex<String>,
    last_url: Mutex<String>,
    last_body: Mutex<Vec<u8>>,
    usage: Mutex<serde_json::Value>,
    rejection: Mutex<Option<Scripted>>,
}

impl Wire {
    fn new(reply_model: &str) -> Arc<Self> {
        Arc::new(Self {
            posts: AtomicUsize::new(0),
            reply_model: Mutex::new(reply_model.into()),
            last_url: Mutex::default(),
            last_body: Mutex::default(),
            usage: Mutex::new(json!({"input_tokens": 100, "output_tokens": 50})),
            rejection: Mutex::default(),
        })
    }
    fn posts(&self) -> usize {
        self.posts.load(Ordering::SeqCst)
    }
    fn set_usage(&self, usage: serde_json::Value) {
        *self.usage.lock().unwrap() = usage;
    }
    fn reject(&self, status: u16, body: &str, retry_after: Option<&str>) {
        *self.rejection.lock().unwrap() =
            Some((status, body.to_owned(), retry_after.map(str::to_owned)));
    }
    fn body(&self) -> serde_json::Value {
        serde_json::from_slice(&self.last_body.lock().unwrap()).expect("a JSON request body")
    }
}

impl IoSubsystemPort for Wire {
    fn http_get(&self, _: &str) -> Result<Vec<u8>, IoError> {
        panic!("unexpected GET")
    }
    fn http_post(&self, _: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        panic!("the driver posts through the exchange")
    }
    fn http_post_exchange(
        &self,
        url: &str,
        body: &[u8],
        _: &[(&str, &str)],
        _: &str,
    ) -> Result<HttpExchange, IoError> {
        self.posts.fetch_add(1, Ordering::SeqCst);
        *self.last_url.lock().unwrap() = url.to_owned();
        *self.last_body.lock().unwrap() = body.to_vec();
        if let Some((status, text, retry_after)) = self.rejection.lock().unwrap().clone() {
            return Ok(HttpExchange {
                status,
                body: text.into_bytes(),
                header: retry_after,
            });
        }
        let model = self.reply_model.lock().unwrap().clone();
        let usage = self.usage.lock().unwrap().clone();
        let reply = if url.ends_with("/v1/responses") {
            json!({
                "id": "resp_1",
                "model": model,
                "status": "completed",
                "output": [{"type": "message", "role": "assistant",
                            "content": [{"type": "output_text", "text": "ok"}]}],
                "usage": usage
            })
        } else {
            json!({
                "id": "chatcmpl_1",
                "model": model,
                "choices": [{"index": 0, "finish_reason": "stop",
                             "message": {"role": "assistant", "content": "ok"}}],
                "usage": usage
            })
        };
        Ok(HttpExchange {
            status: 200,
            body: serde_json::to_vec(&reply).unwrap(),
            header: None,
        })
    }
}

struct Rig {
    guarded: Arc<dyn Provider>,
    log: Arc<TransparencyLogAdapter>,
    dir: tempfile::TempDir,
}

impl Rig {
    /// `inner` behind the production budget guard of a Spirit whose price book
    /// prices the Luna default (and the retiring default) with a roomy budget.
    fn new(inner: Arc<dyn Provider>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let log = Arc::new(
            TransparencyLogAdapter::open(&dir.path().join("transparency.sqlite"), 0x31_07).unwrap(),
        );
        let policy = Arc::new(
            BudgetPolicy::parse(
                &json!({
                    "version": 1, "delta_ms": 1000, "max_admissions": 20, "max_outstanding": 20,
                    "max_attempt_micro_usd": 1_000_000_000u64,
                    "prices": [
                        {"provider": "openai", "model": LUNA, "in_micro_per_1k": 500,
                         "out_micro_per_1k": 750, "max_input_tokens": 20_000, "default": true},
                        {"provider": "openai", "model": OLD_DEFAULT, "in_micro_per_1k": 150,
                         "out_micro_per_1k": 600, "max_input_tokens": 20_000}
                    ],
                    "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 100_000_000_000u64}],
                })
                .to_string(),
            )
            .expect("a valid policy"),
        );
        let control = BudgetControl::open(
            policy,
            Arc::clone(&log),
            Arc::new(Fixed),
            1,
            Arc::new(PolicyTable::new()),
            Arc::new(DenyPublisher::default()),
        )
        .expect("open the ledger");
        control.set_resolver(Resolver {
            instance_of: Box::new(|pid| (pid == PID).then(|| (SPIRIT.to_owned(), 1))),
            pid_of: Box::new(|spirit| (spirit == SPIRIT).then_some(PID)),
        });
        control.tick().expect("open the epoch");
        let mut drivers = BTreeMap::from([("openai".to_owned(), inner)]);
        guard_providers(&mut drivers, &control);
        Self {
            guarded: drivers.remove("openai").unwrap(),
            log,
            dir,
        }
    }

    /// Every reservation the ledger ever wrote, settled or not.
    fn reservations(&self) -> i64 {
        let db = rusqlite::Connection::open_with_flags(
            self.dir.path().join("transparency.sqlite"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .expect("ledger file");
        db.query_row("SELECT COUNT(*) FROM budget_attempt", [], |row| row.get(0))
            .expect("count")
    }

    fn spend(&self) -> u128 {
        self.log.budget_spend(SPIRIT, WINDOW).unwrap()
    }
}

fn luna_driver(wire: &Arc<Wire>, key: &str) -> Arc<dyn Provider> {
    Arc::new(
        OpenAiProvider::with_api_key(
            maos_domain::outbound::fixture::policed(wire.clone()),
            "https://api.openai.com".into(),
            LUNA.into(),
            key.into(),
        )
        .expect("driver"),
    )
}

fn request(
    model: Option<&str>,
    cap: u32,
    temperature: Option<f32>,
    strict: bool,
) -> InferenceRequest {
    InferenceRequest::new(
        PID,
        CapabilityToken::new(TokenId::ZERO, PID, 0, [0; 64]),
        "Answer with one word.".into(),
        InferenceOptions {
            max_tokens: cap,
            temperature,
            model_id: model.map(str::to_owned),
        },
        Some("openai".into()),
        vec![],
    )
    .with_reasoning(ReasoningIntent {
        effort: None,
        if_unsatisfiable: if strict {
            Unsatisfiable::Refuse
        } else {
            Unsatisfiable::DegradeAndRecord
        },
    })
}

/// A request the Luna Responses route cannot serve is refused by the DRIVER
/// before anything is reserved and before any request: the Spirit is priced and
/// far inside its budget, so no earlier budget refusal can mask the driver's.
#[test]
fn an_unservable_cap_is_refused_before_a_reservation_and_a_request() {
    let wire = Wire::new(LUNA);
    let driver = luna_driver(&wire, KEY);
    let rig = Rig::new(Arc::clone(&driver));
    for cap in [1u32, 8, 15, 128_001] {
        for pinned in [None, Some(LUNA)] {
            let refused = rig.guarded.complete(&request(pinned, cap, None, false));
            let Err(ProviderError::Serde(message)) = refused else {
                panic!("cap {cap}: {refused:?}");
            };
            assert!(
                !message.contains(LUNA) && !message.contains("Answer with"),
                "{message}"
            );
            assert_eq!(wire.posts(), 0, "cap {cap} reached the wire");
            assert_eq!(
                rig.reservations(),
                0,
                "cap {cap} reserved before the refusal"
            );
        }
        let intent = driver.check_intent(&request(None, cap, None, false));
        assert!(matches!(intent, Err(ProviderError::Serde(_))), "{intent:?}");
    }
    // Control: the boundaries of the range reach the wire and are reserved.
    for cap in [16u32, 128_000] {
        rig.guarded
            .complete(&request(None, cap, None, false))
            .unwrap_or_else(|e| panic!("cap {cap}: {e:?}"));
    }
    assert_eq!(wire.posts(), 2);
    assert_eq!(rig.reservations(), 2);
    assert!(rig.spend() > 0);
    assert!(wire.last_url.lock().unwrap().ends_with("/v1/responses"));
}

/// A requested sampling value the route never sends is refused before the
/// reservation under `Refuse`, and recorded as not sent otherwise.
#[test]
fn a_sampling_request_under_refuse_is_refused_before_a_reservation() {
    let wire = Wire::new(LUNA);
    let rig = Rig::new(luna_driver(&wire, KEY));
    let strict = rig.guarded.complete(&request(None, 64, Some(0.2), true));
    let Err(ProviderError::Serde(message)) = strict else {
        panic!("{strict:?}");
    };
    assert!(message.contains("sampling_not_sent"), "{message}");
    assert_eq!((wire.posts(), rig.reservations()), (0, 0));
    rig.guarded
        .complete(&request(None, 64, Some(0.2), false))
        .expect("degrades and records");
    assert_eq!(wire.posts(), 1);
}

/// A credential equal to the model id is refused by the driver as a pin, before a
/// reservation and a request; the model is priced, so the budget does not refuse
/// first.
#[test]
fn a_credential_equal_to_the_model_id_reaches_the_driver_refusal() {
    let wire = Wire::new(LUNA);
    let driver = luna_driver(&wire, LUNA);
    let rig = Rig::new(Arc::clone(&driver));
    for pinned in [Some(LUNA), None] {
        let refused = rig.guarded.complete(&request(pinned, 64, None, false));
        match refused {
            Err(ProviderError::ModelPinRefused) => {}
            other => panic!("{pinned:?}: {other:?}"),
        }
        assert_eq!((wire.posts(), rig.reservations()), (0, 0), "{pinned:?}");
    }
    let intent = driver.check_intent(&request(Some(LUNA), 64, None, false));
    assert!(
        matches!(intent, Err(ProviderError::ModelPinRefused)),
        "{intent:?}"
    );
}

/// What the guard settles is what the reply observed under the priced pin: the
/// reply naming the priced model settles at its usage; a reply naming another
/// model stays charged at the reservation, which is larger.
#[test]
fn a_reply_is_settled_only_when_it_names_the_priced_model() {
    let settled = {
        let wire = Wire::new(LUNA);
        let rig = Rig::new(luna_driver(&wire, KEY));
        let slot = Arc::default();
        rig.guarded
            .complete(&request(None, 64, None, false).with_model_observation(slot))
            .expect("served");
        rig.spend()
    };
    let other = {
        let wire = Wire::new("gpt-6-sol");
        let rig = Rig::new(luna_driver(&wire, KEY));
        let slot = Arc::default();
        let result = rig
            .guarded
            .complete(&request(None, 64, None, false).with_model_observation(slot));
        assert_eq!(wire.posts(), 1);
        let _ = result;
        rig.spend()
    };
    assert!(settled > 0);
    assert!(settled < other, "{settled} vs {other}");
}

/// The cassette replay provider refuses an exhausted recording before the guard
/// reserves, on the same priced Luna route: the last refused call writes no
/// reservation, and the committed cassette is not written.
#[test]
fn a_cassette_replay_refuses_before_a_reservation_when_it_cannot_serve() {
    let cassette = root().join("crates/maos-journey-test/cassettes/j0/shell-intro.json");
    let before = std::fs::read(&cassette).unwrap();
    let replay = maos_bin::cassette_replay::CassetteReplayProvider::from_file(&cassette, true)
        .expect("committed cassette");
    let rig = Rig::new(routed(replay, "openai"));
    let mut served = 0usize;
    let refused = loop {
        let spent = rig.spend();
        match rig.guarded.complete(&request(Some(LUNA), 64, None, false)) {
            Ok(_) => served += 1,
            Err(error) => break (spent, error),
        }
        assert!(served < 50, "the recording never ran out");
    };
    assert!(served >= 1);
    assert_eq!(
        rig.spend(),
        refused.0,
        "the refused call reserved: {:?}",
        refused.1
    );
    assert_eq!(std::fs::read(&cassette).unwrap(), before);
}

/// Effort `none` is the way to answer without up-front thinking on Luna 6.0, and
/// a level the model does not take is recorded as not carried.
#[test]
fn luna_effort_levels_are_exact() {
    let plan = responses(LUNA).unwrap();
    assert_eq!(
        plan.effort_levels,
        ["none", "low", "medium", "high", "xhigh", "max"]
    );
    let wire = Wire::new(LUNA);
    let rig = Rig::new(luna_driver(&wire, KEY));
    let mut asked = request(None, 64, None, true);
    asked = asked.with_reasoning(ReasoningIntent {
        effort: Some(Effort::Minimal),
        if_unsatisfiable: Unsatisfiable::Refuse,
    });
    assert!(rig.guarded.complete(&asked).is_err());
    assert_eq!((wire.posts(), rig.reservations()), (0, 0));
}

// ---------------------------------------------------------------------------
// Dialect-dependent facts of each Luna version against its driver route.

/// The usage object every route's reply carries: the reasoning count of each
/// dialect sits under its own key, with a different value, so the key the driver
/// reads is observable.
fn marked_usage() -> serde_json::Value {
    json!({
        "input_tokens": 100, "output_tokens": 50,
        "prompt_tokens": 100, "completion_tokens": 50,
        "output_tokens_details": {"reasoning_tokens": 11},
        "completion_tokens_details": {"reasoning_tokens": 13},
    })
}

/// What the resolved profile says about each Luna id is what its driver route
/// does: the endpoint, whether the sampling value is sent, the key the reasoning
/// count is read from, whether a tool turn is carried, and the effort levels
/// carried on the wire. The exact 6.0 id is sent through Responses; 6.1 keeps its
/// Chat request, so it inherits none of the Responses facts.
#[test]
fn the_resolved_facts_of_each_luna_version_are_what_its_driver_route_does() {
    let profiles = parse(PROFILE_TOML).expect("profile");
    for (id, through_responses) in [
        (LUNA, true),
        ("gpt-6.1-luna", false),
        ("gpt-6.0-luna", false),
    ] {
        let facts = profiles.resolve("openai", id).expect("resolves").facts;
        let wire = Wire::new(id);
        wire.set_usage(marked_usage());
        let driver = luna_driver(&wire, KEY);

        let slot = Arc::default();
        let asked =
            request(Some(id), 64, Some(0.25), false).with_model_observation(Arc::clone(&slot));
        driver
            .complete(&asked)
            .unwrap_or_else(|e| panic!("{id}: {e:?}"));

        // Endpoint and dialect.
        let url = wire.last_url.lock().unwrap().clone();
        let says_responses = facts.get("dialect").is_some_and(|d| d == "responses");
        assert_eq!(
            url.ends_with("/v1/responses"),
            says_responses,
            "{id}: {url}"
        );
        assert_eq!(says_responses, through_responses, "{id}");
        assert_eq!(responses(id).is_some(), through_responses, "{id}");

        // Sampling: `omitted` is exactly "the value is not sent".
        let body = wire.body();
        assert_eq!(
            body.get("temperature").is_some(),
            facts["sampling"] != "omitted",
            "{id}: sampling fact {} against body",
            facts["sampling"]
        );
        if !through_responses {
            assert_eq!(body["temperature"], json!(0.25), "{id}");
        }

        // Usage key: the observed reasoning count is the one under the fact's key.
        let key = facts["usage_reasoning_key"].as_str().expect("usage key");
        let marked = key
            .split('.')
            .try_fold(&marked_usage(), |value, part| value.get(part))
            .and_then(serde_json::Value::as_u64)
            .expect("the marked usage carries the fact's key");
        let seen = slot.get().expect("the driver published its observation");
        assert_eq!(seen.reasoning_tokens, Some(marked as u32), "{id}: {key}");

        // Continuation: a tool turn is carried exactly where the fact says.
        assert_eq!(
            continuation_kind("openai", id).is_some(),
            facts["continuation"] != "none",
            "{id}: continuation fact {}",
            facts["continuation"]
        );

        // Effort: Responses carries every level the fact lists, as the fact
        // spells it; Chat carries no reasoning field at all.
        let levels = facts["effort"]["levels"].as_array().expect("levels");
        if through_responses {
            let plan = responses(id).unwrap();
            assert_eq!(
                plan.effort_levels,
                levels
                    .iter()
                    .map(|l| l.as_str().unwrap())
                    .collect::<Vec<_>>()
                    .as_slice(),
                "{id}"
            );
            let high = request(Some(id), 64, None, false).with_reasoning(ReasoningIntent {
                effort: Some(Effort::High),
                if_unsatisfiable: Unsatisfiable::Refuse,
            });
            driver.complete(&high).expect("a listed level");
            assert_eq!(wire.body()["reasoning"]["effort"], "high", "{id}");
        } else {
            assert!(
                body.get("reasoning").is_none() && body.get("reasoning_effort").is_none(),
                "{id}: Chat carried an effort"
            );
        }
    }
}

/// Every spelling of 6.0 the grammar accepts other than the declared id is sent
/// through Chat, so it resolves to the Chat facts and none of the Responses facts.
#[test]
fn every_other_spelling_of_the_6_0_luna_id_resolves_to_the_chat_facts() {
    let profiles = parse(PROFILE_TOML).expect("profile");
    let chat = profiles
        .resolve("openai", "gpt-6.1-luna")
        .expect("6.1")
        .facts;
    for id in [
        "gpt-6.0-luna",
        "gpt-06-luna",
        "gpt-6.00-luna",
        "gpt-06.0-luna",
        "gpt-06.00-luna",
    ] {
        let facts = profiles.resolve("openai", id).expect(id).facts;
        assert!(facts.get("dialect").is_none(), "{id}");
        for key in ["sampling", "usage_reasoning_key", "continuation"] {
            assert_eq!(facts[key], chat[key], "{id}: {key}");
        }
        assert_eq!(facts["continuation"], "none", "{id}");
        assert_eq!(
            facts["usage_reasoning_key"], "completion_tokens_details.reasoning_tokens",
            "{id}"
        );
        assert_ne!(facts["sampling"], "omitted", "{id}");
        assert!(responses(id).is_none(), "{id}");
        assert!(continuation_kind("openai", id).is_none(), "{id}");
    }
}

// ---------------------------------------------------------------------------
// Cache writes, rejection bodies and the budget policy floor.

/// Automatic cache writes are part of the reply's input count (billed once, at
/// the write rate, not as a surcharge): the driver reads the reply's input and
/// output counts, neither drops nor adds the write count, and the guard settles
/// exactly those counts at the reviewed row. The request carries no caching
/// parameter and no retention, so no 12h lifetime is ever asked for.
#[test]
fn cache_writes_inside_the_input_count_are_neither_dropped_nor_double_counted() {
    let plain = json!({"input_tokens": 1000, "output_tokens": 50});
    let writing = json!({
        "input_tokens": 1000, "output_tokens": 50,
        "input_tokens_details": {
            "cached_tokens": 0,
            "cache_write_tokens": 600,
            "cache_write_tokens_details": {"ttl_30m_tokens": 0, "ttl_12h_tokens": 600},
        },
        "output_tokens_details": {"reasoning_tokens": 20},
    });
    let mut spends = Vec::new();
    for usage in [plain, writing] {
        let wire = Wire::new(LUNA);
        wire.set_usage(usage);
        let rig = Rig::new(luna_driver(&wire, KEY));
        let slot = Arc::default();
        let reply = rig
            .guarded
            .complete(&request(None, 64, None, false).with_model_observation(Arc::clone(&slot)))
            .expect("served");
        assert_eq!(
            (reply.usage.input_tokens, reply.usage.output_tokens),
            (1000, 50)
        );
        let seen = slot.get().expect("observation");
        assert_eq!(
            (seen.usage.input_tokens, seen.usage.output_tokens),
            (1000, 50)
        );
        // The settled spend is the reply's counts at the reviewed row, nothing more.
        let (input, output) = price_rows()[LUNA];
        assert_eq!(
            rig.spend(),
            u128::from(1000 * input + 50 * output),
            "settled at something other than the reply's counts"
        );
        spends.push(rig.spend());

        // The body asks for no caching option, retention or service tier.
        let body = wire.body();
        let mut keys: Vec<_> = body.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["input", "max_output_tokens", "model", "store"]);
        assert_eq!(body["store"], false);
    }
    assert_eq!(spends[0], spends[1]);
}

/// A rejection of an ordinary Responses request keeps the status and the
/// validated retry delay and nothing the vendor wrote, for every non-success
/// status, for the Luna default and the Sol models alike.
#[test]
fn a_responses_rejection_withholds_the_vendor_body_for_every_status() {
    const MARKER: &str = "ZEBRA-VENDOR-MARKER acct_42 model gpt-6-luna prompt Answer-with";
    for model in [LUNA, "gpt-6-sol", "gpt-5.6-sol", "gpt-6.1-sol"] {
        for status in [400u16, 401, 403, 404, 422, 429, 500, 503] {
            let wire = Wire::new(model);
            wire.reject(
                status,
                &format!("{{\"error\":{{\"message\":\"{MARKER}\"}}}}"),
                (status == 429).then_some("7"),
            );
            let driver = OpenAiProvider::with_api_key(
                maos_domain::outbound::fixture::policed(wire.clone()),
                "https://api.openai.com".into(),
                model.into(),
                KEY.into(),
            )
            .expect("driver");
            let refused = driver.complete(&request(None, 64, None, false));
            let Err(ProviderError::ProviderRejected {
                status: kept,
                body,
                retry_after_ms,
            }) = &refused
            else {
                panic!("{model} {status}: {refused:?}");
            };
            assert_eq!(*kept, status);
            for text in [body.clone(), format!("{refused:?}")] {
                assert!(
                    !text.contains("ZEBRA")
                        && !text.contains("acct_42")
                        && !text.contains("Answer"),
                    "{model} {status}: {text}"
                );
            }
            assert_eq!(
                *retry_after_ms,
                (status == 429).then_some(7000),
                "{model} {status}"
            );
        }
    }
}

/// A policy that prices the reviewed model below its reviewed row is refused when
/// it is loaded, so no guard exists to dispatch under it; a more conservative
/// row loads; a model without a reviewed row keeps whatever its policy says.
#[test]
fn a_policy_pricing_luna_below_the_reviewed_row_cannot_reach_dispatch() {
    let policy = |model: &str, input: u64, output: u64| {
        BudgetPolicy::parse(
            &json!({
                "version": 1, "delta_ms": 1000, "max_admissions": 20, "max_outstanding": 20,
                "max_attempt_micro_usd": 1_000_000_000u64,
                "prices": [{"provider": "openai", "model": model, "in_micro_per_1k": input,
                            "out_micro_per_1k": output, "max_input_tokens": 20_000,
                            "default": true}],
                "budgets": [{"spirit": SPIRIT, "limit_micro_usd": 100_000_000_000u64}],
            })
            .to_string(),
        )
    };
    let wire = Wire::new(LUNA);
    for (input, output) in [
        (0, 0),
        (0, 750),
        (500, 0),
        (200, 750),
        (499, 750),
        (500, 749),
    ] {
        let refused = policy(LUNA, input, output);
        assert!(refused.is_err(), "{input}/{output} was accepted");
        let message = refused.err().unwrap();
        assert!(!message.contains(LUNA), "{message}");
    }
    // No guard can be built over a refused policy, so the transport is untouched.
    assert_eq!(wire.posts(), 0);
    for (input, output) in [(500, 750), (600, 750), (500, 2000)] {
        policy(LUNA, input, output).unwrap_or_else(|e| panic!("{input}/{output}: {e}"));
    }
    policy(OLD_DEFAULT, 150, 600).expect("a model without a reviewed floor");
    policy("gpt-6-sol", 1, 1).expect("a model without a reviewed floor");
}

// ---------------------------------------------------------------------------
// Budgeted replay refuses an unservable cap before it reserves.

/// The committed cassette replay installed under the provider key `provider`, as the
/// binary installs it under every key.
fn routed(
    replay: maos_bin::cassette_replay::CassetteReplayProvider,
    provider: &str,
) -> Arc<dyn Provider> {
    Arc::new(maos_bin::cassette_replay::RoutedReplay::new(
        Arc::new(replay),
        provider,
    ))
}

fn committed_replay() -> maos_bin::cassette_replay::CassetteReplayProvider {
    let cassette = root().join("crates/maos-journey-test/cassettes/j0/shell-intro.json");
    maos_bin::cassette_replay::CassetteReplayProvider::from_file(&cassette, true)
        .expect("committed cassette")
}

/// Serve a fresh replay of the committed cassette until it refuses, returning how
/// many entries it served; `first` runs against the fresh replay before the loop.
fn served_until_refused(first: impl FnOnce(&Rig)) -> (usize, i64) {
    let rig = Rig::new(routed(committed_replay(), "openai"));
    first(&rig);
    let mut served = 0usize;
    while rig
        .guarded
        .complete(&request(Some(LUNA), 64, None, false))
        .is_ok()
    {
        served += 1;
        assert!(served < 50, "the recording never ran out");
    }
    (served, rig.reservations())
}

/// A request below the Responses minimum is refused by the replay provider at
/// preflight, with an entry available: no reservation row is written and the
/// cursor does not move, so a valid request is then served from the very entry
/// the refused one would have taken.
#[test]
fn a_budgeted_replay_refuses_a_cap_below_the_minimum_before_reserving() {
    let (entries, rows) = served_until_refused(|_| {});
    assert!(entries >= 1);
    assert_eq!(rows, entries as i64, "one reservation per served entry");

    let (after_refusals, rows_after) = served_until_refused(|rig| {
        for cap in [1u32, 8, 15, 128_001] {
            for pinned in [None, Some(LUNA)] {
                let refused = rig.guarded.complete(&request(pinned, cap, None, false));
                assert!(
                    matches!(refused, Err(ProviderError::Serde(_))),
                    "cap {cap}: {refused:?}"
                );
                assert_eq!(rig.reservations(), 0, "cap {cap} reserved");
                assert_eq!(rig.spend(), 0, "cap {cap} spent");
            }
        }
    });
    assert_eq!(
        after_refusals, entries,
        "a refused request moved the cursor"
    );
    assert_eq!(rows_after, rows);
}

/// A first turn or a held continuation presented to a budgeted Luna replay with an
/// unservable cap still gets its typed unsupported-provider outcome, not a cap
/// error that leaves the outcome unset.
#[test]
fn a_continuation_on_a_budgeted_replay_keeps_its_typed_refusal_before_the_cap() {
    use maos_domain::ports::continuation::{
        ContinuationOutcome, ContinuationRefusal, ContinuationRequest,
    };
    for cap in [8u32, 64] {
        let rig = Rig::new(routed(committed_replay(), "openai"));
        let asking = request(Some(LUNA), cap, None, false)
            .with_continuation(ContinuationRequest::first_turn(None, None, Vec::new()));
        assert!(rig.guarded.complete(&asking).is_err());
        assert!(
            matches!(
                asking.continuation().and_then(ContinuationRequest::outcome),
                Some(ContinuationOutcome::Refused(
                    ContinuationRefusal::ProviderUnsupported
                ))
            ),
            "cap {cap}"
        );
        assert_eq!(rig.reservations(), 0, "cap {cap}");
    }
}

/// The Responses minimum belongs to the OpenAI route: the same model spelling
/// installed under another provider key is not refused by it.
#[test]
fn the_responses_minimum_applies_to_the_openai_route_only() {
    let eight = request(Some(LUNA), 8, None, false);
    let openai = routed(committed_replay(), "openai");
    assert!(matches!(
        openai.check_intent(&eight),
        Err(ProviderError::Serde(_))
    ));
    for other in ["ollama", "anthropic", "gemini", "kimi"] {
        let replay = routed(committed_replay(), other);
        replay
            .check_intent(&eight)
            .unwrap_or_else(|e| panic!("{other}: {e:?}"));
        replay
            .complete(&eight)
            .unwrap_or_else(|e| panic!("{other}: {e:?}"));
    }
}

/// An unbudgeted subject dispatches straight to the replay: a new request whose
/// cap the route cannot serve is refused before the cursor moves, so the entry is
/// still there for the valid request that follows.
#[test]
fn a_direct_replay_dispatch_refuses_an_unservable_cap_before_the_cursor_moves() {
    let drain = |replay: &Arc<dyn Provider>| {
        let mut served = 0usize;
        while replay
            .complete(&request(Some(LUNA), 64, None, false))
            .is_ok()
        {
            served += 1;
            assert!(served < 50);
        }
        served
    };
    let entries = drain(&routed(committed_replay(), "openai"));
    assert!(entries >= 1);
    let replay = routed(committed_replay(), "openai");
    for cap in [1u32, 8, 15, 128_001] {
        let refused = replay.complete(&request(Some(LUNA), cap, None, false));
        assert!(matches!(refused, Err(ProviderError::Serde(_))), "{cap}");
    }
    assert_eq!(
        drain(&replay),
        entries,
        "a refused request moved the cursor"
    );
}
