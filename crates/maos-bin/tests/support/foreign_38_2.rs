//! Story 38.2 — what a foreign admission test needs: a stub runtime, a signed two-entry image lock, the two
//! manifests and signed packages.
#![allow(dead_code)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use maos_bin::launch_preflight::Member;
use maos_domain::ports::registry::SignedPackage;
use maos_domain::sandbox::{
    ContainerRuntimeKind, ImageAttestationId, T3ImageAttestation, T3ImageEntry,
};
use maos_kernel_core::security::sandbox::t3::runtime_detect::ContainerRuntime;
use maos_spirit_cli::publish::{build_signed_package, PublishArgs};
use ring::signature::{Ed25519KeyPair, KeyPair};

pub const PIN: &str = "registry.example/agents/echo";
pub const DEFAULT_PIN: &str = "registry.example/maos/default";
pub const DIGEST: [u8; 32] = [0xB7; 32];
pub const SEED: [u8; 32] = [0x5A; 32];

/// What the stub runtime answers about the pinned image.
pub struct Answers {
    pub rootless: &'static str,
    pub staged: &'static str,
    pub config: &'static str,
    /// The top-level `HealthCheck` of the whole inspect document, where podman puts it.
    pub health: &'static str,
}

impl Default for Answers {
    fn default() -> Self {
        Self {
            rootless: "true",
            staged: "b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7b7",
            config: r#"{"Entrypoint":["/agent"]}"#,
            health: "null",
        }
    }
}

/// Write the stub runtime into `dir`: one line per call in `dir/calls`.
pub fn stub_runtime(dir: &Path, answers: &Answers) {
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> {calls}\ncase \"$*\" in\n  info*) echo {rootless};;\n  *RepoDigests*) echo '[\"{PIN}@sha256:{staged}\"]';;\n  *Architecture*) echo {arch};;\n  *'json .Config'*) printf '%s\\n' '{config}';;\n  *'json .}}'*) printf '%s\\n' '{{\"HealthCheck\":{health}}}';;\n  *) exit 1;;\nesac\n",
        calls = dir.join("calls").display(),
        rootless = answers.rootless,
        staged = answers.staged,
        config = answers.config,
        health = answers.health,
        arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "amd64" },
    );
    let path = dir.join("podman");
    executable(&path, &script);
}

pub fn stub(dir: &Path) -> ContainerRuntime {
    ContainerRuntime {
        kind: ContainerRuntimeKind::Podman,
        path: dir.join("podman"),
        version: "stub".into(),
    }
}

/// The public key of the test signer of image locks.
pub fn anchor() -> [u8; 32] {
    Ed25519KeyPair::from_seed_unchecked(&SEED)
        .unwrap()
        .public_key()
        .as_ref()
        .try_into()
        .unwrap()
}

/// Write `dir/image.lock`: the default entry and the agent's, signed by the test key.
pub fn write_lock(dir: &Path, tamper: bool) {
    write_lock_for(dir, tamper, PIN, DIGEST);
}

/// [`write_lock`] with the agent's image named.
pub fn write_lock_for(dir: &Path, tamper: bool, pin: &str, digest: [u8; 32]) {
    let entries = vec![
        T3ImageEntry::new(DEFAULT_PIN, [0x11; 32], "default", true).unwrap(),
        T3ImageEntry::new(pin, digest, "agent", false).unwrap(),
    ];
    let mut signature: [u8; 64] = Ed25519KeyPair::from_seed_unchecked(&SEED)
        .unwrap()
        .sign(&serde_json::to_vec(&entries).unwrap())
        .as_ref()
        .try_into()
        .unwrap();
    signature[0] ^= u8::from(tamper);
    let lock = T3ImageAttestation::new(
        ImageAttestationId([3; 32]),
        1,
        1,
        entries,
        signature,
        anchor(),
    )
    .unwrap();
    std::fs::write(
        dir.join("image.lock"),
        serde_json::to_vec(&vec![lock]).unwrap(),
    )
    .unwrap();
}

/// Make `path` a program holding `text`. A child process writes it: this one never has it open for writing, so no child
/// another test thread is starting can hold it and have it refused as busy.
pub fn executable(path: &Path, text: &str) {
    let source = path.with_extension("source");
    std::fs::write(&source, text).unwrap();
    std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o700)).unwrap();
    let copied = std::process::Command::new("cp")
        .arg(&source)
        .arg(path)
        .status();
    assert!(copied.unwrap().success());
}

/// A package of `manifest` signed by the publisher `[seed; 32]`, built under `work`.
pub fn sign(work: &Path, seed: u8, manifest: &str) -> SignedPackage {
    std::fs::create_dir_all(work).unwrap();
    let key = work.join("signing.key");
    std::fs::write(&key, format!("{seed:02x}").repeat(32)).unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::write(work.join("manifest.toml"), manifest).unwrap();
    std::fs::write(work.join("artifact.bin"), b"no component").unwrap();
    build_signed_package(&PublishArgs {
        tier: "local".into(),
        manifest: work.join("manifest.toml"),
        artifact: work.join("artifact.bin"),
        signing_key: Some(key),
        signing_key_env: None,
        registry_uri: None,
        compliance_claim: None,
        dry_run: true,
    })
    .expect("sign the package")
}

/// The pins file anchoring `package`'s publisher under `agent`.
pub fn pins_json(package: &SignedPackage) -> String {
    format!(
        r#"{{"version":1,"pins":[{{"kind":"spirit","name":"agent","keys":[{{"algorithm":"ed25519","public_key":"{}"}}]}}]}}"#,
        hex::encode(package.publisher_pubkey)
    )
}

/// Lay `package` out in `dir` as an installed Spirit.
pub fn install(dir: &Path, package: &SignedPackage) -> Member {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("manifest.toml"), &package.manifest_toml).unwrap();
    std::fs::write(dir.join("artifact.bin"), &package.artifact_bytes).unwrap();
    std::fs::write(
        dir.join("signed_package.json"),
        serde_json::to_vec(package).unwrap(),
    )
    .unwrap();
    Member {
        name: "agent".into(),
        manifest: dir.join("manifest.toml"),
    }
}

pub fn container(pin: &str, extra_container: &str, rest: &str) -> String {
    format!(
        r#"[class]
name = "agent"
version = "1.0.0"
abi = "1.0"
manifest_schema_version = 10
min_substrate_version = "0.1.0"
forms = ["container"]
trust_tier = "local"
description = "a fixture agent"

[container]
image_pin = "{pin}"
executable = "bin/agent"
wire = "adr032"
{extra_container}

[sandbox]
tier = "T3"
{rest}
"#
    )
}

pub fn acp(pin: &str, fs: &str) -> String {
    format!(
        r#"[cli_wrapper]
manifest_schema_version = 3
class_name = "agent"
class_version = "1.0.0"
command = "bin/docker-agent"
argv_prefix = ["serve", "acp", "agent.yaml"]
output_shape_version = "acp-v1"
protocol = "acp"

[cli_wrapper.posture]
stdio_shape = "json_rpc_over_stdio"
control_channel = "signals"
shutdown_signal = "SIGTERM"

[cli_wrapper.acp]
protocol_version = 1
image_pin = "{pin}"

[cli_wrapper.acp.fs]
{fs}

[sandbox]
tier = "T3"
"#
    )
}

pub const FS: &str = "read_roots = [\"project\"]\nwrite_roots = [\"project\"]";
pub const TOOLS: &str = "\n[capabilities.required.tool_call]\ntools = [\"echo\"]";
