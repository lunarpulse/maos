---
id: 6
type: story
title: "Malformed Anthropic tool replies retain usage"
parent: epic-35-reasoning-adapter-residuals
covers: ["R6"]
after: []
refined: true
hitl: false
risk: high
---

# Malformed Anthropic tool replies retain usage

## Description

Keep validated usage on malformed billable Anthropic tool responses without publishing continuation state. High risk: a failed tool turn can still incur charges.

## Acceptance criteria

1. **Given** a synthetic Anthropic tool reply with a valid exact model receipt and valid usage but malformed content or a malformed tool call, **when** the driver processes it, **then** return the typed malformed refusal while retaining billed usage exactly once through host reconciliation and publishing no artifact, tool operation or successful result (R6).
2. **Given** malformed or missing usage, model mismatch or structurally unreadable response, **when** processed, **then** do not fabricate a bill or continuation; preserve conservative reservation behavior. Valid tool turns, capped replies, raw bytes and binding remain unchanged.
3. **Given** pre-transport intent refusal through each driver, fixture and cassette replay path, **when** checked, **then** `prepare -> check_intent -> reserve` holds, counting transports remain zero, and budget spies prove the actual driver refusal rather than cap-liability pre-emption. Include colliding credential-fingerprint controls.
4. **Given** before-goldens committed first and SHA-256 pinned, **when** default requests of every vendor are emitted, **then** bytes are unchanged; after-goldens derive from before-goldens by a stated delta. Committed cassettes and Spirit archives stay byte-identical. Label documented-shape fixtures as synthetic, never live captures. Search all consumers for any new enum/outcome variant and prove zero kernel arms; keep every shipped pin served, report observed live-evaluation provenance and refuse unservable configs before paid work.

## Boundaries

No unsupported vendor claims, new dependency/feature/WIT/CI, live spend or kernel source edit; measure kernel delta zero or stop with exact reason. Diagnostics/comments never echo identifiers, credentials, untrusted text, artifact bytes or ticket chronology; retain raw artifacts. Size M; high-risk extra check: verify actual host charge and failure outcome together, not a parser-only assertion.

## Verification

```sh
cargo test --locked --offline -p maos-providers --lib anthropic_malformed_usage
cargo test --locked --offline -p maos-providers --lib
cargo test --locked --offline -p maos-providers
cargo test --locked --offline -p maos-bin --test operator_plane_24 anthropic_malformed_tool_reply
cargo test --locked --offline -p maos-bin
cargo run --locked --offline -p xtask -- check-kernel-baseline
```
The new filter must include at least one driver-to-accounting malformed-reply witness; all test commands require nonzero counts. Plant a red per new consumer-visible fix and compare complete touched-crate suites to baseline with the parent's known reds/flakes. Add all additional touched-crate suite commands to both entry verify and this section.

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-35-reasoning-adapter-residuals/epic-35-reasoning-adapter-residuals.md`, R6 and Constraints.
- source — `_bmad-output/initiative-maos/tickets/epic-34-continuations/tickets/story-the-remaining-vendors-keep-their-continuation-artifacts-plan.md`, review limits.

## Notes

| Decision | Ruling | Rationale |
|---|---|---|
| D1 | Preserve only validated usage on malformed replies without staging artifacts. | Accounting and continuation publication have different safety conditions. |

HEAD code: `crates/maos-providers/src/anthropic_tool_turn.rs:186-216,232-254`; primary file `anthropic_tool_turn.rs` and host accounting tests.
