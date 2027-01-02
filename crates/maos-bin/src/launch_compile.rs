#![cfg(all(feature = "network", feature = "wasm-host"))]

//! The compile gate of the launch list, run in a sandboxed runner child (story 35.7, D-35.7-10 B).
//!
//! Untrusted component bytes are compiled today only inside the T2 `maos-wasm-runner`; compiling
//! them in the evaluating process (the Host at boot, `maos preflight`) would move that exposure
//! into the daemon. [`RunnerCompile`] therefore starts the runner in its `--compile-check` mode
//! through the kernel's dedicated WASM/T2 spawn, hands it its own held copy of the verified
//! component (no path is opened, none is given), waits for its exit status and maps it:
//!
//! | exit | meaning | code |
//! |---|---|---|
//! | 0 | the runner compiles it | accepted |
//! | 3 | `Component::new` refused the bytes, or the compile timed out | `launch_compile_failed` |
//! | 2 | the component imports or exports an unsupported `maos:spirit` major | `launch_compile_failed` (detail names it) |
//! | anything else, a signal, a spawn or sandbox failure, no answer in time | `launch_gate_unavailable` |
//!
//! Both runner refusals share one code (operator ruling Q3). The check writes no row and
//! allocates no pid; the child is gone when the call returns.
// maos-control: launch_preflight

use std::path::PathBuf;
use std::time::{Duration, Instant};

use maos_kernel_core::lifecycle::cli_wrapper::runtime::{
    argv_prefix_hash, spawn_wasm_t2_and_bridge, Backpressure, BridgePoll, BridgeSpawnSpec,
    ExitCause, SubStream,
};
use maos_kernel_core::security::manifest::{CliWrapperControlChannel, CliWrapperStdioShape};
use maos_kernel_core::security::sandbox::SandboxSpec;

use crate::launch_preflight::{
    Artifact, CompileCheck, CompileRefusal, CODE_COMPILE_FAILED, CODE_GATE_UNAVAILABLE,
};

/// The runner's own refusal exit codes (`RunnerExit` in `maos-wasm-runner`).
const EXIT_INCOMPATIBLE_WORLD: i32 = 2;
const EXIT_INVALID_COMPONENT: i32 = 3;

/// Slack past the runner's own compile timeout before the child is declared unresponsive.
const SLACK: Duration = Duration::from_secs(30);
/// Bound on the child's stderr kept for the detail.
const DETAIL_BYTES: usize = 2048;

/// The compile gate: `maos-wasm-runner --compile-check` under T2.
pub struct RunnerCompile {
    runner: PathBuf,
    timeout: Duration,
}

impl RunnerCompile {
    /// `runner` is the Host's `WasmHostConfig.runner_program`.
    #[must_use]
    pub fn new(runner: PathBuf) -> Self {
        Self {
            runner,
            timeout: maos_wasm_host::compile::COMPILE_TIMEOUT + SLACK,
        }
    }

    /// Bound the wait for the child's exit (the default is the runner's compile timeout plus
    /// slack).
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

fn unavailable(detail: impl Into<String>) -> CompileRefusal {
    CompileRefusal {
        code: CODE_GATE_UNAVAILABLE,
        detail: detail.into(),
    }
}

impl CompileCheck for RunnerCompile {
    fn check(&self, artifact: &Artifact) -> Result<(), CompileRefusal> {
        let held = artifact
            .compile_check_handoff()
            .map_err(|error| unavailable(format!("compile check: {error}")))?;
        let mut argv = vec!["--compile-check".to_owned()];
        argv.extend(artifact.served_imports().argv());
        let spec = BridgeSpawnSpec {
            program: self.runner.to_string_lossy().into_owned(),
            sandbox: SandboxSpec {
                tier: maos_domain::invariants::i9::SandboxTier::T2,
                resolved_caps: Default::default(),
                declared_scopes: Vec::new(),
                spirit_id: "launch-compile-check".into(),
                output_shape_predicate: None,
            },
            expected_argv_prefix_hash: argv_prefix_hash(&argv),
            argv_prefix: argv,
            task_args: Vec::new(),
            from_spirit_id: "launch-compile-check".into(),
            stdio_shape: CliWrapperStdioShape::JsonRpcOverStdio,
            control_channel: CliWrapperControlChannel::Signals,
            shutdown_signal: None,
            channel_capacity: 1,
            backpressure: Backpressure::Block,
            env: Vec::new(),
            t3: None,
        };
        let mut bridge = spawn_wasm_t2_and_bridge(spec, held)
            .map_err(|error| unavailable(format!("compile child: {error}")))?;
        let deadline = Instant::now() + self.timeout;
        let mut stderr = Vec::new();
        let cause = loop {
            match bridge.try_exit_cause() {
                Ok(Some(cause)) => break cause,
                Ok(None) => {}
                Err(error) => return Err(unavailable(format!("compile child: {error}"))),
            }
            if Instant::now() >= deadline {
                let _ = bridge.kill();
                return Err(unavailable("the compile child did not answer in time"));
            }
            // Keep the child's pipes drained (its one diagnostic line is the detail).
            match bridge.poll_frame(Duration::from_millis(25)) {
                Ok(BridgePoll::Data(SubStream::Stderr, line)) => {
                    if stderr.len() < DETAIL_BYTES {
                        stderr.extend_from_slice(&line);
                        stderr.push(b' ');
                    }
                }
                Ok(BridgePoll::Closed) => std::thread::sleep(Duration::from_millis(5)),
                Ok(_) => {}
                Err(error) => return Err(unavailable(format!("compile child: {error}"))),
            }
        };
        // The child has exited; its last diagnostic line may still be queued.
        while let Ok(BridgePoll::Data(SubStream::Stderr, line)) =
            bridge.poll_frame(Duration::from_millis(1))
        {
            if stderr.len() < DETAIL_BYTES {
                stderr.extend_from_slice(&line);
                stderr.push(b' ');
            }
        }
        let detail = String::from_utf8_lossy(&stderr).trim().to_owned();
        match cause {
            ExitCause::Exited { code: 0 } => Ok(()),
            ExitCause::Exited {
                code: EXIT_INVALID_COMPONENT | EXIT_INCOMPATIBLE_WORLD,
            } => Err(CompileRefusal {
                code: CODE_COMPILE_FAILED,
                detail,
            }),
            other => Err(unavailable(format!(
                "the compile child ended {other:?}: {detail}"
            ))),
        }
    }
}
