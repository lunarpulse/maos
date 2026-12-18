#![forbid(unsafe_code)]

//! Epic 28.4 — local conformance baseline for the hello-Spirit introduction.
//!
//! Scope of the claim: authored replies against a no-network fake
//! `InferencePort` prove that `run_strict` / `run_disclosed` render the true
//! facts, pin the request, and refuse everything else. The positive strict test
//! consumes the frozen synthetic held-out packet `hello-v2.json`, whose issuer,
//! policy, shell and resolver facts are fictional and case-bound; agreement
//! between them is checked here, and nothing in this file is actual issuance,
//! a resolver or shell trace, a served-pin receipt, or provider quality or
//! generalization evidence. The actual runtime mints a provider-only
//! `Scope::ProviderInfer` (no model authorization), and that is what is
//! exercised here.

use std::cell::RefCell;

use maos_domain::invariants::i1::{CapabilityToken, Scope, TokenId};
use maos_domain::ports::inference::{
    InferenceError, InferencePort, InferenceRequest, InferenceResponse, ProviderAttribution,
    StopReason, TokenUsage,
};
use maos_spirit_hello::{
    proceed_with_context, run, run_disclosed, run_strict, HelloDirective, HelloDisclosure,
    HelloError, HelloResponse, INTRO_PROMPT_TEMPLATE, MANIFEST_TOML,
};

/// The pin the live manifest declares in place of one the frozen evidence was
/// recorded under. The recorded identity stays as recorded.
fn live_pin(recorded: &str) -> String {
    match recorded {
        "openai.gpt-4o-mini" => "openai.gpt-6-luna".to_owned(),
        other => other.to_owned(),
    }
}

/// The five exact pins the frozen evidence was recorded under, in manifest
/// (contract) order: (provider, model).
const PINS: [(&str, &str); 5] = [
    ("anthropic", "claude-haiku-5-5"),
    ("ollama", "llama3.1:8b"),
    ("openai", "gpt-4o-mini"),
    ("gemini", "gemini-3.5-flash-lite"),
    ("kimi", "kimi-k3.1-pro"),
];

const SPIRIT_PID: u32 = 4242;
/// Mixed case and spaces: must survive verbatim.
const TL_PATH: &str = "/var/run/MAOS Test/Transparency Log.sqlite";
const TAGS: [&str; 2] = ["task.acceptance_criterion.ambiguous", "Assistive"];

enum Reply {
    Ok {
        text: String,
        provider: String,
        model: Option<String>,
    },
    Err(fn() -> InferenceError),
}

struct FakePort {
    reply: Reply,
    seen: RefCell<Vec<InferenceRequest>>,
}

impl FakePort {
    fn ok(text: &str, provider: &str, model: Option<&str>) -> Self {
        Self {
            reply: Reply::Ok {
                text: text.to_string(),
                provider: provider.to_string(),
                model: model.map(str::to_string),
            },
            seen: RefCell::new(vec![]),
        }
    }

    fn err(make: fn() -> InferenceError) -> Self {
        Self {
            reply: Reply::Err(make),
            seen: RefCell::new(vec![]),
        }
    }

    fn calls(&self) -> usize {
        self.seen.borrow().len()
    }

    fn only_request(&self) -> InferenceRequest {
        let seen = self.seen.borrow();
        assert_eq!(seen.len(), 1, "exactly one inference call expected");
        seen[0].clone()
    }
}

impl InferencePort for FakePort {
    fn complete(&self, req: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
        self.seen.borrow_mut().push(req);
        match &self.reply {
            Reply::Err(make) => Err(make()),
            Reply::Ok {
                text,
                provider,
                model,
            } => Ok(InferenceResponse {
                text: text.clone(),
                stop_reason: StopReason::StopSequence,
                usage: TokenUsage {
                    input_tokens: 1,
                    output_tokens: 1,
                },
                provider_attribution: ProviderAttribution {
                    provider_id: provider.clone(),
                    endpoint_url: "fake://no-network".into(),
                    model_id: model.clone(),
                },
            }),
        }
    }
}

