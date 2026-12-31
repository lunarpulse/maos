//! The scoped key digest and the request fingerprint: keyed HMAC-SHA256 under a per-store secret.
//!
//! Neither value contains the key, the message id or the text, and neither can be recomputed without the secret,
//! so a copy of the database alone does not confirm a guessed key or a guessed request. Fields are length-prefixed
//! (a 64-bit little-endian length before each), so `("ab","c")` and `("a","bc")` never collide.

use ring::hmac;

/// The namespaces of a scoped key. A door key, an A2A message id and an MCP idempotency key never meet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// The operator door: `(actor, spirit, key)`.
    Door,
    /// An A2A peer: `(peer, spirit, messageId)`.
    A2a,
    /// An MCP caller (Story 39.5): `(caller, spirit, idempotency key)`.
    Mcp,
}

impl Scope {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Door => "door",
            Self::A2a => "a2a",
            Self::Mcp => "mcp",
        }
    }
}

pub(crate) struct IdemKey(hmac::Key);

impl IdemKey {
    pub(crate) fn from_secret(secret: &[u8]) -> Self {
        Self(hmac::Key::new(hmac::HMAC_SHA256, secret))
    }

    /// `HMAC(idem_key, scope || principal || spirit || key)`.
    pub(crate) fn scoped_digest(
        &self,
        scope: Scope,
        principal: &str,
        spirit_id: &str,
        key: &str,
    ) -> Vec<u8> {
        let mut data = Vec::new();
        put(&mut data, b"maos.task.scope.v1");
        put(&mut data, scope.as_str().as_bytes());
        put(&mut data, principal.as_bytes());
        put(&mut data, spirit_id.as_bytes());
        put(&mut data, key.as_bytes());
        hmac::sign(&self.0, &data).as_ref().to_vec()
    }

    /// The `key_digest` column of a mapping imported from the log, where only the old SHA-256 digest of the key
    /// survives: a keyed digest of that digest, so the unique `(scope, key_digest)` index holds and no new-style
    /// lookup can match it (the row is found by `legacy_digest`).
    pub(crate) fn imported_digest(&self, scope: Scope, legacy_digest: &[u8]) -> Vec<u8> {
        let mut data = Vec::new();
        put(&mut data, b"maos.task.imported.v1");
        put(&mut data, scope.as_str().as_bytes());
        put(&mut data, legacy_digest);
        hmac::sign(&self.0, &data).as_ref().to_vec()
    }

    /// `HMAC(idem_key, origin || actor || spirit || text)`. Assertion, operation id and timestamps are never inputs.
    pub(crate) fn fingerprint(
        &self,
        origin: &str,
        actor: &str,
        spirit_id: &str,
        text: &str,
    ) -> Vec<u8> {
        let mut data = Vec::new();
        put(&mut data, b"maos.task.fingerprint.v1");
        put(&mut data, origin.as_bytes());
        put(&mut data, actor.as_bytes());
        put(&mut data, spirit_id.as_bytes());
        put(&mut data, text.as_bytes());
        hmac::sign(&self.0, &data).as_ref().to_vec()
    }
}

/// Constant-time equality of two digests.
pub(crate) fn same(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

fn put(out: &mut Vec<u8>, part: &[u8]) {
    out.extend_from_slice(&(part.len() as u64).to_le_bytes());
    out.extend_from_slice(part);
}
