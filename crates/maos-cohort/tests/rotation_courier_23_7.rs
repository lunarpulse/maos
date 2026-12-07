//! Story 23.7 (R3, C5/C6) — deterministic courier schedule witnesses.
//! No sockets, no timers: every instant is injected.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use maos_cohort::rotation_courier::{
    Admission, BusyReason, CourierAdmitError, CourierGate, CourierKind, DropReason, GateRefusal,
    JobOutcome, RotationCourier, RouteGeneration, FAILURE_COOLDOWN, MAX_ACTIVE_HOST,
    MAX_COOLDOWN_ENTRIES, MAX_OUTSTANDING_PULLS, MAX_PENDING_TICKETS, TOTAL_DEADLINE,
};
use maos_spirit_abi::identity::HostId;

#[derive(Default)]
struct Gate(
    Mutex<HashMap<String, Result<u64, GateRefusal>>>,
    Mutex<bool>,
);

impl Gate {
    fn set(&self, peer: &str, value: Result<u64, GateRefusal>) {
        self.0.lock().unwrap().insert(peer.into(), value);
    }
}

impl CourierGate for Gate {
    fn route_generation(
        &self,
        peer: &HostId,
        kind: CourierKind,
    ) -> Result<RouteGeneration, GateRefusal> {
        if kind == CourierKind::ReversePush && *self.1.lock().unwrap() {
            return Err(GateRefusal::PhaseForbidden);
        }
        match self.0.lock().unwrap().get(peer.as_str()) {
            Some(Ok(g)) => Ok(RouteGeneration(*g)),
            Some(Err(r)) => Err(*r),
            None => Err(GateRefusal::NotConfigured),
        }
    }
}

fn host(n: usize) -> HostId {
    HostId(format!("host-{n}"))
}

fn gate_with(n: usize) -> Gate {
    let gate = Gate::default();
    for i in 0..n {
        gate.set(host(i).as_str(), Ok(1));
    }
    gate
}

const I: Duration = Duration::from_secs(15);

#[test]
fn reverse_refusal_fails_only_that_peer_and_others_progress() {
    let t0 = Instant::now();
    let gate = gate_with(3);
    let courier = RotationCourier::new(I);
    for i in 0..3 {
        courier
            .admit(&host(i), CourierKind::ReversePush, &gate, t0)
            .unwrap();
    }
    let report = courier.start_ready(&gate, t0);
    assert_eq!(report.jobs.len(), 3);
    let mut jobs = report.jobs;
    // host-0's reverse Push is refused (e.g. receiver nonce consent).
    let refused = jobs.remove(0);
    assert_eq!(refused.peer(), &host(0));
    courier.finish(refused, JobOutcome::Failed, t0);
    for job in jobs {
        courier.finish(job, JobOutcome::Delivered, t0);
    }
    assert_eq!(courier.active_len(), 0);

    // The failed peer is cooling down; a new Pull ticket is held, not dialed.
    courier
        .admit(&host(0), CourierKind::ScheduledPull, &gate, t0)
        .unwrap();
    courier
        .admit(&host(1), CourierKind::ReversePush, &gate, t0)
        .unwrap();
    let during = courier.start_ready(&gate, t0 + FAILURE_COOLDOWN - Duration::from_millis(1));
    assert_eq!(during.jobs.len(), 1);
    assert_eq!(during.jobs[0].peer(), &host(1));
    assert_eq!(courier.pending_len(), 1, "cooling peer's ticket is held");

    // Consent happened; the next existing trigger run after cooldown dials it.
    let after = courier.start_ready(&gate, t0 + FAILURE_COOLDOWN);
    assert_eq!(after.jobs.len(), 1);
    assert_eq!(after.jobs[0].peer(), &host(0));
    assert_eq!(after.jobs[0].kind(), CourierKind::ScheduledPull);
}

