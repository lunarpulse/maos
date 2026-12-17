//! Story 31.3 — checked profile defaults for serving and full validation for
//! the offline currency audit. Both use the same reviewed TOML source and
//! differ only in what they need to read: the Host picks models, not family
//! capabilities. The offline gate resolves the whole document before release.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use maos_providers::model_profiles::{
    check_default_syntax, ModelProfiles, ProfileDocument, ProfileError, PROFILE_TOML, SCHEMA,
};
use maos_providers::ProviderError;
use serde::de::IgnoredAny;
use serde::Deserialize;

/// Provider ids supported by the composition root and audited by the gate.
pub use maos_providers::PROVIDER_IDS;

/// The resolver's result types, so the offline tools that call [`parse`] can
/// name what they get back without linking this crate's provider dependency
/// themselves.
pub use maos_providers::model_profiles::{ProfileSource, ResolvedProfile};

/// A malformed or inconsistent collection of reviewed profiles.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error(transparent)]
    Syntax(#[from] toml::de::Error),
    #[error(transparent)]
    Profile(#[from] ProfileError),
}

impl LoadError {
    /// The provider and model whose default failed validation, if applicable.
    pub fn invalid_default(&self) -> Option<(&str, &str)> {
        match self {
            Self::Profile(ProfileError::InvalidDefault {
                provider, model, ..
            }) => Some((provider, model)),
            _ => None,
        }
    }
}

/// Parse and validate all profile facts and defaults for the offline audit.
pub fn parse(text: &str) -> Result<ModelProfiles, LoadError> {
    Ok(ModelProfiles::validate(toml::from_str::<ProfileDocument>(
        text,
    )?)?)
}

/// The runtime's tiny typed projection of the profile file: only each
/// provider's `default_model`. Family and model facts are not linked into the
/// host path; they are validated in full by the mandatory offline gate
/// (`parse`), so the runtime need not resolve them.
#[derive(Debug)]
pub struct RuntimeDefaults(BTreeMap<String, String>);

impl RuntimeDefaults {
    /// `[providers.<p>].default_model`, if the profile sets one.
    pub fn default_model(&self, provider: &str) -> Option<&str> {
        self.0.get(provider).map(String::as_str)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DefaultsDoc {
    schema: String,
    #[serde(default)]
    providers: BTreeMap<String, ProviderDefault>,
    #[serde(default)]
    #[allow(dead_code)]
    families: IgnoredAny,
    #[serde(default)]
    #[allow(dead_code)]
    models: IgnoredAny,
}

/// The provider keys of the full grammar stay accepted (so a typo is still
/// refused) but only `default_model` is read.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProviderDefault {
    default_model: Option<String>,
    #[allow(dead_code)]
    api_version: Option<IgnoredAny>,
    #[allow(dead_code)]
    usage_reasoning_key: Option<IgnoredAny>,
    #[allow(dead_code)]
    continuation: Option<IgnoredAny>,
}

/// Runtime read of `text`: exact schema, known provider ids and audit-safe
/// default ids, failing closed. Never drops or rewrites a malformed value.
pub fn parse_defaults(text: &str) -> Result<RuntimeDefaults, String> {
    let doc: DefaultsDoc = toml::from_str(text).map_err(|e| e.to_string())?;
    if doc.schema != SCHEMA {
        return Err(format!("schema `{}` is not `{SCHEMA}`", doc.schema));
    }
    let mut defaults = BTreeMap::new();
    for (provider, entry) in doc.providers {
        if let Some(model) = entry.default_model {
            check_default_syntax(&provider, &model)
                .map_err(|e| format!("providers.{provider}.default_model: {e}"))?;
            defaults.insert(provider, model);
        } else if !PROVIDER_IDS.contains(&provider.as_str()) {
            return Err(format!(
                "providers.{provider}: provider is not one of {PROVIDER_IDS:?}"
            ));
        }
    }
    Ok(RuntimeDefaults(defaults))
}

/// The compiled-in profile's defaults, parsed once per process.
pub fn embedded() -> Result<&'static RuntimeDefaults, &'static str> {
    static EMBEDDED: LazyLock<Result<RuntimeDefaults, String>> =
        LazyLock::new(|| parse_defaults(PROFILE_TOML));
    EMBEDDED.as_ref().map_err(String::as_str)
}

/// The reviewed default model for `provider`. A provider with no declared
/// default is `Unconfigured` (never a hardcoded model); an embedded profile that
/// fails validation is a build defect and surfaces as `Serde`, not as absence.
pub fn default_model(provider: &str) -> Result<&'static str, ProviderError> {
    let profiles = embedded().map_err(|error| ProviderError::Serde(error.to_owned()))?;
    profiles
        .default_model(provider)
        .ok_or(ProviderError::Unconfigured)
}
