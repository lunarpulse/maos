---
id: 5
type: story
title: "Round two re-review"
parent: epic-29-residual-closure
covers: ["R5"]
after: [1, 2, 3, 4, 6]
refined: true
hitl: false
risk: high
---

# Round two re-review

## Description

Obtain independent different-family verdicts on the last corrections, not merely the defects that prompted them. Historical review may begin in parallel; final disposition needs the integrated revision.

## Acceptance criteria

1. **Complete review inventory** (R5)
   **Given** the plans and original review/fix boundaries, **when** the reviewer compares each corrected delta with its prior verdict and the integrated tree, **then** the ledger covers 24.4 round 1 (containment); 25.1 round 2 (offline verifier); 26.1 round 2 (fan-out), 26.2 round 2 (reconciliation), 26.3 rounds 2 and 3 separately (meter), 26.4 round 2 (quota); and 28.1, 28.3, 28.4 round 2 (protocol, distillation, collection). No row is inferred from another story’s verdict.

2. **Independent verdict** (R5)
   **Given** a named author family, base and final revision for each delta, **when** an independent reviewer from a different family examines the corrected behavior and integrated boundaries, **then** each row records reviewer family, exact scope, blocking-class findings or explicit absence, supporting evidence and a verdict. Existing test/plant results support but never replace that judgment.

3. **One correction round** (R5)
   **Given** blocking findings survive review, **when** one bounded correction round is applied and independently checked on the resulting revision, **then** the ledger ties each fix to its finding and focused witness. Unresolved or out-of-scope findings remain explicit with owner, trigger, next action and evidence in deferred work; no pass or release clearance is inferred from deferral.

## Boundaries

Review only unauthorized effects or reads, wrong or missing actors on durable rows, secrets or free text in responses/logs/rows, unknown states that fail open, and duplicate or lost effects without typed evidence. No stylistic sweep, general reopening of E24/E25/E26/E28, additional correction loops, remote provider execution or hosted review dispatch. Keep excluded 26.2/26.4 residuals open even if a related reviewed delta passes.

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-29-residual-closure/epic-29-residual-closure.md`, R5 and Constraints.
- correction plan — `_bmad-output/initiative-maos/tickets/epic-24-multi-operator-control-plane-w9/tickets/story-policy-driven-containment-plan.md`, Correction round 1.
- correction plan — `_bmad-output/initiative-maos/tickets/epic-25-proof-you-can-run-w10/tickets/story-maos-verify-plan.md`.
- correction plan — `_bmad-output/initiative-maos/tickets/epic-26-worker-fleet-w11/tickets/story-concurrent-worker-fanout-plan.md`.
- correction plan — `_bmad-output/initiative-maos/tickets/epic-26-worker-fleet-w11/tickets/story-crash-safe-delegation-reconciliation-plan.md`.
- correction plan — `_bmad-output/initiative-maos/tickets/epic-26-worker-fleet-w11/tickets/story-worker-egress-usage-metering-plan.md`.
- correction plan — `_bmad-output/initiative-maos/tickets/epic-26-worker-fleet-w11/tickets/story-worker-workspace-size-cap-plan.md`.
- correction plan — `_bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/tickets/story-spirit-evaluation-protocol-plan.md`.
- correction plan — `_bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/tickets/story-researcher-distill-prompt-plan.md`.
- correction plan — `_bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/tickets/story-other-spirits-prompts-and-evals-plan.md`.
- evidence contract — `_bmad-output/implementation-artifacts/deferred-work.md`.

## Notes

- Decision (operator, 2026-12-10): include the unreviewed 24.4 round-1 correction. Waits on 29.1–29.4 and 29.6 for the final-tree verdict only; 28.1 supplies the already-landed protocol correction. Extra review check: reconcile ten distinct round-specific verdicts against the matrix before the retrospective.
