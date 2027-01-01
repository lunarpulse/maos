//! Story 38.7 — a foreign agent's file reads and writes as Host operations. The only durable file effect of a run.
//!
//! The agent names `/tmp/roots/<name>/<relative>`, the empty directory the shim made for a granted root. The Host
//! reaches the file from a directory handle it opened when the run started, following no link, so nothing renamed or
//! linked afterwards can redirect it; what is reached is opened only after the operation is decided and logged. A
//! write waits for a native approval bound to the run, session, turn, request, root, path, length and content. Its
//! bytes are staged first and judged again at the instant they take the file's name.
// maos-control: foreign_durable_ops

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use maos_domain::approval_hold::{ApprovalGate, ApprovalRequest};
use maos_domain::invariants::i1::{IntentClass, Scope};
use rustix::fs::{AtFlags, FileType, Mode, OFlags};
use sha2::{Digest, Sha256};
use std::os::unix::fs::MetadataExt;

use super::config::resolve_root;
use super::gate::GrantedRoot;

/// The largest content read or written: the escaped message still fits one line of the protocol.
pub const MAX_CONTENT: usize = 128 * 1024;
/// The longest path under a root and the longest of its names: what an operator is shown stays readable.
const MAX_RELATIVE: usize = 1024;
const MAX_NAME: usize = 255;
/// Where the shim makes the root names.
const VIRTUAL: &str = "/tmp/roots/";

