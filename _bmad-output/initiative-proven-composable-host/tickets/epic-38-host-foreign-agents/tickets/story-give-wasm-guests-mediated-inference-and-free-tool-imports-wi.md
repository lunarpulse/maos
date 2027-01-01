---
id: 8
type: story
title: "Give WASM guests mediated inference and free-tool imports with one debit owner"
parent: epic-38-host-foreign-agents
covers: [R8]
okrs: [OKR-3, OKR-1]
invariants: [INV-3, INV-5]
context: [crates/maos-wasm-host/src/host_state.rs, crates/maos-wasm-host/src/recall_wire.rs, crates/maos-wasm-host/src/compile.rs, crates/maos-bin/src/budget_control.rs, crates/maos-bin/src/budget_gate.rs]
after: [1, 3, 4]
refined: true
hitl: false
risk: high
---

# Give WASM guests mediated inference and free-tool imports with one debit owner

## Description

Implement the `inference` and `tool-call` imports of `spirit-agent` in `maos-wasm-host`, following the in-band record pattern the runner already uses for recall (a tagged CBOR record per ADR-032 body to the Host, which does the work). Inference checks the manifest model declaration, the required `max-output-tokens`, policy, halt and approval, charges through the guarded router driver (the one debit owner for a Host-originated attempt; never a run's proxy) and logs before delivery. A tool call checks the manifest declaration, the operator's `foreign_tools` catalogue (only `cost = free`; an unclassified tool is refused `unpriced` at admission and at call), policy, halt and approval, and logs before delivery; no tool is billable in this epic. An unknown outcome after dispatch is `ambiguous` and never retried. AD-5 applies to the guest's start in both switch positions. Adds the row `foreign_wasm_imports`. The real agent plays no part: this story's witnesses are WASM guests, a local stub provider and a local stub tool.

## Requirements

- **R8.01 — in-band record:** WHEN a `spirit-agent` guest calls `inference.infer` or `tool-call.call`, the Wasm host shall send the Host a tagged ADR-032 CBOR record.
- **R8.02 — capability gate:** IF a guest imports `inference` without a `capabilities.inference` table, THEN the Wasm host shall fail instantiation.
- **R8.03 — inference checks:** WHEN an inference call arrives, the Host shall check model declaration, `max-output-tokens`, policy, halt and approval before dispatch.
- **R8.04 — inference dispatch:** WHEN a declared, capped inference call passes every check, the Host shall send it to the provider exactly once.
- **R8.05 — undeclared model:** IF the manifest does not declare the requested model, THEN the Host shall return `model-not-declared` without dispatch.
- **R8.06 — output cap:** IF an inference call omits `max-output-tokens`, THEN the Host shall return `invalid-request` without dispatch.
- **R8.07 — unpriced model:** IF the requested model is unpriced, THEN the Host shall return `unpriced` without dispatch.
- **R8.08 — tool checks:** WHEN a tool call arrives, the Host shall check manifest declaration, `foreign_tools` classification, policy, halt and approval before dispatch.
- **R8.09 — free tool dispatch:** WHEN a declared `cost = free` tool call passes every check, the Host shall send it to the tool exactly once.
- **R8.10 — undeclared tool:** IF the manifest does not declare the requested tool, THEN the Host shall return `tool-not-declared` without dispatch.
- **R8.11 — catalogue at admission:** IF a declared tool is absent from the operator's `foreign_tools` catalogue, THEN the Host shall refuse admission as `unpriced`.
- **R8.12 — catalogue at call:** IF a called tool is absent from the `foreign_tools` catalogue, THEN the Host shall return `unpriced` without dispatch.
- **R8.12a — unclassified tool:** IF a tool has no classification in the `foreign_tools` catalogue, THEN the Host shall refuse it `unpriced` at admission and call.
- **R8.13 — free only:** The Host shall dispatch only tools that the `foreign_tools` catalogue classifies as `cost = free`.
- **R8.14 — governance refusal:** IF policy, halt or approval refuses an import call, THEN the Host shall not dispatch the call.
- **R8.15 — decided row:** WHEN the Host permits an import call, the Host shall write its decided row before the request reaches the provider or tool.
- **R8.16 — log before delivery:** WHEN an import call produces an outcome, the Host shall log it before delivering it to the guest.
- **R8.17 — budget refusal:** IF the budget is zero or exhausted, THEN the Host shall return `budget-refused` without dispatch.
- **R8.18 — concurrent bound:** WHILE 32 concurrent inference calls contend for a budget affording 5, the Host shall keep settled plus reserved spend within budget.
- **R8.19 — concurrent arrivals:** WHILE 32 concurrent inference calls contend for a budget affording 5, the Host shall dispatch at most 5.
- **R8.20 — debit owner:** WHEN the Host originates an inference attempt, the Host shall charge it through the guarded router driver.
- **R8.21 — reservation:** WHEN the Host makes an inference attempt, the Host shall record exactly one reservation.
- **R8.22 — closure:** WHEN an inference attempt closes, the Host shall record exactly one settlement or release for its reservation.
- **R8.23 — no proxy debit:** The Host shall not charge any import call to a run's proxy meter.
- **R8.24 — ambiguous result:** IF a dispatched call's outcome is unknown, THEN the Host shall return `ambiguous`.
- **R8.25 — ambiguous row:** IF a dispatched call's outcome is unknown, THEN the Host shall write an `ambiguous` row.
- **R8.26 — no retry:** IF a dispatched call's outcome is unknown, THEN the Host shall not send the call again.
- **R8.27 — no retraction:** IF a dispatched call's outcome is unknown, THEN the Host shall not report the call as retracted.
- **R8.28 — strict budget start:** IF a `spirit-agent` guest with no budget entry starts under `refuse`, THEN the Host shall refuse it as `budget_absent`.
- **R8.29 — default budget start:** WHEN a `spirit-agent` guest with no budget entry starts under the default switch, the Host shall start it.
- **R8.30 — unbudgeted warning:** WHEN the default switch permits an unbudgeted guest start, the Host shall write an `unbudgeted` warning row.
- **R8.31 — guest compatibility:** WHEN a 2.4.0 guest runs, the Wasm host shall produce unchanged traces.
- **R8.32 — manifest compatibility:** WHEN a schema 9 manifest runs, the Wasm host shall produce unchanged traces.
- **R8.33 — imports row:** The story delivery shall add the row `foreign_wasm_imports`.

## Invariants & Boundaries

- Binding invariants: `INV-3` (handle not stated in the entry), `INV-5` (handle not stated in the entry)
- Must not change: traces of 2.4.0 guests and schema 9 manifests.
- Must not change: one debit owner for each Host-originated attempt, which is never a run's proxy.
- Must not change: no tool is billable in this epic.
- Must not change: the real agent plays no part; witnesses are WASM guests, a local stub provider and a local stub tool.
- Boundary, decided by the operator 2027-01-01 (replaces "no file outside `maos-wasm-host` and the router guard"): the Host side of both imports and the Host-file configuration live in `maos-bin` and are part of this story.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Mediated success: R8.01, R8.03, R8.04, R8.08, R8.09, R8.13, R8.15, R8.16 | Guest calls a declared, capped model and a declared free tool | Each stub receives exactly one request, after its decided row; outcome is logged before guest delivery | WASM guest with stubs; compare row order, record traces and stub counts |
| NEG capability: R8.02 | Guest imports `inference` with no `capabilities.inference` table | Instantiation fails | Instantiate guest; assert failure |
| NEG model declaration: R8.05 | Undeclared model | `model-not-declared`; zero stub requests | Assert guest result and provider count |
| Tool declaration: R8.10 | Undeclared tool | `tool-not-declared`; zero stub requests | Assert guest result and tool count |
| NEG tool catalogue: R8.11, R8.12 | Tool absent from `foreign_tools`, at admission and at call | `unpriced` at both points; zero stub requests | Exercise admission and call separately; assert tool count |
| NEG unclassified tool: R8.12a | A tool listed with no `cost`, at admission and at call | `unpriced` at both points; zero stub requests | Exercise admission and call separately |
| NEG output cap: R8.06 | Inference call without `max-output-tokens` | `invalid-request`; zero stub requests | Assert guest result and provider count |
| NEG price: R8.07 | Unpriced model | `unpriced`; zero stub requests | Assert guest result and provider count |
| Governance: R8.14 | Policy, halt or approval refuses an inference or tool call | No dispatch; zero stub requests | Trigger each refusal for each import; assert stub counts |
| NEG budget: R8.17 | Zero budget; exhausted budget | `budget-refused`; zero stub requests for the refused call | Assert guest result and stub count change |
| NEG overspend: R8.18, R8.19 | 32 concurrent calls; budget affords 5 | Settled plus reserved stays within budget; at most 5 stub arrivals; exceeding budget is red | Concurrency test; inspect ledger and provider count |
| Accounting: R8.20–R8.22 | Each inference attempt | Charged through guarded router driver; one reservation; one settlement or release | Inspect ledger rows per attempt |
| NEG single debit: R8.23 | Inference and tool import calls | Run's proxy meter reads zero; any import call appearing there is red | Read Worker meter counters for the run's proxy |
| NEG ambiguity: R8.24–R8.27 | Outcome unknown after dispatch | `ambiguous` result and row; one send; no retraction report | Stub induces unknown outcome; inspect result, rows and stub count |
| Unbudgeted start: R8.28–R8.30 | No budget entry, in both switch positions | `refuse`: `budget_absent`; default: guest starts with `unbudgeted` warning row | Start guest in each position; inspect result and rows |
| Compatibility: R8.31, R8.32 | 2.4.0 guest; schema 9 manifest | Traces unchanged | Compare with baseline traces |
| Delivery row: R8.33 | Completed story | Row `foreign_wasm_imports` is present | Inspect for the named row |

Verify: A guest calls a declared model and a declared free tool and each reaches a local stub once, after its decided row; an undeclared model, an undeclared tool, a tool absent from the catalogue (`unpriced`), a call with no output cap, an unpriced model, a zero budget and an exhausted budget are refused with no stub effect; concurrent inference calls cannot overspend; each inference attempt leaves exactly one reservation and one settlement or release, and a run's proxy meter shows none for an import call; a dispatched call with an unknown outcome is recorded `ambiguous` and is not retried; a 2.4.0 guest and a schema 9 manifest run unchanged; a guest started with no budget under `refuse` is refused and under the default switch starts with a warning row.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/epic-38-host-foreign-agents.md
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml (wit, debit)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents.md (D10, D11)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-5)

## Notes

- OD-1 does not change this story: the real agent is not a WASM guest. 38.8 may run beside 38.5 to 38.7 (files stay in maos-wasm-host and the router guard).
