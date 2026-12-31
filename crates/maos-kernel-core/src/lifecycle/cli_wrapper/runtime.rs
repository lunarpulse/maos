#![forbid(unsafe_code)]

//! Story 6.2 AC5 / AC6 + Story 8.12 — CliWrapperSpirit runtime **stdio bridge**.
//!
//! Story 6.2 landed the cap-token-binding helper ([`argv_prefix_hash`]) under a
//! doc comment describing the bridge as "scaffolding deferred to v0.5-α". Story
//! 8.12 graduates that scaffolding to a **working subprocess bridge**: a real
//! spawn, a per-child OS reader thread per stream, a framing layer keyed on
//! `posture.stdio_shape`, a control channel keyed on `posture.control_channel`,
//! and a recovery state-machine executor that *executes* the decision returned
//! by [`super::lifecycle::handle_subprocess_death`] (it never re-derives policy
//! — the executor moves bytes and restarts processes; it does not know what a
//! "founder loop" is — Winston trip-wire).
//!
//! ## FR52 invocation flow (unchanged contract)
//!
//! 1. Invoking Spirit obtains a `Scope::CliSubprocessSpawn` cap-token via the
//!    existing CapabilityRegistryPort (`verify` is the 5µs P99 hot path).
//! 2. The bridge re-derives the manifest's `argv_prefix_hash` at spawn and
//!    asserts equality with the hash bound into the cap-token at issue-time
//!    (TOCTOU correctness per ADR-023). Divergence ⇒ [`BridgeError::CapBindingMismatch`].
//! 3. Spawns the subprocess under the admitted [`BridgeSpawnSpec::sandbox`]
//!    `T2` through `spawn_sandboxed` on Linux (refused on every other OS),
//!    `T0` directly with a cleared child environment, and `T3` through the
//!    verified container launch path; every unsupported tier is refused.
//! 4. Each captured stdout/stderr line is written to the Transparency Log as a
//!    `FrameKind::CliSubprocessOutput = 21` row via the **real**
//!    [`TransparencyLogAdapter::insert_frame_event_with_sender`], which routes
//!    every payload through the I2 write-or-panic path AND the redaction
//!    scrubber (`self.redaction.redact` — 32-hex tokens never land in the log,
//!    the Story-8.2 redaction-trap discipline). Spawn-env credentials are
//!    host-injected and **never journaled**.
//! 5. Every captured row carries the sender identity captured at spawn
//!    (`from_spirit_id`) + the invoking Spirit's `intent_lineage`.
//! 6. On subprocess exit the bridge writes a `FrameKind::CapabilityInvocation`
//!    audit row and invokes the caller-supplied revoke closure (the composition
//!    root revokes the cap-token with `RevokeReason::CliSubprocessExit` — the
//!    cap-policy stays in `maos-capability`, not in this byte-moving bridge).
//!
//! ## ADR-010 sync-port / async-kernel
//!
//! The long-lived bridge uses dedicated **OS reader threads** (`std::thread`),
//! NOT the admission probe's poll-to-completion. Each thread owns one child
//! stream, frames in-thread, and hands frames across a **bounded** `mpsc` to the
//! kernel. The bridge owns the threads + their `JoinHandle`s and defines
//! drop/shutdown order: on `Drop` it closes stdin, kills+reaps the child (no
//! `<defunct>` zombie), then joins the readers (at most [`HELD_PIPE_QUIET`]).

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError};
use std::thread::JoinHandle;

use sha2::Digest;

use maos_domain::invariants::i3::FrameOrigin;
use maos_domain::invariants::i9::SandboxTier;

use crate::capability::cap_audit;
use crate::iac::transparency_log::{FrameKind, TransparencyLogAdapter};
use crate::security::manifest::{CliWrapperControlChannel, CliWrapperStdioShape};
use crate::security::sandbox::group;
use crate::security::sandbox::t3::{
    child::{ContainerLaunchCustody, ContainerTerminal, SandboxedContainerChild, TEARDOWN_BUDGET},
    image_lock::VerifiedImageAttestation,
    spawn::{spawn_t3, T3SpawnContext},
};
use crate::security::sandbox::SandboxSpec;
#[cfg(target_os = "linux")]
use crate::security::sandbox::{
    spawn_sandboxed, spawn_sandboxed_with_held_component, SandboxedChild,
};
use crate::security::sandbox::{HeldComponentError, HeldWasmComponent};
#[cfg(unix)]
use maos_iac::adapter::{CorpusBackedRedactionPolicy, RedactionPolicy};

/// Story 6.2 AC6 — recompute the manifest's `argv_prefix_hash` for cap-token
/// binding verification. Re-derived at runtime; asserted equal to the
/// hash bound into the issued cap-token at issue-time per ADR-023 TOCTOU
/// correctness.
pub fn argv_prefix_hash(argv_prefix: &[String]) -> [u8; 32] {
    let mut hasher = sha2::Sha256::new();
    for arg in argv_prefix {
        hasher.update((arg.len() as u32).to_le_bytes());
        hasher.update(arg.as_bytes());
    }
    let result = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&result);
    out
}

// ────────────────────────────────────────────────────────────────────────────
// Story 8.12 AC1 — the stdio bridge.
// ────────────────────────────────────────────────────────────────────────────

/// Which child stream a captured line came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubStream {
    Stdout,
    Stderr,
}

impl SubStream {
    fn as_str(self) -> &'static str {
        match self {
            SubStream::Stdout => "stdout",
            SubStream::Stderr => "stderr",
        }
    }
}

/// Backpressure policy on the bounded reader→kernel channel (AC1 pinned seam).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backpressure {
    /// Block the reader thread until the kernel drains a slot. Lossless;
    /// the default for audit-complete capture (no line is ever dropped).
    Block,
    /// Drop the line and increment an audited drop counter when the channel
    /// is full. Bounds memory under a runaway-output child at the cost of
    /// completeness; the drop count is surfaced in [`PumpOutcome::dropped`].
    DropWithAudit,
}

/// Disambiguated subprocess exit cause (ADR-022): signal-death is distinct from
/// exit-code death so the crash record never conflates `kill -9` with `exit 1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExitCause {
    /// Process called `exit(code)`.
    Exited { code: i32 },
    /// Process was terminated by a signal (SIGKILL/SIGSEGV/…).
    Signaled { signal: i32 },
    /// Neither a code nor a signal was recoverable from the status.
    Unknown,
}

impl ExitCause {
    /// ADR-022 crash predicate. EOF + **zero** exit is a clean finish — NOT a
    /// crash (the false-positive that pages people). Any signal death OR any
    /// non-zero exit code is a crash.
    pub fn is_crash(&self) -> bool {
        match self {
            ExitCause::Exited { code } => *code != 0,
            ExitCause::Signaled { .. } => true,
            ExitCause::Unknown => true,
        }
    }

    /// The exit code, if the process exited normally (None for signal death).
    pub fn exit_code(&self) -> Option<i32> {
        match self {
            ExitCause::Exited { code } => Some(*code),
            _ => None,
        }
    }

    fn describe(&self) -> String {
        match self {
            ExitCause::Exited { code } => format!("exited(code={code})"),
            ExitCause::Signaled { signal } => format!("signaled(sig={signal})"),
            ExitCause::Unknown => "unknown".to_string(),
        }
    }

    fn classify(status: std::process::ExitStatus) -> ExitCause {
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            if let Some(sig) = status.signal() {
                return ExitCause::Signaled { signal: sig };
            }
        }
        match status.code() {
            Some(code) => ExitCause::Exited { code },
            None => ExitCause::Unknown,
        }
    }
}

