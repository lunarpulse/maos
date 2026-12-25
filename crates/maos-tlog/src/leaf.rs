//! Leaf bytes and the payload commitment (`leaf_and_tree.row_leaf`, `gap_leaf`).
//!
//! ```text
//! row_v1 = "MAOSROW1" || u64be(insertion_id) || typed(frame_id) || typed(timestamp_ns)
//!          || typed(spirit_pid) || typed(boot_nonce) || typed(kind) || typed(origin)
//!          || commitment                      (32 RAW bytes: no tag, no length)
//! leaf   = SHA-256(0x00 || row_v1)
//! pc     = SHA-256("maos.tlog.payload.v1" || 0x00 || salt(16) || typed(from_spirit_id)
//!          || typed(to_spirit_id) || typed(capability_token) || typed(intent)
//!          || typed(correlation_id) || typed(payload_redacted))
//! ```
//!
//! A row is encoded once, straight from the stored values, into the bytes both hashes need.
//! Nothing is parsed back, so the encoding cannot drift from what the database holds.

use sha2::{Digest, Sha256};

use crate::tree::{hash_leaf_data, Hash};
use crate::value::Value;

pub const ROW_TAG: &[u8; 8] = b"MAOSROW1";
pub const GAP_TAG: &[u8; 8] = b"MAOSGAP1";
/// The 20 ASCII bytes of the commitment's domain tag (a zero byte follows it).
pub const COMMITMENT_TAG: &[u8; 20] = b"maos.tlog.payload.v1";
pub const SALT_BYTES: usize = 16;
pub const FRAME_ID_BYTES: usize = 16;
pub type Salt = [u8; SALT_BYTES];

/// Why a row or a gap cannot become a leaf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeafError {
    /// The insertion id is negative: it is encoded as a u64.
    InsertionId(i64),
    /// `frame_id` is not a BLOB of 16 bytes.
    FrameId,
    /// A gap needs `0 <= after_id < last_id`.
    GapRange { after_id: i64, last_id: i64 },
}

impl std::fmt::Display for LeafError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InsertionId(id) => write!(f, "insertion id {id} is negative"),
            Self::FrameId => f.write_str("frame_id is not a BLOB of 16 bytes"),
            Self::GapRange { after_id, last_id } => {
                write!(f, "gap after id {after_id} to id {last_id} is not a range")
            }
        }
    }
}

impl std::error::Error for LeafError {}

/// The six clear columns, in `transparency_log` column order.
#[derive(Debug, Clone, Copy)]
pub struct ClearColumns<'a> {
    pub frame_id: Value<'a>,
    pub timestamp_ns: Value<'a>,
    pub spirit_pid: Value<'a>,
    pub boot_nonce: Value<'a>,
    pub kind: Value<'a>,
    pub origin: Value<'a>,
}

/// The five committed columns and the payload, in `transparency_log` column order.
#[derive(Debug, Clone, Copy)]
pub struct CommittedColumns<'a> {
    pub from_spirit_id: Value<'a>,
    pub to_spirit_id: Value<'a>,
    pub capability_token: Value<'a>,
    pub intent: Value<'a>,
    pub correlation_id: Value<'a>,
    pub payload_redacted: Value<'a>,
}

/// One log row as the raw reader saw it, already in typed bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawRow {
    insertion_id: i64,
    /// `typed(frame_id) .. typed(origin)`.
    clear: Vec<u8>,
    /// `typed(from_spirit_id) .. typed(payload_redacted)`: the commitment's tail.
    committed: Vec<u8>,
}

