#![forbid(unsafe_code)]

//! MCP client adapter — kernel-side capability mediation + Transparency-Log
//! emission for MCP tool invocations (Story 5.5c).
//!
//! Mirrors `InferencePortAdapter` at `crates/maos-kernel-core/src/inference/mod.rs`.
//! Holds the wire-level `McpClient` from `maos-mcp` + the capability registry +
//! the Transparency Log adapter + the telemetry stream.

use std::sync::Arc;

use maos_domain::invariants::i1::{CapabilityToken, Scope, TokenId};
use maos_domain::ports::mcp::{
    ArmRefused, AuditState, CallScope, ClaimToken, Lost, McpCallResponse, McpClientPort, McpError,
    McpRequest, NotDispatchedReason, Outcome as Terminal, UnknownDetail,
};

use crate::capability::CapabilityRegistryAdapter;
use crate::iac::{FrameKind, TransparencyLogAdapter};
use crate::telemetry::iac_rt::{IacRtMetrics, Outcome, Service};

/// Whether an adapter serves reads (`call`) or mutating writes (`call_write`).
/// A read adapter cannot be used for the write path and the reverse (D-23-9-31).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationClass {
    Read,
    Write,
}

/// Everything one write needs, built by the caller before `call_write` (P0). The
/// audit rows carry `scope.call_id()` as their correlation id.
#[derive(Clone)]
pub struct WriteContext {
    pub token: CapabilityToken,
    pub server: String,
    pub tool: String,
    pub args: serde_json::Value,
}

/// The caller's extractor found no usable content in an answered response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtractError;

/// A write audit row that could not be recorded. Each has a fixed, payload-free
/// stderr line and quarantines the write lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteFault {
    /// The row of a sent or unknown outcome failed to append.
    OutcomeUnrecorded,
    /// The `#not_dispatched` closing row after a committed intent failed to append.
    ClosingUnrecorded,
    /// An intent append never resolved.
    IntentUnresolved,
}

impl WriteFault {
    pub const fn stderr_line(self) -> &'static str {
        match self {
            Self::OutcomeUnrecorded => "write-outcome-unrecorded",
            Self::ClosingUnrecorded => "write-closing-unrecorded",
            Self::IntentUnresolved => "write-intent-unresolved",
        }
    }
}

/// Receives each [`WriteFault`] so the owner can quarantine the lane.
pub type FaultSink = Arc<dyn Fn(WriteFault) + Send + Sync>;

/// Kernel-side adapter for the MCP client port.
#[maos_attrs::i9_exempt(
    reason = "mcp-client adapter aggregate; holds Arc references to wire-level client + audit infrastructure"
)]
pub struct McpClientAdapter {
    client: Arc<dyn maos_mcp::McpClient + Send + Sync>,
    capability: Arc<CapabilityRegistryAdapter>,
    transparency_log: Arc<TransparencyLogAdapter>,
    telemetry: Arc<IacRtMetrics>,
    class: OperationClass,
    fault_sink: Option<FaultSink>,
}

impl McpClientAdapter {
    /// A read adapter.
    pub fn new(
        client: Arc<dyn maos_mcp::McpClient + Send + Sync>,
        capability: Arc<CapabilityRegistryAdapter>,
        transparency_log: Arc<TransparencyLogAdapter>,
        telemetry: Arc<IacRtMetrics>,
    ) -> Self {
        Self::with_class(
            client,
            capability,
            transparency_log,
            telemetry,
            OperationClass::Read,
        )
    }

    pub fn with_class(
        client: Arc<dyn maos_mcp::McpClient + Send + Sync>,
        capability: Arc<CapabilityRegistryAdapter>,
        transparency_log: Arc<TransparencyLogAdapter>,
        telemetry: Arc<IacRtMetrics>,
        class: OperationClass,
    ) -> Self {
        Self {
            client,
            capability,
            transparency_log,
            telemetry,
            class,
            fault_sink: None,
        }
    }

    /// Registers the owner of the write lane, told of every [`WriteFault`].
    pub fn with_fault_sink(mut self, sink: FaultSink) -> Self {
        self.fault_sink = Some(sink);
        self
    }

