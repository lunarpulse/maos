//! The signer state file `<audit dir>/tlog-signer.state` (`signer_state`, E36-REQ-141, -172).
//!
//! The file lives outside the log database, mode 0600, beside the key material. It holds what the
//! signer remembers of its own history: the phase, the `log_id`, the last signed size, root and
//! frontier, and every key the Host signed with. A database that is restored, reset or rewound is
//! found out by comparing it with this file (`continuity`).
//!
//! The format is plain text, one `name=value` per line, ending in a checksum of every line before
//! it. A file whose first line is not the magic line, or whose fields do not parse, is corrupt; a
//! file of another version or with a wrong checksum is torn. Both end continuity.
//!
//! ```text
//! maos.tlog.signer-state LF
//! version=1 LF
//! phase=bootstrap|active LF
//! retired=0|1 LF
//! log_id=<hex32> LF
//! last_size=none|<n> LF
//! last_root=none|<hex64> LF
//! frontier=none|<hex> LF
//! key=<hex64 public key> <algorithm> <use,use> <none|stopped size> LF       (zero or more)
//! checksum=<hex64 of the lines above> LF
//! ```

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::receipt::{hex, unhex};
use crate::tree::{Frontier, Hash};

/// The file's name inside the audit directory.
pub const SIGNER_STATE_NAME: &str = "tlog-signer.state";
const MAGIC: &str = "maos.tlog.signer-state";
/// The version this build writes and reads.
pub const VERSION: u32 = 1;

/// How far the signer's history goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Written first at activation: no head was ever signed.
    Bootstrap,
    /// Written after the first head's checkpoint transaction.
    Active,
}

impl Phase {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bootstrap => "bootstrap",
            Self::Active => "active",
        }
    }
}

/// The last head the signer signed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    pub size: u64,
    pub root: Hash,
    /// `Frontier::to_bytes` at `size`.
    pub frontier: Vec<u8>,
}

/// One key the Host signed with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyRecord {
    pub public_key: [u8; 32],
    pub algorithm: String,
    /// `checkpoint`, `receipt` or `manifest`.
    pub uses: Vec<String>,
    /// The size at which the key stopped signing; `None` while it is active.
    pub stopped_at_size: Option<u64>,
}

/// The decoded file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignerState {
    pub phase: Phase,
    /// Marked by `new-origin` on the copy it keeps of the state it ended.
    pub retired: bool,
    pub log_id: [u8; 16],
    pub last: Option<Head>,
    pub keys: Vec<KeyRecord>,
}

/// What reading the file found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadOutcome {
    Absent,
    /// A wrong version or checksum.
    Torn(String),
    /// Anything else the file should not look like, or a file that cannot be read.
    Corrupt(String),
    State(SignerState),
}

impl SignerState {
    /// The marker written first at activation: no head, no keys.
    pub fn bootstrap(log_id: [u8; 16]) -> Self {
        Self {
            phase: Phase::Bootstrap,
            retired: false,
            log_id,
            last: None,
            keys: Vec::new(),
        }
    }

    /// The size of the last head, 0 before the first.
    pub fn last_size(&self) -> u64 {
        self.last.as_ref().map_or(0, |head| head.size)
    }

    /// Record which keys sign now (`current`, every one with `stopped_at_size` `None`). A key the
    /// file lists as active that is not among them stops at `at_size`, the size of the last head;
    /// a key that is not listed is appended; a stopped key that signs again is active again.
    /// Returns whether anything changed (E36-REQ-183).
    pub fn reconcile_keys(&mut self, current: &[KeyRecord], at_size: u64) -> bool {
        let mut changed = false;
        for key in &mut self.keys {
            let signs_now = current.iter().any(|c| c.public_key == key.public_key);
            match (signs_now, key.stopped_at_size) {
                (false, None) => {
                    key.stopped_at_size = Some(at_size);
                    changed = true;
                }
                (true, Some(_)) => {
                    key.stopped_at_size = None;
                    changed = true;
                }
                _ => {}
            }
        }
        for key in current {
            if !self.keys.iter().any(|k| k.public_key == key.public_key) {
                self.keys.push(key.clone());
                changed = true;
            }
        }
        changed
    }

    fn body(&self) -> String {
        let word = |value: Option<String>| value.unwrap_or_else(|| "none".to_owned());
        let mut out = format!(
            "{MAGIC}\nversion={VERSION}\nphase={}\nretired={}\nlog_id={}\nlast_size={}\n\
             last_root={}\nfrontier={}\n",
            self.phase.as_str(),
            u8::from(self.retired),
            hex(&self.log_id),
            word(self.last.as_ref().map(|h| h.size.to_string())),
            word(self.last.as_ref().map(|h| hex(&h.root))),
            word(self.last.as_ref().map(|h| hex(&h.frontier))),
        );
        for key in &self.keys {
            out.push_str(&format!(
                "key={} {} {} {}\n",
                hex(&key.public_key),
                key.algorithm,
                key.uses.join(","),
                word(key.stopped_at_size.map(|n| n.to_string())),
            ));
        }
        out
    }

    /// The bytes written to disk: the body and its checksum line.
    pub fn render(&self) -> String {
        let body = self.body();
        let checksum = hex(&Sha256::digest(body.as_bytes()));
        format!("{body}checksum={checksum}\n")
    }

