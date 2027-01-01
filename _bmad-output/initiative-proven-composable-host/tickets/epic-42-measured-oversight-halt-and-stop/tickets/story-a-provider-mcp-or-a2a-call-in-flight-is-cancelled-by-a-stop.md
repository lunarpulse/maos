---
id: 5
type: story
title: "A provider, MCP or A2A call in flight is cancelled by a stop, a stdio server is killed with its group, and spend after a stop is counted"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-05]
okrs: [OKR-6]
invariants: [INV-5, INV-3, INV-9]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, crates/maos-bin/src/outbound_io.rs, crates/maos-bin/src/provider_catalog.rs, crates/maos-bin/src/mcp_live.rs, crates/maos-bin/src/a2a_outbound.rs, crates/maos-bin/src/butler_lanes.rs, crates/maos-mcp/src/transport/stdio.rs, crates/maos-domain/src/ports/mcp.rs, crates/maos-kernel-core/src/inference/mod.rs]
after: [4]
refined: true
hitl: false
risk: high
---

# A provider, MCP or A2A call in flight is cancelled by a stop, a stdio server is killed with its group, and spend after a stop is counted

## Description

Gives a stop something to cancel: an in-flight registry keyed by Spirit, a scoped wrapper of the policed port that registers a call scope for each Provider, MCP-over-HTTP and outbound A2A request, and a registry entry for each stdio MCP server with its process group. The spend of a completion that finishes after a stop is counted and printed in the verdict.

## Requirements

- **E42-REQ-05a — Register:** WHEN a Provider, MCP-over-HTTP or outbound A2A request starts, the Host shall register a `CallScope` for it under the calling Spirit.
- **E42-REQ-05b — Attribution:** The calling Spirit shall be set by a decorator of the Host's inference port and of the MCP and A2A senders, and the scoped wrapper of the policed port shall read it.
- **E42-REQ-05c — Cancel:** WHEN `cancel_inflight` runs, the Host shall cancel every registered scope of the target's pids, and each call shall end without waiting for the remote side.
- **E42-REQ-05d — Stdio servers:** The Host shall register every stdio MCP server with its process group, and a stop shall kill that group.
- **E42-REQ-05e — Refuse before a byte:** IF a request's scope cannot register, THEN the Host shall refuse it with `inflight_scope_refused` before its first byte.
- **E42-REQ-05f — No new deadline:** The story shall add no wall deadline to any of these calls.
- **E42-REQ-05g — Withheld, counted:** WHEN a provider response arrives after a stop request, the Host shall return nothing to the Spirit and shall count the cost frames written after the request as `spend_after_stop`, printed in the verdict beside the calls in flight.
- **E42-REQ-05h — Unchanged otherwise:** A call that finishes before any stop shall behave and be costed as before.
- **E42-REQ-05i — Control row:** The story shall add `inflight_cancel` (closed) with one test per condition and a planted red.
- **E42-REQ-05j — Kernel stop:** IF the 42.2 probe says the kernel's provider call needs a kernel edit, THEN the story shall stop and carry an AD-1 ledger entry with the non-kernel alternative it rejected.

## Acceptance from the design

- The transport is the existing scoped adapter (`Inner::TimedHttpScoped`, `crates/maos-bin/src/outbound_io.rs:169`) or one of the same shape; the cancel is `CallScope::cancel` (`crates/maos-domain/src/ports/mcp.rs:518`); the provider response cap stays what the kernel adapter allows today (10 MiB) through the scoped adapter's `max_response`.
- The stdio transport already gives its child its own group (`crates/maos-mcp/src/transport/stdio.rs:66`); the registry only learns the group id and the stop kills it.

## Invariants & Boundaries

- Binding invariants: `INV-5` (closed on undecidable), `INV-3` (same governance), `INV-9` (kernel size)
- Must not change: outbound policy decisions (`outbound_policy` row), the cost frame shape and the post-call recheck (`crates/maos-kernel-core/src/inference/mod.rs:485-491`).

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-05a, E42-REQ-05c | A provider, an MCP HTTP server and an A2A peer that accept and never answer; a stop | Each call ends within the cancel budget; the thread is released | Scenario test |
| E42-REQ-05d | A stdio server that ignores EOF | Killed with its group; no process of it remains | Scenario test |
| E42-REQ-05g | A provider that answers after the stop | Nothing returned; late cost counted and printed | Scenario test |
| E42-REQ-05e | A request whose scope cannot register | `inflight_scope_refused`; no byte sent | Negative test |
| E42-REQ-05h | Calls that finish normally | Behaviour and cost rows unchanged | Existing tests |
| E42-REQ-05i | Planted: registration dropped | The stuck-provider case outlasts the declared bound | Planted red |

Verify: Start a provider stub that never answers, stop the Spirit and see the call end with no response; make the stub answer late and read `spend_after_stop`; apply the planted red and see the call outlast the bound.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#6-seam-s1-what-a-stop-is-and-what-is-in-flight
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml (inflight_registry, controls.inflight_cancel)

## Notes

- Decision (operator, 2027-01-01): Requirements and Verification approved, on the condition that the story is first brought up to date with the main line; done on 6c84279b.
- Decided by the operator, 2026-12-25: OD-4 A. A withheld response is not an effect; the verdict prints calls in flight and `spend_after_stop`.
- Evidence: the kernel agent has no timeout (`crates/maos-kernel-core/src/io/mod.rs:88-90`); the provider objects take the port from `maos-bin` (`provider_catalog.rs:160-165`); the live MCP path is on `Inner::Kernel` (`mcp_live.rs:117`); the outbound A2A call runs on `Inner::TimedHttp` with the default 5 s overall timeout and no scope (`a2a_outbound.rs:330`, `crates/maos-secrets/src/timed_http.rs:56-62`); the stdio read timeout is 30 s with a 1 s exit grace (`stdio.rs:25-27`).
- Anchors re-read on 6c84279b: only the A2A line had moved.
- Unconfirmed: which MCP paths already run on the scoped adapter (only `butler_lanes.rs:703` and `:716` found).
