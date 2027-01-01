#![forbid(unsafe_code)]

//! Authenticated loopback operator HTTP surface.
//!
//! This deliberately owns only the adapter: the scheduler remains the source
//! of truth for reports, and this crate never caches or reconstructs them.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use maos_domain::ports::{BearerAdmission, OperatorPrincipal};
use maos_domain::sandbox::SandboxInspectReport;
use ring::constant_time;

mod inbox;
pub use inbox::{InboxItem, InboxSnapshot, InboxSource, InboxVerb, CLASSES as INBOX_CLASSES};
mod operator_authz;
pub use operator_authz::{
    Admission, Component, DenyReason, HostResource, OperatorAction, OperatorAuthorizer,
    OperatorPolicyEngine, OperatorTarget, PolicyOutcome, ReplayIndex, ReplayLookup, TargetError,
    TargetFault, HUMAN_ONLY_ACTIONS,
};

/// The live read seam implemented by the scheduler.
pub trait SandboxReportSource: Send + Sync + 'static {
    fn sandbox_report(&self, spirit_id: &str) -> Option<SandboxInspectReport>;
}

impl SandboxReportSource for maos_kernel_core::scheduler::SpiritSchedulerAdapter {
    fn sandbox_report(&self, spirit_id: &str) -> Option<SandboxInspectReport> {
        self.sandbox_report_by_spirit_id(spirit_id)
    }
}

/// Story 14-2a / AC1.5 — one open peer-certificate rotation window, as an
/// operator reads it.
///
/// Plain owned scalars ON PURPOSE: this crate depends on `maos-domain` and
/// `maos-kernel-core` and nothing else, so the rotation read surface adds NO
/// crate edge to `maos-a2a-core`, `maos-a2a-tcp` or `maos-cohort` — exactly the
/// shape [`SandboxReportSource`] already uses for the scheduler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RotationWindowRow {
    /// The cohort member whose certificate is rotating.
    pub peer: String,
    /// The generation still serving, retired when the grace elapses.
    pub retiring: String,
    /// The incoming generation the signed manifest declares.
    pub next: String,
    /// What plane A (the live router) ACTUALLY declares right now. During the
    /// window it equals `next`; a rotation wired to a DETACHED router core
    /// reports a `declared` that never moves, which is how a wrong-core wiring
    /// becomes visible instead of silently breaking every frame at promotion.
    pub declared: String,
    /// `"open"` (a live overlap) or `"diverged"` (the committed manifest names a
    /// fingerprint the live planes do not implement, because this peer's
    /// rotation was refused).
    pub state: String,
    /// The manifest version that opened the window.
    pub manifest_version: u64,
    /// Cohort-clock seconds at which it opened.
    pub opened_at_secs: u64,
}

/// Health of the installed rotation read control.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RotationWindowStatus {
    Healthy(Vec<RotationWindowRow>),
    Unhealthy { detail: String },
}

/// Story 14-2a / AC1.5 — the live READ seam over the open-window set.
///
/// ⚠ **READ-ONLY, and that is a design decision, not an omission.** A MUTATING
/// rotation verb here was measured out: it would put a POST body through a
/// hand-rolled GET-only parser, and — decisively — it would invent a SECOND
/// trust path for certificate identity, which is precisely what
/// `main.rs:9844-9853` warns against. The WRITE path is the signed cohort
/// manifest reissue and nothing else. This surface exists because a mechanism
/// an operator cannot observe between open and close is a mechanism they cannot
/// operate: without it, confirming that a signed rotation took means grepping
/// SQLite.
pub trait RotationWindowSource: Send + Sync + 'static {
    /// `None` when NO rotation control is installed in this process — the route
    /// then answers 404. `Some(Healthy(vec![]))` means the control IS installed
    /// and nothing is in flight. `Some(Unhealthy { .. })` answers 503 rather
    /// than laundering a poisoned cache or invalid projection into an empty set.
    fn open_rotation_windows(&self) -> Option<RotationWindowStatus>;
}

/// Story 14-2b / AC3 — one cohort peer's last self-declared manifest version,
/// as an operator reads it.
///
/// Plain owned scalars for the SAME reason as [`RotationWindowRow`]: this crate
/// declares `maos-domain`, `maos-kernel-core`, `ring` and `serde_json` and
/// nothing else, so this surface adds NO crate edge to `maos-cohort`. The
/// crossing is done by [`CohortConvergenceSource`], implemented in `maos-bin`
/// over `CohortManifestState` — never by importing a cohort type here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerVersionRow {
    /// The TLS-verified peer the declaration came from.
    pub peer: String,
    /// The version that peer declared it holds.
    pub declared_version: u64,
    /// The canonical hash it declared at that version, hex-encoded.
    pub declared_hash: String,
    /// Cohort-clock seconds at which the declaration was received.
    pub observed_at_secs: u64,
    /// Whether the record is still a convergence claim at all — `false` once
    /// the peer restarted or the observation aged past its derived bound.
    pub valid: bool,
    /// Why: `"observed"`, `"restarted"` or `"stale"`. Reported BESIDE `valid`
    /// because an operator acts differently on each: a restarted peer needs a
    /// re-pin, a stale one needs its pull path investigated.
    pub state: String,
}

/// Health of the installed convergence read control.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerVersionStatus {
    Healthy(Vec<PeerVersionRow>),
    Unhealthy { detail: String },
}

/// Story 14-2b / AC3 — the live READ seam over retained peer manifest versions.
///
/// ⚠ **READ-ONLY for the same reason [`RotationWindowSource`] is.** Every value
/// behind this seam is a peer's own authenticated self-report received on its
/// own `Pull`; there is no verb here that could change one, and inventing one
/// would be inventing a second write path for cohort manifest state.
///
/// This seam exists because AC1's table would otherwise repeat this repo's
/// named failure mode: `CohortManifest::peer_configs_for` was built by Story
/// 12.1 for exactly one purpose and sat with ZERO production callers until
/// Story 14-2a found it dead two epics later. A retention mechanism with no
/// production reader is not observability.
pub trait CohortConvergenceSource: Send + Sync + 'static {
    /// `None` when this process holds NO cohort manifest state — the route then
    /// answers 404.
    ///
    /// ⚠ `Some(Healthy(vec![]))` means the cohort state IS present and NO peer
    /// has ever declared a version to it. **That is not agreement**, and the
    /// route must never let it read as one: it is the same distinction
    /// [`RotationWindowSource`] draws between "no control installed" and
    /// "nothing in flight".
    fn peer_manifest_versions(&self) -> Option<PeerVersionStatus>;
}

/// Story 14-2c — this host's signed and serving certificate identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelfIdentityRow {
    pub declared: Option<String>,
    pub serving: Option<String>,
    /// `"agree"`, `"diverged"`, or `"unconfirmable"`.
    pub verdict: String,
    pub peers_observed: usize,
    pub peers_total: usize,
    /// Each peer's most recent failed pull, absent after its next success.
    pub last_pull_errors: std::collections::BTreeMap<String, String>,
    /// The cohort manifest admission phase of THIS process
    /// (`booting`, `ready`, `applying`, `repair_only`, `floor_write_uncertain`).
    pub admission_phase: String,
    /// Per other cohort member: the cohort-clock second at which THIS process
    /// last locally Applied or Confirmed a signed manifest artifact received
    /// from that member, authenticated on this host. `None` = never. This is
    /// NOT the remote Pull ACK and NOT the peer's self-reported version
    /// (`/v1/cohort/peer-versions`); only a locally received artifact moves it.
    pub artifact_receipt_clock_secs: std::collections::BTreeMap<String, Option<u64>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelfIdentityStatus {
    Healthy(SelfIdentityRow),
    Unhealthy { detail: String },
}

/// Read-only self-identity diagnostics for a process holding cohort state.
pub trait CohortSelfIdentitySource: Send + Sync + 'static {
    /// `None` only when this process holds no cohort state.
    fn self_identity(&self) -> Option<SelfIdentityStatus>;
}

/// Story 19-7 (AC3, D-19-7-01/06 A) — one pending NFR-Rel-6 re-pin request,
/// as an operator reads it.
///
/// Plain owned scalars for the SAME reason as [`RotationWindowRow`]: this
/// surface adds NO crate edge to `maos-a2a-core`. The mapping from the pin
/// store's request happens in `maos-bin`, the crate that depends on both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepinRequestRow {
    /// The TLS-verified peer whose restart was detected.
    pub peer: String,
    /// The invalidated pin's fingerprint, wire form `sha256:<hex64>` — the
    /// identity an approval keeps (D-19-7-04 A).
    pub pinned_fingerprint: String,
    pub prior_boot_nonce: u64,
    /// The nonce a decision must echo (D-19-7-03 A).
    pub observed_boot_nonce: u64,
    /// Unix seconds.
    pub detected_at_secs: u64,
    /// Unix seconds; a decision at or after it answers 409
    /// `repin_request_expired`.
    pub expires_at_secs: u64,
    /// Listed until superseded, so a late decision reads `expired`, not
    /// `not pending`.
    pub expired: bool,
}

/// Story 21-3 — why a pin is invalidated, as an operator reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerPinInvalidation {
    pub reason: String,
    /// `None` for a manual invalidation.
    pub prior_boot_nonce: Option<u64>,
}

/// Story 21-3 — one TOFU pin as `GET /v1/a2a/pins` reads it (plain owned
/// scalars: no `maos-a2a-core` edge, as [`RepinRequestRow`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerPinRow {
    pub peer: String,
    /// Wire form `sha256:<hex64>`.
    pub fingerprint: String,
    /// Durable count of fingerprint changes since first seed.
    pub generation: u64,
    pub boot_nonce: u64,
    pub invalidated: Option<PeerPinInvalidation>,
}

/// Health of the installed pin store; `Unhealthy` answers 503 `pins_unhealthy`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PeerPinStatus {
    Healthy(Vec<PeerPinRow>),
    Unhealthy { detail: String },
}

/// Configuration for the authenticated operator endpoint.
#[derive(Debug, Clone)]
pub struct OperatorHttpConfig {
    pub bind: SocketAddr,
    pub bearer_token: String,
}

