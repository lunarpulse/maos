//! `maos-wasm-runner` — wasmtime component runner subprocess.
//!
//! This binary is `BridgeSpawnSpec.program` for WASM Spirits. It speaks ADR-032
//! (Content-Length + CBOR) over stdio and is launched by the kernel's existing
//! `spawn_and_bridge` path.
//!
//! # Usage
//!
//! ```text
//! maos-wasm-runner --held-component-fd <n> --held-component-device <dev> \
//!     --held-component-inode <ino> --held-component-sha256 <hex> --fuel <n>
//! maos-wasm-runner --component <path.wasm> --fuel <n>   # standalone local test only
//! maos-wasm-runner --compile-check <either source form> # compile and judge, then exit
//! ```
//!
//! `--import inference` and `--import tool-call` (story 38.8) serve that import; the Host passes one only when the
//! manifest declares its table. Without it a component importing the interface is `IncompatibleWorld`.
//!
//! The first form is the governed launch: the kernel's dedicated WASM/T2 spawn keeps the
//! verified read-only component file open on the descriptor number it already holds, in this
//! child only, and appends the flags; no path is given or reopened. The second form is a
//! standalone local-test interface and is mutually
//! exclusive with the first; the governed route never emits it.
//!
//! `--compile-check` (story 35.7) runs the same configuration, timeout and refusals through
//! `maos_wasm_host::compile::compile_check` and exits 0 (compiles), 3 (`InvalidComponent`) or 2
//! (`IncompatibleWorld`) with no frames and no stdio protocol.
//!
//! # Architecture
//!
//! 1. Parse CLI arguments and create a fuel-metered wasmtime engine.
//! 2. Compile the component under a watchdog, then reject an incompatible
//!    `maos:spirit/frames` import before instantiation.
//! 3. Instantiate it against the `maos:spirit@2.5.0` bindings, call
//!    `on-start`, and exchange typed frames with `handle-frame`.
//! 4. On EOF or a guest-returned `Halt`, call `on-shutdown` and use the
//!    cause-distinguishing exit codes below.
//!
//! # Process boundary
//!
//! The runner runs inside ADR-031's T2 process boundary once launched by
//! `spawn_and_bridge`; the production launch is
//! `17-3c-wasm-spirit-on-the-bus-under-t2`. Wasmtime fuel metering is
//! defense-in-depth, not a substitute for that process boundary.

// `runner-fault-inject` is dev/CI-only: it adds a forbidden-syscall probe arm.
// A release build (`not(debug_assertions)`) with the feature MUST NOT compile.
#[cfg(all(feature = "runner-fault-inject", not(debug_assertions)))]
compile_error!(
    "runner-fault-inject is a dev/CI-only fault-injection feature and MUST NOT \
     appear in release builds (Story 17.3c ship-blocker)."
);

use std::io::Read;
use std::process::ExitCode;

use wasmtime::component::{Component, Linker};
use wasmtime::{Engine, Store};

use maos_wasm_host::compile::{self, CompileFailure};
use maos_wasm_host::host_state::HostState;
use maos_wasm_host::lifecycle_wire::{self, LifecycleReply, LifecycleRequest};
use maos_wasm_host::recall_wire::WireBytes;
use maos_wasm_host::wit_guest::{self, legacy as legacy_guest, lifecycle as lifecycle_guest};

/// Distinguishable exit codes so the parent (kernel) can attribute the kill
/// cause from the exit status alone, without parsing stderr text. AC4/D6:
/// fuel exhaustion must be attributable via a DERIVED cause, not a bare
/// `exit_code != 0`.
#[repr(u8)]
enum RunnerExit {
    Ok = 0,
    /// Generic I/O / arg-parsing failure.
    GenericError = 1,
    /// Component imports an unsupported `maos:spirit/frames` major version.
    IncompatibleWorld = 2,
    /// The supplied artifact is not a conformant `maos:spirit@2.x` component.
    InvalidComponent = 3,
    /// Wasmtime fuel was exhausted during a guest call (`Trap::OutOfFuel`).
    OutOfFuel = 4,
    /// An inbound domain frame has a future variant absent from the WIT world.
    UnrepresentableFrame = 5,
    /// A recall reply broke the alternating in-band protocol.
    RecallProtocolDesync = 6,
    /// The guest waited on a timer; guest timers are unsupported (story 22-9 D-22-9-09 B).
    GuestTimersUnsupported = 7,
}

/// The text tokio panics with when a timer is requested on a runtime with no time driver.
const TIMERS_DISABLED_PANIC: &str = "timers are disabled";

