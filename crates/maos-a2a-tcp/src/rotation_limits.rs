//! Story 23.7 / C5 — bounded transport admission, taken at the actual start and
//! released at the actual end of the work it guards.
//!
//! Every gate here is a *try-admit*: there is no queue, no waiting and no bypass.
//! A refusal never starts the guarded work (no socket read, no spawn, no dial, no
//! decode, no signature job) and is counted in a saturating counter rather than
//! audited one row at a time.
//!
//! | Gate | Limit (approved C5 values) |
//! |---|---|
//! | handshakes in flight | 64 global / 8 per source (IPv4 `/32`, IPv6 `/64`, mapped IPv6 normalized), downward-configurable |
//! | established sockets | 16 per host / 2 per verified peer |
//! | frame starts | 100 per peer and 400 per host per sliding 30 s |
//! | signature jobs | 1 concurrent per peer / 4 per host; 2 jobs per peer and 8 per host per sliding 15 s (a job costs up to the deployment's configured key count in verifications, so the CPU bound is job count times that count; the transport charges every job one unit) |
//! | ordinary physical dials | 100 starts per configured destination per sliding 30 s |
//! | courier dials | 1 active per peer / 4 per host |
//!
//! The courier gate is *not* keyed on a frame's intent string: a courier dial is
//! only possible with a [`CourierSlot`], which only [`TransportAdmission::try_acquire_courier`]
//! can mint. Every other dial is ordinary and charges the per-destination budget.
//!
//! Sliding windows take an explicit `now` so boundaries are testable without a
//! wall clock.

use maos_a2a_core::identity::PeerId;
use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Upper bound (and default) of simultaneous TLS handshakes.
pub const HANDSHAKE_GLOBAL_MAX: usize = 64;
/// Default per-source handshake limit.
pub const HANDSHAKE_PER_SOURCE_DEFAULT: usize = 8;
/// Established sockets per host.
pub const ESTABLISHED_PER_HOST: usize = 16;
/// Established sockets per verified peer.
pub const ESTABLISHED_PER_PEER: usize = 2;
/// Frame starts admitted per peer per [`FRAME_WINDOW`].
pub const FRAME_STARTS_PER_PEER: u64 = 100;
/// Frame starts admitted per host per [`FRAME_WINDOW`].
pub const FRAME_STARTS_PER_HOST: u64 = 400;
/// Sliding window for frame starts.
pub const FRAME_WINDOW: Duration = Duration::from_secs(30);
/// Concurrent signature jobs per peer.
pub const SIGNATURE_JOBS_ACTIVE_PER_PEER: usize = 1;
/// Concurrent signature jobs per host.
pub const SIGNATURE_JOBS_ACTIVE_PER_HOST: usize = 4;
/// Signature jobs per peer per [`SIGNATURE_WINDOW`] (each precharged `K` units).
pub const SIGNATURE_JOBS_PER_PEER: u64 = 2;
/// Signature jobs per host per [`SIGNATURE_WINDOW`] (each precharged `K` units).
pub const SIGNATURE_JOBS_PER_HOST: u64 = 8;
/// Sliding window for signature-job precharge.
pub const SIGNATURE_WINDOW: Duration = Duration::from_secs(15);
/// Minimum spacing between global sweeps of expired idle intake records.
const SWEEP_INTERVAL: Duration = Duration::from_secs(5);
/// Physical dial starts per configured destination per [`DIAL_WINDOW`].
pub const DIAL_STARTS_PER_DESTINATION: u64 = 100;
/// Sliding window for ordinary dial starts.
pub const DIAL_WINDOW: Duration = Duration::from_secs(30);
/// Active courier dials per peer.
pub const COURIER_ACTIVE_PER_PEER: usize = 1;
/// Active courier dials per host.
pub const COURIER_ACTIVE_PER_HOST: usize = 4;

/// The typed reason an admission was refused. Used as the counter index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdmissionRefusal {
    HandshakeGlobal,
    HandshakeSource,
    EstablishedHost,
    EstablishedPeer,
    FrameStartPeer,
    FrameStartHost,
    SignatureJobActivePeer,
    SignatureJobActiveHost,
    SignatureBudgetPeer,
    SignatureBudgetHost,
    DialDestinationBudget,
    CourierActivePeer,
    CourierActiveHost,
}

