//! Story 24.6 (FR73) — the validated budget policy: per-Spirit monthly limits, the pinned price
//! book and the admission bound `(Δ, K, C, M)`. Strict: unknown fields, duplicate keys, duplicate
//! prices or budgets and out-of-range numbers all refuse the file (the daemon then refuses to
//! boot with budgets half-configured). A budget limit of zero is valid: it refuses every router
//! attempt of that Spirit (`budget_zero`) before any ledger access.
//!
//! Money is integer micro-USD; a price is micro-USD per 1,000 tokens, so spend is a weighted
//! numerator (`tokens × price`) compared against `1,000 × limit` with no rounding (D-24-6-1).

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

/// The policy file location (Story 24.6).
pub const POLICY_FILE_ENV: &str = "MAOS_BUDGET_POLICY_FILE";

const MAX_PRICE: u64 = 100_000_000;
const MAX_LIMIT: u64 = 1_000_000_000_000;
const MAX_INPUT_TOKENS: u64 = 100_000_000;
const MAX_POLICY_BYTES: u64 = 256 * 1024;

/// `(provider, model, input, output)` micro-USD per 1,000 tokens: the lowest rate a policy
/// may carry for a model whose reviewed price row bounds what a dispatch can cost (the row in
/// `xtask/provider-pricing.toml`, covering the dearest documented input charge the request can
/// incur). An installer may price more conservatively, never lower, and never at zero. Only
/// models listed here are floored: a model with no reviewed row keeps whatever its policy says.
pub const REVIEWED_PRICE_FLOORS: &[(&str, &str, u64, u64)] = &[("openai", "gpt-6-luna", 500, 750)];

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
    max_input_tokens: u64,
    #[serde(default)]
    default: bool,
    #[serde(default)]
    max_output_tokens: Option<u64>,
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
    /// Ceiling of input tokens one attempt of this model may be billed for. Every attempt is
    /// RESERVED at this ceiling (not at the prompt length, which does not bound what a provider
    /// reports) and a prompt longer than it (a token is at least one byte) is refused.
    pub max_input_tokens: u64,
    /// The output ceiling a Worker request with no cap of its own is reserved at (Story 35.5).
    /// Optional, bounds new reservations only, is never read by the router and is not part of the
    /// price book identity ([`BudgetPolicy::price_book_id`]), so adding or changing it never
    /// re-prices recorded spend or refuses a window.
    pub max_output_tokens: Option<u64>,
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
            if !(1..=MAX_INPUT_TOKENS).contains(&price.max_input_tokens) {
                return Err("budget policy max_input_tokens is out of range".into());
            }
            if price
                .max_output_tokens
                .is_some_and(|cap| !(1..=MAX_INPUT_TOKENS).contains(&cap))
            {
                return Err("budget policy max_output_tokens is out of range".into());
            }
            if REVIEWED_PRICE_FLOORS
                .iter()
                .any(|&(provider, model, input, output)| {
                    provider == price.provider
                        && model == price.model
                        && (price.in_micro_per_1k < input || price.out_micro_per_1k < output)
                })
            {
                return Err("budget policy prices a reviewed model below its reviewed rate".into());
            }
            let value = Price {
                in_per_1k: price.in_micro_per_1k,
                out_per_1k: price.out_micro_per_1k,
                max_input_tokens: price.max_input_tokens,
                max_output_tokens: price.max_output_tokens,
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
            if budget.limit_micro_usd > MAX_LIMIT {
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

    /// The policy named by `MAOS_BUDGET_POLICY_FILE`: `None` only when the variable is UNSET. A
    /// present-but-empty value is a refusal (a blanked variable never silently disables budgets).
    /// The file is read through the protected installer-file reader (trusted owner and ancestors,
    /// safe modes, no symlink substitution; a debug build also trusts the invoking uid).
    ///
    /// # Errors
    /// An empty, unreadable, unprotected or invalid file: the boot must be refused.
    pub fn from_env() -> Result<Option<Self>, String> {
        Self::from_var(std::env::var_os(POLICY_FILE_ENV))
    }

    /// [`Self::from_env`] over an explicit variable value (`None` = unset).
    ///
    /// # Errors
    /// As [`Self::from_env`].
    pub fn from_var(value: Option<std::ffi::OsString>) -> Result<Option<Self>, String> {
        let Some(path) = value else {
            return Ok(None);
        };
        if path.is_empty() {
            return Err(format!("{POLICY_FILE_ENV}: is set but empty"));
        }
        let bytes = crate::operator_trust::read_installer_file(
            std::path::Path::new(&path),
            MAX_POLICY_BYTES,
        )
        .map_err(|why| match why {
            Some(_) => format!("{POLICY_FILE_ENV}: the budget policy file is not protected"),
            None => format!("{POLICY_FILE_ENV}: the budget policy file is unreadable"),
        })?;
        let text = String::from_utf8(bytes)
            .map_err(|_| format!("{POLICY_FILE_ENV}: the budget policy file is not UTF-8"))?;
        Self::parse(&text).map(Some)
    }

    /// Canonical identity of the price book (every price, every default, in key order): pinned
    /// with each durable window so a changed book can never re-price a window's recorded spend.
    #[must_use]
    pub fn price_book_id(&self) -> String {
        use sha2::{Digest as _, Sha256};
        let mut hasher = Sha256::new();
        for ((provider, model), price) in &self.prices {
            let default = self.defaults.get(provider).is_some_and(|d| d == model);
            hasher.update(
                format!(
                    "{}:{provider}|{}:{model}|{}|{}|{}|{}\n",
                    provider.len(),
                    model.len(),
                    price.in_per_1k,
                    price.out_per_1k,
                    price.max_input_tokens,
                    u8::from(default)
                )
                .as_bytes(),
            );
        }
        hex::encode(hasher.finalize())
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
