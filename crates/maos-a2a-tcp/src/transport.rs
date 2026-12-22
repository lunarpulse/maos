//! `TcpA2ATransport` — the live cross-Host `A2ATransport` impl (Story 8.6).
//!
//! A real TCP listener/dialer with operator-managed mTLS (TOFU-pinning cert
//! verification via [`crate::verifier::TofuPinningVerifier`]), length-delimited
//! JSON-RPC framing over the socket (4-byte BE `u32` length prefix, 1 MiB cap),
//! handshake retry on cert-class failures, and bounded intake/idle timeouts that
//! abort the per-connection task rather than racing a dangling future (AC-T7 —
//! the gap Story 8.5 deferred twice).
//!
//! All validation reuses `maos_a2a_core::router::A2ARouterCore` byte-for-byte
//! (AC-A6): `prepare_outbound` (allowlist + TOFU + clock tick), `handle_intake`
//! (receiver-side checks), `interpret_response`. This crate adds ONLY the wire.

use crate::config::{clone_key, TcpA2AConfig};
use crate::error::TcpTransportError;
use crate::rotation_limits::{AdmissionRefusal, CourierSlot, HandshakeLimits, TransportAdmission};
use crate::san::SanPolicy;
use crate::verifier::{typed_rejection, RejectKind, TlsRejection};
use crate::verifier::{TofuPinningVerifier, TrustPosture, VerifyDirection};
use async_trait::async_trait;
use futures_util::{FutureExt, SinkExt, StreamExt};
use maos_a2a_core::identity::{PeerCertFingerprint, PeerId};
use maos_a2a_core::router::{A2APeerRouter, A2ARouterCore, A2ATransport};
use maos_a2a_core::transport::json_rpc::CODE_INTERNAL;
use maos_a2a_core::transport::json_rpc::{CODE_FRAME_TOO_LARGE, CODE_TIMEOUT, METHOD_J1_ORPHAN};
use maos_a2a_core::{
    A2AError, A2AJsonRpcRequest, A2AJsonRpcResponse, A2APeerConfig, CohortManifestGate,
    ConsentRuptureSink, DigestReadPort, HaltReceiptObserver, HandshakeRetryPolicy,
    InMemoryTofuPinStore, PeerRefusalDirection, TofuPinStore,
};
use maos_domain::frame::IacFrame;
use maos_domain::outbound::{
    OutboundPolicy, ResolveFailed, ResolveHost, StreamPolicy, VettedAddrs,
};
use maos_domain::outbound_declaration::{Endpoint, Scheme};
use maos_spirit_abi::identity::HostId;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::{ClientConfig, ServerConfig};
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio_rustls::{TlsAcceptor, TlsConnector};
use tokio_util::bytes::Bytes;
use tokio_util::codec::{Framed, LengthDelimitedCodec};

/// 1 MiB length-delimited frame cap (AC-A4 / AC-T8).
pub const MAX_FRAME_LEN: usize = 1024 * 1024;

/// Build the length-delimited codec: 4-byte big-endian `u32` length prefix,
/// explicit 1 MiB `max_frame_length`. This is the ONLY message-boundary
/// mechanism (AC-A4 — no newline/EOF fallback exists anywhere).
pub fn length_delimited_codec() -> LengthDelimitedCodec {
    LengthDelimitedCodec::builder()
        .length_field_length(4)
        .max_frame_length(MAX_FRAME_LEN)
        .new_codec()
}

/// Injectable timeouts (H5). `test_profile()` keeps timeout-path tests `< 2s`.
#[derive(Debug, Clone, Copy)]
pub struct TcpTimeouts {
    pub handshake: Duration,
    /// Max wall to receive one complete inbound frame (slow-loris bound, AC-T7).
    pub intake: Duration,
    /// Max idle wall between frames on an established connection.
    pub idle: Duration,
}

impl TcpTimeouts {
    /// Production defaults (handshake default 30s per AC-A5).
    pub fn production(handshake: Duration) -> Self {
        Self {
            handshake,
            intake: Duration::from_secs(30),
            idle: Duration::from_secs(60),
        }
    }

    /// Test profile — all ≤ 250ms so timeout-path tests complete `< 2s` (H5).
    pub fn test_profile() -> Self {
        Self {
            handshake: Duration::from_millis(250),
            intake: Duration::from_millis(250),
            idle: Duration::from_millis(250),
        }
    }
}

/// Drop guard (H6) — aborts the accept loop AND every per-connection task when
/// the transport is dropped, so the bound port is promptly re-bindable.
struct ServeGuard {
    accept: JoinHandle<()>,
    conns: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl Drop for ServeGuard {
    fn drop(&mut self) {
        self.accept.abort();
        if let Ok(mut conns) = self.conns.lock() {
            for h in conns.drain(..) {
                h.abort();
            }
        }
    }
}

/// Live cross-Host TCP/mTLS transport endpoint (serves + dials).
pub struct TcpA2ATransport {
    core: Arc<A2ARouterCore>,
    pins: Arc<InMemoryTofuPinStore>,
    /// The ONE identity cell: serving, every new dial and self-identity read the
    /// same immutable generation from it (R3). Its only runtime writer is
    /// [`Self::publish_identity`], which accepts only a core `PublicationPermit`
    /// minted by the authority bound at bind. Real `route_outbound` dials build
    /// a PER-PEER scoped config from the selected generation (review patch P1)
    /// via [`Self::scoped_client_config`]; no unscoped config is retained.
    identity: Arc<IdentityCell>,
    san: SanPolicy,
    admission: Arc<TransportAdmission>,
    posture: TrustPosture,
    validation_time: Option<UnixTime>,
    /// The state owner's own peer id; the SPIFFE SAN of every own identity is
    /// checked against it under `peer_san = "required"`.
    local_peer_id: Option<PeerId>,
    local_addr: SocketAddr,
    own_boot_nonce: u64,
    timeouts: TcpTimeouts,
    retry_policy: HandshakeRetryPolicy,
    intake_entered: Arc<AtomicUsize>,
    active_connections: Arc<AtomicUsize>,
    last_dial_attempts: Arc<AtomicUsize>,
    /// Server-side observation of the LAST decoded inbound request's
    /// `(boot_nonce, lamport)` — `route_outbound` discards the ACK, so AC-T1's
    /// wire round-trip oracles read this instead.
    last_intake: Arc<Mutex<Option<(u64, u64)>>>,
    /// Story 14-2a review — the supervised-boundary policy for a panic
    /// escaping a per-connection task (fail-stop in production; the Observe
    /// seam exists so tests never abort the shared test runner). Read per
    /// connection at accept time, so `install_connection_panic_policy`
    /// governs connections accepted after it.
    panic_policy: Arc<Mutex<ConnectionPanicPolicy>>,
    /// The `cohort` class's allowance: a peer at a private or loopback address is dialed only
    /// when declared (`cohort=tls://addr:port`), and only through the addresses vetting
    /// admitted (Story 35.3). Strict until [`Self::with_outbound`].
    outbound: StreamPolicy,
    // (publication is gated by the authority bound in `identity`)
    _serve_guard: Arc<ServeGuard>,
}

/// A peer's dial address and the vetted addresses its connect is limited to.
type DialTarget = Result<(SocketAddr, VettedAddrs), TcpTransportError>;

/// A cohort peer endpoint is a literal address, so no name is ever resolved.
struct LiteralOnly;

impl ResolveHost for LiteralOnly {
    fn resolve(&self, _host: &str, _port: u16) -> Result<Vec<IpAddr>, ResolveFailed> {
        Err(ResolveFailed)
    }
}

/// The dial address of a peer's `tls://<ip>:<port>` endpoint: the one parser the transport dials
/// with, so a check made before boot (`maos preflight --upgrade`) admits exactly what a dial does.
///
/// # Errors
/// [`TcpTransportError::Config`] when the scheme is not `tls://` or the rest is not a socket
/// address (a host name is not one).
pub fn peer_endpoint_addr(endpoint: &str) -> Result<SocketAddr, TcpTransportError> {
    let rest = endpoint
        .strip_prefix("tls://")
        .ok_or_else(|| TcpTransportError::Config(format!("endpoint must be tls://: {endpoint}")))?;
    rest.parse::<SocketAddr>()
        .map_err(|e| TcpTransportError::Config(format!("bad endpoint addr '{rest}': {e}")))
}

/// The dial policy of the `cohort` class: `base` (strict in production) widened by the
/// operator's `cohort=tls://addr:port` declarations.
#[must_use]
pub fn cohort_outbound(base: OutboundPolicy, declared: Arc<[Endpoint]>) -> StreamPolicy {
    StreamPolicy::new(
        maos_domain::outbound::Allowance::new(base, declared),
        Arc::new(LiteralOnly),
    )
}

/// How a dial is classified for admission. Only [`TcpA2ATransport`] constructs
/// this; the courier variant requires a [`CourierSlot`], so no frame content can
/// select it.
enum DialClass<'a> {
    Ordinary,
    Courier(&'a CourierSlot),
}

/// The generation actually selected for one send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialGeneration {
    pub id: u64,
    pub fingerprint: PeerCertFingerprint,
}

/// Result of one send with its conversation-verdict boundary and the generation
/// the Send decision actually used (`None` only before a generation could be
/// selected).
#[derive(Debug)]
pub struct DialOutcome {
    pub result: Result<(), A2AError>,
    /// A decoded peer ACK/NACK reached the caller (see `route_outbound_observed`).
    pub response_decoded: bool,
    /// At least one physical attempt passed its start check, so bytes may have reached a
    /// socket. `false` is the typed "nothing could have been written" send stage (local
    /// validation, pin verification, an attempt refused before its socket started).
    pub send_started: bool,
    pub generation: Option<DialGeneration>,
}

/// One failed dial round: the classified error plus the verifier's typed
/// rejection when the handshake produced one.
struct DialFailure {
    error: TcpTransportError,
    rejection: Option<TlsRejection>,
    /// The core's refusal at the physical send start, when that is the cause.
    refusal: Option<A2AError>,
}

impl From<TcpTransportError> for DialFailure {
    fn from(error: TcpTransportError) -> Self {
        Self {
            error,
            rejection: None,
            refusal: None,
        }
    }
}

/// Story 23.7 / R3 construction options. `Default` is the legacy flat
/// behavior: SAN off, 64/8 handshake limits, boot identity loaded from the
/// config paths, no arbiter, no refusal sink.
#[derive(Default)]
pub struct TransportOptions {
    /// `peer_san` policy (`Off` default).
    pub san: SanPolicy,
    /// Handshake ceiling (default 64 global / 8 per source; downward only).
    pub handshake: HandshakeLimits,
    /// Boot identity already loaded and checked by the caller; when `Some`, the
    /// config's PEM paths are NOT read again.
    pub boot_identity: Option<PreparedIdentity>,
    /// Cohort admission arbiter, installed on the router before the listener
    /// accepts a connection.
    pub arbiter: Option<Arc<dyn maos_a2a_core::cohort::CohortAdmissionArbiter>>,
    /// Bounded receiver for listener refusals, in place of per-attempt listener
    /// journal rows. Dial refusals retain their individual journal evidence.
    pub refusal_sink: Option<Arc<dyn RefusalSink>>,
    /// The state's admission authority (`state.authority()`), bound into the
    /// identity cell at bind. Without it no runtime publication is possible.
    pub authority: Option<Arc<maos_a2a_core::cohort::AdmissionAuthority>>,
    /// The state owner's own peer id. Required for the boot identity check
    /// when `san` is `Required` (its SPIFFE SAN must name this peer).
    pub local_peer_id: Option<PeerId>,
}

/// Re-tries of a courier start refused only because a pin-lifecycle writer held the stable-pin
/// fence, and the pause between them (at most about half a second in total).
const PIN_FENCE_START_RETRIES: u32 = 100;
const PIN_FENCE_START_BACKOFF: Duration = Duration::from_millis(5);

