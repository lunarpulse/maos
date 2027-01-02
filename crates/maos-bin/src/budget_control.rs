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
//!
//! One per-controller lock orders everything that decides or changes a subject's budget state:
//! the window/price-book check, the halt check, the reservation, the spend snapshot, the epoch
//! transition and the deny publication. An attempt is reserved at the model's ENFORCED ceiling
//! (`max_input_tokens` of the price, the request's own `max_tokens`), never at a figure the
//! provider can exceed by reporting more; the forwarded request is pinned to the model it was
//! priced as; expiry is rechecked after the reservation, immediately before the
//! driver, and an attempt refused there is recorded as NOT dispatched.

#[cfg(feature = "network")]
use std::collections::BTreeMap;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, OnceLock};

use maos_domain::approval_hold::HoldClock;
use maos_domain::budget::{BudgetHaltRow, BudgetOverrideReceipt, BudgetRefusal};
#[cfg(feature = "network")]
use maos_domain::ports::inference::{InferenceRequest, InferenceResponse};
use maos_iac::adapter::{AuditError, TransparencyLogAdapter, WindowOpen};
use maos_kernel_core::capability::cap_policy::PolicyTable;
#[cfg(feature = "network")]
use maos_providers::{Provider, ProviderError};

use crate::budget_deny::DenyPublisher;
use crate::budget_gate::RefusalMode;
#[cfg(feature = "network")]
use crate::budget_gate::{CODE_ABSENT, CODE_ZERO};
#[cfg(feature = "network")]
use crate::budget_policy::Price;
use crate::budget_policy::{window_of, BudgetPolicy};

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
    #[cfg_attr(not(feature = "network"), allow(dead_code))] // read only by provider dispatch
    outstanding: u32,
}

/// Everything the one controller lock orders.
#[derive(Default)]
struct Core {
    epochs: HashMap<String, Epoch>,
    /// Subjects whose deny stays until a reconciliation has SUCCEEDED (an override's
    /// re-evaluation, a failed spend read): fenced even without a pending halt.
    fenced: BTreeSet<String>,
}

/// A request resolved to its subject, model and price; its liability is not yet bounded and
/// nothing is reserved.
#[cfg(feature = "network")]
pub struct Resolved {
    pid: u32,
    spirit: String,
    initial: u64,
    price: Price,
    model: String,
}

#[cfg(feature = "network")]
impl Resolved {
    /// The model the attempt will be priced as.
    #[must_use]
    pub fn model(&self) -> &str {
        &self.model
    }
}

/// A resolved request whose worst-case liability is within the bounds; nothing is reserved yet.
#[cfg(feature = "network")]
pub struct Prepared {
    pid: u32,
    spirit: String,
    initial: u64,
    price: Price,
    model: String,
    liability: u64,
}

/// One admitted, durably reserved attempt.
#[cfg(feature = "network")]
pub struct Attempt {
    id: String,
    spirit: String,
    price: Price,
    model: String,
}

#[cfg(feature = "network")]
impl Attempt {
    /// The durable attempt id of the reservation.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }
}

/// One admitted, durably reserved CLI Worker attempt (Story 35.5, AD-20): the handle the Worker
/// meter holds from [`BudgetControl::reserve_egress`] until it is settled or released. It is
/// consumed by [`BudgetControl::settle_egress`] or [`BudgetControl::release_egress`], so one
/// reservation frees its outstanding slot exactly once.
#[cfg(feature = "network")]
#[derive(Debug)]
pub struct EgressReservation {
    id: String,
    subject: String,
    price: Price,
}

#[cfg(feature = "network")]
impl EgressReservation {
    /// The attempt id the reservation was written under (the meter's own id).
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }
}

/// The outcome of a committed override.
#[derive(Debug)]
pub struct OverrideOutcome {
    pub receipt: BudgetOverrideReceipt,
    /// `false`: the approval IS committed but the re-evaluation against the new limit has not
    /// succeeded yet; the subject stays denied until a reconciliation tick does.
    pub enforced: bool,
}

