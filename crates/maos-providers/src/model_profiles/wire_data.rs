//! Inert Anthropic wire projection shared by the build script (serializer)
//! and the runtime (deserializer). Pure data: no executable generated code.

use serde::{Deserialize, Serialize};

use super::grammar::Grammar;

/// Everything serving needs from the reviewed profiles.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Projection {
    pub(crate) families: Vec<Family>,
    pub(crate) exact: Vec<(String, WirePolicy)>,
    pub(crate) legacy_omit_sampling: Vec<String>,
}

/// One Anthropic family: its id grammar and ascending cumulative boundaries.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Family {
    pub(crate) grammar: Grammar,
    pub(crate) boundaries: Vec<((u32, u32), WirePolicy)>,
}

/// Request-body policy at one boundary or exact model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WirePolicy {
    pub(crate) sampling: bool,
    pub(crate) thinking: Option<String>,
}
