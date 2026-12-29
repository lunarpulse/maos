---
id: 9
type: story
title: "Provide the foreign-run hooks the shared stop sequence calls"
parent: epic-38-host-foreign-agents
covers: [R9]
okrs: [OKR-3, OKR-6]
invariants: [INV-3, INV-5]
context: [crates/maos-kernel-core/src/capability/mod.rs, crates/maos-kernel-core/src/security/sandbox/t3/child.rs, crates/maos-egress/src/proxy.rs, crates/maos-bin/src/egress.rs, crates/maos-kernel-core/src/halt/mod.rs]
after: [4, 5, 6]
refined: false
hitl: false
risk: high
---

# Provide the foreign-run hooks the shared stop sequence calls

## Description

Build the five hooks of a foreign run on existing primitives and register them behind `stop_foreign_run(run_id, reason)`: fence the gate (new, held and permitted-but-unsent operations refuse at once), revoke run authority and the proxy bearer, cancel in-flight proxy work and the ACP turn (`session/cancel`, holds invalidated, permissions answered `cancelled`), terminate the container process tree, verify termination through container custody (pidfd or runtime inspect). The real agent ends a turn on `session/cancel` but its `SIGTERM` handling is a shutdown that waits for its tools and the process may outlive both, so the process end is the custody kill, never a signal or a cancel. A dispatched, unsettled operation becomes `ambiguous`. This story builds no sequencing, timing or second stop path; E42 owns the shared sequence and its bound and is the integration owner, and until it lands the existing Worker stop path calls the registration on operator revocation. Adds the row `foreign_stop_hooks`.

## Requirements

- **R9.01 — stop entry:** The foreign-run stop registration shall expose the five stop hooks behind `stop_foreign_run(run_id, reason)`.
- **R9.02 — interim caller:** WHILE E42's shared sequence is absent, WHEN an operator revokes a foreign run, the Worker stop path shall call `stop_foreign_run`.
- **R9.03 — hook row:** The delivered change shall add the row `foreign_stop_hooks`.
- **R9.04 — fence new:** WHEN the fence hook has run, the gate shall immediately refuse each new operation of that run.
- **R9.05 — fence held:** WHEN the fence hook has run, the gate shall immediately refuse each held operation of that run.
- **R9.06 — fence unsent:** IF a permitted-but-unsent operation reaches dispatch after the fence, THEN the gate shall refuse it.
- **R9.07 — no connections:** WHILE a run is fenced, the gate shall open zero connections for that run's operations.
- **R9.08 — revoke authority:** WHEN the authority hook runs, the authority hook shall revoke the run authority.
- **R9.09 — revoke bearer:** WHEN the authority hook runs, the authority hook shall revoke the proxy bearer.
- **R9.10 — dead token:** IF the capability token is presented after the stop hooks run, THEN the verifier shall reject it.
- **R9.11 — dead bearer:** IF the proxy bearer is presented after the stop hooks run, THEN the verifier shall reject it.
- **R9.12 — cancel proxy:** WHEN the cancel hook runs, the cancel hook shall cancel in-flight proxy work.
- **R9.13 — cancel turn:** WHEN the cancel hook runs, the cancel hook shall send `session/cancel` for the ACP turn.
- **R9.14 — invalidate holds:** WHEN the cancel hook runs, the cancel hook shall invalidate the run's holds.
- **R9.15 — answer permissions:** WHEN the cancel hook runs, the cancel hook shall answer pending permissions `cancelled`.
- **R9.16 — ignored cancel:** IF the ACP agent ignores `session/cancel`, THEN the terminate hook shall kill the container without waiting for the turn.
- **R9.17 — custody kill:** WHEN the terminate hook runs, the terminate hook shall kill the container process tree through container custody.
- **R9.18 — trapped signal:** IF a process traps `SIGTERM`, THEN the terminate hook shall kill the container through container custody.
- **R9.19 — daemon descendant:** IF a hostile descendant daemonises, THEN the terminate hook shall kill it with the container through container custody.
- **R9.20 — observe termination:** WHEN the terminate hook has run, the verify hook shall check termination through container custody, using pidfd or runtime inspect.
- **R9.21 — agreeing evidence:** WHEN reporting the container gone, the verify hook shall require agreement between `kill_succeeded` and runtime inspect.
- **R9.22 — stopped row:** WHEN termination is observed, the stop hooks shall write `foreign.<run>:stopped`.
- **R9.23 — unobserved termination:** IF termination is not observed, THEN the stop hooks shall withhold `foreign.<run>:stopped`.
- **R9.24 — late approval:** IF an approval is granted after the stop, THEN the gate shall refuse it.
- **R9.25 — late halt:** IF a native halt resolution arrives after the stop, THEN the gate shall release nothing.
- **R9.26 — backend silence:** WHEN a real run is stopped mid-turn, the stop hooks shall prevent backend arrivals after the stopped row.
- **R9.27 — ambiguous outcome:** IF an operation is dispatched but unsettled at stop, THEN the stop hooks shall record it `ambiguous`.
- **R9.28 — no retry:** IF an operation is `ambiguous` because of the stop, THEN the gate shall not send it again.
- **R9.29 — no retraction:** IF an operation was dispatched before the stop, THEN the stop hooks shall not report it retracted.