impl OperatorHttpConfig {
    /// The safe shipped binding. Callers must still provide an operator token.
    pub fn loopback(bearer_token: String) -> Self {
        Self {
            bind: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            bearer_token,
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Story 16-1 — the MUTATING half of the operator surface.
//
// Until this story the door was GET-only, served by ONE thread that read to
// `\r\n\r\n` in a 16 KiB buffer, scanned every line of the request for the
// bearer (so a BODY line `Authorization: Bearer …` counted as the header),
// answered 404 for every unknown request line, and broke its accept loop on
// the first non-`WouldBlock` error — leaving the process alive with no
// listener. None of that carries a POST body safely.
//
// What follows is the bounded form ADR-062 (amended, Story 16-1) requires:
// auth before route and method, a header scan that stops at the blank line, a
// request-read deadline that covers headers AND body, `Content-Length`
// required for POST, 64 KiB refused WITHOUT reading, a bounded worker pool, a
// panic-isolating handler, and an accept loop that continues.
// ─────────────────────────────────────────────────────────────────────────────

/// The whole-request read deadline: headers plus body.
///
/// Replaces a 2 s timeout on each individual `read()`, which a client dripping
/// one byte every 1.9 s could hold open forever — BEFORE authenticating.
const REQUEST_READ_DEADLINE: Duration = Duration::from_secs(5);

/// Cap on the header section. A request whose headers do not end inside this
/// is refused rather than buffered.
const MAX_HEADER_BYTES: usize = 16 * 1024;

/// Cap on a POST body (ADR-062: "bounded body parsing"). Refused from
/// `Content-Length` alone, so an oversized body is never read.
pub const MAX_BODY_BYTES: usize = 64 * 1024;

/// Concurrent connections served at once. One slow POST used to stall every
/// other verb: `fire_on_pause` runs Spirit hook code, an upgrade runs a
/// hot swap, a CRL import runs an admission guard.
const MAX_WORKERS: usize = 16;

/// How long a route waits for its kernel transition before answering 503.
const DEFAULT_ROUTE_BUDGET: Duration = Duration::from_secs(10);

/// The budget for the routes that run long; `route_budget` names each one
/// (upgrade, uninstall, CRL import, hot-swap precheck, load, pick, revoke,
/// pause and resume).
const LONG_ROUTE_BUDGET: Duration = Duration::from_secs(30);

/// A submitted command that has not been picked up yet.
pub const COMMAND_QUEUED: u8 = 0;
/// A command the port has committed to running. From here it runs to
/// completion and writes its rows, whatever the server answers.
pub const COMMAND_STARTED: u8 = 1;
/// A command the SERVER withdrew because its route budget expired before the
/// port started it. It must never run.
pub const COMMAND_WITHDRAWN: u8 = 2;

/// Fixed body of every 405. Byte-equal across routes on purpose: a read route
/// must not leak which verbs exist by varying its refusal.
pub const METHOD_NOT_ALLOWED_BODY: &[u8] = br#"{"error":"method_not_allowed"}"#;
/// Fixed body of a pool-exhaustion 503. Nothing was submitted.
pub const BUSY_BODY: &[u8] = br#"{"error":"busy"}"#;
/// Fixed body of a per-Spirit serialization 503. The command was WITHDRAWN
/// before it started, so there is no `operation_id` to look up: retry the
/// command itself.
pub const SPIRIT_BUSY_BODY: &[u8] = br#"{"error":"spirit_busy"}"#;
/// Fixed body of a captured handler panic. The pool worker survives it.
pub const INTERNAL_BODY: &[u8] = br#"{"error":"internal"}"#;
const NOT_FOUND_BODY: &[u8] = br#"{"error":"not_found"}"#;
const UNAUTHORIZED_BODY: &[u8] = br#"{"error":"unauthorized"}"#;

/// The request header carrying the caller's identity assertion. At most one per request: a
/// repeat (identical or not) is refused before dispatch.
pub const ASSERTION_HEADER: &str = "X-Maos-Operator-Assertion";
/// The reply header naming the authenticated operator (`OperatorPrincipal::display`).
pub const OPERATOR_HEADER: &str = "X-Maos-Operator";
/// The longest operator label echoed in [`OPERATOR_HEADER`]; a longer or non-printable one is
/// omitted rather than truncated or escaped.
const MAX_OPERATOR_LABEL_BYTES: usize = 256;

/// Which upgrade policy the operator asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpgradePolicyRequest {
    /// The default: the kernel's hot-swap coordinator, same pid.
    HotSwap,
    /// Story 19-5 (D-19-5-01 A): the door unloads the predecessor and admits
    /// the successor through the daemon's `load → admit → start` triple, at a
    /// new pid; a refused successor restores the predecessor (`reverted`).
    /// Before unload, `cold_swap_unrestorable` (409) refuses incomplete
    /// retained manifests, identity/version drift from the live SCB, and
    /// classes the door cannot reconstruct (including scalar-port Mira).
    ColdSwap,
    /// Story 19-5 (D-19-5-08 A): the kernel's migrator policy — a hot swap
    /// that requires the successor to declare `[migrates_from]`.
    Migrator,
}

/// Story 23-2 (D-23-2-01 A, D-23-2-03) — an identity assertion (a compact JWT) carried by a door
/// request. It is a credential: `Debug` prints `<redacted>`, there is no `Display` and no
/// `Serialize`, and the only way to read it is the explicit [`Assertion::expose`].
/// Parsing admits only the compact-JWT alphabet (`[A-Za-z0-9._-]`) up to
/// [`Assertion::MAX_BYTES`], so it can carry no control byte or whitespace.
#[derive(Clone, PartialEq, Eq)]
pub struct Assertion(String);

impl Assertion {
    /// The longest assertion accepted.
    pub const MAX_BYTES: usize = 16 * 1024;

    /// `None` when `raw` is empty, too long or outside the compact-JWT alphabet.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let admissible = !raw.is_empty()
            && raw.len() <= Self::MAX_BYTES
            && raw
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
        admissible.then(|| Self(raw.to_owned()))
    }

    /// The assertion text. Hand it to a verifier and nowhere else.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Assertion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Every state-changing operation the door carries.
///
/// One enum rather than one trait method per verb: the port implementation in
/// `maos-bin` serializes these per Spirit id (D-16-1-R), and a shape it can
/// match on is what makes "which Spirit does this command touch" a total
/// function instead of eighteen ad-hoc answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperatorCommand {
    Start {
        spirit_id: String,
    },
    Pause {
        spirit_id: String,
    },
    Resume {
        spirit_id: String,
    },
    Unload {
        spirit_id: String,
    },
    /// FR13 (D-LRQC-03 A) — the door-only release of a quarantined Spirit's fences and holds.
    QuarantineRelease {
        spirit_id: String,
    },
    Posture {
        spirit_id: String,
        posture: String,
    },
    Upgrade {
        spirit_id: String,
        target_manifest: String,
        policy: UpgradePolicyRequest,
        attestation: Option<String>,
        vetter_keyring: Option<String>,
        /// The predecessor version a persisted multi-hop plan starts from.
        /// Only meaningful with `create_plan`.
        from_version: Option<String>,
        /// Candidate successor manifests the resolver validates into a chain.
        candidates: Vec<String>,
        /// Resolve, validate, hash and persist a multi-hop migration plan
        /// without starting an upgrade.
        create_plan: bool,
    },
    HotSwapPrecheck {
        spirit_id: String,
        target_manifest: Option<String>,
    },
    Uninstall {
        spirit_id: String,
    },
    ResolveHalt {
        spirit_id: String,
        halt_id: String,
        resolution: String,
        rationale: Option<String>,
    },
    OrchestratorEnqueue {
        spirit_id: String,
        text: String,
    },
    /// Story 19-2 (D-19-2-05 A, FR51(c)) — recall EVERY pending instruction
    /// from the Spirit's buffer; keyed on the Spirit so it serializes with
    /// `OrchestratorEnqueue`.
    OrchestratorRecall {
        spirit_id: String,
    },
    /// Story 19-2 (D-19-2-07 A) — a director's 1-based option pick on a
    /// running Butler's notification. No principal travels: it is bound at
    /// the daemon's boot (D-19-2-08 A).
    OptionPick {
        spirit_id: String,
        pick: usize,
        work_mode: String,
    },
    /// Story 22-4 (D-22-4-05 A) — hand a running, directable Spirit one task. Completes once
    /// the task is accepted into its bounded queue (`task_id`, `replayed`); the answer is read
    /// later through `GET /v1/tasks/{id}`. `idempotency_key` (`[A-Za-z0-9._-]{1,128}`) makes a
    /// client retry return the same task (D-22-4-07 A).
    Ask {
        spirit_id: String,
        text: String,
        idempotency_key: Option<String>,
        /// Story 23-2 (D-23-2-01 A) — the asserting principal's own assertion; `None` keeps the
        /// environment assertion (D-23-2-05 A).
        assertion: Option<Assertion>,
    },
    RevokeToken {
        token_id: String,
    },
    /// The CRL's own bytes, never a path: a path would resolve in the daemon's
    /// working directory, which is not the operator's (D-16-1-X).
    ImportRevocations {
        crl: Vec<u8>,
    },
    ForgetMemory {
        principal: String,
        reason: Option<String>,
    },
    ReleaseLegalHold {
        principal: String,
    },
    /// Story 22-6 (D-22-6-08 A, ADR-062) — seal the oldest prefix of the Transparency Log into
    /// a signed segment now, below every floor the daemon knows. Host-wide: no Spirit key.
    AuditRotate,
    /// Story 36.3 — export an evidence bundle now (`maosctl audit export-evidence`). Host-wide:
    /// no Spirit key. Both paths are ABSOLUTE: the daemon resolves them in its own working
    /// directory, which is not the operator's.
    AuditExportEvidence {
        out: String,
        audit_bundle: Option<String>,
        /// Story 36.4 — an earlier head note the auditor holds (`--since`), also an absolute path.
        since: Option<String>,
    },
    /// Story 37.8 — the inclusion proof of one row (`maosctl audit inclusion-proof`). It carries the row's
    /// record, so it is a journaled command. Host-wide: no Spirit key. Exactly one of the two selectors.
    AuditInclusionProof {
        frame_id: Option<String>,
        insertion_id: Option<i64>,
    },
    /// An authenticated operator decision; Spirits have no decision port.
    SkillDecision {
        entry: String,
        approve: bool,
        actor: String,
    },
    AdmitGovernanceSchema {
        schema: serde_json::Value,
    },
    /// Story 16-6 — admit a Spirit into the running daemon from a manifest.
    ///
    /// The manifest travels as a CANONICAL ABSOLUTE PATH, canonicalised by
    /// the client. D-16-1-X's reason for `ImportRevocations` carrying bytes
    /// is that a relative path resolves in the DAEMON's working directory,
    /// not the operator's; canonicalising client-side answers the same
    /// objection while keeping the daemon the only reader of the file, which
    /// is what lets the same gates `maos run` applies apply here.
    ///
    /// It carries no `spirit_id`: the id IS the manifest's `[class].name` and
    /// is not known until the daemon has parsed it. See `spirit_key`.
    Load {
        manifest: String,
    },
    /// Story 19-7 (D-19-7-01/03/04 A) — an operator's consent decision on a
    /// pending NFR-Rel-6 re-pin request.
    ///
    /// It carries NO fingerprint, by ruling: an approval re-pins the peer's
    /// CURRENT pinned fingerprint with the pending observed nonce, so this
    /// route can re-arm restart detection but can never change which
    /// certificate a peer is (ADR-062, Amendment — Story 19-7).
    RepinDecision {
        peer: String,
        /// Must echo the pending observed nonce, else 409.
        boot_nonce: u64,
        approve: bool,
        actor: String,
    },
    /// Story 23-5 (D-23-5-25 A) — send one text message to a CONFIGURED outbound A2A peer.
    /// The Host fetches the peer's card from its configured URL, verifies the signature
    /// against the pinned key and only then sends `SendMessage` (`returnImmediately`).
    /// Completes with `{peer, task_id, state, kid}`; the answer is read through
    /// `GET /v1/a2a/send/{peer}/{task_id}`. No URL, key or credential travels on the wire.
    A2aSend {
        peer: String,
        text: String,
    },
    /// Story 24.3 (FR72) — a human's verdict on one pending approval generation. It decides
    /// whether the Spirit may RETRY; it mints nothing. `intent` is the decider's rationale
    /// (bounded, printable); the decider is the authenticated principal, never a field here.
    ApprovalDecision {
        approval_id: String,
        approve: bool,
        intent: String,
    },
    /// Story 24.6 (FR73) — raise one Spirit's budget for the window of a pending budget halt.
    /// `expected_version` is the limit's version the caller read; the decider is the
    /// authenticated principal, never a field here.
    BudgetOverride {
        spirit_id: String,
        halt_id: String,
        new_limit_micro_usd: u64,
        expected_version: u64,
        intent: String,
    },
    /// Story 24.5 — the operator asks the Host to request the consented daily collective
    /// digest from `target` for the admitted Spirit `spirit`. The Host attests that Spirit and
    /// the verified operator to the target; no assertion or bearer travels. Completes with
    /// `{target, spirit, request_id}`.
    CollectiveDigestRead {
        target: String,
        spirit: String,
    },
}

impl OperatorCommand {
    /// The Spirit id this command mutates, when it names one.
    ///
    /// The serialization key of D-16-1-R. `None` for the commands whose effect
    /// is host-wide (a CRL import, a memory erase, a legal-hold release, a
    /// schema admission) — those are not serialized against a Spirit.
    pub fn spirit_key(&self) -> Option<&str> {
        match self {
            Self::Start { spirit_id }
            | Self::Pause { spirit_id }
            | Self::Resume { spirit_id }
            | Self::Unload { spirit_id }
            | Self::Posture { spirit_id, .. }
            | Self::Upgrade { spirit_id, .. }
            | Self::HotSwapPrecheck { spirit_id, .. }
            | Self::Uninstall { spirit_id }
            | Self::ResolveHalt { spirit_id, .. }
            | Self::OrchestratorEnqueue { spirit_id, .. }
            | Self::OrchestratorRecall { spirit_id }
            | Self::QuarantineRelease { spirit_id }
            | Self::OptionPick { spirit_id, .. }
            | Self::Ask { spirit_id, .. }
            // Story 24.5 — the attestation is taken under the named Spirit's command lock, so an
            // unload or reload cannot interleave between the liveness check and the attestation.
            | Self::CollectiveDigestRead { spirit: spirit_id, .. } => Some(spirit_id),
            // `Load` is `None` BY CONSTRUCTION, not by omission: the id it
            // will create lives inside a file the daemon has not opened yet,
            // so no port-level key exists at enqueue time. The handler takes
            // the per-Spirit lock ITSELF once the parse yields the id
            // (D-16-6-D) — without it, two concurrent loads of the same id
            // both pass the kernel's `resolve_pid` check and both insert,
            // because that check and the insert are separate lock
            // acquisitions with the whole of `admit_spirit` between them.
            Self::RevokeToken { .. }
            | Self::ImportRevocations { .. }
            | Self::ForgetMemory { .. }
            | Self::ReleaseLegalHold { .. }
            | Self::AuditRotate
            | Self::AuditExportEvidence { .. }
            | Self::AuditInclusionProof { .. }
            | Self::AdmitGovernanceSchema { .. }
            | Self::SkillDecision { .. }
            // Story 19-7 — a host trust decision has no Spirit. The handler
            // serializes decisions itself, so two operators cannot interleave
            // record → Approval Decision Log row → consent on one peer.
            | Self::RepinDecision { .. }
            // Story 23-5 — a peer send serializes on no Spirit.
            | Self::A2aSend { .. }
            // Story 24.3 — a decision serializes on the store's own transaction, not a Spirit.
            | Self::ApprovalDecision { .. }
            // Story 24.6 — serialized by the ledger's own transaction (version compare-and-set).
            | Self::BudgetOverride { .. }
            | Self::Load { .. } => None,
        }
    }

    /// Whether the command names files of the Host's own file system on the caller's word. The
    /// remote face never runs such a command (the route layer refuses it).
    #[must_use]
    pub fn local_only(&self) -> bool {
        matches!(self, Self::AuditExportEvidence { .. })
    }

    /// How long the route waits before withdrawing or reporting
    /// `handler_still_running`.
    ///
    /// ⚠ This match ends in `_`, so a missing arm COMPILES and silently
    /// inherits `DEFAULT_ROUTE_BUDGET`. It is the one `OperatorCommand`
    /// match the compiler does not police; the control is obligation (l).
    pub fn route_budget(&self) -> Duration {
        match self {
            Self::Upgrade { .. }
            | Self::Uninstall { .. }
            | Self::ImportRevocations { .. }
            | Self::HotSwapPrecheck { .. }
            // Story 16-6 — `Load` runs the whole load → admit → start triple,
            // which dispatches the Spirit's `on_load` and `on_start` hooks;
            // each carries its own manifest `[budget]` cap, and two of them
            // do not fit inside a 10 s route.
            | Self::Load { .. }
            // Story 19-2 — a pick may run the option's MCP effect (a remote
            // call on the Butler's own port) inside the request.
            | Self::OptionPick { .. }
            // Story 19-2 (AC7/AC8) — revoke waits on the Worker stop and
            // pause/resume on the Worker freeze, each bounded by the root's
            // 25 s `TEARDOWN_BUDGET`, which a 10 s route would cut short.
            | Self::RevokeToken { .. }
            | Self::Pause { .. }
            | Self::Resume { .. }
            // Story 22-6 — a seal copies a prefix of the log window by window; a large
            // prefix does not fit inside a 10 s route.
            // Story 23-5 — a card fetch and one `SendMessage`, each bounded by the transport.
            | Self::A2aSend { .. }
            // Story 24.5 — one outbound dial to the target Host.
            | Self::CollectiveDigestRead { .. }
            | Self::AuditRotate
            // Story 36.3 — an export waits for the store, streams the log and signs an index.
            | Self::AuditExportEvidence { .. } => LONG_ROUTE_BUDGET,
            // Story 19-7 — explicit, never inherited from `_`: a re-pin
            // decision is a store lookup, one Approval Decision Log row and a
            // non-blocking consent read. Story 19-2's recall is a buffer drain
            // and its Approval Decision Log rows.
            Self::RepinDecision { .. }
            | Self::OrchestratorRecall { .. }
            | Self::ApprovalDecision { .. }
            | Self::BudgetOverride { .. } => DEFAULT_ROUTE_BUDGET,
            // Story 22-4 (AC2) — explicit, never inherited from `_`: an ask is a state check,
            // one accept row and a queue push; the turn itself runs after the 200.
            Self::Ask { .. } => DEFAULT_ROUTE_BUDGET,
            _ => DEFAULT_ROUTE_BUDGET,
        }
    }
}

/// What a command did, as the door reports it.
///
/// Every variant names the KERNEL outcome, not an HTTP status, because the
/// handler's job is the transition and the server's job is the mapping. The
/// `code` is the machine-readable name `maosctl` prints and maps to an exit
/// code (D-16-1-P).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperatorOutcome {
    /// The transition happened. The value is the route's JSON body.
    Completed(serde_json::Value),
    /// 404 — no such Spirit, halt, token or principal.
    NotFound { code: String, detail: String },
    /// 409 — the transition is not legal from the current state, or the request
    /// asks for something the door refuses on principle (a non-increasing
    /// version, a `[cli_wrapper]` upgrade target).
    Conflict { code: String, detail: String },
    /// 400 — the request itself is malformed in a way only the handler can see
    /// (an unreadable manifest, an unparseable CRL).
    Invalid { code: String, detail: String },
    /// 500 — the handler ran and failed.
    Failed { code: String, detail: String },
    /// 500 `operator_audit_failed` — the command ran (or was attempted) but its required
    /// completion receipt could not be made durable. Never a success: the effect may have
    /// happened, the receipt is missing, and nothing is retried. `operation_id` joins the
    /// admission decision row; `handler_outcome` is the typed outcome the handler produced.
    ReceiptMissing {
        operation_id: String,
        handler_outcome: String,
    },
}

/// The handle a [`OperatorCommandPort::submit`] hands back.
pub struct OperatorSubmission {
    /// The id the PORT minted. The server never mints one: an id in a 503 must
    /// be findable in the Transparency Log, and only the side that writes the
    /// row can promise that.
    pub operation_id: String,
    /// The shared `Queued`/`Started`/`Withdrawn` word. The port CASes
    /// `Queued → Started` when it commits to running; the server CASes
    /// `Queued → Withdrawn` when its budget expires first. Exactly one wins,
    /// which is why "the budget expired" and "the command started" are never
    /// both reported (V-25: a starved runtime made a timer-based answer lie).
    pub state: Arc<AtomicU8>,
    /// Delivered exactly once, by the task that ran the command.
    pub completion: mpsc::Receiver<OperatorOutcome>,
}

/// Why a request's credentials were refused. Carries no identity and no credential bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthnFailure {
    /// 401 — absent, duplicated, malformed, unverifiable or expired credentials.
    Invalid,
    /// 503 — the verifier cannot be consulted (configured-down SSO, nothing provisioned).
    Unavailable,
}

/// A command the port has authorized and whose admission decision is durable. Only a
/// `Permit` can be wrapped, so a submitter cannot hold one for a denied request. The actor,
/// canonical action/target and correlation travel with the command from here to its receipt
/// and are never re-derived from the request.
#[derive(Debug, Clone)]
pub struct AdmittedCommand {
    principal: OperatorPrincipal,
    admission: Admission,
}

impl AdmittedCommand {
    /// `None` unless `admission` is a [`Admission::Permit`].
    #[must_use]
    pub fn new(principal: OperatorPrincipal, admission: Admission) -> Option<Self> {
        matches!(admission, Admission::Permit { .. }).then_some(Self {
            principal,
            admission,
        })
    }

    #[must_use]
    pub fn principal(&self) -> &OperatorPrincipal {
        &self.principal
    }

    /// The `Permit` this command was admitted under (replay lookups need a fresh one).
    #[must_use]
    pub fn admission(&self) -> &Admission {
        &self.admission
    }

    #[must_use]
    pub fn action(&self) -> OperatorAction {
        match &self.admission {
            Admission::Permit { action, .. } | Admission::Deny { action, .. } => *action,
            Admission::Unavailable | Admission::Malformed(_) => {
                unreachable!("an AdmittedCommand is only built from a Permit")
            }
        }
    }

    #[must_use]
    pub fn target(&self) -> &OperatorTarget {
        match &self.admission {
            Admission::Permit { target, .. } | Admission::Deny { target, .. } => target,
            Admission::Unavailable | Admission::Malformed(_) => {
                unreachable!("an AdmittedCommand is only built from a Permit")
            }
        }
    }

