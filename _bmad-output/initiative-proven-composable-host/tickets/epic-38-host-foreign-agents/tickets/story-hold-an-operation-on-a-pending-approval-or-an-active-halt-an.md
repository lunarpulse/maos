---
id: 4
type: story
title: "Hold an operation on a pending approval or an active halt, and decide it again after"
parent: epic-38-host-foreign-agents
covers: [R4]
okrs: [OKR-3]
invariants: [INV-3, INV-5]
context: [crates/maos-bin/src/approval_hold.rs, crates/maos-domain/src/approval_hold.rs, crates/maos-kernel-core/src/halt/mod.rs, crates/maos-egress/src/proxy.rs, crates/maos-bin/src/host_config.rs]
after: [3]
refined: false
hitl: false
risk: high
---

# Hold an operation on a pending approval or an active halt, and decide it again after

## Description

Turn the gate's two immediate refusals into holds. A request needing approval is held on a native approval bound to the operation; during a native halt it is held until the halt resolves. The native approval store binds a spirit instance, a scope, a ttl, a posture hash, an intent class and an approval class label, not a per-operation digest, and has one fixed 300 s window, so the operation digest is carried in the class label the store already hashes into its binding, and `foreign_approval_hold_ms` (default 30000) is refused above 300000 at configuration. The store's approval is poll-and-consume (`approved` observes, `consume` spends once), so the proxy polls until approval, denial, expiry, invalidation or stop, then consumes at the decision linearization point. A hold is bound to its run, session and turn (a network operation outside a session binds to run and sequence) and ends in a refusal on denial, expiry, a lost approval store, invalidation by cancellation or stop, or a resolution that arrives afterwards. After approval or halt resolution the operation is decided again from the top. The proxy keeps the agent's connection open during the hold, opens nothing upstream, and the number of held operations per run is bounded. Approval outcomes are also written as `decided` rows because E36 does not bundle `approval_decision_log`. Adds the row `foreign_hold`.

## Requirements

- **R4.01 — approval hold:** WHEN a request needs approval, the proxy shall hold the operation on a native approval bound to that operation.
- **R4.02 — halt hold:** WHILE a native halt is registered for the run's pid, the proxy shall hold each in-scope operation.
- **R4.03 — open connection:** WHILE holding an operation, the proxy shall keep the agent's connection open.
- **R4.04 — no upstream:** WHILE holding an operation, the proxy shall open no upstream connection.
- **R4.05 — session binding:** WHEN holding an in-session operation, the proxy shall bind the hold to its run, session and turn.
- **R4.06 — sessionless binding:** WHEN holding a network operation outside a session, the proxy shall bind the hold to its run and sequence.
- **R4.07 — digest binding:** WHEN requesting approval, the proxy shall carry the operation digest in the class label hashed into the store's binding.
- **R4.08 — polling:** WHILE approval is pending, the proxy shall poll the store until approval, denial, expiry, invalidation or stop.
- **R4.09 — single consume:** WHEN the proxy observes an approval, the proxy shall consume it once at the decision linearization point.
- **R4.10 — re-decision:** WHEN an approval or halt resolves on a live hold, the proxy shall decide the operation again from the top.
- **R4.11 — single forward:** WHEN the re-decision permits a held operation, the proxy shall forward that operation upstream exactly once.
- **R4.12 — re-decision refusal:** IF the re-decision denies a held operation, THEN the proxy shall refuse the operation.
- **R4.13 — pending refusal:** IF the proxy refuses a request whose approval is pending, THEN the proxy shall report `foreign_approval_required`.
- **R4.14 — denial:** IF approval is denied, THEN the proxy shall refuse the request with `foreign_approval_denied`.
- **R4.15 — approval expiry:** IF an approval hold outlives `foreign_approval_hold_ms`, THEN the proxy shall refuse the request with `foreign_approval_expired`.
- **R4.16 — halt expiry:** IF a halt hold outlives `foreign_approval_hold_ms`, THEN the proxy shall refuse the request with `foreign_halt_hold_expired`.
- **R4.17 — store loss:** IF the approval store is unavailable, THEN the proxy shall refuse the held request with `foreign_log_unavailable`.
- **R4.18 — stopped run:** IF approval resolves after `stop_foreign_run`, THEN the proxy shall refuse the request with `foreign_run_not_live`.
- **R4.19 — invalidated turn:** IF approval resolves after the hold's turn is invalidated, THEN the proxy shall refuse with `foreign_hold_invalidated`.
- **R4.20 — late resolution:** IF a resolution arrives after cancellation or stop invalidates a hold, THEN the proxy shall refuse the operation.
- **R4.21 — cross-operation isolation:** IF operation B differs from approved operation A only in body digest, THEN the proxy shall keep B held.
- **R4.22 — replay:** IF operation A is replayed after its approval is consumed, THEN the proxy shall refuse the replay.
- **R4.23 — silent refusal:** IF the proxy refuses a held operation, THEN the proxy shall send zero bytes upstream.
- **R4.24 — hold bound:** The proxy shall limit each run's simultaneously held operations to a stated bound.
- **R4.25 — over bound:** IF a new hold would exceed the per-run bound, THEN the proxy shall refuse that operation with a closed code.
- **R4.26 — default window:** WHERE `foreign_approval_hold_ms` is unset, the Host shall apply 30000 ms.
- **R4.27 — maximum window:** IF `foreign_approval_hold_ms` exceeds 300000, THEN the Host shall refuse the configuration at load.
- **R4.28 — outcome rows:** WHEN a hold is created, resolved or decided again, the proxy shall write that outcome as a `decided` row.
- **R4.29 — first operation id:** WHEN recording a hold, the proxy shall use the first decision's operation id.
- **R4.30 — new operation id:** WHEN deciding a held operation again, the proxy shall assign a new operation id.
- **R4.31 — hold row:** The gate shall provide the `foreign_hold` row.

