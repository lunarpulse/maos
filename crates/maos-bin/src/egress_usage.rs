//! Worker egress usage metering (Story 26.3, ADR-046 26.3 amendment; Story 29.3).
//!
//! One [`WorkerMeter`] is created with each Worker's proxy and carries that Worker's PID, task
//! binding, the daemon's provider endpoints and the Worker's daemon-bound models; the reply can only
//! supply token counts. Each dispatched inference attempt to a configured provider endpoint is
//! journaled as a pending record and confirmed durable before the proxy writes the first upstream
//! byte, and then produces exactly one cost frame: the validated usage, or a typed unknown. An
//! attempt the daemon never finished (a crash) is finalized at the next daemon start as an
//! `attempt_unsettled` unknown, never as zero and never by resending. Retained state is two counts
//! and flags, never reply text: the provider and model of a row are daemon constants, never read
//! from the reply.
//!
//! Debit ownership (Story 35.5, AD-20): a Worker whose subject the daemon bound to a budget
//! ([`WorkerMeter::with_budget`]) has this meter as the sole debit owner of its attempts. Before
//! the upstream connect it judges the request body, reserves the bounded liability in the budget
//! ledger under the router's own admission rules and holds the reservation until the first
//! request byte: a refusal answers HTTP 503 with its code and opens no upstream connection, and
//! an attempt that ends before the write-ahead step releases the reservation. After that step it
//! settles at the usage read from the reply, or stays charged at its reservation when usage is
//! unknown. A Worker with no bound subject (`warn`-unbudgeted, or schema 1) is metered and
//! journaled exactly as before and never touches the budget ledger; native router attempts are
//! the guarded driver's and never pass here.

// maos-control: budget_spend_guard

use maos_domain::{
    cost::{
        AttributionConfidence, AttributionSource, CostAttributionPayload, CostDimension,
        CostFrameBody, PrincipalRef, UsageFrame, UsageUnknownReason,
    },
    host_grant::EgressDestination,
};
use maos_egress::{Attempt, BeginOutcome, JournalError, StreamEnd, UsageObserver, UsageSink};
use maos_kernel_core::iac::transparency_log::TransparencyLogAdapter;
use serde::{de, Deserialize, Deserializer};
use serde_json::Number;
use std::{collections::BTreeMap, fmt, io, sync::Arc};

use crate::budget_control::{BudgetControl, EgressReservation};
use crate::egress_budget::{self, Binding};

/// The bound on one buffered JSON document, one SSE line, or the whitespace before either. A
/// larger reply is unknown, not partial.
pub const MAX_BUFFERED: usize = 4 * 1024 * 1024;

/// The model of a row no daemon binding applies to. The reply's own `model` text is
/// provider-controlled and is never persisted.
pub const UNAVAILABLE_MODEL: &str = "unavailable";

/// The longest daemon-configured model identifier.
pub const MAX_MODEL_LEN: usize = 128;

/// A provider API family a configured endpoint speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    /// Anthropic: `/v1/messages` and its OpenAI-compatible `/v1/chat/completions`.
    Anthropic,
    /// OpenAI: `/v1/chat/completions` and `/v1/responses`.
    OpenAi,
}

/// The inference route a request addresses, which fixes the schema its usage is read in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    Messages,
    Chat,
    Responses,
}

impl ProviderKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        [Self::Anthropic, Self::OpenAi]
            .into_iter()
            .find(|kind| kind.name() == name)
    }

    /// The route only if this provider serves it for inference; token counting and the rest are
    /// not inference attempts.
    pub(crate) fn route(self, path: &str) -> Option<Route> {
        match (self, path) {
            (Self::Anthropic, "/v1/messages") => Some(Route::Messages),
            // Anthropic's OpenAI-compatible endpoint is paid Anthropic spend read in the Chat
            // schema.
            (Self::Anthropic, "/v1/chat/completions") => Some(Route::Chat),
            (Self::OpenAi, "/v1/chat/completions") => Some(Route::Chat),
            (Self::OpenAi, "/v1/responses") => Some(Route::Responses),
            _ => None,
        }
    }
}

/// The public endpoints a daemon meters unless told otherwise.
pub fn default_providers() -> Vec<(EgressDestination, ProviderKind)> {
    [
        ("api.anthropic.com:443", ProviderKind::Anthropic),
        ("api.openai.com:443", ProviderKind::OpenAi),
    ]
    .into_iter()
    .filter_map(|(authority, kind)| Some((authority.to_owned().try_into().ok()?, kind)))
    .collect()
}

