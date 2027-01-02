#![forbid(unsafe_code)]

//! Story 23-5 (D-23-5-25 A, AC3) — the operator's outbound A2A v1.0 client.
//!
//! `POST /v1/a2a/send {peer, text}` and `GET /v1/a2a/send/{peer}/{task_id}` reach this module
//! through the operator door. The peer is a configured NAME. Everything the Host dials comes
//! from configuration: the card URL and the pinned card key. Nothing a peer says picks a URL,
//! a key or a verifier:
//!
//! 1. the card is fetched from the configured `card_url` only, through the injected port
//!    (production: [`outbound_port`], class `a2a`: https, or http to a declared or
//!    flag-admitted literal loopback, vetted addresses, no redirect, bounded timeouts and body);
//! 2. its JWS is verified against the pinned JWK by `maos_a2a_http::verify_card`
//!    (`jku`, `jwk`, `x5u`, `x5c`, `crit` and any alg but `ES256` refuse; nothing is ever fetched
//!    from a signature header);
//! 3. the card's JSON-RPC interface must have the origin (scheme, host, port) of the configured
//!    `card_url`; it is dialed through the same policed port;
//! 4. only then one `SendMessage` (`returnImmediately: true`, `A2A-Version: 1.0`) goes out.
//!
//! One verdict is reported to the sink per card fetch. Every string that reaches an outcome
//! is a fixed code, a validated id or a state name, or (poll only) peer text stripped of
//! control characters and cut at [`MAX_REPLY_TEXT_BYTES`]; a peer's error text, headers and
//! raw body never do.
//!
//! ```toml
//! # `[[host.a2a.outbound]]` (parsed by host_a2a, not here). `host_a2a` admits a peer
//! # name of 1..=63 characters of [a-z0-9_.-] that starts with a lowercase letter or digit:
//! [[host.a2a.outbound]]
//! name = "partner"
//! card_url = "https://agents.example.com/.well-known/agent-card.json"
//! key = { kty = "EC", crv = "P-256", x = "...", y = "..." }  # pinned public card key
//! bearer_file = "partner.token"                        # optional credential for SendMessage
//! ```

use crate::operator_door::{A2aCardRow, A2aCardVerdict, A2aOutboundPort, A2aVerdictSink};
use maos_a2a_http::{
    parse_strict_json, signature_entries, signing_payload, valid_id as peer_valid_id,
    verify_card_by, JwsError, TaskState, TrustedKey,
};
use maos_control::OperatorOutcome;
use maos_domain::outbound::{OutboundRefusal, PolicedPort};

use crate::a2a_card::{admit, Floors, PinnedKey, Verified, MAX_PINS};
use maos_domain::ports::io_subsystem::{HttpExchange, IoError, IoSubsystemPort};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Largest message text the door sends (matches the listener's 32 KiB text limit).
pub const MAX_TEXT_BYTES: usize = 32 * 1024;
/// Largest card or JSON-RPC reply read (the transport also caps its body at 64 KiB).
pub const MAX_BODY_BYTES: usize = 64 * 1024;
/// Peer text a poll reports, after sanitizing.
pub const MAX_REPLY_TEXT_BYTES: usize = 8 * 1024;
/// Outbound operations in flight at once, Host-wide; the next is refused, not queued.
pub const MAX_IN_FLIGHT: usize = 4;

const JSONRPC_BINDING: &str = "JSONRPC";
const PROTOCOL_VERSION: &str = "1.0";

/// Why an outbound table is refused at boot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundConfigError {
    /// A peer name is not `[A-Za-z0-9._-]{1,128}` (the client's own identifier rule). A name
    /// the Host table accepts (lowercase `[a-z0-9-]`, at most 63, starting alphanumeric) always
    /// satisfies it.
    PeerName,
    /// Two peers share a name.
    DuplicatePeer,
    /// `card_url` is not an `http(s)` URL without userinfo or fragment.
    CardUrl,
    /// A pinned key is not a public P-256 JWK with at most a UTC `retire_after`.
    Key,
    /// No pinned key, more than three, or both `key` and `keys`.
    Pins,
    /// The bearer holds a control character or is empty.
    Bearer,
}