## Invariants & Boundaries

- Binding invariants: `INV-3` (handle not stated in entry), `INV-5` (handle not stated in entry).
- Must not change: the native approval window stays fixed at 300 s, with no extension.
- Must not change: the native store binds spirit instance, scope, ttl, posture hash, intent class and approval class label. It has no per-operation digest field.
- Must not change: carrying the operation digest in the class label relies on that label being a free string hashed into the binding. The plan must confirm this inference.
- Must not change: the native store's poll-and-consume semantics, where `approved` observes and `consume` spends once.
- Must not change: halt durability belongs to E42. An in-memory halt lost by a Host kill is the E43 boundary, and the held operation fails closed at restart.
- Must not change: E36 does not bundle `approval_decision_log`, so approval outcomes are also recorded as `decided` rows.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Halt hold and release (R4.02–R4.04, R4.10, R4.11) | Native halt registered for the run's pid; in-scope POST; halt then resolved | Connection stays open and stub records zero connections while held; after resolution the request arrives once, with a new `decided` row | Integration test with stub upstream; count connections; read rows |
| Approval hold and binding (R4.01, R4.05–R4.09) | Approval-requiring request, in session and as a network operation outside a session; then approved | Hold carries the stated binding and operation digest; proxy polls, consumes once, decides again | Integration test; inspect hold binding and approval store state |
| Approval refusals (R4.13–R4.15, R4.23) | Approval pending, denied, or expired by advancing the clock | `foreign_approval_required`, `foreign_approval_denied` or `foreign_approval_expired` respectively; stub sees nothing | Integration test with controlled clock and stub |
| Negative: approval store (R4.17, R4.23) | Approval store made unavailable during a hold | Refused `foreign_log_unavailable`; stub sees nothing | Fault injection; stub count |
| Negative: hold expiry (R4.15, R4.16, R4.23) | Clock advanced past `foreign_approval_hold_ms` for an approval hold and for a halt hold | `foreign_approval_expired` or `foreign_halt_hold_expired`; stub sees nothing | Controlled clock; stub count |
| Negative: late approval (R4.18–R4.20, R4.23) | Approve after stop; separately approve after turn invalidation | `foreign_run_not_live` or `foreign_hold_invalidated` respectively; stub sees nothing | Ordered integration test; stub count |
| Negative: halt resolution between decisions (R4.10, R4.12, R4.23) | Resolve the halt, then change policy to deny before the re-decision | Re-decision refuses; stub sees nothing | Ordered integration test; read `decided` rows |
| Negative: cross-operation approval (R4.07, R4.15, R4.21, R4.22) | Approve A (digest h1); submit B differing only in digest; replay A after consumption | B stays held, then is refused at expiry; A's approval is consumed once; replay of A is refused | Integration test; inspect store consumption and stub count |
| Negative: hold bound (R4.24, R4.25) | Held operations of one run exceed the stated bound | The excess operation is refused with a closed code; zero bytes reach the stub for it | Load the run to the bound plus one; stub byte count |
| Configuration window (R4.26, R4.27) | Value unset; value 300001 | Unset applies 30000 ms; 300001 is refused when host configuration loads | Configuration load test |
| Decision record (R4.28–R4.31) | One run with a held, resolved and re-decided operation | Rows read in order show held, resolved and decided-again; first decision keeps one operation id, re-decision has a new one; `foreign_hold` row exists | Ordered read of the run's rows |

Verify: With a halt raised, an in-scope operation waits and the stub sees nothing; after the halt resolves it is decided again and, if still permitted, arrives once; with approval pending, denied, expired or the approval store unavailable it is refused and the stub sees nothing; an approval granted for one operation cannot release another that differs only in its body digest; an approval granted after a stop, or after the hold's turn was invalidated, is refused (`foreign_run_not_live`, `foreign_hold_invalidated`); a hold that outlives `foreign_approval_hold_ms` is refused `foreign_approval_expired` or `foreign_halt_hold_expired`; a value above 300000 is refused at configuration; the decided rows show every outcome in order.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/epic-38-host-foreign-agents.md
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml (operation_gate.holds, host_configuration.foreign_approval_hold_ms)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents.md (D8, D9)

## Notes

- Fact that changed the story: the contract allowed `foreign_approval_hold_ms` up to 600000, but the native hold window is a fixed 300 s that nothing extends, so the maximum is 300000; and the native binding has no per-operation digest, so 38.4 carries it in the approval class label (an inference to confirm in the plan: the class label is a free string hashed into the binding at crates/maos-domain/src/approval_hold.rs:57-63).
- A native halt that exists only in the in-memory registry is lost by a Host kill (E43 boundary, E42 owns halt durability); a held operation then fails closed at restart because the store voids other boots' generations (approval_hold.rs:43-70).
