//! The standalone collector's driver factory, one dispatch match for the
//! production arm and the 29.1 witnesses (`tests/residual_closure_29/` compiles
//! this file by `#[path]`, so the test sees exactly what the binary sees).
//!
//! The parent supplies `admitted_driver` and the fixed `*_ENDPOINT` constants;
//! default models come from the reviewed profile (`maos_bin::model_profiles`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use maos_bench::spirit_replay::ORCHESTRATOR_OPENAI_EVAL_MODEL;
use maos_domain::ports::{IoSubsystemPort, SecretKey, SecretStore};
use maos_providers::{AnthropicProvider, GeminiProvider, OllamaProvider, OpenAiProvider, Provider};

use super::{admitted_driver, ANTHROPIC_ENDPOINT, GEMINI_ENDPOINT, KIMI_ENDPOINT, OPENAI_ENDPOINT};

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
    build_with_io(ids, orchestrator, secrets, ollama, kernel)
}

/// [`build`]'s body over a caller-supplied kernel I/O port (the hosted vendors'
/// transport; Ollama keeps its own `TimedHttp`). Endpoints stay fixed.
pub(super) fn build_with_io(
    ids: BTreeSet<&str>,
    orchestrator: bool,
    secrets: &Arc<dyn SecretStore>,
    ollama: Option<&str>,
    kernel: Arc<dyn IoSubsystemPort>,
) -> Result<BTreeMap<String, Arc<dyn Provider>>, String> {
    maos_bin::admission::check_currency_data()
        .map_err(|e| format!("embedded model currency data is malformed: {e}"))?;
    let profiles = maos_bin::model_profiles::embedded()?;
    let mut result = BTreeMap::new();
    for id in ids {
        let model = profiles.default_model(id);
        let key_store = Some(Arc::clone(secrets));
        let io = Arc::clone(&kernel);
        let driver = match id {
            "anthropic" => AnthropicProvider::new_with_default(
                io,
                ANTHROPIC_ENDPOINT.into(),
                model.map(str::to_owned),
                key_store,
            )
            .map(|d| admitted_driver(id, model, d)),
            "openai" => {
                // Only the strict Orchestrator holdout serves the exact dated
                // snapshot; every other class keeps the reviewed profile default.
                let pin = orchestrator.then_some(ORCHESTRATOR_OPENAI_EVAL_MODEL);
                let model = pin.or(model);
                OpenAiProvider::compatible_with_default(
                    "openai",
                    SecretKey::OpenAiApiKey,
                    io,
                    OPENAI_ENDPOINT.into(),
                    model.map(str::to_owned),
                    key_store,
                )
                .map(|d| admitted_driver(id, model, d))
            }
            "gemini" => {
                let model = model.ok_or("gemini has no reviewed default model")?;
                GeminiProvider::new(io, GEMINI_ENDPOINT.into(), model.into(), key_store)
                    .map(|d| admitted_driver(id, Some(model), d))
            }
            "kimi" => OpenAiProvider::compatible_with_default(
                "kimi",
                SecretKey::KimiApiKey,
                io,
                KIMI_ENDPOINT.into(),
                model.map(str::to_owned),
                key_store,
            )
            .map(|d| admitted_driver(id, model, d)),
            "ollama" => {
                let endpoint = ollama.ok_or("no validated Ollama endpoint")?;
                let port: Arc<dyn IoSubsystemPort> =
                    Arc::new(maos_secrets::timed_http::TimedHttp::default());
                OllamaProvider::new_with_default(port, endpoint.into(), model.map(str::to_owned))
                    .map(|d| admitted_driver(id, model, d))
            }
            _ => return Err(format!("no recorded provider driver for `{id}`")),
        }
        .map_err(|e| format!("{id} provider configuration: {e}"))?;
        result.insert(id.to_owned(), driver);
    }
    Ok(result)
}