impl AdmissionRefusal {
    const ALL: [AdmissionRefusal; 13] = [
        Self::HandshakeGlobal,
        Self::HandshakeSource,
        Self::EstablishedHost,
        Self::EstablishedPeer,
        Self::FrameStartPeer,
        Self::FrameStartHost,
        Self::SignatureJobActivePeer,
        Self::SignatureJobActiveHost,
        Self::SignatureBudgetPeer,
        Self::SignatureBudgetHost,
        Self::DialDestinationBudget,
        Self::CourierActivePeer,
        Self::CourierActiveHost,
    ];

    fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|r| *r == self)
            .expect("every refusal is listed in ALL")
    }

    /// Stable label.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HandshakeGlobal => "handshake_global",
            Self::HandshakeSource => "handshake_source",
            Self::EstablishedHost => "established_host",
            Self::EstablishedPeer => "established_peer",
            Self::FrameStartPeer => "frame_start_peer",
            Self::FrameStartHost => "frame_start_host",
            Self::SignatureJobActivePeer => "signature_job_active_peer",
            Self::SignatureJobActiveHost => "signature_job_active_host",
            Self::SignatureBudgetPeer => "signature_budget_peer",
            Self::SignatureBudgetHost => "signature_budget_host",
            Self::DialDestinationBudget => "dial_destination_budget",
            Self::CourierActivePeer => "courier_active_peer",
            Self::CourierActiveHost => "courier_active_host",
        }
    }
}

impl std::fmt::Display for AdmissionRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Saturating per-reason refusal counters (bounded; no row per refusal).
#[derive(Debug, Default)]
pub struct AdmissionCounters {
    counts: [AtomicU64; 13],
}

impl AdmissionCounters {
    fn bump(&self, refusal: AdmissionRefusal) {
        let _ =
            self.counts[refusal.index()].fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                Some(v.saturating_add(1))
            });
    }

    /// Refusals observed for `refusal`.
    pub fn count(&self, refusal: AdmissionRefusal) -> u64 {
        self.counts[refusal.index()].load(Ordering::Relaxed)
    }
}

/// Configurable handshake ceiling, downward-only:
/// `1 <= per_source <= min(global, 8)`, `1 <= global <= 64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandshakeLimits {
    global: usize,
    per_source: usize,
}

impl Default for HandshakeLimits {
    fn default() -> Self {
        Self {
            global: HANDSHAKE_GLOBAL_MAX,
            per_source: HANDSHAKE_PER_SOURCE_DEFAULT,
        }
    }
}

impl HandshakeLimits {
    /// Validate and build. Values above the shipped defaults are refused.
    pub fn new(global: usize, per_source: usize) -> Result<Self, String> {
        if !(1..=HANDSHAKE_GLOBAL_MAX).contains(&global) {
            return Err(format!(
                "handshake global limit must be in 1..={HANDSHAKE_GLOBAL_MAX}, got {global}"
            ));
        }
        let per_source_cap = global.min(HANDSHAKE_PER_SOURCE_DEFAULT);
        if per_source < 1 || per_source > per_source_cap {
            return Err(format!(
                "handshake per-source limit must be in 1..=min(global, {HANDSHAKE_PER_SOURCE_DEFAULT}) ({per_source_cap}), got {per_source}"
            ));
        }
        Ok(Self { global, per_source })
    }

    /// Build from the optional `max_pending_handshakes` /
    /// `max_pending_handshakes_per_source` settings; an absent value keeps the
    /// shipped default (64 / 8). When only the global ceiling is lowered below
    /// the default per-source value, the per-source limit follows it down.
    pub fn from_config(global: Option<usize>, per_source: Option<usize>) -> Result<Self, String> {
        let global = global.unwrap_or(HANDSHAKE_GLOBAL_MAX);
        let per_source = per_source.unwrap_or(HANDSHAKE_PER_SOURCE_DEFAULT.min(global));
        Self::new(global, per_source)
    }

    pub fn global(&self) -> usize {
        self.global
    }

    pub fn per_source(&self) -> usize {
        self.per_source
    }
}

/// Handshake source bucket: IPv4 `/32` (IPv4-mapped IPv6 normalized) or IPv6 `/64`.
/// Ports are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKey {
    V4([u8; 4]),
    V6Prefix64([u8; 8]),
}

impl SourceKey {
    pub fn from_ip(ip: IpAddr) -> Self {
        match ip.to_canonical() {
            IpAddr::V4(a) => Self::V4(a.octets()),
            IpAddr::V6(a) => {
                let mut prefix = [0u8; 8];
                prefix.copy_from_slice(&a.octets()[..8]);
                Self::V6Prefix64(prefix)
            }
        }
    }
}

#[derive(Default)]
struct Window {
    events: VecDeque<(Instant, u64)>,
    units: u64,
}