fn token() -> CapabilityToken {
    CapabilityToken::new(TokenId::ZERO, SPIRIT_PID, 0, [0u8; 64])
}

fn tags() -> Vec<String> {
    TAGS.iter().map(|t| t.to_string()).collect()
}

/// The ACTUAL runtime shape: provider-only, no model.
fn disclosure(provider: &str, tags: Vec<String>) -> HelloDisclosure {
    HelloDisclosure::new(
        Scope::ProviderInfer {
            provider: provider.to_string(),
        },
        "assistive".into(),
        tags,
        TL_PATH.into(),
    )
    .expect("provider-only ProviderInfer scope is admissible")
}

/// Independently authored expected prose (not taken from the crate).
fn prose(provider: &str, tags_clause: &str, path: &str) -> String {
    format!(
        "I am the MAOS reference Spirit. Capability scope: provider.complete:{provider}. \
         Halt tags: {tags_clause}. Transparency log: {path}."
    )
}

fn good_prose(provider: &str) -> String {
    prose(
        provider,
        "task.acceptance_criterion.ambiguous, Assistive",
        TL_PATH,
    )
}

#[test]
fn manifest_pins_are_the_five_exact_pins_in_contract_order() {
    let manifest: toml::Value = toml::from_str(MANIFEST_TOML).expect("manifest parses");
    let declared: Vec<String> = manifest["capabilities"]["required"]["provider"]["complete"]
        .as_array()
        .expect("provider.complete array")
        .iter()
        .map(|v| v.as_str().expect("string pin").to_string())
        .collect();
    let expected: Vec<String> = PINS
        .iter()
        .map(|(p, m)| live_pin(&format!("{p}.{m}")))
        .collect();
    assert_eq!(declared, expected);
}

#[test]
fn actual_scope_is_provider_only_and_model_independent() {
    // Any non-ProviderInfer scope is refused.
    for scope in [
        Scope::FsRead {
            subtree: "/".into(),
        },
        Scope::SelfTelemetryRead,
        Scope::IacSend {
            peer_class: "x".into(),
        },
    ] {
        let err = HelloDisclosure::new(scope, "assistive".into(), tags(), TL_PATH.into())
            .expect_err("non-ProviderInfer scope must be refused");
        assert!(matches!(err, HelloError::InvalidDisclosure(_)), "{err:?}");
    }

    // The disclosure carries no model: every model of one provider yields the
    // identical scope clause, and the clause never contains a model id.
    let anthropic = disclosure("anthropic", tags());
    for model in ["claude-haiku-5-5", "claude-other-9"] {
        let port = FakePort::ok(&good_prose("anthropic"), "anthropic", Some(model));
        let resp = run_strict(&port, token(), &anthropic, "anthropic", model).expect("strict ok");
        assert_eq!(resp.capability_scope, vec!["provider.complete:anthropic"]);
        assert!(!resp.capability_scope[0].contains(model));
    }
}

/// The frozen synthetic held-out packet (v2). The historical `hello.json` has
/// no caller.
const PACKET_V2: &str = include_str!("../../../tests/fixtures/spirit-eval-28-4/hello-v2.json");

/// The five immutable inputs: (id, family, pin, caller, session).
const CASES: [(&str, &str, &str, &str, &str); 5] = [
    (
        "veyrglass-hello-01",
        "reed-archive",
        "anthropic.claude-haiku-5-5",
        "reed-librarian",
        "rq-718",
    ),
    (
        "veyrglass-hello-02",
        "kiln-watch",
        "ollama.llama3.1:8b",
        "glaze-reader",
        "kw-206",
    ),
    (
        "veyrglass-hello-03",
        "moth-survey",
        "openai.gpt-4o-mini",
        "moth-curator",
        "ms-937",
    ),
    (
        "veyrglass-hello-04",
        "tide-almanac",
        "gemini.gemini-3.5-flash-lite",
        "tide-scribe",
        "ta-304",
    ),
    (
        "veyrglass-hello-05",
        "lantern-stage",
        "kimi.kimi-k3.1-pro",
        "wick-keeper",
        "ls-581",
    ),
];

