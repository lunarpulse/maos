#![forbid(unsafe_code)]

//! Story 9.4 AC-3 — Transparency Log backup/restore write side.
//!
//! This module intentionally lives in `maos-cli` (not `maos-audit`) because
//! `maos-audit` is read-only by design (`SQLITE_OPEN_READ_ONLY`). The backup
//! API writes a new SQLite file from a read-only source, so it belongs on the
//! operator/CLI side of the boundary.

use maos_iac::adapter::transparency_log::{canonical_log_path, open_log_connection, LogRole};
use std::path::Path;

/// Typed backup/restore error.
#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("backup integrity failure: {0}")]
    IntegrityFailure(String),
    #[error("backup team mismatch: expected {expected}, found {actual}")]
    TeamMismatch { expected: String, actual: String },
}

fn team_from_transparency_log_path(
    path: &Path,
) -> Result<Option<maos_domain::team::TeamId>, BackupError> {
    let Some(team_dir) = path.parent() else {
        return Ok(None);
    };
    let Some(teams_dir) = team_dir.parent() else {
        return Ok(None);
    };
    if teams_dir.file_name().and_then(|name| name.to_str()) != Some("teams") {
        return Ok(None);
    }
    let team = team_dir
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            BackupError::IntegrityFailure("tenant backup path is not valid UTF-8".to_string())
        })?;
    maos_domain::team::TeamId::new(team)
        .map(Some)
        .map_err(|error| {
            BackupError::IntegrityFailure(format!(
                "tenant backup path carries a non-canonical team: {error}"
            ))
        })
}

/// Create a WAL-checkpoint-consistent backup of the Transparency Log.
///
/// Uses rusqlite's backup API (wraps SQLite's online backup API) which
/// creates a consistent snapshot even while the TL is being written to.
/// The backup is region-scoped (single-region redundancy only — AC-3 /
/// forward-coupling to 9.4b).
///
/// Fails if `dest_path` already exists (no silent overwrite) or if
/// `source_path == dest_path`.
pub fn backup_transparency_log(source_path: &Path, dest_path: &Path) -> Result<(), BackupError> {
    copy_transparency_log(source_path, dest_path, live_signer_state(source_path))
}

/// Restore the log of the backup at `backup` to `target`, with the signer state that was saved with it. The backup
/// may lie in the directory of a log: that log's own state is another state and is not taken.
pub fn restore_transparency_log(backup: &Path, target: &Path) -> Result<(), BackupError> {
    let saved = signer_state_sidecar(backup);
    let saved = saved.is_file().then_some(saved);
    let left = signer_state_sidecar(target);
    if saved.is_none() && left.exists() {
        return Err(BackupError::IntegrityFailure(format!(
            "the backup holds no signer state and one is already there: {}",
            left.display()
        )));
    }
    copy_transparency_log(backup, target, saved)
}

fn copy_transparency_log(
    source_path: &Path,
    dest_path: &Path,
    signer_state: Option<std::path::PathBuf>,
) -> Result<(), BackupError> {
    if source_path == dest_path {
        return Err(BackupError::IntegrityFailure(
            "source and destination paths must differ".to_string(),
        ));
    }
    if dest_path.exists() {
        return Err(BackupError::IntegrityFailure(format!(
            "destination already exists: {}",
            dest_path.display()
        )));
    }
    let source_team = team_from_transparency_log_path(source_path)?;
    if let Some(team) = source_team.as_ref() {
        maos_audit::validate_transparency_log_team_binding(source_path, team).map_err(|error| {
            BackupError::IntegrityFailure(format!(
                "tenant backup source binding is invalid: {error}"
            ))
        })?;
    }
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    // E36 (E36-REQ-187): the signer state is saved FIRST and the database second, so a restore
    // finds the database ahead of the file (normal) and never the file ahead of the database.
    if let Some(state) = signer_state {
        copy_signer_state(&state, dest_path)?;
    }
    // The opener refuses a link anywhere in a path; an operator's path may go through one.
    let src = open_log_connection(&canonical_log_path(source_path)?, LogRole::ReadOnly)?;
    let mut dst = open_log_connection(&canonical_log_path(dest_path)?, LogRole::Staged)?;
    let backup = rusqlite::backup::Backup::new(&src, &mut dst)?;
    backup.run_to_completion(100, std::time::Duration::from_millis(250), None)?;
    drop(backup);
    if let Some(team) = source_team {
        let result = dst
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS maos_backup_metadata (
                key TEXT NOT NULL PRIMARY KEY,
                value TEXT NOT NULL
             );",
            )
            .and_then(|_| {
                dst.execute(
                    "INSERT INTO maos_backup_metadata (key, value)
                 VALUES ('team_id', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    rusqlite::params![team.as_str()],
                )
            });
        if let Err(error) = result {
            drop(dst);
            let _ = std::fs::remove_file(dest_path);
            return Err(BackupError::Sqlite(error));
        }
    }
    Ok(())
}

