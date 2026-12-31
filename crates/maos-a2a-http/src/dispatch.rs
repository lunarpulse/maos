//! The reusable JSON-RPC dispatcher: envelope, version, method routing,
//! parameter validation and response encoding. Everything stateful (consent,
//! task registry, blocking bound, `messageId` dedupe, ownership) belongs to
//! the host's [`A2aBackend`]; this crate ships no backend of its own.

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::error::A2aError;
use crate::types::{Task, TaskPage};
use crate::wire::{
    check_version, parse_cancel, parse_get, parse_list, parse_request, parse_send, GetTaskRequest,
    Limits, ListTasksRequest, Method, RequestId, SendRequest,
};

/// Who is calling. `peer` is the operator's configured peer name, never a raw
/// `sub`, token or certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallContext {
    pub peer: String,
    /// The extension URIs the request named in `A2A-Extensions`.
    pub extensions: Vec<String>,
}

/// The host side of the four served methods. Implementations enforce
/// consent (`a2a-task:send|read|cancel` for `alias`), ownership, and map
/// failures to [`A2aError`]: a task the caller does not own is
/// `TaskNotFound`, a consent denial `PermissionDenied`.
#[async_trait]
pub trait A2aBackend: Send + Sync {
    async fn send_message(
        &self,
        ctx: &CallContext,
        alias: &str,
        req: SendRequest,
    ) -> Result<Task, A2aError>;
    async fn get_task(
        &self,
        ctx: &CallContext,
        alias: &str,
        req: GetTaskRequest,
    ) -> Result<Task, A2aError>;
    async fn list_tasks(
        &self,
        ctx: &CallContext,
        alias: &str,
        req: ListTasksRequest,
    ) -> Result<TaskPage, A2aError>;
    async fn cancel_task(
        &self,
        ctx: &CallContext,
        alias: &str,
        id: String,
    ) -> Result<Task, A2aError>;
}

/// An encoded JSON-RPC reply. JSON-RPC level failures are HTTP 200.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

pub fn error_body(id: Option<&RequestId>, error: A2aError) -> Vec<u8> {
    let body = json!({
        "jsonrpc": "2.0",
        "id": id.map_or(Value::Null, RequestId::to_value),
        "error": error.to_value(),
    });
    serde_json::to_vec(&body).unwrap_or_default() // xtask-serde-allow: preserve the empty response fallback
}

pub struct Dispatcher {
    backend: Arc<dyn A2aBackend>,
    limits: Limits,
}

impl Dispatcher {
    pub fn new(backend: Arc<dyn A2aBackend>, limits: Limits) -> Self {
        Self { backend, limits }
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Handle one request body for `alias` from an authenticated `ctx`.
    pub async fn handle(
        &self,
        ctx: &CallContext,
        alias: &str,
        version: Option<&str>,
        body: &[u8],
    ) -> Reply {
        let reply = |b: Vec<u8>| Reply {
            status: 200,
            body: b,
        };
        let req = match parse_request(body, &self.limits) {
            Ok(r) => r,
            Err(rej) => return reply(error_body(rej.id.as_ref(), rej.error)),
        };
        let id = req.id;
        if let Err(e) = check_version(version) {
            return reply(error_body(Some(&id), e));
        }
        if let Some(e) = req.method.unsupported() {
            return reply(error_body(Some(&id), e));
        }
        match self.call(ctx, alias, req.method, &req.params).await {
            Ok(result) => reply(
                serde_json::to_vec(
                    &json!({ "jsonrpc": "2.0", "id": id.to_value(), "result": result }),
                )
                .unwrap_or_else(|_| error_body(Some(&id), A2aError::Internal)),
            ),
            Err(e) => reply(error_body(Some(&id), e)),
        }
    }

    async fn call(
        &self,
        ctx: &CallContext,
        alias: &str,
        method: Method,
        params: &Value,
    ) -> Result<Value, A2aError> {
        match method {
            Method::SendMessage => {
                let req = parse_send(params, &self.limits)?;
                let task = self.backend.send_message(ctx, alias, req).await?;
                Ok(json!({ "task": task.to_value() }))
            }
            Method::GetTask => {
                let req = parse_get(params, &self.limits)?;
                Ok(self.backend.get_task(ctx, alias, req).await?.to_value())
            }
            Method::ListTasks => {
                let req = parse_list(params, &self.limits)?;
                let mut page = self.backend.list_tasks(ctx, alias, req).await?;
                // Never trust a backend to honour the bound.
                page.tasks.truncate(self.limits.max_page_size as usize);
                Ok(page.to_value())
            }
            Method::CancelTask => {
                let id = parse_cancel(params, &self.limits)?;
                Ok(self.backend.cancel_task(ctx, alias, id).await?.to_value())
            }
            // `unsupported()` already answered every other method.
            _ => Err(A2aError::UnsupportedOperation),
        }
    }
}
