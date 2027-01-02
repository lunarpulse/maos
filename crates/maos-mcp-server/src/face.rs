//! One request to one answer. Order: path and method → `Origin` → credential → per-caller limit → content headers →
//! bounded body → JSON-RPC envelope → protocol headers against the body → method.

use std::convert::Infallible;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Body;
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use maos_reach::McpStatus;
use serde_json::{json, Map, Value};
use tokio::io::{AsyncRead, AsyncWrite};

use crate::limit::{Gate, Limits};
use crate::{
    Authenticator, Backend, Caller, Ignored, Refusal, Task, DOOR_ASSERTION_HEADER, KEY_META,
    POLL_INTERVAL_MS, PROTOCOL_VERSION, SCOPE_READ, SCOPE_RUN, TASKS_EXTENSION, TOOL_NAME,
};

const META_PREFIX_PROTOCOL: &str = "io.modelcontextprotocol/protocolVersion";
const META_PREFIX_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const INTERNAL_ERROR: i64 = -32603;
const HEADER_MISMATCH: i64 = -32020;
const MISSING_CAPABILITY: i64 = -32021;
const UNSUPPORTED_VERSION: i64 = -32022;

/// What the operator configured for the face.
#[derive(Debug, Clone)]
pub struct FaceConfig {
    /// The one path served, e.g. `/mcp`.
    pub path: String,
    /// Origins admitted. Empty admits only requests that carry no `Origin`.
    pub allowed_origins: Vec<String>,
    pub max_body_bytes: usize,
    pub max_text_bytes: usize,
    pub limits: Limits,
    /// The protected-resource metadata of RFC 9728: its path, served without a credential, and its document. The
    /// 401 challenge names `url`.
    pub metadata: Option<Metadata>,
}

/// RFC 9728.
#[derive(Debug, Clone)]
pub struct Metadata {
    pub path: String,
    pub url: String,
    pub document: Value,
}

pub struct Face {
    config: FaceConfig,
    authenticator: Arc<dyn Authenticator>,
    backend: Arc<dyn Backend>,
    gate: Gate,
    door_credentials: AtomicU64,
}

/// The names `tools/list` answers to a caller that may run a task.
#[must_use]
pub fn tool_names() -> Vec<String> {
    tools()
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
        .collect()
}

fn tools() -> Value {
    json!([{
        "name": TOOL_NAME,
        "description": "Give one text task to a named agent of this Host. The call returns a task to poll. \
    The client's code, not the model, sets the idempotency key in _meta.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "agent": { "type": "string", "description": "the alias of an agent you are granted" },
                "text": { "type": "string", "description": "the task" },
            },
            "required": ["agent", "text"],
            "additionalProperties": false,
        },
    }])
}

/// A JSON-RPC answer: the HTTP status and the body.
type Answer = (StatusCode, Value);

fn result(id: &Value, result: Value) -> Answer {
    (
        StatusCode::OK,
        json!({ "jsonrpc": "2.0", "id": id, "result": result }),
    )
}

fn error(status: StatusCode, id: &Value, code: i64, message: &str, data: Option<Value>) -> Answer {
    let mut error = json!({ "code": code, "message": message });
    if let Some(data) = data {
        error["data"] = data;
    }
    (
        status,
        json!({ "jsonrpc": "2.0", "id": id, "error": error }),
    )
}

/// A tool call that ran and refused: the reason is a fixed code.
fn refused(id: &Value, reason: &str) -> Answer {
    result(
        id,
        json!({
            "resultType": "complete",
            "isError": true,
            "content": [{ "type": "text", "text": reason }],
            "structuredContent": { "reason": reason },
        }),
    )
}

fn insufficient_scope(id: &Value, scope: &str) -> Answer {
    error(
        StatusCode::FORBIDDEN,
        id,
        INVALID_REQUEST,
        "insufficient scope",
        Some(json!({ "scope": scope })),
    )
}

fn declares_tasks(capabilities: &Map<String, Value>) -> bool {
    capabilities
        .get("extensions")
        .and_then(|extensions| extensions.get(TASKS_EXTENSION))
        .is_some_and(Value::is_object)
}

fn missing_tasks(id: &Value) -> Answer {
    error(
        StatusCode::BAD_REQUEST,
        id,
        MISSING_CAPABILITY,
        "this request needs the tasks extension",
        Some(json!({ "requiredCapabilities": { "extensions": { TASKS_EXTENSION: {} } } })),
    )
}

