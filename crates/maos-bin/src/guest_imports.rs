//! Story 38.8 — the Host side of the `inference` and `tool-call` imports. The runner sends one record per call; the
//! Host judges it, performs it once and logs how it ended before the guest hears of it.
//!
//! Order of an inference: the manifest's table, the request's own bounds, the declared model, its price, policy, halt,
//! approval, the `decided` row, the budget reservation, the `dispatched` row, the provider. A tool call: the table,
//! the bounds, the declared name, the operator's `cost = "free"`, its MCP route, then the same from policy on. A
//! refusal writes one `decided: deny` row. A call that left and whose outcome is unknown is `ambiguous`: it is not
//! sent again and nothing says it was taken back.
//!
//! A row carries Host-issued identifiers, closed words, numbers and names the manifest or the operator declared;
//! never a message, an argument, a result or the guest's request id.
// maos-control: foreign_wasm_imports
// maos-control: budget_spend_guard
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use maos_domain::halt::HaltState;
use maos_domain::invariants::i1::{CapabilityToken, IntentClass, Scope};
use maos_domain::ports::capability::{CapError, CapabilityRegistryPort};
use maos_domain::ports::inference::{
    InferenceError, InferenceOptions, InferencePort, InferenceRequest,
};
use maos_domain::ports::mcp::{McpCallResponse, McpClientPort, McpError};
use maos_egress::foreign::operation_id_text;
use maos_kernel_core::capability::cap_policy::decision::{Capability, Intent, PolicyDecision};
use maos_kernel_core::capability::CapabilityRegistryAdapter;
use maos_kernel_core::halt::HaltRegistry;
use maos_kernel_core::iac::transparency_log::{FrameKind, TransparencyLogAdapter};
use maos_kernel_core::inference::{router::MultiProviderRouter, InferencePortAdapter};
use maos_kernel_core::mcp::McpClientAdapter;
use maos_kernel_core::security::SecurityManagerAdapter;
use maos_kernel_core::telemetry::iac_rt::IacRtMetrics;
use maos_manifest::ModelCapabilities;
use maos_providers::provider::ProviderError;
use maos_providers::Provider;
use maos_wasm_host::import_wire::{
    self as wire, ImportError, ImportReply, ImportRequest, WireMessage, WireRole,
};

use crate::admission::CODE_TOOL_UNSERVED;
use crate::budget_control::{BudgetControl, GuardedProvider, ImportRefusal};
use crate::enterprise_identity::EnterpriseRuntime;
use crate::enterprise_pdp_runtime::EnterprisePdpRuntime;
use crate::foreign::config::ForeignGrants;
use crate::inference_mode::ResolvedInferenceMode;
use crate::recall_mediation::ProtocolViolation;
use crate::worker_spawn::issue_enterprise_governed_capability;

const MAX_MESSAGES: usize = 64;
const MAX_MESSAGE_BYTES: usize = 256 * 1024;
const MAX_ARGUMENT_BYTES: usize = 64 * 1024;
const MAX_RESULT_BYTES: usize = 256 * 1024;
/// Calls this Host still waits for, its sessions' and those a session gave up. A provider or tool that never answers
/// holds its thread until the Host ends.
const MAX_CALLS_IN_FLIGHT: usize = 64;
/// The authority of one call outlives no session turn.
const TOKEN_TTL_SECS: u32 = 300;
/// How often a waiting session looks whether it must end.
const POLL: Duration = Duration::from_millis(20);

type ToolClient = Arc<dyn maos_mcp::McpClient + Send + Sync>;

/// What serves the imports of every WASM Spirit of this Host.
pub struct HostImports {
    /// The router's drivers before its budget guard: each import attempt is guarded on its own.
    pub drivers: BTreeMap<String, Arc<dyn Provider>>,
    pub control: Option<Arc<BudgetControl>>,
    pub rate_limiter: Option<Arc<maos_providers::ProviderRateLimiter>>,
    /// The operator's `[host.foreign_tools]`.
    pub grants: ForeignGrants,
    /// The MCP clients of the servers it names, by server.
    pub tools: BTreeMap<String, ToolClient>,
    /// Weak: the audit writer ends only when the last registry handle does.
    pub capability: Weak<CapabilityRegistryAdapter>,
    pub security: Weak<SecurityManagerAdapter>,
    pub halts: Arc<HaltRegistry>,
    pub log: Arc<TransparencyLogAdapter>,
    pub telemetry: Arc<IacRtMetrics>,
    /// Numbers the operations of this Host.
    pub seq: AtomicU64,
    /// Calls that have not returned.
    pub in_flight: Arc<AtomicUsize>,
}

