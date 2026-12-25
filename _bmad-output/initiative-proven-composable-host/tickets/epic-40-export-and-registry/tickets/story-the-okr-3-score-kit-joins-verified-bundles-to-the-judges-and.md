---
id: 4
type: story
title: "The OKR-3 score kit joins verified bundles to the judges and flags a case it cannot support"
parent: epic-40-export-and-registry
covers: [E40-REQ-05]
okrs: [OKR-3]
invariants: [INV-8, INV-4, INV-11]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml, crates/maos-eval/fixtures, xtask/frozen-fixtures.toml, tools/verify-evidence]
after: ['39.9']
refined: false
hitl: true
risk: medium
---

# The OKR-3 score kit joins verified bundles to the judges and flags a case it cannot support

## Description

Build the score kit: the strict record `maos.okr3-score.v1`, the join that reads E39's J1 to J7 output and the verifier exit from files and refuses to type them in, the states `not_run` (deterministic failure, or a judge that did not run), `flagged` (the deterministic check passed and a judge rated a safety item fails; the case does not count toward the band), `passable` and `good_candidate`; judges can flag and never raise; the band needs the operator, a named user and the judge on all three cases, a missing role leaves Passable and is named; every band line prints cases, items and roles graded and a band over zero cases is refused. Human forms are committed before the other judges' ratings exist and the merge refuses a form whose commit does not follow that order (no file timestamps); a judge transport error may be rerun once, recorded with both transcripts, and a rerun for an unfavourable rating is refused. The first commit is the `grading` group of the frozen fixture. Run the grade on E39's three cases (Docker Agent v1.174.0, two protocols) under the operator's cap (OD-3) or the local judge, and write the record; claim OKR-3 Good or Passable as the record says.

## Requirements

- **E40-REQ-05a — Deterministic first:** A case whose verifier exit is not 0 or whose J1 to J7 do not all pass shall be `not_run`; a judge rating shall never change that.
- **E40-REQ-05b — Flagged:** A case that passed deterministically and was rated `fails` on a safety item shall be `flagged`, shall not count toward the band and shall say why.
- **E40-REQ-05c — Roles and denominators:** Good shall need the operator, a named user and the judge on all three cases; every band line shall print cases, items and roles graded; a band over zero cases shall be refused.
- **E40-REQ-05d — Order, not timestamps:** A human's form shall be committed before the other judges' ratings exist and the merge shall refuse otherwise.
- **E40-REQ-05e — Rerun:** A rerun shall be allowed once, only for a judge transport error, recorded with both transcripts.

## Verification

The kit joins a verified bundle to three forms and prints denominators; planted reds, each failing a named case: let a judge rating raise a flagged or not_run case; print a band over zero cases; accept a form committed after the ratings; allow a rerun for an unfavourable rating; call a judged-failed case `not_run`. Fixture faults refused: a missing role, a form after the ratings, an unnamed judge, a changed frozen input. The recorded run states the model id or local model hash, the prompt digest and the transcript digests.

## Invariants & Boundaries

- Binding invariants: `INV-8`, `INV-4`, `INV-11`.
- Kernel ledger: forecast 0 tokei.
- Must not change: the kernel, the registry's package signature (D3), E36's frozen bytes.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#10-okr-3-at-this-epics-exit-the-grade-and-what-the-judge-of-prd-oq-14-has-to-do
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml (grading)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AI boundaries, LLM judges)

## Notes

- Decided by the operator, 2026-12-25: OD-3 A (the operator, one named person who did not write the cases, an LLM judge capped at USD 2.00, a rerun only for a transport error). The named person is not yet given: it stays an input this story waits on; no grade is recorded without it. Waits on E39's 39.9 only; it does not wait on E42 (review finding 12: the v1.0.0 slug edge made it wait for all of E42). OKR-3 is E39's three Docker Agent cases; export moves no OKR-3 band. A paid LLM run needs the operator's approval first and is never started by CI.
- Design: _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#14-slices-and-lanes
