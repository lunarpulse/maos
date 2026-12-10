---
type: epic
title: "Residual closure"
parent: initiative-maos
covers: ["R7"]
sources: ["_bmad-output/initiative-maos/initiative-maos.md", "_bmad-output/initiative-maos/tickets/epic-24-multi-operator-control-plane-w9/epic-24-multi-operator-control-plane-w9-retrospective.md", "_bmad-output/initiative-maos/tickets/epic-25-proof-you-can-run-w10/epic-25-proof-you-can-run-w10-retrospective.md", "_bmad-output/initiative-maos/tickets/epic-26-worker-fleet-w11/epic-26-worker-fleet-w11-retrospective.md", "_bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/epic-28-spirit-prompts-and-evaluation-retrospective.md", "_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/epic-27-reasoning-model-adapter.md", "_bmad-output/implementation-artifacts/deferred-work.md"]
companions: ["docs/testing/proof-contract.md"]
after: []
refined: true
risk: high
status: done
---

# Residual closure

Closure (2026-12-10): done by operator standing delegation after a lenient subagent risk check (29.1 DONE-OK, 29.2 DONE-OK, 29.3 DONE-WITH-RISK, 29.4 DONE-WITH-RISK, 29.5 DONE-WITH-RISK, 29.6 DONE-WITH-RISK; no must-fix), at the level of local candidate implementation and recorded local evidence; residuals in the retrospective register are accepted for carry-forward.

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

**Integrated verification:** Candidate `bmad/e29-integration` combines three lanes (29.1/29.3, 29.2/29.4, 29.6) merged onto the Epic 28 base, plus the 29.5 fix round of 22 findings across two worktrees. `cargo check --workspace --all-targets` was clean; five feature shapes compiled: `--no-default-features --features air-gap`, `--no-default-features`, `--features network`, `--no-default-features --features network,wasm-host`, and default. Seven xtask gates passed; kernel tokei remained 22,919 (alarm 23,000; headroom 81). `cargo test -p maos-bin --test residual_closure_29` passed 41 tests after the 29.6 standing-row witness. `cargo test --workspace --exclude maos-bin` was green without failures; the four Epic-23-origin reds fixed were `manifest_refusal_wire_23_7` denial, `fr4_classifier_16_2`, the xtask rotation roster and `container_packaging_22_3`.

`cargo test -p maos-bin --no-fail-fast` was red on environment-bound `spawned_scope_17_3c` (7) and `wasm_skill_authoring_20_8` (1), plus a deterministic integration failure, `bounded_postures_2b::cross_host_nonce_path_cannot_inherit_the_loopback_zero_sentinel`: its source-window oracle broke when 29.5 B2/B3 moved loopback `prepare_outbound` into `route_staged`. Repointing the oracle to the new seam passed 8/8. Hosted CI was not run; no paid/live execution. No integrated revision SHA was supplied.

## Description

The operator's 2026-12-10 ruling selects five local follow-ups from the E24–E28 records and a sixth for the air-gap build regression found at integration. This epic changes neither those epics’ acceptance decisions nor their release conditions.

## Outcome

Recorded E24–E28 residuals are closed or explicitly re-owned with evidence.

## Requirements

R1 (parent R7; 29.1): The collector accepts a real-path Ollama receipt only when exactly one valid response field identifies that exchange.

R2 (parent R7; 29.2): The frozen evaluation packet and Butler floor records have portable provenance; consumers accept the new digests and reject stale or altered bytes.

R3 (parent R7; 29.3): Accepted Worker attempts remain attributable across a daemon crash. Trusted per-Worker model bindings price known usage without charging an operator budget twice.

R4 (parent R7; 29.4): The standing verification set includes the Worker journey and the filed hermetic exits. Four inherited reds have targeted passing witnesses; two substrate-bound failures remain explicitly documented.

R5 (parent R7; 29.5): Independent reviewers from a different model family give each outstanding correction delta a blocking-class verdict on the final candidate. Any unresolved finding has an owner, trigger and evidence.

R6 (parent R7; 29.6): The documented host build shapes compile without weakening local authorization, audit or purge safeguards. The standing verification set distinguishes compile controls from the bootable enterprise posture.

## Constraints