/// The backend could not answer.
fn unavailable(id: &Value) -> Answer {
    error(
        StatusCode::OK,
        id,
        INTERNAL_ERROR,
        "the Host cannot answer for this task now",
        None,
    )
}

fn reply(status: StatusCode, body: Vec<u8>) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from(body)));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

/// A transport refusal: no JSON-RPC body.
fn bare(status: StatusCode) -> Response<Full<Bytes>> {
    reply(status, Vec::new())
}

/// The one value of a header, or `None` when it is absent, repeated or not text.
fn single<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let first = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(first)
}

fn accepts_json_and_events(headers: &HeaderMap) -> bool {
    let offered: Vec<&str> = headers
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(|item| item.split(';').next())
        .map(str::trim)
        .collect();
    ["application/json", "text/event-stream"]
        .iter()
        .all(|wanted| offered.iter().any(|item| item.eq_ignore_ascii_case(wanted)))
}

fn idempotency_key(meta: &Map<String, Value>) -> Option<&str> {
    meta.get(KEY_META)?.as_str().filter(|key| {
        (16..=128).contains(&key.len())
            && key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._~:-".contains(&byte))
    })
}

fn status_name(status: McpStatus) -> &'static str {
    match status {
        McpStatus::Working => "working",
        McpStatus::InputRequired => "input_required",
        McpStatus::Completed { .. } => "completed",
        McpStatus::Failed { .. } => "failed",
    }
}

/// The members every task carries; `resultType` is `task` for a created one and `complete` for a read.
fn task_object(task: &Task, result_type: &str) -> Value {
    let mut object = json!({
        "resultType": result_type,
        "taskId": task.task_id,
        "status": status_name(task.status),
        "statusMessage": task.status_message,
        "createdAt": task.created_at,
        "lastUpdatedAt": task.last_updated_at,
        "ttlMs": task.ttl_ms,
        "pollIntervalMs": POLL_INTERVAL_MS,
    });
    if !task.meta.is_empty() {
        object["_meta"] = Value::Object(task.meta.clone());
    }
    object
}

/// `tasks/get`: the task with what its status carries. `elicits` is whether the client declared form elicitation.
fn detailed_task(task: &Task, elicits: bool) -> Value {
    let mut object = task_object(task, "complete");
    let data = json!({ "reason": task.reason, "retry": task.retry });
    match task.status {
        McpStatus::Working => {}
        // A held task is released by the Host's operator alone. A client that declared elicitation is shown one
        // request with no field to fill; one that did not is never sent a request.
        McpStatus::InputRequired => {
            object["inputRequests"] = if elicits {
                // A request's key is not reused over the task's lifetime: it names this hold.
                let key = format!("halt-{}", task.held_since.unwrap_or_default());
                json!({ key: {
                    "method": "elicitation/create",
                    "params": {
                        "mode": "form",
                        "message": task.status_message,
                        "requestedSchema": { "type": "object", "properties": {} },
                    },
                }})
            } else {
                json!({})
            };
        }
        McpStatus::Completed { is_error: false } => {
            let content: Vec<Value> = task
                .answer
                .iter()
                .map(|text| json!({ "type": "text", "text": text }))
                .collect();
            object["result"] =
                json!({ "resultType": "complete", "content": content, "isError": false });
        }
        McpStatus::Completed { is_error: true } => {
            object["result"] = json!({
                "resultType": "complete",
                "content": [{ "type": "text", "text": task.status_message }],
                "isError": true,
                "structuredContent": data,
            });
        }
        McpStatus::Failed { code } => {
            object["error"] = json!({ "code": code, "message": task.status_message, "data": data });
        }
    }
    object
}

/// Form elicitation is declared by an `elicitation` object naming `form`, or naming no mode at all.
fn declares_form_elicitation(capabilities: &Map<String, Value>) -> bool {
    capabilities
        .get("elicitation")
        .and_then(Value::as_object)
        .is_some_and(|modes| modes.contains_key("form") || modes.is_empty())
}

