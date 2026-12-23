#![forbid(unsafe_code)]
//! Live-leg correction 1 — Claude 5.5 request/response contract and credential
//! redaction in rejection excerpts.
//!
//! Doc facts (platform.claude.com, 2026-11-13): `temperature`/`top_p`/`top_k` are
//! rejected with a 400 on Haiku 5.5 and Sonnet 5.5; both think by default, so a
//! response may lead with `thinking` blocks and a small `max_tokens` can be
//! spent before any text. Haiku 5.5 takes `thinking: disabled` (effort <= high),
//! Sonnet 5.5 takes `thinking: between_tools` instead. See
//! `_bmad-output/implementation-artifacts/live-leg-fixes-evidence/anthropic-5-5-docs.md`.
#[allow(dead_code)]
#[path = "support/wire204.rs"]
mod support;
use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{
    Applied, Degradation, Effort, InferenceOptions, InferenceRequest, ModelObservation,
    ReasoningIntent, StopReason, ThinkingApplied, Unsatisfiable,
};
use maos_domain::ports::io_subsystem::{HttpExchange, IoError};
use maos_domain::ports::IoSubsystemPort;
use maos_providers::{AnthropicProvider, OpenAiProvider, Provider, ProviderError};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use support::MockTransport;

const KEY: &str = "sk-ant-api03-ECHOED-SECRET-VALUE";

fn io(status: u16, body: impl Into<Vec<u8>>) -> Arc<MockTransport> {
    Arc::new(MockTransport {
        recorded: Mutex::default(),
        body: body.into(),
        status,
    })
}

fn ok(content: Value, model: &str) -> Arc<MockTransport> {
    let body = json!({
        "model": model,
        "content": content,
        "stop_reason": "end_turn",
        "usage": { "input_tokens": 11, "output_tokens": 7 }
    });
    io(200, serde_json::to_vec(&body).unwrap())
}

fn request(model: Option<&str>, max_tokens: u32, temperature: Option<f32>) -> InferenceRequest {
    InferenceRequest::new(
        1,
        CapabilityToken::new(TokenId::ZERO, 1, 0, [0; 64]),
        "Answer with one word.".into(),
        InferenceOptions {
            max_tokens,
            temperature,
            model_id: model.map(Into::into),
        },
        None,
        vec![],
    )
}

fn driver(io: Arc<MockTransport>, key: &str) -> AnthropicProvider {
    AnthropicProvider::with_api_key(
        maos_domain::outbound::fixture::policed(io),
        "https://test.invalid".into(),
        "claude-haiku-4-5".into(),
        key.into(),
    )
    .expect("construct anthropic provider")
}

/// The JSON body the driver put on the wire for `req`.
fn wire_body(req: &InferenceRequest) -> Value {
    let io = ok(
        json!([{ "type": "text", "text": "faithful" }]),
        req.options
            .model_id
            .as_deref()
            .unwrap_or("claude-haiku-4-5"),
    );
    driver(io.clone(), KEY).complete(req).expect("complete");
    let recorded = io.recorded.lock().unwrap();
    serde_json::from_slice(&recorded.body).expect("request body is JSON")
}

/// The exact bytes the driver put on the wire for `req`.
fn wire_bytes(req: &InferenceRequest) -> Vec<u8> {
    let io = ok(
        json!([{ "type": "text", "text": "faithful" }]),
        req.options
            .model_id
            .as_deref()
            .unwrap_or("claude-haiku-4-5"),
    );
    driver(io.clone(), KEY).complete(req).expect("complete");
    let recorded = io.recorded.lock().unwrap();
    recorded.body.clone()
}

/// One tab-separated line per case: model id, requested
/// temperature (`0.0`, `0.25` or `none`), `max_tokens`, then the exact body.
/// A fixed input of the previous wire contract; never regenerated from the
/// driver.
const GOLDENS: &str = include_str!("fixtures/anthropic_wire_goldens_31_4.txt");

const TEMPERATURES: [(&str, Option<f32>); 3] =
    [("0.0", Some(0.0)), ("0.25", Some(0.25)), ("none", None)];
const MAX_TOKENS: [u32; 2] = [8, 32_000];

/// Every id in the Anthropic `allowed` list of `xtask/model-currency.toml`,
/// plus the `-YYYYMMDD` snapshot spelling of each undated documented id and
/// the undated spelling of each dated one.
fn admitted_cases() -> Vec<String> {
    const CURRENCY: &str = include_str!("../../../xtask/model-currency.toml");
    let section = CURRENCY
        .split("[providers.anthropic]")
        .nth(1)
        .expect("anthropic provider section");
    let list = section
        .split("allowed = [")
        .nth(1)
        .and_then(|rest| rest.split(']').next())
        .expect("anthropic allowed list");
    let allowed: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
    assert!(allowed.len() >= 14, "{allowed:?}");
    let mut ids: Vec<String> = Vec::new();
    let mut add = |id: String| {
        if !ids.contains(&id) {
            ids.push(id);
        }
    };
    for id in allowed {
        add(id.to_owned());
        match id.rsplit_once('-') {
            Some((base, date)) if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) => {
                add(base.to_owned());
            }
            _ => add(format!("{id}-20261001")),
        }
    }
    ids
}

/// The model ids the reviewed evidence serves on the `2026-10-21` version,
/// written out here so the golden checks never consult the code under test.
const SERVED: [&str; 12] = [
    "claude-fable-5",
    "claude-fable-5-1",
    "claude-opus-4-6",
    "claude-opus-4-7",
    "claude-opus-4-8",
    "claude-opus-5",
    "claude-opus-5-5",
    "claude-sonnet-4-6",
    "claude-sonnet-5",
    "claude-sonnet-5-5",
    "claude-haiku-4-5",
    "claude-haiku-5-5",
];

/// A body as the delta says the new version sends it: the sampling keys
/// deleted, nothing else touched.
fn without_sampling(before: &str) -> String {
    let mut value: Value = serde_json::from_str(before).expect("golden body is JSON");
    let map = value.as_object_mut().expect("golden body is an object");
    for key in ["temperature", "top_p", "top_k"] {
        map.remove(key);
    }
    value.to_string()
}

