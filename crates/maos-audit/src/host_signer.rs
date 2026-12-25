//! Story 36.2-D — the Host's evidence signer: the `maos_tlog::Signer` the checkpoint cycle, the
//! scrub receipts, the expiry receipts and `maosctl audit resume` sign through.
//!
//! The evidence key is derived from the audit seed at every signature, not once at start: with
//! the key removed the Host keeps appending, signs nothing and writes one `checkpoint.failed` row
//! (E36-REQ-12), and with the key back it signs again. The seed never leaves this type.
//!
//! [`HostEvidenceSigner::persist_state`] is the signer file's writer: after a head's transaction
//! committed it records the head in `tlog-signer.state` and promotes the phase to `active`; it
//! never creates the file (a missing file is a continuity break found at start, not something a
//! signature may repair). [`HostEvidenceSigner::record_keys`] keeps the file's key list: a key that
//! no longer signs gets the size at which it stopped, a new key is appended (E36-REQ-183).

use std::path::PathBuf;

use maos_tlog::signer::{KeySignature, Purpose as TlogPurpose, SignedHead, Signer};
use maos_tlog::signer_state::{self, Head, KeyRecord, Phase, ReadOutcome, SignerState};

use crate::evidence_key::EvidenceKey;
use crate::signature::{KeyUse, PinnedKey, Purpose, SignatureError};

/// Where the audit seed comes from, called at every signature.
pub type SeedSource = Box<dyn Fn() -> Result<[u8; 32], String> + Send + Sync>;

/// Signs with the evidence subkey of the operator audit seed.
pub struct HostEvidenceSigner {
    dir: PathBuf,
    region: Option<String>,
    seed: SeedSource,
}

impl std::fmt::Debug for HostEvidenceSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostEvidenceSigner")
            .field("dir", &self.dir)
            .field("region", &self.region)
            .finish_non_exhaustive()
    }
}

impl HostEvidenceSigner {
    /// `dir` is the audit directory that holds `tlog-signer.state`.
    pub fn new(dir: PathBuf, region: Option<String>, seed: SeedSource) -> Self {
        Self { dir, region, seed }
    }

    fn key(&self) -> Result<EvidenceKey, String> {
        let seed = (self.seed)()?;
        EvidenceKey::for_host(&seed, self.region.as_deref()).map_err(|e| e.to_string())
    }

    /// The public key that would sign now. `Err` when the audit key is unavailable.
    pub fn evidence_public_key(&self) -> Result<[u8; 32], String> {
        Ok(self.key()?.public_key())
    }

    /// The keys that sign now: the evidence key (`checkpoint`, `receipt`) and the base key that
    /// signs manifests (`manifest`).
    pub fn current_keys(&self) -> Result<Vec<KeyRecord>, String> {
        let seed = (self.seed)()?;
        let evidence = EvidenceKey::for_host(&seed, self.region.as_deref())
            .map_err(|e| e.to_string())?
            .public_key();
        let manifest = crate::segment::expected_pubkey(&seed, self.region.as_deref())
            .map_err(|e| e.to_string())?;
        let record = |public_key: [u8; 32], uses: &[&str]| KeyRecord {
            public_key,
            algorithm: "Ed25519".to_owned(),
            uses: uses.iter().map(|u| (*u).to_owned()).collect(),
            stopped_at_size: None,
        };
        Ok(vec![
            record(evidence, &["checkpoint", "receipt"]),
            record(manifest, &["manifest"]),
        ])
    }

    /// Bring the file's key list up to date with the seed the Host starts with. Writes only when
    /// something changed. Never creates the file.
    pub fn record_keys(&self) -> Result<(), String> {
        let current = self.current_keys()?;
        self.update_state(|state| {
            let at = state.last_size();
            state.reconcile_keys(&current, at)
        })
    }

    fn update_state(&self, change: impl FnOnce(&mut SignerState) -> bool) -> Result<(), String> {
        match signer_state::read(&self.dir) {
            ReadOutcome::State(mut state) => {
                if change(&mut state) {
                    signer_state::write(&self.dir, &state).map_err(|e| e.to_string())?;
                }
                Ok(())
            }
            other => Err(format!("the signer state file is not readable: {other:?}")),
        }
    }
}

fn purpose_of<'a>(purpose: TlogPurpose<'a>) -> Purpose<'a> {
    match purpose {
        TlogPurpose::Note { origin } => Purpose::Note { origin },
        TlogPurpose::Receipt { kind } => Purpose::Receipt { kind },
        TlogPurpose::Index => Purpose::Index,
    }
}

impl Signer for HostEvidenceSigner {
    fn sign(&self, purpose: TlogPurpose<'_>, message: &[u8]) -> Result<Vec<KeySignature>, String> {
        let key = self.key()?;
        let signature = key
            .sign_raw(&purpose_of(purpose), message)
            .map_err(|e| e.to_string())?;
        Ok(vec![KeySignature {
            public_key: key.public_key(),
            signature,
        }])
    }

    fn persist_state(&self, head: &SignedHead<'_>) -> Result<(), String> {
        // The key that signed may differ from the one the file calls active when the seed was
        // replaced while running; recording it is best effort, the head is what matters.
        let current = self.current_keys().ok();
        match signer_state::read(&self.dir) {
            ReadOutcome::State(mut state) => {
                if state.log_id != *head.log_id {
                    return Err("the signer state names another log id".into());
                }
                // The signer's own refusal (E36-REQ-142): the file never goes back, and never
                // takes a second root for a size it already signed, whatever the caller did.
                if let Some(last) = &state.last {
                    if head.size < last.size || (head.size == last.size && *head.root != last.root)
                    {
                        return Err(format!(
                            "the head of size {} does not extend the signer's head of size {}",
                            head.size, last.size
                        ));
                    }
                }
                let before = state.last_size();
                if let Some(current) = &current {
                    state.reconcile_keys(current, before);
                }
                state.phase = Phase::Active;
                state.last = Some(Head {
                    size: head.size,
                    root: *head.root,
                    frontier: head.frontier.to_vec(),
                });
                signer_state::write(&self.dir, &state).map_err(|e| e.to_string())
            }
            other => Err(format!("the signer state file is not readable: {other:?}")),
        }
    }
}

/// The trust-file pins a signer state implies under `origin`: an evidence key bounded by
/// `valid_through_size` once it stopped signing, a manifest key marked `retired` with no size
/// bound (`verifier_trust_file.receipt_key_bound`).
pub fn pins_from_state(
    origin: &str,
    state: &SignerState,
) -> Result<Vec<PinnedKey>, SignatureError> {
    let mut pins = Vec::new();
    for key in &state.keys {
        let uses: Vec<KeyUse> = key.uses.iter().filter_map(|u| KeyUse::parse(u)).collect();
        let mut pin = PinnedKey::new(origin, key.public_key, uses.clone())?;
        if let Some(stopped) = key.stopped_at_size {
            if uses.contains(&KeyUse::Manifest) {
                pin.retired = Some(true);
            } else {
                pin.valid_through_size = Some(stopped);
            }
        }
        pins.push(pin);
    }
    Ok(pins)
}
