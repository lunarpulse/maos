//! Shared by the story 35.7 launch tests: a scratch Host with installed, signed packages.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use maos_bin::launch_preflight::Member;
use maos_bin::publisher_trust::PublisherPins;
use maos_kernel_core::iac::TransparencyLogAdapter;
use maos_spirit_cli::publish::{build_signed_package, PublishArgs};

pub fn manifest(name: &str, extra: &str) -> String {
    format!(
        r#"[class]
name = "{name}"
description = "launch preflight witness"
version = "1.0.0"
abi = "1.0"
manifest_schema_version = 9
min_substrate_version = "0.1.0-alpha.1"
forms = ["wasm-component"]
artifact = "dist/spirit.wasm"
trust_tier = "public-untrusted"
[posture]
default = "assistive"
allowed_max = "assistive"
[output_shape]
required_fields = ["introduction"]
[budget]
context_window_size = 4096
time_cap_seconds = 30
[resources]
fd_max = 64
[sandbox]
tier = "T2"
[scheduling]
priority_weight = 100
idle_window_ms = 2000
[lifecycle]
enabled_hooks = []
[capabilities.required.iac]
send = ["spirit:peer"]
[capabilities.required.log]
recall = true
{extra}"#
    )
}

pub fn echo() -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/wasm/echo_spirit_component.wasm"),
    )
    .expect("echo component fixture")
}

/// One scratch Host: a registry root of installed packages, a log file kept open (a live Host),
/// an archive root and a CRL directory.
pub struct Host {
    pub dir: tempfile::TempDir,
    _writer: TransparencyLogAdapter,
}

impl Host {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for sub in ["registry", "archive", "crl", "data"] {
            std::fs::create_dir_all(dir.path().join(sub)).unwrap();
        }
        let writer = TransparencyLogAdapter::open(&dir.path().join("data/log.sqlite"), 1).unwrap();
        Self {
            dir,
            _writer: writer,
        }
    }

    /// The Host's log writer (a live Host keeps it open).
    pub fn writer(&self) -> &TransparencyLogAdapter {
        &self._writer
    }

    pub fn path(&self, sub: &str) -> PathBuf {
        self.dir.path().join(sub)
    }

    /// Install a package named `name` signed by `[seed; 32]` as `maosctl spirit install` lays it
    /// out; returns the member and the publisher's hex key.
    pub fn install(&self, name: &str, seed: u8, extra: &str, component: &[u8]) -> (Member, String) {
        let (pkg, key) = signed_package(
            &self.path(&format!("work-{name}")),
            name,
            seed,
            extra,
            component,
        );
        let installed = self.path(&format!("registry/installed/{name}/1.0.0-witness"));
        std::fs::create_dir_all(installed.join("dist")).unwrap();
        std::fs::write(installed.join("manifest.toml"), &pkg.manifest_toml).unwrap();
        std::fs::write(installed.join("artifact.bin"), &pkg.artifact_bytes).unwrap();
        std::fs::write(installed.join("dist/spirit.wasm"), &pkg.artifact_bytes).unwrap();
        std::fs::write(
            installed.join("signed_package.json"),
            serde_json::to_vec(&pkg).unwrap(),
        )
        .unwrap();
        (
            Member {
                name: name.into(),
                manifest: installed.join("manifest.toml"),
            },
            hex::encode(pkg.publisher_pubkey),
        )
    }
}

pub fn pins(entries: &[(&str, &str)]) -> PublisherPins {
    let pins: Vec<String> = entries
        .iter()
        .map(|(name, key)| {
            format!(
                r#"{{"kind":"spirit","name":"{name}","keys":[{{"algorithm":"ed25519","public_key":"{key}"}}]}}"#
            )
        })
        .collect();
    PublisherPins::parse(format!(r#"{{"version":1,"pins":[{}]}}"#, pins.join(",")).as_bytes())
        .unwrap()
}

/// The held, verified component of an installed `member` — what the launch-artifact gate builds.
#[cfg(feature = "wasm-host")]
pub fn artifact(member: &Member) -> maos_bin::launch_preflight::Artifact {
    let crypto = maos_kernel_core::security::RingCryptoProvider;
    let launch = maos_registry::install::verify_installed_launch(
        &member.name,
        &member.manifest,
        &crypto,
        "ring",
        &|_| None,
    )
    .expect("the scratch package verifies");
    let mut gated = maos_bin::admission::gate_manifest(&launch.manifest_toml, &|_| false)
        .expect("the scratch manifest passes gate_manifest");
    gated.bind_registry_publisher(&launch.publisher);
    maos_bin::spirit_session::LaunchArtifact::from_verified(
        launch.component.expect("a held component"),
        &gated,
    )
    .expect("the receipt matches the gated manifest")
}

/// A package named `name` signed by the publisher `[seed; 32]` (`maos-spirit publish --dry-run`'s
/// own builder), built under `work`; returns it and the publisher's hex key.
pub fn signed_package(
    work: &Path,
    name: &str,
    seed: u8,
    extra: &str,
    component: &[u8],
) -> (maos_domain::ports::registry::SignedPackage, String) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(work).unwrap();
    let (key, manifest_path, artifact) = (
        work.join("signing.key"),
        work.join("manifest.toml"),
        work.join("artifact.wasm"),
    );
    std::fs::write(&key, format!("{seed:02x}").repeat(32)).unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::write(&manifest_path, manifest(name, extra)).unwrap();
    std::fs::write(&artifact, component).unwrap();
    let pkg = build_signed_package(&PublishArgs {
        tier: "public_untrusted".into(),
        manifest: manifest_path,
        artifact,
        signing_key: Some(key),
        signing_key_env: None,
        registry_uri: None,
        compliance_claim: None,
        dry_run: true,
    })
    .expect("sign the witness package");
    let hex = hex::encode(pkg.publisher_pubkey);
    (pkg, hex)
}

/// A signed revocation list naming `class` over `range`, as the file the revocation poller reads
/// (`latest.signed.json`), and the trust anchor (hex) that verifies it.
pub fn signed_crl(class: &str, range: &str) -> (Vec<u8>, String) {
    use maos_domain::revocation::{
        canonical_entries_bytes, CrlId, RevocationEntry, RevocationOrigin, SignedRevocationList,
    };
    let seed = [7u8; 32];
    let keypair = ring::signature::Ed25519KeyPair::from_seed_unchecked(&seed).unwrap();
    let anchor: [u8; 32] = ring::signature::KeyPair::public_key(&keypair)
        .as_ref()
        .try_into()
        .unwrap();
    let entries = vec![RevocationEntry::new(class, range, "compromised", None).unwrap()];
    let signature: [u8; 64] = maos_domain::ports::CryptoProvider::sign_capability_token(
        &maos_kernel_core::security::RingCryptoProvider,
        &seed,
        &canonical_entries_bytes(&entries).unwrap(),
    )
    .unwrap()
    .try_into()
    .unwrap();
    let list = SignedRevocationList::new(
        CrlId::from_entries(&entries).unwrap(),
        1,
        0,
        RevocationOrigin::Operator,
        entries,
        signature,
        anchor,
    )
    .unwrap();
    (serde_json::to_vec(&list).unwrap(), hex::encode(anchor))
}
