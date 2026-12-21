//! Vendor artifact tests: OpenAI Responses output items, Gemini signed parts,
//! Kimi assistant messages and the Ollama refusal. Every reply and request body
//! fixture is a documented-shape synthetic, not a vendor capture.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use maos_domain::invariants::i1::{CapabilityToken, TokenId};
use maos_domain::ports::inference::{
    Effort, InferenceOptions, InferenceRequest, ReasoningIntent, Unsatisfiable,
};
use maos_domain::ports::io_subsystem::{HttpExchange, IoError};
use maos_domain::ports::{
    IoSubsystemPort, SecretDeleteStatus, SecretKey, SecretStore, SecretStoreError,
};
use maos_providers::{GeminiProvider, OllamaProvider, OpenAiProvider, Provider};
use sha2::{Digest, Sha256};

/// Anthropic's own origin, and an endpoint for the drivers that carry no tool turn.
pub const ENDPOINT: &str = "https://api.anthropic.com";

pub struct Sent {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Answers each POST with the next canned `(status, body, retry-after)` and
/// records what was sent. A POST with no canned reply is a test failure.
pub struct Posts {
    replies: Mutex<VecDeque<(u16, String, Option<String>)>>,
    pub sent: Mutex<Vec<Sent>>,
    posts: AtomicUsize,
    /// While set, a POST is held in flight before it is answered.
    hold: std::sync::atomic::AtomicBool,
}

impl Posts {
    pub fn with(replies: &[&str]) -> Arc<Self> {
        Self::scripted(
            replies
                .iter()
                .map(|r| (200, (*r).to_owned(), None))
                .collect(),
        )
    }

    pub fn scripted(replies: Vec<(u16, String, Option<String>)>) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies.into()),
            sent: Mutex::default(),
            posts: AtomicUsize::new(0),
            hold: std::sync::atomic::AtomicBool::new(false),
        })
    }

    /// Hold every POST in flight (or release them).
    pub fn hold(&self, on: bool) {
        self.hold.store(on, Ordering::SeqCst);
    }

    pub fn posts(&self) -> usize {
        self.posts.load(Ordering::SeqCst)
    }

    pub fn body(&self, index: usize) -> String {
        String::from_utf8(self.sent.lock().unwrap()[index].body.clone()).expect("utf-8 body")
    }

    pub fn url(&self, index: usize) -> String {
        self.sent.lock().unwrap()[index].url.clone()
    }

    pub fn headers(&self, index: usize) -> Vec<(String, String)> {
        self.sent.lock().unwrap()[index].headers.clone()
    }
}

impl IoSubsystemPort for Posts {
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
        headers: &[(&str, &str)],
        _: &str,
    ) -> Result<HttpExchange, IoError> {
        self.posts.fetch_add(1, Ordering::SeqCst);
        self.sent.lock().unwrap().push(Sent {
            url: url.to_owned(),
            headers: headers
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            body: body.to_vec(),
        });
        while self.hold.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let (status, body, header) = self
            .replies
            .lock()
            .unwrap()
            .pop_front()
            .expect("a canned reply for every POST");
        Ok(HttpExchange {
            status,
            body: body.into_bytes(),
            header,
        })
    }
}

/// A secret store that holds one value for any key.
pub struct KeyStore(pub String);

impl SecretStore for KeyStore {
    fn get(&self, _: SecretKey) -> Result<Option<String>, SecretStoreError> {
        Ok(Some(self.0.clone()))
    }
    fn put(&self, _: SecretKey, _: &str) -> Result<(), SecretStoreError> {
        Ok(())
    }
    fn delete(&self, _: SecretKey) -> Result<SecretDeleteStatus, SecretStoreError> {
        Ok(SecretDeleteStatus::Absent)
    }
    fn is_healthy(&self) -> bool {
        true
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The origin the default-body goldens were captured against: ordinary requests carry no
/// continuation, so no origin rule applies to them.
const GOLDEN_ENDPOINT: &str = "https://test.invalid";

pub fn openai(transport: &Arc<Posts>, model: &str, key: &str) -> OpenAiProvider {
    OpenAiProvider::with_api_key(
        maos_domain::outbound::fixture::policed(transport.clone()),
        GOLDEN_ENDPOINT.into(),
        model.into(),
        key.into(),
    )
    .expect("openai driver")
}

pub fn kimi(transport: &Arc<Posts>, model: &str, key: &str) -> OpenAiProvider {
    OpenAiProvider::compatible(
        "kimi",
        SecretKey::KimiApiKey,
        maos_domain::outbound::fixture::policed(transport.clone()),
        GOLDEN_ENDPOINT.into(),
        model.into(),
        Some(Arc::new(KeyStore(key.into()))),
    )
    .expect("kimi driver")
}

pub fn gemini(transport: &Arc<Posts>, model: &str, key: &str) -> GeminiProvider {
    GeminiProvider::with_api_key(
        maos_domain::outbound::fixture::policed(transport.clone()),
        GOLDEN_ENDPOINT.into(),
        model.into(),
        key.into(),
    )
    .expect("gemini driver")
}

pub fn ollama(transport: &Arc<Posts>, model: &str) -> OllamaProvider {
    OllamaProvider::new(
        maos_domain::outbound::fixture::policed(transport.clone()),
        GOLDEN_ENDPOINT.into(),
        model.into(),
    )
    .expect("ollama driver")
}

// ---------------------------------------------------------------------------
// Default-body goldens: what every vendor sends with no continuation.

const DEFAULT_GOLDENS: &str = include_str!("../fixtures/vendor_default_wire_before_34_2.txt");
/// SHA-256 of the default-body goldens file exactly as committed.
const DEFAULT_GOLDENS_SHA256: &str =
    "dbc52d15c9a03dcf28d9c5f9ede15ce67f335758c278ab6a940abd5047287161";

fn default_reply(provider: &str, dialect: &str, model: &str) -> String {
    match (provider, dialect) {
        ("openai", "responses") => format!(
            r#"{{"id":"resp_1","status":"completed","model":"{model}","output":[{{"type":"message","role":"assistant","content":[{{"type":"output_text","text":"faithful"}}]}}],"usage":{{"input_tokens":11,"output_tokens":7}}}}"#
        ),
        ("openai" | "kimi", _) => format!(
            r#"{{"id":"c_1","model":"{model}","choices":[{{"message":{{"content":"faithful"}},"finish_reason":"stop"}}],"usage":{{"prompt_tokens":11,"completion_tokens":7}}}}"#
        ),
        ("gemini", _) => format!(
            r#"{{"modelVersion":"{model}","candidates":[{{"content":{{"parts":[{{"text":"faithful"}}]}},"finishReason":"STOP"}}],"usageMetadata":{{"promptTokenCount":11,"candidatesTokenCount":7}}}}"#
        ),
        ("ollama", _) => format!(
            r#"{{"model":"{model}","message":{{"content":"faithful"}},"done_reason":"stop","prompt_eval_count":11,"eval_count":7}}"#
        ),
        other => panic!("{other:?}"),
    }
}

/// One line per vendor, served id, temperature, effort intent and output cap.
fn default_lines() -> Vec<String> {
    const SOL: [&str; 3] = ["gpt-5.6-sol", "gpt-6-sol", "gpt-6.1-sol"];
    let temperatures: [Option<f32>; 3] = [None, Some(0.0), Some(0.25)];
    let efforts: [(&str, Option<Effort>); 4] = [
        ("default", None),
        ("off", Some(Effort::Off)),
        ("low", Some(Effort::Low)),
        ("high", Some(Effort::High)),
    ];
    let mut cases: Vec<(&str, &str, &str, Vec<u32>)> = Vec::new();
    for id in SOL {
        cases.push(("openai", "responses", id, vec![16, 4096, 128_000]));
    }
    cases.push(("openai", "chat", "gpt-4o-mini", vec![1, 1024, 16_384]));
    cases.push(("kimi", "chat", "kimi-k3.1-pro", vec![1024, 131_072]));
    cases.push((
        "gemini",
        "generate",
        "gemini-3.5-flash-lite",
        vec![1, 1024, 65_536],
    ));
    cases.push(("ollama", "chat", "llama3.1:8b", vec![1, 1024, 8192]));
    let mut lines = Vec::new();
    for (provider, dialect, id, caps) in cases {
        for temperature in temperatures {
            for (label, effort) in efforts {
                for &cap in &caps {
                    let transport = Posts::with(&[&default_reply(provider, dialect, id)]);
                    let driver: Box<dyn Provider> = match provider {
                        "openai" => {
                            Box::new(openai(&transport, id, "sk-DEFAULT-WIRE-KEY-0123456789"))
                        }
                        "kimi" => Box::new(kimi(&transport, id, "sk-DEFAULT-WIRE-KEY-0123456789")),
                        "gemini" => {
                            Box::new(gemini(&transport, id, "AIzaDEFAULT-WIRE-KEY-0123456789"))
                        }
                        _ => Box::new(ollama(&transport, id)),
                    };
                    let req = InferenceRequest::new(
                        1,
                        CapabilityToken::new(TokenId([0; 16]), 1, 0, [0; 64]),
                        "Answer with one word.".into(),
                        InferenceOptions {
                            max_tokens: cap,
                            temperature,
                            model_id: Some(id.into()),
                        },
                        None,
                        vec![],
                    )
                    .with_reasoning(ReasoningIntent {
                        effort,
                        if_unsatisfiable: Unsatisfiable::DegradeAndRecord,
                    });
                    let temperature = temperature.map_or("none".to_owned(), |t| t.to_string());
                    let line = match driver.complete(&req) {
                        Ok(_) => format!(
                            "{provider}\t{id}\t{temperature}\t{label}\t{cap}\t{}\t{}",
                            transport.url(0),
                            transport.body(0)
                        ),
                        Err(_) => {
                            format!("{provider}\t{id}\t{temperature}\t{label}\t{cap}\trefused")
                        }
                    };
                    lines.push(line);
                }
            }
        }
    }
    lines
}

const DEFAULT_GOLDENS_HEADER: &str = "# default (non-continuation) wire before-goldens for the vendor-artifact change; captured on the unchanged drivers (10d0b482815ae1c032c03c4932bb3e924d52af1a) through a counting transport; one line per vendor, served id, temperature (none, 0.0, 0.25), effort intent (default, off, low, high) and output cap: provider, id, temperature, effort, max_tokens, url, exact body (or `refused` when the driver refuses before transport); tab separated";

#[test]
fn vendor_artifacts_default_bodies_are_byte_identical_to_the_before_goldens() {
    assert_eq!(
        sha256_hex(DEFAULT_GOLDENS.as_bytes()),
        DEFAULT_GOLDENS_SHA256
    );
    let live = default_lines();
    let mut golden = DEFAULT_GOLDENS.lines();
    assert_eq!(golden.next(), Some(DEFAULT_GOLDENS_HEADER));
    let golden: Vec<&str> = golden.collect();
    assert_eq!(live.len(), golden.len());
    for (live, golden) in live.iter().zip(golden) {
        assert_eq!(live, golden);
    }
    assert_eq!(live.len(), 240);
}

// ---------------------------------------------------------------------------
// The vendors that carry a tool turn.

use maos_domain::ports::continuation::{
    ContinuationKind, ContinuationOutcome, ContinuationRefusal, ContinuationRequest,
    HeldContinuation, ToolCall, ToolDefinition, ToolResult,
};
use maos_domain::ports::inference::StopReason;
use maos_providers::{AnthropicProvider, ProviderError};
use serde_json::{json, Value};

use super::{calls_and_held, events_result, list_events, outcome, refusal_of, token, Turn};

macro_rules! fx {
    ($dir:literal, $file:literal) => {
        include_str!(concat!("../fixtures/continuation/", $dir, "/", $file))
    };
}

/// One way of changing a component of a turn.
type Change = Box<dyn Fn(&mut Turn)>;

/// Builds a driver over a transport.
type Build = Box<dyn Fn(&Arc<Posts>) -> Box<dyn Provider>>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum V {
    OpenAi,
    Gemini,
    Kimi,
}

const VENDORS: [V; 3] = [V::OpenAi, V::Gemini, V::Kimi];

impl V {
    fn name(self) -> &'static str {
        match self {
            V::OpenAi => "openai",
            V::Gemini => "gemini",
            V::Kimi => "kimi",
        }
    }

    fn model(self) -> &'static str {
        match self {
            V::OpenAi => "gpt-6-sol",
            V::Gemini => "gemini-3.5-flash-lite",
            V::Kimi => "kimi-k3.1-pro",
        }
    }