/// The drivers a guest's inference may use: those the Host routes to, and none when it only has a replay cassette by
/// its presence (no mode named, no `--live`), where the router's drivers are still the live ones.
#[must_use]
pub fn import_drivers(
    mode: &ResolvedInferenceMode,
    drivers: &BTreeMap<String, Arc<dyn Provider>>,
) -> BTreeMap<String, Arc<dyn Provider>> {
    match mode {
        ResolvedInferenceMode::Replay {
            explicit: false, ..
        } => BTreeMap::new(),
        _ => drivers.clone(),
    }
}

/// The session a call arrived in.
pub struct Caller<'a> {
    pub pid: u32,
    /// Host-issued; names the session's operation rows.
    pub run_id: &'a str,
    /// What the running manifest declares.
    pub declared: &'a ModelCapabilities,
    pub enterprise: Option<&'a EnterpriseRuntime>,
    pub pdp: Option<&'a EnterprisePdpRuntime>,
    /// Whether the session must end now: a call in flight is then given up as `ambiguous`.
    pub interrupted: &'a dyn Fn() -> bool,
}

/// One operation's identity on its rows.
#[derive(Clone)]
struct Operation {
    log: Arc<TransparencyLogAdapter>,
    pid: u32,
    run_id: String,
    seq: u64,
    id: String,
}

impl Operation {
    fn row(&self, state: &str, mut fields: serde_json::Value) -> Result<(), ImportError> {
        fields["run_id"] = self.run_id.as_str().into();
        fields["seq"] = self.seq.into();
        fields["operation_id"] = self.id.as_str().into();
        // The writer that reports a failed append: the plain one halts the Host.
        self.log
            .try_insert_kernel_event_returning_id(
                self.pid,
                FrameKind::TelemetryEvent,
                None,
                &format!("foreign.{}.op.{}:{state}", self.run_id, self.seq),
                fields.to_string().as_bytes(),
            )
            .map(|_| ())
            .map_err(|_| ImportError::LogUnavailable)
    }
}

/// The moment a call leaves: once, after its row is written, never after the session gave it up and never past a halt.
struct Departure {
    operation: Operation,
    state: AtomicU8,
    halts: Arc<HaltRegistry>,
}

const WAITING: u8 = 0;
const LEFT: u8 = 1;
const UNLOGGED: u8 = 2;
const GIVEN_UP: u8 = 3;
/// Its `dispatched` row is being written: it is neither waiting nor gone.
const LEAVING: u8 = 4;
/// A halt was raised before it left.
const HALTED: u8 = 5;

impl Departure {
    fn of(operation: &Operation, halts: &Arc<HaltRegistry>) -> Arc<Self> {
        Arc::new(Self {
            operation: operation.clone(),
            state: AtomicU8::new(WAITING),
            halts: Arc::clone(halts),
        })
    }