    /// Emits the fault's payload-free stderr line and tells the lane owner.
    pub fn signal_fault(&self, fault: WriteFault) {
        eprintln!("{}", fault.stderr_line());
        if let Some(sink) = &self.fault_sink {
            sink(fault);
        }
    }

    /// Verify the capability token authorizes `Scope::McpCall` for the given
    /// server + tool combination.
    fn check_capability(
        &self,
        token: &CapabilityToken,
        server: &str,
        tool: &str,
    ) -> Result<(), McpError> {
        // posture_hash and SandboxTier are hardcoded zeros — consistent with
        // InferencePortAdapter (inference/mod.rs) which uses the same pattern.
        // Real posture-hash and tier will be wired when the kernel tracks per-call posture state.
        let posture_hash = [0u8; 32];
        self.capability
            .verify_and_audit(
                token,
                posture_hash,
                maos_domain::invariants::i9::SandboxTier(0),
            )
            .map_err(|_e| McpError::CapabilityDenied {
                server: server.into(),
                tool: tool.into(),
            })?;

        let scope = self.capability.get_token_scope(&token.token_id);
        match scope {
            Some(Scope::McpCall { server: s, tool: t }) if s == server && t == tool => {
                if self.capability.context_budget().exhausted(token.spirit_pid) {
                    return Err(self.transparency_log.refuse_context_mcp(
                        token.spirit_pid,
                        server,
                        tool,
                    ));
                }
                Ok(())
            }
            _ => Err(McpError::CapabilityDenied {
                server: server.into(),
                tool: tool.into(),
            }),
        }
    }

    /// One row of a write, correlated by the scope's canonical `call_id`.
    fn append_row(
        &self,
        scope: &CallScope,
        ctx: &WriteContext,
        suffix: &str,
        payload: &[u8],
    ) -> bool {
        let mut token_bytes = [0u8; 32];
        token_bytes[..16].copy_from_slice(&ctx.token.token_id.0);
        let intent = format!("mcp:{}/{}{suffix}", ctx.server, ctx.tool);
        self.transparency_log
            .try_append_mcp_write_row(
                ctx.token.spirit_pid,
                Some(&token_bytes),
                scope.call_id().as_str(),
                &intent,
                payload,
                maos_domain::invariants::i3::FrameOrigin::SpiritAuto,
            )
            .is_ok()
    }

    /// `begin_append`, the row, `finalize`. A failed row signals its fault and the
    /// state records `IntentOnly`; the claim is finalized either way.
    fn append_claimed(
        &self,
        scope: &CallScope,
        ctx: &WriteContext,
        token: &ClaimToken,
        outcome: Terminal,
        suffix: &str,
    ) -> Result<AuditState, Lost> {
        scope.begin_append(token).map_err(|_| Lost)?;
        let payload = serde_json::to_vec(&ctx.args).unwrap_or_default();
        let recorded = self.append_row(scope, ctx, suffix, &payload);
        let audit = if recorded {
            AuditState::Recorded
        } else {
            self.signal_fault(match outcome {
                Terminal::NotDispatched(_) => WriteFault::ClosingUnrecorded,
                _ => WriteFault::OutcomeUnrecorded,
            });
            AuditState::IntentOnly
        };
        let outcome = match outcome {
            Terminal::Unknown(_) => Terminal::Unknown(audit),
            other => other,
        };
        scope.finalize(token, outcome).map_err(|_| Lost)?;
        Ok(audit)
    }

    fn close_write(
        &self,
        scope: &CallScope,
        ctx: &WriteContext,
        outcome: Terminal,
        suffix: &str,
    ) -> Result<AuditState, Lost> {
        let token = scope.claim(outcome.kind()).map_err(|_| Lost)?;
        self.append_claimed(scope, ctx, &token, outcome, suffix)
    }

    /// The waiter's helper: appends `#unknown` for a claim it holds (taken or
    /// taken over) and finalizes. `Lost` if the claim was revoked.
    pub fn record_unknown(
        &self,
        scope: &CallScope,
        ctx: &WriteContext,
        token: &ClaimToken,
    ) -> Result<UnknownDetail, Lost> {
        self.append_claimed(
            scope,
            ctx,
            token,
            Terminal::Unknown(AuditState::IntentOnly),
            "#unknown",
        )
        .map(|audit| UnknownDetail { audit })
    }

