//! Conservative, checked integer cost reservations for capture attempts.
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Rates are nanodollars per million tokens; charges are nanodollars per attempt.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub currency: String,
    pub effective: String,
    pub expires: String,
    pub source: String,
    #[serde(default)]
    pub test_only: bool,
    pub models: Vec<ModelPrice>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelPrice {
    pub vendor: String,
    pub model: String,
    pub input_nanos_per_million: u64,
    pub output_nanos_per_million: u64,
    pub max_input_tokens: u64,
    pub charges_nanos: BTreeMap<String, u64>,
}

pub struct Attempt<'a> {
    pub vendor: &'a str,
    pub model: &'a str,
    pub input_tokens_bound: u64,
    pub output_tokens_bound: u64,
    pub charges: &'a [String],
}

impl Profile {
    pub fn estimate(
        &self,
        attempt: &Attempt<'_>,
        today: NaiveDate,
        confirmed: bool,
    ) -> Result<u64, &'static str> {
        if !confirmed || self.currency != "USD" || self.source.trim().is_empty() {
            return Err("price profile not confirmed or incomplete");
        }
        let effective = NaiveDate::parse_from_str(&self.effective, "%Y-%m-%d")
            .map_err(|_| "invalid effective date")?;
        let expires = NaiveDate::parse_from_str(&self.expires, "%Y-%m-%d")
            .map_err(|_| "invalid expiry date")?;
        if effective > today || expires < today || expires < effective {
            return Err("price profile outside validity");
        }
        if attempt.vendor.is_empty()
            || attempt.model.is_empty()
            || attempt.input_tokens_bound == 0
            || attempt.output_tokens_bound == 0
        {
            return Err("unbounded request");
        }
        let mut rows = self
            .models
            .iter()
            .filter(|p| p.vendor == attempt.vendor && p.model == attempt.model);
        let row = rows.next().ok_or("unknown model price")?;
        if rows.next().is_some()
            || row.input_nanos_per_million == 0
            || row.output_nanos_per_million == 0
            || row.max_input_tokens == 0
            || attempt.input_tokens_bound < row.max_input_tokens
        {
            return Err("invalid model price");
        }
        let mut total = (attempt.input_tokens_bound as u128)
            .checked_mul(row.input_nanos_per_million as u128)
            .ok_or("price overflow")?
            .checked_add(
                (attempt.output_tokens_bound as u128)
                    .checked_mul(row.output_nanos_per_million as u128)
                    .ok_or("price overflow")?,
            )
            .ok_or("price overflow")?;
        total = total.checked_add(999_999).ok_or("price overflow")? / 1_000_000;
        for name in attempt.charges {
            if !row.charges_nanos.contains_key(name) {
                return Err("unknown charge");
            }
        }
        // Reserve every listed charge, even if the request may not incur it.
        for charge in row.charges_nanos.values() {
            total = total.checked_add(*charge as u128).ok_or("price overflow")?;
        }
        u64::try_from(total).map_err(|_| "price overflow")
    }
}

#[derive(Serialize)]
pub struct Estimate {
    pub vendor: String,
    pub endpoint: String,
    pub model: String,
    pub input_tokens_bound: u64,
    pub output_tokens_bound: u64,
    pub reserved_usd_nanos: u64,
    pub cumulative_usd_nanos: u64,
}

pub struct PlannedAttempt<'a> {
    pub endpoint: &'a str,
    pub attempt: Attempt<'a>,
}

/// Produces a complete ordered plan without dispatching or writing anything.
pub fn dry_run(
    profile: &Profile,
    attempts: &[PlannedAttempt<'_>],
    today: NaiveDate,
    confirmed: bool,
    cap: u64,
) -> Result<(Vec<Estimate>, bool), &'static str> {
    if cap == 0 || attempts.is_empty() {
        return Err("positive cap and nonempty plan required");
    }
    let mut total = 0u64;
    let mut estimates = Vec::with_capacity(attempts.len());
    for planned in attempts {
        if planned.endpoint.is_empty() {
            return Err("endpoint required");
        }
        let amount = profile.estimate(&planned.attempt, today, confirmed)?;
        total = total.checked_add(amount).ok_or("budget overflow")?;
        estimates.push(Estimate {
            vendor: planned.attempt.vendor.into(),
            endpoint: planned.endpoint.into(),
            model: planned.attempt.model.into(),
            input_tokens_bound: planned.attempt.input_tokens_bound,
            output_tokens_bound: planned.attempt.output_tokens_bound,
            reserved_usd_nanos: amount,
            cumulative_usd_nanos: total,
        });
    }
    Ok((estimates, total <= cap))
}

pub struct Budget {
    cap_nanos: u64,
    reserved_nanos: u64,
}
impl Budget {
    pub fn new(cap_nanos: u64) -> Result<Self, &'static str> {
        if cap_nanos == 0 {
            return Err("positive cap required");
        }
        Ok(Self {
            cap_nanos,
            reserved_nanos: 0,
        })
    }
    /// Reserve immediately before each attempted dispatch, including retries.
    pub fn reserve(&mut self, amount: u64) -> Result<u64, &'static str> {
        let next = self
            .reserved_nanos
            .checked_add(amount)
            .ok_or("budget overflow")?;
        if next > self.cap_nanos {
            return Err("spend cap exceeded");
        }
        self.reserved_nanos = next;
        Ok(next)
    }
}