/// The budget controller of one daemon boot.
pub struct BudgetControl {
    policy: Arc<BudgetPolicy>,
    book: String,
    log: Arc<TransparencyLogAdapter>,
    clock: Arc<dyn HoldClock>,
    #[cfg_attr(not(feature = "network"), allow(dead_code))] // read only by provider dispatch
    boot_id: u64,
    table: Arc<PolicyTable>,
    deny: Arc<DenyPublisher>,
    resolver: OnceLock<Resolver>,
    core: Mutex<Core>,
    /// What a router attempt of a Spirit with no policy entry meets (the switch the start gate
    /// reads too, resolved once per boot).
    #[cfg_attr(not(feature = "network"), allow(dead_code))] // read only by provider dispatch
    refusal: RefusalMode,
}

// maos-control: budget_spend_guard
#[cfg(feature = "network")]
fn refused(code: &str) -> ProviderError {
    ProviderError::ProviderRejected {
        status: 503,
        body: code.to_owned(),
        retry_after_ms: None,
    }
}

#[cfg(feature = "network")]
fn attempt_id() -> Result<String, &'static str> {
    use ring::rand::SecureRandom as _;
    let mut bytes = [0u8; 16];
    ring::rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "budget_unavailable")?;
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
        Self::open_with_refusal(policy, log, clock, boot_id, table, deny, RefusalMode::Warn)
    }

    /// [`Self::open`] with the `budget_refusal` switch the boot resolved: under `refuse` a router
    /// attempt of a Spirit with no policy entry is refused `budget_absent`, under `warn` it is
    /// forwarded unmetered.
    ///
    /// # Errors
    /// As [`Self::open`].
    pub fn open_with_refusal(
        policy: Arc<BudgetPolicy>,
        log: Arc<TransparencyLogAdapter>,
        clock: Arc<dyn HoldClock>,
        boot_id: u64,
        table: Arc<PolicyTable>,
        deny: Arc<DenyPublisher>,
        refusal: RefusalMode,
    ) -> Result<Arc<Self>, AuditError> {
        log.budget_init()?;
        Ok(Arc::new(Self {
            book: policy.price_book_id(),
            policy,
            log,
            clock,
            boot_id,
            table,
            deny,
            resolver: OnceLock::new(),
            core: Mutex::default(),
            refusal,
        }))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Core> {
        self.core.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Bind the live scheduler once and republish every pending halt's deny (rebuild the
    /// restrictive state before serving).
    pub fn set_resolver(&self, resolver: Resolver) {
        let core = self.lock();
        if self.resolver.set(resolver).is_ok() {
            let _ = self.publish_locked(&core);
        }
    }

    fn window(&self) -> String {
        window_of(self.clock.wall_ns())
    }

    /// The validated policy this controller enforces: the only price book (Story 35.5; a Worker
    /// meter prices its requests from it and never from a second source).
    #[must_use]
    pub fn policy(&self) -> &Arc<BudgetPolicy> {
        &self.policy
    }

    /// Accept the current window under the pinned price book (under the controller lock).
    #[cfg_attr(not(feature = "network"), allow(dead_code))] // read only by provider dispatch
    fn open_window(&self, window: &str) -> Result<(), &'static str> {
        match self.log.budget_open_window(window, &self.book) {
            Ok(WindowOpen::Open) => Ok(()),
            Ok(WindowOpen::Regressed) => Err("budget_window_regressed"),
            Ok(WindowOpen::BookMismatch) => Err("budget_price_book"),
            Err(_) => Err("budget_unavailable"),
        }
    }

    /// Admit one provider attempt of `req` through `provider_id`, or refuse it. `Ok(None)`: the
    /// verified Spirit has no budget and the attempt is not metered. The caller MUST then call
    /// [`Self::before_dispatch`] and forward the request pinned to [`Attempt::model`].
    ///
    /// # Errors
    /// A retriable `503` refusal carrying a stable code; the driver must not be called.
    #[cfg(feature = "network")]
    pub fn admit(
        &self,
        provider_id: &str,
        req: &InferenceRequest,
    ) -> Result<Option<Attempt>, ProviderError> {
        self.prepare(provider_id, req)?
            .map(|prepared| self.reserve(prepared))
            .transpose()
    }

    /// [`Self::resolve`] then [`Self::bound`]: the request resolved to its subject, model, price
    /// and liability, or refused. Nothing is reserved.
    ///
    /// # Errors
    /// A retriable `503` refusal carrying a stable code.
    #[cfg(feature = "network")]
    pub fn prepare(
        &self,
        provider_id: &str,
        req: &InferenceRequest,
    ) -> Result<Option<Prepared>, ProviderError> {
        self.resolve(provider_id, req)?
            .map(|resolved| self.bound(resolved, req))
            .transpose()
    }

    /// Resolve the subject, the effective model and its price of `req`, or refuse it. Nothing
    /// is written and no counter moves. `Ok(None)`: the verified Spirit has no budget and the
    /// attempt is not metered. The liability bound is separate ([`Self::bound`]) so a caller can
    /// let a driver refuse an invalid continuation, with its typed drop, before the size of that
    /// continuation is judged.
    ///
    /// # Errors
    /// A retriable `503` refusal carrying a stable code.
    #[cfg(feature = "network")]
    pub fn resolve(
        &self,
        provider_id: &str,
        req: &InferenceRequest,
    ) -> Result<Option<Resolved>, ProviderError> {
        let Some(resolver) = self.resolver.get() else {
            return Err(refused("budget_unavailable"));
        };
        // The port verifies the token and its provider scope, not that the request's pid is the
        // token's: the subject is the VERIFIED token's, and a request naming another pid is
        // refused before any unmetered branch.
        let pid = req.capability_token.spirit_pid;
        if req.spirit_pid != pid {
            return Err(refused("budget_subject_mismatch"));
        }
        let Some((spirit, _generation)) = (resolver.instance_of)(pid) else {
            return Err(refused("budget_unavailable"));
        };
        let Some(&initial) = self.policy.budgets.get(&spirit) else {
            return match self.refusal {
                RefusalMode::Refuse => Err(refused(CODE_ABSENT)),
                RefusalMode::Warn => Ok(None),
            };
        };
        // A zero limit refuses on the configured figure, before any window or ledger access.
        if initial == 0 {
            return Err(refused(CODE_ZERO));
        }
        // The effective model is resolved once and the forwarded request is pinned to it.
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
        Ok(Some(Resolved {
            pid,
            spirit,
            initial,
            price,
            model,
        }))
    }

    /// The worst-case liability of `req` under the resolved price, or a refusal. Worst case: the
    /// model's enforced input ceiling plus every output token the request allows. A token is at
    /// least one byte, so a longer prompt exceeds the ceiling; the continuation state is
    /// provider input beside the prompt, summed without wrapping.
    ///
    /// # Errors
    /// A retriable `503` refusal carrying a stable code.
    #[cfg(feature = "network")]
    pub fn bound(
        &self,
        resolved: Resolved,
        req: &InferenceRequest,
    ) -> Result<Prepared, ProviderError> {
        let Resolved {
            pid,
            spirit,
            initial,
            price,
            model,
        } = resolved;
        let input_bytes = u64::try_from(req.prompt.len())
            .unwrap_or(u64::MAX)
            .saturating_add(req.continuation().map_or(
                0,
                maos_domain::ports::continuation::ContinuationRequest::input_bytes,
            ));
        if input_bytes > price.max_input_tokens {
            return Err(refused("budget_liability"));
        }
        let liability = price
            .numerator(price.max_input_tokens, u64::from(req.options.max_tokens))
            .filter(|num| *num <= self.policy.max_attempt_num)
            .ok_or_else(|| refused("budget_liability"))?;
        Ok(Prepared {
            pid,
            spirit,
            initial,
            price,
            model,
            liability,
        })
    }

    /// Admit a prepared attempt: the window, halt, epoch and counter gates, then the ledger
    /// reservation.
    ///
    /// # Errors
    /// A retriable `503` refusal carrying a stable code; the driver must not be called.
    #[cfg(feature = "network")]
    pub fn reserve(&self, prepared: Prepared) -> Result<Attempt, ProviderError> {
        self.reserve_within(prepared, false)
    }

    /// [`Self::reserve`]; `within` also refuses a reservation that what is spent and reserved leaves no room for.
    #[cfg(feature = "network")]
    fn reserve_within(&self, prepared: Prepared, within: bool) -> Result<Attempt, ProviderError> {
        let Prepared {
            pid,
            spirit,
            initial,
            price,
            model,
            liability,
        } = prepared;
        let id = self
            .admit_locked(&spirit, pid, initial, liability, within, attempt_id)
            .map_err(refused)?;
        Ok(Attempt {
            id,
            spirit,
            price,
            model,
        })
    }

    /// The one admission rule set, shared by a router attempt ([`Self::reserve`]) and a CLI
    /// Worker attempt ([`Self::reserve_egress`]): under the controller lock, the window and price
    /// book, the halt and fence, the epoch bound, the admission and outstanding counts, then the
    /// ledger limit row and the reservation, and only then the counters. `mint` supplies the
    /// attempt id after every counter gate and the limit row, as the router always did. Returns
    /// the id the reservation was written under.
    #[cfg(feature = "network")]
    fn admit_locked(
        &self,
        spirit: &str,
        pid: u32,
        initial: u64,
        liability: u64,
        within: bool,
        mint: impl FnOnce() -> Result<String, &'static str>,
    ) -> Result<String, &'static str> {
        let mut core = self.lock();
        let window = self.window();
        self.open_window(&window)?;
        if core.fenced.contains(spirit) || self.log.budget_halted(spirit, &window).unwrap_or(true) {
            return Err("budget_halted");
        }
        let epoch = core.epochs.entry(spirit.to_owned()).or_default();
        let now = self.clock.mono_ns();
        match epoch.start {
            Some(start) if now.saturating_sub(start) < self.policy.delta_ns => {}
            _ => return Err("budget_epoch_closed"),
        }
        if epoch.admitted >= self.policy.max_admissions {
            return Err("budget_admissions");
        }
        if epoch.outstanding >= self.policy.max_outstanding {
            return Err("budget_outstanding");
        }
        let (limit, _) = self
            .log
            .budget_limit(spirit, &window, initial)
            .map_err(|_| "budget_unavailable")?;
        if within {
            // Every other reservation of the subject is made under the same lock.
            let spend = self
                .log
                .budget_spend(spirit, &window)
                .map_err(|_| "budget_unavailable")?;
            if spend + u128::from(liability) > u128::from(limit) * 1_000 {
                return Err("budget_exhausted");
            }
        }
        let id = mint()?;
        self.log
            .budget_reserve(&id, spirit, &window, pid, self.boot_id, liability)
            .map_err(|_| "budget_unavailable")?;
        epoch.admitted += 1;
        epoch.outstanding += 1;
        Ok(id)
    }

    /// Reserve one CLI Worker attempt of `subject` (the Worker's class name, bound by the daemon)
    /// at `liability` (a numerator), under the attempt id `id` the Worker meter minted. A zero
    /// configured limit refuses `budget_zero` before the lock and before any ledger access; a
    /// subject with no policy entry is `budget_unavailable` (the meter is only ever bound to a
    /// budgeted subject). Everything else is [`Self::admit_locked`], so a Worker is refused with
    /// the router's codes. No epoch recheck follows (the reservation counts in `C`).
    ///
    /// # Errors
    /// A stable refusal code; nothing was reserved, so the request must not be forwarded.
    #[cfg(feature = "network")]
    pub fn reserve_egress(
        &self,
        id: &str,
        subject: &str,
        pid: u32,
        price: Price,
        liability: u64,
    ) -> Result<EgressReservation, &'static str> {
        let Some(&initial) = self.policy.budgets.get(subject) else {
            return Err("budget_unavailable");
        };
        if initial == 0 {
            return Err(CODE_ZERO);
        }
        self.admit_locked(
            subject,
            pid,
            initial,
            liability,
            false,
            || Ok(id.to_owned()),
        )?;
        Ok(EgressReservation {
            id: id.to_owned(),
            subject: subject.to_owned(),
            price,
        })
    }

    /// Settle a Worker attempt at the observed usage `(input, output)` priced by its row, or leave
    /// it charged at its reservation (`None`: usage unknown). Frees the outstanding slot. An
    /// unwritable settlement leaves the reservation charged; it never fails the caller.
    #[cfg(feature = "network")]
    pub fn settle_egress(&self, reservation: EgressReservation, usage: Option<(u32, u32)>) {
        let EgressReservation { id, subject, price } = reservation;
        self.settle_row(
            &id,
            &subject,
            &price,
            usage.map(|(input, output)| (u64::from(input), u64::from(output))),
        );
    }

    /// Release a Worker attempt that never wrote a request byte: its slot is freed and its row is
    /// marked `not_dispatched`, so its reservation no longer counts as spend. `admitted` is never
    /// decremented (the epoch bound counts attempts admitted, not attempts sent). An unwritable
    /// release leaves the reservation charged.
    #[cfg(feature = "network")]
    pub fn release_egress(&self, reservation: EgressReservation) {
        if let Some(epoch) = self.lock().epochs.get_mut(&reservation.subject) {
            epoch.outstanding = epoch.outstanding.saturating_sub(1);
        }
        let _ = self.log.budget_not_dispatched(&reservation.id);
    }

    /// The last gate, immediately before the driver: the epoch must still be open (the clock may
    /// have crossed Δ since the reservation was written). A refusal records the attempt as NOT
    /// dispatched (released), never as unknown paid spend.
    ///
    /// # Errors
    /// A retriable `503` refusal; the driver must not be called.
    #[cfg(feature = "network")]
    pub fn before_dispatch(&self, attempt: &Attempt) -> Result<(), ProviderError> {
        let mut core = self.lock();
        let now = self.clock.mono_ns();
        let epoch = core.epochs.entry(attempt.spirit.clone()).or_default();
        let open = epoch
            .start
            .is_some_and(|start| now.saturating_sub(start) < self.policy.delta_ns);
        if open {
            return Ok(());
        }
        epoch.outstanding = epoch.outstanding.saturating_sub(1);
        // An unwritable release leaves the reservation charged (never an unmetered attempt).
        let _ = self.log.budget_not_dispatched(&attempt.id);
        Err(refused("budget_epoch_closed"))
    }

    /// Settle an attempt after the driver returned.
    #[cfg(feature = "network")]
    pub fn settle(&self, attempt: Attempt, result: &Result<InferenceResponse, ProviderError>) {
        let usage = result.as_ref().ok().map(|resp| &resp.usage);
        self.settle_usage(attempt, usage);
    }

    /// Settle an attempt that never left at nothing.
    #[cfg(feature = "network")]
    fn release(&self, attempt: Attempt) {
        self.settle_usage(
            attempt,
            Some(&maos_domain::ports::inference::TokenUsage {
                input_tokens: 0,
                output_tokens: 0,
            }),
        );
    }

    /// Settle an attempt at the usage of a validated reply (`None`: the reservation stays charged).
    #[cfg(feature = "network")]
    fn settle_usage(
        &self,
        attempt: Attempt,
        usage: Option<&maos_domain::ports::inference::TokenUsage>,
    ) {
        self.settle_row(
            &attempt.id,
            &attempt.spirit,
            &attempt.price,
            usage.map(|usage| {
                (
                    u64::from(usage.input_tokens),
                    u64::from(usage.output_tokens),
                )
            }),
        );
    }

    /// Free `subject`'s outstanding slot and settle row `id` at `usage` priced by `price`
    /// (`None`, or an overflowing figure: the reservation stays charged).
    #[cfg(feature = "network")]
    fn settle_row(&self, id: &str, subject: &str, price: &Price, usage: Option<(u64, u64)>) {
        if let Some(epoch) = self.lock().epochs.get_mut(subject) {
            epoch.outstanding = epoch.outstanding.saturating_sub(1);
        }
        let actual = usage.and_then(|(input, output)| price.numerator(input, output));
        // A settlement that cannot be written leaves the reservation charged.
        let _ = self.log.budget_settle(id, actual);
    }

    /// One reconciliation tick: sum the ledger, open at most one halt per breach episode, publish
    /// the deny union, and renew the epoch of every subject that is within budget with no
    /// pending halt. A failed tick renews nothing for the failing subject (admission closes at
    /// Δ) and a failed publication renews nothing at all.
    ///
    /// # Errors
    /// The ledger could not be read or written, the window regressed or its price book changed,
    /// or the deny could not be published.
    pub fn tick(&self) -> Result<(), AuditError> {
        let mut core = self.lock();
        let subjects: Vec<(&String, u64)> =
            self.policy.budgets.iter().map(|(s, &l)| (s, l)).collect();
        self.reconcile_locked(&mut core, &subjects)
    }

    /// Reconcile `subjects` under the controller lock: window and book, per-subject spend and
    /// episode, the deny publication, THEN fence release and epoch renewal.
    fn reconcile_locked(
        &self,
        core: &mut Core,
        subjects: &[(&String, u64)],
    ) -> Result<(), AuditError> {
        let window = self.window();
        let now = self.clock.mono_ns();
        match self.log.budget_open_window(&window, &self.book)? {
            WindowOpen::Open => {}
            WindowOpen::Regressed => {
                return Err(AuditError::Serialization(
                    "budget window regressed: refused".into(),
                ))
            }
            WindowOpen::BookMismatch => {
                return Err(AuditError::Serialization(
                    "budget price book differs from the window's pinned book".into(),
                ))
            }
        }
        let mut failure = None;
        let mut settled: Vec<(&String, bool)> = Vec::new();
        for &(spirit, initial) in subjects {
            // A zero subject is never seeded, closed or ticked: it refuses on its configured limit.
            if initial == 0 {
                continue;
            }
            let step = (|| -> Result<bool, AuditError> {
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
                    Ok(false)
                } else {
                    Ok(!self.log.budget_halted(spirit, &window)?)
                }
            })();
            match step {
                Ok(renew) => settled.push((spirit, renew)),
                Err(error) => {
                    failure.get_or_insert(error);
                }
            }
        }
        // The fences of the reconciled subjects are released IN the publication: if the deny
        // cannot be published they are restored, the failure is reported and nothing is renewed.
        let released: Vec<String> = settled
            .iter()
            .filter(|(spirit, _)| core.fenced.remove(spirit.as_str()))
            .map(|(spirit, _)| (*spirit).clone())
            .collect();
        if let Err(error) = self.publish_locked(core) {
            core.fenced.extend(released);
            return Err(failure.unwrap_or(error));
        }
        for (spirit, renew) in settled {
            if renew {
                let epoch = core.epochs.entry(spirit.clone()).or_default();
                epoch.start = Some(now);
                epoch.admitted = 0;
            }
        }
        failure.map_or(Ok(()), Err)
    }

    /// Publish the budget source: the live pid of every Spirit under a pending halt or fence.
    /// The ledger read and the table update happen under the controller lock (the caller's
    /// guard), so two publications can never land out of order. An unreadable ledger leaves the
    /// published deny untouched and is reported, never published as an empty set.
    fn publish_locked(&self, core: &Core) -> Result<(), AuditError> {
        let Some(resolver) = self.resolver.get() else {
            return Ok(());
        };
        let pending = self.log.budget_pending()?;
        let mut pids = BTreeSet::new();
        for spirit in pending
            .iter()
            .map(|row| row.spirit_id.as_str())
            .chain(core.fenced.iter().map(String::as_str))
        {
            if let Some(pid) = (resolver.pid_of)(spirit) {
                pids.insert(pid);
            }
        }
        self.deny.set_budget(&self.table, pids);
        for row in &pending {
            if (resolver.pid_of)(&row.spirit_id).is_some() && !row.deny_published {
                let _ = self.log.budget_mark_published(&row.halt_id);
            }
        }
        Ok(())
    }

    /// Pending budget halts (empty is `Ok(vec![])`; unreadable is `Err`).
    ///
    /// # Errors
    /// [`AuditError`] when the ledger cannot be read.
    pub fn pending(&self) -> Result<Vec<BudgetHaltRow>, AuditError> {
        self.log.budget_pending()
    }

    /// Raise one subject's limit for the halt's window, as `actor`. The commit (limit, version,
    /// resolution, approval row) is ONE transaction. The subject is FENCED before the commit and
    /// stays fenced until the re-evaluation against the new limit has succeeded: headroom exists
    /// only after both. A committed override whose re-evaluation failed reports
    /// `enforced == false` (approval committed, enforcement pending).
    ///
    /// # Errors
    /// [`BudgetRefusal`]; the limit, the deny and the ledger are unchanged on every definite one.
    pub fn override_limit(
        &self,
        actor: &str,
        spirit_id: &str,
        halt_id: &str,
        new_limit_micro_usd: u64,
        expected_version: u64,
        intent: &str,
    ) -> Result<OverrideOutcome, BudgetRefusal> {
        // A subject whose configured limit is zero has no window to raise: refused before the
        // ledger, the fence or any halt is touched (it is never seeded, ticked or overridden).
        if self.policy.budgets.get(spirit_id) == Some(&0) {
            return Err(BudgetRefusal::NotFound);
        }
        let mut core = self.lock();
        let newly_fenced = core.fenced.insert(spirit_id.to_owned());
        let receipt = match self.log.budget_override(
            actor,
            spirit_id,
            halt_id,
            new_limit_micro_usd,
            expected_version,
            intent,
        ) {
            Ok(receipt) => receipt,
            Err(refusal) => {
                // A definite refusal changed nothing; an uncertain commit keeps the fence until
                // a reconciliation has re-read the truth.
                if newly_fenced && refusal != BudgetRefusal::Uncertain {
                    core.fenced.remove(spirit_id);
                }
                return Err(refusal);
            }
        };
        let enforced = match self.policy.budgets.get_key_value(spirit_id) {
            Some((spirit, &initial)) => self
                .reconcile_locked(&mut core, &[(spirit, initial)])
                .is_ok(),
            None => {
                core.fenced.remove(spirit_id);
                self.publish_locked(&core).is_ok()
            }
        };
        Ok(OverrideOutcome { receipt, enforced })
    }
}