/// A model identifier a daemon may bind: bounded, printable, no whitespace or control text. `/` and
/// `@` are outside the alphabet, so no URI, path or `user:pass@host` userinfo form is a model.
pub fn valid_model(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= MAX_MODEL_LEN
        // Credential-shaped or token-like labels are not models: the log's redactor would rewrite
        // them, and a label is printed by the report.
        && maos_domain::cost::encode_identity(model) == model
        // A run of 32 or more hex digits, in either case, is token-shaped.
        && !model
            .split(|c: char| !c.is_ascii_hexdigit())
            .any(|run| run.len() >= 32)
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:+-".contains(&b))
}

/// The daemon-configured provider/model of each host grant (Story 29.3), keyed by the exact
/// `(attested_image, signing_key_id)` of the grant. Daemon-only: no request, reply, Worker
/// environment or manifest field reaches it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelBindings(Vec<(String, String, ProviderKind, String)>);

impl ModelBindings {
    /// Parse the optional `[grant.egress_models]` table of each `[[grant]]` (`provider = "model"`)
    /// of the operator's host-grant file. Any malformed, duplicate or unsupported entry rejects
    /// the whole set: a binding is used only whole.
    ///
    /// # Errors
    /// A fixed description naming the grant index, never the offending value.
    pub fn parse(text: &str) -> Result<Self, String> {
        let root: toml::Value = toml::from_str(text).map_err(|_| "toml parse failed".to_owned())?;
        let Some(grants) = root.get("grant").and_then(|g| g.as_array()) else {
            return Ok(Self::default());
        };
        let mut out: Vec<(String, String, ProviderKind, String)> = Vec::new();
        // Key uniqueness holds across EVERY grant, bound or not: admission picks the first grant of
        // a key, so a second grant of the same key must never supply the model.
        let mut keyed: Vec<(&str, &str)> = Vec::new();
        for (i, grant) in grants.iter().enumerate() {
            let text = |name: &str| grant.get(name).and_then(|v| v.as_str());
            if let (Some(image), Some(key)) = (text("attested_image"), text("signing_key_id")) {
                if keyed.contains(&(image, key)) {
                    return Err(format!("grant[{i}]: duplicate grant key"));
                }
                keyed.push((image, key));
            }
        }
        for (i, grant) in grants.iter().enumerate() {
            let Some(models) = grant.get("egress_models") else {
                continue;
            };
            let field = |name: &str| {
                grant
                    .get(name)
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| format!("grant[{i}]: missing {name}"))
            };
            let (image, key) = (field("attested_image")?, field("signing_key_id")?);
            let table = models
                .as_table()
                .ok_or_else(|| format!("grant[{i}].egress_models: expected a table"))?;
            for (provider, model) in table {
                let kind = ProviderKind::parse(provider)
                    .ok_or_else(|| format!("grant[{i}].egress_models: unsupported provider"))?;
                let model = model
                    .as_str()
                    .filter(|model| valid_model(model))
                    .ok_or_else(|| format!("grant[{i}].egress_models: invalid model"))?;
                out.push((image.to_owned(), key.to_owned(), kind, model.to_owned()));
            }
        }
        Ok(Self(out))
    }

    /// The bindings of the host-grant text the grants themselves were parsed from (one read, so no
    /// swap between the grant and its binding). Invalid text binds nothing and warns without
    /// echoing its content: rows of an unbound Worker are explicitly unpriced.
    pub fn parse_or_unbound(text: &str) -> Self {
        Self::parse(text).unwrap_or_else(|reason| {
            eprintln!("maos run: model bindings ignored ({reason}); egress usage is unpriced");
            Self::default()
        })
    }

    /// The bindings of the grant admitted for exactly this host-verified identity. No wildcard.
    pub fn resolve(
        &self,
        attested_image: &str,
        signing_key_id: &str,
    ) -> Vec<(ProviderKind, String)> {
        self.0
            .iter()
            .filter(|(image, key, _, _)| image == attested_image && key == signing_key_id)
            .map(|(_, _, kind, model)| (*kind, model.clone()))
            .collect()
    }
}