impl Window {
    fn expire(&mut self, now: Instant, span: Duration) {
        while let Some(&(at, cost)) = self.events.front() {
            if now.saturating_duration_since(at) >= span {
                self.events.pop_front();
                self.units -= cost;
            } else {
                break;
            }
        }
    }

    fn push(&mut self, now: Instant, cost: u64) {
        self.events.push_back((now, cost));
        self.units += cost;
    }

    fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

#[derive(Default)]
struct HandshakeState {
    global: usize,
    sources: HashMap<SourceKey, usize>,
}

#[derive(Default)]
struct EstablishedState {
    host: usize,
    peers: HashMap<String, usize>,
}

#[derive(Default)]
struct PeerIntake {
    frames: Window,
    sigs: Window,
    active_sigs: usize,
}

#[derive(Default)]
struct IntakeState {
    peers: HashMap<String, PeerIntake>,
    host_frames: Window,
    host_sigs: Window,
    host_active_sigs: usize,
    last_sweep: Option<Instant>,
}

impl IntakeState {
    /// Drop every peer record whose windows have fully expired and which owns
    /// no active signature permit. Runs at most once per [`SWEEP_INTERVAL`], so
    /// the map is bounded by peers seen within one window regardless of churn.
    fn sweep(&mut self, now: Instant) {
        if self
            .last_sweep
            .is_some_and(|last| now.saturating_duration_since(last) < SWEEP_INTERVAL)
        {
            return;
        }
        self.last_sweep = Some(now);
        self.peers.retain(|_, p| {
            p.frames.expire(now, FRAME_WINDOW);
            p.sigs.expire(now, SIGNATURE_WINDOW);
            !(p.frames.is_empty() && p.sigs.is_empty() && p.active_sigs == 0)
        });
    }
}

#[derive(Default)]
struct CourierState {
    host: usize,
    peers: HashMap<String, usize>,
}

/// All transport admission gates for one endpoint.
pub struct TransportAdmission {
    limits: HandshakeLimits,
    signature_keys: u32,
    handshake: Mutex<HandshakeState>,
    established: Mutex<EstablishedState>,
    intake: Mutex<IntakeState>,
    dials: Mutex<HashMap<String, Window>>,
    courier: Mutex<CourierState>,
    counters: AdmissionCounters,
}

impl TransportAdmission {
    /// Build an endpoint with the default fixed signature charge `K = 1`.
    pub fn new(limits: HandshakeLimits) -> Arc<Self> {
        Self::with_signature_keys(limits, 1)
    }

    /// Build an endpoint with signature charge `K` (configured distinct-key
    /// count), fixed for the lifetime of the endpoint.
    pub fn with_signature_keys(limits: HandshakeLimits, keys: u32) -> Arc<Self> {
        Arc::new(Self {
            limits,
            signature_keys: keys.max(1),
            handshake: Mutex::new(HandshakeState::default()),
            established: Mutex::new(EstablishedState::default()),
            intake: Mutex::new(IntakeState::default()),
            dials: Mutex::new(HashMap::new()),
            courier: Mutex::new(CourierState::default()),
            counters: AdmissionCounters::default(),
        })
    }

    pub fn limits(&self) -> HandshakeLimits {
        self.limits
    }

    pub fn counters(&self) -> &AdmissionCounters {
        &self.counters
    }

    fn refuse<T>(&self, refusal: AdmissionRefusal) -> Result<T, AdmissionRefusal> {
        self.counters.bump(refusal);
        Err(refusal)
    }

    /// Admit one inbound TCP connection into the TLS handshake. Called at accept
    /// time, BEFORE any spawn or read; the permit is held for the handshake and
    /// released on completion, timeout, EOF or task cancellation (Drop).
    pub fn try_admit_handshake(
        self: &Arc<Self>,
        source: IpAddr,
    ) -> Result<HandshakePermit, AdmissionRefusal> {
        let key = SourceKey::from_ip(source);
        let mut st = self.handshake.lock();
        if st.global >= self.limits.global {
            drop(st);
            return self.refuse(AdmissionRefusal::HandshakeGlobal);
        }
        let per_source = st.sources.get(&key).copied().unwrap_or(0);
        if per_source >= self.limits.per_source {
            drop(st);
            return self.refuse(AdmissionRefusal::HandshakeSource);
        }
        st.global += 1;
        *st.sources.entry(key).or_insert(0) += 1;
        Ok(HandshakePermit {
            gate: self.clone(),
            key,
        })
    }