/// Synchronous courier start check run at each physical connect start. It must
/// not block or await; `Err` is a typed refusal that makes no socket.
pub type CourierStartCheck<'a> =
    (dyn Fn() -> Result<(), maos_a2a_core::error::A2AError> + Send + Sync + 'a);

impl TcpA2ATransport {
    /// Bind the listener, build both TLS configs, and spawn the accept loop.
    ///
    /// `peer_configs` carry the ADR-012 allowlists + dial endpoints (from the
    /// existing `A2AConfig`); `tcp_config` carries the certs/pins/listen address.
    /// Both share ONE `InMemoryTofuPinStore` (the engine's TOFU source and the
    /// verifier's sync pin source are the same `Arc`).
    pub async fn bind(
        tcp_config: TcpA2AConfig,
        peer_configs: Vec<A2APeerConfig>,
        own_boot_nonce: u64,
        timeouts: TcpTimeouts,
        retry_policy: HandshakeRetryPolicy,
        validation_time: Option<UnixTime>,
        consent_now_ns: Option<u64>,
    ) -> Result<Self, TcpTransportError> {
        Self::bind_with_cohort_manifest_gate(
            tcp_config,
            peer_configs,
            own_boot_nonce,
            timeouts,
            retry_policy,
            validation_time,
            consent_now_ns,
            None,
        )
        .await
    }

    /// Cohort-enabled construction path (gate only). Delegates to
    /// [`Self::bind_with_cohort_wiring`] with no halt-receipt observer — the
    /// existing callers stay byte-for-byte unchanged (Story 12.3 avoids the
    /// 6-caller `bind` churn P7a flagged by adding a NEW wiring fn instead).
    #[allow(clippy::too_many_arguments)]
    pub async fn bind_with_cohort_manifest_gate(
        tcp_config: TcpA2AConfig,
        peer_configs: Vec<A2APeerConfig>,
        own_boot_nonce: u64,
        timeouts: TcpTimeouts,
        retry_policy: HandshakeRetryPolicy,
        validation_time: Option<UnixTime>,
        consent_now_ns: Option<u64>,
        cohort_manifest_gate: Option<Arc<dyn CohortManifestGate>>,
    ) -> Result<Self, TcpTransportError> {
        Self::bind_with_cohort_wiring(
            tcp_config,
            peer_configs,
            own_boot_nonce,
            timeouts,
            retry_policy,
            validation_time,
            consent_now_ns,
            cohort_manifest_gate,
            None,
        )
        .await
    }

    /// Story 12.3 — cohort-enabled construction path wiring BOTH the manifest
    /// gate and the halt-receipt presence observer. Delegates to
    /// [`Self::bind_with_cohort_wiring_and_digest`] with no digest-read port —
    /// existing callers stay byte-for-byte unchanged (Story 12.4a avoids caller
    /// churn by adding a NEW wiring fn, mirroring 12.3's P7a discipline).
    #[allow(clippy::too_many_arguments)]
    pub async fn bind_with_cohort_wiring(
        tcp_config: TcpA2AConfig,
        peer_configs: Vec<A2APeerConfig>,
        own_boot_nonce: u64,
        timeouts: TcpTimeouts,
        retry_policy: HandshakeRetryPolicy,
        validation_time: Option<UnixTime>,
        consent_now_ns: Option<u64>,
        cohort_manifest_gate: Option<Arc<dyn CohortManifestGate>>,
        halt_receipt_observer: Option<Arc<dyn HaltReceiptObserver>>,
    ) -> Result<Self, TcpTransportError> {
        Self::bind_with_cohort_wiring_and_digest(
            tcp_config,
            peer_configs,
            own_boot_nonce,
            timeouts,
            retry_policy,
            validation_time,
            consent_now_ns,
            cohort_manifest_gate,
            halt_receipt_observer,
            None,
            None,
        )
        .await
    }

    /// Story 12.4a — cohort-enabled construction path wiring the manifest gate,
    /// the halt-receipt observer, AND the digest-read correlation port.
    /// Delegates to [`Self::bind_with_cohort_wiring_and_crossing`] with no
    /// cross-team crossing applier — existing callers stay byte-for-byte
    /// unchanged (Story 13.6b keeps 12.4a's P7a no-caller-churn discipline).
    #[allow(clippy::too_many_arguments)]
    pub async fn bind_with_cohort_wiring_and_digest(
        tcp_config: TcpA2AConfig,
        peer_configs: Vec<A2APeerConfig>,
        own_boot_nonce: u64,
        timeouts: TcpTimeouts,
        retry_policy: HandshakeRetryPolicy,
        validation_time: Option<UnixTime>,
        consent_now_ns: Option<u64>,
        cohort_manifest_gate: Option<Arc<dyn CohortManifestGate>>,
        halt_receipt_observer: Option<Arc<dyn HaltReceiptObserver>>,
        digest_read_port: Option<Arc<dyn DigestReadPort>>,
        rupture_sink: Option<Arc<dyn ConsentRuptureSink>>,
    ) -> Result<Self, TcpTransportError> {
        Self::bind_with_cohort_wiring_and_crossing(
            tcp_config,
            peer_configs,
            own_boot_nonce,
            timeouts,
            retry_policy,
            validation_time,
            consent_now_ns,
            cohort_manifest_gate,
            halt_receipt_observer,
            digest_read_port,
            rupture_sink,
            None,
        )
        .await
    }

    /// Story 13.6b — cohort-enabled construction path that ALSO wires the
    /// cross-team crossing applier. Every port is installed via the named
    /// `A2ARouterCore` builders (no adjacent-`Arc` positional transposition
    /// footgun, P7b) BEFORE the core is wrapped and the accept loop spawns, so
    /// no inbound connection observes a legacy policy / observation /
    /// correlation / applier window (P7c). In production the gate, observer,
    /// and digest port are the SAME `CohortManifestState` (`state.clone()`);
    /// the crossing applier is the composition root's store-owning adapter.
    #[allow(clippy::too_many_arguments)]
    pub async fn bind_with_cohort_wiring_and_crossing(
        tcp_config: TcpA2AConfig,
        peer_configs: Vec<A2APeerConfig>,
        own_boot_nonce: u64,
        timeouts: TcpTimeouts,
        retry_policy: HandshakeRetryPolicy,
        validation_time: Option<UnixTime>,
        consent_now_ns: Option<u64>,
        cohort_manifest_gate: Option<Arc<dyn CohortManifestGate>>,
        halt_receipt_observer: Option<Arc<dyn HaltReceiptObserver>>,
        digest_read_port: Option<Arc<dyn DigestReadPort>>,
        rupture_sink: Option<Arc<dyn ConsentRuptureSink>>,
        crossing_port: Option<Arc<dyn maos_a2a_core::CrossTeamCrossingPort>>,
    ) -> Result<Self, TcpTransportError> {
        Self::bind_with_intake_sink(
            tcp_config,
            peer_configs,
            own_boot_nonce,
            timeouts,
            retry_policy,
            validation_time,
            consent_now_ns,
            cohort_manifest_gate,
            halt_receipt_observer,
            digest_read_port,
            rupture_sink,
            crossing_port,
            None,
            None,
        )
        .await
    }

    /// j1-crosshost-2b AC1.2 — the SIXTH optional seam, and the one that makes a
    /// receiving Host act on a frame instead of acknowledging and discarding it.
    ///
    /// Before this existed, **zero** `install_intake_sink` calls lived anywhere in
    /// `crates/maos-a2a-tcp/src/`. A real daemon authenticated the peer, bound the
    /// wire identity, ran TOFU, checked the boot nonce, evaluated consent, advanced
    /// the Lamport clock and ACKed `delivered: true` — then dropped the frame,
    /// because `A2ARouterCore::intake_sink` was `None` and the doc on
    /// `install_intake_sink` called it a "test-only hook" (G1). The whole receiving
    /// mechanism was one missing call and a consumer behind it.
    ///
    /// The sink is installed **beside `install_rupture_sink`, before
    /// `TcpListener::bind`** — deliberately, not incidentally. `install_intake_sink`
    /// is already filed as racy against in-flight frames
    /// (`deferred-work.md:309-314`); installing before the listener exists is the
    /// ordering under which no inbound connection can observe a sink-less router
    /// (Trap 17, and the same P7c discipline 13.6b applied to its ports).
    #[allow(clippy::too_many_arguments)]
    pub async fn bind_with_intake_sink(
        tcp_config: TcpA2AConfig,
        peer_configs: Vec<A2APeerConfig>,
        own_boot_nonce: u64,
        timeouts: TcpTimeouts,
        retry_policy: HandshakeRetryPolicy,
        validation_time: Option<UnixTime>,
        consent_now_ns: Option<u64>,
        cohort_manifest_gate: Option<Arc<dyn CohortManifestGate>>,
        halt_receipt_observer: Option<Arc<dyn HaltReceiptObserver>>,
        digest_read_port: Option<Arc<dyn DigestReadPort>>,
        rupture_sink: Option<Arc<dyn ConsentRuptureSink>>,
        crossing_port: Option<Arc<dyn maos_a2a_core::CrossTeamCrossingPort>>,
        intake_sink: Option<tokio::sync::mpsc::Sender<IacFrame>>,
        // Story 21-3 — the durable pin file; `Some` only from the daemon root.
        pin_persistence: Option<Arc<dyn maos_a2a_core::tofu::PinPersistence>>,
    ) -> Result<Self, TcpTransportError> {
        Self::bind_with_options(
            tcp_config,
            peer_configs,
            own_boot_nonce,
            timeouts,
            retry_policy,
            validation_time,
            consent_now_ns,
            cohort_manifest_gate,
            halt_receipt_observer,
            digest_read_port,
            rupture_sink,
            crossing_port,
            intake_sink,
            pin_persistence,
            TransportOptions::default(),
        )
        .await
    }

    /// Story 23.7 / R3 — [`Self::bind_with_intake_sink`] plus the R3 options:
    /// the SAN policy, the handshake ceiling, an already-prepared boot identity,
    /// the cohort admission arbiter (installed on the router BEFORE the listener
    /// accepts) and the refusal sink.
    #[allow(clippy::too_many_arguments)]
    pub async fn bind_with_options(
        tcp_config: TcpA2AConfig,
        peer_configs: Vec<A2APeerConfig>,
        own_boot_nonce: u64,
        timeouts: TcpTimeouts,
        retry_policy: HandshakeRetryPolicy,
        validation_time: Option<UnixTime>,
        consent_now_ns: Option<u64>,
        cohort_manifest_gate: Option<Arc<dyn CohortManifestGate>>,
        halt_receipt_observer: Option<Arc<dyn HaltReceiptObserver>>,
        digest_read_port: Option<Arc<dyn DigestReadPort>>,
        rupture_sink: Option<Arc<dyn ConsentRuptureSink>>,
        crossing_port: Option<Arc<dyn maos_a2a_core::CrossTeamCrossingPort>>,
        intake_sink: Option<tokio::sync::mpsc::Sender<IacFrame>>,
        pin_persistence: Option<Arc<dyn maos_a2a_core::tofu::PinPersistence>>,
        options: TransportOptions,
    ) -> Result<Self, TcpTransportError> {
        Self::bind_with_options_inner(
            tcp_config,
            peer_configs,
            own_boot_nonce,
            timeouts,
            retry_policy,
            validation_time,
            consent_now_ns,
            cohort_manifest_gate,
            halt_receipt_observer,
            digest_read_port,
            rupture_sink,
            crossing_port,
            intake_sink,
            pin_persistence,
            options,
            true,
        )
        .await
    }

    /// TEST-SUPPORT SEAM — [`Self::bind`] WITHOUT the own-identity validity
    /// check, so a test can give one node a deliberately expired / not-yet-valid
    /// / wrong-CA leaf and prove the PEER-side (or chain-layer) rejection, which
    /// the strict bind would otherwise pre-empt. Exists only in debug builds
    /// with the `test-unvalidated-own-identity` feature (enabled solely by this
    /// crate's own dev-dependency, like `legacy-test-identity-swap`), so no
    /// release-linkable caller exists; no field of [`TransportOptions`] or
    /// production config can reach it, and the strict path always passes
    /// `validate_own_identity = true`.
    #[cfg(all(debug_assertions, feature = "test-unvalidated-own-identity"))]
    #[doc(hidden)]
    pub async fn bind_unvalidated_own_identity_for_tests(
        tcp_config: TcpA2AConfig,
        peer_configs: Vec<A2APeerConfig>,
        own_boot_nonce: u64,
        timeouts: TcpTimeouts,
        retry_policy: HandshakeRetryPolicy,
        validation_time: Option<UnixTime>,
        consent_now_ns: Option<u64>,
    ) -> Result<Self, TcpTransportError> {
        Self::bind_with_options_inner(
            tcp_config,
            peer_configs,
            own_boot_nonce,
            timeouts,
            retry_policy,
            validation_time,
            consent_now_ns,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            TransportOptions::default(),
            false,
        )
        .await
    }

    /// TEST-SUPPORT SEAM — [`Self::bind_with_cohort_manifest_gate`] WITHOUT the
    /// own-identity validity check, for a mesh node that is deliberately given
    /// an expired / not-yet-valid / wrong-CA serving leaf (the planted
    /// cert-rotation-race adversary). Same availability and containment as
    /// [`Self::bind_unvalidated_own_identity_for_tests`]: debug builds with the
    /// `test-unvalidated-own-identity` feature only; the strict path always
    /// passes `validate_own_identity = true`.
    #[cfg(all(debug_assertions, feature = "test-unvalidated-own-identity"))]
    #[doc(hidden)]
    #[allow(clippy::too_many_arguments)]
    pub async fn bind_with_cohort_manifest_gate_unvalidated_own_identity_for_tests(
        tcp_config: TcpA2AConfig,
        peer_configs: Vec<A2APeerConfig>,
        own_boot_nonce: u64,
        timeouts: TcpTimeouts,
        retry_policy: HandshakeRetryPolicy,
        validation_time: Option<UnixTime>,
        consent_now_ns: Option<u64>,
        cohort_manifest_gate: Option<Arc<dyn CohortManifestGate>>,
    ) -> Result<Self, TcpTransportError> {
        Self::bind_with_options_inner(
            tcp_config,
            peer_configs,
            own_boot_nonce,
            timeouts,
            retry_policy,
            validation_time,
            consent_now_ns,
            cohort_manifest_gate,
            None,
            None,
            None,
            None,
            None,
            None,
            TransportOptions::default(),
            false,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn bind_with_options_inner(
        tcp_config: TcpA2AConfig,
        peer_configs: Vec<A2APeerConfig>,
        own_boot_nonce: u64,
        timeouts: TcpTimeouts,
        retry_policy: HandshakeRetryPolicy,
        validation_time: Option<UnixTime>,
        consent_now_ns: Option<u64>,
        cohort_manifest_gate: Option<Arc<dyn CohortManifestGate>>,
        halt_receipt_observer: Option<Arc<dyn HaltReceiptObserver>>,
        digest_read_port: Option<Arc<dyn DigestReadPort>>,
        rupture_sink: Option<Arc<dyn ConsentRuptureSink>>,
        crossing_port: Option<Arc<dyn maos_a2a_core::CrossTeamCrossingPort>>,
        intake_sink: Option<tokio::sync::mpsc::Sender<IacFrame>>,
        pin_persistence: Option<Arc<dyn maos_a2a_core::tofu::PinPersistence>>,
        options: TransportOptions,
        validate_own_identity: bool,
    ) -> Result<Self, TcpTransportError> {
        // j1-crosshost-2b §A6 review P8 (AC4.1) — the cross-host path REFUSES the
        // `boot_nonce = 0` sentinel. Loopback stamps it to skip restart detection
        // (`crates/maos-a2a/src/adapter.rs`); carrying that habit onto TCP would
        // ship the first cross-host wire with `router.rs`'s
        // `if request.boot_nonce != 0` restart check structurally dead — the exact
        // escape AC4.1 forbids. Checked FIRST, before any identity work, so the
        // refusal is reachable by a unit test with no certs.
        if own_boot_nonce == 0 {
            return Err(TcpTransportError::Config(
                "cross-host transport refuses boot_nonce = 0 — the loopback sentinel \
                 would disable NFR-Rel-6 restart detection on a live wire"
                    .to_string(),
            ));
        }
        for pin in &tcp_config.peer_pins {
            if pin.boot_nonce == 0 {
                return Err(TcpTransportError::Config(format!(
                    "peer pin '{}' carries boot_nonce = 0 — the loopback sentinel is \
                     not a valid cross-host pin; NFR-Rel-6 restart detection would be dead",
                    pin.peer_id
                )));
            }
        }
        let pins = tcp_config.build_pin_store(pin_persistence).await?;
        let posture = tcp_config.trust_posture()?;
        // ONE identity generation: loaded once (or handed in prepared) and used
        // for the boot checks, the serving resolver, every dial and self-identity.
        let TransportOptions {
            san,
            handshake,
            boot_identity,
            arbiter,
            refusal_sink,
            authority,
            local_peer_id,
        } = options;
        let boot = match boot_identity {
            Some(prepared) => prepared,
            None => {
                let (chain, key) = tcp_config.load_identity()?;
                PreparedIdentity::from_der(chain, key)?
            }
        };
        // Local bind validation, once, on the bytes that will be served and
        // dialed: both key usages and (under `required`) the SPIFFE SAN of the
        // state owner's own peer id.
        if validate_own_identity {
            validate_local_identity(
                &boot.generation,
                &posture,
                &san,
                local_peer_id.as_ref(),
                validation_time,
            )?;
        }
        let boot_leaf_fp = boot.generation.leaf_fp.clone();
        let identity = Arc::new(IdentityCell::new(boot.generation, authority)?);
        let admission = TransportAdmission::new(handshake);

        // Story 8.9 / AC6.2 (G5a) — `try_new` HARD-FAILS on a duplicate `peer_id`
        // instead of the prior silent "last wins" overwrite; surface it to the
        // operator as a config error.
        for cfg in &peer_configs {
            cfg.validate()
                .map_err(|e| TcpTransportError::Config(e.to_string()))?;
        }
        let mut core_inner =
            A2ARouterCore::try_new(peer_configs, pins.clone() as Arc<dyn TofuPinStore>)
                .map_err(|e| TcpTransportError::Config(e.to_string()))?;
        // Story 13.6a (review P1) — this endpoint's own leaf fingerprint, from
        // the SAME identity chain the server/client configs below present on
        // the wire. The Send-seam team declaration is gated on it equalling the
        // local host's signed `CohortMember.fingerprint`.
        core_inner = core_inner.with_local_leaf_fingerprint(boot_leaf_fp.clone());
        core_inner = core_inner.with_local_leaf_source(identity.clone());
        if let Some(arbiter) = arbiter {
            core_inner = core_inner.with_cohort_admission_arbiter(arbiter);
        }
        // C5 — the production signature-job gate, on this endpoint's own admission state, so a
        // framed manifest Push is admitted (1/peer, 4/host active; 2/peer, 8/host per 15 s)
        // before the arbiter can verify a signature.
        core_inner = core_inner.with_signature_job_gate(Arc::new(
            crate::rotation_limits::TransportSignatureGate::new(admission.clone())
                .with_refusal_sink(refusal_sink.clone()),
        ));
        // Story 8.8 — the live wire is genuine cross-Host → fail-closed is
        // unconditional in `A2ARouterCore` (Option 2, no toggle). Unclassified
        // frames are denied with CODE_CONSENT_UNCLASSIFIED (-32009).
        if let Some(t) = consent_now_ns {
            core_inner = core_inner.with_pinned_consent_clock(t);
        }
        if let Some(gate) = cohort_manifest_gate {
            core_inner = core_inner.with_cohort_manifest_gate(gate);
        }
        if let Some(observer) = halt_receipt_observer {
            core_inner = core_inner.with_halt_receipt_observer(observer);
        }
        if let Some(port) = digest_read_port {
            core_inner = core_inner.with_digest_read_port(port);
        }
        if let Some(port) = crossing_port {
            core_inner = core_inner.with_cross_team_crossing_port(port);
        }
        let core = Arc::new(core_inner);
        if let Some(sink) = rupture_sink {
            core.install_rupture_sink(sink).await;
        }
        // j1-crosshost-2b AC1.2 — install BEFORE `TcpListener::bind` below, for the
        // same reason `install_rupture_sink` is here: no inbound connection may ever
        // observe a sink-less router (Trap 17 / the P7c window).
        if let Some(sink) = intake_sink {
            core.install_intake_sink(sink).await;
        }

        let resolver = Arc::new(SwappableServingCert(identity.clone()));
        let server_config = Arc::new(server_config_with_resolver(
            resolver,
            pins.clone(),
            posture.clone(),
            validation_time,
            san.clone(),
        )?);
        // Prove the boot generation builds a dialing config; none is retained
        // (real dials scope one per peer from the selected generation, patch P1).
        {
            let boot = identity
                .current()
                .ok_or_else(|| TcpTransportError::Config("identity cell lock poisoned".into()))?;
            build_client_config_with_san(
                &boot.chain,
                &boot.key,
                pins.clone(),
                posture.clone(),
                None,
                validation_time,
                san.clone(),
            )?;
        }

        let listener = TcpListener::bind(tcp_config.listen_addr)
            .await
            .map_err(|e| TcpTransportError::Io(format!("bind {}: {e}", tcp_config.listen_addr)))?;
        let local_addr = listener
            .local_addr()
            .map_err(|e| TcpTransportError::Io(format!("local_addr: {e}")))?;
        // Story 21-3 — durable state is rewritten only after every fallible setup step.
        pins.flush().map_err(|e| {
            TcpTransportError::Config(format!("cannot write the durable pin file: {e}"))
        })?;

        let intake_entered = Arc::new(AtomicUsize::new(0));
        let active_connections = Arc::new(AtomicUsize::new(0));
        let last_intake: Arc<Mutex<Option<(u64, u64)>>> = Arc::new(Mutex::new(None));
        let conns: Arc<Mutex<Vec<JoinHandle<()>>>> = Arc::new(Mutex::new(Vec::new()));
        let panic_policy = Arc::new(Mutex::new(ConnectionPanicPolicy::FailStop));

        let gate = Arc::new(ListenerGate {
            admission: admission.clone(),
            san: san.clone(),
            sink: refusal_sink,
        });
        let accept = tokio::spawn(accept_loop(
            listener,
            TlsAcceptor::from(server_config.clone()),
            core.clone(),
            pins.clone(),
            timeouts,
            intake_entered.clone(),
            active_connections.clone(),
            last_intake.clone(),
            conns.clone(),
            panic_policy.clone(),
            gate,
        ));

        Ok(Self {
            core,
            pins,
            identity,
            san,
            admission,
            posture,
            validation_time,
            local_peer_id,
            local_addr,
            own_boot_nonce,
            timeouts,
            retry_policy,
            intake_entered,
            active_connections,
            last_dial_attempts: Arc::new(AtomicUsize::new(0)),
            last_intake,
            panic_policy,
            outbound: cohort_outbound(OutboundPolicy::strict(), Arc::from(Vec::new())),
            // (no separate authority handle: the cell is bound to the state's authority)
            _serve_guard: Arc::new(ServeGuard { accept, conns }),
        })
    }

    /// Install the `cohort` class's dial policy (see [`cohort_outbound`]). Call it on the value
    /// `bind*` returned, before the transport is shared.
    #[must_use]
    pub fn with_outbound(mut self, outbound: StreamPolicy) -> Self {
        self.outbound = outbound;
        self
    }

    /// Story 14-2a review — replace the connection-task panic policy. `bind`
    /// defaults to [`ConnectionPanicPolicy::FailStop`] (a panicking
    /// connection task terminates the daemon process); tests and embedders
    /// install [`ConnectionPanicPolicy::Observe`] instead so the supervised
    /// boundary is exercisable without aborting the host process. The policy
    /// is read per connection at accept time, so connections accepted after
    /// this call are governed by it.
    pub fn install_connection_panic_policy(&self, policy: ConnectionPanicPolicy) {
        if let Ok(mut guard) = self.panic_policy.lock() {
            *guard = policy;
        }
    }

    /// The shared engine. Tests drive intake through it directly, and the J1
    /// composition root reads it to reach the router's installed seams.
    ///
    /// **This doc said "for tests that drive intake directly" until
    /// j1-crosshost-2b** (G14.ii) — the same false test-only framing as the one on
    /// `A2ARouterCore::install_intake_sink`. A production intake consumer is wired
    /// through [`Self::bind_with_intake_sink`], which is the supported path;
    /// `core()` remains the general accessor and is not test-scoped.
    pub fn core(&self) -> Arc<A2ARouterCore> {
        self.core.clone()
    }

    /// Patch a peer's dial endpoint after bind (AC-T11 ephemeral-port mesh: bind
    /// all listeners `:0` first, then wire in each readback `SocketAddr`).
    pub fn set_peer_endpoint(&self, host_id: &HostId, endpoint: impl Into<String>) {
        self.core.set_peer_endpoint(host_id, endpoint);
    }

    /// The shared TOFU pin store (AC-T6/T11 post-conditions read it).
    pub fn pins(&self) -> Arc<InMemoryTofuPinStore> {
        self.pins.clone()
    }

    /// The generation the listener and every NEW dial currently select.
    /// Read-only: it exposes the public chain and fingerprint, never the key.
    pub fn current_identity(&self) -> Option<Arc<IdentityGeneration>> {
        self.identity.current()
    }

    /// The C5 admission gates (counters, signature-job admission, courier slots).
    pub fn admission(&self) -> &Arc<TransportAdmission> {
        &self.admission
    }

    /// Build and locally validate an identity off any lock from in-memory
    /// material: the key must match the leaf, the leaf must be valid for both
    /// `server_auth` and `client_auth` under this transport's trust posture,
    /// and under `peer_san = "required"` its SPIFFE SAN must name the local
    /// peer id. Only an identity prepared here can be published.
    pub fn prepare_identity(
        &self,
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
    ) -> Result<PreparedIdentity, TcpTransportError> {
        let mut prepared = PreparedIdentity::from_der(chain, key)?;
        validate_local_identity(
            &prepared.generation,
            &self.posture,
            &self.san,
            self.local_peer_id.as_ref(),
            self.validation_time,
        )?;
        prepared.local_validated = true;
        Ok(prepared)
    }

    /// [`Self::prepare_identity`] from a PEM chain and PKCS#8 key on disk
    /// (blocking file I/O — call from `spawn_blocking`). The runtime reload
    /// path: it loads the files once and validates exactly those bytes.
    pub fn prepare_identity_from_pem(
        &self,
        cert_chain: &std::path::Path,
        private_key: &std::path::Path,
    ) -> Result<PreparedIdentity, TcpTransportError> {
        let chain = crate::config::load_certs(cert_chain)?;
        if chain.is_empty() {
            return Err(TcpTransportError::Config(format!(
                "own_cert_chain {} contained no certificates",
                cert_chain.display()
            )));
        }
        self.prepare_identity(chain, crate::config::load_private_key(private_key)?)
    }

    /// Linearization point **L**: consume the core-minted one-use permit and
    /// exchange the one generation pointer. The permit's authority must be
    /// `Arc::ptr_eq` to the one bound at bind, and its fingerprint and
    /// `prepared_generation` must be exactly `prepared`'s. No I/O, TLS
    /// construction, allocation or await happens here; drop the returned
    /// [`DisplacedIdentity`] after releasing the manifest guard. A refusal
    /// hands `prepared` back so its key material is not destroyed under the
    /// caller's guard.
    pub fn publish_identity(
        &self,
        permit: maos_a2a_core::PublicationPermit<'_>,
        prepared: PreparedIdentity,
    ) -> Result<DisplacedIdentity, PublishRefusal> {
        let refuse = |error: &str, prepared: PreparedIdentity| PublishRefusal {
            error: TcpTransportError::Config(error.into()),
            prepared,
        };
        let Some(bound) = &self.identity.authority else {
            return Err(refuse(
                "no admission authority is bound to this transport: publication refused",
                prepared,
            ));
        };
        if !Arc::ptr_eq(bound, permit.authority()) {
            return Err(refuse(
                "publication permit was minted by another authority",
                prepared,
            ));
        }
        if !prepared.local_validated {
            return Err(refuse(
                "prepared identity was not locally validated by prepare_identity",
                prepared,
            ));
        }
        if prepared.generation.leaf_fp != *permit.fingerprint()
            || prepared.generation.id != permit.prepared_generation()
        {
            return Err(refuse(
                "prepared identity is not the generation this permit was minted for",
                prepared,
            ));
        }
        let PreparedIdentity { generation, .. } = prepared;
        match self.identity.exchange(generation) {
            Ok(displaced) => Ok(DisplacedIdentity(displaced)),
            Err((error, generation)) => Err(PublishRefusal {
                error,
                prepared: PreparedIdentity {
                    generation,
                    local_validated: true,
                },
            }),
        }
    }

    /// Story 14-2 / AC2.4 — LEGACY raw in-place generation swap, kept ONLY for
    /// the pre-R3 in-crate rotation scenes (`t_10_4b`, `t_14_2`) that still await
    /// migration to the prepare/permit/publish path. It exists only in debug
    /// builds with the `legacy-test-identity-swap` feature (enabled solely by this
    /// crate's own dev-dependency), so no release-linkable raw writer exists, and
    /// it refuses on any cell bound to an admission authority at bind — before
    /// any publication has happened.
    #[cfg(all(debug_assertions, feature = "legacy-test-identity-swap"))]
    pub fn swap_serving_cert(
        &self,
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
    ) -> Result<(), TcpTransportError> {
        if self.identity.authority.is_some() {
            return Err(TcpTransportError::Config(
                "identity cell is R3-bound: the raw swap is refused".into(),
            ));
        }
        let generation = Arc::new(IdentityGeneration::build(next_generation_id(), chain, key)?);
        match self.identity.exchange(generation) {
            Ok(displaced) => {
                drop(displaced);
                Ok(())
            }
            Err((error, _unused)) => Err(error),
        }
    }

    /// A client `ClientConfig` of the CURRENT generation + the TOFU verifier —
    /// tests use it to craft raw mTLS connections (AC-T2/7/8/9). Unscoped and
    /// generic, so it exists only under the same debug-only test feature as the
    /// legacy swap; the scoped daemon has no unmediated client-config read.
    #[cfg(all(debug_assertions, feature = "legacy-test-identity-swap"))]
    pub fn client_config(&self) -> Arc<ClientConfig> {
        let generation = self
            .identity
            .current()
            .expect("identity cell lock poisoned");
        Arc::new(
            build_client_config_with_san(
                &generation.chain,
                &generation.key,
                self.pins.clone(),
                self.posture.clone(),
                None,
                self.validation_time,
                self.san.clone(),
            )
            .expect("a bound identity builds a client config"),
        )
    }

    /// Count of frames that entered intake processing (AC-T3/T4 oracle == 0).
    pub fn intake_entered(&self) -> usize {
        self.intake_entered.load(Ordering::SeqCst)
    }

    /// Live per-connection gauge (AC-T7/T10 return-to-baseline oracle).
    pub fn active_connections(&self) -> usize {
        self.active_connections.load(Ordering::SeqCst)
    }

    /// Number of dial attempts on the LAST `route_outbound` (AC-T5 retry oracle).
    pub fn last_dial_attempts(&self) -> usize {
        self.last_dial_attempts.load(Ordering::SeqCst)
    }

    /// The LAST decoded inbound request's `(boot_nonce, lamport)` (AC-T1).
    pub fn last_intake_observed(&self) -> Option<(u64, u64)> {
        self.last_intake.lock().ok().and_then(|g| *g)
    }

    /// Resolve a peer's dial `SocketAddr` from its `tls://host:port` endpoint and vet it against
    /// the `cohort` allowance: no socket exists before this returns, and the dial goes only to
    /// the returned vetted addresses.
    fn dial_addr(&self, cfg: &A2APeerConfig) -> DialTarget {
        let addr = peer_endpoint_addr(&cfg.endpoint)?;
        let vetted = self
            .outbound
            .vet(Scheme::Tls, &addr.ip().to_string(), addr.port())
            .map_err(|refusal| TcpTransportError::OutboundRefused(refusal.code()))?;
        Ok((addr, vetted))
    }
    /// Build a dialing `ClientConfig` whose `ServerCertVerifier` is scoped to the
    /// EXPECTED peer (review patch P1), so a leaf pinned for a different peer
    /// cannot satisfy this dial. Built once per `route_outbound` call.
    ///
    /// **Story 14-2 / AC2.4.b — STANDING CONSTRAINT: never cache
    /// `ClientConfig` per peer.** Every dial MUST remain a full handshake.
    /// `ServerConfig` defaults issue TLS 1.3 tickets; a resumed handshake
    /// sends no Certificate message, so a cached `ClientConfig` would resume
    /// sessions across a cert rotation and NEVER re-run `TofuPinningVerifier`
    /// — the dialer would keep verifying the PRE-ROTATION leaf indefinitely.
    /// The next person optimising throughput will reach for exactly that
    /// cache; this comment is the tripwire.
    fn scoped_client_config(
        &self,
        expected: &PeerId,
        generation: &IdentityGeneration,
    ) -> Result<Arc<ClientConfig>, TcpTransportError> {
        Ok(Arc::new(build_client_config_with_san(
            &generation.chain,
            &generation.key,
            self.pins.clone(),
            self.posture.clone(),
            Some(expected.clone()),
            self.validation_time,
            self.san.clone(),
        )?))
    }

    /// One dial+handshake+send+recv round, returning the typed transport result
    /// or a classified failure (carrying the verifier's typed rejection, if any).
    /// `client_config` is the per-peer scoped dialing config (patch P1).
    ///
    /// `partition` is the operator-configured partition window for this peer
    /// (`j1-crosshost-2c` AC3.1/AC3.3). Every step that can block on a
    /// non-cooperating peer is bounded by it or by the injected handshake wall;
    /// nothing here waits on an OS backstop.
    async fn dial_once(
        &self,
        addr: SocketAddr,
        vetted: &VettedAddrs,
        request: &A2AJsonRpcRequest,
        send: &maos_a2a_core::cohort::SendAuthorization,
        client_config: &Arc<ClientConfig>,
        partition: Duration,
        check_start: &CourierStartCheck<'_>,
        courier: bool,
    ) -> Result<A2AJsonRpcResponse, DialFailure> {
        let connector = TlsConnector::from(client_config.clone());
        // AC3.1 — `TcpStream::connect` was a bare `.await`. Against a black-holed
        // address it hangs on the kernel's SYN-retry backstop (~130s on Linux),
        // far past any partition window an operator can configure.
        // Poll once under the shared effect ticket: construction is not
        // a socket start. For a courier, verify the precise queued generation
        // inside that same section. Neither guard crosses a pending connect.
        let refused = |refusal: maos_a2a_core::error::A2AError| DialFailure {
            error: TcpTransportError::Protocol(format!("send refused: {refusal}")),
            rejection: None,
            refusal: Some(refusal),
        };
        let connect = vetted.connect_tokio(Instant::now() + partition);
        tokio::pin!(connect);
        // A courier start that finds a pin-lifecycle writer mid-transition (the stable-pin
        // fence) is refused with a typed Busy and made no socket. That refusal is transient, and a
        // courier ticket cancelled by it is never requeued (the next trigger is a full interval
        // away), so the start is re-tried in a bounded number of short, separate attempts: the
        // fence is re-taken each time and never held across the sleep. A persistent Busy (a
        // poisoned lock) still ends as the same typed refusal.
        let mut contention_retries = 0u32;
        let first = loop {
            let attempt = std::future::poll_fn(|cx| {
                let result = send.start_send(|| {
                    let mut start = || {
                        check_start()?;
                        Ok(connect.as_mut().poll(cx))
                    };
                    if courier {
                        use maos_a2a_core::cohort::{
                            AdmissionDirection, ManifestRefusal, ManifestRefusalClass,
                        };
                        self.pins
                            .try_with_stable_pin_transitions(start)
                            .ok_or_else(|| A2AError::CohortAdmissionRefused {
                                direction: AdmissionDirection::Outbound,
                                refusal: ManifestRefusal::new(ManifestRefusalClass::Busy),
                            })?
                    } else {
                        start()
                    }
                });
                std::task::Poll::Ready(result.and_then(|started| started))
            })
            .await;
            let fence_busy = courier
                && contention_retries < PIN_FENCE_START_RETRIES
                && matches!(
                    &attempt,
                    Err(A2AError::CohortAdmissionRefused { refusal, .. })
                        if refusal.class == maos_a2a_core::cohort::ManifestRefusalClass::Busy
                );
            if !fence_busy {
                break attempt;
            }
            contention_retries += 1;
            tokio::time::sleep(PIN_FENCE_START_BACKOFF).await;
        };
        let connected = match first {
            Err(refusal) => return Err(refused(refusal)),
            Ok(std::task::Poll::Ready(result)) => result,
            Ok(std::task::Poll::Pending) => {
                match tokio::time::timeout(partition, connect.as_mut()).await {
                    Err(_) => {
                        return Err(TcpTransportError::PartitionTimeout {
                            phase: format!("connect {addr}"),
                            secs: partition.as_secs(),
                        }
                        .into())
                    }
                    Ok(result) => result,
                }
            }
        };
        let tcp = match connected {
            // The shared connect deadline is the partition window.
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                return Err(TcpTransportError::PartitionTimeout {
                    phase: format!("connect {addr}"),
                    secs: partition.as_secs(),
                }
                .into())
            }
            Err(e) => {
                return Err(TcpTransportError::ConnectFailed(format!("connect {addr}: {e}")).into())
            }
            Ok(s) => s,
        };
        let server_name = ServerName::IpAddress(addr.ip().into());

        let tls = match tokio::time::timeout(
            self.timeouts.handshake,
            connector.connect(server_name, tcp),
        )
        .await
        {
            Err(_) => return Err(TcpTransportError::Timeout("client handshake".into()).into()),
            Ok(Err(e)) => {
                // The class comes from the verifier's TYPED rejection; only an
                // error that carries none (alert, EOF, I/O) falls back to text.
                let rejection = typed_rejection(&e).cloned();
                let error = rejection
                    .as_ref()
                    .map(|r| r.error.clone())
                    .unwrap_or_else(|| TcpTransportError::classify_handshake(&e.to_string()));
                return Err(DialFailure {
                    error,
                    rejection,
                    refusal: None,
                });
            }
            Ok(Ok(s)) => s,
        };

        let mut framed = Framed::new(tls, length_delimited_codec());
        let body = serde_json::to_vec(request)
            .map_err(|e| TcpTransportError::Protocol(format!("serialize request: {e}")))?;
        // The irreversible send start: the core re-admits NOW (every dial attempt
        // included) and runs the synchronous, nonblocking handoff — `start_send`
        // into the fresh framed writer's buffer — while its shared ticket is held.
        // A refusal puts nothing on the wire. The ticket is released before the
        // awaited flush below.
        match send.start_send(|| framed.start_send_unpin(Bytes::from(body))) {
            Err(refusal) => {
                return Err(DialFailure {
                    error: TcpTransportError::Protocol(format!("send refused: {refusal}")),
                    rejection: None,
                    refusal: Some(refusal),
                })
            }
            Ok(Err(e)) => return Err(TcpTransportError::Io(format!("send: {e}")).into()),
            Ok(Ok(())) => {}
        }
        // AC3.1 — the flush was ALSO unbounded, and it is the CHEAPER real
        // partition: a peer that completes the handshake and then stops reading
        // fills the socket buffer and hangs `route_outbound` forever with NO OS
        // backstop at all.
        match tokio::time::timeout(partition, framed.flush()).await {
            Err(_) => {
                return Err(TcpTransportError::PartitionTimeout {
                    phase: "sending request".to_string(),
                    secs: partition.as_secs(),
                }
                .into())
            }
            Ok(Err(e)) => return Err(TcpTransportError::Io(format!("send: {e}")).into()),
            Ok(Ok(())) => {}
        }

        match tokio::time::timeout(partition, framed.next()).await {
            Err(_) => Err(TcpTransportError::PartitionTimeout {
                phase: "awaiting response".into(),
                secs: partition.as_secs(),
            }
            .into()),
            Ok(None) => {
                Err(TcpTransportError::Io("connection closed before response".into()).into())
            }
            Ok(Some(Err(e))) => Err(TcpTransportError::Io(format!("recv: {e}")).into()),
            Ok(Some(Ok(buf))) => serde_json::from_slice::<A2AJsonRpcResponse>(&buf).map_err(|e| {
                TcpTransportError::Protocol(format!("deserialize response: {e}")).into()
            }),
        }
    }

    /// Route one frame and report whether a decoded ACK/NACK response reached
    /// the caller. The boolean is the exact conversation-verdict boundary:
    /// local validation, handshake, timeout, and transport failures are
    /// `false`; every decoded peer response is `true`, regardless of its typed
    /// interpretation. An ORDINARY dial: it always charges the per-destination
    /// dial budget.
    pub async fn route_outbound_observed(
        &self,
        frame: IacFrame,
        peer: &HostId,
    ) -> (Result<(), A2AError>, bool) {
        let outcome = self
            .route_inner(frame, peer, DialClass::Ordinary, None)
            .await;
        (outcome.result, outcome.response_decoded)
    }

    /// As [`Self::route_outbound_observed`], additionally reporting the identity
    /// generation actually selected for this send (the one whose fingerprint the
    /// Send seam compared and whose chain every handshake attempt presented).
    pub async fn route_outbound_receipt(&self, frame: IacFrame, peer: &HostId) -> DialOutcome {
        self.route_inner(frame, peer, DialClass::Ordinary, None)
            .await
    }

    /// A courier dial. Classification is the possession of a [`CourierSlot`]
    /// minted by `admission().try_acquire_courier` for this very peer and this
    /// endpoint — never the frame's intent string. The slot is taken BY VALUE
    /// and held until the send completes, so two concurrent sends can never
    /// share one cap entry. It is bounded by the slot (1 active per peer, 4 per
    /// host) and does not draw on the ordinary dial budget.
    /// A synchronous check validates the queued ticket immediately before
    /// each physical socket start, including retries.
    pub async fn route_courier_outbound(
        &self,
        slot: CourierSlot,
        frame: IacFrame,
        peer: &HostId,
        start_check: &CourierStartCheck<'_>,
    ) -> DialOutcome {
        self.route_inner(frame, peer, DialClass::Courier(&slot), Some(start_check))
            .await
    }

    async fn route_inner(
        &self,
        frame: IacFrame,
        peer: &HostId,
        class: DialClass<'_>,
        start_check: Option<&CourierStartCheck<'_>>,
    ) -> DialOutcome {
        // Set once an attempt passes its start check; read by every exit.
        let started = AtomicBool::new(false);
        let fail = |error: A2AError, generation: Option<DialGeneration>| DialOutcome {
            result: Err(error),
            response_decoded: false,
            send_started: started.load(Ordering::SeqCst),
            generation,
        };
        // Select the generation FIRST: the Send seam compares the declaration
        // with THIS generation's leaf, and every handshake attempt of this send
        // presents the same generation, even if a publication lands mid-send.
        let Some(generation) = self.identity.current() else {
            return fail(
                TcpTransportError::Config("identity cell lock poisoned".into()).into(),
                None,
            );
        };
        let selected = DialGeneration {
            id: generation.id,
            fingerprint: generation.leaf_fp.clone(),
        };
        let maos_a2a_core::router::PreparedOutbound {
            request,
            peer_cfg,
            frame_id,
            send,
        } = match self
            .core
            .prepare_outbound_authorized(frame, peer, self.own_boot_nonce, &generation.leaf_fp)
            .await
        {
            Ok(prepared) => prepared,
            Err(error) => return fail(error, Some(selected)),
        };
        if let DialClass::Courier(slot) = &class {
            if !slot.belongs_to(&self.admission)
                || slot.peer().as_str() != peer_cfg.peer_id.as_str()
            {
                return fail(
                    A2AError::ConfigInvalid(
                        "courier slot does not authorize a dial to this peer".into(),
                    ),
                    Some(selected),
                );
            }
        }
        let (addr, vetted) = match self.dial_addr(&peer_cfg).map_err(A2AError::from) {
            Ok(target) => target,
            Err(error) => return fail(error, Some(selected)),
        };
        let scoped_cfg = match self
            .scoped_client_config(&peer_cfg.peer_id, &generation)
            .map_err(A2AError::from)
        {
            Ok(config) => config,
            Err(error) => return fail(error, Some(selected)),
        };
        let partition =
            Duration::from_secs(peer_cfg.partition_timeout_secs).min(self.timeouts.idle);
        let configured = Duration::from_secs(peer_cfg.partition_timeout_secs);
        if configured > partition {
            tracing::warn!(
                peer = %peer.as_str(),
                configured_secs = peer_cfg.partition_timeout_secs,
                effective_secs = partition.as_secs(),
                "partition window exceeds the idle wall — clamped; raise the idle \
                 timeout or lower the configured window"
            );
        }

        let max = self.retry_policy.max_attempts.max(1);
        let mut attempt: u8 = 1;
        loop {
            let check_start = || {
                // Charge only an admitted physical attempt, including retries.
                if matches!(class, DialClass::Ordinary) {
                    if let Err(refusal) = self
                        .admission
                        .try_charge_dial(&peer_cfg.peer_id, std::time::Instant::now())
                    {
                        return Err(A2AError::TransportFailed(format!(
                            "dial start refused for destination {}: {refusal}",
                            peer_cfg.peer_id.as_str()
                        )));
                    }
                } else if let Some(check_courier) = start_check {
                    check_courier()?;
                }
                self.last_dial_attempts
                    .store(attempt as usize, Ordering::SeqCst);
                started.store(true, Ordering::SeqCst);
                Ok(())
            };
            match self
                .dial_once(
                    addr,
                    &vetted,
                    &request,
                    &send,
                    &scoped_cfg,
                    partition,
                    &check_start,
                    matches!(class, DialClass::Courier(_)),
                )
                .await
            {
                Ok(response) => {
                    return DialOutcome {
                        result: interpret_dialed_response(&self.core, peer, &request, response),
                        response_decoded: true,
                        send_started: true,
                        generation: Some(selected),
                    }
                }
                Err(failure) => {
                    // A core refusal at the physical send start: nothing went on
                    // the wire, and a closed phase is never retried here.
                    if let Some(refusal) = failure.refusal {
                        return fail(refusal, Some(selected));
                    }
                    let last_err = &failure.error;
                    if let TcpTransportError::PartitionTimeout { phase, secs } = last_err {
                        tracing::warn!(
                            peer = %peer.as_str(),
                            phase = %phase,
                            timeout_secs = *secs,
                            "a2a partition timeout — frame NOT delivered, no kernel auto-retry"
                        );
                        return fail(
                            A2AError::PartitionTimeout {
                                peer: peer.as_str().to_string(),
                                frame_id,
                                timeout_secs: if *secs == 0 {
                                    peer_cfg.partition_timeout_secs
                                } else {
                                    *secs
                                },
                            },
                            Some(selected),
                        );
                    }
                    let journal = match failure.rejection.as_ref() {
                        Some(r) => r.kind == RejectKind::PinMismatch || r.kind.is_san(),
                        None => last_err.is_tofu_mismatch(),
                    };
                    if journal {
                        journal_refusal(
                            &self.core,
                            &self.pins,
                            None,
                            RefusalSide::Dial,
                            peer.as_str(),
                            None,
                            failure.rejection.as_ref(),
                            last_err,
                        )
                        .await;
                    }
                    let a2a = last_err.to_a2a_error();
                    if attempt >= max || !self.retry_policy.is_retryable(&a2a) {
                        return fail(a2a, Some(selected));
                    }
                    let delay = self
                        .retry_policy
                        .delay_for_attempt(attempt + 1, Some(attempt as u64));
                    if delay > 0 {
                        tokio::time::sleep(Duration::from_millis(delay)).await;
                    }
                    attempt += 1;
                }
            }
        }
    }
}

/// The accept loop — one supervised per-connection `tokio::spawn` with its
/// `JoinHandle` held in the drop-guard registry (H6). The supervision seam
/// wraps every connection future so a task panic can no longer be silently
/// discarded by that registry (Story 14-2a review).
#[allow(clippy::too_many_arguments)]
async fn accept_loop(
    listener: TcpListener,
    acceptor: TlsAcceptor,
    core: Arc<A2ARouterCore>,
    pins: Arc<InMemoryTofuPinStore>,
    timeouts: TcpTimeouts,
    intake_entered: Arc<AtomicUsize>,
    active_connections: Arc<AtomicUsize>,
    last_intake: Arc<Mutex<Option<(u64, u64)>>>,
    conns: Arc<Mutex<Vec<JoinHandle<()>>>>,
    panic_policy: Arc<Mutex<ConnectionPanicPolicy>>,
    gate: Arc<ListenerGate>,
) {
    loop {
        let (tcp, remote) = match listener.accept().await {
            Ok(pair) => pair,
            Err(_) => {
                // Keep the loop alive on a transient accept error — but back off
                // briefly so a PERSISTENT error (e.g. EMFILE/ENFILE fd
                // exhaustion) cannot spin this loop hot at 100% CPU (review
                // patch P4). A transient error still recovers within 50ms.
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        // C5 — try-admit the handshake at the ACTUAL start (64 global / 8 per
        // source) BEFORE any spawn or read. No queue: a refusal closes the socket
        // and is counted, not audited one row each.
        let handshake_permit = match gate.admission.try_admit_handshake(remote.ip()) {
            Ok(permit) => permit,
            Err(refusal) => {
                gate.record_admission(RefusalSide::Listen, Some(remote.ip()), refusal);
                drop(tcp);
                continue;
            }
        };
        let acceptor = acceptor.clone();
        let core = core.clone();
        let pins = pins.clone();
        let intake_entered = intake_entered.clone();
        let active_connections = active_connections.clone();
        let last_intake = last_intake.clone();
        let conn_gate = gate.clone();

        // Story 14-2a review — the supervised boundary. The peer hint is
        // captured BEFORE `tcp` moves into the connection task; it is the
        // only label available once the task is gone.
        let peer_addr_hint = remote.to_string();
        // Read per connection (not once at bind) so a policy installed after
        // `bind` governs connections accepted from then on; a poisoned lock
        // fails CLOSED to the production default.
        let policy = match panic_policy.lock() {
            Ok(guard) => guard.clone(),
            Err(_) => ConnectionPanicPolicy::FailStop,
        };
        let handle = tokio::spawn(supervise_connection(
            policy,
            peer_addr_hint,
            serve_connection(
                tcp,
                acceptor,
                core,
                pins,
                timeouts,
                intake_entered,
                active_connections,
                last_intake,
                conn_gate,
                handshake_permit,
            ),
        ));
        if let Ok(mut guard) = conns.lock() {
            guard.retain(|h| !h.is_finished());
            guard.push(handle);
        }
    }
}

/// Which side observed a refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalSide {
    Dial,
    Listen,
}

/// The classified cause recorded for a refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalClass {
    /// D-R20: known subject, durable promotion, chain verified to configured roots.
    CertPostGraceReject,
    /// Everything else identity-related, including every flat-listen unknown.
    PeerIdentityUnverified,
    CertValidity,
    SanRefused(RejectKind),
    AdmissionRefused(AdmissionRefusal),
}

/// One refusal for the listen/dial digest. `name` is set only when the subject
/// is a configured peer with an ASCII id of at most 31 bytes; otherwise `None`
/// (the digest's overflow bucket) — nothing is truncated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusalEvent {
    pub side: RefusalSide,
    pub name: Option<String>,
    /// The connection had already authenticated this peer before the failure.
    pub authenticated: bool,
    pub source: Option<std::net::IpAddr>,
    pub class: RefusalClass,
}

/// Receiver of refusal events (the composition root adapts this onto the
/// ledger digest). `record` runs inline on the accept/handshake/dial paths: it
/// MUST NOT block or perform I/O.
pub trait RefusalSink: Send + Sync {
    fn record(&self, event: &RefusalEvent);
}

/// Everything a connection task needs from the listener: admission gates, the
/// SAN policy and the optional refusal sink.
struct ListenerGate {
    admission: Arc<TransportAdmission>,
    san: SanPolicy,
    sink: Option<Arc<dyn RefusalSink>>,
}

impl ListenerGate {
    fn record_admission(
        &self,
        side: RefusalSide,
        source: Option<std::net::IpAddr>,
        refusal: AdmissionRefusal,
    ) {
        if let Some(sink) = &self.sink {
            sink.record(&RefusalEvent {
                side,
                name: None,
                authenticated: false,
                source,
                class: RefusalClass::AdmissionRefused(refusal),
            });
        }
    }
}

/// D-R20 classification from the verifier's typed rejection.
fn classify_refusal(pins: &InMemoryTofuPinStore, rejection: Option<&TlsRejection>) -> RefusalClass {
    match rejection {
        Some(r) if r.kind == RejectKind::PinMismatch => match &r.subject {
            Some(subject) if r.chain_verified && pins.has_committed_promotion(subject) => {
                RefusalClass::CertPostGraceReject
            }
            _ => RefusalClass::PeerIdentityUnverified,
        },
        Some(r) if matches!(r.kind, RejectKind::CertExpired | RejectKind::NotYetValid) => {
            RefusalClass::CertValidity
        }
        Some(r) if r.kind.is_san() => RefusalClass::SanRefused(r.kind),
        _ => RefusalClass::PeerIdentityUnverified,
    }
}

/// Record the typed identity refusal. When a bounded listener sink is present,
/// only it records listener refusals; legacy listener and dial callers journal.
/// A journal failure never keeps the transport from refusing.
#[allow(clippy::too_many_arguments)]
async fn journal_refusal(
    core: &A2ARouterCore,
    pins: &InMemoryTofuPinStore,
    sink: Option<&Arc<dyn RefusalSink>>,
    side: RefusalSide,
    hint: &str,
    source: Option<std::net::IpAddr>,
    rejection: Option<&TlsRejection>,
    error: &TcpTransportError,
) {
    let class = classify_refusal(pins, rejection);
    if let (RefusalSide::Listen, Some(sink)) = (side, sink) {
        let name = rejection
            .and_then(|r| r.subject.as_ref())
            .filter(|s| s.as_str().is_ascii() && s.as_str().len() <= 31)
            .filter(|s| pins.get_pin_sync(s).is_some())
            .map(|s| s.as_str().to_string());
        sink.record(&RefusalEvent {
            side,
            name,
            authenticated: false,
            source,
            class,
        });
        return;
    }
    let (reason, label) = match class {
        RefusalClass::CertPostGraceReject => (
            maos_domain::frame::RuptureReason::CertPostGraceReject,
            "cert_post_grace_reject",
        ),
        RefusalClass::CertValidity => (
            maos_domain::frame::RuptureReason::PeerIdentityUnverified,
            "cert_validity_reject",
        ),
        _ => (
            maos_domain::frame::RuptureReason::PeerIdentityUnverified,
            "peer_identity_unverified",
        ),
    };
    let detail = format!("{label}: {error}");
    let direction = match side {
        RefusalSide::Dial => PeerRefusalDirection::Dial,
        RefusalSide::Listen => PeerRefusalDirection::Listen,
    };
    if let Err(journal_err) = core
        .journal_peer_identity_refusal_with_reason(direction, hint, &detail, reason)
        .await
    {
        tracing::error!("peer-identity refusal was NOT journaled ({journal_err}): {detail}");
    }
}

/// Decrement-on-drop guard for the active-connection gauge (H6).
struct ConnGauge(Arc<AtomicUsize>);
impl Drop for ConnGauge {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Story 14-2a review — what the supervised connection boundary does when a
/// per-connection task PANICS (e.g. the production I2 audit-write panic
/// reached by a signed-manifest reissue, or any future bug in the read loop).
///
/// Before this seam the per-connection `JoinHandle`s in the drop-guard
/// registry were never awaited, so a panicking connection task was silently
/// discarded: the daemon kept serving with a piece of itself dead, and the
/// audit-write panic policy — fail-stop at DAEMON-PROCESS scope — had no
/// enforcement point. The boundary below is that enforcement point.
#[derive(Clone)]
pub enum ConnectionPanicPolicy {
    /// Production default: log, then `std::process::abort()` the daemon
    /// process. Abort (not exit) is deliberate — no destructors, no flushes,
    /// no further state mutation racing a dying daemon: a panicking
    /// connection can never leave the daemon serving.
    FailStop,
    /// Test/embedding seam: hand the observation to `hook` and keep serving,
    /// so the boundary is exercisable without aborting the host process
    /// (e.g. the shared `cargo test` runner). Never install outside tests.
    Observe(Arc<dyn Fn(&ConnectionPanic) + Send + Sync>),
}

/// What the supervised boundary reports about one panicking connection task.
#[derive(Debug, Clone)]
pub struct ConnectionPanic {
    /// Best-effort socket label of the connection whose task panicked
    /// (`"unknown"` when the socket was already gone).
    pub peer_addr: String,
    /// Display form of the panic payload. Diagnostics ONLY — the boundary's
    /// decision is the typed `catch_unwind` boundary itself; nothing parses
    /// this text.
    pub message: String,
}

/// Story 14-2a review — the explicit supervised task boundary around one
/// per-connection task. `serve_connection` stays panic-transparent; this
/// wrapper is the ONLY place a connection panic is observed, and the selected
/// [`ConnectionPanicPolicy`] — and nothing else — decides what it means. A
/// drop-guard `abort()` is NOT a panic: cancellation never reaches
/// `catch_unwind`, so the H6 shutdown path is untouched.
async fn supervise_connection<F>(policy: ConnectionPanicPolicy, peer_addr: String, fut: F)
where
    F: Future<Output = ()>,
{
    match std::panic::AssertUnwindSafe(fut).catch_unwind().await {
        Ok(()) => {}
        Err(payload) => enforce_connection_panic_policy(policy, peer_addr, payload),
    }
}

/// Enforce [`ConnectionPanicPolicy`] for one observed connection-task panic.
fn enforce_connection_panic_policy(
    policy: ConnectionPanicPolicy,
    peer_addr: String,
    payload: Box<dyn std::any::Any + Send>,
) {
    let message = panic_payload_message(payload.as_ref());
    tracing::error!(
        peer = %peer_addr,
        panic = %message,
        "a per-connection task PANICKED — the supervised boundary is enforcing the \
         connection-panic policy"
    );
    match policy {
        ConnectionPanicPolicy::FailStop => {
            // stderr as well as tracing: `abort()` must never be the FIRST
            // someone hears of this, whatever subscriber the daemon runs.
            eprintln!(
                "FATAL (fail-stop): connection task to {peer_addr} panicked: {message}; \
                 aborting the daemon process"
            );
            std::process::abort();
        }
        ConnectionPanicPolicy::Observe(hook) => hook(&ConnectionPanic { peer_addr, message }),
    }
}

/// Best-effort DISPLAY of a panic payload for the log/observation only. This
/// is the standard `&'static str`/`String` payload downcast, not parsing:
/// control flow never keys on the text.
fn panic_payload_message(payload: &dyn std::any::Any) -> String {
    if let Some(s) = payload.downcast_ref::<&'static str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "<non-string panic payload>".to_string()
    }
}

/// One connection: TLS accept (runs the client-cert pin verifier), then the
/// length-delimited read loop, each read bounded by the intake/idle timeout so a
/// stalling peer cannot hang the task (AC-T7).
async fn serve_connection(
    tcp: TcpStream,
    acceptor: TlsAcceptor,
    core: Arc<A2ARouterCore>,
    pins: Arc<InMemoryTofuPinStore>,
    timeouts: TcpTimeouts,
    intake_entered: Arc<AtomicUsize>,
    active_connections: Arc<AtomicUsize>,
    last_intake: Arc<Mutex<Option<(u64, u64)>>>,
    gate: Arc<ListenerGate>,
    handshake_permit: crate::rotation_limits::HandshakePermit,
) {
    active_connections.fetch_add(1, Ordering::SeqCst);
    let _gauge = ConnGauge(active_connections);

    // AC3.6 — the only identity available when the pin check fails is the socket
    // address. Captured BEFORE `tcp` moves into the acceptor.
    let remote = tcp.peer_addr().ok();
    let peer_addr_hint = remote
        .map(|a| a.to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let source = remote.map(|a| a.ip());

    // Handshake — bounded; a plaintext client (AC-T9) or a half-open client
    // (AC-T10) fails here and the task ends without ever entering intake. The
    // `handshake_permit` is held for exactly this phase and returns on every
    // exit (completion, timeout, EOF, cancellation) by Drop.
    //
    // The refusal is classified from the verifier's TYPED `TlsRejection`, never
    // from message text. D-R20: `CertPostGraceReject` needs a known subject, a
    // chain verified against configured roots and a committed promotion;
    // otherwise `PeerIdentityUnverified`.
    let tls = match tokio::time::timeout(timeouts.handshake, acceptor.accept(tcp)).await {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => {
            let typed = typed_rejection(&e);
            let classified = typed
                .map(|r| r.error.clone())
                .unwrap_or_else(|| TcpTransportError::classify_handshake(&e.to_string()));
            let journal = match typed {
                Some(r) => {
                    matches!(
                        r.kind,
                        RejectKind::PinMismatch | RejectKind::CertExpired | RejectKind::NotYetValid
                    ) || r.kind.is_san()
                }
                None => classified.is_tofu_mismatch() || classified.is_cert_validity(),
            };
            // The handshake slot returns BEFORE any journal/sink await, which is
            // itself bounded by the intake deadline.
            drop(handshake_permit);
            if journal {
                let _ = tokio::time::timeout(
                    timeouts.intake,
                    journal_refusal(
                        &core,
                        &pins,
                        gate.sink.as_ref(),
                        RefusalSide::Listen,
                        peer_addr_hint.as_str(),
                        source,
                        typed,
                        &classified,
                    ),
                )
                .await;
            }
            return;
        }
        Err(_) => return,
    };

    // Story 8.9 / AC1 (G8) — re-derive the TLS-VERIFIED peer identity from the
    // negotiated client leaf. intake binds to THIS, never to `frame.from.host_id`.
    // Under `peer_san = "required"` the SAN of that same negotiated leaf selects
    // the record. If no verified peer resolves, close without ever entering intake.
    let (verified_peer, peer_leaf_fingerprint, _leaf_der) = match resolve_verified_peer(
        &tls, &pins, &gate.san,
    ) {
        Some(resolved) => resolved,
        None => {
            tracing::warn!("resolve_verified_peer: no active pin for negotiated client cert — closing connection without intake");
            let none = TcpTransportError::Handshake(
                "no active pin owns the negotiated client leaf".to_string(),
            );
            // The handshake slot returns BEFORE any journal/sink await, which
            // is itself bounded by the intake deadline.
            drop(handshake_permit);
            let _ = tokio::time::timeout(
                timeouts.intake,
                journal_refusal(
                    &core,
                    &pins,
                    gate.sink.as_ref(),
                    RefusalSide::Listen,
                    peer_addr_hint.as_str(),
                    source,
                    None,
                    &none,
                ),
            )
            .await;
            return;
        }
    };

    // C5 — established sockets: 16 per host / 2 per verified peer, admitted
    // BEFORE the first read; the handshake slot returns only after this one is held.
    let established = match gate.admission.try_admit_established(&verified_peer) {
        Ok(permit) => permit,
        Err(refusal) => {
            gate.record_admission(RefusalSide::Listen, source, refusal);
            return;
        }
    };
    drop(handshake_permit);

    let mut framed = Framed::new(tls, length_delimited_codec());

    loop {
        match tokio::time::timeout(timeouts.intake, framed.next()).await {
            // Intake/idle timeout — abort this task (do NOT hang). Best-effort
            // CODE_TIMEOUT NACK, then end.
            Err(_) => {
                let nack = A2AJsonRpcResponse::nack(0, CODE_TIMEOUT, "intake timeout");
                let _ = send_response(&mut framed, &nack, timeouts.intake).await;
                return;
            }
            Ok(None) => return, // clean EOF
            Ok(Some(Err(e))) => {
                // Codec error: oversized frame is rejected after only the header
                // (no buffer blow-up) — surface CODE_FRAME_TOO_LARGE best-effort.
                if is_frame_too_large(&e) {
                    let nack = A2AJsonRpcResponse::nack(
                        0,
                        CODE_FRAME_TOO_LARGE,
                        "frame exceeds 1 MiB cap",
                    );
                    let _ = send_response(&mut framed, &nack, timeouts.intake).await;
                }
                return;
            }
            Ok(Some(Ok(buf))) => {
                // Every verified intake re-reads the LIVE pin for the negotiated
                // leaf: a reassignment after the handshake closes the connection
                // with no intake.
                if !pin_still_binds(&pins, &peer_leaf_fingerprint, &verified_peer, &gate.san) {
                    let gone = TcpTransportError::Handshake(
                        "live pin no longer binds the negotiated leaf to its peer".to_string(),
                    );
                    // Release the established slot BEFORE any journal/sink await.
                    drop(established);
                    if let Some(sink) = gate.sink.as_ref() {
                        let peer = verified_peer.as_str();
                        sink.record(&RefusalEvent {
                            side: RefusalSide::Listen,
                            name: (peer.is_ascii() && peer.len() <= 31).then(|| peer.to_owned()),
                            authenticated: true,
                            source,
                            class: RefusalClass::PeerIdentityUnverified,
                        });
                        return;
                    }
                    let _ = tokio::time::timeout(
                        timeouts.intake,
                        journal_refusal(
                            &core,
                            &pins,
                            None,
                            RefusalSide::Listen,
                            peer_addr_hint.as_str(),
                            source,
                            None,
                            &gone,
                        ),
                    )
                    .await;
                    return;
                }
                // C5 — frame start: 100/peer and 400/host per sliding 30 s,
                // charged BEFORE the frame is decoded. A refusal decodes nothing,
                // queues nothing and keeps the one-frame-in-flight discipline.
                if let Err(refusal) = gate
                    .admission
                    .try_start_frame(&verified_peer, std::time::Instant::now())
                {
                    gate.record_admission(RefusalSide::Listen, source, refusal);
                    let nack = A2AJsonRpcResponse::nack(
                        0,
                        CODE_INTERNAL,
                        &format!("busy: {}", refusal.as_str()),
                    );
                    if send_response(&mut framed, &nack, timeouts.intake)
                        .await
                        .is_err()
                    {
                        return;
                    }
                    continue;
                }
                // Story 8.9 / AC6.4 (G6) — bound PROCESSING + the reply WRITE under
                // the intake timeout (not just the read above), so a slow processor
                // or a stalled write cannot hang the per-connection task. The reply
                // is re-authorized by the core at the actual nonblocking writer
                // handoff (`write_with`); the flush is awaited after it, with no
                // shared admission ticket held.
                let handled = tokio::time::timeout(timeouts.intake, async {
                    // Funnel raw bytes through the frozen `try_from_bytes` (AC-A4
                    // / security boundary 5) — malformed JSON → CODE_PARSE_ERROR.
                    match A2AJsonRpcRequest::try_from_bytes(&buf) {
                        Ok(req) => {
                            let observed = (req.boot_nonce, req.params.logical_clock);
                            // AC1: bind to the TLS-verified peer in the shared core,
                            // with the actual negotiated leaf.
                            let intake = core
                                .handle_intake_verified_authorized(
                                    req,
                                    &verified_peer,
                                    Some(&peer_leaf_fingerprint),
                                )
                                .await;
                            // AC1.2: count + observe ONLY a frame whose verified-peer
                            // binding passed (a forged `from` → `intake_entered`
                            // stays 0, `last_intake` is NOT recorded).
                            if intake.binding_passed {
                                if let Ok(mut g) = last_intake.lock() {
                                    *g = Some(observed);
                                }
                                intake_entered.fetch_add(1, Ordering::SeqCst);
                            }
                            intake.write_with(|resp| queue_response(&mut framed, resp))?;
                        }
                        Err(nack) => {
                            queue_response(&mut framed, &A2AJsonRpcResponse::Nack(nack))?;
                        }
                    }
                    framed
                        .flush()
                        .await
                        .map_err(|e| TcpTransportError::Io(format!("send response: {e}")))
                })
                .await;
                match handled {
                    // Wrote the response — a follow-up valid frame on the SAME
                    // connection is served (AC-T2 codec resync / not poisoned).
                    Ok(Ok(())) => {}
                    // Processing/write timed out, or the write errored — end task.
                    _ => return,
                }
            }
        }
    }
}

/// Story 8.9 / AC1 (G8) — resolve the TLS-verified peer from the listening
/// side's negotiated client certificate. After `acceptor.accept` succeeds the
/// `ServerConnection` (`get_ref().1`) carries the client chain (present because
/// mTLS required a client cert — the verifier already enforced it). The leaf is
/// hashed and looked up against the SAME active-pin oracle `verifier.rs:177`
/// used, so the identity is re-derived deterministically with no frozen-signature
/// change. Returns `None` if no cert / no active pin (close without intake).
fn resolve_verified_peer(
    tls: &tokio_rustls::server::TlsStream<TcpStream>,
    pins: &InMemoryTofuPinStore,
    san: &SanPolicy,
) -> Option<(PeerId, PeerCertFingerprint, Vec<u8>)> {
    let (_io, conn) = tls.get_ref();
    let leaf = conn.peer_certificates()?.first()?;
    let fp = PeerCertFingerprint::from_cert_der(leaf.as_ref());
    let peer = match san {
        SanPolicy::Off => pins.find_active_pin_by_fingerprint(&fp)?,
        // The SAN selects the record; the pin comparison still decides.
        SanPolicy::Required(domain) => {
            let claimed = crate::san::peer_from_leaf(leaf.as_ref(), domain).ok()?;
            pins.verify_pinned_sync(&claimed, &fp).ok()?;
            claimed
        }
    };
    Some((peer, fp, leaf.as_ref().to_vec()))
}

/// Does the LIVE pin table still bind this negotiated leaf to `peer`? Read for
/// every verified intake, so a reassignment or promotion that happened after
/// the handshake is seen on the next frame of an established connection.
fn pin_still_binds(
    pins: &InMemoryTofuPinStore,
    fingerprint: &PeerCertFingerprint,
    peer: &PeerId,
    san: &SanPolicy,
) -> bool {
    match san {
        SanPolicy::Off => pins.find_active_pin_by_fingerprint(fingerprint).as_ref() == Some(peer),
        SanPolicy::Required(_) => pins.verify_pinned_sync(peer, fingerprint).is_ok(),
    }
}

/// Serialize and hand `resp` to the framed writer: synchronous and
/// nonblocking (no flush), so it can run inside a core reply handoff.
fn queue_response<S>(
    framed: &mut Framed<S, LengthDelimitedCodec>,
    resp: &A2AJsonRpcResponse,
) -> Result<(), TcpTransportError>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let body = serde_json::to_vec(resp)
        .map_err(|e| TcpTransportError::Protocol(format!("serialize response: {e}")))?;
    framed
        .start_send_unpin(Bytes::from(body))
        .map_err(|e| TcpTransportError::Io(format!("queue response: {e}")))
}

/// Best-effort/unauthorized-class response write, ALWAYS bounded by `bound`
/// (the intake deadline): a peer that stops reading cannot keep the established
/// permit or the task alive past it.
async fn send_response<S>(
    framed: &mut Framed<S, LengthDelimitedCodec>,
    resp: &A2AJsonRpcResponse,
    bound: Duration,
) -> Result<(), TcpTransportError>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    queue_response(framed, resp)?;
    tokio::time::timeout(bound, framed.flush())
        .await
        .map_err(|_| TcpTransportError::Timeout("response write".into()))?
        .map_err(|e| TcpTransportError::Io(format!("send response: {e}")))
}

