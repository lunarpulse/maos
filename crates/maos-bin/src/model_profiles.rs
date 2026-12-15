//! Story 31.3 — the host's one reading of the reviewed provider profile file.
//!
//! `maos-providers` owns the typed document, validation and the embedded source;
//! this module owns only the TOML parse (the crate's existing `toml`), the
//! process-wide cache, and the model precedence every host path shares:
//! manifest pin > reviewed profile default > `Unconfigured`. Profile validity
//! is not currency authority: which ids a pin may name stays in
//! `xtask/model-currency.toml`.

use std::sync::LazyLock;

use maos_providers::model_profiles::{ModelProfiles, ProfileDocument, ProfileError, PROFILE_TOML};
use maos_providers::ProviderError;

/// Provider ids supported by the composition root and audited by the gate.
pub use maos_providers::PROVIDER_IDS;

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

/// Parse and validate both the embedded source and offline audit inputs.
pub fn parse(text: &str) -> Result<ModelProfiles, LoadError> {
    Ok(ModelProfiles::validate(toml::from_str::<ProfileDocument>(
        text,
    )?)?)
}

/// The compiled-in profile, parsed and validated once per process.
pub fn embedded() -> Result<&'static ModelProfiles, &'static str> {
    static EMBEDDED: LazyLock<Result<ModelProfiles, String>> =
        LazyLock::new(|| parse(PROFILE_TOML).map_err(|error| error.to_string()));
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
