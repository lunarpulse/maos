//! Story 38.7 — a foreign agent's file reads and writes as Host operations. The only durable file effect of a run.
//!
//! The agent names `/tmp/roots/<name>/<relative>`, the empty directory the shim made for a granted root. The Host
//! reaches the file from a directory handle it opened when the run started, one component at a time and following
//! no link, so nothing renamed or linked afterwards can redirect it. A read is decided and logged before the file
//! is opened; a write waits for a native approval bound to the run, session, turn, request, root, path, length and
//! content, and is judged again at the instant of writing.
// maos-control: foreign_durable_ops

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::path::PathBuf;

use maos_domain::approval_hold::{ApprovalGate, ApprovalRequest};
use maos_domain::invariants::i1::{IntentClass, Scope};
use rustix::fs::{AtFlags, FileType, Mode, OFlags};
use sha2::{Digest, Sha256};

use super::config::resolve_root;
use super::gate::GrantedRoot;

/// The largest content read or written: the escaped message still fits one line of the protocol.
pub const MAX_CONTENT: usize = 128 * 1024;
/// Where the shim makes the root names.
const VIRTUAL: &str = "/tmp/roots/";

pub const CODE_PATH: &str = "foreign_path_refused";
pub const CODE_ROOT: &str = "foreign_root_refused";
pub const CODE_READ_ONLY: &str = "foreign_root_read_only";
pub const CODE_SIZE: &str = "foreign_file_too_large";
pub const CODE_FILE: &str = "foreign_file_unavailable";

/// One granted root, held open.
pub struct Root {
    name: String,
    path: PathBuf,
    writable: bool,
    handle: OwnedFd,
}

pub struct Roots {
    roots: Vec<Root>,
    protected: Vec<PathBuf>,
}

/// A file named by the agent, under one root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    root: usize,
    parents: Vec<String>,
    file: String,
}

fn directory() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

