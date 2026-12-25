//! What the tree keeps of a range of leaves after its segment is expired (E36-REQ-38, -97, -146,
//! -147): the range's canonical aligned nodes, the exact tiles for every retained checkpoint size
//! inside it, the whole-range check against a signed root, and a proof source that rebuilds any
//! proof from stored data alone.
//!
//! Nothing here deletes a file or decides an expiry. The host (`maos-iac`) reads the rows of the
//! range and hands their leaf hashes in; this module hashes them, compares the root and keeps the
//! rows of `tlog_expired`. No lock is held while it hashes.
//!
//! Stored layout (the table layout is not frozen):
//! * `nodes`: records of `u64be(start) || u64be(size) || hash(32)`, in leaf order.
//! * `tiles`: for each retained size `m` in ascending order, `u64be(m) || u32be(count)` and then
//!   `count` node records: the tiles of `[range start, m)` followed by those of `[m, range end)`.

use std::cell::RefCell;
use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

use crate::error::CycleError;
use crate::proof::{mth, split, NodeSource};
use crate::receipt::hex;
use crate::schema::SALT_ROW_BYTES;
use crate::store::{charge_row, release_row, LeafSource, SHRED_ROW_BYTES, UNRECEIPTED_ROW_BYTES};
use crate::tree::{aligned_decomposition, hash_node, Hash, NODE_HEIGHT};

/// Domain prefix of an expiry receipt (`evidence_subkey.domain_prefixes.receipt`).
pub const EXPIRY_PREFIX: &str = "maos.receipt.expiry.v1\n";

const RECORD: usize = 8 + 8 + 32;

/// An aligned subtree of an expired range with its hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RangeNode {
    pub start: u64,
    pub size: u64,
    pub hash: Hash,
}

pub fn encode_nodes(nodes: &[RangeNode]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nodes.len() * RECORD);
    for node in nodes {
        out.extend_from_slice(&node.start.to_be_bytes());
        out.extend_from_slice(&node.size.to_be_bytes());
        out.extend_from_slice(&node.hash);
    }
    out
}

fn corrupt(what: &str) -> CycleError {
    CycleError::Corrupt(format!("tlog_expired {what}"))
}

pub fn decode_nodes(bytes: &[u8]) -> Result<Vec<RangeNode>, CycleError> {
    let (records, rest) = bytes.as_chunks::<RECORD>();
    if !rest.is_empty() {
        return Err(corrupt("nodes are not whole records"));
    }
    records
        .iter()
        .map(|record| {
            let word = |at: usize| u64::from_be_bytes(std::array::from_fn(|i| record[at + i]));
            let hash: Hash = std::array::from_fn(|i| record[16 + i]);
            Ok(RangeNode {
                start: word(0),
                size: word(8),
                hash,
            })
        })
        .collect()
}

pub fn encode_tiles(tiles: &[(u64, Vec<RangeNode>)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (m, nodes) in tiles {
        out.extend_from_slice(&m.to_be_bytes());
        out.extend_from_slice(&u32::try_from(nodes.len()).unwrap_or(u32::MAX).to_be_bytes());
        out.extend_from_slice(&encode_nodes(nodes));
    }
    out
}

pub fn decode_tiles(bytes: &[u8]) -> Result<Vec<(u64, Vec<RangeNode>)>, CycleError> {
    let mut out = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let (head, tail) = rest
            .split_at_checked(12)
            .ok_or_else(|| corrupt("tiles end inside a header"))?;
        let m = u64::from_be_bytes(std::array::from_fn(|i| head[i]));
        let count = u32::from_be_bytes(std::array::from_fn(|i| head[8 + i])) as usize;
        let length = count
            .checked_mul(RECORD)
            .ok_or_else(|| corrupt("tiles count overflows"))?;
        let (body, tail) = tail
            .split_at_checked(length)
            .ok_or_else(|| corrupt("tiles end inside a node list"))?;
        out.push((m, decode_nodes(body)?));
        rest = tail;
    }
    Ok(out)
}

/// `receipts.digests.nodes_sha256`: SHA-256 over `u64be(size) || hash` for each node in leaf order.
pub fn nodes_sha256(nodes: &[RangeNode]) -> Hash {
    let mut hasher = Sha256::new();
    for node in nodes {
        hasher.update(node.size.to_be_bytes());
        hasher.update(node.hash);
    }
    hasher.finalize().into()
}

