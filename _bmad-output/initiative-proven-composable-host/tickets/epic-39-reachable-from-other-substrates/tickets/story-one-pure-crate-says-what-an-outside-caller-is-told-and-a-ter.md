---
id: 1
type: story
title: "One pure crate says what an outside caller is told, and a terminal word never changes"
parent: epic-39-reachable-from-other-substrates
covers: [E39-REQ-02]
okrs: [OKR-3]
invariants: [INV-5, INV-7, INV-11]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/asks/ask-e43.md, crates/maos-bin/src/a2a_view.rs, crates/maos-domain/src/halt.rs, crates/maos-kernel-core/src/halt/mod.rs, crates/maos-bin/src/halt_carry.rs, crates/maos-bin/src/approval_hold.rs, docs/controls/failure-modes.toml]
after: [0, '43.8']
refined: false
hitl: false
risk: high
---

# One pure crate says what an outside caller is told, and a terminal word never changes

## Description

Add `crates/maos-reach` (no `maos-*` dependency, no I/O), words only: `outside_word(view, settled, halt, spirit_block, row_logged)` over the table of the design (stored states, the held-running and queued-behind-a-held-Spirit rows, the halt values read durable-decision-first, the terminal-row condition, the reasons of E43's final set including `interrupted_after_reply`, REJECTED only for pre-dispatch reasons), the fixed phrases, the `retry` field, the MCP class mapping (`failed` with `-32603` for pre-dispatch refusals, `completed` with `isError` for the rest), and the `settle` flag. The first commit of this story is the fixture `reach-words-v1` (generated from the same rows, with `table.json` for the join) and its frozen row, committed before the crate. A test in `maos-bin` compares the reason rows with E43's final reason set and the state rows with `StoredState`. Add the control row `reach_word_table`. The card rules are not here (39.3 owns them).

## Requirements

- **E39-REQ-02a — Total function:** For every stored state, halt value, Spirit block, settled word and row-flag value `outside_word` shall return one word, one MCP class, a reason, a retry value and a fixed phrase, and never `WORKING` or `COMPLETED` for an input the table does not name.
- **E39-REQ-02b — Durable first:** The halt value shall come from the durable resolution before the registry, the registry shall answer only `pending`, and an unreadable history shall be an error, not a word.
- **E39-REQ-02c — Terminal words are sticky:** The first terminal word shall carry `settle`, a settled word shall be returned unchanged, and no terminal word shall be returned before its row is logged.
- **E39-REQ-02d — Reasons:** REJECTED shall appear only for pre-dispatch reasons (and for `spirit_unloaded` and `spirit_quarantined` only when `attempts_started` is 0); `halt_accepted` shall be FAILED; no phrase shall invite a retry.
- **E39-REQ-02e — Parity:** A test in `maos-bin` shall fail the build when the table's reason set differs from E43's final reason set or its state set from `StoredState`.
- **E39-REQ-02f — Purity:** `cargo tree -p maos-reach` shall list no `maos-*` crate.

## Verification

Every case of `reach-words-v1` reproduces exactly: word, MCP class, reason, retry, kind, resolver, blockedBy, phrase and settle flag, including the sticky cases (a halt drained by a Spirit stop and carried back after a restart; a resolved halt after a restart). The parity test fails when a reason or state is added to the store without a row. Planted reds, each failing a named case: map `halted` to INPUT_REQUIRED whatever the durable decision says; read the registry before the durable decision; map an undecided absent halt to INPUT_REQUIRED; recompute a settled word; serve a terminal word before its row is logged; give `accept` of a halt REJECTED instead of FAILED; give `deadline_exceeded` retry `safe`; leave a queued task behind a held Spirit as plain SUBMITTED. `cargo tree -p maos-reach` lists no `maos-*` crate. Kernel ledger: 0.

## Invariants & Boundaries

- Binding invariants: `INV-5`, `INV-7`, `INV-11`.
- Kernel ledger: forecast 0 tokei.
- Must not change: the kernel, E36's or E43's frozen bytes, the operator door.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#4-seam-v1-the-words
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (vocabulary)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-13)
- spec — https://github.com/a2aproject/A2A/blob/3303592588e388e62e0f69f701af531d2f4e3991/docs/specification.md (sections 4.1.3, 3.3.3; read 2026-12-25)

## Notes

- Open: OD-2. Runs after 43.8 because the table is built from E43's final reason set (`interrupted_after_reply`, E43 contract line 160) and needs the E43 asks of `asks/ask-e43.md`. The first commit of this story is the words fixture, so no E39 word is frozen against unbuilt behaviour.
- Slice context: _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#17-stories-and-lanes