impl Roots {
    /// Open each granted root.
    ///
    /// # Errors
    /// [`CODE_ROOT`] for a root that cannot be opened or now reaches a protected path.
    pub fn open(granted: &[GrantedRoot], protected: Vec<PathBuf>) -> Result<Self, &'static str> {
        let mut roots = Vec::with_capacity(granted.len());
        for grant in granted {
            if resolve_root(&grant.path, &protected).ok().as_ref() != Some(&grant.path) {
                return Err(CODE_ROOT);
            }
            let handle =
                rustix::fs::open(&grant.path, directory(), Mode::empty()).map_err(|_| CODE_ROOT)?;
            roots.push(Root {
                name: grant.name.clone(),
                path: grant.path.clone(),
                writable: grant.write,
                handle,
            });
        }
        Ok(Self { roots, protected })
    }

    #[must_use]
    pub fn readable(&self) -> bool {
        !self.roots.is_empty()
    }

    #[must_use]
    pub fn writable(&self) -> bool {
        self.roots.iter().any(|root| root.writable)
    }

    /// The file `path` names. Purely the form of the path; nothing is opened.
    ///
    /// # Errors
    /// [`CODE_PATH`] outside `/tmp/roots/<name>/`, or with an empty, `.` or `..` segment.
    pub fn name(&self, path: &str) -> Result<Named, &'static str> {
        let (root, relative) = path
            .strip_prefix(VIRTUAL)
            .and_then(|rest| rest.split_once('/'))
            .ok_or(CODE_PATH)?;
        let root = self
            .roots
            .iter()
            .position(|known| known.name == root)
            .ok_or(CODE_PATH)?;
        let mut parents: Vec<String> = relative.split('/').map(str::to_owned).collect();
        if parents
            .iter()
            .any(|part| part.is_empty() || part == "." || part == ".." || part.contains('\0'))
        {
            return Err(CODE_PATH);
        }
        // A name that could rearrange or hide the text where it is read is refused.
        if relative.chars().any(|c| {
            c.is_control()
                || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        }) {
            return Err(CODE_PATH);
        }
        let file = parents.pop().ok_or(CODE_PATH)?;
        Ok(Named {
            root,
            parents,
            file,
        })
    }

    /// The directory holding `named`, reached from the held handle. The root is judged again here: it must still
    /// be the directory that was opened and reach no protected path.
    fn parent(&self, named: &Named) -> Result<OwnedFd, &'static str> {
        let root = &self.roots[named.root];
        if resolve_root(&root.path, &self.protected).ok().as_ref() != Some(&root.path) {
            return Err(CODE_ROOT);
        }
        let held = rustix::fs::fstat(&root.handle).map_err(|_| CODE_ROOT)?;
        let now = rustix::fs::stat(&root.path).map_err(|_| CODE_ROOT)?;
        if (held.st_dev, held.st_ino) != (now.st_dev, now.st_ino) {
            return Err(CODE_ROOT);
        }
        let mut at = root.handle.try_clone().map_err(|_| CODE_ROOT)?;
        for part in &named.parents {
            at = rustix::fs::openat(&at, part.as_str(), directory(), Mode::empty())
                .map_err(|_| CODE_PATH)?;
        }
        Ok(at)
    }

    /// Open the regular file `named` with `flags`.
    fn file(&self, named: &Named, flags: OFlags) -> Result<File, &'static str> {
        let parent = self.parent(named)?;
        let fd = rustix::fs::openat(
            &parent,
            named.file.as_str(),
            flags | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::from_raw_mode(0o600),
        )
        .map_err(|_| CODE_FILE)?;
        let file = File::from(fd);
        if !file.metadata().map_err(|_| CODE_FILE)?.is_file() {
            return Err(CODE_FILE);
        }
        Ok(file)
    }

    /// The text of `named`, from line `line` (1-based) for at most `limit` lines.
    ///
    /// # Errors
    /// The file cannot be reached, is above [`MAX_CONTENT`] or is not text.
    pub fn read(
        &self,
        named: &Named,
        line: Option<u64>,
        limit: Option<u64>,
    ) -> Result<String, &'static str> {
        let file = self.file(named, OFlags::RDONLY)?;
        let mut bytes = Vec::new();
        file.take(MAX_CONTENT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| CODE_FILE)?;
        if bytes.len() > MAX_CONTENT {
            return Err(CODE_SIZE);
        }
        let text = String::from_utf8(bytes).map_err(|_| CODE_FILE)?;
        if line.is_none() && limit.is_none() {
            return Ok(text);
        }
        let skip = usize::try_from(line.unwrap_or(1).saturating_sub(1)).unwrap_or(usize::MAX);
        let take = limit.map_or(usize::MAX, |n| usize::try_from(n).unwrap_or(usize::MAX));
        Ok(text.split_inclusive('\n').skip(skip).take(take).collect())
    }

    /// Whether `named` may be written at all: a writable root and content within the bound.
    ///
    /// # Errors
    /// [`CODE_READ_ONLY`] or [`CODE_SIZE`], or the parent cannot be reached.
    pub fn may_write(&self, named: &Named, content: &str) -> Result<(), &'static str> {
        if !self.roots[named.root].writable {
            return Err(CODE_READ_ONLY);
        }
        if content.len() > MAX_CONTENT {
            return Err(CODE_SIZE);
        }
        self.parent(named).map(drop)
    }

    /// The host path of `named`: what a write's approval is bound to.
    #[must_use]
    pub fn host_path(&self, named: &Named) -> String {
        let mut path = self.roots[named.root].path.clone();
        path.extend(&named.parents);
        path.push(&named.file);
        path.display().to_string()
    }

    /// Replace the content of `named`, creating it in an existing directory. The new content is written beside the
    /// file and renamed over it: a failure leaves the old file as it was, and a file reachable under another name
    /// is left alone under that name.
    ///
    /// # Errors
    /// As [`Self::may_write`], or the write fails.
    pub fn write(&self, named: &Named, content: &str) -> Result<(), &'static str> {
        self.may_write(named, content)?;
        let parent = self.parent(named)?;
        let mode = match rustix::fs::statat(&parent, named.file.as_str(), AtFlags::SYMLINK_NOFOLLOW)
        {
            Ok(found) if FileType::from_raw_mode(found.st_mode) == FileType::RegularFile => {
                Mode::from_raw_mode(found.st_mode & 0o777)
            }
            Ok(_) => return Err(CODE_FILE),
            Err(rustix::io::Errno::NOENT) => Mode::from_raw_mode(0o600),
            Err(_) => return Err(CODE_FILE),
        };
        let mut random = [0; 8];
        getrandom::fill(&mut random).map_err(|_| CODE_FILE)?;
        let beside = format!(".maos-write-{}", hex::encode(random));
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let fd =
            rustix::fs::openat(&parent, beside.as_str(), flags, mode).map_err(|_| CODE_FILE)?;
        let mut file = File::from(fd);
        let written = file
            .write_all(content.as_bytes())
            .and_then(|()| rustix::fs::fchmod(&file, mode).map_err(Into::into))
            .and_then(|()| file.sync_all())
            .and_then(|()| {
                rustix::fs::renameat(&parent, beside.as_str(), &parent, named.file.as_str())
                    .map_err(Into::into)
            });
        if written.is_err() {
            let _ = rustix::fs::unlinkat(&parent, beside.as_str(), AtFlags::empty());
        }
        written.map_err(|_| CODE_FILE)
    }
}