- Local, hermetic, no spend. No model/provider execution, hosted CI, signed-host provisioning, release or promotion. A loopback HTTP fixture is not a provider run.
- No new dependencies, features, WIT surfaces or xtask gates. Reuse existing proof contracts; keep private material and machine/session locators out of tracked evidence.
- No kernel changes. ADR-069 baseline 22,919 tokei, alarm 23,000, envelope 24,000. If a story unexpectedly requires kernel work, stop that part and record a D-row with non-kernel alternatives for a ruling; do not prototype it or raise the alarm threshold.

## Done when

- Each story's criteria hold with independent review; evidence names the exact revision and separates hermetic results, environment skips and unrun live work.
- On the integrated candidate, both no-network controls compile and refuse `run` as documented. The 23.6 posture suite executes in both bootable posture profiles; the standing set reproduces these distinct checks.
- `cargo test -p maos-bin --test residual_closure_29` passes locally. 29.4 owns the thin root `crates/maos-bin/tests/residual_closure_29.rs` and its `residual_closure_29/verification_set.rs` module. 29.1–29.3 add their own module files under `crates/maos-bin/tests/residual_closure_29/`; add the root's `mod` lines at integration. The cases cover collector receipt cardinality, re-frozen packet integrity, crash/price/budget accounting and verification-set coverage. Exercise real consumers or reuse factored witnesses, not nested Cargo invocations or copies of historical green logs.
- The retrospective is held as a refinement session: reconcile the original residual registers against checks and review verdicts, and retain an owner, trigger, next action and evidence in deferred work for every unclosed item. Re-ownership is not proof of a fix.

## Boundaries

- No live/paid evaluation, new labeling, floor calibration, signed-T3/XFS proof, release-hold clearance, or substitute for an authorized hosted run.
- E26's left-out items remain out: vendor KMS, additional Worker CLI adapters, admission evaluation, graphical console, non-loopback operator door and messaging gateways.
- Keep 25.1 probe pin/asset packaging (before shipping) and error-text classification of an absent lock (classification hardening) open. Keep 26.2 receiver replay, pre-send evidence and emitter mapping open for restart hardening, crash-consistency work and multi-host configuration respectively. Keep 26.4 mount/cleanup races, unproven mount checks and protected-ref provisioning open for filesystem hardening, suitable bind-mount fixtures and hostile-PR use respectively. Retain their register triggers in deferred work; reviewing a delta does not implement these items. Other unselected retrospective rows retain their owners and triggers.

## Preflight

E24–E26 are done. E27 remains in progress with two filed slices done. E28 is in progress: 28.1 and 28.2 done, 28.3 built, 28.4 blocked. Their existing packet, collector and correction deltas are inputs, not a dependency on E27/E28 closure. In particular, the blocked 28.4 acceptance and any paid authorization do not gate a local correction. 29.4 can start independently. Historical deltas for 29.5 can be inspected immediately; the final verdict needs the integrated 29.1–29.4 and 29.6 tree.

## Stories and review

The six stories have refined acceptance criteria and build plans. 29.1–29.4 and 29.6 have no story predecessors; 29.5 follows all five for the final integrated verdict. The already-landed 28.1 protocol correction is review input, not an additional story predecessor.

| Story | Plan | Review |
|---|---|---|
| 29.1 Ollama receipt cardinality | [Plan](tickets/story-ollama-receipt-cardinality-plan.md) | Full |
| 29.2 Frozen packet hygiene | [Plan](tickets/story-frozen-packet-hygiene-plan.md) | Light |
| 29.3 Worker egress metering residuals | [Plan](tickets/story-worker-egress-metering-residuals-plan.md) | Full |
| 29.4 Verification set and known reds | [Plan](tickets/story-verification-set-and-known-reds-plan.md) | Full |
| 29.6 Air-gap build repair | [Plan](tickets/story-air-gap-build-repair-plan.md) | Full: local authorization and audit cross feature boundaries. |
| 29.5 Round two re-review | [Plan](tickets/story-round-two-re-review-plan.md) | Per matrix: Light for the ten scoped historical correction rows, Full for integrated 28.4 transport context; recompute for integrated changes and fixes. Different-family review is required even for Light. |

## Decisions (ruled 2026-12-10, standing operator rule: as recommended)

