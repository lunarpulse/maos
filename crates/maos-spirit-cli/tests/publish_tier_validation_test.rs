//! Story 7.2 AC2 §2.7–§2.9 — tier flag validation.

use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use maos_spirit_cli::publish::{build_signed_package, parse_tier_arg, PublishArgs};

fn write_temp(contents: &[u8], suffix: &str) -> std::path::PathBuf {
    // A counter, not the clock: two parallel tests can read the same nanosecond.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut path = std::env::temp_dir();
    let stem = format!(
        "maos-spirit-cli-tier-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    path.push(format!("{stem}{suffix}"));
    let mut f = std::fs::File::create(&path).unwrap();
    f.write_all(contents).unwrap();

    // Unix key permissions mirror the production Unix-only check.
    #[cfg(unix)]
    if suffix.ends_with(".key") {
        let perms = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(&path, perms).unwrap();
    }

    path
}

fn manifest(tier: &str) -> Vec<u8> {
    format!(
        r#"name = "tier-spirit"
version = "0.1.0"
trust_tier = "{tier}"
sandbox_tier = "t0"
capability_scope = []
provider_id = "anthropic"
endpoint_url = "https://api.anthropic.com"
crypto_provider = "ring"
"#
    )
    .into_bytes()
}

fn hex_key() -> Vec<u8> {
    b"1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef".to_vec()
}

#[test]
fn accepts_public_vetted_via_parse_tier() {
    // Story 13.4 (FR37 / ADR-056) — un-deferred at publish; the vetted tier is a
    // declared aspiration, inert until an attestation promotes it at admission.
    use maos_domain::ports::registry::TrustTier;
    assert!(matches!(
        parse_tier_arg("public_vetted"),
        Ok(TrustTier::PublicVetted)
    ));
}

#[test]
fn rejects_unknown_tier_via_parse_tier() {
    let err = parse_tier_arg("zonk").unwrap_err();
    assert!(err.to_string().contains("zonk"));
}

#[test]
fn rejects_tier_mismatch_with_manifest() {
    let m = write_temp(&manifest("public_untrusted"), ".toml");
    let a = write_temp(b"x", ".bin");
    let k = write_temp(&hex_key(), ".key");

    let args = PublishArgs {
        tier: "local".into(), // mismatch
        manifest: m,
        artifact: a,
        signing_key: Some(k),
        signing_key_env: None,
        registry_uri: None,
        compliance_claim: None,
        dry_run: true,
    };
    let err = build_signed_package(&args).unwrap_err();
    let s = err.to_string();
    assert!(
        s.contains("tier mismatch") && s.contains("local") && s.contains("public_untrusted"),
        "expected tier mismatch diagnostic, got: {s}"
    );
}
