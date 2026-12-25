//! The pin file (`pins.json`, embedded at build time) and the solver digest check.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use sha2::{Digest, Sha256};

const PINS_JSON: &str = include_str!("../pins.json");

#[derive(Debug, Clone, Deserialize)]
pub struct CratePin {
    pub version: String,
    pub sha256: String,
    pub license: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CedarPins {
    pub workspace_version: String,
    pub crates: BTreeMap<String, CratePin>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlatformPin {
    pub archive_sha256: String,
    pub executable_sha256: String,
    pub executable_bytes: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Cvc5Pins {
    pub version: String,
    pub platforms: BTreeMap<String, PlatformPin>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Pins {
    pub cedar: CedarPins,
    pub cvc5: Cvc5Pins,
}

/// The embedded pins. The file is part of the build, so a malformed one is a build defect the
/// `pins` tests catch, not a run-time condition.
///
/// # Errors
/// The embedded JSON does not match the pin schema.
pub fn pins() -> Result<Pins, String> {
    serde_json::from_str(PINS_JSON).map_err(|error| format!("pins.json is malformed: {error}"))
}

/// The key of the pinned executable for the platform this tool runs on, e.g. `linux-x86_64`.
#[must_use]
pub fn platform_key() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

impl Pins {
    /// The executable digest pinned for this platform.
    ///
    /// # Errors
    /// No cvc5 executable is pinned for this platform.
    pub fn solver_sha256(&self) -> Result<&str, String> {
        let key = platform_key();
        self.cvc5
            .platforms
            .get(&key)
            .map(|pin| pin.executable_sha256.as_str())
            .ok_or_else(|| format!("no cvc5 executable is pinned for {key}"))
    }
}

/// Lowercase hex SHA-256 of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Check that the file at `path` is the executable whose digest is `expected_sha256`.
///
/// The bytes hashed here are the bytes of the file at this moment; the caller spawns the
/// path right after. The path must be one only the operator can write, as the pinned solver's
/// directory is: a hostile writer racing this check could swap the file in between.
///
/// # Errors
/// The file is missing or unreadable, or its digest differs. The message names the path and
/// both digests, never any file content.
pub fn verify_solver(path: &Path, expected_sha256: &str) -> Result<(), String> {
    let bytes = std::fs::read(path)
        .map_err(|error| format!("solver {} is not readable: {error}", path.display()))?;
    let actual = sha256_hex(&bytes);
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        return Err(format!(
            "solver {} has sha256 {actual}, not the pinned {expected_sha256}",
            path.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_pins_parse_and_pin_one_cedar() {
        let pins = pins().expect("pins parse");
        assert_eq!(pins.cedar.workspace_version, "4.16.0");
        for name in [
            "cedar-policy",
            "cedar-policy-core",
            "cedar-policy-formatter",
        ] {
            assert_eq!(pins.cedar.crates[name].version, "4.16.0", "{name}");
        }
        assert_eq!(pins.cedar.crates["cedar-policy-symcc"].version, "0.10.0");
        assert_eq!(pins.cvc5.version, "1.3.1");
        for (platform, pin) in &pins.cvc5.platforms {
            assert_eq!(pin.executable_sha256.len(), 64, "{platform}");
            assert_eq!(pin.archive_sha256.len(), 64, "{platform}");
            assert!(pin.executable_bytes > 1_000_000, "{platform}");
        }
    }

    #[test]
    fn verify_solver_refuses_a_missing_file_and_a_changed_byte() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("solver");
        let missing = verify_solver(&path, &sha256_hex(b"solver"));
        assert!(missing.is_err(), "a missing solver passed");

        std::fs::write(&path, b"solver").expect("write");
        let pin = sha256_hex(b"solver");
        assert!(verify_solver(&path, &pin).is_ok());

        std::fs::write(&path, b"solvfr").expect("write");
        let error = verify_solver(&path, &pin).expect_err("one changed byte must be refused");
        assert!(error.contains("not the pinned"), "{error}");
    }
}