pub const CODE_PATH: &str = "foreign_path_refused";
pub const CODE_ROOT: &str = "foreign_root_refused";
pub const CODE_READ_ONLY: &str = "foreign_root_read_only";
pub const CODE_SIZE: &str = "foreign_file_too_large";
pub const CODE_FILE: &str = "foreign_file_unavailable";
/// The file has another name, which may lie outside the grant.
pub const CODE_LINKED: &str = "foreign_file_linked";
/// Another user of this machine could rename a directory of the path while the file is written.
pub const CODE_SHARED: &str = "foreign_directory_shared";
/// `line` or `limit` is not a whole number in range.
pub const CODE_WINDOW: &str = "foreign_read_window_invalid";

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
    /// [`CODE_ROOT`] for a root that cannot be opened or now reaches a protected path; [`CODE_SHARED`] for one that
    /// another user of this machine could move.
    pub fn open(granted: &[GrantedRoot], protected: Vec<PathBuf>) -> Result<Self, &'static str> {
        let mut roots = Vec::with_capacity(granted.len());
        for grant in granted {
            if resolve_root(&grant.path, &protected).ok().as_ref() != Some(&grant.path) {
                return Err(CODE_ROOT);
            }
            anchored(&grant.path)?;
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
    /// [`CODE_PATH`] outside `/tmp/roots/<name>/`, too long, or with an empty, `.` or `..` segment.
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
        if relative.len() > MAX_RELATIVE {
            return Err(CODE_PATH);
        }
        let mut parents: Vec<String> = relative.split('/').map(str::to_owned).collect();
        if parents
            .iter()
            .any(|part| part.is_empty() || part == "." || part == ".." || part.len() > MAX_NAME)
        {
            return Err(CODE_PATH);
        }
        // A name that could rearrange or hide the text where it is read is refused.
        if relative.chars().any(|c| {
            c.is_control()
                || matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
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

    /// The root of `named`, judged again: it must still be the directory that was opened and reach no protected path.
    fn root(&self, named: &Named) -> Result<&Root, &'static str> {
        let root = &self.roots[named.root];
        if resolve_root(&root.path, &self.protected).ok().as_ref() != Some(&root.path) {
            return Err(CODE_ROOT);
        }
        let held = rustix::fs::fstat(&root.handle).map_err(|_| CODE_ROOT)?;
        let now = rustix::fs::stat(&root.path).map_err(|_| CODE_ROOT)?;
        if (held.st_dev, held.st_ino) != (now.st_dev, now.st_ino) {
            return Err(CODE_ROOT);
        }
        anchored(&root.path)?;
        Ok(root)
    }

    /// The directory a write of `named` goes into, reached from the held handle one component at a time. No other
    /// user may be able to rename any of them: the kernel has no rename that stays beneath a root, so a directory
    /// moved away meanwhile would take the write with it.
    fn parent(&self, named: &Named) -> Result<OwnedFd, &'static str> {
        let mut at = self
            .root(named)?
            .handle
            .try_clone()
            .map_err(|_| CODE_ROOT)?;
        private(&at)?;
        for part in &named.parents {
            at = rustix::fs::openat(&at, part.as_str(), directory(), Mode::empty())
                .map_err(|_| CODE_PATH)?;
            private(&at)?;
        }
        Ok(at)
    }

    /// The text of `named`, from line `line` (1-based) for at most `limit` lines.
    ///
    /// # Errors
    /// The file cannot be reached, has another name, is above [`MAX_CONTENT`] or is not text.
    pub fn read(
        &self,
        named: &Named,
        line: Option<u64>,
        limit: Option<u64>,
    ) -> Result<String, &'static str> {
        let root = self.root(named)?;
        let mut relative: PathBuf = named.parents.iter().collect();
        relative.push(&named.file);
        let file = File::from(beneath(&root.handle, &relative).map_err(|_| CODE_FILE)?);
        let found = file.metadata().map_err(|_| CODE_FILE)?;
        if !found.is_file() {
            return Err(CODE_FILE);
        }
        // A name of the file that was taken away since the lookup is not seen: a stated limit.
        if found.nlink() > 1 {
            return Err(CODE_LINKED);
        }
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

    /// Whether `named` may be written by what was granted: a writable root and content within the bound. Nothing of
    /// the host's files is looked at.
    ///
    /// # Errors
    /// [`CODE_READ_ONLY`] or [`CODE_SIZE`].
    pub fn grants_write(&self, named: &Named, content: &str) -> Result<(), &'static str> {
        if !self.roots[named.root].writable {
            return Err(CODE_READ_ONLY);
        }
        if content.len() > MAX_CONTENT {
            return Err(CODE_SIZE);
        }
        Ok(())
    }

    /// Whether the directory `named` would be written into can be reached: asked before a human is.
    ///
    /// # Errors
    /// [`CODE_ROOT`], [`CODE_PATH`] or [`CODE_SHARED`].
    pub fn reaches(&self, named: &Named) -> Result<(), &'static str> {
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

    /// What the operator is shown of a write of `named`: one line, in which two different paths never look the same.
    #[must_use]
    pub fn shown(&self, named: &Named, length: usize) -> String {
        let path = self.host_path(named);
        let mut shown = format!("write {length} bytes to {path:?}");
        if !path.is_ascii() {
            shown.push_str(&format!(" ({})", path.escape_default()));
        }
        shown
    }

    /// Put `content` down beside the file `named`, in a directory only this user can enter. Nothing has the file's
    /// name until [`Staged::publish`]; a dropped [`Staged`] leaves nothing behind.
    ///
    /// # Errors
    /// As [`Self::grants_write`] and [`Self::reaches`], or the bytes cannot be written.
    pub fn stage(&self, named: &Named, content: &str) -> Result<Staged, &'static str> {
        self.grants_write(named, content)?;
        let parent = self.parent(named)?;
        let mode = mode_for(&parent, &named.file)?;
        let mut random = [0; 8];
        getrandom::fill(&mut random).map_err(|_| CODE_FILE)?;
        let name = format!(".maos-write-{}", hex::encode(random));
        rustix::fs::mkdirat(&parent, name.as_str(), Mode::RWXU).map_err(|_| CODE_FILE)?;
        let directory = rustix::fs::openat(&parent, name.as_str(), directory(), Mode::empty());
        let Ok(directory) = directory else {
            let _ = rustix::fs::unlinkat(&parent, name.as_str(), AtFlags::REMOVEDIR);
            return Err(CODE_FILE);
        };
        let staged = Staged {
            parent,
            name,
            directory,
        };
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let fd =
            rustix::fs::openat(&staged.directory, CONTENT, flags, mode).map_err(|_| CODE_FILE)?;
        let mut file = File::from(fd);
        file.write_all(content.as_bytes())
            .and_then(|()| rustix::fs::fchmod(&file, mode).map_err(Into::into))
            .and_then(|()| file.sync_all())
            .map_err(|_| CODE_FILE)?;
        Ok(staged)
    }

    /// Give the staged bytes the name `named`, creating it or replacing the file under it: a failure leaves the old
    /// file as it was, and a file reachable under another name is left alone under that name.
    ///
    /// `stands` is asked last, when nothing but the rename is left to do.
    ///
    /// # Errors
    /// The directory of `named` is no longer the one the bytes were staged beside, `stands` says no, or the rename fails.
    pub fn publish(
        &self,
        named: &Named,
        staged: Staged,
        stands: impl FnOnce() -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        let parent = self.parent(named)?;
        let (was, is) = (
            rustix::fs::fstat(&staged.parent).map_err(|_| CODE_FILE)?,
            rustix::fs::fstat(&parent).map_err(|_| CODE_FILE)?,
        );
        if (was.st_dev, was.st_ino) != (is.st_dev, is.st_ino) {
            return Err(CODE_PATH);
        }
        mode_for(&parent, &named.file)?;
        stands()?;
        rustix::fs::renameat(&staged.directory, CONTENT, &parent, named.file.as_str())
            .map_err(|_| CODE_FILE)
    }
}

