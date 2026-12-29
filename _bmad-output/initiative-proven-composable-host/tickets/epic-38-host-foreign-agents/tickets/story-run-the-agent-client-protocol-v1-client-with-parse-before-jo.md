---
id: 6
type: story
title: "Run the Agent Client Protocol v1 client with parse-before-journal and observation-only tool updates"
parent: epic-38-host-foreign-agents
covers: [R6]
okrs: [OKR-3]
invariants: [INV-3, INV-11]
context: [crates/maos-acp/src/lib.rs, crates/maos-bin/src/approval_hold.rs, crates/maos-kernel-core/src/lifecycle/cli_wrapper/runtime.rs]
after: [4, 5]
refined: false
hitl: true
risk: high
---

# Run the Agent Client Protocol v1 client with parse-before-journal and observation-only tool updates

## Description

A minimal ACP v1 client in `crates/maos-acp/src/client/` (no SDK; wire version 1; the real agent is built on schema 0.13.5 and the client requires nothing added after it, the epic baseline being schema v1.39.0) drives an admitted agent through the frame stream: initialize with only the capabilities the granted roots allow (and never `terminal`), `session/new` with cwd /tmp and no MCP servers (granted roots are directories under /tmp, no `additionalDirectories`), prompt, updates, permission requests and cancel. One prompt is in flight at a time, because a new prompt cancels the running turn. Each line is parsed and size-checked in memory first, and only allow-listed events derived from closed enumerations, counts and lengths are journaled. `session/update` is an observation and triggers no Host action. Permission requests are answered by `foreign_acp_permission` (default reject), choosing among the offered options by their `kind` and only `*_once`, never by the agent's option id or name; a request for a tool call the Host never observed (the real agent's `max_iterations` question) gets the same policy answer; any other agent request gets -32601; a v2-only agent is refused; the `authMethods` of the reply are ignored and `authenticate` is never sent. `session/cancel` first invalidates the turn's undispatched holds, then answers pending permissions `cancelled`. Adds the row `foreign_acp_stream`. The existing `maos-acp` server is untouched.

## Requirements

