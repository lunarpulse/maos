//! The pin file (`pins.json`, embedded at build time): the cvc5 executable digests.
//!
//! Crate checksums are not repeated here: `Cargo.lock` holds them and every gate builds with
//! `--locked`.

use std::collections::BTreeMap;

use serde::Deserialize;
use sha2::{Digest, Sha256};

const PINS_JSON: &str = include_str!("../pins.json");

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
    pub cvc5: Cvc5Pins,
}

/// The embedded pins. The file is part of the build, so a malformed one is a build defect the
/// tests catch, not a run-time condition.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_pins_parse_and_pin_cvc5_1_3_1() {
        let pins = pins().expect("pins parse");
        assert_eq!(pins.cvc5.version, "1.3.1");
        for (platform, pin) in &pins.cvc5.platforms {
            assert_eq!(pin.executable_sha256.len(), 64, "{platform}");
            assert_eq!(pin.archive_sha256.len(), 64, "{platform}");
            assert!(pin.executable_bytes > 1_000_000, "{platform}");
        }
    }
}
