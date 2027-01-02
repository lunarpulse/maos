#![cfg(all(target_os = "linux", unix))]
#![forbid(unsafe_code)]

//! Story 42.2 (E42-REQ-02a, 02b, 02f, 02g) — the primitives of a stop, each timed alone.
//!
//! The spike that runs before any stop bound is declared (spine SQ-1). It times seven primitives:
//! the token refusal, the socket cancel, the process-group kill, the cgroup kill, the container
//! runtime kill, a pidfd signal of the direct child and the fsync pair of a hold write. Each is timed
//! from the call to the OBSERVED EFFECT (a peer's EOF, the last process of a tree gone, the
//! container's client exited, the first refused re-check, the renamed hold durable), never to the
//! call's return.
//!
//! The harness lives in `maos-bin` because it needs `maos-bin` (`QuarantineGate`) and
//! `maos-kernel-core` (the capability registry); `maos-bench` cannot depend on `maos-bin`. It
//! changes no production path and declares no bound.
//!
//! Only a hosted CI runner's numbers count. The committed page and samples come from one run of
//! `.github/workflows/e42-spike.yml`; a run anywhere else writes `smoke: true` in its header and the
//! report (`scripts/e42-spike-report.py`) refuses it.
//!
//! Order of a run (INV-5, closed on undecidable):
//! 1. Runner facts first (E42-REQ-02g): a container kill, a delegated cgroup and a pidfd must each
//!    WORK on this runner (a live try, not a file test). If one does not, nothing is timed, no
//!    sample file is written, the options for the operator are printed and the run fails.
//! 2. Samples, one of every primitive per round (so runner drift spreads over all of them).
//! 3. Clock check (E42-REQ-02f): every timestamp carries its clock id, and one that is not the
//!    harness's clock refuses the whole run.
//!
//! Run (a low count to a temp file is a smoke; its numbers are discarded):
//! `E42_SPIKE_SMOKE=1 E42_SPIKE_SAMPLES=5 E42_SPIKE_OUT=/tmp/e42.jsonl \
//!   cargo test -p maos-bin --test stop_primitives_42_2 -- --ignored --nocapture`
//!
//! Environment: `E42_SPIKE_OUT` (required), `E42_SPIKE_SAMPLES` (default 300; under 299 needs
//! `E42_SPIKE_SMOKE=1`), `E42_SPIKE_SMOKE=1` (allows a non-hosted runner, a low count and
//! `E42_SPIKE_SKIP=<primitive>,…`), `E42_CONTAINER_RUNTIME` (default `docker`), `E42_CONTAINER_IMAGE`
//! (default `docker.io/library/alpine:3.20`), `E42_SPIKE_PLANT=wrong-clock` (a planted red: one
//! primitive's sink stamps on another clock; the run must be refused).

use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use maos_bin::quarantine::{Hold, QuarantineGate};
use maos_domain::invariants::i1::{CapabilityToken, IntentClass, Scope};
use maos_domain::invariants::i9::SandboxTier;
use maos_domain::ports::mcp::{CallId, CallScope, SocketCloser};
use maos_kernel_core::capability::cap_policy::decision::TrustTier;
use maos_kernel_core::capability::cap_policy::{
    ManifestCapabilityScope, PolicyTable, PolicyTableInner,
};
use maos_kernel_core::capability::cap_quota::{CapQuotaTracker, IssuanceQuota};
use maos_kernel_core::capability::cap_tokens::{init_monotonic_base, Ed25519SigningKey};
use maos_kernel_core::capability::{cap_audit, CapabilityRegistryAdapter, WorkingMemoryStore};
use maos_kernel_core::iac::{IacBusAdapter, Mailbox, TransparencyLogAdapter};
use maos_kernel_core::security::RingCryptoProvider;
use maos_kernel_core::telemetry::{iac_rt::IacRtMetrics, TelemetryStreamAdapter};
use rustix::process::{kill_process_group, pidfd_open, pidfd_send_signal, Pid, PidfdFlags, Signal};

/// Fewest samples per primitive a run may publish: 299 all within a bound supports P99 at 95%
/// (contract D14).
const MIN_SAMPLES: usize = 299;
const DEFAULT_SAMPLES: usize = 300;
/// Iterations per primitive that are run and discarded first (page cache, thread pools, image).
const WARMUP: usize = 5;
/// The harness's clock. Every timestamp of a kept sample must carry exactly this id.
const CLOCK: &str = "CLOCK_MONOTONIC";
const WALL_CLOCK: &str = "CLOCK_REALTIME";
/// A primitive whose effect is not seen in this long failed; it is not a slow sample.
const EFFECT_WAIT: Duration = Duration::from_secs(20);

