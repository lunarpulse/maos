//! The one place a log or segment database connection is opened (E36 C-10, AD-35).
//!
//! Every connection to the live Transparency Log or to a sealed segment is meant to come from
//! [`open_log_connection`], so that three things hold without each call site remembering them:
//!
//! - `secure_delete` is on, so a scrubbed or deleted value is zeroed on its page and not left behind
//!   (the erasure claim of story 36.2-B depends on it);
//! - a `busy_timeout` is set, so a second writer blocks and then succeeds instead of failing at once;
//! - a connection that can write registers `maos_tlog_writer()`, the function the writer-interlock
//!   triggers call (`BEFORE UPDATE/DELETE ... WHERE maos_tlog_writer() IS NOT 1`). A connection opened
//!   any other way lacks the function, so a guarded statement on it fails instead of changing a row
//!   the evidence tree already covers. The triggers themselves are installed by story 36.2-D; until
//!   then the function is registered and nothing calls it.
//!
//! The live file additionally gets `journal_mode=WAL`. Sealed segments keep the journal mode they
//! were sealed with.
//!
//! Every production site that opens a log or segment file calls it; `cargo xtask check-log-openers`
//! fails a site that does not. A role never creates a file except [`LogRole::Live`] and
//! [`LogRole::Staged`], and no role follows a symlink in any component of the path
//! (`SQLITE_OPEN_NOFOLLOW` refuses a link anywhere in it).
//!
//! The opener lives in `maos-tlog` and not in the adapter crate because the read side (`maos-audit`,
//! the escape detector, the loom-lite reader) must reach it without depending on the adapter;
//! `maos_iac::adapter::transparency_log::open_log_connection` re-exports it. An attached database
//! takes the `secure_delete` setting of the connection it is attached to (SQLite copies the main
//! database's setting at `ATTACH`), so a file attached to an opener connection is covered too.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, OpenFlags};

/// The SQL function the writer-interlock triggers call. Registered on every connection that may write.
pub const TLOG_WRITER_FUNCTION: &str = "maos_tlog_writer";

/// How long a second writer waits for the lock, in milliseconds. This is the figure the Transparency
/// Log has always used (the documented multi-writer ceiling).
pub const DEFAULT_BUSY_TIMEOUT_MS: u64 = 5000;

/// What the caller will do with the connection. The role fixes the open flags and whether the
/// connection can write; it is not a permission check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogRole {
    /// The live log: read-write, created when missing, `journal_mode=WAL`.
    Live,
    /// A sealed segment that must change in place (a sealed scrub): read-write, never created.
    Segment,
    /// A file this process creates and fills (a staged copy, a reseal intermediate, a segment being
    /// sealed), or the live log opened under a binding check that must find the file unchanged when it
    /// refuses: read-write, created when missing, journal mode untouched (the caller sets it once
    /// the check has passed).
    Staged,
    /// The live log or a segment for query only: read-only, never created, no schema or journal work.
    ReadOnly,
    /// As [`LogRole::ReadOnly`], opened `immutable=1`: SQLite never touches a `-wal` or `-shm`
    /// sidecar. Only valid while nothing writes the file (a checkpointed snapshot).
    ReadOnlyImmutable,
}

impl LogRole {
    fn flags(self) -> OpenFlags {
        let base = OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        match self {
            Self::Live | Self::Staged => base | OpenFlags::default(),
            Self::Segment => base | OpenFlags::SQLITE_OPEN_READ_WRITE,
            Self::ReadOnly => base | OpenFlags::SQLITE_OPEN_READ_ONLY,
            Self::ReadOnlyImmutable => {
                base | OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI
            }
        }
    }

    fn can_write(self) -> bool {
        !matches!(self, Self::ReadOnly | Self::ReadOnlyImmutable)
    }
}

/// A path an operator or a configuration names, with every symlink in it resolved, for the sites
/// that open a file somebody else chose. The opener itself refuses a link anywhere in a path
/// (`SQLITE_OPEN_NOFOLLOW`), so a database under a symlinked directory would otherwise fail to
/// open where the old plain open followed the link. A file that does not exist yet is resolved by
/// its directory.
pub fn canonical_log_path(path: &Path) -> std::io::Result<std::path::PathBuf> {
    match path.canonicalize() {
        Ok(resolved) => Ok(resolved),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            match (path.parent(), path.file_name()) {
                (Some(parent), Some(name)) if !parent.as_os_str().is_empty() => {
                    Ok(parent.canonicalize()?.join(name))
                }
                (_, Some(_)) => Ok(path.to_path_buf()),
                _ => Err(error),
            }
        }
        Err(error) => Err(error),
    }
}

