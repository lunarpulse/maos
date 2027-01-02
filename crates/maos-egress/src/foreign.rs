//! Story 38.3 — the gated profile of a foreign agent run's proxy. Every request such a proxy could send is first put
//! to an [`OperationGate`], which answers with a one-use [`Permit`] over the whole request; the send consumes the
//! permit against the bytes it is about to write.
// maos-control: foreign_operation_gate
//!
//! A foreign proxy cannot be built without a gate:
//!
//! ```compile_fail
//! let profile = maos_egress::ForeignProfile::new(Vec::new());
//! ```
use std::io;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};

use maos_domain::host_grant::EgressDestination;
use maos_domain::outbound::VettedAddrs;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::proxy::{Credential, StreamEnd};

/// The domain of a permit digest.
const DOMAIN: &[u8] = b"maos.foreign-op.v2";

/// The code of a permit presented a second time.
pub const CODE_PERMIT_REUSED: &str = "foreign_permit_reused";
/// The code of a permit presented for a request other than the one it was issued over.
pub const CODE_PERMIT_MISMATCH: &str = "foreign_permit_mismatch";
/// The code of a request that carries no live credential of the run.
pub const CODE_UNAUTHORIZED: &str = "foreign_unauthorized";
/// The code of a request whose authority no declared scope matches.
pub const CODE_SCOPE_DENIED: &str = "foreign_scope_denied";

/// One request a foreign run wants to send, exactly as the proxy would write it. The gate may judge every part; it
/// must record none of `head` or `body`.
#[derive(Debug, Clone, Copy)]
pub struct Operation<'a> {
    pub method: &'a str,
    /// The vetted destination.
    pub destination: &'a EgressDestination,
    /// `http` or `https`, as the proxy will connect.
    pub scheme: &'static str,
    /// What the destination resolved to; the connection goes nowhere else.
    pub addresses: &'a VettedAddrs,
    /// The request line and forwarded headers the proxy will write: without the Host's own lines (the credential,
    /// the operation id) and without the blank line.
    pub head: &'a [u8],
    /// Whether the destination's own credential will be attached.
    pub credentialed: bool,
    pub body: &'a [u8],
    /// The length of the request path: what a row may say about it.
    pub path_len: usize,
    /// Set once the proxy is stopping: a gate that makes a request wait gives up then. Not part of the permit.
    pub stopping: &'a AtomicBool,
}

impl Operation<'_> {
    /// What an approval is bound to: the destination, method, head and body, without the run or the sequence, so
    /// an approval asked for one request can never release another that differs in any of them.
    #[must_use]
    pub fn content_digest(&self) -> String {
        let mut hash = Sha256::new();
        for part in [
            self.scheme.as_bytes(),
            self.destination.host.as_bytes(),
            &self.destination.port.to_be_bytes(),
            self.method.as_bytes(),
            &Sha256::digest(self.head),
            &Sha256::digest(self.body),
        ] {
            hash.update((part.len() as u64).to_be_bytes());
            hash.update(part);
        }
        hex::encode(hash.finalize())
    }

    fn digest(&self, run_id: &str, seq: u64, operation_id: &[u8; 16]) -> [u8; 32] {
        let mut hash = Sha256::new();
        // Every variable part is preceded by its length, so no two requests share an encoding.
        for part in [
            DOMAIN,
            run_id.as_bytes(),
            &seq.to_be_bytes(),
            operation_id,
            b"net_http",
            self.method.as_bytes(),
            self.scheme.as_bytes(),
            self.destination.host.as_bytes(),
            &self.destination.port.to_be_bytes(),
            &[u8::from(self.credentialed)],
            &Sha256::digest(self.head),
            &Sha256::digest(self.body),
        ] {
            hash.update((part.len() as u64).to_be_bytes());
            hash.update(part);
        }
        hash.finalize().into()
    }
}

/// Permission to send one decided request once. Not clonable: the gate makes it, the send consumes it.
pub struct Permit {
    seq: u64,
    operation_id: [u8; 16],
    digest: [u8; 32],
    addresses: VettedAddrs,
    used: AtomicBool,
}

impl Permit {
    /// The permit over `operation`, which the gate of run `run_id` numbered `seq` and identified `operation_id`.
    #[must_use]
    pub fn issue(
        run_id: &str,
        seq: u64,
        operation_id: [u8; 16],
        operation: &Operation<'_>,
    ) -> Self {
        Self {
            seq,
            operation_id,
            digest: operation.digest(run_id, seq, &operation_id),
            addresses: operation.addresses.clone(),
            used: AtomicBool::new(false),
        }
    }

    #[must_use]
    pub fn seq(&self) -> u64 {
        self.seq
    }

    #[must_use]
    pub fn operation_id(&self) -> &[u8; 16] {
        &self.operation_id
    }

