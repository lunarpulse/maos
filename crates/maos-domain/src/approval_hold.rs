//! Story 24.3 — the interactive approval hold: request/admission values and the gate port.
//!
//! A mediated capability request that policy classes as `RequireApproval` is refused exactly as
//! before; the host may additionally record ONE pending generation for that exact request and let
//! a human decide whether the Spirit may RETRY. The kernel's whole share is the two synchronous,
//! bounded questions of [`ApprovalGate`]; storage, matching, clocks and the decision transaction
//! live behind it, outside the kernel (D-24-3-01).
//!
//! Nothing here mints. An approval authorizes one capability retry of the exact bound request
//! (D-24-3-02 A: no payload-level uniqueness is claimed and no guest field carries an id).

use sha2::{Digest as _, Sha256};

use crate::invariants::i1::{IntentClass, Scope};
use crate::ports::scope_action_key;

/// The one fixed hold window, from first observation (D-24-3-03 A): not extended by an approval,
/// a retry or a restart.
pub const HOLD_WINDOW_SECS: u64 = 300;

/// The most intent text a decision may carry, in bytes.
pub const MAX_DECISION_INTENT_BYTES: usize = 256;

/// The exact mediated request a hold is bound to: the whole requested authority, never just the
/// action key.
#[derive(Debug, Clone, Copy)]
pub struct ApprovalRequest<'a> {
    pub spirit_pid: u32,
    pub scope: &'a Scope,
    pub ttl_secs: u32,
    pub posture_hash: [u8; 32],
    pub intent_class: IntentClass,
    /// The policy's approval class, as a stable label.
    pub approval_class: &'a str,
}

impl ApprovalRequest<'_> {
    /// The stable capability key (`fs.write`, `provider.infer`, ...): the only part of the scope
    /// that is safe to show a decider.
    #[must_use]
    pub fn capability(&self) -> &'static str {
        scope_action_key(self.scope)
    }

    /// Hex digest binding this request to one Spirit `instance` (an opaque, host-built identity
    /// that already names pid, load generation and Spirit id). Two requests share a digest only
    /// when every bound field is equal.
    #[must_use]
    pub fn binding(&self, instance: &str) -> String {
        let scope = serde_json::to_vec(self.scope).unwrap_or_default(); // xtask-serde-allow: preserve the binding fallback
        let mut hash = Sha256::new();
        hash.update(b"maos.approval.hold.v1");
        let posture = self.posture_hash;
        for part in [
            instance.as_bytes(),
            &self.spirit_pid.to_le_bytes(),
            &scope,
            &self.ttl_secs.to_le_bytes(),
            &posture,
            self.intent_class.as_str().as_bytes(),
            self.approval_class.as_bytes(),
        ] {
            hash.update((part.len() as u64).to_le_bytes());
            hash.update(part);
        }
        hex::encode(hash.finalize())
    }
}

/// What the issuer asks the host when policy says `RequireApproval`. Both answers fail closed:
/// an implementation that cannot decide answers `false`.
pub trait ApprovalGate: Send + Sync {
    /// `true` iff a human approved this exact request and the approval is unexpired and unspent.
    /// Pure observation of the grant, but when no live generation exists it records one pending
    /// generation (bounded, synchronous: it never waits for a human). Does not consume.
    fn approved(&self, request: &ApprovalRequest<'_>) -> bool;

    /// Spend the approval durably, once, at the issuance linearization point. `true` iff THIS
    /// call spent an approved, unexpired generation; the caller mints only then. A spent grant is
    /// never restored, even if the mint that follows fails.
    fn consume(&self, request: &ApprovalRequest<'_>) -> bool;
}

/// Time authority of the hold. `mono_ns` is boot-bound and never compared across boots;
/// `wall_ns` is display metadata only.
pub trait HoldClock: Send + Sync {
    fn mono_ns(&self) -> u64;
    fn wall_ns(&self) -> u64;
}

/// A human's verdict on one pending generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalVerdict {
    Approve,
    Deny,
}

impl ApprovalVerdict {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Approve => "approve",
            Self::Deny => "deny",
        }
    }
}

/// One live pending approval as the read projection shows it: an opaque stable id, a safe
/// summary and the finite deadline. No selector, posture or token material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingApproval {
    pub id: String,
    /// `spirit:<id>` — the Spirit instance the request came from.
    pub target: String,
    /// The capability key.
    pub capability: String,
    /// What the request is about, where whoever asks said it (a file and its size). It may hold text an agent
    /// chose; it is never journaled.
    pub display: Option<String>,
    pub approval_class: String,
    /// Unix seconds; display only (authority is the monotonic deadline).
    pub expires_at_secs: u64,
}

/// The committed outcome of one decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionReceipt {
    pub id: String,
    pub verdict: ApprovalVerdict,
    pub target: String,
    pub capability: String,
}

/// Why a decision did not commit. Never carries caller text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldRefusal {
    /// No such live generation (unknown, void after a restart, or never existed).
    NotFound,
    /// The deadline passed (equality is expired): nothing was granted.
    Expired,
    /// Already resolved or spent: the state it holds (`approved`, `denied`, `consumed`).
    Resolved(&'static str),
    /// The transaction failed and rolled back: no grant exists.
    Storage,
    /// The commit outcome is unknown: re-read by id, never assume either result.
    Uncertain,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(scope: &Scope, class: &str) -> String {
        ApprovalRequest {
            spirit_pid: 7,
            scope,
            ttl_secs: 60,
            posture_hash: [1; 32],
            intent_class: IntentClass::Standard,
            approval_class: class,
        }
        .binding("spirit:a@1")
    }

    #[test]
    fn binding_covers_instance_scope_and_class() {
        let write = Scope::FsWrite {
            subtree: "/a".into(),
        };
        let other = Scope::FsWrite {
            subtree: "/b".into(),
        };
        let base = request(&write, "Mutating");
        assert_eq!(base, request(&write, "Mutating"));
        assert_ne!(base, request(&other, "Mutating"));
        assert_ne!(base, request(&write, "Interactive"));
        let moved = ApprovalRequest {
            spirit_pid: 7,
            scope: &write,
            ttl_secs: 60,
            posture_hash: [1; 32],
            intent_class: IntentClass::Standard,
            approval_class: "Mutating",
        }
        .binding("spirit:a@2");
        assert_ne!(base, moved);
    }
}