fn is_frame_too_large(e: &std::io::Error) -> bool {
    let s = e.to_string().to_lowercase();
    s.contains("frame size too big") || s.contains("too big") || s.contains("max_frame_length")
}

/// Story 23.7 / R3 — ONE immutable identity generation: the serving chain+key,
/// the dial chain+key, the prepared rustls signing key and the leaf fingerprint
/// are the same owned bytes, built once. The listener, every new dial and the
/// Send-seam binding all read generations from one [`IdentityCell`]; there is no
/// second copy that can be swapped independently, so the node cannot serve one
/// leaf while presenting another.
pub struct IdentityGeneration {
    id: u64,
    chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
    certified: Arc<rustls::sign::CertifiedKey>,
    leaf_fp: PeerCertFingerprint,
}

impl std::fmt::Debug for IdentityGeneration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IdentityGeneration")
            .field("id", &self.id)
            .field("leaf", &self.leaf_fp.wire())
            .finish_non_exhaustive()
    }
}

impl IdentityGeneration {
    /// §A6 mid-story (Blind-4/Edge-4/Acceptance-3): built through
    /// `CertifiedKey::from_der` — the path `with_single_cert` used — so an EMPTY
    /// chain or a key that does not match the leaf is refused HERE instead of
    /// succeeding and failing every later handshake.
    fn build(
        id: u64,
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
    ) -> Result<Self, TcpTransportError> {
        let leaf = chain.first().ok_or_else(|| {
            TcpTransportError::Config(
                "serving chain must carry at least the leaf certificate".into(),
            )
        })?;
        let leaf_fp = PeerCertFingerprint::from_cert_der(leaf.as_ref());
        let provider = rustls::crypto::ring::default_provider();
        let certified =
            rustls::sign::CertifiedKey::from_der(chain.clone(), clone_key(&key), &provider)
                .map_err(|e| {
                    TcpTransportError::Config(format!(
                        "serving cert/key pair unusable (mismatched key or unparseable): {e:?}"
                    ))
                })?;
        Ok(Self {
            id,
            chain,
            key,
            certified: Arc::new(certified),
            leaf_fp,
        })
    }

