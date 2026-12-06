//! Story 23-4 — the pure naming and ownership rules of the durable SIEM cursor.
//!
//! They live in the always-built audit crate so a build without the network sink (which never
//! writes a cursor) still purges exactly what a network build generates: purge and the
//! cursor store share this one source of truth.
//!
//! ## Namespace
//!
//! The cursor belongs to ONE audit database. The canonical database ([`CANONICAL_DB_NAME`])
//! keeps the acknowledged name [`CURSOR_FILE`]. Every other database owns
//! `siem-cursor.json.<sha256>`, where `<sha256>` is 64 lowercase hex digits of
//! SHA-256 over the domain tag [`CURSOR_NAME_DOMAIN`] followed by the exact file-name bytes of
//! the database (never its directory, so the name does not depend on the absolute path). The
//! generated name therefore has a constant length however long the database name is, and so do
//! its temporary and recovery names.
//!
//! The generated family of a cursor `<c>` is exactly `<c>`, `<c>.tmp` (legacy),
//! `<c>.tmp-<pid>-<ns>-<seq>` and `<c>.corrupt-<ns>` (all numeric parts decimal digits). A
//! database whose own file name contains `siem-cursor.json` is refused ([`cursor_path_for`]
//! returns `None`): its name could alias a cursor family, so such a store neither reads, moves
//! nor writes anything.
//!
//! Bounded history replay: a cursor written by an earlier build beside a NON-canonical
//! database (`<name>.siem-cursor.json`, or the shared fixed name) is not adopted — its owner is
//! ambiguous when several databases share a directory. That export restarts from the oldest
//! retained row (at-least-once, never a skip) and the old file is left untouched.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// File name of the canonical database's cursor, beside the audit database.
pub const CURSOR_FILE: &str = "siem-cursor.json";
/// File name of the canonical Transparency Log, whose cursor keeps [`CURSOR_FILE`].
pub const CANONICAL_DB_NAME: &str = "transparency.sqlite";
/// Domain separation of the digest that names a non-canonical database's cursor.
pub const CURSOR_NAME_DOMAIN: &[u8] = b"maos.siem-cursor-name.v1\0";

/// The cursor path of `audit_db`: [`CURSOR_FILE`] for the canonical database, otherwise
/// `siem-cursor.json.<sha256 of the file name>`, both beside the database. `None` when the
/// database has no file name or its name contains `siem-cursor.json` (it could alias a cursor
/// family).
#[must_use]
pub fn cursor_path_for(audit_db: &Path) -> Option<PathBuf> {
    let name = audit_db.file_name()?;
    if contains(name.as_encoded_bytes(), CURSOR_FILE.as_bytes()) {
        return None;
    }
    if name == OsStr::new(CANONICAL_DB_NAME) {
        return Some(audit_db.with_file_name(CURSOR_FILE));
    }
    let mut scoped = OsString::from(CURSOR_FILE);
    scoped.push(".");
    scoped.push(name_digest(name));
    Some(audit_db.with_file_name(scoped))
}

/// 64 lowercase hex digits of SHA-256 over [`CURSOR_NAME_DOMAIN`] and the exact file-name
/// bytes: the one ownership namespace shared by the cursor family and legacy file-sink
/// snapshots.
fn name_digest(name: &OsStr) -> String {
    let mut hash = Sha256::new();
    hash.update(CURSOR_NAME_DOMAIN);
    hash.update(name.as_encoded_bytes());
    hex::encode(hash.finalize())
}

/// Infix every generated legacy file-sink snapshot name carries (incident diagnostics).
const SNAPSHOT_MARKER: &str = ".siem-snapshot-";

/// The name prefix `<sha256 of the database file name>.siem-snapshot-` owned by `audit_db`.
fn snapshot_prefix(audit_db: &Path) -> Option<OsString> {
    let name = audit_db.file_name()?;
    let mut prefix = OsString::from(name_digest(name));
    prefix.push(SNAPSHOT_MARKER);
    Some(prefix)
}

/// The legacy file-sink snapshot path of `audit_db`:
/// `<sha256 of the file name>.siem-snapshot-<pid>-<sequence>.sqlite` beside the database.
/// `None` when the database has no file name.
#[must_use]
pub fn snapshot_path_for(audit_db: &Path, pid: u32, sequence: u64) -> Option<PathBuf> {
    let mut scoped = snapshot_prefix(audit_db)?;
    scoped.push(format!("{pid}-{sequence}.sqlite"));
    Some(audit_db.with_file_name(scoped))
}

/// Whether `candidate` is exactly a snapshot a file sink generated for this database: either the
/// current `<sha256 of the file name>.siem-snapshot-<pid>-<seq>.sqlite` or the released v1.0.0
/// shape `<file stem>.siem-snapshot-<pid>-<seq>.sqlite`. In both, pid and sequence are
/// non-empty decimal digit runs and nothing else may follow; the database file itself is never
/// a snapshot. The stem shape cannot tell databases that share a stem (`a.db`, `a.sqlite3`)
/// apart, as in v1.0.0, where purge listed it the same way.
#[must_use]
pub fn is_generated_snapshot_name(audit_db: &Path, candidate: &OsStr) -> bool {
    let Some(name) = audit_db.file_name() else {
        return false;
    };
    if candidate == name {
        return false;
    }
    let owned = |prefix: &OsStr| {
        candidate
            .as_encoded_bytes()
            .strip_prefix(prefix.as_encoded_bytes())
            .and_then(|rest| rest.strip_suffix(b".sqlite"))
            .is_some_and(|ids| digit_groups(ids, 2))
    };
    if snapshot_prefix(audit_db).is_some_and(|prefix| owned(&prefix)) {
        return true;
    }
    audit_db.file_stem().is_some_and(|stem| {
        let mut prefix = OsString::from(stem);
        prefix.push(SNAPSHOT_MARKER);
        owned(&prefix)
    })
}

/// Whether `candidate` (a file name in the database's directory) is a file this database's
/// cursor store generates: the cursor itself, its legacy `.tmp`, a `.tmp-<digits>-<digits>-<digits>`
/// temporary or a `.corrupt-<digits>` moved-aside copy. The one source of truth for purge.
#[must_use]
pub fn is_generated_name(audit_db: &Path, candidate: &OsStr) -> bool {
    let Some(cursor) = cursor_path_for(audit_db) else {
        return false;
    };
    let Some(cursor) = cursor.file_name() else {
        return false;
    };
    let Some(rest) = candidate
        .as_encoded_bytes()
        .strip_prefix(cursor.as_encoded_bytes())
    else {
        return false;
    };
    if rest.is_empty() || rest == b".tmp" {
        return true;
    }
    if let Some(tail) = rest.strip_prefix(b".corrupt-") {
        return digit_groups(tail, 1);
    }
    if let Some(tail) = rest.strip_prefix(b".tmp-") {
        return digit_groups(tail, 3);
    }
    false
}

/// `tail` is exactly `groups` non-empty runs of ASCII digits separated by `-`.
fn digit_groups(tail: &[u8], groups: usize) -> bool {
    let mut seen = 0;
    for part in tail.split(|byte| *byte == b'-') {
        if part.is_empty() || !part.iter().all(u8::is_ascii_digit) {
            return false;
        }
        seen += 1;
    }
    seen == groups
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}