/// Every golden of the earlier request-plan set: a served id is sent as the golden minus its
/// sampling keys under the new header; any other id is refused before the wire.
#[test]
fn anthropic_2026_goldens_earlier_cases_follow_the_stated_delta_or_are_refused() {
    let mut served = 0usize;
    let mut refused = 0usize;
    for line in GOLDENS.lines() {
        let mut parts = line.splitn(4, '\t');
        let [id, label, max_tokens, body] = [(); 4].map(|()| parts.next().expect("four columns"));
        let temperature = TEMPERATURES
            .iter()
            .find(|(l, _)| *l == label)
            .expect("temperature label")
            .1;
        let req = request(Some(id), max_tokens.parse().unwrap(), temperature);
        let transport = counting(id);
        let result = recording_driver(&transport, KEY).complete(&req);
        if SERVED.contains(&id) {
            result.expect(id);
            assert_eq!(transport.calls(), 1, "{id}");
            let sent = transport.sent();
            assert_eq!(sent.version, "2026-10-21", "{id}");
            assert_eq!(
                String::from_utf8(sent.body).expect("utf-8"),
                without_sampling(body),
                "{id} t={label} max_tokens={max_tokens}"
            );
            served += 1;
        } else {
            assert!(
                matches!(result, Err(ProviderError::ModelPinRefused)),
                "{id}: {result:?}"
            );
            assert_eq!(transport.calls(), 0, "{id} reached the transport");
            refused += 1;
        }
    }
    assert_eq!((served, refused), (72, 90));
}

/// The before-set against the committed after-set: the after file is the
/// before file with the header flipped and the sampling keys deleted, line for
/// line, and the live driver sends exactly those bytes. Cases whose model is
/// not served have no after line and are refused with no request sent.
#[test]
fn anthropic_2026_goldens_after_bytes_are_the_before_bytes_by_the_stated_delta() {
    let before = std::fs::read_to_string("tests/fixtures/anthropic_wire_before_33_3.txt")
        .expect("before goldens");
    let after = std::fs::read_to_string("tests/fixtures/anthropic_wire_after_33_3.txt")
        .expect("after goldens");
    let mut after_lines = after.lines();
    assert!(after_lines.next().is_some_and(|h| h.starts_with("# ")));
    let mut after_lines = after_lines.peekable();
    let mut sent_cases = 0usize;
    let mut refused_cases = 0usize;
    for line in before.lines().skip(1) {
        let [id, temperature, effort, cap, version, body] = {
            let mut parts = line.splitn(6, '\t');
            [(); 6].map(|()| parts.next().expect("six columns"))
        };
        assert_eq!(version, "2023-06-01", "{id}");
        let (t, e) = case_intent(temperature, effort);
        let req = intent_request(
            id,
            cap.parse().unwrap(),
            t,
            e,
            Unsatisfiable::DegradeAndRecord,
        );
        let transport = counting(id);
        let result = recording_driver(&transport, KEY).complete(&req);
        if SERVED.contains(&id) {
            let derived = [
                id,
                temperature,
                effort,
                cap,
                "2026-10-21",
                &without_sampling(body),
            ]
            .join("\t");
            assert_eq!(after_lines.next(), Some(derived.as_str()), "{id}");
            result.expect(id);
            assert_eq!(transport.calls(), 1, "{id}");
            let sent = transport.sent();
            let live = [
                id,
                temperature,
                effort,
                cap,
                sent.version.as_str(),
                &String::from_utf8(sent.body).expect("utf-8"),
            ]
            .join("\t");
            assert_eq!(live, derived, "{id} {temperature} {effort} {cap}");
            sent_cases += 1;
        } else {
            assert!(
                matches!(result, Err(ProviderError::ModelPinRefused)),
                "{id}: {result:?}"
            );
            assert_eq!(transport.calls(), 0, "{id} reached the transport");
            refused_cases += 1;
        }
    }
    assert_eq!(after_lines.next(), None, "the after file has extra lines");
    assert_eq!((sent_cases, refused_cases), (324, 54));
}

fn case_intent(temperature: &str, effort: &str) -> (Option<f32>, Option<Effort>) {
    let t = match temperature {
        "none" => None,
        other => Some(other.parse().expect("temperature")),
    };
    let e = match effort {
        "default" => None,
        "off" => Some(Effort::Off),
        "high" => Some(Effort::High),
        other => panic!("effort label {other}"),
    };
    (t, e)
}

fn intent_request(
    model: &str,
    max_tokens: u32,
    temperature: Option<f32>,
    effort: Option<Effort>,
    if_unsatisfiable: Unsatisfiable,
) -> InferenceRequest {
    request(Some(model), max_tokens, temperature).with_reasoning(ReasoningIntent {
        effort,
        if_unsatisfiable,
    })
}

/// What one POST carried.
struct Sent {
    version: String,
    body: Vec<u8>,
}

/// Answers every POST with a valid reply for `model`, counting calls and
/// keeping the last request's version header and body.
struct Counting {
    calls: AtomicUsize,
    sent: Mutex<Option<Sent>>,
    reply: Vec<u8>,
}

impl Counting {
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn sent(&self) -> Sent {
        self.sent
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .expect("a request was sent")
    }
}

impl IoSubsystemPort for Counting {
    fn http_get(&self, _: &str) -> Result<Vec<u8>, IoError> {
        panic!("unexpected GET")
    }
    fn http_post(&self, _: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
        panic!("the driver posts through the exchange")
    }
    fn http_post_exchange(
        &self,
        _: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        _: &str,
    ) -> Result<HttpExchange, IoError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let version = headers
            .iter()
            .find(|(name, _)| *name == "anthropic-version")
            .map(|(_, value)| (*value).to_owned())
            .expect("the version header is always sent");
        *self.sent.lock().unwrap_or_else(|e| e.into_inner()) = Some(Sent {
            version,
            body: body.to_vec(),
        });
        Ok(HttpExchange {
            status: 200,
            body: self.reply.clone(),
            header: None,
        })
    }
}

fn counting(model: &str) -> Arc<Counting> {
    let reply = json!({
        "id": "msg_01",
        "model": model,
        "content": [{ "type": "text", "text": "faithful" }],
        "stop_reason": "end_turn",
        "usage": { "input_tokens": 11, "output_tokens": 7 }
    });
    Arc::new(Counting {
        calls: AtomicUsize::new(0),
        sent: Mutex::default(),
        reply: serde_json::to_vec(&reply).expect("reply"),
    })
}

