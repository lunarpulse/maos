//! Story 35.4 (AD-19) — the budget start gate: one side-effect-free standing function over the
//! loaded policy (or none) and the `budget_refusal` switch, shared by every Spirit start path, the
//! router guard and (story 7) the launch preflight.
//!
//! A subject is a Spirit id, or a schema-2 Worker's `[cli_wrapper] class_name`. It is *budgeted*
//! when the policy names it (any limit, zero included). Otherwise the switch rules: `refuse`
//! refuses it (`budget_absent`), `warn` lets it start with one `budget.<subject>:unbudgeted` row and
//! one stderr line. Callers write the rows and lines ([`warn_unbudgeted`]); [`BudgetGate::standing`]
//! writes nothing. The manifest `[budget]` section (context and time caps) is never read here.

use std::sync::Arc;

use crate::budget_policy::BudgetPolicy;

/// The Host key and the environment name of the switch (ADR-071).
pub const REFUSAL_KEY: &str = "budget_refusal";
/// The environment name `maos run` and `maos serve` both resolve the switch from.
pub const REFUSAL_ENV: &str = "MAOS_BUDGET_REFUSAL";
/// The refusal code of an unbudgeted subject under `refuse`.
pub const CODE_ABSENT: &str = "budget_absent";
/// The refusal code of a subject whose configured limit is zero.
pub const CODE_ZERO: &str = "budget_zero";
/// The subject of a schema-1 Worker, which has no stable identity (D10).
pub const SCHEMA1_WORKER_SUBJECT: &str = "cli_wrapper.schema1";

/// What an unbudgeted subject meets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalMode {
    /// It starts, with one warning row and one stderr line (the v1.2.0 default).
    Warn,
    /// It is refused `budget_absent`.
    Refuse,
}

impl RefusalMode {
    /// `warn` or `refuse`, nothing else.
    ///
    /// # Errors
    /// A fixed message naming the rule.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "warn" => Ok(Self::Warn),
            "refuse" => Ok(Self::Refuse),
            _ => Err("must be warn or refuse".into()),
        }
    }
}

/// One subject's standing against the policy and the switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Budgeted,
    Unbudgeted,
    Refused,
}

/// The policy and the switch, resolved once per boot.
#[derive(Debug, Clone)]
pub struct BudgetGate {
    policy: Option<Arc<BudgetPolicy>>,
    refusal: RefusalMode,
}

/// No policy, `warn`: what a process that configured no budgets resolves.
pub static UNCONFIGURED: BudgetGate = BudgetGate::new(None, RefusalMode::Warn);

// maos-control: budget_spend_guard
impl BudgetGate {
    #[must_use]
    pub const fn new(policy: Option<Arc<BudgetPolicy>>, refusal: RefusalMode) -> Self {
        Self { policy, refusal }
    }

    /// The switch and the policy the process environment names: `MAOS_BUDGET_REFUSAL` (unset:
    /// `warn`; empty or any other value refused) and `MAOS_BUDGET_POLICY_FILE`.
    ///
    /// # Errors
    /// An invalid switch value, an invalid policy, or `refuse` with no policy file.
    pub fn from_env() -> Result<Self, String> {
        Self::resolve(
            std::env::var_os(REFUSAL_ENV),
            BudgetPolicy::from_env()?.map(Arc::new),
        )
    }

    /// [`Self::from_env`] over an explicit switch value and policy.
    ///
    /// # Errors
    /// As [`Self::from_env`].
    pub fn resolve(
        switch: Option<std::ffi::OsString>,
        policy: Option<Arc<BudgetPolicy>>,
    ) -> Result<Self, String> {
        let refusal = match switch {
            None => RefusalMode::Warn,
            Some(value) => value
                .to_str()
                .ok_or_else(|| "must be warn or refuse".to_owned())
                .and_then(RefusalMode::parse)
                .map_err(|why| format!("{REFUSAL_ENV}: {why}"))?,
        };
        if refusal == RefusalMode::Refuse && policy.is_none() {
            return Err(format!(
                "{REFUSAL_ENV}=refuse needs a budget policy: {} is unset",
                crate::budget_policy::POLICY_FILE_ENV
            ));
        }
        Ok(Self::new(policy, refusal))
    }

    /// The loaded policy, if any.
    #[must_use]
    pub fn policy(&self) -> Option<&Arc<BudgetPolicy>> {
        self.policy.as_ref()
    }

