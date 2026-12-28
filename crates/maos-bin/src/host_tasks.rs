#![forbid(unsafe_code)]

//! Story 43.3 (AD-9) — the `[host.tasks]` table: how long a task's key keeps naming it, how long its
//! sealed result is kept, and how big the task store may grow.
//!
//! ```toml
//! [host.tasks]
//! replay_window_days = 7        # a key maps to its task while the task lives, then this many days
//! result_retention_days = 30    # validated; nothing deletes a task row or result yet (story 43.10)
//! max_store_bytes = 1073741824  # accept refuses at this size; nothing live is evicted
//! replay_safe_classes = []      # classes a possibly dispatched attempt may be run again for (story 43.5)
//! max_dispatches = 2            # attempts of one task that may have been dispatched
//! ```
//!
//! Nothing applies `result_retention_days` yet: the sweep that deletes a task row and its sealed result after
//! the retention belongs to story 43.10 (`RELEASE-HOLDS.md` 43-3.a, limit 5), so until then the store grows to
//! `max_store_bytes` and every ask is then refused `task_store_full`. The value is validated now so a Host file
//! written today stays valid.
//!
//! Every key is optional and the absent values are the ones shown (the window is never unbounded).
//! The Host refuses a configuration whose replay window exceeds the result retention: a key could
//! then outlive the task it names. Every shape error is a typed `host_config_tasks` refusal.
//!
//! `replay_safe_classes` (story 43.5) names the classes of input a recovery may run again after an attempt that
//! may have been dispatched; absent or empty, no class is re-run. Each entry must be a class this Host knows
//! ([`crate::task_attempt::is_listable_class`]); a class is re-run only if its runner also declares the input
//! `side_effect_free` or `effect_keyed`, so listing `installed.<spirit>` or free text changes nothing. `max_dispatches`
//! (default 2, at most [`MAX_DISPATCHES_CAP`]) bounds how many attempts of one task may have been dispatched. A bad
//! value of either is a typed `host_config_setting` refusal at boot. Story 43.8's recovery is the caller of both.

use crate::host_config::{refuse, HostConfigError, HostConfigKind};
use serde::Deserialize;
use std::path::Path;

pub const DEFAULT_REPLAY_WINDOW_DAYS: u64 = 7;
pub const DEFAULT_RESULT_RETENTION_DAYS: u64 = 30;
pub const DEFAULT_MAX_STORE_BYTES: u64 = 1 << 30;
pub use crate::task_attempt::DEFAULT_MAX_DISPATCHES;
/// The most `max_dispatches` may be: a task that needs more has a different problem.
pub const MAX_DISPATCHES_CAP: u32 = 16;
/// The smallest store the Host accepts: below this the schema alone would fill it.
const MIN_STORE_BYTES: u64 = 1 << 20;
const DAY_NS: i64 = 86_400_000_000_000;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TasksSection {
    replay_window_days: Option<u64>,
    result_retention_days: Option<u64>,
    max_store_bytes: Option<u64>,
    replay_safe_classes: Option<Vec<String>>,
    max_dispatches: Option<u32>,
}

/// The validated `[host.tasks]` settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TasksSettings {
    pub replay_window_days: u64,
    pub result_retention_days: u64,
    pub max_store_bytes: u64,
    /// Empty unless the operator lists classes: no class is re-run by default.
    pub replay_safe_classes: Vec<String>,
    pub max_dispatches: u32,
}

impl Default for TasksSettings {
    fn default() -> Self {
        Self {
            replay_window_days: DEFAULT_REPLAY_WINDOW_DAYS,
            result_retention_days: DEFAULT_RESULT_RETENTION_DAYS,
            max_store_bytes: DEFAULT_MAX_STORE_BYTES,
            replay_safe_classes: Vec::new(),
            max_dispatches: DEFAULT_MAX_DISPATCHES,
        }
    }
}

