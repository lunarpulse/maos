//! Compact runtime projection of which model ids the reviewed profile knows.
//!
//! Every driver asks [`check`] before it touches a transport, so an id the
//! profile cannot resolve never reaches a vendor. The answer is "known" when
//! the id matches a declared family grammar at or above that family's
//! baseline, or is named by an exact `[[models]]` entry.
//!
//! This is a projection of `xtask/model-profiles.toml`, not a second source of
//! truth: this crate carries no TOML parser and linking the full profile
//! resolver into the host overshot the container image cap, so only the
//! grammar shapes, baselines and exact ids are mirrored below. Anthropic ids
//! are parsed once, by [`crate::request_plan::anthropic`], so the wire plan
//! and this check cannot disagree. The `known_models_parity_31_5` test in
//! `maos-bin` compares this projection with the full resolver over the real
//! profile file, so a reviewed family or entry changing without this table
//! (or the reverse) is red.

use crate::provider::audit_safe_model_id;

/// The reviewed profile file, named in every refusal so an operator knows
/// where an id would have to be declared.
const PROFILE_FILE: &str = "xtask/model-profiles.toml";

/// A model id the reviewed profile does not resolve for a provider: no family
/// grammar covers it, it sits below its family baseline, or no exact entry
/// names it.
///
/// One type and one `Display` serve the full resolver
/// ([`crate::model_profiles::ProfileError::UnknownModel`]) and the runtime
/// check, so both word the refusal alike. The text names the provider, the id
/// and the profile file and nothing else; an id that is not an audit-safe
/// token (it may be a credential) is left out.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.text())]
pub struct UnknownModel {
    pub provider: String,
    pub id: String,
}

impl UnknownModel {
    pub(crate) fn new(provider: &str, id: &str) -> Self {
        Self {
            provider: provider.to_owned(),
            id: id.to_owned(),
        }
    }

    fn text(&self) -> String {
        if audit_safe_model_id(&self.id) {
            format!(
                "model `{}` is not known to the reviewed profile {PROFILE_FILE} for provider `{}`",
                self.id, self.provider
            )
        } else {
            format!(
                "the requested model is not known to the reviewed profile {PROFILE_FILE} for provider `{}`",
                self.provider
            )
        }
    }
}

/// A non-Anthropic family: `<prefix>{major}[.{minor}]<suffix>`, each number
/// one or two digits.
struct Family {
    provider: &'static str,
    prefix: &'static str,
    suffix: &'static str,
    /// The lowest `(major, minor)` the family covers; an id below it is unknown.
    baseline: (u32, u32),
}

const fn family(
    provider: &'static str,
    prefix: &'static str,
    suffix: &'static str,
    baseline: (u32, u32),
) -> Family {
    Family {
        provider,
        prefix,
        suffix,
        baseline,
    }
}

const FAMILIES: &[Family] = &[
    family("openai", "gpt-", "-sol", (5, 6)),
    family("openai", "gpt-", "-terra", (5, 6)),
    family("openai", "gpt-", "-luna", (5, 6)),
    family("openai", "gpt-", "-astra", (6, 0)),
    family("gemini", "gemini-", "-flash-lite", (3, 5)),
    family("kimi", "kimi-k", "-pro", (3, 1)),
];

/// Ids the profile lists exactly because no family grammar covers them.
const EXACT: &[(&str, &str)] = &[
    ("openai", "gpt-4o-mini"),
    ("openai", "gpt-4o-mini-2024-07-18"),
    ("ollama", "llama3.1:8b"),
];

impl Family {
    /// The `(major, minor)` of `model_id` when it matches this family's
    /// grammar, at any version.
    fn parse(&self, model_id: &str) -> Option<(u32, u32)> {
        let body = model_id
            .strip_prefix(self.prefix)?
            .strip_suffix(self.suffix)?;
        let (major, minor) = match body.split_once('.') {
            Some((major, minor)) => (major, Some(minor)),
            None => (body, None),
        };
        let major = crate::request_plan::number(major)?;
        let minor = match minor {
            Some(minor) => crate::request_plan::number(minor)?,
            None => 0,
        };
        Some((major, minor))
    }
}

fn is_known(provider: &str, model_id: &str) -> bool {
    if provider == "anthropic" {
        return crate::request_plan::anthropic(model_id).is_some();
    }
    FAMILIES
        .iter()
        .filter(|family| family.provider == provider)
        .any(|family| {
            family
                .parse(model_id)
                .is_some_and(|version| version >= family.baseline)
        })
        || EXACT.contains(&(provider, model_id))
}

/// Whether the reviewed profile resolves `model_id` for `provider`.
pub fn check(provider: &str, model_id: &str) -> Result<(), UnknownModel> {
    if is_known(provider, model_id) {
        Ok(())
    } else {
        Err(UnknownModel::new(provider, model_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusal_names_provider_id_and_profile_file_only() {
        let text = check("openai", "gpt-4").unwrap_err().to_string();
        assert_eq!(
            text,
            "model `gpt-4` is not known to the reviewed profile xtask/model-profiles.toml \
             for provider `openai`"
        );
    }

    #[test]
    fn a_credential_shaped_id_is_never_echoed() {
        let key = "sk-ant-api03-secret key";
        let text = check("anthropic", key).unwrap_err().to_string();
        assert_eq!(
            text,
            "the requested model is not known to the reviewed profile xtask/model-profiles.toml \
             for provider `anthropic`"
        );
        assert!(!text.contains("sk-ant"));
    }

    #[test]
    fn the_full_resolver_words_the_refusal_the_same_way() {
        let direct = UnknownModel::new("gemini", "gemini-2-flash-lite");
        let wrapped = crate::model_profiles::ProfileError::UnknownModel(direct.clone());
        assert_eq!(direct.to_string(), wrapped.to_string());
    }

    #[test]
    fn family_boundaries_decide_known() {
        assert!(check("openai", "gpt-5.6-sol").is_ok());
        assert!(check("openai", "gpt-5.5-sol").is_err());
        assert!(check("openai", "gpt-6-astra").is_ok());
        assert!(check("openai", "gpt-5.9-astra").is_err());
        assert!(check("kimi", "kimi-k3.1-pro").is_ok());
        assert!(check("kimi", "kimi-k3-pro").is_err());
        assert!(check("gemini", "gemini-4-flash-lite").is_ok());
        assert!(check("ollama", "llama3.1:8b").is_ok());
        assert!(check("ollama", "llama3.1:70b").is_err());
        assert!(check("nowhere", "gpt-6-astra").is_err());
    }
}
