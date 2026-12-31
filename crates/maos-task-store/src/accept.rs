//! The accept transaction.
//!
//! One `BEGIN IMMEDIATE` transaction looks the scoped key up, compares the request fingerprint, counts the quotas
//! and the size, seals the request text, and writes the task row, its wrapped data key, the key mapping, the
//! fingerprint, the operation id and the ledger row together. Commit and the durability check come before the
//! function returns, so before any acknowledgement. The key lookup and the fingerprint comparison are inside the
//! transaction, never before it: two concurrent identical requests serialise on the write lock and the second sees
//! the first's committed row.
//!
//! A failure before `COMMIT` leaves nothing behind (the transaction rolls back) and does not fence: the state is known.
//! A `COMMIT` that fails because the disk (or the page cap) is full is the same: `task_store_full`, rolled back, no
//! fence. Any other failed `COMMIT`, an injected sync fault, or a `synchronous` check that does not read FULL fences: the
//! row may or may not be on the disk, and nothing is accepted until an operator clears the fence and the store is
//! opened again, which then reads what committed.

// maos-control: task_store_write

use rusqlite::{params, Connection, OptionalExtension as _, Transaction, TransactionBehavior};

use crate::clock::Clock;
use crate::error::{db, StoreError};
use crate::fence::Fence;
use crate::keys::{same, IdemKey};
use crate::model::{AcceptRequest, Acceptance, Limits, ScopedKey, StoredState};
use crate::seal::{Kind, SealKeys, SEAL_VERSION};
use crate::store::StoreConfig;

/// The `origin` the Host gives a task an A2A peer submitted; the `a2a_*` limits count rows with it.

pub(crate) struct Context<'a> {
    pub fence: &'a Fence,
    pub keys: Option<&'a SealKeys>,
    pub idem: Option<&'a IdemKey>,
    pub clock: &'a dyn Clock,
    pub config: &'a StoreConfig,
}

struct Mapping {
    rowid: i64,
    task_id: String,
}

struct Original {
    state: StoredState,
    operation_id: String,
    fingerprint: Option<Vec<u8>>,
    accepted_ns: i64,
    replay_until_ns: Option<i64>,
}

/// Key material minted before the transaction: the key port is called here, never inside a write transaction.
pub(crate) struct Prepared {
    task_id: String,
    wrapped_data_key: Vec<u8>,
    sealed_request: Vec<u8>,
}

pub(crate) enum Attempt {
    Done(Acceptance),
    /// The transaction needs a new task and was given no material (the mapping it expected to replay was gone or
    /// had expired): it rolled back, and the caller mints the material and tries again.
    NeedsMaterial,
}

pub(crate) fn prepare(
    cx: &Context<'_>,
    request: &AcceptRequest<'_>,
) -> Result<Prepared, StoreError> {
    let keys = cx
        .keys
        .ok_or_else(|| StoreError::SealUnavailable("no key port".to_owned()))?;
    let (task_key, wrapped_data_key) = keys.new_task_key()?;
    let task_id = ulid::Ulid::new().to_string();
    let sealed_request = task_key.seal(&task_id, Kind::Request, request.text.as_bytes())?;
    Ok(Prepared {
        task_id,
        wrapped_data_key,
        sealed_request,
    })
}

/// What does not depend on the database: the request fingerprint and the scoped key digest.
pub(crate) struct Plan {
    fingerprint: Vec<u8>,
    digest: Option<Vec<u8>>,
}

pub(crate) fn plan(cx: &Context<'_>, request: &AcceptRequest<'_>) -> Result<Plan, StoreError> {
    let idem = cx.idem.ok_or_else(|| {
        StoreError::SealUnavailable("no key port: the store holds no digest secret".to_owned())
    })?;
    Ok(Plan {
        fingerprint: idem.fingerprint(
            request.origin,
            request.actor,
            request.spirit_id,
            request.text,
        ),
        digest: request
            .key
            .map(|key| idem.scoped_digest(key.scope, key.principal, request.spirit_id, key.key)),
    })
}

/// Whether the request's key is already mapped: almost always a replay, which needs no new key. The transaction
/// decides; if it turns out to need material after all it asks for it ([`Attempt::NeedsMaterial`]).
pub(crate) fn is_mapped(
    conn: &Connection,
    request: &AcceptRequest<'_>,
    plan: &Plan,
) -> Result<bool, StoreError> {
    match (request.key, plan.digest.as_deref()) {
        (Some(key), Some(digest)) => Ok(find_mapping(conn, &key, digest)?.is_some()),
        _ => Ok(false),
    }
}