/// The copy of the signer state that travels with a backup: `<backup file>.signer-state`.
fn signer_state_sidecar(database: &Path) -> std::path::PathBuf {
    let mut name = database.as_os_str().to_owned();
    name.push(".signer-state");
    std::path::PathBuf::from(name)
}

/// The signer state of the live log at `log`: `tlog-signer.state` in its directory, else the file a restore left
/// beside it.
fn live_signer_state(log: &Path) -> Option<std::path::PathBuf> {
    log.parent()
        .map(|dir| dir.join(maos_iac::adapter::transparency_log::signer_state::SIGNER_STATE_NAME))
        .filter(|path| path.is_file())
        .or_else(|| Some(signer_state_sidecar(log)).filter(|path| path.is_file()))
}

/// Copy the signer state `found` to `<dest>.signer-state`, durably, before the database is read.
fn copy_signer_state(found: &Path, dest_path: &Path) -> Result<(), BackupError> {
    let target = signer_state_sidecar(dest_path);
    if found == target {
        return Ok(());
    }
    std::fs::copy(found, &target)?;
    std::fs::File::open(&target)?.sync_all()?;
    Ok(())
}

/// Restore a backup to a new destination (cold restore) without touching the
/// live source TL. Returns the path of the restored database.
pub fn cold_restore_to_temp(backup_path: &Path) -> Result<std::path::PathBuf, BackupError> {
    let temp_dir = std::env::temp_dir().join(format!("maos-cold-restore-{}", std::process::id()));
    std::fs::create_dir_all(&temp_dir)?;
    let restored = temp_dir.join("restored.sqlite");
    restore_transparency_log(backup_path, &restored)?;
    Ok(restored)
}

/// Cold-restore a tenant backup only when its embedded physical-team
/// provenance matches the manifest-selected destination team.
pub fn cold_restore_to_temp_for_team(
    backup_path: &Path,
    expected_team: &maos_domain::team::TeamId,
) -> Result<std::path::PathBuf, BackupError> {
    let source = open_log_connection(&canonical_log_path(backup_path)?, LogRole::ReadOnly)?;
    let actual: String = source
        .query_row(
            "SELECT value FROM maos_backup_metadata WHERE key = 'team_id'",
            [],
            |row| row.get(0),
        )
        .map_err(|error| {
            BackupError::IntegrityFailure(format!(
                "tenant backup has no readable team provenance: {error}"
            ))
        })?;
    if actual != expected_team.as_str() {
        return Err(BackupError::TeamMismatch {
            expected: expected_team.to_string(),
            actual,
        });
    }
    drop(source);
    cold_restore_to_temp(backup_path)
}

/// Read a backup's embedded physical-team provenance, if any. A global
/// (untenanted) backup carries no `maos_backup_metadata.team_id` row → `None`.
fn backup_team_provenance(
    backup_path: &Path,
) -> Result<Option<maos_domain::team::TeamId>, BackupError> {
    let conn = open_log_connection(&canonical_log_path(backup_path)?, LogRole::ReadOnly)?;
    let has_metadata: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master \
             WHERE type = 'table' AND name = 'maos_backup_metadata')",
            [],
            |row| row.get(0),
        )
        .unwrap_or(false);
    if !has_metadata {
        return Ok(None);
    }
    let value: Option<String> = conn
        .query_row(
            "SELECT value FROM maos_backup_metadata WHERE key = 'team_id'",
            [],
            |row| row.get(0),
        )
        .ok();
    match value {
        None => Ok(None),
        Some(raw) => maos_domain::team::TeamId::new(raw.trim())
            .map(Some)
            .map_err(|error| {
                BackupError::IntegrityFailure(format!(
                    "backup team provenance is non-canonical: {error}"
                ))
            }),
    }
}

