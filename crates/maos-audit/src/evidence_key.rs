//! Story 36.2-C (E36-REQ-111; contract `evidence_subkey`) — the evidence key.
//!
//! The Host signs checkpoint notes, receipts and the bundle index with a key derived from the
//! audit seed, distinct from the base key that signs segment manifests and bundles. The evidence
//! seed is `HKDF-SHA-256(IKM = the 32-byte seed, salt = absent, info = "maos.evidence.v1", L = 32)`;
//! with no salt RFC 5869 uses 32 zero bytes. The key pair is RFC 8032 key generation from that
//! seed. When the Host has a region the input seed is the region-derived signing seed, the same
//! one that signs manifests.

use ed25519_dalek::SigningKey;
use hkdf::Hkdf;
use sha2::Sha256;

use crate::signature::{
    key_id, Algorithm, KeyUse, PinnedKey, Purpose, SignatureEntry, SignatureError, SignatureList,
};

/// The HKDF info text: the 16 ASCII bytes `maos.evidence.v1`.
pub const EVIDENCE_INFO: &[u8; 16] = b"maos.evidence.v1";

/// The evidence seed derived from a signing seed.
pub fn evidence_seed(signing_seed: &[u8; 32]) -> Result<[u8; 32], SignatureError> {
    let hkdf = Hkdf::<Sha256>::new(None, signing_seed);
    let mut seed = [0u8; 32];
    hkdf.expand(EVIDENCE_INFO, &mut seed)
        .map_err(|e| SignatureError::Key(format!("evidence seed derivation: {e}")))?;
    Ok(seed)
}

/// The key that signs notes, receipts and the bundle index. It never signs a manifest.
pub struct EvidenceKey {
    signing: SigningKey,
}

impl std::fmt::Debug for EvidenceKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EvidenceKey")
            .field("key_id", &self.key_id())
            .finish_non_exhaustive()
    }
}

impl EvidenceKey {
    /// From the seed that signs manifests (the base audit seed, or the region-derived signing
    /// seed when the Host has a region).
    pub fn derive(signing_seed: &[u8; 32]) -> Result<Self, SignatureError> {
        Ok(Self {
            signing: SigningKey::from_bytes(&evidence_seed(signing_seed)?),
        })
    }

    /// From the operator audit seed and the Host's region tag, the way manifests pick their key.
    pub fn for_host(audit_seed: &[u8; 32], region: Option<&str>) -> Result<Self, SignatureError> {
        let signing_seed = crate::segment::signing_seed(audit_seed, region)
            .map_err(|e| SignatureError::Key(e.to_string()))?;
        Self::derive(&signing_seed)
    }

    pub fn signing_key(&self) -> &SigningKey {
        &self.signing
    }

    pub fn public_key(&self) -> [u8; 32] {
        self.signing.verifying_key().to_bytes()
    }

    pub fn key_id(&self) -> String {
        key_id(Algorithm::Ed25519, &self.public_key())
    }

    /// The trust-file entry for this key under `name`: use `checkpoint` and `receipt`.
    pub fn pinned(&self, name: &str) -> Result<PinnedKey, SignatureError> {
        PinnedKey::new(
            name,
            self.public_key(),
            vec![KeyUse::Checkpoint, KeyUse::Receipt],
        )
    }

    /// The 4-byte note key hint of this key under `name`.
    pub fn id4(&self, name: &str) -> [u8; 4] {
        crate::signature::note_key_hint(name, &self.public_key())
    }

    /// The raw 64-byte signature over the message `purpose` builds for `payload`: what a
    /// `sign(purpose, message)` adapter returns. A manifest purpose is refused.
    pub fn sign_raw(
        &self,
        purpose: &Purpose<'_>,
        payload: &[u8],
    ) -> Result<[u8; 64], SignatureError> {
        if purpose.key_use() == KeyUse::Manifest {
            return Err(SignatureError::Purpose(
                "the evidence key never signs a manifest".into(),
            ));
        }
        let message = purpose.signed_message(payload)?;
        Ok(ed25519_dalek::Signer::sign(&self.signing, &message).to_bytes())
    }

    /// Sign `payload` for a note, receipt or index purpose.
    ///
    /// # Errors
    /// A manifest purpose: the base key signs manifests, never this key.
    pub fn sign(
        &self,
        purpose: &Purpose<'_>,
        payload: &[u8],
    ) -> Result<SignatureList, SignatureError> {
        if purpose.key_use() == KeyUse::Manifest {
            return Err(SignatureError::Purpose(
                "the evidence key never signs a manifest".into(),
            ));
        }
        Ok(SignatureList(vec![SignatureEntry::sign(
            purpose,
            payload,
            &self.signing,
        )?]))
    }
}