impl RawRow {
    /// Encode a row. A salt record and a `pc` record of the same row share this call; a leaf
    /// built from a stored commitment never reads the committed bytes.
    ///
    /// # Errors
    /// A negative insertion id, or a `frame_id` that is not a 16-byte BLOB (class `format`).
    pub fn encode(
        insertion_id: i64,
        clear: &ClearColumns<'_>,
        committed: &CommittedColumns<'_>,
    ) -> Result<Self, LeafError> {
        if insertion_id < 0 {
            return Err(LeafError::InsertionId(insertion_id));
        }
        match clear.frame_id {
            Value::Blob(bytes) if bytes.len() == FRAME_ID_BYTES => {}
            _ => return Err(LeafError::FrameId),
        }
        let mut clear_bytes = Vec::with_capacity(64);
        for value in [
            &clear.frame_id,
            &clear.timestamp_ns,
            &clear.spirit_pid,
            &clear.boot_nonce,
            &clear.kind,
            &clear.origin,
        ] {
            value.write_typed(&mut clear_bytes);
        }
        let payload_len = match committed.payload_redacted {
            Value::Text(b) | Value::Blob(b) => b.len(),
            _ => 0,
        };
        let mut committed_bytes = Vec::with_capacity(payload_len + 128);
        for value in [
            &committed.from_spirit_id,
            &committed.to_spirit_id,
            &committed.capability_token,
            &committed.intent,
            &committed.correlation_id,
            &committed.payload_redacted,
        ] {
            value.write_typed(&mut committed_bytes);
        }
        Ok(Self {
            insertion_id,
            clear: clear_bytes,
            committed: committed_bytes,
        })
    }

    pub fn insertion_id(&self) -> i64 {
        self.insertion_id
    }

    fn id_bytes(&self) -> [u8; 8] {
        // Non-negative by construction.
        (self.insertion_id as u64).to_be_bytes()
    }

    /// The payload commitment `pc` for this row under `salt`.
    pub fn commitment(&self, salt: &Salt) -> Hash {
        let mut hasher = Sha256::new();
        hasher.update(COMMITMENT_TAG);
        hasher.update([0x00]);
        hasher.update(salt);
        hasher.update(&self.committed);
        hasher.finalize().into()
    }

    /// The leaf data `row_v1` for a commitment (118 bytes when `frame_id` is a 16-byte BLOB and
    /// the other five clear columns are INTEGER).
    pub fn row_v1(&self, commitment: &Hash) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + 8 + self.clear.len() + 32);
        out.extend_from_slice(ROW_TAG);
        out.extend_from_slice(&self.id_bytes());
        out.extend_from_slice(&self.clear);
        out.extend_from_slice(commitment);
        out
    }

    /// `SHA-256(0x00 || row_v1)`, hashed without building `row_v1`.
    pub fn leaf(&self, commitment: &Hash) -> Hash {
        let mut hasher = Sha256::new();
        hasher.update([0x00]);
        hasher.update(ROW_TAG);
        hasher.update(self.id_bytes());
        hasher.update(&self.clear);
        hasher.update(commitment);
        hasher.finalize().into()
    }
}

/// Why ids are missing from the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapReason {
    /// An expired registry row: the evidence is its `manifest_sha256`.
    ExpiredBeforeTree = 1,
    /// An id hole with no registry row: the evidence is 32 zero bytes.
    Unexplained = 2,
}

/// A gap leaf: ids `after_id + 1 ..= last_id` are not in the tree as rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gap {
    pub after_id: i64,
    pub last_id: i64,
    pub reason: GapReason,
    pub evidence: Hash,
}

impl Gap {
    /// # Errors
    /// `after_id` is negative or `last_id` is not above it.
    pub fn new(
        after_id: i64,
        last_id: i64,
        reason: GapReason,
        evidence: Hash,
    ) -> Result<Self, LeafError> {
        if after_id < 0 || last_id <= after_id {
            return Err(LeafError::GapRange { after_id, last_id });
        }
        Ok(Self {
            after_id,
            last_id,
            reason,
            evidence,
        })
    }

    /// `"MAOSGAP1" || u64be(after_id) || u64be(last_id) || u8(reason) || evidence(32)`: 57 bytes.
    pub fn leaf_data(&self) -> [u8; 57] {
        let mut out = [0u8; 57];
        out[..8].copy_from_slice(GAP_TAG);
        out[8..16].copy_from_slice(&(self.after_id as u64).to_be_bytes());
        out[16..24].copy_from_slice(&(self.last_id as u64).to_be_bytes());
        out[24] = self.reason as u8;
        out[25..].copy_from_slice(&self.evidence);
        out
    }

    pub fn leaf(&self) -> Hash {
        hash_leaf_data(&self.leaf_data())
    }
}
