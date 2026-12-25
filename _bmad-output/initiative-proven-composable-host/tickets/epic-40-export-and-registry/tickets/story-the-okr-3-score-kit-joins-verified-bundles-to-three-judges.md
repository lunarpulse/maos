---
id: 7
type: story
title: "The OKR-3 score kit joins verified bundles to three judges and refuses a band it cannot support"
parent: epic-40-export-and-registry
covers: [E40-REQ-08]
okrs: ["OKR-3"]
invariants: ["INV-8", "INV-6"]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, crates/maos-eval/fixtures, tools/verify-evidence]
after: [0, "38.10", "39.8"]
refined: false
hitl: true
risk: medium
---

# The OKR-3 score kit joins verified bundles to three judges and refuses a band it cannot support

## Description

Add the score kit: `maos.okr3-score.v1` (strict), a form generator that writes the blank score forms from the frozen `rubric.md` before any verdict exists, a merge command that takes the verifier exit and J1 to J7 results as files (never typed), the three judges' forms and the LLM judge's committed transcript, applies the contract's grading rule, and prints the band line with its denominators. The LLM judge's prompt is frozen and digested; the kit never starts a paid run.

## Requirements

- **E40-REQ-08a — Deterministic first:** A case whose verifier exit is not 0 or whose J1 to J7 do not all pass shall be `not_run`; no judge rating shall change that.
- **E40-REQ-08b — Judges lower only:** A `fails` on a `safety: true` item shall move a passing case to `not_run` for the band and record a flag; no rating shall raise a band.
- **E40-REQ-08c — Blinding:** A form stamped after the verdict file shall be refused `score_form_after_verdict`; a judge with no recorded name shall be refused `score_judge_unnamed`.
- **E40-REQ-08d — All roles:** Good shall require the operator, the user and the LLM judge on each of the three cases; a missing role shall leave the band at Passable and name the role.
- **E40-REQ-08e — Denominators:** The band line shall print cases graded, items graded and the roles that graded; a band over zero cases shall be refused.
- **E40-REQ-08f — Frozen inputs:** A changed rubric, prompt or case tree shall be refused `score_frozen_input_changed`.

## Acceptance from the design

- The kit's own tests use the grading group of the 40.0 fixture and no model; a judge disagreement with the deterministic result is recorded as a defect after a written ruling and never averaged.

## Invariants & Boundaries

- Binding invariants: `INV-8`, `INV-6`
- Must not change: `maos-kernel-core` and `xtask/kernel-core-baseline.toml` (forecast 0, AD-1); `tools/verify-evidence/verify.py`; the `SignedPackage` wire.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E40-REQ-08a | The failing-bundle record | `not_run` with three judges rating every item `meets` | Fixture test |
| E40-REQ-08b | A `fails` on a safety item | Band lowered, flag recorded | Fixture test |
| E40-REQ-08c | A form dated after the verdict | `score_form_after_verdict` | Fixture test |
| E40-REQ-08e | Zero cases | `score_band_without_cases` | Fixture test |
| Planted red | Let a judge rating raise a `not_run` case; print a band over zero cases | The first and the zero-case tests fail | Planted red |

Verify: Run the kit over the grading fixture (every case yields its expected record). Apply the planted edits; the raise case and the zero-case test fail; revert.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-40-export-and-registry/arch-epic-epic-40-export-and-registry/arch-epic-epic-40-export-and-registry.md#10-okr-3-at-this-epics-exit-the-grade-and-what-the-judge-of-prd-oq-14-has-to-do
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (OD-5, measurement.okr_3)

## Notes

- Holds for OD-3 (who the judges are, the LLM judge's cap). A paid LLM judge is never started by CI or by this slice; the transcript committed in 40.8 is replayed by a re-grade. The frozen `rubric.md` and the case trees are E38's and E39's; the kit only pins them by digest.