/// Accept on one connection with no store mutex around it: the orchestration `TaskStore::accept` does, for tests
/// that race several connections on one file.
#[cfg(test)]
pub(crate) fn run(
    conn: &mut Connection,
    cx: &Context<'_>,
    request: &AcceptRequest<'_>,
) -> Result<Acceptance, StoreError> {
    let plan = plan(cx, request)?;
    let mut prepared = if is_mapped(conn, request, &plan)? {
        None
    } else {
        Some(prepare(cx, request)?)
    };
    loop {
        match attempt(conn, cx, request, &plan, prepared.take())? {
            Attempt::Done(acceptance) => return Ok(acceptance),
            Attempt::NeedsMaterial => prepared = Some(prepare(cx, request)?),
        }
    }
}

pub(crate) fn attempt(
    conn: &mut Connection,
    cx: &Context<'_>,
    request: &AcceptRequest<'_>,
    plan: &Plan,
    prepared: Option<Prepared>,
) -> Result<Attempt, StoreError> {
    let (fingerprint, digest) = (plan.fingerprint.as_slice(), plan.digest.as_deref());
    let now = cx.clock.now_ns();
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(db)?;

    if let (Some(key), Some(digest)) = (request.key, digest) {
        match known(&tx, &key, digest, fingerprint, now)? {
            // The transaction drops here and rolls back: a replay writes nothing.
            Known::Replay(acceptance) => return Ok(Attempt::Done(acceptance)),
            // The window closed: the key is a new request. The old task stays until result retention removes it.
            Known::Expired(rowid) => {
                tx.execute("DELETE FROM idem WHERE rowid = ?1", [rowid])
                    .map_err(db)?;
            }
            Known::Unmapped => {}
        }
        let tombstone: Option<i64> = tx
            .query_row(
                "SELECT MAX(expires_ns) FROM tombstone WHERE scope = ?1 AND key_digest IN (?2, ?3)",
                params![key.scope.as_str(), digest, key.legacy_digest],
                |row| row.get(0),
            )
            .map_err(db)?;
        match tombstone {
            Some(until_ns) if until_ns > now => return Err(StoreError::KeyErased { until_ns }),
            Some(_) => {
                tx.execute(
                    "DELETE FROM tombstone WHERE scope = ?1 AND key_digest IN (?2, ?3)",
                    params![key.scope.as_str(), digest, key.legacy_digest],
                )
                .map_err(db)?;
            }
            None => {}
        }
    }

    if stored_bytes(&tx)? >= cx.config.max_store_bytes {
        return Err(StoreError::Full);
    }
    check_quotas(&tx, request)?;

    let Some(Prepared {
        task_id,
        wrapped_data_key,
        sealed_request,
    }) = prepared
    else {
        return Ok(Attempt::NeedsMaterial);
    };
    let keys = cx
        .keys
        .ok_or_else(|| StoreError::SealUnavailable("no key port".to_owned()))?;
    let commit_seq: i64 = tx
        .query_row(
            "SELECT COALESCE(MAX(commit_seq), 0) + 1 FROM ledger",
            [],
            |row| row.get(0),
        )
        .map_err(db)?;

    tx.execute(
        "INSERT INTO task (task_id, spirit_id, origin, actor, state, accepted_ns, operation_id, request_fingerprint,
                           requires_assertion, class_id, sealed_request, seal_version, seal_key_id, commit_seq)
         VALUES (?1, ?2, ?3, ?4, 'accepted', ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            task_id,
            request.spirit_id,
            request.origin,
            request.actor,
            now,
            request.operation_id,
            fingerprint,
            request.requires_assertion,
            request.class_id,
            sealed_request,
            SEAL_VERSION,
            keys.key_id(),
            commit_seq,
        ],
    )
    .map_err(db)?;
    tx.execute(
        "INSERT INTO task_key (task_id, wrapped_data_key) VALUES (?1, ?2)",
        params![task_id, wrapped_data_key],
    )
    .map_err(db)?;
    if let (Some(key), Some(digest)) = (request.key, digest) {
        // `legacy_digest` is bound only by an import: a new request's unkeyed SHA-256 is never stored.
        tx.execute(
            "INSERT INTO idem (scope, key_digest, legacy_digest, task_id, created_ns) VALUES (?1, ?2, NULL, ?3, ?4)",
            params![key.scope.as_str(), digest, task_id, now],
        )
        .map_err(db)?;
    }
    tx.execute(
        "INSERT INTO ledger (task_id, commit_seq) VALUES (?1, ?2)",
        params![task_id, commit_seq],
    )
    .map_err(db)?;

    #[cfg(any(feature = "crash-points", test))]
    crate::crash::kill_point(crate::crash::ACCEPT_BEFORE_COMMIT);

    if let Err(error) = tx.commit() {
        return Err(commit_failure(
            cx.fence,
            cx.clock,
            &error,
            "the accept commit",
        ));
    }
    injected_sync_fault()
        .and_then(|()| crate::durability::synchronous_is_full(conn))
        .map_err(|error| {
            cx.fence.raise(
                &format!("the durability check after the accept commit failed: {error}"),
                cx.clock,
            )
        })?;

    Ok(Attempt::Done(Acceptance {
        task_id,
        state: StoredState::Accepted,
        operation_id: request.operation_id.to_owned(),
        accepted_ns: now,
        replay_until_ns: None,
        replayed: false,
        fingerprint_unchecked: false,
    }))
}