    /// Process-unique generation id, assigned when the generation is prepared
    /// (monotonic in preparation order, not publication order).
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn leaf_fingerprint(&self) -> &PeerCertFingerprint {
        &self.leaf_fp
    }

    pub fn chain(&self) -> &[CertificateDer<'static>] {
        &self.chain
    }
}

/// A validated, immutable identity built OFF any lock: boot loads the PEM once
/// into this and uses the same bytes for boot checks, TLS and self-identity;
/// runtime prepares the next one ([`TcpA2ATransport::prepare_identity`], which
/// also runs the local bind validation) before asking the state owner for a
/// core `PublicationPermit`. It owns the finished `Arc`, so the exchange
/// allocates nothing, and it cannot be installed without that permit.
#[derive(Debug)]
pub struct PreparedIdentity {
    generation: Arc<IdentityGeneration>,
    /// Set only by [`TcpA2ATransport::prepare_identity`] (and the boot path of
    /// `bind`), after both key usages and the SPIFFE SAN were checked.
    local_validated: bool,
}

static NEXT_GENERATION_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_generation_id() -> u64 {
    NEXT_GENERATION_ID.fetch_add(1, Ordering::Relaxed)
}

impl PreparedIdentity {
    /// Build and key-check a generation. This does NOT validate the leaf for
    /// local use; `bind` validates a boot identity and `prepare_identity`
    /// validates a runtime one, and a publication refuses an unvalidated one.
    pub fn from_der(
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
    ) -> Result<Self, TcpTransportError> {
        Ok(Self {
            generation: Arc::new(IdentityGeneration::build(next_generation_id(), chain, key)?),
            local_validated: false,
        })
    }

