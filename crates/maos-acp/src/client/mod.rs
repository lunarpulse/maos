//! Agent Client Protocol, wire version 1: the Host drives one agent over newline-delimited JSON-RPC (Story 38.6).
//! This is not the Agent Communication Protocol server of [`crate::server`].
//!
//! Every line is size-checked and parsed in memory, and only an [`Event`] made of closed enumerations, counts and
//! lengths ever leaves for a journal: no title, name, path, message text or other string the agent chose. What the
//! agent reports (`session/update`) is observed; nothing is done because of it. A message the client refuses ends
//! the run with a typed code and no effect.
// maos-control: foreign_acp_stream

use std::collections::HashSet;
use std::io;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// The longest line, either way.
pub const MAX_LINE: usize = 1 << 20;
/// The longest answer text kept for the caller.
const MAX_ANSWER: usize = 1 << 20;
/// How long a cancelled prompt may take to end.
const CANCEL_GRACE: Duration = Duration::from_secs(5);
/// The longest the agent may take to answer `initialize`, `session/new` or `session/close`.
const REPLY_DEADLINE: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(50);
/// The most permission requests one session may make.
const MAX_REQUESTS: usize = 4096;
/// The longest identifier the agent may give a request, a tool call or an option: they are kept, so their number
/// bounds nothing unless their length does.
const MAX_ID: usize = 256;
/// The most permissions waiting for a human at once; a further one is rejected.
const MAX_ASKS: usize = 4;

pub const CODE_CLOSED: &str = "acp_stream_closed";
pub const CODE_TIMEOUT: &str = "acp_no_reply";
pub const CODE_LINE: &str = "acp_line_too_long";
pub const CODE_NOT_ACP: &str = "acp_not_acp";
pub const CODE_FIELD: &str = "acp_missing_field";
pub const CODE_VERSION: &str = "acp_protocol_version";
pub const CODE_AUTH: &str = "acp_auth_required";
pub const CODE_REPLAYED: &str = "acp_replayed_request";
pub const CODE_IDENTIFIER: &str = "acp_identifier_too_long";
pub const CODE_REFUSED: &str = "acp_request_refused";
/// A session id given twice, or a message that names no session.
pub const CODE_SESSION: &str = "acp_session_identity";
pub const CODE_JOURNAL: &str = "acp_journal_unavailable";

/// What arrived from the agent.
#[derive(Debug)]
pub enum Received {
    /// One line, without its newline.
    Line(Vec<u8>),
    /// Nothing within the wait.
    Idle,
    /// The stream is gone.
    Closed,
}

pub trait Transport {
    /// Send one line; the transport adds the newline.
    ///
    /// # Errors
    /// The stream's.
    fn send(&self, line: &[u8]) -> io::Result<()>;
    fn receive(&self, wait: Duration) -> Received;
}

/// How the Host answers `session/request_permission`. It grants the agent nothing outside its sandbox.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Policy {
    #[default]
    Reject,
    AllowOnce,
    /// Held until [`AcpHost::answered`] says; an expiry there is a rejection.
    Ask,
}

/// The agent's own classification of a tool call, or `Other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    Read,
    Edit,
    Delete,
    Move,
    Search,
    Execute,
    Think,
    Fetch,
    SwitchMode,
    Other,
}

impl ToolKind {
    fn of(value: Option<&Value>) -> Self {
        match value.and_then(Value::as_str) {
            Some("read") => Self::Read,
            Some("edit") => Self::Edit,
            Some("delete") => Self::Delete,
            Some("move") => Self::Move,
            Some("search") => Self::Search,
            Some("execute") => Self::Execute,
            Some("think") => Self::Think,
            Some("fetch") => Self::Fetch,
            Some("switch_mode") => Self::SwitchMode,
            _ => Self::Other,
        }
    }

    /// The closed word for this kind.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Edit => "edit",
            Self::Delete => "delete",
            Self::Move => "move",
            Self::Search => "search",
            Self::Execute => "execute",
            Self::Think => "think",
            Self::Fetch => "fetch",
            Self::SwitchMode => "switch_mode",
            Self::Other => "other",
        }
    }
}

/// Why a prompt turn stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    EndTurn,
    Refusal,
    MaxTokens,
    MaxTurnRequests,
    Cancelled,
    /// A reason this client does not know.
    Unknown,
}

