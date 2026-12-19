---
id: 1
type: story
title: "Refused Kimi replies retain validated usage"
parent: epic-35-reasoning-adapter-residuals
covers: ["R1"]
after: []
refined: true
hitl: false
risk: high
---

# Refused Kimi replies retain validated usage

## Description

Prevent loss of billable usage when an unacceptable Kimi Chat reply has null content. Risk is high because a mistaken refusal or accounting path can undercharge or expose response data.

## Acceptance criteria

1. **Given** a documented-shape synthetic Kimi `length` response with null content, exact valid model receipt and valid input/output usage, **when** the driver receives it, **then** retain the validated billed usage through host accounting exactly once while returning a typed malformed/refused outcome, not successful text; never substitute reasoning content as an answer (R1).
2. **Given** invalid/missing usage or mismatched returned model, **when** the reply is vetted, **then** refuse without fabricating usage or publishing a result; preserve existing reservation semantics. Cover empty string, absent content, non-length stop, and ordinary valid Kimi and OpenAI Chat replies without broadening their accepted shapes.
3. **Given** invalid request intent on any driver, fixture or cassette replay path, **when** called, **then** `prepare -> check_intent -> reserve` holds and counting transports show zero sends. Budget spies reach the driver's actual refusal, including credential-fingerprint collision controls.
4. **Given** committed vendor before-goldens, **when** tested after the change, **then** every default wire body is byte-identical; before-goldens were committed first and SHA-256 pinned. New synthetics are labeled as such; cassettes and Spirit archives are byte-identical. New variants, if any, are searched across all consumers, with zero kernel arms; live evaluations report observed provenance, refuse unservable configurations before paid steps, and retain all shipped pins.

## Boundaries

No vendor-validity claim for null content, no new dependency/feature/WIT/CI or paid call. Kernel delta forecast and required measured delta zero; stop with exact reason if kernel source must change. Preserve raw artifact bytes and secrecy; diagnostics/comments contain no ticket chronology, ids, credentials, untrusted values or artifact bytes. Size M; high-risk extra check: exercise actual budget reconciliation with a counting host, not only the parser.

## Verification

```sh
cargo test --locked --offline -p maos-providers --lib kimi_refused_usage
cargo test --locked --offline -p maos-providers --lib
cargo test --locked --offline -p maos-providers
cargo test --locked --offline -p maos-bin --test operator_plane_24 kimi_refused_usage
cargo test --locked --offline -p maos-bin --test continuation_isolation_s8 forced_fingerprint_collision
cargo test --locked --offline -p maos-bin
cargo run --locked --offline -p xtask -- check-kernel-baseline
```
The new named filter must include a host-visible accounting witness and execute at least one test; unfiltered commands must also execute tests. Plant a red for each new test's fix; record counts and compare all touched-crate suites with their pre-change baseline, including the known reds/flakes in the parent. Add all additional touched-crate suite commands to this section and the entry's `verify` before building.

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-35-reasoning-adapter-residuals/epic-35-reasoning-adapter-residuals.md`, R1 and Constraints.
- source — `_bmad-output/initiative-maos/tickets/epic-33-provider-dialects/tickets/story-kimi-reasoning-is-requested-on-chat-plan.md`, deferred and review triage.

## Notes

| Decision | Ruling | Rationale |
|---|---|---|
| D1 | Refuse null content but retain validated usage. | Vendor support is not established; accounting is still due for a received billable reply. |

HEAD code: `crates/maos-providers/src/openai.rs:768-792` reads content before usage; primary file `openai.rs`, plus accounting integration tests.