#[test]
fn failed_job_is_never_requeued() {
    let t0 = Instant::now();
    let gate = gate_with(1);
    let courier = RotationCourier::new(I);
    courier
        .admit(&host(0), CourierKind::ReversePush, &gate, t0)
        .unwrap();
    let job = courier.start_ready(&gate, t0).jobs.remove(0);
    courier.finish(job, JobOutcome::TimedOut, t0);
    assert_eq!(courier.pending_len(), 0);
    assert!(courier
        .start_ready(&gate, t0 + Duration::from_secs(5))
        .jobs
        .is_empty());
}

#[test]
fn host_active_limit_is_four_and_one_per_peer() {
    let t0 = Instant::now();
    let gate = gate_with(6);
    let courier = RotationCourier::new(I);
    for i in 0..6 {
        courier
            .admit(&host(i), CourierKind::ReversePush, &gate, t0)
            .unwrap();
    }
    let first = courier.start_ready(&gate, t0);
    assert_eq!(first.jobs.len(), MAX_ACTIVE_HOST);
    assert_eq!(courier.pending_len(), 2);

    // Same-peer ticket (other kind) waits while that peer has a job active.
    courier
        .admit(&host(0), CourierKind::ScheduledPull, &gate, t0)
        .unwrap();
    assert!(courier.start_ready(&gate, t0).jobs.is_empty());

    let mut jobs = first.jobs;
    courier.finish(jobs.remove(0), JobOutcome::Delivered, t0);
    let next = courier.start_ready(&gate, t0);
    assert_eq!(next.jobs.len(), 1, "one freed slot, one new job");
}

// Fails if the one-active-job-per-peer rule is lost: with ONE other job active the host cap does
// not bind, so only the per-peer term can hold the second ticket for the same peer back.
#[test]
fn a_second_ticket_for_a_peer_with_an_active_job_waits_when_the_host_has_room() {
    let t0 = Instant::now();
    let gate = gate_with(2);
    let courier = RotationCourier::new(I);
    courier
        .admit(&host(0), CourierKind::ReversePush, &gate, t0)
        .unwrap();
    let first = courier.start_ready(&gate, t0);
    assert_eq!(first.jobs.len(), 1);
    courier
        .admit(&host(0), CourierKind::ScheduledPull, &gate, t0)
        .unwrap();
    courier
        .admit(&host(1), CourierKind::ScheduledPull, &gate, t0)
        .unwrap();
    let next = courier.start_ready(&gate, t0);
    assert_eq!(next.jobs.len(), 1, "only the OTHER peer starts");
    assert_eq!(next.jobs[0].peer(), &host(1));
    assert_eq!(courier.pending_len(), 1, "the same-peer ticket still waits");
}

#[test]
fn pending_saturation_returns_typed_busy_and_coalesces_before_ack() {
    let t0 = Instant::now();
    let gate = gate_with(MAX_PENDING_TICKETS + 2);
    let courier = RotationCourier::new(I);
    for i in 0..MAX_PENDING_TICKETS {
        assert_eq!(
            courier.admit(&host(i), CourierKind::ReversePush, &gate, t0),
            Ok(Admission::Reserved)
        );
    }
    // Same peer and kind coalesces without consuming a slot.
    assert_eq!(
        courier.admit(&host(0), CourierKind::ReversePush, &gate, t0),
        Ok(Admission::Coalesced)
    );
    assert_eq!(courier.pending_len(), MAX_PENDING_TICKETS);
    assert_eq!(
        courier.admit(
            &host(MAX_PENDING_TICKETS),
            CourierKind::ReversePush,
            &gate,
            t0
        ),
        Err(CourierAdmitError::Busy(BusyReason::PendingFull))
    );
    assert_eq!(
        courier.admit(
            &host(MAX_PENDING_TICKETS + 1),
            CourierKind::ScheduledPull,
            &gate,
            t0
        ),
        Err(CourierAdmitError::Busy(BusyReason::PendingFull))
    );
    assert_eq!(courier.pending_len(), MAX_PENDING_TICKETS);
}

