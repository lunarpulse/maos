//! Wasmtime `Store<T>` state for the contained runner.
//!
//! `wasip2`-targeted components (built via `cargo component`/`wit-bindgen`
//! with the `wasm32-wasip2` target, as `guests/echo-spirit` is) import
//! `wasi:cli`/`wasi:io` interfaces even when the guest code itself never
//! calls them — the Rust std runtime startup pulls them in. `HostState` +
//! `wasmtime_wasi::p2::add_to_linker_sync` satisfy those imports with a
//! minimal WASI context. The runner runs inside ADR-031's T2 process boundary
//! once launched by `spawn_and_bridge`; the production launch is
//! `17-3c-wasm-spirit-on-the-bus-under-t2`. WASI is not that security boundary.

use std::io::{BufReader, BufWriter};

use crate::import_wire::{self, ImportError, ImportReply, ImportRequest, WireMessage, WireRole};
use crate::recall_wire::{self as wire, RecallReply, RecallRequest, WireBytes, WireError};
use crate::wit_guest::agent::maos::spirit::{inference, tool_call};
use crate::wit_guest::maos::spirit::context as ctx;
use crate::wit_guest::maos::spirit::recall as wit;
use crate::wit_guest::maos::spirit::skills as sk;
use wasmtime::component::ResourceTable;
use wasmtime_wasi::{WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};

pub struct HostState {
    ctx: WasiCtx,
    table: ResourceTable,
    pub limits: wasmtime::StoreLimits,
    // The frame pump and nested host imports MUST share this one buffer pair.
    // Replacing the reader would discard already-prefetched inbound bytes.
    pub reader: BufReader<std::io::Stdin>,
    pub writer: BufWriter<std::io::Stdout>,
    pub in_export: bool,
    pub recall_broken: bool,
    recall_closed: bool,
}

impl HostState {
    /// A minimal WASI context: no preopened directories, no network, no
    /// inherited env/args. The guest gets only what the WIT world's
    /// `handle-frame`/`on-start`/`on-shutdown` exports need — nothing.
    pub fn new() -> Self {
        Self {
            ctx: WasiCtxBuilder::new()
                .stdout(std::io::stderr())
                .stderr(std::io::stderr())
                .build(),
            table: ResourceTable::new(),
            reader: BufReader::new(std::io::stdin()),
            writer: BufWriter::new(std::io::stdout()),
            in_export: false,
            recall_broken: false,
            recall_closed: false,
            // `memory_size` caps each linear memory; one memory makes 64 MiB
            // the aggregate guest cap (Spirit components define one memory).
            limits: wasmtime::StoreLimitsBuilder::new()
                .memory_size(64 * 1024 * 1024)
                .instances(16)
                .memories(1)
                .tables(16)
                .table_elements(65_536)
                .build(),
        }
    }

    fn exchange(&mut self, request: RecallRequest) -> Result<RecallReply, wit::RecallError> {
        if !self.in_export || self.recall_broken || self.recall_closed {
            return Err(wit::RecallError::Unavailable);
        }
        let body = wire::encode_request(&request).map_err(|_| wit::RecallError::Unavailable)?;
        match self.record(&body) {
            Some(body) => wire::decode_reply(&body).map_err(|_| self.desync()),
            None => Err(wit::RecallError::Unavailable),
        }
    }

    /// Send one record and read its reply; `None` once the stream is closed or broken.
    fn record(&mut self, body: &[u8]) -> Option<Vec<u8>> {
        if maos_frame_codec::write_frame(&mut self.writer, body).is_err() {
            self.recall_broken = true;
            return None;
        }
        match maos_frame_codec::read_frame(&mut self.reader) {
            Ok(Some(body)) => Some(body),
            Ok(None) => {
                self.recall_closed = true;
                None
            }
            Err(_) => {
                self.recall_broken = true;
                None
            }
        }
    }

    /// One `inference` or `tool-call` record. Outside an export, and once the stream is gone, the call is `stopped`:
    /// the Host never saw it, or is gone.
    fn import(&mut self, request: &ImportRequest) -> Result<ImportReply, ImportError> {
        if !self.in_export || self.recall_broken || self.recall_closed {
            return Err(ImportError::Stopped);
        }
        let body = import_wire::encode_request(request)
            .map_err(|_| ImportError::Invalid("the request is too large".into()))?;
        // The request may have left: what became of it is not known here.
        let reply = self.record(&body).ok_or(ImportError::Ambiguous)?;
        match import_wire::decode_reply(&reply) {
            Ok(ImportReply::Refused(error)) => Err(error),
            Ok(reply) => Ok(reply),
            Err(_) => {
                self.recall_broken = true;
                Err(ImportError::Ambiguous)
            }
        }
    }

    /// A reply of the other import's shape.
    fn mismatched(&mut self) -> ImportError {
        self.recall_broken = true;
        ImportError::Ambiguous
    }

