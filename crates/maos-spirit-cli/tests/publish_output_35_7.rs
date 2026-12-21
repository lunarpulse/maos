#![cfg(unix)]
//! Story 35.7 (D-35.7-11 A) — `maos-spirit publish --dry-run --output <file>` writes the
//! `SignedPackage` JSON that `maos preflight --package` and `maos-spirit validate --host --package`
//! read; `--output` without `--dry-run` publishes nothing and is refused.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use maos_domain::ports::registry::SignedPackage;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn run(dir: &Path, extra: &[&str]) -> std::process::Output {
    let manifest = std::fs::read_to_string(repo().join("templates/spirit-ts/manifest.toml"))
        .unwrap()
        .replace("{{project-name}}", "domain-spirit");
    std::fs::write(dir.join("manifest.toml"), manifest).unwrap();
    std::fs::copy(
        repo().join("tests/fixtures/wasm/echo_spirit_component.wasm"),
        dir.join("spirit.wasm"),
    )
    .unwrap();
    let key = dir.join("signing.key");
    std::fs::write(&key, "53".repeat(32)).unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    Command::new(env!("CARGO_BIN_EXE_maos-spirit"))
        .args(["publish", "--tier=public_untrusted", "--manifest"])
        .arg(dir.join("manifest.toml"))
        .arg("--artifact")
        .arg(dir.join("spirit.wasm"))
        .arg("--signing-key")
        .arg(&key)
        .args(extra)
        .env("HOME", dir.join("home"))
        .output()
        .unwrap()
}

#[test]
fn a_dry_run_writes_the_signed_package_json_and_prints_its_summary() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("package.json");
    let out = run(
        dir.path(),
        &["--dry-run", "--output", output.to_str().unwrap()],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let pkg: SignedPackage = serde_json::from_slice(&std::fs::read(&output).unwrap()).unwrap();
    assert_eq!(pkg.spirit_id.as_str(), "domain-spirit");
    assert_eq!(pkg.version, "0.1.0");
    assert!(
        maos_registry::admission::verify_publisher_sig(&pkg),
        "the written package verifies"
    );
    let summary: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(summary["outcome"], "dry_run");
    assert_eq!(
        summary["signed_package_summary"]["signature_hex"],
        hex::encode(pkg.signature)
    );
}

#[test]
fn output_without_dry_run_is_refused_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("package.json");
    let out = run(dir.path(), &["--output", output.to_str().unwrap()]);
    assert!(!out.status.success());
    assert!(!output.exists());
}