const PRIMITIVES: [&str; 7] = [
    "token_refusal",
    "socket_cancel",
    "group_kill",
    "cgroup_kill",
    "container_kill",
    "pidfd_signal",
    "hold_fsync_pair",
];

// ---------------------------------------------------------------------------------------------
// Clocks. A timestamp is a clock id and nanoseconds on it; a sink is what stamps the effect.
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Stamped {
    clock: &'static str,
    ns: u64,
}

/// What stamps an observed effect. The harness's own stamp is [`Monotonic`]; [`Wall`] exists only
/// so the planted red can show that a sink on another clock is refused.
trait Sink: Send + Sync {
    fn stamp(&self) -> Stamped;
}

static BASE: LazyLock<Instant> = LazyLock::new(Instant::now);

/// `Instant` is `CLOCK_MONOTONIC` on Linux; nanoseconds since the harness started.
struct Monotonic;

impl Sink for Monotonic {
    fn stamp(&self) -> Stamped {
        Stamped {
            clock: CLOCK,
            ns: u64::try_from(BASE.elapsed().as_nanos()).unwrap_or(u64::MAX),
        }
    }
}

/// The wall clock: steps and slews, so it is never a stop's clock.
struct Wall;

impl Sink for Wall {
    fn stamp(&self) -> Stamped {
        let ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
        Stamped {
            clock: WALL_CLOCK,
            ns,
        }
    }
}

#[derive(Clone, Debug)]
struct Sample {
    primitive: &'static str,
    index: usize,
    t0: Stamped,
    t1: Stamped,
    /// The whole iteration: setup, the stop, the wait for the effect, the cleanup.
    wall_ns: u64,
}