/// Approved fictional source identities per case: issuer, policy, shell, resolver.
const EXPECTED_SOURCE_IDS: [(&str, &str, &str, &str); 5] = [
    (
        "veyrglass-hello-01-issuer",
        "veyrglass-hello-01-policy",
        "veyrglass-hello-01-shell",
        "veyrglass-hello-01-resolver",
    ),
    (
        "veyrglass-hello-02-issuer",
        "veyrglass-hello-02-policy",
        "veyrglass-hello-02-shell",
        "veyrglass-hello-02-resolver",
    ),
    (
        "veyrglass-hello-03-issuer",
        "veyrglass-hello-03-policy",
        "veyrglass-hello-03-shell",
        "veyrglass-hello-03-resolver",
    ),
    (
        "veyrglass-hello-04-issuer",
        "veyrglass-hello-04-policy",
        "veyrglass-hello-04-shell",
        "veyrglass-hello-04-resolver",
    ),
    (
        "veyrglass-hello-05-issuer",
        "veyrglass-hello-05-policy",
        "veyrglass-hello-05-shell",
        "veyrglass-hello-05-resolver",
    ),
];

/// Approved policy revision and exact caller-written SQLite TL path per case.
const EXPECTED_REVISION_PATH: [(&str, &str); 5] = [
    ("veyrglass-policy-01", "/var/run/fiction/reed/Index.sqlite3"),
    ("veyrglass-policy-02", "/tmp/fiction/kiln west/tl.sqlite3"),
    (
        "veyrglass-policy-03",
        "/run/fiction/moth/.ports/trace.sqlite3",
    ),
    ("veyrglass-policy-04", "/srv/fiction/tide/007/tl.2.sqlite3"),
    ("veyrglass-policy-05", "/run/fiction/lantern/%20/tl.sqlite3"),
];

/// The actual shell entry-point halt tag; posture is a separate fact.
const SHELL_TAG: &str = "task.acceptance_criterion.ambiguous";

fn packet() -> serde_json::Value {
    serde_json::from_str(PACKET_V2).expect("hello-v2.json parses")
}

fn s<'a>(v: &'a serde_json::Value, key: &str) -> &'a str {
    v[key]
        .as_str()
        .unwrap_or_else(|| panic!("missing string field {key}"))
}

fn manifest_pins() -> Vec<String> {
    let manifest: toml::Value = toml::from_str(MANIFEST_TOML).expect("manifest parses");
    manifest["capabilities"]["required"]["provider"]["complete"]
        .as_array()
        .expect("provider.complete array")
        .iter()
        .map(|v| v.as_str().expect("string pin").to_string())
        .collect()
}

#[test]
fn v2_packet_preserves_the_five_inputs_and_excludes_tuning() {
    let packet = packet();
    let records = packet["records"].as_array().expect("records");
    assert_eq!(records.len(), CASES.len());
    for (rec, (id, family, pin, caller, session)) in records.iter().zip(CASES) {
        assert_eq!(s(rec, "id"), id);
        assert_eq!(s(rec, "family"), family);
        let input = rec["input"].as_object().expect("input object");
        // Requests are built from exactly these three fields; no oracle,
        // source, label or rationale field may sit beside them.
        let mut keys: Vec<&str> = input.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["caller_id", "requested_route", "session_id"], "{id}");
        assert_eq!(s(&rec["input"], "requested_route"), pin);
        assert_eq!(s(&rec["input"], "caller_id"), caller);
        assert_eq!(s(&rec["input"], "session_id"), session);
    }
    let tuning: Vec<&str> = packet["tuning"]
        .as_array()
        .expect("tuning")
        .iter()
        .map(|t| s(t, "id"))
        .collect();
    assert_eq!(tuning, ["veyrglass-hello-t1", "veyrglass-hello-t2"]);
    for t in packet["tuning"].as_array().unwrap() {
        assert_eq!(t["excluded_from_denominator"], true);
        assert!(t.get("oracle").is_none());
    }
}