impl std::fmt::Display for OutboundConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PeerName => f.write_str("outbound peer name is invalid"),
            Self::DuplicatePeer => f.write_str("outbound peer name is duplicated"),
            Self::CardUrl => f.write_str("outbound card_url is invalid"),
            Self::Key => f.write_str("outbound pinned key is not a public P-256 JWK"),
            Self::Pins => f.write_str("outbound peer needs `key` or one to three `keys`, not both"),
            Self::Bearer => f.write_str("outbound bearer is not usable"),
        }
    }
}

impl std::error::Error for OutboundConfigError {}

/// One configured outbound peer.
#[derive(Clone)]
pub struct OutboundPeer {
    name: String,
    card_url: String,
    origin: Origin,
    keys: Vec<PinnedKey>,
    card_version: Option<String>,
    bearer: Option<String>,
}

impl std::fmt::Debug for OutboundPeer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OutboundPeer")
            .field("name", &self.name)
            .field("keys", &self.keys)
            .finish_non_exhaustive()
    }
}

impl OutboundPeer {
    /// # Errors
    /// The first [`OutboundConfigError`] the inputs earn.
    pub fn new(
        name: &str,
        card_url: &str,
        key_jwk: &Value,
        bearer: Option<String>,
    ) -> Result<Self, OutboundConfigError> {
        Self::pinned(name, card_url, std::slice::from_ref(key_jwk), bearer)
    }

    /// A peer with one to three pinned keys, each with an optional `retire_after`.
    ///
    /// # Errors
    /// The first [`OutboundConfigError`] the inputs earn.
    pub fn pinned(
        name: &str,
        card_url: &str,
        key_jwks: &[Value],
        bearer: Option<String>,
    ) -> Result<Self, OutboundConfigError> {
        if !valid_id(name) {
            return Err(OutboundConfigError::PeerName);
        }
        let origin = Origin::of(card_url).ok_or(OutboundConfigError::CardUrl)?;
        if key_jwks.is_empty() || key_jwks.len() > MAX_PINS {
            return Err(OutboundConfigError::Pins);
        }
        let keys = key_jwks
            .iter()
            .map(|jwk| PinnedKey::parse(jwk).ok_or(OutboundConfigError::Key))
            .collect::<Result<_, _>>()?;
        if bearer
            .as_deref()
            .is_some_and(|b| b.is_empty() || b.chars().any(|c| c.is_control() || c == ' '))
        {
            return Err(OutboundConfigError::Bearer);
        }
        Ok(Self {
            name: name.to_owned(),
            card_url: card_url.to_owned(),
            origin,
            keys,
            card_version: None,
            bearer,
        })
    }

    /// Require exactly this `version` of the peer's card.
    #[must_use]
    pub fn with_card_version(mut self, version: Option<String>) -> Self {
        self.card_version = version;
        self
    }
}

/// The door's own identifier rule: a configured peer name.
/// Ids that come FROM a peer, including the task id an operator polls, use the inbound
/// grammar, [`peer_valid_id`].
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// `(scheme, host, port)` of an `http(s)` URL; userinfo, backslashes, fragments and
/// whitespace refuse. Parsed by hand: the policed port re-parses and vets the same URL.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Origin {
    https: bool,
    host: String,
    port: u16,
}