| ID | Ruling |
|---|---|
| D29-01 | Use existing bounded `TimedHttp` for the collector's Ollama driver only, retaining the exact loopback restriction; do not change kernel HTTP selection or add a receipt-only transport. |
| D29-02 | Deliberately re-freeze only affected basis references and re-pin strict consumers, preserving other bytes. |
| D29-02a | Keep immutable pre-change Git objects reachable and hash-verifiable for custody, with no active caller or dual-hash acceptance. |
| D29-02b | Use basenames, retaining the outside-Git qualification and three distinct floor evidence role/hash pairs. |
| D-29-3-01 | Use a pending table in the existing SQLite transparency/cost journal; wait for a durable commit before each potentially paid dispatch, accepting one extra synchronous WAL commit / fsync barrier. |
| D-29-3-02 | Use an optional daemon-owned model map keyed by admitted host grant identity and configured provider; snapshot the binding for the Worker on spawn. |
| D29-03 / D29.4-01–02 | Add a tested runnable block to the tracked proof contract; 29.4 creates the single shared exit root and inventory test, with sibling stories contributing consumer cases. No new gate. |
| D29.4-03 | Fix shared denial lifetime so the cohort permit is released before the denied journal append, preserving positive effects. |
| D29.4-04 | Relocate the exact measured writer identity rather than adding an entry or widening classification. |
| D29.4-05 | Enrol all seven missing rotation tests in the existing semantic legs. |
| D29.4-06 | Enforce conditional A2A-only exposure rather than banning the opt-in peer port or exempting the chart. |
| D29.4-07 | Document exact environmental failure signatures, host requirements and rerun triggers; do not blanket-skip the binaries. |
| D-29.5-01 | Review one integrated candidate after 29.1–29.4 and 29.6; historical inspection may be provisional if delayed. Triage all ten verdicts together, apply at most one eligible fix round, and independently check only that fix delta once. |

The linked story plans contain the options, evidence, implementation boundaries and falsification criteria for these rulings.

## References

- parent — `_bmad-output/initiative-maos/initiative-maos.md`.
- retrospective — `_bmad-output/initiative-maos/tickets/epic-24-multi-operator-control-plane-w9/epic-24-multi-operator-control-plane-w9-retrospective.md`.
- retrospective — `_bmad-output/initiative-maos/tickets/epic-25-proof-you-can-run-w10/epic-25-proof-you-can-run-w10-retrospective.md`.
- retrospective — `_bmad-output/initiative-maos/tickets/epic-26-worker-fleet-w11/epic-26-worker-fleet-w11-retrospective.md`.
- retrospective — `_bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/epic-28-spirit-prompts-and-evaluation-retrospective.md`.
- filed exits — `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/epic-27-reasoning-model-adapter.md`.
- deferred register — `_bmad-output/implementation-artifacts/deferred-work.md`.
- proof contract — `docs/testing/proof-contract.md`.
- corrected citation anchors at `b428daae` — 29.1 factory `crates/maos-bin/src/spirit_eval/collect.rs:79–110,128–154`, selector `crates/maos-secrets/src/timed_http.rs:125–147,821–839`; 29.3 open residuals `_bmad-output/implementation-artifacts/deferred-work.md:1819–1820`; 29.4 denial sample `crates/maos-a2a-core/tests/manifest_refusal_wire_23_7.rs:492–494,515–519` and chart assertions `xtask/tests/container_packaging_22_3.rs:199–232`. See the respective plans for the full reconciliations.
- packet provenance — [29.2 plan](tickets/story-frozen-packet-hygiene-plan.md#exact-packet-ledger-and-binding-inventory-ac12): `ace7efc9…` identifies the r2 v1-template private admission, not the v2 run or corpus; r2 and r3 used the original Orchestrator packet.

## Notes

- Forecast at `b428daae`: +0 kernel lines (+0.000 kLOC) for each story and the epic; 81 lines to the alarm. Method: inspect collector composition, both HTTP selectors, frozen-input bindings, daemon usage observer, named verification targets and correction plans. No kernel write surface is assigned. At landing measure with `check-kernel-baseline` and `kloc-check --json`; no baseline re-pin or HISTORY change for an unchanged kernel. Any separately ruled pin change uses `scripts/repin.py` and its HISTORY row in the same commit.
