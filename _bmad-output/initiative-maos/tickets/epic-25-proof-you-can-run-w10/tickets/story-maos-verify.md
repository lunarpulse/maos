---
id: 1
type: story
title: "maos verify"
parent: epic-25-proof-you-can-run-w10
covers: [R1]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-25-proof-you-can-run-w10.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/21-10-invariant-ledger-proofs.md"]
companions: []
after: []
refined: false
hitl: false
risk: high
---

# maos verify

## Description
maos verify — closes FR75.

## Requirements
Verify: Original AC1–AC3 hold; `maos verify --offline` passes.

Criteria as recorded in the archived epic (section `25-1-maos-verify`); refinement re-measures every cite and may tighten, not add uncited criteria.

1. AC1 (command): `maos verify --offline` on the built artifact exits 0 with every verdict printed (exit line 1). It runs the 21-10 predicates, the sandbox-escape corpus and audit-bundle verification, and writes a signed report with version, posture and each verdict.
2. AC2: a leg that cannot run is printed SKIPPED with its reason and fails the run unless allowed.
3. AC3: it needs no network.

## Boundaries
Keep the parent epic's lane rules, decision 2 and exclusions. Code cites were measured at HEAD 1a57035e: No top-level verify verb (crates/maos-bin/src/verbs.rs:92-140); sandbox-escape corpus crates/maos-eval/fixtures/t3-escape-corpus-v1.

## References
- parent — _bmad-output/initiative-maos/tickets/epic-25-proof-you-can-run-w10/epic-25-proof-you-can-run-w10.md, Requirements R1
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-25-proof-you-can-run-w10.md, section 25-1-maos-verify
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, 25-1-maos-verify
- provenance — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/21-10-invariant-ledger-proofs.md

## Notes
- Original size L; kernel-Δ forecast 0.
- External: 21-10 predicates must exist as callable functions; verify before refinement.
- Unknown: Global migration hold; epic not started. Before refinement completes, the create/refine step must re-measure every cite recorded at HEAD 1a57035e against the current base and may tighten, not add uncited, criteria.
- Re-measured 2026-11-30 at main 2398d24849a71d8f32d4c0790fe5c7b7d6011c18 (cites only; not a refinement): no top-level verify verb (crates/maos-bin/src/verbs.rs:92-140 unchanged in substance); `maos backup verify` now crates/maos-bin/src/main.rs:1609 (was :1607); crates/maos-eval/fixtures/t3-escape-corpus-v1 present (five escape sets plus methodology-attestation.json). 21-10 predicates landed in 1bf300c7 (I1–I14); whether they are callable as functions is unverified [INFERENCE] and is a refinement check.
