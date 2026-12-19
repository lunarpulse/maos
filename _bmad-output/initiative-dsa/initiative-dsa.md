---
type: initiative
title: "DSA: Governed domain-specific workflows"
parent: none
status: in-progress
sources:
  - examples/workflows/SESSION-HANDOFF.ko.md
  - examples/workflows/README.md
  - _bmad-output/initiative-dsa/migration-record.md
---

# DSA: Governed domain-specific workflows

## Description

Business authors define local workflows in TOML; operators approve and run them under existing MAOS controls. Before activation, evaluators compare candidate routing and measure whether model decisions and citations are reliable within the execution deadline.

## Outcome

Operators can evaluate an invoice-review candidate with attributable, bounded inference and use measured decision quality, evidence quality, abstentions, and latency to decide whether it is suitable for supervised use or must remain experimental.

## Requirements

- R1 (DSA pilot and PR #26): Keep approved local topology execution and read-only pre-activation comparison reproducible under existing MAOS permissions and audit controls.
- R2 (PRs #30 and #42): Keep live evaluation opt-in and bounded, with explicit provider/model attribution, predictable abstention, and no partial report after governance failure.
- R3 (PRs #38 and #40; private evaluations v1–v3): Distinguish workflow decision accuracy, exact evidence match, sufficient evidence, and abstention. Preserve the provenance and limits of the existing evidence.
- R4 (v3 finding): Measure the old and revised prompts on the same new frozen corpus and define the acceptable tradeoff between false-ready routes, insufficient evidence, abstentions, and deadline performance before recommending a supported configuration.
- R5 (operator amendment, 2026-12-19): Qualify a hosted-model configuration for supervised, read-only pilot use against the approved acceptance gates, record the operating decision with its limits, and bind the qualified prompt and model in a shipped pilot catalog.

## Constraints

- No kernel or Spirit ABI change, policy bypass, external write, payment, or real approval. `ready_for_approval` is a route label, not authority to approve.
- Live inference remains explicit and compare-only. Keep the 30-second hook deadline for the primary comparison. Changing the deadline, authorizing paid calls, or adding a supported model requires a separate operator decision.
- Synthetic or already-shareable input only. Keep private holdout excerpts, labels, per-case outputs, and audit stores out of Git and external trackers. Audit can record excerpts embedded in prompts.

## Done when

- The merged runtime's replay, authorization, compare isolation, and late-response behavior remain supported by their recorded checks.
- A clean checkout can reproduce the scoring contract on public synthetic fixtures; operators can reproduce the held-out measurement with private inputs supplied separately.
- A matched evaluation and pre-agreed thresholds support an explicit operator decision. If evidence is insufficient, record a no-go rather than claiming model support or readiness.
- A hosted-model configuration that passed the approved gates on two valid reports is recorded as eligible for supervised, read-only pilot use, with its limits, and its prompt digest and model pin are bound by a test. Eligibility does not activate or deploy anything.

## Boundaries

- Invoice evidence is the live pilot. Book return shows reuse of the local rules-based runtime, not live evidence that generalizes to a second domain.
- No always-on deployment API, remote agents, parallel topology, or autonomous approvals. Existing MAOS E27/E28 own broader model-pin and Spirit evaluation work; this initiative consumes those contracts and does not duplicate their board items.

## References

- [Runtime and evaluation guide](../../examples/workflows/README.md)
- [Original handoff](../../examples/workflows/SESSION-HANDOFF.ko.md)
- [Migration and evidence record](migration-record.md)
- [Epic 1 — Governed workflow runtime](tickets/epic-governed-workflow-runtime/epic-governed-workflow-runtime.md)
- [Epic 2 — Evidence quality and operating decision](tickets/epic-evidence-quality/epic-evidence-quality.md)
- [Epic 3 — Supervised pilot qualification on a hosted model](tickets/epic-supervised-pilot-qualification/epic-supervised-pilot-qualification.md)

## Notes

- Decision (2026-12-03): Import DSA separately from the `initiative-maos` release board. The imported experimental outcomes close measurement tasks only; model support, production readiness, new spend, and implementation are not approved by migration.
- The operator-approved [pilot acceptance charter](tickets/epic-evidence-quality/tickets/story-set-invoice-pilot-acceptance-criteria-before-live-evaluation.md#approved-charter) defines the evaluation limits; it does not authorize rollout.
- Decision (2026-12-19): The operator amended the pilot acceptance charter and opened Epic 3 to qualify `claude-haiku-5-5` through the Anthropic API on the frozen v5 corpus, after the four Qwen 2.5 conditions produced a `no_go`. The amendment changes the model, the paid-inference and data-egress limits, and the corpus-reuse rule for this qualification only; the three gates, the 30-second hook deadline, and the compare-only live rule are unchanged. The operator also declined a new unseen holdout for this decision and accepted the recorded limit. See [story 3.1](tickets/epic-supervised-pilot-qualification/tickets/story-record-the-charter-amendment-and-go-decision.md).
