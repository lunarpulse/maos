//! Story 24.6 (FR73, NFR-Cost-2) — the budget controller and the guarded provider.
//!
//! Every paid `Provider::complete` ATTEMPT of a budgeted Spirit passes [`BudgetControl::admit`]
//! first (outside the kernel, composed into the router's driver map by [`guard_providers`]): it
//! binds the attempt to the Spirit through the live scheduler, refuses while a budget halt is
//! pending, enforces the epoch bound `(Δ, K, C, M)` and durably reserves the attempt's worst-case
//! liability BEFORE the driver is reached. A refusal never reaches the driver. Settlement prices
//! the response's own usage; a failed or cancelled attempt stays charged at its reservation
//! (unknown spend is never refunded, never released by elapsed time).
//!
//! The tick sums the ledger per subject and UTC month, opens ONE pending halt per breach
//! episode (strict `spend > limit`), publishes the deny through the shared [`DenyPublisher`]
//! and renews an epoch only after a successful tick with no pending halt.
//!
//! Excess bound (ADR-046 amendment): when the last settled tick found `spend ≤ limit`, at most
//! `C` attempts already in flight plus `K` newly admitted ones can still charge before admission
//! shuts, each at most `M`: excess ≤ `(C + K) × M`. Admission closes `Δ` after the last
//! successful tick even if the reconciler stalls.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

use maos_domain::approval_hold::HoldClock;
use maos_domain::budget::{BudgetHaltRow, BudgetOverrideReceipt, BudgetRefusal};
use maos_domain::ports::inference::{InferenceRequest, InferenceResponse};
use maos_iac::adapter::{AuditError, TransparencyLogAdapter};
use maos_kernel_core::capability::cap_policy::PolicyTable;
use maos_providers::{Provider, ProviderError};

use crate::budget_deny::DenyPublisher;
use crate::budget_policy::{window_of, BudgetPolicy, Price};

/// How the controller reaches the live scheduler.
pub struct Resolver {
    /// `(spirit id, load generation)` of the Spirit at a pid.
    pub instance_of: Box<dyn Fn(u32) -> Option<(String, u64)> + Send + Sync>,
    /// The live pid of a Spirit id.
    pub pid_of: Box<dyn Fn(&str) -> Option<u32> + Send + Sync>,
}

#[derive(Default)]
struct Epoch {
    start: Option<u64>,
    admitted: u32,
    outstanding: u32,
}

/// One admitted, durably reserved attempt.
pub struct Attempt {
    id: String,
    spirit: String,
    price: Price,
}

/// The budget controller of one daemon boot.
pub struct BudgetControl {
    policy: Arc<BudgetPolicy>,
    log: Arc<TransparencyLogAdapter>,
    clock: Arc<dyn HoldClock>,
    boot_id: u64,
    table: Arc<PolicyTable>,
    deny: Arc<DenyPublisher>,
    resolver: OnceLock<Resolver>,
    epochs: Mutex<HashMap<String, Epoch>>,
}

fn refused(code: &str) -> ProviderError {
    ProviderError::ProviderRejected {
        status: 503,
        body: code.to_owned(),
    }
}

