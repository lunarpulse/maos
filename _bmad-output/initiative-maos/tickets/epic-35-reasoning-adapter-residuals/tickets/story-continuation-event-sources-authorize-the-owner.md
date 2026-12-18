---
id: 5
type: story
title: "Continuation event sources authorize the owner"
parent: epic-35-reasoning-adapter-residuals
covers: ["R5"]
after: []
refined: true
hitl: false
risk: high
---

# Continuation event sources authorize the owner

## Description

Make source-side owner authorization explicit before event data reaches a continuation. High risk: an owner-agnostic default could leak another principal's events.

## Acceptance criteria

1. **Given** a source containing events for two owners, **when** each authenticated owner requests a listing through the tracer, **then** only that owner's authorized events can reach the model; an unrecognized or revoked owner is refused before data is returned (R5).
2. **Given** any EventSource implementation, **when** it implements the source contract, **then** owner-aware access must be explicitly implemented with a source-side decision; remove the silent owner-agnostic fallback and migrate all implementers. A genuinely single-owner source may explicitly check its configured owner, not silently ignore the argument.
3. **Given** credential fingerprint collision, cross-principal, cross-task and revocation cases, **when** continuation authority is checked, **then** no foreign events or artifacts escape. Preserve raw artifact bytes, held state and digest-only replay confidentiality. Budget-spy tests must reach the driver's refusal; `prepare -> check_intent -> reserve` precedes reservation in all live, cassette and fixture replay paths, with zero counting-transport sends for refused cases.
4. **Given** default wire bytes for every vendor, **when** compared against before-goldens committed first with SHA-256 pins, **then** they remain identical; any new after-golden is derived from a named before-golden by a stated delta. Committed cassettes and Spirit archives stay byte-identical. Synthetics do not establish vendor interoperability. Every new variant is searched across all consumers, with zero kernel arms; shipped pins stay served and live evaluation reports observed provenance and refuses unservable configs before paid steps.

## Boundaries

No new multi-tenant source, multi-round feature, audit digest or live call. No new dependency/feature/WIT/CI; no kernel edit (measure zero or stop with exact reason). Do not echo identifiers, credentials, untrusted strings, artifact bytes or ticket chronology in diagnostics/comments. Size M; high-risk extra check: two-owner integration test through tracer and model transport, not an isolated mock-only authorization assertion.

## Verification

```sh
cargo test --locked --offline -p maos-bin --test continuation_isolation_s8 owner_source_authorization
cargo test --locked --offline -p maos-bin --doc continuation_tracer
cargo test --locked --offline -p maos-bin --lib
cargo test --locked --offline -p maos-bin
cargo run --locked --offline -p xtask -- check-kernel-baseline
```
The new filter must run at least one real tracer two-owner integration witness; all test commands must be nonzero. Plant a red per new test's fix and compare all touched-crate full suites against baseline including parent known reds/flakes. Register additional touched-crate suite commands in both entry verify and here.

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-35-reasoning-adapter-residuals/epic-35-reasoning-adapter-residuals.md`, R5 and Constraints.
- source — `_bmad-output/initiative-maos/tickets/epic-34-continuations/epic-34-continuations-retrospective.md`, F7 and Action items.

## Notes

| Decision | Ruling | Rationale |
|---|---|---|
| D1 | Require an explicit per-source owner check, including single-owner sources. | An implicit owner-agnostic fallback cannot establish isolation. |

HEAD code: `crates/maos-bin/src/continuation_tracer.rs:40-53,273` and `crates/maos-bin/tests/continuation_isolation_s8.rs:626-630,691-692`; primary files `continuation_tracer.rs` and `continuation_isolation_s8.rs`.