/// A failed `COMMIT`. A full disk (or the page cap) refuses the write with `task_store_full` and fences nothing:
/// SQLite rolled the transaction back and every row that was committed before is intact. Any other failure leaves
/// it unknown what reached the disk, so the store fences.
pub(crate) fn commit_failure(
    fence: &Fence,
    clock: &dyn Clock,
    error: &rusqlite::Error,
    what: &str,
) -> StoreError {
    if crate::error::is_disk_full(error) {
        return StoreError::Full;
    }
    fence.raise(&format!("{what} failed: {error}"), clock)
}

/// The injected error of `task_store.commit.sync_fault`, only in a build that has the crash points.
fn injected_sync_fault() -> std::io::Result<()> {
    #[cfg(any(feature = "crash-points", test))]
    {
        crate::crash::fault_point(crate::crash::COMMIT_SYNC_FAULT)
    }
    #[cfg(not(any(feature = "crash-points", test)))]
    {
        Ok(())
    }
}

/// The mapping of a key: the new digest, or, for an imported row, the legacy digest.
fn find_mapping(
    tx: &Connection,
    key: &ScopedKey<'_>,
    digest: &[u8],
) -> Result<Option<Mapping>, StoreError> {
    tx.query_row(
        "SELECT rowid, task_id FROM idem
         WHERE scope = ?1 AND (key_digest = ?2 OR (?3 IS NOT NULL AND legacy_digest = ?3))",
        params![key.scope.as_str(), digest, key.legacy_digest],
        |row| {
            Ok(Mapping {
                rowid: row.get(0)?,
                task_id: row.get(1)?,
            })
        },
    )
    .optional()
    .map_err(db)
}

/// What the key of a request names now.
enum Known {
    /// A live task with the same fingerprint (or none stored): the answer of an identical retry.
    Replay(Acceptance),
    /// A task whose replay window has closed (the mapping's rowid): the key is free again.
    Expired(i64),
    Unmapped,
}

/// Look the scoped key up and compare the fingerprint.
fn known(
    conn: &Connection,
    key: &ScopedKey<'_>,
    digest: &[u8],
    fingerprint: &[u8],
    now: i64,
) -> Result<Known, StoreError> {
    let Some(mapping) = find_mapping(conn, key, digest)? else {
        return Ok(Known::Unmapped);
    };
    let original = load_original(conn, &mapping.task_id)?;
    if original.state.is_terminal() && original.replay_until_ns.is_some_and(|until| until <= now) {
        return Ok(Known::Expired(mapping.rowid));
    }
    let unchecked = match &original.fingerprint {
        Some(stored) if !same(stored, fingerprint) => return Err(StoreError::KeyConflict),
        Some(_) => false,
        None => true,
    };
    Ok(Known::Replay(Acceptance {
        task_id: mapping.task_id,
        state: original.state,
        operation_id: original.operation_id,
        accepted_ns: original.accepted_ns,
        replay_until_ns: original.replay_until_ns,
        replayed: true,
        fingerprint_unchecked: unchecked,
    }))
}

/// The answer an identical retry would get, without creating anything: `None` when the request has no key or its
/// key names no live task.
pub(crate) fn replay_of(
    conn: &Connection,
    cx: &Context<'_>,
    request: &AcceptRequest<'_>,
    plan: &Plan,
) -> Result<Option<Acceptance>, StoreError> {
    let (Some(key), Some(digest)) = (request.key, plan.digest.as_deref()) else {
        return Ok(None);
    };
    match known(conn, &key, digest, &plan.fingerprint, cx.clock.now_ns())? {
        Known::Replay(acceptance) => Ok(Some(acceptance)),
        Known::Expired(_) | Known::Unmapped => Ok(None),
    }
}