impl Origin {
    fn of(url: &str) -> Option<Self> {
        if url.is_empty()
            || url.len() > 2048
            || url
                .chars()
                .any(|c| c.is_control() || c == ' ' || c == '\\' || c == '#')
        {
            return None;
        }
        let (https, rest) = if let Some(rest) = url.strip_prefix("https://") {
            (true, rest)
        } else if let Some(rest) = url.strip_prefix("http://") {
            (false, rest)
        } else {
            return None;
        };
        let authority = rest.split(['/', '?']).next().unwrap_or_default();
        if authority.is_empty() || authority.contains('@') {
            return None;
        }
        let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
            let (host, tail) = bracketed.split_once(']')?;
            let port = match tail {
                "" => None,
                tail => Some(tail.strip_prefix(':')?),
            };
            (format!("[{}]", host.to_ascii_lowercase()), port)
        } else {
            match authority.split_once(':') {
                Some((host, port)) => (host.to_ascii_lowercase(), Some(port)),
                None => (authority.to_ascii_lowercase(), None),
            }
        };
        if host.is_empty() || host == "[]" {
            return None;
        }
        let default = if https { 443 } else { 80 };
        let port = match port {
            None => default,
            Some(p) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => p.parse().ok()?,
            Some(_) => return None,
        };
        Some(Self { https, host, port })
    }
}

/// A card or call refusal: a stable `[a-z0-9_]` code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    /// Verdict code; the outcome is a 409 `a2a_<code>` (or the policy's own code).
    Card(&'static str),
    Transport,
}

const POLICY_CODES: [OutboundRefusal; 9] = [
    OutboundRefusal::Http,
    OutboundRefusal::Loopback,
    OutboundRefusal::LinkLocal,
    OutboundRefusal::Private,
    OutboundRefusal::Reserved,
    OutboundRefusal::Redirect,
    OutboundRefusal::Unresolved,
    OutboundRefusal::UrlInvalid,
    OutboundRefusal::Unbound,
];

/// The policy code an [`IoError`] carries, as a static string; `None` for a plain failure.
fn policy_code(error: &IoError) -> Option<&'static str> {
    let text = match error {
        IoError::InvalidUrl(text) | IoError::Transport(text) => text.as_str(),
        IoError::Decode(_) => return None,
        // Story 23-1: a deadline is a plain transport failure, never a policy refusal.
        IoError::Timeout => return None,
    };
    if let Some(code) = POLICY_CODES
        .iter()
        .map(|r| r.code())
        .find(|code| *code == text)
    {
        return Some(code);
    }
    // The policed port's `outbound_redirect_refused status 3xx` and `TimedHttp`'s `status 3xx`
    // are a redirect, never followed.
    if maos_domain::outbound::redirect_status(text).is_some() {
        return Some(OutboundRefusal::Redirect.code());
    }
    None
}

fn jws_code(error: JwsError) -> &'static str {
    match error {
        JwsError::NoSignature => "card_unsigned",
        JwsError::UnsupportedAlgorithm => "card_algorithm_refused",
        JwsError::UntrustedHeader => "card_header_untrusted",
        JwsError::UnknownKey => "card_key_unknown",
        JwsError::BadSignature => "card_signature_invalid",
        JwsError::Malformed | JwsError::Card | JwsError::Key | JwsError::Rng => "card_malformed",
    }
}

/// The outbound client over one policed port.
pub struct A2aOutbound {
    peers: BTreeMap<String, OutboundPeer>,
    io: PolicedPort,
    sink: A2aVerdictSink,
    in_flight: AtomicUsize,
    floors: Floors,
    clock: Box<dyn Fn() -> i64 + Send + Sync>,
}

struct Slot<'a>(&'a AtomicUsize);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The transport production wires, built by the one factory in class `a2a`: the outbound policy
/// over [`maos_secrets::http_kms::TimedHttp`] (no redirects, bounded timeouts, 64 KiB body) and the
/// bounded resolver. A host name is bound to the vetted addresses by the transport's `bind`.
///
/// Without `allow_private` the policy is `strict` and a peer on a private or loopback address, or
/// reached over plain http, needs an `a2a=` declaration. `allow_private`
/// (`outbound_allow_private`) keeps what it admitted before: private ranges and plain http to a
/// literal loopback address, for every peer; a declaration adds its exact endpoint on top.
#[must_use]
pub fn outbound_port(
    allow_private: bool,
    declarations: &maos_domain::outbound_declaration::Declarations,
) -> PolicedPort {
    let flags = crate::outbound_io::flag_policy(allow_private);
    crate::outbound_io::for_class(
        maos_domain::outbound_declaration::OutboundClass::A2a,
        declarations,
        crate::bounded_resolver::system(),
        flags,
        crate::outbound_io::Inner::TimedHttp(maos_secrets::timed_http::Timeouts::default()),
    )
}