#[test]
fn sampling_parameters_are_never_sent_to_a_served_model() {
    for model in SERVED {
        for temperature in [Some(0.0), Some(0.25), Some(1.0), None] {
            let body = wire_body(&request(Some(model), 256, temperature));
            for param in ["temperature", "top_p", "top_k"] {
                assert!(body.get(param).is_none(), "{model} must not carry {param}");
            }
            assert_eq!(body["model"], model);
            assert_eq!(body["max_tokens"], 256);
        }
    }
}

#[test]
fn ids_the_profile_cannot_resolve_are_refused_before_the_wire() {
    for model in [
        // No family grammar covers these, or they sit below the family
        // baseline.
        "claude-3-haiku-20240307",
        "claude-3-5-haiku-20241022",
        "claude-sonnet-4-5-20250929",
        "some-unknown-model",
        "claude-sonnet-5-5-preview",
        "sonnet-5-5",
        // Mythos has no reviewed profile family, so none is served.
        "claude-mythos-5-2",
        "claude-mythos-5-1",
        "claude-mythos-5",
        "claude-mythos-preview",
        "claude-mythos-5-3",
    ] {
        let io = ok(json!([{ "type": "text", "text": "never" }]), model);
        let refused = driver(io.clone(), KEY)
            .complete(&request(Some(model), 256, Some(0.25)))
            .expect_err(model);
        assert!(
            matches!(refused, ProviderError::ModelPinRefused),
            "{model}: {refused:?}"
        );
        assert!(
            io.recorded.lock().unwrap().url.is_empty(),
            "{model} must not reach the transport"
        );
    }
}

#[test]
fn the_judge_shaped_call_builds_the_documented_sonnet_5_5_request() {
    // `distill_replay::judge_request`: max_tokens 8, temperature 0.0, wire model
    // pinned in `options.model_id`.
    let body = wire_body(&request(Some("claude-sonnet-5-5"), 8, Some(0.0)));
    assert_eq!(
        body,
        json!({
            "model": "claude-sonnet-5-5",
            "max_tokens": 8,
            "messages": [{ "role": "user", "content": "Answer with one word." }],
            "thinking": { "type": "between_tools" }
        })
    );
}

#[test]
fn haiku_5_5_turns_thinking_off_with_disabled() {
    let body = wire_body(&request(Some("claude-haiku-5-5"), 256, Some(0.0)));
    assert_eq!(body["thinking"], json!({ "type": "disabled" }));
    assert_eq!(body["max_tokens"], 256);
}

#[test]
fn a_thinking_first_response_parses_to_the_text() {
    let io = ok(
        json!([
            { "type": "thinking", "thinking": "", "signature": "sig" },
            { "type": "redacted_thinking", "data": "opaque" },
            { "type": "text", "text": "faith" },
            { "type": "text", "text": "ful" }
        ]),
        "claude-sonnet-5-5",
    );
    let response = driver(io, KEY)
        .complete(&request(Some("claude-sonnet-5-5"), 8, Some(0.0)))
        .expect("text after thinking");
    assert_eq!(response.text, "faithful");
    assert!(matches!(response.stop_reason, StopReason::StopSequence));
    assert_eq!(response.usage.input_tokens, 11);
    assert_eq!(response.usage.output_tokens, 7);
    assert_eq!(
        response.provider_attribution.model_id.as_deref(),
        Some("claude-sonnet-5-5")
    );
}

#[test]
fn a_thinking_only_reply_cut_off_at_the_cap_is_an_incomplete_answer_with_its_usage() {
    // `max_tokens` spent on thinking: the documented small-budget case. The
    // exchange was billed, so the answer comes back with its usage and no text.
    let body = json!({
        "content": [
            { "type": "thinking", "thinking": "", "signature": "sig" },
            { "type": "redacted_thinking", "data": "opaque" }
        ],
        "model": "claude-sonnet-5-5",
        "stop_reason": "max_tokens",
        "usage": { "input_tokens": 5, "output_tokens": 8 }
    });
    let response = driver(io(200, serde_json::to_vec(&body).unwrap()), KEY)
        .complete(&request(Some("claude-sonnet-5-5"), 8, None))
        .expect("a cut-off thinking-only reply is an answer");
    assert_eq!(response.text, "");
    assert!(matches!(response.stop_reason, StopReason::MaxTokens));
    assert_eq!(
        (response.usage.input_tokens, response.usage.output_tokens),
        (5, 8)
    );
}

#[test]
fn a_response_without_a_text_block_is_a_typed_error_naming_the_block_types() {
    // A thinking-only reply that ended on its own has no answer to return.
    let body = json!({
        "content": [
            { "type": "thinking", "thinking": "", "signature": "sig" },
            { "type": "redacted_thinking", "data": "opaque" }
        ],
        "stop_reason": "end_turn",
        "usage": { "input_tokens": 5, "output_tokens": 8 }
    });
    let error = driver(io(200, serde_json::to_vec(&body).unwrap()), KEY)
        .complete(&request(Some("claude-sonnet-5-5"), 8, None))
        .expect_err("no text block");
    let ProviderError::Serde(message) = &error else {
        panic!("a text-less 200 is a malformed response, got {error:?}");
    };
    for needle in [
        "no text content block",
        "thinking",
        "redacted_thinking",
        "end_turn",
    ] {
        assert!(message.contains(needle), "{needle} missing from {message}");
    }
    // Also: an empty content array and a missing one stay typed.
    for content in [json!({ "content": [] }), json!({})] {
        let result = driver(io(200, serde_json::to_vec(&content).unwrap()), KEY)
            .complete(&request(None, 8, None));
        assert!(matches!(result, Err(ProviderError::Serde(_))));
    }
}

// ---- Rejection excerpts: detect a credential echo and withhold the whole body ----

const LONG: &str = "sk-live-secret-0123456789";
const ECHO: &str = "[body withheld: credential echo detected]";

/// The ASCII-alphanumeric characters of `text`, in order.
fn skel(text: &str) -> String {
    text.chars().filter(char::is_ascii_alphanumeric).collect()
}

/// Every `char` of `text` as `\uXXXX`.
fn u_escape(text: &str) -> String {
    text.chars()
        .map(|c| format!("\\u{:04x}", c as u32))
        .collect()
}

/// The 401 rejection (and its excerpt) when the vendor answers `body` to a
/// request authenticated by `x-api-key: key`.
fn rejected_echo(key: &str, body: impl Into<Vec<u8>>) -> (ProviderError, String) {
    let error = driver(io(401, body), key)
        .complete(&request(None, 8, None))
        .expect_err("401");
    let ProviderError::ProviderRejected {
        status: 401, body, ..
    } = &error
    else {
        panic!("expected ProviderRejected 401, got {error:?}");
    };
    let body = body.clone();
    (error, body)
}