    /// The operation id / join key shared by the decision row, the completion row and the reply.
    #[must_use]
    pub fn correlation(&self) -> &str {
        match &self.admission {
            Admission::Permit { correlation, .. } => correlation,
            _ => unreachable!("an AdmittedCommand is only built from a Permit"),
        }
    }
}

/// Why admission refused a command before anything was submitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmissionRefusal {
    /// 403 — policy or eligibility denied; the denial row is durable. `code` is
    /// `operator_forbidden` or `operator_human_only`; the body carries nothing else.
    Forbidden { code: &'static str },
    /// 503 `operator_unavailable` — no valid policy, or the engine could not evaluate.
    Unavailable,
    /// 400 `operator_target_malformed` — refused before any state-bearing probe.
    Malformed,
    /// 500 `operator_audit_failed` — the mandatory decision row could not be written, so
    /// nothing was submitted. `operation_id` is the attempted operation/journal id.
    AuditFailed { operation_id: String },
    /// 409 `idempotency_key_reused` — this actor used the key for a different action/target.
    KeyReuse,
}

/// The port's verdict on one command.
#[derive(Debug, Clone)]
pub enum CommandAdmission {
    Admitted(AdmittedCommand),
    /// Same-actor idempotent replay: the original result, nothing re-run.
    Replayed(OperatorOutcome),
    Refused(AdmissionRefusal),
}

/// One Spirit's live control block, as an operator reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpiritStatusRow {
    pub spirit_id: String,
    pub pid: u32,
    pub boot_nonce: String,
    /// Read from `SpiritControlBlock::current_state`, never from a journal row:
    /// a journal-only handler must not be able to make this say `Paused`.
    pub lifecycle_state: String,
    /// Read from the same `PolicyTable` snapshot `evaluate_with_posture` reads.
    pub posture: String,
    /// Story 16-6 (R23(i)) — the posture ceiling actually in force.
    ///
    /// `posture` above is only `state.current`. Without this key, an operator
    /// who configures `operator_posture_ceiling` has no surface anywhere that
    /// shows the clamp took effect: `admit_spirit` writes a `LifecycleEntry`
    /// with no posture field, so a clamped admission is indistinguishable
    /// from an unclamped one. §16a requires BOTH the requested and the
    /// effective ceiling to be readable, and a requirement with no surface is
    /// a claim standing in for a control.
    pub posture_ceiling: String,
}

/// The daemon itself, for "is this the root that holds my home's stores".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonStatusRow {
    pub pid: u32,
    pub boot_nonce: String,
    pub version: String,
    pub spirit_ids: Vec<String>,
    pub audit_degraded: bool,
    pub audit_drop_count: u64,
    /// Story 22-2 (D-22-2-02 A) — the live audit store accepts a write lock right now. A
    /// separate probe connection runs `BEGIN IMMEDIATE; ROLLBACK` (no row is written); false
    /// when that fails or times out. A new sibling key, like `lifecycle_states`.
    pub audit_store_writable: bool,
    /// Story 16-6 (R2) — each id's lifecycle state, positionally aligned with
    /// `spirit_ids`.
    ///
    /// A NEW SIBLING KEY, never a reshape of `spirit_ids` into objects:
    /// `post_surface_16_1.rs` asserts `daemon["spirit_ids"][0] == "butler"`.
    ///
    /// Why it exists: `maosctl load` creates a Spirit that nothing supervises
    /// — the DRR picker selects only `Running` — so a loaded-and-forgotten
    /// Spirit was indistinguishable from a working one on the only surface
    /// that enumerates the daemon. Observability is the contract; it is the
    /// operator's cue to `start` it or `unload` it.
    pub lifecycle_states: Vec<String>,
}

/// One Spirit's Orchestrator buffer occupancy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrchestratorStatusRow {
    pub spirit_id: String,
    pub pending: usize,
    pub capacity: usize,
}

/// Story 22-4 (AC1) — one directed task as `GET /v1/tasks/{id}` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskStatusRow {
    pub task_id: String,
    pub spirit_id: String,
    /// Who handed the task over (`door`; 23-5 adds its own origin).
    pub origin: String,
    /// `queued | running | completed | halted | failed | orphaned | interrupted`.
    pub state: String,
    /// The Spirit's answer, as journaled (redacted), for a `completed` task.
    pub result: Option<String>,
    pub halt: Option<TaskHaltRow>,
    /// Why a task that gave no answer ended (`deadline_exceeded`, `session_ended`, ...).
    pub reason: Option<String>,
    pub accepted_ns: u64,
    pub ended_ns: Option<u64>,
    /// Story 43.3 — the operation that accepted the task (the original one, for a retried `ask`).
    pub operation_id: Option<String>,
    /// Story 43.3 — when the task's idempotency key stops naming it, once the task has ended;
    /// `None` while it lives. A key retried after this is a new request.
    pub replay_until_ns: Option<u64>,
}

/// The kernel halt recorded on the target while a task ran (D-22-4-09 A).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskHaltRow {
    pub halt_id: String,
    pub state: String,
}

/// Story 22-5 (AC2) — the optional body of `GET /v1/spirits/{id}/session`. `after_rowid: None`
/// asks for the newest `limit` rows; `Some(n)` for the rows past the cursors, oldest first.
/// `after_decision` is the Approval Decision Log cursor (`source: "approval"` rows).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionQuery {
    pub after_rowid: Option<u64>,
    pub after_decision: u64,
    pub limit: usize,
}

/// One applied CRL, as `maosctl revocations list` renders it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevocationRow {
    /// Hex, never the 32-integer array `serde` produces for a `CrlId`.
    pub crl_id: String,
    pub matched_count: usize,
    pub revoked_count: usize,
}

/// Story 16-1 / D-16-1-F — the SYNC seam between this crate's blocking server
/// and the daemon's async kernel.
///
/// Sync on purpose. The alternative considered and rejected was handing
/// `bind` a `tokio::runtime::Handle` and calling `block_on` inside each
/// handler: that puts runtime lifetime into the server's signature, blocks a
/// runtime worker from a non-runtime thread, and gives this crate an opinion
/// about the daemon's executor. Instead `maos-bin` implements this trait over
/// a `Handle` it captured in its own `async main`, spawns each kernel future
/// there, and delivers the outcome down `completion`.
///
/// The read methods follow the `SandboxReportSource`/`RotationWindowSource`
/// shape: `None` means "no such object", never an empty value that could be
/// mistaken for one.
pub trait OperatorCommandPort: Send + Sync + 'static {
    /// Authenticate one request (EVERY request, reads included). Called only after the shared
    /// bearer matched in constant time (`bearer` is that witness); `assertion` is the one
    /// `X-Maos-Operator-Assertion` header, already framed and alphabet-checked. The default
    /// fails closed.
    fn authenticate(
        &self,
        _bearer: BearerAdmission,
        _assertion: Option<&Assertion>,
    ) -> Result<OperatorPrincipal, AuthnFailure> {
        Err(AuthnFailure::Unavailable)
    }

    /// Story 35.9 (D-35.9-04 A) — authenticate one request of the REMOTE face, where the
    /// assertion is the only credential. There is no [`BearerAdmission`] parameter, so no
    /// remote request can yield the shared-bearer principal; the only principal a port can
    /// answer is a verified SSO one. The default fails closed.
    // maos-control: remote_operator_door
    fn authenticate_remote(
        &self,
        _assertion: &Assertion,
    ) -> Result<OperatorPrincipal, AuthnFailure> {
        Err(AuthnFailure::Unavailable)
    }

    /// Authorize `command` for `principal` and make the decision durable BEFORE anything is
    /// submitted. The default fails closed.
    fn admit(
        &self,
        _principal: &OperatorPrincipal,
        _command: &OperatorCommand,
    ) -> CommandAdmission {
        CommandAdmission::Refused(AdmissionRefusal::Unavailable)
    }

    /// Hand an ADMITTED command to the daemon. Returns as soon as the command is
    /// QUEUED — never blocks for the transition. The submission's `operation_id` is the
    /// admission's correlation.
    ///
    /// `deadline` is the route budget, passed so the port can answer
    /// `spirit_busy` itself just before the server gives up rather than
    /// leaving the server to guess.
    fn submit(
        &self,
        admitted: AdmittedCommand,
        command: OperatorCommand,
        deadline: Duration,
    ) -> OperatorSubmission;

    /// The typed outcome the server-side boundary reached for `operation_id` (completed,
    /// withdrawn `SpiritBusy`, still-running, internal). Observation only: it changes nothing
    /// and is called once per admitted submission, whether or not the client is still there.
    fn finished(&self, _operation_id: &str, _outcome: &SubmitOutcome) {}

    fn spirit_status(&self, spirit_id: &str) -> Option<SpiritStatusRow>;

    fn daemon_status(&self) -> DaemonStatusRow;

    fn orchestrator_status(&self, spirit_id: &str) -> Option<OrchestratorStatusRow>;

    fn applied_revocations(&self) -> Vec<RevocationRow>;

    /// Durable skill list/show, including complete payload and revision evidence.
    fn skills_status(&self, entry: Option<&str>, roots: &[String]) -> OperatorOutcome;

    /// Story 19-7 (AC3) — every pending re-pin request, expired ones
    /// included. `None` when this process holds NO re-pin control (only the
    /// `cohort-a2a-daemon` root installs one): the route then answers 404,
    /// never an empty list that would read as "no restart detected".
    fn pending_repins(&self) -> Option<Vec<RepinRequestRow>> {
        None
    }

    /// Story 24.3 — the live pending approvals `principal` may see, each with what that
    /// principal may do to it. `None` when this process holds no approval hold (404, never an
    /// empty list); `Some(Err(_))` when the store cannot be read (503), distinct from an empty
    /// `Ok`.
    fn pending_approvals(
        &self,
        _principal: &OperatorPrincipal,
    ) -> Option<Result<Vec<PendingApprovalRow>, String>> {
        None
    }

    /// Story 24.2 — the decisions `principal` may take, from every producer's read-only
    /// projection. `None`: this process serves no inbox (404). `Some(Err(()))`: the operator
    /// policy cannot be consulted (fixed 503, nothing disclosed).
    fn inbox(&self, _principal: &OperatorPrincipal) -> Option<Result<InboxSnapshot, ()>> {
        None
    }

    /// Story 24.6 — the pending budget halts `principal` may override (24.2's budget rows).
    /// `None`: no budgets here (404); `Some(Err(_))`: unreadable or undecidable (503).
    fn pending_budget_halts(
        &self,
        _principal: &OperatorPrincipal,
    ) -> Option<Result<Vec<maos_domain::budget::BudgetHaltRow>, String>> {
        None
    }

    /// Story 21-3 — the daemon's durable TOFU pins, sorted by peer. `None`
    /// when this process installed no pin store: the route then answers 404,
    /// never an empty array that would read as "nothing pinned".
    fn peer_pins(&self) -> Option<PeerPinStatus> {
        None
    }

    /// Story 22-4 (D-22-4-05 A) — one directed task by id. `None` when this process holds no
    /// such task (or serves no tasks): the route then answers 404 `task_not_found`.
    ///
    /// The authenticated `principal` reads only a task it owns; a task of another operator is
    /// the same `None` as an absent one. `Err(code)` is a store that cannot be read (fenced,
    /// unavailable, no usable key): the route answers 503 with that code, never 404, so a poller
    /// does not conclude the task is gone.
    ///
    /// # Errors
    /// The store's typed code (`task_store_fenced`, `task_store_unavailable`, ...).
    fn task_status(
        &self,
        _principal: &OperatorPrincipal,
        _task_id: &str,
    ) -> Result<Option<TaskStatusRow>, String> {
        Ok(None)
    }

    /// Story 23-5 (D-23-5-25 A) — poll one task a prior `A2aSend` created: the card is fetched
    /// and verified again (one verdict per fetch), then `GetTask` goes to the peer. `None` when
    /// this process configures no outbound peers: the route then answers 404.
    ///
    /// Only the operator that sent the task polls it; any other `principal` gets `None`.
    fn a2a_poll(
        &self,
        _principal: &OperatorPrincipal,
        _peer: &str,
        _task_id: &str,
    ) -> Option<OperatorOutcome> {
        None
    }

    /// Story 22-5 (AC1) — one JSON object per Spirit the Host holds, sorted by id (`id`, `pid`,
    /// `state`, `form`, `originator`, `task`, `more_tasks`, `age_secs`, `spend {in,out}`). `None`
    /// when this process serves no agent list: the route then answers 404, never an empty array.
    fn agents(&self) -> Option<Vec<serde_json::Value>> {
        None
    }

    /// Story 36.5 — the audit status (`GET /v1/audit/status`): bytes, retention state, causes.
    /// `None`: this process serves no audit status (404); `Some(Err(_))`: the status itself could
    /// not be composed (503). A condition the Host could not read is inside the body, never an
    /// error here and never a healthy-looking answer.
    fn audit_status(&self) -> Option<Result<serde_json::Value, String>> {
        None
    }

    /// Story 22-5 (AC2) — one Spirit's session page `{spirit_id, pid, boot_nonce, rows}`. `None`
    /// for an id that does not resolve (404); `Some(Err(_))` when the journal cannot be read
    /// (503 `audit_unavailable`).
    fn session(
        &self,
        _spirit_id: &str,
        _query: &SessionQuery,
    ) -> Option<Result<serde_json::Value, String>> {
        None
    }
}

/// Story 35.9 (AD-21) — the byte stream one door connection runs over. `TcpStream` on the
/// loopback door; the TLS driver's connection type in `maos-bin` on the remote one. The trait is
/// owned here so this crate takes no TLS dependency.
///
/// Timeouts follow `TcpStream`: `None` blocks, `Some(d)` bounds ONE read (or write) call, and a
/// timed-out call fails with `WouldBlock` or `TimedOut`.
pub trait DoorStream: Read + Write + Send + 'static {
    /// Bound each following read.
    ///
    /// # Errors
    /// The transport's refusal to set it.
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> std::io::Result<()>;
    /// Bound each following write.
    ///
    /// # Errors
    /// The transport's refusal to set it.
    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> std::io::Result<()>;
    /// Close both directions. Best effort: the connection is finished either way.
    fn close(&mut self);
}

impl DoorStream for TcpStream {
    fn set_read_timeout(&mut self, timeout: Option<Duration>) -> std::io::Result<()> {
        TcpStream::set_read_timeout(self, timeout)
    }

    fn set_write_timeout(&mut self, timeout: Option<Duration>) -> std::io::Result<()> {
        TcpStream::set_write_timeout(self, timeout)
    }

    fn close(&mut self) {
        let _ = self.shutdown(std::net::Shutdown::Both);
    }
}

/// How a door connection is admitted (Story 35.9).
///
/// `LoopbackBearer` is the loopback door's rule, unchanged: exactly one `Authorization: Bearer`
/// header matching the token in constant time, and an optional assertion beside it.
/// `RemoteAssertion` is the off-host face's: any `Authorization` header at all is refused 400
/// before a credential is read, and the assertion is the only credential.
pub enum DoorMode {
    LoopbackBearer {
        token: String,
    },
    /// `request` bounds reading the head and body (from when `serve` starts, which the driver
    /// calls after the handshake) and, separately, the response write.
    RemoteAssertion {
        request: Duration,
    },
}

/// Why the remote face refused a request before authenticating it (the driver counts these;
/// a refusal is never a log row, D-35.9-12 A).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoorRefusal {
    /// 400 `operator_bearer_offhost`: an `Authorization` header was present.
    BearerOffHost,
    /// 401: the assertion was absent, repeated, malformed or rejected by the verifier.
    Unauthenticated,
    /// The request head or its framing was refused before authentication (400, 408, 411, 413).
    MalformedHead,
}

/// What one served connection answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DoorServed {
    pub status: u16,
    pub refusal: Option<DoorRefusal>,
}

/// The door's request handler: the routes, bounds and admission one connection runs, generic
/// over its stream. The loopback acceptor and the remote TLS driver both call [`Self::serve`].
pub struct DoorHandler<S: SandboxReportSource> {
    source: Arc<S>,
    rotation: Option<Arc<dyn RotationWindowSource>>,
    convergence: Option<Arc<dyn CohortConvergenceSource>>,
    self_identity: Option<Arc<dyn CohortSelfIdentitySource>>,
    commands: Option<Arc<dyn OperatorCommandPort>>,
}

