#![forbid(unsafe_code)]

//! E35 A0 — the effective Host settings: what the process resolves for every `MAOS_*` name.
//!
//! One value per name: a set environment variable, else the Host file's key (the overlay
//! `maos serve` applies at boot). `maos serve` builds the overlay from the Host file and applies it
//! to the process environment; `maos verify --offline` builds this view from the same function and
//! hands it, read-only, to every leg. Because both read the same resolver, what a leg is told is
//! what boot resolves.

use std::collections::BTreeMap;

/// A read-only map from `MAOS_*` name to the value the process resolves for it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EffectiveSettings {
    values: BTreeMap<String, String>,
}

impl EffectiveSettings {
    /// The `MAOS_*` variables among `vars` (other names are not Host settings). A variable whose
    /// value is not valid UTF-8 is not a value this view can hold and is left out.
    #[must_use]
    pub fn from_vars(vars: impl IntoIterator<Item = (String, String)>) -> Self {
        Self {
            values: vars
                .into_iter()
                .filter(|(name, _)| name.starts_with("MAOS_"))
                .collect(),
        }
    }

    /// The process environment as it stands now.
    #[must_use]
    pub fn from_process() -> Self {
        Self::from_vars(std::env::vars_os().filter_map(|(name, value)| {
            Some((name.into_string().ok()?, value.into_string().ok()?))
        }))
    }

    /// This view with `overlay` filling every name it does not hold.
    #[must_use]
    pub fn filled_by(mut self, overlay: impl IntoIterator<Item = (&'static str, String)>) -> Self {
        for (name, value) in overlay {
            self.values.entry(name.to_owned()).or_insert(value);
        }
        self
    }

    /// The resolved value of one `MAOS_*` name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    /// Whether the name resolves to any value.
    #[must_use]
    pub fn is_set(&self, name: &str) -> bool {
        self.values.contains_key(name)
    }
}
