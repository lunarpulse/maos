---
id: 4
type: story
title: "Resolver projections have a complete drift gate"
parent: epic-35-reasoning-adapter-residuals
covers: ["R4"]
after: []
refined: true
hitl: false
risk: medium
---

# Resolver projections have a complete drift gate

## Description

Detect drift between compact runtime projection and reviewed full profile facts without linking the full resolver into the runtime image. Medium risk: admission and wire behavior may diverge silently.

## Acceptance criteria

1. **Given** every declared provider, family, version range, overlay, exact id and capability including unsupported cases, **when** the offline parity gate compares compact and full representations, **then** compare complete normalized tables and fail on added, missing or altered rows or facts (R4).
2. **Given** an unbounded version grammar, **when** the gate tests its equivalence, **then** derive finite partition boundaries from both implementations and compare interval endpoints, predecessors and successors, malformed spellings and representative interiors; prove the partition covers each grammar's decisions. If such a proof cannot be expressed with the current representations, generate the compact projection from reviewed data instead; do not claim sampled values are exhaustive.
3. **Given** a planted compact-only capability or admission change and a full-only change, **when** the gate runs, **then** each produces a red. Every shipped live pin stays served; live evaluation reports observed provenance and refuses unservable configuration before paid steps.
4. **Given** committed and SHA-256-pinned before-goldens, **when** default requests are generated, **then** all vendor default bytes remain identical; historical cassettes and Spirit archives remain byte-identical. Any after-golden is derived from a stated delta; synthetics are labeled. Guard order `prepare -> check_intent -> reserve` is proven on drivers and replay/fixture providers with counting transport, budget spies reaching actual driver refusal, and credential-collision controls.

## Boundaries

No new profile facts, default, price or retirement decisions; no new dependencies/features/WIT/CI, live calls or kernel source change. Kernel delta must measure zero or stop with exact reason. Comments and diagnostics carry no ticket references, chronology, ids, credentials, untrusted strings or artifact bytes; retain raw artifacts. Grep all consumers of new variants, zero kernel arms. Size M.

## Verification

```sh
cargo test --locked --offline -p maos-bin --test request_plan_parity_31_4
cargo test --locked --offline -p maos-bin --test request_plan_parity_31_4 a_row_mismatch_reports_ordinal_and_field_names_not_values
cargo test --locked --offline -p maos-providers --lib inventory_probes_stay_inside_the_version_grammar
cargo test --locked --offline -p maos-bin --lib
cargo test --locked --offline -p maos-bin
cargo test --locked --offline -p maos-providers
cargo run --locked --offline -p xtask -- check-kernel-baseline
```
The existing parity target has named tests at HEAD (`request_plan_parity_31_4.rs:193,612`); add witnesses for complete table and grammar partitions. Require nonzero count for every test command, planted red per new fix, and baseline/full-suite comparison for each touched crate with parent known reds/flakes. Add all extra touched-crate suite commands to both entry verify and this section.

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-35-reasoning-adapter-residuals/epic-35-reasoning-adapter-residuals.md`, R4 and Constraints.
- source — `_bmad-output/initiative-maos/tickets/epic-31-model-identity-and-profiles/epic-31-model-identity-and-profiles-retrospective.md`, F4 and Rerun.

## Notes

| Decision | Ruling | Rationale |
|---|---|---|
| D1 | Prefer a complete drift gate; generate projection if finite partition equivalence cannot be proven. | Preserve image constraints without claiming sampled equivalence. |

HEAD code: `crates/maos-providers/src/request_plan.rs:13,59,296`; `crates/maos-bin/tests/request_plan_parity_31_4.rs:133-247,351-449`. Primary files: parity test, compact projection as required, and `crates/maos-providers/src/known_models.rs` (read-only inventory accessor).