impl<S: SandboxReportSource> DoorHandler<S> {
    #[must_use]
    pub fn new(
        source: Arc<S>,
        rotation: Option<Arc<dyn RotationWindowSource>>,
        convergence: Option<Arc<dyn CohortConvergenceSource>>,
        self_identity: Option<Arc<dyn CohortSelfIdentitySource>>,
        commands: Option<Arc<dyn OperatorCommandPort>>,
    ) -> Self {
        Self {
            source,
            rotation,
            convergence,
            self_identity,
            commands,
        }
    }

    /// Serve ONE request on `stream`, answer it and close the stream. `overloaded` answers a
    /// request that authenticated with 503 `busy` instead of routing it (the loopback pool's
    /// overflow path).
    ///
    /// # Errors
    /// The response could not be written.
    pub fn serve<St: DoorStream>(
        &self,
        stream: St,
        mode: &DoorMode,
        overloaded: bool,
    ) -> Result<DoorServed, std::io::Error> {
        self.serve_reporting(stream, mode, overloaded, &mut |_| {})
    }

    /// [`Self::serve`] that hands every pre-authentication refusal of the remote face to `report`
    /// BEFORE the reply is written, so a client that resets without reading the reply is still
    /// counted.
    ///
    /// # Errors
    /// The response could not be written (`report` has already run).
    pub fn serve_reporting<St: DoorStream>(
        &self,
        stream: St,
        mode: &DoorMode,
        overloaded: bool,
        report: &mut dyn FnMut(DoorRefusal),
    ) -> Result<DoorServed, std::io::Error> {
        let routes = Routes {
            source: self.source.as_ref(),
            rotation: self.rotation.as_deref(),
            convergence: self.convergence.as_deref(),
            self_identity: self.self_identity.as_deref(),
            commands: self.commands.as_deref(),
            principal: None,
            remote: false,
        };
        serve_connection(stream, &routes, mode, overloaded, report)
    }
}

/// A running server with explicit shutdown for daemon teardown and tests.
pub struct OperatorHttpServer {
    local_addr: SocketAddr,
    stop: Arc<AtomicBool>,
    acceptor: Option<JoinHandle<()>>,
    workers: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

/// Everything a route may read, borrowed for the life of one request.
struct Routes<'a, S: SandboxReportSource> {
    source: &'a S,
    rotation: Option<&'a dyn RotationWindowSource>,
    convergence: Option<&'a dyn CohortConvergenceSource>,
    self_identity: Option<&'a dyn CohortSelfIdentitySource>,
    commands: Option<&'a dyn OperatorCommandPort>,
    /// The authenticated principal of THIS request; `None` only before authentication ran or
    /// when no command port is installed.
    principal: Option<&'a OperatorPrincipal>,
    /// This request came in on the remote (off-host) face.
    remote: bool,
}

impl OperatorHttpServer {
    /// `rotation` is `None` in every process with no cohort daemon config: the
    /// route then answers 404 rather than an empty list, so "no rotation
    /// control in this process" and "no windows open" are never confused.
    ///
    /// `convergence` is `None` on the same condition and for the same reason
    /// (Story 14-2b / AC3): an absent cohort state must not render as a cohort
    /// in which no peer has diverged.
    ///
    /// No command port: every mutating route answers 404 on the same
    /// "the control is not installed here" convention. Story 16-1's door roots
    /// call [`Self::bind_with_commands`].
    pub fn bind<S: SandboxReportSource>(
        config: OperatorHttpConfig,
        source: Arc<S>,
        rotation: Option<Arc<dyn RotationWindowSource>>,
        convergence: Option<Arc<dyn CohortConvergenceSource>>,
        self_identity: Option<Arc<dyn CohortSelfIdentitySource>>,
    ) -> Result<Self, std::io::Error> {
        Self::bind_with_commands(config, source, rotation, convergence, self_identity, None)
    }

    /// Story 16-1 — the full door, with the mutating surface installed.
    pub fn bind_with_commands<S: SandboxReportSource>(
        config: OperatorHttpConfig,
        source: Arc<S>,
        rotation: Option<Arc<dyn RotationWindowSource>>,
        convergence: Option<Arc<dyn CohortConvergenceSource>>,
        self_identity: Option<Arc<dyn CohortSelfIdentitySource>>,
        commands: Option<Arc<dyn OperatorCommandPort>>,
    ) -> Result<Self, std::io::Error> {
        if config.bearer_token.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "MAOS_OPERATOR_BEARER_TOKEN must be configured for operator HTTP",
            ));
        }
        if !config.bind.ip().is_loopback() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "operator HTTP must bind a loopback address",
            ));
        }
        let handler = Arc::new(DoorHandler::new(
            source,
            rotation,
            convergence,
            self_identity,
            commands,
        ));
        let mode = Arc::new(DoorMode::LoopbackBearer {
            token: config.bearer_token.clone(),
        });
        let listener = TcpListener::bind(config.bind)?;
        listener.set_nonblocking(true)?;
        let local_addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let workers: Arc<Mutex<Vec<JoinHandle<()>>>> = Arc::new(Mutex::new(Vec::new()));
        let acceptor = {
            let stop = Arc::clone(&stop);
            let workers = Arc::clone(&workers);
            let in_flight = Arc::new(AtomicUsize::new(0));
            thread::spawn(move || {
                while !stop.load(Ordering::Acquire) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            // Keep at most MAX_WORKERS spawned connections.
                            // Overload is handled synchronously by the acceptor:
                            // this bounds threads while still authenticating
                            // before returning a typed 503.
                            let previous = in_flight.fetch_add(1, Ordering::AcqRel);
                            if previous >= MAX_WORKERS {
                                in_flight.fetch_sub(1, Ordering::AcqRel);
                                let _ = handler.serve(stream, &mode, true);
                                continue;
                            }
                            let handler = Arc::clone(&handler);
                            let mode = Arc::clone(&mode);
                            let in_flight_worker = Arc::clone(&in_flight);
                            let worker = thread::spawn(move || {
                                let _ = handler.serve(stream, &mode, false);
                                in_flight_worker.fetch_sub(1, Ordering::AcqRel);
                            });
                            if let Ok(mut workers) = workers.lock() {
                                workers.retain(|handle| !handle.is_finished());
                                workers.push(worker);
                            }
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(10));
                        }
                        // ⚠ CONTINUE, never break. Breaking here left the
                        // process alive with no listener and no diagnostic —
                        // every subsequent operator verb reported "daemon not
                        // running" against a daemon that was running.
                        Err(error) => {
                            eprintln!("maos: operator HTTP accept error (continuing): {error}");
                            thread::sleep(Duration::from_millis(10));
                        }
                    }
                }
            })
        };
        Ok(Self {
            local_addr,
            stop,
            acceptor: Some(acceptor),
            workers,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Stop accepting and join the accept thread and every pool worker.
    ///
    /// Called by [`Drop`], and directly by the daemon's SIGTERM path, which
    /// must release the listener BEFORE it drains the audit channel: every
    /// worker holds a port clone, the port holds the scheduler, the scheduler
    /// holds the capability adapter, and that holds an `audit_tx` clone — so a
    /// live server makes the drain time out at 10 s (Trap 16).
    pub fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(acceptor) = self.acceptor.take() {
            let _ = acceptor.join();
        }
        let handles = match self.workers.lock() {
            Ok(mut workers) => std::mem::take(&mut *workers),
            Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
        };
        for handle in handles {
            let _ = handle.join();
        }
    }
}

impl Drop for OperatorHttpServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// One HTTP status and body.
struct Response {
    status: u16,
    body: Vec<u8>,
    /// The authenticated operator's label, echoed in [`OPERATOR_HEADER`].
    operator: Option<String>,
    /// Set by the remote face's pre-route refusals, for the driver's counters.
    refusal: Option<DoorRefusal>,
}

impl Response {
    fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            body: body.into(),
            operator: None,
            refusal: None,
        }
    }

    fn refused(mut self, refusal: DoorRefusal) -> Self {
        self.refusal = Some(refusal);
        self
    }

    /// The remote face's 401 for an assertion that is repeated, malformed or rejected.
    fn remote_unauthorized() -> Self {
        Self::new(401, UNAUTHORIZED_BODY).refused(DoorRefusal::Unauthenticated)
    }

    fn value(status: u16, body: serde_json::Value) -> Self {
        match serde_json::to_vec(&body) {
            Ok(body) => Self::new(status, body),
            Err(_) => Self::new(500, INTERNAL_BODY),
        }
    }

    fn error(status: u16, code: &str, detail: &str) -> Self {
        Self::value(
            status,
            serde_json::json!({ "error": code, "detail": detail }),
        )
    }

    /// A typed refusal with a fixed body: the code and nothing else.
    fn code_only(status: u16, code: &str) -> Self {
        Self::value(status, serde_json::json!({ "error": code }))
    }
}

impl AdmissionRefusal {
    fn into_response(self) -> Response {
        match self {
            Self::Forbidden { code } => Response::code_only(403, code),
            Self::Unavailable => Response::code_only(503, "operator_unavailable"),
            Self::Malformed => Response::code_only(400, "operator_target_malformed"),
            Self::AuditFailed { operation_id } => Response::value(
                500,
                serde_json::json!({
                    "error": "operator_audit_failed",
                    "operation_id": operation_id,
                    "effect": "none",
                }),
            ),
            Self::KeyReuse => Response::code_only(409, "idempotency_key_reused"),
        }
    }
}

impl OperatorOutcome {
    fn into_response(self) -> Response {
        match self {
            Self::Completed(value) => Response::value(200, value),
            Self::NotFound { code, detail } => Response::error(404, &code, &detail),
            Self::Conflict { code, detail } => Response::error(409, &code, &detail),
            Self::Invalid { code, detail } => Response::error(400, &code, &detail),
            // Story 19-2 (AC4) — the upstream MCP call failed AFTER the pick
            // was recorded: a gateway failure, not the handler's.
            Self::Failed { code, detail } if code == "mcp_failed" => {
                Response::error(502, &code, &detail)
            }
            Self::Failed { code, detail } => Response::error(500, &code, &detail),
            Self::ReceiptMissing {
                operation_id,
                handler_outcome,
            } => Response::value(
                500,
                serde_json::json!({
                    "error": "operator_audit_failed",
                    "operation_id": operation_id,
                    "effect": "attempted",
                    "receipt": "missing",
                    "handler_outcome": handler_outcome,
                }),
            ),
        }
    }
}

/// One authenticated request, with its body still on the wire.
///
/// The body is read **lazily**, by [`Self::body`], and that ordering is
/// load-bearing: `POST /v1/cohort/self-identity` must answer 405 because the
/// route is read-only, NOT 411 because a refusal-by-method was overtaken by a
/// `Content-Length` requirement the route never had.
struct Incoming<'a> {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    /// The verified request's `X-Maos-Operator-Assertion`, when it carried one.
    assertion: Option<Assertion>,
    stream: &'a mut dyn DoorStream,
    deadline: Instant,
    /// Bytes already read past the header terminator.
    buffered: Vec<u8>,
    body: Option<Vec<u8>>,
}

impl Incoming<'_> {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The request body, read on first call and cached.
    ///
    /// `Content-Length` is REQUIRED here (411) and the 64 KiB bound is
    /// enforced from that header alone (413) — reading 4 GiB to discover it is
    /// too large is the denial of service the bound exists to prevent.
    fn body(&mut self) -> Result<&[u8], Response> {
        if self.body.is_none() {
            if self
                .headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("transfer-encoding"))
            {
                return Err(Response::error(
                    400,
                    "bad_request",
                    "Transfer-Encoding is unsupported",
                ));
            }
            let mut lengths = self
                .headers
                .iter()
                .filter(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                .map(|(_, value)| value.as_str());
            let Some(declared) = lengths.next() else {
                return Err(Response::error(
                    411,
                    "length_required",
                    "a body-bearing method requires Content-Length",
                ));
            };
            if lengths.next().is_some() {
                return Err(Response::error(
                    400,
                    "bad_request",
                    "duplicate Content-Length",
                ));
            }
            let length: usize = declared.parse().map_err(|_| {
                Response::error(400, "bad_request", "Content-Length is not a number")
            })?;
            if length > MAX_BODY_BYTES {
                return Err(Response::error(
                    413,
                    "payload_too_large",
                    "request body exceeds 64 KiB",
                ));
            }
            if self.buffered.len() > length {
                return Err(Response::error(
                    400,
                    "bad_request",
                    "request body longer than Content-Length",
                ));
            }
            let mut body = std::mem::take(&mut self.buffered);
            while body.len() < length {
                let mut chunk = vec![0_u8; (length - body.len()).min(8192)];
                let read = read_within(self.stream, self.deadline, &mut chunk)?;
                if read == 0 {
                    return Err(Response::error(
                        400,
                        "bad_request",
                        "request body shorter than Content-Length",
                    ));
                }
                body.extend_from_slice(&chunk[..read]);
            }
            self.body = Some(body);
        }
        Ok(self.body.as_deref().unwrap_or_default())
    }
}

/// The authenticated head of one request.
struct Head {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    /// Bytes already read past the header terminator.
    buffered: Vec<u8>,
    /// The single `X-Maos-Operator-Assertion` value, unparsed.
    assertion: Option<String>,
    /// How the request was admitted.
    credential: Credential,
}

/// The credential a head was admitted with.
enum Credential {
    /// Witness of the constant-time bearer match (loopback door).
    Bearer(BearerAdmission),
    /// No bearer: the assertion is the only credential (remote face).
    Remote,
}

fn serve_connection<S: SandboxReportSource, St: DoorStream>(
    mut stream: St,
    routes: &Routes<'_, S>,
    mode: &DoorMode,
    overloaded: bool,
    report: &mut dyn FnMut(DoorRefusal),
) -> Result<DoorServed, std::io::Error> {
    let request_budget = match mode {
        DoorMode::LoopbackBearer { .. } => REQUEST_READ_DEADLINE,
        DoorMode::RemoteAssertion { request } => *request,
    };
    let deadline = Instant::now() + request_budget;
    let response = match read_head(&mut stream, deadline, mode) {
        Ok(_head) if overloaded => Response::new(503, BUSY_BODY),
        Ok(head) => match authenticate(routes, &head) {
            Err(response) => response,
            Ok((principal, assertion)) => {
                let scoped = Routes {
                    source: routes.source,
                    rotation: routes.rotation,
                    convergence: routes.convergence,
                    self_identity: routes.self_identity,
                    commands: routes.commands,
                    principal: principal.as_ref(),
                    remote: matches!(head.credential, Credential::Remote),
                };
                let mut request = Incoming {
                    method: head.method,
                    path: head.path,
                    headers: head.headers,
                    assertion,
                    stream: &mut stream,
                    deadline,
                    buffered: head.buffered,
                    body: None,
                };
                // A handler panic must cost one request, not the pool worker and
                // not the daemon.
                let mut response =
                    std::panic::catch_unwind(AssertUnwindSafe(|| route(&scoped, &mut request)))
                        .unwrap_or_else(|_| Response::new(500, INTERNAL_BODY));
                response.operator = principal.as_ref().and_then(operator_label);
                response
            }
        },
        Err(mut response) => {
            if matches!(mode, DoorMode::RemoteAssertion { .. }) && response.refusal.is_none() {
                response.refusal = Some(DoorRefusal::MalformedHead);
            }
            response
        }
    };
    if let Some(refusal) = response.refusal {
        report(refusal);
    }
    if let DoorMode::RemoteAssertion { request } = mode {
        // The response write is bounded by its own `request` (D-35.9-03 A).
        let _ = stream.set_write_timeout(Some(*request));
    }
    respond_and_close(&mut stream, &response)?;
    Ok(DoorServed {
        status: response.status,
        refusal: response.refusal,
    })
}

