//! Story 35.7 slice 1 — one compile function shared by the runner and launch preflight.
//!
//! `maos_wasm_host::compile::compile_check` and `maos-wasm-runner --compile-check` judge a
//! component with the runner's own engine configuration and its two late refusals.
#![cfg(target_os = "linux")]

use maos_wasm_host::compile::{compile_check, CompileFailure};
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
    assert_eq!(compile_check(echo()), Ok(()));
}

#[test]
fn a_component_the_engine_refuses_is_a_compile_failure() {
    match compile_check(shared_memory_component()) {
        Err(CompileFailure::Compile(message)) => {
            assert!(message.contains("component compile failed"), "{message}");
        }
        other => panic!("expected Compile, got {other:?}"),
    }
}

#[test]
fn garbage_bytes_are_a_compile_failure() {
    assert!(matches!(
        compile_check(b"not a component".to_vec()),
        Err(CompileFailure::Compile(_))
    ));
}

#[test]
fn an_unsupported_spirit_major_is_an_incompatible_world() {
    assert_eq!(
        compile_check(frames_v3_component()),
        Err(CompileFailure::IncompatibleWorld(
            "maos:spirit/frames@3.0.0".into()
        ))
    );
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