/// The key's skeleton is in none of `Display`, `Debug` and `body`.
fn assert_key_gone(error: &ProviderError, body: &str, key: &str) {
    let key = skel(key);
    for rendered in [error.to_string(), format!("{error:?}"), body.to_owned()] {
        assert!(!skel(&rendered).contains(&key), "{key} in {rendered}");
    }
}

/// `body` is an echo: the whole excerpt is withheld, the status survives.
fn echoed(key: &str, body: impl Into<Vec<u8>>) {
    let (error, text) = rejected_echo(key, body);
    assert_eq!(text, ECHO);
    assert_key_gone(&error, &text, key);
}

/// The excerpt of a body that is NOT an echo: readable, not withheld.
fn readable(key: &str, body: impl Into<Vec<u8>>) -> String {
    let (error, text) = rejected_echo(key, body);
    assert!(!text.contains("withheld"), "{text}");
    assert_key_gone(&error, &text, key);
    text
}

#[test]
fn an_echoed_credential_withholds_the_whole_excerpt_and_keeps_the_status() {
    let echo = format!(
        r#"{{"type":"error","error":{{"type":"authentication_error","message":"invalid x-api-key: {KEY}"}}}}"#
    );
    echoed(KEY, echo);
    echoed(KEY, format!("upstream 401: bad key {KEY} (not json)"));
    // The echo straddling the 512-byte cut is found before any truncation.
    echoed(KEY, format!("{}{KEY} and more", "x".repeat(504)));
}