/// Authenticate EVERY request (reads included) before any route is looked at. With a command
/// port installed the port decides; with none, an assertion header has nothing to verify it
/// and is refused rather than ignored.
fn authenticate<S: SandboxReportSource>(
    routes: &Routes<'_, S>,
    head: &Head,
) -> Result<(Option<OperatorPrincipal>, Option<Assertion>), Response> {
    let assertion = match head.assertion.as_deref() {
        None => None,
        Some(raw) => match Assertion::parse(raw) {
            Some(assertion) => Some(assertion),
            None if matches!(head.credential, Credential::Remote) => {
                return Err(Response::remote_unauthorized());
            }
            None => return Err(Response::new(401, UNAUTHORIZED_BODY)),
        },
    };
    let bearer = match head.credential {
        Credential::Bearer(bearer) => bearer,
        // maos-control: remote_operator_door
        Credential::Remote => {
            let Some(port) = routes.commands else {
                return Err(Response::code_only(503, "operator_unavailable"));
            };
            let Some(presented) = assertion else {
                return Err(Response::code_only(401, "operator_assertion_required")
                    .refused(DoorRefusal::Unauthenticated));
            };
            return match port.authenticate_remote(&presented) {
                Ok(principal) => Ok((Some(principal), Some(presented))),
                Err(AuthnFailure::Invalid) => Err(Response::remote_unauthorized()),
                Err(AuthnFailure::Unavailable) => {
                    Err(Response::code_only(503, "operator_unavailable"))
                }
            };
        }
    };
    let Some(port) = routes.commands else {
        return if assertion.is_some() {
            Err(Response::new(401, UNAUTHORIZED_BODY))
        } else {
            Ok((None, None))
        };
    };
    match port.authenticate(bearer, assertion.as_ref()) {
        Ok(principal) => Ok((Some(principal), assertion)),
        Err(AuthnFailure::Invalid) => Err(Response::new(401, UNAUTHORIZED_BODY)),
        Err(AuthnFailure::Unavailable) => Err(Response::code_only(503, "operator_unavailable")),
    }
}

/// The label echoed in [`OPERATOR_HEADER`]: printable ASCII only and bounded, else omitted
/// (a header value must never carry CR/LF or control bytes from a verified claim).
fn operator_label(principal: &OperatorPrincipal) -> Option<String> {
    let label = principal.display();
    let printable = !label.is_empty()
        && label.len() <= MAX_OPERATOR_LABEL_BYTES
        && label.bytes().all(|byte| (0x20..=0x7e).contains(&byte));
    printable.then_some(label)
}

/// Read the header section and authenticate the bearer.
///
/// Authentication happens here, BEFORE the method or the path is looked at and
/// before any body byte is read, so an anonymous request learns nothing about
/// which routes exist. Exactly ONE `Authorization` header and at most ONE
/// `X-Maos-Operator-Assertion` header are admitted, compared case-insensitively: a repeat is
/// refused whether or not its copies agree, so no framing trick can pick which copy is read.
fn read_head(
    stream: &mut dyn DoorStream,
    deadline: Instant,
    mode: &DoorMode,
) -> Result<Head, Response> {
    let mut buffer = Vec::with_capacity(2048);
    let head_end = loop {
        if buffer.len() > MAX_HEADER_BYTES {
            return Err(Response::error(
                413,
                "header_too_large",
                "request header section exceeds 16 KiB",
            ));
        }
        let mut chunk = [0_u8; 2048];
        let read = read_within(stream, deadline, &mut chunk)?;
        if read == 0 {
            break None;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(end) = find_head_end(&buffer) {
            if end > MAX_HEADER_BYTES {
                return Err(Response::error(
                    413,
                    "header_too_large",
                    "request header section exceeds 16 KiB",
                ));
            }
            break Some(end);
        }
    };
    let Some(head_end) = head_end else {
        return Err(Response::error(
            400,
            "bad_request",
            "request header section did not terminate",
        ));
    };
    let head = std::str::from_utf8(&buffer[..head_end])
        .map_err(|_| Response::error(400, "bad_request", "request header is not UTF-8"))?
        .to_owned();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_ascii_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let path = parts.next().unwrap_or("").to_owned();
    let version = parts.next().unwrap_or("");
    let request_line_valid = !method.is_empty()
        && !path.is_empty()
        && matches!(version, "HTTP/1.0" | "HTTP/1.1")
        && parts.next().is_none();

    let mut malformed_header = false;
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| match line.split_once(':') {
            // A field name is an RFC 9110 token, exactly as sent: a folded continuation, a
            // whitespace-prefixed or whitespace-suffixed name is malformed, never trimmed into
            // a header some other parser would read differently.
            Some((key, value)) if is_field_token(key) => {
                Some((key.to_owned(), value.trim().to_owned()))
            }
            _ => {
                malformed_header = true;
                None
            }
        })
        .collect();

    let credential = match mode {
        // maos-control: door_authentication
        DoorMode::LoopbackBearer { token } => {
            let mut authorizations = headers
                .iter()
                .filter(|(key, _)| key.eq_ignore_ascii_case("authorization"));
            let bearer = match (authorizations.next(), authorizations.next()) {
                (Some((_, value)), None) => value
                    .strip_prefix("Bearer ")
                    .filter(|presented| {
                        constant_time::verify_slices_are_equal(
                            token.as_bytes(),
                            presented.as_bytes(),
                        )
                        .is_ok()
                    })
                    .map(|_| BearerAdmission::after_constant_time_match()),
                _ => None,
            };
            let Some(bearer) = bearer else {
                return Err(Response::new(401, UNAUTHORIZED_BODY));
            };
            Credential::Bearer(bearer)
        }
        // maos-control: remote_operator_door
        DoorMode::RemoteAssertion { .. } => {
            // The shared door secret never travels off-host: ANY `Authorization` header (one or
            // many, any value) is refused before the assertion is read, so no verifier is
            // consulted and no bearer is compared.
            if headers
                .iter()
                .any(|(key, _)| key.eq_ignore_ascii_case("authorization"))
            {
                return Err(Response::code_only(400, "operator_bearer_offhost")
                    .refused(DoorRefusal::BearerOffHost));
            }
            Credential::Remote
        }
    };
    let mut assertions = headers
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(ASSERTION_HEADER))
        .map(|(_, value)| value);
    let assertion = assertions.next().cloned();
    if assertions.next().is_some() {
        return Err(match credential {
            Credential::Remote => Response::remote_unauthorized(),
            Credential::Bearer(_) => Response::new(401, UNAUTHORIZED_BODY),
        });
    }
    if matches!(credential, Credential::Remote) && assertion.is_none() {
        return Err(Response::code_only(401, "operator_assertion_required")
            .refused(DoorRefusal::Unauthenticated));
    }
    // Framing ambiguity is a property of the HEAD, whatever the method: a duplicate or non-numeric
    // `Content-Length`, or ANY `Transfer-Encoding` (the door implements no transfer coding, so
    // alone it is as unsupported as beside `Content-Length`), is refused here, so a GET that never
    // reads a body cannot carry it past the parser.
    let framing_headers = |name: &'static str| {
        headers
            .iter()
            .filter(move |(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    };
    let lengths: Vec<&str> = framing_headers("content-length").collect();
    let ambiguous_framing = lengths.len() > 1
        || lengths
            .iter()
            .any(|value| value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()))
        || framing_headers("transfer-encoding").next().is_some();
    if !request_line_valid || malformed_header || ambiguous_framing {
        return Err(Response::error(
            400,
            "bad_request",
            "malformed request head",
        ));
    }
    Ok(Head {
        method,
        path,
        headers,
        buffered: buffer[head_end + 4..].to_vec(),
        assertion,
        credential,
    })
}

/// An RFC 9110 `token`: the only characters a header field name may contain.
fn is_field_token(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}

fn find_head_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|window| window == b"\r\n\r\n")
}

/// One `read` bounded by the WHOLE-request deadline, so a client that keeps
/// each individual read inside the timeout still cannot hold the connection.
fn read_within(
    stream: &mut dyn DoorStream,
    deadline: Instant,
    into: &mut [u8],
) -> Result<usize, Response> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(Response::error(
            408,
            "request_timeout",
            "request not received within the read deadline",
        ));
    }
    stream
        .set_read_timeout(Some(remaining))
        .map_err(|error| Response::error(500, "internal", &error.to_string()))?;
    stream.read(into).map_err(|error| match error.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => Response::error(
            408,
            "request_timeout",
            "request not received within the read deadline",
        ),
        _ => Response::error(400, "bad_request", &error.to_string()),
    })
}