/// Errors raised by the bridge. All are fail-loud — the bridge never silently
/// degrades a posture, a recovery policy, or a cap-token binding.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum BridgeError {
    /// Subprocess spawn failed (binary missing, exec error).
    #[error("cli bridge spawn failed: {0}")]
    Spawn(String),
    /// ADR-023 TOCTOU: the `argv_prefix_hash` re-derived at spawn does not match
    /// the hash bound into the cap-token at issue-time. The bridge REFUSES to
    /// run — a divergent argv prefix is exactly the substitution the cap-token
    /// binding exists to prevent.
    #[error("cli bridge cap-token binding mismatch (ADR-023 TOCTOU): argv_prefix_hash diverged at spawn")]
    CapBindingMismatch,
    /// AC1 / FORK C: `RespawnWithContext` is deferred (Epic 10 / NFR-Rel-3 HSIS).
    /// A manifest declaring it fails loud — NO silent downgrade to RespawnFresh
    /// or Escalate. The variant is reserved, not silently degraded.
    #[error(
        "cli bridge recovery_policy=respawn_with_context is not supported at v0.9 \
         (deferred to Epic 10 / NFR-Rel-3 HSIS — see Story 8.12 Deferred Work); \
         the executor fails loud rather than silently downgrading the policy"
    )]
    RespawnWithContextUnsupported,
    /// A control-channel operation is not available for the declared channel.
    #[error("cli bridge control operation unsupported for channel {0:?}: {1}")]
    ControlUnsupported(CliWrapperControlChannel, String),
    /// Generic I/O failure on the control channel or wait path.
    #[error("cli bridge io error: {0}")]
    Io(String),
    /// Story 17-6 AC5 — the admitted sandbox could not be applied (a refused T2
    /// spawn, or a tier no spawn path applies). Never a bare fallback.
    #[error("cli bridge sandbox refused: {0}")]
    SandboxRefused(String),
    /// The governed WASM route has no artifact handoff on this platform. Nothing was
    /// launched and no path fallback exists; distinct from engine-off, invalid component
    /// and generic spawn failure.
    #[error("cli bridge governed WASM held-artifact transport unsupported: {0}")]
    WasmTransportUnsupported(String),
    /// The held component handle or its runner handoff was refused before launch.
    #[error("cli bridge held component refused: {0}")]
    HeldComponent(String),
}

/// Spec for a single subprocess spawn through the bridge (AC1).
#[maos_attrs::i9_exempt(
    reason = "live CLI subprocess spawn spec; carries host-injected process \
              environment (credentials) and argv into the bridge — a transient \
              value object, not cached kernel domain state"
)]
pub struct BridgeSpawnSpec {
    /// Resolved absolute path or PATH-resolvable name of the CLI binary.
    pub program: String,
    /// Story 17-6 AC5 — the sandbox admission granted this child (tier, scopes,
    /// caps, cgroup id). The bridge applies it; it never invents one.
    pub sandbox: SandboxSpec,
    /// Manifest argv prefix (`["code"]` for `claude code`). Hashed for the
    /// cap-token binding assertion.
    pub argv_prefix: Vec<String>,
    /// Per-invocation task arguments appended after the prefix.
    pub task_args: Vec<String>,
    /// The `argv_prefix_hash` bound into the cap-token at issue-time. Re-derived
    /// from `argv_prefix` at spawn and asserted equal (ADR-023).
    pub expected_argv_prefix_hash: [u8; 32],
    /// Sender identity captured at spawn and carried into every journaled row
    /// (AC1 pinned seam (b): the reader thread is off-kernel and holds no kernel
    /// context, so `insert_frame_event_with_sender` is given a principal here).
    pub from_spirit_id: String,
    /// On-wire framing for the child's streams.
    pub stdio_shape: CliWrapperStdioShape,
    /// Control-channel mechanism for pause/resume/unload.
    pub control_channel: CliWrapperControlChannel,
    /// Signal name dispatched on `on_unload` for `Signals` channels (advisory at
    /// v0.9 — see [`SpawnedBridge::on_unload`]).
    pub shutdown_signal: Option<String>,
    /// Bounded reader→kernel channel capacity.
    pub channel_capacity: usize,
    /// Backpressure policy on that bounded channel.
    pub backpressure: Backpressure,
    /// Host-injected environment (credentials). NEVER journaled; passed only to
    /// the child's process environment.
    pub env: Vec<(String, String)>,
    /// Optional one-shot launch context for the T3 container boundary.
    pub t3: Option<T3Launch>,
}

/// T3 launch material transferred exactly once into the runtime child.
#[maos_attrs::i9_exempt(
    reason = "transient T3 launch attestation and container identity consumed by one spawn"
)]
pub struct T3Launch {
    pub image: VerifiedImageAttestation,
    pub boot_nonce: u64,
    pub container_name: String,
    pub egress_socket: Option<std::path::PathBuf>,
    /// Fresh private per-spawn directory (pidfile + CID receipt).
    pub state_dir: std::path::PathBuf,
    /// `false` forces the runtime-evidence fallback (test seam).
    pub payload_pidfd: bool,
    /// Shared launch/root custody, published before initialization begins.
    pub launch_custody: Option<std::sync::Arc<ContainerLaunchCustody>>,
    /// Optional per-run workspace, bind-mounted rw at `/workspace`.
    pub workspace: Option<std::path::PathBuf>,
}

/// How long a stream may stay silent after the child exited before the bridge stops waiting for its end: whoever
/// still holds it is outside the child's group, and no kill reaches it.
const HELD_PIPE_QUIET: std::time::Duration = std::time::Duration::from_secs(2);

/// How long the bridge reads on after the child exited when such a process keeps writing.
const HELD_PIPE_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

/// A message handed from an OS reader thread to the kernel over the bounded mpsc.
#[derive(Debug)]
enum ReaderMsg {
    Line {
        stream: SubStream,
        line_no: u64,
        bytes: Vec<u8>,
    },
    Eof {
        stream: SubStream,
    },
    FramingError {
        stream: SubStream,
        error: String,
    },
}

/// A live subprocess bridge: owns the child, its stdin (control channel), the
/// reader threads, and the bounded receiver. RAII — `Drop` kills+reaps the child
/// and joins the readers, so no orphaned process survives, nor a thread unless
/// a process outside the child's group holds a pipe open.
#[maos_attrs::i9_exempt(
    reason = "live subprocess bridge RAII handle; owns OS resources (child \
              process, stdin control channel, reader thread JoinHandles, \
              bounded receiver, drop-counter) for one in-flight CLI invocation \
              — process-bound resource ownership, not cached kernel domain state"
)]
pub struct SpawnedBridge {
    child: Option<BridgeChild>,
    stdin: Option<ChildStdin>,
    readers: Vec<JoinHandle<()>>,
    rx: Option<Receiver<ReaderMsg>>,
    child_pid: u32,
    from_spirit_id: String,
    control_channel: CliWrapperControlChannel,
    shutdown_signal: Option<String>,
    dropped: std::sync::Arc<std::sync::atomic::AtomicU64>,
    sandbox_tier: SandboxTier,
    /// Stdout reached EOF: the stream is closed to `poll_frame` callers.
    stdout_eof: bool,
    /// Exact stop capability opened at spawn (see [`Self::take_child_stop_handle`]).
    stop: Result<ChildStopHandle, ChildStopRefusal>,
}

/// Outcome of draining the child's streams to the journal.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PumpOutcome {
    pub stdout_lines: u64,
    pub stderr_lines: u64,
    /// Lines dropped under `Backpressure::DropWithAudit` (always 0 for `Block`).
    pub dropped: u64,
    /// Journal write failures — `insert_frame_event_with_sender` returned `Err`.
    /// Non-zero means audit trail gaps; the pump still continues draining.
    pub journal_failures: u64,
}

/// Owned duplex input; move to a writer thread so output is drained concurrently.
#[maos_attrs::i9_exempt(
    reason = "exclusive live child stdin resource, transferred to the duplex writer"
)]
pub struct FrameWriter {
    stdin: ChildStdin,
    /// Set once a deadline write may have left a partial frame on the stream.
    poisoned: bool,
}

impl FrameWriter {
    pub fn write_frame(&mut self, body: &[u8]) -> std::io::Result<()> {
        if self.poisoned {
            return Err(poisoned_stream_error());
        }
        maos_frame_codec::write_frame(&mut self.stdin, body)
    }

    /// Write one frame, giving up at the absolute monotonic `deadline`.
    ///
    /// `TimedOut` (before or during the write) is terminal for this stream: a
    /// partial frame may be on the pipe, so every later write fails. On success
    /// the writer is unchanged and reusable. Supported on Linux only.
    pub fn write_frame_until(
        &mut self,
        body: &[u8],
        deadline: std::time::Instant,
    ) -> std::io::Result<()> {
        if self.poisoned {
            return Err(poisoned_stream_error());
        }
        let result = write_frame_until_impl(&mut self.stdin, body, deadline);
        if let Err(err) = &result {
            // Oversize bodies are rejected before any byte is written.
            if err.kind() != std::io::ErrorKind::InvalidData {
                self.poisoned = true;
            }
        }
        result
    }
}

fn poisoned_stream_error() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::BrokenPipe,
        "frame stream is terminal after a failed deadline write",
    )
}

#[cfg(not(target_os = "linux"))]
fn write_frame_until_impl(
    _stdin: &mut ChildStdin,
    _body: &[u8],
    _deadline: std::time::Instant,
) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "deadline frame writes are supported on Linux only",
    ))
}