fn load_original(tx: &Connection, task_id: &str) -> Result<Original, StoreError> {
    let (state, operation_id, fingerprint, accepted_ns, replay_until_ns) = tx
        .query_row(
            "SELECT state, operation_id, request_fingerprint, accepted_ns, replay_until_ns FROM task WHERE task_id = ?1",
            [task_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<Vec<u8>>>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Option<i64>>(4)?,
                ))
            },
        )
        .map_err(db)?;
    let state = StoredState::parse(&state)
        .ok_or_else(|| StoreError::Unavailable(format!("task {task_id} holds an unknown state")))?;
    Ok(Original {
        state,
        operation_id,
        fingerprint,
        accepted_ns,
        replay_until_ns,
    })
}

/// `(page_count - freelist_count) * page_size`: what the stored rows occupy. Pages freed by deleted or shrunk rows
/// are reused by later writes, so they do not count: the cap measures use, not the high-water mark of the file.
fn stored_bytes(tx: &Transaction<'_>) -> Result<u64, StoreError> {
    let pages: i64 = tx
        .query_row("PRAGMA page_count", [], |row| row.get(0))
        .map_err(db)?;
    let free: i64 = tx
        .query_row("PRAGMA freelist_count", [], |row| row.get(0))
        .map_err(db)?;
    let pages = pages.saturating_sub(free);
    let page_size: i64 = tx
        .query_row("PRAGMA page_size", [], |row| row.get(0))
        .map_err(db)?;
    Ok(u64::try_from(pages)
        .unwrap_or(0)
        .saturating_mul(u64::try_from(page_size).unwrap_or(0)))
}

/// The bounds, each counted from non-terminal rows inside this transaction, in the order the registry has always
/// checked them: the Spirit's queue, the Host, then for an outside origin its room, its actor and its total.
fn check_quotas(tx: &Transaction<'_>, request: &AcceptRequest<'_>) -> Result<(), StoreError> {
    let Limits {
        spirit_queued,
        host_active,
        peer_spirit_active,
        peer_active,
        peer_host_active,
    } = request.limits;
    let count = |sql: &str, argument: Option<&str>| -> Result<u64, StoreError> {
        let n: i64 = match argument {
            Some(argument) => tx.query_row(sql, [argument], |row| row.get(0)),
            None => tx.query_row(sql, [], |row| row.get(0)),
        }
        .map_err(db)?;
        Ok(u64::try_from(n).unwrap_or(0))
    };
    let refuse = |scope: &'static str, limit: u64| StoreError::QuotaExceeded { scope, limit };
    if let Some(limit) = spirit_queued {
        if count(
            "SELECT COUNT(*) FROM task WHERE state = 'accepted' AND spirit_id = ?1",
            Some(request.spirit_id),
        )? >= limit
        {
            return Err(refuse("spirit", limit));
        }
    }
    if let Some(limit) = host_active {
        if count(
            "SELECT COUNT(*) FROM task WHERE state IN ('accepted', 'running')",
            None,
        )? >= limit
        {
            return Err(refuse("host", limit));
        }
    }
    // The scope a refusal names: the origin, then what was full.
    let scope = |of: &str| -> &'static str {
        match (request.origin, of) {
            ("a2a", "spirit") => "a2a_spirit",
            ("a2a", "peer") => "a2a_peer",
            ("a2a", _) => "a2a_host",
            (_, "spirit") => "mcp_spirit",
            (_, "peer") => "mcp_peer",
            (_, _) => "mcp_host",
        }
    };
    if matches!(request.origin, "a2a" | "mcp") {
        if let Some(limit) = peer_spirit_active {
            let sql = "SELECT COUNT(*) FROM task WHERE origin IN ('a2a', 'mcp') AND state IN ('accepted', 'running') AND spirit_id = ?1";
            if count(sql, Some(request.spirit_id))? >= limit {
                return Err(refuse(scope("spirit"), limit));
            }
        }
        if let Some(limit) = peer_active {
            let n: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM task WHERE origin = ?1 AND state IN ('accepted', 'running') AND actor = ?2",
                    [request.origin, request.actor],
                    |row| row.get(0),
                )
                .map_err(db)?;
            if u64::try_from(n).unwrap_or(0) >= limit {
                return Err(refuse(scope("peer"), limit));
            }
        }
        if let Some(limit) = peer_host_active {
            let sql =
                "SELECT COUNT(*) FROM task WHERE origin = ?1 AND state IN ('accepted', 'running')";
            if count(sql, Some(request.origin))? >= limit {
                return Err(refuse(scope("host"), limit));
            }
        }
    }
    Ok(())
}