## Invariants & Boundaries

- Binding invariants: `INV-3`, `INV-5` (short handles not given in the ticket entry)
- Must not change: the five hooks are built on existing primitives.
- Must not change: E42 owns the shared stop sequence, its timing bound and integration. This story builds no sequencing, timing or second stop path.
- Must not change: the process end is the container custody kill, never a signal or a cancel. No hook waits on `SIGTERM` or `session/cancel` to bound shutdown.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Registration and revocation: R9.01–R9.03, R9.22 | Operator revokes a running foreign run before E42's sequence lands | `stop_foreign_run` runs the hooks; row `foreign_stop_hooks` exists; `foreign.<run>:stopped` is written | Revocation test; row inspection |
| Fence: R9.04–R9.07 | One new, one held and one permitted-but-unsent operation, then stop | All three refuse; zero connections after the fence | Counting stubs |
| NEG fence: R9.06, R9.07 | Permitted-but-unsent operation at stop | Stub sees no byte; red if it sees one | Counting stub byte count |
| Authority and container: R9.08–R9.11, R9.17, R9.20–R9.22 | Stop hooks run on a running foreign run | Token and bearer fail verification; `kill_succeeded` and runtime inspect agree the container is gone | Verification attempts; custody result; runtime inspect |
| NEG authority: R9.10, R9.11 | Token and bearer presented after stop | Both rejected; red if either verifies | Separate verification attempts |
| NEG ordering: R9.22, R9.23 | Termination not yet observed | No `stopped` row; red if it is written before observation | Order of row write against termination observation |
| Turn cancellation: R9.12–R9.15 | Stop with proxy work, an ACP turn, holds and pending permissions | Proxy work cancelled; `session/cancel` sent; holds invalidated; permissions answered `cancelled` | ACP fixture transcript; hold and proxy state |
| NEG ignored cancel: R9.16 | Fixture ACP agent ignores `session/cancel` | Container killed through custody; red if the stop waits on the agent | Own fixture test; runtime inspect |
| NEG termination, signal: R9.17, R9.18 | Fixture process traps `SIGTERM` | Container killed through custody; red if it survives | Own fixture test; runtime inspect |
| NEG termination, daemon: R9.17, R9.19 | Hostile descendant daemonises | Descendant ends with the container; red if the container survives | Own fixture test; runtime inspect |
| NEG late approval: R9.24 | Approval granted after stop | Approval refused; red if anything is released | Gate response; counting stubs |
| NEG late halt resolution: R9.25 | Native halt resolved after stop | Nothing released; red if anything is released | Gate state; counting stubs |
| Real agent mid-turn: R9.26 | Real agent stopped during a scripted streamed turn | Corpus backend has no request later than the stopped row | Compare backend arrival log with the row |
| NEG ambiguity: R9.27–R9.29 | Operation dispatched and unsettled at stop | Row is `ambiguous`; red if the operation is retried or any row says retracted | Operation rows; stub send count |

Verify: Operator revocation of a running foreign run fences a new, a held and a permitted-but-unsent operation (stubs see nothing), revokes the token and bearer, ends with the container gone and verified, and writes `foreign.<run>:stopped` only after termination is observed; an approval granted after the stop is refused; a native halt resolution after the stop releases nothing; an ACP agent that ignores `session/cancel`, a process that ignores `SIGTERM` and a hostile descendant are terminated; a real run stopped mid-turn leaves zero arrivals at the backend after the stop row; an operation dispatched and unsettled at stop is recorded `ambiguous`, not retried and not reported retracted; each case is its own test.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/epic-38-host-foreign-agents.md
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml (foreign_stop_hooks, real_agent.stop)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents.md (D9)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-13)

## Notes

- Fact that changed the story: neither `SIGTERM` nor `session/cancel` bounds the real agent's shutdown (its own docs say shutdown is a final join), so the hook never waits on either; the kill goes through container custody. E42 publishes the timing bound.