    /// The waiter's helper for a committed intent that sent nothing: appends
    /// `#not_dispatched`. A failed row quarantines; the reply stays `NotDispatched`.
    pub fn record_not_dispatched(
        &self,
        scope: &CallScope,
        ctx: &WriteContext,
        token: &ClaimToken,
        reason: NotDispatchedReason,
    ) -> Result<AuditState, Lost> {
        self.append_claimed(
            scope,
            ctx,
            token,
            Terminal::NotDispatched(reason),
            "#not_dispatched",
        )
    }

    /// What the worker returns when another resolver owns the terminal: the
    /// final outcome if known, else the conservative truth. The value is discarded
    /// by the owner of the claim.
    fn lost_reply(scope: &CallScope, fallback: NotDispatchedReason) -> McpError {
        let unknown = |audit| McpError::RemoteOutcomeUnknown(UnknownDetail { audit });
        match scope.terminal() {
            Some(Terminal::NotDispatched(r)) => McpError::NotDispatched(r),
            Some(Terminal::Unknown(a)) => unknown(a),
            Some(Terminal::Returned) => unknown(AuditState::IntentOnly),
            None if scope.may_have_sent() => unknown(AuditState::IntentOnly),
            None => McpError::NotDispatched(fallback),
        }
    }

    fn finish_not_dispatched(
        &self,
        scope: &CallScope,
        ctx: &WriteContext,
        reason: NotDispatchedReason,
    ) -> McpError {
        match self.close_write(
            scope,
            ctx,
            Terminal::NotDispatched(reason),
            "#not_dispatched",
        ) {
            Ok(_) => McpError::NotDispatched(reason),
            Err(Lost) => Self::lost_reply(scope, reason),
        }
    }

    fn finish_unknown(&self, scope: &CallScope, ctx: &WriteContext) -> McpError {
        match self.close_write(
            scope,
            ctx,
            Terminal::Unknown(AuditState::IntentOnly),
            "#unknown",
        ) {
            Ok(audit) => McpError::RemoteOutcomeUnknown(UnknownDetail { audit }),
            Err(Lost) => Self::lost_reply(scope, NotDispatchedReason::Cancelled),
        }
    }

