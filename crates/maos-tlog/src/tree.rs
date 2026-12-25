//! RFC 6962 hashing (leaf `0x00`, node `0x01`) over SHA-256 and the frontier of the tree.
//!
//! The frontier is the compact range of a leaf prefix: one hash for every set bit of the size,
//! the largest subtree first. It is all the cycle keeps of the tree besides the roots of the
//! completed aligned 1,024-leaf subtrees (`tlog_node`): leaf hashes are not stored.

use sha2::{Digest, Sha256};

pub type Hash = [u8; 32];

/// log2 of the leaves under one stored node: `tlog_node` holds aligned subtrees of 1,024 leaves.
pub const NODE_HEIGHT: u32 = 10;

/// Root of the tree of zero leaves: SHA-256 of the empty string.
pub fn empty_root() -> Hash {
    Sha256::digest(b"").into()
}

/// `SHA-256(0x00 || leaf_data)`.
pub fn hash_leaf_data(leaf_data: &[u8]) -> Hash {
    let mut hasher = Sha256::new();
    hasher.update([0x00]);
    hasher.update(leaf_data);
    hasher.finalize().into()
}

/// `SHA-256(0x01 || left || right)`.
pub fn hash_node(left: &Hash, right: &Hash) -> Hash {
    let mut hasher = Sha256::new();
    hasher.update([0x01]);
    hasher.update(left);
    hasher.update(right);
    hasher.finalize().into()
}

/// The root of a completed aligned subtree of 1,024 leaves, which `tlog_node` keeps for ever.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompletedNode {
    /// Node `k` is the root of leaves `1024 k` to `1024 k + 1023`.
    pub node_index: u64,
    pub hash: Hash,
}

/// Why a frontier cannot be built or extended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrontierError {
    /// The stored bytes are not one 32-byte hash per set bit of the size.
    Length {
        size: u64,
        expected: usize,
        got: usize,
    },
    /// A subtree can only be appended where its first leaf position is a multiple of its size.
    Misaligned { size: u64, level: u32 },
    /// The tree would pass 2^64 leaves, or the level is out of range.
    Overflow,
}

impl std::fmt::Display for FrontierError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Length {
                size,
                expected,
                got,
            } => write!(
                f,
                "a frontier of size {size} holds {expected} bytes, found {got}"
            ),
            Self::Misaligned { size, level } => write!(
                f,
                "a subtree of 2^{level} leaves cannot start at leaf position {size}"
            ),
            Self::Overflow => f.write_str("the tree would exceed 2^64 leaves"),
        }
    }
}

impl std::error::Error for FrontierError {}

/// The compact range of the first `size` leaves.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Frontier {
    size: u64,
    /// One hash per set bit of `size`, the highest bit first.
    hashes: Vec<Hash>,
}

impl Frontier {
    pub fn new() -> Self {
        Self::default()
    }

    /// The leaf count.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Rebuild a frontier from the stored bytes: the hashes, highest bit first, concatenated.
    pub fn from_parts(size: u64, bytes: &[u8]) -> Result<Self, FrontierError> {
        let expected = size.count_ones() as usize * 32;
        if bytes.len() != expected {
            return Err(FrontierError::Length {
                size,
                expected,
                got: bytes.len(),
            });
        }
        // The length was checked above: no remainder.
        let (chunks, _) = bytes.as_chunks::<32>();
        let hashes = chunks.to_vec();
        Ok(Self { size, hashes })
    }

    /// The bytes `tlog_state.frontier` and `signed_frontier` hold. The size is stored beside
    /// them (`leaf_count`, `signed_size`), so it is not repeated here.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.hashes.concat()
    }

    /// Append one leaf hash. Returns the root of the aligned 1,024-leaf subtree this leaf
    /// completes, if it completes one.
    pub fn append_leaf(&mut self, leaf: Hash) -> Option<CompletedNode> {
        // A single leaf is always aligned and never overflows a tree below 2^64 leaves.
        self.append_node(0, leaf).ok().flatten()
    }

    /// Append the root of an aligned subtree of `2^level` leaves (an expired range's node, or a
    /// leaf at level 0). Returns the 1,024-leaf node this append completes, if any.
    pub fn append_node(
        &mut self,
        level: u32,
        hash: Hash,
    ) -> Result<Option<CompletedNode>, FrontierError> {
        if level >= 64 {
            return Err(FrontierError::Overflow);
        }
        let span = 1u64 << level;
        if self.size & (span - 1) != 0 {
            return Err(FrontierError::Misaligned {
                size: self.size,
                level,
            });
        }
        let new_size = self.size.checked_add(span).ok_or(FrontierError::Overflow)?;
        let mut node = hash;
        let mut height = level;
        let mut completed = None;
        let mut note_height = |height: u32, node: Hash| {
            if height == NODE_HEIGHT {
                completed = Some(CompletedNode {
                    node_index: (new_size >> NODE_HEIGHT) - 1,
                    hash: node,
                });
            }
        };
        note_height(height, node);
        // While the bit of this height is set, the hash on top of the stack is the left sibling.
        while self.size.checked_shr(height).unwrap_or(0) & 1 == 1 {
            let Some(left) = self.hashes.pop() else {
                return Err(FrontierError::Length {
                    size: self.size,
                    expected: self.size.count_ones() as usize * 32,
                    got: self.hashes.len() * 32,
                });
            };
            node = hash_node(&left, &node);
            height += 1;
            note_height(height, node);
        }
        self.hashes.push(node);
        self.size = new_size;
        Ok(completed)
    }

    /// The RFC 6962 root of the leaves appended so far.
    pub fn root(&self) -> Hash {
        let mut parts = self.hashes.iter().rev();
        match parts.next() {
            None => empty_root(),
            Some(last) => parts.fold(*last, |right, left| hash_node(left, &right)),
        }
    }
}

/// An aligned subtree of `size` leaves (a power of two) starting at leaf position `start`, a
/// multiple of `size`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlignedNode {
    pub start: u64,
    pub size: u64,
}

/// `encodings.tree.aligned_decomposition` of the leaf positions `start` (inclusive) to `end`
/// (exclusive): while `a < end`, take the largest power of two `s` with `a mod s == 0` and
/// `a + s <= end`. Range records, `nodes_sha256` and the expiry tiles are lists of these nodes.
pub fn aligned_decomposition(start: u64, end: u64) -> Vec<AlignedNode> {
    let mut out = Vec::new();
    let mut a = start;
    while a < end {
        let room = 1u64 << (63 - (end - a).leading_zeros());
        let size = if a == 0 {
            room
        } else {
            room.min(a & a.wrapping_neg())
        };
        out.push(AlignedNode { start: a, size });
        a += size;
    }
    out
}