/// Guest timers are unsupported on this release (story 22-9 D-22-9-09 B): the ambient runtime
/// has no time driver, so a guest that waits on a monotonic-clock timer panics inside the host
/// binding. Replace that panic with a typed refusal on stderr and a distinct exit status; any
/// other panic keeps the default hook.
fn install_guest_timers_refusal() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload();
        let message = payload
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
            .unwrap_or("");
        if message.contains(TIMERS_DISABLED_PANIC) {
            eprintln!(
                "maos-wasm-runner: guest_timers_unsupported: the guest waited on a timer; \
                 guest timers are not supported on this release"
            );
            std::process::exit(RunnerExit::GuestTimersUnsupported as i32);
        }
        default_hook(info);
    }));
}

/// The `resource` argument of `setrlimit`: glibc has its own alias, other libcs take a `c_int`.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
type RlimitResource = libc::__rlimit_resource_t;
#[cfg(all(unix, not(all(target_os = "linux", target_env = "gnu"))))]
type RlimitResource = libc::c_int;

/// Bound the resources of a compile-only child (story 35.7 review): address space, CPU seconds
/// (the compile timeout), open descriptors, and no core file. Fails closed: a limit that cannot
/// be set is an error, never a silent unbounded compile.
///
/// # Errors
/// The name of the limit that could not be set and the OS error.
#[cfg(unix)]
fn apply_compile_check_limits() -> Result<(), String> {
    let limits: [(RlimitResource, u64, &str); 4] = [
        (
            libc::RLIMIT_AS,
            compile::COMPILE_CHECK_ADDRESS_SPACE,
            "RLIMIT_AS",
        ),
        (
            libc::RLIMIT_CPU,
            compile::COMPILE_TIMEOUT.as_secs(),
            "RLIMIT_CPU",
        ),
        (
            libc::RLIMIT_NOFILE,
            compile::COMPILE_CHECK_NOFILE,
            "RLIMIT_NOFILE",
        ),
        (libc::RLIMIT_CORE, 0, "RLIMIT_CORE"),
    ];
    for (resource, value, name) in limits {
        let limit = libc::rlimit {
            rlim_cur: value as libc::rlim_t,
            rlim_max: value as libc::rlim_t,
        };
        // SAFETY: `setrlimit` reads one fully initialised `rlimit` and touches no memory of ours.
        if unsafe { libc::setrlimit(resource, &limit) } != 0 {
            return Err(format!(
                "cannot set {name}: {}",
                std::io::Error::last_os_error()
            ));
        }
    }
    Ok(())
}

/// The limits in force, `as=<n> cpu=<n> nofile=<n> core=<n>` (soft values), for the runner's
/// `--report-limits` test mode.
#[cfg(unix)]
#[must_use]
fn report_limits() -> String {
    let get = |resource: RlimitResource| {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: `getrlimit` writes one `rlimit` we own.
        let status = unsafe { libc::getrlimit(resource, &mut limit) };
        if status == 0 {
            limit.rlim_cur.to_string()
        } else {
            "unreadable".to_owned()
        }
    };
    format!(
        "as={} cpu={} nofile={} core={}",
        get(libc::RLIMIT_AS),
        get(libc::RLIMIT_CPU),
        get(libc::RLIMIT_NOFILE),
        get(libc::RLIMIT_CORE)
    )
}

fn main() -> ExitCode {
    install_guest_timers_refusal();
    // Test mode (story 35.7 review): apply the compile-check limits and say what is in force.
    #[cfg(unix)]
    if std::env::args().nth(1).as_deref() == Some("--report-limits") {
        return match apply_compile_check_limits() {
            Ok(()) => {
                eprintln!("{}", report_limits());
                ExitCode::from(RunnerExit::Ok as u8)
            }
            Err(error) => {
                eprintln!("maos-wasm-runner: {error}");
                ExitCode::from(RunnerExit::GenericError as u8)
            }
        };
    }
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("maos-wasm-runner: {e}");
            return ExitCode::from(RunnerExit::GenericError as u8);
        }
    };

    match run(args) {
        Ok(()) => ExitCode::from(RunnerExit::Ok as u8),
        Err(RunError::IncompatibleWorld(import)) => {
            eprintln!(
                "maos-wasm-runner: IncompatibleWorld: component imports {import}; {}",
                compile::SERVED
            );
            ExitCode::from(RunnerExit::IncompatibleWorld as u8)
        }
        Err(RunError::InvalidComponent(reason)) => {
            eprintln!("maos-wasm-runner: InvalidComponent: {reason}");
            ExitCode::from(RunnerExit::InvalidComponent as u8)
        }
        Err(RunError::OutOfFuel) => {
            eprintln!("maos-wasm-runner: OutOfFuel");
            ExitCode::from(RunnerExit::OutOfFuel as u8)
        }
        Err(RunError::UnrepresentableFrame(ty)) => {
            eprintln!("maos-wasm-runner: UnrepresentableFrame: {ty}");
            ExitCode::from(RunnerExit::UnrepresentableFrame as u8)
        }
        Err(RunError::RecallProtocolDesync) => {
            eprintln!("maos-wasm-runner: recall protocol desync");
            ExitCode::from(RunnerExit::RecallProtocolDesync as u8)
        }
        Err(RunError::Other(e)) => {
            eprintln!("maos-wasm-runner: {e}");
            ExitCode::from(RunnerExit::GenericError as u8)
        }
    }
}