/// E42-REQ-02f — the run is refused when a timestamp is not on the harness's clock or the two
/// ends of a sample are on different clocks. Names the primitive and the clocks.
fn refuse_mixed_clocks(samples: &[Sample]) -> Result<(), String> {
    for sample in samples {
        for (end, stamp) in [("t0", sample.t0), ("t1", sample.t1)] {
            if stamp.clock != CLOCK {
                return Err(format!(
                    "clock_mismatch: primitive {} sample {}: {end} is on {} but the harness clock is {CLOCK}",
                    sample.primitive, sample.index, stamp.clock
                ));
            }
        }
        if sample.t1.ns < sample.t0.ns {
            return Err(format!(
                "clock_order: primitive {} sample {}: the effect was stamped before the call",
                sample.primitive, sample.index
            ));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Environment and runner facts (E42-REQ-02b, 02g).
// ---------------------------------------------------------------------------------------------

fn env_flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| v == "1")
}

fn smoke() -> bool {
    env_flag("E42_SPIKE_SMOKE")
}

fn skipped() -> Vec<String> {
    std::env::var("E42_SPIKE_SKIP")
        .map(|v| {
            v.split(',')
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn runtime() -> String {
    std::env::var("E42_CONTAINER_RUNTIME").unwrap_or_else(|_| "docker".into())
}

fn image() -> String {
    std::env::var("E42_CONTAINER_IMAGE").unwrap_or_else(|_| "docker.io/library/alpine:3.20".into())
}

fn command_text(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn file_text(path: &str) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|t| t.trim().to_owned())
}

/// `/sys/fs/cgroup/<path of this process's cgroup>` (cgroup v2 only).
fn own_cgroup() -> Result<PathBuf, String> {
    let text = std::fs::read_to_string("/proc/self/cgroup").map_err(|e| e.to_string())?;
    let line = text
        .lines()
        .find_map(|l| l.strip_prefix("0::"))
        .ok_or("no cgroup v2 line in /proc/self/cgroup")?;
    Ok(Path::new("/sys/fs/cgroup").join(line.trim_start_matches('/')))
}

struct Facts {
    json: serde_json::Value,
    /// What is missing: the primitive it blocks (a smoke may skip that one) and the text with the
    /// options the operator has.
    missing: Vec<(Option<&'static str>, String)>,
}

fn field(name: &str) -> serde_json::Value {
    std::env::var(name).map_or(serde_json::Value::Null, serde_json::Value::String)
}

/// The runner facts. Each of the three capabilities is tried for real: a fact that cannot be
/// established is a missing fact (INV-5).
fn runner_facts(samples: usize) -> Facts {
    let mut missing = Vec::new();

    let pidfd = match pidfd_open(
        Pid::from_raw(i32::try_from(std::process::id()).unwrap_or(1)).expect("own pid"),
        PidfdFlags::empty(),
    ) {
        Ok(_) => true,
        Err(error) => {
            missing.push((Some("pidfd_signal"), format!(
                "pidfd: pidfd_open of this process failed ({error}). Options: a runner image with a kernel of 5.3 or later; \
                 or accept a stop path that cannot signal the direct child race-free (the contract's `no_pidfd` case)."
            )));
            false
        }
    };

    let (cgroup_delegated, cgroup_path) = match cgroup_probe() {
        Ok(path) => (true, Some(path)),
        Err(error) => {
            missing.push((Some("cgroup_kill"), format!(
                "delegated cgroup: {error}. Options: run the job under `sudo systemd-run --scope -p Delegate=yes` with the \
                 scope handed to the runner user (the workflow does); or a self-hosted runner with a delegated cgroup; \
                 or drop the cgroup kill and time only the process group (the contract's group fallback)."
            )));
            (false, None)
        }
    };

    let rt = runtime();
    let (container_kill, runtime_version) = match container_probe(&rt) {
        Ok(version) => (true, Some(version)),
        Err(error) => {
            missing.push((Some("container_kill"), format!(
                "container kill: {error}. Options: install or start `{rt}` on the runner; or name another runtime in \
                 E42_CONTAINER_RUNTIME; or accept that the T3 class has no timed container kill."
            )));
            (false, None)
        }
    };

    let hosted = std::env::var("RUNNER_ENVIRONMENT").is_ok_and(|v| v == "github-hosted");
    if !hosted && !smoke() {
        missing.push((None,
            "runner class: RUNNER_ENVIRONMENT is not `github-hosted`, so this is not the isolated hosted runner the \
             operator named. Options: dispatch `.github/workflows/e42-spike.yml`; or set E42_SPIKE_SMOKE=1 for a smoke \
             whose numbers are discarded."
                .to_owned(),
        ));
    }

    let dir = std::env::temp_dir();
    let json = serde_json::json!({
        "kind": "runner",
        "harness": "stop_primitives_42_2",
        "clock": CLOCK,
        "smoke": smoke(),
        "samples_per_primitive": samples,
        "warmup": WARMUP,
        "skipped": skipped(),
        "runner_class": "ubuntu-24.04",
        "runner_environment": field("RUNNER_ENVIRONMENT"),
        "runner_os": field("RUNNER_OS"),
        "runner_arch": field("RUNNER_ARCH"),
        "image_os": field("ImageOS"),
        "image_version": field("ImageVersion"),
        "github_run_id": field("GITHUB_RUN_ID"),
        "github_sha": field("GITHUB_SHA"),
        "arch": std::env::consts::ARCH,
        "kernel": file_text("/proc/sys/kernel/osrelease"),
        "cpus": std::thread::available_parallelism().map(|n| n.get()).ok(),
        "cpu_model": std::fs::read_to_string("/proc/cpuinfo").ok().and_then(|t| {
            t.lines().find(|l| l.starts_with("model name")).and_then(|l| l.split(':').nth(1)).map(|s| s.trim().to_owned())
        }),
        "mem_total_kib": std::fs::read_to_string("/proc/meminfo").ok().and_then(|t| {
            t.lines().find(|l| l.starts_with("MemTotal")).and_then(|l| l.split_whitespace().nth(1)).and_then(|n| n.parse::<u64>().ok())
        }),
        "pidfd": pidfd,
        "cgroup_v2": Path::new("/sys/fs/cgroup/cgroup.controllers").exists(),
        "cgroup_delegated": cgroup_delegated,
        "cgroup_path": cgroup_path,
        "container_kill": container_kill,
        "container_runtime": rt,
        "container_runtime_version": runtime_version,
        "container_image": image(),
        "hold_dir_fs": command_text("stat", &["-f", "-c", "%T", &dir.display().to_string()]),
        "started_unix_s": SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
    });
    Facts { json, missing }
}

/// A cgroup this process may create under, move a process into and kill through `cgroup.kill`.
fn cgroup_probe() -> Result<String, String> {
    let own = own_cgroup()?;
    let probe = own.join(format!("e42-probe-{}", std::process::id()));
    std::fs::create_dir(&probe)
        .map_err(|e| format!("cannot create a cgroup under {}: {e}", own.display()))?;
    let result = (|| {
        let mut child = Command::new("sleep")
            .arg("60")
            .stdin(Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot spawn a probe process: {e}"))?;
        let moved = std::fs::write(probe.join("cgroup.procs"), child.id().to_string())
            .map_err(|e| format!("cannot move a process into {}: {e}", probe.display()));
        let killed = moved.and_then(|()| {
            std::fs::write(probe.join("cgroup.kill"), "1")
                .map_err(|e| format!("cannot write cgroup.kill of {}: {e}", probe.display()))
        });
        if killed.is_err() {
            let _ = child.kill();
        }
        let _ = child.wait();
        killed
    })();
    remove_cgroup(&probe);
    result.map(|()| own.display().to_string())
}

fn remove_cgroup(path: &Path) {
    for _ in 0..200 {
        if std::fs::remove_dir(path).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    eprintln!("e42: could not remove {}", path.display());
}

/// The runtime starts a container, the container runs and the runtime reports its version.
fn container_probe(rt: &str) -> Result<String, String> {
    let version = command_text(rt, &["version", "--format", "{{.Server.Version}}"])
        .ok_or_else(|| format!("`{rt} version` did not answer"))?;
    let run = Command::new(rt)
        .args(["run", "--rm", &image(), "true"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run `{rt}`: {e}"))?;
    if !run.status.success() {
        return Err(format!(
            "`{rt} run {}` failed: {}",
            image(),
            String::from_utf8_lossy(&run.stderr).trim()
        ));
    }
    Ok(version)
}

// ---------------------------------------------------------------------------------------------
// Helpers shared by the process primitives.
// ---------------------------------------------------------------------------------------------

/// A thread blocked reading `stream` until it ends (EOF or error), stamping the moment. The
/// stream ends only when every process that holds the write end has exited.
fn eof_observer(
    mut stream: ChildStdout,
    sink: Arc<dyn Sink>,
) -> Result<JoinHandle<Stamped>, String> {
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        let _ = started_tx.send(());
        let mut buf = [0u8; 256];
        loop {
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
        sink.stamp()
    });
    started_rx
        .recv_timeout(EFFECT_WAIT)
        .map_err(|_| "the observer thread did not start".to_owned())?;
    // Let it block in `read` before the stop is sent.
    std::thread::sleep(Duration::from_millis(2));
    Ok(handle)
}

fn join_stamp(handle: JoinHandle<Stamped>, what: &str) -> Result<Stamped, String> {
    let deadline = Instant::now() + EFFECT_WAIT;
    while !handle.is_finished() {
        if Instant::now() > deadline {
            return Err(format!(
                "{what}: the effect was not seen within {EFFECT_WAIT:?}"
            ));
        }
        std::thread::sleep(Duration::from_micros(200));
    }
    handle
        .join()
        .map_err(|_| format!("{what}: the observer panicked"))
}

fn read_ready(stdout: ChildStdout) -> Result<ChildStdout, String> {
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|e| format!("reading the ready line: {e}"))?;
    if line.trim() != "ready" {
        return Err(format!("the tree did not say ready (read {line:?})"));
    }
    Ok(reader.into_inner())
}

fn pid_of(child: &Child) -> Pid {
    Pid::from_raw(i32::try_from(child.id()).expect("pid fits")).expect("a child pid is not 0")
}

/// A shell that forks two sleepers and then becomes a third, printing `ready` once all exist. With
/// `gate`, it first waits for a line on stdin so the caller can move it into a cgroup before it forks.
fn tree_script(gate: bool) -> String {
    let wait = if gate { "read x; " } else { "" };
    format!("{wait}sleep 1000 & sleep 1000 & echo ready; exec sleep 1000")
}

// ---------------------------------------------------------------------------------------------
// The primitives. Each returns the call's stamp and the effect's stamp.
// ---------------------------------------------------------------------------------------------

struct World {
    sink: Arc<dyn Sink>,
    /// The sink the socket-cancel primitive uses (the planted red swaps it).
    socket_sink: Arc<dyn Sink>,
    capability: Arc<CapabilityRegistryAdapter>,
    gate: QuarantineGate,
    hold_dir: tempfile::TempDir,
    listener: TcpListener,
    cgroup_parent: Option<PathBuf>,
    token_pid_base: u32,
}

impl World {
    fn new(total_iterations: usize, plant_wrong_clock: bool) -> Self {
        init_monotonic_base();
        let token_pid_base = 100_000;
        let policy = Arc::new(PolicyTable::new());
        let mut inner = PolicyTableInner::default();
        for i in 0..total_iterations {
            inner.manifest_scopes.insert(
                token_pid_base + u32::try_from(i).expect("iterations fit"),
                ManifestCapabilityScope {
                    scopes: vec![Scope::ProviderInfer {
                        provider: "spike".into(),
                    }],
                    declared_tier: SandboxTier(0),
                    trust_tier: TrustTier::Verified,
                },
            );
        }
        policy.update(inner);
        let (audit_tx, mut audit_rx) = cap_audit::channel();
        std::thread::spawn(move || while audit_rx.blocking_recv().is_some() {});
        let capability = Arc::new(CapabilityRegistryAdapter::new(
            Arc::new(RingCryptoProvider),
            Ed25519SigningKey::new([0x42; 32]),
            0x4202,
            policy,
            audit_tx,
            CapQuotaTracker::with_quota(IssuanceQuota {
                budget_per_window: 50_000_000,
                window: Duration::from_secs(60),
            }),
            Arc::new(WorkingMemoryStore::new()),
            Arc::new(TelemetryStreamAdapter::default()),
        ));
        let tl = Arc::new(TransparencyLogAdapter::open_in_memory(0x4202));
        let iac = Arc::new(IacBusAdapter::new(
            Arc::new(Mailbox::new(Arc::new(IacRtMetrics::new()))),
            Arc::clone(&tl),
        ));
        let hold_dir = tempfile::tempdir().expect("a hold directory");
        let gate = QuarantineGate::open(
            Some(hold_dir.path().join("quarantine/holds.json")),
            Arc::clone(&capability),
            iac,
            tl,
        )
        .expect("the hold store opens");
        let monotonic: Arc<dyn Sink> = Arc::new(Monotonic);
        Self {
            socket_sink: if plant_wrong_clock {
                Arc::new(Wall)
            } else {
                Arc::clone(&monotonic)
            },
            sink: monotonic,
            capability,
            gate,
            hold_dir,
            listener: TcpListener::bind("127.0.0.1:0").expect("a loopback listener"),
            cgroup_parent: own_cgroup().ok(),
            token_pid_base,
        }
    }

    /// Token refusal: `revoke_all_for_pid` (the stop's revoke_authority step) to the first
    /// `recheck` of the token (the provider call's post-call check) that refuses, observed on a
    /// thread spinning on it.
    fn token_refusal(&self, i: usize) -> Result<(Stamped, Stamped), String> {
        let pid = self.token_pid_base + u32::try_from(i).expect("iterations fit");
        let token: CapabilityToken = self
            .capability
            .issue_with_mediation(
                pid,
                Scope::ProviderInfer {
                    provider: "spike".into(),
                },
                60,
                [0; 32],
                IntentClass::Standard,
            )
            .map_err(|e| format!("issuing the token: {e:?}"))?;
        let live = Arc::new(AtomicBool::new(false));
        let observer = {
            let (capability, sink, live) = (
                Arc::clone(&self.capability),
                Arc::clone(&self.sink),
                Arc::clone(&live),
            );
            std::thread::spawn(move || {
                let give_up = Instant::now() + EFFECT_WAIT;
                loop {
                    let refused = capability.recheck(&token).is_err();
                    live.store(true, Ordering::Release);
                    if refused || Instant::now() > give_up {
                        return (sink.stamp(), refused);
                    }
                    std::hint::spin_loop();
                }
            })
        };
        while !live.load(Ordering::Acquire) {
            std::hint::spin_loop();
        }
        std::thread::sleep(Duration::from_millis(1));
        let t0 = self.sink.stamp();
        let revoked = self.capability.revoke_all_for_pid(pid);
        let (t1, refused) = observer
            .join()
            .map_err(|_| "observer panicked".to_owned())?;
        if revoked == 0 || !refused {
            return Err(format!(
                "the token was not refused after revoke_all_for_pid (revoked {revoked}, refused {refused})"
            ));
        }
        Ok((t0, t1))
    }

    /// Socket cancel: `CallScope::cancel` with a registered socket to the peer's EOF.
    fn socket_cancel(&self, _i: usize) -> Result<(Stamped, Stamped), String> {
        struct Closer(TcpStream);
        impl SocketCloser for Closer {
            fn close(&mut self) {
                let _ = self.0.shutdown(Shutdown::Both);
            }
        }
        let addr = self.listener.local_addr().map_err(|e| e.to_string())?;
        let client = TcpStream::connect(addr).map_err(|e| e.to_string())?;
        let (mut peer, _) = self.listener.accept().map_err(|e| e.to_string())?;
        let scope = CallScope::new(
            Instant::now() + Duration::from_secs(3600),
            false,
            CallId::parse("01ARZ3NDEKTSV4RRFFQ69G5FAV").map_err(|_| "call id".to_owned())?,
        );
        let registration = scope
            .register_socket(Box::new(Closer(
                client.try_clone().map_err(|e| e.to_string())?,
            )))
            .map_err(|_| "the scope refused the socket".to_owned())?;
        let sink = Arc::clone(&self.socket_sink);
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let observer = std::thread::spawn(move || {
            let _ = started_tx.send(());
            let mut buf = [0u8; 16];
            loop {
                match peer.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            sink.stamp()
        });
        started_rx
            .recv_timeout(EFFECT_WAIT)
            .map_err(|_| "the observer thread did not start".to_owned())?;
        std::thread::sleep(Duration::from_millis(2));
        let t0 = self.sink.stamp();
        scope.cancel();
        let t1 = join_stamp(observer, "socket_cancel")?;
        drop(registration);
        drop(client);
        Ok((t0, t1))
    }

    /// Process-group kill: `kill(-pgid, SIGKILL)` of a three-process group to the last member's exit.
    fn group_kill(&self, _i: usize) -> Result<(Stamped, Stamped), String> {
        let mut child = Command::new("sh")
            .args(["-c", &tree_script(false)])
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let result = (|| {
            let stdout = read_ready(child.stdout.take().expect("piped"))?;
            let observer = eof_observer(stdout, Arc::clone(&self.sink))?;
            let t0 = self.sink.stamp();
            kill_process_group(pid_of(&child), Signal::KILL).map_err(|e| e.to_string())?;
            Ok((t0, join_stamp(observer, "group_kill")?))
        })();
        let _ = child.kill();
        let _ = child.wait();
        result
    }

    /// Cgroup kill: a write of `1` to `cgroup.kill` of a cgroup holding a three-process tree to the
    /// last member's exit.
    fn cgroup_kill(&self, i: usize) -> Result<(Stamped, Stamped), String> {
        let parent = self
            .cgroup_parent
            .as_ref()
            .ok_or("no cgroup v2 path for this process")?;
        let dir = parent.join(format!("e42-{}-{i}", std::process::id()));
        std::fs::create_dir(&dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
        let mut child = match Command::new("sh")
            .args(["-c", &tree_script(true)])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(error) => {
                remove_cgroup(&dir);
                return Err(error.to_string());
            }
        };
        let result = (|| {
            std::fs::write(dir.join("cgroup.procs"), child.id().to_string())
                .map_err(|e| format!("moving the child into {}: {e}", dir.display()))?;
            let mut gate = child.stdin.take().expect("piped");
            gate.write_all(b"\n").map_err(|e| e.to_string())?;
            drop(gate);
            let stdout = read_ready(child.stdout.take().expect("piped"))?;
            let observer = eof_observer(stdout, Arc::clone(&self.sink))?;
            let t0 = self.sink.stamp();
            std::fs::write(dir.join("cgroup.kill"), "1").map_err(|e| e.to_string())?;
            Ok((t0, join_stamp(observer, "cgroup_kill")?))
        })();
        let _ = child.kill();
        let _ = child.wait();
        remove_cgroup(&dir);
        result
    }

    /// Container runtime kill: `<runtime> kill <name>` (its process start included) to the exit of
    /// the attached `<runtime> run` client, which returns when the container has exited.
    fn container_kill(&self, i: usize) -> Result<(Stamped, Stamped), String> {
        let rt = runtime();
        let name = format!("e42-{}-{i}", std::process::id());
        let mut client = Command::new(&rt)
            .args([
                "run",
                "--name",
                &name,
                &image(),
                "sh",
                "-c",
                "echo ready; exec sleep 1000",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("{rt} run: {e}"))?;
        let result = (|| {
            let stdout = read_ready(client.stdout.take().expect("piped"))?;
            // The attached client's exit is the effect: wait for it on a thread of its own.
            let sink = Arc::clone(&self.sink);
            let (started_tx, started_rx) = std::sync::mpsc::channel();
            let observer = std::thread::spawn(move || {
                let _ = started_tx.send(());
                let _keep_open = stdout;
                let status = client.wait();
                (sink.stamp(), status.is_ok(), client)
            });
            started_rx
                .recv_timeout(EFFECT_WAIT)
                .map_err(|_| "the observer thread did not start".to_owned())?;
            std::thread::sleep(Duration::from_millis(2));
            let t0 = self.sink.stamp();
            let killed = Command::new(&rt)
                .args(["kill", &name])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map_err(|e| format!("{rt} kill: {e}"))?;
            if !killed.success() {
                return Err(format!("{rt} kill {name} failed: {killed}"));
            }
            let deadline = Instant::now() + EFFECT_WAIT;
            while !observer.is_finished() {
                if Instant::now() > deadline {
                    return Err("container_kill: the client did not exit".to_owned());
                }
                std::thread::sleep(Duration::from_micros(200));
            }
            let (t1, waited, _client) = observer
                .join()
                .map_err(|_| "observer panicked".to_owned())?;
            if !waited {
                return Err("waiting for the container client failed".to_owned());
            }
            Ok((t0, t1))
        })();
        let _ = Command::new(&rt)
            .args(["rm", "-f", &name])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        result
    }

    /// Pidfd signal: `pidfd_send_signal(SIGKILL)` of the direct child to its exit.
    fn pidfd_signal(&self, _i: usize) -> Result<(Stamped, Stamped), String> {
        let mut child = Command::new("sleep")
            .arg("1000")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let result = (|| {
            let pidfd =
                pidfd_open(pid_of(&child), PidfdFlags::empty()).map_err(|e| e.to_string())?;
            let stdout = child.stdout.take().expect("piped");
            let observer = eof_observer(stdout, Arc::clone(&self.sink))?;
            let t0 = self.sink.stamp();
            pidfd_send_signal(&pidfd, Signal::KILL).map_err(|e| e.to_string())?;
            Ok((t0, join_stamp(observer, "pidfd_signal")?))
        })();
        let _ = child.kill();
        let _ = child.wait();
        result
    }

    /// The fsync pair of a hold write: `QuarantineGate::quarantine` (temp file, fsync, rename,
    /// directory fsync) from the call to its return, which is after the directory fsync: the
    /// renamed file is durable. The hold is released afterwards, untimed.
    fn hold_fsync_pair(&self, i: usize) -> Result<(Stamped, Stamped), String> {
        let spirit = format!("e42-spike-{i}");
        let hold = Hold {
            spirit_id: spirit.clone(),
            version: "1.0.0".into(),
            origin: "e42-spike".into(),
            cause: "stop".into(),
            publisher: None,
        };
        let t0 = self.sink.stamp();
        let written = self.gate.quarantine(None, hold);
        let t1 = self.sink.stamp();
        written.map_err(|e| format!("the hold write failed: {e}"))?;
        self.gate
            .release(&spirit, None)
            .map_err(|e| format!("releasing the hold: {e}"))?;
        let _ = &self.hold_dir;
        Ok((t0, t1))
    }

    fn run(&self, primitive: &str, i: usize) -> Result<(Stamped, Stamped), String> {
        match primitive {
            "token_refusal" => self.token_refusal(i),
            "socket_cancel" => self.socket_cancel(i),
            "group_kill" => self.group_kill(i),
            "cgroup_kill" => self.cgroup_kill(i),
            "container_kill" => self.container_kill(i),
            "pidfd_signal" => self.pidfd_signal(i),
            "hold_fsync_pair" => self.hold_fsync_pair(i),
            other => Err(format!("unknown primitive {other}")),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The run.
// ---------------------------------------------------------------------------------------------

fn samples_wanted() -> usize {
    std::env::var("E42_SPIKE_SAMPLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_SAMPLES)
}

fn jsonl(facts: &serde_json::Value, samples: &[Sample]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{facts}");
    for s in samples {
        let row = serde_json::json!({
            "kind": "sample",
            "primitive": s.primitive,
            "i": s.index,
            "t0": {"clock": s.t0.clock, "ns": s.t0.ns},
            "t1": {"clock": s.t1.clock, "ns": s.t1.ns},
            "dt_ns": s.t1.ns.saturating_sub(s.t0.ns),
            "wall_ns": s.wall_ns,
        });
        let _ = writeln!(out, "{row}");
    }
    out
}

#[test]
#[ignore = "spike: times seven stop primitives on the hosted runner (`.github/workflows/e42-spike.yml`); a low-count smoke is `E42_SPIKE_SMOKE=1 E42_SPIKE_SAMPLES=5`"]
fn the_primitives_of_a_stop_are_timed_alone() {
    let out = PathBuf::from(
        std::env::var_os("E42_SPIKE_OUT")
            .expect("E42_SPIKE_OUT: the file the raw samples are written to"),
    );
    let samples_n = samples_wanted();
    if samples_n < MIN_SAMPLES && !smoke() {
        panic!(
            "refused: {samples_n} samples per primitive is under {MIN_SAMPLES}; a run that cannot publish publishes nothing (INV-5). \
             E42_SPIKE_SMOKE=1 allows a smoke whose numbers are discarded."
        );
    }

    // 1. Runner first (E42-REQ-02g): nothing is timed and no file is written until these hold.
    let facts = runner_facts(samples_n);
    let skip = skipped();
    // A smoke may skip a primitive its machine cannot run; a real run skips none.
    let blocking: Vec<&String> = facts
        .missing
        .iter()
        .filter(|(primitive, _)| {
            !(smoke() && primitive.is_some_and(|p| skip.iter().any(|s| s == p)))
        })
        .map(|(_, text)| text)
        .collect();
    if !blocking.is_empty() {
        let mut text = String::from(
            "runner first (E42-REQ-02g): this runner cannot establish what the spike needs. Nothing was timed.\n",
        );
        for line in blocking {
            let _ = writeln!(text, "  - {line}");
        }
        panic!("{text}");
    }
    eprintln!("e42 runner facts: {}", facts.json);

    // 2. Samples, one of every primitive per round.
    let plant = std::env::var("E42_SPIKE_PLANT").ok();
    let active: Vec<&'static str> = PRIMITIVES
        .into_iter()
        .filter(|p| !(smoke() && skip.iter().any(|s| s == p)))
        .collect();
    let world = World::new(samples_n + WARMUP, plant.as_deref() == Some("wrong-clock"));
    let mut samples = Vec::with_capacity(samples_n * active.len());
    for round in 0..(samples_n + WARMUP) {
        for &primitive in &active {
            let started = Instant::now();
            let (t0, t1) = world
                .run(primitive, round)
                .unwrap_or_else(|e| panic!("primitive {primitive} failed in round {round}: {e}"));
            let wall_ns = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
            if round >= WARMUP {
                let sample = Sample {
                    primitive,
                    index: round - WARMUP,
                    t0,
                    t1,
                    wall_ns,
                };
                // 3. A mismatched clock refuses the run at once, before the next sample.
                if let Err(refusal) = refuse_mixed_clocks(std::slice::from_ref(&sample)) {
                    panic!("refused (E42-REQ-02f): {refusal}");
                }
                samples.push(sample);
            }
        }
    }
    refuse_mixed_clocks(&samples).unwrap_or_else(|r| panic!("refused (E42-REQ-02f): {r}"));

    std::fs::write(&out, jsonl(&facts.json, &samples)).expect("write the raw samples");
    eprintln!(
        "e42: wrote {} samples of {} primitives to {}{}",
        samples.len(),
        active.len(),
        out.display(),
        if smoke() {
            " (smoke: numbers are discarded)"
        } else {
            ""
        }
    );
}

/// E42-REQ-02f, planted: a sink that stamps on another clock makes the harness refuse the run, naming
/// the primitive and both clocks. (The live plant is `E42_SPIKE_PLANT=wrong-clock` on the ignored run.)
#[test]
fn a_sink_on_another_clock_is_refused() {
    let good = Monotonic.stamp();
    let sample = |t1: Stamped| Sample {
        primitive: "socket_cancel",
        index: 7,
        t0: good,
        t1,
        wall_ns: 0,
    };
    let later = Stamped {
        clock: CLOCK,
        ns: good.ns + 10,
    };
    refuse_mixed_clocks(&[sample(later)]).expect("two stamps on one clock are accepted");

    let wall = Wall.stamp();
    let refusal = refuse_mixed_clocks(&[sample(wall)]).expect_err("a wall-clock sink is refused");
    assert!(
        refusal.contains("clock_mismatch")
            && refusal.contains("socket_cancel")
            && refusal.contains(WALL_CLOCK),
        "{refusal}"
    );

    let mut first = sample(later);
    first.t0.clock = WALL_CLOCK;
    assert!(
        refuse_mixed_clocks(&[first]).is_err(),
        "a call stamped on another clock is refused too"
    );

    let mut earlier = sample(good);
    earlier.t0.ns = good.ns + 1;
    assert!(
        refuse_mixed_clocks(&[earlier])
            .unwrap_err()
            .contains("clock_order"),
        "an effect stamped before its call is refused"
    );
}
