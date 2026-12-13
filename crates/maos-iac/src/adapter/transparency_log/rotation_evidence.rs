//! Story 23.7 (revision 3 §2 and §4) — the fallible, bounded writers the peer-identity rotation
//! contract needs from the Transparency Log.
//!
//! Nothing here halts, panics or latches. Every SQLite failure is returned as a typed value and
//! leaves the adapter fully usable: the next call re-attempts from scratch. Callers keep their own
//! typed decision (a rejection class, a Ready gate) and expose a write failure beside it.
//!
//! # Two independent surfaces
//!
//! 1. **Telemetry append** ([`TransparencyLogAdapter::try_append_telemetry_event`] and its
//!    budgeted form) — one redacted kind-4 row through the SQLite seam. The budgeted form
//!    serializes the *real* logical row (all twelve columns, the redacted payload embedded as an
//!    object) under the writer lock, rejects it above a row ceiling and asks the caller to debit
//!    exactly that many bytes **before** the append. A failed or uncertain append is never
//!    refunded. This is the C5 digest seam; the digest policy itself lives with the caller.
//! 2. **Apply completion** ([`TransparencyLogAdapter::record_apply_completion`]) — one row and one
//!    completion key, with the SHA-256 of the *original* (pre-redaction) payload, in a single
//!    `IMMEDIATE` transaction. The key lives in `transparency_log_apply_completion`, a table with
//!    no link to segment rotation or retention: an expired or sealed audit row never makes a
//!    completed event look missing, so it is never re-emitted. Only
//!    [`TransparencyLogAdapter::retire_superseded_apply_keys`] removes keys, and it never touches
//!    an audit row.
//!
//! Neither surface is a distributed transaction with the pin floor file: the caller persists the
//! immutable plan with the floor first and replays it here until every record is
//! [`ApplyAuditWrite::Inserted`] or [`ApplyAuditWrite::AlreadyComplete`].
use super::*;

use ring::digest;

/// The one stable intent of the listen-refusal digest rows (`cohort:peer-identity-refusals`).
pub const PEER_IDENTITY_REFUSALS_INTENT: &str = "cohort:peer-identity-refusals";

/// Conservative per-tuple event ceiling (a 1 MiB plan over 71-byte fingerprints, plus the accepted
/// and local events). Insertion beyond it is refused, never truncated.
pub const MAX_APPLY_EVENTS_PER_TUPLE: usize = 14_770;

/// Ceiling of one apply record: every key text, the intent, the correlation and the original
/// payload, in bytes. Also the canonical per-journal-row ceiling candidate.
pub const MAX_APPLY_RECORD_BYTES: usize = 1_048_576;

/// The durable high-water record the completion keys are bound to: `(version,
/// canonical_signed_hash, manifest_schema)`. The pin-file format version is not a field here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ApplyTuple {
    pub version: u64,
    pub canonical_hash: [u8; 32],
    pub schema: u64,
}

