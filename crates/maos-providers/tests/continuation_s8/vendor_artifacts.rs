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

pub const ENDPOINT: &str = "https://test.invalid";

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
}

impl Posts {
    pub fn with(replies: &[&str]) -> Arc<Self> {
        Self::scripted(replies.iter().map(|r| (200, (*r).to_owned(), None)).collect())
    }

    pub fn scripted(replies: Vec<(u16, String, Option<String>)>) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies.into()),
            sent: Mutex::default(),
            posts: AtomicUsize::new(0),
        })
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

pub fn openai(transport: &Arc<Posts>, model: &str, key: &str) -> OpenAiProvider {
    OpenAiProvider::with_api_key(transport.clone(), ENDPOINT.into(), model.into(), key.into())
        .expect("openai driver")
}

pub fn kimi(transport: &Arc<Posts>, model: &str, key: &str) -> OpenAiProvider {
    OpenAiProvider::compatible(
        "kimi",
        SecretKey::KimiApiKey,
        transport.clone(),
        ENDPOINT.into(),
        model.into(),
        Some(Arc::new(KeyStore(key.into()))),
    )
    .expect("kimi driver")
}

pub fn gemini(transport: &Arc<Posts>, model: &str, key: &str) -> GeminiProvider {
    GeminiProvider::with_api_key(transport.clone(), ENDPOINT.into(), model.into(), key.into())
        .expect("gemini driver")
}

pub fn ollama(transport: &Arc<Posts>, model: &str) -> OllamaProvider {
    OllamaProvider::new(transport.clone(), ENDPOINT.into(), model.into()).expect("ollama driver")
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
    cases.push(("gemini", "generate", "gemini-3.5-flash-lite", vec![1, 1024, 65_536]));
    cases.push(("ollama", "chat", "llama3.1:8b", vec![1, 1024, 8192]));
    let mut lines = Vec::new();
    for (provider, dialect, id, caps) in cases {
        for temperature in temperatures {
            for (label, effort) in efforts {
                for &cap in &caps {
                    let transport = Posts::with(&[&default_reply(provider, dialect, id)]);
                    let driver: Box<dyn Provider> = match provider {
                        "openai" => Box::new(openai(&transport, id, "sk-DEFAULT-WIRE-KEY-0123456789")),
                        "kimi" => Box::new(kimi(&transport, id, "sk-DEFAULT-WIRE-KEY-0123456789")),
                        "gemini" => Box::new(gemini(&transport, id, "AIzaDEFAULT-WIRE-KEY-0123456789")),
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
                        Err(_) => format!("{provider}\t{id}\t{temperature}\t{label}\t{cap}\trefused"),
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
    assert_eq!(sha256_hex(DEFAULT_GOLDENS.as_bytes()), DEFAULT_GOLDENS_SHA256);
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