#[test]
fn pull_kinds_coalesce_per_peer_and_live_outstanding_covers_new_ticket() {
    let t0 = Instant::now();
    let gate = gate_with(1);
    let courier = RotationCourier::new(I);
    assert_eq!(
        courier.admit(&host(0), CourierKind::ScheduledPull, &gate, t0),
        Ok(Admission::Reserved)
    );
    assert_eq!(
        courier.admit(&host(0), CourierKind::AheadDiscovery, &gate, t0),
        Ok(Admission::Coalesced)
    );
    let job = courier.start_ready(&gate, t0).jobs.remove(0);
    courier.finish(job, JobOutcome::Delivered, t0);
    // Outstanding Pull (no correlation token) covers the peer until expiry.
    assert_eq!(
        courier.admit(&host(0), CourierKind::ScheduledPull, &gate, t0 + I / 2),
        Ok(Admission::Coalesced)
    );
    assert_eq!(courier.pending_len(), 0);
    assert_eq!(
        courier.admit(&host(0), CourierKind::ScheduledPull, &gate, t0 + I),
        Ok(Admission::Reserved)
    );
}

#[test]
fn outstanding_pull_cap_is_sixteen_and_expiry_is_min_of_interval_and_sixty() {
    let t0 = Instant::now();
    let n = MAX_OUTSTANDING_PULLS + 1;
    let gate = gate_with(n);
    // Interval above 60 s is clamped to 60 s.
    let courier = RotationCourier::new(Duration::from_secs(1800));
    // The 12-ticket pending budget is separate: admit, start and finish one
    // at a time so all 16 Pulls become outstanding.
    for i in 0..MAX_OUTSTANDING_PULLS {
        courier
            .admit(&host(i), CourierKind::ScheduledPull, &gate, t0)
            .unwrap();
        for job in courier.start_ready(&gate, t0).jobs {
            courier.finish(job, JobOutcome::Delivered, t0);
        }
    }
    assert_eq!(courier.outstanding_pulls(t0), MAX_OUTSTANDING_PULLS);
    assert_eq!(
        courier.admit(
            &host(MAX_OUTSTANDING_PULLS),
            CourierKind::ScheduledPull,
            &gate,
            t0
        ),
        Err(CourierAdmitError::Busy(BusyReason::PullsFull))
    );
    // Reverse Push is not an outstanding Pull and is unaffected.
    assert_eq!(
        courier.admit(
            &host(MAX_OUTSTANDING_PULLS),
            CourierKind::ReversePush,
            &gate,
            t0
        ),
        Ok(Admission::Reserved)
    );
    let just_before = t0 + Duration::from_secs(60) - Duration::from_millis(1);
    assert_eq!(
        courier.outstanding_pulls(just_before),
        MAX_OUTSTANDING_PULLS
    );
    let at = t0 + Duration::from_secs(60);
    assert_eq!(courier.outstanding_pulls(at), 0);
    assert_eq!(
        courier.admit(
            &host(MAX_OUTSTANDING_PULLS),
            CourierKind::ScheduledPull,
            &gate,
            at
        ),
        Ok(Admission::Reserved)
    );
}

#[test]
fn outstanding_expiry_uses_confirmation_interval_when_shorter() {
    let t0 = Instant::now();
    let gate = gate_with(1);
    let courier = RotationCourier::new(Duration::from_secs(15));
    courier
        .admit(&host(0), CourierKind::ScheduledPull, &gate, t0)
        .unwrap();
    let job = courier.start_ready(&gate, t0).jobs.remove(0);
    courier.finish(job, JobOutcome::Delivered, t0);
    assert_eq!(courier.outstanding_pulls(t0 + Duration::from_secs(14)), 1);
    assert_eq!(courier.outstanding_pulls(t0 + Duration::from_secs(15)), 0);
}

#[test]
fn failed_pull_releases_its_outstanding_slot() {
    let t0 = Instant::now();
    let gate = gate_with(1);
    let courier = RotationCourier::new(I);
    courier
        .admit(&host(0), CourierKind::ScheduledPull, &gate, t0)
        .unwrap();
    let job = courier.start_ready(&gate, t0).jobs.remove(0);
    assert_eq!(courier.outstanding_pulls(t0), 1);
    courier.finish(job, JobOutcome::Failed, t0);
    assert_eq!(courier.outstanding_pulls(t0), 0);
}