/// What an expiry receipt binds (E36-REQ-97).
#[derive(Debug, Clone, Copy)]
pub struct ExpiryReceipt<'a> {
    pub log_id: &'a [u8; 16],
    pub seq: u64,
    pub after_id: i64,
    pub first_id: i64,
    pub last_id: i64,
    pub row_count: u64,
    pub leaf_index: u64,
    pub leaf_count: u64,
    pub manifest_sha256: &'a Hash,
    pub nodes_sha256: &'a Hash,
    pub keep_days: u64,
    pub now_ns: u64,
    pub signed_at_size: u64,
}

impl ExpiryReceipt<'_> {
    /// The exact message text that is signed (`receipts.messages.expiry`).
    pub fn body(&self) -> String {
        format!(
            "{EXPIRY_PREFIX}log_id={}\nseq={}\nafter_id={}\nfirst_id={}\nlast_id={}\n\
             row_count={}\nleaf_index={}\nleaf_count={}\nmanifest_sha256={}\nnodes_sha256={}\n\
             keep_days={}\nnow_ns={}\nsigned_at_size={}\n",
            hex(self.log_id),
            self.seq,
            self.after_id,
            self.first_id,
            self.last_id,
            self.row_count,
            self.leaf_index,
            self.leaf_count,
            hex(self.manifest_sha256),
            hex(self.nodes_sha256),
            self.keep_days,
            self.now_ns,
            self.signed_at_size,
        )
    }
}

/// The leaf hashes of one range held in memory, with the aligned nodes and tiles built from them.
pub struct RangeTree {
    start: u64,
    leaves: Vec<Hash>,
    /// Aligned nodes of at least 16 leaves already hashed: the tiles of many retained sizes share
    /// the same large subtrees.
    cache: RefCell<HashMap<(u64, u64), Hash>>,
}

impl RangeTree {
    pub fn new(start: u64, leaves: Vec<Hash>) -> Self {
        Self {
            start,
            leaves,
            cache: RefCell::new(HashMap::new()),
        }
    }

    pub fn start(&self) -> u64 {
        self.start
    }

    pub fn end(&self) -> u64 {
        self.start + self.leaves.len() as u64
    }

    fn contains(&self, start: u64, len: u64) -> bool {
        start >= self.start && start.checked_add(len).is_some_and(|end| end <= self.end())
    }

    /// `MTH` of the leaves `start .. start + len`, which must lie inside the range.
    fn subtree(&self, start: u64, len: u64) -> Hash {
        if len == 1 {
            return self.leaves[(start - self.start) as usize];
        }
        let cacheable = len.is_power_of_two() && len >= 16 && start.is_multiple_of(len);
        if cacheable {
            if let Some(hash) = self.cache.borrow().get(&(start, len)) {
                return *hash;
            }
        }
        let k = split(len);
        let hash = hash_node(&self.subtree(start, k), &self.subtree(start + k, len - k));
        if cacheable {
            self.cache.borrow_mut().insert((start, len), hash);
        }
        hash
    }

    fn nodes_of(&self, from: u64, to: u64) -> Vec<RangeNode> {
        aligned_decomposition(from, to)
            .into_iter()
            .map(|node| RangeNode {
                start: node.start,
                size: node.size,
                hash: self.subtree(node.start, node.size),
            })
            .collect()
    }

    /// The range's canonical maximal aligned nodes (`encodings.tree.aligned_decomposition`).
    pub fn nodes(&self) -> Vec<RangeNode> {
        self.nodes_of(self.start, self.end())
    }

    /// The exact tiles for a retained size `m` inside the range: the canonical maximal aligned
    /// nodes of `[start, m)` and then of `[m, end)`, with no cap.
    pub fn tiles(&self, m: u64) -> Vec<RangeNode> {
        let mut tiles = self.nodes_of(self.start, m);
        tiles.extend(self.nodes_of(m, self.end()));
        tiles
    }
}

/// The stored nodes and tiles of one expired range.
struct Material {
    start: u64,
    end: u64,
    nodes: HashMap<(u64, u64), Hash>,
}

impl Material {
    fn overlaps(&self, start: u64, end: u64) -> bool {
        start < self.end && self.start < end
    }
}

