#![forbid(unsafe_code)]

//! `maos-persistence` — storage adapters. Story 21-3 adds [`FilePinStore`], the
//! durable half of the daemon's TOFU pin store: one strict, versioned JSON file
//! (`$MAOS_HOME/a2a-pins.json`) behind the `PinPersistence` port.
//!
//! The file is a trust input read at boot: unknown fields or versions, duplicate
//! peers, non-canonical fingerprints and non-decimal nonces are refused with a
//! typed [`PinFileError`]. Writes follow `ControlFile::write_via` (same-directory
//! `create_new` temp, mode `0600`, `sync_all`, rename, parent `sync_all`, temp
//! cleanup). One writer per file: an advisory `flock` on a sibling `.lock` file, which is
//! also the fence: a retirement/invalidation that could not be written (or a rename whose
//! directory sync failed) makes it non-empty and the next open refuses until it is emptied.
//!
//! Story 23-7 (revision 3 §3) adds schema 2. A version-1 file is strict: no `floor`
//! key and no `promoted` key, even zero/false, and it is never rewritten as version 2
//! by `open` or by an ordinary pin write. Only a manifest commit
//! ([`PinPersistence::commit_manifest_image`]) produces a version-2 file, which carries
//! the durable manifest floor with its apply plan and a required `promoted` marker on
//! every record. A version-2 file is one-way: the version-1 reader refuses it. All
//! writes of pins, floor and plan go through one serialized writer inside the
//! `flock`; narrowing is fenced durably before it happens, and the fence is cleared
//! only by a complete image that covers every outstanding narrowing. There is no
//! external anti-rollback witness: restoring an older binary together with all local
//! state can erase the floor.

pub mod advisory_lock;

use maos_a2a_core::identity::{PeerCertFingerprint, PeerId};
use maos_a2a_core::tofu::{
    DurableManifest, Invalidated, ManifestBlock, ManifestFloor, ManifestWriteError, PinPersistence,
    PinRecord, TofuPin, MAX_APPLY_PLAN_BYTES,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// File name under `maos_home()`.
pub const PIN_FILE_NAME: &str = "a2a-pins.json";
const SCHEMA_V1: u64 = 1;
const SCHEMA_V2: u64 = 2;
const FILE_MODE: u32 = 0o600;

/// Why the pin file could not be opened.
#[derive(Debug, thiserror::Error)]
pub enum PinFileError {
    #[error("maos: pin file {}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("maos: pin file {} is held by another writer", path.display())]
    Held { path: PathBuf },
    #[error("maos: pin file {} is not valid schema-1 JSON: {detail}", path.display())]
    Schema { path: PathBuf, detail: String },
    #[error("maos: pin file {} has unsupported version {found}", path.display())]
    Version { path: PathBuf, found: u64 },
    #[error("maos: pin file {} names peer {peer} twice", path.display())]
    DuplicatePeer { path: PathBuf, peer: String },
    #[error("maos: pin file {}: peer {peer}: malformed {field}", path.display())]
    Malformed {
        path: PathBuf,
        peer: String,
        field: &'static str,
    },
    #[error("maos: pin file {}: malformed floor {field}", path.display())]
    Floor { path: PathBuf, field: &'static str },
    #[error(
        "maos: pin file is fenced: a pin retirement or invalidation was not durably written, \
         so the file may still name retired pins; verify the configured pins, then empty {}",
        fence.display()
    )]
    Fenced { fence: PathBuf },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileDoc {
    version: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    floor: Option<FloorDoc>,
    pins: Vec<Row>,
}

/// The durable manifest floor: `canonical_hash` and `apply_plan` are lowercase hex.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FloorDoc {
    version: u64,
    canonical_hash: String,
    schema: u64,
    apply_plan: String,
}

/// One peer. Fingerprints are `sha256:<hex64>`, nonces canonical decimal strings.
/// `promoted` exists only in schema 2.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    peer: String,
    fingerprint: String,
    boot_nonce: String,
    invalidated: Option<Invalidation>,
    repin_approval_id: Option<String>,
    anchor_fingerprint: String,
    anchor_boot_nonce: String,
    generation: u64,
    pending_observed_boot_nonce: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    promoted: Option<bool>,
}

/// `reason` is `spirit_restarted` (with `prior_boot_nonce`) or `manual` (without).
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Invalidation {
    reason: String,
    prior_boot_nonce: Option<String>,
}

fn row(record: &PinRecord, v2: bool) -> Row {
    let pin = &record.pin;
    Row {
        peer: pin.peer.as_str().to_owned(),
        fingerprint: pin.fingerprint.wire(),
        boot_nonce: pin.boot_nonce.to_string(),
        invalidated: pin
            .invalidated
            .as_ref()
            .map(|invalidated| match invalidated {
                Invalidated::SpiritRestarted { prior_boot_nonce } => Invalidation {
                    reason: "spirit_restarted".into(),
                    prior_boot_nonce: Some(prior_boot_nonce.to_string()),
                },
                Invalidated::Manual => Invalidation {
                    reason: "manual".into(),
                    prior_boot_nonce: None,
                },
            }),
        repin_approval_id: pin.repin_approval_id.map(hex::encode),
        anchor_fingerprint: record.anchor.0.wire(),
        anchor_boot_nonce: record.anchor.1.to_string(),
        generation: record.generation,
        pending_observed_boot_nonce: record.pending_observed.map(|nonce| nonce.to_string()),
        // Schema 1 cannot carry the marker: until a floor exists it is not durable.
        promoted: v2.then_some(record.promoted),
    }
}

