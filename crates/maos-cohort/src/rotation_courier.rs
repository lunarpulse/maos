#![forbid(unsafe_code)]

//! Story 23.7 (R3, C5/C6) — bounded, failure-isolated courier schedule.
//!
//! A runtime-neutral state machine for the three existing triggers (boot /
//! confirmation Pull, reverse Push after an inbound Pull, ahead discovery).
//! It owns no timer, no task and no socket: the parent composition calls
//! [`RotationCourier::start_ready`] from its existing 10 ms service tick and
//! confirmation sweep, runs each returned [`CourierJob`] (see
//! `CohortDistributor::run_job`) under `tokio::time::timeout_at(job.deadline())`,
//! and reports the result with [`RotationCourier::finish`]. Rejected work never
//! becomes a [`CourierJob`], so nothing is spawned for it.
//!
//! Approved limits (C5, 2026-12-05): 1 active per peer, 4 active per host,
//! 12 distinct pending tickets across the three kinds, 60 s total
//! queue+I/O deadline, 1.2 s failure cooldown, and 16 outstanding Pulls (one
//! per peer and route generation) expiring at `min(confirmation interval, 60 s)`
//! after dispatch. A failed job is never re-queued and the cooldown does not
//! schedule work: a held ticket is only started by a later call from an
//! existing trigger. Failure of one peer never affects another peer's ticket.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use maos_a2a_core::cohort::ManifestPurpose;
use maos_spirit_abi::identity::HostId;

pub const MAX_ACTIVE_PER_PEER: usize = 1;
pub const MAX_ACTIVE_HOST: usize = 4;
pub const MAX_PENDING_TICKETS: usize = 12;
pub const TOTAL_DEADLINE: Duration = Duration::from_secs(60);
pub const FAILURE_COOLDOWN: Duration = Duration::from_millis(1200);
pub const MAX_OUTSTANDING_PULLS: usize = 16;
pub const MAX_PULL_EXPIRY: Duration = Duration::from_secs(60);
/// Hard cap on remembered cooldowns so the map stays bounded even when many
/// distinct configured peers fail inside one 1.2 s window.
pub const MAX_COOLDOWN_ENTRIES: usize = 64;
/// An outstanding Pull stops covering a NEW ticket this long before it expires. Its expiry starts
/// at the physical dispatch (a tick or more after the sweep admitted it) while the next sweep fires
/// one interval after the previous sweep, a few milliseconds EARLIER: without this slack the sweep
/// coalesced into its own previous Pull and the Pull cadence silently became two intervals, which
/// is the whole lease. The cap and the expiry itself are unchanged.
pub const PULL_REISSUE_SLACK: Duration = Duration::from_secs(1);

/// The three ticket kinds that share the 12-ticket pending budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CourierKind {
    /// Signed Push owed to a peer whose authenticated Pull was admitted.
    ReversePush,
    /// Boot / confirmation-interval Pull.
    ScheduledPull,
    /// Pull triggered by an authenticated peer reporting a newer manifest.
    AheadDiscovery,
}

impl CourierKind {
    pub fn is_pull(self) -> bool {
        !matches!(self, CourierKind::ReversePush)
    }

    /// Typed manifest purpose this kind puts on the wire. The composition
    /// hands it (with the acquired `CourierSlot`) to the slot-bound courier
    /// route so the transport never infers purpose from a frame string.
    pub fn manifest_purpose(self) -> ManifestPurpose {
        match self {
            CourierKind::ReversePush => ManifestPurpose::Push,
            CourierKind::ScheduledPull | CourierKind::AheadDiscovery => ManifestPurpose::Pull,
        }
    }

    /// Stable purpose token for the transport route (audit/dial evidence).
    pub fn purpose(self) -> &'static str {
        match self {
            CourierKind::ReversePush => "reverse-push",
            CourierKind::ScheduledPull => "scheduled-pull",
            CourierKind::AheadDiscovery => "ahead-discovery",
        }
    }
}