#[cfg(target_os = "linux")]
fn write_frame_until_impl(
    stdin: &mut ChildStdin,
    body: &[u8],
    deadline: std::time::Instant,
) -> std::io::Result<()> {
    use rustix::fs::{fcntl_getfl, fcntl_setfl, OFlags};
    use std::os::fd::AsFd;

    /// Borrowed `Write` adapter: nonblocking write plus cooperative poll, with
    /// the same absolute wall checked before every write and poll.
    struct DeadlineWrite<'a> {
        fd: std::os::fd::BorrowedFd<'a>,
        deadline: std::time::Instant,
    }
    impl Write for DeadlineWrite<'_> {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            use rustix::event::{poll, PollFd, PollFlags, Timespec};
            loop {
                if std::time::Instant::now() >= self.deadline {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "frame write deadline elapsed",
                    ));
                }
                match rustix::io::write(self.fd, buf) {
                    Ok(n) => return Ok(n),
                    Err(rustix::io::Errno::INTR) => continue,
                    Err(rustix::io::Errno::AGAIN) => {}
                    Err(errno) => return Err(errno.into()),
                }
                let remaining = self
                    .deadline
                    .saturating_duration_since(std::time::Instant::now());
                let timeout = Timespec {
                    tv_sec: i64::try_from(remaining.as_secs()).unwrap_or(i64::MAX),
                    tv_nsec: i64::from(remaining.subsec_nanos()),
                };
                let mut fds = [PollFd::new(&self.fd, PollFlags::OUT)];
                match poll(&mut fds, Some(&timeout)) {
                    Ok(_) | Err(rustix::io::Errno::INTR) => {}
                    Err(errno) => return Err(errno.into()),
                }
            }
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let fd = stdin.as_fd();
    let original = fcntl_getfl(fd)?;
    fcntl_setfl(fd, original | OFlags::NONBLOCK)?;
    let write = maos_frame_codec::write_frame(&mut DeadlineWrite { fd, deadline }, body);
    let restore = fcntl_setfl(fd, original);
    write.and(restore.map_err(Into::into))
}

/// Transport facts only; the composition root owns deadlines and protocol state.
pub enum BridgePoll {
    Data(SubStream, Vec<u8>),
    Idle,
    Closed,
}
/// Result of waiting for and finalizing a subprocess (ADR-022). For T3,
/// `container` carries the one terminal snapshot and the removal verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeExit {
    pub cause: ExitCause,
    pub child_pid: u32,
    #[allow(clippy::type_complexity)]
    pub container: Option<(
        std::sync::Arc<maos_domain::sandbox::ContainerTerminalFacts>,
        Result<(), maos_domain::sandbox::ContainerResidue>,
    )>,
}