fn record(path: &Path, row: &Row) -> Result<PinRecord, PinFileError> {
    let bad = |field: &'static str| PinFileError::Malformed {
        path: path.to_path_buf(),
        peer: row.peer.clone(),
        field,
    };
    let fingerprint = |text: &str, field| {
        PeerCertFingerprint::parse(text)
            .filter(|parsed| parsed.wire() == text)
            .ok_or_else(|| bad(field))
    };
    let nonce = |text: &str, field| {
        text.parse::<u64>()
            .ok()
            .filter(|parsed| parsed.to_string() == text)
            .ok_or_else(|| bad(field))
    };
    if row.peer.is_empty() {
        return Err(bad("peer"));
    }
    let invalidated = match &row.invalidated {
        None => None,
        Some(Invalidation {
            reason,
            prior_boot_nonce,
        }) => Some(match (reason.as_str(), prior_boot_nonce) {
            ("spirit_restarted", Some(prior)) => Invalidated::SpiritRestarted {
                prior_boot_nonce: nonce(prior, "invalidated.prior_boot_nonce")?,
            },
            ("manual", None) => Invalidated::Manual,
            _ => return Err(bad("invalidated")),
        }),
    };
    let pending_observed = row
        .pending_observed_boot_nonce
        .as_deref()
        .map(|text| nonce(text, "pending_observed_boot_nonce"))
        .transpose()?;
    if pending_observed.is_some()
        && !matches!(invalidated, Some(Invalidated::SpiritRestarted { .. }))
    {
        return Err(bad("pending_observed_boot_nonce"));
    }
    let repin_approval_id = row
        .repin_approval_id
        .as_deref()
        .map(|text| {
            hex::decode(text)
                .ok()
                .filter(|bytes| hex::encode(bytes) == text)
                .and_then(|bytes| <[u8; 16]>::try_from(bytes).ok())
                .ok_or_else(|| bad("repin_approval_id"))
        })
        .transpose()?;
    Ok(PinRecord {
        pin: TofuPin {
            peer: PeerId::new(row.peer.clone()),
            fingerprint: fingerprint(&row.fingerprint, "fingerprint")?,
            boot_nonce: nonce(&row.boot_nonce, "boot_nonce")?,
            pinned_at_ns: 0,
            invalidated,
            repin_approval_id,
        },
        anchor: (
            fingerprint(&row.anchor_fingerprint, "anchor_fingerprint")?,
            nonce(&row.anchor_boot_nonce, "anchor_boot_nonce")?,
        ),
        generation: row.generation,
        pending_observed,
        promoted: row.promoted.unwrap_or(false),
    })
}

fn floor_doc(manifest: &DurableManifest) -> FloorDoc {
    FloorDoc {
        version: manifest.floor.version,
        canonical_hash: hex::encode(manifest.floor.canonical_hash),
        schema: manifest.floor.schema,
        apply_plan: hex::encode(&manifest.apply_plan),
    }
}

fn floor(path: &Path, doc: &FloorDoc) -> Result<DurableManifest, PinFileError> {
    let bad = |field: &'static str| PinFileError::Floor {
        path: path.to_path_buf(),
        field,
    };
    let canonical_hex = |text: &str| {
        hex::decode(text)
            .ok()
            .filter(|bytes| hex::encode(bytes) == text)
    };
    let canonical_hash = canonical_hex(&doc.canonical_hash)
        .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
        .ok_or_else(|| bad("canonical_hash"))?;
    if doc.apply_plan.len() > 2 * MAX_APPLY_PLAN_BYTES {
        return Err(bad("apply_plan"));
    }
    let apply_plan = canonical_hex(&doc.apply_plan).ok_or_else(|| bad("apply_plan"))?;
    let manifest = DurableManifest {
        floor: ManifestFloor {
            version: doc.version,
            canonical_hash,
            schema: doc.schema,
        },
        apply_plan,
    };
    manifest.validate().map_err(|_| {
        if doc.version < 1 {
            bad("version")
        } else if doc.schema < 1 {
            bad("schema")
        } else {
            bad("apply_plan")
        }
    })?;
    Ok(manifest)
}

/// A validated pin file.
struct Loaded {
    records: Vec<PinRecord>,
    floor: Option<DurableManifest>,
}

/// The exact serialized image: schema 2 iff a floor exists.
fn image(records: &[PinRecord], floor: Option<&DurableManifest>) -> Result<Vec<u8>, String> {
    let v2 = floor.is_some();
    let doc = FileDoc {
        version: if v2 { SCHEMA_V2 } else { SCHEMA_V1 },
        floor: floor.map(floor_doc),
        pins: records.iter().map(|record| row(record, v2)).collect(),
    };
    serde_json::to_vec(&doc).map_err(|error| error.to_string())
}