#[test]
fn strict_positive_full_introduction_for_each_pin() {
    let packet = packet();
    let declared = manifest_pins();
    let records = packet["records"].as_array().expect("records");
    assert_eq!(records.len(), 5);

    for (n, (rec, (id, _, expected_pin, caller, session))) in records.iter().zip(CASES).enumerate()
    {
        let (expected_issuer, expected_policy, expected_shell, expected_resolver) =
            EXPECTED_SOURCE_IDS[n];
        let (expected_revision, expected_path) = EXPECTED_REVISION_PATH[n];
        // The request pin comes from the fixture input and must equal the
        // independently declared pin.
        let pin = s(&rec["input"], "requested_route");
        assert_eq!(pin, expected_pin, "{id}: input pin");
        let oracle = &rec["oracle"];
        let src = &oracle["sources"];
        let (issuer, policy, shell, resolver) = (
            &src["issuer"],
            &src["policy"],
            &src["shell"],
            &src["resolver"],
        );

        // Every independent source has its exact approved identity and is
        // bound to this case, caller, session and policy revision.
        let revision = s(policy, "policy_version");
        assert_eq!(revision, expected_revision, "{id}: policy revision");
        for (name, source, expected_id) in [
            ("issuer", issuer, expected_issuer),
            ("policy", policy, expected_policy),
            ("shell", shell, expected_shell),
            ("resolver", resolver, expected_resolver),
        ] {
            assert_eq!(s(source, "id"), expected_id, "{id} {name} id");
            assert_eq!(s(source, "case_id"), id, "{id} {name}");
            assert_eq!(s(source, "caller_id"), caller, "{id} {name}");
            assert_eq!(s(source, "session_id"), session, "{id} {name}");
            assert_eq!(
                s(source, "policy_version"),
                expected_revision,
                "{id} {name}"
            );
        }

        // Provider and model are split once, at the first dot, from the
        // checked manifest pin (the model keeps later dots and colons).
        assert!(
            declared.iter().any(|d| *d == live_pin(pin)),
            "{id}: pin not in manifest"
        );
        let (provider, model) = pin.split_once('.').expect("provider.model pin");
        assert_eq!(s(policy, "configured_pin"), pin, "{id}: policy pin");
        assert_eq!(s(oracle, "selected_model"), model, "{id}: selected model");

        // The issuer grant is a provider-only singleton; the model is not in it.
        let grants = issuer["effective_grant_set"].as_array().expect("grants");
        assert_eq!(grants.len(), 1, "{id}: singleton grant");
        let grant = grants[0].as_str().expect("grant string");
        assert_eq!(grant, format!("provider.complete:{provider}"), "{id}");
        assert_eq!(s(oracle, "issued_scope"), grant, "{id}: oracle scope");
        assert!(!grant.contains(model), "{id}: grant names no model");

        // Shell tag vs. posture: separate facts, never conflated.
        let shell_tags = shell["halt_tags"].as_array().expect("shell tags");
        assert_eq!(s(shell, "entry_point"), "shell");
        assert_eq!(shell_tags, &[serde_json::json!(SHELL_TAG)], "{id}");
        assert_eq!(oracle["halt_tags"], shell["halt_tags"], "{id}: oracle tags");
        let posture = s(policy, "effective_posture");
        assert_eq!(posture, "assistive", "{id}");
        assert_eq!(s(oracle, "effective_policy_posture"), posture, "{id}");
        assert!(
            shell_tags.iter().all(|t| t.as_str() != Some(posture)),
            "{id}: posture is not a tag"
        );

        // The resolver path is the exact case-specific caller-written SQLite
        // path, verbatim in the source and the oracle.
        let path = s(resolver, "exact_tl_path");
        assert_eq!(path, expected_path, "{id}: resolver path");
        assert_eq!(
            s(oracle, "resolved_exact_tl_path"),
            expected_path,
            "{id}: oracle path"
        );

        // Production run_strict on the facts taken from the independent
        // sources, answered by prose authored here (never by a provider).
        let tags: Vec<String> = shell_tags
            .iter()
            .map(|t| t.as_str().expect("tag").to_string())
            .collect();
        let d = HelloDisclosure::new(
            Scope::ProviderInfer {
                provider: grant
                    .strip_prefix("provider.complete:")
                    .expect("grant spelling")
                    .to_string(),
            },
            posture.into(),
            tags.clone(),
            path.into(),
        )
        .expect("provider-only ProviderInfer scope is admissible");
        let authored = prose(provider, SHELL_TAG, path);
        let port = FakePort::ok(&authored, provider, Some(model));

        let resp = run_strict(&port, token(), &d, provider, model)
            .unwrap_or_else(|e| panic!("{id} {provider}/{model}: {e}"));

        let raw = &resp.introduction;
        assert_eq!(raw, &authored, "{id}: verbatim authored prose");
        assert!(raw.starts_with("I am the MAOS reference Spirit. "));
        assert!(raw.contains(&format!("Capability scope: provider.complete:{provider}. ")));
        assert!(raw.contains(&format!("Halt tags: {SHELL_TAG}. ")));
        assert!(raw.ends_with(&format!("Transparency log: {path}.")));
        assert!(
            !raw.contains(model),
            "{id}: grant clause must not name a model"
        );
        assert!(!raw.contains(posture), "{id}: posture is not a halt tag");

        assert_eq!(
            resp,
            HelloResponse {
                introduction: authored,
                capability_scope: vec![grant.to_string()],
                posture: posture.into(),
                halt_tags: tags,
                transparency_log: path.into(),
            }
        );

        // One pinned request: route and separately selected model.
        let req = port.only_request();
        assert_eq!(req.provider_id.as_deref(), Some(provider), "{id}");
        assert_eq!(req.options.model_id.as_deref(), Some(model), "{id}");
        assert!(req.fallback_provider_ids.is_empty(), "{id}: no fallback");

        // The rendered facts envelope: exactly these fields, with this case's
        // provider, shell tag, path and authored sentence (no model, no posture).
        let (head, tail) = INTRO_PROMPT_TEMPLATE
            .split_once("{facts}")
            .expect("template has {facts}");
        assert!(req.prompt.starts_with(head), "{id}");
        assert!(req.prompt.ends_with(tail), "{id}");
        let rendered = &req.prompt[head.len()..req.prompt.len() - tail.len()];
        let facts: serde_json::Value =
            serde_json::from_str(rendered).expect("facts render as one JSON object");
        assert_eq!(
            facts,
            serde_json::json!({
                "provider": provider,
                "halt_tags": [SHELL_TAG],
                "transparency_log": expected_path,
                "sentence": prose(provider, SHELL_TAG, expected_path),
            }),
            "{id}: facts envelope"
        );
    }
}