/// Where the component bytes come from. The two are mutually exclusive.
enum ComponentSource {
    /// Governed launch: the verified open file the T2 spawn installed on a private descriptor.
    Held(HeldHandoff),
    /// Standalone local-test interface (`--component <path>`). The governed route never
    /// emits it and the kernel's WASM spawn rejects it in generic argv.
    LocalTestPath(String),
}

struct HeldHandoff {
    fd: i32,
    device: u64,
    inode: u64,
    /// Digest of the exact compilation bytes; mandatory for every governed launch.
    sha256: [u8; 32],
}

struct RunnerArgs {
    source: ComponentSource,
    fuel: u64,
    /// `--compile-check`: compile and judge the component, then exit (no frames, no stdio).
    compile_check: bool,
    /// The model imports the launching manifest declares.
    served: compile::ServedImports,
    #[cfg(all(feature = "runner-fault-inject", debug_assertions, target_os = "linux"))]
    forbidden_syscall_after_ready: bool,
}

enum RunError {
    IncompatibleWorld(String),
    InvalidComponent(String),
    OutOfFuel,
    UnrepresentableFrame(&'static str),
    RecallProtocolDesync,
    Other(String),
}

impl From<CompileFailure> for RunError {
    fn from(failure: CompileFailure) -> Self {
        match failure {
            CompileFailure::Engine(_) => RunError::Other(failure.to_string()),
            CompileFailure::Compile(_) | CompileFailure::TimedOut => {
                RunError::InvalidComponent(failure.to_string())
            }
            CompileFailure::IncompatibleWorld(import) => RunError::IncompatibleWorld(import),
        }
    }
}

impl From<String> for RunError {
    fn from(s: String) -> Self {
        RunError::Other(s)
    }
}

fn parse_args() -> Result<RunnerArgs, String> {
    let mut local_component = None;
    let mut held_fd = None;
    let mut held_device = None;
    let mut held_inode = None;
    let mut held_sha256 = None;
    let mut fuel = 10_000_000u64;
    let mut compile_check = false;
    let mut served = compile::ServedImports::default();
    #[cfg(all(feature = "runner-fault-inject", debug_assertions, target_os = "linux"))]
    let mut forbidden_syscall_after_ready = false;
    let mut iter = std::env::args().skip(1);
    fn parsed<T: std::str::FromStr>(
        iter: &mut impl Iterator<Item = String>,
        flag: &str,
    ) -> Result<T, String>
    where
        T::Err: std::fmt::Display,
    {
        let value = iter
            .next()
            .ok_or_else(|| format!("{flag} requires a value"))?;
        value
            .parse()
            .map_err(|e| format!("invalid {flag} value '{value}': {e}"))
    }
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--component" => local_component = Some(parsed::<String>(&mut iter, &arg)?),
            "--held-component-fd" => held_fd = Some(parsed::<i32>(&mut iter, &arg)?),
            "--held-component-device" => held_device = Some(parsed::<u64>(&mut iter, &arg)?),
            "--held-component-inode" => held_inode = Some(parsed::<u64>(&mut iter, &arg)?),
            "--held-component-sha256" => {
                let v = iter
                    .next()
                    .ok_or_else(|| "--held-component-sha256 requires a value".to_string())?;
                held_sha256 = Some(
                    parse_sha256_hex(&v)
                        .map_err(|e| format!("invalid --held-component-sha256: {e}"))?,
                );
            }
            "--fuel" => fuel = parsed(&mut iter, &arg)?,
            "--compile-check" => compile_check = true,
            compile::IMPORT_FLAG => served.serve(&parsed::<String>(&mut iter, &arg)?)?,
            #[cfg(all(feature = "runner-fault-inject", debug_assertions, target_os = "linux"))]
            "--test-forbidden-syscall-after-ready" => forbidden_syscall_after_ready = true,
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    let source = match (
        local_component,
        held_fd,
        held_device,
        held_inode,
        held_sha256,
    ) {
        (Some(path), None, None, None, None) => ComponentSource::LocalTestPath(path),
        (None, Some(fd), Some(device), Some(inode), Some(sha256)) => {
            ComponentSource::Held(HeldHandoff {
                fd,
                device,
                inode,
                sha256,
            })
        }
        (Some(_), ..) => {
            return Err(
                "--component (local test only) cannot be combined with --held-component-*"
                    .to_string(),
            )
        }
        _ => {
            return Err(
                "a governed launch requires --held-component-fd, --held-component-device, \
                 --held-component-inode and --held-component-sha256"
                    .to_string(),
            )
        }
    };
    Ok(RunnerArgs {
        source,
        fuel,
        compile_check,
        served,
        #[cfg(all(feature = "runner-fault-inject", debug_assertions, target_os = "linux"))]
        forbidden_syscall_after_ready,
    })
}

/// Read cap for a component artifact.
const MAX_COMPONENT_BYTES: u64 = 64 * 1024 * 1024;

fn hex_nibble(c: u8) -> Result<u8, String> {
    match c {
        b'0'..=b'9' => Ok(c - b'0'),
        b'a'..=b'f' => Ok(c - b'a' + 10),
        b'A'..=b'F' => Ok(c - b'A' + 10),
        _ => Err("non-hex digit".to_string()),
    }
}

fn parse_sha256_hex(value: &str) -> Result<[u8; 32], String> {
    let bytes = value.as_bytes();
    if bytes.len() != 64 {
        return Err(format!("expected 64 hex digits, got {}", bytes.len()));
    }
    let mut digest = [0u8; 32];
    for (slot, pair) in digest.iter_mut().zip(bytes.chunks_exact(2)) {
        *slot = (hex_nibble(pair[0])? << 4) | hex_nibble(pair[1])?;
    }
    Ok(digest)
}

/// Read the component from the open `file` and close it. `identity` is the admitted
/// `(st_dev, st_ino)` the handle must match; `expected_sha256` is the signed digest of the
/// exact bytes compiled. The read starts at offset zero because the admitting side may have
/// left the shared offset at EOF.
fn read_component(
    mut file: std::fs::File,
    #[cfg_attr(not(unix), allow(unused_variables))] identity: Option<(u64, u64)>,
    expected_sha256: Option<[u8; 32]>,
) -> Result<Vec<u8>, RunError> {
    use std::io::{Seek, SeekFrom};
    let metadata = file
        .metadata()
        .map_err(|e| RunError::InvalidComponent(e.to_string()))?;
    if !metadata.is_file() {
        return Err(RunError::InvalidComponent(
            "component is not a regular file".into(),
        ));
    }
    #[cfg(unix)]
    if let Some((device, inode)) = identity {
        use std::os::unix::fs::MetadataExt;
        if metadata.dev() != device || metadata.ino() != inode {
            return Err(RunError::InvalidComponent(
                "held component does not match the admitted file identity".into(),
            ));
        }
    }
    if metadata.len() > MAX_COMPONENT_BYTES {
        return Err(RunError::InvalidComponent(
            "component exceeds 64 MiB cap".into(),
        ));
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|e| RunError::InvalidComponent(format!("component seek: {e}")))?;
    let mut wasm_bytes = Vec::new();
    wasm_bytes
        .try_reserve_exact(metadata.len() as usize)
        .map_err(|e| RunError::InvalidComponent(format!("component buffer: {e}")))?;
    (&mut file)
        .take(metadata.len())
        .read_to_end(&mut wasm_bytes)
        .map_err(|e| RunError::InvalidComponent(format!("component read: {e}")))?;
    let mut extra = [0u8; 1];
    if wasm_bytes.len() as u64 != metadata.len()
        || file
            .read(&mut extra)
            .map_err(|e| RunError::InvalidComponent(e.to_string()))?
            != 0
    {
        return Err(RunError::InvalidComponent(
            "component length changed during read".into(),
        ));
    }
    // Close the artifact before any compilation or guest execution.
    drop(file);
    if let Some(expected) = expected_sha256 {
        use sha2::{Digest, Sha256};
        if Sha256::digest(&wasm_bytes).as_slice() != expected.as_slice() {
            return Err(RunError::InvalidComponent(
                "component bytes do not match the signed SHA-256".into(),
            ));
        }
    }
    Ok(wasm_bytes)
}

/// Consume the private governed handoff: the descriptor the T2 spawn installed for this
/// process alone. No path is opened and no `/proc` reopen is attempted.
fn read_held_component(handoff: &HeldHandoff) -> Result<Vec<u8>, RunError> {
    #[cfg(unix)]
    {
        use std::os::fd::{FromRawFd, OwnedFd};
        if handoff.fd <= 2 {
            return Err(RunError::InvalidComponent(
                "held component descriptor occupies a stdio slot".into(),
            ));
        }
        // SAFETY: F_GETFL only reads the status flags of the numbered descriptor; no memory is passed.
        let status = unsafe { libc::fcntl(handoff.fd, libc::F_GETFL) };
        if status < 0 {
            return Err(RunError::InvalidComponent(
                "held component descriptor is not open".into(),
            ));
        }
        #[cfg(target_os = "linux")]
        let o_path = libc::O_PATH;
        #[cfg(not(target_os = "linux"))]
        let o_path = 0;
        if status & libc::O_ACCMODE != libc::O_RDONLY || status & o_path != 0 {
            return Err(RunError::InvalidComponent(
                "held component descriptor is not read-only".into(),
            ));
        }
        // SAFETY: the descriptor is open (checked above) and was installed for this process
        // by the spawn handoff; nothing else in this process owns it, and it is taken once.
        let file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(handoff.fd) });
        read_component(
            file,
            Some((handoff.device, handoff.inode)),
            Some(handoff.sha256),
        )
    }
    #[cfg(not(unix))]
    {
        let _ = handoff;
        Err(RunError::InvalidComponent(
            "held component transport is unsupported on this platform".into(),
        ))
    }
}

