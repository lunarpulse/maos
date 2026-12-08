//! Story 24.6 (D-24-6-3 A) — the ONE owner of the policy table's deny sets. The enterprise PDP
//! reconciler and the budget controller each own a SOURCE; every publication recomputes the
//! union of all sources under one lock and swaps it with `PolicyTable::mutate`, so neither writer
//! can revert the other and clearing a budget never clears a coincident PDP deny.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Mutex;

use maos_kernel_core::capability::cap_policy::PolicyTable;

/// The deny key a budget breach publishes (`provider.infer`).
pub const BUDGET_DENY_KEY: &str = "provider.infer";

#[derive(Default)]
struct Sources {
    pdp_global: HashSet<String>,
    pdp_per_spirit: HashMap<u32, HashSet<String>>,
    budget: BTreeSet<u32>,
}

/// Source-composing deny publisher.
#[derive(Default)]
pub struct DenyPublisher {
    sources: Mutex<Sources>,
}

impl DenyPublisher {
    fn publish(sources: &Sources, table: &PolicyTable) {
        table.mutate(|inner| {
            inner.operator_policy.per_capability_deny = sources.pdp_global.clone();
            let mut per_spirit = sources.pdp_per_spirit.clone();
            for pid in &sources.budget {
                per_spirit
                    .entry(*pid)
                    .or_default()
                    .insert(BUDGET_DENY_KEY.to_owned());
            }
            inner.operator_policy.per_spirit_capability_deny = per_spirit;
        });
    }

    /// Replace the PDP source and publish the union.
    pub fn set_pdp(
        &self,
        table: &PolicyTable,
        global: HashSet<String>,
        per_spirit: HashMap<u32, HashSet<String>>,
    ) {
        let mut sources = self.sources.lock().unwrap_or_else(|e| e.into_inner());
        sources.pdp_global = global;
        sources.pdp_per_spirit = per_spirit;
        Self::publish(&sources, table);
    }

    /// Replace the budget source (the pids under a pending budget halt) and publish the union.
    pub fn set_budget(&self, table: &PolicyTable, pids: BTreeSet<u32>) {
        let mut sources = self.sources.lock().unwrap_or_else(|e| e.into_inner());
        sources.budget = pids;
        Self::publish(&sources, table);
    }
}