/// Opens a log or segment database with the settings in the module documentation and the default
/// busy timeout.
pub fn open_log_connection(path: &Path, role: LogRole) -> Result<Connection, rusqlite::Error> {
    open_log_connection_with_busy_timeout(path, role, DEFAULT_BUSY_TIMEOUT_MS)
}

/// [`open_log_connection`] with an explicit busy timeout in milliseconds, for the contention tests
/// that prove a second writer blocks and then succeeds (and fails at once with zero).
pub fn open_log_connection_with_busy_timeout(
    path: &Path,
    role: LogRole,
    busy_timeout_ms: u64,
) -> Result<Connection, rusqlite::Error> {
    // One `open_with_flags` call: the gate counts the opener's own sites, and only one may exist.
    let target = if role == LogRole::ReadOnlyImmutable {
        Cow::Owned(PathBuf::from(immutable_uri(path)?))
    } else {
        Cow::Borrowed(path)
    };
    let conn = Connection::open_with_flags(target, role.flags())?;
    conn.busy_timeout(Duration::from_millis(busy_timeout_ms))?;
    conn.execute_batch("PRAGMA secure_delete = ON;")?;
    if role.can_write() {
        conn.create_scalar_function(
            TLOG_WRITER_FUNCTION,
            0,
            FunctionFlags::SQLITE_UTF8
                | FunctionFlags::SQLITE_DETERMINISTIC
                | FunctionFlags::SQLITE_INNOCUOUS,
            |_| Ok(1_i64),
        )?;
    }
    if role == LogRole::Live {
        conn.execute_batch("PRAGMA journal_mode = WAL;")?;
    }
    Ok(conn)
}