fn run(args: RunnerArgs) -> Result<(), RunError> {
    // Every guest stdout/stderr write, `poll` and stream drop reaches wasmtime-wasi's synchronous
    // host bindings, which run through `in_tokio`. With no ambient tokio runtime that helper
    // lazily builds its own multi-thread runtime with an I/O driver, whose `epoll_create1` /
    // `eventfd2` the T2 seccomp allow-list refuses with EPERM: the build `unwrap` panicked and
    // killed the runner on a guest's first `console.log`. An ambient runtime built here, with no
    // I/O driver, needs no such syscall; wasmtime-wasi finds it ambient and drives its
    // always-ready stdio futures on this thread. The sandbox allow-list stays as it is.
    // Story 22-9 F5 (D-22-9-09 fallback B): a guest timer (`setTimeout` lowers to a
    // `wasi:clocks/monotonic-clock` pollable) reaches `tokio::time::sleep`, which panics ("timers
    // are disabled") on this driverless runtime; `main` turns that panic into the typed
    // `guest_timers_unsupported` refusal. Guest timers are NOT supported on this release: the
    // one-worker multi-thread runtime that fired them made every governed T2 runner die with
    // SIGSEGV on hosted CI, so it was withdrawn (see RELEASE-HOLDS, story 22-9).
    let ambient = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|e| RunError::Other(format!("ambient runtime: {e}")))?;
    let _ambient = ambient.enter();
    // Governed launches carry the verified open file on a private descriptor; only the
    // standalone local-test interface names a path. Either way the file is read through
    // a cap and closed before compilation, so no handle reaches guest execution.
    let wasm_bytes = match &args.source {
        ComponentSource::Held(handoff) => read_held_component(handoff)?,
        ComponentSource::LocalTestPath(path) => {
            let file = std::fs::File::open(path)
                .map_err(|e| RunError::InvalidComponent(format!("cannot open component: {e}")))?;
            read_component(file, None, None)?
        }
    };

    if args.compile_check {
        // Compile-only mode (story 35.7, D-35.7-10 B): the same configuration, timeout and
        // refusals as a launch, no instantiation, no frames, no stdio protocol. The compile of
        // untrusted bytes runs under bounded resources; a limit that cannot be set is refused
        // (GenericError, which the launch gate reads as unavailable, never as a verdict).
        #[cfg(unix)]
        apply_compile_check_limits().map_err(RunError::Other)?;
        return compile::compile_check(wasm_bytes, args.served).map_err(RunError::from);
    }

    let engine = compile::engine()?;

    // Compile under a watchdog thread: a pathological .wasm cannot hang the
    // runner indefinitely at validation/compile time (fuel does not meter
    // this phase).
    let component = compile::compile_with_timeout(&engine, wasm_bytes)?;

    if let Some(import) = compile::incompatible_spirit_import(&component, &engine, args.served) {
        return Err(RunError::IncompatibleWorld(import));
    }

    let mut store = Store::new(&engine, maos_wasm_host::host_state::HostState::new());
    store.limiter(|state| &mut state.limits);
    // Wasmtime charges aggregate list/string lifting BEFORE host allocations,
    // including repeated aliases into the same guest linear memory.
    store.set_hostcall_fuel(maos_frame_codec::MAX_FRAME_BYTES);
    store
        .set_fuel(args.fuel)
        .map_err(|e| RunError::Other(format!("set fuel: {e}")))?;

    let mut linker = Linker::<maos_wasm_host::host_state::HostState>::new(&engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker)
        .map_err(|e| RunError::Other(format!("wasi linker setup: {e}")))?;
    maos_wasm_host::wit_guest::maos::spirit::recall::add_to_linker::<
        _,
        wasmtime::component::HasSelf<HostState>,
    >(&mut linker, |state| state)
    .map_err(|e| RunError::Other(format!("recall linker setup: {e}")))?;
    maos_wasm_host::wit_guest::maos::spirit::context::add_to_linker::<
        _,
        wasmtime::component::HasSelf<HostState>,
    >(&mut linker, |state| state)
    .map_err(|e| RunError::Other(format!("context linker setup: {e}")))?;
    maos_wasm_host::wit_guest::maos::spirit::skills::add_to_linker::<
        _,
        wasmtime::component::HasSelf<HostState>,
    >(&mut linker, |state| state)
    .map_err(|e| RunError::Other(format!("skills linker setup: {e}")))?;
    if args.served.inference {
        wit_guest::agent::maos::spirit::inference::add_to_linker::<
            _,
            wasmtime::component::HasSelf<HostState>,
        >(&mut linker, |state| state)
        .map_err(|e| RunError::Other(format!("inference linker setup: {e}")))?;
    }
    if args.served.tool_call {
        wit_guest::agent::maos::spirit::tool_call::add_to_linker::<
            _,
            wasmtime::component::HasSelf<HostState>,
        >(&mut linker, |state| state)
        .map_err(|e| RunError::Other(format!("tool-call linker setup: {e}")))?;
    }
    // 2.0/2.1 have the same export schema, but its input enums are closed:
    // select their bindings before instantiation rather than widening them.
    macro_rules! run_guest {
        ($spirit:ty, $pump:ident) => {{
    let spirit = match <$spirit>::instantiate(&mut store, &component, &linker) {
        Ok(spirit) => spirit,
        Err(error) => {
            let error_message = error.to_string();
            if matches!(classify_trap(error), RunError::OutOfFuel) {
                return Err(RunError::OutOfFuel);
            }
            return Err(RunError::InvalidComponent(format!(
                "component does not conform to maos:spirit@2.5.0 (instantiate failed): {error_message}"
            )));
        }
    };

    // Lifecycle: on-start.
    store
        .set_fuel(args.fuel)
        .map_err(|e| RunError::Other(e.to_string()))?;
    match spirit.call_on_start(&mut store) {
        Ok(Ok(())) => {}
        Ok(Err(halt)) => {
            return Err(RunError::Other(format!("guest on-start halted: {halt:?}")));
        }
        Err(trap) => return Err(classify_trap(trap)),
    }

    // Empty bodies are transport controls, never CBOR: initial Ready, then one
    // TurnComplete after each successful export, including exports emitting none.
    maos_frame_codec::write_frame(&mut store.data_mut().writer, &[])
        .map_err(|e| RunError::Other(format!("Ready write: {e}")))?;
    #[cfg(all(feature = "runner-fault-inject", debug_assertions, target_os = "linux"))]
    if args.forbidden_syscall_after_ready {
        // Exercise the actual runner's seccomp boundary, never a synthetic
        // SandboxBlock row or a signal sent by the test parent.
        unsafe extern "C" {
            fn ptrace(
                request: std::ffi::c_uint,
                pid: std::ffi::c_int,
                address: *mut std::ffi::c_void,
                data: *mut std::ffi::c_void,
            ) -> std::ffi::c_long;
        }
        // SAFETY: PTRACE_TRACEME uses no pointed-to memory. Under admitted T2
        // the existing hostile-syscall rule terminates this process with SIGSYS.
        unsafe {
            ptrace(0, 0, std::ptr::null_mut(), std::ptr::null_mut());
        }
        return Err(RunError::Other(
            "forbidden syscall unexpectedly returned".into(),
        ));
    }
    let result = $pump(&mut store, &spirit, args.fuel);

    // Lifecycle: on-shutdown — best-effort, runs even if the pump errored,
    // mirroring the native form's halt-then-shutdown ordering. A shutdown
    // trap does not override the pump's own error/cause.
    let _ = store.set_fuel(args.fuel);
    let _ = spirit.call_on_shutdown(&mut store);

    result
        }};
    }
    let legacy = component
        .component_type()
        .imports(&engine)
        .any(|(name, _)| {
            name.strip_prefix("maos:spirit/frames@")
                .is_some_and(|version| matches!(version.split('.').nth(1), Some("0" | "1")))
        });
    if legacy {
        run_guest!(legacy_guest::Spirit, pump_legacy)
    } else if exports_lifecycle(&component, &engine) {
        run_guest!(lifecycle_guest::SpiritLifecycle, pump_lifecycle)
    } else {
        run_guest!(wit_guest::Spirit, pump_frames)
    }
}

