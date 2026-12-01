---
id: 4
type: story
title: "Other Spirit prompts and evaluations"
parent: epic-28-spirit-prompts-and-evaluation
covers: ["R4", "R5", "R6"]
sources: [_bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-4-other-spirits-prompts-and-evals.md]
companions: []
after: [2]
refined: false
hitl: true
risk: high
---

# Other Spirit prompts and evaluations

## Description
As an operator, I need separate prompt and evaluation evidence for each model-driven Spirit so I can judge its behavior and measured floors before it ships. A human must renew preflight and approve the per-Spirit criteria and exits before activation.

## Requirements
The frozen source requires a recreated acceptance group and a test exit for each Spirit, plus a replay evaluation exit for each model-driven class. The following groups make the proposed consumer-facing contract explicit; they are not yet approved replacements for that requirement or authorization to activate.

- **Common evidence (R4–R6):** Given a versioned prompt and a labelled evaluation set, when an operator runs the local replay and tests, then the results identify the Spirit, prompt, model and dataset and report the applicable behavior separately for each Spirit. Replay must not silently substitute a different prompt, model or missing evidence. Seed responses can demonstrate mechanics, not provider accuracy.
- **Orchestrator (R4):** Given ambiguous and dispatchable sections, when the ambiguity judgement is evaluated, then the operator can see halt recall and precision separately, including the existing 0.70 recall and 0.85 precision minima. A score of 0.5 does not halt; a higher score halts. Malformed output must not be reported as a valid score.
- **Hello (R5):** Given the current pinned providers, when each provider's golden introduction is replayed, then the introduction itself identifies its capability scope, halt tags and transparency-log endpoint. Each provider has a golden and replay uses a prompt-bound, non-wildcard hash; an envelope alone does not establish that the introduction contains the disclosures.
- **Mira (R6):** Given incident prose with labelled signal facts, when extraction is evaluated, then the operator can distinguish extraction errors from deterministic diagnosis. Given the same valid signal as direct JSON, when it is handled, then it needs no model call and produces the same diagnosis. An unusable extraction must not become a successful diagnosis.
- **Nash (R6):** Given an advisory and its deterministic proposal, when model phrasing is evaluated, then the proposed fix preserves the action and finding without adding facts, and the other output fields remain deterministic. Without a model port the deterministic proposal remains available; a refusal or unusable reply must not be reported as successful phrasing.
- **Freeze and activation:** Given renewed preflight, when the operator approves the recreated per-Spirit criteria and exits, then the approved exits are entered in the Epic 28 block before activation. The dataset and freeze, quality floors and any live authority remain separate open decisions; local replay success alone is neither a quality measurement nor story closure.

The companion plan proposes local witnesses and separate test and replay exits; their exact form and the criteria above require approval. The frozen source remains authoritative.

## Boundaries
Orchestrator comes first and Hello second under the accepted rulings. Mira and Nash are separate newly eligible model-driven seams; Mira → Nash is only a proposal. Preserve Mira's direct JSON and deterministic diagnosis, and Nash's deterministic outputs and refusal path. Do not add model calls to Observer, Architect or Reviewer; Worker quality belongs to E26 and Digest is inventory only. This story is not a GA precondition. Preserve all other rulings, controls, proof boundaries and exclusions in the frozen source.

## References
- parent — _bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/epic-28-spirit-prompts-and-evaluation.md, Requirements
- source — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-4-other-spirits-prompts-and-evals.md, Acceptance Criteria, Decisions and current closure/review notes
- plan — _bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/tickets/story-other-spirits-prompts-and-evals-plan.md, Tasks & Acceptance, Verification and Open Questions
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml

## Notes
- The 41e9cd61 inventory supersedes the original Mira/Nash classification. Butler closed under the 2026-11-21 local-evidence ruling; that historical evidence is not a new authorization or a 28.4 live pass.
- Unknown: Renew preflight and obtain approval of recreated per-Spirit criteria and exits before activation. The plan's open decisions D-28-4-06 (sequence after Hello), D-28-4-07 (dataset and freeze), D-28-4-08 (floors), and D-28-4-09 (live authority) are not ruled. Proposed live, paid or hosted work requires separate operator authorization; no such execution is authorized here.
- Risk check beyond acceptance: compare the ordinary unconfigured Hello introduction before and after the change; strict replay's refusal of fallback must not change the non-replay journey.