/// A Worker's usage meter, bound at proxy creation. Holds no mutable state of its own.
pub struct WorkerMeter {
    log: Arc<TransparencyLogAdapter>,
    pid: u32,
    task_ref: Option<String>,
    providers: Vec<(EgressDestination, ProviderKind)>,
    /// The models the daemon bound to this Worker's grant, snapshotted at admission.
    models: Vec<(ProviderKind, String)>,
    /// The nonce of the root that owns this Worker's proxy: recorded on every pending row.
    root: u32,
    /// The budget subject and controller of a budgeted Worker; `None` meters without debiting.
    budget: Option<Binding>,
}

impl WorkerMeter {
    pub fn new(
        log: Arc<TransparencyLogAdapter>,
        pid: u32,
        task_ref: Option<String>,
        providers: Vec<(EgressDestination, ProviderKind)>,
        models: Vec<(ProviderKind, String)>,
        root: u32,
    ) -> Self {
        Self {
            log,
            pid,
            task_ref,
            providers,
            models,
            root,
            budget: None,
        }
    }

    /// Make this meter the debit owner of its Worker's attempts under `binding`.
    #[must_use]
    pub fn with_budget(mut self, binding: Binding) -> Self {
        self.budget = Some(binding);
        self
    }

    /// Mint one attempt's id and ticket. Nothing is journaled or reserved yet: the pending record
    /// is written by [`Ticket::open`] at the write-ahead step, after the upstream connect, so an
    /// attempt that never connects leaves no row.
    fn mint(&self, kind: ProviderKind) -> Result<Ticket, JournalError> {
        let mut raw = [0u8; 16];
        getrandom::fill(&mut raw).map_err(|_| JournalError)?;
        // Dashes keep every hex run short: a 32-hex run is rewritten by the log's redactor.
        let id = format!(
            "e29-{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}",
            raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7], raw[8], raw[9],
            raw[10], raw[11], raw[12], raw[13], raw[14], raw[15]
        );
        Ok(Ticket {
            log: Arc::clone(&self.log),
            id,
            root: self.root,
            pid: self.pid,
            task_ref: self.task_ref.clone(),
            provider: kind.name(),
            model: self
                .models
                .iter()
                .find_map(|(bound, model)| (*bound == kind).then(|| model.clone())),
            dispatch_ns: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64,
            opened: false,
            charge: None,
        })
    }

    /// A budgeted Worker's attempt: judge the body, then reserve the liability in the ledger,
    /// both before the upstream connect and before any row of the egress journal. A refusal is a
    /// stable code and holds nothing.
    fn begin_budgeted(
        &self,
        binding: &Binding,
        kind: ProviderKind,
        attempt: &Attempt<'_>,
    ) -> Result<BeginOutcome, JournalError> {
        // Token counting is not an inference attempt: forwarded with no reservation and no row.
        if kind == ProviderKind::Anthropic && attempt.route == "/v1/messages/count_tokens" {
            return Ok(BeginOutcome::Unmetered);
        }
        let policy = binding.control.policy();
        let bound = self
            .models
            .iter()
            .find_map(|(bound, model)| (*bound == kind).then_some(model.as_str()));
        let judged = match egress_budget::judge(
            kind,
            attempt.route,
            bound,
            |model| policy.price(kind.name(), model),
            attempt.body,
            attempt.content_encoded,
            policy.max_attempt_num,
        ) {
            Ok(judged) => judged,
            Err(code) => return Ok(BeginOutcome::Refused(code)),
        };
        // The judge accepted the route, so it is one the provider serves for inference.
        let Some(route) = kind.route(attempt.route) else {
            return Ok(BeginOutcome::Refused("budget_route_unpriced"));
        };
        let mut ticket = self.mint(kind)?;
        match binding.control.reserve_egress(
            &ticket.id,
            &binding.subject,
            self.pid,
            judged.price,
            judged.liability,
        ) {
            Ok(reservation) => {
                ticket.charge = Some((Arc::clone(&binding.control), reservation));
            }
            Err(code) => return Ok(BeginOutcome::Refused(code)),
        }
        Ok(BeginOutcome::Metered(Box::new(Reader::new(ticket, route))))
    }
}

/// One attempt: settled at most once, by consuming it. Its pending record is written at the
/// write-ahead step ([`Ticket::open`]); a ticket that never reached it journals nothing and, when
/// budgeted, releases its reservation.
struct Ticket {
    log: Arc<TransparencyLogAdapter>,
    id: String,
    root: u32,
    pid: u32,
    task_ref: Option<String>,
    provider: &'static str,
    /// The daemon-bound model; `None` is explicitly unpriced.
    model: Option<String>,
    dispatch_ns: u64,
    /// The pending record is written: from here the attempt settles and is never released.
    opened: bool,
    /// The held budget reservation of a budgeted Worker's attempt, and the controller that owns
    /// it. Taken by exactly one of settle, release or drop.
    charge: Option<(Arc<BudgetControl>, EgressReservation)>,
}

