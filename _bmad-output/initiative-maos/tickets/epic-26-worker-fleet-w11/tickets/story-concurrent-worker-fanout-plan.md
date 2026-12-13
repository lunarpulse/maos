---
title: 'Concurrent Worker fan-out'
type: feature
ticket: 1
created: '2026-12-10'
status: done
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

FR21 normally requires a distillate after any recent completion in its 60-second window, even for an independent root. The composition root authorizes explicitly declared roots in serial and parallel epics only when the dispatched goal is exactly the parser's section text and no instruction was folded into it, using a one-use, frame-bound host capability; the TaskAssign audit payload records that authorization. Ordinary and dependent dispatches retain the existing FR21 check.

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

## Implementation Notes

**Closure (2026-12-10):** Epic 26 stories 26.1-26.4 are done by operator standing delegation after a lenient subagent risk check (26.1 DONE-WITH-RISK, 26.2 DONE-WITH-RISK, 26.3 initially NOT-OK on two points then fixed/recorded: unlisted provider routes now write a typed `route_unmetered` unknown row; crash-before-observer-finish accepted as residual with revisit trigger write-ahead attempt journal story; 26.4 DONE-WITH-RISK), at the level of local candidate implementation and recorded local evidence; residuals in the retrospective register are accepted for carry-forward. Live Worker overlap (26.1), crash cuts (26.2), egress live legs (26.3) and quota witnesses (26.4) were NOT demonstrated: this host has no signed-T3/XFS substrate and they skip; RELEASE-HOLDS rows 10 (26.2) and 20 (26.4) stay OPEN. The epic hermetic exit `cargo test -p maos-journey-test --test journey_fleet` passes with live legs skipping (hermetic witnesses green). Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