/// The full, immutable occurrence key:
/// `(cohort authority, local host, full admitted tuple, event kind, occurrence ID)`.
///
/// The occurrence ID is deterministic and derived by the caller from the prior projection (two
/// different peers' windows are two occurrences). Fields are private and every constructor
/// validates, including deserialization.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "ApplyOccurrenceKeyWire", into = "ApplyOccurrenceKeyWire")]
pub struct ApplyOccurrenceKey {
    authority: String,
    host: String,
    tuple: ApplyTuple,
    event_kind: String,
    occurrence: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ApplyOccurrenceKeyWire {
    authority: String,
    host: String,
    tuple: ApplyTuple,
    event_kind: String,
    occurrence: String,
}

impl From<ApplyOccurrenceKey> for ApplyOccurrenceKeyWire {
    fn from(key: ApplyOccurrenceKey) -> Self {
        Self {
            authority: key.authority,
            host: key.host,
            tuple: key.tuple,
            event_kind: key.event_kind,
            occurrence: key.occurrence,
        }
    }
}

impl TryFrom<ApplyOccurrenceKeyWire> for ApplyOccurrenceKey {
    type Error = ApplyAuditError;
    fn try_from(wire: ApplyOccurrenceKeyWire) -> Result<Self, Self::Error> {
        Self::new(
            wire.authority,
            wire.host,
            wire.tuple,
            wire.event_kind,
            wire.occurrence,
        )
    }
}

impl ApplyOccurrenceKey {
    pub fn new(
        authority: impl Into<String>,
        host: impl Into<String>,
        tuple: ApplyTuple,
        event_kind: impl Into<String>,
        occurrence: impl Into<String>,
    ) -> Result<Self, ApplyAuditError> {
        let key = Self {
            authority: authority.into(),
            host: host.into(),
            tuple,
            event_kind: event_kind.into(),
            occurrence: occurrence.into(),
        };
        for (name, text) in [
            ("authority", &key.authority),
            ("host", &key.host),
            ("event kind", &key.event_kind),
            ("occurrence", &key.occurrence),
        ] {
            if text.is_empty() {
                return Err(ApplyAuditError::Invalid(match name {
                    "authority" => "authority is empty",
                    "host" => "host is empty",
                    "event kind" => "event kind is empty",
                    _ => "occurrence is empty",
                }));
            }
        }
        Ok(key)
    }

    pub fn authority(&self) -> &str {
        &self.authority
    }
    pub fn host(&self) -> &str {
        &self.host
    }
    pub fn tuple(&self) -> &ApplyTuple {
        &self.tuple
    }
    pub fn event_kind(&self) -> &str {
        &self.event_kind
    }
    pub fn occurrence(&self) -> &str {
        &self.occurrence
    }

    fn text_len(&self) -> usize {
        self.authority.len() + self.host.len() + self.event_kind.len() + self.occurrence.len()
    }
}

/// One required apply event exactly as the immutable plan stores it: its key, the audit intent,
/// an optional correlation ID and the **original** payload bytes (never the redacted ones).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "ApplyAuditRecordWire", into = "ApplyAuditRecordWire")]
pub struct ApplyAuditRecord {
    key: ApplyOccurrenceKey,
    intent: String,
    correlation_id: Option<String>,
    payload: Vec<u8>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ApplyAuditRecordWire {
    key: ApplyOccurrenceKey,
    intent: String,
    correlation_id: Option<String>,
    payload: Vec<u8>,
}

impl From<ApplyAuditRecord> for ApplyAuditRecordWire {
    fn from(record: ApplyAuditRecord) -> Self {
        Self {
            key: record.key,
            intent: record.intent,
            correlation_id: record.correlation_id,
            payload: record.payload,
        }
    }
}

impl TryFrom<ApplyAuditRecordWire> for ApplyAuditRecord {
    type Error = ApplyAuditError;
    fn try_from(wire: ApplyAuditRecordWire) -> Result<Self, Self::Error> {
        Self::new(wire.key, wire.intent, wire.correlation_id, wire.payload)
    }
}

impl ApplyAuditRecord {
    pub fn new(
        key: ApplyOccurrenceKey,
        intent: impl Into<String>,
        correlation_id: Option<String>,
        payload: Vec<u8>,
    ) -> Result<Self, ApplyAuditError> {
        let intent = intent.into();
        if intent.is_empty() {
            return Err(ApplyAuditError::Invalid("intent is empty"));
        }
        let len = key.text_len()
            + intent.len()
            + correlation_id.as_deref().map_or(0, str::len)
            + payload.len();
        if len > MAX_APPLY_RECORD_BYTES {
            return Err(ApplyAuditError::RecordTooLarge {
                len,
                max: MAX_APPLY_RECORD_BYTES,
            });
        }
        Ok(Self {
            key,
            intent,
            correlation_id,
            payload,
        })
    }