    /// The one mutating call (D-23-9-37): P1 prepare, P2 to P4 intent row, P5 permit,
    /// P6 send, P7 recheck and the caller's `extract` (only for an answered
    /// response), P8 claim, staged append, finalize. P0 belongs to the caller.
    pub fn call_write<T>(
        &self,
        scope: &CallScope,
        ctx: WriteContext,
        extract: &dyn Fn(&McpCallResponse) -> Result<T, ExtractError>,
    ) -> Result<T, McpError> {
        use NotDispatchedReason as Nd;
        if self.class != OperationClass::Write || !scope.mutating() {
            return Err(McpError::NotDispatched(Nd::ScopeRefused));
        }
        if self
            .check_capability(&ctx.token, &ctx.server, &ctx.tool)
            .is_err()
        {
            return Err(McpError::NotDispatched(Nd::CapabilityUnavailable));
        }
        let _inflight = self.telemetry.inflight(Service::Capability);
        let payload = serde_json::to_vec(&ctx.args).map_err(McpError::Encode)?;

        // P1: no intent row, no claim, no mutating byte.
        let prepared = self
            .client
            .prepare_write(&ctx.server, &ctx.tool, ctx.args.clone())
            .map_err(|e| match e {
                McpError::NotDispatched(_)
                | McpError::InsufficientScope
                | McpError::CredentialReflected => e,
                _ => McpError::NotDispatched(Nd::ProbeFailed),
            })?;

        // P2..P4: the intent row exists before any byte can be sent.
        scope
            .begin_intent()
            .map_err(|_| McpError::NotDispatched(Nd::Cancelled))?;
        if !self.append_row(scope, &ctx, "#intent", &payload) {
            scope.intent_failed();
            return Err(McpError::NotDispatched(Nd::AuditUnavailable));
        }
        scope.intent_committed();

        // P5: the only producer of a permit.
        let permit = match scope.arm_write() {
            Ok(p) => p,
            Err(refused) => {
                let reason = match refused {
                    ArmRefused::Cancelled | ArmRefused::Claimed => Nd::Cancelled,
                    ArmRefused::WallPassed => Nd::WallPassed,
                    ArmRefused::NotMutating
                    | ArmRefused::IntentNotCommitted
                    | ArmRefused::AlreadyArmed => Nd::ScopeRefused,
                };
                return Err(self.finish_not_dispatched(scope, &ctx, reason));
            }
        };

        // P6: the one send.
        let start_ns = crate::capability::cap_tokens::monotonic_now_ns();
        match prepared.send(permit) {
            Ok(response) => {
                let duration_us =
                    (crate::capability::cap_tokens::monotonic_now_ns() - start_ns) / 1000;
                let outcome = if response.is_error {
                    Outcome::Err
                } else {
                    Outcome::Ok
                };
                self.telemetry
                    .record_iac_rt(Service::Capability, outcome, duration_us);
                // P7: recheck, then the caller's extraction; either failing means a
                // sent write whose content cannot be used.
                let value = match self.capability.recheck(&ctx.token) {
                    Ok(()) => extract(&response).ok(),
                    Err(_) => None,
                };
                let Some(value) = value else {
                    return Err(self.finish_unknown(scope, &ctx));
                };
                // P8: success is never reported before its row is durable.
                match self.close_write(scope, &ctx, Terminal::Returned, "") {
                    Ok(AuditState::Recorded) => Ok(value),
                    Ok(AuditState::IntentOnly) => {
                        Err(McpError::RemoteOutcomeUnknown(UnknownDetail {
                            audit: AuditState::IntentOnly,
                        }))
                    }
                    Err(Lost) => Err(Self::lost_reply(scope, Nd::Cancelled)),
                }
            }
            // Post-marker: a matching JSON-RPC error is an answer (P7 recheck first; a
            // failed recheck falls to the unknown arm below), the rest unknown.
            Err(e @ McpError::ServerError { .. })
                if scope.may_have_sent() && self.capability.recheck(&ctx.token).is_ok() =>
            {
                match self.close_write(scope, &ctx, Terminal::Returned, "#server_error") {
                    Ok(AuditState::Recorded) => Err(e),
                    Ok(AuditState::IntentOnly) => {
                        Err(McpError::RemoteOutcomeUnknown(UnknownDetail {
                            audit: AuditState::IntentOnly,
                        }))
                    }
                    Err(Lost) => Err(Self::lost_reply(scope, Nd::Cancelled)),
                }
            }
            Err(_) if scope.may_have_sent() => Err(self.finish_unknown(scope, &ctx)),
            Err(e) => {
                let reason = match e {
                    McpError::NotDispatched(r) => r,
                    McpError::InsufficientScope | McpError::CredentialReflected => {
                        Nd::TokenRejected
                    }
                    _ => Nd::ProbeFailed,
                };
                Err(self.finish_not_dispatched(scope, &ctx, reason))
            }
        }
    }
}