#[test]
fn ticket_expires_after_total_deadline_without_dialing() {
    let t0 = Instant::now();
    // Direct expiry: ticket held by the host limit past its deadline.
    let gate = gate_with(5);
    let courier = RotationCourier::new(I);
    for i in 0..5 {
        courier
            .admit(&host(i), CourierKind::ReversePush, &gate, t0)
            .unwrap();
    }
    let first = courier.start_ready(&gate, t0);
    assert_eq!(first.jobs.len(), 4);
    let late = courier.start_ready(&gate, t0 + TOTAL_DEADLINE);
    assert!(late.jobs.is_empty());
    assert_eq!(
        late.dropped.iter().map(|d| d.reason).collect::<Vec<_>>(),
        vec![DropReason::Expired]
    );
    assert_eq!(courier.pending_len(), 0);
    assert_eq!(first.jobs[0].deadline(), t0 + TOTAL_DEADLINE);
}

#[test]
fn stale_generation_and_gate_refusal_drop_without_dispatch() {
    let t0 = Instant::now();
    let gate = gate_with(3);
    let courier = RotationCourier::new(I);
    for i in 0..3 {
        courier
            .admit(&host(i), CourierKind::ReversePush, &gate, t0)
            .unwrap();
    }
    gate.set(host(0).as_str(), Ok(2)); // route generation moved
    gate.set(host(1).as_str(), Err(GateRefusal::ZeroRoute)); // nonce zeroed
    let report = courier.start_ready(&gate, t0);
    assert_eq!(report.jobs.len(), 1);
    assert_eq!(report.jobs[0].peer(), &host(2));
    let mut reasons: Vec<_> = report
        .dropped
        .iter()
        .map(|d| (d.peer.clone(), d.reason))
        .collect();
    reasons.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
    assert_eq!(
        reasons,
        vec![
            (host(0), DropReason::Stale),
            (host(1), DropReason::Refused(GateRefusal::ZeroRoute)),
        ]
    );
    assert_eq!(courier.pending_len(), 0);
    assert_eq!(report.jobs[0].generation(), RouteGeneration(1));
}

#[test]
fn admission_refuses_unsigned_or_unconfigured_peer_before_ack() {
    let t0 = Instant::now();
    let gate = gate_with(1);
    gate.set("unsigned", Err(GateRefusal::NotSigned));
    let courier = RotationCourier::new(I);
    assert_eq!(
        courier.admit(
            &HostId("unsigned".into()),
            CourierKind::ReversePush,
            &gate,
            t0
        ),
        Err(CourierAdmitError::Refused(GateRefusal::NotSigned))
    );
    assert_eq!(
        courier.admit(
            &HostId("unknown".into()),
            CourierKind::ScheduledPull,
            &gate,
            t0
        ),
        Err(CourierAdmitError::Refused(GateRefusal::NotConfigured))
    );
    assert_eq!(courier.pending_len(), 0);
}

#[test]
fn sweep_rotates_cursor_and_resumes_at_first_unserved_peer() {
    let t0 = Instant::now();
    let n = MAX_PENDING_TICKETS + 3;
    let gate = gate_with(n);
    let peers: Vec<HostId> = (0..n).map(host).collect();
    let courier = RotationCourier::new(I);
    let first = courier.sweep(&peers, CourierKind::ScheduledPull, &gate, t0);
    assert_eq!(first.reserved, MAX_PENDING_TICKETS);
    assert_eq!(first.busy, Some(BusyReason::PendingFull));

    // Drain the queue; the next sweep must start at host-12, not host-0.
    let mut served = Vec::new();
    while courier.pending_len() > 0 {
        let jobs = courier.start_ready(&gate, t0).jobs;
        for job in jobs {
            served.push(job.peer().clone());
            courier.finish(job, JobOutcome::Delivered, t0);
        }
    }
    assert_eq!(served.len(), MAX_PENDING_TICKETS);
    let second = courier.sweep(&peers, CourierKind::ScheduledPull, &gate, t0);
    // host-0..11 still have live outstanding Pulls; the three unserved peers
    // were admitted first, the rest coalesce.
    assert_eq!(second.reserved, 3);
    assert_eq!(second.coalesced, MAX_PENDING_TICKETS);
    assert_eq!(second.busy, None);
    let jobs = courier.start_ready(&gate, t0).jobs;
    let names: Vec<_> = jobs.iter().map(|j| j.peer().clone()).collect();
    assert_eq!(names, vec![host(12), host(13), host(14)]);
}

