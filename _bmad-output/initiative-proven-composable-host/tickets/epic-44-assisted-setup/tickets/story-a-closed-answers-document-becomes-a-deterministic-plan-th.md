---
id: 1
type: story
title: "A closed answers document becomes a deterministic plan that refuses to weaken a floor, and every Host key is classified"
parent: epic-44-assisted-setup
covers: [E44-REQ-02]
okrs: [OKR-8]
invariants: [INV-5, INV-7]
context: [crates/maos-bin/src/verbs.rs, crates/maos-bin/src/host_config.rs, crates/maos-bin/src/budget_policy.rs, crates/maos-bin/src/budget_gate.rs, crates/maos-bin/src/effective_settings.rs, crates/maos-shell/src/lib.rs, xtask/src]
after: [0]
refined: false
hitl: false
risk: high
---

# A closed answers document becomes a deterministic plan that refuses to weaken a floor, and every Host key is classified

## Description

Adds the `setup` verb family (one row and one arm of the closed verb table) and builds `maos setup inspect` and `maos setup plan` in a new `maos-bin` module. `inspect` returns classified values only (no comment, unknown key or free text). `plan` is a pure function of a closed answers document, the inspected state and the tables, and returns an ordered plan with a digest. Floors are checked by calling the loader's own constants and functions. The classification table puts every `HOST_SETTINGS` key in one class and `xtask check-setup-classification` fails a key with no row.

## Requirements

- **E44-REQ-02a — Closed input:** The answers schema shall refuse an unknown key, a duplicate key, a secret-named field, a relative or symlinked path and an out-of-range value, with a closed code, writing nothing.
- **E44-REQ-02b — Purity:** `plan` shall read no clock, network, randomness or environment secret and shall return the same bytes twice.
- **E44-REQ-02c — Floors from the loader:** A request below F1 to F10 shall be refused `floor_violation` with the floor id, the rule read from the Host's own constant or function (retention from `KEEP_FLOOR_DAYS`).
- **E44-REQ-02d — Default plan:** The default answers shall plan the host file (home, loopback `door_bind`, `budget_policy_file`, `budget_refusal = refuse`, `publisher_pins_file`), a budget file with one explicit entry per cast Spirit and an empty pins file.
- **E44-REQ-02e — Never edit foreign files:** A Host file not written by setup shall yield zero writes and a proposed diff.
- **E44-REQ-02f — Classification:** Every key of `HOST_SETTINGS` shall have exactly one class; a key without one shall fail the gate.
- **E44-REQ-02g — Help shape:** The frozen `maos --help` test and the verb-table test shall pass.

## Acceptance from the design

- The planner holds no copy of the floor: a test changes the constant in a test build and the verdict follows.
- With the default budget at its OD-3 value the budget file holds one entry per cast Spirit; at zero the entries are zero and accepted.

## Invariants & Boundaries

- Binding invariants: `INV-5` (fail closed), `INV-7` (no drift).
- Must not change: any value in `HOST_SETTINGS`, the loader, the budget parser, the retention constant.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E44-REQ-02a | Each planted answer | Closed code, no write | `maos setup plan` tests |
| E44-REQ-02b | Two runs; a sandbox with no network and a changed clock | Identical bytes | Test |
| E44-REQ-02c | Retention one below the floor; `warn`; a non-loopback door | `floor_violation` with the id | Test |
| E44-REQ-02e | Compliant and non-compliant hand-made Host | Zero writes; diff for the second | Test |
| E44-REQ-02f | An unclassified key | Gate fails | `xtask check-setup-classification` |
| Planted reds | The floor copied into the planner; a clock read in `plan`; a comment reaching the state; a verb row without its arm | Each fails a named test | Planted red |

Verify: run the 44.0 plan cases (all match), apply each planted red (each fails by name), revert.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/epic-44-assisted-setup.md, section Requirements
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/arch-epic-epic-44-assisted-setup.md (sections 4, 6 S1)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/contract.yaml (answers, floors, classification)