impl TasksSettings {
    /// Validate the table.
    ///
    /// # Errors
    /// A typed `host_config_tasks` refusal: an unknown key, a wrong type, a zero or oversized value, or a
    /// replay window longer than the result retention.
    pub fn admit(table: toml::Value) -> Result<Self, HostConfigError> {
        let section: TasksSection = table.try_into().map_err(|error| {
            refuse_tasks(format!(
                "[host.tasks]: {}",
                crate::toml_reason::value(&error)
            ))
        })?;
        let defaults = Self::default();
        let settings = Self {
            replay_window_days: section
                .replay_window_days
                .unwrap_or(defaults.replay_window_days),
            result_retention_days: section
                .result_retention_days
                .unwrap_or(defaults.result_retention_days),
            max_store_bytes: section.max_store_bytes.unwrap_or(defaults.max_store_bytes),
            replay_safe_classes: section.replay_safe_classes.unwrap_or_default(),
            max_dispatches: section.max_dispatches.unwrap_or(defaults.max_dispatches),
        };
        for class in &settings.replay_safe_classes {
            if !crate::task_attempt::is_listable_class(class) {
                return Err(refuse(
                    HostConfigKind::Setting,
                    format!("[host.tasks] replay_safe_classes names {class:?}, which no runner can declare safe to re-run"),
                ));
            }
        }
        if settings.max_dispatches == 0 || settings.max_dispatches > MAX_DISPATCHES_CAP {
            return Err(refuse(
                HostConfigKind::Setting,
                format!(
                    "[host.tasks] max_dispatches must be between 1 and {MAX_DISPATCHES_CAP}, not {}",
                    settings.max_dispatches
                ),
            ));
        }
        for (name, days) in [
            ("replay_window_days", settings.replay_window_days),
            ("result_retention_days", settings.result_retention_days),
        ] {
            if days == 0 || days > 3650 {
                return Err(refuse_tasks(format!(
                    "[host.tasks] {name} must be between 1 and 3650 days"
                )));
            }
        }
        if settings.replay_window_days > settings.result_retention_days {
            return Err(refuse_tasks(format!(
                "[host.tasks] replay_window_days ({}) exceeds result_retention_days ({}): a key would outlive the task it names",
                settings.replay_window_days, settings.result_retention_days
            )));
        }
        if settings.max_store_bytes < MIN_STORE_BYTES {
            return Err(refuse_tasks(format!(
                "[host.tasks] max_store_bytes must be at least {MIN_STORE_BYTES}"
            )));
        }
        Ok(settings)
    }

    /// The replay window in nanoseconds.
    #[must_use]
    pub fn replay_window_ns(&self) -> i64 {
        i64::try_from(self.replay_window_days)
            .unwrap_or(i64::MAX)
            .saturating_mul(DAY_NS)
    }

    /// The store's configuration under `dir`.
    #[must_use]
    pub fn store_config(&self, dir: &Path) -> maos_task_store::StoreConfig {
        let mut config = maos_task_store::StoreConfig::new(dir);
        config.max_store_bytes = self.max_store_bytes;
        config.replay_window_ns = self.replay_window_ns();
        config.result_retention_ns = i64::try_from(self.result_retention_days)
            .unwrap_or(i64::MAX)
            .saturating_mul(DAY_NS);
        config
    }
}

fn refuse_tasks(detail: impl Into<String>) -> HostConfigError {
    refuse(HostConfigKind::Tasks, detail)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn admit(text: &str) -> Result<TasksSettings, HostConfigError> {
        TasksSettings::admit(toml::from_str(text).expect("toml"))
    }

    #[test]
    fn absent_keys_take_the_defaults_and_the_window_is_never_unbounded() {
        let settings = admit("").expect("an empty table");
        assert_eq!(settings, TasksSettings::default());
        assert_eq!(settings.replay_window_days, 7);
        assert_eq!(settings.result_retention_days, 30);
        assert_eq!(settings.max_store_bytes, 1 << 30);
        assert_eq!(settings.replay_window_ns(), 7 * 86_400_000_000_000);
    }

    #[test]
    fn a_replay_window_longer_than_the_retention_is_refused() {
        let refused = admit("replay_window_days = 31\nresult_retention_days = 30\n")
            .expect_err("a key would outlive its task");
        assert_eq!(refused.kind.as_str(), "host_config_tasks");
        assert!(refused.detail.contains("exceeds"), "{}", refused.detail);
        assert!(admit("replay_window_days = 30\nresult_retention_days = 30\n").is_ok());
    }

    #[test]
    fn unknown_keys_zero_values_and_a_tiny_store_are_refused() {
        for text in [
            "replay_safe_classes = \"native.mira.peer_signal\"\n",
            "replay_window_days = 0\n",
            "result_retention_days = 0\n",
            "max_store_bytes = 1024\n",
            "replay_window_days = \"seven\"\n",
        ] {
            let refused = admit(text).expect_err(text);
            assert_eq!(refused.kind.as_str(), "host_config_tasks", "{text}");
        }
    }
}