/// The name of the staged bytes in their directory.
const CONTENT: &str = "content";

/// Bytes written and synced beside the file they are to become.
pub struct Staged {
    parent: OwnedFd,
    name: String,
    directory: OwnedFd,
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = rustix::fs::unlinkat(&self.directory, CONTENT, AtFlags::empty());
        let _ = rustix::fs::unlinkat(&self.parent, self.name.as_str(), AtFlags::REMOVEDIR);
    }
}

/// The mode a write of `file` in `parent` keeps or gets.
fn mode_for(parent: &OwnedFd, file: &str) -> Result<Mode, &'static str> {
    match rustix::fs::statat(parent, file, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(found) if FileType::from_raw_mode(found.st_mode) == FileType::RegularFile => {
            Ok(Mode::from_raw_mode(found.st_mode & 0o777))
        }
        Err(rustix::io::Errno::NOENT) => Ok(Mode::from_raw_mode(0o600)),
        _ => Err(CODE_FILE),
    }
}

fn anchored(root: &Path) -> Result<(), &'static str> {
    anchored_for(root, rustix::process::geteuid().as_raw())
}

/// Nobody but `user` and root can rename `root` or what leads to it. `root` and every directory above it belong to one
/// of them, and each of those above is written by nobody else or is sticky, where only the owner of an entry renames
/// it.
///
/// # Errors
/// [`CODE_SHARED`], or [`CODE_ROOT`] for a directory that cannot be looked at.
#[doc(hidden)]
pub fn anchored_for(root: &Path, user: u32) -> Result<(), &'static str> {
    let stat = |path: &Path| rustix::fs::stat(path).map_err(|_| CODE_ROOT);
    if !owned(&stat(root)?, user) {
        return Err(CODE_SHARED);
    }
    for above in root.ancestors().skip(1) {
        let found = stat(above)?;
        let sticky = found.st_mode & 0o1000 != 0;
        if !owned(&found, user) || (found.st_mode & 0o022 != 0 && !sticky) {
            return Err(CODE_SHARED);
        }
    }
    Ok(())
}

fn owned(found: &rustix::fs::Stat, user: u32) -> bool {
    found.st_uid == 0 || found.st_uid == user
}

/// Only this user and root may rename what `directory` holds. Who else is in a group is not known here, so a group that
/// may write is another user.
fn private(directory: &OwnedFd) -> Result<(), &'static str> {
    let found = rustix::fs::fstat(directory).map_err(|_| CODE_ROOT)?;
    if owned(&found, rustix::process::geteuid().as_raw()) && found.st_mode & 0o022 == 0 {
        Ok(())
    } else {
        Err(CODE_SHARED)
    }
}

/// Open `relative` for reading without leaving `root` or following a link, in one lookup of the kernel's.
#[cfg(target_os = "linux")]
fn beneath(root: &OwnedFd, relative: &Path) -> rustix::io::Result<OwnedFd> {
    use rustix::fs::ResolveFlags;
    rustix::fs::openat2(
        root,
        relative,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS,
    )
}

/// Foreign agents run on Linux only; elsewhere nothing is read.
#[cfg(not(target_os = "linux"))]
fn beneath(_: &OwnedFd, _: &Path) -> rustix::io::Result<OwnedFd> {
    Err(rustix::io::Errno::NOSYS)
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

/// File the prompt `label` of `scope`, shown as `display`. The text and the prompt appear together or not at all, and
/// the text is journaled nowhere.
///
/// # Errors
/// The store refused it: nothing waits for a human.
pub fn file_approval(
    approvals: &crate::approval_hold::ApprovalHold,
    spirit_pid: u32,
    ttl_secs: u32,
    scope: &Scope,
    label: &str,
    display: Option<&str>,
) -> Result<(), &'static str> {
    let request = ApprovalRequest {
        spirit_pid,
        scope,
        ttl_secs,
        posture_hash: [0; 32],
        intent_class: IntentClass::Standard,
        approval_class: label,
    };
    approvals
        .file(&request, display)
        .then_some(())
        .ok_or(super::operation_gate::CODE_LOG_UNAVAILABLE)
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
    if approvals.consume(&request) {
        return Some(true);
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
        // A yes that came between the two looks counts.
        _ => Some(approvals.consume(&request)),
    }
}
