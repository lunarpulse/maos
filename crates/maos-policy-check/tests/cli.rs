//! The `policy-check` binary: exit codes, the JSON report, and what it never prints.
//!
//! **Plants (one site each):**
//! - `src/main.rs`, `print`: exit `0` for every report → red: all tests here.
//! - `src/report.rs`, `RequestValues`: add a field that carries the process environment →
//!   red: `a_counterexample_report_holds_request_values_and_no_secret`.

mod support;

use std::process::Command;

use support::{fake_solver, real_solver, MatrixOnDisk, FORBIDDEN_PERMIT, MATRIX, SAFE_POLICY};

const SENTINEL: &str = "MAOS_SENTINEL_s3cr3t-do-not-print";

fn tool() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_maos-policy-check"));
    // A secret in the tool's own environment, as the Host's would be.
    command.env("MAOS_SENTINEL_SECRET", SENTINEL);
    command.env("MAOS_BEARER_TOKEN", SENTINEL);
    command
}

fn write(dir: &std::path::Path, name: &str, text: &str) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, text).expect("write");
    path
}

#[test]
fn a_counterexample_report_holds_request_values_and_no_secret() {
    let Some(solver) = real_solver() else { return };
    let dir = tempfile::tempdir().expect("tempdir");
    let policy = write(dir.path(), "policy.cedar", FORBIDDEN_PERMIT);
    let matrix = MatrixOnDisk::write(dir.path(), MATRIX);
    let output = tool()
        .arg("analyse")
        .args(["--policy"])
        .arg(&policy)
        .arg("--matrix")
        .arg(&matrix.path)
        .args(["--matrix-sha256", &matrix.sha256])
        .arg("--solver")
        .arg(&solver)
        .output()
        .expect("run policy-check");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(10), "{stdout}{stderr}");
    let report: serde_json::Value = serde_json::from_str(stdout.trim()).expect("one JSON report");
    assert_eq!(report["result"], "counterexample");
    assert_eq!(report["request"]["action"], "approval.approve");
    assert_eq!(report["request"]["actor_kind"], "single_bearer");
    for text in [&stdout, &stderr] {
        assert!(
            !text.contains(SENTINEL),
            "the secret reached the output: {text}"
        );
    }
}

#[test]
fn a_safe_policy_exits_zero_and_only_a_safe_policy_does() {
    let Some(solver) = real_solver() else { return };
    let dir = tempfile::tempdir().expect("tempdir");
    let policy = write(dir.path(), "policy.cedar", SAFE_POLICY);
    let matrix = MatrixOnDisk::write(dir.path(), MATRIX);
    let output = tool()
        .arg("analyse")
        .arg("--policy")
        .arg(&policy)
        .arg("--matrix")
        .arg(&matrix.path)
        .args(["--matrix-sha256", &matrix.sha256])
        .arg("--solver")
        .arg(&solver)
        .output()
        .expect("run policy-check");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("\"result\":\"safe\""));
}

#[test]
fn a_missing_solver_is_solver_unavailable_and_exits_non_zero() {
    let dir = tempfile::tempdir().expect("tempdir");
    let policy = write(dir.path(), "policy.cedar", SAFE_POLICY);
    let matrix = MatrixOnDisk::write(dir.path(), MATRIX);
    let missing = dir.path().join("no-such-cvc5");
    let output = tool()
        .arg("analyse")
        .arg("--policy")
        .arg(&policy)
        .arg("--matrix")
        .arg(&matrix.path)
        .args(["--matrix-sha256", &matrix.sha256])
        .arg("--solver")
        .arg(&missing)
        .output()
        .expect("run policy-check");
    assert_eq!(output.status.code(), Some(15));
    assert!(String::from_utf8_lossy(&output.stdout).contains("\"result\":\"solver_unavailable\""));

    // No solver named anywhere (the environment variable is not set either).
    let output = tool()
        .env_remove("POLICY_CHECK_CVC5")
        .arg("analyse")
        .arg("--policy")
        .arg(&policy)
        .arg("--matrix")
        .arg(&matrix.path)
        .args(["--matrix-sha256", &matrix.sha256])
        .output()
        .expect("run policy-check");
    assert_eq!(output.status.code(), Some(15));
}

#[test]
fn a_solver_that_is_not_the_pinned_executable_is_refused_by_the_cli() {
    // The CLI has no flag for the digest: a stand-in is never the pinned cvc5 of this platform.
    let dir = tempfile::tempdir().expect("tempdir");
    let stand_in = fake_solver(
        dir.path(),
        "echo unknown",
        std::time::Duration::from_secs(5),
    );
    let policy = write(dir.path(), "policy.cedar", SAFE_POLICY);
    let matrix = MatrixOnDisk::write(dir.path(), MATRIX);
    let output = tool()
        .arg("analyse")
        .arg("--policy")
        .arg(&policy)
        .arg("--matrix")
        .arg(&matrix.path)
        .args(["--matrix-sha256", &matrix.sha256])
        .arg("--solver")
        .arg(&stand_in.solver)
        .output()
        .expect("run policy-check");
    assert_eq!(output.status.code(), Some(15));
}

#[test]
fn a_relative_solver_path_is_refused_not_searched_for() {
    let dir = tempfile::tempdir().expect("tempdir");
    let policy = write(dir.path(), "policy.cedar", SAFE_POLICY);
    let matrix = MatrixOnDisk::write(dir.path(), MATRIX);
    let output = tool()
        .current_dir(dir.path())
        .args(["analyse", "--policy"])
        .arg(&policy)
        .arg("--matrix")
        .arg(&matrix.path)
        .args(["--matrix-sha256", &matrix.sha256, "--solver", "cvc5"])
        .output()
        .expect("run policy-check");
    assert_eq!(output.status.code(), Some(15));
    assert!(String::from_utf8_lossy(&output.stdout).contains("must be absolute"));
}

#[test]
fn the_report_states_the_attribute_allowlist_the_proof_assumes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let policy = write(dir.path(), "policy.cedar", SAFE_POLICY);
    let output = tool()
        .args(["analyse", "--policy"])
        .arg(&policy)
        .output()
        .expect("run policy-check");
    let report: serde_json::Value =
        serde_json::from_str(String::from_utf8_lossy(&output.stdout).trim()).expect("JSON");
    assert_eq!(report["assumed_attribute_allowlist"], serde_json::json!([]));
}

#[test]
fn a_usage_error_exits_two() {
    let output = tool().arg("analyse").output().expect("run policy-check");
    assert_eq!(output.status.code(), Some(2));
    let output = tool().arg("frobnicate").output().expect("run policy-check");
    assert_eq!(output.status.code(), Some(2));
}
