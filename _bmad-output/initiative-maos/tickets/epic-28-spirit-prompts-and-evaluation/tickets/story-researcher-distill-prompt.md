---
id: 3
type: story
title: "Researcher distillation preserves uncertainty"
parent: epic-28-spirit-prompts-and-evaluation
covers: ["R3"]
sources: [_bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-3-researcher-distill-prompt.md]
companions: []
after: ["27.1", "27.2"]
refined: true
hitl: true
risk: high
---

# Researcher distillation preserves uncertainty

## Description
Researcher distillation preserves uncertainty.

28.1 dependency is its ruled schema and AC1 landing, not closure of the 28.1 story.

## Requirements
Verify: cargo test -p researcher --test distill_live_baseline_28_3; MAOS_INFERENCE_MODE=replay maos eval distill --class researcher

The following criteria refer individually to the verbatim approved source, not to a rewritten substitute:
- AC1 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-3-researcher-distill-prompt.md, Acceptance Criteria, item 1.
- AC2 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-3-researcher-distill-prompt.md, Acceptance Criteria, item 2.
- AC3 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-3-researcher-distill-prompt.md, Acceptance Criteria, item 3.
- AC4 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-3-researcher-distill-prompt.md, Acceptance Criteria, item 4.
- AC5 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-3-researcher-distill-prompt.md, Acceptance Criteria, item 5.
- AC6 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-3-researcher-distill-prompt.md, Acceptance Criteria, item 6.
- AC7 — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-3-researcher-distill-prompt.md, Acceptance Criteria, item 7.

## Boundaries
Preserve the original story's decision rulings, controls, proof boundaries, and exclusions in its source.

## References
- parent — _bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/epic-28-spirit-prompts-and-evaluation.md, Requirements
- source — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-3-researcher-distill-prompt.md, Acceptance Criteria, Decisions and current closure/review notes
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml

## Notes
- Candidate 22a8a75fd4b89f60a52e17429845eb28f791c716, merge base 86fc60205ff047ea61f27ceff773bbc504a24876: offline 107 pass, zero failed, four ignored generators; strict seed replay 33 completions, 5/5 controls, zero format errors. T1 and hermetic T3 exercised; tested T2 paths are NOT T2 acceptance. Prompt SHA-256 489445b15eaf69ec5e21e01d97e9c3ed499c224e325d421485e6496fcc8188da. Six latest open findings: (1) rederive scores, format errors and exact control set from strict bound replay; (2) enforce dispatch count and independent full recordings, excluding judge-only runs; (3) bind and rederive judge agreement from ordered exact-prompt replies and both artifacts; (4) resolve floor and structural preconditions and validate survey before paid calls; (5) resolve in-root evidence paths and prevent ancestor symlink escapes; (6) refuse malformed UTF-8 decision IDs without panic before inference. GPT-authored pieces require eligible independent non-GPT review. Re-scoring design required. No paid T4 or T5 promotion; separate operator approval needed. 28.1 ruled schema and AC1 landed; 28.1 is not closed. rd05-c1 is a tuned regression, not independent generalization.
- Open work (migration hold lifted 2026-11-30 by operator for no-spend local work; merge only after the v1.1.0 tag): six open findings, re-scoring design, eligible independent non-GPT review. Paid T4 and promotion still require separate operator approval.
- Evidence — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/28-3-review-fixes-evidence/README.md; historical local-branch receipts are not current acceptance.
- Operator rulings 2026-12-06 (plan rows D-28-3-R1/R2/R3; the archived source stays frozen). R1 B supersedes D-28-3-05 A: the seed stays the default CI cassette and completion-planted controls source, so AC2's default replay stays on the seed, and the promoted live recording is committed beside it and replayed only by explicit `--cassette` (AC7 "replaces" reads "commits beside"). R2 B: a structural failure in any repeat fails the aggregate and skips judge-only and calibration; no paid smoke or re-dispatch is implied. R3: `bound` is consistency with the supplied receipts and digests, not GitHub-origin authentication; the landing checklist is in the plan. AC5–AC7 paid hosted obligations stay deferred (declined); 28.4 stays blocked.