/// The route table.
///
/// ⚠ Anti-rot anchors for ADR-062's gate
/// (`xtask/tests/decision_adrs_and_provisioning.rs`, the `"062"` arm): the four
/// read routes it pins are `GET /v1/a2a/rotation-windows`,
/// `GET /v1/cohort/peer-versions`, `GET /v1/cohort/self-identity` and
/// `GET /v1/spirits/` — matched below by path segments rather than by whole
/// request-line literals, which is why they are named here. A dev who renames
/// a path re-points the ADR in the SAME commit.
///
/// Segment matching, not request-line string comparison: `/v1/spirits/x/sandbox`
/// and `/v1/spirits/x` used to be told apart by a suffix strip, so any new
/// `/v1/spirits/{id}` route would have swallowed the sandbox one depending on
/// declaration order.
fn route<S: SandboxReportSource>(routes: &Routes<'_, S>, request: &mut Incoming<'_>) -> Response {
    // Owned copies so the segment borrows do not conflict with the lazy,
    // `&mut self` body read the POST arms perform.
    let method = request.method.clone();
    let method = method.as_str();
    let path = request.path.clone();
    let segments: Vec<&str> = path
        .split('?')
        .next()
        .unwrap_or("")
        .trim_start_matches('/')
        .split('/')
        .collect();
    match segments.as_slice() {
        ["v1", "daemon"] => get_only(method, || match routes.commands {
            Some(port) => {
                let daemon = port.daemon_status();
                Response::value(
                    200,
                    serde_json::json!({
                        "pid": daemon.pid,
                        "boot_nonce": daemon.boot_nonce,
                        "version": daemon.version,
                        "spirit_ids": daemon.spirit_ids,
                        "lifecycle_states": daemon.lifecycle_states,
                        "audit_degraded": daemon.audit_degraded,
                        "audit_drop_count": daemon.audit_drop_count,
                        "audit_store_writable": daemon.audit_store_writable,
                    }),
                )
            }
            None => Response::new(404, NOT_FOUND_BODY),
        }),
        // Story 22-5 (AC1) — every Spirit the Host holds, sorted by id; a read, no row written.
        ["v1", "agents"] => get_only(method, || match routes.commands.and_then(|p| p.agents()) {
            Some(rows) => Response::value(200, rows.into()),
            None => Response::new(404, NOT_FOUND_BODY),
        }),
        ["v1", "a2a", "rotation-windows"] => get_only(method, || rotation_windows(routes)),
        // Story 19-7 (AC3) — the re-pin consent surface. The list is a read
        // (405 to every other method); the decision is POST-only, its peer
        // segment validated before the method guard like every id route.
        ["v1", "a2a", "repins"] => get_only(method, || pending_repins(routes)),
        // Story 24.3 — the pending-approval projection (a read) and the decision (POST-only,
        // its id validated before the method guard like every id route).
        // Story 24.2 — the needs-you inbox: read-only, authenticated per request, filtered per
        // principal at the door.
        ["v1", "inbox"] => get_only(method, || {
            match routes
                .commands
                .zip(routes.principal)
                .and_then(|(port, principal)| port.inbox(principal))
            {
                None => Response::new(404, NOT_FOUND_BODY),
                Some(Err(())) => Response::error(
                    503,
                    "inbox_unavailable",
                    "the operator policy cannot be consulted",
                ),
                Some(Ok(snapshot)) => Response::value(200, snapshot.to_json()),
            }
        }),
        ["v1", "approvals"] => get_only(method, || pending_approvals(routes)),
        // Story 24.6 — budget halts (a read) and the override (POST-only).
        ["v1", "budgets"] => get_only(method, || pending_budget_halts(routes)),
        ["v1", "budgets", spirit, "override"] => {
            let spirit = match validate_id(spirit) {
                Ok(id) => id,
                Err(response) => return response,
            };
            if let Err(response) = post_guard(method, request) {
                return response;
            }
            match request.body() {
                Ok(raw) => budget_override(routes, spirit, raw),
                Err(response) => response,
            }
        }
        ["v1", "approvals", id, verb @ ("approve" | "deny")] => {
            // Only a server-issued id (`ap-` + 32 lowercase hex) reaches admission, so no
            // caller text is ever journaled as a target.
            let issued = id.strip_prefix("ap-").is_some_and(|hex| {
                hex.len() == 32 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            });
            if !issued {
                return Response::error(400, "bad_request", "not an issued approval id");
            }
            if let Err(response) = post_guard(method, request) {
                return response;
            }
            match request.body() {
                Ok(raw) => approval_decision(routes, id, *verb == "approve", raw),
                Err(response) => response,
            }
        }
        ["v1", "a2a", "pins"] => get_only(method, || peer_pins(routes)),
        // Story 23-5 (D-23-5-25 A) — the operator's outbound send; the peer is a configured
        // NAME, never a URL. Body: exactly `{"peer": <id>, "text": <string>}`.
        ["v1", "a2a", "send"] => {
            if let Err(response) = post_guard(method, request) {
                return response;
            }
            match body_json(request) {
                Ok(body) => a2a_send(routes, &body),
                Err(response) => response,
            }
        }
        // Story 24.5 — the operator's governed collective digest read. Body: exactly
        // `{"target": <host id>, "spirit": <spirit id>}`.
        ["v1", "collective", "digest-read"] => {
            if let Err(response) = post_guard(method, request) {
                return response;
            }
            match body_json(request) {
                Ok(body) => collective_digest_read(routes, &body),
                Err(response) => response,
            }
        }
        ["v1", "a2a", "send", peer, task_id] => {
            let peer = match validate_id(peer) {
                Ok(peer) => peer,
                Err(response) => return response,
            };
            let task_id = match validate_peer_task_id(task_id) {
                Ok(task_id) => task_id,
                Err(response) => return response,
            };
            get_only(method, || {
                match routes
                    .commands
                    .zip(routes.principal)
                    .and_then(|(port, principal)| port.a2a_poll(principal, peer, task_id))
                {
                    Some(outcome) => outcome.into_response(),
                    None => Response::new(404, NOT_FOUND_BODY),
                }
            })
        }
        ["v1", "a2a", "repins", peer] => {
            let peer = match validate_id(peer) {
                Ok(peer) => peer,
                Err(response) => return response,
            };
            if let Err(response) = post_guard(method, request) {
                return response;
            }
            match body_json(request) {
                Ok(body) => repin_decision(routes, peer, &body),
                Err(response) => response,
            }
        }
        // Story 22-4 (AC2) — GET-only; a read writes no row. The id is validated before the
        // method guard like every id route.
        ["v1", "tasks", id] => {
            let id = match validate_id(id) {
                Ok(id) => id,
                Err(response) => return response,
            };
            get_only(method, || {
                match routes
                    .commands
                    .zip(routes.principal)
                    .map_or(Ok(None), |(port, principal)| {
                        port.task_status(principal, id)
                    }) {
                    Ok(Some(row)) => task_status_response(row),
                    Ok(None) => Response::error(404, "task_not_found", "no such task"),
                    Err(code) => Response::error(
                        503,
                        &code,
                        "the task store cannot be read; the task is not gone, retry",
                    ),
                }
            })
        }
        ["v1", "cohort", "peer-versions"] => get_only(method, || peer_versions(routes)),
        ["v1", "cohort", "self-identity"] => get_only(method, || self_identity(routes)),
        // Story 16-6 (D-16-6-E) — the COLLECTION route. `["v1","spirits"]`
        // fell to the `_ => 404` below until now, so a new arm here has no
        // ordering conflict with the delicate `{id}` / `{id}/sandbox`
        // disambiguation above.
        //
        // A load cannot travel on `POST /v1/spirits/{id}/{verb}`: `validate_id`
        // permits `[A-Za-z0-9._-]{1,128}`, so a filesystem path can never be a
        // path segment; the id does not exist until the manifest is parsed;
        // and `lifecycle_command` answers `spirit_not_loaded` from
        // `resolve_pid` BEFORE doing anything, which is the exact inverse of
        // what a load needs.
        ["v1", "spirits"] => {
            if let Err(response) = post_guard(method, request) {
                return response;
            }
            let body = match body_json(request) {
                Ok(body) => body,
                Err(response) => return response,
            };
            match required_str(&body, "manifest") {
                Ok(manifest) => submit(routes, OperatorCommand::Load { manifest }),
                Err(response) => response,
            }
        }
        // Story 22-5 (AC2) — one Spirit's header-only session. GET-only, before the POST-only
        // `{verb}` arm below; a read writes no row and submits no command.
        ["v1", "spirits", id, "session"] => {
            let id = match validate_id(id) {
                Ok(id) => id,
                Err(response) => return response,
            };
            get_only(method, || {
                let query = match session_query(request) {
                    Ok(query) => query,
                    Err(response) => return response,
                };
                match routes.commands.and_then(|port| port.session(id, &query)) {
                    Some(Ok(page)) => Response::value(200, page),
                    Some(Err(detail)) => Response::error(503, "audit_unavailable", &detail),
                    None => Response::new(404, NOT_FOUND_BODY),
                }
            })
        }
        ["v1", "spirits", id, "sandbox"] => {
            let id = match validate_id(id) {
                Ok(id) => id,
                Err(response) => return response,
            };
            get_only(method, || match routes.source.sandbox_report(id) {
                Some(report) => match serde_json::to_vec(&report) {
                    Ok(body) => Response::new(200, body),
                    Err(_) => Response::new(500, INTERNAL_BODY),
                },
                None => Response::new(404, NOT_FOUND_BODY),
            })
        }
        ["v1", "spirits", id] => {
            let id = match validate_id(id) {
                Ok(id) => id,
                Err(response) => return response,
            };
            get_only(method, || match routes.commands {
                Some(port) => match port.spirit_status(id) {
                    Some(row) => Response::value(
                        200,
                        serde_json::json!({
                            "spirit_id": row.spirit_id,
                            "pid": row.pid,
                            "boot_nonce": row.boot_nonce,
                            "lifecycle_state": row.lifecycle_state,
                            "posture": row.posture,
                            "posture_ceiling": row.posture_ceiling,
                        }),
                    ),
                    None => Response::new(404, NOT_FOUND_BODY),
                },
                None => Response::new(404, NOT_FOUND_BODY),
            })
        }
        ["v1", "spirits", id, verb] => {
            let id = match validate_id(id) {
                Ok(id) => id,
                Err(response) => return response,
            };
            if let Err(response) = post_guard(method, request) {
                return response;
            }
            spirit_command(routes, id, verb, request)
        }
        ["v1", "halts", halt_id, "resolve"] => {
            let halt_id = match validate_id(halt_id) {
                Ok(halt_id) => halt_id,
                Err(response) => return response,
            };
            if let Err(response) = post_guard(method, request) {
                return response;
            }
            let body = match body_json(request) {
                Ok(body) => body,
                Err(response) => return response,
            };
            let spirit_id = match required_str(&body, "spirit_id") {
                Ok(value) => match validate_id(&value) {
                    Ok(_) => value,
                    Err(response) => return response,
                },
                Err(response) => return response,
            };
            let resolution = match required_str(&body, "resolution") {
                Ok(value) => value,
                Err(response) => return response,
            };
            let rationale = match optional_str(&body, "rationale") {
                Ok(value) => value,
                Err(response) => return response,
            };
            submit(
                routes,
                OperatorCommand::ResolveHalt {
                    spirit_id,
                    halt_id: halt_id.to_owned(),
                    resolution,
                    rationale,
                },
            )
        }
        ["v1", "orchestrator", id] => {
            let id = match validate_id(id) {
                Ok(id) => id,
                Err(response) => return response,
            };
            match method {
                "GET" => match routes
                    .commands
                    .and_then(|port| port.orchestrator_status(id))
                {
                    Some(row) => Response::value(
                        200,
                        serde_json::json!({
                            "spirit_id": row.spirit_id,
                            "pending": row.pending,
                            "capacity": row.capacity,
                        }),
                    ),
                    None => Response::new(404, NOT_FOUND_BODY),
                },
                "POST" => {
                    let body = match body_json(request) {
                        Ok(body) => body,
                        Err(response) => return response,
                    };
                    match required_str(&body, "text") {
                        Ok(text) => submit(
                            routes,
                            OperatorCommand::OrchestratorEnqueue {
                                spirit_id: id.to_owned(),
                                text,
                            },
                        ),
                        Err(response) => response,
                    }
                }
                _ => method_not_allowed(),
            }
        }
        // Story 19-2 (D-19-2-05 A) — POST-only, empty body; id validated
        // before the method guard like every id route.
        ["v1", "orchestrator", id, "recall"] => {
            let spirit_id = match validate_id(id) {
                Ok(id) => id.to_owned(),
                Err(response) => return response,
            };
            if let Err(response) = post_guard(method, request) {
                return response;
            }
            submit(routes, OperatorCommand::OrchestratorRecall { spirit_id })
        }
        ["v1", "tokens", token_id, "revoke"] => {
            let token_id = match validate_id(token_id) {
                Ok(token_id) => token_id.to_owned(),
                Err(response) => return response,
            };
            if let Err(response) = post_guard(method, request) {
                return response;
            }
            submit(routes, OperatorCommand::RevokeToken { token_id })
        }
        ["v1", "revocations"] => match method {
            "GET" => match routes.commands {
                Some(port) => {
                    let rows: Vec<serde_json::Value> = port
                        .applied_revocations()
                        .into_iter()
                        .map(|row| {
                            serde_json::json!({
                                "crl_id": row.crl_id,
                                "matched_count": row.matched_count,
                                "revoked_count": row.revoked_count,
                            })
                        })
                        .collect();
                    Response::value(200, serde_json::json!({ "applied": rows }))
                }
                None => Response::new(404, NOT_FOUND_BODY),
            },
            // The CRL's own bytes, opaque here: only the daemon holds the trust
            // anchor that can verify them.
            "POST" => match request.body() {
                Ok(crl) => submit(
                    routes,
                    OperatorCommand::ImportRevocations { crl: crl.to_vec() },
                ),
                Err(response) => response,
            },
            _ => method_not_allowed(),
        },
        ["v1", "skills", "decide"] if method == "POST" => {
            if let Err(response) = post_guard(method, request) {
                return response;
            }
            let body = match body_json(request) {
                Ok(body) => body,
                Err(response) => return response,
            };
            let entry = match required_str(&body, "entry") {
                Ok(entry) => match validate_id(&entry) {
                    Ok(_) => entry,
                    Err(response) => return response,
                },
                Err(response) => return response,
            };
            let actor = match required_str(&body, "actor") {
                Ok(actor) => actor,
                Err(response) => return response,
            };
            match body.get("approve").and_then(serde_json::Value::as_bool) {
                Some(approve) => submit(
                    routes,
                    OperatorCommand::SkillDecision {
                        entry,
                        approve,
                        actor,
                    },
                ),
                None => Response::error(400, "bad_request", "field `approve` must be boolean"),
            }
        }
        ["v1", "skills"] | ["v1", "skills", _] => get_only(method, || {
            let entry = segments.get(2).copied();
            if let Some(entry) = entry {
                if let Err(response) = validate_id(entry) {
                    return response;
                }
            }
            // A bounded optional JSON GET body preserves CLI --root overrides.
            let roots = if request.header("content-length").is_some_and(|n| n != "0") {
                match body_json(request).and_then(|body| optional_string_array(&body, "roots")) {
                    Ok(roots) => roots,
                    Err(response) => return response,
                }
            } else {
                Vec::new()
            };
            match routes.commands {
                Some(port) => port.skills_status(entry, &roots).into_response(),
                None => Response::new(404, NOT_FOUND_BODY),
            }
        }),
        ["v1", "memory", "forget"] => {
            if let Err(response) = post_guard(method, request) {
                return response;
            }
            let body = match body_json(request) {
                Ok(body) => body,
                Err(response) => return response,
            };
            match required_str(&body, "principal") {
                Ok(principal) => {
                    let reason = match optional_str(&body, "reason") {
                        Ok(value) => value,
                        Err(response) => return response,
                    };
                    submit(routes, OperatorCommand::ForgetMemory { principal, reason })
                }
                Err(response) => response,
            }
        }
        // ⚠ The principal travels in the BODY, not as a path segment, and the
        // route is symmetric with `/v1/memory/forget` for that reason.
        // Measured: every legal-hold principal in the tree is EMAIL-shaped
        // (`held-uninstall@example.org`, `held@example.org`), and `@` is
        // outside the `[A-Za-z0-9._-]` class every path segment is validated
        // against. Keeping `{principal}` in the path would have meant either
        // widening that class for one route or percent-decoding in the door —
        // and a door that decodes its own paths is a door with a second,
        // weaker parser. Both principal-scoped verbs now look the same.
        ["v1", "legal-holds", "release"] => {
            if let Err(response) = post_guard(method, request) {
                return response;
            }
            let body = match body_json(request) {
                Ok(body) => body,
                Err(response) => return response,
            };
            match required_str(&body, "principal") {
                Ok(principal) => submit(routes, OperatorCommand::ReleaseLegalHold { principal }),
                Err(response) => response,
            }
        }
        // Story 36.5 — `GET /v1/audit/status`: a read, so no operation id and no completion row.
        ["v1", "audit", "status"] => get_only(method, || {
            match routes.commands.and_then(|port| port.audit_status()) {
                Some(Ok(body)) => Response::value(200, body),
                Some(Err(why)) => Response::error(503, "audit_status_unavailable", &why),
                None => Response::new(404, NOT_FOUND_BODY),
            }
        }),
        // Story 22-6 — `POST /v1/audit/rotate`, no body.
        ["v1", "audit", "rotate"] => {
            if let Err(response) = post_guard(method, request) {
                return response;
            }
            submit(routes, OperatorCommand::AuditRotate)
        }
        // Story 36.3 — `POST /v1/audit/export-evidence` with `{"out": "<absolute path>",
        // "audit_bundle": "<absolute path>"|null, "since": "<absolute path>"|null}`.
        ["v1", "audit", "export-evidence"] => {
            if let Err(response) = post_guard(method, request) {
                return response;
            }
            let body = match body_json(request) {
                Ok(body) => body,
                Err(response) => return response,
            };
            let out = match required_str(&body, "out") {
                Ok(out) => out,
                Err(response) => return response,
            };
            let audit_bundle = match optional_str(&body, "audit_bundle") {
                Ok(path) => path,
                Err(response) => return response,
            };
            let since = match optional_str(&body, "since") {
                Ok(path) => path,
                Err(response) => return response,
            };
            submit(
                routes,
                OperatorCommand::AuditExportEvidence {
                    out,
                    audit_bundle,
                    since,
                },
            )
        }
        // Story 37.8 — `POST /v1/audit/inclusion-proof` with `{"insertion_id": <n>}` or `{"frame_id": "<hex32>"}`.
        ["v1", "audit", "inclusion-proof"] => {
            if let Err(response) = post_guard(method, request) {
                return response;
            }
            let body = match body_json(request) {
                Ok(body) => body,
                Err(response) => return response,
            };
            let frame_id = match optional_str(&body, "frame_id") {
                Ok(frame_id) => frame_id,
                Err(response) => return response,
            };
            let insertion_id = match body.get("insertion_id") {
                None | Some(serde_json::Value::Null) => None,
                Some(value) => match value.as_i64() {
                    Some(id) => Some(id),
                    None => {
                        return Response::error(
                            400,
                            "bad_request",
                            "field `insertion_id` must be a whole number",
                        )
                    }
                },
            };
            if frame_id.is_some() == insertion_id.is_some() {
                return Response::error(
                    400,
                    "bad_request",
                    "give `frame_id` or `insertion_id`, not both",
                );
            }
            submit(
                routes,
                OperatorCommand::AuditInclusionProof {
                    frame_id,
                    insertion_id,
                },
            )
        }
        ["v1", "governance", "schemas"] => {
            if let Err(response) = post_guard(method, request) {
                return response;
            }
            match body_json(request) {
                Ok(schema) => submit(routes, OperatorCommand::AdmitGovernanceSchema { schema }),
                Err(response) => response,
            }
        }
        _ => Response::new(404, NOT_FOUND_BODY),
    }
}

fn spirit_command<S: SandboxReportSource>(
    routes: &Routes<'_, S>,
    spirit_id: &str,
    verb: &str,
    request: &mut Incoming<'_>,
) -> Response {
    let spirit_id = spirit_id.to_owned();
    let command = match verb {
        "start" => OperatorCommand::Start { spirit_id },
        "pause" => OperatorCommand::Pause { spirit_id },
        "resume" => OperatorCommand::Resume { spirit_id },
        "unload" => OperatorCommand::Unload { spirit_id },
        "uninstall" => OperatorCommand::Uninstall { spirit_id },
        "quarantine-release" => OperatorCommand::QuarantineRelease { spirit_id },
        "posture" => {
            let body = match body_json(request) {
                Ok(body) => body,
                Err(response) => return response,
            };
            match required_str(&body, "posture") {
                Ok(posture) => OperatorCommand::Posture { spirit_id, posture },
                Err(response) => return response,
            }
        }
        // Story 19-2 (D-19-2-07 A) — `{"pick": <1-based>, "work_mode": "<non-blank>"}`.
        "pick" => {
            let body = match body_json(request) {
                Ok(body) => body,
                Err(response) => return response,
            };
            let pick = match body.get("pick").and_then(serde_json::Value::as_u64) {
                Some(pick) if pick >= 1 => usize::try_from(pick).unwrap_or(usize::MAX),
                _ => {
                    return Response::error(
                        400,
                        "bad_request",
                        "field `pick` must be a positive integer",
                    )
                }
            };
            match required_str(&body, "work_mode") {
                Ok(work_mode) => OperatorCommand::OptionPick {
                    spirit_id,
                    pick,
                    work_mode,
                },
                Err(response) => return response,
            }
        }
        "upgrade" => {
            let body = match body_json(request) {
                Ok(body) => body,
                Err(response) => return response,
            };
            let target_manifest = match required_str(&body, "target_manifest") {
                Ok(value) => value,
                Err(response) => return response,
            };
            let policy_value = match optional_str(&body, "policy") {
                Ok(value) => value,
                Err(response) => return response,
            };
            let policy = match policy_value.as_deref() {
                None | Some("hot-swap") => UpgradePolicyRequest::HotSwap,
                Some("cold-swap") => UpgradePolicyRequest::ColdSwap,
                Some("migrator") => UpgradePolicyRequest::Migrator,
                // Fixed text: the rejected value is caller-supplied and may be a credential.
                Some(_) => return Response::error(400, "bad_request", "unknown upgrade policy"),
            };
            let attestation = match optional_str(&body, "attestation") {
                Ok(value) => value,
                Err(response) => return response,
            };
            let vetter_keyring = match optional_str(&body, "vetter_keyring") {
                Ok(value) => value,
                Err(response) => return response,
            };
            let from_version = match optional_str(&body, "from_version") {
                Ok(value) => value,
                Err(response) => return response,
            };
            let candidates = match optional_string_array(&body, "candidates") {
                Ok(value) => value,
                Err(response) => return response,
            };
            let create_plan = match optional_bool(&body, "create_plan") {
                Ok(value) => value.unwrap_or(false),
                Err(response) => return response,
            };
            OperatorCommand::Upgrade {
                spirit_id,
                target_manifest,
                policy,
                attestation,
                vetter_keyring,
                from_version,
                candidates,
                create_plan,
            }
        }
        // Story 22-4 (D-22-4-05 A) — `{"text": <string>, "idempotency_key"?: <id>}`. A blank
        // `text` is the handler's typed `invalid_task`, not a malformed body.
        "ask" => {
            let body = match body_json(request) {
                Ok(body) => body,
                Err(response) => return response,
            };
            let Some(text) = body.get("text").and_then(serde_json::Value::as_str) else {
                return Response::error(400, "bad_request", "field `text` must be a string");
            };
            let idempotency_key = match optional_str(&body, "idempotency_key") {
                Ok(Some(key)) => match validate_id(&key) {
                    Ok(_) => Some(key),
                    Err(response) => return response,
                },
                Ok(None) => None,
                Err(response) => return response,
            };
            // Story 23-2: an assertion that is SUPPLIED (anything but absent or `null`) and is
            // not one admissible compact JWT (alphabet, empty, oversize, not a string) is the
            // same typed refusal as one that fails verification, `sso_assertion_invalid`, and
            // never `bad_request`: the client cannot tell the two apart, and neither echoes it.
            let assertion = match body.get("assertion") {
                None | Some(serde_json::Value::Null) => None,
                Some(serde_json::Value::String(raw)) => match Assertion::parse(raw) {
                    Some(assertion) => Some(assertion),
                    None => return malformed_assertion(),
                },
                Some(_) => return malformed_assertion(),
            };
            // One input, no second identity: a body assertion must be byte-for-byte the one
            // the request authenticated with (header), else refused before anything queues.
            if assertion.is_some() && assertion != request.assertion {
                return Response::code_only(400, "operator_assertion_mismatch");
            }
            // The CARRIED assertion is the authenticated header's, never the body copy: a
            // header-only ask mints under the verified identity, not the daemon's ambient one.
            OperatorCommand::Ask {
                spirit_id,
                text: text.to_owned(),
                idempotency_key,
                assertion: request.assertion.clone(),
            }
        }
        "hot-swap-precheck" => {
            let body = match body_json(request) {
                Ok(body) => body,
                Err(response) => return response,
            };
            let target_manifest = match optional_str(&body, "target_manifest") {
                Ok(value) => value,
                Err(response) => return response,
            };
            OperatorCommand::HotSwapPrecheck {
                spirit_id,
                target_manifest,
            }
        }
        _ => return Response::new(404, NOT_FOUND_BODY),
    };
    submit(routes, command)
}

