---
title: 'Concurrent Worker fan-out'
type: feature
ticket: 1
created: '2026-12-10'
status: ready-for-dev
baseline_revision: '8233ef9d5647ccb2a9fb25ecbce6c74b166c1deb'
route: full
route_source: auto
risk: high
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
context: []
---

# 26.1 — Concurrent Worker fan-out

[Leaf AC1–AC3](story-concurrent-worker-fanout.md#requirements) implement [Epic 26 R1](../epic-26-worker-fleet-w11.md#requirements), NFR-Perf-8. `after = ["epic-25-proof-you-can-run-w10"]` stays on the entry and leaf. Dispatch after recorded E25 closure under the local-evidence ruling; an unprovisioned no-skip T3 witness is a residual to revisit on a provisioned host, neither a new prerequisite nor a pass. This story **creates** the epic's one hermetic exit in AC1. Coordinate other fleet stories' additions to it; do not invent a sibling dependency or claim a pass on an absent target. Reconciliation, egress metering and workspace caps belong to 26.2–26.4 respectively.

## Re-measurement at the baseline

| Historical cite or claim | Current evidence (source inspection, not a test result) |
|---|---|
| Archived W11 epic §26-1, `main.rs:5661` → intermediate `:5977` | → `crates/maos-bin/src/main.rs:6479–6500`, synchronous supervised topology Worker inside `block_in_place`. Not the standalone manifest arm. |
| `crates/maos-bin/src/worker_cli.rs:943–944` | Unchanged: supported fixture name; `:926–934` selects `FixtureCli`. Real executable: `spirits/worker/src/bin/worker-cli-fixture.rs`; deterministic terminal output, no agent account. |
| No parallel CLI option or fleet target | `crates/maos-bin/src/worker_spawn.rs:55–131` has `--epic` but not `--parallel`; `crates/maos-journey-test/tests/journey_fleet.rs` absent and its Cargo manifest names no such target. `journey_j1.rs` and `tests/support/binaries.rs` in that package show the real-command harness and fresh-binary resolver. |
| File order and FR21 | `spirits/orchestrator/src/epic.rs:31–42,101` binds ordinal, heading and verbatim text, no independence field. `crates/maos-bin/src/orchestrator_root.rs:272–324` splits before dispatch and refuses cross-host epics. `main.rs:5922–5923,6263–6288,6593–6616` uses one cursor and prior, typed follow-up, durable distillate and completion. Parallelizing that loop unchanged would misattribute work. |
| Contract sources | `_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-26-worker-fleet-w11.md:38–45` (unchanged ACs); `archive-v6/implementation-artifacts/sprint-status.yaml:476` in that initiative (historical tracker only). |

## Decision

| ID / question | Options and evidence | Ruling |
|---|---|---|
| D-26-1-01 — how is independence declared? | **A (recommended):** explicit root-only marker on each independent section; otherwise the predecessor is the immediately preceding ordinal. **B:** introduce explicit predecessor ordinal/root notation with reference validation. The existing splitter has only file order; AC3 requires retaining the previous distillate, not a general dependency graph. | **A**, operator standing “as recommended”, 2026-12-10. Only marked roots can break the chain; a dependent waits for its actual predecessor. |

## Implementation tasks

1. **Declare and parse (AC1, AC3).** Add positive `--parallel N` to the production topology `run --epic` path, default 1; reject missing, duplicate, zero, out-of-range or unsupported combinations before spawning. Document one literal root marker in the epic format with a mixed example. Recognize it only at the declaration site, never from prose or fenced examples. Preserve ordinal-to-host-entry binding, goal bytes, parser diagnostics, serial order and existing cross-host refusal. No inference of independence from distinct hosts, principals or prompts.
2. **Bound the real Worker lifetime (AC1–AC3).** Schedule only ready sections, tie-break by file order, hold a slot from admission through terminal handling. Capture section ordinal, entry, unique delegation/task IDs, admitted subject and predecessor reference per attempt; do not share mutable per-run cursors, replica-arm state, mailboxes or scratch workspaces as though one Worker owned the fleet. `delegation.rs:58,394–395` uses a fixed receiver: demultiplex by the actual assignment before admit; an address string is not a Worker identity. Continue through the existing governed dispatch, supervised CLI completion and distillate writer. Index committed predecessor results by ordinal, not by completion order; dependents require the exact FR21 ref from that predecessor. Refuse ambiguous/missing state rather than issuing a root assignment. On halt, interruption or failure stop further affected admissions, drain/join in-flight work and preserve typed terminal/refusal evidence; no detached children, new retry protocol or claims about restart recovery.
3. **Keep actor and budget boundaries (all ACs).** Bind each operation to its originating Spirit and authenticated principal/target: 24.1 grants are not transferable between slots; 24.5 policy must distinguish operator and Spirit; 24.6 reservations/settlements retain their actual owner and cannot be reused by siblings. Reuse `worker_spawn.rs:474–550,576–596` issuance and attribution; join durable dispatch, authorization, debit/release where applicable, and terminal evidence by actual identity and task. Never log credentials. Exercise these paths with controlled subjects and budget policy, not synthesized production door credentials. The E25 preflight records a human-only demonstrated door producer, no provisioned production operator attribute allowlist, no ledger/frame reconciliation, and an honest-provider overshoot assumption; concurrent scheduling does not close any of them.
4. **AC1 creates `crates/maos-journey-test/tests/journey_fleet.rs`.** Use the real `maos run` parser and topology, isolated temp home, fixture CLI executable selected by `worker_cli.rs`, deterministic local inputs and no provider keys, paid calls or network services. Reuse the fresh binary resolver and bounded waits; do not silently skip missing prerequisites or substitute an in-memory scheduler. Observe actual live Worker lifetimes using start/terminal events or a fixture handshake; never infer overlap from enqueue counts or wall time. Collect ledger/frame evidence independently of the scheduler's success summary. No new crate dependencies, features, WIT changes, xtask gates or kernel edits.

## Verification and planted failures

Build-time commands from the repository root: `cargo build -p maos-bin -p maos-cli` and `cargo build -p worker --bin worker-cli-fixture`. For each proposed witness below, run `cargo test -p maos-journey-test --test journey_fleet <witness> -- --exact --nocapture`; require the named test actually ran. Batch the six independent plants once against the unplanted reference; record each intentional red assertion and its restored green, never land a plant.

| Witness | Observable assertion | Plant expected to turn it red |
|---|---|---|
| `bounded_and_serial` (AC1) | More roots than slots, N=2: actual peak exactly 2, never 3; N=1 and omitted flag: peak 1 and original ordinal order. | Serialize every run regardless of N. |
| `fifty_complete_once` (AC2) | N=50, 50 distinct fixture tasks. Join the expected IDs to actual durable terminal rows and distinct completed assignments: no missing, duplicate or foreign IDs. Record elapsed time and workload in evidence, no timing bound for acceptance. | Drop one ready root before launch. |
| `dependent_receives_its_predecessor` (AC3) | Force out-of-order independent finishes; read the dependent's received ref and match its digest-frame ID and producing subject to its predecessor's committed distillate, distinct from the sibling's. No early launch or raw stdout substitution. | Replace the predecessor lookup with the last completed root. |
| `overlap_respects_actor` (named extra: authority) | Overlap differently authorized subjects; the permitted effect occurs once and the denied one never occurs. Durable records name the right principal, target and Spirit, including denial. | Reuse the permitted sibling's authorization context. |
| `overlap_charges_owner` (named extra: budget) | Distinct limits and reservations, one denied/exhausted: compare balances and durable owner IDs; no spending, releasing or crediting against a sibling. | Route the second reservation to the first subject's budget. |
| `failure_stops_dependents` (named extra: fail closed) | When predecessor completion lacks a usable distillate, its dependent never reaches a Worker; run reports failure/typed stop and accounts for already started Workers. | Treat a missing required prior as an independent root. |

**One epic exit:** `cargo test -p maos-journey-test --test journey_fleet` without filters, skips or ignored witnesses. Run `cargo test -p maos-bin --no-fail-fast` once per story; compare failed test identities to the known reds in `spawned_scope_17_3c` and `wasm_skill_authoring_20_8`, not just counts. `maos-a2a-core`'s separate known red is `manifest_refusal_wire_23_7::denial_releases_the_shared_gate_before_the_slow_rejected_journal_append`; no blanket exemption. Any new regression is evidence, not a known red.

## Review, KLOC and landing

- Two build lanes maximum: production parser/dispatch and fixture/journey witnesses; coordinate shared production and exit files across E26. **Projected review tier: Light by path**, because the planned maos-bin, Spirit and journey files match none of `docs/testing/trust-boundary-paths.txt`. Reclassify **Full** if actual diff touches a listed path. One different-family review; at most two correction rounds. Blocking classes only: unauthorized effect/read; wrong or missing actor in durable evidence; secret in response/log/row; fail-open unknown state; duplicated/lost effect without typed evidence. Record remaining findings, not additional review loops. Stop at `built`; only delegated acceptance can mark `done`.
- **Forecast, not measurement of a prototype.** Read the parser, dispatch loop, fixture adapter and journey harness above; compared with the production-only `xtask/src/kloc_check.rs` tokei exclusions. `maos-bin` 64,804 → ~64,984–65,154 (+180–350 net; parsing, slot ownership, completion correlation). Orchestrator parser +10–35 source LOC, excluded under `spirits`; new fleet tests excluded under `tests`, so `maos-journey-test` production 2,050 → 2,050. Counted aggregate forecast +180–350; no new dependencies or gated nonkernel ceiling.
- **Kernel forecast +0:** 22,919 → 22,919 tokei, 81 lines below 23,000 alarm (24,000 ceiling); distinct physical pin 29,326. Do not prototype or widen kernel scope. At landing run the existing `xtask check-kernel-baseline --json` and `xtask kloc-check --json` and record measured deltas. With a clean kernel pin, no repin is due. If the landing base moved, remeasure; any actual pin change is repinned with `scripts/repin.py`, bound to a fresh 25.1 I9 scan/manifest, with the old→new HISTORY row in that same commit. Do not spend the headroom on this story.