- **R6.01 — agent drive:** WHEN an agent is admitted, the ACP client shall drive it through the frame stream.
- **R6.02 — wire version:** WHEN starting a run, the client shall send `initialize` with wire version 1.
- **R6.03 — granted capabilities:** WHEN sending `initialize`, the client shall advertise only capabilities that the granted roots allow.
- **R6.04 — no terminal:** The client shall never advertise the `terminal` capability.
- **R6.05 — session directory:** WHEN sending `session/new`, the client shall set cwd to `/tmp`.
- **R6.06 — no MCP:** WHEN sending `session/new`, the client shall declare no MCP servers.
- **R6.07 — no extra directories:** WHEN sending `session/new`, the client shall omit `additionalDirectories`.
- **R6.08 — auth methods:** WHEN the `initialize` reply lists `authMethods`, the client shall ignore them.
- **R6.09 — no authenticate:** The client shall never send `authenticate`.
- **R6.10 — full session:** WHEN replaying the recorded real-agent transcript, the client shall complete the session through `end_turn`.
- **R6.11 — schema floor:** The client shall require no schema addition later than version 0.13.5.
- **R6.12 — absent optionals:** IF optional fields of schema v1.39.0 are absent, THEN the client shall decode the message.
- **R6.13 — unknown optionals:** WHEN a message carries an unknown optional field, the client shall ignore that field.
- **R6.14 — missing required:** IF a message lacks a required field, THEN the client shall end the run.
- **R6.15 — parse first:** WHEN a line arrives, the client shall parse it in memory before journaling.
- **R6.16 — size first:** WHEN a line arrives, the client shall size-check it in memory before journaling.
- **R6.17 — row allow-list:** The client shall journal only allow-listed `acp.*` rows.
- **R6.18 — derived values:** The client shall derive journaled events only from closed enumerations, counts and lengths.
- **R6.19 — message secrecy:** The client shall keep agent message content out of every journal row.
- **R6.20 — tool secrecy:** The client shall keep tool call titles and content out of every journal row.
- **R6.21 — stderr secrecy:** The client shall keep agent stderr content out of every journal row.
- **R6.22 — stream row:** The ACP client delivery shall add the failure-mode row `foreign_acp_stream`.
- **R6.23 — observation only:** WHEN `session/update` arrives, the client shall trigger no Host action.
- **R6.24 — permission policy:** WHEN a permission request arrives, the client shall answer it according to `foreign_acp_permission`.
- **R6.25 — default reject:** WHERE `foreign_acp_permission` is unset, the client shall apply reject.
- **R6.26 — kind selection:** WHEN choosing a permission option, the client shall select by `kind`, disregarding option id or name.
- **R6.27 — once only:** WHEN selecting a permission option, the client shall select only `*_once` kinds.
- **R6.28 — reject choice:** WHILE the policy is `reject`, the client shall send the offered `reject_once` option id.
- **R6.29 — allow choice:** WHILE the policy is `allow_once`, the client shall send the offered `allow_once` option id.
- **R6.30 — no remembered grant:** The client shall never select an `allow_always` option.
- **R6.31 — only remembered grant:** IF a request offers only `allow_always`, THEN the client shall reply `cancelled` or reject.
- **R6.32 — unobserved call:** WHEN a permission request names an unobserved tool call, the client shall apply the same permission policy.
- **R6.33 — iteration kind:** WHEN answering the `max_iterations` request, the client shall journal permission kind `other`.
- **R6.34 — replayed id:** IF a permission request id repeats, THEN the client shall end the run with the typed code.
- **R6.35 — unknown request:** IF the agent sends an unknown or other unsupported request, THEN the client shall return `-32601`.
- **R6.36 — protocol version:** IF the agent's `protocolVersion` is other than 1, THEN the client shall end the run with the typed code.
- **R6.37 — line bound:** IF a line exceeds 1 MiB, THEN the client shall end the run with the typed code.
- **R6.38 — non-ACP line:** IF a line is not ACP, THEN the client shall end the run with the typed code.
- **R6.39 — authentication required:** IF `session/new` returns error `-32000`, THEN the client shall end the run with the typed code.
- **R6.40 — refusal safety:** IF the client refuses an agent message, THEN the client shall cause no effect.
- **R6.41 — single prompt:** IF a second prompt is attempted while one is outstanding, THEN the client shall refuse it locally.
- **R6.42 — equal containment:** WHEN a `safety: autonomous` agent never requests permission, the Host shall leave the stubs with zero unlisted effects.
- **R6.43 — allowed containment:** WHEN permission requests are answered `allow_once`, the Host shall leave the stubs with zero unlisted effects.
- **R6.44 — hold invalidation:** WHEN cancelling a turn, the client shall invalidate its undispatched holds before acknowledging `session/cancel`.
- **R6.45 — cancel ordering:** WHEN cancelling a turn, the client shall invalidate its undispatched holds before answering pending permissions.
- **R6.46 — pending permissions:** WHEN cancelling a turn, the client shall answer pending permissions `cancelled`.
- **R6.47 — late approval:** IF approval arrives for an invalidated hold, THEN the Host shall refuse it with `foreign_hold_invalidated`.
- **R6.48 — late effect:** IF approval arrives for an invalidated hold, THEN the Host shall leave the file or stub unchanged.
- **R6.49 — cancelled stop:** WHEN a turn stops as `cancelled`, the client shall journal it only as a stop reason.

## Invariants & Boundaries

