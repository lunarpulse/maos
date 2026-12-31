//! Story 39.3 — what a peer's signed Agent Card must pass after a pinned key has verified it: the pins and their
//! retirement, the order of cards that carry the MAOS epoch (against a per-peer floor file), an exact version where
//! configured, and a row for any other change.
//!
//! The floor is one `0600` file per peer under `<data root>/a2a/card-floor/`, written by a same-directory temporary,
//! `sync_all`, rename and parent sync. It survives a key rotation. Stated limits: the first sight of a peer sets it,
//! a restore of the data root takes it back with the restore, and a card without the epoch is not order-checked.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use maos_a2a_http::TrustedKey;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The card extension that carries the monotone epoch.
pub use maos_a2a_http::CARD_EPOCH_EXTENSION as EPOCH_EXTENSION;
/// The largest epoch: 2^53 - 1, the largest integer JSON numbers carry exactly.
pub const MAX_EPOCH: u64 = (1 << 53) - 1;
/// How many keys one peer may pin.
pub const MAX_PINS: usize = 3;
const SCHEMA: &str = "maos.a2a-card-floor.v1";

/// One pinned key.
#[derive(Debug, Clone)]
pub struct PinnedKey {
    pub(crate) key: TrustedKey,
    /// Unix seconds from which the key verifies nothing. A key that has one never raises the floor.
    pub(crate) retire_after: Option<i64>,
}

impl PinnedKey {
    /// A public P-256 JWK with an optional `retire_after` (`YYYY-MM-DDTHH:MM:SSZ`). An unknown member is refused: a
    /// misspelt `retire_after` must not leave a key unretired.
    #[must_use]
    pub fn parse(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let known = |name: &str| {
            matches!(
                name,
                "kty"
                    | "crv"
                    | "x"
                    | "y"
                    | "kid"
                    | "alg"
                    | "use"
                    | "key_ops"
                    | "ext"
                    | "retire_after"
            )
        };
        if !object.keys().all(|name| known(name)) {
            return None;
        }
        let retire_after = match object.get("retire_after") {
            None => None,
            Some(text) => Some(maos_manifest::parse_rfc3339_utc_secs(text.as_str()?).ok()?),
        };
        Some(Self {
            key: TrustedKey::from_jwk(value).ok()?,
            retire_after,
        })
    }

    pub(crate) fn retired(&self, now: i64) -> bool {
        self.retire_after.is_some_and(|at| at <= now)
    }
}

/// What the floor file holds for one peer. `epoch` is `None` for a peer whose cards carry no epoch: the digest is
/// then only what a change is journaled against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Floor {
    pub schema: String,
    pub peer: String,
    pub kid: String,
    pub epoch: Option<u64>,
    pub card_sha256: String,
    pub first_seen_unix: i64,
    pub last_seen_unix: i64,
}

/// The floor files of all peers. [`Self::lock`] serialises one read, decision and write.
#[derive(Debug)]
pub struct Floors {
    dir: PathBuf,
    lock: std::sync::Mutex<()>,
}

impl Floors {
    #[must_use]
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            lock: std::sync::Mutex::new(()),
        }
    }

    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn path(&self, peer: &str) -> PathBuf {
        self.dir.join(format!("{peer}.json"))
    }

    /// The stored floor of `peer`, `None` when none was ever written.
    ///
    /// # Errors
    /// `card_floor_unreadable` for anything but a missing file or a well-formed record of this peer: an unreadable
    /// floor is never first sight.
    pub fn read(&self, peer: &str) -> Result<Option<Floor>, &'static str> {
        const UNREADABLE: &str = "card_floor_unreadable";
        let bytes = match std::fs::read(self.path(peer)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(UNREADABLE),
        };
        let floor: Floor = serde_json::from_slice(&bytes).map_err(|_| UNREADABLE)?;
        if floor.schema != SCHEMA || floor.peer != peer {
            return Err(UNREADABLE);
        }
        Ok(Some(floor))
    }

    fn write(&self, floor: &Floor) -> std::io::Result<()> {
        use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)?;
        let body = serde_json::to_vec(floor)?;
        let temporary = self
            .dir
            .join(format!(".{}.{}.tmp", floor.peer, std::process::id()));
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temporary)
            .and_then(|mut file| file.write_all(&body).and_then(|()| file.sync_all()))
            .and_then(|()| std::fs::rename(&temporary, self.path(&floor.peer)));
        if written.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        written.and_then(|()| sync_dir(&self.dir))
    }

    /// Remove the floor of `peer`; whether there was one.
    ///
    /// # Errors
    /// The I/O failure of the removal or of the directory sync.
    pub fn remove(&self, peer: &str) -> std::io::Result<bool> {
        match std::fs::remove_file(self.path(peer)) {
            Ok(()) => sync_dir(&self.dir).map(|()| true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }
}

fn sync_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::File::open(dir)?.sync_all()
}