    /// Process-unique id of this prepared generation; the permit must carry it.
    pub fn prepared_generation(&self) -> u64 {
        self.generation.id
    }

    /// Load a PEM chain and PKCS#8 key ONCE (blocking file I/O — call from
    /// `spawn_blocking`).
    pub fn from_pem_files(
        cert_chain: &std::path::Path,
        private_key: &std::path::Path,
    ) -> Result<Self, TcpTransportError> {
        let chain = crate::config::load_certs(cert_chain)?;
        if chain.is_empty() {
            return Err(TcpTransportError::Config(format!(
                "own_cert_chain {} contained no certificates",
                cert_chain.display()
            )));
        }
        Self::from_der(chain, crate::config::load_private_key(private_key)?)
    }

    pub fn leaf_fingerprint(&self) -> &PeerCertFingerprint {
        &self.generation.leaf_fp
    }

    pub fn chain(&self) -> &[CertificateDer<'static>] {
        &self.generation.chain
    }
}

/// The local bind validation of an own identity, run off any lock: the leaf
/// must be acceptable for BOTH `server_auth` and `client_auth` (it is both the
/// serving and the dialing identity) under the configured trust posture via
/// the same WebPKI path the verifier uses, and under `peer_san = "required"`
/// its single SPIFFE URI SAN must name `local_peer_id` (the state owner's own
/// peer id) exactly, through [`crate::san::leaf_names_peer`].
fn validate_local_identity(
    generation: &IdentityGeneration,
    posture: &TrustPosture,
    san: &SanPolicy,
    local_peer_id: Option<&PeerId>,
    validation_time: Option<UnixTime>,
) -> Result<(), TcpTransportError> {
    let leaf = generation.chain.first().ok_or_else(|| {
        TcpTransportError::Config("serving chain must carry at least the leaf certificate".into())
    })?;
    let intermediates = &generation.chain[1..];
    let now = validation_time.unwrap_or_else(UnixTime::now);
    let ee = webpki::EndEntityCert::try_from(leaf)
        .map_err(|e| TcpTransportError::Config(format!("own leaf is malformed: {e:?}")))?;
    let anchors: Vec<rustls::pki_types::TrustAnchor<'_>> = match posture {
        TrustPosture::ChainToRoots(roots) => roots
            .iter()
            .filter_map(|der| webpki::anchor_from_trusted_cert(der).ok())
            .collect(),
        TrustPosture::LeafSelfAnchor => {
            vec![webpki::anchor_from_trusted_cert(leaf).map_err(|e| {
                TcpTransportError::Config(format!("own leaf is not a valid anchor: {e:?}"))
            })?]
        }
    };
    if anchors.is_empty() {
        return Err(TcpTransportError::Config(
            "no trust anchors configured to validate the own identity".into(),
        ));
    }
    let algs = rustls::crypto::ring::default_provider()
        .signature_verification_algorithms
        .all;
    for (usage, name) in [
        (webpki::KeyUsage::server_auth(), "server_auth"),
        (webpki::KeyUsage::client_auth(), "client_auth"),
    ] {
        ee.verify_for_usage(algs, &anchors, intermediates, now, usage, None, None)
            .map_err(|e| {
                TcpTransportError::Config(format!("own identity is not valid for {name}: {e:?}"))
            })?;
    }
    if let SanPolicy::Required(domain) = san {
        let local = local_peer_id.ok_or_else(|| {
            TcpTransportError::Config(
                "peer_san = \"required\" needs the local peer id to validate the own identity"
                    .into(),
            )
        })?;
        crate::san::leaf_names_peer(leaf.as_ref(), domain, local.as_str())
            .map_err(|e| TcpTransportError::Config(format!("own identity SAN refused: {e}")))?;
    }
    Ok(())
}

