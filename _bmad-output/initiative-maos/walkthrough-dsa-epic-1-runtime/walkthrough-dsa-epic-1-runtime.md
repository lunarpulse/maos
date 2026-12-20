# Walkthrough: DSA Epic 1 — Governed workflow runtime

Target: [Epic 1](../initiative-dsa/tickets/epic-governed-workflow-runtime/epic-governed-workflow-runtime.md) of `initiative-dsa` (tickets 1.1–1.5, all done).
Scope: high level. What was built and how to use it. Nothing is committed by this review.
Note: the local checkout has not pulled PR #75, so ticket 1.5 code is on `origin/main` (merge `198962d5`), not in the linked `workflow.rs`.

Current block: **Block 1 — Intent** (in progress)

- [ ] **Block 1 — Intent** (current, not yet accepted)
- [ ] **Block 2 — Broad strokes**
- [ ] **Block 3 — Slice: approve and run locally (1.1)**
- [ ] **Block 4 — Slice: compare before activating (1.2)**
- [ ] **Block 5 — Slice: bounded live inference (1.3)**
- [ ] **Block 6 — Slice: late answers and the call token (1.4, 1.5)**
- [ ] **Block 7 — Periphery**

---

## Block 1 — Intent

Source: the [Epic 1 ticket](../initiative-dsa/tickets/epic-governed-workflow-runtime/epic-governed-workflow-runtime.md), quoted verbatim.

> **Description:** Adopt the merged proof of local TOML workflow authoring, governed evidence handoff, and read-only candidate evaluation.
>
> **Outcome:** An operator can plan and approve a local workflow, exercise typed handoff with strict replay, and measure an unapplied candidate using explicitly bounded live inference.

Boundaries: single-host CLI, catalog-backed agents, no external effects, no kernel or ABI expansion.

## Block 2 — Broad strokes

Open these in order to see the mechanism:

1. [`examples/workflows/invoice-evidence.toml`](../../examples/workflows/invoice-evidence.toml) — a business-authored graph: two steps, routes by outcome.
2. [`examples/workflows/catalog.toml`](../../examples/workflows/catalog.toml) — the operator's catalog: which agents exist, their schemas, pinned provider and model.
3. [`plan`](../../crates/maos-bin/src/workflow.rs) at line 130 and [`apply`](../../crates/maos-bin/src/workflow.rs) at line 578 — resolve the graph and approve it by digest.
4. [`GovernedInference`](../../crates/maos-bin/src/workflow.rs) at line 713 — the only path to a model, through capability tokens.
5. [`examples/workflows/README.md`](../../examples/workflows/README.md) — operator guide with runnable commands.

## Block 3 — Slice: approve and run locally (1.1)

Mechanism: `plan` writes a plan file with a digest; `apply` re-checks the catalog and activates the revision only when the digest matches; `run` and `eval` bind the active revision. Handoffs between steps are typed and audited.
Ticket: [1.1](../initiative-dsa/tickets/epic-governed-workflow-runtime/tickets/story-approve-local-topologies.md). Tests: [`workflow_cli.rs`](../../crates/maos-bin/tests/workflow_cli.rs), [`workflow_evidence_cli.rs`](../../crates/maos-bin/tests/workflow_evidence_cli.rs).

## Block 4 — Slice: compare before activating (1.2)

Mechanism: `compare` runs labeled cases against the active baseline and an unapplied candidate and reports both. It never changes the active revision. Labels name the expected outcome and exact typed field values.
Ticket: [1.2](../initiative-dsa/tickets/epic-governed-workflow-runtime/tickets/story-compare-before-activation.md). Examples: [`invoice-evidence-compare-cases.json`](../../examples/workflows/invoice-evidence-compare-cases.json), [`invoice-evidence-reroute.toml`](../../examples/workflows/invoice-evidence-reroute.toml).

## Block 5 — Slice: bounded live inference (1.3)

Mechanism: live mode exists only for `compare`. It needs `MAOS_INFERENCE_MODE=live`, an exact provider and model pin in the catalog, and a positive `MAOS_WORKFLOW_MAX_INFERENCE_CALLS` that is checked before any call. The report carries decision, evidence, abstention, token and latency counts.
Ticket: [1.3](../initiative-dsa/tickets/epic-governed-workflow-runtime/tickets/story-bounded-live-comparison.md). Test harness: [`workflow_live_cli.rs`](../../crates/maos-bin/tests/workflow_live_cli.rs).

## Block 6 — Slice: late answers and the call token (1.4, 1.5)

Mechanism: an inference hook is abandoned after 30 s and counted as an abstention; the comparison waits up to 120 s for the call to settle; the call token lives 150 s so it outlasts the wait. An unsettled call aborts with no report.
1.4 fixed the token lifetime. 1.5 pinned it with tests: a call-timing type, a debug-only shorten-only override file, and a unit test that checks the minted token's lifetime exactly.
Tickets: [1.4](../initiative-dsa/tickets/epic-governed-workflow-runtime/tickets/bug-token-ttl-covers-drain-window.md), [1.5 plan](../initiative-dsa/tickets/epic-governed-workflow-runtime/tickets/story-pin-the-call-token-lifetime-and-drain-bound-with-a-regressio-plan.md). Pre-1.5 constants: [`DRAIN_SECS` and `TOKEN_TTL_SECS`](../../crates/maos-bin/src/workflow.rs) at lines 43–46 in this checkout.

## Block 7 — Periphery

- [Epic closure section](../initiative-dsa/tickets/epic-governed-workflow-runtime/epic-governed-workflow-runtime.md#closure) — requirement-to-evidence map.
- [Retrospective](../initiative-dsa/tickets/epic-governed-workflow-runtime/epic-governed-workflow-runtime-retrospective.md) — findings F1–F4 and closure addendum.
- [Migration record](../initiative-dsa/migration-record.md) — closure crosswalk for 1.1–1.5.
- [`examples/workflows/score_invoice_evidence.py`](../../examples/workflows/score_invoice_evidence.py) — offline scorer, belongs to Epic 2.