impl Drop for Ticket {
    /// A ticket that is dropped without being settled never leaks its reservation: before the
    /// write-ahead step nothing was sent, so it is released; after it, it stays charged at its
    /// reservation and only its outstanding slot is freed.
    fn drop(&mut self) {
        if let Some((control, reservation)) = self.charge.take() {
            if self.opened {
                control.settle_egress(reservation, None);
            } else {
                control.release_egress(reservation);
            }
        }
    }
}

impl Ticket {
    /// Journal the attempt before dispatch: a durable pending record whose body is the typed
    /// unknown the attempt becomes if nothing settles it. `Err` means nothing may be dispatched.
    fn open(&mut self) -> io::Result<()> {
        let body = self.frame(Err(UsageUnknownReason::AttemptUnsettled))?;
        self.log
            .egress_attempt_begin(&self.id, self.root, self.pid, self.dispatch_ns, &body)
            .map_err(|_| io::Error::other("egress attempt journal write failed"))?;
        self.opened = true;
        Ok(())
    }
    fn frame(&self, outcome: Result<(u32, u32), UsageUnknownReason>) -> io::Result<Vec<u8>> {
        let mut dimensions = BTreeMap::new();
        let mut unpriced = false;
        let usage_unknown = match outcome {
            Ok((input, output)) => {
                dimensions.insert(CostDimension::TokensIn, i64::from(input));
                dimensions.insert(CostDimension::TokensOut, i64::from(output));
                // Without a bound model no price applies: known positive tokens are explicitly
                // unpriced, never a zero cost. With one, the report prices at read time.
                unpriced = self.model.is_none() && (input > 0 || output > 0);
                None
            }
            Err(reason) => Some(reason),
        };
        let frame = UsageFrame {
            body: CostFrameBody {
                payload: CostAttributionPayload {
                    schema_version: 2,
                    timestamp_ns: self.dispatch_ns,
                    spirit_pid: self.pid,
                    provider: self.provider.to_owned(),
                    model: self
                        .model
                        .clone()
                        .unwrap_or_else(|| UNAVAILABLE_MODEL.to_owned()),
                    // The Worker's principal is not bound at proxy creation: unavailable, never
                    // the orchestrator's.
                    principal: PrincipalRef::Unattributed,
                    attribution_source: AttributionSource::WriteTargetProxy,
                    attribution_confidence: AttributionConfidence::Unknown,
                    dimensions,
                },
                task_ref: self.task_ref.clone(),
            },
            usage_unknown,
            unpriced,
            attempt: Some(self.id.clone()),
        };
        serde_json::to_vec(&frame).map_err(io::Error::other)
    }

    /// Settle in one transaction: the cost frame in, the pending record out. A transaction that
    /// fails keeps neither, so the record stays pending for recovery; nothing is resent.
    ///
    /// A budgeted attempt then settles its reservation at `budget_usage` (the observed usage as
    /// the row prices it) or leaves it charged at its reservation (`None`, or when the cost frame
    /// could not be written).
    fn settle(
        mut self,
        outcome: Result<(u32, u32), UsageUnknownReason>,
        budget_usage: Option<(u32, u32)>,
    ) -> io::Result<()> {
        let bytes = self.frame(outcome)?;
        // `false`: recovery already finalized it; the attempt is accounted for exactly once.
        let written = self
            .log
            .egress_attempt_settle(&self.id, &bytes)
            .map(|_| ())
            .map_err(|_| io::Error::other("cost frame write failed"));
        if let Some((control, reservation)) = self.charge.take() {
            control.settle_egress(reservation, written.as_ref().ok().and(budget_usage));
        }
        written
    }
}

impl Ticket {
    /// Close a journaled attempt that stopped before its first request byte: the pending record
    /// becomes a typed not-delivered unknown (no tokens, no price) and a budgeted reservation is
    /// released, as nothing was sent for the provider to bill.
    fn settle_unsent(mut self) -> io::Result<()> {
        let written = self
            .frame(Err(UsageUnknownReason::NotDelivered))
            .and_then(|bytes| {
                self.log
                    .egress_attempt_settle(&self.id, &bytes)
                    .map(|_| ())
                    .map_err(|_| io::Error::other("cost frame write failed"))
            });
        if let Some((control, reservation)) = self.charge.take() {
            control.release_egress(reservation);
        }
        written
    }
}