static NEXT_CELL_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Addresses of the authorities already bound to a live cell: one authority
/// binds exactly one cell, once (the address is stable while the cell holds the
/// `Arc`).
static BOUND_AUTHORITIES: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// The one cell holding the current generation. The exchange of one `Arc`
/// pointer is the linearization point: a fresh selection after it sees the new
/// generation; a selected handshake or established connection is not revoked.
/// The write path is private to this module and reachable only through
/// [`TcpA2ATransport::publish_identity`] (and the debug-only legacy test swap).
struct IdentityCell {
    current: RwLock<Arc<IdentityGeneration>>,
    /// The state's admission authority this cell is bound to at construction.
    /// `Some` makes the cell R3-bound for its whole life: only a core
    /// `PublicationPermit` whose authority is this exact `Arc` can publish, and
    /// the legacy raw swap refuses.
    authority: Option<Arc<maos_a2a_core::cohort::AdmissionAuthority>>,
    cell_id: u64,
}

impl std::fmt::Debug for IdentityCell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IdentityCell")
            .field("cell_id", &self.cell_id)
            .finish_non_exhaustive()
    }
}

impl Drop for IdentityCell {
    fn drop(&mut self) {
        if let Some(authority) = &self.authority {
            let addr = Arc::as_ptr(authority) as usize;
            if let Ok(mut bound) = BOUND_AUTHORITIES.lock() {
                bound.retain(|a| *a != addr);
            }
        }
    }
}