    /// Admit one established, TLS-verified socket before its first read.
    pub fn try_admit_established(
        self: &Arc<Self>,
        peer: &PeerId,
    ) -> Result<EstablishedPermit, AdmissionRefusal> {
        let mut st = self.established.lock();
        if st.host >= ESTABLISHED_PER_HOST {
            drop(st);
            return self.refuse(AdmissionRefusal::EstablishedHost);
        }
        let current = st.peers.get(peer.as_str()).copied().unwrap_or(0);
        if current >= ESTABLISHED_PER_PEER {
            drop(st);
            return self.refuse(AdmissionRefusal::EstablishedPeer);
        }
        st.host += 1;
        if let Some(count) = st.peers.get_mut(peer.as_str()) {
            *count += 1;
        } else {
            st.peers.insert(peer.as_str().to_string(), 1);
        }
        Ok(EstablishedPermit {
            gate: self.clone(),
            peer: peer.as_str().to_string(),
        })
    }

    /// Charge one frame start for `peer` and the host. Called once a complete
    /// frame is available and BEFORE it is decoded; a refusal charges nothing.
    pub fn try_start_frame(&self, peer: &PeerId, now: Instant) -> Result<(), AdmissionRefusal> {
        let mut st = self.intake.lock();
        st.sweep(now);
        st.host_frames.expire(now, FRAME_WINDOW);
        let host_units = st.host_frames.units;
        let entry = Self::peer_entry(&mut st.peers, peer.as_str());
        entry.frames.expire(now, FRAME_WINDOW);
        let peer_units = entry.frames.units;
        let refusal = if peer_units >= FRAME_STARTS_PER_PEER {
            Some(AdmissionRefusal::FrameStartPeer)
        } else if host_units >= FRAME_STARTS_PER_HOST {
            Some(AdmissionRefusal::FrameStartHost)
        } else {
            None
        };
        if let Some(refusal) = refusal {
            Self::prune_peer(&mut st, peer.as_str());
            drop(st);
            return self.refuse(refusal);
        }
        entry.frames.push(now, 1);
        st.host_frames.push(now, 1);
        Ok(())
    }

    /// Admit one signature-verification job. Concurrency is 1 per peer / 4 per
    /// host, and at most 2 jobs per peer / 8 per host are admitted per sliding
    /// 15 s, so a refusal means no expensive work started. Each admitted job is
    /// charged the endpoint's fixed `K` units (bound once at construction, never
    /// taken from a caller or the wire); every charge is exactly `K`, so the
    /// admitted job count does not depend on `K`. The real cost of one job is up
    /// to the deployment's configured key count in verifications, which this
    /// limiter does not bound. The permit releases the concurrency slot on Drop;
    /// the charge ages out of the window and is never reset early.
    pub fn try_signature_job(
        self: &Arc<Self>,
        peer: &PeerId,
        now: Instant,
    ) -> Result<SignatureJobPermit, AdmissionRefusal> {
        let k = u64::from(self.signature_keys);
        let mut st = self.intake.lock();
        st.sweep(now);
        st.host_sigs.expire(now, SIGNATURE_WINDOW);
        let host_units = st.host_sigs.units;
        let host_active = st.host_active_sigs;
        let entry = Self::peer_entry(&mut st.peers, peer.as_str());
        entry.sigs.expire(now, SIGNATURE_WINDOW);
        let refusal = if entry.active_sigs >= SIGNATURE_JOBS_ACTIVE_PER_PEER {
            Some(AdmissionRefusal::SignatureJobActivePeer)
        } else if host_active >= SIGNATURE_JOBS_ACTIVE_PER_HOST {
            Some(AdmissionRefusal::SignatureJobActiveHost)
        } else if entry.sigs.units + k > SIGNATURE_JOBS_PER_PEER * k {
            Some(AdmissionRefusal::SignatureBudgetPeer)
        } else if host_units + k > SIGNATURE_JOBS_PER_HOST * k {
            Some(AdmissionRefusal::SignatureBudgetHost)
        } else {
            None
        };
        if let Some(refusal) = refusal {
            Self::prune_peer(&mut st, peer.as_str());
            drop(st);
            return self.refuse(refusal);
        }
        st.host_sigs.push(now, k);
        st.host_active_sigs += 1;
        if let Some(entry) = st.peers.get_mut(peer.as_str()) {
            entry.sigs.push(now, k);
            entry.active_sigs += 1;
        }
        Ok(SignatureJobPermit {
            gate: self.clone(),
            peer: peer.as_str().to_string(),
        })
    }