    pub fn key(&self) -> &ApplyOccurrenceKey {
        &self.key
    }
    pub fn intent(&self) -> &str {
        &self.intent
    }
    pub fn correlation_id(&self) -> Option<&str> {
        self.correlation_id.as_deref()
    }
    /// The original payload bytes (what the plan persists and equality is judged on).
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

impl ApplyAuditRecord {
    /// Validate a whole immutable plan **before** the pin floor is written, independent of the
    /// SQLite backstop: at most [`MAX_APPLY_EVENTS_PER_TUPLE`] records, every record under one
    /// authority, host and tuple, and no repeated occurrence key. A plan failing this must never
    /// reach the floor.
    pub fn validate_plan(records: &[ApplyAuditRecord]) -> Result<(), ApplyAuditError> {
        if records.len() > MAX_APPLY_EVENTS_PER_TUPLE {
            return Err(ApplyAuditError::TupleCapacity {
                max: MAX_APPLY_EVENTS_PER_TUPLE,
            });
        }
        let Some(first) = records.first() else {
            return Ok(());
        };
        let (authority, host, tuple) = (first.key.authority(), first.key.host(), first.key.tuple());
        let mut seen = std::collections::HashSet::with_capacity(records.len());
        for record in records {
            let key = record.key();
            if key.authority() != authority || key.host() != host || key.tuple() != tuple {
                return Err(ApplyAuditError::Invalid(
                    "plan spans more than one authority, host or tuple",
                ));
            }
            if !seen.insert(key) {
                return Err(ApplyAuditError::Invalid("plan repeats an occurrence key"));
            }
        }
        Ok(())
    }
}

/// Outcome of one successful completion call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyAuditWrite {
    /// The key and its audit row were committed together.
    Inserted { frame_id: [u8; 16] },
    /// The same key with the same original payload is already complete: no row was added.
    AlreadyComplete,
}

/// Read-only verdict for one record (boot / exact retry verification).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyCompletion {
    Absent,
    Complete,
    /// The key exists with a different original payload or intent. Fail closed.
    Conflict,
}

#[derive(Debug, thiserror::Error)]
pub enum ApplyAuditError {
    #[error("apply audit record is invalid: {0}")]
    Invalid(&'static str),
    #[error("apply audit record is {len} bytes, above the {max}-byte ceiling")]
    RecordTooLarge { len: usize, max: usize },
    #[error("the admitted tuple already holds {max} completion keys")]
    TupleCapacity { max: usize },
    #[error("the completion key exists with a different original payload or intent")]
    Conflict,
    #[error("completion keys of another tuple for this authority and host are not retired")]
    PriorSetNotRetired,
    #[error("a kernel-minted frame id collided with an existing row")]
    FrameIdCollision,
    #[error("sqlite apply-completion write failed: {0}")]
    Sqlite(#[source] rusqlite::Error),
    #[error("{target} write affected {affected} rows instead of exactly one")]
    UnexpectedRowCount {
        target: &'static str,
        affected: usize,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum TelemetryWriteError {
    #[error("logical row is {len} bytes, above the {max}-byte ceiling")]
    RowTooLarge { len: usize, max: usize },
    #[error("the caller's byte budget refused the {len}-byte logical row")]
    BudgetDenied { len: usize },
    #[error("a kernel-minted frame id collided with an existing row")]
    FrameIdCollision,
    #[error("sqlite telemetry write failed: {0}")]
    Sqlite(#[source] rusqlite::Error),
    #[error("telemetry insert affected {affected} rows instead of exactly one")]
    UnexpectedRowCount { affected: usize },
}

/// `payload_redacted` of the real row, embedded as a JSON value (not a doubly encoded string).
fn logical_payload(redacted: &[u8]) -> serde_json::Value {
    serde_json::from_slice(redacted) // xtask-serde-allow: non-JSON payloads are represented as strings
        .unwrap_or_else(|_| serde_json::Value::String(String::from_utf8_lossy(redacted).into()))
}

/// Compact UTF-8 length of the full twelve-column logical row for the exact values that will be
/// bound by the insert (frame id as 32 hex digits, numbers as numbers).
#[allow(clippy::too_many_arguments)]
fn logical_row_len(
    frame_id: &[u8; 16],
    timestamp_ns: u64,
    boot_nonce: u64,
    intent: &str,
    correlation_id: Option<&str>,
    redacted: &[u8],
) -> usize {
    let row = serde_json::json!({
        "frame_id": compact_frame_id_hex(frame_id),
        "timestamp_ns": timestamp_ns,
        "spirit_pid": 0,
        "from_spirit_id": "",
        "to_spirit_id": "",
        "boot_nonce": boot_nonce,
        "capability_token": serde_json::Value::Null,
        "kind": FrameKind::TelemetryEvent as i64,
        "intent": intent,
        "correlation_id": correlation_id,
        "payload_redacted": logical_payload(redacted),
        "origin": FrameOrigin::Kernel as u8,
    });
    serde_json::to_vec(&row).map_or(usize::MAX, |bytes| bytes.len())
}

/// Exactly 32 unseparated lowercase hex characters, as the logical row is charged.
fn compact_frame_id_hex(frame_id: &[u8; 16]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(32);
    for byte in frame_id {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn payload_digest(payload: &[u8]) -> Vec<u8> {
    digest::digest(&digest::SHA256, payload).as_ref().to_vec()
}

fn be(value: u64) -> [u8; 8] {
    value.to_be_bytes()
}

struct StoredCompletion {
    intent: String,
    payload_len: i64,
    payload_sha256: Vec<u8>,
}

const KEY_PREDICATE: &str =
    "authority = ?1 AND host = ?2 AND version = ?3 AND canonical_hash = ?4 \
     AND schema_version = ?5 AND event_kind = ?6 AND occurrence = ?7";

fn load_completion(
    conn: &Connection,
    key: &ApplyOccurrenceKey,
) -> rusqlite::Result<Option<StoredCompletion>> {
    conn.prepare_cached(&format!(
        "SELECT intent, payload_len, payload_sha256 FROM transparency_log_apply_completion \
         WHERE {KEY_PREDICATE}"
    ))?
    .query_row(
        rusqlite::params![
            key.authority,
            key.host,
            &be(key.tuple.version)[..],
            &key.tuple.canonical_hash[..],
            &be(key.tuple.schema)[..],
            key.event_kind,
            key.occurrence,
        ],
        |row| {
            Ok(StoredCompletion {
                intent: row.get(0)?,
                payload_len: row.get(1)?,
                payload_sha256: row.get(2)?,
            })
        },
    )
    .optional()
}

fn matches_record(stored: &StoredCompletion, record: &ApplyAuditRecord) -> bool {
    stored.intent == record.intent
        && stored.payload_len == record.payload.len() as i64
        && stored.payload_sha256 == payload_digest(&record.payload)
}

/// The one active admitted tuple of an `(authority, host)` and the number of keys it holds. It is
/// read and updated inside the same `IMMEDIATE` transaction as every key insert, so capacity and
/// prior-set checks are O(1) rather than a scan of the key table.
struct ActiveSet {
    version: Vec<u8>,
    canonical_hash: Vec<u8>,
    schema_version: Vec<u8>,
    key_count: i64,
}

impl ActiveSet {
    fn is(&self, tuple: &ApplyTuple) -> bool {
        self.version == be(tuple.version)
            && self.canonical_hash == tuple.canonical_hash
            && self.schema_version == be(tuple.schema)
    }
}

fn load_active(
    conn: &Connection,
    authority: &str,
    host: &str,
) -> rusqlite::Result<Option<ActiveSet>> {
    conn.prepare_cached(
        "SELECT version, canonical_hash, schema_version, key_count \
         FROM transparency_log_apply_active WHERE authority = ?1 AND host = ?2",
    )?
    .query_row(rusqlite::params![authority, host], |row| {
        Ok(ActiveSet {
            version: row.get(0)?,
            canonical_hash: row.get(1)?,
            schema_version: row.get(2)?,
            key_count: row.get(3)?,
        })
    })
    .optional()
}

fn exactly_one(affected: usize, target: &'static str) -> Result<(), ApplyAuditError> {
    if affected == 1 {
        Ok(())
    } else {
        Err(ApplyAuditError::UnexpectedRowCount { target, affected })
    }
}

impl TransparencyLogAdapter {
    /// `true` when the active redaction policy leaves `bytes` exactly as they are. A caller that
    /// records a configured name in clear (the C5 digest) admits it only when this holds.
    pub fn redaction_leaves_unchanged(&self, bytes: &[u8]) -> bool {
        self.redaction.redact(bytes).as_ref() == bytes
    }

    /// Fallible kind-4 append through the SQLite seam: the payload is redacted, one row is
    /// inserted, and every failure is returned. Never panics and never records a duplicate as
    /// success. Returns the new row's frame id.
    pub fn try_append_telemetry_event(
        &self,
        intent: &str,
        correlation_id: Option<&str>,
        payload: &[u8],
    ) -> Result<[u8; 16], TelemetryWriteError> {
        self.append_telemetry(intent, correlation_id, payload, None)
    }

    /// As [`Self::try_append_telemetry_event`], with a row ceiling and a byte debit.
    ///
    /// Under the writer lock the real logical row (frame id, timestamps and the *redacted*
    /// payload) is serialized; above `max_row_bytes` nothing is appended
    /// ([`TelemetryWriteError::RowTooLarge`]). Otherwise `charge(len)` runs **before** the insert;
    /// returning `false` appends nothing ([`TelemetryWriteError::BudgetDenied`]). `charge` must
    /// not block or do I/O. A later SQLite failure does not refund.
    pub fn try_append_telemetry_event_budgeted(
        &self,
        intent: &str,
        correlation_id: Option<&str>,
        payload: &[u8],
        max_row_bytes: usize,
        charge: &mut dyn FnMut(usize) -> bool,
    ) -> Result<[u8; 16], TelemetryWriteError> {
        self.append_telemetry(
            intent,
            correlation_id,
            payload,
            Some((max_row_bytes, charge)),
        )
    }

    fn append_telemetry(
        &self,
        intent: &str,
        correlation_id: Option<&str>,
        payload: &[u8],
        limit: Option<(usize, &mut dyn FnMut(usize) -> bool)>,
    ) -> Result<[u8; 16], TelemetryWriteError> {
        let redacted = self.redaction.redact(payload);
        let mut inner = self.inner.lock();
        let frame_id = Self::next_frame_id(&mut inner.next_frame_id_counter);
        let timestamp_ns = wall_clock_now_ns();
        let boot_nonce = inner.boot_nonce;
        if let Some((max, charge)) = limit {
            let len = logical_row_len(
                &frame_id,
                timestamp_ns,
                boot_nonce,
                intent,
                correlation_id,
                &redacted,
            );
            if len > max {
                return Err(TelemetryWriteError::RowTooLarge { len, max });
            }
            if !charge(len) {
                return Err(TelemetryWriteError::BudgetDenied { len });
            }
        }
        let affected = inner
            .conn
            .prepare_cached(FRAME_ROW_INSERT_SQL)
            .and_then(|mut statement| {
                statement.execute(rusqlite::params![
                    &frame_id[..],
                    timestamp_ns as i64,
                    0_i64,
                    "",
                    "",
                    boot_nonce as i64,
                    Option::<&[u8]>::None,
                    FrameKind::TelemetryEvent as i64,
                    intent,
                    correlation_id,
                    &redacted[..],
                    FrameOrigin::Kernel as i64,
                ])
            })
            .map_err(|error| {
                if Self::is_duplicate_primary_key(&error) {
                    TelemetryWriteError::FrameIdCollision
                } else {
                    TelemetryWriteError::Sqlite(error)
                }
            })?;
        if affected != 1 {
            return Err(TelemetryWriteError::UnexpectedRowCount { affected });
        }
        inner.last_frame_id = frame_id;
        Ok(frame_id)
    }

    /// Complete one required apply event: the redacted audit row and the completion key (with the
    /// SHA-256 of the **original** payload) commit in one `IMMEDIATE` transaction.
    ///
    /// * Same key and same original payload and intent: no row is added
    ///   ([`ApplyAuditWrite::AlreadyComplete`]), even when the earlier row has since been pruned.
    /// * Same key, different payload or intent: [`ApplyAuditError::Conflict`], nothing written.
    /// * Keys of any other tuple still held for this authority and host:
    ///   [`ApplyAuditError::PriorSetNotRetired`]; retire them first.
    /// * Any SQLite failure rolls the whole transaction back and is returned; the adapter stays
    ///   usable.
    pub fn record_apply_completion(
        &self,
        record: &ApplyAuditRecord,
    ) -> Result<ApplyAuditWrite, ApplyAuditError> {
        let key = record.key();
        let redacted = self.redaction.redact(&record.payload);
        let digest = payload_digest(&record.payload);
        let mut inner = self.inner.lock();
        let frame_id = Self::next_frame_id(&mut inner.next_frame_id_counter);
        let timestamp_ns = wall_clock_now_ns();
        let boot_nonce = inner.boot_nonce;
        let transaction = inner
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(ApplyAuditError::Sqlite)?;
        if let Some(stored) = load_completion(&transaction, key).map_err(ApplyAuditError::Sqlite)? {
            return if matches_record(&stored, record) {
                Ok(ApplyAuditWrite::AlreadyComplete)
            } else {
                Err(ApplyAuditError::Conflict)
            };
        }
        let (authority, host, tuple) = (key.authority(), key.host(), key.tuple());
        match load_active(&transaction, authority, host).map_err(ApplyAuditError::Sqlite)? {
            Some(active) if !active.is(tuple) => return Err(ApplyAuditError::PriorSetNotRetired),
            Some(active) => {
                if active.key_count >= MAX_APPLY_EVENTS_PER_TUPLE as i64 {
                    return Err(ApplyAuditError::TupleCapacity {
                        max: MAX_APPLY_EVENTS_PER_TUPLE,
                    });
                }
            }
            None => {
                let affected = transaction
                    .prepare_cached(
                        "INSERT INTO transparency_log_apply_active
                            (authority, host, version, canonical_hash, schema_version, key_count)
                         VALUES (?1, ?2, ?3, ?4, ?5, 0)",
                    )
                    .and_then(|mut statement| {
                        statement.execute(rusqlite::params![
                            authority,
                            host,
                            &be(tuple.version)[..],
                            &tuple.canonical_hash[..],
                            &be(tuple.schema)[..],
                        ])
                    })
                    .map_err(ApplyAuditError::Sqlite)?;
                exactly_one(affected, "active tuple")?;
            }
        }
        let affected = transaction
            .prepare_cached(FRAME_ROW_INSERT_SQL)
            .and_then(|mut statement| {
                statement.execute(rusqlite::params![
                    &frame_id[..],
                    timestamp_ns as i64,
                    0_i64,
                    "",
                    "",
                    boot_nonce as i64,
                    Option::<&[u8]>::None,
                    FrameKind::TelemetryEvent as i64,
                    record.intent,
                    record.correlation_id,
                    &redacted[..],
                    FrameOrigin::Kernel as i64,
                ])
            })
            .map_err(|error| {
                if Self::is_duplicate_primary_key(&error) {
                    ApplyAuditError::FrameIdCollision
                } else {
                    ApplyAuditError::Sqlite(error)
                }
            })?;
        exactly_one(affected, "audit row")?;
        let affected = transaction
            .prepare_cached(
                "INSERT INTO transparency_log_apply_completion
                    (authority, host, version, canonical_hash, schema_version, event_kind,
                     occurrence, intent, payload_sha256, payload_len, frame_id, recorded_ns)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )
            .and_then(|mut statement| {
                statement.execute(rusqlite::params![
                    authority,
                    host,
                    &be(tuple.version)[..],
                    &tuple.canonical_hash[..],
                    &be(tuple.schema)[..],
                    key.event_kind(),
                    key.occurrence(),
                    record.intent,
                    &digest[..],
                    record.payload.len() as i64,
                    &frame_id[..],
                    timestamp_ns as i64,
                ])
            })
            .map_err(ApplyAuditError::Sqlite)?;
        exactly_one(affected, "completion key")?;
        let affected = transaction
            .execute(
                "UPDATE transparency_log_apply_active SET key_count = key_count + 1
                 WHERE authority = ?1 AND host = ?2",
                rusqlite::params![authority, host],
            )
            .map_err(ApplyAuditError::Sqlite)?;
        exactly_one(affected, "active tuple count")?;
        transaction.commit().map_err(ApplyAuditError::Sqlite)?;
        inner.last_frame_id = frame_id;
        Ok(ApplyAuditWrite::Inserted { frame_id })
    }

    /// Read-only verdict for one record: absent, complete with the identical original payload and
    /// intent, or conflicting. Used by boot and exact retry to verify before Ready.
    pub fn apply_completion_state(
        &self,
        record: &ApplyAuditRecord,
    ) -> Result<ApplyCompletion, ApplyAuditError> {
        let inner = self.inner.lock();
        Ok(
            match load_completion(&inner.conn, record.key()).map_err(ApplyAuditError::Sqlite)? {
                None => ApplyCompletion::Absent,
                Some(stored) if matches_record(&stored, record) => ApplyCompletion::Complete,
                Some(_) => ApplyCompletion::Conflict,
            },
        )
    }

    /// Number of completion keys held for exactly this authority, host and tuple.
    pub fn apply_completion_key_count(
        &self,
        authority: &str,
        host: &str,
        tuple: &ApplyTuple,
    ) -> Result<usize, ApplyAuditError> {
        let inner = self.inner.lock();
        Ok(load_active(&inner.conn, authority, host)
            .map_err(ApplyAuditError::Sqlite)?
            .filter(|active| active.is(tuple))
            .map_or(0, |active| active.key_count as usize))
    }

    /// Retire the keys of every tuple with a **strictly lower version** than `current` for this
    /// authority and host, in one transaction. Call it only once the higher floor and its plan are
    /// durable and the prior set is complete. It never deletes an audit row, is independent of log
    /// retention, and a failure leaves every key in place (the next apply stays refused with
    /// [`ApplyAuditError::PriorSetNotRetired`] until a retry succeeds). Returns the keys removed.
    pub fn retire_superseded_apply_keys(
        &self,
        authority: &str,
        host: &str,
        current: &ApplyTuple,
    ) -> Result<usize, ApplyAuditError> {
        let mut inner = self.inner.lock();
        let transaction = inner
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(ApplyAuditError::Sqlite)?;
        let removed = transaction
            .execute(
                "DELETE FROM transparency_log_apply_completion
                 WHERE authority = ?1 AND host = ?2 AND version < ?3",
                rusqlite::params![authority, host, &be(current.version)[..]],
            )
            .map_err(ApplyAuditError::Sqlite)?;
        transaction
            .execute(
                "DELETE FROM transparency_log_apply_active
                 WHERE authority = ?1 AND host = ?2 AND version < ?3",
                rusqlite::params![authority, host, &be(current.version)[..]],
            )
            .map_err(ApplyAuditError::Sqlite)?;
        transaction.commit().map_err(ApplyAuditError::Sqlite)?;
        Ok(removed)
    }
}
