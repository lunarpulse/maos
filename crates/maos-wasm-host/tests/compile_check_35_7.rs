//! Story 35.7 slice 1 — one compile function shared by the runner and launch preflight.
//!
//! `maos_wasm_host::compile::compile_check` and `maos-wasm-runner --compile-check` judge a
//! component with the runner's own engine configuration and its two late refusals.
#![cfg(target_os = "linux")]

use maos_wasm_host::compile::{compile_check, CompileFailure, ServedImports};
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[path = "../../../tests/harness/layout.rs"]
mod layout;

fn echo() -> Vec<u8> {
    std::fs::read(format!(
        "{}/../../tests/fixtures/wasm/echo_spirit_component.wasm",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("echo fixture")
}

/// A core module with a shared memory: syntactically a component, refused by `Component::new`
/// because the runner's engine configuration switches threads off.
fn shared_memory_component() -> Vec<u8> {
    br#"(component (core module (memory 1 1 shared)))"#.to_vec()
}

/// A component importing a `maos:spirit/frames` major this runner does not implement.
fn frames_v3_component() -> Vec<u8> {
    br#"(component (import "maos:spirit/frames@3.0.0" (instance)))"#.to_vec()
}

#[test]
fn echo_fixture_compiles() {
    assert_eq!(compile_check(echo(), ServedImports::default()), Ok(()));
}

#[test]
fn a_component_the_engine_refuses_is_a_compile_failure() {
    match compile_check(shared_memory_component(), ServedImports::default()) {
        Err(CompileFailure::Compile(message)) => {
            assert!(message.contains("component compile failed"), "{message}");
        }
        other => panic!("expected Compile, got {other:?}"),
    }
}

#[test]
fn garbage_bytes_are_a_compile_failure() {
    assert!(matches!(
        compile_check(b"not a component".to_vec(), ServedImports::default()),
        Err(CompileFailure::Compile(_))
    ));
}

#[test]
fn an_unsupported_spirit_major_is_an_incompatible_world() {
    assert_eq!(
        compile_check(frames_v3_component(), ServedImports::default()),
        Err(CompileFailure::IncompatibleWorld(
            "maos:spirit/frames@3.0.0".into()
        ))
    );
}

/// Stories 38.1 and 38.8 — the two model interfaces: a component that imports one its manifest does not declare, or
/// at another major, is refused by the compile check and by the runner before anything of it runs.
#[test]
fn a_component_importing_a_model_interface_is_an_incompatible_world() {
    for name in [
        "maos:spirit/inference@2.5.0",
        "maos:spirit/tool-call@2.5.0",
        "maos:spirit/inference@3.0.0",
    ] {
        let bytes = format!(r#"(component (import "{name}" (instance)))"#).into_bytes();
        assert_eq!(
            compile_check(bytes.clone(), ServedImports::default()),
            Err(CompileFailure::IncompatibleWorld(name.into()))
        );
        let (code, stderr) = runner_exit(&bytes);
        assert_eq!(code, 2, "{stderr}");
        assert!(stderr.contains(name), "{stderr}");
    }
    // Declared, each is served on its own; the other one and another major still are not.
    let served = |inference, tool_call| ServedImports {
        inference,
        tool_call,
    };
    let component =
        |name: &str| format!(r#"(component (import "{name}" (instance)))"#).into_bytes();
    for (name, served, accepted) in [
        ("maos:spirit/inference@2.5.0", served(true, false), true),
        ("maos:spirit/tool-call@2.5.0", served(false, true), true),
        ("maos:spirit/inference@2.5.0", served(false, true), false),
        ("maos:spirit/tool-call@2.5.0", served(true, false), false),
        ("maos:spirit/inference@3.0.0", served(true, true), false),
    ] {
        assert_eq!(
            compile_check(component(name), served).is_ok(),
            accepted,
            "{name}"
        );
    }
    // The interfaces 2.4.0 guests import stay admitted at the new minor.
    for name in [
        "maos:spirit/recall@2.5.0",
        "maos:spirit/context@2.4.0",
        "maos:spirit/skills@2.5.0",
    ] {
        let bytes = format!(r#"(component (import "{name}" (instance)))"#).into_bytes();
        assert_eq!(
            compile_check(bytes, ServedImports::default()),
            Ok(()),
            "{name}"
        );
    }
}

fn runner() -> PathBuf {
    let path = layout::binary("maos-wasm-runner", env!("CARGO_BIN_EXE_maos-wasm-runner"));
    assert!(path.exists(), "runner binary missing at {}", path.display());
    path
}

fn runner_exit(bytes: &[u8]) -> (i32, String) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("component.wasm");
    std::fs::write(&path, bytes).unwrap();
    let out = Command::new(runner())
        .arg("--compile-check")
        .arg("--component")
        .arg(&path)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.stdout.is_empty(),
        "compile-check mode speaks no stdio protocol"
    );
    (
        out.status.code().expect("runner exit code"),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn runner_compile_check_exits_0_3_and_2() {
    assert_eq!(runner_exit(&echo()).0, 0);
    let (code, stderr) = runner_exit(&shared_memory_component());
    assert_eq!(code, 3, "{stderr}");
    let (code, stderr) = runner_exit(&frames_v3_component());
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("maos:spirit/frames@3.0.0"), "{stderr}");
}

/// The compile child runs under bounded resources (review of story 35.7): address space, CPU
/// seconds equal to the compile timeout, few descriptors, no core file. The runner's test mode
/// applies the same function and reports what is in force.
#[test]
fn the_compile_child_applies_its_resource_limits() {
    let out = Command::new(runner())
        .arg("--report-limits")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        stderr.trim(),
        format!(
            "as={} cpu={} nofile={} core=0",
            maos_wasm_host::compile::COMPILE_CHECK_ADDRESS_SPACE,
            maos_wasm_host::compile::COMPILE_TIMEOUT.as_secs(),
            maos_wasm_host::compile::COMPILE_CHECK_NOFILE,
        )
    );
}

/// A limit that cannot be set is a refusal to compile, not an unbounded compile: with the hard
/// descriptor limit already below the bound, the runner exits 1 (which the gate maps to
/// `launch_gate_unavailable`), never 0, 2 or 3. An allocation-bomb component is not constructed
/// here; only the application of the limits is witnessed.
#[test]
fn a_limit_that_cannot_be_set_fails_closed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("component.wasm");
    std::fs::write(&path, echo()).unwrap();
    let status = Command::new("sh")
        .arg("-c")
        .arg("ulimit -n 16 && exec \"$0\" --compile-check --component \"$1\"")
        .arg(runner())
        .arg(&path)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(
        status.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&status.stderr)
    );
    assert!(String::from_utf8_lossy(&status.stderr).contains("RLIMIT_NOFILE"));
}
