---
id: 2
type: story
title: "Cassette recordings reject inconsistent observations"
parent: epic-35-reasoning-adapter-residuals
covers: ["R2"]
after: []
refined: true
hitl: false
risk: medium
---

# Cassette recordings reject inconsistent observations

## Description

Keep malformed extension-point observations from producing unreadable recordings. Risk is medium because replay evidence can otherwise be lost.

## Acceptance criteria

1. **Given** a publisher reports reasoning tokens exceeding billed output, **when** a v2 response is recorded, **then** reject the recording with a fixed sanitized error before appending or committing an unreadable entry, without turning it into a successful recording (R2).
2. **Given** counts zero, equal to output, less than output or absent, **when** the recorder writes and the reader reopens the file, **then** each valid observation round-trips exactly; invalid cases leave any existing recording intact and do not advance replay.
3. **Given** old committed cassettes and Spirit archives, **when** replayed after the change, **then** their bytes remain identical and historical observed/unrecorded semantics remain unchanged. Default wire goldens for all vendors stay identical; commit and SHA-256-pin before-goldens first. Fixtures are documented-shape synthetics, not captures.
4. **Given** an invalid request through recording, cassette or fixture replay and a live driver, **when** checked, **then** prepare, check_intent and reserve occur in that order, refusal reaches the driver in budget-spy tests, counting transports send nothing, and colliding credential fingerprints do not confer authority.

## Boundaries

No raw artifact loss, unsafe diagnostic echoes, kernel source change, dependency/feature/WIT/CI or live spend. Measure kernel delta zero; otherwise stop with exact reason. Grep every consumer of new variants, zero kernel arms. Retain shipped live pins and observed evaluation provenance; refuse unservable configurations before paid steps. Size S; medium risk.

## Verification

```sh
cargo test --locked --offline -p maos-bin --lib cassette_inconsistent_observation
cargo test --locked --offline -p maos-bin --test operator_plane_24 a_recording_provider_refuses
cargo test --locked --offline -p maos-bin --lib
cargo test --locked --offline -p maos-bin
cargo run --locked --offline -p xtask -- check-kernel-baseline
```
The first filter is a required new recorder-to-reader witness and must execute at least one test; all test commands must have nonzero counts. Plant a red per new fix, compare the full touched-crate suite with baseline, preserving the parent's known reds/flakes, and register any further touched-crate commands in both this section and entry verify.

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-35-reasoning-adapter-residuals/epic-35-reasoning-adapter-residuals.md`, R2 and Constraints.
- source — `_bmad-output/initiative-maos/tickets/epic-32-reasoning-intent-and-replay/tickets/story-journey-cassettes-record-the-applied-plan-plan.md`, Review triage log.

## Notes

| Decision | Ruling | Rationale |
|---|---|---|
| D1 | Reject before persistence, never silently clamp or erase the observation. | It preserves truthful evidence and the reader invariant. |

HEAD code: `crates/maos-bin/src/cassette_replay.rs:172-194,611-659`; primary file `cassette_replay.rs`.
