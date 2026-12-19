---
id: 3
type: story
title: "Anthropic effort levels remain truthful"
parent: epic-35-reasoning-adapter-residuals
covers: ["R3"]
after: []
refined: true
hitl: false
risk: medium
---

# Anthropic effort levels remain truthful

## Description

Make the already bounded effort degradation a complete tested contract rather than imply that a level reaches the wire. Medium risk: inaccurate Applied reporting changes callers' interpretation of model behavior.

## Acceptance criteria

1. **Given** each declared and served Anthropic pin and each requested low, medium, high and max effort, **when** the caller permits degradation, **then** no level is claimed applied unless the reviewed per-model evidence supports its exact wire encoding; otherwise Applied records `effort_not_carried` and the actual thinking state (R3).
2. **Given** the same table with strict unsatisfiable policy, **when** a level cannot be carried, **then** the driver refuses before budget reservation or transport. Counting transport, budget spy and credential-collision controls exercise the real driver; also cover fixture and cassette replay check paths and `prepare -> check_intent -> reserve`.
3. **Given** all declared capability rows including unsupported cases, **when** compact and full tables are compared, **then** assert complete equality, not sampled rows; every existing shipped pin remains served, live evaluation reports observed provenance, and unservable configurations are refused before paid steps. Check every consumer of any new enum/outcome variant, zero kernel arms.
4. **Given** byte before-goldens committed first and SHA-256 pinned, **when** default requests are emitted, **then** all vendor default bytes remain identical; after-goldens are derived by a stated delta for any explicit effort wire change. No unsupported vendor encoding is guessed. Committed cassettes and Spirit archives remain byte-identical; synthetics are labeled.

## Boundaries

No default/price/pinned-profile change without a separately approved named-human steward row; no live call, dependency/feature/WIT/CI or kernel source edit. Kernel delta must measure zero or stop with exact reason. No secret, model identifier, untrusted text or artifact bytes in diagnostics/comments, nor ticket references or chronology; retain raw artifacts. Size M.

## Verification

```sh
cargo test --locked --offline -p maos-providers --lib anthropic_effort_truth
cargo test --locked --offline -p maos-providers --lib
cargo test --locked --offline -p maos-providers
cargo test --locked --offline -p maos-bin --lib cassette_replay_intent
cargo test --locked --offline -p maos-bin --test anthropic_effort_truth_35_3
cargo test --locked --offline -p maos-bin --test operator_plane_24 anthropic_effort_truth
cargo test --locked --offline -p maos-bin --test operator_plane_24
cargo run --locked --offline -p xtask -- check-kernel-baseline
```
The named new filter must execute at least one test covering every level and both policies; all test commands require nonzero counts. Plant a red per consumer-visible fix, compare every touched-crate full suite with baseline, and register further touched-crate commands in both entry verify and here. Parent lists known reds and flakes.

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-35-reasoning-adapter-residuals/epic-35-reasoning-adapter-residuals.md`, R3 and Constraints.
- source — `_bmad-output/initiative-maos/tickets/epic-32-reasoning-intent-and-replay/tickets/story-reasoning-intent-and-applied-reach-every-caller-plan.md`, Review triage log.
- evidence — `_bmad-output/initiative-maos/tickets/epic-33-provider-dialects/evidence/anthropic-version-2026-10-21-2026-12-18.md`.

## Notes

| Decision | Ruling | Rationale |
|---|---|---|
| D1 | Keep explicit degradation and strict refusal wherever reviewed evidence does not establish exact level transport. | Truthful existing behavior needs no invented profile facts. |

HEAD code: `crates/maos-providers/src/anthropic.rs:339-375,395-460`; primary file `anthropic.rs` and effort tests. The planted red must alter a real production decision, not merely a test assertion.