#[test]
fn sweep_skips_refused_peer_and_keeps_going() {
    let t0 = Instant::now();
    let gate = gate_with(3);
    gate.set(host(1).as_str(), Err(GateRefusal::ZeroRoute));
    let peers: Vec<HostId> = (0..3).map(host).collect();
    let courier = RotationCourier::new(I);
    let report = courier.sweep(&peers, CourierKind::ScheduledPull, &gate, t0);
    assert_eq!((report.reserved, report.refused, report.busy), (2, 1, None));
}

#[test]
fn cooldown_storage_is_bounded_without_evicting_live_entries() {
    let t0 = Instant::now();
    let n = MAX_COOLDOWN_ENTRIES + 10;
    let gate = gate_with(n);
    let courier = RotationCourier::new(I);
    for i in 0..MAX_COOLDOWN_ENTRIES {
        let now = t0 + Duration::from_micros(i as u64);
        courier
            .admit(&host(i), CourierKind::ReversePush, &gate, now)
            .unwrap();
        let jobs = courier.start_ready(&gate, now).jobs;
        assert_eq!(jobs.len(), 1, "peer {i} must start while tracking has room");
        for job in jobs {
            courier.finish(job, JobOutcome::Failed, now);
        }
    }
    let now = t0 + Duration::from_micros(MAX_COOLDOWN_ENTRIES as u64);
    assert_eq!(courier.cooldown_len(now), MAX_COOLDOWN_ENTRIES);
    // Tracking is full: a new peer is held before dispatch, nothing is evicted.
    courier
        .admit(
            &host(MAX_COOLDOWN_ENTRIES),
            CourierKind::ReversePush,
            &gate,
            now,
        )
        .unwrap();
    assert!(courier.start_ready(&gate, now).jobs.is_empty());
    assert_eq!(courier.pending_len(), 1);
    assert_eq!(courier.cooldown_len(now), MAX_COOLDOWN_ENTRIES);
    // The earliest failing peer is still cooling down (not evicted).
    courier
        .admit(&host(0), CourierKind::ReversePush, &gate, now)
        .unwrap();
    assert!(courier.start_ready(&gate, now).jobs.is_empty());
    // Once the window passes, held tickets dispatch.
    let later = t0 + FAILURE_COOLDOWN + Duration::from_millis(1);
    assert_eq!(courier.start_ready(&gate, later).jobs.len(), 2);
}

#[test]
fn cancelled_job_never_evicts_a_live_cooldown() {
    let t0 = Instant::now();
    let gate = gate_with(MAX_COOLDOWN_ENTRIES + 2);
    let courier = RotationCourier::new(I);
    courier
        .admit(&host(0), CourierKind::ReversePush, &gate, t0)
        .unwrap();
    let held = courier.start_ready(&gate, t0).jobs.remove(0);
    for i in 1..MAX_COOLDOWN_ENTRIES {
        let now = t0 + Duration::from_micros(i as u64);
        courier
            .admit(&host(i), CourierKind::ReversePush, &gate, now)
            .unwrap();
        let jobs = courier.start_ready(&gate, now).jobs;
        assert_eq!(jobs.len(), 1);
        for job in jobs {
            courier.finish(job, JobOutcome::Failed, now);
        }
    }
    let now = t0 + Duration::from_micros(MAX_COOLDOWN_ENTRIES as u64);
    assert_eq!(courier.cooldown_len(now), MAX_COOLDOWN_ENTRIES - 1);
    let event = courier.finish(held, JobOutcome::Cancelled, now);
    assert_eq!(event.cooldown_until, None);
    assert_eq!(courier.cooldown_len(now), MAX_COOLDOWN_ENTRIES - 1);
    courier
        .admit(&host(1), CourierKind::ReversePush, &gate, now)
        .unwrap();
    assert!(
        courier.start_ready(&gate, now).jobs.is_empty(),
        "the oldest live cooldown was not evicted"
    );
}