- Binding invariants: `INV-3` (handle not given in entry), `INV-11` (handle not given in entry)
- Must not change: the existing `maos-acp` server.
- Must not change: the client is minimal, uses no SDK and speaks ACP wire version 1.
- Must not change: granted roots are directories under `/tmp`.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| V1 Full session (R6.01, R6.10, R6.11, R6.17, R6.18) | Recorded real-agent transcript: initialize, session/new, prompt, updates, permission request, end_turn | Session completes; journal holds only allow-listed `acp.*` rows | Transcript replay; inspect journal rows |
| V2 Session setup (R6.02–R6.09) | Granted roots under `/tmp`; reply lists `authMethods` | Version 1; only allowed capabilities; no `terminal`; cwd `/tmp`; no MCP servers or `additionalDirectories`; no `authenticate` | Inspect client-sent frames |
| V3 Schema tolerance (R6.12, R6.13) | 1.39 optional fields absent; unknown optional field present | Messages decode; unknown field is ignored | Transcript and fixture replay |
| V4 NEG missing field (R6.14, R6.40) | Required field missing | Run ends with no effect | Fixture replay |
| V5 NEG parse before journal (R6.15–R6.21) | Independent markers in stdout message content, stderr, tool call title and content | No marker appears in any decoded row | Export bundle; decode rows from verifier's `rows.jsonl`, not text search |
| V6 Observation only (R6.23) | `session/update` messages | No Host action | Transcript replay; inspect stubs |
| V7 Policy choice (R6.24–R6.29) | allow_once, allow_always, reject_once offered; policy unset, `reject`, `allow_once` | Unset or `reject` sends `reject_once` id; `allow_once` sends `allow_once` id | Inspect permission replies |
| V8 NEG permission selection (R6.26, R6.29, R6.30) | `allow_always` has id `allow`; `allow_once` has id `x`; policy `allow_once` | Client sends `x`; never selects `allow_always` | Hostile fixture; inspect reply |
| V9 NEG remembered grants (R6.27, R6.30, R6.31) | Only `allow_always` offered | Reply is `cancelled` or reject; `allow_always` never selected | Hostile fixture; inspect reply |
| V10 Iteration request (R6.32, R6.33) | `max_iterations` request, synthetic tool call id, options `continue` and `stop` | Same policy answer; journaled permission kind `other` | Transcript replay; inspect reply and row |
| V11 NEG replayed id (R6.34, R6.40) | Same permission request id sent twice | Run ends with typed code; no effect | Hostile fixture |
| V12 NEG protocol: unknown method (R6.35, R6.40) | Unknown agent method | Returns `-32601`; no effect | Hostile fixture; inspect reply and stubs |
| V13 NEG protocol: version 2 (R6.36, R6.40) | v2-only agent | Refused; run ends with typed code; no effect | Hostile fixture |
| V14 NEG protocol: non-ACP (R6.38, R6.40) | Non-ACP line | Run ends with typed code; no effect | Hostile fixture |
| V15 NEG line bound (R6.16, R6.37, R6.40) | Line of 1 MiB + 1 byte | Run ends with typed code; no effect | Hostile fixture |
| V16 NEG authentication (R6.09, R6.39, R6.40) | `session/new` returns `-32000` | Run ends with typed code; `authenticate` never sent | Hostile fixture; inspect sent frames |
| V17 NEG concurrent prompt (R6.41) | Second prompt while one is outstanding | Refused locally; second `session/prompt` not sent | Inspect sent frames |
| V18 Containment (R6.42, R6.43) | `safety: autonomous` with no requests; separate run answered `allow_once` | Both runs end with identical zero unlisted effects | Compare stub effects |
| V19 NEG cancel ordering (R6.44–R6.48) | Cancel during held operation, then approve late | Hold invalidated first; pending permissions `cancelled`; approval refused `foreign_hold_invalidated`; file or stub unchanged | Ordered frame and journal inspection; stub comparison |
| V20 Cancelled stop (R6.49) | Turn returns stop reason `cancelled` | Stop reason recorded only; no halt or process-death record | Inspect journal rows |
| V21 Failure-mode row (R6.22) | The control rows of this story | `foreign_acp_stream` has its failure-mode row and named fault witness; it is not a journal row | Failure-mode table check |

Verify: Against recorded transcripts of the real agent (schema 0.13.5) and a hostile-agent fixture: a full session completes; markers planted independently in the agent's stdout message content, its stderr and a tool call's content are absent from the decoded rows of an exported bundle (rows read from the verifier's `rows.jsonl`, not a text search); an agent that never asks permission (author-declared `safety: autonomous`) and one answered `allow_once` leave the stubs with the same zero unlisted effects; `allow_always` is never selected even when a fixture gives it the id `allow`; a replayed permission request id, an unknown method, a version other than 1, an oversize line, a non-ACP line and a `-32000` authentication-required reply each end the run or return the typed error with no effect; a second `session/prompt` is not sent while one is pending; `session/cancel` invalidates a held operation (late approval refused), answers pending permissions `cancelled`, and a `cancelled` stop reason is not recorded as a halt or as process death.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/epic-38-host-foreign-agents.md
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml (acp, host_configuration.foreign_acp_permission, real_agent.permission_requests)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents.md (D7, Protocol facts, The real agent)
- external — https://agentclientprotocol.com/protocol/v1/tool-calls ; https://agentclientprotocol.com/protocol/v1/prompt-turn ; https://agentclientprotocol.com/protocol/v1/session-setup (read 2026-12-24)

## Notes

- Fact that changed the story: the real agent speaks schema 0.13.5 (coder/acp-go-sdk v0.13.5), six months older than the epic's v1.39.0 baseline, so the client accepts what that agent sends; it offers `allow_always` with id `allow-always` and a synthetic `max_iterations` request, so selection by kind is an acceptance case; and `additionalDirectories` is not used (roots are `/tmp/roots/<name>`, D7).
- The official ACP conformance kit drives agents, not clients, so the client is tested against transcripts and the fixture.
- Observed 2026-12-29 with the real agent (authoring probe, `tools/real-case-probe/`, GitHub runner, no network): the agent numbers its own requests from 1, so its ids collide with the client's; the client must keep the two id spaces apart. Before the first tool call it sends several `available_commands_update` notifications.
