---
title: 'Worker egress usage metering'
type: feature
ticket: 3
created: '2026-12-09'
status: ready-for-dev
baseline_revision: '8233ef9d5647ccb2a9fb25ecbce6c74b166c1deb'
route: full
route_source: auto
risk: medium
review: full
review_source: auto
lenses_ran: []
review_loop_iteration: 0
context: []
---

## Intent

For each provider inference attempt dispatched by an authenticated Worker through its egress proxy, account for the returned usage against that Worker, or record **unknown**. [Story AC1](story-worker-egress-usage-metering.md#requirements) covers [E26 R3](../epic-26-worker-fleet-w11.md#requirements) and only the Worker-metering clause of `_bmad-output/planning-artifacts/prd/functional-requirements.md:120` (FR73).

**Ordering.** Use 26.1's `journey_fleet` target, not a parallel exit. E25 is accepted locally by delegation; no no-skip offline exit was demonstrated on this host (revisit when a provisioned confined T3 host exists). [27.2 — provider usage](../../epic-27-reasoning-model-adapter/tickets/story-provider-usage-fixes-plan.md) is locally done: its canned transport establishes usage-count semantics, not billed totals or invoice reconciliation.

## Boundaries & Constraints

- Meter actual provider attempts, not requests refused before dispatch; do not bill a health check or a second time for the final SSE event. Use 27.2's provider-validated input and inclusive billed output token counts, not a byte estimate, thought-token double count, CLI self-report or a dollar field. Keep known zero distinct from missing, invalid, overflowing, unsupported or interrupted usage. An unknown amount must remain visible in the report without entering known totals as zero.
- Keep Worker authentication, destination allowlisting, bounded streaming/backpressure and refusal journaling intact. The daemon supplies the PID and any task/principal binding; neither the response body nor the Worker selects an actor. Do not record payload excerpts, headers, URLs with secrets, Worker tokens or vendor credentials. No new dependency, Cargo feature, WIT change, kernel change, xtask gate or Worker CLI adapter.
- [ADR-046](../../../../../docs/adr/ADR-046-cost-attribution-and-reconciliation.md), §§0–6 and 24.6 amendment: price raw dimensions at read time. Do not reconcile cost frames against the 24.6 reservation ledger, add a second debit, or claim budget enforcement for CLI egress. The bound `(C + K) × M` covers guarded, priced driver attempts only and assumes the provider honors its output ceiling; a failed or crashed guarded attempt is not a refund. No new claim about bills, principal-level invoices or provider-side enforcement.

## Tasks & Acceptance

1. **Apply the ruled observation boundary.** Trace the real fixture CLI → per-Worker proxy → upstream → report for both supported CLI adapters. Document formats actually observable there, including compressed/unsupported content, fragmented JSON or SSE and interrupted streams; do not infer semantic visibility from readable bytes. Preserve forwarding without wholesale response buffering, decoding secrets into logs, or issuing an extra provider request.
2. **Bind and confirm one metering outcome per dispatched inference attempt.** Pass only the validated usage or a typed unknown through the daemon accounting sink, with identity bound at proxy creation. Carry the same Worker PID in the frame envelope and payload; preserve authoritative task/identity provenance, or mark it unavailable rather than substituting the orchestrator. Inspect every return after upstream dispatch, including disconnect after headers and journal failure: no silently lost or duplicated outcome, no retry of a paid call to repair accounting. Refuse to report successful accounting on an unconfirmed write; expose typed failure evidence without embedding response content.
3. **Make the row readable.** Extend the existing raw cost-frame writer/reader path outside the kernel, backward-compatibly. An explicit usage-unknown marker must be distinguishable from unknown *principal confidence*, a decode warning, empty dimensions priced at zero, and a missing row. Preserve existing known-frame reads and money-at-read-time behavior. Amend ADR-046 next to the 24.6 amendment to describe the ruled observation point, actor, unknown semantics and enforcement limits. On verified landing, close only the live deferred-work item (“Worker CLI spend through the egress proxy does not produce cost frames.”) with AC1 evidence and update any operator-facing exclusion of these rows; leave the frozen archive intact.
4. **AC1 (R3/FR73), shared exit.** Run two authenticated fixture Workers against a hermetic provider through the production egress wiring, with distinct counts and fragmented responses. Independently specify expected input/output (including an inclusive billed total) and inspect durable frames **and** the reader output: exactly one outcome per attempt at its own PID, no cross-Worker charge, no second charge in the ledger. With true zero, missing/invalid usage and an interrupted response after dispatch, distinguish known zero from visibly unknown without inventing spend or dropping a row. Include a pre-dispatch refusal with no charge. No paid provider or production credentials.

## Implementation Notes

**Measured at `8233ef9d56` (old → current):**

| Historical reference | Current evidence and implication |
|---|---|
| Archived E26 §26-3 / tracker cited live deferred-work `:1518` | `_bmad-output/implementation-artifacts/deferred-work.md:1519`, still open; frozen copy `_bmad-output/initiative-maos/archive-v6/implementation-artifacts/deferred-work.md:1543`. Original AC1 is in archived E26 lines 54–59; no new AC. |
| `crates/maos-egress/src/proxy.rs` at `1a57035e`; body visibility inferred | `crates/maos-egress/src/proxy.rs:825–916` reads the upstream response, writes success headers and forwards body chunks without usage emission; `crates/maos-egress/src/upstream.rs:377–439` reads the transfer-framed body. Access to bytes is observed; a complete or recognized provider usage object is not guaranteed. |
| Generic “Worker pid” | `crates/maos-bin/src/egress.rs:139–157` binds allowlist, scoped token, PID and credential at spawn; `:330–353` is a refusal sink, not a usage sink. Do not trust model-generated or caller-supplied identity. |
| “Spend figure” from S2 | `crates/maos-providers/src/provider.rs:352` is a crate-private count validator, not a proxy callback. `crates/maos-providers/tests/usage_s2.rs:76,171–206,345` inspect normalized usage and malformed replies; 27.2 plan lines 9–16 delimit the evidence. Reuse the applicable normalization inside existing crate edges. |
| “Cost frame” / “unknown” | `crates/maos-domain/src/cost.rs:86–132` records raw dimensions, identity and optional task. `crates/maos-cli/src/subcommands.rs:5541–5586` checks identity and defaults absent dimensions to zero; omitting both dimensions alone does not implement AC1. |
| 24.6 budgets | `crates/maos-bin/src/budget_control.rs:183,266,283,305`, `budget_policy.rs:67,233` and `budget_deny.rs:56` cover admission, settlement, pricing and publication; `crates/maos-iac/src/adapter/transparency_log/budget_ledger.rs:231–263` settles unknowns and reads conservative spend separately. ADR-046 lines 121–158 delimit the claim. |

| D-row | Options | Recommendation and evidence | Operator ruling |
|---|---|---|---|
| D-26-3-01 — where may the daemon inspect returned usage? | **A:** allow a bounded, format-aware observer on the existing authenticated egress response stream, retaining only normalized usage; unsupported, incomplete or opaque replies become unknown. **B:** restrict the proxy to forwarding and correlate an existing trusted provider-side normalized result with that exact Worker attempt; otherwise unknown. | **A.** The real loop already sees forwarded bytes; B has no demonstrated trusted callback for Worker CLI traffic (27.2 is a separate driver path). Require a known-usage witness for acceptance; all-unknown is not closure. Neither option permits a second TLS interception layer, unbounded response capture or a Worker-supplied spend number. | **A, ruled 2026-12-10** under the standing “as recommended” instruction. Record unreadable usage as unknown, never zero. |

**Forecast [INFERENCE], method:** reading the forwarding loop, provider validation, daemon journal sink, raw frame and report reader above locates all planned work outside `maos-kernel-core`. Production +0.20–0.45 kloc (observer, sink and reader); tests +0.12–0.25 kloc (split-response, actor, unknown and failure fixtures). Kernel +0 tokei: 22,919 → 22,919; 81 below alarm 23,000, 1,081 below envelope 24,000. At landing measure `check-kernel-baseline --json` and `kloc-check --json`; if a governed pin changes, rebind the 25.1 I9 evidence, run `scripts/repin.py`, and record the HISTORY row in the same commit. No kernel prototype or budget ruling.

## Verification

- Epic's sole hermetic exit: `cargo test -p maos-journey-test --test journey_fleet` after 26.1 creates it. Retain the independent expected counts, both PIDs and sanitized results, not provider bodies. Targeted S2 regression: `cargo test -p maos-providers --test usage_s2`.
- One plant batch (5 of cap 8), independently attributable with reached-red and restored-green receipts: **AC1:** suppress the known frame (cardinality fails); **actor:** charge the other Worker (per-PID facts fail); **unknown:** coerce unreadable to known zero (unknown-row assertion fails); **duplicate:** emit again at EOF after the terminal usage event (cardinality fails); **credential:** introduce a synthetic credential sentinel into metering diagnostics (sanitized-output assertion fails). Use inert fixture data only; restore every plant before acceptance.
- Full review because the proxy handles credentials: one different-family reviewer, at most two correction rounds, blocking only for unauthorized effect/read, missing/wrong durable actor, secret in response/log/row, fail-open unknown state, or duplicated/lost effect without typed evidence. Use at most two implementation lanes; coordinate the shared journey with its owner.
- One full `cargo test -p maos-bin --no-fail-fast` per story, diff against known reds `spawned_scope_17_3c` and `wasm_skill_authoring_20_8`. The separate `maos-a2a-core` known red is `manifest_refusal_wire_23_7::denial_releases_the_shared_gate_before_the_slow_rejected_journal_append`; it does not excuse a new failure. Record the landing revision, actual results and residuals. Stop at `built`; delegated `done` is a separate operator decision.