#[test]
fn repair_only_phase_allows_pull_but_not_reverse_push() {
    let t0 = Instant::now();
    let gate = gate_with(1);
    *gate.1.lock().unwrap() = true;
    let courier = RotationCourier::new(I);
    assert_eq!(
        courier.admit(&host(0), CourierKind::ReversePush, &gate, t0),
        Err(CourierAdmitError::Refused(GateRefusal::PhaseForbidden))
    );
    assert_eq!(
        courier.admit(&host(0), CourierKind::ScheduledPull, &gate, t0),
        Ok(Admission::Reserved)
    );
}

#[test]
fn awaited_start_rechecks_gate_and_releases_without_cooldown() {
    let t0 = Instant::now();
    let gate = gate_with(1);
    let courier = RotationCourier::new(I);
    courier
        .admit(&host(0), CourierKind::ScheduledPull, &gate, t0)
        .unwrap();
    let job = courier.start_ready(&gate, t0).jobs.remove(0);
    gate.set(host(0).as_str(), Ok(2)); // generation moved after start_ready
    assert_eq!(
        courier.authorize_dispatch(job, &gate, t0).unwrap_err(),
        DropReason::Stale
    );
    assert_eq!(courier.active_len(), 0);
    assert_eq!(courier.outstanding_pulls(t0), 0);
    // No cooldown: the peer can be admitted and started at once.
    courier
        .admit(&host(0), CourierKind::ScheduledPull, &gate, t0)
        .unwrap();
    let job = courier.start_ready(&gate, t0).jobs.remove(0);
    assert!(courier.authorize_dispatch(job, &gate, t0).is_ok());
}

#[test]
fn confirmation_interval_update_applies_to_next_dispatch() {
    let t0 = Instant::now();
    let gate = gate_with(2);
    let courier = RotationCourier::new(Duration::from_secs(15));
    courier
        .admit(&host(0), CourierKind::ScheduledPull, &gate, t0)
        .unwrap();
    let job = courier.start_ready(&gate, t0).jobs.remove(0);
    let job = courier.authorize_dispatch(job, &gate, t0).unwrap();
    courier.set_confirmation_interval(Duration::from_secs(30));
    let event = courier.finish(job, JobOutcome::Delivered, t0);
    assert_eq!(
        event.outstanding_expires_at,
        Some(t0 + Duration::from_secs(15))
    );
    courier
        .admit(&host(1), CourierKind::ScheduledPull, &gate, t0)
        .unwrap();
    let job = courier.start_ready(&gate, t0).jobs.remove(0);
    let job = courier.authorize_dispatch(job, &gate, t0).unwrap();
    let event = courier.finish(job, JobOutcome::Delivered, t0);
    assert_eq!(
        event.outstanding_expires_at,
        Some(t0 + Duration::from_secs(30))
    );
}

#[test]
fn dropped_active_job_releases_its_slot_exactly_once() {
    let t0 = Instant::now();
    let gate = gate_with(6);
    let courier = RotationCourier::new(I);
    for i in 0..5 {
        courier
            .admit(&host(i), CourierKind::ScheduledPull, &gate, t0)
            .unwrap();
    }
    let mut report = courier.start_ready(&gate, t0);
    assert_eq!(report.jobs.len(), MAX_ACTIVE_HOST);
    assert_eq!(courier.active_len(), MAX_ACTIVE_HOST);
    assert_eq!(courier.outstanding_pulls(t0), MAX_ACTIVE_HOST);
    // A cancelled task drops its job without calling finish.
    drop(report.jobs.remove(0));
    assert_eq!(courier.active_len(), MAX_ACTIVE_HOST - 1);
    assert_eq!(courier.outstanding_pulls(t0), MAX_ACTIVE_HOST - 1);
    // No cooldown: the dropped peer and the held fifth peer both start.
    courier
        .admit(&host(0), CourierKind::ScheduledPull, &gate, t0)
        .unwrap();
    let next = courier.start_ready(&gate, t0);
    assert_eq!(next.jobs.len(), 1, "exactly one freed host slot");
    assert_eq!(courier.active_len(), MAX_ACTIVE_HOST);
    // Finishing the siblings is unaffected by the earlier drop.
    for job in report.jobs {
        courier.finish(job, JobOutcome::Delivered, t0);
    }
    assert_eq!(courier.active_len(), 1);
    drop(next);
    assert_eq!(courier.active_len(), 0);
}

