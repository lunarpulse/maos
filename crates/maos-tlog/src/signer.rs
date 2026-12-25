//! The signer seam. The Host installs an implementation that holds the evidence subkey; this
//! crate never sees a private key and does not depend on the crate that derives it.

use crate::tree::Hash;

/// What a signature is for. The evidence subkey signs exactly these three (`evidence_subkey.signs`);
/// the implementation checks that the message carries the purpose's domain prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose<'a> {
    /// A checkpoint note. The message is the note text; its first line is the origin.
    Note { origin: &'a str },
    /// A receipt of the given type (`scrub`, `expiry`, `backfill` or `resume`).
    Receipt { kind: &'a str },
    /// The bundle index.
    Index,
}

/// One signing key's signature over a message: the raw public key and the 64 signature bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeySignature {
    pub public_key: [u8; 32],
    pub signature: [u8; 64],
}

/// A head the store accepted, handed to [`Signer::persist_state`].
#[derive(Debug, Clone, Copy)]
pub struct SignedHead<'a> {
    pub log_id: &'a [u8; 16],
    /// The leaf count, never an insertion id.
    pub size: u64,
    pub root: &'a Hash,
    /// `Frontier::to_bytes` at `size`: what the signer file records as `frontier_at_last_size`.
    pub frontier: &'a [u8],
}

pub trait Signer {
    /// Sign `message` for `purpose` with every key that is active for it. One entry per key; an
    /// empty list is an error, never a head without a signature.
    ///
    /// Called with no lock and no transaction held: signing may take as long as it takes.
    fn sign(&self, purpose: Purpose<'_>, message: &[u8]) -> Result<Vec<KeySignature>, String>;

    /// Record `head` in the signer state file (outside the log database). Called after the
    /// transaction that stored the head committed, with no lock held, so a kill in between
    /// leaves the database ahead of the file, which is the normal case of `signer_state`.
    fn persist_state(&self, head: &SignedHead<'_>) -> Result<(), String>;
}
