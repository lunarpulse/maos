//! Story 35.6 (AD-22, C-6) — the publisher pins file: the anchor of installed-Spirit boot.
//!
//! An operator-authored JSON file (`MAOS_PUBLISHER_PINS_FILE`, Host key `publisher_pins_file`)
//! names, per `(kind, name)`, the publisher keys allowed to run an installed package. It is read
//! once per boot through the protected installer-file reader, so a writer to the registry root
//! cannot move the anchor. It implements [`PublisherTrustPort`]; the port writes no journal row.
//!
//! ```json
//! { "version": 1,
//!   "pins": [ { "kind": "spirit", "name": "hello-spirit",
//!               "keys": [ { "algorithm": "ed25519", "public_key": "<64 hex digits>" } ] } ] }
//! ```
// maos-control: installed_publisher_pin

use maos_domain::publisher_trust::{PinKind, PinRefusal, PublisherKey, PublisherTrustPort};
use serde::Deserialize;
use std::collections::BTreeMap;

/// The environment name the Host key `publisher_pins_file` reaches.
pub const FILE_ENV: &str = "MAOS_PUBLISHER_PINS_FILE";
/// A pins file larger than this is refused unprotected.
pub const MAX_PINS_BYTES: u64 = 262_144;
/// The boot refusal for a file that is not operator-protected.
pub const CODE_UNPROTECTED: &str = "publisher_pins_unprotected";
/// The boot refusal for a file that is missing, unreadable or not a valid pins file.
pub const CODE_INVALID: &str = "publisher_pins_invalid";

/// A pins file the boot refuses: its code first, then why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinsFileError {
    code: &'static str,
    detail: String,
}

impl PinsFileError {
    /// `publisher_pins_unprotected` or `publisher_pins_invalid`.
    #[must_use]
    pub fn code(&self) -> &'static str {
        self.code
    }

    fn invalid(detail: impl Into<String>) -> Self {
        Self {
            code: CODE_INVALID,
            detail: detail.into(),
        }
    }
}

impl std::fmt::Display for PinsFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}

