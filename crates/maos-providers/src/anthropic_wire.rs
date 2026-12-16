//! Anthropic wire policy resolved from the reviewed model profiles.
//!
//! The data is projected at build time from the full validated profile file
//! into inert JSON (`OUT_DIR/anthropic_wire.json`); nothing here parses TOML,
//! validates a profile, or allocates per call. The projection is deserialized
//! once and borrowed afterwards.
//!
//! Resolution of one model id, highest priority first:
//! 1. an exact `[[models]]` overlay equal to the whole id;
//! 2. the family whose grammar matches the whole id, at the nearest
//!    cumulative boundary at or below the id's `(major, minor)`;
//! 3. the legacy fallback: sampling and no thinking switch, except the exact
//!    Mythos bases in the projection's `legacy_omit_sampling` (optional
//!    trailing eight-digit snapshot), which omit sampling. That list is
//!    compatibility data only; it admits nothing.

use std::sync::LazyLock;

use crate::model_profiles::wire_data::{Projection, WirePolicy as DataWirePolicy};

/// What the Anthropic request body must carry for one model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WirePolicy {
    /// Whether the model accepts `temperature`.
    pub(crate) sampling: bool,
    /// The `thinking.type` that answers without up-front thinking; `None`
    /// leaves the field off the wire.
    pub(crate) thinking: Option<&'static str>,
}

impl WirePolicy {
    fn from_data(data: &'static DataWirePolicy) -> Self {
        Self {
            sampling: data.sampling,
            thinking: data.thinking.as_deref(),
        }
    }
}

/// The compiler-emitted projection, deserialized once on first use.
static PROJECTION: LazyLock<Projection> = LazyLock::new(|| {
    serde_json::from_slice(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/anthropic_wire.json"
    )))
    .expect("build-generated anthropic_wire.json must deserialize into the wire projection")
});

/// Policy for ids no profile covers: the previous permissive behavior.
const PERMISSIVE: WirePolicy = WirePolicy {
    sampling: true,
    thinking: None,
};

/// Legacy unmatched fallback for `model` (see the module docs).
fn legacy(model: &str, omit_sampling: &[String]) -> WirePolicy {
    let base = match model.rsplit_once('-') {
        Some((base, date)) if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => model,
    };
    if omit_sampling.iter().any(|id| id == base) {
        WirePolicy {
            sampling: false,
            thinking: None,
        }
    } else {
        PERMISSIVE
    }
}

/// The wire policy for `model`.
pub(crate) fn policy(model: &str) -> WirePolicy {
    let projection = &*PROJECTION;
    if let Some((_, p)) = projection.exact.iter().find(|(id, _)| id == model) {
        return WirePolicy::from_data(p);
    }
    for family in &projection.families {
        if let Some(c) = family.grammar.parse_wire(model) {
            let version = (c.major, c.minor.unwrap_or(0));
            return family
                .boundaries
                .iter()
                .rev()
                .find(|(at, _)| *at <= version)
                .map_or_else(
                    || legacy(model, &projection.legacy_omit_sampling),
                    |(_, p)| WirePolicy::from_data(p),
                );
        }
    }
    legacy(model, &projection.legacy_omit_sampling)
}