    /// Decode a file's text.
    pub fn parse(text: &str) -> ReadOutcome {
        let corrupt = |why: &str| ReadOutcome::Corrupt(why.to_owned());
        let Some((body, checksum_line)) = text
            .strip_suffix('\n')
            .and_then(|t| t.rfind('\n').map(|at| t.split_at(at + 1)))
        else {
            return corrupt("the file has no checksum line");
        };
        let mut lines = body.lines();
        if lines.next() != Some(MAGIC) {
            return corrupt("the first line is not the signer state magic");
        }
        match lines.next().and_then(|l| l.strip_prefix("version=")) {
            Some(version) if version == VERSION.to_string() => {}
            Some(version) => return ReadOutcome::Torn(format!("version {version}")),
            None => return corrupt("the version line is missing"),
        }
        let Some(recorded) = checksum_line.strip_prefix("checksum=") else {
            return corrupt("the last line is not the checksum");
        };
        if recorded != hex(&Sha256::digest(body.as_bytes())) {
            return ReadOutcome::Torn("checksum".to_owned());
        }
        match Self::decode(lines) {
            Ok(state) => ReadOutcome::State(state),
            Err(why) => ReadOutcome::Corrupt(why),
        }
    }

    fn decode<'a>(mut lines: impl Iterator<Item = &'a str>) -> Result<Self, String> {
        let mut field = |name: &str| -> Result<&'a str, String> {
            lines
                .next()
                .and_then(|line| line.strip_prefix(name))
                .and_then(|rest| rest.strip_prefix('='))
                .ok_or_else(|| format!("the `{name}` line is missing"))
        };
        let phase = match field("phase")? {
            "bootstrap" => Phase::Bootstrap,
            "active" => Phase::Active,
            other => return Err(format!("phase `{other}`")),
        };
        let retired = match field("retired")? {
            "0" => false,
            "1" => true,
            other => return Err(format!("retired `{other}`")),
        };
        let log_id: [u8; 16] = unhex(field("log_id")?)
            .and_then(|b| b.try_into().ok())
            .ok_or("log_id is not 32 hex characters")?;
        let last_size = field("last_size")?;
        let last_root = field("last_root")?;
        let frontier = field("frontier")?;
        let last = match (last_size, last_root, frontier) {
            ("none", "none", "none") => None,
            (size, root, frontier) => {
                let size: u64 = size.parse().map_err(|_| "last_size is not a number")?;
                let root: Hash = unhex(root)
                    .and_then(|b| b.try_into().ok())
                    .ok_or("last_root is not 64 hex characters")?;
                let frontier = unhex(frontier).ok_or("frontier is not hex")?;
                let rebuilt = Frontier::from_parts(size, &frontier)
                    .map_err(|e| format!("frontier: {e}"))?;
                if rebuilt.root() != root {
                    return Err("the frontier does not reproduce last_root".into());
                }
                Some(Head {
                    size,
                    root,
                    frontier,
                })
            }
        };
        if (phase == Phase::Active) != last.is_some() {
            return Err("the phase and the last head disagree".into());
        }
        let mut keys = Vec::new();
        let rest: Vec<&str> = lines.collect();
        for line in rest {
            let value = line
                .strip_prefix("key=")
                .ok_or_else(|| format!("unexpected line `{line}`"))?;
            let parts: Vec<&str> = value.split(' ').collect();
            let [public_key, algorithm, uses, stopped] = parts.as_slice() else {
                return Err(format!("key line `{value}`"));
            };
            keys.push(KeyRecord {
                public_key: unhex(public_key)
                    .and_then(|b| b.try_into().ok())
                    .ok_or("a key is not 64 hex characters")?,
                algorithm: (*algorithm).to_owned(),
                uses: uses.split(',').map(str::to_owned).collect(),
                stopped_at_size: match *stopped {
                    "none" => None,
                    n => Some(n.parse().map_err(|_| "a key's stop size is not a number")?),
                },
            });
        }
        Ok(Self {
            phase,
            retired,
            log_id,
            last,
            keys,
        })
    }
}

/// The path of the state file in `dir`.
pub fn path_in(dir: &Path) -> PathBuf {
    dir.join(SIGNER_STATE_NAME)
}

/// Read the state file of `dir`.
pub fn read(dir: &Path) -> ReadOutcome {
    read_path(&path_in(dir))
}

/// Read a state file at `path` (a retired copy, for instance).
pub fn read_path(path: &Path) -> ReadOutcome {
    match std::fs::read(path) {
        Ok(bytes) => match std::str::from_utf8(&bytes) {
            Ok(text) => SignerState::parse(text),
            Err(_) => ReadOutcome::Corrupt("the file is not text".into()),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => ReadOutcome::Absent,
        Err(error) => ReadOutcome::Corrupt(format!("cannot read the file: {error}")),
    }
}

/// Write `state` as the state file of `dir`: a temporary file, fsync, rename, fsync of the
/// directory, mode 0600. A kill leaves the old file or the new one, never half of either.
pub fn write(dir: &Path, state: &SignerState) -> io::Result<()> {
    write_named(dir, SIGNER_STATE_NAME, state)
}

fn write_named(dir: &Path, name: &str, state: &SignerState) -> io::Result<()> {
    let target = dir.join(name);
    let temp = dir.join(format!("{name}.tmp"));
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temp)?;
    file.write_all(state.render().as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temp, &target)?;
    File::open(dir)?.sync_all()
}

/// The name under which `new-origin` keeps the state of the origin it ends.
pub fn retired_name(log_id: &[u8; 16]) -> String {
    format!("{SIGNER_STATE_NAME}.retired-{}", hex(log_id))
}

/// Keep `state` as a marked copy beside the live file (`new-origin`).
pub fn keep_retired(dir: &Path, state: &SignerState) -> io::Result<PathBuf> {
    let name = retired_name(&state.log_id);
    let mut marked = state.clone();
    marked.retired = true;
    write_named(dir, &name, &marked)?;
    Ok(dir.join(name))
}