    fn key(self) -> &'static str {
        match self {
            V::OpenAi => "sk-OPENAI-CONTINUATION-KEY-0123456789",
            V::Gemini => "AIzaGEMINI-CONTINUATION-KEY-0123456789",
            V::Kimi => "sk-KIMI-CONTINUATION-KEY-0123456789",
        }
    }

    /// The vendor's own plain https origin: the only one a tool turn is carried on.
    fn endpoint(self) -> &'static str {
        match self {
            V::OpenAi => "https://api.openai.com",
            V::Gemini => "https://generativelanguage.googleapis.com",
            V::Kimi => "https://api.moonshot.ai",
        }
    }

    fn kind(self) -> ContinuationKind {
        match self {
            V::OpenAi => ContinuationKind::OpenAiOutputItems,
            V::Gemini => ContinuationKind::GeminiModelContent,
            V::Kimi => ContinuationKind::KimiAssistantMessage,
        }
    }

    fn driver_at(self, transport: &Arc<Posts>, endpoint: &str, key: &str) -> Box<dyn Provider> {
        self.driver_for(transport, endpoint, self.model(), key)
    }

    fn driver_for(
        self,
        transport: &Arc<Posts>,
        endpoint: &str,
        model: &str,
        key: &str,
    ) -> Box<dyn Provider> {
        match self {
            V::OpenAi => Box::new(
                OpenAiProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(transport.clone()),
                    endpoint.into(),
                    model.into(),
                    key.into(),
                )
                .unwrap(),
            ),
            V::Gemini => Box::new(
                GeminiProvider::with_api_key(
                    maos_domain::outbound::fixture::policed(transport.clone()),
                    endpoint.into(),
                    model.into(),
                    key.into(),
                )
                .unwrap(),
            ),
            V::Kimi => Box::new(
                OpenAiProvider::compatible(
                    "kimi",
                    SecretKey::KimiApiKey,
                    maos_domain::outbound::fixture::policed(transport.clone()),
                    endpoint.into(),
                    model.into(),
                    Some(Arc::new(KeyStore(key.into()))),
                )
                .unwrap(),
            ),
        }
    }

    fn driver(self, transport: &Arc<Posts>) -> Box<dyn Provider> {
        self.driver_at(transport, self.endpoint(), self.key())
    }

    fn first_reply(self) -> &'static str {
        match self {
            V::OpenAi => fx!("openai", "first_reply.json"),
            V::Gemini => fx!("gemini", "first_reply.json"),
            V::Kimi => fx!("kimi", "first_reply.json"),
        }
    }

    fn final_reply(self) -> &'static str {
        match self {
            V::OpenAi => fx!("openai", "final_reply.json"),
            V::Gemini => fx!("gemini", "final_reply.json"),
            V::Kimi => fx!("kimi", "final_reply.json"),
        }
    }

    fn first_body(self) -> &'static str {
        match self {
            V::OpenAi => fx!("openai", "first_request_body.json"),
            V::Gemini => fx!("gemini", "first_request_body.json"),
            V::Kimi => fx!("kimi", "first_request_body.json"),
        }
    }

    fn second_body(self) -> &'static str {
        match self {
            V::OpenAi => fx!("openai", "second_request_body.json"),
            V::Gemini => fx!("gemini", "second_request_body.json"),
            V::Kimi => fx!("kimi", "second_request_body.json"),
        }
    }

    fn noncanonical_reply(self) -> &'static str {
        match self {
            V::OpenAi => fx!("openai", "first_reply_noncanonical.json"),
            V::Gemini => fx!("gemini", "first_reply_noncanonical.json"),
            V::Kimi => fx!("kimi", "first_reply_noncanonical.json"),
        }
    }

    fn noncanonical_body(self) -> &'static str {
        match self {
            V::OpenAi => fx!("openai", "second_request_body_noncanonical.json"),
            V::Gemini => fx!("gemini", "second_request_body_noncanonical.json"),
            V::Kimi => fx!("kimi", "second_request_body_noncanonical.json"),
        }
    }

    /// The artifact of the non-canonical reply, byte for byte.
    fn noncanonical_artifact(self) -> &'static str {
        match self {
            V::OpenAi => fx!("openai", "output_noncanonical.txt"),
            V::Gemini => fx!("gemini", "content_noncanonical.txt"),
            V::Kimi => fx!("kimi", "message_noncanonical.txt"),
        }
    }

    fn url(self) -> String {
        match self {
            V::OpenAi => format!("{}/v1/responses", self.endpoint()),
            V::Gemini => format!(
                "{}/v1beta/models/gemini-3.5-flash-lite:generateContent",
                self.endpoint()
            ),
            V::Kimi => format!("{}/v1/chat/completions", self.endpoint()),
        }
    }

    fn auth_header(self) -> (&'static str, String) {
        match self {
            V::Gemini => ("x-goog-api-key", self.key().to_owned()),
            _ => ("Authorization", format!("Bearer {}", self.key())),
        }
    }

    fn call_id(self, n: usize) -> String {
        match self {
            V::OpenAi => format!("call_synthetic_{n:02}"),
            V::Gemini => format!("call-synthetic-{n:02}"),
            V::Kimi => format!("weather_synthetic_{n:02}"),
        }
    }

    /// The turn every vendor test starts from: no system prompt, since no
    /// documented slot establishes tool-turn continuation validity.
    fn turn(self) -> Turn {
        let mut turn = Turn::new();
        turn.system = None;
        turn
    }

    fn reply_json(self) -> Value {
        serde_json::from_str(self.first_reply()).unwrap()
    }

    /// A reply asking for `calls` tool calls, each with `pad` extra bytes of
    /// argument, behind `blocks` extra non-call blocks where the wire has them.
    fn calls_reply(self, calls: usize, pad: usize, blocks: usize) -> String {
        let args = |n: usize| {
            json!({"start": "2026-12-19T00:00:00Z", "end": "2026-12-20T00:00:00Z",
                   "pad": "p".repeat(pad), "n": n})
        };
        let mut reply = self.reply_json();
        match self {
            V::OpenAi => {
                let mut items = vec![reply["output"][0].clone()];
                items.extend(
                    (1..blocks).map(
                        |i| json!({"type": "reasoning", "id": format!("rs_{i}"), "summary": []}),
                    ),
                );
                items.extend((1..=calls).map(|n| {
                    json!({"type": "function_call", "id": format!("fc_{n}"),
                           "call_id": self.call_id(n), "name": "list_events",
                           "arguments": args(n).to_string()})
                }));
                reply["output"] = Value::Array(items);
            }
            V::Gemini => {
                let signature =
                    reply["candidates"][0]["content"]["parts"][0]["thoughtSignature"].clone();
                let mut parts: Vec<Value> = (0..blocks)
                    .map(|_| json!({"text": "t", "thought": true}))
                    .collect();
                parts.extend((1..=calls).map(|n| {
                    let mut part = json!({"functionCall": {"name": "list_events",
                        "id": self.call_id(n), "args": args(n)}});
                    if n == 1 {
                        part["thoughtSignature"] = signature.clone();
                    }
                    part
                }));
                reply["candidates"][0]["content"]["parts"] = Value::Array(parts);
            }
            V::Kimi => {
                reply["choices"][0]["message"]["tool_calls"] = Value::Array(
                    (1..=calls)
                        .map(|n| {
                            json!({"id": self.call_id(n), "type": "function",
                                   "function": {"name": "list_events", "arguments": args(n).to_string()}})
                        })
                        .collect(),
                );
            }
        }
        reply.to_string()
    }

    /// `reply` with the served model replaced, or removed.
    fn with_model(self, model: Option<&str>) -> String {
        let mut reply = self.reply_json();
        let key = if self == V::Gemini {
            "modelVersion"
        } else {
            "model"
        };
        match model {
            Some(model) => reply[key] = json!(model),
            None => {
                reply.as_object_mut().unwrap().remove(key);
            }
        }
        reply.to_string()
    }

    /// Replies the vendor's wire cannot keep whole, with their labels.
    fn malformed_replies(self) -> Vec<(&'static str, String)> {
        let base = self.reply_json();
        let mut out: Vec<(&'static str, String)> = Vec::new();
        let mut push = |label, edit: &dyn Fn(&mut Value)| {
            let mut reply = base.clone();
            edit(&mut reply);
            out.push((label, reply.to_string()));
        };
        match self {
            V::OpenAi => {
                push("unknown item", &|r| {
                    r["output"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"type": "web_search_call"}))
                });
                push("call without id", &|r| {
                    r["output"][1].as_object_mut().unwrap().remove("call_id");
                });
                push("duplicate call id", &|r| {
                    let call = r["output"][1].clone();
                    r["output"].as_array_mut().unwrap().push(call);
                });
                push("arguments not an object", &|r| {
                    r["output"][1]["arguments"] = json!("[]")
                });
                push("arguments not json", &|r| {
                    r["output"][1]["arguments"] = json!("{")
                });
                push("reasoning without id", &|r| {
                    r["output"][0].as_object_mut().unwrap().remove("id");
                });
                push("reasoning without summary", &|r| {
                    r["output"][0].as_object_mut().unwrap().remove("summary");
                });
                push("reasoning summary not a list", &|r| {
                    r["output"][0]["summary"] = json!("short")
                });
                push("duplicate reasoning id", &|r| {
                    let item = r["output"][0].clone();
                    r["output"].as_array_mut().unwrap().push(item);
                });
                push("arguments with a repeated member", &|r| {
                    r["output"][1]["arguments"] =
                        json!(r#"{"start":"a","start":"b","end":"2026-12-20T00:00:00Z"}"#)
                });
                push("encrypted content not text", &|r| {
                    r["output"][0]["encrypted_content"] = json!(7)
                });
                push("refusal part", &|r| {
                    r["output"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"type": "message", "role": "assistant",
                        "content": [{"type": "refusal", "refusal": "no"}]}))
                });
                push("failed status", &|r| r["status"] = json!("failed"));
                push("no items", &|r| r["output"] = json!([]));
                push("name not a tool name", &|r| {
                    r["output"][1]["name"] = json!("list events")
                });
                push("usage missing", &|r| {
                    r.as_object_mut().unwrap().remove("usage");
                });
            }
            V::Gemini => {
                push("first call without signature", &|r| {
                    r["candidates"][0]["content"]["parts"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("thoughtSignature");
                });
                push("empty signature", &|r| {
                    r["candidates"][0]["content"]["parts"][0]["thoughtSignature"] = json!("")
                });
                push("interleaved call", &|r| {
                    let parts = r["candidates"][0]["content"]["parts"]
                        .as_array_mut()
                        .unwrap();
                    let call = parts[0].clone();
                    let mut second = call.clone();
                    second["functionCall"]["id"] = json!("call-synthetic-02");
                    parts.push(json!({"text": "between"}));
                    parts.push(second);
                });
                push("user role", &|r| {
                    r["candidates"][0]["content"]["role"] = json!("user")
                });
                push("unknown part", &|r| {
                    r["candidates"][0]["content"]["parts"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"inlineData": {"mimeType": "image/png", "data": "AA=="}}))
                });
                push("call without id", &|r| {
                    r["candidates"][0]["content"]["parts"][0]["functionCall"]
                        .as_object_mut()
                        .unwrap()
                        .remove("id");
                });
                push("call that is a thought", &|r| {
                    r["candidates"][0]["content"]["parts"][0]["thought"] = json!(true)
                });
                push("call and text in one part", &|r| {
                    r["candidates"][0]["content"]["parts"][0]["text"] = json!("both")
                });
                push("duplicate call id", &|r| {
                    let call = r["candidates"][0]["content"]["parts"][0].clone();
                    r["candidates"][0]["content"]["parts"]
                        .as_array_mut()
                        .unwrap()
                        .push(call);
                });
                push("safety stop", &|r| {
                    r["candidates"][0]["finishReason"] = json!("SAFETY")
                });
                push("no candidates", &|r| r["candidates"] = json!([]));
                push("signature not text", &|r| {
                    r["candidates"][0]["content"]["parts"][0]["thoughtSignature"] = json!(3)
                });
                push("call without args", &|r| {
                    r["candidates"][0]["content"]["parts"][0]["functionCall"]
                        .as_object_mut()
                        .unwrap()
                        .remove("args");
                });
                push("args not an object", &|r| {
                    r["candidates"][0]["content"]["parts"][0]["functionCall"]["args"] = json!([])
                });
            }
            V::Kimi => {
                push("user role", &|r| {
                    r["choices"][0]["message"]["role"] = json!("user")
                });
                push("call type", &|r| {
                    r["choices"][0]["message"]["tool_calls"][0]["type"] = json!("custom")
                });
                push("tool_calls without calls", &|r| {
                    r["choices"][0]["message"]["tool_calls"] = json!([])
                });
                push("stop with calls", &|r| {
                    r["choices"][0]["finish_reason"] = json!("stop")
                });
                push("two choices", &|r| {
                    let choice = r["choices"][0].clone();
                    r["choices"].as_array_mut().unwrap().push(choice);
                });
                push("arguments not an object", &|r| {
                    r["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"] =
                        json!("3")
                });
                push("arguments with a repeated member", &|r| {
                    r["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"] =
                        json!(r#"{"start":"a","start":"b","end":"2026-12-20T00:00:00Z"}"#)
                });
                push("duplicate call id", &|r| {
                    let call = r["choices"][0]["message"]["tool_calls"][0].clone();
                    r["choices"][0]["message"]["tool_calls"]
                        .as_array_mut()
                        .unwrap()
                        .push(call);
                });
                push("content not text", &|r| {
                    r["choices"][0]["message"]["content"] = json!(5)
                });
                push("reasoning not text", &|r| {
                    r["choices"][0]["message"]["reasoning_content"] = json!({})
                });
                push("filtered", &|r| {
                    r["choices"][0]["finish_reason"] = json!("content_filter")
                });
                push("call without id", &|r| {
                    r["choices"][0]["message"]["tool_calls"][0]
                        .as_object_mut()
                        .unwrap()
                        .remove("id");
                });
                push("usage missing", &|r| {
                    r.as_object_mut().unwrap().remove("usage");
                });
            }
        }
        out
    }

    /// A reply cut off at the output cap, with usage and a half-written call.
    fn capped_reply(self) -> String {
        let mut reply = self.reply_json();
        match self {
            V::OpenAi => {
                reply["status"] = json!("incomplete");
                reply["incomplete_details"] = json!({"reason": "max_output_tokens"});
                reply["output"][1]["arguments"] = json!("{\"start\":\"2026-1");
            }
            V::Gemini => reply["candidates"][0]["finishReason"] = json!("MAX_TOKENS"),
            V::Kimi => {
                reply["choices"][0]["finish_reason"] = json!("length");
                reply["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"] =
                    json!("{\"start\":\"2026-1");
            }
        }
        reply.to_string()
    }

    /// The changes of one turn component that only this vendor can make.
    fn own_changes(self) -> Vec<(&'static str, Change)> {
        match self {
            V::OpenAi => vec![
                (
                    "model",
                    Box::new(|t: &mut Turn| t.model = Some("gpt-5.6-sol".into())),
                ),
                (
                    "thinking setting",
                    Box::new(|t: &mut Turn| t.effort = Some(Effort::High)),
                ),
            ],
            V::Kimi => vec![(
                "thinking setting",
                Box::new(|t: &mut Turn| t.effort = Some(Effort::High)),
            )],
            V::Gemini => vec![],
        }
    }
}