impl std::error::Error for PinsFileError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    version: u32,
    pins: Vec<RawPin>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPin {
    kind: String,
    name: String,
    keys: Vec<RawKey>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawKey {
    algorithm: String,
    public_key: String,
}

/// The anchored keys of one Host: empty when no pins file is configured, in which case every
/// `(kind, name)` is unanchored.
#[derive(Debug, Default)]
pub struct PublisherPins {
    entries: BTreeMap<(PinKind, String), Vec<PublisherKey>>,
    configured: bool,
}

impl PublisherPins {
    /// The pins of a Host that names no file: nothing is anchored.
    #[must_use]
    pub fn unconfigured() -> Self {
        Self::default()
    }

    /// The pins `MAOS_PUBLISHER_PINS_FILE` names; unconfigured when it is unset.
    ///
    /// # Errors
    /// A set but empty value, or a file that is unprotected, unreadable or invalid.
    pub fn from_env() -> Result<Self, PinsFileError> {
        Self::from_var(std::env::var_os(FILE_ENV))
    }

    /// [`Self::from_env`] over an explicit value (`None` = unset).
    ///
    /// # Errors
    /// As [`Self::from_env`].
    pub fn from_var(value: Option<std::ffi::OsString>) -> Result<Self, PinsFileError> {
        let Some(path) = value else {
            return Ok(Self::unconfigured());
        };
        if path.is_empty() {
            return Err(PinsFileError::invalid(format!(
                "{FILE_ENV} is set but empty"
            )));
        }
        Self::read(std::path::Path::new(&path))
    }

    /// Read and validate the pins file at `path` through the protected installer-file reader.
    ///
    /// # Errors
    /// `publisher_pins_unprotected` when the file is not operator-protected or is over the bound;
    /// `publisher_pins_invalid` when it is missing, unreadable or not a valid version-1 file.
    pub fn read(path: &std::path::Path) -> Result<Self, PinsFileError> {
        let bytes =
            crate::operator_trust::read_installer_file(path, MAX_PINS_BYTES).map_err(|why| {
                match why {
                    Some(_) => PinsFileError {
                        code: CODE_UNPROTECTED,
                        detail: format!("{FILE_ENV}: the publisher pins file is not protected"),
                    },
                    None => PinsFileError::invalid(format!(
                        "{FILE_ENV}: the publisher pins file is missing or unreadable"
                    )),
                }
            })?;
        Self::parse(&bytes)
    }

    /// Validate the bytes of a pins file.
    ///
    /// # Errors
    /// `publisher_pins_invalid`: bad JSON, an unknown field, a `version` other than 1, a `kind`
    /// other than `spirit`, an `algorithm` other than `ed25519`, a `public_key` that is not 32
    /// bytes of hex, an empty name or key list, a repeated `(kind, name)` or a repeated key.
    pub fn parse(bytes: &[u8]) -> Result<Self, PinsFileError> {
        let raw: RawFile = serde_json::from_slice(bytes)
            .map_err(|error| PinsFileError::invalid(format!("not a valid pins file: {error}")))?;
        if raw.version != 1 {
            return Err(PinsFileError::invalid("version must be 1"));
        }
        let mut entries = BTreeMap::new();
        for pin in raw.pins {
            let kind = match pin.kind.as_str() {
                "spirit" => PinKind::Spirit,
                _ => return Err(PinsFileError::invalid("kind must be spirit")),
            };
            if pin.name.is_empty() {
                return Err(PinsFileError::invalid("an entry has an empty name"));
            }
            if pin.keys.is_empty() {
                return Err(PinsFileError::invalid(format!(
                    "the entry for '{}' holds no key",
                    pin.name
                )));
            }
            let mut keys: Vec<PublisherKey> = Vec::with_capacity(pin.keys.len());
            for key in pin.keys {
                if key.algorithm != "ed25519" {
                    return Err(PinsFileError::invalid("algorithm must be ed25519"));
                }
                let public_key = hex::decode(&key.public_key)
                    .ok()
                    .filter(|bytes| bytes.len() == 32)
                    .ok_or_else(|| PinsFileError::invalid("public_key must be 32 bytes of hex"))?;
                let key = PublisherKey {
                    algorithm: key.algorithm,
                    public_key,
                };
                if keys.contains(&key) {
                    return Err(PinsFileError::invalid(format!(
                        "the entry for '{}' repeats a key",
                        pin.name
                    )));
                }
                keys.push(key);
            }
            if entries.insert((kind, pin.name.clone()), keys).is_some() {
                return Err(PinsFileError::invalid(format!(
                    "'{}' has more than one entry",
                    pin.name
                )));
            }
        }
        Ok(Self {
            entries,
            configured: true,
        })
    }

    /// Whether a pins file was read.
    #[must_use]
    pub fn is_configured(&self) -> bool {
        self.configured
    }

    /// How many `(kind, name)` entries the file holds.
    #[must_use]
    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }
}

impl PublisherTrustPort for PublisherPins {
    fn keys(&self, kind: PinKind, name: &str) -> Result<&[PublisherKey], PinRefusal> {
        self.entries
            .get(&(kind, name.to_owned()))
            .map(Vec::as_slice)
            .ok_or(PinRefusal::Unanchored)
    }
}

/// The anchored rule: a verified package's publisher must be a key anchored for `name`. Pure;
/// installed boot and the `claim.hole4.publisher_pin` leg both apply it.
///
/// # Errors
/// [`PinRefusal::Unanchored`] with no entry for `name`; [`PinRefusal::Mismatch`] for a key outside it.
pub fn check_publisher(
    name: &str,
    publisher: &[u8; 32],
    pins: &dyn PublisherTrustPort,
) -> Result<(), PinRefusal> {
    pins.check(PinKind::Spirit, name, &ed25519_key(publisher))
}

