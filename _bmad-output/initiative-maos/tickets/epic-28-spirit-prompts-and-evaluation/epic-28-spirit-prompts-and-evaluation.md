---
type: epic
title: "Spirit prompts and evaluation"
parent: initiative-maos
covers: [R6]
sources: [_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-28-spirit-prompts-and-evaluation.md, _bmad-output/initiative-maos/archive-v6/planning-artifacts/decisions-2026-11-15-spirit-quality.md, _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml]
companions: []
after: []
status: in-progress
risk: high
---

# Spirit prompts and evaluation

## Description
Version and hash-bind model-driven Spirit prompts and measure them using the ruled offline replay and repeated-live evaluation protocol.

## Outcome
Operators can judge prompt and model behavior against measured floors, with a Butler live pass before GA.

## Requirements
- R1 (parent R6; 28-1): families, held-out training, strict replay, k-repeat measurements, model comparison, calibrated floors and cost.
- R2 (parent R6; 28-2; NFR-Test-4, NFR-Onb-1): Butler's reference-model halt prompt and calibrated live evaluation.
- R3 (parent R6; 28-3; NFR-Aud-7): Researcher synthesis preserves hedges and records judge variance with five-metric evaluation.
- R4 (parent R6; 28-4; NFR-Test-4): Orchestrator model-driven ambiguity evaluation and calibrated halt floors.
- R5 (parent R6; 28-4): Hello prompt and per-provider golden evaluations with non-wildcard hash binding.
- R6 (parent R6; 28-4, D-28-4-02): evaluate Mira incident-to-signal extraction and Nash faithful phrasing as model-driven seams, preserving deterministic paths.

## Constraints
28.1 and 28.2 are GA preconditions; 28.3 is GA-recommended, not a GA gate; 28.4 is not GA. Paid dispatches require separate operator authorization. Calibration must not lower spec minima by assertion. Each acceptance criterion remains as recorded in its frozen original, not superseded by this summary.

## Done when
- The protocol and filed prompt stories satisfy their approved scope and applicable hermetic exits; Butler's live evaluation meets calibrated floors before GA.
- 28.4 meets the approved per-Spirit criteria and exits below, subject to corpus admission and authentic evidence audit, then is accepted.
- Epic retrospective follows accepted scope and exits, not the 28.4 preflight.

## Boundaries
Exclude sampling-parameter determinism, provider structured-output modes, model-graded halt judge, NFR-Aud-8 corpus growth, and extra story keys. Observer, Architect and Reviewer lack model calls; Worker quality belongs to E26; Digest is inventory only. 28.4 starts after Butler closure and renewed preflight; historical Mira/Nash classification was superseded in the 41e9cd61 inventory.

## References
- parent — _bmad-output/initiative-maos/initiative-maos.md, Requirements R6
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-28-spirit-prompts-and-evaluation.md
- ruling — _bmad-output/initiative-maos/archive-v6/planning-artifacts/decisions-2026-11-15-spirit-quality.md
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml

## Notes
- Exit: `cargo test -p xtask --test spirit_eval_protocol_28_1`.
- Exit: `cargo test -p butler --test halt_live_baseline_28_2`.
- Exit: `MAOS_INFERENCE_MODE=replay maos eval halt --class butler`.
- Exit: `cargo test -p researcher --test distill_live_baseline_28_3`.
- Exit: `MAOS_INFERENCE_MODE=replay maos eval distill --class researcher`.
- 28.4 approved local exits, recorded before activation; these are requirements, not reported results:
  - `env -u CI -u GITHUB_ACTIONS cargo test -p orchestrator --test ambiguity_baseline_28_4 --locked --offline`
  - `MAOS_INFERENCE_MODE=replay maos eval halt --class orchestrator`
  - `env -u CI -u GITHUB_ACTIONS cargo test -p maos-spirit-hello --test intro_baseline_28_4 --locked --offline`
  - `MAOS_INFERENCE_MODE=replay maos eval intro --class hello-spirit`
  - `env -u CI -u GITHUB_ACTIONS cargo test -p mira --test signal_baseline_28_4 --locked --offline`
  - `MAOS_INFERENCE_MODE=replay maos eval extract --class mira`
  - `env -u CI -u GITHUB_ACTIONS cargo test -p nash --test phrasing_baseline_28_4 --locked --offline`
  - `MAOS_INFERENCE_MODE=replay maos eval phrase --class nash`
- Source conflict: epic historical table says 28.2 review; current tracker and closure record say done.