impl IdentityCell {
    fn new(
        generation: Arc<IdentityGeneration>,
        authority: Option<Arc<maos_a2a_core::cohort::AdmissionAuthority>>,
    ) -> Result<Self, TcpTransportError> {
        if let Some(authority) = &authority {
            let addr = Arc::as_ptr(authority) as usize;
            let mut bound = BOUND_AUTHORITIES
                .lock()
                .map_err(|_| TcpTransportError::Config("authority registry poisoned".into()))?;
            if bound.contains(&addr) {
                return Err(TcpTransportError::Config(
                    "this admission authority is already bound to another identity cell".into(),
                ));
            }
            bound.push(addr);
        }
        Ok(Self {
            current: RwLock::new(generation),
            authority,
            cell_id: NEXT_CELL_ID.fetch_add(1, Ordering::Relaxed),
        })
    }

    /// `None` on poison: callers fail closed (no handshake, no dial).
    fn current(&self) -> Option<Arc<IdentityGeneration>> {
        self.current.read().ok().map(|g| g.clone())
    }

    /// The single exchange: one pointer replacement under the write guard. The
    /// `Arc` was finished off-lock; nothing is allocated, built or dropped
    /// here, and the displaced generation is handed back so the caller drops it
    /// after any outer guard is released. A poisoned lock returns `next` to the
    /// caller untouched.
    fn exchange(
        &self,
        next: Arc<IdentityGeneration>,
    ) -> Result<Arc<IdentityGeneration>, (TcpTransportError, Arc<IdentityGeneration>)> {
        match self.current.write() {
            Ok(mut guard) => Ok(std::mem::replace(&mut *guard, next)),
            Err(_) => Err((
                TcpTransportError::Config("identity cell lock poisoned".into()),
                next,
            )),
        }
    }
}