    /// Look up (allocating a key only on a miss) the intake record for `peer`.
    fn peer_entry<'a>(
        peers: &'a mut HashMap<String, PeerIntake>,
        peer: &str,
    ) -> &'a mut PeerIntake {
        if !peers.contains_key(peer) {
            peers.insert(peer.to_string(), PeerIntake::default());
        }
        peers
            .get_mut(peer)
            .unwrap_or_else(|| unreachable!("entry inserted above"))
    }

    fn prune_peer(st: &mut IntakeState, peer: &str) {
        if st
            .peers
            .get(peer)
            .is_some_and(|p| p.frames.is_empty() && p.sigs.is_empty() && p.active_sigs == 0)
        {
            st.peers.remove(peer);
        }
    }

    /// Peer records currently held by the frame/signature gates (diagnostic oracle).
    pub fn intake_peers_tracked(&self) -> usize {
        self.intake.lock().peers.len()
    }

    /// The fixed per-job key-verification charge `K`.
    pub fn signature_keys(&self) -> u32 {
        self.signature_keys
    }

    /// Charge one ordinary physical dial start against `destination` (the
    /// configured peer id). Every retry is a new start and is charged before the
    /// socket is created; refusal creates no socket and no journal row.
    pub fn try_charge_dial(
        &self,
        destination: &PeerId,
        now: Instant,
    ) -> Result<(), AdmissionRefusal> {
        let mut dials = self.dials.lock();
        let window = dials.entry(destination.as_str().to_string()).or_default();
        window.expire(now, DIAL_WINDOW);
        if window.units >= DIAL_STARTS_PER_DESTINATION {
            drop(dials);
            return self.refuse(AdmissionRefusal::DialDestinationBudget);
        }
        window.push(now, 1);
        Ok(())
    }

    /// Mint a [`CourierSlot`]: 1 active per peer, 4 per host. Courier dials are
    /// classified by holding this slot, never by a frame's intent string.
    pub fn try_acquire_courier(
        self: &Arc<Self>,
        peer: &PeerId,
    ) -> Result<CourierSlot, AdmissionRefusal> {
        let mut st = self.courier.lock();
        if st.peers.get(peer.as_str()).copied().unwrap_or(0) >= COURIER_ACTIVE_PER_PEER {
            drop(st);
            return self.refuse(AdmissionRefusal::CourierActivePeer);
        }
        if st.host >= COURIER_ACTIVE_PER_HOST {
            drop(st);
            return self.refuse(AdmissionRefusal::CourierActiveHost);
        }
        st.host += 1;
        if let Some(count) = st.peers.get_mut(peer.as_str()) {
            *count += 1;
        } else {
            st.peers.insert(peer.as_str().to_string(), 1);
        }
        Ok(CourierSlot {
            gate: self.clone(),
            peer: peer.clone(),
        })
    }

    /// Live handshakes (test/diagnostic oracle).
    pub fn handshakes_in_flight(&self) -> usize {
        self.handshake.lock().global
    }

    /// Handshake source buckets currently holding a permit.
    pub fn handshake_sources_tracked(&self) -> usize {
        self.handshake.lock().sources.len()
    }

    /// Established sockets currently admitted.
    pub fn established_in_flight(&self) -> usize {
        self.established.lock().host
    }

    /// Active courier dials.
    pub fn courier_active(&self) -> usize {
        self.courier.lock().host
    }
}

/// A live handshake slot. Dropping it (completion, timeout, EOF, cancellation)
/// returns the slot and removes an emptied source record.
pub struct HandshakePermit {
    gate: Arc<TransportAdmission>,
    key: SourceKey,
}

impl Drop for HandshakePermit {
    fn drop(&mut self) {
        let mut st = self.gate.handshake.lock();
        st.global = st.global.saturating_sub(1);
        if let Some(count) = st.sources.get_mut(&self.key) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                st.sources.remove(&self.key);
            }
        }
    }
}

/// A live established-socket slot.
pub struct EstablishedPermit {
    gate: Arc<TransportAdmission>,
    peer: String,
}

impl Drop for EstablishedPermit {
    fn drop(&mut self) {
        let mut st = self.gate.established.lock();
        st.host = st.host.saturating_sub(1);
        if let Some(count) = st.peers.get_mut(&self.peer) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                st.peers.remove(&self.peer);
            }
        }
    }
}

/// A running signature job's concurrency slot.
pub struct SignatureJobPermit {
    gate: Arc<TransportAdmission>,
    peer: String,
}

