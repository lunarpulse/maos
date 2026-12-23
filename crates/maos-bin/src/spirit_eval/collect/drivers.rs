//! The standalone collector's driver factory, one dispatch match for the
//! production arm and the 29.1 witnesses (`tests/residual_closure_29/` compiles
//! this file by `#[path]`, so the test sees exactly what the binary sees).
//!
//! The parent supplies `admitted_driver`; the fixed `*_ENDPOINT` constants are
//! `maos_bin::outbound_io`'s and default models come from the reviewed profile
//! (`maos_bin::model_profiles`). Every port is built by `outbound_io::for_class` in class
//! `provider` (Story 35.2, D-35.2-12): the collector reads the operator's
//! `MAOS_OUTBOUND_PRIVATE` declarations like `maos run`, and Ollama must be declared too.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use maos_bench::spirit_replay::ORCHESTRATOR_OPENAI_EVAL_MODEL;
use maos_bin::outbound_io::{
    for_class, Inner, ANTHROPIC_ENDPOINT, GEMINI_ENDPOINT, KIMI_ENDPOINT, OLLAMA_DEFAULT,
    OPENAI_ENDPOINT,
};
use maos_domain::outbound::{OutboundPolicy, PolicedPort};
use maos_domain::outbound_declaration::{Declarations, OutboundClass};
use maos_domain::ports::{SecretKey, SecretStore};
use maos_providers::{AnthropicProvider, GeminiProvider, OllamaProvider, OpenAiProvider, Provider};

use super::admitted_driver;

/// The only Ollama endpoint a collection accepts: the literal loopback default.
const OLLAMA_ENDPOINT: &str = OLLAMA_DEFAULT;

/// The provider port of one collection: policed, strict unless `declarations` say otherwise.
fn provider_port(declarations: &Declarations, inner: Inner) -> PolicedPort {
    for_class(
        OutboundClass::Provider,
        declarations,
        maos_bin::bounded_resolver::system(),
        OutboundPolicy::strict(),
        inner,
    )
}

/// Production endpoint validation. Construction takes the validated string, so
/// a test can bind its own loopback listener below this check, never above it.
pub(super) fn ollama_endpoint(configured: Option<&str>) -> Result<&str, String> {
    configured.filter(|u| *u == OLLAMA_ENDPOINT).ok_or_else(|| {
        format!("set MAOS_OLLAMA_URL={OLLAMA_ENDPOINT} for a local Ollama endpoint that returns x-request-id")
    })
}

/// Register only the requested vendors, at the same fixed HTTPS endpoints and
/// with the existing model admission wrapper. No default provider or fallback.
/// Ollama uses the bounded `TimedHttp` adapter, not the kernel adapter: the kernel
/// port reads one `x-request-id` field of a repeated header, `TimedHttp` refuses
/// anything but exactly one (the receipt rule).
pub(super) fn build(
    ids: BTreeSet<&str>,
    orchestrator: bool,
    secrets: &Arc<dyn SecretStore>,
    ollama: Option<&str>,
    declarations: &Declarations,
) -> Result<BTreeMap<String, Arc<dyn Provider>>, String> {
    let hosted = provider_port(declarations, Inner::Kernel);
    build_with_io(ids, orchestrator, secrets, ollama, declarations, hosted)
}

/// [`build`]'s body over a caller-supplied policed port for the hosted vendors
/// (Ollama builds its own `TimedHttp` port through the factory). Endpoints stay fixed.
pub(super) fn build_with_io(
    ids: BTreeSet<&str>,
    orchestrator: bool,
    secrets: &Arc<dyn SecretStore>,
    ollama: Option<&str>,
    declarations: &Declarations,
    hosted: PolicedPort,
) -> Result<BTreeMap<String, Arc<dyn Provider>>, String> {
    maos_bin::admission::check_currency_data()
        .map_err(|e| format!("embedded model currency data is malformed: {e}"))?;
    let profiles = maos_bin::model_profiles::embedded()?;
    let mut result = BTreeMap::new();
    for id in ids {
        let model = profiles.default_model(id);
        let key_store = Some(Arc::clone(secrets));
        let io = hosted.clone();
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
                let port = provider_port(
                    declarations,
                    Inner::TimedHttp(maos_secrets::timed_http::Timeouts::default()),
                );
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
