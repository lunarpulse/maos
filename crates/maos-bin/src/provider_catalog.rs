#![cfg(feature = "network")]

//! The provider catalog and the provider drivers, built once (story 35.7, D-35.7-09 A).
//!
//! `maos serve` and `maos preflight` judge a manifest's provider pins against one catalog:
//! one entry per supported provider, its endpoint, its reviewed default model, and whether the
//! Host registers a driver for it. Both build it here, so `registered` comes from one code path
//! (the driver map this function constructs) and a manifest pinning the old Ollama default
//! `http://localhost:11434` is refused `endpoint_pin_mismatch` by both. No request is sent.
//!
//! The function does not print and does not write: the caller learns what happened through
//! [`Event`] and decides (the Host prints a line and journals the undeclared-Ollama row;
//! preflight ignores both).

use std::collections::BTreeMap;
use std::sync::Arc;

use maos_domain::outbound::ResolveHost;
use maos_domain::outbound_declaration::{Declarations, OutboundClass};
use maos_domain::ports::SecretStore;

use crate::admission::{ConfiguredProvider, ProviderCatalog};
use crate::outbound_io;

/// The drivers by provider id, as the router keys them.
pub type Drivers = BTreeMap<String, Arc<dyn maos_providers::Provider>>;

/// Something the build decided that the caller may report.
pub enum Event {
    /// A driver was registered; carries the display name ("Anthropic", "Ollama", ...).
    Registered(&'static str),
    /// D-35.2-06: the default Ollama endpoint is not declared, so the driver is not registered.
    OllamaDefaultUndeclared,
}

/// What [`build`] produced.
pub struct Built {
    pub drivers: Drivers,
    /// `registered` is already decided from `drivers`.
    pub catalog: ProviderCatalog,
    /// At least one driver is registered.
    pub live_available: bool,
    /// The first registered provider, in registration order.
    pub default_id: Option<String>,
}

/// The boot catalog: one entry per supported provider, whether or not its profile declares a
/// default, so a pin is checked even on a keyless host. A malformed embedded profile or
/// currency table is an error.
///
/// # Errors
/// The embedded profile or currency data is malformed.
pub fn configured_catalog(ollama_url: &str) -> Result<ProviderCatalog, String> {
    crate::admission::check_currency_data()?;
    let profiles = crate::model_profiles::embedded()?;
    Ok([
        ("anthropic", outbound_io::ANTHROPIC_ENDPOINT),
        ("openai", outbound_io::OPENAI_ENDPOINT),
        ("gemini", outbound_io::GEMINI_ENDPOINT),
        ("kimi", outbound_io::KIMI_ENDPOINT),
        ("ollama", ollama_url),
    ]
    .into_iter()
    .map(|(id, endpoint)| {
        (
            id.into(),
            ConfiguredProvider {
                endpoint: endpoint.into(),
                model: profiles.default_model(id),
                registered: false,
            },
        )
    })
    .collect())
}

/// Set every entry's `registered` from the driver map. The Host calls it again after replay
/// mode has rewritten the map, so the flag always names the router's own keys.
pub fn mark_registered(catalog: &mut ProviderCatalog, drivers: &Drivers) {
    for (id, config) in catalog.iter_mut() {
        config.registered = drivers.contains_key(id);
    }
}

/// `driver` serves its configured default (when the reviewed profile declares one) and every
/// other model the root admits for `provider`; a request naming any other model is refused
/// before the wire.
pub fn admitted_driver(
    provider: &str,
    default_model: Option<&str>,
    driver: impl maos_providers::Provider + 'static,
) -> Arc<dyn maos_providers::Provider> {
    let admitted = crate::admission::admitted_models(provider, default_model);
    Arc::new(maos_providers::AdmittedModels::new(driver, admitted))
}

fn register(
    built: &mut Built,
    id: &'static str,
    label: &'static str,
    model: Option<&'static str>,
    driver: Result<impl maos_providers::Provider + 'static, maos_providers::ProviderError>,
    on_event: &mut dyn FnMut(Event),
) -> Result<(), String> {
    match driver {
        Ok(provider) => {
            built
                .drivers
                .insert(id.into(), admitted_driver(id, model, provider));
            built.live_available = true;
            built.default_id.get_or_insert_with(|| id.into());
            on_event(Event::Registered(label));
            Ok(())
        }
        Err(maos_providers::ProviderError::Unconfigured) => Ok(()),
        Err(error) => Err(format!("{label} provider configuration failed: {error}")),
    }
}

/// Build the catalog and construct the drivers the Host registers.
///
/// `ollama_url_env` is the process's `MAOS_OLLAMA_URL` (after the Host file's overlay): unset
/// means the default endpoint, `""` and `"skip"` mean no Ollama. Every driver reaches the wire
/// only through the one policed provider port built from `declarations` and `resolver`.
///
/// # Errors
/// Malformed embedded data, or a driver whose configuration is invalid rather than absent.
pub fn build(
    declarations: &Declarations,
    secrets: &Arc<dyn SecretStore>,
    resolver: impl ResolveHost + 'static,
    ollama_url_env: Option<String>,
    on_event: &mut dyn FnMut(Event),
) -> Result<Built, String> {
    // Configuration, not credentials: pins mean the same thing in keyless replay.
    let ollama_is_explicit = ollama_url_env
        .as_deref()
        .is_some_and(|url| !url.trim().is_empty() && url != "skip");
    let ollama_url = ollama_url_env.unwrap_or_else(|| outbound_io::OLLAMA_DEFAULT.into());
    // Story 35.2 (AD-18) — every provider request goes through the one policed factory: a
    // private or loopback endpoint (Ollama's default included) answers only when declared.
    let provider_port = outbound_io::for_class(
        OutboundClass::Provider,
        declarations,
        resolver,
        maos_domain::outbound::OutboundPolicy::strict(),
        outbound_io::Inner::Kernel,
    );
    let catalog = configured_catalog(&ollama_url)
        .map_err(|error| format!("embedded provider data is malformed: {error}"))?;
    let mut built = Built {
        drivers: Drivers::new(),
        catalog,
        live_available: false,
        default_id: None,
    };

    let model = built.catalog["anthropic"].model;
    register(
        &mut built,
        "anthropic",
        "Anthropic",
        model,
        maos_providers::AnthropicProvider::new_with_default(
            provider_port.clone(),
            outbound_io::ANTHROPIC_ENDPOINT.into(),
            model.map(str::to_owned),
            Some(Arc::clone(secrets)),
        ),
        on_event,
    )?;

    let model = built.catalog["openai"].model;
    register(
        &mut built,
        "openai",
        "OpenAI",
        model,
        maos_providers::OpenAiProvider::compatible_with_default(
            "openai",
            maos_domain::ports::SecretKey::OpenAiApiKey,
            provider_port.clone(),
            outbound_io::OPENAI_ENDPOINT.into(),
            model.map(str::to_owned),
            Some(Arc::clone(secrets)),
        ),
        on_event,
    )?;

    if let Some(model) = built.catalog["gemini"].model {
        register(
            &mut built,
            "gemini",
            "Gemini",
            Some(model),
            maos_providers::GeminiProvider::new(
                provider_port.clone(),
                outbound_io::GEMINI_ENDPOINT.into(),
                model.into(),
                Some(Arc::clone(secrets)),
            ),
            on_event,
        )?;
    }

    let model = built.catalog["kimi"].model;
    register(
        &mut built,
        "kimi",
        "Kimi",
        model,
        maos_providers::OpenAiProvider::compatible_with_default(
            "kimi",
            maos_domain::ports::SecretKey::KimiApiKey,
            provider_port.clone(),
            outbound_io::KIMI_ENDPOINT.into(),
            model.map(str::to_owned),
            Some(Arc::clone(secrets)),
        ),
        on_event,
    )?;

    // D-35.2-06: the default Ollama endpoint is a loopback address, reachable only when
    // declared. Undeclared, it is not registered: the caller is told and no request ever leaves.
    // An explicit `MAOS_OLLAMA_URL` is registered either way and the policy decides per request.
    let ollama_registered = if ollama_url.is_empty() || ollama_url == "skip" {
        false
    } else if !ollama_is_explicit && !outbound_io::ollama_default_declared(declarations) {
        on_event(Event::OllamaDefaultUndeclared);
        false
    } else {
        true
    };
    if ollama_registered {
        let model = built.catalog["ollama"].model;
        let driver = maos_providers::OllamaProvider::new_with_default(
            provider_port,
            ollama_url,
            model.map(str::to_owned),
        );
        // An Ollama construction failure leaves it unregistered, as the Host always did.
        if let Ok(provider) = driver {
            register(
                &mut built,
                "ollama",
                "Ollama",
                model,
                Ok::<_, maos_providers::ProviderError>(provider),
                on_event,
            )?;
        }
    }
    mark_registered(&mut built.catalog, &built.drivers);
    Ok(built)
}

#[cfg(test)]
mod provider_config_review {
    use super::*;
    use maos_domain::ports::io_subsystem::{HttpExchange, IoError};
    use maos_domain::ports::{IoSubsystemPort, SecretKey, SecretStore};
    struct Probe(std::sync::Mutex<String>);
    impl Probe {
        fn capture(&self, url: &str) -> IoError {
            *self.0.lock().expect("probe mutex") = url.into();
            IoError::Transport("endpoint probe: no network".into())
        }
    }
    impl IoSubsystemPort for Probe {
        fn http_get(&self, _: &str) -> Result<Vec<u8>, IoError> {
            panic!("unexpected GET")
        }
        fn http_post(&self, url: &str, _: &[u8], _: &[(&str, &str)]) -> Result<Vec<u8>, IoError> {
            Err(self.capture(url))
        }
        fn http_post_exchange(
            &self,
            url: &str,
            _: &[u8],
            _: &[(&str, &str)],
            _: &str,
        ) -> Result<HttpExchange, IoError> {
            Err(self.capture(url))
        }
    }
    struct Keys;
    impl SecretStore for Keys {
        fn get(
            &self,
            _: SecretKey,
        ) -> Result<Option<String>, maos_domain::ports::SecretStoreError> {
            Ok(Some("fixture-key".into()))
        }
        fn put(&self, _: SecretKey, _: &str) -> Result<(), maos_domain::ports::SecretStoreError> {
            panic!("unexpected put")
        }
        fn delete(
            &self,
            _: SecretKey,
        ) -> Result<maos_domain::ports::SecretDeleteStatus, maos_domain::ports::SecretStoreError>
        {
            panic!("unexpected delete")
        }
        fn is_healthy(&self) -> bool {
            true
        }
    }
    #[test]
    fn catalog_endpoint_matches_driver_endpoint_f6() -> Result<(), Box<dyn std::error::Error>> {
        use maos_providers::{
            AnthropicProvider, GeminiProvider, OllamaProvider, OpenAiProvider, Provider,
        };
        let probe = Arc::new(Probe(std::sync::Mutex::new(String::new())));
        let io = maos_domain::outbound::fixture::policed(probe.clone());
        let catalog = configured_catalog(crate::outbound_io::OLLAMA_DEFAULT)?;
        let model = crate::model_profiles::default_model;
        let drivers: [(&str, &str, Box<dyn Provider>); 5] = [
            (
                "anthropic",
                "/v1/messages",
                Box::new(AnthropicProvider::with_api_key(
                    io.clone(),
                    crate::outbound_io::ANTHROPIC_ENDPOINT.into(),
                    model("anthropic")?.into(),
                    "key".into(),
                )?),
            ),
            (
                "openai",
                "/v1/responses",
                Box::new(OpenAiProvider::with_api_key(
                    io.clone(),
                    crate::outbound_io::OPENAI_ENDPOINT.into(),
                    model("openai")?.into(),
                    "key".into(),
                )?),
            ),
            (
                "gemini",
                "",
                Box::new(GeminiProvider::with_api_key(
                    io.clone(),
                    crate::outbound_io::GEMINI_ENDPOINT.into(),
                    model("gemini")?.into(),
                    "key".into(),
                )?),
            ),
            (
                "kimi",
                "/v1/chat/completions",
                Box::new(OpenAiProvider::compatible(
                    "kimi",
                    SecretKey::KimiApiKey,
                    io.clone(),
                    crate::outbound_io::KIMI_ENDPOINT.into(),
                    model("kimi")?.into(),
                    Some(Arc::new(Keys)),
                )?),
            ),
            (
                "ollama",
                "/api/chat",
                Box::new(OllamaProvider::new(
                    io,
                    crate::outbound_io::OLLAMA_DEFAULT.into(),
                    model("ollama")?.into(),
                )?),
            ),
        ];
        let req = maos_domain::ports::inference::InferenceRequest::new(
            1,
            maos_domain::invariants::i1::CapabilityToken::new(
                maos_domain::invariants::i1::TokenId::ZERO,
                1,
                0,
                [0; 64],
            ),
            "probe".into(),
            Default::default(),
            None,
            vec![],
        );
        for (id, route, driver) in drivers {
            assert!(driver.complete(&req).is_err());
            let actual = probe.0.lock().map_err(|_| "probe mutex")?;
            let gemini_route = format!("/v1beta/models/{}:generateContent", model("gemini")?);
            assert_eq!(
                actual.strip_suffix(if id == "gemini" { &gemini_route } else { route }),
                Some(catalog[id].endpoint.as_str()),
                "{id}"
            );
        }
        Ok(())
    }
}