impl McpClientPort for McpClientAdapter {
    fn call(
        &self,
        token: &CapabilityToken,
        server: &str,
        tool: &str,
        args: serde_json::Value,
    ) -> Result<McpCallResponse, McpError> {
        if self.class != OperationClass::Read {
            // A write adapter has no unscoped, unarmed path to the wire.
            return Err(McpError::NotDispatched(NotDispatchedReason::ScopeRefused));
        }
        self.check_capability(token, server, tool)?;

        let _inflight = self.telemetry.inflight(Service::Capability);

        let start_ns = crate::capability::cap_tokens::monotonic_now_ns();

        let response = self
            .client
            .call(server, tool, args.clone())
            .map_err(|e| match e {
                McpError::InsufficientScope => McpError::InsufficientScope,
                McpError::CredentialReflected => McpError::CredentialReflected,
                e @ (McpError::NotDispatched(_) | McpError::RemoteOutcomeUnknown(_)) => e,
                other => McpError::Transport(other.to_string()),
            })?;

        let end_ns = crate::capability::cap_tokens::monotonic_now_ns();

        // TODO: duration_ns not passed to TL — insert_frame_event API doesn't accept a duration parameter.
        // The spec requires duration_ns: Some(end_ns - start_ns) in the TL row.
        // Tracked as finding #12 in the review.

        // Emit Transparency Log row
        let intent = format!("mcp:{server}/{tool}");
        let payload = serde_json::to_vec(&args).map_err(McpError::Encode)?;
        let mut token_bytes = [0u8; 32];
        token_bytes[..16].copy_from_slice(&token.token_id.0);
        let _log_token = self.transparency_log.insert_frame_event(
            FrameKind::McpInvocation,
            token.spirit_pid,
            Some(&token_bytes),
            &intent,
            &payload,
            maos_domain::invariants::i3::FrameOrigin::SpiritAuto,
        );

        // Telemetry round-trip
        let duration_us = (end_ns - start_ns) / 1000;
        if response.is_error {
            self.telemetry
                .record_iac_rt(Service::Capability, Outcome::Err, duration_us);
        } else {
            self.telemetry
                .record_iac_rt(Service::Capability, Outcome::Ok, duration_us);
        }

        // Story 19-2 (FR51 a/d) — re-checked after the call: a token revoked,
        // or a Spirit paused, mid-call fails closed; the journaled remote
        // effect is not undone, but nothing builds on its response.
        self.capability
            .recheck(token)
            .map_err(|_e| McpError::CapabilityDenied {
                server: server.into(),
                tool: tool.into(),
            })?;
        Ok(response)
    }
}

#[cfg(all(test, feature = "fixture_replay"))]
mod tests {
    use super::*;
    use crate::capability::cap_policy::PolicyTable;
    use crate::capability::cap_quota::CapQuotaTracker;
    use crate::capability::cap_tokens::Ed25519SigningKey;
    use crate::security::crypto::tests::MockCryptoProvider;
    use maos_domain::invariants::i1::{CapabilityToken, IntentClass, TokenId};
    use maos_domain::ports::mcp::{McpAttribution, McpRequest, McpResponse};
    use maos_mcp::fixture_replay::FixtureReplayMcpServer;

    fn test_adapter() -> (
        McpClientAdapter,
        Arc<CapabilityRegistryAdapter>,
        Arc<TransparencyLogAdapter>,
    ) {
        let crypto: Arc<dyn maos_domain::ports::crypto::CryptoProvider> =
            Arc::new(MockCryptoProvider);
        let signing_key = Ed25519SigningKey::new([0u8; 32]);
        let policy = Arc::new(PolicyTable::new());
        {
            let mut inner = crate::capability::cap_policy::PolicyTableInner::default();
            inner.manifest_scopes.insert(
                7,
                crate::capability::cap_policy::ManifestCapabilityScope {
                    scopes: vec![Scope::McpCall {
                        server: "test-server".into(),
                        tool: "echo".into(),
                    }],
                    declared_tier: maos_domain::invariants::i9::SandboxTier(0),
                    trust_tier: crate::capability::cap_policy::decision::TrustTier::Verified,
                },
            );
            policy.update(inner);
        }
        let (audit_tx, _audit_rx) = crate::capability::cap_audit::channel();
        let quota = CapQuotaTracker::new();
        let working_memory = Arc::new(crate::capability::WorkingMemoryStore::new());
        let telemetry_ct = Arc::new(crate::telemetry::TelemetryStreamAdapter::default());
        let capabilities = Arc::new(CapabilityRegistryAdapter::new(
            crypto,
            signing_key,
            0xDEAD_BEEF,
            policy,
            audit_tx,
            quota,
            working_memory,
            telemetry_ct,
        ));
        let transparency_log = Arc::new(TransparencyLogAdapter::open_in_memory(0xDEAD_BEEF));
        let telemetry = Arc::new(IacRtMetrics::new());

        let fake_response = McpResponse::new(
            serde_json::json!({"result": "ok"}),
            false,
            McpAttribution::new(
                "test-server".into(),
                maos_domain::ports::mcp::McpTransportId::Stdio,
                "echo".into(),
            ),
        );

        let mcp_transport = Arc::new(FixtureReplayMcpServer::new(
            vec![Ok(fake_response)],
            maos_domain::ports::mcp::McpTransportId::Stdio,
        )) as Arc<dyn maos_mcp::McpTransport>;

        use std::collections::BTreeMap;
        let mut transports: BTreeMap<
            maos_domain::ports::mcp::McpTransportId,
            Arc<dyn maos_mcp::McpTransport>,
        > = BTreeMap::new();
        transports.insert(
            maos_domain::ports::mcp::McpTransportId::Stdio,
            mcp_transport,
        );

        let mut servers: BTreeMap<String, maos_mcp::McpServerEntry> = BTreeMap::new();
        servers.insert(
            "test-server".into(),
            maos_mcp::McpServerEntry {
                name: "test-server".into(),
                transport: maos_domain::ports::mcp::McpTransportId::Stdio,
                fallback_transport: None,
            },
        );

        let client = Arc::new(
            maos_mcp::McpClientImpl::new(
                transports,
                maos_domain::ports::mcp::McpTransportId::Stdio,
                servers,
            )
            .unwrap(),
        );

        let adapter = McpClientAdapter::new(
            client,
            Arc::clone(&capabilities),
            Arc::clone(&transparency_log),
            telemetry,
        );

        (adapter, capabilities, transparency_log)
    }