impl Stop {
    fn of(word: &str) -> Self {
        match word {
            "end_turn" => Self::EndTurn,
            "refusal" => Self::Refusal,
            "max_tokens" => Self::MaxTokens,
            "max_turn_requests" => Self::MaxTurnRequests,
            "cancelled" => Self::Cancelled,
            _ => Self::Unknown,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::EndTurn => "end_turn",
            Self::Refusal => "refusal",
            Self::MaxTokens => "max_tokens",
            Self::MaxTurnRequests => "max_turn_requests",
            Self::Cancelled => "cancelled",
            Self::Unknown => "other",
        }
    }
}

/// What the Host answered a permission request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    AllowOnce,
    RejectOnce,
    Cancelled,
}

impl Answer {
    const fn name(self) -> &'static str {
        match self {
            Self::AllowOnce => "allow_once",
            Self::RejectOnce => "reject_once",
            Self::Cancelled => "cancelled",
        }
    }
}

/// Everything about the agent that may be journaled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Initialized {
        auth_methods: usize,
    },
    SessionStarted {
        session: u64,
    },
    PromptSent {
        session: u64,
        bytes: usize,
    },
    ToolObserved {
        session: u64,
        kind: ToolKind,
    },
    Permission {
        session: u64,
        /// The observed call's kind; `Other` for a call the Host never saw.
        kind: ToolKind,
        options: usize,
        answer: Answer,
    },
    UpdateCounts {
        session: u64,
        messages: u64,
        thoughts: u64,
        tool_updates: u64,
        other: u64,
        stale: u64,
    },
    Stopped {
        session: u64,
        stop: Option<Stop>,
        answer_bytes: usize,
    },
    ProtocolError {
        code: &'static str,
    },
}

impl Event {
    /// The row's noun and its fields.
    #[must_use]
    pub fn row(&self) -> (&'static str, Value) {
        match *self {
            Self::Initialized { auth_methods } => {
                ("acp.initialized", json!({ "auth_methods": auth_methods }))
            }
            Self::SessionStarted { session } => {
                ("acp.session_started", json!({ "session": session }))
            }
            Self::PromptSent { session, bytes } => (
                "acp.prompt_sent",
                json!({ "session": session, "bytes": bytes }),
            ),
            Self::ToolObserved { session, kind } => (
                "acp.tool_observed",
                json!({ "session": session, "kind": kind.name() }),
            ),
            Self::Permission {
                session,
                kind,
                options,
                answer,
            } => (
                "acp.permission",
                json!({ "session": session, "kind": kind.name(), "options": options, "answer": answer.name() }),
            ),
            Self::UpdateCounts {
                session,
                messages,
                thoughts,
                tool_updates,
                other,
                stale,
            } => (
                "acp.update_counts",
                json!({ "session": session, "messages": messages, "thoughts": thoughts,
                        "tool_updates": tool_updates, "other": other, "other_session": stale }),
            ),
            Self::Stopped {
                session,
                stop,
                answer_bytes,
            } => (
                "acp.stop_reason",
                json!({ "session": session, "stop": stop.map_or("error", Stop::name), "answer_bytes": answer_bytes }),
            ),
            Self::ProtocolError { code } => ("acp.protocol_error", json!({ "code": code })),
        }
    }
}