impl A2aOutbound {
    /// `floor_dir` holds the per-peer card floors (`<data root>/a2a/card-floor`).
    ///
    /// # Errors
    /// [`OutboundConfigError::DuplicatePeer`] when two peers share a name.
    pub fn new(
        peers: Vec<OutboundPeer>,
        io: PolicedPort,
        sink: A2aVerdictSink,
        floor_dir: std::path::PathBuf,
    ) -> Result<Self, OutboundConfigError> {
        let mut by_name = BTreeMap::new();
        for peer in peers {
            if by_name.insert(peer.name.clone(), peer).is_some() {
                return Err(OutboundConfigError::DuplicatePeer);
            }
        }
        Ok(Self {
            peers: by_name,
            io,
            sink,
            in_flight: AtomicUsize::new(0),
            floors: Floors::new(floor_dir),
            clock: Box::new(|| {
                // Before 1970 no key is retired; a clock that far wrong fails every TLS peer first.
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |since| {
                        i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
                    })
            }),
        })
    }

    /// Replace the Host clock that key retirement is read by (tests).
    #[must_use]
    pub fn with_clock(mut self, clock: impl Fn() -> i64 + Send + Sync + 'static) -> Self {
        self.clock = Box::new(clock);
        self
    }

    fn slot(&self) -> Option<Slot<'_>> {
        let before = self.in_flight.fetch_add(1, Ordering::AcqRel);
        if before >= MAX_IN_FLIGHT {
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
            return None;
        }
        Some(Slot(&self.in_flight))
    }

    /// Fetch the configured card, verify it, pick its interface; journal ONE verdict.
    /// Returns the interface URL and the verifying `kid`.
    // maos-control: a2a_card_admit
    fn verified_interface(&self, peer: &OutboundPeer) -> Result<(String, String), Refusal> {
        let verdict = |kid: Option<String>, code: &'static str| {
            (self.sink)(&A2aCardRow::Verdict(A2aCardVerdict {
                peer: peer.name.clone(),
                kid,
                verdict: code,
            }))
            .then_some(())
            .ok_or(Refusal::Card("card_verdict_not_recorded"))
        };
        let refused = |kid: Option<String>, code: &'static str| match verdict(kid, code) {
            Ok(()) => Refusal::Card(code),
            Err(not_recorded) => not_recorded,
        };
        let bytes = match self.io.http_get(&peer.card_url) {
            Ok(bytes) if bytes.len() <= MAX_BODY_BYTES => bytes,
            Ok(_) => {
                verdict(None, "card_too_large")?;
                return Err(Refusal::Card("card_too_large"));
            }
            Err(error) => {
                let code = policy_code(&error).unwrap_or("card_fetch_failed");
                verdict(None, code)?;
                return Err(if code == "card_fetch_failed" {
                    Refusal::Transport
                } else {
                    Refusal::Card(code)
                });
            }
        };
        let now = (self.clock)();
        let Ok(card) = parse_strict_json(&bytes) else {
            return Err(refused(None, "card_malformed"));
        };
        if let Err(error) = signature_entries(&card) {
            return Err(refused(None, jws_code(error)));
        }
        let pins: Vec<&PinnedKey> = peer.keys.iter().filter(|pin| !pin.retired(now)).collect();
        if pins.is_empty() {
            return Err(refused(None, "card_key_retired"));
        }
        let trusted: Vec<&TrustedKey> = pins.iter().map(|pin| &pin.key).collect();
        let verified = verify_card_by(&card, &trusted)
            .and_then(|kids| signing_payload(&card).map(|payload| (kids, payload)));
        let (kids, payload) = match verified {
            Ok(verified) => verified,
            Err(error) => return Err(refused(None, jws_code(error))),
        };
        let only_retiring = pins
            .iter()
            .filter(|pin| kids.iter().any(|kid| kid == pin.key.kid()))
            .all(|pin| pin.retire_after.is_some());
        let kid = kids[0].clone();
        let interface = card
            .get("supportedInterfaces")
            .and_then(Value::as_array)
            .and_then(|all| {
                all.iter().find_map(|entry| {
                    (entry.get("protocolBinding").and_then(Value::as_str) == Some(JSONRPC_BINDING)
                        && entry.get("protocolVersion").and_then(Value::as_str)
                            == Some(PROTOCOL_VERSION))
                    .then(|| entry.get("url").and_then(Value::as_str))
                    .flatten()
                })
            });
        let Some(interface) = interface else {
            return Err(refused(Some(kid), "card_interface_missing"));
        };
        // The signature binds the card, not where it was fetched from: a card signed by the
        // pinned key must still not send us to another origin than the configured one.
        if Origin::of(interface).as_ref() != Some(&peer.origin) {
            return Err(refused(Some(kid), "card_origin_mismatch"));
        }
        // The floor is raised durably here, before the row that says `verified`.
        let admitted = admit(
            &self.floors,
            &Verified {
                peer: &peer.name,
                card: &card,
                payload: &payload,
                kid: &kid,
                only_retiring,
                card_version: peer.card_version.as_deref(),
            },
            now,
            |card_sha256| {
                (self.sink)(&A2aCardRow::Change {
                    peer: peer.name.clone(),
                    kid: kid.clone(),
                    card_sha256,
                })
            },
        );
        if let Err(code) = admitted {
            return Err(refused(Some(kid), code));
        }
        verdict(Some(kid.clone()), "verified")?;
        Ok((interface.to_owned(), kid))
    }

    /// One JSON-RPC call; returns `result` of a well-formed answer.
    fn call(
        &self,
        peer: &OutboundPeer,
        interface: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, CallFailure> {
        let body = serde_json::to_vec(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        }))
        .map_err(|_| CallFailure::Transport)?;
        let authorization = peer.bearer.as_ref().map(|b| format!("Bearer {b}"));
        let mut headers = vec![
            ("Content-Type", "application/json"),
            ("Accept", "application/json"),
            ("A2A-Version", PROTOCOL_VERSION),
        ];
        if let Some(value) = &authorization {
            headers.push(("Authorization", value));
        }
        let HttpExchange { status, body, .. } = self
            .io
            .http_post_exchange(interface, &body, &headers, "")
            .map_err(|error| match policy_code(&error) {
                Some(code) => CallFailure::Policy(code),
                None => CallFailure::Transport,
            })?;
        if !(200..300).contains(&status) || body.len() > MAX_BODY_BYTES {
            return Err(CallFailure::Status(status));
        }
        let reply = parse_strict_json(&body).map_err(|_| CallFailure::Invalid)?;
        // The envelope is exactly `jsonrpc`, `id` and one of `result` / `error`.
        let object = reply.as_object().ok_or(CallFailure::Invalid)?;
        let outcome_members =
            usize::from(object.contains_key("result")) + usize::from(object.contains_key("error"));
        if object.len() != 3
            || outcome_members != 1
            || !object.contains_key("jsonrpc")
            || !object.contains_key("id")
            || object.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
            || object.get("id").and_then(Value::as_i64) != Some(1)
        {
            return Err(CallFailure::Invalid);
        }
        if let Some(error) = reply.get("error") {
            let code = error.get("code").and_then(Value::as_i64);
            return Err(CallFailure::Rpc(code));
        }
        reply.get("result").cloned().ok_or(CallFailure::Invalid)
    }

    fn with_peer(
        &self,
        peer: &str,
        run: impl FnOnce(&OutboundPeer, &str, &str) -> OperatorOutcome,
    ) -> OperatorOutcome {
        let Some(peer) = self.peers.get(peer) else {
            return OperatorOutcome::NotFound {
                code: "a2a_peer_not_configured".into(),
                detail: "no such outbound A2A peer".into(),
            };
        };
        let Some(_slot) = self.slot() else {
            return OperatorOutcome::Conflict {
                code: "a2a_outbound_busy".into(),
                detail: "too many outbound A2A operations in flight".into(),
            };
        };
        match self.verified_interface(peer) {
            Ok((interface, kid)) => run(peer, &interface, &kid),
            Err(Refusal::Card(code)) => OperatorOutcome::Conflict {
                code: format!("a2a_{code}"),
                detail: "the peer's card was refused; nothing was sent".into(),
            },
            Err(Refusal::Transport) => OperatorOutcome::Failed {
                code: "a2a_card_fetch_failed".into(),
                detail: "the peer's card could not be fetched; nothing was sent".into(),
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum CallFailure {
    Policy(&'static str),
    Transport,
    Status(u16),
    Rpc(Option<i64>),
    Invalid,
}

impl CallFailure {
    fn outcome(self) -> OperatorOutcome {
        match self {
            Self::Policy(code) => OperatorOutcome::Conflict {
                code: format!("a2a_{code}"),
                detail: "the peer's interface was refused by the outbound policy".into(),
            },
            Self::Transport => OperatorOutcome::Failed {
                code: "a2a_peer_unreachable".into(),
                detail: "the peer could not be reached".into(),
            },
            Self::Status(status) => OperatorOutcome::Failed {
                code: "a2a_peer_status".into(),
                detail: format!("the peer answered HTTP {status}"),
            },
            Self::Rpc(code) => OperatorOutcome::Failed {
                code: "a2a_peer_error".into(),
                detail: match code {
                    Some(code) => format!("the peer answered JSON-RPC error {code}"),
                    None => "the peer answered a JSON-RPC error".into(),
                },
            },
            Self::Invalid => OperatorOutcome::Failed {
                code: "a2a_peer_reply_invalid".into(),
                detail: "the peer's reply is not a valid A2A v1.0 result".into(),
            },
        }
    }
}

fn random_message_id() -> Option<String> {
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).ok()?;
    Some(format!("maos-{}", hex::encode(bytes)))
}

/// Unicode format characters that reorder, hide or break text: bidi embeddings, overrides and
/// isolates, the directional marks, zero-width characters, the byte-order mark, the line and
/// paragraph separators (U+2028, U+2029), the Mongolian vowel separator (U+180E) and the tag
/// block (U+E0000..=U+E007F).
///
/// The list is closed: a character not named here is kept. Extending it is a reviewed change
/// (and a row in the table test), never a silent one.
fn is_format_char(c: char) -> bool {
    matches!(
        c,
        '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{061C}'
            | '\u{200B}'..='\u{200D}'
            | '\u{2060}'
            | '\u{FEFF}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{180E}'
            | '\u{E0000}'..='\u{E007F}'
    )
}

/// Strip control and format characters (keeping `\n` and `\t`) and cut at `max` bytes on a
/// char boundary.
fn sanitize_chars(chars: impl Iterator<Item = char>, max: usize) -> String {
    let mut out = String::new();
    for c in chars {
        let c = match c {
            '\n' | '\t' => c,
            '\r' => continue,
            c if c.is_control() || is_format_char(c) => continue,
            c => c,
        };
        if out.len() + c.len_utf8() > max {
            break;
        }
        out.push(c);
    }
    out
}

/// A task value -> `(id, state name)`; the id is a validated identifier, the state a known name.
fn task_core(task: &Value) -> Option<(String, &'static str)> {
    let id = task
        .get("id")?
        .as_str()
        .filter(|id| peer_valid_id(id))?
        .to_owned();
    let state = TaskState::parse(task.get("status")?.get("state")?.as_str()?)?;
    Some((id, state.as_str()))
}

/// Text parts joined by `\n`, sanitized and bounded.
fn joined<'a>(lines: impl Iterator<Item = &'a str>) -> String {
    let mut first = true;
    let chars = lines.flat_map(move |text| {
        let newline = (!first).then_some('\n');
        first = false;
        newline.into_iter().chain(text.chars())
    });
    sanitize_chars(chars, MAX_REPLY_TEXT_BYTES)
}

/// Text of the task's artifacts and status message, sanitized and bounded.
fn task_text(task: &Value) -> String {
    let artifacts = task
        .get("artifacts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    let message = task.get("status").and_then(|s| s.get("message"));
    let lines = artifacts
        .chain(message)
        .flat_map(|item| {
            item.get("parts")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        })
        .filter_map(|part| part.get("text").and_then(Value::as_str));
    joined(lines)
}

/// What a peer answered to `SendMessage`.
enum Sent {
    Task((String, &'static str)),
    Message(String),
}

/// The v1.0 `SendMessageResponse` payload: exactly one of `task` or `message`.
fn sent(result: &Value) -> Result<Sent, CallFailure> {
    match (result.get("task"), result.get("message")) {
        (Some(task), None) => task_core(task).map(Sent::Task).ok_or(CallFailure::Invalid),
        (None, Some(message)) => message_text(message).map(Sent::Message),
        _ => Err(CallFailure::Invalid),
    }
}

/// Text of the agent's `Message` reply, sanitized and bounded. A message that is not the
/// agent's, or that carries no usable text, is refused rather than reported as an answer.
fn message_text(message: &Value) -> Result<String, CallFailure> {
    if message.get("role").and_then(Value::as_str) != Some("ROLE_AGENT") {
        return Err(CallFailure::Invalid);
    }
    let text = joined(
        message
            .get("parts")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|part| part.get("text").and_then(Value::as_str)),
    );
    (!text.is_empty())
        .then_some(text)
        .ok_or(CallFailure::Invalid)
}

impl A2aOutboundPort for A2aOutbound {
    fn send(&self, peer: &str, text: &str) -> OperatorOutcome {
        if text.trim().is_empty()
            || text.len() > MAX_TEXT_BYTES
            || text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        {
            return OperatorOutcome::Invalid {
                code: "a2a_text_invalid".into(),
                detail: format!(
                    "`text` must be 1..={MAX_TEXT_BYTES} bytes without control characters"
                ),
            };
        }
        self.with_peer(peer, |configured, interface, kid| {
            let Some(message_id) = random_message_id() else {
                return OperatorOutcome::Failed {
                    code: "a2a_send_failed".into(),
                    detail: "message id entropy unavailable".into(),
                };
            };
            let params = json!({
                "message": {
                    "messageId": message_id,
                    "role": "ROLE_USER",
                    "parts": [{ "text": text }],
                },
                "configuration": { "returnImmediately": true },
            });
            match self
                .call(configured, interface, "SendMessage", params)
                .and_then(|result| sent(&result))
            {
                Ok(Sent::Task((task_id, state))) => OperatorOutcome::Completed(json!({
                    "peer": configured.name,
                    "task_id": task_id,
                    "state": state,
                    "kid": kid,
                })),
                // A peer that answered outright: nothing to poll, so the reply is the report.
                Ok(Sent::Message(text)) => OperatorOutcome::Completed(json!({
                    "peer": configured.name,
                    "kid": kid,
                    "text": text,
                })),
                Err(failure) => failure.outcome(),
            }
        })
    }

    fn poll(&self, peer: &str, task_id: &str) -> OperatorOutcome {
        if !peer_valid_id(task_id) {
            return OperatorOutcome::Invalid {
                code: "a2a_task_id_invalid".into(),
                detail: "task id must be 1..=128 characters of [A-Za-z0-9._~:-]".into(),
            };
        }
        self.with_peer(peer, |configured, interface, kid| {
            match self
                .call(configured, interface, "GetTask", json!({ "id": task_id }))
                // v1.0 `GetTask` answers the bare `Task` (no `SendMessageResponse` wrapper).
                .and_then(|result| match task_core(&result) {
                    Some((id, state)) if id == task_id => Ok((id, state, task_text(&result))),
                    _ => Err(CallFailure::Invalid),
                }) {
                Ok((task_id, state, text)) => {
                    let mut report = json!({
                        "peer": configured.name,
                        "task_id": task_id,
                        "state": state,
                        "kid": kid,
                    });
                    if !text.is_empty() {
                        report["text"] = text.into();
                    }
                    OperatorOutcome::Completed(report)
                }
                Err(failure) => failure.outcome(),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Integration with 23-1 (`IoError::Timeout`): a deadline is a transport failure, never a
    /// policy refusal.
    #[test]
    fn a_deadline_is_a_transport_failure_not_a_policy_refusal() {
        assert_eq!(policy_code(&IoError::Timeout), None);
    }

    #[test]
    fn origin_parses_defaults_and_refuses_userinfo() {
        let a = Origin::of("https://Agents.Example.com/x?y=1").unwrap();
        assert_eq!(
            a,
            Origin::of("https://agents.example.com:443/other").unwrap()
        );
        assert_ne!(a, Origin::of("http://agents.example.com/x").unwrap());
        assert_eq!(Origin::of("http://127.0.0.1:8080/a").unwrap().port, 8080);
        assert!(Origin::of("https://user@host/").is_none());
        assert!(Origin::of("https://host:/").is_none());
        assert!(Origin::of("ftp://host/").is_none());
        assert!(Origin::of("https://host/#frag").is_none());
        assert_eq!(Origin::of("http://[::1]:9/").unwrap().host, "[::1]");
    }

    #[test]
    fn sanitize_strips_controls_and_cuts_on_a_char_boundary() {
        assert_eq!(sanitize_chars("a\u{1b}[31mb\r\nc".chars(), 64), "a[31mb\nc");
        assert_eq!(sanitize_chars("ééé".chars(), 3), "é");
    }

    /// The refusal codes are matched by string against what the policy and the transport
    /// say; a wording change upstream must fail here, not relabel a refusal.
    #[test]
    fn policy_codes_are_pinned() {
        let pinned = [
            "outbound_http_refused",
            "outbound_loopback_refused",
            "outbound_link_local_refused",
            "outbound_private_refused",
            "outbound_reserved_refused",
            "outbound_redirect_refused",
            "outbound_unresolved",
            "outbound_url_invalid",
            "outbound_unbound_refused",
        ];
        let codes: Vec<&str> = POLICY_CODES.iter().map(|r| r.code()).collect();
        assert_eq!(codes, pinned);
        for code in pinned {
            assert_eq!(
                policy_code(&IoError::Transport(code.to_owned())),
                Some(code),
                "{code}"
            );
            assert_eq!(
                policy_code(&IoError::InvalidUrl(code.to_owned())),
                Some(code),
                "{code}"
            );
        }
        let redirect = Some("outbound_redirect_refused");
        for status in [
            "status 301",
            "status 302",
            "status 307",
            "status 308",
            "status 399",
        ] {
            assert_eq!(
                policy_code(&IoError::Transport(status.to_owned())),
                redirect,
                "{status}"
            );
        }
        for plain in [
            "status 200",
            "status 404",
            "status 500",
            "status 30",
            "status 3000",
            "connection refused",
            "",
        ] {
            assert_eq!(
                policy_code(&IoError::Transport(plain.to_owned())),
                None,
                "{plain}"
            );
        }
        assert_eq!(
            policy_code(&IoError::Decode("outbound_http_refused".into())),
            None
        );
    }
}
