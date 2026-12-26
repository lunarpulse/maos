---
id: 8
type: story
title: "The release journey refuses an unsigned skill and server, refuses a call outside the manifest for a tool and a guest, prints the inventory, and no E41 commit touches the kernel"
parent: epic-41-signed-capability-scoped-skills-and-tools
covers: [E41-REQ-09]
okrs: [OKR-4]
invariants: [INV-2, INV-4, INV-6, INV-9]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml, crates/maos-journey-test, docs/release/RELEASE-HOLDS.md, xtask/kernel-core-baseline.toml, xtask/kloc.toml]
after: [4, 6]
refined: false
hitl: false
risk: medium
---

# The release journey refuses an unsigned skill and server, refuses a call outside the manifest for a tool and a guest, prints the inventory, and no E41 commit touches the kernel

## Description

The exit of the epic. One journey on one hermetic Host shows the refusals and the reading; the claim rows are written; the kernel ledger is closed by a path check on the epic's own commits. It waits for neither 41.5 nor 41.7.

## Requirements

- **E41-REQ-09a — Journey:** The journey shall show an unsigned skill and an unsigned server refused; the same two admitted once signed by a pinned key; a Researcher call outside its skill's capabilities refused (mediated tool); a WASM guest import outside its set refused; a version rolled back and a revoked skill refused; a drifting server suspended.
- **E41-REQ-09b — Reading attached:** The journey shall print and attach `maosctl skills audit --json` (denominator per class, two signer figures, key ids, not-mediated list, narrowing counts).
- **E41-REQ-09c — Codes and rows:** Each refusal shall be a catalogued code and a log row.
- **E41-REQ-09d — Claim rows:** The claim rows of contract `claims_and_boundaries` shall be written into `RELEASE-HOLDS.md`, including what is not claimed (Workers, hostile servers, safety of text, revocation freshness, narrowing of other kinds, provenance of operator-signed keys).
- **E41-REQ-09e — Kernel exit:** A path check over the epic's commits shall find no change under `crates/maos-kernel-core/` or to `xtask/kernel-core-baseline.toml`, and `xtask check-kernel-baseline` and `kloc-check` shall pass on the final tree. A byte-equality test against the first-commit baseline is not used: E38 is a kernel epic and its re-pin would turn it red.
- **E41-REQ-09f — Earlier journeys:** E36's and E37's journeys and fixtures shall stay green; the air-gap shape shall compile and run the offline manifest commands.

## Acceptance from the design

- If 41.7 has a result its sentence goes into the claim rows; if not, Excellent stays unclaimed and unworded (OD-4 A, decided 2026-12-25). The band text is the operator's to ratify at inception (PRD OQ-4); this story prints the reading and does not grade it.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-4`, `INV-6`, `INV-9`
- Must not change: `maos-kernel-core`, E36 and E37 fixtures.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E41-REQ-09a to E41-REQ-09c | The journey | Every refusal with a catalogued code and a log row | Journey test, default shape |
| E41-REQ-09b | The attached reading | Per-class denominators, two figures, key ids, not-mediated list | Inspection of the artifact |
| E41-REQ-09e | A path check over the epic's commits | No kernel path touched; baseline gates pass | `xtask` check |
| E41-REQ-09f | E36, E37 journeys; the air-gap shape | Green; compiles and runs offline commands | Existing gates |
| Planted reds | The unsigned skill signed by an unpinned key and admitted; the guest refusal removed; a kernel file touched by a blank line | Each fails by name; the path check names the file | Planted red |

Verify: Run the journey and the path check (pass), apply each planted edit (each fails by name), revert, and run `cargo xtask check-kernel-baseline` and `cargo xtask kloc-check` (pass; the measured figure on 2026-12-25 was 23,026 tokei lines, ceiling 24,000).

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools.md#10-the-kernel-ledger-ad-1
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-1, AD-14)

## Notes

- Decided by the operator, 2026-12-25, and shaping this story: OD-4 A (Excellent unclaimed), OD-8 B (no kernel deletion needed).
- The two fixes outside the epic are on `pch/skill-gate` (`/mnt/build/wt/skill-gate`); the journey runs on a tree that has them merged.
