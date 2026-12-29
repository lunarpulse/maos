//! Story 37.2 — signature verification for witness cosignature lines: the trait the codec of
//! `maos_tlog::witness` takes. Verification only.

use maos_tlog::witness::{CosignatureType, SignatureVerifier};

use crate::signature::{verify_ed25519, verify_ml_dsa_44};

/// Ed25519 under the workspace's strict key rules, ML-DSA-44 with the empty context of a C2SP cosignature.
#[derive(Debug, Clone, Copy, Default)]
pub struct CosignatureVerifier;

impl SignatureVerifier for CosignatureVerifier {
    fn verify(
        &self,
        kind: CosignatureType,
        public_key: &[u8],
        message: &[u8],
        signature: &[u8],
    ) -> bool {
        match kind {
            CosignatureType::Ed25519 => {
                let (Ok(public_key), Ok(signature)) = (public_key.try_into(), signature.try_into())
                else {
                    return false;
                };
                verify_ed25519(public_key, message, signature).is_ok()
            }
            CosignatureType::MlDsa44 => verify_ml_dsa_44(public_key, message, &[], signature),
        }
    }
}
