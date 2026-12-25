//! RFC 9162 inclusion and consistency proofs over the RFC 6962 tree.
//!
//! A proof is built from the hashes of subtrees `MTH(D[start .. start + len])`. Where those
//! hashes come from is the caller's business ([`NodeSource`]): the stored 1,024-leaf nodes plus
//! rows for a live log, the leaf hashes themselves for a small tree.

use crate::tree::{empty_root, hash_node, Hash};

/// Subtree hashes of the tree a proof is built over.
pub trait NodeSource {
    type Error;

    /// `MTH` of the leaves `start .. start + len` (`len >= 1`), which need not be a power of two.
    fn subtree(&self, start: u64, len: u64) -> Result<Hash, Self::Error>;
}

/// Why a proof could not be built.
#[derive(Debug, PartialEq, Eq)]
pub enum ProofError<E> {
    /// The index is not below the size, or the first size is above the second.
    Range,
    Source(E),
}

/// A request outside the leaves a [`LeafHashes`] holds.
#[derive(Debug, PartialEq, Eq)]
pub struct OutOfRange;

/// The leaf hashes of a whole (small) tree, held in memory.
pub struct LeafHashes<'a>(pub &'a [Hash]);

impl NodeSource for LeafHashes<'_> {
    type Error = OutOfRange;

    fn subtree(&self, start: u64, len: u64) -> Result<Hash, OutOfRange> {
        let start = usize::try_from(start).map_err(|_| OutOfRange)?;
        let end = start
            .checked_add(usize::try_from(len).map_err(|_| OutOfRange)?)
            .ok_or(OutOfRange)?;
        let leaves = self.0.get(start..end).ok_or(OutOfRange)?;
        Ok(mth(leaves))
    }
}

/// `MTH` over leaf hashes (RFC 6962 section 2.1).
pub fn mth(leaves: &[Hash]) -> Hash {
    match leaves {
        [] => empty_root(),
        [only] => *only,
        _ => {
            let k = split(leaves.len() as u64) as usize;
            hash_node(&mth(&leaves[..k]), &mth(&leaves[k..]))
        }
    }
}

/// The largest power of two strictly below `n` (`n >= 2`).
pub(crate) fn split(n: u64) -> u64 {
    1u64 << (63 - (n - 1).leading_zeros())
}

/// The audit path of leaf `index` in the tree of the first `size` leaves.
pub fn inclusion_proof<S: NodeSource>(
    source: &S,
    index: u64,
    size: u64,
) -> Result<Vec<Hash>, ProofError<S::Error>> {
    if index >= size {
        return Err(ProofError::Range);
    }
    let mut path = Vec::new();
    inclusion_into(source, index, 0, size, &mut path)?;
    Ok(path)
}

fn inclusion_into<S: NodeSource>(
    source: &S,
    m: u64,
    start: u64,
    n: u64,
    out: &mut Vec<Hash>,
) -> Result<(), ProofError<S::Error>> {
    if n == 1 {
        return Ok(());
    }
    let k = split(n);
    if m < k {
        inclusion_into(source, m, start, k, out)?;
        out.push(
            source
                .subtree(start + k, n - k)
                .map_err(ProofError::Source)?,
        );
    } else {
        inclusion_into(source, m - k, start + k, n - k, out)?;
        out.push(source.subtree(start, k).map_err(ProofError::Source)?);
    }
    Ok(())
}

/// The proof that the tree of the first `first` leaves is a prefix of the tree of the first
/// `second` leaves. Empty when `first` is 0 or equals `second`.
pub fn consistency_proof<S: NodeSource>(
    source: &S,
    first: u64,
    second: u64,
) -> Result<Vec<Hash>, ProofError<S::Error>> {
    if first > second {
        return Err(ProofError::Range);
    }
    let mut out = Vec::new();
    if first != 0 && first != second {
        consistency_into(source, first, 0, second, true, &mut out)?;
    }
    Ok(out)
}

fn consistency_into<S: NodeSource>(
    source: &S,
    m: u64,
    start: u64,
    n: u64,
    on_left_edge: bool,
    out: &mut Vec<Hash>,
) -> Result<(), ProofError<S::Error>> {
    if m == n {
        if !on_left_edge {
            out.push(source.subtree(start, n).map_err(ProofError::Source)?);
        }
        return Ok(());
    }
    let k = split(n);
    if m <= k {
        consistency_into(source, m, start, k, on_left_edge, out)?;
        out.push(
            source
                .subtree(start + k, n - k)
                .map_err(ProofError::Source)?,
        );
    } else {
        consistency_into(source, m - k, start + k, n - k, false, out)?;
        out.push(source.subtree(start, k).map_err(ProofError::Source)?);
    }
    Ok(())
}

/// RFC 9162 section 2.1.3.2: does `path` bind `leaf_hash` at `index` to `root` for a tree of
/// `size` leaves?
pub fn verify_inclusion(
    index: u64,
    size: u64,
    leaf_hash: &Hash,
    path: &[Hash],
    root: &Hash,
) -> bool {
    if index >= size {
        return false;
    }
    let (mut fnode, mut snode) = (index, size - 1);
    let mut r = *leaf_hash;
    for p in path {
        if snode == 0 {
            return false;
        }
        if fnode & 1 == 1 || fnode == snode {
            r = hash_node(p, &r);
            if fnode & 1 == 0 {
                while fnode & 1 == 0 && fnode != 0 {
                    fnode >>= 1;
                    snode >>= 1;
                }
            }
        } else {
            r = hash_node(&r, p);
        }
        fnode >>= 1;
        snode >>= 1;
    }
    snode == 0 && r == *root
}

/// RFC 9162 section 2.1.4.2: is the tree of `first` leaves with root `first_root` a prefix of
/// the tree of `second` leaves with root `second_root`? A tree of zero leaves is a prefix of
/// every tree and needs an empty proof and the empty root.
pub fn verify_consistency(
    first: u64,
    second: u64,
    first_root: &Hash,
    second_root: &Hash,
    proof: &[Hash],
) -> bool {
    if first > second {
        return false;
    }
    if first == second {
        return proof.is_empty() && first_root == second_root;
    }
    if first == 0 {
        return proof.is_empty() && *first_root == empty_root();
    }
    let mut nodes: Vec<Hash> = Vec::with_capacity(proof.len() + 1);
    if first.is_power_of_two() {
        nodes.push(*first_root);
    }
    nodes.extend_from_slice(proof);
    let Some((head, rest)) = nodes.split_first() else {
        return false;
    };
    let (mut fnode, mut snode) = (first - 1, second - 1);
    while fnode & 1 == 1 {
        fnode >>= 1;
        snode >>= 1;
    }
    let (mut fr, mut sr) = (*head, *head);
    for c in rest {
        if snode == 0 {
            return false;
        }
        if fnode & 1 == 1 || fnode == snode {
            fr = hash_node(c, &fr);
            sr = hash_node(c, &sr);
            if fnode & 1 == 0 {
                while fnode & 1 == 0 && fnode != 0 {
                    fnode >>= 1;
                    snode >>= 1;
                }
            }
        } else {
            sr = hash_node(&sr, c);
        }
        fnode >>= 1;
        snode >>= 1;
    }
    fr == *first_root && sr == *second_root && snode == 0
}