impl UsageSink for WorkerMeter {
    fn begin(&self, attempt: &Attempt<'_>) -> Result<BeginOutcome, JournalError> {
        if attempt.method != "POST" {
            return Ok(BeginOutcome::Unmetered);
        }
        // Only the daemon's provider endpoints, and only the routes that provider serves: a
        // granted destination that merely answers on an inference path is not provider spend.
        let Some(kind) = self
            .providers
            .iter()
            .find_map(|(destination, kind)| (destination == attempt.destination).then_some(*kind))
        else {
            return Ok(BeginOutcome::Unmetered);
        };
        if let Some(binding) = &self.budget {
            return self.begin_budgeted(binding, kind, attempt);
        }
        let Some(route) = kind.route(attempt.route) else {
            // Token counting is not an inference attempt; any other POST to a bound provider
            // could be paid and unreadable: attributed as unknown, never silently unmetered.
            if kind == ProviderKind::Anthropic && attempt.route == "/v1/messages/count_tokens" {
                return Ok(BeginOutcome::Unmetered);
            }
            return Ok(BeginOutcome::Metered(Box::new(Unmetered {
                ticket: self.mint(kind)?,
            })));
        };
        Ok(BeginOutcome::Metered(Box::new(Reader::new(
            self.mint(kind)?,
            route,
        ))))
    }
}

/// A bound-provider POST on a route outside the meter's list: one typed unknown row.
struct Unmetered {
    ticket: Ticket,
}

impl UsageObserver for Unmetered {
    fn dispatch(&mut self) -> Result<(), JournalError> {
        self.ticket.open().map_err(|_| JournalError)
    }

    fn chunk(&mut self, _bytes: &[u8]) {}

    fn finish(self: Box<Self>, _end: StreamEnd) -> io::Result<()> {
        if !self.ticket.opened {
            return Ok(());
        }
        self.ticket
            .settle(Err(UsageUnknownReason::RouteUnmetered), None)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Undecided,
    /// One JSON document (a non-streaming reply).
    Json,
    /// Server-sent events, one `data:` line at a time.
    Sse,
    Unsupported,
}

struct Reader {
    ticket: Ticket,
    route: Route,
    mode: Mode,
    buffer: Vec<u8>,
    /// Whitespace dropped before the first value; it counts toward the size limit.
    skipped: usize,
    input: Option<u32>,
    output: Option<u32>,
    /// Anthropic's cache token counts (the latest the reply stated), read only to settle a
    /// budgeted attempt: they are billed on top of `input_tokens`. Never part of a cost frame.
    cache_creation: Option<u32>,
    cache_read: Option<u32>,
    /// A cache count was present and not a `u32` count: a budgeted attempt then stays charged.
    cache_bad: bool,
    /// Both counts of the route's schema arrived together in one usage object.
    counted: bool,
    /// Anthropic stream position; events are only valid in order.
    stage: Stage,
    /// The `event:` name of the SSE event being read; cleared at its boundary.
    event: Kind,
    /// The `data:` payloads of the event being read, judged at its boundary.
    pending: Vec<Vec<u8>>,
    pending_bytes: usize,
    /// OpenAI chat stream terminator, and the Responses `response.completed` event.
    done: bool,
    completed: bool,
    invalid: bool,
    oversize: bool,
}

/// Anthropic stream order: `message_start`, then `message_delta`s, then `message_stop`.
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Idle,
    Started,
    Delta,
    Stopped,
}

impl Kind {
    fn named(value: &str) -> Self {
        match value {
            "message_start" => Self::MessageStart,
            "message_delta" => Self::MessageDelta,
            "message_stop" => Self::MessageStop,
            "response.completed" => Self::ResponseCompleted,
            "error" | "response.failed" | "response.incomplete" => Self::Failure,
            _ => Self::Other,
        }
    }
}

/// The event or object `type`, reduced to the values the readers act on. A longer string is never
/// retained.
#[derive(Default, Clone, Copy, PartialEq)]
enum Kind {
    #[default]
    Other,
    MessageStart,
    MessageDelta,
    MessageStop,
    ResponseCompleted,
    /// A provider error or a response that did not complete.
    Failure,
}