/// Validate that a restore target's implied team matches the backup's declared
/// team BEFORE any bytes are copied. A tenanted backup must land at the same
/// team's path; a global backup at the global path. Refuses the cross-team
/// planting vector (restoring team-A's backup onto team-B's shard path).
pub fn validate_restore_target_team(
    backup_path: &Path,
    target_path: &Path,
) -> Result<(), BackupError> {
    let backup_team = backup_team_provenance(backup_path)?;
    let target_team = team_from_transparency_log_path(target_path)?;
    match (backup_team.as_ref(), target_team.as_ref()) {
        (Some(backup), Some(target)) if backup == target => Ok(()),
        (None, None) => Ok(()),
        (Some(backup), Some(target)) => Err(BackupError::TeamMismatch {
            expected: target.to_string(),
            actual: backup.to_string(),
        }),
        (Some(_), None) => Err(BackupError::IntegrityFailure(
            "tenanted backup cannot be restored onto the global (untenanted) path".to_string(),
        )),
        (None, Some(_)) => Err(BackupError::IntegrityFailure(
            "global backup cannot be restored onto a tenanted path".to_string(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maos_domain::invariants::i3::FrameOrigin;
    use maos_domain::team::TeamId;
    use maos_iac::adapter::transparency_log::{FrameFilter, FrameKind, TransparencyLogAdapter};

    #[test]
    fn tenant_backup_round_trip_rejects_wrong_team() {
        let dir = tempfile::TempDir::new().unwrap();
        let security = TeamId::new("security").unwrap();
        let support = TeamId::new("support").unwrap();
        let security_path = dir.path().join("teams/security/transparency.sqlite");
        let support_path = dir.path().join("teams/support/transparency.sqlite");
        std::fs::create_dir_all(security_path.parent().unwrap()).unwrap();
        std::fs::create_dir_all(support_path.parent().unwrap()).unwrap();

        for (path, team, intent) in [
            (&security_path, &security, "security-only"),
            (&support_path, &support, "support-only"),
        ] {
            let log = TransparencyLogAdapter::open(path, 1).unwrap();
            std::fs::write(
                maos_audit::transparency_log_team_binding_path(path),
                team.as_str(),
            )
            .unwrap();
            let _ = log.insert_frame_event(
                FrameKind::CapabilityInvocation,
                7,
                None,
                intent,
                b"redacted",
                FrameOrigin::Kernel,
            );
        }

        let security_backup = dir.path().join("security.backup.sqlite");
        backup_transparency_log(&security_path, &security_backup).unwrap();
        let restored = cold_restore_to_temp_for_team(&security_backup, &security).unwrap();
        let restored_log = TransparencyLogAdapter::open(&restored, 2).unwrap();
        let rows = restored_log.query_frames(FrameFilter::default()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].intent, "security-only");
        assert!(matches!(
            cold_restore_to_temp_for_team(&security_backup, &support),
            Err(BackupError::TeamMismatch { .. })
        ));
    }
    #[test]
    fn validate_restore_target_team_refuses_cross_team_planting() {
        let dir = tempfile::TempDir::new().unwrap();
        let security = TeamId::new("security").unwrap();
        let security_path = dir.path().join("teams/security/transparency.sqlite");
        let support_path = dir.path().join("teams/support/transparency.sqlite");
        let global_path = dir.path().join("transparency.sqlite");
        std::fs::create_dir_all(security_path.parent().unwrap()).unwrap();
        std::fs::create_dir_all(support_path.parent().unwrap()).unwrap();

        let log = TransparencyLogAdapter::open(&security_path, 1).unwrap();
        std::fs::write(
            maos_audit::transparency_log_team_binding_path(&security_path),
            security.as_str(),
        )
        .unwrap();
        let _ = log.insert_frame_event(
            FrameKind::CapabilityInvocation,
            7,
            None,
            "security-only",
            b"redacted",
            FrameOrigin::Kernel,
        );

        let security_backup = dir.path().join("security.backup.sqlite");
        backup_transparency_log(&security_path, &security_backup).unwrap();

        // Same-team restore is allowed.
        assert!(validate_restore_target_team(&security_backup, &security_path).is_ok());
        // Cross-team planting is refused BEFORE any copy.
        assert!(matches!(
            validate_restore_target_team(&security_backup, &support_path),
            Err(BackupError::TeamMismatch { .. })
        ));
        // A tenanted backup may not collapse into the global (untenanted) path.
        assert!(matches!(
            validate_restore_target_team(&security_backup, &global_path),
            Err(BackupError::IntegrityFailure { .. })
        ));
    }
}

// ─── Story 43.11: the task store in the backup set ─────────────────────────────────────────────

/// Schema of the generation manifest written beside a backup that holds a task store.
const MANIFEST_SCHEMA: &str = "maos.backup-generation.v1";

/// `<backup><suffix>`.
fn beside(backup: &Path, suffix: &str) -> std::path::PathBuf {
    let mut name = backup.as_os_str().to_owned();
    name.push(suffix);
    std::path::PathBuf::from(name)
}

/// The task store of this home, if it has one.
fn home_store() -> Result<Option<(std::path::PathBuf, std::path::PathBuf)>, BackupError> {
    let home = maos_domain::operator_door::maos_home()
        .map_err(|error| integrity(format!("cannot resolve MAOS home: {error}")))?;
    Ok(home.map(|home| {
        let store = home.join(maos_task_store::STORE_DIR);
        (home, store)
    }))
}

fn integrity(detail: String) -> BackupError {
    BackupError::IntegrityFailure(detail)
}

fn open_store(dir: &Path) -> Result<maos_task_store::TaskStore, BackupError> {
    maos_task_store::TaskStore::open(
        maos_task_store::StoreConfig::new(dir),
        None,
        std::sync::Arc::new(maos_task_store::SystemClock),
    )
    .map_err(|error| match error {
        maos_task_store::StoreError::Locked => integrity(
            "a running Host holds the task store: stop it, so the store and the log are backed up at one point"
                .to_owned(),
        ),
        other => integrity(format!("the task store: {other}")),
    })
}

/// A new owner-only directory; one that already exists is refused.
fn create_private_dir(path: &Path) -> Result<(), BackupError> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)?;
    Ok(())
}

/// The manifest of the backup at `backup`, computed from the backup's own files.
fn manifest_of(backup: &Path) -> Result<serde_json::Value, BackupError> {
    // A scratch copy of the backed-up store is opened, so reading it never touches the backup.
    let scratch = beside(backup, &format!(".reading-{}", std::process::id()));
    create_private_dir(&scratch)?;
    let copied = maos_task_store::generation::restore_into(
        &scratch,
        &beside(backup, ".tasks.sqlite3"),
        &beside(backup, ".tasks.marker"),
    )
    .map_err(|error| integrity(format!("the backed-up task store: {error}")));
    let generation = copied
        .and_then(|()| open_store(&scratch))
        .and_then(|store| {
            store
                .generation()
                .map_err(|error| integrity(format!("the backed-up task store: {error}")))
        });
    let _ = std::fs::remove_dir_all(&scratch);
    let generation = generation?;

    let conn = open_log_connection(&canonical_log_path(backup)?, LogRole::ReadOnly)?;
    let row_count: i64 = conn.query_row("SELECT COUNT(*) FROM transparency_log", [], |row| {
        row.get(0)
    })?;
    let head: Option<Vec<u8>> = conn
        .query_row(
            "SELECT frame_id FROM transparency_log ORDER BY rowid DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .map(Some)
        .or_else(|error| match error {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            other => Err(other),
        })?;
    let signer = match std::fs::read(signer_state_sidecar(backup)) {
        Ok(bytes) => maos_task_store::generation::digest_parts([bytes.as_slice()]),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => "absent".to_owned(),
        Err(error) => return Err(error.into()),
    };
    Ok(serde_json::json!({
        "schema": MANIFEST_SCHEMA,
        "store_id": generation.store_id,
        "store_commit_seq": generation.commit_seq,
        "ledger_digest": generation.ledger_digest,
        "log_row_count": row_count,
        "log_head": head.map(hex::encode),
        "signer_state_digest": signer,
        "segment_registry_digest": segment_registry_digest(&conn)?,
        "seal_key_id": generation.seal_key_id,
    }))
}

/// Digest of the sealed-segment registry, or `absent` for a log that never sealed one.
fn segment_registry_digest(conn: &rusqlite::Connection) -> Result<String, BackupError> {
    let present: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'transparency_log_segments')",
        [],
        |row| row.get(0),
    )?;
    if !present {
        return Ok("absent".to_owned());
    }
    let mut statement = conn.prepare("SELECT * FROM transparency_log_segments ORDER BY rowid")?;
    let columns = statement.column_count();
    let mut facts = Vec::new();
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        for index in 0..columns {
            let value: rusqlite::types::Value = row.get(index)?;
            facts.extend_from_slice(format!("{value:?};").as_bytes());
        }
    }
    Ok(maos_task_store::generation::digest_parts(
        [facts.as_slice()],
    ))
}

