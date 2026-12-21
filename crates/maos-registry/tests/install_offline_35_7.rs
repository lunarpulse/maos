#![forbid(unsafe_code)]

//! Story 35.7 (D-35.7-11 A) — `install_signed_package_offline`: a `SignedPackage` in hand is
//! installed into a given registry root through the install-time checks `install` applies after a
//! fetch, and nothing outside that root is written.

use std::collections::BTreeSet;
use std::path::Path;

use maos_domain::ports::registry::{SignedPackage, SpiritId, TrustTier};
use maos_registry::compliance_verify::compute_fingerprint_hash;
use maos_registry::install::install_signed_package_offline;
use maos_registry::storage::LocalFsRegistryStorage;
use maos_spirit_abi::compliance::{
    ComplianceClaimEnvelope, CryptoProviderId, ExecutionContextFingerprint, ProviderEndpointPin,
    SandboxTier, SigningAlg,
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use sha2::Digest;

fn keypair(seed: u8) -> (Ed25519KeyPair, [u8; 32]) {
    let keypair = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).expect("deterministic test key");
    let public_key = keypair.public_key().as_ref().try_into().expect("32 bytes");
    (keypair, public_key)
}

fn manifest(version: &str) -> String {
    format!(
        "[class]\nname = \"offline-35-7\"\nversion = \"{version}\"\nabi = \"1.0\"\n\
         manifest_schema_version = 5\nmin_substrate_version = \"0.1.0\"\nforms = [\"wasm-component\"]\n\
         trust_tier = \"public-untrusted\"\ndescription = \"offline install fixture\"\nartifact = \"dist/spirit.wasm\"\n"
    )
}

fn envelope(
    manifest: &[u8],
    version: &str,
    keypair: &Ed25519KeyPair,
    public_key: [u8; 32],
) -> ComplianceClaimEnvelope {
    let manifest_hash: [u8; 32] = sha2::Sha256::digest(manifest).into();
    let fingerprint = ExecutionContextFingerprint {
        manifest_hash,
        spirit_version: version.into(),
        trust_tier: TrustTier::PublicUntrusted,
        sandbox_tier: SandboxTier::T0,
        capability_scope: BTreeSet::new(),
        provider_endpoint: ProviderEndpointPin {
            provider_id: String::new(),
            endpoint_url: String::new(),
            model_id: None,
        },
        crypto_provider: CryptoProviderId(String::new()),
    };
    let claim_bytes = serde_json::to_vec(&serde_json::json!({
        "fingerprint_hash": hex::encode(compute_fingerprint_hash(&fingerprint)),
        "trust_tier": "public_untrusted",
        "sandbox_tier": "t0",
        "capability_scope": [],
        "provider_endpoint": {"provider_id": "", "endpoint_url": ""},
        "crypto_provider": ""
    }))
    .expect("serialize the claim");
    ComplianceClaimEnvelope {
        signature: keypair
            .sign(&claim_bytes)
            .as_ref()
            .try_into()
            .expect("64 bytes"),
        attester_pubkey: public_key,
        claim_bytes,
        signing_alg: SigningAlg::Ed25519,
    }
}

fn package(seed: u8, version: &str, artifact: &[u8]) -> SignedPackage {
    let (keypair, public_key) = keypair(seed);
    let manifest = manifest(version);
    let mut hasher = sha2::Sha256::new();
    hasher.update((manifest.len() as u64).to_le_bytes());
    hasher.update(manifest.as_bytes());
    hasher.update((artifact.len() as u64).to_le_bytes());
    hasher.update(artifact);
    let signature = keypair.sign(&hasher.finalize());
    let envelope = envelope(manifest.as_bytes(), version, &keypair, public_key);
    SignedPackage::new(
        SpiritId::from("offline-35-7"),
        version.into(),
        manifest.into_bytes(),
        artifact.to_vec(),
        signature.as_ref().try_into().expect("64 bytes"),
        public_key,
        envelope,
    )
}

fn tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(base, &path, out);
            } else {
                let name = path.strip_prefix(base).unwrap().display().to_string();
                out.push((name, std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn a_signed_package_installs_into_the_given_root_as_install_lays_it_out() {
    let root = tempfile::tempdir().unwrap();
    let pkg = package(0x61, "1.0.0", b"artifact bytes");
    let manifest_path = install_signed_package_offline(root.path(), &pkg).expect("installs");

    // The inventory lists it and the path it names is the installed manifest.
    let inventory = LocalFsRegistryStorage::at_path(root.path().to_path_buf())
        .unwrap()
        .installed_manifests()
        .unwrap();
    assert_eq!(
        inventory,
        vec![("offline-35-7".to_owned(), manifest_path.clone())]
    );
    assert_eq!(std::fs::read(&manifest_path).unwrap(), pkg.manifest_toml);
    let generation = manifest_path.parent().unwrap();
    for file in ["artifact.bin", "signed_package.json", "origin.json"] {
        assert!(generation.join(file).is_file(), "{file}");
    }
    let stored: SignedPackage =
        serde_json::from_slice(&std::fs::read(generation.join("signed_package.json")).unwrap())
            .unwrap();
    assert_eq!(stored, pkg);
    assert!(
        root.path().join("installed-pins.json").is_file(),
        "the publisher ledger"
    );
}

#[test]
fn a_repeated_install_of_the_same_package_changes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let pkg = package(0x61, "1.0.0", b"artifact bytes");
    let first = install_signed_package_offline(root.path(), &pkg).unwrap();
    let before = tree(root.path());
    let second = install_signed_package_offline(root.path(), &pkg).expect("idempotent");
    assert_eq!(first, second);
    assert_eq!(tree(root.path()), before);
}

#[test]
fn what_install_refuses_is_refused_and_leaves_the_root_without_the_package() {
    let root = tempfile::tempdir().unwrap();
    // A tampered artifact: the publisher signature no longer verifies.
    let mut tampered = package(0x61, "1.0.0", b"artifact bytes");
    tampered.artifact_bytes.push(0);
    let refusal = install_signed_package_offline(root.path(), &tampered).unwrap_err();
    assert!(
        refusal.to_string().to_lowercase().contains("signature"),
        "{refusal}"
    );

    // A manifest whose identity differs from the package's.
    let mut renamed = package(0x61, "1.0.0", b"artifact bytes");
    renamed.version = "9.9.9".into();
    assert!(install_signed_package_offline(root.path(), &renamed).is_err());

    // A reserved shell name.
    let mut reserved = package(0x61, "1.0.0", b"artifact bytes");
    reserved.spirit_id = SpiritId::from("butler");
    assert!(install_signed_package_offline(root.path(), &reserved).is_err());

    let inventory = LocalFsRegistryStorage::at_path(root.path().to_path_buf())
        .unwrap()
        .installed_manifests()
        .unwrap();
    assert!(inventory.is_empty(), "{inventory:?}");
}

#[test]
fn a_different_publisher_of_an_installed_name_is_refused() {
    let root = tempfile::tempdir().unwrap();
    install_signed_package_offline(root.path(), &package(0x61, "1.0.0", b"a")).unwrap();
    let before = tree(root.path());
    // Same name, another key, a new version: the root's ledger pins the first publisher.
    let refusal =
        install_signed_package_offline(root.path(), &package(0x62, "1.1.0", b"b")).unwrap_err();
    assert!(
        refusal.to_string().to_lowercase().contains("publisher"),
        "{refusal}"
    );
    assert_eq!(tree(root.path()), before);
}
