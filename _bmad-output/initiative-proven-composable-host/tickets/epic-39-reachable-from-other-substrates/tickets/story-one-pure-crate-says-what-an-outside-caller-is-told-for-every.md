---
id: 1
type: story
title: "One pure crate says what an outside caller is told, for every stored state, halt and reason"
parent: epic-39-reachable-from-other-substrates
covers: [E39-REQ-02]
okrs: [OKR-3]
invariants: [INV-5, INV-7, INV-11]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, crates/maos-bin/src/a2a_view.rs, crates/maos-domain/src/halt.rs, crates/maos-kernel-core/src/halt/mod.rs, crates/maos-a2a-http/src/types.rs, crates/maos-a2a-http/src/card.rs, docs/controls/failure-modes.toml]
after: [0, '43.3']
refined: false
hitl: false
risk: medium
---

# One pure crate says what an outside caller is told, for every stored state, halt and reason

## Description

Adds `crates/maos-reach`, the one place the A2A face, the MCP face and the case join read what a task's outside word is. It is a pure function over the stored view, the halt value, an optional hold and the terminal-row flag, plus the fixed phrases, the authority constants, the card field table and the card order function. It has no `maos-*` dependency and does no I/O, so the whole table is testable in milliseconds and cannot drift between faces.

## Requirements

- **E39-REQ-02a — Total function:** For every stored state, every halt value (`none`, `pending`, `terminated`, `resumed`, `overridden`, `unknown`), every hold value and both row-flag values, `outside_word` shall return one word, one MCP status, a reason, a retry value and a fixed phrase, and shall never return `WORKING` or `COMPLETED` for an input the table does not name.
- **E39-REQ-02b — Held running tasks:** A `running` task whose Spirit has a pending halt (or, once OD-4 is ruled A, a pending approval hold) shall read `INPUT_REQUIRED` with kind, resolver `operator`, `callerInput: not_accepted` and `heldSince`.
- **E39-REQ-02c — Halted tasks:** A stored `halted` task shall read `INPUT_REQUIRED` only while its halt is `pending`; `terminated` shall read `REJECTED` with reason `halt_accepted`; `resumed` and `overridden` shall read `FAILED` with `halt_released_task_ended`; any other value shall read `FAILED` with `halt_state_unknown`. The stored `halt_state` column shall never be an input.
- **E39-REQ-02d — Reasons:** The 21 reasons shall each have one row with its A2A word and `retry` value; `safe` shall appear only for `accept_audit_unavailable`, `assertion_not_replayable`, `dispatch_refused` and `peer_origin_unsupported`.
- **E39-REQ-02e — Parity:** A test in `maos-bin` shall fail the build when the table's reason set differs from `maos_task_store::FAILURE_REASONS` or its state set from `StoredState`.
- **E39-REQ-02f — Card rules:** The crate shall hold the card field table with `strip_defaults` (REQUIRED fields stay, optional fields explicitly set stay, unset optionals and empty non-required repeated fields go, unknown members are kept) and the order function (epoch, strict `MAJOR.MINOR.PATCH` floor, exact `card_version`) with the verdict codes of the contract.
- **E39-REQ-02g — Purity:** `cargo tree -p maos-reach` shall list no `maos-*` crate, and the crate shall contain no I/O.

## Acceptance from the design

- The table is `contract.yaml` `vocabulary`; the golden cases of 39.0 are generated from it and the crate reproduces them.
- `interrupted` is never an input (it is an in-memory recovery observation); the table has no row for it.
- Control row `reach_word_table` is added to `docs/controls/failure-modes.toml` in this story, closed, with its fault test.

## Invariants & Boundaries

- Binding invariants: `INV-5` (cannot decide, so refuse: unknown reads FAILED), `INV-7` (no drift between faces), `INV-11` (phrases are fixed text, never agent text).
- Must not change: the store, the kernel, any face. This story adds a crate, a parity test and one control row.
- Kernel ledger: 0.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E39-REQ-02a, E39-REQ-02c | Every `words` case of `reach-v1` | Word, status, reason, retry, kind, resolver and phrase equal the expected file | Golden runner |
| E39-REQ-02d | Each of the 21 reasons | Its row; `safe` only on the four | Golden runner |
| E39-REQ-02e | Add a 22nd reason or a seventh state to the store | The parity test fails by name | Planted red |
| E39-REQ-02c | Map `halted` to `INPUT_REQUIRED` whatever the registry says; map an unknown halt to `INPUT_REQUIRED` | The `words` cases fail | Planted red |
| E39-REQ-02a | Read `completed` with no row as `COMPLETED`; read an unknown state as `WORKING` | The `words` cases fail | Planted red |
| E39-REQ-02f | Drop `tags` in `strip_defaults`; keep an empty non-required repeated field; accept an equal epoch with different bytes; accept `1.2` as a floor | The card-rule cases fail | Planted red |
| E39-REQ-02g | `cargo tree -p maos-reach` | No `maos-*` crate | Command |

Verify: Run the crate's tests and the `maos-bin` parity test; run each planted red and read the failing case ids; run `cargo tree -p maos-reach` and the dependency-closure gate.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/epic-39-reachable-from-other-substrates.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#4-seam-v1-the-words
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (vocabulary, card)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-13)
- spec — https://a2a-protocol.org/latest/specification/ (sections 4.1.3, 8.4.1, 8.4.3; read 2026-12-25)

## Notes

- Open decisions: OD-2, OD-3, OD-5 shape the table; OD-6 shapes the order function; OD-4 shapes the hold input (it defaults to `none` until E38's hold read exists). The recommended answers are built.
- Code anchors: halts are read through `HaltRegistry::lookup_state` (`crates/maos-kernel-core/src/halt/mod.rs:440`) and `halt_metadata_for_spirit` (`:417`); the stored view is `wt/e43:crates/maos-task-store/src/model.rs:122-150`; the reasons are `:161-190`. `a2a_view.rs:62-72` is today's function, which 39.2 replaces.
- The crate is deliberately not inside `maos-a2a-http` (no `maos-*` dependency by design) nor inside the MCP crate, because both faces and the join read it.