fn parse(path: &Path, bytes: &[u8]) -> Result<Loaded, PinFileError> {
    // Value-free diagnostics: serde's messages can quote input, so only the position is kept.
    let schema = |error: serde_json::Error| PinFileError::Schema {
        path: path.to_path_buf(),
        detail: format!(
            "{:?} at line {} column {}",
            error.classify(),
            error.line(),
            error.column()
        ),
    };
    let refuse = |detail: &str| PinFileError::Schema {
        path: path.to_path_buf(),
        detail: detail.into(),
    };
    // A light probe types an unknown version before any field is validated; the strict
    // structs then read the ORIGINAL bytes, so a duplicated key is refused, never last-wins.
    #[derive(Deserialize)]
    struct Probe {
        version: Option<u64>,
    }
    let format = match serde_json::from_slice::<Probe>(bytes)
        .map_err(schema)?
        .version
    {
        Some(found @ (SCHEMA_V1 | SCHEMA_V2)) => found,
        Some(found) => {
            return Err(PinFileError::Version {
                path: path.to_path_buf(),
                found,
            })
        }
        None => return Err(refuse("missing `version`")),
    };
    // Serde's derived struct deserializers also accept positional arrays; the file is a
    // trust input, so only the map form is accepted.
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(schema)?;
    let rows = value.get("pins").and_then(|pins| pins.as_array());
    let positional = value.is_array()
        || value.get("floor").is_some_and(|floor| floor.is_array())
        || rows.is_some_and(|pins| {
            pins.iter().any(|pin| {
                pin.is_array() || pin.get("invalidated").is_some_and(|inv| inv.is_array())
            })
        });
    if positional {
        return Err(refuse("positional array where a map is required"));
    }
    // Presence is decided on the raw value so `null`/`false`/`0` cannot smuggle a schema-2
    // key into schema 1, nor stand in for a required schema-2 field.
    let has_floor = value.get("floor").is_some();
    let promoted_keys = rows.map_or(0, |pins| {
        pins.iter()
            .filter(|pin| pin.get("promoted").is_some())
            .count()
    });
    match format {
        SCHEMA_V1 if has_floor || promoted_keys > 0 => {
            return Err(refuse("schema-2 key in a version-1 file"))
        }
        SCHEMA_V2 => {
            if !value.get("floor").is_some_and(|floor| floor.is_object()) {
                return Err(refuse("version 2 requires a `floor` object"));
            }
            let every_row_marked = rows.is_some_and(|pins| {
                pins.iter().all(|pin| {
                    pin.get("promoted")
                        .is_some_and(|marker| marker.is_boolean())
                })
            });
            if !every_row_marked {
                return Err(refuse(
                    "version 2 requires a boolean `promoted` on every pin",
                ));
            }
        }
        _ => {}
    }
    let doc: FileDoc = serde_json::from_slice(bytes).map_err(schema)?;
    let mut seen = BTreeSet::new();
    let records = doc
        .pins
        .iter()
        .map(|pin| {
            if !seen.insert(pin.peer.as_str()) {
                return Err(PinFileError::DuplicatePeer {
                    path: path.to_path_buf(),
                    peer: pin.peer.clone(),
                });
            }
            record(path, pin)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let floor = doc.floor.as_ref().map(|doc| floor(path, doc)).transpose()?;
    Ok(Loaded { records, floor })
}

/// Why an image write did not complete.
enum WriteError {
    /// Nothing was published; the prior file stands.
    NotPublished(std::io::Error),
    /// Renamed into place, but the directory sync failed: durability is uncertain.
    Unsynced(std::io::Error),
}

/// The file-system steps of one write, injectable so tests can fail each one.
trait Steps {
    fn sync_file(&self, file: &std::fs::File) -> std::io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()>;
    fn sync_dir(&self, dir: &Path) -> std::io::Result<()>;
}

struct Real;

impl Steps for Real {
    fn sync_file(&self, file: &std::fs::File) -> std::io::Result<()> {
        file.sync_all()
    }
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::rename(from, to)
    }
    fn sync_dir(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::File::open(dir).and_then(|dir| dir.sync_all())
    }
}

/// `ControlFile::write_via` semantics, replace-by-rename.
fn write_atomic(path: &Path, body: &[u8], steps: &dyn Steps) -> Result<(), WriteError> {
    let parent = path.parent().ok_or_else(|| {
        WriteError::NotPublished(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{} has no parent directory", path.display()),
        ))
    })?;
    let mut suffix = [0_u8; 8];
    getrandom::fill(&mut suffix)
        .map_err(|error| WriteError::NotPublished(std::io::Error::other(error.to_string())))?;
    let temp = parent.join(format!(".{PIN_FILE_NAME}.{}.tmp", hex::encode(suffix)));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(FILE_MODE);
    }
    let published = (|| {
        let mut file = options.open(&temp)?;
        file.write_all(body)?;
        steps.sync_file(&file)?;
        steps.rename(&temp, path)
    })();
    let _ = std::fs::remove_file(&temp);
    published.map_err(WriteError::NotPublished)?;
    steps.sync_dir(parent).map_err(WriteError::Unsynced)
}

/// The bytes of the actual pin file; `None` if absent. One descriptor decides and
/// reads: a path swapped after the check is never followed (NOFOLLOW) and a FIFO
/// never blocks the open (NONBLOCK).
fn read_actual(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    Ok(read_actual_file(path)?.map(|(bytes, _)| bytes))
}

/// [`read_actual`], also returning the very descriptor whose bytes were read, so a
/// caller that validates those bytes can fsync that same file rather than whatever
/// the path names by then.
fn read_actual_file(path: &Path) -> std::io::Result<Option<(Vec<u8>, std::fs::File)>> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(
            (rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32,
        );
    }
    match options.open(path) {
        Ok(mut file) => {
            if !file.metadata()?.is_file() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "pin file is not a regular file",
                ));
            }
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            Ok(Some((bytes, file)))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// One non-blocking exclusive `flock` (`File::try_lock` is above the 1.88 MSRV).
#[cfg(unix)]
fn try_lock(file: &std::fs::File) -> std::io::Result<bool> {
    match rustix::fs::flock(file, rustix::fs::FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(true),
        Err(rustix::io::Errno::WOULDBLOCK) => Ok(false),
        Err(errno) => Err(errno.into()),
    }
}

#[cfg(not(unix))]
fn try_lock(_file: &std::fs::File) -> std::io::Result<bool> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// A manifest write whose rename happened but whose directory sync did not: the
/// exact prior and attempted complete images, retained under the writer.
#[derive(Debug)]
struct Uncertain {
    prior: Option<Vec<u8>>,
    attempted: Vec<u8>,
    manifest: DurableManifest,
    /// The narrowing coverage of the initial attempted image. A retry states its own
    /// `covers`, but only this image's coverage can justify clearing the fence.
    covers: u64,
}

/// Everything only the serialized writer may touch.
#[derive(Debug)]
struct Writer {
    /// The admitted floor (loaded, or the last durably completed commit).
    floor: Option<DurableManifest>,
    /// The exact bytes of the last known complete image (`None`: no file).
    last_image: Option<Vec<u8>>,
    /// Highest narrowing sequence ever issued (a lifetime counter, never reset).
    debt: u64,
    /// Highest issued sequence a durable image has not yet covered; zero when no
    /// narrowing is outstanding.
    outstanding: u64,
    /// The fence file is known durably non-empty.
    fence_dirty: bool,
    /// A fence write or clear did not complete durably, so the fence file's durable
    /// state is unknown. A new narrowing must write and sync the fence again.
    fence_unsettled: bool,
    uncertain: Option<Uncertain>,
}

/// The shape of the backing pin file (see [`FilePinStore::backing`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinBacking {
    Absent,
    V1,
    V2,
}

/// The durable pin file: opened (and validated) once, written on every pin
/// lifecycle transition through [`PinPersistence::store`]. The held lock file
/// doubles as the fence: non-empty means a retirement or invalidation was not
/// written (or not known durable) and the pin file may name retired pins.
#[derive(Debug)]
pub struct FilePinStore {
    path: PathBuf,
    loaded: Vec<PinRecord>,
    lock: std::fs::File,
    writer: Mutex<Writer>,
}

impl FilePinStore {
    /// Take the single-writer lock, create the parent directory if absent, and
    /// load the file. A missing file is an empty record set; a fenced one is
    /// refused ([`PinFileError::Fenced`]). The first lock durably establishes the
    /// lock/fence entry and its parent directories. An existing floor is accepted
    /// only after the opened image and its parent directory are synced. Never
    /// rewrites the file.
    pub fn open(path: &Path) -> Result<Self, PinFileError> {
        Self::open_with(path, &Real)
    }

