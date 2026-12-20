---
type: epic
title: "Supervised pilot qualification on a hosted model"
parent: initiative-dsa
covers: [R5]
sources:
  - _bmad-output/initiative-dsa/initiative-dsa.md
  - _bmad-output/initiative-dsa/tickets/epic-evidence-quality/epic-evidence-quality.md
  - _bmad-output/initiative-dsa/tickets/epic-evidence-quality/tickets/story-set-invoice-pilot-acceptance-criteria-before-live-evaluation.md
  - _bmad-output/initiative-dsa/tickets/epic-evidence-quality/tickets/story-decide-go-or-no-go-for-a-supported-supervised-pilot-plan.md
  - _bmad-output/initiative-dsa/migration-record.md
  - examples/workflows/README.md
after: []
refined: true
status: done
risk: medium
---

# Supervised pilot qualification on a hosted model

## Description

The v5 measurement of Qwen 2.5 14B and 32B ended in `no_go`: no condition met the approved gates. The operator then chose to qualify a hosted model, `claude-haiku-5-5` through the Anthropic API, on the same frozen corpus. This epic records that amendment and the resulting decision, and ships a pilot catalog that pins exactly the qualified prompt and model.

## Outcome

An operator can read one record that states which configuration passed the approved gates, under which amended limits, and with which unproven risks, and can copy a pilot catalog whose prompt digest and model pin a test enforces.

## Requirements

- R1 (parent R5): WHEN the operator amends the charter, the record shall name the model, provider, spend cap, data egress and unchanged gates.
- R2 (parent R5): WHEN a decision is recorded, the record shall cite checksummed scores and state the eligible set.
- R3 (parent R5): The decision record shall authorize no activation, deployment, pin change or automatic approval.
- R4 (parent R5): The pilot catalog shall bind the qualified prompt digest and model pin, enforced by a test that fails on drift.
- R5 (parent R5): The README shall state that pilot use is compare-only, with human review of every route and abstention.

## Story Coverage Matrix

| Story | Slice | Requirements Covered |
| --- | --- | --- |
| **3.1** | Charter amendment and go decision record | R1, R2, R3 |
| **3.2** | Pilot catalog bound to the qualified prompt and model, with the supervised procedure | R4, R5 |

## Done when

- The amendment and the decision are recorded with report, score and bundle checksums, and the v5 Qwen `no_go` record is left unchanged.
- A test fails when the pilot catalog prompt digest or model pin differs from the qualified values, and hosted CI passes on the delivery commit.
- `workflow run`, `eval` and `apply` still refuse live mode; the README states that supervised pilot use is `workflow compare` plus human review.
- No activation, default-model change, deployment or automatic approval is introduced.

## Boundaries

- Non-goal: a new unseen holdout. The operator declined it for this decision; the limit is recorded in story 3.1.
- Non-goal: allowing live inference in `run`, `eval` or `apply`. Compare-only stays an initiative constraint; changing it needs a separate operator decision.
- Non-goal: changing the 30-second hook deadline, the shipped example catalog, or its replay cassettes.
- Non-goal: real invoices or private business data. Synthetic or already-shareable input only.
- Touch point: model allowlist `xtask/model-currency.toml` — `claude-haiku-5-5` is already allowed; owner: `initiative-maos` epic 31.

## References

- parent — [Initiative](../../initiative-dsa.md), R5 and Constraints
- charter — [2.6 approved charter](../epic-evidence-quality/tickets/story-set-invoice-pilot-acceptance-criteria-before-live-evaluation.md#approved-charter)
- prior decision — [2.9 v5 no_go](../epic-evidence-quality/tickets/story-decide-go-or-no-go-for-a-supported-supervised-pilot-plan.md#decision--no-go)
- guide — [Workflows README](../../../../examples/workflows/README.md)

## Notes

- Decision (2026-12-19): Two stories. A third story to pin the model was dropped because `claude-haiku-5-5` is already in the Anthropic allowed list of `xtask/model-currency.toml`, and the provider already handles it; the pin is bound by the 3.2 catalog test instead.
- Decision (2026-12-19): The operator declined a new unseen holdout and asked to proceed on the frozen v5 corpus. Story 3.1 records the resulting limit rather than hiding it.
- Decision (2026-12-19): Supervised pilot use means operating `workflow compare` on synthetic or shareable excerpts and having a person review each routed label and each abstention. Live `run` stays refused.

## Closure

Decision (2026-12-20): The operator asked for the retrospective and for Epic 3 to be closed. Both tickets are done, and the [retrospective](epic-supervised-pilot-qualification-retrospective.md) rendered **accepted-with-open-items**.

| Requirement / `Done when` | Closure evidence |
| --- | --- |
| R1, R2, R3 — amendment, decision, no activation | [Story 3.1](tickets/story-record-the-charter-amendment-and-go-decision.md); the retained bundle manifests verified and the frozen scorer reproduced all three retained score files byte-for-byte on 2026-12-20. |
| R4 — pin and drift test | [PR #77](https://github.com/lunarpulse/maos/pull/77), merge `81785627`; `workflow_pilot_catalog_cli` passed 4 of 4 on `3aa3a1d9`; hosted [discipline run 50508922354](https://github.com/lunarpulse/maos/actions/runs/50508922354) succeeded on `23ba4dd8`. |
| R5 — compare-only procedure | README section "Supervised pilot with a hosted model"; `workflow run`, `eval` and `apply` still refuse live mode (`workflow_live_cli` 11 passed). |

Open items carried out of the epic, none blocking closure: durable custody of the retained evaluation bundles, a one-sentence README fix at line 399, the USD 50 spend check, an approved dry run of the README pilot procedure before first real use, and a convention for requirement IDs in plans. The retrospective lists each with its owner.

Limits unchanged: the `go` is eligibility for supervised, read-only comparison only. The corpus was reused and examined, the model was chosen after the Qwen results, and no new holdout was run. Closing the epic authorizes no activation, deployment, default-model change, real data, or new paid inference. The separate `multi-provider` workflow is still red from an unrelated, pre-existing compile error.