/// Read one newline-delimited record (`NdjsonOverStdio` / `Raw`). `Raw` has no
/// self-delimiting boundary, so its **explicit, documented** boundary is the LF
/// byte: read-to-newline, buffered. Returns `Ok(None)` on EOF. Records are
/// bounded by the shared codec maximum; overlong records fail, never truncate.
fn read_newline_delimited<R: BufRead>(reader: &mut R) -> std::io::Result<Option<Vec<u8>>> {
    let limit = maos_frame_codec::MAX_FRAME_BYTES + 2;
    let mut buf = Vec::new();
    let n = std::io::Read::take(&mut *reader, limit as u64).read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    if n == limit && buf.last() != Some(&b'\n') {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "newline-delimited record exceeds maximum frame size",
        ));
    }
    while matches!(buf.last(), Some(b'\n') | Some(b'\r')) {
        buf.pop();
    }
    if buf.len() > maos_frame_codec::MAX_FRAME_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "newline-delimited record exceeds maximum frame size",
        ));
    }
    Ok(Some(buf))
}
/// Reader-thread body: frame `reader` per `shape`, hand frames to `tx` per the
/// backpressure policy. Sends a terminal `Eof` then returns (closing the thread).
fn run_reader<R: BufRead>(
    mut reader: R,
    stream: SubStream,
    shape: CliWrapperStdioShape,
    tx: SyncSender<ReaderMsg>,
    backpressure: Backpressure,
    dropped: std::sync::Arc<std::sync::atomic::AtomicU64>,
) {
    let mut line_no: u64 = 0;
    loop {
        let frame = match (stream, shape) {
            (SubStream::Stderr, _) => maos_frame_codec::read_diagnostic(&mut reader),
            (_, CliWrapperStdioShape::NdjsonOverStdio | CliWrapperStdioShape::Raw) => {
                read_newline_delimited(&mut reader)
            }
            (_, CliWrapperStdioShape::JsonRpcOverStdio) => {
                maos_frame_codec::read_frame(&mut reader)
            }
            _ => {
                // Unknown framing variant — fail loud (no silent downgrade).
                let _ = tx.send(ReaderMsg::FramingError {
                    stream,
                    error: format!("unsupported stdio_shape: {shape:?}"),
                });
                return;
            }
        };
        match frame {
            Ok(Some(mut bytes)) => {
                if stream == SubStream::Stderr {
                    while matches!(bytes.last(), Some(b'\n') | Some(b'\r')) {
                        bytes.pop();
                    }
                }
                line_no += 1;
                let msg = ReaderMsg::Line {
                    stream,
                    line_no,
                    bytes,
                };
                match backpressure {
                    Backpressure::Block => {
                        // Lossless: a closed receiver means the kernel dropped
                        // the bridge — stop reading.
                        if tx.send(msg).is_err() {
                            return;
                        }
                    }
                    // Story 16-5 T0 disposal: these drops are SUBPROCESS
                    // OUTPUT LINES on the bridge channel, never CapAuditEvent
                    // sends — they are counted in PumpOutcome::dropped and
                    // are out of the audit-drop class (T0's tenth shape).
                    Backpressure::DropWithAudit => match tx.try_send(msg) {
                        Ok(()) => {}
                        Err(TrySendError::Full(_)) => {
                            dropped.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                        Err(TrySendError::Disconnected(_)) => return,
                    },
                }
            }
            Ok(None) => {
                let _ = tx.send(ReaderMsg::Eof { stream });
                return;
            }
            Err(e) => {
                // A framing/read error — surface as FramingError so the pump
                // can log it. The exit-cause path (ADR-022) still classifies
                // the death from the child's exit status.
                let _ = tx.send(ReaderMsg::FramingError {
                    stream,
                    error: e.to_string(),
                });
                return;
            }
        }
    }
}

/// Story 17-6 AC5 / 17-1 — a child under its admitted confinement boundary.
enum BridgeChild {
    Plain(Child),
    #[cfg(target_os = "linux")]
    Sandboxed(SandboxedChild),
    Container(SandboxedContainerChild, VerifiedImageAttestation),
}

impl BridgeChild {
    fn get(&mut self) -> &mut Child {
        match self {
            Self::Plain(child) => child,
            #[cfg(target_os = "linux")]
            Self::Sandboxed(guard) => guard.child_mut(),
            Self::Container(guard, _) => guard
                .child
                .as_mut()
                .expect("T3 runtime child remains owned by container guard"),
        }
    }

    fn kill(&mut self, deadline: std::time::Instant) -> std::io::Result<()> {
        match self {
            Self::Container(guard, _) => {
                let child_result = match guard.child.as_mut().map_or(Ok(()), Child::kill) {
                    Err(error) if error.kind() == std::io::ErrorKind::InvalidInput => Ok(()),
                    result => result,
                };
                child_result.and(guard.teardown(deadline).map_err(|residue| {
                    std::io::Error::other(format!("container teardown: {residue:?}"))
                }))
            }
            Self::Plain(child) => group::kill(child),
            #[cfg(target_os = "linux")]
            Self::Sandboxed(guard) => group::kill(guard.child_mut()),
        }
    }

    #[cfg(target_os = "linux")]
    fn cgroup_path(&self) -> Option<&std::path::Path> {
        match self {
            Self::Plain(_) | Self::Container(_, _) => None,
            #[cfg(target_os = "linux")]
            Self::Sandboxed(guard) => guard.cgroup_path(),
        }
    }

    #[cfg(target_os = "linux")]
    fn take_resource_downgrade(&mut self) -> Option<String> {
        match self {
            Self::Sandboxed(guard) => guard.take_resource_downgrade(),
            Self::Plain(_) | Self::Container(_, _) => None,
        }
    }
    fn container(&self) -> Option<(&SandboxedContainerChild, &VerifiedImageAttestation)> {
        match self {
            Self::Container(child, image) => Some((child, image)),
            _ => None,
        }
    }
}

/// `oom_kill` from a cgroup's `memory.events` (0 when absent).
#[cfg(target_os = "linux")]
fn cgroup_oom_kills(cgroup: &std::path::Path) -> u64 {
    std::fs::read_to_string(cgroup.join("memory.events"))
        .map_or(0, |events| parse_oom_kills(&events))
}

#[cfg(target_os = "linux")]
fn parse_oom_kills(events: &str) -> u64 {
    events
        .lines()
        .find_map(|line| line.strip_prefix("oom_kill "))
        .and_then(|count| count.trim().parse().ok())
        .unwrap_or(0)
}

impl Drop for BridgeChild {
    fn drop(&mut self) {
        if let Self::Plain(child) = self {
            let _ = group::kill(child);
            let _ = child.wait();
        }
    }
}

fn spawn_child(spec: &mut BridgeSpawnSpec, argv: &[String]) -> Result<BridgeChild, BridgeError> {
    let program = &spec.program;
    match spec.sandbox.tier {
        SandboxTier::T0 => (),
        #[cfg(target_os = "linux")]
        SandboxTier::T2 => (),
        SandboxTier::T3 => {
            if spec.control_channel != CliWrapperControlChannel::Signals
                || spec.stdio_shape == CliWrapperStdioShape::JsonRpcOverStdio
            {
                return Err(BridgeError::ControlUnsupported(
                    spec.control_channel,
                    "T3 does not support stdin-keeping postures".into(),
                ));
            }
            let launch = spec.t3.take().ok_or_else(|| {
                BridgeError::SandboxRefused("T3 launch context is missing".into())
            })?;
            let spawn_context = T3SpawnContext {
                spirit_binary_path: std::path::Path::new(program),
                boot_nonce: launch.boot_nonce,
                container_name: launch.container_name,
                egress_socket: launch.egress_socket.as_deref(),
                state_dir: &launch.state_dir,
                payload_pidfd: launch.payload_pidfd,
                env: &spec.env,
                launch_custody: launch.launch_custody.as_ref(),
                workspace: launch.workspace.as_deref(),
            };
            return spawn_t3(&spec.sandbox, &launch.image, argv, spawn_context)
                .map(|child| BridgeChild::Container(child, launch.image))
                .map_err(|e| BridgeError::SandboxRefused(format!("{program}: {e}")));
        }
        tier => {
            return Err(BridgeError::SandboxRefused(format!(
                "{program}: no spawn path applies tier {tier:?}"
            )))
        }
    }
    let mut cmd = base_command(spec, argv);
    #[cfg(target_os = "linux")]
    if spec.sandbox.tier == SandboxTier::T2 {
        return spawn_sandboxed(&spec.sandbox, &mut cmd)
            .map(BridgeChild::Sandboxed)
            .map_err(|e| BridgeError::SandboxRefused(format!("{program}: {e}")));
    }
    cmd.spawn()
        .map(BridgeChild::Plain)
        .map_err(|e| BridgeError::Spawn(format!("{program}: {e}")))
}

fn base_command(spec: &BridgeSpawnSpec, argv: &[String]) -> Command {
    let mut cmd = Command::new(&spec.program);
    cmd.env_clear()
        .args(argv)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .envs(spec.env.iter().map(|(name, value)| (name, value)));
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    cmd
}

/// Spawn a subprocess under its admitted sandbox and start its reader threads.
/// The cap-token binding is asserted BEFORE the child can produce a single byte.
pub fn spawn_and_bridge(mut spec: BridgeSpawnSpec) -> Result<SpawnedBridge, BridgeError> {
    let observed = argv_prefix_hash(&spec.argv_prefix);
    if observed != spec.expected_argv_prefix_hash {
        return Err(BridgeError::CapBindingMismatch);
    }

    // Transfer the two owned argument vectors into the single argv allocation.
    let mut argv = std::mem::take(&mut spec.argv_prefix);
    argv.extend(std::mem::take(&mut spec.task_args));
    let mut child = spawn_child(&mut spec, &argv)?;
    assemble_bridge(spec, child)
}

/// Dedicated governed WASM entry: spawn the runner under Linux T2 and hand it `held`, the
/// exact open read-only component file admission verified, as its private
/// `--held-component-*` handoff. The cap-prefix check runs first. T0, T3 and every other
/// tier are refused (never bypassed), as is any generic argv that names a component path
/// or carries its own handoff flag; non-Linux platforms return
/// [`BridgeError::WasmTransportUnsupported`] before launch. The parent's copy of the file is
/// closed when this call returns, whether or not the spawn succeeded.
pub fn spawn_wasm_t2_and_bridge(
    spec: BridgeSpawnSpec,
    held: HeldWasmComponent,
) -> Result<SpawnedBridge, BridgeError> {
    if argv_prefix_hash(&spec.argv_prefix) != spec.expected_argv_prefix_hash {
        return Err(BridgeError::CapBindingMismatch);
    }
    if spec.sandbox.tier != SandboxTier::T2 {
        return Err(BridgeError::SandboxRefused(format!(
            "{}: held component handoff requires tier T2, got {:?}",
            spec.program, spec.sandbox.tier
        )));
    }
    if spec.t3.is_some() {
        return Err(BridgeError::SandboxRefused(
            "held component handoff cannot carry a T3 launch context".into(),
        ));
    }
    if let Some(flag) = spec
        .argv_prefix
        .iter()
        .chain(&spec.task_args)
        .find(|arg| *arg == "--component" || arg.starts_with("--held-component"))
    {
        return Err(BridgeError::HeldComponent(format!(
            "generic argv may not carry a component path or handoff flag: {flag}"
        )));
    }
    #[cfg(not(target_os = "linux"))]
    {
        drop(held);
        Err(BridgeError::WasmTransportUnsupported(format!(
            "{}: no held-artifact handoff on this platform",
            spec.program
        )))
    }
    #[cfg(target_os = "linux")]
    {
        let mut spec = spec;
        let mut argv = std::mem::take(&mut spec.argv_prefix);
        argv.extend(std::mem::take(&mut spec.task_args));
        argv.extend(held.runner_args());
        let mut cmd = base_command(&spec, &argv);
        let child = spawn_sandboxed_with_held_component(&spec.sandbox, &mut cmd, &held)
            .map(BridgeChild::Sandboxed)
            .map_err(|e| BridgeError::SandboxRefused(format!("{}: {e}", spec.program)))?;
        drop(held);
        assemble_bridge(spec, child)
    }
}

/// Attach a real T3-owned child to the production bridge/finalizer path.
/// Used by stub-runtime integration coverage; production spawning remains
/// `spawn_and_bridge`, which validates the cap before it starts the child.
#[doc(hidden)]
pub fn bridge_container(
    spec: BridgeSpawnSpec,
    child: SandboxedContainerChild,
    image: VerifiedImageAttestation,
) -> Result<SpawnedBridge, BridgeError> {
    if spec.sandbox.tier != SandboxTier::T3 {
        return Err(BridgeError::SandboxRefused(
            "adopted container requires T3 sandbox tier".into(),
        ));
    }
    if spec.control_channel != CliWrapperControlChannel::Signals
        || spec.stdio_shape == CliWrapperStdioShape::JsonRpcOverStdio
    {
        return Err(BridgeError::ControlUnsupported(
            spec.control_channel,
            "T3 does not support stdin-keeping postures".into(),
        ));
    }
    if spec.t3.is_some() {
        return Err(BridgeError::SandboxRefused(
            "adopted container cannot include a second T3 launch context".into(),
        ));
    }
    if argv_prefix_hash(&spec.argv_prefix) != spec.expected_argv_prefix_hash {
        return Err(BridgeError::CapBindingMismatch);
    }
    assemble_bridge(spec, BridgeChild::Container(child, image))
}

fn assemble_bridge(
    spec: BridgeSpawnSpec,
    mut child: BridgeChild,
) -> Result<SpawnedBridge, BridgeError> {
    let child_pid = child.get().id();
    // Argv-driven T0/T2 CLIs receive EOF immediately; T3 only permits this posture.
    let stdin = match (spec.control_channel, spec.stdio_shape) {
        (CliWrapperControlChannel::Signals, shape)
            if shape != CliWrapperStdioShape::JsonRpcOverStdio =>
        {
            drop(child.get().stdin.take());
            None
        }
        _ => child.get().stdin.take(),
    };
    let stdout = child
        .get()
        .stdout
        .take()
        .ok_or_else(|| BridgeError::Spawn("stdout not captured".into()))?;
    let stderr = child
        .get()
        .stderr
        .take()
        .ok_or_else(|| BridgeError::Spawn("stderr not captured".into()))?;

    // Exact identity is taken while this bridge still owns the unreaped child.
    let stop = open_child_stop(&child, child_pid);
    let (tx, rx) = std::sync::mpsc::sync_channel::<ReaderMsg>(spec.channel_capacity.max(1));
    let dropped = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));

    let shape = spec.stdio_shape;
    let bp = spec.backpressure;

    let tx_out = tx.clone();
    let drop_out = std::sync::Arc::clone(&dropped);
    let out_handle = std::thread::Builder::new()
        .name(format!("cli-bridge-stdout-{child_pid}"))
        .spawn(move || {
            run_reader(
                BufReader::new(stdout),
                SubStream::Stdout,
                shape,
                tx_out,
                bp,
                drop_out,
            );
        })
        .map_err(|e| BridgeError::Io(format!("spawn stdout reader: {e}")))?;

    let drop_err = std::sync::Arc::clone(&dropped);
    let err_handle = match std::thread::Builder::new()
        .name(format!("cli-bridge-stderr-{child_pid}"))
        .spawn(move || {
            run_reader(
                BufReader::new(stderr),
                SubStream::Stderr,
                shape,
                tx,
                bp,
                drop_err,
            );
        }) {
        Ok(handle) => handle,
        Err(error) => {
            let _ = child.kill(std::time::Instant::now() + TEARDOWN_BUDGET);
            let _ = child.get().wait();
            return Err(BridgeError::Io(format!("spawn stderr reader: {error}")));
        }
    };

    Ok(SpawnedBridge {
        child: Some(child),
        stdin,
        readers: vec![out_handle, err_handle],
        rx: Some(rx),
        child_pid,
        from_spirit_id: spec.from_spirit_id,
        control_channel: spec.control_channel,
        shutdown_signal: spec.shutdown_signal,
        dropped,
        sandbox_tier: spec.sandbox.tier,
        stdout_eof: false,
        stop,
    })
}

