//! Story 24.6 (FR73) — the validated budget policy: per-Spirit monthly limits, the pinned price
//! book and the admission bound `(Δ, K, C, M)`. Strict: unknown fields, duplicate keys, duplicate
//! prices or budgets, zero or out-of-range numbers all refuse the file (the daemon then refuses
//! to boot with budgets half-configured).
//!
//! Money is integer micro-USD; a price is micro-USD per 1,000 tokens, so spend is a weighted
//! numerator (`tokens × price`) compared against `1,000 × limit` with no rounding (D-24-6-1).

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

/// The policy file location (Story 24.6).
pub const POLICY_FILE_ENV: &str = "MAOS_BUDGET_POLICY_FILE";

const MAX_PRICE: u64 = 100_000_000;
const MAX_LIMIT: u64 = 1_000_000_000_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPolicy {
    version: u32,
    delta_ms: u64,
    max_admissions: u32,
    max_outstanding: u32,
    max_attempt_micro_usd: u64,
    prices: Vec<RawPrice>,
    budgets: Vec<RawBudget>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPrice {
    provider: String,
    model: String,
    in_micro_per_1k: u64,
    out_micro_per_1k: u64,
    #[serde(default)]
    default: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBudget {
    spirit: String,
    limit_micro_usd: u64,
}

/// One pinned price, micro-USD per 1,000 tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Price {
    pub in_per_1k: u64,
    pub out_per_1k: u64,
}

impl Price {
    /// The weighted numerator of `input` and `output` tokens; `None` on overflow (never a
    /// saturated, understated figure).
    #[must_use]
    pub fn numerator(&self, input: u64, output: u64) -> Option<u64> {
        input
            .checked_mul(self.in_per_1k)?
            .checked_add(output.checked_mul(self.out_per_1k)?)
    }
}

/// The validated policy.
#[derive(Debug, Clone)]
pub struct BudgetPolicy {
    /// Hard maximum tick age Δ, nanoseconds.
    pub delta_ns: u64,
    /// Maximum admissions per epoch K.
    pub max_admissions: u32,
    /// Maximum attempts in flight C.
    pub max_outstanding: u32,
    /// Per-attempt liability cap M, as a numerator (micro-USD × 1,000).
    pub max_attempt_num: u64,
    prices: BTreeMap<(String, String), Price>,
    defaults: BTreeMap<String, String>,
    /// Spirit id → monthly limit, micro-USD.
    pub budgets: BTreeMap<String, u64>,
}

fn id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

impl BudgetPolicy {
    /// Parse and validate.
    ///
    /// # Errors
    /// A fixed message naming the rule, never the offending value.
    pub fn parse(text: &str) -> Result<Self, String> {
        let raw: RawPolicy = serde_json::from_str(text)
            .map_err(|_| "budget policy is not valid JSON of the expected shape".to_owned())?;
        if raw.version != 1 {
            return Err("budget policy version must be 1".into());
        }
        if !(1..=3_600_000).contains(&raw.delta_ms) {
            return Err("budget policy delta_ms must be 1..=3600000".into());
        }
        if raw.max_admissions == 0 || raw.max_outstanding == 0 {
            return Err("budget policy max_admissions and max_outstanding must be >= 1".into());
        }
        if !(1..=MAX_LIMIT).contains(&raw.max_attempt_micro_usd) {
            return Err("budget policy max_attempt_micro_usd is out of range".into());
        }
        let mut prices = BTreeMap::new();
        let mut defaults = BTreeMap::new();
        for price in raw.prices {
            if !id_ok(&price.provider)
                || price.model.is_empty()
                || price.model.len() > 256
                || price.model.chars().any(char::is_control)
            {
                return Err("budget policy has an invalid provider or model".into());
            }
            if price.in_micro_per_1k > MAX_PRICE || price.out_micro_per_1k > MAX_PRICE {
                return Err("budget policy price is out of range".into());
            }
            let value = Price {
                in_per_1k: price.in_micro_per_1k,
                out_per_1k: price.out_micro_per_1k,
            };
            if prices
                .insert((price.provider.clone(), price.model.clone()), value)
                .is_some()
            {
                return Err("budget policy has a duplicate price".into());
            }
            if price.default && defaults.insert(price.provider, price.model).is_some() {
                return Err("budget policy has two default models for one provider".into());
            }
        }
        let mut budgets = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for budget in raw.budgets {
            if !id_ok(&budget.spirit) || !seen.insert(budget.spirit.clone()) {
                return Err("budget policy has an invalid or duplicate spirit".into());
            }
            if !(1..=MAX_LIMIT).contains(&budget.limit_micro_usd) {
                return Err("budget policy limit_micro_usd is out of range".into());
            }
            budgets.insert(budget.spirit, budget.limit_micro_usd);
        }
        Ok(Self {
            delta_ns: raw.delta_ms * 1_000_000,
            max_admissions: raw.max_admissions,
            max_outstanding: raw.max_outstanding,
            max_attempt_num: raw.max_attempt_micro_usd * 1_000,
            prices,
            defaults,
            budgets,
        })
    }

    /// The policy named by `MAOS_BUDGET_POLICY_FILE`, or `None` when unset.
    ///
    /// # Errors
    /// An unreadable or invalid file: the boot must be refused.
    pub fn from_env() -> Result<Option<Self>, String> {
        let Some(path) = std::env::var_os(POLICY_FILE_ENV).filter(|p| !p.is_empty()) else {
            return Ok(None);
        };
        let text = std::fs::read_to_string(&path)
            .map_err(|_| format!("{POLICY_FILE_ENV}: the budget policy file is unreadable"))?;
        Self::parse(&text).map(Some)
    }

    /// The pinned price of `(provider, model)`.
    #[must_use]
    pub fn price(&self, provider: &str, model: &str) -> Option<Price> {
        self.prices
            .get(&(provider.to_owned(), model.to_owned()))
            .copied()
    }

    /// The model a request without an explicit one is priced as.
    #[must_use]
    pub fn default_model(&self, provider: &str) -> Option<&str> {
        self.defaults.get(provider).map(String::as_str)
    }
}

/// UTC calendar month `YYYY-MM` of a wall-clock reading (`[start, end)` windows).
#[must_use]
pub fn window_of(wall_ns: u64) -> String {
    let days = (wall_ns / 1_000_000_000 / 86_400) as i64;
    // Civil-from-days (proleptic Gregorian).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}")
}
