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
/// and the profile file and nothing else. Both fields come from caller input
/// that may be a mistyped credential, so each is printed only when it is safe:
/// the provider only when it is one of [`crate::PROVIDER_IDS`], the id only
/// when it is an audit-safe token that does not look like a credential (a
/// well-known key prefix at the start of any `/`- or `:`-separated segment, a
/// run of 32 or more alphanumerics, or more than 64 bytes). Anything else is
/// replaced by a fixed placeholder, in `Display` and `Debug` alike.
#[derive(Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.text())]
pub struct UnknownModel {
    pub provider: String,
    pub id: String,
}

/// Credential prefixes that mark an id as secret-shaped.
const KEY_PREFIXES: &[&str] = &["sk-", "AIza", "ghp_", "gho_", "github_pat_", "xox", "AKIA"];

fn credential_shaped(id: &str) -> bool {
    if id.len() > 64 {
        return true;
    }
    if id
        .split(['/', ':'])
        .any(|segment| KEY_PREFIXES.iter().any(|p| segment.starts_with(p)))
    {
        return true;
    }
    let mut run = 0usize;
    for byte in id.bytes() {
        run = if byte.is_ascii_alphanumeric() {
            run + 1
        } else {
            0
        };
        if run >= 32 {
            return true;
        }
    }
    false
}

impl std::fmt::Debug for UnknownModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UnknownModel")
            .field("provider", &self.shown_provider())
            .field("id", &self.shown_id())
            .finish()
    }
}

impl UnknownModel {
    pub(crate) fn new(provider: &str, id: &str) -> Self {
        Self {
            provider: provider.to_owned(),
            id: id.to_owned(),
        }
    }

    fn shown_provider(&self) -> &str {
        if crate::PROVIDER_IDS.contains(&self.provider.as_str()) {
            &self.provider
        } else {
            "<unrecognized>"
        }
    }

    fn shown_id(&self) -> Option<&str> {
        (audit_safe_model_id(&self.id) && !credential_shaped(&self.id)).then_some(&self.id)
    }