/// The component exports `maos:spirit/lifecycle` (any 2.x): the runner selects the
/// `spirit-lifecycle` bindings.
fn exports_lifecycle(component: &Component, engine: &Engine) -> bool {
    component
        .component_type()
        .exports(engine)
        .any(|(name, _)| name.starts_with("maos:spirit/lifecycle@2."))
}

fn classify_trap(err: wasmtime::Error) -> RunError {
    if let Some(trap) = err.downcast_ref::<wasmtime::Trap>() {
        if *trap == wasmtime::Trap::OutOfFuel {
            return RunError::OutOfFuel;
        }
    }
    RunError::Other(format!("guest call failed: {err:#}"))
}

// Every world retains identical fuel, protocol, atomicity and trap handling.
macro_rules! frame_pump {
    ($name:ident, $spirit:ty, $halt:path, $bridge:path, $lifecycle:path) => {
fn $name(store: &mut Store<HostState>, spirit: &$spirit, fuel: u64) -> Result<(), RunError> {
    use $bridge as frame_bridge;
    use $halt as HaltKind;
    loop {
        let frame_bytes = match maos_frame_codec::read_frame(&mut store.data_mut().reader) {
            Ok(Some(b)) => b,
            Ok(None) => return Ok(()), // Clean EOF — Halt::Voluntary.
            Err(e) => return Err(RunError::Other(format!("stdin read error: {e}"))),
        };
        if lifecycle_wire::is_request(&frame_bytes) {
            serve_lifecycle(store, spirit, fuel, &frame_bytes, $lifecycle)?;
            continue;
        }

        let domain_frame: maos_domain::frame::IacFrame =
            maos_wasm_host::codec::decode_cbor(&frame_bytes)
                .map_err(|e| RunError::Other(format!("inbound frame decode error: {e}")))?;
        let wit_frame =
            frame_bridge::lower(&domain_frame).map_err(|error| match error {
                maos_wasm_host::frame_bridge::BridgeError::Unrepresentable { ty } => {
                    RunError::UnrepresentableFrame(ty)
                }
                other => RunError::Other(format!("inbound frame lower error: {other}")),
            })?;

        store
            .set_fuel(fuel)
            .map_err(|e| RunError::Other(e.to_string()))?;
        store.data_mut().in_export = true;
        let result = spirit.call_handle_frame(&mut *store, &wit_frame);
        store.data_mut().in_export = false;
        let emitted = match result {
            Ok(Ok(frames)) => frames,
            Ok(Err(HaltKind::Voluntary)) => {
                maos_frame_codec::write_frame(&mut store.data_mut().writer, &[])
                    .map_err(|e| RunError::Other(format!("TurnComplete write: {e}")))?;
                return turn_result(store);
            }
            Ok(Err(halt)) => {
                return Err(RunError::Other(format!(
                    "guest handle-frame halted: {halt:?}"
                )));
            }
            Err(trap) => {
                // Machine-readable stage: the guest/canonical call failed before
                // domain conversion, CBOR encoding, or stdout data emission.
                eprintln!("{{\"event\":\"guest_export_failed\",\"export\":\"handle-frame\",\"stage\":\"canonical-call\"}}");
                return Err(classify_trap(trap));
            }
        };

        // Turn atomicity: lift and encode every emitted frame before writing
        // any, so a failure on frame N leaves no partial turn on stdout.
        let encoded = emitted
            .into_iter()
            .map(|wit_out| {
                let domain_out = frame_bridge::lift(wit_out)
                    .map_err(|e| RunError::Other(format!("outbound frame lift error: {e}")))?;
                maos_wasm_host::codec::encode_cbor(&domain_out)
                    .map_err(|e| RunError::Other(format!("outbound frame encode error: {e}")))
            })
            .collect::<Result<Vec<_>, RunError>>()?;
        for cbor in &encoded {
            maos_frame_codec::write_frame(&mut store.data_mut().writer, cbor)
                .map_err(|e| RunError::Other(format!("stdout write error: {e}")))?;
        }
        maos_frame_codec::write_frame(&mut store.data_mut().writer, &[])
            .map_err(|e| RunError::Other(format!("TurnComplete write: {e}")))?;
        turn_result(store)?;
    }
}
    };
}
frame_pump!(
    pump_frames,
    wit_guest::Spirit,
    wit_guest::maos::spirit::frames::Halt,
    maos_wasm_host::frame_bridge,
    unsupported_lifecycle
);
frame_pump!(
    pump_lifecycle,
    wit_guest::lifecycle::SpiritLifecycle,
    wit_guest::maos::spirit::frames::Halt,
    maos_wasm_host::frame_bridge,
    call_lifecycle
);
frame_pump!(
    pump_legacy,
    legacy_guest::Spirit,
    legacy_guest::maos::spirit::frames::Halt,
    maos_wasm_host::frame_bridge::legacy,
    unsupported_lifecycle
);