    fn desync(&mut self) -> wit::RecallError {
        self.recall_broken = true;
        wit::RecallError::Unavailable
    }
}

impl WasiView for HostState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.ctx,
            table: &mut self.table,
        }
    }
}

impl wit::Host for HostState {
    fn recall(&mut self, filter: wit::RecallFilter) -> Result<wit::RecallPage, wit::RecallError> {
        let request = RecallRequest::Recall {
            filter: wire::WireFilter {
                kind: filter.kind,
                since_ns: filter.since_ns,
                until_ns: filter.until_ns,
                limit: filter.limit,
                intent_filter: filter.intent_filter,
                cursor: filter.cursor.map(|cursor| wire::WireCursor {
                    last_timestamp_ns: cursor.last_timestamp_ns,
                    last_frame_id: WireBytes(cursor.last_frame_id),
                }),
            },
        };
        match self.exchange(request)? {
            RecallReply::Page {
                entries,
                next_cursor,
            } => {
                if entries.iter().any(|entry| entry.frame_id.0.len() != 16)
                    || next_cursor
                        .as_ref()
                        .is_some_and(|cursor| cursor.last_frame_id.0.len() != 16)
                {
                    return Err(self.desync());
                }
                Ok(wit::RecallPage {
                    entries: entries
                        .into_iter()
                        .map(|entry| wit::RecallEntry {
                            frame_id: entry.frame_id.0,
                            timestamp_ns: entry.timestamp_ns,
                            kind: entry.kind,
                            intent: entry.intent,
                            payload_available: entry.payload_available,
                        })
                        .collect(),
                    next_cursor: next_cursor.map(|cursor| wit::RecallCursor {
                        last_timestamp_ns: cursor.last_timestamp_ns,
                        last_frame_id: cursor.last_frame_id.0,
                    }),
                })
            }
            RecallReply::Error(error) => Err(error.into()),
            _ => Err(self.desync()),
        }
    }

    fn fetch(&mut self, frame_id: Vec<u8>) -> Result<wit::FetchResponse, wit::RecallError> {
        match self.exchange(RecallRequest::Fetch {
            frame_id: WireBytes(frame_id),
        })? {
            RecallReply::Fetched {
                frame_id,
                timestamp_ns,
                kind,
                intent,
                payload,
                origin,
            } => {
                use crate::wit_guest::maos::spirit::frames::FrameOrigin;
                let origin = match origin.as_str() {
                    "human-authored" => FrameOrigin::HumanAuthored,
                    "spirit-auto" => FrameOrigin::SpiritAuto,
                    "spirit-drafted-human-approved" => FrameOrigin::SpiritDraftedHumanApproved,
                    "kernel" => FrameOrigin::Kernel,
                    _ => return Err(self.desync()),
                };
                if frame_id.0.len() != 16 {
                    return Err(self.desync());
                }
                Ok(wit::FetchResponse {
                    frame_id: frame_id.0,
                    timestamp_ns,
                    kind,
                    intent,
                    payload: payload.0,
                    origin,
                })
            }
            RecallReply::Error(error) => Err(error.into()),
            _ => Err(self.desync()),
        }
    }
}

impl crate::wit_guest::maos::spirit::context::Host for HostState {
    fn report(&mut self, used_tokens: u32) -> Result<ctx::ContextStatus, ctx::ContextError> {
        use ctx::ContextLevel as L;
        let level = |n: u8| {
            [L::Within, L::Pressure, L::Limit, L::Exhausted]
                .get(usize::from(n))
                .copied()
        };
        match self.exchange(RecallRequest::Context { used_tokens }) {
            Ok(RecallReply::Context {
                used,
                window,
                level: now,
                crossed,
            }) => match (level(now), crossed.map(|n| level(n).ok_or(())).transpose()) {
                (Some(level), Ok(crossed)) => Ok(ctx::ContextStatus {
                    used,
                    window,
                    level,
                    crossed,
                }),
                _ => Err(self.desync()).map_err(|_| ctx::ContextError::Unavailable),
            },
            Ok(RecallReply::Error(WireError::CapabilityDenied)) => {
                Err(ctx::ContextError::NotAdmitted)
            }
            Ok(_) => Err(self.desync()).map_err(|_| ctx::ContextError::Unavailable),
            Err(_) => Err(ctx::ContextError::Unavailable),
        }
    }
}

impl HostState {
    fn skill(&mut self, request: RecallRequest) -> Result<sk::Queued, sk::SkillError> {
        match self.exchange(request) {
            Ok(RecallReply::Skill { entry_id, target }) => Ok(sk::Queued { entry_id, target }),
            Ok(RecallReply::Error(WireError::CapabilityDenied)) => {
                Err(sk::SkillError::CapabilityDenied)
            }
            Ok(RecallReply::Error(WireError::Refused(code))) => Err(sk::SkillError::Refused(code)),
            Ok(RecallReply::Error(WireError::Unavailable)) => Err(sk::SkillError::Unavailable),
            Ok(_) => Err(self.desync()).map_err(|_| sk::SkillError::Unavailable),
            Err(_) => Err(sk::SkillError::Unavailable),
        }
    }
}