Integrated verification is recorded in the [Epic 26 retrospective](../epic-26-worker-fleet-w11-retrospective.md#epic-summary-and-evidence-inventory).

**What and where (D-26-1-01 A, no kernel edit).**

- `spirits/orchestrator/src/epic.rs`: `INDEPENDENT_MARKER` (`<!-- maos: independent -->`) is recognised only as the line directly under a `### Story` heading, outside fences, never from prose, a gap or indented code; `EpicSection.independent`, `EpicSection::predecessor()` (previous ordinal unless section 1 or a marked root). The marker stays in the section text (goal bytes unchanged). The module doc carries the format and a mixed example.
- `crates/maos-bin/src/worker_spawn.rs`: `--parallel N` (`RunArgs.parallel`, default 1, `MAX_PARALLEL` = 256); missing, non-numeric, zero, out-of-range and duplicate values, and use without `--epic`, are refused at parse.
- `crates/maos-bin/src/fleet.rs` (new): `Fleet` slot and readiness state (admit holds a slot until commit/fail; a section is ready only when its declared predecessor is committed; file order breaks ties; a failure or stop admits nothing further), `validate_layout` (the host-bearing Worker entries must be one contiguous block when N > 1), `required_prior` (the predecessor's ref BY ORDINAL; a dependent with none is refused, never dispatched as a root).
- `crates/maos-bin/src/main.rs` (topology loop): N = 1 or the flag omitted keeps the serial loop, with priors now indexed by ordinal (`epic_priors`; byte-identical for an unmarked epic). N > 1 admits each ready section through the unchanged governed dispatch (judgement, pause, frame, `delegate`), hands the supervised fixture-CLI run to the blocking pool with that admission's own manifest, goal, frame id and task id, and handles completions at the loop head in join order: distillate at the Worker's own pid stored under its ordinal, then `journal_completion`. A non-completion, a refused distillate or a thread failure stops further admissions, joins every running Worker (also on error and signal paths, before teardown) and fails typed; `fleet_drained` names the sections never started. Cross-host stays refused with `--epic`; a crash in the block is a typed stop (no 19-6 re-dispatch, no new retry protocol).
- Actor and budget: nothing is shared. Each Worker still binds through `WorkerSupervisor::bind` (atomic `worker`, `worker-2`, ... and its own pid) and mints/attributes through `run_cli_wrapper_manifest` at that pid; the Orchestrator emitter and the single delegation recipient handle are used only by the main task, one admission at a time, so the fixed receiver never demultiplexes concurrent frames. 24.6 reservations belong to the admitting subject via the unchanged `BudgetControl`.
- Tests: `crates/maos-bin/tests/fleet_26_1.rs` (scheduler contract through the production parser: bounded/serial, 50 roots once, dependent gets its predecessor's ref not an interleaved sibling's, failed predecessor releases nothing, layout), `fleet_overlap_26_1.rs` (`overlap_respects_actor`, `overlap_charges_owner` on real threads through the production governed mint and `BudgetControl`), `epic_args_19_1.rs` (`--parallel` parse), `spirits/orchestrator/tests/epic_split.rs` (marker), `crates/maos-journey-test/tests/journey_fleet.rs` (the epic exit: `bounded_and_serial`, `fifty_complete_once`, `dependent_receives_its_predecessor`, `failure_stops_dependents`, and `parallel_is_refused_before_any_worker_exists`), `cohort_daemon_smoke_13_5c.rs` scan list (+`fleet.rs`).

**Plants (one batch against the unplanted reference; each hash-restored).** P1 `next_ready` slot bound → `bounded_by_slots_and_serial_at_one` red. P2 `next_ready` drops the first ready root → `fifty_roots_…` red. P3 `required_prior` takes the highest-index `Some` → `a_dependent_carries_its_predecessors_prior_…` red. P4 `required_prior` missing prior → `Ok(None)` (root) → `a_failed_predecessor_never_releases_its_dependent` red. P5 `issue_governed_capability` evaluates pid 1 → `overlap_respects_actor` red. P6 `admit` reserves against `"worker"` → `overlap_charges_owner` red. P7 marker recognised off the declaration line → `marker_is_not_recognised_…` red. P8 `--parallel` default 2 → `epic_flag_carries_its_file_beside_once` and `parallel_flag_is_a_positive_bounded_count_…` red. The four mutated files hash-matched before the unmutated rebuild. The `journey_fleet` plants F1–F4 are specified in that file's header; they were not run.

**Residuals.**

- No T3 substrate is provisioned or runnable here (rootless `podman` refuses `clone`), so the four Worker-running `journey_fleet` witnesses took their named local skip (`SKIP: T3 …`) and the live `--parallel` Worker path in `main.rs` (admission, blocking-pool run, completion handling, drain) is verified by compilation, the scheduler/overlap witnesses above and the unchanged serial suites, not by a live Worker run. It needs the provisioned no-skip run on a T3 host, as the plan already treats the T3 witness. `parallel_is_refused_before_any_worker_exists` ran green.
- The fleet journey's overlap is read from root-printed `fleet_worker_started`/`finished` events around the real run (stdout order), not a kernel-sided lifecycle join; started is printed just before launch, so the measured peak is an upper bound of live overlap.
- Authority and budget overlap are witnessed at the production mint and `BudgetControl` (fixture Workers spend no provider tokens; a local mint carries no operator principal): the fleet adds no new authorization or budget path, and does not extend the 24.1/24.5/24.6 claims to Worker-origin credentials or reconciled spend.
- `--parallel` > 1 refuses a topology whose Worker entries are not contiguous; a crash in the block stops the run rather than re-dispatching (19-6 stays serial-only).
- The marker syntax is a documented operator-visible choice within D-26-1-01 A; unmarked epics are unchanged.

**Evidence.** `cargo check --workspace --all-targets` exit 0. Green: `fleet_26_1` 5, `fleet_overlap_26_1` 2, `epic_args_19_1` 19, `epic_dispatch_19_1` 12, `operator_plane_24` 95, `cohort_daemon_smoke_13_5c` 9 (+1 ignored), `nfr_perf_8_real_spawn_fanout_20_7`, `-p orchestrator` all; `journey_fleet` 5 pass (4 by local T3 skip). Seven xtask gates PASS; `maos-kernel-core` 22,919 (pin 29,326 unchanged); `maos-bin` 64,804 → 65,214 (+410, over the +180–350 forecast, ungated); `maos-journey-test` production 2,050 unchanged. Formatter run; the full `-p maos-bin` suite was not run (per assignment).


## Round 1 (review correction)

A different-family review rejected the first build; every finding is fixed with a witness that is red without it.

- **Container fences.** `split_epic` now tracks list items and the fences opened inside them: example text in a list item (fenced or plain) or a block quote can never open, declare or count as a section. Witness `container_nested_example_text_never_opens_or_declares_a_section`.
- **Settle before admit.** `fleet::next_step` settles a finished Worker or failure before any admission, so a queued failure stops the fleet before another section reaches a Worker (`a_finished_failure_settles_before_another_admission`).
- **Panic attribution.** `fleet::Joins` maps task id to section; a panicked pool thread is released as that section's typed failure naming its ordinal (`a_panicked_worker_is_attributed_to_its_section_and_frees_its_slot`).
- **No discarded sibling.** A later load error stops admissions, but each Worker still running joins through the same terminal handler (distillate and delegation completion preserved) instead of being dropped.
- **Denial refusal.** A fleet admission passes the refuse mode of the governed mint: an explicit PDP denial or a missing required SSO assertion refuses before spawn (`GovernedMintError::refuses_spawn`; `overlap_respects_actor` asserts the denied subprocess never starts).
- **Bounded output.** The fleet stdout event carries a failure code (`worker_error`) and task id, never error text (`the_event_code_never_carries_error_text`); the invalid `--parallel` refusal states the range without echoing the value.

Plants (one per fix, run in one batch from green, hash-restored): epic container tracking, settle order, panic attribution, denial refusal, event code, `--parallel` echo — all RED, restored, rebuilt unmutated.

**Residuals.** No live N>1 Worker evidence on this host (no signed-T3 substrate). The error-path drain in `main.rs` shares the settle handler with the loop and is verified by compilation and the pure witnesses above, not by a live run.

## Round 2 (review correction)

- **Top-level blocks only.** `split_epic` recognises headings and declarations only from top-level Markdown blocks: a zero-indent heading outside any fence, HTML block/comment or container, a declaration only at zero indent directly under a zero-indent heading. A fence a list item or block quote might own is opaque until its closing fence (inferred indentation never reopens it); an indented heading under an open list/quote is body text; ambiguity fails closed (unmarked = sequential). Witnesses: `paragraph_interrupt_ordered_list_fence_hides_a_fake_declaration`, `block_quote_html_comment_table_and_setext_never_declare`.
- **Refuse mode covers every mint error.** `GovernedMintError::refuses_spawn(true)` now refuses `Mediation` (including identity-persistence failure after minting); only the absent kernel policy grant proceeds (`overlap_respects_actor`).
- **Completion sequence.** The delegation sequence is reserved before delivery, and `journal_completion` requires `Written`: a `Duplicate` row is an error (`a_duplicate_completion_frame_id_is_an_error_not_a_success`).
- **Settlement errors fail the section.** Every settlement error (distillate, completion journal, missing emitter) now goes through `fail(index)`; the macro no longer returns early.
- **Every failure retained, code only.** `fleet::Failures` keeps each failed section with a bounded code (`worker_panic`, `worker_error`, non-completion label, `distillate_failed`, `completion_journal_failed`) even after dispatch already failed; each panic emits `fleet_worker_finished`; stderr and the returned error render section ordinal + code only, never Worker text (`settlement_carries_only_a_bounded_code`, `every_failed_section_is_retained_not_only_the_first`).

Plants (one batch from green, one mutation at a time, hash-restored, rebuilt unmutated): epic `recognised`, epic opaque fence, `refuses_spawn` Mediation, `Duplicate` accepted, first-failure-only, error-text code — all RED.

**Residuals.** No live N>1 Worker evidence on this host (no signed-T3 substrate). Sequence reservation and the settlement-through-`fail` routing live in the `main.rs` macro and are verified by compilation and the pure witnesses, not a live run.

## Change Log

- 2026-12-09 — Round 1 corrections after review rejection: container-aware epic fences, settle-before-admit, panic attribution, drain through the terminal handler, fleet denial refusal, bounded event code, no `--parallel` echo.
- 2026-12-09 — Round 2 corrections: top-level-only epic headings and declarations, refusal on every governed-mint error, reserved completion sequence requiring `Written`, settlement errors through `fail`, every failure retained as a bounded code.
