//! Inert wire projection shared by the build script (serializer) and the
//! runtime (deserializer). Pure data: no executable generated code.

use serde::{Deserialize, Serialize};

use super::grammar::Grammar;

/// Everything serving needs from the reviewed profiles.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Projection {
    pub(crate) families: Vec<Family>,
    pub(crate) exact: Vec<Exact>,
}

/// One family: owning provider, id grammar and baseline `(major, minor)`.
/// `boundaries` (ascending, cumulative, first at the baseline) is populated
/// only for Anthropic; other providers need no per-boundary wire options.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Family {
    pub(crate) provider: String,
    pub(crate) grammar: Grammar,
    pub(crate) baseline: (u32, u32),
    pub(crate) boundaries: Vec<((u32, u32), WirePolicy)>,
}

/// An exact `[[models]]` entry; `policy` is set for Anthropic only.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Exact {
    pub(crate) provider: String,
    pub(crate) id: String,
    pub(crate) policy: Option<WirePolicy>,
}

/// Request-body policy at one boundary or exact model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WirePolicy {
    pub(crate) sampling: bool,
    pub(crate) thinking: Option<String>,
}