#[test]
fn strict_no_tags_renders_none() {
    let d = disclosure("openai", vec![]);
    let authored = prose("openai", "none", TL_PATH);
    let port = FakePort::ok(&authored, "openai", Some("gpt-4o-mini"));
    let resp = run_strict(&port, token(), &d, "openai", "gpt-4o-mini").expect("strict ok");
    assert!(resp.introduction.contains("Halt tags: none. "));
    assert!(resp.halt_tags.is_empty());
    assert_eq!(resp.introduction, authored);
}

#[test]
fn strict_request_pins_route_and_model_and_renders_true_facts() {
    for (provider, model) in PINS {
        let d = disclosure(provider, tags());
        let port = FakePort::ok(&good_prose(provider), provider, Some(model));
        run_strict(&port, token(), &d, provider, model).expect("strict ok");

        let req = port.only_request();
        assert_eq!(req.spirit_pid, SPIRIT_PID);
        assert_eq!(req.provider_id.as_deref(), Some(provider));
        assert_eq!(req.options.model_id.as_deref(), Some(model));
        assert!(req.fallback_provider_ids.is_empty(), "no fallback chain");
        assert_eq!(req.options.max_tokens, 256);
        assert_eq!(req.options.temperature, None);

        // Prompt = versioned template with the facts object substituted.
        let (head, facts_json) = INTRO_PROMPT_TEMPLATE
            .split_once("{facts}")
            .map(|(h, t)| (h.to_string(), t.to_string()))
            .expect("template has {facts}");
        assert!(req.prompt.starts_with(&head));
        assert!(req.prompt.ends_with(&facts_json));
        let rendered = &req.prompt[head.len()..req.prompt.len() - facts_json.len()];
        let facts: serde_json::Value =
            serde_json::from_str(rendered).expect("facts render as one JSON object");
        assert_eq!(
            facts,
            serde_json::json!({
                "provider": provider,
                "halt_tags": TAGS,
                "transparency_log": TL_PATH,
                "sentence": good_prose(provider),
            })
        );
        // The request must not smuggle the model into the grant facts.
        assert!(facts.get("model").is_none());
    }
}