/// The key of a verified package's publisher, as the port takes it.
#[must_use]
pub fn ed25519_key(publisher: &[u8; 32]) -> PublisherKey {
    PublisherKey {
        algorithm: "ed25519".into(),
        public_key: publisher.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    fn file(keys: &str) -> String {
        format!(r#"{{"version":1,"pins":[{{"kind":"spirit","name":"a","keys":[{keys}]}}]}}"#)
    }

    fn key(byte: u8) -> String {
        format!(
            r#"{{"algorithm":"ed25519","public_key":"{}"}}"#,
            hex::encode([byte; 32])
        )
    }

    #[test]
    fn a_two_key_entry_keeps_file_order_and_anchors_only_its_name() {
        let pins = PublisherPins::parse(file(&format!("{},{}", key(2), key(1))).as_bytes())
            .expect("valid");
        let keys = pins.keys(PinKind::Spirit, "a").unwrap();
        assert_eq!(keys[0], ed25519_key(&[2; 32]));
        assert_eq!(keys[1], ed25519_key(&[1; 32]));
        assert_eq!(
            pins.check(PinKind::Spirit, "a", &ed25519_key(&[3; 32])),
            Err(PinRefusal::Mismatch)
        );
        assert_eq!(
            pins.check(PinKind::Spirit, "b", &ed25519_key(&[1; 32])),
            Err(PinRefusal::Unanchored)
        );
        assert_eq!(
            PublisherPins::unconfigured().check(PinKind::Spirit, "a", &ed25519_key(&[1; 32])),
            Err(PinRefusal::Unanchored)
        );
    }

    #[test]
    fn every_malformed_file_is_invalid() {
        let good = key(1);
        let wide = |text: String| text.replace(r#""version":1"#, r#""version":1,"extra":0"#);
        for (what, text) in [
            ("not json", "nope".to_owned()),
            (
                "version",
                file(&good).replace(r#""version":1"#, r#""version":2"#),
            ),
            ("kind", file(&good).replace("spirit", "skill")),
            ("unknown field", wide(file(&good))),
            ("algorithm", file(&good).replace("ed25519", "rsa")),
            (
                "short key",
                file(&good).replace(&hex::encode([1u8; 32]), "abcd"),
            ),
            (
                "non hex",
                file(&good).replace(&hex::encode([1u8; 32]), &"zz".repeat(32)),
            ),
            ("no keys", file("")),
            ("repeated key", file(&format!("{good},{good}"))),
            (
                "repeated entry",
                format!(
                    r#"{{"version":1,"pins":[{{"kind":"spirit","name":"a","keys":[{good}]}},{{"kind":"spirit","name":"a","keys":[{good}]}}]}}"#
                ),
            ),
        ] {
            let error = PublisherPins::parse(text.as_bytes()).expect_err(what);
            assert_eq!(error.code(), CODE_INVALID, "{what}: {error}");
        }
    }

    #[test]
    fn the_reader_refuses_an_unprotected_or_missing_file_and_reads_a_protected_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pins.json");
        let absent = PublisherPins::read(&path).unwrap_err();
        assert_eq!(absent.code(), CODE_INVALID, "{absent}");
        std::fs::write(&path, file(&key(1))).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o666)).unwrap();
        let open = PublisherPins::read(&path).unwrap_err();
        assert_eq!(open.code(), CODE_UNPROTECTED, "{open}");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(PublisherPins::read(&path).unwrap().entry_count(), 1);
        std::fs::write(&path, vec![b' '; (MAX_PINS_BYTES + 1) as usize]).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(
            PublisherPins::read(&path).unwrap_err().code(),
            CODE_UNPROTECTED
        );
        assert_eq!(
            PublisherPins::from_var(Some(std::ffi::OsString::new()))
                .unwrap_err()
                .code(),
            CODE_INVALID
        );
        assert!(!PublisherPins::from_var(None).unwrap().is_configured());
    }
}