/// The ranges whose nodes and tiles are stored (state `receipted` or later), except `skip_seq`.
///
/// A range that starts and ends on a 1,024-leaf boundary is served by `tlog_node` alone, so a
/// verification (`ragged_only`) leaves its blobs on disk; a consumer that rebuilds a head inside
/// such a range loads everything.
fn load_materials(
    conn: &Connection,
    skip_seq: Option<i64>,
    ragged_only: bool,
) -> Result<Vec<Material>, CycleError> {
    let mut statement = conn.prepare(
        "SELECT leaf_index, leaf_count, nodes, tiles FROM tlog_expired
         WHERE state IN ('receipted', 'unlinking', 'done') AND nodes IS NOT NULL
           AND seq IS NOT ?1
           AND (?2 = 0 OR leaf_index % 1024 != 0 OR (leaf_index + leaf_count) % 1024 != 0)
         ORDER BY leaf_index",
    )?;
    let mut rows = statement.query(params![skip_seq, i64::from(ragged_only)])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let start = u64::try_from(row.get::<_, i64>(0)?).map_err(|_| corrupt("leaf_index"))?;
        let count = u64::try_from(row.get::<_, i64>(1)?).map_err(|_| corrupt("leaf_count"))?;
        let nodes: Vec<u8> = row.get(2)?;
        let tiles: Option<Vec<u8>> = row.get(3)?;
        let mut map = HashMap::new();
        for node in decode_nodes(&nodes)? {
            map.insert((node.start, node.size), node.hash);
        }
        for (_, tiles) in decode_tiles(tiles.as_deref().unwrap_or_default())? {
            for node in tiles {
                // A node stored twice (as a range node and in a tile) must agree: one of the two
                // was damaged otherwise, and the range must not verify on the copy that fits.
                if map
                    .insert((node.start, node.size), node.hash)
                    .is_some_and(|had| had != node.hash)
                {
                    return Err(corrupt("a node differs between the range nodes and a tile"));
                }
            }
        }
        out.push(Material {
            start,
            end: start + count,
            nodes: map,
        });
    }
    Ok(out)
}

/// Subtree hashes for proofs over a tree some of whose ranges are expired: completed 1,024-leaf
/// blocks from `tlog_node`, expired ranges from their stored nodes and tiles, everything else from
/// the leaves `L` supplies (rows of the log that still exist). While a range is being verified its
/// leaves are held in memory and the blocks that touch it are recomputed, never read.
pub struct ExpiredNodes<'a, L> {
    conn: &'a Connection,
    outside: L,
    materials: Vec<Material>,
    range: Option<&'a RangeTree>,
}

impl<'a, L: LeafSource> ExpiredNodes<'a, L> {
    /// A source over what the store keeps: for a consumer that rebuilds a proof.
    pub fn load(conn: &'a Connection, outside: L) -> Result<Self, CycleError> {
        Ok(Self {
            conn,
            outside,
            materials: load_materials(conn, None, false)?,
            range: None,
        })
    }

    fn verifying(
        conn: &'a Connection,
        outside: L,
        range: &'a RangeTree,
        seq: i64,
    ) -> Result<Self, CycleError> {
        Ok(Self {
            conn,
            outside,
            materials: load_materials(conn, Some(seq), true)?,
            range: Some(range),
        })
    }

    fn stored(&self, start: u64, len: u64) -> Option<Hash> {
        self.materials
            .iter()
            .find(|m| m.start <= start && start < m.end)
            .and_then(|m| m.nodes.get(&(start, len)).copied())
    }

    fn touches_expired(&self, start: u64, end: u64) -> bool {
        self.materials.iter().any(|m| m.overlaps(start, end))
            || self
                .range
                .is_some_and(|r| start < r.end() && r.start() < end)
    }

    fn stored_block(&self, block: u64) -> Result<Option<Hash>, CycleError> {
        let found: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT hash FROM tlog_node WHERE node_index = ?1",
                [i64::try_from(block).map_err(|e| CycleError::Corrupt(e.to_string()))?],
                |row| row.get(0),
            )
            .optional()?;
        found
            .map(|bytes| {
                Hash::try_from(bytes.as_slice())
                    .map_err(|_| CycleError::Corrupt("tlog_node hash is not 32 bytes".into()))
            })
            .transpose()
    }
}

