---
id: 9
type: story
title: "The MCP real case with an approval hold closes the second protocol"
parent: epic-39-reachable-from-other-substrates
covers: [E39-REQ-10]
okrs: [OKR-3]
invariants: [INV-2, INV-4, INV-6, INV-11]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, crates/maos-eval/fixtures/real-case-v2, crates/maos-bin/src/approval_hold.rs, tools/verify-reach/verify_reach.py, RELEASE-HOLDS.md]
after: [7, 8]
refined: false
hitl: true
risk: medium
---

# The MCP real case with an approval hold closes the second protocol

## Description

Add Case 2 to the frozen corpus as a new version of `real-case-v2` (its first commit) and run it: an operation of the Docker Agent run is held for approval; the caller, the extension's own TypeScript client (OD-4 A), reads `input_required`, sends a `tasks/update` that is ignored with one row, the operator approves at the door, and the caller reads `working` then `completed` with the corpus's answer. Run the join J1 to J7 over the new bundle, add the MCP boundaries to RELEASE-HOLDS, and record the three cases and two protocols for E40's grade.

## Requirements

- **E39-REQ-10a — The fixture first:** The first commit of the story shall add Case 2 to `real-case-v2` as a new version.
- **E39-REQ-10b — Case 2:** An operation of the Docker Agent run held for approval shall read `input_required` for the extension's TypeScript client; its `tasks/update` shall be ignored with one row; after the operator's approval at the door the client shall read `working` then `completed` with the corpus's answer.
- **E39-REQ-10c — The join:** The E36 verifier shall accept the bundle and J1 to J7 shall pass, including a hold row before the `input_required` word and an approval decision before `working`.
- **E39-REQ-10d — Record:** The story shall record the three cases over two protocols for E40's grade and the MCP boundaries in RELEASE-HOLDS.

## Acceptance from the design

- The hold row precedes the `input_required` word and the approval decision precedes `working`, by Host rows.
- The ignored update leaves the hold pending until the operator decides.
- Node in the CI image is confirmed or the case stops and asks Main.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-4`, `INV-6`, `INV-11`.
- Must not change: the kernel (ledger 0), E36's and E43's frozen bytes, the operator door, the outcome of any terminal task.
- Every control row this story adds goes into `docs/controls/failure-modes.toml` in this story, closed, with its fault test and its planted red.

## Verification

The E36 verifier accepts the bundle and the join passes J1 to J7; the held operation has a hold row before the caller's `input_required` and an approval decision row before its `working`; the ignored update left the hold pending until the operator decided; the answer hash equals the corpus's. Planted reds: the hold row removed; the update reaching the approval; a `completed` word before the terminal row; a second dispatch after the approval. The five feature shapes compile; E39's rows are all in `docs/controls/failure-modes.toml`.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#13-the-okr-3-case-and-its-evidence
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (case)
- tool — https://www.npmjs.com/package/@modelcontextprotocol/ext-tasks (0.2.3, Apache-2.0, read 2026-12-25)

## Notes

- Decided by the operator, 2026-12-25: OD-4 A, OD-5 A. A foreign agent has no halt producer (E38 design D9); the real operator wait of a foreign run is the approval hold, so this case uses it. Needs E38's keyed-by-Spirit read of pending holds (asks/entry-38.11.md). Whether Node is in the CI image is unconfirmed.
- Design: _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#17-stories-and-lanes
