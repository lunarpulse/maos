---
title: 'MCP OAuth client hardening'
type: bugfix
ticket: 1
created: '2026-11-30'
status: draft
baseline_revision: 'e7eeb0f642680c04287806fb7fafda9bbdd93ed0'
route: full
route_source: auto
risk: high
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
context: []
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Problem:** Rev231G2 found bounded-I/O, credential-isolation, freshness and daemon-proof defects. Legacy initialize cannot select typed insufficient-scope from its own response.

**Approach:** Fix the six findings and legacy 403 selection, preserving resource-bound OAuth and proving typed refusal at Butler.

## Boundaries & Constraints

**Always:** Preserve original AC1–AC9 and their proof obligations except AC6g, as amended by later rulings. Keep secrets out of Spirit-visible output, errors, memory and logs; retain fail-closed outbound policy. Independent GPT review is required; Claude is supplementary. Merge only after the v1.1.0 tag. Use deterministic macOS-portable tests; one negative plant at a time, no retry-to-green. Fix defects rather than relabel them. Measure any kernel delta under ADR-069; never assume zero. Historical results apply only to their stated revisions.

**Never:** Implement D-23-1-08 redesign or claim production AC6g: both belong to 23.9. The v6 story closes only after 23.1 and 23.9. Do not replay initialize to obtain another header.

## I/O & Edge-Case Matrix

| Scenario | Input / state | Expected behavior |
|---|---|---|
| Deadline | Plain HTTP peer stops reading | Absolute write deadline returns typed timeout/refusal without credential leakage. |
| Rotation | Response reflects a bearer sent earlier in the invocation | Withhold it with typed reflection; disclose neither generation. |
| Framing | Bearer `1`, JSON-RPC id `1` | Deliver legitimate response; detect actual credential content including escaped JSON, SSE and errors. |
| Freshness | Caller receives a newly acquired generation and it is rejected | Freshness follows that generation; delayed 401s never invalidate newer ones. |
| Initialize | 403 with Bearer `insufficient_scope` challenge | Select typed refusal only from explicit `WWW-Authenticate` evidence in that same response, never unrelated headers or prior responses; no token mint or replay. Successful initialize retains its session ID. |
| Body cap | Secret-bearing response grows, exceeds cap or read fails | No reallocation leaves unwiped secret-bearing storage; retain cap and zeroization on all paths. |

</frozen-after-approval>

## Code Map

- `/home/lunarpulse/dev_ws-e231/crates/maos-secrets/src/http_kms.rs`: `DeadlineSocket` is below TLS only; `TimedHttp::request` and `read_capped` own deadlines and cap.
- `/home/lunarpulse/dev_ws-e231/crates/maos-mcp/src/oauth/mod.rs`: `Lease`, `Cell::invalidate` and `OAuthClient::acquire` own freshness and single-flight.
- `/home/lunarpulse/dev_ws-e231/crates/maos-mcp/src/transport/streamable_http.rs`: `Invocation`, `post_oauth`, `initialize` and `body_reflects` own retries, inspection and legacy state.
- `/home/lunarpulse/dev_ws-e231/crates/maos-domain/src/ports/io_subsystem.rs`: exchange exposes one selected header; preserve policy and same-response integrity if its seam changes.
- `/home/lunarpulse/dev_ws-e231/crates/maos-journey-test/tests/mcp_oauth_23_1.rs`: reuse fixtures, gates, governed delivery and daemon witness.
- Superseded v6 story and evidence: `/home/lunarpulse/dev_ws-bmad-migration/_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client.md` and `/home/lunarpulse/dev_ws-bmad-migration/_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client-evidence/README.md`.

## Tasks & Acceptance

**Execution:**
- [ ] `/home/lunarpulse/dev_ws-e231/crates/maos-secrets/src/http_kms.rs` — enforce plain-HTTP write deadline and avoid secret-bearing buffer reallocations; retain pinned routing and KMS behavior.
- [ ] `/home/lunarpulse/dev_ws-e231/crates/maos-mcp/src/oauth/mod.rs` and `/home/lunarpulse/dev_ws-e231/crates/maos-mcp/src/transport/streamable_http.rs` — fix per-generation freshness and invocation-scoped reflection across rotation; distinguish framing from content.
- [ ] `/home/lunarpulse/dev_ws-e231/crates/maos-domain/src/ports/io_subsystem.rs`, `/home/lunarpulse/dev_ws-e231/crates/maos-domain/src/outbound.rs`, `/home/lunarpulse/dev_ws-e231/crates/maos-secrets/src/http_kms.rs`, `/home/lunarpulse/dev_ws-e231/crates/maos-kernel-core/src/io/mod.rs` and `/home/lunarpulse/dev_ws-e231/crates/maos-mcp/src/transport/streamable_http.rs` — support same-response challenge selection and successful session IDs; migrate affected adapters/callers without weakening policy; measure kernel delta.
- [ ] `/home/lunarpulse/dev_ws-e231/crates/maos-secrets/tests/timed_http_bind_23_1.rs`, `/home/lunarpulse/dev_ws-e231/crates/maos-journey-test/src/lib.rs` and `/home/lunarpulse/dev_ws-e231/crates/maos-journey-test/tests/mcp_oauth_23_1.rs` — test the matrix with controlled interleavings and positive controls; observe typed refusal at the actual daemon's Butler, not just fixture contact or secret-free stderr.
- [ ] `/home/lunarpulse/dev_ws-e231/RELEASE-HOLDS.md` and `/home/lunarpulse/dev_ws-e231/docs/maos.dev/run-maos.md` — complete applicable AC9 claims and instructions without claiming AC6g.
- [ ] `/home/lunarpulse/dev_ws-bmad-migration/_bmad-output/initiative-maos/` — record current-revision proof, independent GPT review, isolated plants and removal, local/hosted/macOS evidence and limitations; preserve historical evidence.

**Acceptance Criteria:**
- Given each matrix case, when exercised through the relevant production path, then its stated outcome holds without credential disclosure on any stated surface.
- Given original AC1–AC9 except AC6g, when their applicable subcriteria and negative plants are exercised, then their observables hold; remove each plant before the next.
- Given a live daemon and a refusal-triggering fixture, when Butler invokes MCP, then typed refusal is observed at Butler without credential disclosure; this is not an AC6g scheduling claim.
- Given unavailable hosted/macOS or integration evidence, when recording results, then identify the missing leg rather than claiming success; retain AC8 pre-verification and one-hosted-round obligations.

## Implementation Notes

## Plan Change Log

## Review Triage Log

## Verification

Run focused tests and callers; every cargo command uses the following environment and offline lock discipline:

- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/mnt/build/cargo-maos-e231 cargo test --locked --offline -p maos-secrets --features http-kms --test timed_http_bind_23_1` — deadline and binding regressions pass.
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/mnt/build/cargo-maos-e231 cargo test --locked --offline -p maos-mcp --features oauth` — OAuth and transport regressions pass.
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/mnt/build/cargo-maos-e231 cargo test --locked --offline -p maos-journey-test --test mcp_oauth_23_1` — journey and real Butler refusal witness pass.
- Perform applicable AC7 compatibility and AC8 build-shape, size, isolated plant, hosted and macOS obligations from the historical story with the same cargo environment and `--locked --offline`; record commands, results, revision and unavailable legs. Keep the one-hosted-round budget; avoid unrelated full suites.