#[test]
fn dropped_start_report_releases_every_slot_and_reservation() {
    let t0 = Instant::now();
    let gate = gate_with(3);
    let courier = RotationCourier::new(I);
    for i in 0..3 {
        courier
            .admit(&host(i), CourierKind::ScheduledPull, &gate, t0)
            .unwrap();
    }
    drop(courier.start_ready(&gate, t0));
    assert_eq!(courier.active_len(), 0);
    assert_eq!(courier.outstanding_pulls(t0), 0);
    for i in 0..3 {
        courier
            .admit(&host(i), CourierKind::ScheduledPull, &gate, t0)
            .unwrap();
    }
    assert_eq!(courier.start_ready(&gate, t0).jobs.len(), 3);
}

#[test]
fn stale_or_expired_pending_ticket_is_replaced_with_fresh_deadline() {
    let t0 = Instant::now();
    let gate = gate_with(1);
    let courier = RotationCourier::new(I);
    courier
        .admit(&host(0), CourierKind::ReversePush, &gate, t0)
        .unwrap();
    // Same generation, unexpired: coalesces and keeps the original deadline.
    let mid = t0 + Duration::from_secs(30);
    assert_eq!(
        courier.admit(&host(0), CourierKind::ReversePush, &gate, mid),
        Ok(Admission::Coalesced)
    );
    // Generation moved: replaced in place (no extra slot), fresh deadline.
    gate.set(host(0).as_str(), Ok(2));
    assert_eq!(
        courier.admit(&host(0), CourierKind::ReversePush, &gate, mid),
        Ok(Admission::Reserved)
    );
    assert_eq!(courier.pending_len(), 1);
    let job = courier
        .start_ready(&gate, t0 + Duration::from_secs(61))
        .jobs
        .remove(0);
    assert_eq!(job.generation(), RouteGeneration(2));
    assert_eq!(job.deadline(), mid + TOTAL_DEADLINE);
    drop(job);

    // Same generation but past its 60 s deadline: replaced, not coalesced.
    let courier = RotationCourier::new(I);
    courier
        .admit(&host(0), CourierKind::ReversePush, &gate, t0)
        .unwrap();
    let late = t0 + TOTAL_DEADLINE;
    assert_eq!(
        courier.admit(&host(0), CourierKind::ReversePush, &gate, late),
        Ok(Admission::Reserved)
    );
    assert_eq!(courier.pending_len(), 1);
    let report = courier.start_ready(&gate, late);
    assert!(report.dropped.is_empty());
    assert_eq!(report.jobs[0].deadline(), late + TOTAL_DEADLINE);
}

#[test]
fn pull_outstanding_is_reserved_at_selection_and_expires_from_authorize() {
    let t0 = Instant::now();
    let gate = gate_with(1);
    let courier = RotationCourier::new(I);
    courier
        .admit(&host(0), CourierKind::ScheduledPull, &gate, t0)
        .unwrap();
    let job = courier.start_ready(&gate, t0).jobs.remove(0);
    // Reserved at selection, with no expiry yet: still counted long after.
    assert_eq!(courier.outstanding_pulls(t0 + Duration::from_secs(600)), 1);
    let start = t0 + Duration::from_secs(5);
    let job = courier.authorize_dispatch(job, &gate, start).unwrap();
    assert_eq!(
        courier.outstanding_pulls(start + I - Duration::from_millis(1)),
        1
    );
    let event = courier.finish(job, JobOutcome::Delivered, start + Duration::from_secs(1));
    assert_eq!(event.outstanding_expires_at, Some(start + I));
    assert_eq!(courier.outstanding_pulls(start + I), 0);
}