#[test]
fn an_ordinary_vendor_error_stays_readable() {
    let vendor = r#"{"type":"error","error":{"type":"invalid_request_error","message":"temperature: unsupported"}}"#;
    let text = readable(KEY, vendor);
    assert!(text.contains("invalid_request_error"), "{text}");
    assert!(text.contains("temperature: unsupported"), "{text}");
    assert_eq!(
        text,
        serde_json::from_str::<Value>(vendor).unwrap().to_string()
    );
    // Quoting a benign header value is not an echo.
    let text = readable(KEY, r#"{"message":"anthropic-version 2026-10-21 json"}"#);
    assert!(text.contains("2026-10-21"), "{text}");
    // Neither is control-bearing prose.
    assert_eq!(readable(KEY, "bad\n\tgateway\u{0}\u{7f}"), "bad  gateway  ");
}

#[test]
fn a_masked_vendor_echo_does_not_match_and_stays_readable() {
    let text = readable(
        LONG,
        r#"{"error":{"message":"invalid key sk-liv***789 for this org"}}"#,
    );
    assert!(text.contains("sk-liv***789"), "{text}");
    assert!(text.contains("for this org"), "{text}");
}

#[test]
fn control_characters_never_reassemble_a_split_credential() {
    let (left, right) = LONG.split_at(8);
    for control in [
        "\n", "\r", "\t", "\u{0}", "\u{1b}", "\u{7f}", "\u{85}", "\r\n", "\n\n\n",
    ] {
        // A real control between the halves in plain text is an echo; in a
        // raw (therefore unparsable) JSON string the body is withheld.
        echoed(LONG, format!("bad {left}{control}{right} end"));
        let (error, text) =
            rejected_echo(LONG, format!(r#"{{"message":"{left}{control}{right}"}}"#));
        assert!(text.starts_with("[body withheld: "), "{text}");
        assert_key_gone(&error, &text, LONG);
        // The same as a JSON escape inside a string, an object key and an array.
        let split = format!("{left}{}{right}", u_escape(control));
        echoed(LONG, format!(r#"{{"{split}":"{split}","l":["{split}"]}}"#));
    }
}

#[test]
fn separators_and_punctuation_never_hide_a_credential() {
    for text in [
        "sk-live- secret-0123456789",
        "sk live secret 0123456789",
        "s.k:l/i,v;e|s*e(c)r[e]t{0}1~2'3\"4#5@6!7?8_9",
        "[sk-live-][secret-0123456789]",
        "s k - l i v e - s e c r e t - 0 1 2 3 4 5 6 7 8 9",
    ] {
        echoed(LONG, format!("bad {text} end"));
        echoed(
            LONG,
            format!(r#"{{"error":{{"message":"{}"}}}}"#, text.replace('"', "'")),
        );
    }
    // Split across JSON strings, a key and its value, and array items.
    for body in [
        r#"["sk-live-","secret-0123456789"]"#,
        r#"{"sk-live-":"secret-0123456789"}"#,
        r#"{"a":"sk-live-","b":7,"c":"secret-0123456789"}"#,
    ] {
        echoed(LONG, body);
    }
}

#[test]
fn a_credential_split_across_fields_is_found_in_document_order() {
    // Review 5 P2 (verbatim): member names sort opposite to credential order.
    echoed(
        "sk-ant-api03-ECHOED-SECRET-VALUE",
        r#"{"prefix":"sk-ant-api03-","credential":"ECHOED-SECRET-VALUE"}"#,
    );
    // Review 5 P2 (verbatim): the tail is a JSON number.
    echoed(LONG, r#"{"a":"sk-live-secret-0","b":123456789}"#);
    // Nested objects and arrays, the later piece under the smaller key.
    echoed(
        LONG,
        r#"{"z":{"q":["sk-live-",{"m":"secret-"}]},"a":{"b":"0123456789"}}"#,
    );
    // Number pieces nested in an array, split across several fields.
    echoed(
        LONG,
        r#"{"z":["sk-live-secret-",[0,12345]],"a":{"b":6789}}"#,
    );
    // Unrelated numbers, booleans and nulls between string pieces.
    echoed(
        LONG,
        r#"{"z":"sk-live-","n":1,"y":"secret-","c":2.5,"d":true,"e":null,"a":"0123456789"}"#,
    );
    // Escaped pieces are decoded too.
    echoed(
        LONG,
        r#"{"z":"sk-liv\u0065-secret-","y":"0","a":123456789}"#,
    );
    // Not an echo: the pieces never form the credential.
    let text = readable(LONG, r#"{"z":"sk-live-","a":"secret-9876543210"}"#);
    assert!(text.contains("secret-9876543210"), "{text}");
}

#[test]
fn json_escapes_of_the_credential_are_decoded_before_matching() {
    let key = "sk-a/b-0123456789ab";
    echoed(
        key,
        r#"{"error":{"message":"invalid key sk-a\/b-0123456789ab"}}"#,
    );
    let all = u_escape(key);
    echoed(
        key,
        format!(r#"{{"error":{{"message":"invalid key {all}"}}}}"#),
    );
    // `/` as `\/`, `"` as `\"`, `\` as `\\`, `s`/`k` and `d` as `\u`, rest literal.
    let key = "sk-a/b\"c\\dEFGHIJKLMN";
    let mixed = r#"\u0073\u006b-a\/b\"c\\\u0064EFGHIJKLMN"#;
    echoed(key, format!(r#"{{"{mixed}":"x"}}"#));
    echoed(key, format!(r#"{{"error":{{"message":"bad {mixed}"}}}}"#));
    echoed(key, format!(r#"["{mixed}"]"#));
}

#[test]
fn a_duplicate_json_member_cannot_smuggle_the_credential() {
    let key = "sk-a/b-0123456789ab";
    // The parser keeps the last duplicate, but the document-order walk still
    // sees the discarded echo: withheld (a false positive costs only the
    // excerpt), and never rendered either way.
    echoed(
        key,
        r#"{"message":"sk-a\u002fb-0123456789ab","message":"denied"}"#,
    );
    // A duplicate that does not echo renders as the kept (last) member.
    let text = readable(key, r#"{"message":"x","message":"denied"}"#);
    assert_eq!(text, r#"{"message":"denied"}"#);
    // A kept duplicate that echoes withholds the excerpt.
    echoed(
        key,
        r#"{"message":"denied","message":"sk-a\u002fb-0123456789ab"}"#,
    );
    echoed(
        key,
        r#"{"sk-a\u002fb-0123456789ab":1,"e":{"m":"x","m":"sk-a\/b-0123456789ab"}}"#,
    );
}

#[test]
fn replacement_markers_cannot_reconstruct_a_credential() {
    // Review 4 P2: `REDACTED]0123456789` inside the old marker `[REDACTED]`.
    let key = "REDACTED]0123456789";
    echoed(key, "bad REDACTED]01234567890123456789");
    echoed(key, "bad [REDACTED]0123456789");
    readable(key, "bad [REDACTED] 9876");
}

#[test]
fn a_bearer_token_and_its_header_value_are_both_credentials() {
    let key = r#"sk-oai"quote\slash-0123456789"#;
    let escaped = serde_json::to_string(key).unwrap();
    let escaped = escaped.trim_matches('"');
    let provider = |echo: String| {
        OpenAiProvider::with_api_key(
            maos_domain::outbound::fixture::policed(io(401, echo)),
            "https://test.invalid".into(),
            "gpt-4o-mini".into(),
            key.into(),
        )
        .expect("construct openai provider")
    };
    for echo in [
        // Valid JSON echoing the token, and `Authorization: Bearer <token>`.
        format!(r#"{{"error":{{"message":"bad key {escaped} / Bearer {escaped}"}}}}"#),
        format!(r#"{{"error":{{"message":"Authorization: Bearer {escaped}"}}}}"#),
        // Not JSON (a raw quote inside a string) and carrying a backslash.
        format!(r#"{{"error":{{"message":"bad key {escaped} / Bearer {key}"}}}}"#),
        format!("Bearer {key}"),
        format!("token {}{}", &key[..10], &key[10..]),
    ] {
        let error = provider(echo)
            .complete(&request(None, 8, None))
            .expect_err("401");
        let ProviderError::ProviderRejected {
            status: 401, body, ..
        } = &error
        else {
            panic!("{error:?}");
        };
        assert!(body.starts_with("[body withheld: "), "{body}");
        assert_key_gone(&error, body, key);
        assert_key_gone(&error, body, &format!("Bearer {key}"));
    }
    // An unrelated vendor error stays readable.
    let error = provider(r#"{"error":{"message":"rate"}}"#.into())
        .complete(&request(None, 8, None))
        .expect_err("401");
    assert!(
        matches!(&error, ProviderError::ProviderRejected { body, .. } if body == r#"{"error":{"message":"rate"}}"#),
        "{error:?}"
    );
}

#[test]
fn weak_credentials_withhold_the_excerpt_and_keep_the_status() {
    let weak = |key: &str, body: String| {
        let (_, text) = rejected_echo(key, body);
        assert!(
            text.starts_with("[body withheld: ") && text.contains("too weak"),
            "{text}"
        );
        assert!(text.len() < 100, "{text}");
    };
    // The skeleton (alphanumerics only) is what must reach 16.
    for key in [
        "E",
        "k",
        "abcdefghijklmno",
        "0123456789abcde",
        "a-b-c-d-e-f-g-h-i-j-k-l-m-n-o",
        "!!!!!!!!!!!!!!!!!!!!!!!!!!!!!!",
    ] {
        weak(key, format!(r#"{{"message":"bad {key}"}}"#));
        weak(key, format!("bad {key}"));
    }
    // The Bearer token is checked as well as the whole header value.
    let driver = OpenAiProvider::with_api_key(
        maos_domain::outbound::fixture::policed(io(401, "bad token")),
        "https://test.invalid".into(),
        "gpt-4o-mini".into(),
        "short-token".into(),
    )
    .expect("construct openai provider");
    let error = driver.complete(&request(None, 8, None)).expect_err("401");
    assert!(
        matches!(&error, ProviderError::ProviderRejected { status: 401, body, .. }
            if body.starts_with("[body withheld: ") && body.contains("too weak")),
        "{error:?}"
    );
    // 16 alphanumerics is enough: no echo reads, an echo withholds.
    assert_eq!(readable("abcdefghijklmnop", "bad"), "bad");
    echoed("abcdefghijklmnop", "bad abcdefghijklmnop");
}

#[test]
fn large_bodies_are_linear_and_bounded() {
    let started = std::time::Instant::now();
    // A one-character credential is withheld before anything is scanned.
    let (_, text) = rejected_echo("E", "E".repeat(1 << 20));
    assert!(text.contains("too weak") && text.len() < 100, "{text}");
    // A 16-byte credential's own character a MiB times over is an echo.
    let key = "DDDDDDDDDDDDDDDD";
    echoed(key, "D".repeat(1 << 20));
    echoed(key, format!(r#"{{"message":"{}"}}"#, "D".repeat(1 << 20)));
    // A MiB with no echo is rendered and cut at 512 bytes.
    let text = readable(key, format!(r#"["{}"]"#, "xy ".repeat(1 << 18)));
    assert_eq!(text.len(), 512, "{text}");
    assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
}

#[test]
fn unsafe_to_render_bodies_and_credentials_are_withheld() {
    // A number-like credential echoed as a JSON number.
    echoed("12345678901234567890", r#"{"n":12345678901234567890}"#);
    // A body at the transport cap may be truncated.
    let (_, text) = rejected_echo(LONG, vec![b'x'; 10 * 1024 * 1024]);
    assert!(text.contains("size cap"), "{text}");
    // Not JSON but carrying an escape this code cannot decode (`\u`, `\n`).
    for body in [
        r#"{"m":"\ud800 sk-live-\u0073ecret-0123456789"}"#,
        r#"{"m":"\u0073k-live-secret-0123456789"#,
        r#"{"m":"sk-live-\nsecret-0123456789"#,
    ] {
        let (error, text) = rejected_echo(LONG, body);
        assert!(text.starts_with("[body withheld: "), "{text}");
        assert_key_gone(&error, &text, LONG);
    }
    // A truncated JSON body cannot be walked: withheld even without an echo
    // (the status survives), with or without a backslash.
    for body in [
        r#"{"m":"cut off"#.to_owned(),
        format!(r#"{{"m":"{LONG} cut off"#),
        r#"  ["a","b"#.to_owned(),
    ] {
        let (error, text) = rejected_echo(LONG, body);
        assert_eq!(text, UNPARSABLE_JSON);
        assert_key_gone(&error, &text, LONG);
    }
}

const UNPARSABLE_JSON: &str = "[body withheld: unparsable JSON body]";

#[test]
fn json_nested_past_the_recursion_limit_is_withheld() {
    // 200 nested arrays around the document-order split `a` + `b`: valid JSON,
    // over serde_json's recursion limit, no backslash.
    let body = format!(
        r#"{}{{"a":"sk-live-secret-0","b":123456789}}{}"#,
        "[".repeat(200),
        "]".repeat(200)
    );
    let (error, text) = rejected_echo(LONG, body);
    assert_eq!(text, UNPARSABLE_JSON);
    assert_key_gone(&error, &text, LONG);
    // The same split inside the depth bound is still found by the walk.
    echoed(
        LONG,
        format!(
            r#"{}{{"a":"sk-live-secret-0","b":123456789}}{}"#,
            "[".repeat(50),
            "]".repeat(50)
        ),
    );
}

#[test]
fn non_json_error_pages_stay_readable() {
    let text = readable(LONG, "<html>502 Bad Gateway</html>");
    assert_eq!(text, "<html>502 Bad Gateway</html>");
}

// ---- Request goldens: header and body bytes of the previous wire contract, held by digest ----

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// SHA-256 of each previous-contract golden file exactly as committed. The
/// files are fixed inputs: the served-version goldens are checked against them
/// by a stated delta and nothing regenerates them from the driver.
const BEFORE_SHA256: [(&str, &str); 2] = [
    (
        "anthropic_wire_goldens_31_4.txt",
        "e98e6e1d892fa785ad9e6b6dade3865b020f68b0952ace1678915f1d9b736802",
    ),
    (
        "anthropic_wire_before_33_3.txt",
        "8a133a90811a624e5131a0eae1dfe3b69bd5367dfb68d21d692bf48c9a886e8e",
    ),
];

#[test]
fn anthropic_2026_goldens_before_files_are_the_committed_bytes() {
    for (name, digest) in BEFORE_SHA256 {
        let bytes = std::fs::read(format!("tests/fixtures/{name}")).expect("golden file");
        assert_eq!(
            sha256_hex(&bytes),
            digest,
            "{name}: a before golden changed"
        );
    }
}

// ---- The 2026-10-21 version: bounded coverage, applied record, early refusal ----

const PROMPT: &str = "PROMPT-TEXT-MARKER";

fn recording_driver(transport: &Arc<Counting>, credential: &str) -> AnthropicProvider {
    AnthropicProvider::with_api_key(
        maos_domain::outbound::fixture::policed(transport.clone()),
        "https://test.invalid".into(),
        "claude-haiku-4-5".into(),
        credential.into(),
    )
    .expect("driver")
}

/// All four entry points, in the order the host uses them.
fn entry_points(
    driver: &AnthropicProvider,
    req: &InferenceRequest,
) -> [Result<(), ProviderError>; 4] {
    [
        driver.complete(req).map(drop),
        driver.complete_recorded(req).map(drop),
        driver.check_intent(req),
        driver.check_recording(req),
    ]
}

fn pinned(
    model: &str,
    max_tokens: u32,
    temperature: Option<f32>,
    effort: Option<Effort>,
    if_unsatisfiable: Unsatisfiable,
) -> InferenceRequest {
    let mut req = intent_request(model, max_tokens, temperature, effort, if_unsatisfiable);
    req.prompt = PROMPT.into();
    req
}

#[test]
fn anthropic_version_2026_10_21_header_is_sent_on_both_completion_paths() {
    for model in SERVED {
        let req = pinned(
            model,
            256,
            Some(0.25),
            None,
            Unsatisfiable::DegradeAndRecord,
        );
        let live = counting(model);
        recording_driver(&live, KEY).complete(&req).expect(model);
        let recorded = counting(model);
        recording_driver(&recorded, KEY)
            .complete_recorded(&req)
            .expect(model);
        for transport in [live, recorded] {
            assert_eq!(transport.calls(), 1, "{model}");
            let sent = transport.sent();
            assert_eq!(sent.version, "2026-10-21", "{model}");
            let body: Value = serde_json::from_slice(&sent.body).expect("JSON");
            for param in ["temperature", "top_p", "top_k"] {
                assert!(body.get(param).is_none(), "{model}: {param}");
            }
        }
    }
}

/// The applied record, one live call, for a covered model.
fn applied_for(
    model: &str,
    max_tokens: u32,
    temperature: Option<f32>,
    effort: Option<Effort>,
) -> maos_domain::ports::inference::AppliedParams {
    let transport = counting(model);
    let slot: Arc<OnceLock<ModelObservation>> = Arc::default();
    let req = pinned(
        model,
        max_tokens,
        temperature,
        effort,
        Unsatisfiable::DegradeAndRecord,
    )
    .with_model_observation(Arc::clone(&slot));
    recording_driver(&transport, KEY)
        .complete(&req)
        .expect(model);
    let observation = slot.get().expect("the driver published an observation");
    let Applied::Recorded(applied) = &observation.applied else {
        panic!("{model}: not recorded");
    };
    applied.clone()
}

#[test]
fn anthropic_version_2026_10_21_applied_record_says_the_temperature_was_not_sent() {
    for model in SERVED {
        for temperature in [0.0, 0.25] {
            let applied = applied_for(model, 4096, Some(temperature), None);
            assert_eq!(
                applied.degradations,
                vec![Degradation::SamplingNotSent],
                "{model} {temperature}"
            );
            assert!(!applied.greedy_applied, "{model} {temperature}");
            assert_eq!(applied.wire_output_cap, 4096, "{model}");
            assert_eq!(applied.model, model);
            assert_eq!(applied.profile_verified.as_deref(), Some("2026-12-18"));
        }
        // No temperature asked: nothing was degraded.
        let applied = applied_for(model, 4096, None, None);
        assert!(applied.degradations.is_empty(), "{model}");
        assert!(!applied.greedy_applied, "{model}");
    }
    // Thinking reports what was sent: the switch the driver sends, or none.
    let applied = applied_for("claude-sonnet-5-5", 64, Some(0.0), Some(Effort::Off));
    assert_eq!(applied.thinking, ThinkingApplied::Off);
    assert_eq!(applied.effort, Some(Effort::Off));
    let applied = applied_for("claude-opus-4-6", 64, None, None);
    assert_eq!(applied.thinking, ThinkingApplied::Off);
}

#[test]
fn anthropic_version_2026_10_21_refuse_intent_is_refused_identically_before_the_wire() {
    for model in SERVED {
        for temperature in [0.0, 0.25] {
            let transport = counting(model);
            let driver = recording_driver(&transport, KEY);
            let refused = pinned(model, 256, Some(temperature), None, Unsatisfiable::Refuse);
            let texts: Vec<String> = entry_points(&driver, &refused)
                .into_iter()
                .map(|r| match r {
                    Err(ProviderError::Serde(message)) => message,
                    other => panic!("{model} {temperature}: {other:?}"),
                })
                .collect();
            assert!(texts.iter().all(|t| *t == texts[0]), "{texts:?}");
            assert!(texts[0].contains("sampling_not_sent"), "{}", texts[0]);
            for secret in [model, KEY, PROMPT] {
                assert!(!texts[0].contains(secret), "{model}: {}", texts[0]);
            }
            assert_eq!(transport.calls(), 0, "{model} {temperature}");
            // Valid otherwise: it goes out when it may degrade, and a request
            // naming no temperature has nothing to refuse.
            let allowed = pinned(
                model,
                256,
                Some(temperature),
                None,
                Unsatisfiable::DegradeAndRecord,
            );
            driver.check_intent(&allowed).expect(model);
            driver.complete(&allowed).expect(model);
            assert_eq!(transport.calls(), 1, "{model}");
            let none = pinned(model, 256, None, None, Unsatisfiable::Refuse);
            driver.check_intent(&none).expect(model);
            driver.complete(&none).expect(model);
            assert_eq!(transport.calls(), 2, "{model}");
        }
    }
}

#[test]
fn anthropic_version_2026_10_21_uncovered_ids_and_caps_are_refused_before_the_wire() {
    // Resolvable by the profile, not served on the new version.
    for model in [
        "claude-opus-4-5-20251101",
        "claude-haiku-4-5-20251001",
        "claude-opus-4-5",
        "claude-fable-5-2",
        "claude-sonnet-5-6",
        "claude-haiku-5-6",
        "claude-opus-5-6",
        "claude-fable-6",
        "claude-sonnet-5-5-20261001",
        "claude-haiku-5-5-20261001",
    ] {
        for if_unsatisfiable in [Unsatisfiable::Refuse, Unsatisfiable::DegradeAndRecord] {
            let transport = counting(model);
            let driver = recording_driver(&transport, KEY);
            let req = pinned(model, 256, Some(0.25), None, if_unsatisfiable);
            for result in entry_points(&driver, &req) {
                assert!(
                    matches!(result, Err(ProviderError::ModelPinRefused)),
                    "{model}: {result:?}"
                );
            }
            assert_eq!(transport.calls(), 0, "{model}");
        }
    }
    // A cap outside what the model takes: zero, or above its ceiling.
    for (model, cap) in [
        ("claude-haiku-5-5", 0),
        ("claude-haiku-5-5", 128_001),
        ("claude-sonnet-5-5", 0),
        ("claude-sonnet-5-5", 1_000_000),
        ("claude-haiku-4-5", 64_001),
        ("claude-haiku-4-5", 128_000),
        ("claude-opus-4-6", 128_001),
        ("claude-fable-5-1", 300_000),
    ] {
        let transport = counting(model);
        let driver = recording_driver(&transport, KEY);
        let req = pinned(model, cap, None, None, Unsatisfiable::DegradeAndRecord);
        let texts: Vec<String> = entry_points(&driver, &req)
            .into_iter()
            .map(|r| match r {
                Err(ProviderError::Serde(message)) => message,
                other => panic!("{model} cap {cap}: {other:?}"),
            })
            .collect();
        assert!(texts.iter().all(|t| *t == texts[0]), "{texts:?}");
        for secret in [model, KEY, PROMPT, cap.to_string().as_str()] {
            assert!(!texts[0].contains(secret), "{model}: {}", texts[0]);
        }
        assert_eq!(transport.calls(), 0, "{model} cap {cap}");
    }
    // The boundaries themselves are served.
    for (model, cap) in [
        ("claude-haiku-5-5", 1),
        ("claude-haiku-5-5", 128_000),
        ("claude-haiku-4-5", 64_000),
        ("claude-opus-5-5", 128_000),
    ] {
        let transport = counting(model);
        let req = pinned(model, cap, None, None, Unsatisfiable::DegradeAndRecord);
        recording_driver(&transport, KEY)
            .complete(&req)
            .expect(model);
        assert_eq!(transport.calls(), 1, "{model} cap {cap}");
        let body: Value = serde_json::from_slice(&transport.sent().body).expect("JSON");
        assert_eq!(body["max_tokens"], cap);
    }
}

/// A credential that equals the model id, with a request that would also be
/// refused for its cap or its intent: every entry point gives the one model
/// refusal, none echoes the credential or the prompt, and nothing is sent.
#[test]
fn anthropic_version_2026_10_21_a_credential_equal_to_the_model_is_refused_without_transport() {
    for model in [
        "claude-sonnet-5-5",
        "claude-haiku-4-5",
        "claude-opus-4-5-20251101",
    ] {
        let transport = counting(model);
        let driver = recording_driver(&transport, model);
        for req in [
            pinned(model, 0, Some(0.25), None, Unsatisfiable::Refuse),
            pinned(model, 256, Some(0.25), None, Unsatisfiable::Refuse),
            pinned(model, 256, None, None, Unsatisfiable::DegradeAndRecord),
        ] {
            let texts: Vec<String> = entry_points(&driver, &req)
                .into_iter()
                .map(|r| r.err().map(|e| format!("{e} {e:?}")).unwrap_or_default())
                .collect();
            assert!(texts.iter().all(|t| !t.is_empty()), "{model}: admitted");
            assert!(texts.iter().all(|t| *t == texts[0]), "{model}: {texts:?}");
            assert!(!texts[0].contains(model), "{model}: {}", texts[0]);
            assert!(!texts[0].contains(PROMPT), "{model}: {}", texts[0]);
        }
        assert_eq!(transport.calls(), 0, "{model}: the transport was reached");
    }
}

#[test]
fn anthropic_version_2026_10_21_response_parsing_is_unchanged() {
    let model = "claude-sonnet-5-5";
    let req = pinned(model, 256, None, None, Unsatisfiable::DegradeAndRecord);
    let reply = |content: Value, usage: Value| {
        io(
            200,
            serde_json::to_vec(&json!({
                "id": "msg_01", "model": model, "content": content,
                "stop_reason": "end_turn", "usage": usage
            }))
            .expect("reply"),
        )
    };
    let usage = || json!({ "input_tokens": 11, "output_tokens": 7 });
    // An unknown block is skipped and the text blocks are concatenated.
    let response = driver(
        reply(
            json!([{ "type": "future_block", "x": 1 }, { "type": "text", "text": "a" }, { "type": "text", "text": "b" }]),
            usage(),
        ),
        KEY,
    )
    .complete(&req)
    .expect("unknown blocks are skipped");
    assert_eq!(response.text, "ab");
    // Malformed required fields stay malformed.
    for (content, usage) in [
        (json!([{ "type": "text" }]), usage()),
        (
            json!([{ "type": "text", "text": "a" }]),
            json!({ "input_tokens": 11 }),
        ),
        (
            json!([{ "type": "text", "text": "a" }]),
            json!({ "input_tokens": "11", "output_tokens": 7 }),
        ),
        (json!("text"), usage()),
    ] {
        let result = driver(reply(content.clone(), usage.clone()), KEY).complete(&req);
        assert!(
            matches!(result, Err(ProviderError::Serde(_))),
            "{content} {usage}: {result:?}"
        );
    }
    // The served model must still equal the requested pin.
    let other = io(
        200,
        serde_json::to_vec(&json!({
            "id": "msg_01", "model": "claude-sonnet-5-5-20261001",
            "content": [{ "type": "text", "text": "a" }],
            "stop_reason": "end_turn", "usage": usage()
        }))
        .expect("reply"),
    );
    assert!(driver(other, KEY).complete(&req).is_err());
}

/// The thinking field a request to each served model can carry: the shapes
/// the reviewed matrix covers for the driver's tool-free single turn. Nothing
/// else (no budget, no display, no adaptive or enabled type) is ever sent.
fn covered_thinking(model: &str) -> &'static [Option<&'static str>] {
    match model {
        "claude-opus-5-5" | "claude-fable-5" | "claude-fable-5-1" => &[None],
        "claude-sonnet-5-5" => &[None, Some("between_tools")],
        _ => &[None, Some("disabled")],
    }
}

#[test]
fn anthropic_version_2026_10_21_thinking_shapes_stay_inside_the_covered_table() {
    let efforts = [
        None,
        Some(Effort::Off),
        Some(Effort::Minimal),
        Some(Effort::Low),
        Some(Effort::Medium),
        Some(Effort::High),
        Some(Effort::XHigh),
        Some(Effort::Max),
    ];
    let mut sent_shapes = 0usize;
    for model in SERVED {
        for effort in efforts {
            for if_unsatisfiable in [Unsatisfiable::Refuse, Unsatisfiable::DegradeAndRecord] {
                let transport = counting(model);
                let driver = recording_driver(&transport, KEY);
                let req = pinned(model, 256, None, effort, if_unsatisfiable);
                let checked = driver.check_intent(&req);
                let result = driver.complete(&req);
                match result {
                    Ok(_) => {
                        checked.expect("a request that is sent passes the preflight");
                        let body: Value =
                            serde_json::from_slice(&transport.sent().body).expect("JSON");
                        let shape = body.get("thinking").map(|thinking| {
                            let kind = thinking["type"].as_str().expect("a type");
                            assert_eq!(
                                thinking.as_object().map(|map| map.len()),
                                Some(1),
                                "{model}: the switch carries no other field"
                            );
                            kind.to_owned()
                        });
                        assert!(
                            covered_thinking(model).contains(&shape.as_deref()),
                            "{model} {effort:?}: {shape:?}"
                        );
                        sent_shapes += 1;
                    }
                    Err(refused) => {
                        assert!(checked.is_err(), "{model} {effort:?}");
                        assert_eq!(if_unsatisfiable, Unsatisfiable::Refuse, "{model}");
                        assert!(
                            matches!(&refused, ProviderError::Serde(m) if m.contains("thinking_")
                                || m.contains("effort_not_carried")),
                            "{model} {effort:?}: {refused:?}"
                        );
                        assert_eq!(transport.calls(), 0, "{model} {effort:?}");
                    }
                }
            }
        }
    }
    assert!(sent_shapes > 100, "{sent_shapes}");
}

#[test]
fn anthropic_version_2026_10_21_an_unserved_configured_default_is_refused_before_the_wire() {
    let transport = counting("claude-haiku-4-5-20251001");
    let driver = AnthropicProvider::with_api_key(
        maos_domain::outbound::fixture::policed(transport.clone()),
        "https://test.invalid".into(),
        "claude-haiku-4-5-20251001".into(),
        KEY.into(),
    )
    .expect("driver");
    let mut req = request(None, 256, None);
    req.prompt = PROMPT.into();
    for result in entry_points(&driver, &req) {
        assert!(
            matches!(result, Err(ProviderError::Unconfigured)),
            "{result:?}"
        );
    }
    assert_eq!(transport.calls(), 0);
}