impl<'de> Deserialize<'de> for Kind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl de::Visitor<'_> for Visitor {
            type Value = Kind;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a type string")
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<Kind, E> {
                Ok(Kind::named(value))
            }
        }
        deserializer.deserialize_str(Visitor)
    }
}

/// The only keys read: every other field of the reply is skipped by the parser without being
/// built, so a reply's size cannot grow the parse state (and serde_json bounds nesting depth).
#[derive(Deserialize)]
struct Usage {
    input_tokens: Option<Number>,
    output_tokens: Option<Number>,
    prompt_tokens: Option<Number>,
    completion_tokens: Option<Number>,
    cache_creation_input_tokens: Option<Cache>,
    cache_read_input_tokens: Option<Cache>,
}

/// A cache token count, read leniently: a value that is not a `u32` count is `Bad`, never a parse
/// failure, so reading the key cannot change whether an unbudgeted reply parses.
#[derive(Clone, Copy)]
enum Cache {
    Count(u32),
    Bad,
}

impl<'de> Deserialize<'de> for Cache {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> de::Visitor<'de> for Visitor {
            type Value = Cache;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a token count")
            }
            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Cache, E> {
                Ok(u32::try_from(value).map_or(Cache::Bad, Cache::Count))
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<Cache, E> {
                Ok(Cache::Bad)
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<Cache, E> {
                Ok(Cache::Bad)
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<Cache, E> {
                Ok(Cache::Bad)
            }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<Cache, E> {
                Ok(Cache::Bad)
            }
            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Cache, A::Error> {
                while seq.next_element::<de::IgnoredAny>()?.is_some() {}
                Ok(Cache::Bad)
            }
            fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Cache, A::Error> {
                while map
                    .next_entry::<de::IgnoredAny, de::IgnoredAny>()?
                    .is_some()
                {}
                Ok(Cache::Bad)
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

#[derive(Deserialize)]
struct Inner {
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Doc {
    #[serde(default, rename = "type")]
    kind: Kind,
    usage: Option<Usage>,
    message: Option<Inner>,
    response: Option<Inner>,
}

/// A count that is a non-negative integer within `u32`, or `Err` for any other present value.
fn count(value: &Option<Number>) -> Result<Option<u32>, ()> {
    match value {
        None => Ok(None),
        Some(number) => number
            .as_u64()
            .and_then(|count| u32::try_from(count).ok())
            .map(Some)
            .ok_or(()),
    }
}

impl Usage {
    /// `(input, output)` under the route's own key names; the other family's keys are not read.
    fn pair(&self, route: Route) -> Result<(Option<u32>, Option<u32>), ()> {
        let (input, output) = match route {
            Route::Chat => (&self.prompt_tokens, &self.completion_tokens),
            Route::Messages | Route::Responses => (&self.input_tokens, &self.output_tokens),
        };
        Ok((count(input)?, count(output)?))
    }
}

impl Reader {
    fn new(ticket: Ticket, route: Route) -> Self {
        Self {
            ticket,
            route,
            mode: Mode::Undecided,
            buffer: Vec::new(),
            skipped: 0,
            input: None,
            output: None,
            cache_creation: None,
            cache_read: None,
            cache_bad: false,
            counted: false,
            stage: Stage::Idle,
            event: Kind::Other,
            pending: Vec::new(),
            pending_bytes: 0,
            done: false,
            completed: false,
            invalid: false,
            oversize: false,
        }
    }

    /// Note the cache counts of an Anthropic usage object (the latest statement wins). Other
    /// routes' schemas have no such keys, and nothing here touches the cost frame.
    fn note_cache(&mut self, usage: &Usage) {
        if self.route != Route::Messages {
            return;
        }
        for (slot, value) in [
            (&mut self.cache_creation, &usage.cache_creation_input_tokens),
            (&mut self.cache_read, &usage.cache_read_input_tokens),
        ] {
            match value {
                None => {}
                Some(Cache::Count(count)) => *slot = Some(*count),
                Some(Cache::Bad) => self.cache_bad = true,
            }
        }
    }

    /// Both counts of one usage object, or nothing: a count never completes another object's.
    fn whole(&mut self, usage: &Usage) {
        self.note_cache(usage);
        match usage.pair(self.route) {
            // A second complete usage object contradicts the first.
            Ok((Some(_), Some(_))) if self.counted => self.invalid = true,
            Ok((Some(input), Some(output))) => {
                self.input = Some(input);
                self.output = Some(output);
                self.counted = true;
            }
            Ok(_) => {}
            Err(()) => self.invalid = true,
        }
    }

    fn parse(&mut self, bytes: &[u8], sse: bool) {
        let doc = match serde_json::from_slice::<Doc>(bytes) {
            Ok(doc) if doc.kind != Kind::Failure => doc,
            _ => {
                self.invalid = true;
                return;
            }
        };
        if !sse {
            if let Some(usage) = &doc.usage {
                self.whole(usage);
            }
            return;
        }
        // The event name and its data describe one event: a recognized name must agree with the
        // data's own type.
        if self.event != Kind::Other && self.event != doc.kind {
            self.invalid = true;
            return;
        }
        // After the terminator nothing else is evidence.
        if self.done || self.completed || self.stage == Stage::Stopped {
            if doc.usage.is_some() || doc.response.is_some() || doc.kind != Kind::Other {
                self.invalid = true;
            }
            return;
        }
        match (self.route, doc.kind) {
            // Anthropic restates cumulative counts across events: the latest wins, never a sum.
            (Route::Messages, Kind::MessageStart) => {
                if self.stage != Stage::Idle {
                    self.invalid = true;
                    return;
                }
                self.stage = Stage::Started;
                // The start's output is a placeholder; only a delta supplies the final. The input
                // count is the start's own evidence: a later delta never repairs its absence.
                let start = doc.message.and_then(|message| message.usage);
                if let Some(usage) = &start {
                    self.note_cache(usage);
                }
                match start.map(|usage| usage.pair(self.route)) {
                    Some(Ok((Some(input), _))) => self.input = Some(input),
                    _ => self.invalid = true,
                }
            }
            (Route::Messages, Kind::MessageDelta) => {
                if self.stage == Stage::Idle {
                    self.invalid = true;
                    return;
                }
                self.stage = Stage::Delta;
                if let Some(usage) = &doc.usage {
                    self.note_cache(usage);
                    match usage.pair(self.route) {
                        Ok((input, output)) => {
                            self.input = input.or(self.input);
                            self.output = output.or(self.output);
                        }
                        Err(()) => self.invalid = true,
                    }
                }
            }
            (Route::Messages, Kind::MessageStop) => {
                if self.stage == Stage::Delta {
                    self.stage = Stage::Stopped;
                } else {
                    self.invalid = true;
                }
            }
            (Route::Chat, _) => {
                if let Some(usage) = &doc.usage {
                    self.whole(usage);
                }
            }
            (Route::Responses, Kind::ResponseCompleted) => {
                if let Some(usage) = doc.response.and_then(|response| response.usage) {
                    self.whole(&usage);
                    self.completed = true;
                } else {
                    self.invalid = true;
                }
            }
            _ => {}
        }
    }

    fn sse_line(&mut self) {
        let line = std::mem::take(&mut self.buffer);
        let line = line.strip_suffix(b"\r").unwrap_or(&line);
        if line.is_empty() {
            self.event_boundary();
        } else if let Some(name) = line.strip_prefix(b"event:") {
            let name = name.strip_prefix(b" ").unwrap_or(name);
            // A failure event invalidates the exchange at once, whatever its data says.
            self.event = std::str::from_utf8(name).map_or(Kind::Other, Kind::named);
            if self.event == Kind::Failure {
                self.invalid = true;
            }
        } else if let Some(data) = line.strip_prefix(b"data:") {
            let data = data.strip_prefix(b" ").unwrap_or(data);
            // The payload is held until its event ends: the event's name may follow its data, and
            // neither is evidence before both are known. The total is bounded, an empty line
            // counting one byte.
            self.pending_bytes += data.len() + 1;
            if self.pending_bytes > MAX_BUFFERED {
                self.too_big();
                self.pending = Vec::new();
            } else {
                self.pending.push(data.to_vec());
            }
        }
    }

    /// The end of one SSE event: its name and every data payload are judged together.
    fn event_boundary(&mut self) {
        let payloads = std::mem::take(&mut self.pending);
        self.pending_bytes = 0;
        for data in payloads {
            if data == b"[DONE]" {
                // The terminator is data of no named event.
                if self.done || self.event != Kind::Other {
                    self.invalid = true;
                }
                self.done = true;
            } else {
                self.parse(&data, true);
            }
        }
        self.event = Kind::Other;
    }

    fn too_big(&mut self) {
        self.oversize = true;
        self.mode = Mode::Unsupported;
        self.buffer = Vec::new();
    }

    /// Whether the reply carries the route's own completion evidence.
    fn complete(&self) -> bool {
        match (self.mode, self.route) {
            (Mode::Json, _) => self.counted,
            (Mode::Sse, Route::Messages) => {
                self.stage == Stage::Stopped && self.input.is_some() && self.output.is_some()
            }
            (Mode::Sse, Route::Chat) => self.done && self.counted,
            (Mode::Sse, Route::Responses) => self.completed && self.counted,
            _ => false,
        }
    }
}

impl UsageObserver for Reader {
    fn dispatch(&mut self) -> Result<(), JournalError> {
        self.ticket.open().map_err(|_| JournalError)
    }

    fn chunk(&mut self, bytes: &[u8]) {
        let mut bytes = bytes;
        if self.mode == Mode::Undecided {
            let lead = bytes
                .iter()
                .position(|b| !b.is_ascii_whitespace())
                .unwrap_or(bytes.len());
            self.skipped = self.skipped.saturating_add(lead);
            if self.skipped > MAX_BUFFERED {
                self.too_big();
                return;
            }
            bytes = &bytes[lead..];
            let Some(first) = bytes.first() else {
                return;
            };
            self.mode = match first {
                b'{' => Mode::Json,
                b'd' | b'e' | b':' | b'i' | b'r' => Mode::Sse,
                _ => Mode::Unsupported,
            };
        }
        match self.mode {
            Mode::Json => {
                if self.skipped + self.buffer.len() + bytes.len() > MAX_BUFFERED {
                    self.too_big();
                } else {
                    self.buffer.extend_from_slice(bytes);
                }
            }
            Mode::Sse => {
                for &byte in bytes {
                    if byte == b'\n' {
                        self.sse_line();
                    } else if self.buffer.len() >= MAX_BUFFERED {
                        self.too_big();
                        return;
                    } else {
                        self.buffer.push(byte);
                    }
                }
            }
            Mode::Undecided | Mode::Unsupported => {}
        }
    }

    fn finish(mut self: Box<Self>, end: StreamEnd) -> io::Result<()> {
        // Never dispatched: nothing was journaled or sent, whatever the end. Dropping the ticket
        // releases a budgeted attempt's reservation.
        if !self.ticket.opened {
            return Ok(());
        }
        // Journaled but stopped before the first request byte: the pending record is closed as
        // not delivered and a budgeted reservation is released, never left charged.
        if end == StreamEnd::NotSent {
            return self.ticket.settle_unsent();
        }
        let outcome = match end {
            StreamEnd::Interrupted => Err(UsageUnknownReason::Interrupted),
            StreamEnd::ClientGone => Err(UsageUnknownReason::ClientGone),
            // The write-ahead record exists, so the provider may have billed it.
            StreamEnd::NotDelivered | StreamEnd::NotSent => Err(UsageUnknownReason::NotDelivered),
            StreamEnd::Encoded => Err(UsageUnknownReason::Unsupported),
            StreamEnd::Complete => {
                match self.mode {
                    Mode::Json => {
                        let document = std::mem::take(&mut self.buffer);
                        self.parse(&document, false);
                    }
                    Mode::Sse => {
                        if !self.buffer.is_empty() {
                            self.sse_line();
                        }
                        // The end of the stream ends the last event.
                        self.event_boundary();
                    }
                    _ => {}
                }
                if self.oversize {
                    Err(UsageUnknownReason::Oversize)
                } else if self.mode == Mode::Unsupported {
                    Err(UsageUnknownReason::Unsupported)
                } else if self.invalid {
                    Err(UsageUnknownReason::Invalid)
                } else if let (true, Some(input), Some(output)) =
                    (self.complete(), self.input, self.output)
                {
                    Ok((input, output))
                } else {
                    Err(UsageUnknownReason::Missing)
                }
            }
        };
        // A budgeted attempt settles at the usage as the row prices it (Anthropic's cache counts
        // at the input rate); a count that cannot be summed or read leaves it charged.
        let budget_usage = match outcome {
            Ok((input, output)) if !self.cache_bad => {
                egress_budget::settled_input_tokens(input, self.cache_creation, self.cache_read)
                    .map(|input| (input, output))
            }
            _ => None,
        };
        self.ticket.settle(outcome, budget_usage)
    }
}
