---
id: 4
type: story
title: "A provider or MCP call in flight is cancelled by a stop, and spend after a stop is counted"
parent: epic-42-measured-oversight-halt-and-stop
covers: [E42-REQ-05]
okrs: [OKR-6]
invariants: [INV-5, INV-3, INV-9]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml, crates/maos-bin/src/outbound_io.rs, crates/maos-bin/src/provider_catalog.rs, crates/maos-bin/src/mcp_live.rs, crates/maos-bin/src/butler_lanes.rs, crates/maos-domain/src/ports/mcp.rs, crates/maos-secrets/src/timed_http.rs, crates/maos-kernel-core/src/inference/mod.rs, crates/maos-kernel-core/src/io/mod.rs]
after: [3]
refined: false
hitl: false
risk: high
---

# A provider or MCP call in flight is cancelled by a stop, and spend after a stop is counted

## Description

Gives a stop something to cancel: an in-flight registry keyed by Spirit and a scoped wrapper of the policed port that registers a call scope for each Provider and Mcp request, so that `cancel_inflight` shuts the sockets of a call that would otherwise run until the provider answers. The spend of a completion that finishes after a stop is counted and published.

## Requirements

- **E42-REQ-05a — Register:** WHEN a Provider or Mcp request starts, the Host shall register a `CallScope` for it under the Spirit's pid.
- **E42-REQ-05b — Cancel:** WHEN `cancel_inflight` runs for a target, the Host shall call `cancel()` on every scope registered for its pids, and each call shall end without waiting for the remote side.
- **E42-REQ-05c — Refuse before a byte:** IF a request's scope cannot register, THEN the Host shall refuse it with `inflight_scope_refused` before its first byte.
- **E42-REQ-05d — No new deadline:** The story shall add no wall deadline to Provider or Mcp calls.
- **E42-REQ-05e — Withheld:** WHEN a provider response arrives after a stop request for its Spirit, the Host shall return nothing to the Spirit, as `InferencePortAdapter` does today.
- **E42-REQ-05f — Spend counted:** The Host shall count the cost frames written after the stop request for the target as `spend_after_stop` and publish the count.
- **E42-REQ-05g — Unchanged otherwise:** A call that finishes before any stop shall behave and be costed as before.
- **E42-REQ-05h — Control row:** The story shall add the control row `inflight_cancel` (closed) with a planted red.
- **E42-REQ-05i — Kernel stop:** IF the kernel's synchronous provider call cannot take a scope without an edit under `crates/maos-kernel-core/src`, THEN the story shall stop and carry an AD-1 ledger entry naming the non-kernel alternative it rejected.

## Acceptance from the design

- The transport shall be the existing scoped adapter (`Inner::TimedHttpScoped`, `crates/maos-bin/src/outbound_io.rs:169`) or a wrapper of the same shape; the cancel is `CallScope::cancel` (`crates/maos-domain/src/ports/mcp.rs:518`).
- The live MCP path (`crates/maos-bin/src/mcp_live.rs:117`) and the provider catalog (`crates/maos-bin/src/provider_catalog.rs:147`) move off `Inner::Kernel` only for registration, with the same declarations and policy.
- The story shall record which MCP paths already run on the scoped adapter (only `butler_lanes.rs:703` and `:716` were found).

## Invariants & Boundaries

- Binding invariants: `INV-5` (closed on undecidable), `INV-3` (same governance), `INV-9` (kernel size)
- Must not change: outbound policy decisions (`outbound_policy` row), the cost frame shape and `InferencePortAdapter`'s post-call recheck (`crates/maos-kernel-core/src/inference/mod.rs:485-491`).
- Must not change: the kernel crate; the provider response cap stays what the kernel adapter allows today (10 MiB), passed through the scoped adapter's `max_response`, and the MCP cap is unchanged.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E42-REQ-05a, E42-REQ-05b | A provider server that accepts and never answers; a stop | The call ends within the cancel budget; the Spirit's thread is released | Scenario test |
| E42-REQ-05b | The same for an MCP server on the live path | The call ends within the cancel budget | Scenario test |
| E42-REQ-05e, E42-REQ-05f | A provider that answers after the stop | Nothing returned; late cost counted | Scenario test |
| E42-REQ-05c | A request whose scope cannot register | `inflight_scope_refused`; no byte sent | Negative test |
| E42-REQ-05g | Calls that finish normally | Behaviour and cost rows unchanged | Existing tests |
| E42-REQ-05h | Planted: registration dropped | The stuck-provider case outlasts the declared bound | Planted red |

Verify: Start a provider stub that never answers, stop the Spirit and see the call end within the cancel budget with no response returned; make the stub answer late and read `spend_after_stop`; apply the planted red and see the stuck call outlast the bound.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/epic-42-measured-oversight-halt-and-stop.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop.md#6-seam-s1-what-a-stop-is-and-what-is-in-flight
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-42-measured-oversight-halt-and-stop/arch-epic-epic-42-measured-oversight-halt-and-stop/contract.yaml (inflight_registry, controls.inflight_cancel)

## Notes

- Waits on OD-4 (open): under A a withheld response is not an effect and spend is only counted; under B cancellation becomes mandatory for `effective`.
- Evidence for the gap: the kernel adapter's `ureq` agent has no timeout (`crates/maos-kernel-core/src/io/mod.rs:88-90`); `Timeouts` documents "the kernel `IoSubsystemAdapter` has none" (`crates/maos-secrets/src/timed_http.rs:41`); a late response is withheld but its cost stays logged (`inference/mod.rs:485-491`).
- Unconfirmed: whether the scope can reach the kernel's synchronous provider call without a kernel edit; the plan checkpoint settles it before code.
