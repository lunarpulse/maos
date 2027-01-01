//! Story 39.4 — how this Host issues its own Agent Card: the epoch that orders cards, and the signing keys with their
//! staged rotation. Cards are built at boot, so every step takes effect at the next start.
//!
//! * `card-epoch.json` holds the epoch of the last start. Every start takes `max(stored + 1, unix seconds now)` and
//!   stores it before a card is served: a restored data root looks like an unchanged one, so an epoch kept for an
//!   unchanged card set could be below what a peer has already seen. Stated limit: a clock set back after a restore.
//! * `stage` writes a second key; while it is staged every card carries two signatures. `promote` makes it the key,
//!   `abandon` removes it. No KMS holds the card key (stated boundary).

use std::io::Write as _;
use std::path::Path;

use maos_a2a_http::{signing_payload, with_epoch, CardSigner};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const KEY_FILE: &str = "card-signing-key.p8";
const PUBLIC_JWK_FILE: &str = "card-signing-key.pub.jwk";
const NEXT_KEY_FILE: &str = "card-signing-key.next.p8";
const NEXT_PUBLIC_JWK_FILE: &str = "card-signing-key.next.pub.jwk";
const RETIRED_KEY_FILE: &str = "card-signing-key.p8.retired";
const EPOCH_FILE: &str = "card-epoch.json";

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EpochRecord {
    epoch: u64,
    /// The cards the epoch was issued for. Not read here; a v1.2.0 Host refuses a record without it.
    card_set_sha256: String,
}

/// One served card and the digest its boot row records.
#[derive(Debug, Clone)]
pub struct IssuedCard {
    pub alias: String,
    pub card: Value,
    /// SHA-256 of the signed bytes, as the row carries it (base64url).
    pub card_sha256: String,
}

/// What a start serves.
#[derive(Debug, Clone)]
pub struct Issued {
    pub epoch: u64,
    /// The keys that signed every card, the current one first.
    pub kids: Vec<String>,
    pub cards: Vec<IssuedCard>,
}

/// Sign `unsigned` (alias, card without an epoch) with the current key, and with the staged one when there is one, at
/// the epoch of this start, `now` in unix seconds.
///
/// # Errors
/// An unreadable, loose or malformed key or epoch file, or an epoch that cannot be stored: nothing is served.
pub fn issue(dir: &Path, unsigned: Vec<(String, Value)>, now: u64) -> Result<Issued, String> {
    let current = crate::a2a_listener::load_or_create_signer(dir)?;
    let next = match crate::a2a_listener::read_private(&dir.join(NEXT_KEY_FILE))? {
        None => None,
        Some(bytes) => Some(
            CardSigner::from_pkcs8(&bytes)
                .map_err(|_| format!("{NEXT_KEY_FILE}: not a P-256 PKCS#8 key"))?,
        ),
    };
    let mut sorted: Vec<&(String, Value)> = unsigned.iter().collect();
    sorted.sort_by(|left, right| left.0.cmp(&right.0));
    let mut set = Vec::new();
    for (alias, card) in sorted {
        set.extend_from_slice(alias.as_bytes());
        set.push(0);
        set.extend(signing_payload(card).map_err(|error| format!("card {alias:?}: {error}"))?);
        set.push(b'\n');
    }
    let epoch = store_epoch(dir, &sha256_hex(&set), now)?;
    let issued_at = crate::a2a_view::iso_ms(epoch.saturating_mul(1_000_000_000));
    let mut cards = Vec::with_capacity(unsigned.len());
    for (alias, card) in unsigned {
        let refused = |error: maos_a2a_http::JwsError| format!("card {alias:?}: {error}");
        let mut signed = current
            .sign_card(with_epoch(card, epoch, &issued_at))
            .map_err(refused)?;
        if let Some(next) = &next {
            signed = next.co_sign(signed).map_err(refused)?;
        }
        let card_sha256 = crate::a2a_card::row_digest(&signing_payload(&signed).map_err(refused)?);
        cards.push(IssuedCard {
            alias,
            card: signed,
            card_sha256,
        });
    }
    let kids = std::iter::once(&current)
        .chain(next.iter())
        .map(|signer| signer.kid().to_owned())
        .collect();
    Ok(Issued { epoch, kids, cards })
}