    fn step(&self, to: u8) -> bool {
        self.state
            .compare_exchange(WAITING, to, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    fn leave(&self) -> bool {
        if !self.step(LEAVING) {
            return false;
        }
        // Judged again here: the approval, the rows and the reservation take time.
        if halted(&self.halts, self.operation.pid) {
            self.state.store(HALTED, Ordering::Release);
            return false;
        }
        let logged = self
            .operation
            .row("dispatched", serde_json::json!({}))
            .is_ok();
        self.state
            .store(if logged { LEFT } else { UNLOGGED }, Ordering::Release);
        logged
    }

    /// `true`: it had not left, and now never will.
    fn give_up(&self) -> bool {
        self.step(GIVEN_UP)
    }

    fn is(&self, state: u8) -> bool {
        self.state.load(Ordering::Acquire) == state
    }
}

struct Departing<T: ?Sized> {
    inner: Arc<T>,
    departure: Arc<Departure>,
}

impl Provider for Departing<dyn Provider> {
    fn complete(
        &self,
        req: &InferenceRequest,
    ) -> Result<maos_domain::ports::inference::InferenceResponse, ProviderError> {
        // What the driver refuses by itself never leaves, so nothing may say that it did.
        self.inner.check_intent(req)?;
        if !self.departure.leave() {
            return Err(ProviderError::Unconfigured);
        }
        self.inner.complete(req)
    }

    fn check_intent(&self, req: &InferenceRequest) -> Result<(), ProviderError> {
        self.inner.check_intent(req)
    }

    fn credential_fingerprint(&self) -> u64 {
        self.inner.credential_fingerprint()
    }
}

/// Keeps the wire client's own error: the kernel adapter flattens it to a transport failure.
struct ObservedTool {
    wire: Departing<dyn maos_mcp::McpClient + Send + Sync>,
    ended: Arc<OnceLock<Option<ImportError>>>,
}

impl maos_mcp::McpClient for ObservedTool {
    fn call(
        &self,
        server: &str,
        tool: &str,
        args: serde_json::Value,
    ) -> Result<McpCallResponse, McpError> {
        if !self.wire.departure.leave() {
            return Err(McpError::Unconfigured);
        }
        let result = self.wire.inner.call(server, tool, args);
        let failed = |code: &str| Some(ImportError::Failed(code.to_owned()));
        let _ = self.ended.set(match &result {
            Ok(_) => None,
            Err(McpError::ServerError { .. }) => failed("server_error"),
            Err(McpError::UnknownServer(_) | McpError::Unconfigured) => failed(CODE_TOOL_UNSERVED),
            Err(McpError::Encode(_)) => failed("encode"),
            Err(McpError::NotDispatched(reason)) => failed(reason.code()),
            Err(McpError::InsufficientScope) => failed("oauth_insufficient_scope"),
            // The request may have been served: nothing read back says it was not.
            Err(_) => Some(ImportError::Ambiguous),
        });
        result
    }
}

/// How a performed call ended.
enum Ended {
    Answered(ImportReply, serde_json::Value),
    /// It never left.
    Refused(ImportError),
    /// It left and ended without a result.
    Failed(ImportError),
}

impl HostImports {
    /// Serve one record. The reply is for the guest; a record that is no import request ends the session.
    ///
    /// # Errors
    /// [`ProtocolViolation`].
    pub fn serve(&self, caller: &Caller<'_>, body: &[u8]) -> Result<Vec<u8>, ProtocolViolation> {
        let request = wire::decode_request(body)
            .map_err(|_| ProtocolViolation("malformed import request"))?;
        let reply = match self.answer(caller, request) {
            Ok(reply) => reply,
            Err(error) => ImportReply::Refused(error),
        };
        // Results are bounded far below a frame, before the row that says they were delivered.
        wire::encode_reply(&reply).map_err(|_| ProtocolViolation("unencodable import reply"))
    }

    fn answer(
        &self,
        caller: &Caller<'_>,
        request: ImportRequest,
    ) -> Result<ImportReply, ImportError> {
        let mut id = [0; 16];
        getrandom::fill(&mut id).map_err(|_| ImportError::LogUnavailable)?;
        let operation = Operation {
            log: Arc::clone(&self.log),
            pid: caller.pid,
            run_id: caller.run_id.to_owned(),
            seq: self.seq.fetch_add(1, Ordering::Relaxed),
            id: operation_id_text(&id),
        };
        match request {
            ImportRequest::Infer {
                request_id,
                provider,
                model,
                messages,
                max_output_tokens,
            } => {
                let bytes: usize = messages.iter().map(|message| message.content.len()).sum();
                let mut decided = serde_json::json!({
                    "kind": "inference_import",
                    "body_len": bytes,
                    "max_output_tokens": max_output_tokens,
                });
                let judged = self
                    .judge_inference(
                        caller,
                        &request_id,
                        &provider,
                        &model,
                        &messages,
                        max_output_tokens,
                        &mut decided,
                    )
                    .and_then(|()| {
                        self.authorize(
                            caller,
                            Scope::ProviderInfer {
                                provider: provider.clone(),
                            },
                        )
                    });
                let token = decide(&operation, decided, judged)?;
                let departure = Departure::of(&operation, &self.halts);
                let work = self.inference(
                    token.clone(),
                    provider,
                    model,
                    prompt(&messages),
                    max_output_tokens,
                    Arc::clone(&departure),
                )?;
                self.perform(caller, &operation, &departure, &token, work)
            }
            ImportRequest::ToolCall {
                request_id,
                tool,
                arguments,
            } => {
                let mut decided = serde_json::json!({
                    "kind": "tool_import",
                    "body_len": arguments.len(),
                });
                let judged = self
                    .judge_tool(caller, &request_id, &tool, &arguments, &mut decided)
                    .and_then(|ready| {
                        let scope = Scope::McpCall {
                            server: ready.server.clone(),
                            tool: ready.tool.clone(),
                        };
                        self.authorize(caller, scope).map(|token| (ready, token))
                    });
                let (ready, token) = decide(&operation, decided, judged)?;
                let departure = Departure::of(&operation, &self.halts);
                let work = self.tool(token.clone(), ready, Arc::clone(&departure))?;
                self.perform(caller, &operation, &departure, &token, work)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn judge_inference(
        &self,
        caller: &Caller<'_>,
        request_id: &str,
        provider: &str,
        model: &str,
        messages: &[WireMessage],
        max_output_tokens: u32,
        decided: &mut serde_json::Value,
    ) -> Result<(), ImportError> {
        let invalid = |why: &str| Err(ImportError::Invalid(why.to_owned()));
        let declared = caller
            .declared
            .inference
            .as_ref()
            .ok_or(ImportError::CapabilityDenied)?;
        if !is_request_id(request_id) {
            return invalid("request-id is 1 to 64 of [A-Za-z0-9_-]");
        }
        if messages.is_empty() || messages.len() > MAX_MESSAGES {
            return invalid("1 to 64 messages");
        }
        if messages.iter().map(|m| m.content.len()).sum::<usize>() > MAX_MESSAGE_BYTES {
            return invalid("messages are at most 256 KiB in total");
        }
        if max_output_tokens == 0 {
            return invalid("max-output-tokens is required and at least 1");
        }
        let name = format!("{provider}/{model}");
        if !declared.models.contains(&name) {
            return Err(ImportError::NotDeclared);
        }
        // Declared by the signed manifest, so no longer text the guest chose.
        decided["model"] = name.into();
        // A Host with no budget policy prices nothing; what it starts without a budget was warned about at start.
        if let Some(control) = &self.control {
            if control.policy().price(provider, model).is_none() {
                return Err(ImportError::Unpriced);
            }
        }
        if !self.drivers.contains_key(provider) {
            return Err(ImportError::Failed("provider_unconfigured".into()));
        }
        Ok(())
    }

    fn judge_tool(
        &self,
        caller: &Caller<'_>,
        request_id: &str,
        tool: &str,
        arguments: &str,
        decided: &mut serde_json::Value,
    ) -> Result<ReadyTool, ImportError> {
        let invalid = |why: &str| Err(ImportError::Invalid(why.to_owned()));
        let declared = caller
            .declared
            .tool_call
            .as_ref()
            .ok_or(ImportError::CapabilityDenied)?;
        if !is_request_id(request_id) {
            return invalid("request-id is 1 to 64 of [A-Za-z0-9_-]");
        }
        if !declared.tools.iter().any(|name| name == tool) {
            return Err(ImportError::NotDeclared);
        }
        decided["tool"] = tool.into();
        if arguments.len() > MAX_ARGUMENT_BYTES {
            return invalid("arguments are at most 64 KiB");
        }
        let arguments = match serde_json::from_str(arguments) {
            Ok(arguments @ serde_json::Value::Object(_)) => arguments,
            _ => return invalid("arguments are one JSON object"),
        };
        if !self.grants.is_free_tool(tool) {
            return Err(ImportError::Unpriced);
        }
        let unserved = || ImportError::Failed(CODE_TOOL_UNSERVED.into());
        let route = self.grants.tool_route(tool).ok_or_else(unserved)?;
        let client = self.tools.get(&route.server).ok_or_else(unserved)?;
        decided["server"] = route.server.as_str().into();
        Ok(ReadyTool {
            client: Arc::clone(client),
            server: route.server.clone(),
            tool: route.tool.clone(),
            arguments,
        })
    }

    /// Policy, halt and approval, in that order; the token of exactly this authority. The approval store keeps the
    /// kernel's rule for a Spirit: the call is refused, and a human's yes lets the Spirit ask once more.
    fn authorize(&self, caller: &Caller<'_>, scope: Scope) -> Result<CapabilityToken, ImportError> {
        let gone = || ImportError::Stopped;
        let security = self.security.upgrade().ok_or_else(gone)?;
        let capability = self.capability.upgrade().ok_or_else(gone)?;
        let intent = match &scope {
            Scope::ProviderInfer { provider } => Intent::ProviderInfer {
                provider: provider.clone(),
            },
            Scope::McpCall { server, tool } => Intent::McpCall {
                server: server.clone(),
                tool: tool.clone(),
            },
            _ => return Err(ImportError::CapabilityDenied),
        };
        let decision = security.policy().evaluate(
            caller.pid,
            &Capability {
                scope: scope.clone(),
            },
            &intent,
        );
        if decision == PolicyDecision::Deny {
            return Err(ImportError::CapabilityDenied);
        }
        if halted(&self.halts, caller.pid) {
            return Err(ImportError::Halted);
        }
        issue_enterprise_governed_capability(
            &capability,
            caller.enterprise,
            caller.pdp,
            caller.pid,
            scope,
            TOKEN_TTL_SECS,
            // What the inference and MCP ports verify a token against.
            [0; 32],
            IntentClass::Standard,
        )
        .map_err(|_| {
            if matches!(decision, PolicyDecision::RequireApproval { .. }) {
                ImportError::ApprovalDenied
            } else {
                ImportError::CapabilityDenied
            }
        })
    }

    /// The provider call, through the kernel's port and a router of this one guarded driver.
    fn inference(
        &self,
        token: CapabilityToken,
        provider: String,
        model: String,
        prompt: String,
        max_tokens: u32,
        departure: Arc<Departure>,
    ) -> Result<Work, ImportError> {
        let driver = self
            .drivers
            .get(&provider)
            .ok_or_else(|| ImportError::Failed("provider_unconfigured".into()))?;
        let mut driver: Arc<dyn Provider> = Arc::new(Departing {
            inner: Arc::clone(driver),
            departure: Arc::clone(&departure),
        });
        let refusal = ImportRefusal::default();
        if let Some(control) = &self.control {
            driver = Arc::new(GuardedProvider::for_import(
                &provider,
                driver,
                Arc::clone(control),
                Arc::clone(&refusal),
            ));
        }
        let port = InferencePortAdapter::new(
            Arc::new(MultiProviderRouter::new(
                BTreeMap::from([(provider.clone(), driver)]),
                None,
            )),
            self.capability.upgrade().ok_or(ImportError::Stopped)?,
            Arc::clone(&self.log),
            Arc::clone(&self.telemetry),
        );
        let port = match &self.rate_limiter {
            Some(limiter) => port.with_rate_limiter(Arc::clone(limiter)),
            None => port,
        };
        Ok(Box::new(move || {
            let request = InferenceRequest::new(
                token.spirit_pid,
                token,
                prompt,
                InferenceOptions {
                    max_tokens,
                    temperature: None,
                    model_id: Some(model),
                },
                Some(provider),
                Vec::new(),
            )
            // The guard prices the attempt against the model that answered.
            .with_model_observation(Arc::default());
            let result = port.complete(request);
            if departure.is(HALTED) {
                return Ended::Refused(ImportError::Halted);
            }
            if departure.is(UNLOGGED) {
                return Ended::Refused(ImportError::LogUnavailable);
            }
            if let Some(code) = refusal.get() {
                return Ended::Refused(if code == "budget_unpriced" {
                    ImportError::Unpriced
                } else {
                    ImportError::BudgetRefused(code.clone())
                });
            }
            let failed = |code: String| Ended::Failed(ImportError::Failed(code));
            match result {
                Ok(answer) => {
                    if answer.text.len() > MAX_RESULT_BYTES {
                        return failed("result_too_large".into());
                    }
                    let usage = answer.usage;
                    Ended::Answered(
                        ImportReply::Inferred {
                            text: answer.text,
                            input_tokens: usage.input_tokens,
                            output_tokens: usage.output_tokens,
                        },
                        serde_json::json!({
                            "input_tokens": usage.input_tokens,
                            "output_tokens": usage.output_tokens,
                        }),
                    )
                }
                Err(error) if !departure.is(LEFT) => Ended::Refused(match error {
                    InferenceError::CapabilityDenied => ImportError::CapabilityDenied,
                    InferenceError::RateLimited { .. } => {
                        ImportError::Failed("rate_limited".into())
                    }
                    InferenceError::ModelPinRefused => {
                        ImportError::Failed("model_pin_refused".into())
                    }
                    _ => ImportError::Failed("provider_unconfigured".into()),
                }),
                // The provider answered, and its answer was a refusal or unreadable.
                Err(InferenceError::ProviderRejected { status, .. }) => {
                    failed(format!("http_{status}"))
                }
                Err(InferenceError::RateLimited { .. }) => failed("http_429".into()),
                Err(InferenceError::MalformedResponse(_)) => failed("malformed_response".into()),
                Err(_) => Ended::Failed(ImportError::Ambiguous),
            }
        }))
    }

    /// The tool call, through the kernel's MCP adapter and the Host's own client.
    fn tool(
        &self,
        token: CapabilityToken,
        ready: ReadyTool,
        departure: Arc<Departure>,
    ) -> Result<Work, ImportError> {
        let ended = Arc::new(OnceLock::new());
        let adapter = McpClientAdapter::new(
            Arc::new(ObservedTool {
                wire: Departing {
                    inner: ready.client,
                    departure: Arc::clone(&departure),
                },
                ended: Arc::clone(&ended),
            }),
            self.capability.upgrade().ok_or(ImportError::Stopped)?,
            Arc::clone(&self.log),
            Arc::clone(&self.telemetry),
        );
        Ok(Box::new(move || {
            let result = adapter.call(&token, &ready.server, &ready.tool, ready.arguments);
            if departure.is(HALTED) {
                return Ended::Refused(ImportError::Halted);
            }
            if departure.is(UNLOGGED) {
                return Ended::Refused(ImportError::LogUnavailable);
            }
            if !departure.is(LEFT) {
                return Ended::Refused(ImportError::CapabilityDenied);
            }
            if let Some(Some(error)) = ended.get() {
                return Ended::Failed(error.clone());
            }
            let failed = |code: &str| Ended::Failed(ImportError::Failed(code.to_owned()));
            match result {
                Ok(answer) => {
                    let content = answer.content.to_string();
                    if content.len() > MAX_RESULT_BYTES {
                        return failed("result_too_large");
                    }
                    let fields = serde_json::json!({
                        "result_len": content.len(),
                        "is_error": answer.is_error,
                    });
                    Ended::Answered(
                        ImportReply::ToolResult {
                            content,
                            is_error: answer.is_error,
                        },
                        fields,
                    )
                }
                // The server answered and the authority was withdrawn meanwhile: the result is not delivered.
                Err(_) => failed("capability_revoked"),
            }
        }))
    }

    /// Run `work` beside the session and log how it ended. A session that must end meanwhile does not wait for it.
    fn perform(
        &self,
        caller: &Caller<'_>,
        operation: &Operation,
        departure: &Departure,
        token: &CapabilityToken,
        work: Work,
    ) -> Result<ImportReply, ImportError> {
        let (tx, rx) = std::sync::mpsc::channel();
        let slot = Slot::take(&self.in_flight);
        let started = slot.map(|slot| {
            std::thread::Builder::new()
                .name("maos-guest-import".into())
                .spawn(move || {
                    let ended = work();
                    drop(slot);
                    let _ = tx.send(ended);
                })
        });
        let ended = match started {
            None | Some(Err(_)) => Ended::Refused(ImportError::Failed("host_busy".into())),
            Some(Ok(_)) => loop {
                match rx.recv_timeout(POLL) {
                    Ok(ended) => break ended,
                    Err(RecvTimeoutError::Timeout) => {
                        if !(caller.interrupted)() {
                            continue;
                        }
                        if departure.give_up() {
                            break Ended::Refused(ImportError::Stopped);
                        }
                        // Logged as gone: nothing can say it was not served. Otherwise its row is being written,
                        // or was refused, and the call is about to say which.
                        if departure.is(LEFT) {
                            break Ended::Failed(ImportError::Ambiguous);
                        }
                    }
                    // The call panicked.
                    Err(RecvTimeoutError::Disconnected) => {
                        break if departure.give_up() {
                            Ended::Refused(ImportError::Stopped)
                        } else if departure.is(HALTED) {
                            Ended::Refused(ImportError::Halted)
                        } else if departure.is(UNLOGGED) {
                            Ended::Refused(ImportError::LogUnavailable)
                        } else {
                            Ended::Failed(ImportError::Ambiguous)
                        };
                    }
                }
            },
        };
        // The authority ends with the call, whoever still holds the token.
        let revoked = self.capability.upgrade().is_some_and(|capability| {
            matches!(
                capability.revoke(token.token_id),
                Ok(()) | Err(CapError::Revoked | CapError::UnknownToken)
            )
        });
        match ended {
            Ended::Answered(reply, mut fields) => {
                // The row says what the guest gets.
                if !revoked {
                    fields["outcome"] = "failed".into();
                    fields["code"] = "capability_not_withdrawn".into();
                    operation.row("settled", fields)?;
                    return Err(ImportError::Failed("capability_not_withdrawn".into()));
                }
                fields["outcome"] = "answered".into();
                operation.row("settled", fields)?;
                Ok(reply)
            }
            Ended::Refused(error) => {
                operation.row("refused", serde_json::json!({ "code": error.code() }))?;
                Err(error)
            }
            Ended::Failed(ImportError::Ambiguous) => {
                operation.row("ambiguous", serde_json::json!({}))?;
                Err(ImportError::Ambiguous)
            }
            Ended::Failed(error) => {
                operation.row(
                    "settled",
                    serde_json::json!({ "outcome": "failed", "code": error.code() }),
                )?;
                Err(error)
            }
        }
    }
}

fn halted(halts: &HaltRegistry, pid: u32) -> bool {
    halts
        .drain_for_spirit_dry_run(pid)
        .iter()
        .any(|(_, state)| *state == HaltState::PendingResolution)
}

type Work = Box<dyn FnOnce() -> Ended + Send>;

/// One of the [`MAX_CALLS_IN_FLIGHT`] threads, held until its call returns.
struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn take(in_flight: &Arc<AtomicUsize>) -> Option<Self> {
        let slot = Self(Arc::clone(in_flight));
        (in_flight.fetch_add(1, Ordering::AcqRel) < MAX_CALLS_IN_FLIGHT).then_some(slot)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

struct ReadyTool {
    client: ToolClient,
    server: String,
    tool: String,
    arguments: serde_json::Value,
}

/// Write the decision before anything follows from it.
fn decide<T>(
    operation: &Operation,
    mut fields: serde_json::Value,
    judged: Result<T, ImportError>,
) -> Result<T, ImportError> {
    match &judged {
        Ok(_) => fields["decision"] = "allow".into(),
        Err(error) => {
            fields["decision"] = "deny".into();
            fields["code"] = error.code().into();
        }
    }
    operation.row("decided", fields)?;
    judged
}

fn is_request_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// The drivers take one text. A single user message is that text, unless it looks like a list: everything else is a
/// JSON array of `{"role", "content"}`, so no content can pass for another turn.
fn prompt(messages: &[WireMessage]) -> String {
    match messages {
        [WireMessage {
            role: WireRole::User,
            content,
        }] if !content.trim_start().starts_with('[') => content.clone(),
        _ => messages
            .iter()
            .map(|message| {
                let role = match message.role {
                    WireRole::System => "system",
                    WireRole::User => "user",
                    WireRole::Assistant => "assistant",
                };
                serde_json::json!({ "role": role, "content": message.content })
            })
            .collect::<serde_json::Value>()
            .to_string(),
    }
}