/// The `file:` URI that opens `path` with `immutable=1`; every byte outside the unreserved set and
/// `/` is percent-encoded so a path with `?`, `#` or `%` still names the same file.
fn immutable_uri(path: &Path) -> Result<String, rusqlite::Error> {
    let text = path
        .to_str()
        .ok_or_else(|| rusqlite::Error::InvalidPath(path.to_path_buf()))?;
    let mut uri = String::from("file:");
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                uri.push(byte as char)
            }
            other => uri.push_str(&format!("%{other:02X}")),
        }
    }
    uri.push_str("?immutable=1");
    Ok(uri)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_through_a_symlinked_directory_opens_once_it_is_canonical() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        let file = existing_file(&real);
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let through = link.join(file.file_name().unwrap());
        assert!(
            open_log_connection(&through, LogRole::ReadOnly).is_err(),
            "the opener refuses a link in the path"
        );
        let resolved = canonical_log_path(&through).unwrap();
        open_log_connection(&resolved, LogRole::ReadOnly).unwrap();
        // A file that is not there yet is resolved by its directory.
        let new = canonical_log_path(&link.join("new.db")).unwrap();
        assert_eq!(new, real.canonicalize().unwrap().join("new.db"));
    }

    fn pragma_i64(conn: &Connection, name: &str) -> i64 {
        conn.query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))
            .unwrap()
    }

    fn journal_mode(conn: &Connection) -> String {
        conn.query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .unwrap()
    }

    /// A database file that already exists, for the roles that never create one.
    fn existing_file(dir: &Path) -> std::path::PathBuf {
        let path = dir.join("existing.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE t(x BLOB); INSERT INTO t VALUES (x'00');")
            .unwrap();
        path
    }

    #[test]
    fn every_role_turns_secure_delete_on_and_sets_the_busy_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let existing = existing_file(dir.path());
        for (role, path) in [
            (LogRole::Live, dir.path().join("live.db")),
            (LogRole::Staged, dir.path().join("staged.db")),
            (LogRole::Segment, existing.clone()),
            (LogRole::ReadOnly, existing.clone()),
            (LogRole::ReadOnlyImmutable, existing.clone()),
        ] {
            let conn = open_log_connection(&path, role).unwrap();
            assert_eq!(pragma_i64(&conn, "secure_delete"), 1, "{role:?}");
            assert_eq!(
                pragma_i64(&conn, "busy_timeout"),
                DEFAULT_BUSY_TIMEOUT_MS as i64,
                "{role:?}"
            );
        }
        let zero = open_log_connection_with_busy_timeout(&existing, LogRole::ReadOnly, 0).unwrap();
        assert_eq!(pragma_i64(&zero, "busy_timeout"), 0);
    }

    #[test]
    fn only_the_live_role_switches_to_wal() {
        let dir = tempfile::tempdir().unwrap();
        let live = open_log_connection(&dir.path().join("live.db"), LogRole::Live).unwrap();
        assert_eq!(journal_mode(&live), "wal");
        let staged = open_log_connection(&dir.path().join("staged.db"), LogRole::Staged).unwrap();
        assert_eq!(journal_mode(&staged), "delete");
        let existing = existing_file(dir.path());
        let segment = open_log_connection(&existing, LogRole::Segment).unwrap();
        assert_eq!(journal_mode(&segment), "delete");
    }

    #[test]
    fn a_writing_role_carries_the_interlock_function_and_a_reader_does_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let existing = existing_file(dir.path());
        for role in [LogRole::Live, LogRole::Staged] {
            let conn = open_log_connection(&dir.path().join(format!("{role:?}.db")), role).unwrap();
            let one: i64 = conn
                .query_row("SELECT maos_tlog_writer()", [], |row| row.get(0))
                .unwrap();
            assert_eq!(one, 1, "{role:?}");
        }
        let segment = open_log_connection(&existing, LogRole::Segment).unwrap();
        assert_eq!(
            segment
                .query_row("SELECT maos_tlog_writer() IS 1", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
        let reader = open_log_connection(&existing, LogRole::ReadOnly).unwrap();
        assert!(reader
            .execute_batch("INSERT INTO t VALUES (x'01')")
            .is_err());
    }

    #[test]
    fn a_connection_without_the_function_fails_a_guarded_statement() {
        // The shape of the writer-interlock trigger story 36.2-D installs: an old binary's plain
        // connection has no `maos_tlog_writer()` and its UPDATE fails; the opener's connection passes.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("guarded.db");
        let conn = open_log_connection(&path, LogRole::Live).unwrap();
        conn.execute_batch(
            "CREATE TABLE t(x INTEGER); INSERT INTO t VALUES (1);
             CREATE TRIGGER guard BEFORE UPDATE ON t
             BEGIN SELECT RAISE(ABORT,'writer not tlog-aware') WHERE maos_tlog_writer() IS NOT 1; END;",
        )
        .unwrap();
        conn.execute_batch("UPDATE t SET x = 2").unwrap();
        let plain = Connection::open(&path).unwrap();
        assert!(plain.execute_batch("UPDATE t SET x = 3").is_err());
    }

    #[test]
    fn roles_that_must_not_create_refuse_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        for role in [
            LogRole::Segment,
            LogRole::ReadOnly,
            LogRole::ReadOnlyImmutable,
        ] {
            let missing = dir.path().join(format!("{role:?}.db"));
            assert!(open_log_connection(&missing, role).is_err(), "{role:?}");
            assert!(!missing.exists(), "{role:?} created a file");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_path_is_refused_for_every_role() {
        let dir = tempfile::tempdir().unwrap();
        let target = existing_file(dir.path());
        let link = dir.path().join("link.db");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        for role in [
            LogRole::Live,
            LogRole::Segment,
            LogRole::Staged,
            LogRole::ReadOnly,
            LogRole::ReadOnlyImmutable,
        ] {
            assert!(open_log_connection(&link, role).is_err(), "{role:?}");
        }
    }

    #[test]
    fn a_deleted_value_does_not_survive_in_the_file_of_any_writing_role() {
        // The reason for the pragma: without it the bytes of a deleted row stay on the page.
        let dir = tempfile::tempdir().unwrap();
        let existing = existing_file(dir.path());
        for (role, path) in [
            (LogRole::Live, dir.path().join("live.db")),
            (LogRole::Staged, dir.path().join("staged.db")),
            (LogRole::Segment, existing),
        ] {
            let conn = open_log_connection(&path, role).unwrap();
            assert!(
                crate::testkit::delete_leaves_no_remnant(&conn, "main", &path),
                "{role:?} left a deleted value in its file"
            );
        }
    }

    #[test]
    fn a_file_attached_to_an_opener_connection_erases_too() {
        // The global legal-hold file is attached to a shard's log connection and a sealed segment is
        // attached to the live one: neither is opened by the opener, so the setting must carry over.
        let dir = tempfile::tempdir().unwrap();
        let attached = dir.path().join("attached.db");
        Connection::open(&attached)
            .unwrap()
            .execute_batch("PRAGMA journal_mode = DELETE; CREATE TABLE keep(x);")
            .unwrap();
        let conn = open_log_connection(&dir.path().join("live.db"), LogRole::Live).unwrap();
        conn.execute("ATTACH DATABASE ?1 AS other", [attached.to_str().unwrap()])
            .unwrap();
        assert!(crate::testkit::delete_leaves_no_remnant(
            &conn, "other", &attached
        ));
    }

    #[test]
    fn the_immutable_role_reads_a_path_that_needs_escaping() {
        let dir = tempfile::tempdir().unwrap();
        let odd = dir.path().join("a b#c?d%e.db");
        Connection::open(&odd)
            .unwrap()
            .execute_batch("CREATE TABLE t(x); INSERT INTO t VALUES (7);")
            .unwrap();
        let conn = open_log_connection(&odd, LogRole::ReadOnlyImmutable).unwrap();
        let seven: i64 = conn.query_row("SELECT x FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(seven, 7);
        assert!(!odd.with_extension("db-wal").exists());
    }
}
