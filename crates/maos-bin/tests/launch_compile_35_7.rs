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

/// A stand-in runner: a native executable built from `main_body` (the sandboxed spawn executes
/// ELF programs only), so the mapping of other exits is witnessed without the real runner.
fn stub_name(main_body: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    main_body.hash(&mut hasher);
    format!("stub-runner-{:016x}", hasher.finish())
}

fn stub(host: &Host, main_body: &str) -> PathBuf {
    let source = host.path("stub-runner.rs");
    std::fs::write(&source, format!("fn main() {{ {main_body} }}")).unwrap();
    let path = host.path(&stub_name(main_body));
    let status = std::process::Command::new("rustc")
        .args(["--edition", "2021", "-O", "-o"])
        .arg(&path)
        .arg(&source)
        .status()
        .expect("rustc builds the stub");
    assert!(status.success(), "the stub runner did not build");
    path
}

fn check_stub(body: &str, timeout: Duration) -> (&'static str, String) {
    let host = Host::new();
    let (member, _) = host.install("compile-stub", 0x72, "", &echo());
    let artifact = artifact(&member);
    let compile = RunnerCompile::new(stub(&host, body)).with_timeout(timeout);
    let refusal = compile.check(&artifact).unwrap_err();
    (refusal.code, refusal.detail)
}

#[test]
fn a_runner_that_exits_1_is_launch_gate_unavailable() {
    let (code, detail) = check_stub("std::process::exit(1)", Duration::from_secs(20));
    assert_eq!(code, CODE_GATE_UNAVAILABLE, "{detail}");
}

#[test]
fn a_child_that_does_not_answer_in_time_is_unavailable_and_is_gone() {
    // The stub's executable name carries a marker the test searches the process table for.
    let seconds = 7000 + std::process::id() % 1000;
    // Blocks on the stdin the bridge keeps open; the number only makes the executable's name
    // unique to this test.
    let body = format!("let _ = {seconds}; let mut line = String::new(); let _ = std::io::stdin().read_line(&mut line);");
    let marker = stub_name(&body);
    let (code, detail) = check_stub(&body, Duration::from_millis(1500));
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
    // The same stub that exits 1 above maps to the compile refusal when it exits 3, with its
    // stderr line as the detail: the exit status and the pipe both cross the sandbox.
    let (code, detail) = check_stub(
        r#"eprintln!("stub-says-no"); std::process::exit(3)"#,
        Duration::from_secs(20),
    );
    assert_eq!(code, CODE_COMPILE_FAILED, "{detail}");
    assert!(detail.contains("stub-says-no"), "{detail}");
}