/// Refuse a destination where a file of a backup set already is, one a failed create left included: it would be taken
/// for this backup's own.
fn destination_is_free(dest: &Path) -> Result<(), BackupError> {
    const SET: [&str; 8] = [
        "",
        "-wal",
        "-shm",
        "-journal",
        ".signer-state",
        ".tasks.sqlite3",
        ".tasks.marker",
        ".manifest.json",
    ];
    match SET
        .iter()
        .map(|suffix| beside(dest, suffix))
        .find(|path| path.exists())
    {
        Some(taken) => Err(integrity(format!(
            "destination already exists: {}",
            taken.display()
        ))),
        None => Ok(()),
    }
}

/// Back the log up to `dest` and, when this home has a task store, the store with it at the same point, plus the
/// generation manifest. `true` when a store was included.
pub fn backup_generation(source: &Path, dest: &Path) -> Result<bool, BackupError> {
    destination_is_free(dest)?;
    let store = match home_store()? {
        Some((_, dir)) if maos_task_store::generation::holds_a_store(&dir) => {
            Some(open_store(&dir)?)
        }
        _ => None,
    };
    let Some(store) = store else {
        backup_transparency_log(source, dest)?;
        return Ok(false);
    };
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Held until the manifest is durable: a create that stops between leaves it and no manifest, and verify and restore
    // refuse. It is made only if it is not there, so two creates never write to one destination.
    let unfinished = beside(dest, ".incomplete");
    std::fs::File::create_new(&unfinished)
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::AlreadyExists => integrity(format!(
                "another create is writing here, or one stopped: remove {} and the files beside it, or choose \
                 another destination",
                unfinished.display()
            )),
            _ => error.into(),
        })?
        .sync_all()?;
    // Another create may have finished since the first look. Its manifest says that it is complete, whatever becomes
    // of this call's marker.
    if let Err(taken) = destination_is_free(dest) {
        std::fs::remove_file(&unfinished)?;
        return Err(taken);
    }
    backup_transparency_log(source, dest)?;
    store
        .copy_to(
            &beside(dest, ".tasks.sqlite3"),
            &beside(dest, ".tasks.marker"),
        )
        .map_err(|error| integrity(format!("the task store: {error}")))?;
    let manifest = manifest_of(dest)?;
    let target = beside(dest, ".manifest.json");
    let text = serde_json::to_vec_pretty(&manifest)
        .map_err(|error| integrity(format!("the manifest: {error}")))?;
    std::fs::write(&target, text)?;
    std::fs::File::open(&target)?.sync_all()?;
    std::fs::remove_file(&unfinished)?;
    Ok(true)
}

