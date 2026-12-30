//! Agent Card construction (D-23-5-13/14) and the served card set.
//!
//! [`PublicCardInput`] is the privacy boundary: it can only carry values the
//! operator has chosen to publish (public alias, description, version,
//! public URL, which authentication schemes are configured). There is no
//! field for a Spirit id, host id, region, path or issuer URL, so none can be
//! put on a card by construction.

use std::collections::HashMap;

use bytes::Bytes;
use ring::digest;
use serde_json::{json, Value};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;

pub const PROTOCOL_VERSION: &str = "1.0";
pub const BINDING: &str = "JSONRPC";
pub const WELL_KNOWN_PATH: &str = "/.well-known/agent-card.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardError {
    Alias,
    Description,
    Version,
    PublicUrl,
    NoAuthScheme,
    Unsigned,
    DuplicateAlias,
    Serialize,
}

impl std::fmt::Display for CardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Alias => "invalid alias",
            Self::Description => "invalid description",
            Self::Version => "invalid version",
            Self::PublicUrl => "invalid public url",
            Self::NoAuthScheme => "no authentication scheme configured",
            Self::Unsigned => "card is not signed",
            Self::DuplicateAlias => "duplicate alias",
            Self::Serialize => "card does not serialize",
        })
    }
}

impl std::error::Error for CardError {}

/// `[a-z0-9][a-z0-9-]{0,62}`, the URL path segment and card `name`.
pub fn valid_alias(alias: &str) -> bool {
    let b = alias.as_bytes();
    !b.is_empty()
        && b.len() <= 63
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

fn clean_text(s: &str, max: usize) -> bool {
    !s.trim().is_empty() && s.len() <= max && !s.chars().any(|c| c.is_control())
}

/// `https://…`, or `http://` only for a literal loopback host; no userinfo,
/// query, fragment, whitespace or control characters.
fn valid_public_url(u: &str) -> bool {
    if u.len() > 512 || u.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    if u.contains(['?', '#', '@']) {
        return false;
    }
    if let Some(rest) = u.strip_prefix("https://") {
        return !rest.is_empty() && !rest.starts_with('/');
    }
    if let Some(rest) = u.strip_prefix("http://") {
        let host = rest.split('/').next().unwrap_or("");
        return host == "localhost"
            || host.starts_with("localhost:")
            || host == "127.0.0.1"
            || host.starts_with("127.0.0.1:")
            || host == "[::1]"
            || host.starts_with("[::1]:");
    }
    false
}

#[derive(Debug, Clone, Copy)]
pub struct PublicCardInput<'a> {
    /// The operator's public alias (also the card `name`, skill id and URL segment).
    pub alias: &'a str,
    pub description: &'a str,
    pub version: &'a str,
    /// Operator-configured base URL; the interface is `<public_url>/a2a/<alias>`.
    pub public_url: &'a str,
    /// Advertise HTTP bearer (JWT) authentication.
    pub bearer: bool,
    /// Advertise mutual TLS.
    pub mtls: bool,
}

/// The extension that says a held task reads `INPUT_REQUIRED` and what its `metadata` object holds.
pub const NEEDS_OPERATOR_EXTENSION: &str = "urn:maos:a2a:ext:needs-operator:v1";
/// The extension that carries the monotone card epoch.
pub const CARD_EPOCH_EXTENSION: &str = "urn:maos:a2a:ext:card-epoch:v1";

/// The JSON-RPC interface URL for `alias`.
pub fn interface_url(public_url: &str, alias: &str) -> String {
    format!("{}/a2a/{alias}", public_url.trim_end_matches('/'))
}