/// Why a file request has no result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileError {
    /// The method was not offered.
    Unsupported,
    /// Refused: the agent is told this closed reason as invalid params.
    Refused(&'static str),
    /// The run is over: the request gets no answer.
    Ends(&'static str),
}

/// How the Host takes a file request.
#[derive(Debug)]
pub enum FileReply {
    Done(Result<Value, FileError>),
    /// Waiting for a human; [`AcpHost::file_done`] has the result under this ticket.
    Held(u64),
}

/// The error a held file request is answered with when its turn is cancelled.
const CANCELLED_REQUEST: Error = (-32800, "cancelled");
const UNSUPPORTED: Error = (-32601, "not supported");
const OTHER_SESSION: Error = (-32602, CODE_SESSION);

/// A JSON-RPC error's code and message: closed words of the client or the Host.
type Error = (i64, &'static str);

/// What the client asks of the Host.
pub trait AcpHost {
    /// Make `event` durable.
    ///
    /// # Errors
    /// The journal's; the run ends.
    fn record(&mut self, event: Event) -> io::Result<()>;

    /// Under [`Policy::Ask`]: open a native approval for permission request `ticket` of this session.
    fn ask(&mut self, session: u64, ticket: u64, kind: ToolKind) {
        let _ = (session, ticket, kind);
    }

    /// The approval's verdict once there is one; an expired approval is `false`.
    fn answered(&mut self, ticket: u64) -> Option<bool> {
        let _ = ticket;
        Some(false)
    }

    /// Cancel every undispatched hold of the turn, before any cancellation is acknowledged.
    fn invalidate_holds(&mut self) {}

    /// `session/cancel` has been written.
    fn cancel_sent(&mut self) {}

    /// Whether the Host wants the turn stopped.
    fn stopping(&mut self) -> bool {
        false
    }

    /// Take `fs/read_text_file` or `fs/write_text_file` (Story 38.7), when the capability was advertised.
    /// Nothing of it may take effect from `by` on, when the turn's budget is spent.
    fn file(&mut self, session: u64, method: &str, params: &Value, by: Instant) -> FileReply {
        let _ = (session, method, params, by);
        FileReply::Done(Err(FileError::Unsupported))
    }

    /// The result of a held file request, once there is one.
    fn file_done(&mut self, ticket: u64) -> Option<Result<Value, FileError>> {
        let _ = ticket;
        Some(Err(FileError::Unsupported))
    }
}

/// The run is over: the code, and nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Ended(pub &'static str);

/// How a prompt ended.
#[derive(Debug)]
pub struct Turn {
    /// `None`: the agent answered the prompt with a JSON-RPC error.
    pub stop: Option<Stop>,
    /// The agent's message text. Untrusted: it goes into a sealed artifact and nowhere else.
    pub answer: String,
    /// The turn budget elapsed, whatever the agent then said.
    pub deadline_passed: bool,
    /// The Host asked for the stop.
    pub host_stopped: bool,
}

/// One session of one agent.
#[derive(Debug)]
pub struct SessionRef {
    id: String,
    /// The Host's own number for it.
    pub ordinal: u64,
}

#[derive(Default)]
struct Counts {
    messages: u64,
    thoughts: u64,
    tool_updates: u64,
    other: u64,
    /// Messages of another session.
    stale: u64,
}

struct TurnState {
    session: u64,
    /// When the turn's budget is spent.
    by: Instant,
    session_id: String,
    answer: String,
    counts: Counts,
    /// Tool calls the agent announced, by its own id, with their kinds.
    calls: Vec<(String, ToolKind)>,
    /// Permission requests awaiting the Host: ticket, request id, allow id, reject id, kind, option count.
    pending: Vec<Pending>,
    /// File requests the Host holds: its ticket and the request's id.
    files: Vec<(u64, Value)>,
    cancelling: Option<Instant>,
}

struct Pending {
    ticket: u64,
    request: Value,
    allow: Option<String>,
    reject: Option<String>,
    kind: ToolKind,
    options: usize,
}

enum Message {
    Response(u64, Result<Value, i64>),
    Request(Value, String, Value),
    Notification(String, Value),
}

pub struct Client<T, H> {
    transport: T,
    pub host: H,
    policy: Policy,
    next: u64,
    sessions: u64,
    tickets: u64,
    reads: bool,
    writes: bool,
    requests: HashSet<String>,
    /// Every session id the agent has given: one given again would put a task into an earlier one's session.
    given: HashSet<String>,
}

impl<T: Transport, H: AcpHost> Client<T, H> {
    pub fn new(transport: T, host: H, policy: Policy) -> Self {
        Self {
            transport,
            host,
            policy,
            next: 0,
            sessions: 0,
            tickets: 0,
            reads: false,
            writes: false,
            requests: HashSet::new(),
            given: HashSet::new(),
        }
    }

    /// Number the calls from `first`: an agent can only answer `initialize` by returning what it was sent.
    #[must_use]
    pub fn starting_at(mut self, first: u32) -> Self {
        self.next = u64::from(first);
        self
    }

    /// Record why the run ends, and end it.
    fn end<U>(&mut self, code: &'static str) -> Result<U, Ended> {
        let _ = self.host.record(Event::ProtocolError { code });
        Err(Ended(code))
    }

    fn record(&mut self, event: Event) -> Result<(), Ended> {
        self.host.record(event).map_err(|_| Ended(CODE_JOURNAL))
    }

    fn write(&mut self, message: &Value) -> Result<(), Ended> {
        let line = message.to_string();
        if line.len() > MAX_LINE {
            return self.end(CODE_LINE);
        }
        if self.transport.send(line.as_bytes()).is_err() {
            return self.end(CODE_CLOSED);
        }
        Ok(())
    }

    fn call(&mut self, method: &str, params: Value) -> Result<u64, Ended> {
        self.next += 1;
        let id = self.next;
        self.write(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        Ok(id)
    }

    fn reply(&mut self, id: &Value, result: Result<Value, Error>) -> Result<(), Ended> {
        let message = match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => {
                json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
            }
        };
        self.write(&message)
    }

    /// The next message within `wait`, size-checked and parsed; `None` when nothing came.
    fn read(&mut self, wait: Duration) -> Result<Option<Message>, Ended> {
        let line = match self.transport.receive(wait) {
            Received::Line(line) => line,
            Received::Idle => return Ok(None),
            Received::Closed => return self.end(CODE_CLOSED),
        };
        if line.len() > MAX_LINE {
            return self.end(CODE_LINE);
        }
        let Ok(Value::Object(mut object)) = serde_json::from_slice::<Value>(&line) else {
            return self.end(CODE_NOT_ACP);
        };
        if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return self.end(CODE_NOT_ACP);
        }
        let id = object.remove("id");
        let params = object.remove("params").unwrap_or(Value::Null);
        match (object.remove("method"), id) {
            (Some(Value::String(method)), None) => Ok(Some(Message::Notification(method, params))),
            (Some(Value::String(method)), Some(id)) if id.is_number() || id.is_string() => {
                if id.as_str().is_some_and(|id| id.len() > MAX_ID) {
                    return self.end(CODE_IDENTIFIER);
                }
                Ok(Some(Message::Request(id, method, params)))
            }
            (None, Some(id)) => {
                let Some(id) = id.as_u64() else {
                    return self.end(CODE_NOT_ACP);
                };
                let outcome = match (object.remove("result"), object.remove("error")) {
                    (Some(result), None) => Ok(result),
                    (None, Some(error)) => match error.get("code").and_then(Value::as_i64) {
                        Some(code) => Err(code),
                        None => return self.end(CODE_FIELD),
                    },
                    _ => return self.end(CODE_NOT_ACP),
                };
                Ok(Some(Message::Response(id, outcome)))
            }
            _ => self.end(CODE_NOT_ACP),
        }
    }

    /// The reply to call `id`, answering anything else meanwhile.
    fn reply_to(&mut self, id: u64) -> Result<Result<Value, i64>, Ended> {
        let by = Instant::now() + REPLY_DEADLINE;
        loop {
            if Instant::now() >= by {
                return self.end(CODE_TIMEOUT);
            }
            match self.read(POLL)? {
                Some(Message::Response(got, outcome)) if got == id => return Ok(outcome),
                Some(Message::Response(..)) => return self.end(CODE_NOT_ACP),
                Some(Message::Request(request, _, _)) => self.reply(&request, Err(UNSUPPORTED))?,
                Some(Message::Notification(..)) | None => {}
            }
        }
    }

    /// `initialize` with wire version 1, advertising file capabilities only as far as the granted roots allow.
    ///
    /// # Errors
    /// The typed code that ends the run.
    pub fn initialize(&mut self, reads: bool, writes: bool) -> Result<(), Ended> {
        (self.reads, self.writes) = (reads, writes);
        let id = self.call(
            "initialize",
            json!({
                "protocolVersion": 1,
                "clientCapabilities": { "fs": { "readTextFile": reads, "writeTextFile": writes } },
                "clientInfo": { "name": "maos", "version": env!("CARGO_PKG_VERSION") },
            }),
        )?;
        let Ok(result) = self.reply_to(id)? else {
            return self.end(CODE_REFUSED);
        };
        match result.get("protocolVersion").and_then(Value::as_u64) {
            Some(1) => {}
            Some(_) => return self.end(CODE_VERSION),
            None => return self.end(CODE_FIELD),
        }
        let auth_methods = result
            .get("authMethods")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        self.record(Event::Initialized { auth_methods })
    }

    /// Take one message outside any session, when there is one: `true` when there was. Nothing said between two tasks
    /// belongs to either, so a notification is dropped and a request refused.
    ///
    /// # Errors
    /// As [`Self::initialize`]; [`CODE_CLOSED`] when the stream is gone.
    pub fn idle(&mut self) -> Result<bool, Ended> {
        match self.read(Duration::ZERO)? {
            None => Ok(false),
            Some(Message::Notification(..)) => Ok(true),
            Some(Message::Request(request, _, _)) => {
                self.reply(&request, Err(UNSUPPORTED))?;
                Ok(true)
            }
            Some(Message::Response(..)) => self.end(CODE_NOT_ACP),
        }
    }

    /// A new session in `/tmp`, with no MCP server and no additional directory.
    ///
    /// # Errors
    /// As [`Self::initialize`]; [`CODE_AUTH`] when the agent wants a login, which is never given.
    pub fn new_session(&mut self) -> Result<SessionRef, Ended> {
        let id = self.call("session/new", json!({ "cwd": "/tmp", "mcpServers": [] }))?;
        let result = match self.reply_to(id)? {
            Ok(result) => result,
            Err(-32000) => return self.end(CODE_AUTH),
            Err(_) => return self.end(CODE_REFUSED),
        };
        let Some(session) = result.get("sessionId").and_then(Value::as_str) else {
            return self.end(CODE_FIELD);
        };
        let session = session.to_owned();
        if session.len() > MAX_ID {
            return self.end(CODE_IDENTIFIER);
        }
        if !self.given.insert(session.clone()) {
            return self.end(CODE_SESSION);
        }
        self.sessions += 1;
        let ordinal = self.sessions;
        self.record(Event::SessionStarted { session: ordinal })?;
        Ok(SessionRef {
            id: session,
            ordinal,
        })
    }

    /// Close a session that has no prompt in flight.
    ///
    /// # Errors
    /// As [`Self::initialize`]; [`CODE_REFUSED`] when the agent keeps the session open: what it still does there
    /// could not be told from the next task's work.
    pub fn close(&mut self, session: SessionRef) -> Result<(), Ended> {
        let id = self.call("session/close", json!({ "sessionId": session.id }))?;
        match self.reply_to(id)? {
            Ok(_) => Ok(()),
            Err(_) => self.end(CODE_REFUSED),
        }
    }

    /// Send `text` as the one prompt in flight and serve the agent until the turn stops. Past `budget`, or when
    /// the Host asks, the turn is cancelled.
    ///
    /// # Errors
    /// As [`Self::initialize`].
    pub fn prompt(
        &mut self,
        session: &SessionRef,
        text: &str,
        budget: Duration,
    ) -> Result<Turn, Ended> {
        let by = Instant::now() + budget;
        let id = self.call(
            "session/prompt",
            json!({ "sessionId": session.id, "prompt": [{ "type": "text", "text": text }] }),
        )?;
        self.record(Event::PromptSent {
            session: session.ordinal,
            bytes: text.len(),
        })?;
        let mut turn = TurnState {
            session: session.ordinal,
            by,
            session_id: session.id.clone(),
            answer: String::new(),
            counts: Counts::default(),
            calls: Vec::new(),
            pending: Vec::new(),
            files: Vec::new(),
            cancelling: None,
        };
        let turn_end = self.serve_turn(id, &mut turn);
        if turn_end.is_err() {
            // The run is over: nothing that waits may still happen.
            self.host.invalidate_holds();
        }
        let (stop, deadline_passed, host_stopped) = turn_end?;
        // Whatever is still unanswered dies with its turn.
        if !turn.pending.is_empty() || !turn.files.is_empty() {
            self.host.invalidate_holds();
            self.cancel_pending(&mut turn)?;
        }
        let Counts {
            messages,
            thoughts,
            tool_updates,
            other,
            stale,
        } = turn.counts;
        self.record(Event::UpdateCounts {
            session: turn.session,
            messages,
            thoughts,
            tool_updates,
            other,
            stale,
        })?;
        self.record(Event::Stopped {
            session: turn.session,
            stop,
            answer_bytes: turn.answer.len(),
        })?;
        Ok(Turn {
            stop,
            answer: turn.answer,
            deadline_passed,
            host_stopped,
        })
    }

    /// Serve the agent until the prompt `id` is answered: how it stopped, and whether the budget or the Host
    /// asked for the stop.
    fn serve_turn(
        &mut self,
        id: u64,
        turn: &mut TurnState,
    ) -> Result<(Option<Stop>, bool, bool), Ended> {
        let by = turn.by;
        let (mut deadline_passed, mut host_stopped) = (false, false);
        let stop = loop {
            deadline_passed = deadline_passed || Instant::now() >= by;
            host_stopped = host_stopped || self.host.stopping();
            if let Some(since) = turn.cancelling {
                if since.elapsed() >= CANCEL_GRACE {
                    return self.end(CODE_TIMEOUT);
                }
            } else if deadline_passed || host_stopped {
                self.cancel(turn)?;
            }
            self.settle_permissions(turn)?;
            self.settle_files(turn)?;
            let wait = if turn.cancelling.is_some() {
                POLL
            } else {
                POLL.min(by.saturating_duration_since(Instant::now()))
            };
            let message = self.read(wait)?;
            // The wait may have carried the turn past its budget or a stop: what arrived in it came too late to
            // complete the task or to have an effect.
            deadline_passed = deadline_passed || Instant::now() >= by;
            host_stopped = host_stopped || self.host.stopping();
            let ended = matches!(&message, Some(Message::Response(got, _)) if *got == id);
            if (deadline_passed || host_stopped) && turn.cancelling.is_none() && !ended {
                self.cancel(turn)?;
            }
            match message {
                Some(Message::Response(got, outcome)) if got == id => match outcome {
                    Ok(result) => match result.get("stopReason").and_then(Value::as_str) {
                        Some(word) => break Some(Stop::of(word)),
                        None => return self.end(CODE_FIELD),
                    },
                    Err(_) => break None,
                },
                Some(Message::Response(..)) => return self.end(CODE_NOT_ACP),
                Some(Message::Notification(method, params)) => {
                    if method == "session/update" {
                        if self.of_turn(turn, &params)? {
                            self.observe(turn, &params)?;
                        } else {
                            turn.counts.stale += 1;
                        }
                    }
                }
                Some(Message::Request(request, method, params)) => {
                    self.serve(turn, request, &method, &params)?;
                }
                None => {}
            }
        };
        Ok((stop, deadline_passed, host_stopped))
    }

    /// Holds first, then the pending permissions, then the agent is told.
    fn cancel(&mut self, turn: &mut TurnState) -> Result<(), Ended> {
        self.host.invalidate_holds();
        self.cancel_pending(turn)?;
        self.write(&json!({
            "jsonrpc": "2.0",
            "method": "session/cancel",
            "params": { "sessionId": turn.session_id },
        }))?;
        self.host.cancel_sent();
        turn.cancelling = Some(Instant::now());
        Ok(())
    }

    fn cancel_pending(&mut self, turn: &mut TurnState) -> Result<(), Ended> {
        for pending in std::mem::take(&mut turn.pending) {
            self.answer(turn, &pending, Answer::Cancelled)?;
        }
        for (_, request) in std::mem::take(&mut turn.files) {
            self.reply(&request, Err(CANCELLED_REQUEST))?;
        }
        Ok(())
    }

    fn settle_files(&mut self, turn: &mut TurnState) -> Result<(), Ended> {
        let mut index = 0;
        while index < turn.files.len() {
            let Some(result) = self.host.file_done(turn.files[index].0) else {
                index += 1;
                continue;
            };
            let (_, request) = turn.files.remove(index);
            self.reply_file(&request, result)?;
        }
        Ok(())
    }

    fn reply_file(
        &mut self,
        request: &Value,
        result: Result<Value, FileError>,
    ) -> Result<(), Ended> {
        let result = match result {
            Ok(value) => Ok(value),
            Err(FileError::Unsupported) => Err(UNSUPPORTED),
            Err(FileError::Refused(reason)) => Err((-32602, reason)),
            Err(FileError::Ends(code)) => return self.end(code),
        };
        self.reply(request, result)
    }

    fn take_file(
        &mut self,
        turn: &mut TurnState,
        request: Value,
        method: &str,
        params: &Value,
    ) -> Result<(), Ended> {
        if turn.cancelling.is_some() {
            return self.reply(&request, Err(CANCELLED_REQUEST));
        }
        match self.host.file(turn.session, method, params, turn.by) {
            FileReply::Done(result) => self.reply_file(&request, result),
            FileReply::Held(_) if turn.files.len() >= MAX_REQUESTS => self.end(CODE_REFUSED),
            FileReply::Held(ticket) => {
                turn.files.push((ticket, request));
                Ok(())
            }
        }
    }

    /// Say in the log what the agent is told, then tell it. A yes that the log held up past the budget or a stop is
    /// taken back: a second row says that the request was cancelled, and that is what is sent.
    fn answer(&mut self, turn: &TurnState, pending: &Pending, answer: Answer) -> Result<(), Ended> {
        let option = match answer {
            Answer::AllowOnce => pending.allow.as_deref(),
            Answer::RejectOnce => pending.reject.as_deref(),
            Answer::Cancelled => None,
        };
        let answer = if option.is_some() {
            answer
        } else {
            Answer::Cancelled
        };
        let row = |answer| Event::Permission {
            session: turn.session,
            kind: pending.kind,
            options: pending.options,
            answer,
        };
        self.record(row(answer))?;
        let late =
            answer == Answer::AllowOnce && (self.host.stopping() || Instant::now() >= turn.by);
        if late {
            self.record(row(Answer::Cancelled))?;
        }
        let option = option.filter(|_| !late);
        let outcome = option.map_or_else(
            || json!({ "outcome": { "outcome": "cancelled" } }),
            |id| json!({ "outcome": { "outcome": "selected", "optionId": id } }),
        );
        self.reply(&pending.request, Ok(outcome))
    }

    fn settle_permissions(&mut self, turn: &mut TurnState) -> Result<(), Ended> {
        let mut index = 0;
        while index < turn.pending.len() {
            let Some(allowed) = self.host.answered(turn.pending[index].ticket) else {
                index += 1;
                continue;
            };
            // Asking may have taken a while. A yes that comes back after the budget or a stop allows nothing: the
            // caller cancels the turn, and the request with it.
            if turn.cancelling.is_none() && (Instant::now() >= turn.by || self.host.stopping()) {
                return Ok(());
            }
            let pending = turn.pending.remove(index);
            let answer = if allowed {
                Answer::AllowOnce
            } else {
                Answer::RejectOnce
            };
            self.decide(turn, &pending, answer)?;
        }
        Ok(())
    }

    /// Answer; a rejection the request offers no way to express cancels the turn.
    fn decide(
        &mut self,
        turn: &mut TurnState,
        pending: &Pending,
        answer: Answer,
    ) -> Result<(), Ended> {
        self.answer(turn, pending, answer)?;
        if answer == Answer::RejectOnce && pending.reject.is_none() && turn.cancelling.is_none() {
            self.cancel(turn)?;
        }
        Ok(())
    }

    /// Whether a session-scoped message is of the running session: one left over from an earlier task has no effect
    /// in this one. A message that names none ends the run.
    fn of_turn(&mut self, turn: &TurnState, params: &Value) -> Result<bool, Ended> {
        match params.get("sessionId").and_then(Value::as_str) {
            Some(named) => Ok(named == turn.session_id),
            None => self.end(CODE_SESSION),
        }
    }

    fn serve(
        &mut self,
        turn: &mut TurnState,
        request: Value,
        method: &str,
        params: &Value,
    ) -> Result<(), Ended> {
        let scoped = match method {
            "session/request_permission" => true,
            "fs/read_text_file" => self.reads,
            "fs/write_text_file" => self.writes,
            _ => false,
        };
        if scoped && !self.of_turn(turn, params)? {
            turn.counts.stale += 1;
            return self.reply(&request, Err(OTHER_SESSION));
        }
        match method {
            "session/request_permission" => self.permission(turn, request, params),
            "fs/read_text_file" if self.reads => self.take_file(turn, request, method, params),
            "fs/write_text_file" if self.writes => self.take_file(turn, request, method, params),
            _ => self.reply(&request, Err(UNSUPPORTED)),
        }
    }

    fn permission(
        &mut self,
        turn: &mut TurnState,
        request: Value,
        params: &Value,
    ) -> Result<(), Ended> {
        if self.requests.len() >= MAX_REQUESTS || !self.requests.insert(request.to_string()) {
            return self.end(CODE_REPLAYED);
        }
        let call = params
            .get("toolCall")
            .and_then(|call| call.get("toolCallId"))
            .and_then(Value::as_str);
        let options = params.get("options").and_then(Value::as_array);
        let (Some(call), Some(options)) = (call, options) else {
            return self.end(CODE_FIELD);
        };
        if call.len() > MAX_ID {
            return self.end(CODE_IDENTIFIER);
        }
        let (mut allow, mut reject) = (None, None);
        for option in options {
            let (Some(id), Some(kind)) = (
                option.get("optionId").and_then(Value::as_str),
                option.get("kind").and_then(Value::as_str),
            ) else {
                return self.end(CODE_FIELD);
            };
            if id.len() > MAX_ID {
                return self.end(CODE_IDENTIFIER);
            }
            // By kind alone: ids and names are the agent's, and a remembered grant is never taken.
            match kind {
                "allow_once" => allow = allow.or_else(|| Some(id.to_owned())),
                "reject_once" => reject = reject.or_else(|| Some(id.to_owned())),
                _ => {}
            }
        }
        let kind = turn
            .calls
            .iter()
            .find(|(seen, _)| seen == call)
            .map_or(ToolKind::Other, |(_, kind)| *kind);
        self.tickets += 1;
        let pending = Pending {
            ticket: self.tickets,
            request,
            allow,
            reject,
            kind,
            options: options.len(),
        };
        if turn.cancelling.is_some() {
            return self.answer(turn, &pending, Answer::Cancelled);
        }
        match self.policy {
            Policy::Reject => self.decide(turn, &pending, Answer::RejectOnce),
            // With no one-time grant offered, the request is rejected.
            Policy::AllowOnce if pending.allow.is_some() => {
                self.decide(turn, &pending, Answer::AllowOnce)
            }
            Policy::AllowOnce => self.decide(turn, &pending, Answer::RejectOnce),
            Policy::Ask if turn.pending.len() >= MAX_ASKS => {
                self.decide(turn, &pending, Answer::RejectOnce)
            }
            Policy::Ask => {
                self.host.ask(turn.session, pending.ticket, pending.kind);
                turn.pending.push(pending);
                Ok(())
            }
        }
    }

    /// Count an update; keep message text for the caller and a tool call's kind. Nothing is done because of it.
    fn observe(&mut self, turn: &mut TurnState, params: &Value) -> Result<(), Ended> {
        let update = params.get("update");
        let Some(word) = update
            .and_then(|update| update.get("sessionUpdate"))
            .and_then(Value::as_str)
        else {
            return self.end(CODE_FIELD);
        };
        match word {
            "agent_message_chunk" => {
                turn.counts.messages += 1;
                if let Some(text) = update
                    .and_then(|update| update.get("content"))
                    .and_then(|content| content.get("text"))
                    .and_then(Value::as_str)
                {
                    let room = MAX_ANSWER - turn.answer.len();
                    let mut end = text.len().min(room);
                    while !text.is_char_boundary(end) {
                        end -= 1;
                    }
                    turn.answer.push_str(&text[..end]);
                }
            }
            "agent_thought_chunk" => turn.counts.thoughts += 1,
            "tool_call" => {
                turn.counts.tool_updates += 1;
                let Some(call) = update
                    .and_then(|update| update.get("toolCallId"))
                    .and_then(Value::as_str)
                else {
                    return self.end(CODE_FIELD);
                };
                if call.len() > MAX_ID {
                    return self.end(CODE_IDENTIFIER);
                }
                let kind = ToolKind::of(update.and_then(|update| update.get("kind")));
                if turn.calls.len() < MAX_REQUESTS {
                    turn.calls.push((call.to_owned(), kind));
                    self.record(Event::ToolObserved {
                        session: turn.session,
                        kind,
                    })?;
                }
            }
            "tool_call_update" => turn.counts.tool_updates += 1,
            _ => turn.counts.other += 1,
        }
        Ok(())
    }
}