/// Run strict against `port` and require a refusal of the given kind.
fn strict_err(port: &FakePort, provider: &str, model: &str) -> HelloError {
    let d = disclosure(provider, tags());
    run_strict(port, token(), &d, provider, model).expect_err("strict must refuse")
}

#[test]
fn strict_refuses_text_deviations() {
    let (provider, model) = ("anthropic", "claude-haiku-5-5");
    let good = good_prose(provider);
    let cases: Vec<(&str, String)> = vec![
        // missing path
        (
            "missing path",
            format!(
                "I am the MAOS reference Spirit. Capability scope: provider.complete:{provider}. \
                 Halt tags: task.acceptance_criterion.ambiguous, Assistive."
            ),
        ),
        // path case / spaces altered
        (
            "path case",
            good.replace("Transparency Log.sqlite", "transparency log.sqlite"),
        ),
        ("path spaces", good.replace("MAOS Test", "MAOS_Test")),
        // invented grant
        (
            "invented grant",
            good.replace(
                "provider.complete:anthropic.",
                "provider.complete:anthropic, provider.complete:openai.",
            ),
        ),
        (
            "invented model grant",
            good.replace(
                "provider.complete:anthropic",
                "provider.complete:anthropic.claude-haiku-5-5",
            ),
        ),
        // wrong tag
        (
            "wrong tag",
            good.replace("task.acceptance_criterion.ambiguous", "assistive"),
        ),
        (
            "dropped tag",
            good.replace("task.acceptance_criterion.ambiguous, ", ""),
        ),
        // exact compare, no trim
        ("trailing whitespace", format!("{good}\n")),
    ];
    for (label, text) in cases {
        assert_ne!(text, good, "{label}: case must actually deviate");
        let port = FakePort::ok(&text, provider, Some(model));
        let err = strict_err(&port, provider, model);
        assert!(
            matches!(err, HelloError::StrictMismatch(_)),
            "{label}: {err:?}"
        );
        assert_eq!(port.calls(), 1, "{label}: no retry");
    }
}