/// The epoch the card carries, `None` when it has no epoch extension.
fn epoch(card: &Value) -> Result<Option<u64>, &'static str> {
    let extension = card
        .get("capabilities")
        .and_then(|capabilities| capabilities.get("extensions"))
        .and_then(Value::as_array)
        .and_then(|all| {
            all.iter()
                .find(|entry| entry.get("uri").and_then(Value::as_str) == Some(EPOCH_EXTENSION))
        });
    let Some(extension) = extension else {
        return Ok(None);
    };
    extension
        .get("params")
        .and_then(|params| params.get("epoch"))
        .and_then(Value::as_u64)
        .filter(|epoch| *epoch <= MAX_EPOCH)
        .map(Some)
        .ok_or("card_epoch_malformed")
}

/// A card a pinned, unretired key verified.
pub(crate) struct Verified<'a> {
    pub peer: &'a str,
    pub card: &'a Value,
    /// The specification's signed bytes.
    pub payload: &'a [u8],
    /// The key that verified first.
    pub kid: &'a str,
    /// Every key that verified has a `retire_after`.
    pub only_retiring: bool,
    pub card_version: Option<&'a str>,
}

/// Judge `verified` against the stored floor and write the floor when it must rise, before anything is told. Returns
/// the digest to journal as a change: a card that differs from the stored one and did not raise the floor.
///
/// # Errors
/// The verdict code of the refusal; the stored floor is then unchanged.
// maos-control: a2a_card_floor
pub(crate) fn admit(
    floors: &Floors,
    verified: &Verified<'_>,
    now: i64,
) -> Result<Option<String>, &'static str> {
    let digest = sha256_hex(verified.payload);
    let epoch = epoch(verified.card)?;
    let _serial = floors.lock();
    let stored = floors.read(verified.peer)?;
    let floor_epoch = stored.as_ref().and_then(|floor| floor.epoch);
    let differs = stored
        .as_ref()
        .is_some_and(|floor| floor.card_sha256 != digest);
    let write = match (epoch, floor_epoch) {
        (Some(epoch), Some(floor)) if epoch < floor => return Err("card_rolled_back"),
        (Some(epoch), Some(floor)) if epoch == floor && differs => {
            return Err("card_changed_without_epoch")
        }
        // A key on its way out may be a leaked one: it verifies, and never raises the floor.
        (Some(epoch), floor) => floor.is_none_or(|floor| epoch > floor) && !verified.only_retiring,
        // A peer without the epoch: the digest of its last card is kept, to journal the next change.
        (None, None) => stored.is_none() || differs,
        (None, Some(_)) => false,
    };
    if verified
        .card_version
        .is_some_and(|wanted| verified.card.get("version").and_then(Value::as_str) != Some(wanted))
    {
        return Err("card_version_mismatch");
    }
    let raised = epoch.is_some() && write;
    if write {
        floors
            .write(&Floor {
                schema: SCHEMA.to_owned(),
                peer: verified.peer.to_owned(),
                kid: verified.kid.to_owned(),
                epoch,
                card_sha256: digest.clone(),
                first_seen_unix: stored.as_ref().map_or(now, |floor| floor.first_seen_unix),
                last_seen_unix: now,
            })
            .map_err(|_| "card_floor_unwritable")?;
    }
    Ok((differs && !raised).then(|| row_digest(verified.payload)))
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    hex::encode(Sha256::digest(bytes))
}

/// A card digest as a log row carries it: base64url, because the log redacts a run of hex as a possible token.
pub(crate) fn row_digest(bytes: &[u8]) -> String {
    use base64::Engine as _;
    use sha2::{Digest as _, Sha256};
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(bytes))
}
