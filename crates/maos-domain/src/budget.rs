//! Story 24.6 (FR73, NFR-Cost-2) — budget values shared by the ledger, the door and the CLI.
//!
//! Money is integer micro-USD. A price is micro-USD per 1,000 tokens, so priced spend is carried
//! as a WEIGHTED NUMERATOR (`tokens × price`, in micro-USD × 1,000) and compared against
//! `1,000 × limit` without any intermediate rounding.

/// Numerator units per micro-USD (prices are per 1,000 tokens).
pub const NUMERATOR_PER_MICRO: u128 = 1_000;

/// The most a budget halt id, subject or intent may carry; ids are `bh-` + 32 hex.
pub const BUDGET_HALT_PREFIX: &str = "bh-";

/// One pending budget halt as the read projection shows it (the contract 24.2 consumes): a
/// durable id in its OWN namespace (never an ordinary halt id), the target, the state and the
/// version an override must echo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetHaltRow {
    pub halt_id: String,
    pub spirit_id: String,
    /// UTC calendar month `YYYY-MM`.
    pub window: String,
    pub limit_micro_usd: u64,
    /// Priced spend of the window at the breach, whole micro-USD (floor).
    pub spend_micro_usd: u64,
    /// The limit's version; an override must carry it.
    pub version: u64,
    /// `true` once the deny was published to the policy table.
    pub deny_published: bool,
}

/// The committed outcome of one override.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetOverrideReceipt {
    pub halt_id: String,
    pub spirit_id: String,
    pub old_limit_micro_usd: u64,
    pub new_limit_micro_usd: u64,
    pub version: u64,
}

/// Why an override did not commit. Never carries caller text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetRefusal {
    /// No pending budget halt has this id for this subject.
    NotFound,
    /// The halt is already resolved or closed.
    Resolved,
    /// The echoed version is not the current one: another decision won.
    StaleVersion,
    /// The new limit is not strictly above the current one.
    NotARaise,
    /// The transaction failed and rolled back: nothing changed.
    Storage,
    /// The commit outcome is unknown: re-read by halt id, never assume either result.
    Uncertain,
}