/// Submit a command as the request's authenticated principal and wait for it inside the
/// route budget.
fn submit<S: SandboxReportSource>(routes: &Routes<'_, S>, command: OperatorCommand) -> Response {
    let (Some(port), Some(principal)) = (routes.commands, routes.principal) else {
        return Response::new(404, NOT_FOUND_BODY);
    };
    // The decision is on the PARSED command, never on the spelling of the path that produced it:
    // a verb that reads and writes files of THIS machine on the caller's word is a loopback verb,
    // and the remote face reaches the same router. It is refused after the assertion verified and
    // before the port sees it (no admission, no handler).
    if routes.remote && command.local_only() {
        return Response::code_only(403, "operator_route_local_only");
    }
    match submit_and_wait(port, principal, command) {
        SubmitOutcome::Completed(outcome) => outcome.into_response(),
        SubmitOutcome::Refused(refusal) => refusal.into_response(),
        SubmitOutcome::Internal => Response::new(500, INTERNAL_BODY),
        SubmitOutcome::SpiritBusy => Response::new(503, SPIRIT_BUSY_BODY),
        SubmitOutcome::HandlerStillRunning { operation_id } => Response::value(
            503,
            serde_json::json!({
                "error": "handler_still_running",
                "operation_id": operation_id,
            }),
        ),
    }
}

/// Story 16-2 / §15 R4 — what ONE submit-and-withdraw did, as a typed value.
///
/// The HTTP server maps this to its existing responses (byte-for-byte), and
/// the shell's [`ShellHost`](maos_bin::shell_host::ShellHost) maps it to REPL
/// lines. Neither re-implements the withdraw CAS — this function is the one
/// copy.
#[derive(Debug, Clone, PartialEq)]
pub enum SubmitOutcome {
    /// The handler ran and delivered an outcome.
    Completed(OperatorOutcome),
    /// Admission refused the command (403/503/400/500/409): nothing was submitted.
    Refused(AdmissionRefusal),
    /// The completion channel closed without delivering — the handler died.
    Internal,
    /// The budget expired and the withdraw CAS WON: the command never ran.
    SpiritBusy,
    /// The budget expired and the withdraw CAS LOST: the port had already
    /// committed to running, so the task finishes and writes its row — the
    /// id is findable.
    HandlerStillRunning { operation_id: String },
}

/// Story 16-2 / §15 R4 — THE one submit-and-withdraw implementation.
///
/// `port.admit` (authorize + durable decision), `port.submit`, wait on the completion channel
/// for the command's route budget, and on timeout perform the `Queued → Withdrawn` CAS that
/// decides `SpiritBusy` vs `HandlerStillRunning`. The server's route handler and the shell's
/// in-process resolution both call THIS, with the principal each authenticated; before this
/// extraction each would have had to copy the CAS, and a copied CAS is how "withdrew" and
/// "still running" start meaning different things on different surfaces.
pub fn submit_and_wait(
    port: &dyn OperatorCommandPort,
    principal: &OperatorPrincipal,
    command: OperatorCommand,
) -> SubmitOutcome {
    let budget = command.route_budget();
    submit_and_wait_with_deadline(port, principal, command, budget)
}

/// The same protocol with a caller-chosen deadline — the seam the
/// `crates/maos-control/tests/` vectors use to drive the timeout arms in
/// milliseconds instead of the 10 s route budget.
pub fn submit_and_wait_with_deadline(
    port: &dyn OperatorCommandPort,
    principal: &OperatorPrincipal,
    command: OperatorCommand,
    budget: Duration,
) -> SubmitOutcome {
    let admitted = match port.admit(principal, &command) {
        CommandAdmission::Admitted(admitted) => admitted,
        CommandAdmission::Replayed(outcome) => return SubmitOutcome::Completed(outcome),
        CommandAdmission::Refused(refusal) => return SubmitOutcome::Refused(refusal),
    };
    let submission = port.submit(admitted, command, budget);
    let outcome = match submission.completion.recv_timeout(budget) {
        Ok(outcome) => SubmitOutcome::Completed(outcome),
        Err(mpsc::RecvTimeoutError::Disconnected) => SubmitOutcome::Internal,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            // ⚠ The shared word decides, never the clock. If this CAS wins the
            // command was still QUEUED and is now WITHDRAWN: it never ran, so
            // there is nothing to look up and no id is handed out. If it loses,
            // the port already CASed to STARTED and the task runs to
            // completion and writes its row — so the id IS findable.
            if submission
                .state
                .compare_exchange(
                    COMMAND_QUEUED,
                    COMMAND_WITHDRAWN,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_ok()
            {
                SubmitOutcome::SpiritBusy
            } else {
                SubmitOutcome::HandlerStillRunning {
                    operation_id: submission.operation_id.clone(),
                }
            }
        }
    };
    port.finished(&submission.operation_id, &outcome);
    outcome
}

/// Story 16-1 / D-16-1-G — a read route answers 405 to every other method,
/// with a byte-equal fixed body, AFTER authentication.
///
/// The three HEAD `POST → 404` assertions (rotation windows, peer versions,
/// self-identity) become guards here rather than being narrowed: ADR-062 `:63`
/// preserves self-identity as a read, and "this host's signed and serving
/// certificate identity" is exactly the second trust path a mutating verb
/// would invent.
fn get_only(method: &str, handler: impl FnOnce() -> Response) -> Response {
    if method == "GET" {
        handler()
    } else {
        method_not_allowed()
    }
}

/// A POST-only route: refuse the wrong method FIRST (405), then enforce the
/// body bound (411 without `Content-Length`, 413 over 64 KiB) for EVERY POST.
///
/// The bound applies even to verbs that take no parameters — `pause` reads
/// nothing from its body, but a POST with no declared length is still an
/// unbounded stream into this process, and ADR-062 `:57-58` bounds the body,
/// not the parse.
///
/// The order matters the other way too: a 411 must never overtake a 405, or
/// `POST /v1/cohort/self-identity` would answer "declare a length" about a
/// route that accepts no writes at all.
fn post_guard(method: &str, request: &mut Incoming<'_>) -> Result<(), Response> {
    if method != "POST" {
        return Err(method_not_allowed());
    }
    request.body().map(|_| ())
}

fn method_not_allowed() -> Response {
    Response::new(405, METHOD_NOT_ALLOWED_BODY)
}

/// Server-side id validation. The client validated too, but a door that trusts
/// its client for path segments is a door with no validation: `maosctl` is not
/// the only thing that can reach a loopback port with a bearer token.
fn validate_id<'a>(id: &'a str) -> Result<&'a str, Response> {
    if id.is_empty() || id.len() > 128 {
        return Err(Response::error(
            400,
            "bad_request",
            "identifier must be 1..=128 characters",
        ));
    }
    if !id
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(Response::error(
            400,
            "bad_request",
            "identifier must match [A-Za-z0-9._-]",
        ));
    }
    Ok(id)
}

/// The `task_id` segment of `GET /v1/a2a/send/<peer>/<task_id>`: an id the PEER minted, so
/// it follows the inbound A2A id grammar (which also allows `:` and `~`), bounded like
/// [`validate_id`]. Every other id on the door keeps the stricter rule.
fn validate_peer_task_id<'a>(id: &'a str) -> Result<&'a str, Response> {
    if id.is_empty() || id.len() > 128 {
        return Err(Response::error(
            400,
            "bad_request",
            "identifier must be 1..=128 characters",
        ));
    }
    if !id.bytes().all(|byte| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b':' | b'~')
    }) {
        return Err(Response::error(
            400,
            "bad_request",
            "identifier must match [A-Za-z0-9._~:-]",
        ));
    }
    Ok(id)
}

/// An empty body is `{}` — `POST /v1/spirits/x/pause` takes no parameters, and
/// requiring `{}` on the wire would be ceremony.
fn body_json(request: &mut Incoming<'_>) -> Result<serde_json::Value, Response> {
    let body = request.body()?;
    if body.is_empty() {
        return Ok(serde_json::json!({}));
    }
    // Fixed text: a serde_json error quotes the offending value and field names back.
    serde_json::from_slice(body)
        .map_err(|_| Response::error(400, "bad_request", "the request body is not valid JSON"))
}

fn required_str(body: &serde_json::Value, key: &str) -> Result<String, Response> {
    match body.get(key).and_then(serde_json::Value::as_str) {
        Some(value) if !value.trim().is_empty() => Ok(value.to_owned()),
        _ => Err(Response::error(
            400,
            "bad_request",
            &format!("field `{key}` must be a non-empty string"),
        )),
    }
}

/// The typed 400 for a supplied `assertion` that is not one admissible compact JWT. The text is
/// fixed: it never carries the value or which rule it broke.
fn malformed_assertion() -> Response {
    Response::error(
        400,
        "sso_assertion_invalid",
        "the carried assertion is not one compact JWT (A-Z a-z 0-9 . _ -, at most 16384 bytes); nothing was queued",
    )
}

fn optional_str(body: &serde_json::Value, key: &str) -> Result<Option<String>, Response> {
    match body.get(key) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(value)) if !value.trim().is_empty() => {
            Ok(Some(value.to_owned()))
        }
        _ => Err(Response::error(
            400,
            "bad_request",
            &format!("field `{key}` must be a non-empty string or null"),
        )),
    }
}

fn optional_bool(body: &serde_json::Value, key: &str) -> Result<Option<bool>, Response> {
    match body.get(key) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::Bool(value)) => Ok(Some(*value)),
        _ => Err(Response::error(
            400,
            "bad_request",
            &format!("field `{key}` must be a boolean or null"),
        )),
    }
}

fn optional_string_array(body: &serde_json::Value, key: &str) -> Result<Vec<String>, Response> {
    match body.get(key) {
        None | Some(serde_json::Value::Null) => Ok(Vec::new()),
        Some(serde_json::Value::Array(values)) => values
            .iter()
            .map(|value| {
                value.as_str().map(str::to_owned).ok_or_else(|| {
                    Response::error(
                        400,
                        "bad_request",
                        &format!("field `{key}` must contain only strings"),
                    )
                })
            })
            .collect(),
        _ => Err(Response::error(
            400,
            "bad_request",
            &format!("field `{key}` must be an array or null"),
        )),
    }
}

fn rotation_windows<S: SandboxReportSource>(routes: &Routes<'_, S>) -> Response {
    let Some(status) = routes
        .rotation
        .and_then(|source| source.open_rotation_windows())
    else {
        return Response::new(404, NOT_FOUND_BODY);
    };
    let windows = match status {
        RotationWindowStatus::Healthy(windows) => windows,
        RotationWindowStatus::Unhealthy { detail } => {
            return Response::value(
                503,
                serde_json::json!({
                    "error": "rotation_status_unhealthy",
                    "detail": detail,
                }),
            );
        }
    };
    let rows: Vec<serde_json::Value> = windows
        .into_iter()
        .map(|row| {
            serde_json::json!({
                "peer": row.peer,
                "retiring": row.retiring,
                "next": row.next,
                "declared": row.declared,
                "state": row.state,
                "manifest_version": row.manifest_version,
                "opened_at_secs": row.opened_at_secs,
            })
        })
        .collect();
    Response::value(200, serde_json::json!({ "open_windows": rows }))
}

fn peer_versions<S: SandboxReportSource>(routes: &Routes<'_, S>) -> Response {
    // Story 14-2b / AC3 — the SAME auth gate every other route uses,
    // deliberately: a second authentication path for the same operator surface
    // is a second thing to get wrong.
    let Some(status) = routes
        .convergence
        .and_then(|source| source.peer_manifest_versions())
    else {
        return Response::new(404, NOT_FOUND_BODY);
    };
    let observations = match status {
        PeerVersionStatus::Healthy(rows) => rows,
        PeerVersionStatus::Unhealthy { detail } => {
            return Response::value(
                503,
                serde_json::json!({
                    "error": "peer_versions_unhealthy",
                    "detail": detail,
                }),
            );
        }
    };
    let rows: Vec<serde_json::Value> = observations
        .into_iter()
        .map(|row| {
            serde_json::json!({
                "peer": row.peer,
                "declared_version": row.declared_version,
                "declared_hash": row.declared_hash,
                "observed_at_secs": row.observed_at_secs,
                "valid": row.valid,
                "state": row.state,
            })
        })
        .collect();
    // ⚠ The key is `peer_versions`, NOT `converged`: an empty array means NO
    // peer has declared a version to this host, and naming the array after
    // agreement would make that read as agreement.
    Response::value(200, serde_json::json!({ "peer_versions": rows }))
}

fn self_identity<S: SandboxReportSource>(routes: &Routes<'_, S>) -> Response {
    let Some(status) = routes
        .self_identity
        .and_then(|source| source.self_identity())
    else {
        return Response::new(404, NOT_FOUND_BODY);
    };
    let identity = match status {
        SelfIdentityStatus::Healthy(identity) => identity,
        SelfIdentityStatus::Unhealthy { detail } => {
            return Response::value(
                503,
                serde_json::json!({
                    "error": "self_identity_unhealthy",
                    "detail": detail,
                }),
            );
        }
    };
    Response::value(
        200,
        serde_json::json!({
            "self_identity": {
                "declared": identity.declared,
                "serving": identity.serving,
                "verdict": identity.verdict,
                "peers_observed": identity.peers_observed,
                "peers_total": identity.peers_total,
                "last_pull_errors": identity.last_pull_errors,
                "admission_phase": identity.admission_phase,
                "artifact_receipt_source": "local_authenticated_artifact_apply_or_confirm",
                "artifact_receipt_clock_secs": identity.artifact_receipt_clock_secs,
            }
        }),
    )
}

/// Story 24.6 — `GET /v1/budgets`: `{"pending":[…]}` of budget halts the principal may override;
/// a halt is its own id namespace and its only verb is the override link.
fn pending_budget_halts<S: SandboxReportSource>(routes: &Routes<'_, S>) -> Response {
    let Some(listing) = routes
        .commands
        .zip(routes.principal)
        .and_then(|(port, principal)| port.pending_budget_halts(principal))
    else {
        return Response::new(404, NOT_FOUND_BODY);
    };
    let Ok(rows) = listing else {
        return Response::error(
            503,
            "budgets_unavailable",
            "the budget ledger cannot be read",
        );
    };
    let rows: Vec<serde_json::Value> = rows
        .into_iter()
        .map(|row| {
            serde_json::json!({
                "halt_id": row.halt_id,
                "target": format!("budget:{}", row.spirit_id),
                "spirit_id": row.spirit_id,
                "window": row.window,
                "state": "pending",
                "limit_micro_usd": row.limit_micro_usd,
                "spend_micro_usd": row.spend_micro_usd,
                "version": row.version,
                "deny_published": row.deny_published,
                "links": { "override": format!("/v1/budgets/{}/override", row.spirit_id) },
            })
        })
        .collect();
    Response::value(200, serde_json::json!({ "pending": rows }))
}