/// A guest without the `lifecycle` export answers `Probe` with `Supported(false)` and every
/// trigger with `Unsupported`, and no export is called.
fn unsupported_lifecycle<S>(
    _store: &mut Store<HostState>,
    _spirit: &S,
    request: LifecycleRequest,
) -> Result<LifecycleReply, RunError> {
    Ok(match request {
        LifecycleRequest::Probe => LifecycleReply::Supported(false),
        _ => LifecycleReply::Unsupported,
    })
}

fn clip(detail: String) -> String {
    detail
        .chars()
        .take(maos_wasm_host::lifecycle_wire::MAX_DETAIL_CHARS)
        .collect()
}

/// One lifecycle export per request, under the per-export fuel the caller set. A trap is the
/// poisoned instance's error exit and is never retried.
fn call_lifecycle(
    store: &mut Store<HostState>,
    spirit: &lifecycle_guest::SpiritLifecycle,
    request: LifecycleRequest,
) -> Result<LifecycleReply, RunError> {
    use lifecycle_guest::exports::maos::spirit::lifecycle::{LifecycleError, TelemetryEvent};
    fn unit(
        result: wasmtime::Result<Result<(), LifecycleError>>,
    ) -> wasmtime::Result<LifecycleReply> {
        Ok(match result? {
            Ok(()) => LifecycleReply::Done,
            Err(LifecycleError::Declined(detail)) => LifecycleReply::Declined(clip(detail)),
            Err(LifecycleError::Failed(detail)) => LifecycleReply::Failed(clip(detail)),
        })
    }
    fn blob(
        result: wasmtime::Result<Result<Vec<u8>, LifecycleError>>,
    ) -> wasmtime::Result<LifecycleReply> {
        Ok(match result? {
            Ok(bytes) => LifecycleReply::State(WireBytes(bytes)),
            Err(LifecycleError::Declined(detail)) => LifecycleReply::Declined(clip(detail)),
            Err(LifecycleError::Failed(detail)) => LifecycleReply::Failed(clip(detail)),
        })
    }
    if matches!(request, LifecycleRequest::Probe) {
        return Ok(LifecycleReply::Supported(true));
    }
    let guest = spirit.maos_spirit_lifecycle();
    store.data_mut().in_export = request.imports_allowed();
    let result = match request {
        LifecycleRequest::Probe => return Ok(LifecycleReply::Supported(true)),
        LifecycleRequest::Idle => unit(guest.call_idle(&mut *store)),
        LifecycleRequest::Consolidate { batch } => {
            unit(guest.call_consolidate(&mut *store, &batch.0))
        }
        LifecycleRequest::Telemetry {
            seq,
            spirit_id,
            tag,
            value,
            timestamp_ms,
        } => unit(guest.call_telemetry(
            &mut *store,
            &TelemetryEvent {
                seq,
                spirit_id,
                tag,
                value,
                timestamp_ms,
            },
        )),
        LifecycleRequest::Schedule { payload } => {
            unit(guest.call_schedule(&mut *store, &payload.0))
        }
        LifecycleRequest::Pause => unit(guest.call_pause(&mut *store)),
        LifecycleRequest::Resume => unit(guest.call_resume(&mut *store)),
        LifecycleRequest::Snapshot => blob(guest.call_snapshot(&mut *store)),
        LifecycleRequest::SwapIn { state } => unit(guest.call_swap_in(&mut *store, &state.0)),
        LifecycleRequest::Migrate { state } => blob(guest.call_migrate(&mut *store, &state.0)),
    };
    store.data_mut().in_export = false;
    result.map_err(|trap| {
        // Machine-readable stage, as for a `handle-frame` trap.
        eprintln!("{{\"event\":\"guest_export_failed\",\"export\":\"lifecycle\",\"stage\":\"canonical-call\"}}");
        classify_trap(trap)
    })
}