/// The first request of `turn` answered, giving its calls and held artifact.
fn start(
    v: V,
    turn: &Turn,
    transport: &Arc<Posts>,
    provider: &dyn Provider,
) -> (Vec<ToolCall>, HeldContinuation) {
    let first = turn.first();
    provider
        .complete(&first)
        .unwrap_or_else(|e| panic!("{}: {e}", v.name()));
    assert_eq!(transport.posts(), 1);
    calls_and_held(&first)
}

fn results_of(calls: &[ToolCall]) -> Vec<ToolResult> {
    calls.iter().map(events_result).collect()
}

#[test]
fn vendor_artifacts_round_trip_sends_the_goldens_and_returns_the_final_answer() {
    for v in VENDORS {
        let transport = Posts::with(&[v.first_reply(), v.final_reply()]);
        let provider = v.driver(&transport);
        let turn = v.turn();
        let first = turn.first();
        let reply = provider.complete(&first).expect("first turn");
        assert_eq!(transport.body(0), v.first_body(), "{}", v.name());
        assert_eq!(transport.url(0), v.url(), "{}", v.name());
        let (name, value) = v.auth_header();
        assert!(
            transport.headers(0).contains(&(name.to_owned(), value)),
            "{}",
            v.name()
        );
        let (calls, held) = calls_and_held(&first);
        assert_eq!(calls.len(), 1, "{}", v.name());
        assert_eq!(calls[0].id, v.call_id(1));
        assert_eq!(calls[0].name, "list_events");
        assert_eq!(calls[0].input["start"], "2026-12-19T00:00:00Z");
        assert_eq!(held.kind(), v.kind());
        assert!(!held.is_replay_only());
        assert_eq!(
            reply.stop_reason,
            StopReason::ProviderStop("tool_use".into())
        );
        assert_eq!(
            reply.provider_attribution.model_id.as_deref(),
            Some(v.model())
        );
        assert_eq!(
            (reply.usage.input_tokens, reply.usage.output_tokens),
            (11, if v == V::Gemini { 10 } else { 7 })
        );

        let second = turn.resumed(&held, results_of(&calls));
        let answer = provider.complete(&second).expect("second turn");
        assert_eq!(transport.body(1), v.second_body(), "{}", v.name());
        assert_eq!(answer.text, "You have a standup at 09:30.");
        assert!(matches!(outcome(&second), ContinuationOutcome::Completed));
        assert_eq!(transport.posts(), 2);
    }
}

#[test]
fn vendor_artifacts_keep_the_reply_bytes_exactly() {
    // Whitespace, member order, `\u` escapes, an exponent and an integer past
    // u64 in a member the driver does not read: the held bytes and the second
    // request carry the artifact exactly as the vendor sent it.
    for v in VENDORS {
        let transport = Posts::with(&[v.noncanonical_reply(), v.final_reply()]);
        let provider = v.driver(&transport);
        let turn = v.turn();
        let (calls, held) = start(v, &turn, &transport, &*provider);
        assert_eq!(
            held.bytes(),
            v.noncanonical_artifact().as_bytes(),
            "{}",
            v.name()
        );
        assert_eq!(
            held.evidence().digest_hex(),
            sha256_hex(v.noncanonical_artifact().as_bytes())
        );
        assert_eq!(held.evidence().len, v.noncanonical_artifact().len());
        provider
            .complete(&turn.resumed(&held, results_of(&calls)))
            .expect("second turn");
        assert_eq!(transport.body(1), v.noncanonical_body(), "{}", v.name());
        let artifact = v.noncanonical_artifact();
        // The items of an OpenAI output array are spliced into `input`, so its
        // brackets are not part of the request.
        let needle = if v == V::OpenAi {
            &artifact[1..artifact.len() - 1]
        } else {
            artifact
        };
        assert!(transport.body(1).contains(needle), "{}", v.name());
    }
}

#[test]
fn vendor_artifacts_need_no_reasoning_and_keep_a_final_signature_when_returned() {
    // OpenAI: no reasoning item is required where none was returned.
    let transport = Posts::with(&[
        fx!("openai", "first_reply_no_reasoning.json"),
        fx!("openai", "final_reply.json"),
    ]);
    let provider = V::OpenAi.driver(&transport);
    let turn = V::OpenAi.turn();
    let (calls, held) = start(V::OpenAi, &turn, &transport, &*provider);
    provider
        .complete(&turn.resumed(&held, results_of(&calls)))
        .unwrap();
    assert_eq!(
        transport.body(1),
        fx!("openai", "second_request_body_no_reasoning.json")
    );
    // Kimi: neither reasoning content nor text content is assumed.
    let transport = Posts::with(&[
        fx!("kimi", "first_reply_no_reasoning.json"),
        fx!("kimi", "final_reply.json"),
    ]);
    let provider = V::Kimi.driver(&transport);
    let turn = V::Kimi.turn();
    let (calls, held) = start(V::Kimi, &turn, &transport, &*provider);
    provider
        .complete(&turn.resumed(&held, results_of(&calls)))
        .unwrap();
    assert_eq!(
        transport.body(1),
        fx!("kimi", "second_request_body_no_reasoning.json")
    );
    // Gemini: a final signature is kept, as the bytes the driver delivered, when it comes back
    // and is not required when it does not.
    for (reply, signed) in [
        (fx!("gemini", "final_reply.json"), true),
        (fx!("gemini", "final_reply_no_signature.json"), false),
    ] {
        let transport = Posts::with(&[V::Gemini.first_reply(), reply]);
        let provider = V::Gemini.driver(&transport);
        let turn = V::Gemini.turn();
        let (calls, held) = start(V::Gemini, &turn, &transport, &*provider);
        let second = turn.resumed(&held, results_of(&calls));
        let answer = provider.complete(&second).expect("final reply");
        assert_eq!(answer.text, "You have a standup at 09:30.");
        assert!(matches!(outcome(&second), ContinuationOutcome::Completed));
        let kept = second
            .continuation()
            .and_then(ContinuationRequest::completion);
        if !signed {
            assert!(
                kept.is_none(),
                "no signature was returned, none is invented"
            );
            continue;
        }
        let kept = kept.expect("the signed final content is kept");
        let reply_json: Value = serde_json::from_str(reply).unwrap();
        let content = &reply_json["candidates"][0]["content"];
        assert_eq!(kept.kind(), ContinuationKind::GeminiModelContent);
        assert!(kept.is_completion() && !kept.is_replay_only());
        // The delivered bytes are the reply's own content slice, signature included.
        assert_eq!(
            serde_json::from_slice::<Value>(kept.bytes()).unwrap(),
            *content
        );
        assert!(String::from_utf8_lossy(kept.bytes())
            .contains("SYNTHETIC-PLACEHOLDER-FINAL-SIGNATURE-NOT-A-VENDOR-VALUE"));
        assert!(
            reply
                .as_bytes()
                .windows(kept.bytes().len())
                .any(|w| w == kept.bytes()),
            "the bytes are the reply's own"
        );
        let shown = format!("{kept:?} {:?}", second.continuation());
        assert!(!shown.contains("SYNTHETIC-PLACEHOLDER"), "{shown}");

        // It is never resumable: presented as the state of a tool turn it is dropped before
        // the wire, whoever presents it.
        let again = turn.resumed(kept, results_of(&calls));
        assert_eq!(
            refusal_of(provider.check_intent(&again)),
            "request refused: continuation binding_mismatch"
        );
        assert!(matches!(
            outcome(&again),
            ContinuationOutcome::Dropped(ContinuationRefusal::BindingMismatch)
        ));
        assert_eq!(transport.posts(), 2);
    }
}

#[test]
fn vendor_artifacts_parallel_calls_are_matched_in_order() {
    for v in VENDORS {
        let transport = Posts::with(&[&v.calls_reply(2, 0, 1), v.final_reply()]);
        let provider = v.driver(&transport);
        let turn = v.turn();
        let (calls, held) = start(v, &turn, &transport, &*provider);
        assert_eq!(
            calls.iter().map(|c| c.id.clone()).collect::<Vec<_>>(),
            vec![v.call_id(1), v.call_id(2)],
            "{}",
            v.name()
        );
        provider
            .complete(&turn.resumed(&held, results_of(&calls)))
            .expect("matched results");
        let sent: Value = serde_json::from_str(&transport.body(1)).unwrap();
        let results: Vec<String> = match v {
            V::OpenAi => sent["input"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|i| i["type"] == "function_call_output")
                .map(|i| i["call_id"].as_str().unwrap().to_owned())
                .collect(),
            V::Gemini => sent["contents"][2]["parts"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p["functionResponse"]["id"].as_str().unwrap().to_owned())
                .collect(),
            V::Kimi => sent["messages"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|m| m["role"] == "tool")
                .map(|m| m["tool_call_id"].as_str().unwrap().to_owned())
                .collect(),
        };
        assert_eq!(results, vec![v.call_id(1), v.call_id(2)], "{}", v.name());
        if v == V::Gemini {
            // Both calls precede the results, and the names travel with them.
            let names: Vec<&str> = sent["contents"][2]["parts"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p["functionResponse"]["name"].as_str().unwrap())
                .collect();
            assert_eq!(names, ["list_events", "list_events"]);
        }

        // Missing, extra, duplicate, reordered and foreign results are refused
        // before the wire, and the artifact is dropped from no one's hands.
        let posts = transport.posts();
        let r = |n: usize| ToolResult {
            tool_use_id: v.call_id(n),
            content: "ok".into(),
            is_error: false,
        };
        let cases: Vec<(&str, Vec<ToolResult>)> = vec![
            ("missing", vec![r(1)]),
            ("none", vec![]),
            ("extra", vec![r(1), r(2), r(3)]),
            ("duplicate", vec![r(1), r(1)]),
            ("reordered", vec![r(2), r(1)]),
            ("foreign", vec![r(1), r(9)]),
        ];
        for (label, results) in cases {
            let req = turn.resumed(&held, results);
            assert_eq!(
                refusal_of(provider.complete(&req).map(drop)),
                "request refused: continuation result_mismatch",
                "{} {label}",
                v.name()
            );
            assert!(matches!(
                outcome(&req),
                ContinuationOutcome::Refused(ContinuationRefusal::ResultMismatch)
            ));
        }
        assert_eq!(transport.posts(), posts, "{}", v.name());
    }
}