    /// Consume the permit for the send of `operation`, judged on the buffers about to be written.
    ///
    /// # Errors
    /// [`CODE_PERMIT_REUSED`] on a second use, [`CODE_PERMIT_MISMATCH`] when anything differs from what was decided.
    pub fn consume(&self, run_id: &str, operation: &Operation<'_>) -> Result<(), &'static str> {
        if self.used.swap(true, Ordering::AcqRel) {
            return Err(CODE_PERMIT_REUSED);
        }
        if operation.digest(run_id, self.seq, &self.operation_id) != self.digest
            || *operation.addresses != self.addresses
        {
            return Err(CODE_PERMIT_MISMATCH);
        }
        Ok(())
    }
}

/// How an operation id is written, in the witness header and in every row: 8-4-4-4-12. A bare run of 32 hex
/// digits is what the Transparency Log redacts as a token.
#[must_use]
pub fn operation_id_text(id: &[u8; 16]) -> String {
    let hex = hex::encode(id);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// What a run was doing when a request of it arrived. Taken once, when the connection is accepted, and given back with
/// everything the gate is asked about that request: what runs by the time it is judged is not what it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrival {
    /// The turn counter of the run.
    pub turn: u64,
    /// The task and the attempt whose session was running, by their ids.
    pub attempt: Option<([u8; 16], [u8; 16])>,
    /// It came between two tasks: it belongs to none and is never sent.
    pub unowned: bool,
}

/// A refusal of the gate: its closed code and, when the request had already been numbered, its sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateRefusal {
    pub code: &'static str,
    pub seq: Option<u64>,
}

/// Who decides what a foreign run sends. The Host implements it.
pub trait OperationGate: Send + Sync {
    /// The run every permit of this gate is bound to.
    fn run_id(&self) -> &str;

    /// What the run is doing now.
    fn arrival(&self) -> Arrival;

    /// Decide `operation`, which arrived at `arrival`. A permit exists only after the decision is durably recorded.
    ///
    /// # Errors
    /// The refusal; the proxy records it through [`Self::refused`].
    fn decide(&self, operation: &Operation<'_>, arrival: Arrival) -> Result<Permit, GateRefusal>;

    /// The last authorization, before the destination is contacted at all: read the run's liveness, stop and halt state
    /// again and, in the same step, record that the request is leaving.
    ///
    /// # Errors
    /// The code; nothing is contacted.
    fn dispatch(&self, permit: &Permit) -> Result<(), &'static str>;

    /// Connected, and the next thing is the first byte: whether the request may still be sent. Nothing is recorded.
    ///
    /// # Errors
    /// The code; nothing is sent.
    fn still(&self, permit: &Permit) -> Result<(), &'static str>;

    /// How a dispatched request ended; `reason` is why, when nothing of it was sent.
    ///
    /// # Errors
    /// The record could not be confirmed.
    fn ended(
        &self,
        permit: &Permit,
        end: StreamEnd,
        reason: Option<&'static str>,
    ) -> io::Result<()>;

    /// Record a refusal. It takes no destination, path, header or other text the agent chose.
    ///
    /// # Errors
    /// The record could not be confirmed.
    fn refused(
        &self,
        seq: Option<u64>,
        arrival: Arrival,
        reason: &'static str,
        status: u16,
    ) -> io::Result<()>;

    /// Whether requests to `destination` carry their operation id (a declared loopback witness).
    fn names_operation_to(&self, destination: &EgressDestination) -> bool;
}

/// The one frame stream of a foreign run (Story 38.5): the first upgrade that presents the run's secret is handed
/// to the Host, and no other ever is.
pub struct FrameRoute {
    secret: Vec<u8>,
    pub(crate) nonce: String,
    deliver: Mutex<Option<SyncSender<UnixStream>>>,
}

impl FrameRoute {
    /// The route and the end the Host receives the stream on. `secret` and `nonce` are ASCII without spaces.
    #[must_use]
    pub fn new(secret: &str, nonce: String) -> (Self, Receiver<UnixStream>) {
        let (deliver, stream) = sync_channel(1);
        let route = Self {
            secret: secret.as_bytes().to_vec(),
            nonce,
            deliver: Mutex::new(Some(deliver)),
        };
        (route, stream)
    }

    /// The Host's end, once, to the holder of the secret.
    pub(crate) fn claim(&self, presented: &[u8]) -> Option<SyncSender<UnixStream>> {
        if self.secret.is_empty() || !bool::from(self.secret.ct_eq(presented)) {
            return None;
        }
        self.deliver
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

/// What a foreign proxy is built from: the gate, and one credential per exact provider authority.
pub struct ForeignProfile {
    pub(crate) gate: Arc<dyn OperationGate>,
    credentials: Vec<(EgressDestination, Credential)>,
    pub(crate) frames: Option<FrameRoute>,
}

impl ForeignProfile {
    /// Each credential is attached to requests to its own authority only, in the header its kind names.
    #[must_use]
    pub fn new(
        gate: Arc<dyn OperationGate>,
        credentials: Vec<(EgressDestination, Credential)>,
    ) -> Self {
        Self {
            gate,
            credentials,
            frames: None,
        }
    }

    /// Serve the run's frame stream on this proxy's socket.
    #[must_use]
    pub fn with_frames(mut self, frames: FrameRoute) -> Self {
        self.frames = Some(frames);
        self
    }

    /// The credential of exactly `destination`; none for any other.
    pub(crate) fn credential(&self, destination: &EgressDestination) -> &Credential {
        self.credentials
            .iter()
            .find(|(authority, _)| authority == destination)
            .map_or(&Credential::None, |(_, credential)| credential)
    }
}
