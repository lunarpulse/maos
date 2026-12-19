---
id: 1
type: story
title: "Operators can record verifiable bounded vendor exchanges"
parent: epic-36-vendor-captures-and-system-prompt-evidence
covers: ["R1"]
after: []
refined: true
hitl: false
risk: high
review: deep
done_checkpoint: false
---
# Operators can record verifiable bounded vendor exchanges

## Description
Provide an explicitly operator-run recorder and offline verifier for the four vendor paths. High risk: misconfiguration could spend money, leak secrets, or promote false evidence.

## Acceptance criteria
1. **Given** no explicitly supplied key-variable name, missing/empty key, vendor/model selection, positive USD cap, or valid priced request/token ceiling, **when** capture is requested, **then** refuse before any network call or reservation. Never discover a key implicitly; never print or persist it. Offline tests cover each refusal and a sendable control (R1).
2. **Given** a cap, **when** any attempt including retries and continuation is about to send, **then** bound cumulative worst-case cost using explicit current per-model input/output pricing, limits, all calls and applicable vendor charges; refuse before sending if the next liability can exceed the cap. Disable automatic retries unless individually budgeted; fail closed on unknown price, unbounded token use or charges. Record estimated maximum and observed usage/cost separately; actual vendor billing may differ. No live invocation in CI.
3. **Given** a live response, **when** recording, **then** produce a versioned schema containing sanitized exact request/response bodies for each leg, endpoint/version/model, status, selected safe response headers and request IDs, UTC timestamps, capture-tool revision, scenario, per-leg usage and ordered digest chain, and a separate trusted anchor retained by the operator. Sanitize authorization headers, keys, account/org/project IDs and other sensitive material before persistence, including errors and logs; use harmless operator-provided prompt/tool data. Preserve signature and signed artifact bytes required by replay; if safe sanitization cannot retain valid artifacts, refuse promotion and do not write unsafe data.
4. **Given** an offline fixture, **when** verified, **then** reject synthetic labels, missing required provenance, mismatched trusted anchor, changed bytes, broken chain, missing request/response legs and missing review attestation. Exercise a synthetic fixture, tampered bytes, forged or missing anchor and missing reviewer; show controls accepted only after the operator's separately protected anchor and review. Hashes and headers do not authenticate a vendor or detect a capable forger; acceptance also requires named independent human review of origin and privacy, not a claim of cryptographic proof.
5. **Given** local fake transports, **when** exercising every vendor scenario and verifier, **then** tests are offline and deterministic, prove zero network/spend on refusals and check sanitization and exact artifact replay. Tool must not be wired into CI; document invocation in its normal user-facing location, including cap limitations and trusted-anchor handling.

## Boundaries and verification
Use an existing xtask or existing bin without dependency changes; no credentials or paid runs by builder. Register focused offline commands in this story and entry before implementation; each must run at least one test. Measure kernel delta zero and run `cargo run --locked --offline -p xtask -- check-kernel-baseline`. Extra high-risk check: independent privacy review of a deliberately secret-bearing fake response and logs.

## References
- Epic — `_bmad-output/initiative-maos/tickets/epic-36-vendor-captures-and-system-prompt-evidence/epic-36-vendor-captures-and-system-prompt-evidence.md`, R1, Constraints, D3–D4.

## Notes
- Measured at filing: `xtask/src/main.rs` is the existing task dispatcher; re-measure touched file line counts and current citations at implementation. Forecast kernel delta 0; stop if impossible.