    fn open_with(path: &Path, steps: &dyn Steps) -> Result<Self, PinFileError> {
        let io = |source| PinFileError::Io {
            path: path.to_path_buf(),
            source,
        };
        let not_regular = |what: &str| {
            io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{what} is not a regular file"),
            ))
        };
        let mut created = Vec::new();
        if let Some(parent) = path.parent() {
            let mut missing = parent;
            while !missing.as_os_str().is_empty() && !missing.exists() {
                created.push(missing.to_path_buf());
                match missing.parent() {
                    Some(above) => missing = above,
                    None => break,
                }
            }
            std::fs::create_dir_all(parent).map_err(io)?;
        }
        let mut lock_name = path.file_name().unwrap_or_default().to_os_string();
        lock_name.push(".lock");
        let lock_path = path.with_file_name(lock_name);
        let mut options = std::fs::OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(FILE_MODE);
            // Never follow a planted symlink to the lock.
            options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
        }
        let lock = options.open(&lock_path).map_err(io)?;
        let lock_meta = lock.metadata().map_err(io)?;
        if !lock_meta.is_file() {
            return Err(not_regular("lock"));
        }
        if !try_lock(&lock).map_err(io)? {
            return Err(PinFileError::Held {
                path: path.to_path_buf(),
            });
        }
        // Parent sync on first lock: the fence's directory entry (and any directory
        // this open created) must survive a crash, or a later fence could vanish.
        if let Some(parent) = path.parent() {
            steps.sync_file(&lock).map_err(io)?;
            steps.sync_dir(parent).map_err(io)?;
            for directory in &created {
                if let Some(above) = directory
                    .parent()
                    .filter(|above| !above.as_os_str().is_empty())
                {
                    steps.sync_dir(above).map_err(io)?;
                }
            }
        }
        if lock.metadata().map_err(io)?.len() > 0 {
            return Err(PinFileError::Fenced { fence: lock_path });
        }
        let read = read_actual_file(path).map_err(io)?;
        let (loaded, floor, bytes) = match read {
            Some((bytes, file)) => {
                let parsed = parse(path, &bytes)?;
                if parsed.floor.is_some() {
                    // A prior unsynced rename can be visible after a restart: exact
                    // equality is not durability proof. Sync the validated descriptor
                    // itself (never a re-opened path) and then the parent.
                    steps.sync_file(&file).map_err(io)?;
                    if let Some(parent) = path.parent() {
                        steps.sync_dir(parent).map_err(io)?;
                    }
                }
                (parsed.records, parsed.floor, Some(bytes))
            }
            None => (Vec::new(), None, None),
        };
        Ok(Self {
            path: path.to_path_buf(),
            loaded,
            lock,
            writer: Mutex::new(Writer {
                floor,
                last_image: bytes,
                debt: 0,
                outstanding: 0,
                fence_dirty: false,
                fence_unsettled: false,
                uncertain: None,
            }),
        })
    }

    /// What the backing file is right now: absent, a version-1 image (no floor), or a
    /// version-2 image carrying the durable floor. Boot policy (fresh / normal /
    /// upgrade) is decided from this plus [`PinPersistence::load_manifest`].
    pub fn backing(&self) -> PinBacking {
        let writer = self
            .writer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match (&writer.last_image, &writer.floor) {
            (None, _) => PinBacking::Absent,
            (Some(_), None) => PinBacking::V1,
            (Some(_), Some(_)) => PinBacking::V2,
        }
    }

    fn io_text(&self, source: std::io::Error) -> String {
        PinFileError::Io {
            path: self.path.clone(),
            source,
        }
        .to_string()
    }

    /// Write and sync the fence. A failure leaves its durable state unknown.
    fn write_fence(&self, steps: &dyn Steps, writer: &mut Writer) -> std::io::Result<()> {
        let mut lock = &self.lock;
        let result = lock
            .rewind()
            .and_then(|()| lock.write_all(b"fenced\n"))
            .and_then(|()| steps.sync_file(&self.lock));
        match result {
            Ok(()) => {
                writer.fence_dirty = true;
                writer.fence_unsettled = false;
                Ok(())
            }
            Err(error) => {
                writer.fence_unsettled = true;
                Err(error)
            }
        }
    }

    fn clear_fence(&self, steps: &dyn Steps, writer: &mut Writer) -> std::io::Result<()> {
        self.lock.set_len(0)?;
        if let Err(error) = steps.sync_file(&self.lock) {
            // The truncation is visible but not known durable: the fence is neither
            // trusted as present nor known gone, so the next narrowing rewrites it.
            writer.fence_dirty = false;
            writer.fence_unsettled = true;
            return Err(error);
        }
        writer.fence_dirty = false;
        writer.fence_unsettled = false;
        writer.outstanding = 0;
        Ok(())
    }

    /// A complete image is durable. The fence goes only if the image covers every
    /// outstanding narrowing; otherwise it stays and the caller learns it.
    fn finish(
        &self,
        steps: &dyn Steps,
        writer: &mut Writer,
        covers: u64,
    ) -> Result<(), ManifestWriteError> {
        use ManifestWriteError::DurableCleanupFailed;
        if !writer.fence_dirty && !writer.fence_unsettled {
            return Ok(());
        }
        if covers < writer.outstanding {
            return Err(DurableCleanupFailed(
                "the image does not cover every outstanding narrowing; the fence is retained"
                    .into(),
            ));
        }
        self.clear_fence(steps, writer)
            .map_err(|source| DurableCleanupFailed(self.io_text(source)))
    }

    fn unsynced(&self, source: std::io::Error) -> String {
        format!(
            "{}; published but durability uncertain (directory sync failed)",
            self.io_text(source)
        )
    }

    /// The one serialized writer. `next` is `Some` only for a manifest commit.
    fn write_image(
        &self,
        steps: &dyn Steps,
        records: &[PinRecord],
        next: Option<&DurableManifest>,
        covers: u64,
    ) -> Result<(), ManifestWriteError> {
        use ManifestWriteError::{Blocked, NotPublished, OutcomeUncertain};
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| Blocked(ManifestBlock::WriterPoisoned))?;
        if let Some(next) = next {
            return self.commit_locked(steps, &mut writer, records, next, covers);
        }
        if writer.uncertain.is_some() {
            return Err(Blocked(ManifestBlock::UncertainWritePending));
        }
        let body = image(records, writer.floor.as_ref()).map_err(NotPublished)?;
        match write_atomic(&self.path, &body, steps) {
            Ok(()) => {
                writer.last_image = Some(body);
                self.finish(steps, &mut writer, covers)
            }
            Err(WriteError::NotPublished(source)) => Err(NotPublished(self.io_text(source))),
            Err(WriteError::Unsynced(source)) => {
                // Published, but the rename may vanish on a crash and revive an older
                // snapshot: fence, and never report the write as durable.
                writer.last_image = Some(body);
                let fenced = match self.write_fence(steps, &mut writer) {
                    Ok(()) => String::new(),
                    Err(error) => format!("; the fence failed too: {error}"),
                };
                Err(OutcomeUncertain(format!(
                    "{}{fenced}",
                    self.unsynced(source)
                )))
            }
        }
    }

    fn commit_locked(
        &self,
        steps: &dyn Steps,
        writer: &mut Writer,
        records: &[PinRecord],
        next: &DurableManifest,
        covers: u64,
    ) -> Result<(), ManifestWriteError> {
        use ManifestWriteError::{Blocked, NotPublished, OutcomeUncertain};
        next.validate().map_err(Blocked)?;
        if let Some(uncertain) = &writer.uncertain {
            if &uncertain.manifest != next {
                return Err(Blocked(ManifestBlock::UncertainWritePending));
            }
            return self.reconcile(steps, writer);
        }
        next.step_from(writer.floor.as_ref()).map_err(Blocked)?;
        // Never overwrite an image this writer did not produce or load.
        let actual =
            read_actual(&self.path).map_err(|source| NotPublished(self.io_text(source)))?;
        if actual != writer.last_image {
            return Err(Blocked(ManifestBlock::ImageConflict));
        }
        let body = image(records, Some(next)).map_err(NotPublished)?;
        // A floor advance narrows: fence durably before the image can replace the old one.
        let raised = !writer.fence_dirty;
        if raised {
            self.write_fence(steps, writer)
                .map_err(|source| NotPublished(self.io_text(source)))?;
        }
        match write_atomic(&self.path, &body, steps) {
            Ok(()) => {
                writer.floor = Some(next.clone());
                writer.last_image = Some(body);
                self.finish(steps, writer, covers)
            }
            Err(WriteError::NotPublished(source)) => {
                // The prior image stands; drop the fence only if this attempt raised it
                // and no narrowing is outstanding.
                if raised && writer.outstanding == 0 {
                    let _ = self.clear_fence(steps, writer);
                }
                Err(NotPublished(self.io_text(source)))
            }
            Err(WriteError::Unsynced(source)) => {
                writer.uncertain = Some(Uncertain {
                    prior: writer.last_image.clone(),
                    attempted: body,
                    manifest: next.clone(),
                    covers,
                });
                Err(OutcomeUncertain(self.unsynced(source)))
            }
        }
    }

    /// Resolve an uncertain write for the IDENTICAL attempted artifact: reread the
    /// actual file, and only if it is exactly the known prior or the attempted
    /// complete image finish the durable transaction (including the parent sync).
    fn reconcile(&self, steps: &dyn Steps, writer: &mut Writer) -> Result<(), ManifestWriteError> {
        use ManifestWriteError::{Blocked, NotPublished, OutcomeUncertain};
        let Some(uncertain) = writer.uncertain.as_ref() else {
            return Err(Blocked(ManifestBlock::ImageConflict));
        };
        let read = read_actual_file(&self.path)
            .map_err(|source| OutcomeUncertain(self.io_text(source)))?;
        let actual = read.as_ref().map(|(bytes, _)| bytes.as_slice());
        if actual == Some(uncertain.attempted.as_slice()) {
            // Sync the descriptor whose bytes were just validated, then the parent.
            let file = read.as_ref().map(|(_, file)| file);
            let synced = file
                .map_or(Ok(()), |file| steps.sync_file(file))
                .and_then(|()| {
                    self.path
                        .parent()
                        .map_or(Ok(()), |parent| steps.sync_dir(parent))
                });
            synced.map_err(|source| OutcomeUncertain(self.io_text(source)))?;
        } else if actual == uncertain.prior.as_deref() {
            match write_atomic(&self.path, &uncertain.attempted, steps) {
                Ok(()) => {}
                Err(WriteError::NotPublished(source)) => {
                    return Err(NotPublished(self.io_text(source)))
                }
                Err(WriteError::Unsynced(source)) => {
                    return Err(OutcomeUncertain(self.unsynced(source)))
                }
            }
        } else {
            return Err(Blocked(ManifestBlock::ImageConflict));
        }
        let mut covers = 0;
        if let Some(done) = writer.uncertain.take() {
            covers = done.covers;
            writer.floor = Some(done.manifest);
            writer.last_image = Some(done.attempted);
        }
        self.finish(steps, writer, covers)
    }

    fn fence_before_narrowing_with(&self, steps: &dyn Steps) -> Result<u64, String> {
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| "pin writer poisoned".to_string())?;
        // Only a fence KNOWN durable is trusted: after a truncate/clear whose sync
        // failed (or a failed fence write) the fence is written and synced again.
        if !writer.fence_dirty {
            self.write_fence(steps, &mut writer)
                .map_err(|source| self.io_text(source))?;
        }
        writer.debt += 1;
        writer.outstanding = writer.debt;
        Ok(writer.debt)
    }

    fn text(error: ManifestWriteError) -> String {
        match error {
            ManifestWriteError::OutcomeUncertain(detail)
            | ManifestWriteError::NotPublished(detail) => detail,
            other => other.to_string(),
        }
    }
}

