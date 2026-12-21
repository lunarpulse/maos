#![cfg(all(target_os = "linux", feature = "network", feature = "wasm-host", unix))]
//! Story 35.7 slice 4 — the compile gate runs in a sandboxed (T2) `maos-wasm-runner
//! --compile-check` child (D-35.7-10 B): exit 0 accepts, exits 2 and 3 are
//! `launch_compile_failed`, and anything else — no runner, a runner that fails some other way,
//! no answer in time — is `launch_gate_unavailable`. No pid, no row, no child left behind.

#[path = "../../../tests/harness/fixtures.rs"]
mod fixtures;
#[path = "support/launch_host_35_7.rs"]
mod host;

use std::path::PathBuf;
use std::time::Duration;

use host::{artifact, echo, Host};
use maos_bin::launch_compile::RunnerCompile;
use maos_bin::launch_preflight::{CompileCheck, CODE_COMPILE_FAILED, CODE_GATE_UNAVAILABLE};

fn runner() -> PathBuf {
    fixtures::fixture("maos-wasm-runner")
}

fn check(component: &[u8], compile: &RunnerCompile) -> Result<(), (&'static str, String)> {
    let host = Host::new();
    let (member, _) = host.install("compile-subject", 0x71, "", component);
    let artifact = artifact(&member);
    compile
        .check(&artifact)
        .map_err(|refusal| (refusal.code, refusal.detail))
}

#[test]
fn a_component_the_runner_compiles_is_accepted() {
    assert_eq!(check(&echo(), &RunnerCompile::new(runner())), Ok(()));
}

#[test]
fn a_component_the_engine_refuses_is_launch_compile_failed() {
    let (code, detail) = check(
        br#"(component (core module (memory 1 1 shared)))"#,
        &RunnerCompile::new(runner()),
    )
    .unwrap_err();
    assert_eq!(code, CODE_COMPILE_FAILED, "{detail}");
    assert!(detail.contains("InvalidComponent"), "{detail}");
}

#[test]
fn an_unsupported_spirit_major_is_launch_compile_failed_naming_the_import() {
    let (code, detail) = check(
        br#"(component (import "maos:spirit/frames@3.0.0" (instance)))"#,
        &RunnerCompile::new(runner()),
    )
    .unwrap_err();
    assert_eq!(code, CODE_COMPILE_FAILED, "{detail}");
    assert!(detail.contains("maos:spirit/frames@3.0.0"), "{detail}");
}

#[test]
fn a_missing_runner_is_launch_gate_unavailable() {
    let (code, _) = check(
        &echo(),
        &RunnerCompile::new(PathBuf::from("/nonexistent/maos-wasm-runner")),
    )
    .unwrap_err();
    assert_eq!(code, CODE_GATE_UNAVAILABLE);
}

/// A stand-in runner: a copy of a system ELF program under a unique name (the sandboxed spawn
/// executes ELF programs only), so the mapping of other exits is witnessed without the real
/// runner and without compiling anything. Each is run as `<program> --compile-check`:
/// `false` exits 1, `ls` refuses the unknown option with exit 2 and a stderr line.
fn stub(host: &Host, program: &str, marker: &str) -> PathBuf {
    let path = host.path(marker);
    std::fs::copy(format!("/usr/bin/{program}"), &path).expect("a system program to stand in");
    path
}

fn check_stub(program: &str, marker: &str, timeout: Duration) -> (&'static str, String) {
    let host = Host::new();
    let (member, _) = host.install("compile-stub", 0x72, "", &echo());
    let artifact = artifact(&member);
    let compile = RunnerCompile::new(stub(&host, program, marker)).with_timeout(timeout);
    let refusal = compile.check(&artifact).unwrap_err();
    (refusal.code, refusal.detail)
}

#[test]
fn a_runner_that_exits_1_is_launch_gate_unavailable() {
    let (code, detail) = check_stub("false", "stub-runner-false", Duration::from_secs(20));
    assert_eq!(code, CODE_GATE_UNAVAILABLE, "{detail}");
}

/// The one witness that needs an executable which blocks whatever its arguments: a native stub
/// built with `rustc` (no system program ignores `--compile-check` and blocks).
#[test]
#[ignore = "expensive: builds a native stub runner with rustc; run in the expensive-tests CI job with `-- --ignored`"]
fn a_child_that_does_not_answer_in_time_is_unavailable_and_is_gone() {
    let host = Host::new();
    // The executable's name carries a marker the test searches the process table for.
    let marker = format!("stub-runner-blocks-{}", std::process::id());
    let source = host.path("stub-runner.rs");
    // Blocks on the stdin the bridge keeps open.
    std::fs::write(
        &source,
        "fn main() { let mut line = String::new(); let _ = std::io::stdin().read_line(&mut line); }",
    )
    .unwrap();
    let path = host.path(&marker);
    // expensive: rustc builds the blocking stub runner
    let status = std::process::Command::new("rustc")
        .args(["--edition", "2021", "-O", "-o"])
        .arg(&path)
        .arg(&source)
        .status()
        .expect("rustc builds the stub");
    assert!(status.success(), "the stub runner did not build");
    let (member, _) = host.install("compile-stub", 0x72, "", &echo());
    let artifact = artifact(&member);
    let refusal = RunnerCompile::new(path)
        .with_timeout(Duration::from_millis(1500))
        .check(&artifact)
        .unwrap_err();
    let (code, detail) = (refusal.code, refusal.detail);
    assert_eq!(code, CODE_GATE_UNAVAILABLE, "{detail}");
    assert!(detail.contains("did not answer in time"), "{detail}");
    std::thread::sleep(Duration::from_millis(500));
    let alive = std::fs::read_dir("/proc")
        .unwrap()
        .filter_map(Result::ok)
        .filter_map(|entry| std::fs::read(entry.path().join("cmdline")).ok())
        .any(|cmdline| String::from_utf8_lossy(&cmdline).contains(&marker));
    assert!(!alive, "the compile child outlived the call");
}

#[test]
fn the_exit_status_reaches_the_gate_from_the_sandboxed_child() {
    // The same kind of stand-in that exits 1 above maps to the compile refusal when it exits 2
    // (`ls` refusing the unknown option), with its stderr line as the detail: the exit status and
    // the pipe both cross the sandbox.
    let (code, detail) = check_stub("ls", "stub-runner-ls", Duration::from_secs(20));
    assert_eq!(code, CODE_COMPILE_FAILED, "{detail}");
    assert!(detail.contains("compile-check"), "{detail}");
}