/// Opaque route generation supplied by the parent gate. A ticket admitted
/// under one generation cannot dial once the gate reports another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RouteGeneration(pub u64);

/// Why the parent-owned gate refuses to let a peer be dialed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateRefusal {
    /// No signed manifest member for the peer.
    NotSigned,
    /// No configured route / pin for the peer.
    NotConfigured,
    /// The configured route has a zero nonce.
    ZeroRoute,
    /// The current phase does not permit this kind (e.g. ReversePush in RepairOnly).
    PhaseForbidden,
}

/// Parent-owned seam: must succeed only for a peer that is signed in the
/// manifest, configured, and has a nonzero route, and return that route's
/// current generation. Called at admission and again immediately before
/// dispatch.
///
/// `kind` lets the parent authorize precisely per phase (RepairOnly allows an
/// outbound Pull but not `ReversePush`). The returned generation is opaque:
/// the parent folds phase, tuple and route into it, and any change between
/// admission and dispatch makes the ticket stale.
pub trait CourierGate {
    fn route_generation(
        &self,
        peer: &HostId,
        kind: CourierKind,
    ) -> Result<RouteGeneration, GateRefusal>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BusyReason {
    PendingFull,
    PullsFull,
}

/// Typed refusal returned to the caller *before* any ACK.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CourierAdmitError {
    /// Reserve or coalesce failed; map to the typed Busy response.
    Busy(BusyReason),
    Refused(GateRefusal),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// A new pending slot was reserved, or a stale/expired pending ticket for
    /// the same peer was replaced in place with a fresh deadline.
    Reserved,
    /// An unexpired same-generation ticket or live outstanding Pull already
    /// covers this one.
    Coalesced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropReason {
    /// Older than the 60 s total deadline before it could start.
    Expired,
    /// Gate refused at dispatch time.
    Refused(GateRefusal),
    /// Route generation changed since admission.
    Stale,
    /// A live outstanding Pull already covers this peer and generation.
    Superseded,
    /// 16 outstanding Pulls already reserved or in flight.
    PullsSaturated,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DroppedTicket {
    pub peer: HostId,
    pub kind: CourierKind,
    pub reason: DropReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobOutcome {
    Delivered,
    Failed,
    TimedOut,
    /// Never dispatched (refused at the awaited start, or the job was
    /// dropped unfinished): frees the slot and outstanding Pull without a
    /// cooldown.
    Cancelled,
}

/// One authorized dispatch. Holding it means a slot is active for `peer`.
/// Pass it back to [`RotationCourier::finish`]; dropping it unfinished (a
/// cancelled task, a dropped [`StartReport`]) releases the slot exactly once
/// as [`JobOutcome::Cancelled`], so no peer or host slot can leak.
pub struct CourierJob {
    id: u64,
    peer: HostId,
    kind: CourierKind,
    generation: RouteGeneration,
    deadline: Instant,
    shared: Arc<Mutex<Inner>>,
    settled: bool,
}

impl std::fmt::Debug for CourierJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CourierJob")
            .field("id", &self.id)
            .field("peer", &self.peer)
            .field("kind", &self.kind)
            .field("generation", &self.generation)
            .field("deadline", &self.deadline)
            .finish()
    }
}

impl PartialEq for CourierJob {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && Arc::ptr_eq(&self.shared, &other.shared)
    }
}

impl Eq for CourierJob {}

impl CourierJob {
    pub fn peer(&self) -> &HostId {
        &self.peer
    }
    pub fn kind(&self) -> CourierKind {
        self.kind
    }
    /// Typed purpose for the slot-bound courier route.
    pub fn purpose(&self) -> ManifestPurpose {
        self.kind.manifest_purpose()
    }
    pub fn generation(&self) -> RouteGeneration {
        self.generation
    }
    /// Absolute end of the 60 s queue+I/O budget (admission + 60 s).
    pub fn deadline(&self) -> Instant {
        self.deadline
    }
}

