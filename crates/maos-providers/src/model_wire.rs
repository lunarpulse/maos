//! Wire policy resolved from the reviewed model profiles.
//!
//! The data is projected at build time from the full validated profile file
//! into inert JSON (`OUT_DIR/model_wire.json`); nothing here parses TOML,
//! validates a profile, or allocates per call. The projection is deserialized
//! once and borrowed afterwards.
//!
//! Resolution of `(provider, model)`:
//! 1. the provider's family whose grammar matches the whole id: an id below
//!    the family baseline is refused (`None`) before any exact entry is
//!    consulted; otherwise an exact entry equal to the id wins, else the
//!    nearest cumulative boundary at or below the id's `(major, minor)`
//!    (forward ids inherit);
//! 2. otherwise an exact entry for the same provider equal to the whole id;
//! 3. otherwise `None`: the model is unknown.
//!
//! Only Anthropic carries wire options; other providers resolve to a
//! pass-through policy that is not used on the wire.

use std::sync::LazyLock;

use crate::model_profiles::wire_data::Projection;

/// What the request body must carry for one model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WirePolicy {
    /// Whether the model accepts `temperature`.
    pub(crate) sampling: bool,
    /// The `thinking.type` that answers without up-front thinking; `None`
    /// leaves the field off the wire.
    pub(crate) thinking: Option<&'static str>,
    /// Sampling is accepted only while thinking is off.
    pub(crate) sampling_unless_thinking: bool,
    /// The model thinks unless told not to.
    pub(crate) default_on: bool,
    /// The documented `thinking.type` that limits thinking and whether it only
    /// reduces it (`true`) rather than guaranteeing none.
    pub(crate) off: Option<(&'static str, bool)>,
}

/// Policy of providers without wire options.
const PASS_THROUGH: WirePolicy = WirePolicy {
    sampling: true,
    thinking: None,
    sampling_unless_thinking: false,
    default_on: false,
    off: None,
};

/// The compiler-emitted projection, deserialized once on first use.
static PROJECTION: LazyLock<Result<Projection, serde_json::Error>> = LazyLock::new(|| {
    serde_json::from_slice(include_bytes!(concat!(env!("OUT_DIR"), "/model_wire.json")))
});

fn from_data(data: &'static crate::model_profiles::wire_data::WirePolicy) -> WirePolicy {
    WirePolicy {
        sampling: data.sampling,
        thinking: data.thinking.as_deref(),
        sampling_unless_thinking: data.sampling_unless_thinking,
        default_on: data.default_on,
        off: data.off.as_ref().map(|o| (o.value.as_str(), o.reduced)),
    }
}

/// The wire policy for `(provider, model)`, or `None` when no profile covers
/// the id. Corrupt embedded data is a build defect, not an unknown selector.
pub(crate) fn policy(
    provider: &str,
    model: &str,
) -> Result<Option<WirePolicy>, crate::provider::ProviderError> {
    let projection = PROJECTION.as_ref().map_err(|error| {
        crate::provider::ProviderError::Serde(format!("invalid embedded model policy: {error}"))
    })?;
    let exact = || {
        projection
            .exact
            .iter()
            .find(|e| e.provider == provider && e.id == model)
    };
    let exact_policy = |e: &'static crate::model_profiles::wire_data::Exact| {
        e.policy.as_ref().map_or(PASS_THROUGH, from_data)
    };
    for family in projection
        .families
        .iter()
        .filter(|f| f.provider == provider)
    {
        let Some(c) = family.grammar.parse_wire(model) else {
            continue;
        };
        let version = (c.major, c.minor.unwrap_or(0));
        if version < family.baseline {
            return Ok(None);
        }
        if let Some(e) = exact() {
            return Ok(Some(exact_policy(e)));
        }
        return Ok(Some(
            family
                .boundaries
                .iter()
                .rev()
                .find(|(at, _)| *at <= version)
                .map_or(PASS_THROUGH, |(_, p)| from_data(p)),
        ));
    }
    Ok(exact().map(exact_policy))
}