impl Drop for SignatureJobPermit {
    fn drop(&mut self) {
        let mut st = self.gate.intake.lock();
        st.host_active_sigs = st.host_active_sigs.saturating_sub(1);
        if let Some(entry) = st.peers.get_mut(&self.peer) {
            entry.active_sigs = entry.active_sigs.saturating_sub(1);
        }
    }
}

/// Proof that a courier dial holds one of the peer/host courier slots. It can
/// only be minted by [`TransportAdmission::try_acquire_courier`].
pub struct CourierSlot {
    gate: Arc<TransportAdmission>,
    peer: PeerId,
}

impl CourierSlot {
    /// The peer this slot was acquired for.
    pub fn peer(&self) -> &PeerId {
        &self.peer
    }

    /// True when this slot came from `gate` (a slot from another endpoint is no proof).
    pub(crate) fn belongs_to(&self, gate: &Arc<TransportAdmission>) -> bool {
        Arc::ptr_eq(&self.gate, gate)
    }
}

impl Drop for CourierSlot {
    fn drop(&mut self) {
        let mut st = self.gate.courier.lock();
        st.host = st.host.saturating_sub(1);
        if let Some(count) = st.peers.get_mut(self.peer.as_str()) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                st.peers.remove(self.peer.as_str());
            }
        }
    }
}

/// Monotonic clock the signature gate reads at each admission (tests pin it).
pub type GateClock = Arc<dyn Fn() -> Instant + Send + Sync>;

/// The production [`maos_a2a_core::ManifestSignatureGate`]: the router asks it before a framed
/// manifest `Push` can reach signature verification, and it answers from
/// [`TransportAdmission::try_signature_job`] (1 active per peer / 4 per host, 2 jobs per peer and
/// 8 per host per [`SIGNATURE_WINDOW`]). A refusal is the typed manifest `Busy` NACK to the peer,
/// bumps the per-reason counter and, when a bounded refusal sink is attached, is recorded on it
/// exactly as frame-start refusals are (the digest counts it; no row or log line per event).
pub struct TransportSignatureGate {
    admission: Arc<TransportAdmission>,
    clock: GateClock,
    sink: Option<Arc<dyn crate::transport::RefusalSink>>,
}

impl TransportSignatureGate {
    /// A gate on the process monotonic clock.
    pub fn new(admission: Arc<TransportAdmission>) -> Self {
        Self::with_clock(admission, Arc::new(Instant::now))
    }

    /// As [`Self::new`] with an injected clock.
    pub fn with_clock(admission: Arc<TransportAdmission>, clock: GateClock) -> Self {
        Self {
            admission,
            clock,
            sink: None,
        }
    }

    /// Report gate refusals to the endpoint's bounded refusal sink (the listener digest).
    pub fn with_refusal_sink(
        mut self,
        sink: Option<Arc<dyn crate::transport::RefusalSink>>,
    ) -> Self {
        self.sink = sink;
        self
    }
}