impl SpawnedBridge {
    /// Container and attested image retained for the composition-root report.
    pub fn container(&self) -> Option<(&SandboxedContainerChild, &VerifiedImageAttestation)> {
        self.child.as_ref().and_then(BridgeChild::container)
    }

    /// The shared T3 terminal handle, for the binding's life.
    pub fn container_terminal(&self) -> Option<std::sync::Arc<ContainerTerminal>> {
        self.container()
            .map(|(guard, _)| std::sync::Arc::clone(guard.terminal()))
    }
}

/// Why [`SpawnedBridge::take_child_stop_handle`] grants no stop handle. A refusal
/// is never a claim that the child stopped.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChildStopRefusal {
    /// T3 containers terminate only through the shared container teardown.
    #[error("T3 container child is stopped only by container teardown")]
    Container,
    /// The bridge already reaped and released its child.
    #[error("bridge child already finalized")]
    Finalized,
    /// The one handle was already transferred to its host owner.
    #[error("child stop handle already transferred")]
    Transferred,
    /// This platform has no exact-child-identity stop (Linux pidfd only).
    #[error("exact child stop handle unsupported on this platform")]
    UnsupportedPlatform,
    /// The exact identity could not be opened.
    #[error("exact child stop handle unavailable: {0}")]
    Unavailable(String),
}

/// Exact stop capability for one spawned child: the sole owned pidfd, moved
/// from the bridge to the host owner. It holds no reference to the bridge.
#[derive(Debug)]
pub struct ChildStopHandle {
    #[cfg(target_os = "linux")]
    pidfd: std::os::fd::OwnedFd,
}

impl ChildStopHandle {
    /// SIGKILL the exact child. `ESRCH` means the exact child is no longer
    /// signalable; it is never proof of reap, which the bridge still owns.
    pub fn stop(&self) -> std::io::Result<()> {
        #[cfg(target_os = "linux")]
        {
            rustix::process::pidfd_send_signal(&self.pidfd, rustix::process::Signal::KILL)
                .map_err(Into::into)
        }
        #[cfg(not(target_os = "linux"))]
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }
}

/// Open the exact stop identity for a freshly spawned, still-unreaped child.
fn open_child_stop(
    child: &BridgeChild,
    child_pid: u32,
) -> Result<ChildStopHandle, ChildStopRefusal> {
    if matches!(child, BridgeChild::Container(_, _)) {
        return Err(ChildStopRefusal::Container);
    }
    #[cfg(target_os = "linux")]
    {
        let pid = i32::try_from(child_pid)
            .ok()
            .and_then(rustix::process::Pid::from_raw)
            .ok_or_else(|| ChildStopRefusal::Unavailable("invalid child pid".into()))?;
        let pidfd = rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty())
            .map_err(|errno| ChildStopRefusal::Unavailable(format!("pidfd_open: {errno}")))?;
        Ok(ChildStopHandle { pidfd })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = child_pid;
        Err(ChildStopRefusal::UnsupportedPlatform)
    }
}

#[cfg(target_os = "linux")]
impl SpawnedBridge {
    /// Consume the native child's one-shot cgroup resource downgrade, if any.
    pub fn take_resource_downgrade(&mut self) -> Option<String> {
        self.child.as_mut()?.take_resource_downgrade()
    }
}

impl SpawnedBridge {
    /// Move the stop handle out of this bridge, once, to the live-session owner.
    ///
    /// The handle is a pidfd opened by `assemble_bridge` while the child was
    /// still unreaped and owned here, so it names that exact process and can
    /// never retarget a recycled PID. A stop attempt never reaps, tears down a
    /// T3 container, or consumes bridge custody. Refused for T3 containers,
    /// after finalization or a prior transfer, and wherever exact pidfd identity is unavailable.
    pub fn take_child_stop_handle(&mut self) -> Result<ChildStopHandle, ChildStopRefusal> {
        std::mem::replace(&mut self.stop, Err(ChildStopRefusal::Transferred))
    }
}

impl SpawnedBridge {
    /// The OS PID of the spawned child. Carried into journaled rows for the AC6
    /// anti-theater proof (`child_pid != std::process::id()`).
    pub fn child_pid(&self) -> u32 {
        self.child_pid
    }

    /// The sender identity captured at spawn.
    pub fn from_spirit_id(&self) -> &str {
        &self.from_spirit_id
    }

    /// Observe a terminal child without turning its already-occurred fault into
    /// a planned kill. `Child` retains a reaped status for finalization.
    pub fn try_exit_cause(&mut self) -> Result<Option<ExitCause>, BridgeError> {
        let child = self
            .child
            .as_mut()
            .ok_or_else(|| BridgeError::Io("child already finalized".into()))?;
        group::try_wait(child.get())
            .map(|status| status.map(ExitCause::classify))
            .map_err(|error| BridgeError::Io(error.to_string()))
    }

    /// Kill a not-yet-reaped child through the shared T3 teardown coordinator.
    /// Does not reap: [`Self::wait_and_finalize`] still does.
    pub fn kill(&mut self) -> Result<(), BridgeError> {
        let deadline = std::time::Instant::now() + TEARDOWN_BUDGET;
        match self.child.as_mut().map(|child| child.kill(deadline)) {
            None | Some(Ok(())) => Ok(()),
            Some(Err(error)) if error.kind() == std::io::ErrorKind::InvalidInput => Ok(()),
            Some(Err(error)) => Err(BridgeError::Io(format!("kill: {error}"))),
        }
    }

    /// Report a kernel-observed sandbox enforcement on the audit channel; when it
    /// cannot be delivered (no channel, full, closed) the bridge journals the
    /// row the audit writer would have written (kind 8 `SandboxBlock`), so it is
    /// never silently lost and the escape consumer reads either path alike.
    #[cfg(unix)]
    fn report_sandbox_block(
        &self,
        journal: &TransparencyLogAdapter,
        spirit_pid: u32,
        audit: Option<&cap_audit::Sender>,
        attempted_syscall: String,
    ) {
        let event = cap_audit::CapAuditEvent::SandboxBlock {
            spirit_pid,
            attempted_syscall: attempted_syscall.clone(),
            sandbox_tier: self.sandbox_tier,
        };
        if let Some(audit) = audit {
            match audit.try_send(event) {
                Ok(()) => return,
                Err(error) => {
                    cap_audit::record_send_error(cap_audit::AuditDropSite::SandboxBlock, &error);
                }
            }
        }
        let _ = journal.insert_frame_event_with_sender(
            FrameKind::SandboxBlock,
            spirit_pid,
            &self.from_spirit_id,
            "",
            None,
            &format!("sandbox.block.{attempted_syscall}"),
            format!("tier={}", self.sandbox_tier.0).as_bytes(),
            FrameOrigin::Kernel,
        );
    }