impl<L: LeafSource> NodeSource for ExpiredNodes<'_, L> {
    type Error = CycleError;

    fn subtree(&self, start: u64, len: u64) -> Result<Hash, CycleError> {
        let block = 1u64 << NODE_HEIGHT;
        let end = start + len;
        if let Some(range) = self.range {
            if range.contains(start, len) {
                return Ok(range.subtree(start, len));
            }
        }
        let perfect = len.is_power_of_two() && start.is_multiple_of(len);
        let on_range = self
            .range
            .is_some_and(|r| start < r.end() && r.start() < end);
        if len == block && perfect && !on_range {
            if let Some(hash) = self.stored_block(start / block)? {
                return Ok(hash);
            }
        }
        if perfect {
            if let Some(hash) = self.stored(start, len) {
                return Ok(hash);
            }
        }
        if len <= block && !self.touches_expired(start, end) {
            let leaves = self.outside.leaf_hashes(start, len)?;
            if u64::try_from(leaves.len()).ok() != Some(len) {
                return Err(CycleError::Host(format!(
                    "the leaf source returned {} hashes for {len}",
                    leaves.len()
                )));
            }
            return Ok(mth(&leaves));
        }
        if len == 1 {
            return Err(CycleError::Corrupt(format!(
                "leaf {start} lies in an expired range whose stored nodes do not name it"
            )));
        }
        let k = split(len);
        Ok(hash_node(
            &self.subtree(start, k)?,
            &self.subtree(start + k, len - k)?,
        ))
    }
}

/// What a range that verified keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    pub nodes: Vec<RangeNode>,
    /// `(m, tiles)` for each retained checkpoint size `m` strictly inside the range.
    pub tiles: Vec<(u64, Vec<RangeNode>)>,
}

