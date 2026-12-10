//! The standalone collector's driver factory, one dispatch match for the
//! production arm and the 29.1 witnesses (`tests/residual_closure_29/` compiles
//! this file by `#[path]`, so the test sees exactly what the binary sees).
//!
//! The parent supplies `admitted_driver` and the `*_DEFAULTS` pins.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use maos_bench::spirit_replay::ORCHESTRATOR_OPENAI_EVAL_MODEL;
use maos_domain::ports::{IoSubsystemPort, SecretKey, SecretStore};
use maos_providers::{AnthropicProvider, GeminiProvider, OllamaProvider, OpenAiProvider, Provider};

use super::{
    admitted_driver, ANTHROPIC_DEFAULTS, GEMINI_DEFAULTS, KIMI_DEFAULTS, OLLAMA_DEFAULTS,
    OPENAI_DEFAULTS,
};

/// The only Ollama endpoint a collection accepts: the literal loopback default.
const OLLAMA_ENDPOINT: &str = "http://127.0.0.1:11434";

/// Production endpoint validation. Construction takes the validated string, so
/// a test can bind its own loopback listener below this check, never above it.
pub(super) fn ollama_endpoint(configured: Option<&str>) -> Result<&str, String> {
    configured.filter(|u| *u == OLLAMA_ENDPOINT).ok_or_else(|| {
        format!("set MAOS_OLLAMA_URL={OLLAMA_ENDPOINT} for a local Ollama endpoint that returns x-request-id")
    })
}

/// Register only the requested vendors, at the same fixed HTTPS endpoints and
/// with the existing model admission wrapper. No default provider or fallback.
/// Ollama uses the bounded `TimedHttp` port, not the kernel adapter: the kernel
/// port reads one `x-request-id` field of a repeated header, `TimedHttp` refuses
/// anything but exactly one (the receipt rule).
pub(super) fn build(
    ids: BTreeSet<&str>,
    orchestrator: bool,
    secrets: &Arc<dyn SecretStore>,
    ollama: Option<&str>,
) -> Result<BTreeMap<String, Arc<dyn Provider>>, String> {
    let kernel: Arc<dyn IoSubsystemPort> =
        Arc::new(maos_kernel_core::api::IoSubsystemAdapter::new());
    let mut result = BTreeMap::new();
    for id in ids {
        let key_store = Some(Arc::clone(secrets));
        let io = Arc::clone(&kernel);
        let driver = match id {
            "anthropic" => AnthropicProvider::new(
                io,
                ANTHROPIC_DEFAULTS.0.into(),
                ANTHROPIC_DEFAULTS.1.into(),
                key_store,
            )
            .map(|d| admitted_driver(id, ANTHROPIC_DEFAULTS.1, d)),
            "openai" => {
                // Only the strict Orchestrator holdout serves the exact dated
                // snapshot; every other class keeps the shared default.
                let model = if orchestrator {
                    ORCHESTRATOR_OPENAI_EVAL_MODEL
                } else {
                    OPENAI_DEFAULTS.1
                };
                OpenAiProvider::new(io, OPENAI_DEFAULTS.0.into(), model.into(), key_store)
                    .map(|d| admitted_driver(id, model, d))
            }
            "gemini" => GeminiProvider::new(
                io,
                GEMINI_DEFAULTS.0.into(),
                GEMINI_DEFAULTS.1.into(),
                key_store,
            )
            .map(|d| admitted_driver(id, GEMINI_DEFAULTS.1, d)),
            "kimi" => OpenAiProvider::compatible(
                "kimi",
                SecretKey::KimiApiKey,
                io,
                KIMI_DEFAULTS.0.into(),
                KIMI_DEFAULTS.1.into(),
                key_store,
            )
            .map(|d| admitted_driver(id, KIMI_DEFAULTS.1, d)),
            "ollama" => {
                let endpoint = ollama.ok_or("no validated Ollama endpoint")?;
                let port: Arc<dyn IoSubsystemPort> =
                    Arc::new(maos_secrets::timed_http::TimedHttp::default());
                OllamaProvider::new(port, endpoint.into(), OLLAMA_DEFAULTS.1.into())
                    .map(|d| admitted_driver(id, OLLAMA_DEFAULTS.1, d))
            }
            _ => return Err(format!("no recorded provider driver for `{id}`")),
        }
        .map_err(|e| format!("{id} provider configuration: {e}"))?;
        result.insert(id.to_owned(), driver);
    }
    Ok(result)
}