    fn make_token(
        capabilities: &CapabilityRegistryAdapter,
        spirit_pid: u32,
        scope: Scope,
    ) -> CapabilityToken {
        crate::capability::cap_tokens::init_monotonic_base();
        capabilities
            .issue_with_mediation(spirit_pid, scope, 60, [0u8; 32], IntentClass::Standard)
            .unwrap()
    }

    #[test]
    fn capability_denied_returns_capability_denied() {
        let (adapter, _capabilities, tl) = test_adapter();
        // Construct a token with wrong scope directly (no manifest check needed)
        let bad_token = CapabilityToken::new(TokenId::ZERO, 99, u64::MAX, [0u8; 64]);
        let err = adapter
            .call(&bad_token, "test-server", "echo", serde_json::json!({}))
            .unwrap_err();
        assert!(matches!(err, McpError::CapabilityDenied { .. }));

        // Verify NO McpInvocation TL row was emitted
        let entries = tl
            .query_frames(crate::iac::FrameFilter {
                kind: Some(FrameKind::McpInvocation),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(entries.len(), 0);
    }

    #[test]
    fn mock_client_round_trip_logs_mcp_invocation() {
        let (adapter, capabilities, tl) = test_adapter();
        let token = make_token(
            &capabilities,
            7,
            Scope::McpCall {
                server: "test-server".into(),
                tool: "echo".into(),
            },
        );
        let resp = adapter
            .call(
                &token,
                "test-server",
                "echo",
                serde_json::json!({"msg": "hi"}),
            )
            .unwrap();
        assert!(!resp.is_error);

        let entries = tl
            .query_frames(crate::iac::FrameFilter {
                kind: Some(FrameKind::McpInvocation),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].spirit_pid, 7);
        assert!(entries[0].intent.starts_with("mcp:test-server"));
    }

    #[test]
    fn server_error_response_logs_outcome_server_error() {
        // We map server errors to McpError::Transport on the adapter side,
        // but to test the is_error path we need a client that returns
        // a response with is_error = true.
        let crypto: Arc<dyn maos_domain::ports::crypto::CryptoProvider> =
            Arc::new(MockCryptoProvider);
        let signing_key = Ed25519SigningKey::new([0u8; 32]);
        let policy = Arc::new(PolicyTable::new());
        {
            let mut inner = crate::capability::cap_policy::PolicyTableInner::default();
            inner.manifest_scopes.insert(
                7,
                crate::capability::cap_policy::ManifestCapabilityScope {
                    scopes: vec![Scope::McpCall {
                        server: "err-srv".into(),
                        tool: "faulty".into(),
                    }],
                    declared_tier: maos_domain::invariants::i9::SandboxTier(0),
                    trust_tier: crate::capability::cap_policy::decision::TrustTier::Verified,
                },
            );
            policy.update(inner);
        }
        let (audit_tx, _audit_rx) = crate::capability::cap_audit::channel();
        let quota = CapQuotaTracker::new();
        let wm = Arc::new(crate::capability::WorkingMemoryStore::new());
        let tel = Arc::new(crate::telemetry::TelemetryStreamAdapter::default());
        let capabilities = Arc::new(CapabilityRegistryAdapter::new(
            crypto,
            signing_key,
            0xDEAD_BEEF,
            policy,
            audit_tx,
            quota,
            wm,
            tel,
        ));
        let tl = Arc::new(TransparencyLogAdapter::open_in_memory(0xDEAD_BEEF));
        let telemetry = Arc::new(IacRtMetrics::new());

        let error_resp = McpResponse::new(
            serde_json::json!({"error": "something went wrong"}),
            true,
            McpAttribution::new(
                "err-srv".into(),
                maos_domain::ports::mcp::McpTransportId::Stdio,
                "faulty".into(),
            ),
        );
        let mcp_transport = Arc::new(FixtureReplayMcpServer::new(
            vec![Ok(error_resp)],
            maos_domain::ports::mcp::McpTransportId::Stdio,
        )) as Arc<dyn maos_mcp::McpTransport>;

        use std::collections::BTreeMap;
        let mut transports: BTreeMap<
            maos_domain::ports::mcp::McpTransportId,
            Arc<dyn maos_mcp::McpTransport>,
        > = BTreeMap::new();
        transports.insert(
            maos_domain::ports::mcp::McpTransportId::Stdio,
            mcp_transport,
        );
        let mut servers: BTreeMap<String, maos_mcp::McpServerEntry> = BTreeMap::new();
        servers.insert(
            "err-srv".into(),
            maos_mcp::McpServerEntry {
                name: "err-srv".into(),
                transport: maos_domain::ports::mcp::McpTransportId::Stdio,
                fallback_transport: None,
            },
        );
        let client = Arc::new(
            maos_mcp::McpClientImpl::new(
                transports,
                maos_domain::ports::mcp::McpTransportId::Stdio,
                servers,
            )
            .unwrap(),
        );
        let adapter = McpClientAdapter::new(client, capabilities.clone(), tl.clone(), telemetry);

        crate::capability::cap_tokens::init_monotonic_base();
        let token = capabilities
            .issue_with_mediation(
                7,
                Scope::McpCall {
                    server: "err-srv".into(),
                    tool: "faulty".into(),
                },
                60,
                [0u8; 32],
                IntentClass::Standard,
            )
            .unwrap();

        let resp = adapter
            .call(&token, "err-srv", "faulty", serde_json::json!({}))
            .unwrap();
        assert!(resp.is_error);

        // Verify TL row exists (outcome = "server_error" is logged by the
        // adapter, not the TL row itself, so just verify the row is there)
        let entries = tl
            .query_frames(crate::iac::FrameFilter {
                kind: Some(FrameKind::McpInvocation),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(entries.len(), 1);
    }

    #[test]
    fn monotonic_now_ns_used_for_timestamp() {
        let (adapter, capabilities, tl) = test_adapter();
        let token = make_token(
            &capabilities,
            7,
            Scope::McpCall {
                server: "test-server".into(),
                tool: "echo".into(),
            },
        );
        let _resp = adapter
            .call(&token, "test-server", "echo", serde_json::json!({}))
            .unwrap();
        let entries = tl
            .query_frames(crate::iac::FrameFilter {
                kind: Some(FrameKind::McpInvocation),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(entries.len(), 1);
        assert!(
            entries[0].timestamp_ns > 0,
            "TL timestamp should be non-zero"
        );
    }

    #[test]
    fn encode_error_variant_is_constructable() {
        let err =
            McpError::Encode(serde_json::from_str::<serde_json::Value>("not json").unwrap_err());
        assert!(err.to_string().to_lowercase().contains("encode"));
    }
}
