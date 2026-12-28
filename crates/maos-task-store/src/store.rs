//! The store handle and its opener (AD-8).
//!
//! `TaskStore::open` takes the lifetime lock, refuses while a fence stands, creates or checks the files (mode 0600
//! in a directory no group or other can enter), opens one connection in WAL mode with `synchronous=FULL` read back,
//! creates or migrates the schema, writes the sidecar marker and unwraps the keyed-digest secret (a new store
//! creates it inside its first transaction). A store is only ever created with keys. The handle holds the one
//! connection behind a mutex: there is one writer.
//!
//! The lifetime lock is ownership of the files, held until the handle drops. It is not a task lock and not an audit
//! lock, and no other lock is ever awaited while a store transaction is open.

// maos-control: task_store_write

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use maos_persistence::advisory_lock::{AdvisoryLock, LockMode};
use rusqlite::{Connection, OpenFlags};

use crate::clock::Clock;
use crate::error::{db, io, StoreError};
use crate::fence::{self, Fence};
use crate::keys::IdemKey;
use crate::schema;
use crate::seal::SealKeys;
use crate::trace::TraceSink;

pub const DB_FILE: &str = "task-store.sqlite3";
const LOCK_FILE: &str = "task-store.lock";
pub(crate) const MARKER_FILE: &str = "task-store.marker";
const MARKER_HEADER: &str = "maos.task-store.marker.v1";
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

const GIB: u64 = 1 << 30;
const DAY_NS: i64 = 86_400_000_000_000;
/// Room above `max_store_bytes` that only terminal commits and imports may use: accept refuses at the cap, and a
/// task already accepted can still end and keep its answer.
const RESERVE_BYTES: u64 = 16 << 20;

/// Where the store lives and its bounds.
#[derive(Debug, Clone)]
pub struct StoreConfig {
    /// The store directory: created mode 0700; no group or other bit may be set on it.
    pub dir: PathBuf,
    /// Accept refuses at this size and nothing live is evicted (`[host.tasks].max_store_bytes`, default 1 GiB).
    pub max_store_bytes: u64,
    /// How long a key maps to its task after the terminal commit (`[host.tasks].replay_window_days`, default 7).
    pub replay_window_ns: i64,
    /// How long a task row and its sealed result are kept after the terminal commit
    /// (`[host.tasks].result_retention_days`, default 30).
    pub result_retention_ns: i64,
    /// Bytes above `max_store_bytes` that accept never uses (see `RESERVE_BYTES`).
    pub reserve_bytes: u64,
}

impl StoreConfig {
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            max_store_bytes: GIB,
            replay_window_ns: 7 * DAY_NS,
            result_retention_ns: 30 * DAY_NS,
            reserve_bytes: RESERVE_BYTES,
        }
    }
}

pub struct TaskStore {
    pub(crate) conn: Mutex<Connection>,
    pub(crate) fence: Fence,
    pub(crate) keys: Option<SealKeys>,
    pub(crate) idem: Option<IdemKey>,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) config: StoreConfig,
    pub(crate) trace: Option<Arc<dyn TraceSink>>,
    store_id: String,
    // Dropped last: the files stay owned until the connection is closed.
    _lock: AdvisoryLock,
}

impl TaskStore {
    /// Whether a store file exists in `dir`. The Host creates the master key only while this is false.
    #[must_use]
    pub fn exists(dir: &Path) -> bool {
        std::fs::symlink_metadata(dir.join(DB_FILE)).is_ok()
    }