// M1 — the cadence test. The daemon sweeps once per confirmation interval, measured from the
// PREVIOUS sweep; a Pull's outstanding slot expires one interval after its physical DISPATCH,
// which is a tick or more later. Fails if the next sweep coalesces into its own previous Pull
// (then every second sweep issues nothing and the Pull cadence equals the whole lease).
#[test]
fn the_next_sweep_issues_a_pull_although_the_previous_one_dispatched_after_its_sweep() {
    let t0 = Instant::now();
    let gate = gate_with(1);
    let courier = RotationCourier::new(I);
    let peers = [host(0)];
    assert_eq!(
        courier
            .sweep(&peers, CourierKind::ScheduledPull, &gate, t0)
            .reserved,
        1
    );
    // The pump selects at the tick and the job authorizes its dial a few ms later.
    let job = courier
        .start_ready(&gate, t0 + Duration::from_millis(5))
        .jobs
        .remove(0);
    let job = courier
        .authorize_dispatch(job, &gate, t0 + Duration::from_millis(5))
        .unwrap();
    courier.finish(job, JobOutcome::Delivered, t0 + Duration::from_millis(6));

    // The next sweep fires one interval after the previous one (a millisecond of timer slack).
    let next = t0 + I + Duration::from_millis(1);
    let report = courier.sweep(&peers, CourierKind::ScheduledPull, &gate, next);
    assert_eq!(report.reserved, 1, "the next Pull is due: {report:?}");
    assert_eq!(report.coalesced, 0);
    // And the slot really is replaced, not leaked: the Pull is dispatched exactly once.
    let pump = courier.start_ready(&gate, next + Duration::from_millis(1));
    assert_eq!(pump.jobs.len(), 1);
    assert!(
        pump.dropped.is_empty(),
        "not superseded: {:?}",
        pump.dropped
    );
}

// Control for the slack: a Pull that is still comfortably outstanding keeps covering a sweep, so
// the slack does not turn into a Pull per tick.
#[test]
fn an_outstanding_pull_still_covers_a_sweep_inside_its_interval() {
    let t0 = Instant::now();
    let gate = gate_with(1);
    let courier = RotationCourier::new(I);
    let peers = [host(0)];
    courier.sweep(&peers, CourierKind::ScheduledPull, &gate, t0);
    let job = courier.start_ready(&gate, t0).jobs.remove(0);
    let job = courier.authorize_dispatch(job, &gate, t0).unwrap();
    courier.finish(job, JobOutcome::Delivered, t0);
    let inside = t0 + I - Duration::from_secs(2);
    let report = courier.sweep(&peers, CourierKind::ScheduledPull, &gate, inside);
    assert_eq!((report.reserved, report.coalesced), (0, 1));
}

#[test]
fn gate_is_never_called_under_the_courier_lock() {
    struct ReentrantGate(OnceLock<Arc<RotationCourier>>);
    impl CourierGate for ReentrantGate {
        fn route_generation(
            &self,
            _peer: &HostId,
            _kind: CourierKind,
        ) -> Result<RouteGeneration, GateRefusal> {
            // Would self-deadlock if any courier entry point held its lock.
            let courier = self.0.get().unwrap();
            let _ = (courier.pending_len(), courier.active_len());
            Ok(RouteGeneration(1))
        }
    }
    let t0 = Instant::now();
    let courier = Arc::new(RotationCourier::new(I));
    let gate = ReentrantGate(OnceLock::new());
    gate.0.set(courier.clone()).ok().unwrap();
    courier
        .admit(&host(0), CourierKind::ScheduledPull, &gate, t0)
        .unwrap();
    let job = courier.start_ready(&gate, t0).jobs.remove(0);
    let job = courier.authorize_dispatch(job, &gate, t0).unwrap();
    courier.finish(job, JobOutcome::Delivered, t0);
}