    fn text(&self) -> String {
        let provider = self.shown_provider();
        match self.shown_id() {
            Some(id) => format!(
                "model `{id}` is not known to the reviewed profile {PROFILE_FILE} for provider `{provider}`"
            ),
            None => format!(
                "the requested model is not known to the reviewed profile {PROFILE_FILE} for provider `{provider}`"
            ),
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

/// One non-Anthropic family of the runtime table, as data.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FamilyFacts {
    pub provider: &'static str,
    pub prefix: &'static str,
    pub suffix: &'static str,
    pub baseline: (u32, u32),
}

/// Read-only view of the runtime table: every non-Anthropic family and every
/// exact id it admits. Lets a parity gate compare the runtime inventory with
/// the reviewed profile instead of trusting the profile's own list.
#[doc(hidden)]
pub fn inventory() -> (Vec<FamilyFacts>, &'static [(&'static str, &'static str)]) {
    let families = FAMILIES
        .iter()
        .map(|f| FamilyFacts {
            provider: f.provider,
            prefix: f.prefix,
            suffix: f.suffix,
            baseline: f.baseline,
        })
        .collect();
    (families, EXACT)
}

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

/// Whether `model_id` is spelled as a `gpt-sol` id of any version: the family
/// whose reviewed ids the OpenAI driver sends through Responses.
pub(crate) fn is_sol(model_id: &str) -> bool {
    FAMILIES
        .iter()
        .filter(|family| family.provider == "openai" && family.suffix == "-sol")
        .any(|family| family.parse(model_id).is_some())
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
        let key = "sk-ant-api03-AbCdEf0123456789";
        let text = check("anthropic", key).unwrap_err().to_string();
        assert_eq!(
            text,
            "the requested model is not known to the reviewed profile xtask/model-profiles.toml \
             for provider `anthropic`"
        );
        assert!(!text.contains("sk-ant"));
    }

    #[test]
    fn credential_shaped_provider_and_model_appear_in_neither_display_nor_debug() {
        let provider = "sk-ant-api03-ProviderKey0123456789";
        let model = "AIzaSyModelKey0123456789abcdefghij";
        let err = check(provider, model).unwrap_err();
        for text in [err.to_string(), format!("{err:?}")] {
            assert!(!text.contains("sk-ant"), "{text}");
            assert!(!text.contains("ProviderKey"), "{text}");
            assert!(!text.contains("AIza"), "{text}");
            assert!(!text.contains("ModelKey"), "{text}");
        }
        assert!(err.to_string().contains("<unrecognized>"));
    }

    #[test]
    fn a_long_credential_without_a_known_prefix_is_not_echoed() {
        let token = "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8";
        let err = check("openai", token).unwrap_err();
        assert!(!err.to_string().contains(token));
        assert!(!format!("{err:?}").contains(token));
    }

    #[test]
    fn the_full_resolver_words_the_refusal_the_same_way() {
        let direct = UnknownModel::new("gemini", "gemini-2-flash-lite");
        let wrapped = crate::model_profiles::ProfileError::UnknownModel(direct.clone());
        assert_eq!(direct.to_string(), wrapped.to_string());
    }

    #[test]
    fn the_inventory_mirrors_what_admission_decides() {
        let (families, exact) = inventory();
        assert_eq!(families.len(), FAMILIES.len());
        assert_eq!(exact, EXACT);
        for (provider, id) in exact {
            assert!(check(provider, id).is_ok());
        }
        for f in families {
            let at =
                |(major, minor): (u32, u32)| format!("{}{major}.{minor}{}", f.prefix, f.suffix);
            let probes = neighbours(f.baseline);
            assert!(check(f.provider, &at(f.baseline)).is_ok());
            for above in probes.above {
                assert!(check(f.provider, &at(above)).is_ok());
            }
            if let Some(below) = probes.below {
                assert!(check(f.provider, &at(below)).is_err());
            }
        }
    }

    /// The probes around a baseline: the versions that must resolve and the one that must not.
    struct Neighbours {
        above: Vec<(u32, u32)>,
        below: Option<(u32, u32)>,
    }

    /// Versions are two-digit pairs, so they form the index space `major * 100 + minor` over
    /// `0..=9999`. The successor, the next major's first version and the predecessor are
    /// computed there; a neighbour past either end does not exist and is not probed.
    fn neighbours((major, minor): (u32, u32)) -> Neighbours {
        const LAST: u32 = 99 * 100 + 99;
        let index = major * 100 + minor;
        let version = |i: u32| (i / 100, i % 100);
        let mut above = Vec::new();
        for i in [index + 1, (major + 1) * 100] {
            if i <= LAST && !above.contains(&version(i)) {
                above.push(version(i));
            }
        }
        Neighbours {
            above,
            below: index.checked_sub(1).map(version),
        }
    }

    #[test]
    fn inventory_probes_stay_inside_the_version_grammar() {
        let below_everything = neighbours((0, 0));
        assert_eq!(below_everything.below, None);
        assert_eq!(below_everything.above, [(0, 1), (1, 0)]);

        let top = neighbours((99, 99));
        assert_eq!(top.below, Some((99, 98)));
        assert!(top.above.is_empty());

        let minor_edge = neighbours((5, 99));
        assert_eq!(minor_edge.above, [(6, 0)]);
        assert_eq!(minor_edge.below, Some((5, 98)));

        let major_edge = neighbours((99, 0));
        assert_eq!(major_edge.above, [(99, 1)]);
        assert_eq!(major_edge.below, Some((98, 99)));

        for baseline in [(0, 0), (0, 99), (99, 0), (99, 99), (5, 6), (5, 0)] {
            let probes = neighbours(baseline);
            for (major, minor) in probes.above.iter().chain(&probes.below) {
                assert!(*major <= 99 && *minor <= 99, "{baseline:?}");
            }
        }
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