    /// Transfer exclusive stdin ownership to a concurrent framed writer.
    pub fn take_frame_writer(&mut self) -> Result<FrameWriter, BridgeError> {
        self.stdin
            .take()
            .map(|stdin| FrameWriter {
                stdin,
                poisoned: false,
            })
            .ok_or_else(|| BridgeError::Io("bridge framed stdin already closed or taken".into()))
    }

    /// Poll opaque bodies/diagnostics while the owner also services its mailbox.
    /// Framing failures are terminal errors, not clean EOF or idle timeout. Once
    /// stdout reaches EOF the stream is closed to the owner: diagnostics still
    /// arriving are returned, and the first quiet `timeout` (or stderr EOF)
    /// yields [`BridgePoll::Closed`], even if a descendant holds stderr open.
    /// `timeout` is one deadline per call.
    pub fn poll_frame(&mut self, timeout: std::time::Duration) -> Result<BridgePoll, BridgeError> {
        let rx = self
            .rx
            .as_ref()
            .ok_or_else(|| BridgeError::Io("bridge receiver closed".into()))?;
        let mut deadline = std::time::Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let message = rx.recv_timeout(left).map_err(|error| match error {
                std::sync::mpsc::RecvTimeoutError::Timeout if !self.stdout_eof => BridgePoll::Idle,
                _ => BridgePoll::Closed,
            });
            match message {
                Ok(ReaderMsg::Line { stream, bytes, .. }) => {
                    return Ok(BridgePoll::Data(stream, bytes))
                }
                Ok(ReaderMsg::Eof { stream }) => {
                    if stream == SubStream::Stdout && !self.stdout_eof {
                        // Trailing diagnostics get one full quiet window.
                        self.stdout_eof = true;
                        deadline = std::time::Instant::now() + timeout;
                    }
                }
                Ok(ReaderMsg::FramingError { stream, error }) => {
                    return Err(BridgeError::Io(format!("{stream:?} framing: {error}")))
                }
                Err(outcome) => return Ok(outcome),
            }
        }
    }

    /// Drain both child streams to the Transparency Log until EOF on both,
    /// emitting one `FrameKind::CliSubprocessOutput = 21` row per line via the
    /// real `insert_frame_event_with_sender` (which redacts + I2-guards the
    /// payload). Blocks until the child closes both streams. For a long-lived
    /// streaming CLI the caller runs this on a dedicated thread; the founder-loop
    /// fixture is short-lived so the demo pumps inline.
    ///
    /// A process outside the child's group (one that called `setsid`, or a container runtime's own helper) may hold
    /// the streams open after the child exited: the pump then stops at [`HELD_PIPE_QUIET`] or [`HELD_PIPE_LIMIT`].
    pub fn pump_to_journal(
        &mut self,
        journal: &TransparencyLogAdapter,
        spirit_pid: u32,
        to_spirit_id: &str,
        cli_name: &str,
        intent_lineage: &[String],
    ) -> PumpOutcome {
        let mut out = PumpOutcome::default();
        let mut eofs = 0u8;
        let rx = self
            .rx
            .as_ref()
            .expect("pump_to_journal: rx already taken (double-pump?)");
        let tick = std::time::Duration::from_millis(100);
        let mut checked = std::time::Instant::now();
        let (mut heard, mut exited) = (checked, None);
        while eofs < 2 {
            // A leader that exited while a descendant holds the pipes: its group dies. On elapsed
            // time, not on silence, or a descendant that keeps writing would keep itself alive.
            if checked.elapsed() >= tick {
                checked = std::time::Instant::now();
                if let Some(child) = self.child.as_mut() {
                    if group::reap_group(child.get(), false, false) == Some(true) {
                        exited.get_or_insert(checked);
                    }
                }
            }
            if exited.is_some_and(|at: std::time::Instant| {
                at.max(heard).elapsed() >= HELD_PIPE_QUIET || at.elapsed() >= HELD_PIPE_LIMIT
            }) {
                eprintln!("cli_wrapper: '{cli_name}' exited and another process holds its output open; reading stops");
                break;
            }
            let message = rx.recv_timeout(tick);
            if message.is_ok() {
                heard = std::time::Instant::now();
            }
            match message {
                Ok(ReaderMsg::Line {
                    stream,
                    line_no,
                    bytes,
                }) => {
                    match stream {
                        SubStream::Stdout => out.stdout_lines += 1,
                        SubStream::Stderr => {
                            out.stderr_lines += 1;
                            #[cfg(unix)]
                            if self.sandbox_tier == SandboxTier::T3 {
                                const MARKER: &[u8] = b"maos-sandbox-block: ";
                                if let Some(what) = bytes.strip_prefix(MARKER) {
                                    let policy = CorpusBackedRedactionPolicy::new();
                                    let redacted = policy.redact(what);
                                    self.report_sandbox_block(
                                        journal,
                                        spirit_pid,
                                        None,
                                        String::from_utf8_lossy(&redacted).into_owned(),
                                    );
                                }
                            }
                        }
                    }
                    // The line bytes may be non-UTF8 or carry a secret; the TL
                    // redaction scrubber runs on the full payload at insert.
                    let line_str = String::from_utf8_lossy(&bytes);
                    let payload = serde_json::json!({
                        "cli": cli_name,
                        "stream": stream.as_str(),
                        "line": line_str,
                        "line_no": line_no,
                        "child_pid": self.child_pid,
                        "intent_lineage": intent_lineage,
                    });
                    // I2 write-or-panic: insert_frame_event_with_sender returns
                    // LogBeforeDeliver (not Result) — it panics on write failure.
                    // The journal_failures counter stays 0 under I2 but exists for
                    // future non-panic journal backends.
                    let _ = journal.insert_frame_event_with_sender(
                        FrameKind::CliSubprocessOutput,
                        spirit_pid,
                        &self.from_spirit_id,
                        to_spirit_id,
                        None,
                        "cli.subprocess.output",
                        payload.to_string().as_bytes(),
                        FrameOrigin::Kernel,
                    );
                }
                Ok(ReaderMsg::Eof { .. }) => {
                    eofs += 1;
                }
                Ok(ReaderMsg::FramingError { stream, error }) => {
                    eprintln!("cli_wrapper: framing error on {stream:?}: {error}");
                    eofs += 1;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => break, // both readers gone
            }
        }
        out.dropped = self.dropped.load(std::sync::atomic::Ordering::Relaxed);
        out
    }

    /// Wait for the child to exit, classify the cause (ADR-022: signal-death vs
    /// exit-code death disambiguated), journal a `FrameKind::CapabilityInvocation`
    /// exit row, then invoke the caller-supplied revoke closure (the composition
    /// root revokes the `Scope::CliSubprocessSpawn` cap-token with
    /// `RevokeReason::CliSubprocessExit{exit_code}` — cap-policy is NOT in this
    /// bridge). Reaps the zombie (no `<defunct>`).
    pub fn wait_and_finalize<F>(
        &mut self,
        journal: &TransparencyLogAdapter,
        spirit_pid: u32,
        audit: Option<&cap_audit::Sender>,
        revoke_on_exit: F,
    ) -> BridgeExit
    where
        F: FnOnce(Option<i32>),
    {
        let cause = match self.child.as_mut() {
            Some(child) => match group::wait(child.get()) {
                Ok(status) => ExitCause::classify(status),
                Err(_) => ExitCause::Unknown,
            },
            None => ExitCause::Unknown,
        };
        // Read the cgroup's OOM count while the guard still owns the directory.
        #[cfg(target_os = "linux")]
        let oom_kills = self
            .child
            .as_ref()
            .and_then(BridgeChild::cgroup_path)
            .map_or(0, cgroup_oom_kills);
        // T3: one absolute deadline covers the pre-removal snapshot and CID
        // teardown. A capped follower records unavailable locally without
        // freezing or extending the shared snapshot.
        let terminal_deadline = std::time::Instant::now() + TEARDOWN_BUDGET;
        let container = self.child.as_ref().and_then(|child| match child {
            BridgeChild::Container(guard, _) => {
                let terminal = guard.terminal();
                let facts = terminal.facts_capped(terminal_deadline);
                let verdict = guard.teardown(terminal_deadline);
                Some((facts, verdict))
            }
            _ => None,
        });
        // The child is now reaped (wait consumed it). Mark consumed so Drop does
        // not double-wait.
        self.child = None;
        self.stop = Err(ChildStopRefusal::Finalized);

        #[cfg(unix)]
        if self.sandbox_tier == SandboxTier::T2
            && cause
                == (ExitCause::Signaled {
                    signal: libc::SIGSYS,
                })
        {
            self.report_sandbox_block(
                journal,
                spirit_pid,
                audit,
                "seccomp-kill-process (SIGSYS; syscall number unavailable)".into(),
            );
        }
        #[cfg(target_os = "linux")]
        if self.sandbox_tier == SandboxTier::T2 && oom_kills > 0 {
            self.report_sandbox_block(
                journal,
                spirit_pid,
                audit,
                format!("resource-cap: cgroup memory.max oom_kill x{oom_kills}"),
            );
        }

        let mut payload = serde_json::json!({
            "event": "cli_subprocess_exit",
            "cli_child_pid": self.child_pid,
            "exit_cause": cause.describe(),
            "is_crash": cause.is_crash(),
        });
        if let Some((facts, verdict)) = &container {
            payload["container"] = serde_json::json!(
                maos_domain::sandbox::ContainerExitRecord::new(facts, *verdict)
            );
        }
        let _ = journal.insert_frame_event_with_sender(
            FrameKind::CapabilityInvocation,
            spirit_pid,
            &self.from_spirit_id,
            "",
            None,
            "cli.subprocess.exit",
            payload.to_string().as_bytes(),
            FrameOrigin::Kernel,
        );

        revoke_on_exit(cause.exit_code());

        BridgeExit {
            cause,
            child_pid: self.child_pid,
            container,
        }
    }

    /// Bench/test support — write a raw line (newline appended) to the child's
    /// stdin. Used by the J1 measurement to drive a request→response round-trip
    /// through the real bridge framing path (AC4). Returns the underlying I/O
    /// error if stdin is closed.
    pub fn write_stdin_line(&mut self, line: &[u8]) -> std::io::Result<()> {
        match self.stdin.as_mut() {
            Some(stdin) => {
                stdin.write_all(line)?;
                stdin.write_all(b"\n")?;
                stdin.flush()
            }
            None => Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "bridge stdin already closed",
            )),
        }
    }

    /// Bench/test support — block for the next framed line from the reader
    /// thread, WITHOUT journaling it. Returns `None` on EOF/disconnect. Used by
    /// the J1 measurement to isolate the bridge IPC overhead from SQLite writes.
    pub fn recv_line(&mut self) -> Option<(SubStream, Vec<u8>)> {
        let rx = self.rx.as_ref().expect("recv_line: rx already taken");
        loop {
            match rx.recv() {
                Ok(ReaderMsg::Line { stream, bytes, .. }) => return Some((stream, bytes)),
                Ok(ReaderMsg::Eof { .. }) => continue,
                Ok(ReaderMsg::FramingError { .. }) => continue,
                Err(_) => return None,
            }
        }
    }

    /// `on_pause` lifecycle hook, keyed on `posture.control_channel`.
    pub fn on_pause(&mut self) -> Result<(), BridgeError> {
        self.control("pause")
    }

    /// `on_resume` lifecycle hook, keyed on `posture.control_channel`.
    pub fn on_resume(&mut self) -> Result<(), BridgeError> {
        self.control("resume")
    }

    fn control(&mut self, verb: &str) -> Result<(), BridgeError> {
        match self.control_channel {
            CliWrapperControlChannel::StdinCommands => {
                if let Some(stdin) = self.stdin.as_mut() {
                    let line = format!("{{\"control\":\"{verb}\"}}\n");
                    stdin
                        .write_all(line.as_bytes())
                        .map_err(|e| BridgeError::Io(format!("control write: {e}")))?;
                    stdin
                        .flush()
                        .map_err(|e| BridgeError::Io(format!("control flush: {e}")))?;
                    Ok(())
                } else {
                    Err(BridgeError::ControlUnsupported(
                        self.control_channel,
                        "stdin already closed".into(),
                    ))
                }
            }
            // SIGSTOP/SIGCONT pause/resume require `libc::kill`, which is
            // `unsafe` and excluded by this crate's `#![forbid(unsafe_code)]`.
            // For short-lived founder-loop fixtures pause/resume are no-ops; a
            // live long-running agent CLI uses the container-control path (the
            // T3 runtime's `stop`/`pause` subcommands) — wired but documented
            // as best-effort at v0.9, NOT silently claimed-as-done.
            CliWrapperControlChannel::Signals | CliWrapperControlChannel::NamedPipe => {
                eprintln!(
                    "cli bridge: {verb} on {:?} channel is a documented v0.9 no-op \
                     (signal/named-pipe pause-resume deferred to the container-control path)",
                    self.control_channel
                );
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// `on_unload` lifecycle hook: dispatch the shutdown per `control_channel`,
    /// close stdin (stream EOF), and kill+reap the child if still alive.
    pub fn on_unload(&mut self) -> Result<(), BridgeError> {
        // Send an in-band shutdown for stdin-based channels first.
        if matches!(
            self.control_channel,
            CliWrapperControlChannel::StdinCommands | CliWrapperControlChannel::NamedPipe
        ) {
            if let Some(stdin) = self.stdin.as_mut() {
                let _ = stdin.write_all(b"{\"control\":\"unload\"}\n");
                let _ = stdin.flush();
            }
        }
        // Close stdin before routing termination through the child abstraction.
        let _ = self.shutdown_signal;
        self.stdin = None;
        let deadline = std::time::Instant::now() + TEARDOWN_BUDGET;
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill(deadline);
            let _ = child.get().wait();
        }
        self.child = None;
        Ok(())
    }
}
impl Drop for SpawnedBridge {
    fn drop(&mut self) {
        // Defined drop/shutdown order (AC1 pinned seam): close stdin, kill+reap
        // the child (no `<defunct>` zombie), then drop the receiver (unblocking
        // any `Block`ed reader), then join the readers. A reader whose pipe a
        // process outside the child's group holds open is left to end with it.
        self.stdin = None;
        let deadline = std::time::Instant::now() + TEARDOWN_BUDGET;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill(deadline);
            let _ = child.get().wait();
        }
        // Drop the receiver first so any `Block`ed reader send returns Err and
        // the thread exits, then join. This MUST happen before joining — without
        // it, a reader blocked on tx.send() (channel full) deadlocks forever.
        self.rx.take();
        let until = std::time::Instant::now() + HELD_PIPE_QUIET;
        for handle in self.readers.drain(..) {
            while !handle.is_finished() && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            if handle.is_finished() {
                let _ = handle.join();
            }
        }
    }
}