/// A driver behind the budget gate: every attempt is prepared, checked locally, then reserved.
#[cfg(feature = "network")]
pub struct GuardedProvider {
    id: String,
    inner: Arc<dyn Provider>,
    control: Arc<BudgetControl>,
    /// Set on a guest import's driver (Story 38.8).
    import: Option<ImportRefusal>,
}

/// Where the guard leaves the code of an import attempt it refused: the error type it answers with cannot be told
/// from a provider's own 503.
#[cfg(feature = "network")]
pub type ImportRefusal = Arc<OnceLock<String>>;

#[cfg(feature = "network")]
impl GuardedProvider {
    /// The driver of ONE guest import attempt. Beyond the router's rules it refuses `budget_exhausted` when the
    /// reservation does not fit in what is left, so concurrent imports cannot overspend.
    #[must_use]
    pub fn for_import(
        id: &str,
        inner: Arc<dyn Provider>,
        control: Arc<BudgetControl>,
        refusal: ImportRefusal,
    ) -> Self {
        Self {
            id: id.to_owned(),
            inner,
            control,
            import: Some(refusal),
        }
    }

    /// Everything before the driver; `None` when the attempt is not metered.
    fn admit(
        &self,
        req: &InferenceRequest,
    ) -> Result<Option<(Attempt, InferenceRequest, String)>, ProviderError> {
        let Some(resolved) = self.control.resolve(&self.id, req)? else {
            return Ok(None);
        };
        // The driver is called with the model the attempt will be priced as.
        let mut pinned = req.clone();
        let resolved_model = resolved.model().to_owned();
        pinned.options.model_id = Some(resolved_model.clone());
        // An intent the driver refuses locally never reaches the wire, so it is not spend and
        // is refused before anything is reserved. A request carrying a continuation is judged
        // by its driver first, so an invalid handle is dropped with its typed reason rather
        // than masked by the size bound; any other request keeps the bound first.
        let prepared = if req.continuation().is_some() {
            self.inner.check_intent(&pinned)?;
            self.control.bound(resolved, req)?
        } else {
            let prepared = self.control.bound(resolved, req)?;
            self.inner.check_intent(&pinned)?;
            prepared
        };
        let attempt = self
            .control
            .reserve_within(prepared, self.import.is_some())?;
        self.control.before_dispatch(&attempt)?;
        Ok(Some((attempt, pinned, resolved_model)))
    }
}