/// Answer one in-band lifecycle request: per-export fuel, one tagged reply, never a
/// `TurnComplete`. A reply too large for one record is a typed `Failed`, not a truncation.
fn serve_lifecycle<S>(
    store: &mut Store<HostState>,
    spirit: &S,
    fuel: u64,
    body: &[u8],
    call: fn(&mut Store<HostState>, &S, LifecycleRequest) -> Result<LifecycleReply, RunError>,
) -> Result<(), RunError> {
    let request = lifecycle_wire::decode_request(body)
        .map_err(|e| RunError::Other(format!("lifecycle request decode error: {e}")))?;
    store
        .set_fuel(fuel)
        .map_err(|e| RunError::Other(e.to_string()))?;
    let reply = call(store, spirit, request)?;
    turn_result(store)?;
    let encoded = lifecycle_wire::encode_reply(&reply)
        .or_else(|_| {
            lifecycle_wire::encode_reply(&LifecycleReply::Failed("reply_too_large".into()))
        })
        .map_err(|e| RunError::Other(format!("lifecycle reply encode error: {e}")))?;
    // Story 22-9 F2: everything the guest wrote to fd 2 while serving this request precedes this
    // line (guest stdio and this write are synchronous on the same fd). The host drains stderr to
    // it after the reply, so no guest line is lost to the two reader threads' arrival order.
    eprintln!("{}", maos_frame_codec::STAGE_END_SENTINEL);
    maos_frame_codec::write_frame(&mut store.data_mut().writer, &encoded)
        .map_err(|e| RunError::Other(format!("lifecycle reply write: {e}")))
}

fn turn_result(store: &Store<HostState>) -> Result<(), RunError> {
    if store.data().recall_broken {
        Err(RunError::RecallProtocolDesync)
    } else {
        Ok(())
    }
}