/// Check the manifest beside `backup` against the backup's files. `None` when the backup holds no task store.
///
/// # Errors
/// The first field that does not match, by name.
pub fn verify_generation(backup: &Path) -> Result<Option<serde_json::Value>, BackupError> {
    let path = beside(backup, ".manifest.json");
    let text = match std::fs::read(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if beside(backup, ".incomplete").exists() {
                return Err(integrity(
                    "this backup was never completed: create it again".to_owned(),
                ));
            }
            if beside(backup, ".tasks.sqlite3").exists() {
                return Err(integrity(
                    "the backup holds a task store and no manifest".to_owned(),
                ));
            }
            return Ok(None);
        }
        Err(error) => return Err(error.into()),
    };
    let written: serde_json::Value = serde_json::from_slice(&text)
        .map_err(|error| integrity(format!("the manifest is not readable: {error}")))?;
    let actual = manifest_of(backup)?;
    for (field, expected) in actual.as_object().into_iter().flatten() {
        if written.get(field) != Some(expected) {
            return Err(integrity(format!(
                "the manifest does not match the backup: {field}"
            )));
        }
    }
    Ok(Some(written))
}

/// Where the Host of this environment keeps its log: a home team's shard under a collective tier, else the global
/// path. The log need not exist: a restore is what brings it back.
fn live_log_path() -> Result<std::path::PathBuf, BackupError> {
    let team = std::env::var("MAOS_LOOM_HOME_TEAM").ok();
    let collective = std::env::var_os("MAOS_LOOM_POSTGRES").is_some();
    maos_audit::transparency_log_path_for_tenant_mode(collective, team.as_deref())
        .map_err(|error| integrity(format!("the path of the live log: {error}")))
}