/// Story 24.6 — `POST /v1/budgets/<spirit>/override` with exactly
/// `{"halt_id","new_limit_micro_usd","expected_version","intent"}`: an actor, a repeated key or
/// any other field is refused before admission.
fn budget_override<S: SandboxReportSource>(
    routes: &Routes<'_, S>,
    spirit_id: &str,
    raw: &[u8],
) -> Response {
    let Ok(body) = serde_json::from_slice::<serde_json::Value>(raw) else {
        return Response::error(400, "bad_request", "the request body is not valid JSON");
    };
    let Some(fields) = body.as_object() else {
        return Response::error(400, "bad_request", "body must be a JSON object");
    };
    if fields.len() != 4
        || fields.keys().any(|key| {
            !matches!(
                key.as_str(),
                "halt_id" | "new_limit_micro_usd" | "expected_version" | "intent"
            )
        })
        || has_repeated_keys_n(raw, 4)
    {
        return Response::error(400, "bad_request", "unknown, missing or repeated field");
    }
    let halt_id = fields.get("halt_id").and_then(serde_json::Value::as_str);
    let issued = halt_id.is_some_and(|id| {
        id.strip_prefix(maos_domain::budget::BUDGET_HALT_PREFIX)
            .is_some_and(|hex| {
                hex.len() == 32 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            })
    });
    let limit = fields
        .get("new_limit_micro_usd")
        .and_then(serde_json::Value::as_u64);
    let version = fields
        .get("expected_version")
        .and_then(serde_json::Value::as_u64);
    let intent = fields.get("intent").and_then(serde_json::Value::as_str);
    let (Some(halt_id), true, Some(limit), Some(version), Some(intent)) =
        (halt_id, issued, limit, version, intent)
    else {
        return Response::error(
            400,
            "bad_request",
            "a field is missing, mistyped or not an issued id",
        );
    };
    if intent.trim().is_empty()
        || intent.len() > maos_domain::approval_hold::MAX_DECISION_INTENT_BYTES
        || intent.chars().any(char::is_control)
    {
        return Response::error(
            400,
            "bad_request",
            "field `intent` is empty, oversize or not printable",
        );
    }
    submit(
        routes,
        OperatorCommand::BudgetOverride {
            spirit_id: spirit_id.to_owned(),
            halt_id: halt_id.to_owned(),
            new_limit_micro_usd: limit,
            expected_version: version,
            intent: intent.to_owned(),
        },
    )
}

/// One live pending approval and what the asking principal may do to it (Story 24.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingApprovalRow {
    pub approval: maos_domain::approval_hold::PendingApproval,
    pub can_approve: bool,
    pub can_deny: bool,
}

/// Story 24.3 — `GET /v1/approvals`: `{"pending":[…]}`; an empty array means "none pending", a
/// 503 means "cannot tell", no hold installed is a 404. A link appears only when this principal
/// is authorized for that verb.
fn pending_approvals<S: SandboxReportSource>(routes: &Routes<'_, S>) -> Response {
    let Some(listing) = routes
        .commands
        .zip(routes.principal)
        .and_then(|(port, principal)| port.pending_approvals(principal))
    else {
        return Response::new(404, NOT_FOUND_BODY);
    };
    let rows = match listing {
        Ok(rows) => rows,
        Err(_) => {
            return Response::error(
                503,
                "approvals_unavailable",
                "the approval store cannot be read",
            )
        }
    };
    let rows: Vec<serde_json::Value> = rows
        .into_iter()
        .map(|row| {
            let id = &row.approval.id;
            let mut links = serde_json::Map::new();
            if row.can_approve {
                links.insert(
                    "approve".into(),
                    format!("/v1/approvals/{id}/approve").into(),
                );
            }
            if row.can_deny {
                links.insert("deny".into(), format!("/v1/approvals/{id}/deny").into());
            }
            let mut listed = serde_json::json!({
                "id": id,
                "target": row.approval.target,
                "capability": row.approval.capability,
                "approval_class": row.approval.approval_class,
                "expires_at": row.approval.expires_at_secs,
                "links": links,
            });
            if let Some(display) = &row.approval.display {
                listed["display"] = display.as_str().into();
            }
            listed
        })
        .collect();
    Response::value(200, serde_json::json!({ "pending": rows }))
}

/// Whether the flat JSON object `raw` (already parsed to exactly one key) wrote that key more
/// than once: a top-level comma outside every string.
fn has_repeated_keys(raw: &[u8]) -> bool {
    has_repeated_keys_n(raw, 1)
}

/// [`has_repeated_keys`] for an object parsed to exactly `keys` keys: more top-level commas than
/// `keys - 1` means a key was written twice.
fn has_repeated_keys_n(raw: &[u8], keys: usize) -> bool {
    let (mut in_string, mut escaped, mut depth, mut commas) = (false, false, 0usize, 0usize);
    for &byte in raw {
        match (in_string, escaped, byte) {
            (true, true, _) => escaped = false,
            (true, false, b'\\') => escaped = true,
            (true, false, b'"') => in_string = false,
            (true, false, _) => {}
            (false, _, b'"') => in_string = true,
            (false, _, b'{' | b'[') => depth += 1,
            (false, _, b'}' | b']') => depth = depth.saturating_sub(1),
            (false, _, b',') if depth == 1 => commas += 1,
            (false, _, _) => {}
        }
    }
    commas >= keys
}

/// Story 24.3 — `POST /v1/approvals/<id>/approve|deny` with exactly `{"intent":"<why>"}`. Any
/// other field (an `actor` above all) is refused before admission; the intent is bounded and
/// printable, and is never echoed back.
fn approval_decision<S: SandboxReportSource>(
    routes: &Routes<'_, S>,
    approval_id: &str,
    approve: bool,
    raw: &[u8],
) -> Response {
    // Fixed text: a serde_json error quotes the offending value back.
    let Ok(body) = serde_json::from_slice::<serde_json::Value>(raw) else {
        return Response::error(400, "bad_request", "the request body is not valid JSON");
    };
    let Some(fields) = body.as_object() else {
        return Response::error(400, "bad_request", "body must be a JSON object");
    };
    // serde_json keeps the last of two equal keys; a decision never accepts one.
    if fields.keys().any(|key| key != "intent") || has_repeated_keys(raw) {
        return Response::error(400, "bad_request", "unknown or repeated field");
    }
    let Some(intent) = fields.get("intent").and_then(serde_json::Value::as_str) else {
        return Response::error(400, "bad_request", "field `intent` must be a string");
    };
    if intent.trim().is_empty()
        || intent.len() > maos_domain::approval_hold::MAX_DECISION_INTENT_BYTES
        || intent.chars().any(char::is_control)
    {
        return Response::error(
            400,
            "bad_request",
            "field `intent` is empty, oversize or not printable",
        );
    }
    submit(
        routes,
        OperatorCommand::ApprovalDecision {
            approval_id: approval_id.to_owned(),
            approve,
            intent: intent.to_owned(),
        },
    )
}

/// Story 19-7 — `GET /v1/a2a/repins`: a JSON ARRAY of pending requests.
/// Nonces are DECIMAL STRINGS (a u64 does not survive a JSON number read as
/// f64); `detected_at`/`expires_at` are unix seconds.
fn pending_repins<S: SandboxReportSource>(routes: &Routes<'_, S>) -> Response {
    let Some(rows) = routes.commands.and_then(|port| port.pending_repins()) else {
        return Response::new(404, NOT_FOUND_BODY);
    };
    let rows: Vec<serde_json::Value> = rows
        .into_iter()
        .map(|row| {
            serde_json::json!({
                "peer": row.peer,
                "pinned_fingerprint": row.pinned_fingerprint,
                "prior_boot_nonce": row.prior_boot_nonce.to_string(),
                "observed_boot_nonce": row.observed_boot_nonce.to_string(),
                "detected_at": row.detected_at_secs,
                "expires_at": row.expires_at_secs,
                "expired": row.expired,
            })
        })
        .collect();
    Response::value(200, serde_json::Value::Array(rows))
}

/// Story 22-5 (AC2d) — the session GET's optional bounded JSON body (the skills precedent).
/// `limit` is 1..=500 (default 50); every field is a non-negative integer.
fn session_query(request: &mut Incoming<'_>) -> Result<SessionQuery, Response> {
    let body = match request.header("content-length") {
        Some(n) if n != "0" => body_json(request)?,
        _ => serde_json::json!({}),
    };
    let field = |key: &str| match body.get(key) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(value) => value.as_u64().map(Some).ok_or_else(|| {
            let detail = format!("`{key}` must be a non-negative integer");
            Response::error(400, "bad_request", &detail)
        }),
    };
    let limit = field("limit")?.unwrap_or(50);
    if !body.is_object() || !(1..=500).contains(&limit) {
        let detail = "body must be an object; `limit` 1..=500";
        return Err(Response::error(400, "bad_request", detail));
    }
    Ok(SessionQuery {
        after_rowid: field("after_rowid")?,
        after_decision: field("after_decision")?.unwrap_or(0),
        limit: limit as usize,
    })
}

fn task_status_response(row: TaskStatusRow) -> Response {
    let mut body = serde_json::json!({
        "task_id": row.task_id,
        "spirit_id": row.spirit_id,
        "origin": row.origin,
        "state": row.state,
        "accepted_ns": row.accepted_ns,
    });
    if let Some(result) = row.result {
        body["result"] = result.into();
    }
    if let Some(halt) = row.halt {
        body["halt"] = serde_json::json!({ "halt_id": halt.halt_id, "state": halt.state });
    }
    if let Some(reason) = row.reason {
        body["reason"] = reason.into();
    }
    if let Some(ended_ns) = row.ended_ns {
        body["ended_ns"] = ended_ns.into();
    }
    if let Some(operation_id) = row.operation_id {
        body["operation_id"] = operation_id.into();
    }
    if let Some(replay_until_ns) = row.replay_until_ns {
        body["replay_until_ns"] = replay_until_ns.into();
    }
    Response::value(200, body)
}

/// Story 21-3 — `GET /v1/a2a/pins`: a JSON ARRAY sorted by peer; `boot_nonce`
/// (and an invalidation's `prior_boot_nonce`) are DECIMAL STRINGS. An empty
/// array means "installed, nothing pinned"; no installed store is a 404.
fn peer_pins<S: SandboxReportSource>(routes: &Routes<'_, S>) -> Response {
    let Some(status) = routes.commands.and_then(|port| port.peer_pins()) else {
        return Response::new(404, NOT_FOUND_BODY);
    };
    let rows = match status {
        PeerPinStatus::Healthy(rows) => rows,
        PeerPinStatus::Unhealthy { detail } => {
            return Response::value(
                503,
                serde_json::json!({"error": "pins_unhealthy", "detail": detail}),
            );
        }
    };
    let rows: Vec<serde_json::Value> = rows
        .into_iter()
        .map(|row| {
            serde_json::json!({
                "peer": row.peer,
                "fingerprint": row.fingerprint,
                "generation": row.generation,
                "boot_nonce": row.boot_nonce.to_string(),
                "invalidated": row.invalidated.map(|invalidation| serde_json::json!({
                    "reason": invalidation.reason,
                    "prior_boot_nonce": invalidation.prior_boot_nonce.map(|nonce| nonce.to_string()),
                })),
            })
        })
        .collect();
    Response::value(200, serde_json::Value::Array(rows))
}

/// Story 19-7 — `POST /v1/a2a/repins/<peer>` with exactly
/// `{"approve":bool,"boot_nonce":"<decimal>","actor":"<who>"}`.
///
/// Unknown fields are refused, so a `fingerprint` can never ride along
/// (D-19-7-04 A). `boot_nonce` is ASCII digits only — `str::parse` alone
/// would accept a leading `+` — and must fit a u64.
fn repin_decision<S: SandboxReportSource>(
    routes: &Routes<'_, S>,
    peer: &str,
    body: &serde_json::Value,
) -> Response {
    let Some(fields) = body.as_object() else {
        return Response::error(400, "bad_request", "body must be a JSON object");
    };
    if fields
        .keys()
        .any(|key| !matches!(key.as_str(), "approve" | "boot_nonce" | "actor"))
    {
        return Response::error(400, "bad_request", "unknown field");
    }
    let Some(approve) = fields.get("approve").and_then(serde_json::Value::as_bool) else {
        return Response::error(400, "bad_request", "field `approve` must be boolean");
    };
    let Some(boot_nonce) = fields
        .get("boot_nonce")
        .and_then(serde_json::Value::as_str)
        .filter(|nonce| !nonce.is_empty() && nonce.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|nonce| nonce.parse::<u64>().ok())
    else {
        return Response::error(
            400,
            "bad_request",
            "field `boot_nonce` must be a decimal u64 string",
        );
    };
    let actor = match required_str(body, "actor") {
        Ok(actor) => actor,
        Err(response) => return response,
    };
    submit(
        routes,
        OperatorCommand::RepinDecision {
            peer: peer.to_owned(),
            boot_nonce,
            approve,
            actor,
        },
    )
}

/// Story 23-5 — `POST /v1/a2a/send` with exactly `{"peer": <id>, "text": <string>}`. Unknown
/// fields are refused: a `url`, `jku`, key or header can never ride along.
fn a2a_send<S: SandboxReportSource>(routes: &Routes<'_, S>, body: &serde_json::Value) -> Response {
    let Some(fields) = body.as_object() else {
        return Response::error(400, "bad_request", "body must be a JSON object");
    };
    if fields
        .keys()
        .any(|key| !matches!(key.as_str(), "peer" | "text"))
    {
        return Response::error(400, "bad_request", "unknown field");
    }
    let peer = match required_str(body, "peer") {
        Ok(peer) => match validate_id(&peer) {
            Ok(_) => peer,
            Err(response) => return response,
        },
        Err(response) => return response,
    };
    let Some(text) = fields.get("text").and_then(serde_json::Value::as_str) else {
        return Response::error(400, "bad_request", "field `text` must be a string");
    };
    submit(
        routes,
        OperatorCommand::A2aSend {
            peer,
            text: text.to_owned(),
        },
    )
}

/// Story 24.5 — `POST /v1/collective/digest-read` with exactly
/// `{"target": <id>, "spirit": <id>}`; unknown fields are refused.
fn collective_digest_read<S: SandboxReportSource>(
    routes: &Routes<'_, S>,
    body: &serde_json::Value,
) -> Response {
    let Some(fields) = body.as_object() else {
        return Response::error(400, "bad_request", "body must be a JSON object");
    };
    if fields
        .keys()
        .any(|key| !matches!(key.as_str(), "target" | "spirit"))
    {
        return Response::error(400, "bad_request", "unknown field");
    }
    let id = |field: &str| -> Result<String, Response> {
        let value = required_str(body, field)?;
        validate_id(&value)?;
        Ok(value)
    };
    let target = match id("target") {
        Ok(target) => target,
        Err(response) => return response,
    };
    let spirit = match id("spirit") {
        Ok(spirit) => spirit,
        Err(response) => return response,
    };
    submit(
        routes,
        OperatorCommand::CollectiveDigestRead { target, spirit },
    )
}

fn respond(
    stream: &mut dyn DoorStream,
    status: u16,
    content_type: &str,
    body: &[u8],
    operator: Option<&str>,
) -> Result<(), std::io::Error> {
    // ⚠ Every status this server can emit has its phrase here. Before Story
    // 16-1 the table held 200/401/404/503 and everything else rendered as
    // "Internal Server Error", so a 405 would have been indistinguishable from
    // a crash on the wire.
    let phrase = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        411 => "Length Required",
        413 => "Payload Too Large",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    };
    let operator_line = operator
        .map(|label| format!("{OPERATOR_HEADER}: {label}\r\n"))
        .unwrap_or_default();
    write!(
        stream,
        "HTTP/1.1 {status} {phrase}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n{operator_line}Connection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)
}

/// Write the response, then drain whatever the client still had in flight and
/// close both directions.
///
/// Not politeness — correctness. Closing a socket that still holds unread
/// bytes in its receive queue makes the kernel send RST instead of FIN, and an
/// RST lets the peer's stack discard data it had not yet handed to the
/// application. Every refusal this server makes WITHOUT reading the body
/// (401, 405, 411, 413, and the pool-exhaustion 503) is therefore exactly the
/// answer most at risk of being lost — the operator would see a closed
/// connection instead of the reason. Measured: the 17th concurrent request
/// intermittently read zero bytes before this drain existed.
fn respond_and_close(
    stream: &mut dyn DoorStream,
    response: &Response,
) -> Result<(), std::io::Error> {
    let written = respond(
        stream,
        response.status,
        "application/json",
        &response.body,
        response.operator.as_deref(),
    );
    let _ = stream.flush();
    let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
    let mut sink = [0_u8; 4096];
    // Bounded: a client that keeps writing after a refusal does not get to
    // hold this thread. Eight chunks is enough to clear a refused body's
    // already-in-flight segments.
    for _ in 0..8 {
        match stream.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(_) => continue,
        }
    }
    stream.close();
    written
}