#[cfg(feature = "network")]
impl Provider for GuardedProvider {
    fn complete(&self, req: &InferenceRequest) -> Result<InferenceResponse, ProviderError> {
        let (attempt, mut pinned, resolved_model) = match self.admit(req) {
            Ok(Some(admitted)) => admitted,
            Ok(None) => return self.inner.complete(req),
            Err(error) => {
                if let (Some(refusal), ProviderError::ProviderRejected { body, .. }) =
                    (&self.import, &error)
                {
                    let _ = refusal.set(body.clone());
                }
                return Err(error);
            }
        };
        // A caller that asked for the observation gets a private slot for THIS dispatch, so
        // what is settled is what this attempt's reply published and never an earlier
        // exchange's receipt left in a shared slot. The caller's slot is filled afterwards.
        let private = req
            .has_model_observation_slot()
            .then(|| Arc::new(OnceLock::new()));
        if let Some(slot) = &private {
            pinned = pinned.with_model_observation(Arc::clone(slot));
        }
        let result = self.inner.complete(&pinned);
        let seen = private.as_ref().and_then(|slot| slot.get());
        // A reply from a model other than the one priced (requested or returned), or one that
        // named none, is not priced as the request: the attempt stays charged at its
        // reservation. A refused reply whose observation validated against the priced model
        // was billed for exactly its validated usage; a refusal that published nothing keeps
        // its reservation.
        let priced = resolved_model.as_str();
        match seen {
            // An import's call that never left: the driver that says `Unconfigured` sent nothing.
            None if self.import.is_some() && matches!(result, Err(ProviderError::Unconfigured)) => {
                self.control.release(attempt);
            }
            Some(seen)
                if seen.requested_model != priced
                    || seen.returned_model.as_deref() != Some(priced) =>
            {
                self.control
                    .settle(attempt, &Err(refused("model attribution not priced")));
            }
            Some(seen) if result.is_err() => {
                self.control.settle_usage(attempt, Some(&seen.usage));
            }
            _ => self.control.settle(attempt, &result),
        }
        if let Some(seen) = seen {
            // A caller slot that already holds an earlier receipt cannot take this one. A reply
            // from a different model must not then read as a success the caller cannot see.
            let forwarded = req.publish_model_observation(seen.clone());
            if !forwarded
                && result.is_ok()
                && (seen.requested_model.is_empty()
                    || seen.returned_model.as_deref() != Some(seen.requested_model.as_str()))
            {
                return Err(ProviderError::Serde(
                    "response model is missing or is not the requested model".into(),
                ));
            }
        }
        result
    }

    fn credential_fingerprint(&self) -> u64 {
        self.inner.credential_fingerprint()
    }
}

/// Wrap EVERY registered driver. An unguarded driver would be a billable path outside the
/// bound, so the whole map is replaced.
#[cfg(feature = "network")]
pub fn guard_providers(
    providers: &mut BTreeMap<String, Arc<dyn Provider>>,
    control: &Arc<BudgetControl>,
) {
    for (id, driver) in providers.iter_mut() {
        *driver = Arc::new(GuardedProvider {
            id: id.clone(),
            inner: Arc::clone(driver),
            control: Arc::clone(control),
            import: None,
        });
    }
}
