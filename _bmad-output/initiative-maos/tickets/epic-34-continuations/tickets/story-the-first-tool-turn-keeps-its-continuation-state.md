---
id: 1
type: story
title: "The first tool turn keeps its continuation state"
parent: epic-34-continuations
covers: ["R1"]
after: ["32.1", "32.3"]
refined: true
hitl: true
risk: high
---

# The first tool turn keeps its continuation state

## Description

A real MAOS-native consumer must pass a provider's assistant/tool history back through the inference port without exposing opaque continuation bytes. This is a high-risk confidentiality and isolation boundary. An operator must clear the named trigger and specification block in criterion 1 before implementation; the delegated decisions below do not invent a consumer or vendor protocol that does not exist.

## Acceptance criteria

1. **First: clean stop on missing trigger and wire specification (R1).** Given HEAD's native Butler calendar read and Anthropic inference, when this story is picked up, then stop as **`blocked on approved native tool-turn consumer and reviewed Anthropic tool wire`** before changing production code or spending money. Butler's `list_events` MCP read occurs before its one text-only inference call; it is not an assistant-requested tool turn. No approved existing consumer has been established that sends assistant/tool history through this port. The checked-in design identifies ordered thinking and redacted-thinking blocks but does not specify the complete version-specific Anthropic tool request, tool-result, matching identifiers and response ordering needed to implement the tracer. Do not fabricate those facts or claim the MCP test satisfies the trigger.
   **Clearance:** an operator identifies and approves an existing MAOS-native consumer demonstrably carrying an assistant/tool history through the port, its provider and actual tool operation, or explicitly changes the epic trigger/scope to authorize adding that behavior to Butler's `list_events` operation; separately, supply checked-in reviewed, version-specific wire evidence and fixtures for the selected model/API and exact continuation, tool call/result and ordering. Update this story's named tracer and prerequisites to match the ruling before building. If no compliant design can carry the artifacts outside the logged prompt while preserving the capability, accounting and isolation boundaries with zero kernel growth, stop as **`blocked on kernel/spec ruling: how may a native tool turn carry opaque artifacts outside the logged request prompt without growing kernel source?`** A kernel exception is not authorized here. If the necessary evidence would require live provider spend, stop as **`blocked on reviewed offline vendor wire evidence`**; live calls are not authorized.

2. **Real tracer, not a fixture-only consumer (R1).** Given the cleared, named native consumer and a deterministic fake transport using reviewed vendor fixtures, when the provider requests the approved tool operation and the consumer performs it and continues through the same inference port, then the second provider request contains the tool result and exact ordered required artifacts and the consumer receives the final answer. Assert both actual tool execution and both requests; a direct driver call, independent MCP call, Worker CLI session, second task, or manually fabricated continuation alone does not pass. Capture and commit byte goldens for existing admitted request bodies before any wire cutover; assert unaffected bodies remain byte-identical. Every declared selected-provider model id must have request-plan projection parity against the full resolver.

3. **Binding mismatch fails closed (R1).** Given a continuation bound to an exact canonical conversation prefix, system prompt, ordered tool definitions, provider, model, account credential generation, authenticated principal and task/session owner, when any one binding changes or is missing, then discard the artifact, record a sanitized drop in `Applied`, and fail the dependent turn before budget reservation and transport via the existing `check_intent` path. Do not silently begin a fresh turn or report success. Exercise each changed component independently and verify zero reservations and zero transport calls; repeat for direct, fallback and recording entry points as applicable. Refusal and diagnostics are fixed/sanitized and never echo model ids, credentials or other untrusted strings, including when a credential equals a model id.

4. **Isolation and secrecy (R1).** Given the same and different principals, tasks, sessions, providers, endpoints and credential generations, when a continuation is reused, then only the original fully bound context may use it. The isolation basis is a host-issued unforgeable in-memory credential-generation identity tied to the actual configured driver instance and authenticated ownership, not the 64-bit rate-bucket fingerprint or a purported stable vendor account identity. Driver replacement, credential rotation, restart or missing ownership destroys or invalidates handles; do not reuse across tasks even for the same principal. Prove the changed-credential and cross-principal cases, including deliberate rate-bucket fingerprint collision. Artifact bytes never enter `InferenceRequest.prompt` (which the kernel logs), debug/display/error values, journal frames, report/archive/cassette, or any persistent or replay file. Canary tests inspect the actual kernel inference frame, logs and persisted outputs as well as request/debug/error representations, while confirming the fake wire receives the original bytes in order. Handles and bytes remain memory-only, with no serializable secret-bearing debug representation.