    /// The resolved switch.
    #[must_use]
    pub const fn refusal(&self) -> RefusalMode {
        self.refusal
    }

    /// `subject`'s standing: `Budgeted` when the policy has an entry for it (any limit, zero
    /// included), else `Refused` under `refuse` and `Unbudgeted` under `warn`. Side-effect free.
    #[must_use]
    pub fn standing(&self, subject: &str) -> Standing {
        if self
            .policy
            .as_ref()
            .is_some_and(|policy| policy.budgets.contains_key(subject))
        {
            Standing::Budgeted
        } else {
            self.without_entry()
        }
    }

    /// The standing of a subject that cannot have an entry (a schema-1 Worker has no identity, so
    /// the policy is never consulted for it): `Refused` under `refuse`, else `Unbudgeted`.
    #[must_use]
    pub const fn without_entry(&self) -> Standing {
        match self.refusal {
            RefusalMode::Refuse => Standing::Refused,
            RefusalMode::Warn => Standing::Unbudgeted,
        }
    }
}

/// The one warning of an unbudgeted start: the log row `budget.<subject>:unbudgeted` (a
/// telemetry frame carrying ids only, D6) and one stderr line naming the subject and the switch.
pub fn warn_unbudgeted(log: &maos_kernel_core::iac::TransparencyLogAdapter, subject: &str) {
    let payload = serde_json::json!({ "subject": subject, "switch": REFUSAL_KEY });
    let _ = log.insert_frame_event(
        maos_kernel_core::iac::transparency_log::FrameKind::TelemetryEvent,
        0,
        None,
        &format!("budget.{subject}:unbudgeted"),
        payload.to_string().as_bytes(),
        maos_domain::invariants::i3::FrameOrigin::Kernel,
    );
    eprintln!(
        "maos: warning: {subject} starts with no budget entry; set {REFUSAL_KEY} = \"refuse\" \
         ({REFUSAL_ENV}) to refuse unbudgeted starts"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(entries: &[(&str, u64)]) -> Arc<BudgetPolicy> {
        let budgets: Vec<String> = entries
            .iter()
            .map(|(spirit, limit)| format!(r#"{{"spirit":"{spirit}","limit_micro_usd":{limit}}}"#))
            .collect();
        Arc::new(
            BudgetPolicy::parse(&format!(
                r#"{{"version":1,"delta_ms":1000,"max_admissions":1,"max_outstanding":1,
                    "max_attempt_micro_usd":1,"prices":[],"budgets":[{}]}}"#,
                budgets.join(",")
            ))
            .expect("policy"),
        )
    }

    #[test]
    fn standing_follows_the_entry_then_the_switch() {
        let entries = policy(&[("paid", 5), ("zero", 0)]);
        for mode in [RefusalMode::Warn, RefusalMode::Refuse] {
            let gate = BudgetGate::new(Some(entries.clone()), mode);
            assert_eq!(gate.standing("paid"), Standing::Budgeted);
            assert_eq!(
                gate.standing("zero"),
                Standing::Budgeted,
                "zero is an entry"
            );
        }
        let warn = BudgetGate::new(Some(entries.clone()), RefusalMode::Warn);
        let refuse = BudgetGate::new(Some(entries), RefusalMode::Refuse);
        assert_eq!(warn.standing("other"), Standing::Unbudgeted);
        assert_eq!(refuse.standing("other"), Standing::Refused);
        assert_eq!(UNCONFIGURED.standing("anyone"), Standing::Unbudgeted);
    }

    #[test]
    fn the_switch_resolves_once_and_refuse_needs_a_policy() {
        let resolve = |value: Option<&str>, with_policy: bool| {
            BudgetGate::resolve(
                value.map(Into::into),
                with_policy.then(|| policy(&[("a", 1)])),
            )
            .map(|gate| gate.refusal())
        };
        assert_eq!(resolve(None, false), Ok(RefusalMode::Warn));
        assert_eq!(resolve(Some("warn"), false), Ok(RefusalMode::Warn));
        assert_eq!(resolve(Some("refuse"), true), Ok(RefusalMode::Refuse));
        for bad in ["", "Refuse", "off", " warn"] {
            assert!(resolve(Some(bad), true).is_err(), "{bad:?} must be refused");
        }
        assert!(resolve(Some("refuse"), false)
            .unwrap_err()
            .contains("MAOS_BUDGET_POLICY_FILE"));
    }
}