impl maos_a2a_core::ManifestSignatureGate for TransportSignatureGate {
    fn try_admit(
        &self,
        verified_peer: &maos_spirit_abi::identity::HostId,
    ) -> Result<Box<dyn Send>, maos_a2a_core::ManifestRefusal> {
        let peer = PeerId::new(verified_peer.0.clone());
        match self.admission.try_signature_job(&peer, (self.clock)()) {
            Ok(job) => Ok(Box::new(job) as Box<dyn Send>),
            Err(refusal) => {
                if let Some(sink) = &self.sink {
                    sink.record(&crate::transport::RefusalEvent {
                        side: crate::transport::RefusalSide::Listen,
                        name: None,
                        authenticated: false,
                        source: None,
                        class: crate::transport::RefusalClass::AdmissionRefused(refusal),
                    });
                }
                Err(maos_a2a_core::ManifestRefusal::new(
                    maos_a2a_core::ManifestRefusalClass::Busy,
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    fn gate() -> Arc<TransportAdmission> {
        TransportAdmission::new(HandshakeLimits::default())
    }

    #[test]
    fn limits_are_downward_only() {
        assert!(HandshakeLimits::new(65, 8).is_err());
        assert!(HandshakeLimits::new(0, 0).is_err());
        assert!(HandshakeLimits::new(4, 5).is_err());
        assert!(HandshakeLimits::new(4, 0).is_err());
        let l = HandshakeLimits::new(64, 1).unwrap();
        assert_eq!((l.global(), l.per_source()), (64, 1));
    }

    #[test]
    fn mapped_ipv4_and_ipv6_prefix_alias_one_source() {
        let g = TransportAdmission::new(HandshakeLimits::new(64, 2).unwrap());
        let v4: IpAddr = Ipv4Addr::new(192, 0, 2, 1).into();
        let mapped: IpAddr = Ipv4Addr::new(192, 0, 2, 1).to_ipv6_mapped().into();
        let _a = g.try_admit_handshake(v4).unwrap();
        let _b = g.try_admit_handshake(mapped).unwrap();
        assert_eq!(
            g.try_admit_handshake(v4).err(),
            Some(AdmissionRefusal::HandshakeSource)
        );
        let a: IpAddr = Ipv6Addr::new(0x2001, 0xdb8, 0, 1, 0, 0, 0, 1).into();
        let b: IpAddr = Ipv6Addr::new(0x2001, 0xdb8, 0, 1, 0xffff, 0, 0, 2).into();
        let other: IpAddr = Ipv6Addr::new(0x2001, 0xdb8, 0, 2, 0, 0, 0, 1).into();
        let _c = g.try_admit_handshake(a).unwrap();
        let _d = g.try_admit_handshake(b).unwrap();
        assert_eq!(
            g.try_admit_handshake(a).err(),
            Some(AdmissionRefusal::HandshakeSource)
        );
        assert!(g.try_admit_handshake(other).is_ok());
    }

    #[test]
    fn global_limit_and_permit_return_on_drop() {
        let g = TransportAdmission::new(HandshakeLimits::new(2, 2).unwrap());
        let ip: IpAddr = Ipv4Addr::new(10, 0, 0, 1).into();
        let other: IpAddr = Ipv4Addr::new(10, 0, 0, 2).into();
        let p1 = g.try_admit_handshake(ip).unwrap();
        let _p2 = g.try_admit_handshake(other).unwrap();
        assert_eq!(
            g.try_admit_handshake(Ipv4Addr::new(10, 0, 0, 3).into())
                .err(),
            Some(AdmissionRefusal::HandshakeGlobal)
        );
        drop(p1);
        assert_eq!(g.handshakes_in_flight(), 1);
        assert_eq!(g.handshake_sources_tracked(), 1);
        assert!(g.try_admit_handshake(ip).is_ok());
        assert_eq!(g.counters().count(AdmissionRefusal::HandshakeGlobal), 1);
    }

    #[test]
    fn established_limits_per_host_and_peer() {
        let g = gate();
        let p = PeerId::new("a".to_string());
        let _x = g.try_admit_established(&p).unwrap();
        let _y = g.try_admit_established(&p).unwrap();
        assert_eq!(
            g.try_admit_established(&p).err(),
            Some(AdmissionRefusal::EstablishedPeer)
        );
        let mut held = Vec::new();
        for i in 0..14 {
            held.push(
                g.try_admit_established(&PeerId::new(format!("p{i}")))
                    .unwrap(),
            );
        }
        assert_eq!(
            g.try_admit_established(&PeerId::new("z".to_string())).err(),
            Some(AdmissionRefusal::EstablishedHost)
        );
    }

    #[test]
    fn frame_starts_slide_and_isolate_peers() {
        let g = gate();
        let a = PeerId::new("a".to_string());
        let b = PeerId::new("b".to_string());
        let t0 = Instant::now();
        for _ in 0..100 {
            g.try_start_frame(&a, t0).unwrap();
        }
        assert_eq!(
            g.try_start_frame(&a, t0).err(),
            Some(AdmissionRefusal::FrameStartPeer)
        );
        assert!(g.try_start_frame(&b, t0).is_ok());
        assert!(g.try_start_frame(&a, t0 + FRAME_WINDOW).is_ok());
    }

    #[test]
    fn frame_host_limit_binds_across_peers() {
        let g = gate();
        let t0 = Instant::now();
        for i in 0..4 {
            let p = PeerId::new(format!("p{i}"));
            for _ in 0..100 {
                g.try_start_frame(&p, t0).unwrap();
            }
        }
        assert_eq!(
            g.try_start_frame(&PeerId::new("p9".to_string()), t0).err(),
            Some(AdmissionRefusal::FrameStartHost)
        );
    }

    #[test]
    fn signature_jobs_concurrency_and_precharge() {
        let g = TransportAdmission::with_signature_keys(HandshakeLimits::default(), 3);
        let a = PeerId::new("a".to_string());
        let b = PeerId::new("b".to_string());
        let t0 = Instant::now();
        let j = g.try_signature_job(&a, t0).unwrap();
        assert_eq!(
            g.try_signature_job(&a, t0).err(),
            Some(AdmissionRefusal::SignatureJobActivePeer)
        );
        assert!(g.try_signature_job(&b, t0).is_ok());
        drop(j);
        // second job for `a` inside the window is the budget's second (and last) job
        let j2 = g.try_signature_job(&a, t0).unwrap();
        drop(j2);
        assert_eq!(
            g.try_signature_job(&a, t0).err(),
            Some(AdmissionRefusal::SignatureBudgetPeer)
        );
        assert!(g.try_signature_job(&a, t0 + SIGNATURE_WINDOW).is_ok());
    }

    #[test]
    fn configured_signature_count_is_not_reduced() {
        let g = TransportAdmission::with_signature_keys(HandshakeLimits::default(), u32::MAX);
        assert_eq!(g.signature_keys(), u32::MAX);
        // The charge per job is the fixed K: two jobs saturate the peer budget
        // regardless of anything the caller could vary between calls.
        let a = PeerId::new("a".to_string());
        let t0 = Instant::now();
        drop(g.try_signature_job(&a, t0).unwrap());
        drop(g.try_signature_job(&a, t0).unwrap());
        assert_eq!(
            g.try_signature_job(&a, t0).err(),
            Some(AdmissionRefusal::SignatureBudgetPeer)
        );
    }

    #[test]
    fn signature_host_budget_saturates_at_eight_jobs() {
        let g = gate();
        let t0 = Instant::now();
        for i in 0..8 {
            drop(
                g.try_signature_job(&PeerId::new(format!("p{i}")), t0)
                    .unwrap(),
            );
        }
        assert_eq!(
            g.try_signature_job(&PeerId::new("z".to_string()), t0).err(),
            Some(AdmissionRefusal::SignatureBudgetHost)
        );
    }

    #[test]
    fn expired_idle_peers_are_pruned_globally_but_active_owners_stay() {
        let g = gate();
        let t0 = Instant::now();
        for i in 0..50 {
            let p = PeerId::new(format!("p{i}"));
            g.try_start_frame(&p, t0).unwrap();
        }
        let held = g
            .try_signature_job(&PeerId::new("owner".to_string()), t0)
            .unwrap();
        assert_eq!(g.intake_peers_tracked(), 51);
        // A later call by an unrelated peer sweeps every expired idle entry.
        let later = t0 + FRAME_WINDOW;
        g.try_start_frame(&PeerId::new("fresh".to_string()), later)
            .unwrap();
        // `owner` holds an active signature permit: retained. `fresh` is live.
        assert_eq!(g.intake_peers_tracked(), 2);
        drop(held);
        let much_later = later + FRAME_WINDOW;
        g.try_start_frame(&PeerId::new("fresh2".to_string()), much_later)
            .unwrap();
        assert_eq!(g.intake_peers_tracked(), 1);
    }

    #[test]
    fn per_source_is_capped_at_min_global_and_eight() {
        assert!(HandshakeLimits::new(64, 9).is_err());
        assert!(HandshakeLimits::new(64, 8).is_ok());
        assert!(HandshakeLimits::new(4, 5).is_err());
        assert!(HandshakeLimits::from_config(None, Some(9)).is_err());
        assert_eq!(
            HandshakeLimits::from_config(Some(4), None)
                .unwrap()
                .per_source(),
            4
        );
    }

    #[test]
    fn ordinary_dials_budget_per_destination() {
        let g = gate();
        let a = PeerId::new("a".to_string());
        let b = PeerId::new("b".to_string());
        let t0 = Instant::now();
        for _ in 0..100 {
            g.try_charge_dial(&a, t0).unwrap();
        }
        assert_eq!(
            g.try_charge_dial(&a, t0).err(),
            Some(AdmissionRefusal::DialDestinationBudget)
        );
        assert!(g.try_charge_dial(&b, t0).is_ok());
        assert!(g.try_charge_dial(&a, t0 + DIAL_WINDOW).is_ok());
    }

    #[test]
    fn courier_slots_are_one_per_peer_four_per_host_and_release() {
        let g = gate();
        let a = PeerId::new("a".to_string());
        let s = g.try_acquire_courier(&a).unwrap();
        assert_eq!(
            g.try_acquire_courier(&a).err(),
            Some(AdmissionRefusal::CourierActivePeer)
        );
        let mut held = vec![s];
        for i in 0..3 {
            held.push(
                g.try_acquire_courier(&PeerId::new(format!("p{i}")))
                    .unwrap(),
            );
        }
        assert_eq!(
            g.try_acquire_courier(&PeerId::new("z".to_string())).err(),
            Some(AdmissionRefusal::CourierActiveHost)
        );
        held.clear();
        assert_eq!(g.courier_active(), 0);
    }
}