    /// Open the store of `config.dir`, creating it when neither the file nor its sidecar marker exists.
    ///
    /// `keys` is the key port sealing uses. A store is only ever created with keys: a keyless open of a directory
    /// that holds no store is refused (`task_seal_unavailable`) and creates nothing, so no store exists that could
    /// never be given a key. With `None` an existing store opens and answers reads of unsealed columns, but every
    /// accept refuses. With keys, the custody must be the one the store was created under.
    ///
    /// # Errors
    /// [`StoreError::Fenced`] while a fence stands, when a failed directory sync or `synchronous` check raises one,
    /// or when the sidecar marker names a store that is not the file present; [`StoreError::Locked`] when another
    /// opener holds the store; [`StoreError::SealUnavailable`] for a new store without keys or a store sealed under
    /// another custody; [`StoreError::Unavailable`] for an unreadable store, a loose mode or a newer schema.
    pub fn open(
        config: StoreConfig,
        keys: Option<SealKeys>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, StoreError> {
        let dir = config.dir.clone();
        let existed = Self::exists(&dir);
        if !existed && keys.is_none() {
            return Err(StoreError::SealUnavailable(
                "no key port: a task store is only created with keys".to_owned(),
            ));
        }
        crate::fs::private_dir(&dir).map_err(|error| io("the store directory", &error))?;
        let lock = AdvisoryLock::try_acquire(&dir.join(LOCK_FILE), LockMode::Exclusive)
            .map_err(|error| io("the lifetime lock", &error))?
            .ok_or(StoreError::Locked)?;
        let fence = Fence::new(&dir);
        fence
            .ensure_file()
            .map_err(|error| io("the fence file", &error))?;
        fence.check()?;

        let db_path = dir.join(DB_FILE);
        let marker = read_marker(&dir)?;
        if existed {
            crate::fs::check_private_file(&db_path)
                .map_err(|error| io("the store file", &error))?;
        } else {
            if let Some(named) = &marker {
                return Err(fence::raise_at(
                    &dir,
                    &format!("the sidecar marker names store {named} but the store file is missing; an empty store is never created in its place"),
                    clock.as_ref(),
                ));
            }
            create_file(&db_path).map_err(|error| io("creating the store file", &error))?;
            crate::fs::sync_dir(&dir).map_err(|error| {
                fence::raise_at(
                    &dir,
                    &format!("directory sync after creating the store file failed: {error}"),
                    clock.as_ref(),
                )
            })?;
        }

        let mut conn = Connection::open_with_flags(
            &db_path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(db)?;
        prepare_connection(&conn)?;
        crate::durability::synchronous_is_full(&conn)
            .map_err(|error| fence::raise_at(&dir, &error.to_string(), clock.as_ref()))?;

        match schema::stored_version(&conn)? {
            None => {
                if let Some(named) = &marker {
                    return Err(fence::raise_at(
                        &dir,
                        &format!("the sidecar marker names store {named} but the store file holds no store; an empty store is never created in its place"),
                        clock.as_ref(),
                    ));
                }
                let Some(keys) = keys.as_ref() else {
                    return Err(StoreError::SealUnavailable(
                        "no key port: a task store is only created with keys".to_owned(),
                    ));
                };
                // The secret is wrapped (a key port call, possibly a network call) before the transaction opens.
                let (_, wrapped_idem) = keys.new_idem_secret()?;
                let store_id = ulid::Ulid::new().to_string();
                schema::create(
                    &mut conn,
                    &store_id,
                    clock.now_ns(),
                    keys.key_id(),
                    &wrapped_idem,
                )
                .map_err(|error| schema_failure(&dir, error, clock.as_ref()))?;
            }
            Some(_) => schema::migrate(&mut conn, schema::MIGRATIONS, schema::SCHEMA_VERSION)
                .map_err(|error| schema_failure(&dir, error, clock.as_ref()))?,
        }

        let (store_id, stored_custody, wrapped_idem): (String, String, Option<Vec<u8>>) = conn
            .query_row(
                "SELECT store_id, seal_key_id, wrapped_idem_key FROM meta WHERE singleton = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .map_err(db)?;
        match marker {
            Some(named) if named != store_id => {
                return Err(fence::raise_at(
                    &dir,
                    &format!("the sidecar marker names store {named} but the store file is store {store_id}"),
                    clock.as_ref(),
                ));
            }
            Some(_) => {}
            None => write_marker(&dir, &store_id).map_err(|error| {
                fence::raise_at(
                    &dir,
                    &format!("writing the sidecar marker failed: {error}"),
                    clock.as_ref(),
                )
            })?,
        }

        let idem = match keys.as_ref() {
            None => None,
            Some(keys) => {
                if stored_custody != keys.key_id() {
                    return Err(StoreError::SealUnavailable(format!(
                        "the store was sealed under custody {stored_custody:?} and is opened with custody {:?}; open it with the custody that sealed it",
                        keys.key_id()
                    )));
                }
                let wrapped = wrapped_idem.ok_or_else(|| {
                    StoreError::Unavailable("the store holds no keyed-digest secret".to_owned())
                })?;
                let secret = keys.unwrap_idem_secret(&wrapped)?;
                Some(IdemKey::from_secret(secret.as_slice()))
            }
        };
        cap_pages(&conn, config.max_store_bytes, config.reserve_bytes)?;

        let store = Self {
            conn: Mutex::new(conn),
            fence,
            keys,
            idem,
            clock,
            config,
            trace: None,
            store_id,
            _lock: lock,
        };
        // Only an opener that can accept tasks publishes a window. A fenced store takes no write, and then an
        // offline erasure falls back to the default window.
        if store.keys.is_some() {
            let _ = store.record_replay_window();
        }
        Ok(store)
    }

    /// Record the ordering events of this handle (`maos.task-trace.v1`) to `sink`.
    #[must_use]
    pub fn with_trace(mut self, sink: Arc<dyn TraceSink>) -> Self {
        self.trace = Some(sink);
        self
    }

    /// Emit a trace event that belongs to the intake path and has no store transaction of its own (the door's
    /// `client_request`). A no-op without a sink.
    pub fn trace_event(&self, event: &'static str, task: Option<&str>) {
        if let Some(sink) = &self.trace {
            sink.event(event, task, None);
        }
    }

    /// [`Self::trace_event`] unless the sink already holds the event for `task` (in this run or an earlier life of the
    /// Host that wrote the same file). A boot that finds a row a kill cut off from its event uses it to record the
    /// event once.
    pub fn trace_event_once(&self, event: &'static str, task: &str, attempt: Option<&str>) {
        if let Some(sink) = &self.trace {
            if !sink.seen(event, Some(task)) {
                sink.event(event, Some(task), attempt);
            }
        }
    }

    /// Whether the trace already holds `event` for `task`. `false` with no sink.
    #[must_use]
    pub fn trace_seen(&self, event: &str, task: &str) -> bool {
        self.trace
            .as_ref()
            .is_some_and(|sink| sink.seen(event, Some(task)))
    }

    /// The identifier of this store, also written to the sidecar marker (and, from story 43.4, to the log).
    #[must_use]
    pub fn store_id(&self) -> &str {
        &self.store_id
    }

    /// The store directory.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.config.dir
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Connection> {
        // A panic while the mutex was held rolled its transaction back when the guard dropped; the connection is usable.
        self.conn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Settings every connection to the store needs.
pub(crate) fn prepare_connection(conn: &Connection) -> Result<(), StoreError> {
    conn.busy_timeout(BUSY_TIMEOUT).map_err(db)?;
    let journal: String = conn
        .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
        .map_err(db)?;
    if !journal.eq_ignore_ascii_case("wal") {
        return Err(StoreError::Unavailable(format!(
            "the file system gave journal mode {journal}, not wal"
        )));
    }
    conn.execute_batch(
        "PRAGMA synchronous = FULL; PRAGMA secure_delete = ON; PRAGMA foreign_keys = ON; PRAGMA trusted_schema = OFF;",
    )
    .map_err(db)
}

fn schema_failure(dir: &Path, error: schema::SchemaError, clock: &dyn Clock) -> StoreError {
    match error {
        schema::SchemaError::Before(error) => error,
        schema::SchemaError::Commit(reason) => {
            fence::raise_at(dir, &format!("the schema commit failed: {reason}"), clock)
        }
    }
}

/// The store file is created by us, mode 0600, so SQLite (which would create it 0644 under the usual umask)
/// opens an existing file and gives the WAL and shared-memory files the same mode.
fn create_file(path: &Path) -> std::io::Result<()> {
    let file = crate::fs::private_options()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.sync_all()
}

pub(crate) fn read_marker(dir: &Path) -> Result<Option<String>, StoreError> {
    let text = match std::fs::read_to_string(dir.join(MARKER_FILE)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io("the sidecar marker", &error)),
    };
    let named = text.lines().find_map(|line| line.strip_prefix("store_id="));
    match (text.lines().next(), named) {
        (Some(MARKER_HEADER), Some(id)) if !id.is_empty() => Ok(Some(id.to_owned())),
        _ => Err(StoreError::Unavailable(
            "the sidecar marker is not readable".to_owned(),
        )),
    }
}

/// Write the marker through a temporary file and a rename, so a kill never leaves it empty or half written.
fn write_marker(dir: &Path, store_id: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let tmp = dir.join(format!("{MARKER_FILE}.tmp"));
    let mut file = crate::fs::private_options()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tmp)?;
    file.write_all(format!("{MARKER_HEADER}\nstore_id={store_id}\n").as_bytes())?;
    file.sync_all()?;
    std::fs::rename(&tmp, dir.join(MARKER_FILE))?;
    crate::fs::sync_dir(dir)
}

/// Let SQLite itself refuse growth past the cap plus the terminal reserve, so a write that races the size check
/// still cannot exceed it. Accept refuses at the cap itself (see `accept.rs`); only terminal commits and imports
/// may use the reserve.
fn cap_pages(
    conn: &Connection,
    max_store_bytes: u64,
    reserve_bytes: u64,
) -> Result<(), StoreError> {
    let page_size: u64 = conn
        .query_row("PRAGMA page_size", [], |row| row.get::<_, i64>(0))
        .map_err(db)?
        .try_into()
        .map_err(|_| StoreError::Unavailable("negative page size".to_owned()))?;
    let pages = (max_store_bytes.saturating_add(reserve_bytes) / page_size.max(1)).max(1);
    conn.execute_batch(&format!("PRAGMA max_page_count = {pages};"))
        .map_err(db)
}