impl Drop for CourierJob {
    fn drop(&mut self) {
        if !self.settled {
            self.settled = true;
            let mut inner = lock(&self.shared);
            settle(&mut inner, self, JobOutcome::Cancelled, None);
        }
    }
}

/// Result event returned by [`RotationCourier::finish`] for the parent's
/// health/audit hooks. Expiries are absolute and carry no scheduling duty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobEvent {
    pub peer: HostId,
    pub kind: CourierKind,
    pub generation: RouteGeneration,
    pub outcome: JobOutcome,
    /// Set on failure/timeout: the peer may be started again at this instant.
    pub cooldown_until: Option<Instant>,
    /// Set for a delivered Pull: when its outstanding slot expires.
    pub outstanding_expires_at: Option<Instant>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct StartReport {
    pub jobs: Vec<CourierJob>,
    pub dropped: Vec<DroppedTicket>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct SweepReport {
    pub reserved: usize,
    pub coalesced: usize,
    pub refused: usize,
    /// The sweep stopped early because a bound was hit; the next sweep resumes
    /// at the first unserved peer.
    pub busy: Option<BusyReason>,
}

fn record_drop(report: &mut StartReport, ticket: &Ticket, reason: DropReason) {
    report.dropped.push(DroppedTicket {
        peer: ticket.peer.clone(),
        kind: ticket.kind,
        reason,
    });
}

struct Ticket {
    id: u64,
    peer: HostId,
    kind: CourierKind,
    generation: RouteGeneration,
    admitted_at: Instant,
}

impl Ticket {
    fn deadline(&self) -> Instant {
        self.admitted_at + TOTAL_DEADLINE
    }
}

/// One outstanding Pull per peer. Reserved at selection (`expires_at` unset,
/// bounded by the owning active job's lifetime) and given its expiry only at
/// the actual awaited dispatch start.
struct Outstanding {
    job_id: u64,
    generation: RouteGeneration,
    expires_at: Option<Instant>,
}

impl Outstanding {
    fn live(&self, now: Instant) -> bool {
        self.expires_at.map_or(true, |at| at > now)
    }
}

struct ActiveJob {
    id: u64,
    peer: HostId,
}

struct Inner {
    pull_expiry: Duration,
    pending: VecDeque<Ticket>,
    active: Vec<ActiveJob>,
    cooldown: HashMap<HostId, Instant>,
    outstanding: HashMap<HostId, Outstanding>,
    cursor: usize,
    next_job: u64,
    next_ticket: u64,
}

impl Inner {
    fn prune(&mut self, now: Instant) {
        self.cooldown.retain(|_, until| *until > now);
        self.outstanding.retain(|_, o| o.live(now));
    }

    fn live_outstanding(&self, peer: &HostId, now: Instant) -> Option<&Outstanding> {
        self.outstanding.get(peer).filter(|o| o.live(now))
    }

    /// The outstanding Pull that still covers a NEW ticket for `peer` at `now`
    /// ([`PULL_REISSUE_SLACK`] before it expires it no longer does).
    fn covering_outstanding(&self, peer: &HostId, now: Instant) -> Option<&Outstanding> {
        self.live_outstanding(peer, now + PULL_REISSUE_SLACK)
    }
}

fn lock(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    // Plain bounded data: a panic elsewhere cannot leave it unsafe.
    inner.lock().unwrap_or_else(|e| e.into_inner())
}

/// Release `job`'s slot. `now` is `None` only from `Drop`, which is always a
/// `Cancelled` settle and so needs no clock.
fn settle(
    inner: &mut Inner,
    job: &CourierJob,
    outcome: JobOutcome,
    now: Option<Instant>,
) -> JobEvent {
    inner.active.retain(|a| a.id != job.id);
    let mut event = JobEvent {
        peer: job.peer.clone(),
        kind: job.kind,
        generation: job.generation,
        outcome,
        cooldown_until: None,
        outstanding_expires_at: None,
    };
    let owns = inner
        .outstanding
        .get(&job.peer)
        .is_some_and(|o| o.job_id == job.id);
    if outcome == JobOutcome::Delivered {
        if let (true, Some(now)) = (owns, now) {
            let pull_expiry = inner.pull_expiry;
            if let Some(o) = inner.outstanding.get_mut(&job.peer) {
                let at = *o.expires_at.get_or_insert(now + pull_expiry);
                event.outstanding_expires_at = Some(at);
            }
        }
        return event;
    }
    if owns {
        inner.outstanding.remove(&job.peer);
    }
    if let Some(now) = now {
        inner.prune(now);
        if matches!(outcome, JobOutcome::Failed | JobOutcome::TimedOut) {
            // Never evicts a live cooldown: `start_ready` stops dispatching
            // while active jobs + live cooldowns reach the cap, so every
            // failure here has room.
            let until = now + FAILURE_COOLDOWN;
            event.cooldown_until = Some(until);
            inner.cooldown.insert(job.peer.clone(), until);
        }
    }
    event
}

/// Bounded courier schedule. All storage is capped by the constants above.
pub struct RotationCourier {
    inner: Arc<Mutex<Inner>>,
}

impl RotationCourier {
    /// `confirmation_interval` is the state's confirmation interval `I`;
    /// outstanding Pulls expire at `min(I, 60 s)` after dispatch.
    pub fn new(confirmation_interval: Duration) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                pull_expiry: confirmation_interval.min(MAX_PULL_EXPIRY),
                pending: VecDeque::new(),
                active: Vec::new(),
                cooldown: HashMap::new(),
                outstanding: HashMap::new(),
                cursor: 0,
                next_job: 0,
                next_ticket: 0,
            })),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        lock(&self.inner)
    }

    /// The confirmation interval can change after each apply; applies to Pulls
    /// dispatched from now on (already outstanding ones keep their expiry).
    pub fn set_confirmation_interval(&self, confirmation_interval: Duration) {
        self.lock().pull_expiry = confirmation_interval.min(MAX_PULL_EXPIRY);
    }

    /// Read-only eligibility check for the first physical connect poll and
    /// any retries; unlike dispatch this does not extend outstanding expiry.
    pub fn check_dispatch(
        job: &CourierJob,
        gate: &dyn CourierGate,
        now: Instant,
    ) -> Result<(), DropReason> {
        if now >= job.deadline {
            return Err(DropReason::Expired);
        }
        match gate.route_generation(&job.peer, job.kind) {
            Err(refusal) => Err(DropReason::Refused(refusal)),
            Ok(current) if current != job.generation => Err(DropReason::Stale),
            Ok(_) => Ok(()),
        }
    }

    /// Re-check the gate at the actual awaited start, immediately before the
    /// job's I/O. On refusal, a changed generation or an expired deadline the
    /// slot is released (no cooldown) and the job must not be dialed. On
    /// success a Pull's outstanding expiry starts now. The gate is called with
    /// no courier lock held.
    pub fn authorize_dispatch(
        &self,
        job: CourierJob,
        gate: &dyn CourierGate,
        now: Instant,
    ) -> Result<CourierJob, DropReason> {
        match Self::check_dispatch(&job, gate, now) {
            Ok(()) => {
                let mut inner = self.lock();
                let expires = now + inner.pull_expiry;
                if let Some(o) = inner.outstanding.get_mut(&job.peer) {
                    if o.job_id == job.id {
                        o.expires_at = Some(expires);
                    }
                }
                drop(inner);
                Ok(job)
            }
            Err(reason) => {
                self.finish(job, JobOutcome::Cancelled, now);
                Err(reason)
            }
        }
    }

    /// Reserve or coalesce a ticket. Call this *before* ACKing an inbound
    /// Pull (reverse Push) and from the sweeps. `Err(Busy)` is the typed Busy.
    ///
    /// Pull kinds for one peer coalesce with each other (one Pull per peer and
    /// generation); `ReversePush` coalesces only with its own kind. Only an
    /// unexpired same-generation ticket coalesces: a stale-generation or
    /// expired pending ticket is replaced in place (no extra pending slot)
    /// with a fresh 60 s deadline. The gate is called with no lock held.
    pub fn admit(
        &self,
        peer: &HostId,
        kind: CourierKind,
        gate: &dyn CourierGate,
        now: Instant,
    ) -> Result<Admission, CourierAdmitError> {
        let generation = gate
            .route_generation(peer, kind)
            .map_err(CourierAdmitError::Refused)?;
        let mut guard = self.lock();
        let inner = &mut *guard;
        inner.prune(now);

        let new_id = inner.next_ticket;
        if let Some(ticket) = inner
            .pending
            .iter_mut()
            .find(|t| t.peer == *peer && t.kind.is_pull() == kind.is_pull())
        {
            if ticket.generation == generation && now < ticket.deadline() {
                return Ok(Admission::Coalesced);
            }
            *ticket = Ticket {
                id: new_id,
                peer: peer.clone(),
                kind,
                generation,
                admitted_at: now,
            };
            inner.next_ticket += 1;
            return Ok(Admission::Reserved);
        }
        if kind.is_pull() {
            if let Some(o) = inner.covering_outstanding(peer, now) {
                if o.generation == generation {
                    return Ok(Admission::Coalesced);
                }
            }
        }
        if inner.pending.len() >= MAX_PENDING_TICKETS {
            return Err(CourierAdmitError::Busy(BusyReason::PendingFull));
        }
        if kind.is_pull()
            && inner.outstanding.len() >= MAX_OUTSTANDING_PULLS
            && !inner.outstanding.contains_key(peer)
        {
            return Err(CourierAdmitError::Busy(BusyReason::PullsFull));
        }
        inner.next_ticket += 1;
        inner.pending.push_back(Ticket {
            id: new_id,
            peer: peer.clone(),
            kind,
            generation,
            admitted_at: now,
        });
        Ok(Admission::Reserved)
    }

    /// Existing-sweep entry: admit `kind` tickets over the configured peers
    /// starting at a rotating cursor, so no per-route queue entry is needed.
    /// Stops at the first Busy and resumes there next sweep; a refused peer
    /// is skipped and never ends the sweep.
    pub fn sweep(
        &self,
        peers: &[HostId],
        kind: CourierKind,
        gate: &dyn CourierGate,
        now: Instant,
    ) -> SweepReport {
        let mut report = SweepReport::default();
        let n = peers.len();
        if n == 0 {
            return report;
        }
        let start = self.lock().cursor % n;
        let mut processed = 0;
        for i in 0..n {
            let idx = (start + i) % n;
            match self.admit(&peers[idx], kind, gate, now) {
                Ok(Admission::Reserved) => report.reserved += 1,
                Ok(Admission::Coalesced) => report.coalesced += 1,
                Err(CourierAdmitError::Refused(_)) => report.refused += 1,
                Err(CourierAdmitError::Busy(reason)) => {
                    report.busy = Some(reason);
                    break;
                }
            }
            processed += 1;
        }
        self.lock().cursor = (start + processed) % n;
        report
    }

    /// Start every ticket that may run now. Tickets whose peer is active or in
    /// cooldown, or that exceed the host limit, stay pending (and expire at
    /// 60 s); expired, refused, stale and superseded tickets are dropped and
    /// reported without producing a job. A Pull reserves its outstanding slot
    /// here (capacity), but its expiry starts only at
    /// [`Self::authorize_dispatch`]. While active jobs plus live cooldowns
    /// would exceed [`MAX_COOLDOWN_ENTRIES`], tickets are held so failure
    /// tracking stays bounded without evicting a live cooldown.
    ///
    /// The gate is queried with no courier lock held (it may take the
    /// manifest-apply lock); a ticket replaced meanwhile is left for the next
    /// call.
    pub fn start_ready(&self, gate: &dyn CourierGate, now: Instant) -> StartReport {
        let snapshot: Vec<(u64, HostId, CourierKind, RouteGeneration)> = {
            let mut inner = self.lock();
            inner.prune(now);
            inner
                .pending
                .iter()
                .map(|t| (t.id, t.peer.clone(), t.kind, t.generation))
                .collect()
        };
        let verdicts: Vec<(u64, RouteGeneration, Result<RouteGeneration, GateRefusal>)> = snapshot
            .into_iter()
            .map(|(id, peer, kind, generation)| {
                (id, generation, gate.route_generation(&peer, kind))
            })
            .collect();

        let mut report = StartReport::default();
        let mut guard = self.lock();
        let inner = &mut *guard;
        inner.prune(now);
        let tickets: Vec<Ticket> = inner.pending.drain(..).collect();
        for ticket in tickets {
            if now >= ticket.deadline() {
                record_drop(&mut report, &ticket, DropReason::Expired);
                continue;
            }
            let blocked = inner.active.len() >= MAX_ACTIVE_HOST
                || inner.active.len() + inner.cooldown.len() >= MAX_COOLDOWN_ENTRIES
                || inner.active.iter().any(|a| a.peer == ticket.peer)
                || inner.cooldown.contains_key(&ticket.peer);
            let verdict = verdicts
                .iter()
                .find(|(id, generation, _)| *id == ticket.id && *generation == ticket.generation)
                .map(|(_, _, verdict)| *verdict);
            let Some(verdict) = verdict.filter(|_| !blocked) else {
                inner.pending.push_back(ticket);
                continue;
            };
            match verdict {
                Err(refusal) => {
                    record_drop(&mut report, &ticket, DropReason::Refused(refusal));
                    continue;
                }
                Ok(current) if current != ticket.generation => {
                    record_drop(&mut report, &ticket, DropReason::Stale);
                    continue;
                }
                Ok(_) => {}
            }
            let id = inner.next_job;
            if ticket.kind.is_pull() {
                if inner
                    .covering_outstanding(&ticket.peer, now)
                    .is_some_and(|o| o.generation == ticket.generation)
                {
                    record_drop(&mut report, &ticket, DropReason::Superseded);
                    continue;
                }
                if inner.outstanding.len() >= MAX_OUTSTANDING_PULLS
                    && !inner.outstanding.contains_key(&ticket.peer)
                {
                    record_drop(&mut report, &ticket, DropReason::PullsSaturated);
                    continue;
                }
                inner.outstanding.insert(
                    ticket.peer.clone(),
                    Outstanding {
                        job_id: id,
                        generation: ticket.generation,
                        expires_at: None,
                    },
                );
            }
            inner.next_job += 1;
            inner.active.push(ActiveJob {
                id,
                peer: ticket.peer.clone(),
            });
            let deadline = ticket.deadline();
            report.jobs.push(CourierJob {
                id,
                peer: ticket.peer,
                kind: ticket.kind,
                generation: ticket.generation,
                deadline,
                shared: Arc::clone(&self.inner),
                settled: false,
            });
        }
        drop(guard);
        report
    }

    /// Release the job's slot. A failure or timeout starts that peer's
    /// cooldown and frees its outstanding Pull (nothing was delivered); it is
    /// never re-queued and never touches other peers.
    pub fn finish(&self, mut job: CourierJob, outcome: JobOutcome, now: Instant) -> JobEvent {
        job.settled = true;
        let mut inner = lock(&job.shared);
        settle(&mut inner, &job, outcome, Some(now))
    }

    pub fn pending_len(&self) -> usize {
        self.lock().pending.len()
    }

    pub fn active_len(&self) -> usize {
        self.lock().active.len()
    }

    /// Live cooldown entries (test/diagnostic oracle; bounded by
    /// [`MAX_COOLDOWN_ENTRIES`]).
    pub fn cooldown_len(&self, now: Instant) -> usize {
        self.lock()
            .cooldown
            .values()
            .filter(|until| **until > now)
            .count()
    }

    /// Reserved plus live outstanding Pulls.
    pub fn outstanding_pulls(&self, now: Instant) -> usize {
        self.lock()
            .outstanding
            .values()
            .filter(|o| o.live(now))
            .count()
    }
}