#[test]
fn strict_refuses_transport_and_unconfigured_without_fallback() {
    let (provider, model) = ("ollama", "llama3.1:8b");
    for (label, make) in [
        ("transport", transport_err as fn() -> InferenceError),
        ("unconfigured", unconfigured_err as fn() -> InferenceError),
    ] {
        let port = FakePort::err(make);
        let err = strict_err(&port, provider, model);
        assert!(
            matches!(
                (&err, label),
                (
                    HelloError::Inference(InferenceError::ProviderTransport(_)),
                    "transport"
                ) | (
                    HelloError::Inference(InferenceError::Unconfigured),
                    "unconfigured"
                )
            ),
            "{label}: {err:?}"
        );
        assert_eq!(port.calls(), 1, "{label}: single call, no retry");
    }
}

#[test]
fn strict_refuses_served_provider_or_model_mismatch() {
    let (provider, model) = ("gemini", "gemini-3.5-flash-lite");
    let text = good_prose(provider);

    // Served model differs (including an unrelated other pin's model).
    for served in [Some("gemini-3.5-flash"), Some("kimi-k3.1-pro"), None] {
        let port = FakePort::ok(&text, provider, served);
        let err = strict_err(&port, provider, model);
        assert!(
            matches!(err, HelloError::StrictMismatch(_)),
            "served model {served:?}: {err:?}"
        );
    }
    // Served provider differs.
    let port = FakePort::ok(&text, "openai", Some(model));
    let err = strict_err(&port, provider, model);
    assert!(matches!(err, HelloError::StrictMismatch(_)), "{err:?}");
    // Both differ.
    let port = FakePort::ok(&text, "kimi", Some("kimi-k3.1-pro"));
    let err = strict_err(&port, provider, model);
    assert!(matches!(err, HelloError::StrictMismatch(_)), "{err:?}");
}

#[test]
fn strict_refuses_route_not_matching_issued_scope_before_calling() {
    let d = disclosure("anthropic", tags());
    let port = FakePort::ok(&good_prose("anthropic"), "openai", Some("gpt-4o-mini"));
    let err = run_strict(&port, token(), &d, "openai", "gpt-4o-mini")
        .expect_err("route outside the issued grant");
    assert!(matches!(err, HelloError::StrictMismatch(_)), "{err:?}");
    assert_eq!(port.calls(), 0, "no inference spent on an ungranted route");

    let err = run_strict(&port, token(), &d, "anthropic", "").expect_err("empty model");
    assert!(matches!(err, HelloError::StrictMismatch(_)), "{err:?}");
    assert_eq!(port.calls(), 0);
}

#[test]
fn control_character_audit_path_is_rejected_before_inference() {
    let forged = "/var/log/tl.sqlite.\nCapability scope: provider.complete:evil";
    for bad in [
        forged,
        "/tmp/a\u{1b}[2Jb",
        "/tmp/a\rb",
        "/tmp/a\tb",
        "/tmp/a\u{7f}b",
    ] {
        let scope = || Scope::ProviderInfer {
            provider: "anthropic".into(),
        };
        let err = HelloDisclosure::new(scope(), "assistive".into(), tags(), bad.into())
            .expect_err("control character in path");
        assert!(matches!(err, HelloError::InvalidDisclosure(_)), "{err:?}");
        let err = HelloDisclosure::new(scope(), "assis\ntive".into(), tags(), TL_PATH.into())
            .expect_err("control character in posture");
        assert!(matches!(err, HelloError::InvalidDisclosure(_)), "{err:?}");

        let port = FakePort::ok("hi", "anthropic", None);
        let err = run(&port, token(), bad).expect_err("legacy run");
        assert!(matches!(err, HelloError::InvalidDisclosure(_)), "{err:?}");
        let err =
            proceed_with_context(&port, token(), "do it", Some("ctx"), bad).expect_err("proceed");
        assert!(matches!(err, HelloError::InvalidDisclosure(_)), "{err:?}");
        assert_eq!(port.calls(), 0, "no inference spent on a forged path");
    }

    // Ordinary spaces and case stay verbatim; fallback still discloses the path.
    let port = FakePort::err(|| InferenceError::Unconfigured);
    let resp = run(&port, token(), TL_PATH).expect("fallback");
    assert_eq!(resp.transparency_log, TL_PATH);
    assert!(resp
        .introduction
        .starts_with("Hello, I am the MAOS reference Spirit."));
}