/// The first checkpoint at or above `size`: the smallest covering signed head.
pub fn covering_head(conn: &Connection, size: u64) -> Result<Option<(u64, Hash)>, CycleError> {
    let found: Option<(i64, Vec<u8>)> = conn
        .query_row(
            "SELECT size, root FROM tlog_checkpoint WHERE size >= ?1 ORDER BY size LIMIT 1",
            [i64::try_from(size).map_err(|e| CycleError::Corrupt(e.to_string()))?],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    found
        .map(|(size, root)| {
            Ok((
                u64::try_from(size).map_err(|_| corrupt("checkpoint size"))?,
                Hash::try_from(root.as_slice()).map_err(|_| {
                    CycleError::Corrupt("tlog_checkpoint root is not 32 bytes".into())
                })?,
            ))
        })
        .transpose()
}

/// The retained checkpoint sizes strictly inside `(start, end)`.
fn retained_inside(conn: &Connection, start: u64, end: u64) -> Result<Vec<u64>, CycleError> {
    let mut statement = conn
        .prepare("SELECT size FROM tlog_checkpoint WHERE size > ?1 AND size < ?2 ORDER BY size")?;
    let sizes = statement
        .query_map(params![start as i64, end as i64], |row| {
            row.get::<_, i64>(0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    sizes
        .into_iter()
        .map(|size| u64::try_from(size).map_err(|_| corrupt("checkpoint size")))
        .collect()
}

/// Verify a range against the covering signed head (E36-REQ-146): every completed 1,024-leaf block
/// the range touches must equal the stored `tlog_node` once recomputed from the range's leaves, and
/// the root of the first `head.0` leaves, built from the recomputed leaves, the stored blocks, the
/// nodes and tiles of earlier expiries and the leaves `outside` supplies, must equal `head.1`.
/// `Ok(Err(why))` is a mismatch: nothing may be deleted. `Corrupt` from the sources counts as one.
pub fn verify_range<L: LeafSource>(
    conn: &Connection,
    tree: &RangeTree,
    seq: i64,
    leaf_count: u64,
    head: (u64, Hash),
    outside: L,
) -> Result<Result<Verified, String>, CycleError> {
    let source = match ExpiredNodes::verifying(conn, outside, tree, seq) {
        Ok(source) => source,
        Err(CycleError::Corrupt(why)) => return Ok(Err(why)),
        Err(other) => return Err(other),
    };
    let checked = (|| -> Result<Result<(), String>, CycleError> {
        let block = 1u64 << NODE_HEIGHT;
        for index in (tree.start() >> NODE_HEIGHT)..=((tree.end() - 1) >> NODE_HEIGHT) {
            if (index + 1) * block > leaf_count {
                break;
            }
            let recomputed = source.subtree(index * block, block)?;
            if source.stored_block(index)? != Some(recomputed) {
                return Ok(Err(format!(
                    "tlog_node {index} differs from the node recomputed from the rows"
                )));
            }
        }
        let root = source.subtree(0, head.0)?;
        if root != head.1 {
            return Ok(Err(format!(
                "the root of the first {} leaves rebuilt from the rows is not the signed root",
                head.0
            )));
        }
        Ok(Ok(()))
    })();
    match checked {
        Ok(Ok(())) => {}
        Ok(Err(why)) => return Ok(Err(why)),
        Err(CycleError::Corrupt(why)) => return Ok(Err(why)),
        Err(other) => return Err(other),
    }
    let tiles = retained_inside(conn, tree.start(), tree.end())?
        .into_iter()
        .map(|m| (m, tree.tiles(m)))
        .collect();
    Ok(Ok(Verified {
        nodes: tree.nodes(),
        tiles,
    }))
}

// ── the rows of `tlog_expired` ────────────────────────────────────────────────────────────────

/// `tlog_expired.state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ExpiryState {
    Prepared,
    Receipted,
    Unlinking,
    Done,
}

impl ExpiryState {
    pub fn word(self) -> &'static str {
        match self {
            Self::Prepared => "prepared",
            Self::Receipted => "receipted",
            Self::Unlinking => "unlinking",
            Self::Done => "done",
        }
    }

    fn parse(word: &str) -> Result<Self, CycleError> {
        Ok(match word {
            "prepared" => Self::Prepared,
            "receipted" => Self::Receipted,
            "unlinking" => Self::Unlinking,
            "done" => Self::Done,
            other => return Err(corrupt(&format!("state {other:?}"))),
        })
    }
}

/// One `tlog_expired` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpiredRow {
    pub seq: i64,
    pub leaf_index: u64,
    pub leaf_count: u64,
    pub first_id: i64,
    pub last_id: i64,
    pub after_id: i64,
    pub nodes: Option<Vec<u8>>,
    pub tiles: Option<Vec<u8>>,
    /// The `receipts.jsonl` line of the signed expiry receipt.
    pub receipt: Option<String>,
    pub state: ExpiryState,
}

/// `(seq, state)` of every expiry, without the blobs: what a pass needs to find unfinished work.
pub fn read_expired_index(conn: &Connection) -> Result<Vec<(i64, ExpiryState)>, CycleError> {
    let mut statement = conn.prepare("SELECT seq, state FROM tlog_expired ORDER BY seq")?;
    let rows = statement.query_map([], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;
    rows.map(|row| {
        let (seq, state) = row?;
        Ok((seq, ExpiryState::parse(&state)?))
    })
    .collect()
}

/// One expiry with its blobs.
pub fn read_expired_one(conn: &Connection, seq: i64) -> Result<Option<ExpiredRow>, CycleError> {
    let mut statement = conn.prepare(
        "SELECT seq, leaf_index, leaf_count, first_id, last_id, after_id, nodes, tiles, receipt, state
         FROM tlog_expired WHERE seq = ?1",
    )?;
    let mut rows = statement.query([seq])?;
    let mut out = None;
    if let Some(row) = rows.next()? {
        let receipt: Option<Vec<u8>> = row.get(8)?;
        out = Some(ExpiredRow {
            seq: row.get(0)?,
            leaf_index: u64::try_from(row.get::<_, i64>(1)?).map_err(|_| corrupt("leaf_index"))?,
            leaf_count: u64::try_from(row.get::<_, i64>(2)?).map_err(|_| corrupt("leaf_count"))?,
            first_id: row.get(3)?,
            last_id: row.get(4)?,
            after_id: row.get(5)?,
            nodes: row.get(6)?,
            tiles: row.get(7)?,
            receipt: receipt
                .map(String::from_utf8)
                .transpose()
                .map_err(|_| corrupt("receipt is not text"))?,
            state: ExpiryState::parse(&row.get::<_, String>(9)?)?,
        });
    }
    Ok(out)
}

fn row_bytes(nodes: usize, tiles: usize, receipt: usize) -> i64 {
    // seq, leaf_index, leaf_count, first_id, last_id, after_id, the three blobs and the state word.
    let total = 6 * 8 + nodes + tiles + receipt + 9;
    i64::try_from(total).unwrap_or(i64::MAX / 4)
}

/// Start an expiry: the row in state `prepared`, with no nodes yet. Call it in a write transaction.
pub fn insert_prepared(
    conn: &Connection,
    seq: i64,
    leaf_index: u64,
    leaf_count: u64,
    ids: (i64, i64, i64),
) -> Result<(), CycleError> {
    conn.execute(
        "INSERT INTO tlog_expired (seq, leaf_index, leaf_count, first_id, last_id, after_id, state)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'prepared')",
        params![
            seq,
            leaf_index as i64,
            leaf_count as i64,
            ids.0,
            ids.1,
            ids.2
        ],
    )?;
    charge_row(conn, row_bytes(0, 0, 0))
}

/// Remove a `prepared` row that never reached its receipt (the expiry was stopped or undone).
pub fn delete_prepared(conn: &Connection, seq: i64) -> Result<(), CycleError> {
    let removed = conn.execute(
        "DELETE FROM tlog_expired WHERE seq = ?1 AND state = 'prepared'",
        [seq],
    )?;
    if removed == 1 {
        release_row(conn, row_bytes(0, 0, 0))?;
    }
    Ok(())
}

/// The authorisation: nodes, tiles and the signed receipt stored with the state `receipted`, and
/// the receipt line also kept in `tlog_receipt` (`kind = 'expiry'`, `key = seq`, `seq = 1`) where
/// an exporter reads every receipt. Call it in the authorising transaction.
pub fn store_receipt(
    conn: &Connection,
    seq: i64,
    nodes: &[u8],
    tiles: &[u8],
    receipt_line: &str,
) -> Result<(), CycleError> {
    let changed = conn.execute(
        "UPDATE tlog_expired SET nodes = ?2, tiles = ?3, receipt = ?4, state = 'receipted'
         WHERE seq = ?1 AND state = 'prepared'",
        params![seq, nodes, tiles, receipt_line.as_bytes()],
    )?;
    if changed != 1 {
        return Err(corrupt("has no prepared row to authorise"));
    }
    let added = row_bytes(nodes.len(), tiles.len(), receipt_line.len()) - row_bytes(0, 0, 0);
    adjust_by(conn, added)?;
    conn.execute(
        "INSERT INTO tlog_receipt (kind, key, seq, body) VALUES ('expiry', ?1, 1, ?2)",
        params![seq, receipt_line],
    )?;
    charge_row(conn, 6 + 8 + 8 + receipt_line.len() as i64)
}

fn adjust_by(conn: &Connection, bytes: i64) -> Result<(), CycleError> {
    let changed = conn.execute(
        "UPDATE tlog_state SET store_bytes = max(0, coalesce(store_bytes, 0) + ?1) WHERE id = 1",
        [bytes],
    )?;
    if changed == 1 {
        Ok(())
    } else {
        Err(CycleError::StateAbsent)
    }
}

/// Move a stored expiry to `state`. States only move forward.
pub fn set_state(conn: &Connection, seq: i64, state: ExpiryState) -> Result<(), CycleError> {
    let changed = conn.execute(
        "UPDATE tlog_expired SET state = ?2 WHERE seq = ?1",
        params![seq, state.word()],
    )?;
    if changed == 1 {
        Ok(())
    } else {
        Err(corrupt("row is missing"))
    }
}

/// What the done transaction deletes: the salts, shred rows and scrub receipts of the ids of the
/// range, with their bytes taken off the counter (E36-REQ-167). Their leaves live on in the nodes.
pub fn release_range(conn: &Connection, first_id: i64, last_id: i64) -> Result<(), CycleError> {
    let salts = conn.execute(
        "DELETE FROM tlog_salt WHERE insertion_id BETWEEN ?1 AND ?2",
        [first_id, last_id],
    )?;
    let shreds = conn.execute(
        "DELETE FROM tlog_shred WHERE insertion_id BETWEEN ?1 AND ?2",
        [first_id, last_id],
    )?;
    let mut lengths = Vec::new();
    {
        let mut statement = conn.prepare(
            "SELECT length(body) FROM tlog_receipt
             WHERE kind = 'scrub' AND key BETWEEN ?1 AND ?2",
        )?;
        let found = statement.query_map([first_id, last_id], |row| row.get::<_, i64>(0))?;
        for length in found {
            lengths.push(length?);
        }
    }
    conn.execute(
        "DELETE FROM tlog_receipt WHERE kind = 'scrub' AND key BETWEEN ?1 AND ?2",
        [first_id, last_id],
    )?;
    // The unsigned hints of keyless scrubs name rows that no longer exist.
    let hints = conn.execute(
        "DELETE FROM tlog_unreceipted WHERE insertion_id BETWEEN ?1 AND ?2",
        [first_id, last_id],
    )?;
    for _ in 0..hints {
        release_row(conn, UNRECEIPTED_ROW_BYTES)?;
    }
    for _ in 0..salts {
        release_row(conn, SALT_ROW_BYTES)?;
    }
    for _ in 0..shreds {
        release_row(conn, SHRED_ROW_BYTES)?;
    }
    for length in lengths {
        release_row(conn, 5 + 8 + 8 + length)?;
    }
    Ok(())
}