impl PinPersistence for FilePinStore {
    fn load(&self) -> Vec<PinRecord> {
        self.loaded.clone()
    }

    /// A full-state image: it covers every narrowing issued so far.
    fn store(&self, records: &[PinRecord]) -> Result<(), String> {
        self.store_covering(records, u64::MAX)
    }

    fn store_covering(&self, records: &[PinRecord], covers: u64) -> Result<(), String> {
        self.write_image(&Real, records, None, covers)
            .map_err(Self::text)
    }

    fn fence(&self) -> Result<(), String> {
        let mut writer = self
            .writer
            .lock()
            .map_err(|_| "pin writer poisoned".to_string())?;
        self.write_fence(&Real, &mut writer)
            .map_err(|source| self.io_text(source))
    }

    fn fence_before_narrowing(&self) -> Result<u64, String> {
        self.fence_before_narrowing_with(&Real)
    }

    fn load_manifest(&self) -> Option<DurableManifest> {
        self.writer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .floor
            .clone()
    }

    fn commit_manifest_image(
        &self,
        records: &[PinRecord],
        next: &DurableManifest,
        covers: u64,
    ) -> Result<(), ManifestWriteError> {
        self.write_image(&Real, records, Some(next), covers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn rec(peer: &str, seed: u8) -> PinRecord {
        let fingerprint = PeerCertFingerprint::from_cert_der(&[seed; 8]);
        PinRecord {
            pin: TofuPin {
                peer: PeerId::new(peer),
                fingerprint: fingerprint.clone(),
                boot_nonce: 1,
                pinned_at_ns: 0,
                invalidated: None,
                repin_approval_id: None,
            },
            anchor: (fingerprint, 1),
            generation: 0,
            pending_observed: None,
            promoted: false,
        }
    }

    fn manifest(version: u64, hash: u8) -> DurableManifest {
        DurableManifest {
            floor: ManifestFloor {
                version,
                canonical_hash: [hash; 32],
                schema: 2,
            },
            apply_plan: vec![hash, 7],
        }
    }

    /// Fails chosen steps of the next write.
    #[derive(Default)]
    struct Fail {
        file: Cell<bool>,
        rename: Cell<bool>,
        dir: Cell<bool>,
        /// Fail the sync of an EMPTY file: the truncated fence (the lock is the only
        /// file whose sync follows a `set_len(0)`).
        empty: Cell<bool>,
        /// `(inode, O_NONBLOCK set)` of every non-empty file handed to `sync_file`.
        synced: std::cell::RefCell<Vec<(u64, bool)>>,
    }

    impl Steps for Fail {
        fn sync_file(&self, file: &std::fs::File) -> std::io::Result<()> {
            use std::os::unix::fs::MetadataExt;
            if self.file.get() {
                return Err(std::io::Error::other("injected file sync"));
            }
            let meta = file.metadata()?;
            if meta.len() == 0 && self.empty.get() {
                return Err(std::io::Error::other("injected fence clear sync"));
            }
            if meta.len() > 0 {
                let nonblock = rustix::fs::fcntl_getfl(file)
                    .is_ok_and(|flags| flags.contains(rustix::fs::OFlags::NONBLOCK));
                self.synced.borrow_mut().push((meta.ino(), nonblock));
            }
            file.sync_all()
        }
        fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
            if self.rename.get() {
                return Err(std::io::Error::other("injected rename"));
            }
            std::fs::rename(from, to)
        }
        fn sync_dir(&self, dir: &Path) -> std::io::Result<()> {
            if self.dir.get() {
                return Err(std::io::Error::other("injected directory sync"));
            }
            Real.sync_dir(dir)
        }
    }

    fn fixture() -> (tempfile::TempDir, PathBuf, FilePinStore) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(PIN_FILE_NAME);
        let store = FilePinStore::open(&path).unwrap();
        (dir, path, store)
    }