impl maos_a2a_core::router::LocalLeafSource for IdentityCell {
    fn current_leaf_fingerprint(&self) -> Option<PeerCertFingerprint> {
        self.current().map(|g| g.leaf_fp.clone())
    }
}

/// A refused publication: the typed reason and the untouched prepared identity
/// (its key material is destroyed by the caller, outside any guard).
#[derive(Debug)]
pub struct PublishRefusal {
    pub error: TcpTransportError,
    pub prepared: PreparedIdentity,
}

impl std::fmt::Display for PublishRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "identity publication refused: {}", self.error)
    }
}

impl std::error::Error for PublishRefusal {}

/// The generation a publication displaced. Hold it past the manifest guard and
/// drop it there: destroying key material is not guarded work.
#[derive(Debug)]
pub struct DisplacedIdentity(Arc<IdentityGeneration>);

impl DisplacedIdentity {
    pub fn generation(&self) -> &IdentityGeneration {
        &self.0
    }
}

/// Story 14-2 / AC2.4.a — the serving-cert resolver, now a thin reader of the
/// single [`IdentityCell`]. `TlsAcceptor::accept` re-reads the same resolver
/// `Arc` per connection, `resolve` runs exactly once per ClientHello, and rustls
/// never renegotiates — in-flight connections are unaffected by a publication.
/// It holds NO write handle: the only writer is the core-permit-gated
/// [`TcpA2ATransport::publish_identity`].
#[derive(Debug)]
pub struct SwappableServingCert(Arc<IdentityCell>);

impl SwappableServingCert {
    fn new(
        chain: Vec<CertificateDer<'static>>,
        key: &PrivateKeyDer<'static>,
    ) -> Result<Self, TcpTransportError> {
        let generation = Arc::new(IdentityGeneration::build(
            next_generation_id(),
            chain,
            clone_key(key),
        )?);
        Ok(Self(Arc::new(IdentityCell::new(generation, None)?)))
    }
}

impl rustls::server::ResolvesServerCert for SwappableServingCert {
    fn resolve(
        &self,
        _client_hello: rustls::server::ClientHello,
    ) -> Option<Arc<rustls::sign::CertifiedKey>> {
        // A poisoned lock fails CLOSED — no cert resolved, handshake refused.
        self.0.current().map(|g| g.certified.clone())
    }
}

/// Build the listening-side `ServerConfig` (flat, `peer_san = "off"`). See
/// [`build_server_config_with_san`].
pub fn build_server_config(
    chain: &[CertificateDer<'static>],
    key: &PrivateKeyDer<'static>,
    pins: Arc<InMemoryTofuPinStore>,
    posture: TrustPosture,
    validation_time: Option<UnixTime>,
) -> Result<(ServerConfig, Arc<SwappableServingCert>), TcpTransportError> {
    build_server_config_with_san(chain, key, pins, posture, validation_time, SanPolicy::Off)
}

/// Build the listening-side `ServerConfig` with the `TofuPinningVerifier` as
/// the `ClientCertVerifier` (mTLS — both directions pin, AC-A3), serving via a
/// resolver that reads one identity cell. Returns the config AND the resolver.
pub fn build_server_config_with_san(
    chain: &[CertificateDer<'static>],
    key: &PrivateKeyDer<'static>,
    pins: Arc<InMemoryTofuPinStore>,
    posture: TrustPosture,
    validation_time: Option<UnixTime>,
    san: SanPolicy,
) -> Result<(ServerConfig, Arc<SwappableServingCert>), TcpTransportError> {
    let resolver = Arc::new(SwappableServingCert::new(chain.to_vec(), key)?);
    let config =
        server_config_with_resolver(resolver.clone(), pins, posture, validation_time, san)?;
    Ok((config, resolver))
}

fn server_config_with_resolver(
    resolver: Arc<SwappableServingCert>,
    pins: Arc<InMemoryTofuPinStore>,
    posture: TrustPosture,
    validation_time: Option<UnixTime>,
    san: SanPolicy,
) -> Result<ServerConfig, TcpTransportError> {
    let verifier = Arc::new(
        TofuPinningVerifier::new(
            pins,
            posture,
            VerifyDirection::Client,
            None, // listen side learns the peer from the cert (or the SAN under `required`)
            validation_time,
        )
        .with_peer_san(san),
    );
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    Ok(ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| TcpTransportError::Config(format!("protocol versions: {e}")))?
        .with_client_cert_verifier(verifier)
        .with_cert_resolver(resolver))
}

/// Build the dialing-side `ClientConfig` (flat, `peer_san = "off"`).
pub fn build_client_config(
    chain: &[CertificateDer<'static>],
    key: &PrivateKeyDer<'static>,
    pins: Arc<InMemoryTofuPinStore>,
    posture: TrustPosture,
    expected_peer: Option<PeerId>,
    validation_time: Option<UnixTime>,
) -> Result<ClientConfig, TcpTransportError> {
    build_client_config_with_san(
        chain,
        key,
        pins,
        posture,
        expected_peer,
        validation_time,
        SanPolicy::Off,
    )
}

/// Build the dialing-side `ClientConfig` with the `TofuPinningVerifier` as the
/// `ServerCertVerifier`, wired via `.dangerous().with_custom_certificate_verifier`
/// so it runs on the REAL handshake (AC-A3), and presenting this endpoint's own
/// auth cert (mTLS).
pub fn build_client_config_with_san(
    chain: &[CertificateDer<'static>],
    key: &PrivateKeyDer<'static>,
    pins: Arc<InMemoryTofuPinStore>,
    posture: TrustPosture,
    expected_peer: Option<PeerId>,
    validation_time: Option<UnixTime>,
    san: SanPolicy,
) -> Result<ClientConfig, TcpTransportError> {
    let verifier = Arc::new(
        TofuPinningVerifier::new(
            pins,
            posture,
            VerifyDirection::Server,
            expected_peer,
            validation_time,
        )
        .with_peer_san(san),
    );
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| TcpTransportError::Config(format!("protocol versions: {e}")))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_client_auth_cert(chain.to_vec(), clone_key(key))
        .map_err(|e| TcpTransportError::Config(format!("client auth cert: {e}")))
}

#[async_trait]
impl A2APeerRouter for TcpA2ATransport {
    async fn route_outbound(&self, frame: IacFrame, peer: &HostId) -> Result<(), A2AError> {
        self.route_outbound_observed(frame, peer).await.0
    }

    async fn handle_intake(&self, request: A2AJsonRpcRequest) -> A2AJsonRpcResponse {
        self.core.handle_intake(request).await
    }
}

impl A2ATransport for TcpA2ATransport {
    fn local_addr(&self) -> Option<SocketAddr> {
        Some(self.local_addr)
    }
}

/// Bridge `TcpA2ATransport` to the `maos-domain` `A2ARouter` port so the kernel
/// mailbox can dyn-dispatch CrossHost frames through the live wire (AC-A5),
/// mapping `A2AError` → `IacBusError` via the shared
/// `maos_a2a_core::router::map_a2a_error_to_iac_bus` (identical to the loopback
/// router's bridge — AC-A6). `maos-kernel-core` gains NO new public fn.
#[async_trait]
impl maos_domain::ports::a2a::A2ARouter for TcpA2ATransport {
    async fn route_outbound(
        &self,
        frame: IacFrame,
        peer: &HostId,
    ) -> Result<(), maos_domain::iac_bus_types::IacBusError> {
        let outcome = self.route_outbound_receipt(frame, peer).await;
        match outcome.result {
            Ok(()) => Ok(()),
            Err(e) => {
                let mapped = maos_a2a_core::router::map_a2a_error_to_iac_bus(e, peer.as_str());
                // Typed send stage: nothing could have been written (and no peer reply was
                // decoded), so the caller may retract write-ahead evidence of a send.
                if outcome.send_started || outcome.response_decoded {
                    Err(mapped)
                } else {
                    Err(mapped.not_transmitted())
                }
            }
        }
    }
}

/// Interpret one decoded reply exactly as the TCP success branch does. The
/// orphan method (26.2) succeeds only on the dedicated versioned receipt for
/// exactly this request; an ordinary send refuses any orphan receipt.
fn interpret_dialed_response(
    core: &A2ARouterCore,
    peer: &HostId,
    request: &A2AJsonRpcRequest,
    response: A2AJsonRpcResponse,
) -> Result<(), A2AError> {
    if request.method == METHOD_J1_ORPHAN {
        core.interpret_orphan_response(peer, request, response)
    } else {
        core.interpret_response_for_request(peer, request, response)
    }
}

#[cfg(test)]
mod dispatch_tests {
    use super::*;
    use maos_a2a_core::transport::json_rpc::{
        J1_ORPHAN_INTENT, J1_ORPHAN_KERNEL_SENDER, J1_ORPHAN_RESULT, METHOD_IAC_DELIVER,
    };
    use maos_a2a_core::AckBody;
    use maos_domain::frame::{
        ConsentEnvelope, ConsentRecall, FrameAddress, FramePayload, TaskCompletePayload,
    };
    use maos_domain::invariants::i1::IntentClass;
    use maos_domain::invariants::i13::IntentLineage;
    use maos_domain::invariants::i3::FrameOrigin;
    use maos_domain::invariants::i8::A2AIntent;
    use maos_spirit_abi::identity::{FrameKind, SpiritId};
    use smallvec::smallvec;

    fn notice_id() -> [u8; 16] {
        let mut id = [5u8; 16];
        id[7] = 0x42;
        id
    }

    fn receipt_id() -> [u8; 16] {
        let mut id = notice_id();
        id[7] = 0x12;
        id
    }

    fn orphan_request() -> A2AJsonRpcRequest {
        let from = FrameAddress {
            spirit_id: SpiritId::from(J1_ORPHAN_KERNEL_SENDER),
            host_id: Some(HostId("sender".to_string())),
            role: None,
        };
        let frame = IacFrame {
            frame_id: notice_id(),
            timestamp_ns: 0,
            logical_clock: 0,
            from: from.clone(),
            to: smallvec![FrameAddress {
                spirit_id: SpiritId::from("origin"),
                host_id: Some(HostId("receiver".to_string())),
                role: None,
            }],
            kind: FrameKind::TaskComplete,
            intent: IntentClass::Standard,
            payload: FramePayload::TaskComplete(TaskCompletePayload {
                result: J1_ORPHAN_RESULT.to_string(),
            }),
            auto_marker: FrameOrigin::Kernel,
            consent_envelope: Some(ConsentEnvelope {
                consent_id: [0u8; 16],
                granter: from,
                timestamp_ns: 0,
                intent_class: Some(A2AIntent::new(J1_ORPHAN_INTENT)),
                valid_until_ns: None,
                recall: ConsentRecall::Full,
            }),
            intent_lineage: IntentLineage::default(),
        };
        A2AJsonRpcRequest::new(METHOD_J1_ORPHAN, frame, 31).with_boot_nonce(1)
    }

    fn body() -> AckBody {
        AckBody {
            delivered: true,
            receiver_logical_clock: 1,
        }
    }

    fn core() -> A2ARouterCore {
        A2ARouterCore::new(Vec::new(), Arc::new(InMemoryTofuPinStore::new()))
    }

    #[test]
    fn orphan_dispatch_accepts_only_the_exact_receipt() {
        let core = core();
        let peer = HostId("receiver".to_string());
        let request = orphan_request();

        let exact = A2AJsonRpcResponse::orphan_ack(request.id, body(), notice_id(), receipt_id());
        interpret_dialed_response(&core, &peer, &request, exact.clone())
            .expect("exact orphan receipt is success");
        // The same receipt is refused by the ordinary dispatch.
        let mut ordinary = request.clone();
        ordinary.method = METHOD_IAC_DELIVER.to_string();
        assert!(interpret_dialed_response(&core, &peer, &ordinary, exact).is_err());

        // A generic ACK is an error on the orphan method.
        let generic = A2AJsonRpcResponse::ack(request.id, body());
        assert!(interpret_dialed_response(&core, &peer, &request, generic.clone()).is_err());
        // ...but ordinary dispatch accepts it.
        interpret_dialed_response(&core, &peer, &ordinary, generic)
            .expect("generic ACK is ordinary success");

        // A wrong receipt is an error.
        let mut other = receipt_id();
        other[1] ^= 1;
        let wrong = A2AJsonRpcResponse::orphan_ack(request.id, body(), notice_id(), other);
        assert!(interpret_dialed_response(&core, &peer, &request, wrong).is_err());
    }
}