/// Build the **unsigned** card. The served JSON and the signed payload are
/// both derived from this one value, so presence rules cannot diverge:
/// optional fields that are unset are absent, never `null`.
pub fn build_card(input: &PublicCardInput<'_>) -> Result<Value, CardError> {
    if !valid_alias(input.alias) {
        return Err(CardError::Alias);
    }
    if !clean_text(input.description, 1024) {
        return Err(CardError::Description);
    }
    if !clean_text(input.version, 64) {
        return Err(CardError::Version);
    }
    if !valid_public_url(input.public_url) {
        return Err(CardError::PublicUrl);
    }
    if !input.bearer && !input.mtls {
        return Err(CardError::NoAuthScheme);
    }
    // No `securityRequirements` (operator decision OD-3 B): a requirement without scopes cannot agree in both
    // canonical forms. Nothing below holds an empty value or a default plain field, so the specification's form and
    // the reference SDK's give the same bytes.
    let mut schemes = serde_json::Map::new();
    if input.bearer {
        schemes.insert(
            "bearer".into(),
            json!({ "httpAuthSecurityScheme": { "scheme": "Bearer", "bearerFormat": "JWT" } }),
        );
    }
    if input.mtls {
        schemes.insert(
            "mtls".into(),
            json!({ "mtlsSecurityScheme": { "description": "mutual TLS with a pinned client certificate" } }),
        );
    }
    Ok(json!({
        "name": input.alias,
        "description": input.description,
        "supportedInterfaces": [{
            "url": interface_url(input.public_url, input.alias),
            "protocolBinding": BINDING,
            "protocolVersion": PROTOCOL_VERSION,
        }],
        "version": input.version,
        "capabilities": {
            "streaming": false,
            "pushNotifications": false,
            "extendedAgentCard": false,
            "extensions": [{
                "uri": NEEDS_OPERATOR_EXTENSION,
                "description": "a task held for the Host's operator reads TASK_STATE_INPUT_REQUIRED; a reply cannot release it",
                "params": {
                    "states": ["TASK_STATE_INPUT_REQUIRED"],
                    "resolver": "operator",
                    "replyToHeldTask": "unsupported",
                    "metadataKey": NEEDS_OPERATOR_EXTENSION,
                },
            }],
        },
        "securitySchemes": Value::Object(schemes),
        "defaultInputModes": ["text/plain"],
        "defaultOutputModes": ["text/plain"],
        "skills": [{
            "id": input.alias,
            "name": input.alias,
            "description": input.description,
            "tags": ["directed-task"],
        }],
    }))
}

/// `card` carrying the card-epoch extension: `epoch` orders the cards this Host issues, and `issued_at` is that
/// epoch written as a time. Both are inside the signed bytes.
#[must_use]
pub fn with_epoch(mut card: Value, epoch: u64, issued_at: &str) -> Value {
    if let Some(extensions) = card["capabilities"]["extensions"].as_array_mut() {
        extensions.push(json!({
            "uri": CARD_EPOCH_EXTENSION,
            "description": "monotone card epoch",
            "params": { "epoch": epoch, "issuedAt": issued_at },
        }));
    }
    card
}

/// One served card: exact body bytes plus a strong ETag from their hash.
#[derive(Debug, Clone)]
pub struct ServedCard {
    pub body: Bytes,
    pub etag: String,
}

/// Signed cards by alias. The root well-known URI serves a card only when
/// exactly one Spirit is exposed (D-23-5-13 A).
#[derive(Debug, Clone, Default)]
pub struct CardSet {
    by_alias: HashMap<String, ServedCard>,
}

impl CardSet {
    /// Refuses unsigned cards and duplicate or invalid aliases: an unsigned
    /// card can never be served.
    pub fn new(cards: Vec<(String, Value)>) -> Result<Self, CardError> {
        let mut by_alias = HashMap::new();
        for (alias, card) in cards {
            if !valid_alias(&alias) {
                return Err(CardError::Alias);
            }
            let signed = card
                .get("signatures")
                .and_then(Value::as_array)
                .is_some_and(|s| !s.is_empty());
            if !signed {
                return Err(CardError::Unsigned);
            }
            let body = serde_json::to_vec(&card).map_err(|_| CardError::Serialize)?;
            let etag = format!(
                "\"{}\"",
                URL_SAFE_NO_PAD.encode(digest::digest(&digest::SHA256, &body).as_ref())
            );
            if by_alias
                .insert(
                    alias,
                    ServedCard {
                        body: Bytes::from(body),
                        etag,
                    },
                )
                .is_some()
            {
                return Err(CardError::DuplicateAlias);
            }
        }
        Ok(Self { by_alias })
    }

    pub fn get(&self, alias: &str) -> Option<&ServedCard> {
        self.by_alias.get(alias)
    }

    pub fn root(&self) -> Option<&ServedCard> {
        if self.by_alias.len() == 1 {
            self.by_alias.values().next()
        } else {
            None
        }
    }

    pub fn len(&self) -> usize {
        self.by_alias.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_alias.is_empty()
    }
}