/// `path` as one absolute path without links or `..`, so two spellings of one place compare equal. What does not exist
/// yet is taken as it is written.
///
/// # Errors
/// A part cannot be read, or is a link to something that is not there.
pub fn resolved(path: &Path) -> Result<std::path::PathBuf, BackupError> {
    let mut place = std::path::PathBuf::new();
    for part in std::path::absolute(path)?.components() {
        if part == std::path::Component::ParentDir {
            if place.exists() && !place.is_dir() {
                return Err(integrity(format!("{} is not a directory", place.display())));
            }
            // `place` holds no link, so its parent is the directory `..` names.
            place.pop();
            continue;
        }
        place.push(part);
        match place.canonicalize() {
            Ok(real) => place = real,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if place.is_symlink() {
                    return Err(integrity(format!(
                        "{} is a link to something that is not there",
                        place.display()
                    )));
                }
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(place)
}

/// Restore `backup` to `target` and, when it holds a task store, the store into this home. Every check runs before
/// anything is written. The directory the store was restored into, `None` when the backup holds none.
pub fn restore_generation(
    backup: &Path,
    target: &Path,
) -> Result<Option<std::path::PathBuf>, BackupError> {
    let manifest = verify_generation(backup)?;
    // Every check and every write below names one place, however the caller spelled it.
    let target = resolved(target)?;
    // Only a restore onto the live log puts the store into the home and the signer state beside the log; a restore
    // elsewhere (a drill) keeps both beside its own target, so it never changes what the Host would start from.
    let live = target == resolved(&live_log_path()?)?;
    if let Some(left) = ["", "-wal", "-shm", "-journal"]
        .iter()
        .map(|suffix| beside(&target, suffix))
        .find(|path| path.exists())
    {
        return Err(integrity(format!(
            "destination already exists: {}",
            left.display()
        )));
    }
    let saved_state = signer_state_sidecar(backup);
    let live_state = target
        .parent()
        .map(|dir| dir.join(maos_iac::adapter::transparency_log::signer_state::SIGNER_STATE_NAME))
        .filter(|_| live);
    if let Some(present) = live_state.as_deref().filter(|path| path.exists()) {
        // A backup that holds no state does not go beside one either: it belongs to another log.
        if !saved_state.is_file() || std::fs::read(present)? != std::fs::read(&saved_state)? {
            return Err(integrity(format!(
                "destination already exists with another signer state: {}",
                present.display()
            )));
        }
    }
    let store_dir = match &manifest {
        Some(manifest) => Some(store_destination(manifest, &target, live)?),
        None => None,
    };
    restore_transparency_log(backup, &target)?;
    // The Host reads the signer state beside the log; the log's own restore leaves it beside the file.
    let restored_state = signer_state_sidecar(&target);
    if let Some(present) = live_state.filter(|path| restored_state.is_file() && !path.exists()) {
        std::fs::copy(&restored_state, present)?;
    }
    if let Some(store_dir) = &store_dir {
        maos_task_store::generation::restore_into(
            store_dir,
            &beside(backup, ".tasks.sqlite3"),
            &beside(backup, ".tasks.marker"),
        )
        .map_err(|error| integrity(format!("the task store: {error}")))?;
    }
    Ok(store_dir)
}

/// Where the store of a backup goes, once nothing is in its way and this home holds the key it was sealed under.
fn store_destination(
    manifest: &serde_json::Value,
    target: &Path,
    live: bool,
) -> Result<std::path::PathBuf, BackupError> {
    let (home, home_dir) = home_store()?
        .ok_or_else(|| integrity("no MAOS home to check the key custody of".to_owned()))?;
    let store_dir = if live {
        home_dir
    } else {
        beside(target, ".tasks")
    };
    if let Some(found) = maos_task_store::generation::in_the_way(&store_dir) {
        return Err(integrity(format!(
            "destination already exists: {}",
            found.display()
        )));
    }
    let sealed_under = manifest["seal_key_id"].as_str().unwrap_or_default();
    if sealed_under.starts_with("local:") {
        let custody = maos_task_store::local_custody(&home.join(maos_task_store::KEY_DIR), false)
            .map_err(|error| integrity(format!("key custody: {error}")))?;
        if custody.key_id != sealed_under {
            return Err(integrity(format!(
                "key custody mismatch: the backup was sealed under {sealed_under}, this home holds {}",
                custody.key_id
            )));
        }
    }
    Ok(store_dir)
}