impl sk::Host for HostState {
    fn author(&mut self, document: String) -> Result<sk::Queued, sk::SkillError> {
        self.skill(RecallRequest::SkillAuthor { document })
    }
    fn propose(
        &mut self,
        target_id: String,
        target_version: String,
        diff: String,
    ) -> Result<sk::Queued, sk::SkillError> {
        self.skill(RecallRequest::SkillPropose {
            target_id,
            target_version,
            diff,
        })
    }
}

impl inference::Host for HostState {
    fn infer(
        &mut self,
        req: inference::InferRequest,
    ) -> Result<inference::InferResponse, inference::InferError> {
        let request = ImportRequest::Infer {
            request_id: req.request_id,
            provider: req.model.provider,
            model: req.model.model,
            messages: req
                .messages
                .into_iter()
                .map(|message| WireMessage {
                    role: match message.role {
                        inference::ChatRole::System => WireRole::System,
                        inference::ChatRole::User => WireRole::User,
                        inference::ChatRole::Assistant => WireRole::Assistant,
                    },
                    content: message.content,
                })
                .collect(),
            max_output_tokens: req.max_output_tokens,
        };
        match self.import(&request) {
            Ok(ImportReply::Inferred {
                text,
                input_tokens,
                output_tokens,
            }) => Ok(inference::InferResponse {
                text,
                input_tokens,
                output_tokens,
            }),
            Ok(_) => Err(self.mismatched().into()),
            Err(error) => Err(error.into()),
        }
    }
}

impl From<ImportError> for inference::InferError {
    fn from(error: ImportError) -> Self {
        match error {
            ImportError::CapabilityDenied => Self::CapabilityDenied,
            ImportError::NotDeclared => Self::ModelNotDeclared,
            ImportError::Invalid(detail) => Self::InvalidRequest(detail),
            ImportError::BudgetRefused(code) => Self::BudgetRefused(code),
            ImportError::Unpriced => Self::Unpriced,
            ImportError::ApprovalDenied => Self::ApprovalDenied,
            ImportError::Halted => Self::Halted,
            ImportError::Stopped => Self::Stopped,
            ImportError::LogUnavailable => Self::LogUnavailable,
            ImportError::Failed(code) => Self::ProviderFailed(code),
            ImportError::Ambiguous => Self::Ambiguous,
        }
    }
}

impl tool_call::Host for HostState {
    fn call(
        &mut self,
        req: tool_call::ToolRequest,
    ) -> Result<tool_call::ToolResponse, tool_call::ToolError> {
        let request = ImportRequest::ToolCall {
            request_id: req.request_id,
            tool: req.tool,
            arguments: req.arguments,
        };
        match self.import(&request) {
            Ok(ImportReply::ToolResult { content, is_error }) => {
                Ok(tool_call::ToolResponse { content, is_error })
            }
            Ok(_) => Err(self.mismatched().into()),
            Err(error) => Err(error.into()),
        }
    }
}

impl From<ImportError> for tool_call::ToolError {
    fn from(error: ImportError) -> Self {
        match error {
            ImportError::CapabilityDenied => Self::CapabilityDenied,
            ImportError::NotDeclared => Self::ToolNotDeclared,
            ImportError::Invalid(detail) => Self::InvalidArguments(detail),
            ImportError::Unpriced => Self::Unpriced,
            ImportError::ApprovalDenied => Self::ApprovalDenied,
            ImportError::Halted => Self::Halted,
            ImportError::Stopped => Self::Stopped,
            ImportError::LogUnavailable => Self::LogUnavailable,
            // No tool is billable, so the Host never answers a tool call with a budget code.
            ImportError::BudgetRefused(code) | ImportError::Failed(code) => Self::ToolFailed(code),
            ImportError::Ambiguous => Self::Ambiguous,
        }
    }
}

impl From<WireError> for wit::RecallError {
    fn from(error: WireError) -> Self {
        match error {
            WireError::ScopeViolation => Self::ScopeViolation,
            WireError::FrameNotFound => Self::FrameNotFound,
            WireError::InvalidRequest(detail) => Self::InvalidRequest(detail),
            WireError::LimitExceeded(limit) => Self::LimitExceeded(limit),
            WireError::CapabilityDenied => Self::CapabilityDenied,
            WireError::ConsentWithheld => Self::ConsentWithheld,
            WireError::ReplyTooLarge(bound) => Self::ReplyTooLarge(bound),
            WireError::Unavailable | WireError::Refused(_) => Self::Unavailable,
        }
    }
}