// ────────────────────────────────────────────────────────────────────────────
// Story 8.12 AC1/AC6 — recovery state-machine executor.
// ────────────────────────────────────────────────────────────────────────────

/// Outcome of executing a recovery decision (AC1/AC6). The executor *executes*
/// the decision from [`super::lifecycle::handle_subprocess_death`]; it never
/// re-derives policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryOutcome {
    /// Respawned a fresh child. `transfer_context` is ALWAYS false — `RespawnFresh`
    /// carries NO prior context (AC6 negative assertion).
    Respawned {
        attempt: u32,
        transfer_context: bool,
    },
    /// Escalated to the supervisor: journaled + surfaced, NOT silently
    /// loop-respawned. Reached either by `recovery_policy = escalate` or by the
    /// respawn-attempt bound (AC6).
    Escalated {
        reason: &'static str,
        exit_code: Option<i32>,
    },
}

/// Execute the recovery decision for an observed subprocess death (AC1/AC6).
///
/// `decision` is the value [`super::lifecycle::handle_subprocess_death`] returned
/// — the executor consumes it, it does not re-derive policy. `attempt` is the
/// number of respawns already performed; `max_attempts` bounds the respawn loop
/// (reaching it routes to `Escalate` — an unbounded respawn loop is a missing
/// requirement, so the bound is mandatory). `respawn` performs a single fresh
/// respawn and must NOT transfer context.
pub fn execute_recovery<F>(
    decision: super::lifecycle::RecoveryAction,
    attempt: u32,
    max_attempts: u32,
    mut respawn: F,
) -> Result<RecoveryOutcome, BridgeError>
where
    F: FnMut() -> Result<(), BridgeError>,
{
    use super::lifecycle::RecoveryAction;
    match decision {
        // FORK C: RespawnWithContext is deferred — fail loud, never downgrade.
        RecoveryAction::Respawn {
            transfer_context: true,
            ..
        } => Err(BridgeError::RespawnWithContextUnsupported),
        RecoveryAction::Respawn {
            transfer_context: false,
            exit_code,
        } => {
            if attempt >= max_attempts {
                Ok(RecoveryOutcome::Escalated {
                    reason: "respawn-attempt bound reached",
                    exit_code,
                })
            } else {
                respawn()?;
                Ok(RecoveryOutcome::Respawned {
                    attempt: attempt + 1,
                    transfer_context: false,
                })
            }
        }
        RecoveryAction::Escalate { exit_code } => Ok(RecoveryOutcome::Escalated {
            reason: "recovery_policy=escalate",
            exit_code,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argv_prefix_hash_empty_is_stable() {
        let h1 = argv_prefix_hash(&[]);
        let h2 = argv_prefix_hash(&[]);
        assert_eq!(h1, h2);
    }

    #[test]
    fn argv_prefix_hash_differs_with_args() {
        let h1 = argv_prefix_hash(&["code".to_string()]);
        let h2 = argv_prefix_hash(&["chat".to_string()]);
        assert_ne!(h1, h2);
    }

    #[test]
    fn argv_prefix_hash_deterministic() {
        let args = vec!["code".to_string(), "--verbose".to_string()];
        let h1 = argv_prefix_hash(&args);
        let h2 = argv_prefix_hash(&args);
        assert_eq!(h1, h2);
    }

    // ── ExitCause / ADR-022 crash classification ──

    #[test]
    fn exit_zero_is_not_a_crash() {
        assert!(!ExitCause::Exited { code: 0 }.is_crash());
    }

    #[test]
    fn exit_nonzero_is_a_crash() {
        assert!(ExitCause::Exited { code: 1 }.is_crash());
        assert_eq!(ExitCause::Exited { code: 1 }.exit_code(), Some(1));
    }

    #[test]
    fn signal_death_is_a_crash_and_has_no_exit_code() {
        let c = ExitCause::Signaled { signal: 9 };
        assert!(c.is_crash());
        assert_eq!(c.exit_code(), None);
    }

    // ── recovery executor ──

    #[test]
    fn respawn_with_context_fails_loud() {
        let decision = super::super::lifecycle::RecoveryAction::Respawn {
            transfer_context: true,
            exit_code: Some(1),
        };
        let r = execute_recovery(decision, 0, 3, || Ok(()));
        assert_eq!(r, Err(BridgeError::RespawnWithContextUnsupported));
    }

    #[test]
    fn respawn_fresh_carries_no_context() {
        let decision = super::super::lifecycle::RecoveryAction::Respawn {
            transfer_context: false,
            exit_code: Some(1),
        };
        let mut spawned = 0;
        let r = execute_recovery(decision, 0, 3, || {
            spawned += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(
            r,
            RecoveryOutcome::Respawned {
                attempt: 1,
                transfer_context: false
            }
        );
        assert_eq!(spawned, 1);
    }

    #[test]
    fn respawn_bound_routes_to_escalate() {
        let decision = super::super::lifecycle::RecoveryAction::Respawn {
            transfer_context: false,
            exit_code: Some(1),
        };
        // attempt == max_attempts → escalate, no respawn.
        let mut spawned = 0;
        let r = execute_recovery(decision, 3, 3, || {
            spawned += 1;
            Ok(())
        })
        .unwrap();
        assert!(matches!(r, RecoveryOutcome::Escalated { .. }));
        assert_eq!(spawned, 0, "bound reached → no respawn");
    }

    #[test]
    fn escalate_policy_does_not_respawn() {
        let decision = super::super::lifecycle::RecoveryAction::Escalate { exit_code: Some(2) };
        let mut spawned = 0;
        let r = execute_recovery(decision, 0, 3, || {
            spawned += 1;
            Ok(())
        })
        .unwrap();
        assert!(matches!(r, RecoveryOutcome::Escalated { .. }));
        assert_eq!(spawned, 0);
    }

    // ── newline framing ──

    #[test]
    fn newline_framing_strips_crlf() {
        let data = b"alpha\r\nbeta\ngamma";
        let mut r = std::io::BufReader::new(&data[..]);
        assert_eq!(
            read_newline_delimited(&mut r).unwrap(),
            Some(b"alpha".to_vec())
        );
        assert_eq!(
            read_newline_delimited(&mut r).unwrap(),
            Some(b"beta".to_vec())
        );
        assert_eq!(
            read_newline_delimited(&mut r).unwrap(),
            Some(b"gamma".to_vec())
        );
        assert_eq!(read_newline_delimited(&mut r).unwrap(), None);
    }

    /// P-6: Drop-without-pump must NOT deadlock when the child has filled the
    /// bounded channel. The fix (self.rx.take() before join) prevents the reader
    /// thread from blocking on a full channel whose receiver is still alive.
    #[test]
    fn drop_without_pump_does_not_deadlock() {
        use std::io::Write;
        use std::process::{Command, Stdio};
        use std::time::Duration;

        let mut child = Command::new("/bin/sh")
            .arg("-c")
            .arg("yes | head -n 200")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn sh");
        let stdout = child.stdout.take().expect("stdout");
        let stderr = child.stderr.take().expect("stderr");
        let child_pid = child.id();
        let (tx, rx) = std::sync::mpsc::sync_channel::<ReaderMsg>(8); // small channel
        let dropped = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let out_handle = std::thread::spawn({
            let dropped = dropped.clone();
            move || {
                run_reader(
                    BufReader::new(stdout),
                    SubStream::Stdout,
                    CliWrapperStdioShape::NdjsonOverStdio,
                    tx,
                    Backpressure::Block,
                    dropped,
                )
            }
        });
        let err_handle = std::thread::spawn({
            let dropped = dropped.clone();
            move || {
                let (tx2, _rx2) = std::sync::mpsc::sync_channel::<ReaderMsg>(1);
                run_reader(
                    BufReader::new(stderr),
                    SubStream::Stderr,
                    CliWrapperStdioShape::NdjsonOverStdio,
                    tx2,
                    Backpressure::Block,
                    dropped,
                )
            }
        });

        // Build a minimal SpawnedBridge without calling spawn_and_bridge
        let bridge = SpawnedBridge {
            child: Some(BridgeChild::Plain(child)),
            stdin: None,
            readers: vec![out_handle],
            rx: Some(rx),
            child_pid,
            from_spirit_id: "test".to_string(),
            control_channel: CliWrapperControlChannel::Signals,
            shutdown_signal: None,
            dropped,
            sandbox_tier: SandboxTier::T0,
            stop: Err(ChildStopRefusal::Unavailable("test bridge".into())),
            stdout_eof: false,
        };

        // Drop without ever calling pump_to_journal. The channel may be full.
        // Before the fix, this would deadlock if the reader blocked on tx.send().
        let start = std::time::Instant::now();
        drop(bridge);
        let _ = err_handle.join();
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "Drop without pump took {:?} — likely deadlocked",
            start.elapsed()
        );
    }

    /// Regression (J1 live codex): a worker driven by `Signals` is NOT fed via
    /// stdin, so the bridge must close the child's stdin. Otherwise a CLI that
    /// reads stdin-until-EOF (`codex exec`) deadlocks — it blocks reading stdin
    /// while the bridge blocks reading its output. The hermetic fixture never
    /// read stdin, so this stayed invisible through T1–T5. Here a REAL `cat`
    /// blocks on stdin then echoes: it can only reach the echo if the bridge sent
    /// EOF by closing stdin. (`StdinCommands` keeps stdin — the J1 bench drives it
    /// via `write_stdin_line`; not closed here.)
    #[test]
    fn signals_control_closes_worker_stdin_so_a_stdin_reader_proceeds() {
        let argv_prefix = vec!["-c".to_string(), "cat >/dev/null; echo done".to_string()];
        let spec = BridgeSpawnSpec {
            program: "/bin/sh".to_string(),
            sandbox: SandboxSpec::new_for_test(SandboxTier::T0),
            expected_argv_prefix_hash: argv_prefix_hash(&argv_prefix),
            argv_prefix,
            task_args: vec![],
            from_spirit_id: "worker".to_string(),
            stdio_shape: CliWrapperStdioShape::NdjsonOverStdio,
            control_channel: CliWrapperControlChannel::Signals,
            shutdown_signal: None,
            channel_capacity: 8,
            backpressure: Backpressure::Block,
            env: vec![],
            t3: None,
        };
        let mut bridge = spawn_and_bridge(spec).expect("spawn /bin/sh");

        // The bridge closed the worker's stdin (Signals) → it is gone.
        assert!(
            bridge.write_stdin_line(b"x").is_err(),
            "a Signals worker's stdin must be closed so a stdin-reading CLI gets EOF"
        );

        // And `cat` actually reached `echo done` — proof it received EOF and did
        // not deadlock. Before the fix, stdin stayed open, `cat` blocked forever,
        // and `done` never arrived.
        let line = bridge.recv_line();
        assert!(
            matches!(&line, Some((SubStream::Stdout, b)) if b == b"done"),
            "expected 'done' after EOF-driven completion, got {line:?}"
        );
    }
}