impl Face {
    #[must_use]
    pub fn new(
        config: FaceConfig,
        authenticator: Arc<dyn Authenticator>,
        backend: Arc<dyn Backend>,
    ) -> Self {
        let gate = Gate::new(config.limits);
        Self {
            config,
            authenticator,
            backend,
            gate,
            door_credentials: AtomicU64::new(0),
        }
    }

    /// Requests refused because they carried the operator door's credential header. A counter, never a row.
    #[must_use]
    pub fn door_credential_refusals(&self) -> u64 {
        self.door_credentials.load(Ordering::Relaxed)
    }

    /// Serve HTTP/1.1 on `io` (a connection whose TLS handshake and deadline the listener owns) until it closes.
    pub async fn serve<IO>(self: Arc<Self>, io: IO)
    where
        IO: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let service = service_fn(move |request| {
            let face = Arc::clone(&self);
            async move { Ok::<_, Infallible>(face.handle(request).await) }
        });
        let mut builder = http1::Builder::new();
        builder.max_headers(64);
        let _ = builder.serve_connection(TokioIo::new(io), service).await;
    }

    /// The answer to one request.
    pub async fn handle<B>(&self, request: Request<B>) -> Response<Full<Bytes>>
    where
        B: Body,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let headers = request.headers();
        // The door's credential is refused by its header name, unread, on every path: saying more about a token
        // would let this face confirm a door token.
        // maos-control: reach_authority
        if headers.contains_key(DOOR_ASSERTION_HEADER) {
            self.door_credentials.fetch_add(1, Ordering::Relaxed);
            return reply(
                StatusCode::FORBIDDEN,
                br#"{"code":"door_credential_on_reach_face"}"#.to_vec(),
            );
        }
        let metadata = self
            .config
            .metadata
            .as_ref()
            .filter(|metadata| request.uri().path() == metadata.path);
        if metadata.is_none() && request.uri().path() != self.config.path {
            return bare(StatusCode::NOT_FOUND);
        }
        let wanted = if metadata.is_some() {
            Method::GET
        } else {
            Method::POST
        };
        if request.method() != wanted {
            return bare(StatusCode::METHOD_NOT_ALLOWED);
        }
        // A browser page on another origin must not drive the Host (DNS rebinding).
        // maos-control: reach_origin
        if headers.contains_key(header::ORIGIN)
            && !single(headers, "origin")
                .is_some_and(|origin| self.config.allowed_origins.iter().any(|a| a == origin))
        {
            return bare(StatusCode::FORBIDDEN);
        }
        if let Some(metadata) = metadata {
            return reply(StatusCode::OK, metadata.document.to_string().into_bytes());
        }
        let bearer = single(headers, "authorization").and_then(|value| {
            let (scheme, token) = value.split_once(' ')?;
            (scheme.eq_ignore_ascii_case("bearer") && !token.trim().is_empty())
                .then(|| token.trim())
        });
        let Ok(caller) = self.authenticator.authenticate(bearer).await else {
            return self.challenge(StatusCode::UNAUTHORIZED, None);
        };
        let Some(_held) = self.gate.enter(&caller.name) else {
            return bare(StatusCode::TOO_MANY_REQUESTS);
        };
        if !single(headers, "content-type").is_some_and(|value| {
            value
                .split(';')
                .next()
                .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json"))
        }) {
            return bare(StatusCode::UNSUPPORTED_MEDIA_TYPE);
        }
        if !accepts_json_and_events(headers) {
            return bare(StatusCode::NOT_ACCEPTABLE);
        }
        let (parts, body) = request.into_parts();
        let Ok(body) = Limited::new(body, self.config.max_body_bytes)
            .collect()
            .await
        else {
            return bare(StatusCode::PAYLOAD_TOO_LARGE);
        };
        match self
            .dispatch(&caller, &parts.headers, &body.to_bytes())
            .await
        {
            // A token without the scope the call needs.
            Some((StatusCode::FORBIDDEN, body)) => self.challenge(
                StatusCode::FORBIDDEN,
                body["error"]["data"]["scope"].as_str(),
            ),
            Some((status, body)) => reply(status, body.to_string().into_bytes()),
            // A notification: accepted, no body.
            None => bare(StatusCode::ACCEPTED),
        }
    }

    /// The `WWW-Authenticate` challenge of RFC 6750, naming the metadata of RFC 9728 and, for a token that
    /// verified but lacks a scope, that scope.
    fn challenge(&self, status: StatusCode, missing_scope: Option<&str>) -> Response<Full<Bytes>> {
        let mut parts = Vec::new();
        if let Some(scope) = missing_scope {
            parts.push("error=\"insufficient_scope\"".to_owned());
            parts.push(format!("scope=\"{scope}\""));
        }
        if let Some(metadata) = &self.config.metadata {
            parts.push(format!("resource_metadata=\"{}\"", metadata.url));
        }
        let value = if parts.is_empty() {
            "Bearer".to_owned()
        } else {
            format!("Bearer {}", parts.join(", "))
        };
        let mut response = bare(status);
        if let Ok(value) = HeaderValue::from_str(&value) {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, value);
        }
        response
    }

    async fn dispatch(&self, caller: &Caller, headers: &HeaderMap, body: &[u8]) -> Option<Answer> {
        let bad = StatusCode::BAD_REQUEST;
        let Ok(message) = crate::strict::parse(body) else {
            return Some(error(bad, &Value::Null, PARSE_ERROR, "parse error", None));
        };
        let invalid = |id: &Value| error(bad, id, INVALID_REQUEST, "invalid request", None);
        let (Some("2.0"), Some(method)) = (message["jsonrpc"].as_str(), message["method"].as_str())
        else {
            return Some(invalid(&Value::Null));
        };
        let notification = message.get("id").is_none();
        let id = match message.get("id") {
            None => Value::Null,
            Some(id @ (Value::String(_) | Value::Number(_))) => id.clone(),
            Some(_) => return Some(invalid(&Value::Null)),
        };
        let empty = Map::new();
        let params = message["params"].as_object().unwrap_or(&empty);
        let meta = params
            .get("_meta")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        let mismatch = || {
            Some(error(
                bad,
                &id,
                HEADER_MISMATCH,
                "a protocol header is missing or does not match the body",
                None,
            ))
        };
        let stated = meta.get(META_PREFIX_PROTOCOL);
        let told = single(headers, "mcp-protocol-version");
        // Every POST names the version in its header. What else a notification carries the pinned revision leaves
        // open: there, a member or header that is present must agree.
        let agreed = if notification {
            told.filter(|told| stated.is_none_or(|stated| stated.as_str() == Some(*told)))
        } else {
            stated
                .and_then(Value::as_str)
                .filter(|stated| told == Some(*stated))
        };
        let Some(version) = agreed else {
            return mismatch();
        };
        if single(headers, "mcp-method") != Some(method)
            && !(notification && !headers.contains_key("mcp-method"))
        {
            return mismatch();
        }
        let named = match method {
            "tools/call" => Some("name"),
            "tasks/get" | "tasks/update" | "tasks/cancel" => Some("taskId"),
            _ => None,
        };
        if let Some(member) = named {
            let value = params.get(member).and_then(Value::as_str);
            if value.is_none() || single(headers, "mcp-name") != value {
                return mismatch();
            }
        }
        if version != PROTOCOL_VERSION {
            return Some(error(
                bad,
                &id,
                UNSUPPORTED_VERSION,
                "unsupported protocol version",
                Some(json!({ "supported": [PROTOCOL_VERSION], "requested": version })),
            ));
        }
        if notification {
            // Accepted and not acted on: no notification from a client is defined for this transport.
            return None;
        }
        let Some(capabilities) = meta
            .get(META_PREFIX_CAPABILITIES)
            .and_then(Value::as_object)
        else {
            return Some(error(
                bad,
                &id,
                INVALID_PARAMS,
                "_meta lacks the client capabilities",
                None,
            ));
        };
        Some(match method {
            "server/discover" => result(
                &id,
                json!({
                    "resultType": "complete",
                    "supportedVersions": [PROTOCOL_VERSION],
                    "capabilities": { "tools": {}, "extensions": { TASKS_EXTENSION: {} } },
                    "ttlMs": 0,
                    "cacheScope": "private",
                }),
            ),
            "tools/list" => {
                // Offered to whoever may call it: the token's scope and the operator's grant.
                let scoped = caller.scopes.iter().any(|scope| scope == SCOPE_RUN);
                let tools = if scoped && self.backend.may_run(&caller.name) {
                    tools()
                } else {
                    json!([])
                };
                result(
                    &id,
                    json!({ "resultType": "complete", "tools": tools, "ttlMs": 0, "cacheScope": "private" }),
                )
            }
            "tools/call" => {
                // The scope comes first: without it nothing about tools or arguments is answered.
                if !caller.scopes.iter().any(|scope| scope == SCOPE_RUN) {
                    return Some(insufficient_scope(&id, SCOPE_RUN));
                }
                if params.get("name").and_then(Value::as_str) != Some(TOOL_NAME) {
                    return Some(error(
                        StatusCode::OK,
                        &id,
                        INVALID_PARAMS,
                        "unknown tool",
                        None,
                    ));
                }
                if !declares_tasks(capabilities) {
                    // The tool only ever answers with a task, so a client that cannot take one is refused.
                    return Some(missing_tasks(&id));
                }
                self.run_task(caller, &id, meta, params.get("arguments"))
                    .await
            }
            "tasks/get" | "tasks/update" | "tasks/cancel" => {
                if !caller.scopes.iter().any(|scope| scope == SCOPE_READ) {
                    return Some(insufficient_scope(&id, SCOPE_READ));
                }
                if !declares_tasks(capabilities) {
                    return Some(missing_tasks(&id));
                }
                self.task_method(caller, &id, method, params, capabilities)
                    .await
            }
            _ => error(
                StatusCode::NOT_FOUND,
                &id,
                METHOD_NOT_FOUND,
                "method not found",
                None,
            ),
        })
    }

    async fn task_method(
        &self,
        caller: &Caller,
        id: &Value,
        method: &str,
        params: &Map<String, Value>,
        capabilities: &Map<String, Value>,
    ) -> Answer {
        // Present and equal to `Mcp-Name`: checked with the headers.
        let task_id = params
            .get("taskId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        // An id of another caller and one that never was answer with the same bytes.
        let unknown = || error(StatusCode::OK, id, INVALID_PARAMS, "unknown task", None);
        if method == "tasks/get" {
            return match self.backend.task(&caller.name, task_id).await {
                Ok(Some(task)) => result(
                    id,
                    detailed_task(&task, declares_form_elicitation(capabilities)),
                ),
                Ok(None) => unknown(),
                Err(_) => unavailable(id),
            };
        }
        let what = if method == "tasks/update" {
            Ignored::Input
        } else {
            Ignored::Cancel
        };
        // Acknowledged as the extension requires; what was sent is not read, let alone acted on.
        match self.backend.ignore(&caller.name, task_id, what).await {
            Ok(true) => result(id, json!({ "resultType": "complete" })),
            Ok(false) => unknown(),
            Err(_) => unavailable(id),
        }
    }

    async fn run_task(
        &self,
        caller: &Caller,
        id: &Value,
        meta: &Map<String, Value>,
        arguments: Option<&Value>,
    ) -> Answer {
        // The key is the client code's, from `_meta` only.
        // maos-control: reach_idempotency
        let Some(key) = idempotency_key(meta) else {
            return refused(id, "idempotency_key_required");
        };
        let arguments = arguments.and_then(Value::as_object);
        let (Some(agent), Some(text), Some(2)) = (
            arguments
                .and_then(|a| a.get("agent"))
                .and_then(Value::as_str),
            arguments
                .and_then(|a| a.get("text"))
                .and_then(Value::as_str),
            arguments.map(Map::len),
        ) else {
            return refused(id, "invalid_arguments");
        };
        if text.len() > self.config.max_text_bytes {
            return refused(id, "text_too_large");
        }
        if text.trim().is_empty() {
            return refused(id, "invalid_arguments");
        }
        match self.backend.run_task(&caller.name, agent, text, key).await {
            Ok(task) => result(id, task_object(&task, "task")),
            // An alias that is not granted and one that does not exist answer alike.
            Err(Refusal::NotGranted) => refused(id, "alias_not_granted"),
            Err(Refusal::QuotaExceeded) => refused(id, "task_quota_exceeded"),
            Err(Refusal::TextTooLarge) => refused(id, "text_too_large"),
            Err(Refusal::KeyReused) => error(
                StatusCode::OK,
                id,
                INVALID_PARAMS,
                "this idempotency key names a different request",
                None,
            ),
            Err(Refusal::Unavailable) => error(
                StatusCode::OK,
                id,
                INTERNAL_ERROR,
                "the Host cannot record a task now",
                None,
            ),
        }
    }
}