5. **Replay records only metadata (R1).** Given a newly recorded tracer and strict replay, when replay consumes a continuation, then only its kind, cryptographic digest and byte length are persisted; no artifact bytes, credentials or usable live handle appear. A changed continuation digest or other bound plan element fails strict replay without cursor advance; a replay-only synthetic handle is refused before any live transport or budget reservation. New cassette fields are additive and scoped to this tracer, and existing v1/v2 evidence remains readable and byte unchanged; do not rewrite committed cassettes, Spirit archives or frozen packets. Update all consumers of any newly added enum/outcome variant, including serialization and exhaustive matches; never present historical unrecorded state as observed.

6. **Hermetic evidence and review (R1).** Given the proposed verification commands below, when they run offline after the block is cleared, then every named target exists and every filter executes at least one test. Show planted failures for altered artifact order, a changed binding, a secret canary in the kernel prompt, a synthetic live handle, and cross-principal/credential reuse. An independent reviewer traces the authenticated ownership and artifact from consumer through provider and inspects logs and persisted outputs for disclosure; the high-risk `done_checkpoint` requires human acceptance. Comments and diagnostics contain no ticket references or chronology.

## Boundaries

- No live provider requests, spend, network-dependent tests, streaming, Worker CLI continuation, new dependency or feature, or speculative vendor behavior. Other providers and continuation kinds belong to 34.2.
- Forecast kernel source delta: **0 lines** against the 29,349-line baseline; no kernel exception is delegated. No change to kernel baseline, capability enforcement, cost accounting, unrelated request wire bytes, or existing frozen evidence.
- No assertion that different credentials denote different vendor accounts or that rotated credentials are the same account. A credential-generation boundary is deliberately stricter than account identity. Do not log its key, secret, or reusable credential digest.

## Verification exits

All are proposed targets/filters, not run during refinement. Each must run at least one test:

```sh
cargo test --locked --offline -p maos-providers --test continuation_s8 tool_turn_round_trip
cargo test --locked --offline -p maos-providers --test continuation_s8 binding_mismatch_is_recorded
cargo test --locked --offline -p maos-bin --test continuation_replay_s8
cargo test --locked --offline -p maos-bin --test continuation_isolation_s8
```

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-34-continuations/epic-34-continuations.md`, R1, Constraints and Preflight.
- design — `_bmad-output/initiative-maos/archive-v6/planning-artifacts/research/reasoning-model-adapter-design-2026-11-13.md`, §5.6–5.7; the 64-bit fingerprint proposal and cassette rewrite are superseded by this story and 32.3.
- preflight — `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/preflight-post-ga-slices-2026-12-14.md`, cluster C; historical measurements are not current HEAD evidence.
- reviewed profile — `xtask/model-profiles.toml:6-10`, Anthropic API version and opaque-block continuation kind; not a complete tool protocol specification.
- code measured at refinement — `crates/maos-domain/src/ports/inference.rs:20-51` (single prompt); `crates/maos-kernel-core/src/inference/mod.rs:263-275,304-314,370-389` (capability, dispatch, prompt logged); `crates/maos-providers/src/provider.rs:48-74` (preflight and 64-bit rate key); `crates/maos-bin/src/budget_control.rs:548-568` (preflight before reservation); `spirits/butler/src/lib.rs:1632-1663` (one completion); `crates/maos-journey-test/tests/butler_mcp_execution_23_9.rs:78-112` (tool data composed into prompt).

## Notes

| Decision | Delegated ruling, 2026-12-17 | Rationale |
|---|---|---|
| D1 | Butler + Anthropic + calendar `list_events` is the smallest **candidate**, not an approved existing tool-turn consumer; criterion 1 blocks selection until the operator clears the trigger. | The operation and provider exist, but the tool is called before one prompt, not by the model within a provider conversation. |
| D2 | Drop and fail a dependent turn on every mismatch; no automatic fresh turn. | Continuing without required opaque state can invalidate the vendor turn. |
| D3 | Bind to an unforgeable in-memory credential generation and authenticated principal/task/session, invalidate on rotation and restart. | The existing 64-bit rate key is neither a secure account identity nor adequate isolation. |
| D4 | Opaque bytes are never put in the kernel-logged prompt. | The kernel journals that field unchanged. |
| D5 | Keep `hitl: true` and `done_checkpoint = true`. | Operator clearance and independent human acceptance remain necessary; no kernel exception or spend was delegated. |

- Waits on 32.1 for intent and `Applied`, and 32.3 for cassette plan and truthful replay. Provider-specific Epic 33 completion remains required when the cleared provider needs its dialect; do not assume its completion from this ticket.
- Reviewed at refinement using checked-in sources only; no cargo tests, live transport, or spend. The blocked first criterion is a prerequisite, not a claim that the requested end-to-end outcome already exists.