/// The epoch of this start, stored before it is used.
fn store_epoch(dir: &Path, card_set_sha256: &str, now: u64) -> Result<u64, String> {
    let path = dir.join(EPOCH_FILE);
    let stored: Option<EpochRecord> = match std::fs::read(&path) {
        Ok(bytes) => Some(
            serde_json::from_slice(&bytes)
                .map_err(|error| format!("{}: {error}", path.display()))?,
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    let epoch = stored.map_or(now, |stored| stored.epoch.saturating_add(1).max(now));
    if epoch > crate::a2a_card::MAX_EPOCH {
        return Err("the card epoch is past what a card can carry".to_owned());
    }
    let record = serde_json::to_vec(&EpochRecord {
        epoch,
        card_set_sha256: card_set_sha256.to_owned(),
    })
    .map_err(|error| error.to_string())?;
    replace(dir, EPOCH_FILE, &record)?;
    Ok(epoch)
}

/// Write `name` under `dir` as `0600`: same-directory temporary, `sync_all`, rename, parent sync.
fn replace(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    let temporary = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let failed = |error: std::io::Error| format!("{}: {error}", dir.join(name).display());
    let written = create_private(&temporary, bytes)
        .and_then(|()| std::fs::rename(&temporary, dir.join(name)))
        .and_then(|()| std::fs::File::open(dir)?.sync_all());
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written.map_err(failed)
}

fn create_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Write a second key beside the current one. The next start signs with both.
///
/// # Errors
/// No current key yet, a key already staged, or a write that fails.
pub fn stage(dir: &Path) -> Result<String, String> {
    if !dir.join(KEY_FILE).exists() {
        return Err("no card key yet: start the Host once first".to_owned());
    }
    let pkcs8 = CardSigner::generate_pkcs8().map_err(|error| format!("generate: {error}"))?;
    let signer = CardSigner::from_pkcs8(&pkcs8).map_err(|error| format!("generate: {error}"))?;
    // Linked into place, so a staged key is never replaced and never torn.
    let temporary = dir.join(format!(".{NEXT_KEY_FILE}.{}.tmp", std::process::id()));
    create_private(&temporary, &pkcs8).map_err(|error| format!("{NEXT_KEY_FILE}: {error}"))?;
    let linked = std::fs::hard_link(&temporary, dir.join(NEXT_KEY_FILE));
    let _ = std::fs::remove_file(&temporary);
    linked.map_err(|error| match error.kind() {
        std::io::ErrorKind::AlreadyExists => {
            "a key is already staged: promote or abandon it first".to_owned()
        }
        _ => format!("{NEXT_KEY_FILE}: {error}"),
    })?;
    let jwk = serde_json::to_vec_pretty(&signer.public_jwk()).map_err(|error| error.to_string())?;
    replace(dir, NEXT_PUBLIC_JWK_FILE, &jwk)?;
    Ok(signer.kid().to_owned())
}

/// Make the staged key the card key; the old one is kept as `.retired`.
///
/// # Errors
/// Nothing staged, a staged key that is not usable, or a write that fails. The current key stays in place then, unless
/// the error says that only the public file is missing: the next start writes that one from the key.
pub fn promote(dir: &Path) -> Result<String, String> {
    let Some(bytes) = crate::a2a_listener::read_private(&dir.join(NEXT_KEY_FILE))? else {
        return Err("no key is staged".to_owned());
    };
    let signer = CardSigner::from_pkcs8(&bytes)
        .map_err(|_| format!("{NEXT_KEY_FILE}: not a P-256 PKCS#8 key"))?;
    let failed = |error: std::io::Error| format!("promote: {error}");
    // The old key is linked aside first, then replaced in one rename: there is always a current key.
    match std::fs::remove_file(dir.join(RETIRED_KEY_FILE)) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(failed(error)),
    }
    std::fs::hard_link(dir.join(KEY_FILE), dir.join(RETIRED_KEY_FILE)).map_err(failed)?;
    std::fs::rename(dir.join(NEXT_KEY_FILE), dir.join(KEY_FILE)).map_err(failed)?;
    // Written from the key, not renamed: the public file the operator hands out must be the promoted key's.
    serde_json::to_vec_pretty(&signer.public_jwk())
        .map_err(|error| error.to_string())
        .and_then(|jwk| replace(dir, PUBLIC_JWK_FILE, &jwk))
        .map_err(|error| {
            format!(
                "the staged key {} is now the card key, but its public file is not in place: {error}",
                signer.kid()
            )
        })?;
    remove_staged_public(dir).map_err(|error| {
        format!(
            "the staged key {} is now the card key and its public file is in place; remove the staged one: {error}",
            signer.kid()
        )
    })?;
    Ok(signer.kid().to_owned())
}

/// Remove the staged key.
///
/// # Errors
/// Nothing staged, or a removal that fails.
pub fn abandon(dir: &Path) -> Result<(), String> {
    match std::fs::remove_file(dir.join(NEXT_KEY_FILE)) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err("no key is staged".to_owned())
        }
        Err(error) => return Err(format!("{NEXT_KEY_FILE}: {error}")),
    }
    remove_staged_public(dir)
}

/// Remove the public file of a key that is no longer staged, and sync the directory.
fn remove_staged_public(dir: &Path) -> Result<(), String> {
    match std::fs::remove_file(dir.join(NEXT_PUBLIC_JWK_FILE)) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("{NEXT_PUBLIC_JWK_FILE}: {error}")),
    }
    std::fs::File::open(dir)
        .and_then(|dir| dir.sync_all())
        .map_err(|error| format!("{}: {error}", dir.display()))
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    hex::encode(Sha256::digest(bytes))
}
