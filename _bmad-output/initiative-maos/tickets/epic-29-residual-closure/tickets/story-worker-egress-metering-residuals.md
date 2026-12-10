---
id: 3
type: story
title: "Worker egress metering residuals"
parent: epic-29-residual-closure
covers: ["R3"]
after: []
refined: true
hitl: false
risk: high
---

# Worker egress metering residuals

## Description

Account for dispatched Worker requests even if the daemon dies before observing usage. Use trusted Worker configuration to price usage when the model is known.

## Acceptance criteria

1. **Write before dispatch** (R3)
   **Given** an authorized Worker inference attempt with a stable identity, **when** it is forwarded to a hermetic upstream, **then** a durable pending attempt exists before dispatch; a failed journal write prevents dispatch. The journal contains no credentials, prompts or response text.

2. **Recover without reissuing** (R3)
   **Given** a crash after the fixture accepts the request but before the usage observer finishes, **when** a fresh daemon recovers twice, **then** one attributable typed unknown accounts for the attempt, not zero usage, duplicate frames or an upstream retry. Recovery after durable completion retains the known result exactly once.

3. **Trusted pricing** (R3)
   **Given** two Workers configured with different priced models and a response claiming a different model, **when** each completes with identical known token counts, **then** the cost report applies the daemon-bound model/rate for the originating Worker; a missing binding or missing price remains explicitly unpriced. Unknown usage is not invented.

4. **One accounting effect** (R3)
   **Given** a 24.6-governed operation and both metering and recovery paths enabled, **when** known usage settles or an incomplete attempt is reconciled, **then** the operator budget is not debited a second time by egress, journal replay or reporting. The shared exit checks the crash, priced and no-double-debit cases.

## Boundaries

Keep 26.3’s existing attribution, typed unknowns and unpriced distinction. No trusting Worker hints, cache-token expansion, live pricing calls, new provider support or signed-T3 witness.

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-29-residual-closure/epic-29-residual-closure.md`, R3 and Constraints.
- evidence contract — `_bmad-output/initiative-maos/tickets/epic-26-worker-fleet-w11/epic-26-worker-fleet-w11-retrospective.md`.
- correction plan — `_bmad-output/initiative-maos/tickets/epic-26-worker-fleet-w11/tickets/story-worker-egress-usage-metering-plan.md`.
- evidence contract — `_bmad-output/implementation-artifacts/deferred-work.md`.

## Notes

- Decision (operator, 2026-12-10): use a durable pending record in the existing cost journal before the first upstream request write. Bind the configured provider/model to the admitted Worker; preserve the unpriced path when no binding or price applies. See the [ruled choices and measured anchors](story-worker-egress-metering-residuals-plan.md#ruled-choices). Extra review check: follow failure ordering on both sides of durable settlement and trace the 24.6 debit owner.