/// The class label that binds an approval to one write.
#[must_use]
pub fn write_label(
    run_id: &str,
    session: u64,
    turn: u64,
    seq: u64,
    named: &Named,
    content: &str,
) -> String {
    let mut hash = Sha256::new();
    for part in named
        .parents
        .iter()
        .chain([&named.file])
        .map(String::as_str)
        .chain([content])
    {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part.as_bytes());
    }
    format!(
        "interactive:foreign-write:{run_id}:{session}:{turn}:{seq}:{}:{}:{}",
        named.root,
        content.len(),
        hex::encode(hash.finalize())
    )
}

/// Say what the pending approval `label` of `scope` is about: shown to the operator, journaled nowhere.
pub fn describe(
    approvals: &crate::approval_hold::ApprovalHold,
    spirit_pid: u32,
    ttl_secs: u32,
    scope: &Scope,
    label: &str,
    display: &str,
) {
    let request = ApprovalRequest {
        spirit_pid,
        scope,
        ttl_secs,
        posture_hash: [0; 32],
        intent_class: IntentClass::Standard,
        approval_class: label,
    };
    if approvals.describe(&request, display).is_err() {
        eprintln!("maos: a pending foreign approval could not be described; it shows no path");
    }
}

/// Spend the approval `label` of `scope` if a human gave it: `None` while it waits, `Some(false)` when denied or
/// expired. The operator is shown the scope's kind, not its contents.
pub fn approval(
    approvals: &crate::approval_hold::ApprovalHold,
    spirit_pid: u32,
    ttl_secs: u32,
    scope: &Scope,
    label: &str,
) -> Option<bool> {
    let request = ApprovalRequest {
        spirit_pid,
        scope,
        ttl_secs,
        posture_hash: [0; 32],
        intent_class: IntentClass::Standard,
        approval_class: label,
    };
    if approvals.approved(&request) {
        return Some(approvals.consume(&request));
    }
    match approvals.pending() {
        Ok(pending)
            if pending
                .iter()
                .any(|waiting| waiting.approval_class == label) =>
        {
            None
        }
        // No longer pending: a human said no, or it expired. A store that cannot answer is the same.
        _ => Some(approvals.approved(&request) && approvals.consume(&request)),
    }
}