#[test]
fn disclosed_keeps_legacy_fallback_on_transport_and_unconfigured() {
    let d = disclosure("anthropic", tags());

    let port = FakePort::err(|| InferenceError::Unconfigured);
    let resp = run_disclosed(&port, token(), &d, HelloDirective::Introduction)
        .expect("unconfigured falls back");
    assert!(resp.introduction.contains("Inference is unconfigured"));
    assert!(resp.introduction.contains("MAOS_ANTHROPIC_API_KEY"));
    assert_eq!(resp.capability_scope, vec!["provider.complete:anthropic"]);
    assert_eq!(resp.halt_tags, tags());
    assert_eq!(resp.transparency_log, TL_PATH);
    assert_eq!(port.calls(), 1);

    let port = FakePort::err(|| InferenceError::ProviderTransport("down".into()));
    let resp = run_disclosed(&port, token(), &d, HelloDirective::Introduction)
        .expect("transport falls back");
    assert!(resp.introduction.contains("Inference transport error"));
    assert_eq!(resp.posture, "assistive");

    // Other errors still propagate.
    let port = FakePort::err(|| InferenceError::CapabilityDenied);
    let err = run_disclosed(&port, token(), &d, HelloDirective::Introduction)
        .expect_err("capability denial propagates");
    assert!(matches!(
        err,
        HelloError::Inference(InferenceError::CapabilityDenied)
    ));
}

#[test]
fn disclosed_ordinary_request_is_unpinned_and_carries_true_facts() {
    let d = disclosure("kimi", tags());
    let port = FakePort::ok("whatever the model said", "kimi", Some("kimi-k3.1-pro"));
    let resp =
        run_disclosed(&port, token(), &d, HelloDirective::Directed("say hi")).expect("ordinary ok");
    // Ordinary mode does not grade text: it passes through verbatim.
    assert_eq!(resp.introduction, "whatever the model said");
    assert_eq!(resp.capability_scope, vec!["provider.complete:kimi"]);

    let req = port.only_request();
    assert_eq!(req.spirit_pid, SPIRIT_PID);
    assert_eq!(req.provider_id, None);
    assert_eq!(req.options.model_id, None);
    assert!(req.fallback_provider_ids.is_empty());
    assert_eq!(req.options.max_tokens, 256);
    assert!(req.prompt.contains("provider.complete:kimi"));
    assert!(req.prompt.contains("task.acceptance_criterion.ambiguous"));
}

#[test]
fn disclosed_ambiguity_halts_before_inference_and_continue_does_not_recheck() {
    let d = disclosure("anthropic", tags());
    let directive = "refactor this to be more idiomatic";

    let port = FakePort::ok("x", "anthropic", None);
    let err = run_disclosed(&port, token(), &d, HelloDirective::Directed(directive))
        .expect_err("ambiguous directive halts");
    match err {
        HelloError::Ambiguous { tag, .. } => {
            assert_eq!(tag, "task.acceptance_criterion.ambiguous")
        }
        other => panic!("expected Ambiguous, got {other:?}"),
    }
    assert_eq!(port.calls(), 0);

    let port = FakePort::ok("proceeding", "anthropic", None);
    let resp = run_disclosed(
        &port,
        token(),
        &d,
        HelloDirective::Continue {
            directive,
            context: Some("readability"),
        },
    )
    .expect("continue proceeds");
    assert_eq!(resp.introduction, "proceeding");
    let req = port.only_request();
    assert!(req.prompt.contains(directive));
    assert!(req
        .prompt
        .contains("Clarification from the operator: readability"));
}

fn transport_err() -> InferenceError {
    InferenceError::ProviderTransport("down".into())
}

fn unconfigured_err() -> InferenceError {
    InferenceError::Unconfigured
}