    fn fenced(path: &Path) -> bool {
        matches!(FilePinStore::open(path), Err(PinFileError::Fenced { .. }))
    }

    // Planted mutation: swallowing the sync failure as `Ok` (the old behavior) fails this.
    #[test]
    fn a_directory_sync_failure_is_a_distinct_uncertain_error_and_fences() {
        let (_dir, path, store) = fixture();
        let fail = Fail::default();
        fail.dir.set(true);
        let error = store
            .write_image(&fail, &[rec("peer-a", 1)], None, u64::MAX)
            .unwrap_err();
        assert!(matches!(error, ManifestWriteError::OutcomeUncertain(_)));
        assert!(FilePinStore::text(error).contains("durability uncertain"),);
        // The file was published, and the fence keeps a restart from trusting it blindly.
        assert_eq!(
            parse(&path, &std::fs::read(&path).unwrap())
                .unwrap()
                .records
                .len(),
            1
        );
        drop(store);
        assert!(fenced(&path));
    }

    #[test]
    fn an_ordinary_write_stays_schema_one_and_a_commit_makes_schema_two() {
        let (_dir, path, store) = fixture();
        store.store(&[rec("peer-a", 1)]).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"version\":1") && !text.contains("floor"));
        assert!(!text.contains("promoted"));
        let mut promoted = rec("peer-a", 1);
        promoted.promoted = true;
        store
            .commit_manifest_image(&[promoted.clone()], &manifest(3, 9), u64::MAX)
            .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"version\":2") && text.contains("\"promoted\":true"));
        // A later ordinary write keeps the floor and the marker.
        store.store(&[promoted.clone()]).unwrap();
        drop(store);
        let reopened = FilePinStore::open(&path).unwrap();
        assert_eq!(reopened.load(), vec![promoted]);
        assert_eq!(reopened.load_manifest(), Some(manifest(3, 9)));
    }

    #[test]
    fn a_rename_failure_publishes_nothing_and_leaves_no_fence() {
        let (_dir, path, store) = fixture();
        store.store(&[rec("peer-a", 1)]).unwrap();
        let before = std::fs::read(&path).unwrap();
        let fail = Fail::default();
        fail.rename.set(true);
        let error = store
            .write_image(&fail, &[rec("peer-a", 1)], Some(&manifest(2, 1)), u64::MAX)
            .unwrap_err();
        assert!(
            matches!(error, ManifestWriteError::NotPublished(_)),
            "{error}"
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(store.load_manifest(), None);
        drop(store);
        assert!(
            FilePinStore::open(&path).is_ok(),
            "the raised fence was cleared"
        );
    }

    // Planted mutation: fencing after the rename instead of before it fails this.
    #[test]
    fn a_crash_after_the_pre_fence_and_before_the_rename_reopens_fenced() {
        let (_dir, path, store) = fixture();
        store.fence_before_narrowing().unwrap();
        drop(store);
        assert!(fenced(&path));
        let (_dir, path, store) = fixture();
        let fail = Fail::default();
        fail.rename.set(true);
        store
            .write_image(&fail, &[], Some(&manifest(1, 1)), 0)
            .unwrap_err();
        // The commit's own fence was only for its attempt; the crash window is the
        // interval before that clear, modeled by a hard stop at the failing step.
        let hard = Fail::default();
        hard.dir.set(true);
        store
            .write_image(&hard, &[], Some(&manifest(1, 1)), 0)
            .unwrap_err();
        drop(store);
        assert!(fenced(&path), "an uncertain commit leaves the fence");
    }

    #[test]
    fn an_uncertain_commit_admits_only_the_identical_artifact_and_completes_it() {
        let (_dir, path, store) = fixture();
        store.store(&[rec("peer-a", 1)]).unwrap();
        let attempted = manifest(2, 5);
        let fail = Fail::default();
        fail.dir.set(true);
        let error = store
            .write_image(&fail, &[rec("peer-a", 1)], Some(&attempted), u64::MAX)
            .unwrap_err();
        assert!(matches!(error, ManifestWriteError::OutcomeUncertain(_)));
        assert_eq!(store.load_manifest(), None, "never an admitted floor");
        let blocked = |result: Result<(), ManifestWriteError>| {
            assert_eq!(
                result,
                Err(ManifestWriteError::Blocked(
                    ManifestBlock::UncertainWritePending
                ))
            );
        };
        blocked(store.write_image(&Real, &[], Some(&manifest(3, 6)), u64::MAX));
        blocked(store.write_image(&Real, &[rec("peer-b", 2)], None, u64::MAX));
        // Still failing: stays uncertain.
        assert!(matches!(
            store.write_image(&fail, &[], Some(&attempted), u64::MAX),
            Err(ManifestWriteError::OutcomeUncertain(_))
        ));
        store
            .write_image(&Real, &[], Some(&attempted), u64::MAX)
            .unwrap();
        assert_eq!(store.load_manifest(), Some(attempted.clone()));
        drop(store);
        let reopened = FilePinStore::open(&path).unwrap();
        assert_eq!(reopened.load_manifest(), Some(attempted));
        assert_eq!(reopened.load().len(), 1);
    }

    #[test]
    fn reconciliation_republishes_when_the_prior_image_is_what_survived() {
        let (_dir, path, store) = fixture();
        store.store(&[rec("peer-a", 1)]).unwrap();
        let prior = std::fs::read(&path).unwrap();
        let attempted = manifest(2, 5);
        let fail = Fail::default();
        fail.dir.set(true);
        store
            .write_image(&fail, &[rec("peer-a", 1)], Some(&attempted), u64::MAX)
            .unwrap_err();
        std::fs::write(&path, &prior).unwrap(); // the rename vanished in a crash model
        store
            .write_image(&Real, &[], Some(&attempted), u64::MAX)
            .unwrap();
        assert_eq!(
            parse(&path, &std::fs::read(&path).unwrap()).unwrap().floor,
            Some(attempted)
        );
    }

    #[test]
    fn reconciliation_refuses_any_other_actual_image() {
        let (_dir, path, store) = fixture();
        store.store(&[rec("peer-a", 1)]).unwrap();
        let attempted = manifest(2, 5);
        let fail = Fail::default();
        fail.dir.set(true);
        store
            .write_image(&fail, &[rec("peer-a", 1)], Some(&attempted), u64::MAX)
            .unwrap_err();
        // A higher record from elsewhere must never be overwritten.
        let foreign = image(&[rec("peer-a", 1)], Some(&manifest(9, 9))).unwrap();
        std::fs::write(&path, &foreign).unwrap();
        assert_eq!(
            store.write_image(&Real, &[], Some(&attempted), u64::MAX),
            Err(ManifestWriteError::Blocked(ManifestBlock::ImageConflict))
        );
        assert_eq!(std::fs::read(&path).unwrap(), foreign);
        std::fs::write(&path, b"garbage").unwrap();
        assert_eq!(
            store.write_image(&Real, &[], Some(&attempted), u64::MAX),
            Err(ManifestWriteError::Blocked(ManifestBlock::ImageConflict))
        );
    }

    #[test]
    fn the_writer_refuses_a_lower_or_forked_floor_and_a_foreign_image() {
        let (_dir, path, store) = fixture();
        store
            .commit_manifest_image(&[], &manifest(4, 4), u64::MAX)
            .unwrap();
        let conflict = Err(ManifestWriteError::Blocked(ManifestBlock::FloorConflict));
        assert_eq!(
            store.commit_manifest_image(&[], &manifest(3, 9), u64::MAX),
            conflict
        );
        assert_eq!(
            store.commit_manifest_image(&[], &manifest(4, 9), u64::MAX),
            conflict
        );
        store
            .commit_manifest_image(&[], &manifest(4, 4), u64::MAX)
            .expect("exact equality is an idempotent rewrite");
        store
            .commit_manifest_image(&[], &manifest(5, 5), u64::MAX)
            .unwrap();
        std::fs::write(&path, b"{}").unwrap();
        assert_eq!(
            store.commit_manifest_image(&[], &manifest(6, 6), u64::MAX),
            Err(ManifestWriteError::Blocked(ManifestBlock::ImageConflict))
        );
    }

    #[test]
    fn only_a_covering_image_clears_the_fence() {
        let (_dir, path, store) = fixture();
        let first = store.fence_before_narrowing().unwrap();
        let second = store.fence_before_narrowing().unwrap();
        assert_eq!((first, second), (1, 2));
        // A floor-only image that reflects only the first narrowing is durable but
        // may not clear the debt of the second.
        let error = store
            .commit_manifest_image(&[], &manifest(2, 2), first)
            .unwrap_err();
        assert!(
            matches!(error, ManifestWriteError::DurableCleanupFailed(_)),
            "{error}"
        );
        assert_eq!(
            store.load_manifest(),
            Some(manifest(2, 2)),
            "floor not rolled back"
        );
        assert!(store.store_covering(&[], first).is_err());
        store.store_covering(&[], second).unwrap();
        drop(store);
        assert!(FilePinStore::open(&path).is_ok());
    }

    #[test]
    fn a_boot_sync_failure_on_a_floor_image_keeps_the_store_closed() {
        let (_dir, path, store) = fixture();
        store
            .commit_manifest_image(&[rec("peer-a", 1)], &manifest(2, 2), u64::MAX)
            .unwrap();
        drop(store);
        let fail = Fail::default();
        fail.dir.set(true);
        assert!(matches!(
            FilePinStore::open_with(&path, &fail),
            Err(PinFileError::Io { .. })
        ));
        // Without a floor the opened image needs no extra sync of its own.
        let _ = FilePinStore::open(&path).unwrap();
    }

    fn lock_len(path: &Path) -> u64 {
        let mut name = path.file_name().unwrap().to_os_string();
        name.push(".lock");
        std::fs::metadata(path.with_file_name(name)).unwrap().len()
    }

    // Planted mutation: clearing with the RETRY's `covers` instead of the initial
    // attempted image's coverage turns the first half of this test red.
    #[test]
    fn an_uncertain_commit_clears_the_fence_only_by_its_initial_coverage() {
        let (_dir, path, store) = fixture();
        assert_eq!(store.fence_before_narrowing().unwrap(), 1);
        assert_eq!(store.fence_before_narrowing().unwrap(), 2);
        let attempted = manifest(2, 5);
        let fail = Fail::default();
        fail.dir.set(true);
        // The attempted image reflects only the first narrowing.
        assert!(matches!(
            store.write_image(&fail, &[], Some(&attempted), 1),
            Err(ManifestWriteError::OutcomeUncertain(_))
        ));
        // The retry claims full coverage, but it is the SAME artifact: it completes the
        // transaction without borrowing that claim, so the fence stays.
        assert!(matches!(
            store.write_image(&Real, &[], Some(&attempted), u64::MAX),
            Err(ManifestWriteError::DurableCleanupFailed(_))
        ));
        assert_eq!(store.load_manifest(), Some(attempted));
        drop(store);
        assert!(fenced(&path), "the second narrowing is still uncovered");

        // The converse: full initial coverage clears even if the retry states none.
        let (_dir, path, store) = fixture();
        store.fence_before_narrowing().unwrap();
        let attempted = manifest(2, 5);
        assert!(store
            .write_image(&fail, &[], Some(&attempted), u64::MAX)
            .is_err());
        store.write_image(&Real, &[], Some(&attempted), 0).unwrap();
        drop(store);
        assert!(FilePinStore::open(&path).is_ok());
    }

    // Planted mutation: trusting the stale `fence_dirty` after a failed clear sync
    // leaves the fence file empty while a narrowing proceeds.
    #[test]
    fn a_failed_fence_clear_sync_rewrites_the_fence_before_more_narrowing() {
        let (_dir, path, store) = fixture();
        store.fence_before_narrowing().unwrap();
        let fail = Fail::default();
        fail.empty.set(true);
        // A covering image is durable, but truncating the fence was not synced.
        assert!(matches!(
            store.write_image(&fail, &[], None, u64::MAX),
            Err(ManifestWriteError::DurableCleanupFailed(_))
        ));
        assert_eq!(lock_len(&path), 0, "the truncation is visible, not durable");
        // The next narrowing must fence again (write and sync), not trust the old one.
        assert_eq!(store.fence_before_narrowing_with(&Real).unwrap(), 2);
        assert!(lock_len(&path) > 0, "a fresh fence was written");
        drop(store);
        assert!(fenced(&path));
    }

    #[test]
    fn after_a_failed_clear_sync_a_later_covering_image_clears_for_real() {
        let (_dir, path, store) = fixture();
        store.fence_before_narrowing().unwrap();
        let fail = Fail::default();
        fail.empty.set(true);
        assert!(store.write_image(&fail, &[], None, u64::MAX).is_err());
        // Nothing new was narrowed, but the fence's durable state is unknown: the next
        // complete covering image settles it with a synced clear.
        store.write_image(&Real, &[], None, u64::MAX).unwrap();
        drop(store);
        assert!(FilePinStore::open(&path).is_ok());
    }

    // Planted mutation: re-opening the path (File::open) for the sync fails the
    // O_NONBLOCK identity of the validated descriptor.
    #[test]
    fn boot_and_reconcile_sync_the_validated_descriptor() {
        use std::os::unix::fs::MetadataExt;
        let (_dir, path, store) = fixture();
        store
            .commit_manifest_image(&[rec("peer-a", 1)], &manifest(2, 2), u64::MAX)
            .unwrap();
        let ino = std::fs::metadata(&path).unwrap().ino();
        drop(store);
        let spy = Fail::default();
        let reopened = FilePinStore::open_with(&path, &spy).unwrap();
        assert_eq!(*spy.synced.borrow(), vec![(ino, true)]);
        // A floorless (version-1) image needs no boot sync of its own.
        drop(reopened);
        let (_dir, path, store) = fixture();
        store.store(&[rec("peer-a", 1)]).unwrap();
        drop(store);
        let spy = Fail::default();
        FilePinStore::open_with(&path, &spy).unwrap();
        assert!(spy.synced.borrow().is_empty());

        // Reconciliation syncs the descriptor it validated the attempted bytes on.
        let (_dir, path, store) = fixture();
        let attempted = manifest(2, 5);
        let fail = Fail::default();
        fail.dir.set(true);
        assert!(store
            .write_image(&fail, &[], Some(&attempted), u64::MAX)
            .is_err());
        let ino = std::fs::metadata(&path).unwrap().ino();
        let spy = Fail::default();
        store
            .write_image(&spy, &[], Some(&attempted), u64::MAX)
            .unwrap();
        assert!(
            spy.synced.borrow().contains(&(ino, true)),
            "{:?}",
            spy.synced
        );
    }

    // Planted mutation: comparing against the lifetime sequence instead of the
    // outstanding coverage leaves a clean prior image fenced.
    #[test]
    fn an_independently_unpublished_attempt_keeps_only_real_outstanding_debt() {
        let (_dir, path, store) = fixture();
        // A narrowing that was fully covered: the lifetime sequence is 1, nothing owed.
        assert_eq!(store.fence_before_narrowing().unwrap(), 1);
        store.store_covering(&[], 1).unwrap();
        let fail = Fail::default();
        fail.rename.set(true);
        assert!(matches!(
            store.write_image(&fail, &[], Some(&manifest(2, 2)), u64::MAX),
            Err(ManifestWriteError::NotPublished(_))
        ));
        drop(store);
        assert!(
            !fenced(&path),
            "the prior image is clean; the attempt's fence is lifted"
        );

        // A real earlier debt survives the same failure.
        let (_dir, path, store) = fixture();
        store.fence_before_narrowing().unwrap();
        store.store_covering(&[], 1).unwrap();
        assert_eq!(store.fence_before_narrowing().unwrap(), 2);
        assert!(matches!(
            store.write_image(&fail, &[], Some(&manifest(2, 2)), 1),
            Err(ManifestWriteError::NotPublished(_))
        ));
        drop(store);
        assert!(fenced(&path), "narrowing 2 is still owed");
    }
}