#[test]
fn vendor_artifacts_a_failed_operation_is_an_error_result() {
    for v in VENDORS {
        let transport = Posts::with(&[v.first_reply(), v.final_reply()]);
        let provider = v.driver(&transport);
        let turn = v.turn();
        let (calls, held) = start(v, &turn, &transport, &*provider);
        let failed = ToolResult {
            tool_use_id: calls[0].id.clone(),
            content: "the calendar is unavailable".into(),
            is_error: true,
        };
        provider
            .complete(&turn.resumed(&held, vec![failed]))
            .expect("the turn still completes");
        let sent = transport.body(1);
        assert!(sent.contains("the calendar is unavailable"), "{}", v.name());
        if v == V::Gemini {
            assert!(sent.contains(r#""response":{"error":"the calendar is unavailable"}"#));
        }
    }
}

#[test]
fn vendor_artifacts_refuse_replies_they_cannot_keep_whole() {
    for v in VENDORS {
        for (label, reply) in v.malformed_replies() {
            let transport = Posts::with(&[&reply]);
            let provider = v.driver(&transport);
            let first = v.turn().first();
            let result = provider.complete(&first);
            let published = first.continuation().and_then(ContinuationRequest::outcome);
            assert!(
                !matches!(published, Some(ContinuationOutcome::ToolUse { .. })),
                "{} {label}",
                v.name()
            );
            if label == "usage missing" {
                // Nothing trustworthy to bill: a typed error and no handle.
                assert!(result.is_err(), "{} {label}", v.name());
                assert!(
                    matches!(
                        published,
                        Some(ContinuationOutcome::Refused(ContinuationRefusal::Malformed)) | None
                    ),
                    "{} {label}: {published:?}",
                    v.name()
                );
                continue;
            }
            // A parsed reply with usage is billable: it comes back with its usage, no text, no
            // calls and no handle, and says why it was refused.
            let response = result.unwrap_or_else(|_| panic!("{} {label}: not billable", v.name()));
            assert_eq!(response.usage.input_tokens, 11, "{} {label}", v.name());
            assert!(response.usage.output_tokens > 0, "{} {label}", v.name());
            assert!(response.text.is_empty(), "{} {label}", v.name());
            assert_eq!(
                response.stop_reason,
                StopReason::ProviderStop("continuation_refused".into()),
                "{} {label}",
                v.name()
            );
            assert!(
                matches!(
                    published,
                    Some(ContinuationOutcome::Refused(ContinuationRefusal::Malformed))
                ),
                "{} {label}: {published:?}",
                v.name()
            );
            assert_eq!(transport.posts(), 1, "{} {label}", v.name());
        }
    }
}

#[test]
fn vendor_artifacts_a_capped_reply_is_billable_and_never_a_completed_turn() {
    for v in VENDORS {
        let transport = Posts::with(&[&v.capped_reply()]);
        let provider = v.driver(&transport);
        let first = v.turn().first();
        let reply = provider.complete(&first).expect("a billable reply");
        assert_eq!(reply.stop_reason, StopReason::MaxTokens, "{}", v.name());
        assert_eq!(reply.usage.input_tokens, 11);
        assert!(matches!(
            outcome(&first),
            ContinuationOutcome::Refused(ContinuationRefusal::OutputCapped)
        ));
    }
}

#[test]
fn vendor_artifacts_a_second_tool_round_is_refused() {
    for v in VENDORS {
        let transport = Posts::with(&[v.first_reply(), v.first_reply()]);
        let provider = v.driver(&transport);
        let turn = v.turn();
        let (calls, held) = start(v, &turn, &transport, &*provider);
        let second = turn.resumed(&held, results_of(&calls));
        let reply = provider.complete(&second).expect("a billable reply");
        assert_eq!(reply.usage.input_tokens, 11);
        assert!(
            matches!(
                outcome(&second),
                ContinuationOutcome::Refused(ContinuationRefusal::ToolLoop)
            ),
            "{}",
            v.name()
        );
    }
}

/// A reply the driver refused as a turn but whose usage it read: billable, with no text, calls or
/// handle, and a published refusal.
fn billable_refusal(
    label: &str,
    result: Result<maos_domain::ports::inference::InferenceResponse, ProviderError>,
    req: &InferenceRequest,
) {
    let response = result.unwrap_or_else(|e| panic!("{label}: not billable: {e}"));
    assert_eq!(response.usage.input_tokens, 11, "{label}");
    assert!(response.usage.output_tokens > 0, "{label}");
    assert!(response.text.is_empty(), "{label}");
    assert!(
        matches!(
            outcome(req),
            ContinuationOutcome::Refused(ContinuationRefusal::Malformed)
        ),
        "{label}"
    );
}

#[test]
fn vendor_artifacts_refuse_a_reply_over_the_turn_limits_and_keep_one_at_them() {
    let max_arg = |v: V| {
        // The argument object renders to exactly 16 KiB when padded so.
        let base = json!({"start": "2026-12-19T00:00:00Z", "end": "2026-12-20T00:00:00Z",
                          "pad": "", "n": 1})
        .to_string()
        .len();
        let _ = v;
        16 * 1024 - base
    };
    for v in VENDORS {
        let over: Vec<(&str, String)> = vec![
            ("nine calls", v.calls_reply(9, 0, 1)),
            ("argument over 16 KiB", v.calls_reply(1, max_arg(v) + 1, 1)),
            ("sixty-five blocks", v.calls_reply(1, 0, 64)),
        ];
        for (label, reply) in over {
            if v == V::Kimi && label == "sixty-five blocks" {
                continue; // a Kimi message has no block list; its calls are bounded at eight
            }
            let transport = Posts::with(&[&reply]);
            let first = v.turn().first();
            let result = v.driver(&transport).complete(&first);
            billable_refusal(&format!("{} {label}", v.name()), result, &first);
        }
        // At the limits the same shapes are a turn.
        let at: Vec<(&str, String, usize)> = vec![
            ("eight calls", v.calls_reply(8, 0, 1), 8),
            ("argument of 16 KiB", v.calls_reply(1, max_arg(v), 1), 1),
            ("sixty-four blocks", v.calls_reply(1, 0, 63), 1),
        ];
        for (label, reply, expected) in at {
            let transport = Posts::with(&[&reply]);
            let first = v.turn().first();
            v.driver(&transport)
                .complete(&first)
                .unwrap_or_else(|e| panic!("{} {label}: {e}", v.name()));
            assert_eq!(
                calls_and_held(&first).0.len(),
                expected,
                "{} {label}",
                v.name()
            );
        }

        // The artifact itself is bounded at 1 MiB.
        let mut huge = v.reply_json();
        let pad = "x".repeat(1024 * 1024);
        match v {
            V::OpenAi => huge["output"][0]["encrypted_content"] = json!(pad),
            V::Gemini => {
                huge["candidates"][0]["content"]["parts"][0]["thoughtSignature"] = json!(pad)
            }
            V::Kimi => huge["choices"][0]["message"]["reasoning_content"] = json!(pad),
        }
        let transport = Posts::with(&[&huge.to_string()]);
        let first = v.turn().first();
        let result = v.driver(&transport).complete(&first);
        billable_refusal(&format!("{} artifact over 1 MiB", v.name()), result, &first);

        // A reply past the envelope is refused before any value is built, so it has no usage.
        let mut vast = huge.clone();
        match v {
            V::OpenAi => {
                vast["output"][0]["encrypted_content"] = json!("x".repeat(2 * 1024 * 1024))
            }
            V::Gemini => {
                vast["candidates"][0]["content"]["parts"][0]["thoughtSignature"] =
                    json!("x".repeat(2 * 1024 * 1024))
            }
            V::Kimi => {
                vast["choices"][0]["message"]["reasoning_content"] =
                    json!("x".repeat(2 * 1024 * 1024))
            }
        }
        let transport = Posts::with(&[&vast.to_string()]);
        let first = v.turn().first();
        assert!(
            v.driver(&transport).complete(&first).is_err(),
            "{}",
            v.name()
        );
        assert!(matches!(
            outcome(&first),
            ContinuationOutcome::Refused(ContinuationRefusal::Malformed)
        ));

        // Results: 32 KiB each is a turn, one more byte is refused before the wire.
        let transport = Posts::with(&[v.first_reply()]);
        let provider = v.driver(&transport);
        let turn = v.turn();
        let (calls, held) = start(v, &turn, &transport, &*provider);
        let sized = |n: usize| ToolResult {
            content: "r".repeat(n),
            ..events_result(&calls[0])
        };
        provider
            .check_intent(&turn.resumed(&held, vec![sized(32 * 1024)]))
            .expect("a result at the limit");
        let req = turn.resumed(&held, vec![sized(32 * 1024 + 1)]);
        assert_eq!(
            refusal_of(provider.check_intent(&req)),
            "request refused: continuation malformed",
            "{}",
            v.name()
        );
        assert_eq!(transport.posts(), 1);
    }
    // All results of a turn together: eight at 32 KiB exceed 256 KiB with their ids.
    for v in [V::OpenAi, V::Gemini, V::Kimi] {
        let transport = Posts::with(&[&v.calls_reply(8, 0, 1)]);
        let provider = v.driver(&transport);
        let turn = v.turn();
        let (calls, held) = start(v, &turn, &transport, &*provider);
        let big: Vec<ToolResult> = calls
            .iter()
            .map(|call| ToolResult {
                content: "r".repeat(32 * 1024),
                ..events_result(call)
            })
            .collect();
        assert_eq!(
            refusal_of(provider.check_intent(&turn.resumed(&held, big))),
            "request refused: continuation malformed",
            "{}",
            v.name()
        );
    }
}

#[test]
fn vendor_artifacts_unsupported_surfaces_are_refused_before_the_wire() {
    // A pin, identity, endpoint, schema or system prompt no note documents.
    let cases: Vec<(&str, V, Build, Change)> = vec![
        (
            "chat model on the openai identity",
            V::OpenAi,
            Box::new(|t| {
                V::OpenAi.driver_for(t, V::OpenAi.endpoint(), "gpt-4o-mini", V::OpenAi.key())
            }),
            Box::new(|_| {}),
        ),
        (
            "undeclared sol version",
            V::OpenAi,
            Box::new(|t| {
                V::OpenAi.driver_for(t, V::OpenAi.endpoint(), "gpt-6.2-sol", V::OpenAi.key())
            }),
            Box::new(|_| {}),
        ),
        (
            "kimi pin on the openai identity",
            V::OpenAi,
            Box::new(|t| {
                V::OpenAi.driver_for(t, V::OpenAi.endpoint(), "kimi-k3.1-pro", V::OpenAi.key())
            }),
            Box::new(|_| {}),
        ),
        (
            "sol pin on the kimi identity",
            V::Kimi,
            Box::new(|t| V::Kimi.driver_for(t, V::Kimi.endpoint(), "gpt-6-sol", V::Kimi.key())),
            Box::new(|_| {}),
        ),
        (
            "other kimi pin",
            V::Kimi,
            Box::new(|t| V::Kimi.driver_for(t, V::Kimi.endpoint(), "kimi-k3-pro", V::Kimi.key())),
            Box::new(|_| {}),
        ),
        (
            "vertex endpoint",
            V::Gemini,
            Box::new(|t| {
                V::Gemini.driver_at(
                    t,
                    "https://us-central1-aiplatform.googleapis.com",
                    V::Gemini.key(),
                )
            }),
            Box::new(|_| {}),
        ),
        (
            "gemini endpoint with a path",
            V::Gemini,
            Box::new(|t| {
                V::Gemini.driver_at(
                    t,
                    "https://generativelanguage.googleapis.com/v1",
                    V::Gemini.key(),
                )
            }),
            Box::new(|_| {}),
        ),
        (
            "other gemini model",
            V::Gemini,
            Box::new(|t| {
                V::Gemini.driver_for(t, V::Gemini.endpoint(), "gemini-3.5-flash", V::Gemini.key())
            }),
            Box::new(|_| {}),
        ),
        (
            "another origin on the openai identity",
            V::OpenAi,
            Box::new(|t| V::OpenAi.driver_at(t, "https://api.example.com", V::OpenAi.key())),
            Box::new(|_| {}),
        ),
        (
            "another origin on the kimi identity",
            V::Kimi,
            Box::new(|t| V::Kimi.driver_at(t, "https://api.openai.com", V::Kimi.key())),
            Box::new(|_| {}),
        ),
        (
            "another origin on the gemini identity",
            V::Gemini,
            Box::new(|t| {
                V::Gemini.driver_at(t, "https://generativelanguage.example.net", V::Gemini.key())
            }),
            Box::new(|_| {}),
        ),
        (
            "plain http endpoint",
            V::OpenAi,
            Box::new(|t| V::OpenAi.driver_at(t, "http://api.openai.com", V::OpenAi.key())),
            Box::new(|_| {}),
        ),
    ];
    for (label, v, build, change) in cases {
        let transport = Posts::with(&[]);
        let provider = build(&transport);
        let mut turn = v.turn();
        change(&mut turn);
        for entry in [
            "complete",
            "check_intent",
            "complete_recorded",
            "check_recording",
        ] {
            let req = turn.first();
            let result = match entry {
                "complete" => provider.complete(&req).map(drop),
                "check_intent" => provider.check_intent(&req),
                "complete_recorded" => provider.complete_recorded(&req).map(drop),
                _ => provider.check_recording(&req),
            };
            assert_eq!(
                refusal_of(result),
                "request refused: continuation provider_unsupported",
                "{label} {entry}"
            );
            assert!(matches!(
                outcome(&req),
                ContinuationOutcome::Refused(ContinuationRefusal::ProviderUnsupported)
            ));
        }
        assert_eq!(transport.posts(), 0, "{label}");
    }

    // An unsupported tool schema or an insufficiently evidenced system prompt
    // is malformed before any POST.
    let schemas: Vec<(&str, Value)> = vec![
        (
            "reference",
            json!({"type": "object", "properties": {"a": {"$ref": "#/defs/a"}}}),
        ),
        ("combinator", json!({"type": "object", "oneOf": []})),
        ("not an object", json!({"type": "string"})),
        (
            "unknown type",
            json!({"type": "object", "properties": {"a": {"type": "null"}}}),
        ),
        (
            "required but unlisted",
            json!({"type": "object", "required": ["x"]}),
        ),
    ];
    for v in VENDORS {
        for (label, schema) in &schemas {
            let transport = Posts::with(&[]);
            let provider = v.driver(&transport);
            let mut turn = v.turn();
            turn.tools[0].input_schema = schema.clone();
            let req = turn.first();
            assert_eq!(
                refusal_of(provider.complete(&req).map(drop)),
                "request refused: continuation malformed",
                "{} {label}",
                v.name()
            );
            assert_eq!(transport.posts(), 0);
        }
        let models: &[&str] = match v {
            V::OpenAi => &["gpt-5.6-sol", "gpt-6-sol", "gpt-6.1-sol", "gpt-6-luna"],
            V::Gemini => &["gemini-3.5-flash-lite"],
            V::Kimi => &["kimi-k3.1-pro"],
        };
        for model in models {
            let transport = Posts::with(&[]);
            let provider = v.driver_for(&transport, v.endpoint(), model, v.key());
            let mut turn = v.turn();
            turn.system = Some("SYSTEM-INITIAL-SENTINEL".into());
            let req = turn.first();
            let diagnostic = refusal_of(provider.complete(&req).map(drop));
            let evidence = match v {
                V::OpenAi => "O-06",
                V::Gemini => "G-05",
                V::Kimi => "K-06",
            };
            assert!(
                diagnostic.contains("continuation evidence is insufficient"),
                "{diagnostic}"
            );
            assert!(diagnostic.contains(evidence), "{diagnostic}");
            assert!(!diagnostic.contains("SYSTEM-INITIAL-SENTINEL"));
            assert!(!diagnostic.contains(v.key()));
            assert!(matches!(
                outcome(&req),
                ContinuationOutcome::Refused(ContinuationRefusal::Malformed)
            ));
            assert_eq!(transport.posts(), 0);
        }
    }
    // The additional keys a wire documents are admitted on that wire only.
    let transport = Posts::with(&[V::OpenAi.first_reply()]);
    let mut turn = V::OpenAi.turn();
    turn.tools[0].input_schema =
        json!({"type": "object", "properties": {}, "additionalProperties": false});
    V::OpenAi
        .driver(&transport)
        .complete(&turn.first())
        .expect("the documented key is admitted");
    let transport = Posts::with(&[V::Gemini.first_reply()]);
    let mut turn = V::Gemini.turn();
    turn.tools[0].input_schema =
        json!({"type": "object", "properties": {}, "additionalProperties": false});
    assert!(V::Gemini
        .driver(&transport)
        .complete(&turn.first())
        .is_err());
    assert_eq!(transport.posts(), 0);
}

#[test]
fn vendor_artifacts_binding_mismatch_is_recorded_for_every_component_before_any_transport() {
    for v in VENDORS {
        let transport = Posts::with(&[v.first_reply()]);
        let provider = v.driver(&transport);
        let turn = v.turn();
        let (calls, held) = start(v, &turn, &transport, &*provider);
        let results = || results_of(&calls);
        provider
            .check_intent(&turn.resumed(&held, results()))
            .expect("an unchanged context is accepted");

        let mut changes: Vec<(&str, Change)> = vec![
            ("prompt", Box::new(|t| t.prompt.push_str(" and tomorrow"))),
            (
                "system",
                Box::new(|t| t.system = Some("another system".into())),
            ),
            (
                "tool schema",
                Box::new(|t| t.tools[0].input_schema = json!({"type": "object"})),
            ),
            (
                "tool description",
                Box::new(|t| t.tools[0].description.push('!')),
            ),
            (
                "tool added",
                Box::new(|t| {
                    t.tools.push(ToolDefinition {
                        name: "list_tasks".into(),
                        description: "List open tasks.".into(),
                        input_schema: json!({"type": "object", "properties": {}}),
                    })
                }),
            ),
            (
                "tool order",
                Box::new(|t| {
                    t.tools.push(ToolDefinition {
                        name: "list_tasks".into(),
                        description: "List open tasks.".into(),
                        input_schema: json!({"type": "object", "properties": {}}),
                    });
                    t.tools.reverse();
                }),
            ),
            ("principal", Box::new(|t| t.principal = "bob")),
            ("task", Box::new(|t| t.task = "task-2")),
            ("spirit pid", Box::new(|t| t.token = token(1, 8))),
        ];
        changes.extend(v.own_changes());
        for (label, change) in changes {
            let mut changed = turn.clone();
            change(&mut changed);
            let req = changed.resumed(&held, results());
            assert_eq!(
                refusal_of(provider.check_intent(&req)),
                "request refused: continuation binding_mismatch",
                "{} {label}",
                v.name()
            );
            assert!(
                matches!(
                    outcome(&req),
                    ContinuationOutcome::Dropped(ContinuationRefusal::BindingMismatch)
                ),
                "{} {label}: {:?}",
                v.name(),
                outcome(&req)
            );
            let direct = changed.resumed(&held, results());
            let message = refusal_of(provider.complete(&direct).map(drop));
            assert_eq!(message, "request refused: continuation binding_mismatch");
            for fixed in [v.model(), v.key(), "alice", "bob", "task-1"] {
                assert!(!message.contains(fixed), "{} {label}: {message}", v.name());
            }
        }
        assert_eq!(
            transport.posts(),
            1,
            "{}: no changed context reached the wire",
            v.name()
        );
    }
}

#[test]
fn vendor_artifacts_binding_mismatch_is_recorded_for_another_driver_credential_endpoint_and_vendor()
{
    for v in VENDORS {
        let transport = Posts::with(&[v.first_reply()]);
        let provider = v.driver(&transport);
        let turn = v.turn();
        let (calls, held) = start(v, &turn, &transport, &*provider);
        let resumed = || turn.resumed(&held, results_of(&calls));

        // The same credential bytes on a new instance collide on the rate
        // fingerprint and differ in generation; a rotated credential is forced to
        // collide as well by identical fingerprints being irrelevant to the bind.
        let reloaded = v.driver(&transport);
        assert_eq!(
            reloaded.credential_fingerprint(),
            provider.credential_fingerprint()
        );
        let other_endpoint = v.driver_at(&transport, &format!("{}/", v.endpoint()), v.key());
        let rotated_key = format!("{}-ROTATED", v.key());
        let rotated = v.driver_at(&transport, v.endpoint(), &rotated_key);
        for (label, other) in [
            ("reloaded", &reloaded),
            ("endpoint", &other_endpoint),
            ("rotated", &rotated),
        ] {
            let req = resumed();
            assert_eq!(
                refusal_of(other.check_intent(&req)),
                "request refused: continuation binding_mismatch",
                "{} {label}",
                v.name()
            );
            assert!(matches!(
                outcome(&req),
                ContinuationOutcome::Dropped(ContinuationRefusal::BindingMismatch)
            ));
            assert!(other.complete(&resumed()).is_err(), "{} {label}", v.name());
        }
        assert_eq!(transport.posts(), 1);
        provider
            .check_intent(&resumed())
            .expect("the issuing driver accepts it");

        // Another vendor's driver, and the Anthropic driver, never accept it.
        for w in VENDORS.into_iter().filter(|w| *w != v) {
            let other = w.driver(&transport);
            let req = resumed();
            assert!(
                other.check_intent(&req).is_err(),
                "{} -> {}",
                v.name(),
                w.name()
            );
            assert!(
                matches!(
                    outcome(&req),
                    ContinuationOutcome::Dropped(
                        ContinuationRefusal::BindingMismatch
                            | ContinuationRefusal::ProviderUnsupported
                    )
                ),
                "{} -> {}: {:?}",
                v.name(),
                w.name(),
                outcome(&req)
            );
        }
        let anthropic = AnthropicProvider::with_api_key(
            maos_domain::outbound::fixture::policed(transport.clone()),
            ENDPOINT.into(),
            "claude-haiku-5-5".into(),
            "sk-ant-api03-CONTINUATION-TEST-KEY-0123456789".into(),
        )
        .unwrap();
        let req = resumed();
        assert_eq!(
            refusal_of(anthropic.check_intent(&req)),
            "request refused: continuation binding_mismatch"
        );
        assert_eq!(transport.posts(), 1);
    }

    // Every vendor's artifact is refused by the other kinds' drivers in the same way
    // when the Anthropic artifact reaches a vendor driver.
    let transport = Posts::with(&[super::FIRST_REPLY]);
    let anthropic = AnthropicProvider::with_api_key(
        maos_domain::outbound::fixture::policed(transport.clone()),
        ENDPOINT.into(),
        "claude-haiku-5-5".into(),
        super::KEY.into(),
    )
    .unwrap();
    let turn = V::OpenAi.turn();
    let first = turn.first();
    anthropic.complete(&first).expect("anthropic first turn");
    let (calls, held) = calls_and_held(&first);
    for v in VENDORS {
        let req = v.turn().resumed(&held, results_of(&calls));
        assert!(
            v.driver(&transport).check_intent(&req).is_err(),
            "{}",
            v.name()
        );
        assert!(matches!(
            outcome(&req),
            ContinuationOutcome::Dropped(ContinuationRefusal::BindingMismatch)
        ));
    }
}

#[test]
fn vendor_artifacts_replay_stand_ins_tampered_bytes_and_answered_contexts_are_refused() {
    for v in VENDORS {
        let transport = Posts::with(&[v.first_reply(), v.final_reply()]);
        let provider = v.driver(&transport);
        let turn = v.turn();
        let (calls, held) = start(v, &turn, &transport, &*provider);
        // A stand-in made from evidence alone never reaches the wire.
        let stand_in = HeldContinuation::replay_only(held.evidence());
        for entry in ["complete", "check_intent"] {
            let req = turn.resumed(&stand_in, results_of(&calls));
            let result = if entry == "complete" {
                provider.complete(&req).map(drop)
            } else {
                provider.check_intent(&req)
            };
            assert_eq!(
                refusal_of(result),
                "request refused: continuation replay_only",
                "{} {entry}",
                v.name()
            );
            assert!(matches!(
                outcome(&req),
                ContinuationOutcome::Dropped(ContinuationRefusal::ReplayOnly)
            ));
        }
        // The same binding over other bytes is not the artifact it was issued for.
        let tampered = HeldContinuation::new(
            v.kind(),
            held.bytes().iter().rev().copied().collect(),
            *held.binding(),
        );
        let req = turn.resumed(&tampered, results_of(&calls));
        assert!(provider.check_intent(&req).is_err());
        assert!(matches!(
            outcome(&req),
            ContinuationOutcome::Dropped(ContinuationRefusal::BindingMismatch)
        ));
        assert_eq!(transport.posts(), 1);
        // A context answers once; sent again it is refused without a second POST.
        let second = turn.resumed(&held, results_of(&calls));
        provider.complete(&second).expect("answered");
        assert_eq!(transport.posts(), 2);
        assert!(provider.complete(&second).is_err(), "{}", v.name());
        assert_eq!(transport.posts(), 2);
    }
}

#[test]
fn vendor_artifacts_a_rejection_of_a_resumed_request_keeps_no_vendor_text() {
    let canaries = ["CANARY-INPUT-2b", "CANARY-RESULT-3c", "CANARY-SIGNATURE-4d"];
    let quoted = format!(
        "the request quoted {} {} {}",
        canaries[0], canaries[1], canaries[2]
    );
    for v in VENDORS {
        let mut first_reply = v.reply_json();
        match v {
            V::OpenAi => {
                first_reply["output"][0]["encrypted_content"] = json!(canaries[2]);
                first_reply["output"][1]["arguments"] =
                    json!(json!({"start": canaries[0], "end": "e"}).to_string());
            }
            V::Gemini => {
                first_reply["candidates"][0]["content"]["parts"][0]["thoughtSignature"] =
                    json!(canaries[2]);
                first_reply["candidates"][0]["content"]["parts"][0]["functionCall"]["args"]
                    ["start"] = json!(canaries[0]);
            }
            V::Kimi => {
                first_reply["choices"][0]["message"]["reasoning_content"] = json!(canaries[2]);
                first_reply["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"] =
                    json!(json!({"start": canaries[0], "end": "e"}).to_string());
            }
        }
        for (status, header, expected_retry) in [
            (400, None, None),
            (429, Some("2".to_owned()), Some(2000)),
            (429, Some("soon".to_owned()), None),
            (503, None, None),
        ] {
            let transport = Posts::scripted(vec![
                (200, first_reply.to_string(), None),
                (status, quoted.clone(), header),
            ]);
            let provider = v.driver(&transport);
            let turn = v.turn();
            let (calls, held) = start(v, &turn, &transport, &*provider);
            let result = ToolResult {
                content: canaries[1].into(),
                ..events_result(&calls[0])
            };
            let error = provider
                .complete(&turn.resumed(&held, vec![result]))
                .expect_err("rejected");
            let shown = format!("{error:?} {error}");
            for canary in canaries {
                assert!(!shown.contains(canary), "{} {status}: {shown}", v.name());
            }
            match error {
                ProviderError::ProviderRejected {
                    status: seen,
                    body,
                    retry_after_ms,
                } => {
                    assert_eq!(seen, status);
                    assert!(
                        body.starts_with("[body withheld")
                            || body.starts_with("the provider rejected"),
                        "{body}"
                    );
                    assert_eq!(retry_after_ms, expected_retry, "{} {status}", v.name());
                }
                other => panic!("expected a rejection, got {other:?}"),
            }
        }
        // A request without a continuation keeps its bounded excerpt, except on
        // the Responses route, which never keeps vendor prose.
        let transport = Posts::scripted(vec![(503, quoted.clone(), None)]);
        let plain = v.driver(&transport).complete(&v.turn().base());
        match plain {
            Err(ProviderError::ProviderRejected { body, .. }) if v == V::OpenAi => {
                assert!(!body.contains("the request quoted"), "{}: {body}", v.name());
            }
            Err(ProviderError::ProviderRejected { body, .. }) => {
                assert!(body.contains("the request quoted"), "{}: {body}", v.name());
            }
            other => panic!("{}: expected a rejection, got {other:?}", v.name()),
        }
    }
}

#[test]
fn vendor_artifacts_a_served_model_other_than_the_requested_publishes_no_handle() {
    use maos_domain::ports::inference::ModelObservation;
    for v in VENDORS {
        let cases = [
            (
                "another model",
                v.with_model(Some("other-model-MARKER-9z")),
                ContinuationRefusal::ReturnedModelMismatch,
            ),
            (
                "no model",
                v.with_model(None),
                ContinuationRefusal::ReturnedModelMissing,
            ),
            (
                "an alias spelling",
                v.with_model(Some(&format!("{}-0001", v.model()))),
                ContinuationRefusal::ReturnedModelMismatch,
            ),
            (
                "an echoed credential",
                v.with_model(Some(v.key())),
                ContinuationRefusal::ReturnedModelMissing,
            ),
        ];
        for (label, reply, expected) in cases {
            // Without a capture slot the exchange fails and no handle exists.
            let transport = Posts::with(&[&reply]);
            let first = v.turn().first();
            assert!(
                v.driver(&transport).complete(&first).is_err(),
                "{} {label}",
                v.name()
            );
            assert!(
                matches!(outcome(&first), ContinuationOutcome::Refused(why) if *why == expected),
                "{} {label}: {:?}",
                v.name(),
                outcome(&first)
            );
            // With the host's capture slot the reply is returned for accounting: its
            // usage is kept, its text withheld, and nothing names the returned model.
            let transport = Posts::with(&[&reply]);
            let slot = Arc::new(std::sync::OnceLock::<ModelObservation>::new());
            let first = v.turn().first().with_model_observation(Arc::clone(&slot));
            let response = v
                .driver(&transport)
                .complete(&first)
                .unwrap_or_else(|e| panic!("{} {label}: {e}", v.name()));
            assert!(response.text.is_empty(), "{} {label}", v.name());
            assert_eq!(response.usage.input_tokens, 11, "usage is kept");
            let seen = slot.get().expect("observation");
            assert_eq!(seen.requested_model, v.model());
            assert_eq!(seen.returned_model, None, "{} {label}", v.name());
            assert_eq!(response.provider_attribution.model_id, None, "{label}");
            assert!(
                matches!(outcome(&first), ContinuationOutcome::Refused(why) if *why == expected),
                "{} {label}",
                v.name()
            );
            let shown = format!("{response:?} {seen:?} {:?}", outcome(&first));
            assert!(
                !shown.contains("MARKER-9z") && !shown.contains(v.key()),
                "{} {label}: {shown}",
                v.name()
            );
        }
        // The control: the requested model publishes the handle.
        let transport = Posts::with(&[v.first_reply()]);
        let first = v.turn().first();
        v.driver(&transport)
            .complete(&first)
            .expect("matching model");
        assert!(matches!(
            outcome(&first),
            ContinuationOutcome::ToolUse { .. }
        ));

        // A final answer from another model is not a completed turn either.
        let mut other: Value = serde_json::from_str(v.final_reply()).unwrap();
        let key = if v == V::Gemini {
            "modelVersion"
        } else {
            "model"
        };
        other[key] = json!("other-model-MARKER-9z");
        let transport = Posts::with(&[v.first_reply(), &other.to_string()]);
        let provider = v.driver(&transport);
        let turn = v.turn();
        let (calls, held) = start(v, &turn, &transport, &*provider);
        let second = turn.resumed(&held, results_of(&calls));
        assert!(provider.complete(&second).is_err());
        assert!(matches!(
            outcome(&second),
            ContinuationOutcome::Refused(ContinuationRefusal::ReturnedModelMismatch)
        ));
    }
}

#[test]
fn vendor_artifacts_secrecy_no_marker_reaches_an_error_a_debug_rendering_or_the_outcome() {
    const MARKERS: [&str; 4] = [
        "ARTIFACT-MARKER-7f3a",
        "ARGUMENT-MARKER-1c2d",
        "RESULT-MARKER-5e6f",
        "REJECTION-MARKER-8a9b",
    ];
    for v in VENDORS {
        let mut reply = v.reply_json();
        match v {
            V::OpenAi => {
                reply["output"][0]["encrypted_content"] = json!(MARKERS[0]);
                reply["output"][0]["id"] = json!(MARKERS[0]);
                reply["output"][1]["arguments"] =
                    json!(json!({"start": MARKERS[1], "end": "e"}).to_string());
            }
            V::Gemini => {
                reply["candidates"][0]["content"]["parts"][0]["thoughtSignature"] =
                    json!(MARKERS[0]);
                reply["candidates"][0]["content"]["parts"][0]["functionCall"]["args"]["start"] =
                    json!(MARKERS[1]);
            }
            V::Kimi => {
                reply["choices"][0]["message"]["reasoning_content"] = json!(MARKERS[0]);
                reply["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"] =
                    json!(json!({"start": MARKERS[1], "end": "e"}).to_string());
            }
        }
        let transport = Posts::scripted(vec![
            (200, reply.to_string(), None),
            (400, format!("rejected: {}", MARKERS[3]), None),
        ]);
        let provider = v.driver(&transport);
        let mut turn = v.turn();
        turn.prompt = "a question".into();
        let first = turn.first();
        let response = provider.complete(&first).expect("first turn");
        let (calls, held) = calls_and_held(&first);
        let result = ToolResult {
            content: MARKERS[2].into(),
            ..events_result(&calls[0])
        };
        let resumed = turn.resumed(&held, vec![result.clone()]);
        let error = provider.complete(&resumed).expect_err("rejected");
        // A refusal of a changed context.
        let mut other = turn.clone();
        other.principal = "mallory";
        let refused = other.resumed(&held, vec![result.clone()]);
        let refusal = provider.complete(&refused).expect_err("dropped");
        let sinks = [
            format!("{response:?}"),
            format!("{error:?} {error}"),
            format!("{refusal:?} {refusal}"),
            format!("{:?}", outcome(&first)),
            format!("{:?}", outcome(&refused)),
            format!("{held:?}"),
            format!("{calls:?}"),
            format!("{result:?}"),
            format!("{first:?}"),
            format!("{resumed:?}"),
            format!("{:?}", turn.tools),
        ];
        for (i, sink) in sinks.iter().enumerate() {
            for marker in MARKERS {
                assert!(
                    !sink.contains(marker),
                    "{} sink {i} leaks {marker}",
                    v.name()
                );
            }
        }
        // The wire carried them (the test sees them there), and only there.
        assert!(transport.body(1).contains(MARKERS[0]));
        assert!(transport.body(1).contains(MARKERS[2]));
    }
}

#[test]
fn vendor_artifacts_ollama_has_no_artifact_kind_and_ordinary_requests_stay_served() {
    let transport = Posts::with(&[&default_reply("ollama", "chat", "llama3.1:8b")]);
    let provider = ollama(&transport, "llama3.1:8b");
    let turn = V::OpenAi.turn();
    // A first turn and a resumed turn carrying any held artifact are both refused.
    let held = HeldContinuation::new(
        ContinuationKind::KimiAssistantMessage,
        b"{}".to_vec(),
        [0; 32],
    );
    for (label, req) in [
        ("first", turn.first()),
        ("resumed", turn.resumed(&held, vec![])),
    ] {
        for entry in [
            "complete",
            "check_intent",
            "complete_recorded",
            "check_recording",
        ] {
            let result = match entry {
                "complete" => provider.complete(&req).map(drop),
                "check_intent" => provider.check_intent(&req),
                "complete_recorded" => provider.complete_recorded(&req).map(drop),
                _ => provider.check_recording(&req),
            };
            assert_eq!(
                refusal_of(result),
                "request refused: continuation provider_unsupported",
                "{label} {entry}"
            );
        }
    }
    assert_eq!(transport.posts(), 0, "no transport call");
    // A request without a continuation is served as before.
    let reply = provider
        .complete(&turn.base())
        .expect("an ordinary request");
    assert_eq!(reply.text, "faithful");
    assert_eq!(transport.posts(), 1);
}

#[test]
fn vendor_artifacts_every_driver_path_refuses_an_invalid_continuation_before_the_wire() {
    for v in VENDORS {
        let transport = Posts::with(&[]);
        let provider = v.driver(&transport);
        let turn = v.turn();
        // No authenticated owner, a malformed tool list, and results with no artifact.
        type Build = Box<dyn Fn() -> InferenceRequest>;
        let owner = turn.owner();
        let base = turn.clone();
        let unowned: Build = Box::new({
            let base = base.clone();
            move || {
                base.base()
                    .with_continuation(ContinuationRequest::first_turn(
                        None,
                        None,
                        vec![super::list_events()],
                    ))
            }
        });
        let no_tools: Build = Box::new({
            let (base, owner) = (base.clone(), owner.clone());
            move || {
                base.base()
                    .with_continuation(ContinuationRequest::first_turn(owner.clone(), None, vec![]))
            }
        });
        let kind = v.kind();
        let stand_in: Build = Box::new({
            let (base, owner) = (base.clone(), owner.clone());
            move || {
                base.base().with_continuation(ContinuationRequest::resumed(
                    owner.clone(),
                    None,
                    vec![super::list_events()],
                    HeldContinuation::replay_only(
                        maos_domain::ports::continuation::ContinuationEvidence::of(kind, b"x"),
                    ),
                    vec![],
                ))
            }
        });
        for (label, build, expected) in [
            ("unowned", &unowned, "owner_missing"),
            ("no tools", &no_tools, "malformed"),
            ("stand-in", &stand_in, "replay_only"),
        ] {
            for entry in ["complete", "check_intent"] {
                let req = build();
                let result = if entry == "complete" {
                    provider.complete(&req).map(drop)
                } else {
                    provider.check_intent(&req)
                };
                assert!(
                    refusal_of(result).ends_with(expected),
                    "{} {label} {entry}",
                    v.name()
                );
            }
            for entry in ["complete_recorded", "check_recording"] {
                let req = build();
                let result = if entry == "complete_recorded" {
                    provider.complete_recorded(&req).map(drop)
                } else {
                    provider.check_recording(&req)
                };
                assert_eq!(
                    refusal_of(result),
                    "request refused: continuation recording_unsupported",
                    "{} {label} {entry}",
                    v.name()
                );
            }
        }
        assert_eq!(transport.posts(), 0, "{}", v.name());
    }
}

#[test]
fn vendor_artifacts_anthropic_keeps_signed_redacted_and_absent_thinking_and_parallel_calls_on_the_selected_version(
) {
    let tool_use = |n: usize| {
        json!({"type": "tool_use", "id": format!("toolu_synthetic_{n:02}"), "name": "list_events",
               "input": {"start": "2026-12-19T00:00:00Z", "end": "2026-12-20T00:00:00Z", "n": n}})
    };
    let signed = json!({"type": "thinking", "thinking": "",
        "signature": "SYNTHETIC-PLACEHOLDER-SIGNATURE-NOT-A-VENDOR-VALUE"});
    let redacted = json!({"type": "redacted_thinking",
        "data": "SYNTHETIC-PLACEHOLDER-REDACTED-NOT-A-VENDOR-VALUE"});
    let text = json!({"type": "text", "text": "I will read your calendar."});
    let reply_of = |content: &Vec<Value>, stop: &str| {
        json!({"id": "msg_synthetic", "model": "claude-haiku-5-5", "content": content,
               "stop_reason": stop, "usage": {"input_tokens": 11, "output_tokens": 7}})
        .to_string()
    };
    let cases: Vec<(&str, Vec<Value>)> = vec![
        (
            "signed, redacted and parallel",
            vec![
                signed.clone(),
                redacted.clone(),
                text.clone(),
                tool_use(1),
                tool_use(2),
            ],
        ),
        ("signed only", vec![signed.clone(), tool_use(1)]),
        (
            "redacted only",
            vec![redacted.clone(), tool_use(1), tool_use(2)],
        ),
        ("no thinking", vec![text.clone(), tool_use(1), tool_use(2)]),
    ];
    for (label, content) in cases {
        let transport = Posts::with(&[
            &reply_of(&content, "tool_use"),
            &json!({"id": "m2", "model": "claude-haiku-5-5",
                    "content": [{"type": "text", "text": "done"}], "stop_reason": "end_turn",
                    "usage": {"input_tokens": 1, "output_tokens": 1}})
            .to_string(),
        ]);
        let provider = AnthropicProvider::with_api_key(
            maos_domain::outbound::fixture::policed(transport.clone()),
            ENDPOINT.into(),
            "claude-haiku-5-5".into(),
            super::KEY.into(),
        )
        .unwrap();
        let turn = Turn::new();
        let (calls, held) = start(V::OpenAi, &turn, &transport, &provider);
        assert_eq!(held.kind(), ContinuationKind::AnthropicAssistantContent);
        let artifact = serde_json::to_string(&content).unwrap();
        assert_eq!(held.bytes(), artifact.as_bytes(), "{label}");
        let second = turn.resumed(&held, results_of(&calls));
        provider.complete(&second).expect(label);
        let sent = transport.body(1);
        // The artifact is the assistant message unchanged, then the results first, in order.
        assert!(
            sent.contains(&format!(
                "{{\"content\":{artifact},\"role\":\"assistant\"}}"
            )),
            "{label}"
        );
        let results: Value = serde_json::from_str(&sent).unwrap();
        let ids: Vec<&str> = results["messages"][2]["content"]
            .as_array()
            .unwrap()
            .iter()
            .map(|block| block["tool_use_id"].as_str().unwrap())
            .collect();
        let wanted: Vec<String> = (1..=calls.len())
            .map(|n| format!("toolu_synthetic_{n:02}"))
            .collect();
        assert_eq!(ids, wanted, "{label}");
        assert_eq!(
            transport
                .headers(1)
                .iter()
                .find(|(name, _)| name == "anthropic-version")
                .map(|(_, value)| value.as_str()),
            Some("2026-10-21"),
            "{label}: only the selected version is sent"
        );
        assert!(matches!(outcome(&second), ContinuationOutcome::Completed));
        // A second tool round is a typed refusal, never a new round.
        let transport = Posts::with(&[
            &reply_of(&content, "tool_use"),
            &reply_of(&content, "tool_use"),
        ]);
        let provider = AnthropicProvider::with_api_key(
            maos_domain::outbound::fixture::policed(transport.clone()),
            ENDPOINT.into(),
            "claude-haiku-5-5".into(),
            super::KEY.into(),
        )
        .unwrap();
        let (calls, held) = start(V::OpenAi, &turn, &transport, &provider);
        let again = turn.resumed(&held, results_of(&calls));
        provider.complete(&again).expect("a billable reply");
        assert!(matches!(
            outcome(&again),
            ContinuationOutcome::Refused(ContinuationRefusal::ToolLoop)
        ));
    }
}

#[test]
fn vendor_artifacts_gemini_keeps_every_signature_of_the_reply_including_a_trailing_one() {
    let mut reply = V::Gemini.reply_json();
    reply["candidates"][0]["content"]["parts"]
        .as_array_mut()
        .unwrap()
        .push(json!({"text": "I will check.", "thoughtSignature": "SYNTHETIC-FINAL-SIGNATURE-NOT-A-VENDOR-VALUE"}));
    let transport = Posts::with(&[&reply.to_string(), V::Gemini.final_reply()]);
    let provider = V::Gemini.driver(&transport);
    let turn = V::Gemini.turn();
    let (calls, held) = start(V::Gemini, &turn, &transport, &*provider);
    provider
        .complete(&turn.resumed(&held, results_of(&calls)))
        .unwrap();
    let sent = transport.body(1);
    for signature in [
        "SYNTHETIC-PLACEHOLDER-SIGNATURE-NOT-A-VENDOR-VALUE",
        "SYNTHETIC-FINAL-SIGNATURE-NOT-A-VENDOR-VALUE",
    ] {
        assert!(sent.contains(signature), "{signature}");
    }
    assert!(sent.contains(std::str::from_utf8(held.bytes()).unwrap()));
}

/// SHA-256 of each after-golden request body exactly as committed: the first request, the
/// second request and the second request of the non-canonical reply, per vendor.
const AFTER_GOLDEN_SHA256: [(&str, [&str; 3]); 3] = [
    (
        "openai",
        [
            "6ad91ecbd47fa7e9cf715396abbdc9da5594c1d5c58b0de6a9389cf13261cc09",
            "89da2181f4cae4e46f32f909eb7b894a51d1209d5e75a2c44d09771493270b8d",
            "639bf0c7018aeff0ccedbeba564e42dd64ecadb9365d50b784b964fb100e9979",
        ],
    ),
    (
        "gemini",
        [
            "aaba686ef85cb23a5d3d7746cb139d2eb8d2bb28e23c2935d09c6f883c9f80b1",
            "61c6e4940787f1504c8ab0dd8808b80cd4ce936c4b0db913e5902d57c84be542",
            "05040428601c76609a51cde7d11f2ac431247035cd56b9134151b4cecb3148b5",
        ],
    ),
    (
        "kimi",
        [
            "10491ed3b553943dd0bb3bedff5753ab8132077b50f81e71cd78f44ad548c01c",
            "d8c043ebcc116cef9550eac167d4e26dcc9b9abf2fab13fc9c510729cd1b7251",
            "102678cd08e77550405c13fc5e2bb1f6a9b24977a4e451d7ede63c7e9583850e",
        ],
    ),
];

/// The before-golden line of `provider`/`id` with no temperature, the default effort and `cap`.
fn before_body(provider: &str, id: &str, cap: u32) -> Value {
    let wanted = format!("{provider}\t{id}\tnone\tdefault\t{cap}\t");
    let line = DEFAULT_GOLDENS
        .lines()
        .find(|line| line.starts_with(&wanted))
        .unwrap_or_else(|| panic!("no before-golden for {wanted:?}"));
    let body = line.rsplit('\t').next().unwrap();
    serde_json::from_str(body).unwrap()
}

/// Each after-golden is its named before-golden plus one stated delta, and each file is the
/// bytes that were pinned. The deltas:
///
/// - OpenAI (`openai gpt-6-sol none default 4096`): `input` becomes the list of one user item,
///   `max_output_tokens` becomes 1024, and `tools`, `tool_choice:"auto"` and `include` are added;
///   the second request appends the first reply's output items and one `function_call_output`.
/// - Gemini (`gemini gemini-3.5-flash-lite none default 1024`): the question replaces the default
///   prompt, and `tools` and `toolConfig` are added; the second request inserts the model
///   content and one user content of `functionResponse` parts.
/// - Kimi (`kimi kimi-k3.1-pro none default 1024`): the question replaces the default prompt,
///   and `tools` and `tool_choice:"auto"` are added; the second request inserts the assistant
///   message and one tool message.
#[test]
fn vendor_artifacts_after_goldens_are_derived_from_the_before_goldens_by_the_stated_delta() {
    assert_eq!(
        sha256_hex(DEFAULT_GOLDENS.as_bytes()),
        DEFAULT_GOLDENS_SHA256
    );
    let question = "What is on my calendar for 2026-12-19?";
    let tool = json!({
        "name": "list_events",
        "description": "List the calendar events between two times. Read only.",
        "parameters": {"type": "object", "properties": {
            "start": {"type": "string", "description": "Inclusive start, RFC 3339."},
            "end": {"type": "string", "description": "Exclusive end, RFC 3339."}},
            "required": ["start", "end"]},
    });
    let result = r#"{"events":[{"end":"2026-12-19T10:00:00Z","start":"2026-12-19T09:30:00Z","title":"Standup"}]}"#;
    for v in VENDORS {
        let reply = v.reply_json();
        let (first, second) = match v {
            V::OpenAi => {
                let mut first = before_body("openai", "gpt-6-sol", 4096);
                first["input"] = json!([{"role": "user", "content": question}]);
                first["max_output_tokens"] = json!(1024);
                first["tools"] = json!([{"type": "function", "name": tool["name"],
                    "description": tool["description"], "parameters": tool["parameters"]}]);
                first["tool_choice"] = json!("auto");
                first["include"] = json!(["reasoning.encrypted_content"]);
                let mut second = first.clone();
                let items = second["input"].as_array_mut().unwrap();
                items.extend(reply["output"].as_array().unwrap().iter().cloned());
                items.push(json!({"type": "function_call_output",
                    "call_id": v.call_id(1), "output": result}));
                (first, second)
            }
            V::Gemini => {
                let mut first = before_body("gemini", "gemini-3.5-flash-lite", 1024);
                first["contents"][0]["parts"][0]["text"] = json!(question);
                first["tools"] = json!([{"functionDeclarations": [tool.clone()]}]);
                first["toolConfig"] = json!({"functionCallingConfig": {"mode": "AUTO"}});
                let mut second = first.clone();
                let contents = second["contents"].as_array_mut().unwrap();
                contents.push(reply["candidates"][0]["content"].clone());
                contents.push(json!({"role": "user", "parts": [{"functionResponse": {
                    "name": "list_events", "id": v.call_id(1), "response": {"result": result}}}]}));
                (first, second)
            }
            V::Kimi => {
                let mut first = before_body("kimi", "kimi-k3.1-pro", 1024);
                first["messages"][0]["content"] = json!(question);
                first["tools"] = json!([{"type": "function", "function": tool.clone()}]);
                first["tool_choice"] = json!("auto");
                let mut second = first.clone();
                let messages = second["messages"].as_array_mut().unwrap();
                messages.push(reply["choices"][0]["message"].clone());
                messages
                    .push(json!({"role": "tool", "tool_call_id": v.call_id(1), "content": result}));
                (first, second)
            }
        };
        let parse = |text: &str| serde_json::from_str::<Value>(text).unwrap();
        assert_eq!(parse(v.first_body()), first, "{} first", v.name());
        assert_eq!(parse(v.second_body()), second, "{} second", v.name());
        let (_, shas) = AFTER_GOLDEN_SHA256
            .iter()
            .find(|(name, _)| *name == v.name())
            .unwrap();
        for (text, sha) in [
            (v.first_body(), shas[0]),
            (v.second_body(), shas[1]),
            (v.noncanonical_body(), shas[2]),
        ] {
            assert_eq!(sha256_hex(text.as_bytes()), sha, "{}", v.name());
        }
    }
}

/// A credential that equals the model id a request pins is refused on every driver path before
/// the wire, and neither the refusal nor any rendering of the request carries it.
#[test]
fn vendor_artifacts_a_model_pin_equal_to_the_credential_is_refused_before_the_wire_without_echo() {
    for v in VENDORS {
        let transport = Posts::with(&[]);
        let provider = v.driver(&transport);
        let mut turn = v.turn();
        turn.model = Some(v.key().to_owned());
        for entry in [
            "complete",
            "check_intent",
            "complete_recorded",
            "check_recording",
        ] {
            let req = turn.first();
            let result = match entry {
                "complete" => provider.complete(&req).map(drop),
                "check_intent" => provider.check_intent(&req),
                "complete_recorded" => provider.complete_recorded(&req).map(drop),
                _ => provider.check_recording(&req),
            };
            let error = result.expect_err(entry);
            let shown = format!("{error:?} {error} {:?}", outcome_of(&req));
            assert!(!shown.contains(v.key()), "{} {entry}: {shown}", v.name());
        }
        assert_eq!(transport.posts(), 0, "{}", v.name());
        // A request without a continuation is refused without the echo as well.
        let plain = provider.complete(&turn.base()).expect_err("refused");
        assert!(
            !format!("{plain:?} {plain}").contains(v.key()),
            "{}",
            v.name()
        );
        assert_eq!(transport.posts(), 0);
    }
}

fn outcome_of(req: &InferenceRequest) -> Option<&ContinuationOutcome> {
    req.continuation().and_then(ContinuationRequest::outcome)
}

// ---------------------------------------------------------------------------
// Publication, tool resolution, origins, concurrency and the reply envelope.

type Rig = (&'static str, Arc<Posts>, Box<dyn Provider>, Turn);

/// A driver of every kind that carries a tool turn, Anthropic included, over a transport that
/// answers with that kind's first reply and then its final one. `origin` replaces the vendor's
/// own.
fn rigs_at(origin: Option<&str>) -> Vec<Rig> {
    let mut rigs: Vec<Rig> = Vec::new();
    for v in VENDORS {
        let transport = Posts::with(&[v.first_reply(), v.final_reply()]);
        let provider = v.driver_at(&transport, origin.unwrap_or(v.endpoint()), v.key());
        rigs.push((v.name(), transport, provider, v.turn()));
    }
    let transport = Posts::with(&[super::FIRST_REPLY, super::FINAL_REPLY]);
    let provider: Box<dyn Provider> = Box::new(
        AnthropicProvider::with_api_key(
            maos_domain::outbound::fixture::policed(transport.clone()),
            origin.unwrap_or(ENDPOINT).into(),
            "claude-haiku-5-5".into(),
            super::KEY.into(),
        )
        .unwrap(),
    );
    rigs.push(("anthropic", transport, provider, Turn::new()));
    rigs
}

#[test]
fn vendor_artifacts_an_invalid_usage_breakdown_publishes_no_handle() {
    for v in VENDORS {
        let mut reply = v.reply_json();
        match v {
            V::OpenAi => reply["usage"]["output_tokens_details"] = json!({"reasoning_tokens": 999}),
            V::Kimi => {
                reply["usage"]["completion_tokens_details"] = json!({"reasoning_tokens": 999})
            }
            V::Gemini => reply["usageMetadata"]["thoughtsTokenCount"] = json!("many"),
        }
        let transport = Posts::with(&[&reply.to_string()]);
        let provider = v.driver(&transport);
        let first = v.turn().first();
        // A native caller holding a clone of the request is what a published handle would reach.
        let clone = first.clone();
        assert!(provider.complete(&first).is_err(), "{}", v.name());
        for req in [&first, &clone] {
            let published = req.continuation().and_then(ContinuationRequest::outcome);
            assert!(
                !matches!(published, Some(ContinuationOutcome::ToolUse { .. })),
                "{}: a failed exchange left a handle",
                v.name()
            );
            if v != V::Gemini {
                assert!(
                    matches!(
                        published,
                        Some(ContinuationOutcome::Refused(ContinuationRefusal::Malformed))
                    ),
                    "{}: {published:?}",
                    v.name()
                );
            }
        }
        assert_eq!(transport.posts(), 1);
    }
}

#[test]
fn vendor_artifacts_a_resumed_turn_whose_tools_cannot_be_resolved_drops_its_artifact() {
    let unsupported = ToolDefinition {
        name: "list_events".into(),
        description: "d".into(),
        input_schema: json!({"type": "object",
            "properties": {"start": {"$ref": "#/definitions/start"}}}),
    };
    let repeated_required = ToolDefinition {
        name: "list_events".into(),
        description: "d".into(),
        input_schema: json!({"type": "object",
            "properties": {"start": {"type": "string"}}, "required": ["start", "start"]}),
    };
    let candidates: Vec<(&str, Vec<ToolDefinition>)> = vec![
        ("every tool removed", vec![]),
        ("an unsupported schema", vec![unsupported]),
        ("a repeated required entry", vec![repeated_required]),
        ("a repeated name", vec![list_events(), list_events()]),
    ];
    for (name, transport, provider, turn) in rigs_at(None) {
        let (calls, held) = start(V::OpenAi, &turn, &transport, &*provider);
        for (label, tools) in &candidates {
            // Anthropic admits any schema object; only the wires with a documented subset refuse
            // a reference.
            if name == "anthropic" && *label == "an unsupported schema" {
                continue;
            }
            let mut changed = turn.clone();
            changed.tools = tools.clone();
            // The artifact presented against tools that cannot be resolved is dropped.
            for entry in ["check_intent", "complete"] {
                let req = changed.resumed(&held, results_of(&calls));
                let result = match entry {
                    "check_intent" => provider.check_intent(&req),
                    _ => provider.complete(&req).map(drop),
                };
                assert_eq!(
                    refusal_of(result),
                    "request refused: continuation binding_mismatch",
                    "{name} {label} {entry}"
                );
                assert!(
                    matches!(
                        outcome(&req),
                        ContinuationOutcome::Dropped(ContinuationRefusal::BindingMismatch)
                    ),
                    "{name} {label} {entry}: {:?}",
                    outcome(&req)
                );
            }
            // The same declaration on a first turn is an invalid declaration, not a drop.
            let first = changed.first();
            let checked = provider.check_intent(&first);
            assert!(
                checked.is_err(),
                "{name} {label}: a first turn with unusable tools was admitted"
            );
            assert_eq!(
                refusal_of(checked),
                "request refused: continuation malformed",
                "{name} {label}"
            );
            assert!(
                matches!(
                    outcome(&first),
                    ContinuationOutcome::Refused(ContinuationRefusal::Malformed)
                ),
                "{name} {label}"
            );
        }
        assert_eq!(transport.posts(), 1, "{name}: nothing was sent");
    }
}

#[test]
fn vendor_artifacts_a_tool_turn_is_carried_only_on_the_vendors_own_origin() {
    for origin in [
        "https://test.invalid",
        "https://api.example.invalid",
        "https://example.com",
        "http://localhost:8080",
    ] {
        for (name, transport, provider, turn) in rigs_at(Some(origin)) {
            for entry in ["check_intent", "complete"] {
                let req = turn.first();
                let result = match entry {
                    "check_intent" => provider.check_intent(&req),
                    _ => provider.complete(&req).map(drop),
                };
                assert_eq!(
                    refusal_of(result),
                    "request refused: continuation provider_unsupported",
                    "{name} {origin} {entry}"
                );
                assert!(
                    matches!(
                        outcome(&req),
                        ContinuationOutcome::Refused(ContinuationRefusal::ProviderUnsupported)
                    ),
                    "{name} {origin} {entry}"
                );
            }
            assert_eq!(transport.posts(), 0, "{name} {origin}: nothing was sent");
        }
    }
    // Ordinary requests are not tool turns: they keep going to the configured endpoint.
    let transport = Posts::with(&[V::Kimi.final_reply()]);
    let provider = V::Kimi.driver_at(&transport, "https://test.invalid", V::Kimi.key());
    let plain = V::Kimi.turn().base();
    provider.complete(&plain).expect("an ordinary request");
    assert_eq!(transport.url(0), "https://test.invalid/v1/chat/completions");
}

#[test]
fn vendor_artifacts_two_clones_of_one_context_spend_one_exchange() {
    for (name, transport, provider, turn) in rigs_at(None) {
        let provider: Arc<dyn Provider> = Arc::from(provider);
        let first = turn.first();
        let clone = first.clone();
        transport.hold(true);
        let worker = {
            let provider = Arc::clone(&provider);
            std::thread::spawn(move || provider.complete(&first).map(drop))
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while transport.posts() == 0 {
            assert!(std::time::Instant::now() < deadline, "{name}: no POST");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // The second clone is refused at dispatch while the first is in flight: it comes back
        // at once, where a second exchange would be held in flight beside the first.
        let (sender, receiver) = std::sync::mpsc::channel();
        let rival = {
            let (provider, clone) = (Arc::clone(&provider), clone.clone());
            std::thread::spawn(move || {
                sender.send(provider.complete(&clone).map(drop)).ok();
            })
        };
        let refused = receiver.recv_timeout(std::time::Duration::from_secs(2));
        let posts = transport.posts();
        transport.hold(false);
        rival.join().unwrap();
        let refused =
            refused.unwrap_or_else(|_| panic!("{name}: a second exchange was dispatched"));
        assert!(
            refused
                .expect_err("a second exchange")
                .to_string()
                .contains("already answered"),
            "{name}"
        );
        assert_eq!(posts, 1, "{name}: one exchange spent");
        worker.join().unwrap().expect("the claimant completes");
        assert_eq!(transport.posts(), 1, "{name}");
        let (calls, _) = calls_and_held(&clone);
        assert_eq!(calls.len(), 1, "{name}: the claimant's calls are published");
        // An answered context is not sent again.
        assert!(provider.complete(&clone).is_err(), "{name}");
        assert_eq!(transport.posts(), 1, "{name}");
    }
}

#[test]
fn vendor_artifacts_a_reply_past_the_envelope_is_refused_before_it_is_built() {
    // Many small values within the byte limit, and nesting within the parser's own limit: the
    // envelope refuses them with the fixed refusal published, which a parse error would not.
    let cardinality = format!("{{\"x\":[{}[]]}}", "[],".repeat(70_000));
    let depth = format!("{{\"x\":{}0{}}}", "[".repeat(80), "]".repeat(80));
    for body in [cardinality, depth] {
        for (name, transport, provider, turn) in rigs_at(None) {
            let transport_reply = Posts::with(&[&body]);
            drop(transport);
            let provider = {
                // The same driver kind, over the hostile reply.
                let _ = provider;
                match name {
                    "openai" => V::OpenAi.driver(&transport_reply),
                    "gemini" => V::Gemini.driver(&transport_reply),
                    "kimi" => V::Kimi.driver(&transport_reply),
                    _ => Box::new(
                        AnthropicProvider::with_api_key(
                            maos_domain::outbound::fixture::policed(transport_reply.clone()),
                            ENDPOINT.into(),
                            "claude-haiku-5-5".into(),
                            super::KEY.into(),
                        )
                        .unwrap(),
                    ) as Box<dyn Provider>,
                }
            };
            let first = turn.first();
            assert!(provider.complete(&first).is_err(), "{name}");
            assert!(
                matches!(
                    outcome(&first),
                    ContinuationOutcome::Refused(ContinuationRefusal::Malformed)
                ),
                "{name}: {:?}",
                outcome(&first)
            );
        }
    }
}

#[test]
fn vendor_artifacts_the_openai_tool_is_sent_as_declared_without_a_strictness_claim() {
    let transport = Posts::with(&[V::OpenAi.first_reply()]);
    let provider = V::OpenAi.driver(&transport);
    let turn = V::OpenAi.turn();
    provider.complete(&turn.first()).expect("first turn");
    let sent: Value = serde_json::from_str(&transport.body(0)).unwrap();
    let tool = &sent["tools"][0];
    assert_eq!(tool["parameters"], turn.tools[0].input_schema);
    assert!(tool.get("strict").is_none(), "{tool}");
    assert!(!transport.body(0).contains("\"strict\""));
    // A schema outside the documented subset is refused, never normalized.
    let mut open = turn.clone();
    open.tools[0].input_schema["additionalProperties"] = json!("yes");
    assert_eq!(
        refusal_of(provider.check_intent(&open.first())),
        "request refused: continuation malformed"
    );
}

#[test]
fn vendor_artifacts_a_model_pin_equal_to_the_anthropic_credential_is_refused_without_echo() {
    let transport = Posts::with(&[]);
    let provider = AnthropicProvider::with_api_key(
        maos_domain::outbound::fixture::policed(transport.clone()),
        ENDPOINT.into(),
        "claude-haiku-5-5".into(),
        super::KEY.into(),
    )
    .unwrap();
    let mut turn = Turn::new();
    turn.model = Some(super::KEY.to_owned());
    for entry in [
        "complete",
        "check_intent",
        "complete_recorded",
        "check_recording",
    ] {
        let req = turn.first();
        let result = match entry {
            "complete" => provider.complete(&req).map(drop),
            "check_intent" => provider.check_intent(&req),
            "complete_recorded" => provider.complete_recorded(&req).map(drop),
            _ => provider.check_recording(&req),
        };
        let error = result.expect_err(entry);
        let shown = format!("{error:?} {error} {:?}", outcome_of(&req));
        assert!(!shown.contains(super::KEY), "{entry}: {shown}");
    }
    assert_eq!(transport.posts(), 0);
}

#[test]
fn vendor_artifacts_an_answer_that_cannot_be_published_is_a_failure_not_a_success() {
    for (name, transport, provider, turn) in rigs_at(None) {
        let provider: Arc<dyn Provider> = Arc::from(provider);
        let first = turn.first();
        let ctx_holder = first.clone();
        transport.hold(true);
        let worker = {
            let provider = Arc::clone(&provider);
            std::thread::spawn(move || provider.complete(&first).map(drop))
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while transport.posts() == 0 {
            assert!(std::time::Instant::now() < deadline, "{name}: no POST");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        // Another holder of the same context answers it while the exchange is in flight.
        assert!(ctx_holder
            .continuation()
            .unwrap()
            .publish(ContinuationOutcome::Refused(ContinuationRefusal::Malformed)));
        transport.hold(false);
        let result = worker.join().unwrap();
        assert!(
            result.is_err(),
            "{name}: a reply paired with another's outcome was reported as a success"
        );
        assert!(
            matches!(
                outcome(&ctx_holder),
                ContinuationOutcome::Refused(ContinuationRefusal::Malformed)
            ),
            "{name}: the earlier answer stands"
        );
    }
}