fn attempt_id() -> Result<String, ProviderError> {
    use ring::rand::SecureRandom as _;
    let mut bytes = [0u8; 16];
    ring::rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| refused("budget_unavailable"))?;
    Ok(format!(
        "at-{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    ))
}

impl BudgetControl {
    /// Open the ledger. Epochs start CLOSED: nothing is admitted until the first successful
    /// tick, and every pending halt of a previous boot is restored by [`Self::set_resolver`].
    ///
    /// # Errors
    /// [`AuditError`] when the ledger cannot be created: no budgeted attempt is admitted.
    pub fn open(
        policy: Arc<BudgetPolicy>,
        log: Arc<TransparencyLogAdapter>,
        clock: Arc<dyn HoldClock>,
        boot_id: u64,
        table: Arc<PolicyTable>,
        deny: Arc<DenyPublisher>,
    ) -> Result<Arc<Self>, AuditError> {
        log.budget_init()?;
        Ok(Arc::new(Self {
            policy,
            log,
            clock,
            boot_id,
            table,
            deny,
            resolver: OnceLock::new(),
            epochs: Mutex::default(),
        }))
    }

    /// Bind the live scheduler once and republish every pending halt's deny (rebuild the
    /// restrictive state before serving).
    pub fn set_resolver(&self, resolver: Resolver) {
        if self.resolver.set(resolver).is_ok() {
            self.publish_denies();
        }
    }

    fn window(&self) -> String {
        window_of(self.clock.wall_ns())
    }

    /// Admit one provider attempt of `req` through `provider_id`, or refuse it. `Ok(None)`: the
    /// Spirit has no budget and the attempt is not metered.
    ///
    /// # Errors
    /// A retriable `503` refusal carrying a stable code; the driver must not be called.
    pub fn admit(
        &self,
        provider_id: &str,
        req: &InferenceRequest,
    ) -> Result<Option<Attempt>, ProviderError> {
        let Some(resolver) = self.resolver.get() else {
            return Err(refused("budget_unavailable"));
        };
        let Some((spirit, _generation)) = (resolver.instance_of)(req.spirit_pid) else {
            return Err(refused("budget_unavailable"));
        };
        let Some(&initial) = self.policy.budgets.get(&spirit) else {
            return Ok(None);
        };
        let window = self.window();
        if self.log.budget_halted(&spirit, &window).unwrap_or(true) {
            return Err(refused("budget_halted"));
        }
        let model = req
            .options
            .model_id
            .clone()
            .or_else(|| self.policy.default_model(provider_id).map(str::to_owned))
            .ok_or_else(|| refused("budget_unpriced"))?;
        let price = self
            .policy
            .price(provider_id, &model)
            .ok_or_else(|| refused("budget_unpriced"))?;
        // A token carries at least one byte: the prompt's byte length bounds its input tokens.
        let liability = price
            .numerator(req.prompt.len() as u64, u64::from(req.options.max_tokens))
            .filter(|num| *num <= self.policy.max_attempt_num)
            .ok_or_else(|| refused("budget_liability"))?;
        let mut epochs = self.epochs.lock().unwrap_or_else(|e| e.into_inner());
        let epoch = epochs.entry(spirit.clone()).or_default();
        let now = self.clock.mono_ns();
        match epoch.start {
            Some(start) if now.saturating_sub(start) < self.policy.delta_ns => {}
            _ => return Err(refused("budget_epoch_closed")),
        }
        if epoch.admitted >= self.policy.max_admissions {
            return Err(refused("budget_admissions"));
        }
        if epoch.outstanding >= self.policy.max_outstanding {
            return Err(refused("budget_outstanding"));
        }
        self.log
            .budget_limit(&spirit, &window, initial)
            .map_err(|_| refused("budget_unavailable"))?;
        let id = attempt_id()?;
        self.log
            .budget_reserve(
                &id,
                &spirit,
                &window,
                req.spirit_pid,
                self.boot_id,
                liability,
            )
            .map_err(|_| refused("budget_unavailable"))?;
        epoch.admitted += 1;
        epoch.outstanding += 1;
        Ok(Some(Attempt { id, spirit, price }))
    }

    /// Settle an attempt after the driver returned.
    pub fn settle(&self, attempt: Attempt, result: &Result<InferenceResponse, ProviderError>) {
        if let Some(epoch) = self
            .epochs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(&attempt.spirit)
        {
            epoch.outstanding = epoch.outstanding.saturating_sub(1);
        }
        let actual = result.as_ref().ok().and_then(|resp| {
            attempt.price.numerator(
                u64::from(resp.usage.input_tokens),
                u64::from(resp.usage.output_tokens),
            )
        });
        // A settlement that cannot be written leaves the reservation charged.
        let _ = self.log.budget_settle(&attempt.id, actual);
    }

    /// One reconciliation tick: sum the ledger, open at most one halt per breach episode, publish
    /// the deny union, and renew the epoch of every subject that is within budget with no
    /// pending halt. A failed tick renews nothing (admission closes at Δ).
    ///
    /// # Errors
    /// The ledger could not be read or written; no epoch was renewed for the failing subject.
    pub fn tick(&self) -> Result<(), AuditError> {
        let window = self.window();
        let now = self.clock.mono_ns();
        let mut failure = None;
        for (spirit, &initial) in &self.policy.budgets {
            let step = (|| -> Result<(), AuditError> {
                let (limit, _) = self.log.budget_limit(spirit, &window, initial)?;
                self.log.budget_close_other_windows(spirit, &window)?;
                let spend = self.log.budget_spend(spirit, &window)?;
                if spend > u128::from(limit) * 1_000 {
                    self.log.budget_open_episode(
                        spirit,
                        &window,
                        limit,
                        u64::try_from(spend).unwrap_or(u64::MAX),
                        self.clock.wall_ns(),
                    )?;
                } else if !self.log.budget_halted(spirit, &window)? {
                    let mut epochs = self.epochs.lock().unwrap_or_else(|e| e.into_inner());
                    let epoch = epochs.entry(spirit.clone()).or_default();
                    epoch.start = Some(now);
                    epoch.admitted = 0;
                }
                Ok(())
            })();
            if let Err(error) = step {
                failure.get_or_insert(error);
            }
        }
        self.publish_denies();
        failure.map_or(Ok(()), Err)
    }

    /// Publish the budget source: the live pid of every Spirit under a pending halt.
    fn publish_denies(&self) {
        let (Some(resolver), Ok(pending)) = (self.resolver.get(), self.log.budget_pending()) else {
            return;
        };
        let mut pids = BTreeSet::new();
        for row in &pending {
            if let Some(pid) = (resolver.pid_of)(&row.spirit_id) {
                pids.insert(pid);
            }
        }
        self.deny.set_budget(&self.table, pids);
        for row in &pending {
            if (resolver.pid_of)(&row.spirit_id).is_some() && !row.deny_published {
                let _ = self.log.budget_mark_published(&row.halt_id);
            }
        }
    }

    /// Pending budget halts (empty is `Ok(vec![])`; unreadable is `Err`).
    ///
    /// # Errors
    /// [`AuditError`] when the ledger cannot be read.
    pub fn pending(&self) -> Result<Vec<BudgetHaltRow>, AuditError> {
        self.log.budget_pending()
    }

    /// Raise one subject's limit for the halt's window, as `actor`. The commit (limit, version,
    /// resolution, approval row) is ONE transaction; headroom exists only after it.
    ///
    /// # Errors
    /// [`BudgetRefusal`]; the limit, the deny and the ledger are unchanged on every one.
    pub fn override_limit(
        &self,
        actor: &str,
        spirit_id: &str,
        halt_id: &str,
        new_limit_micro_usd: u64,
        expected_version: u64,
        intent: &str,
    ) -> Result<BudgetOverrideReceipt, BudgetRefusal> {
        let receipt = self.log.budget_override(
            actor,
            spirit_id,
            halt_id,
            new_limit_micro_usd,
            expected_version,
            intent,
        )?;
        // Re-evaluate against the new limit: release the deny only if the spend is within it.
        let _ = self.tick();
        Ok(receipt)
    }
}

/// A driver behind the budget gate: every attempt is admitted and reserved first.
pub struct GuardedProvider {
    id: String,
    inner: Arc<dyn Provider>,
    control: Arc<BudgetControl>,
}

impl Provider for GuardedProvider {
    fn complete(&self, req: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
        let attempt = self.control.admit(&self.id, req)?;
        let result = self.inner.complete(req);
        if let Some(attempt) = attempt {
            self.control.settle(attempt, &result);
        }
        result
    }

    fn credential_fingerprint(&self) -> u64 {
        self.inner.credential_fingerprint()
    }
}

/// Wrap EVERY registered driver. An unguarded driver would be a billable path outside the
/// bound, so the whole map is replaced.
pub fn guard_providers(
    providers: &mut BTreeMap<String, Arc<dyn Provider>>,
    control: &Arc<BudgetControl>,
) {
    for (id, driver) in providers.iter_mut() {
        *driver = Arc::new(GuardedProvider {
            id: id.clone(),
            inner: Arc::clone(driver),
            control: Arc::clone(control),
        });
    }
}
