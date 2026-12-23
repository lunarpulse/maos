---
title: 'pch/35.4 A Spirit starts only with a budget, or with a logged warning in v1.2.0'
type: feature
ticket: 4
created: '2026-12-21'
status: built
baseline_revision: '97de5f06f6f59525d62b6634b674b87d825e8004'
route: full
route_source: pinned
risk: medium
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml
  - docs/adr/ADR-071-host-configuration-file.md
  - docs/testing/proof-contract.md
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** R3, R7 (epic 35); INV-5 (fail closed; the warning release is the one operator-ruled exception, AD-15); INV-11 (rows carry ids and codes, never payload); INV-9 (kernel does not grow); OKR-1 hole 3 (moved, not closed); AD-5, AD-16, AD-17, AD-19, AD-20; C-2, C-4. Story: [story-a-spirit-starts-only-with-a-budget-or-with-a-logged-warning.md](story-a-spirit-starts-only-with-a-budget-or-with-a-logged-warning.md). Operator rulings: D1=A, D2=A, D3=A, D4=A, D5=A, D6=A, D7=A, D8=C, D9=A, D10=A.

**Problem:** A Spirit with no budget entry starts and its router calls run unmetered; the policy refuses a zero limit, so a Spirit that makes no paid calls cannot carry an explicit budget; CLI Workers are never checked against the policy; no Host key says whether the absence of a budget is refused.

**Approach:** One side-effect-free `budget_standing` over the loaded policy and the new Host key `budget_refusal` (absent class `warn`, the one allowed), called on every start path (`admit_inner`, `run_cli_wrapper_manifest` before `bind`, `maos shell`) and by the router guard from the same boot-resolved switch. A zero limit is a valid budget that refuses every router attempt before the ledger. The default `warn` is recorded as a claim boundary; hole 3 stays open.

## Boundaries & Constraints

**Always:** `budget_standing(subject)` is a function of the policy (or none) and the switch only, returning `Budgeted`, `Unbudgeted` or `Refused`; callers write rows and lines. Codes are `budget_absent` and `budget_zero` exactly. The guard and the start gate read the one switch value, resolved once per boot; a policy or switch change takes effect at the next boot. Shared files (`main.rs`, `host_config.rs`, `admission.rs`, ADR-071, `failure-modes.toml`, `RELEASE-HOLDS.md`) take additions only, in this story's own functions, keys and rows. A Worker's subject is its `[cli_wrapper] class_name`, read before `supervision.bind`; a schema-1 Worker is the fixed subject `cli_wrapper.schema1`. A policy entry budgets a Spirit id or a Worker class name in one namespace. Kernel forecast 0 tokei. Plants follow `docs/testing/proof-contract.md`: at most one per AC; the real-tree plant at close is AC21's and is the orchestrator's.

**Never:** Change Worker egress metering, the proxy, `WorkerMeter`, `BeginOutcome`, `reserve_egress` or the Worker zero-budget refusal (story 5). Change hole 3's status or add `claim.hole3.metering`. Change what a budgeted Spirit's attempts cost, reserve or settle, or the window, halt, override and tick rules of a non-zero subject. Change the policy file's protection, its `version` (1) or `MAOS_BUDGET_POLICY_FILE`. Make `maos run` read a Host file. Read the manifest `[budget]` section as a money budget. Touch `crates/maos-kernel-core`. Edit another story, the epic or arch docs, or `tickets.toml`.

## I/O & Edge-Case Matrix

| ID | Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----|----------|--------------|---------------------------|----------------|
| R3-1 | Switch is a Host key | `budget_refusal = "refuse"`, variable unset; variable `warn` also set | process resolves `MAOS_BUDGET_REFUSAL=refuse`; the variable wins | — |
| R3-2 | Invalid switch | key or variable other than `warn`/`refuse`, or empty | `serve`: `host_config_setting`, exit 78, no store opened; `maos run`: run refused before any Spirit starts | typed refusal |
| R3-3 | Absent class | `HOST_SETTINGS` | `budget_refusal` is `warn`, the only `warn`; unit test pins `warn` as the v1.2.0 default | test fails on any other `warn` key |
| R3-4 | Refuse, unbudgeted Spirit | topology, cast, `maos run`, installed, door, workflow | refused `budget_absent` before a pid, rejection row written | installed: Host boot refusal names `budget_absent` |
| R3-5 | Refuse, CLI Worker | schema-2 Worker, `class_name` with no entry | refused `budget_absent` before `bind`; no control block, no `lifecycle.load`; vetter rejection row keyed by class name and version | `WorkerFailureReason::BudgetAbsent` |
| R3-6 | Worker subject | two class names, one budgeted, both launch orders | budgeted starts, other refused, in both orders | — |
| R3-7 | Schema-1 Worker | no `class_name` | `refuse`: refused; `warn`: starts with one row naming `cli_wrapper.schema1` | — |
| R3-8 | Manifest `[budget]` | `[budget]` section, no policy entry | refused under `refuse` | — |
| R3-9 | Shell | `maos shell`, no entry for `hello-spirit` | refused before the scheduler loads it | — |
| R3-10 | Refuse, no policy file | key `refuse`, no `MAOS_BUDGET_POLICY_FILE` | `serve`: `host_config_setting` 78 before any store; `maos run`: refused | typed refusal |
| R3-11 | Warn (default) | no entry, any start path | starts; exactly one `budget.<subject>:unbudgeted` row (ids only) and one stderr line; no policy: no controller, calls forwarded | — |
| R3-12 | Entry present | any limit, zero included | starts under either switch, no warning | — |
| R3-13 | Guard follows switch | running Spirit, no entry | `refuse`: attempt refused `budget_absent` before a reservation; `warn`: forwarded unmetered | — |
| R3-14 | Zero limit parsed | `limit_micro_usd = 0` | accepted; above the existing maximum still refused | policy refused |
| R3-15 | Zero budget | configured limit zero | every router attempt refused `budget_zero`; no `budget_reserve`, `budget_attempt` or `budget_limit` row | — |
| R3-16 | Zero never seeded | tick, override on a zero subject | no `budget_limit` row, no halt episode | override refused |
| R3-17 | Limit edits | edits between restarts in one UTC month | positive→zero refuses `budget_zero`; zero→positive admits; positive→zero→other positive resumes under the first recorded limit and spend | — |
| R6-1 | Failure-mode row | `check-failure-modes` | passes with `budget_spend_guard` carrying switch, ruling, codes and tests; stays `open_hole = 3` | a `"budget_absent"` literal outside a marked file fails |
| R7-1 | Claim boundary | `RELEASE-HOLDS.md` | Epic 35 row `35-4.a` in the row's and hole 3's `holds` | — |

</frozen-after-approval>

## Code Map

- `crates/maos-bin/src/budget_gate.rs` (new) -- `RefusalMode`, `Standing`, `BudgetGate::{from_env, resolve, standing}`, `warn_unbudgeted` (row + stderr), `UNCONFIGURED`, the two codes and `REFUSAL_ENV`; carries the `budget_spend_guard` marker.
- `crates/maos-bin/src/budget_policy.rs` -- zero limit accepted; upper bound unchanged.
- `crates/maos-bin/src/budget_control.rs` -- `open_with_refusal`; `resolve` refuses `budget_absent` (refuse) or forwards (warn) for an unbudgeted subject and `budget_zero` before any window or ledger access; `reconcile_locked` skips zero subjects (so tick and override never seed one).
- `crates/maos-bin/src/admission.rs` -- required `AdmissionDeps.budget`; `AdmissionRefusal::BudgetAbsent`; `gate_budget` (shared with the shell) called in `admit_inner` after model provenance, before the manifest declaration and `load_obj`.
- `crates/maos-bin/src/worker_spawn.rs` -- `gate_cli_worker` right after the identity read in `run_cli_wrapper_manifest`, before `resolve_worker_caps` and `bind`; `WorkerFailureReason::BudgetAbsent`; required `budget` parameter.
- `crates/maos-bin/src/delegation.rs`, `main.rs` -- the gate threaded to host B (`HostBWorkerContext.budget`), the door (`BinPrivateOpsImpl.budget_gate`), the six `AdmissionDeps` literals, three Worker calls, the shell, and the boot read (`BudgetGate::from_env` replaces the bare policy read; `BudgetControl::open_with_refusal`).
- `crates/maos-bin/src/host_config.rs` -- `budget_refusal` row (`Warn`), `HostSection` field, `setting`, `validate_setting`; `check_budget_policy` becomes `check_budget_gate` (switch, policy and refuse-needs-policy at `serve` boot).
- `crates/maos-bin/src/env_contract.rs` -- `MAOS_BUDGET_REFUSAL`, user-facing.
- `docs/controls/failure-modes.toml`, `RELEASE-HOLDS.md`, `docs/adr/ADR-074-budget-precondition-to-start.md` (new), ADR-046 pointer, ADR-071 amendment, `docs/maos.dev/run-maos.md`.
- Tests: `crates/maos-bin/tests/budget_start_gate_35_4.rs` (new), `operator_plane_24/budgets_24_6.rs`, `host_config_22_1.rs`, `budget_pricing_24_6.rs`, `host_config.rs` and `budget_gate.rs` unit tests, and the 19 test `AdmissionDeps` literals plus six `run_cli_wrapper_manifest` callers.

## Tasks & Acceptance

**Execution:**
- [x] `budget_gate.rs`, `budget_policy.rs`, `budget_control.rs` -- standing, switch, zero limit, guard -- AC1-3, 13, 15-19
- [x] `admission.rs`, `main.rs` -- required `AdmissionDeps.budget`, gate in `admit_inner`, shell gate, boot read -- AC4-6, 10-13
- [x] `worker_spawn.rs`, `delegation.rs`, `main.rs` -- Worker gate before `bind`, thread to every caller -- AC7-9
- [x] `host_config.rs`, `env_contract.rs` -- Host key, validation, boot check -- AC1-3, 12, 23
- [x] `failure-modes.toml`, `RELEASE-HOLDS.md`, ADR-074/046/071, run guide -- AC21-23
- [x] tests -- one new integration file, additions to three existing files, two unit modules, the intentionally changed `budget_pricing_24_6` and `HOST_SETTINGS` expectations -- AC1-20
- [x] measure kernel delta -- AC24

**Acceptance Criteria:**
- AC1-AC24 of the story hold as written; each has a test or check named in Implementation Notes.
- WHEN the real tree is checked, `cargo xtask check-failure-modes` shall exit 0 with the row carrying the switch, ruling, codes and tests, and fail on a planted `"budget_absent"` literal in an unmarked file (the plant is the orchestrator's).
- Kernel tokei delta shall be 0 (22,948).

## Implementation Notes

- **Kernel delta: 0.** No file under `crates/maos-kernel-core` changed (`git status --short crates/maos-kernel-core` empty); `kloc-check --json` reports `maos-kernel-core` 22,948, equal to the baseline; `check-kernel-baseline` passed (29,349 lines, 89 files, pinned 29,349).
- **One value per boot.** `main` resolves `BudgetGate::from_env()` once, right after the Host overlay and before the store lock, any store or any Spirit (policy plus `MAOS_BUDGET_REFUSAL`); `budget_policy` is taken from it, `BudgetControl::open_with_refusal` and every start gate read that one value, with no second read. An invalid or empty switch, an invalid policy, and `refuse` with no policy file refuse there: `serve` exits 78 with `host_config_setting`, `maos run` returns the error before any store opens (D1 A). `HostConfig::check_budget_gate` was removed (review patch 2).
- **Placement (D3 A).** `admit_inner` calls `gate_budget` after model provenance and before the manifest declaration and `load_obj`; a refusal writes the existing vetter-key rejection row via `emit_structural_rejection`. The door's `load` and spawned loads, the workflow runner and installed boot reach it through the same function.
- **Required field (D4 A).** `AdmissionDeps.budget: &BudgetGate` is not optional: six production literals in `main.rs` and 19 test literals take it (tests use `UNCONFIGURED`, no policy and `warn`). `run_cli_wrapper_manifest` takes `budget: &BudgetGate` before `egress`; its callers are three in `main.rs`, host B (`HostBWorkerContext.budget`) and six tests.
- **Workers (D5 A, D9 A, D10 A).** `gate_cli_worker` runs right after `take_worker_identity`. A refusal writes a vetter-key rejection row keyed by class name and version and returns `ClassifiedWorkerError { BudgetAbsent }` (public code `budget_absent`); the subject of a schema-1 Worker is `cli_wrapper.schema1`.
- **Warning row (D6 A).** `warn_unbudgeted` writes a `TelemetryEvent` frame, intent `budget.<subject>:unbudgeted`, payload `{subject, switch}`, and one stderr line.
- **Zero.** `resolve` returns `budget_zero` from the configured figure before any window or ledger access; `reconcile_locked` skips zero subjects, which covers `tick` and the reconcile inside `override_limit`; the override itself is refused by the ledger (no halt) and seeds nothing.
- **Harness-only arm.** `MAOS_ONE_SHOT` and the daemon control identity's policy bootstrap are not gated (D2 A): they start no Spirit; under `refuse` the guard still refuses their unbudgeted router attempts.
- **Tests by AC** (all ran and passed):
  - AC1, AC2 (load): `host_config_22_1::e35_settings::budget_refusal_reaches_its_name_the_variable_wins_and_a_bad_value_is_refused`.
  - AC2 (boot), AC12 (serve): `...::an_invalid_switch_or_refuse_without_a_policy_refuses_the_boot_before_any_store` (binary: exit 78, `host_config_setting`, no home created; `maos run` with a bad value fails naming `MAOS_BUDGET_REFUSAL`).
  - AC3: `host_config::tests::warn_is_the_v1_2_0_default_of_budget_refusal`, `every_key_has_the_absent_class_the_table_gives_it`, `only_budget_refusal_may_warn_...`; `r6_3_absent_classes_cover_every_key`.
  - AC4, AC5, AC10, AC13, AC14, AC15: `budget_start_gate_35_4::refuse_refuses_an_unbudgeted_spirit_before_a_pid_and_warn_starts_it_with_one_row` (admission path; manifest carries `[budget]`; with and without a policy under `warn`; entries including zero start silently).
  - AC6: the installed boot calls the same `load_admit_start`; the member's code is `AdmissionRefusal::code()`, asserted `budget_absent` above. No dedicated installed-package integration test (needs a signed package fixture).
  - AC7, AC8, AC13 (Workers): `a_worker_is_budgeted_by_class_name_in_either_launch_order` (counting `bind`, no `lifecycle.load`, one rejection row; both orders; one warning row under `warn`).
  - AC9: `a_schema_1_worker_is_unbudgeted_under_both_switch_values`.
  - AC11: `the_shell_spirit_passes_the_same_gate`.
  - AC16: `budgets_24_6::the_router_guard_follows_the_budget_refusal_switch_for_a_spirit_with_no_entry`.
  - AC17: `budget_pricing_24_6::a_valid_policy_parses_and_every_malformed_one_is_refused` (zero accepted, above the maximum refused).
  - AC18, AC19: `budgets_24_6::a_zero_budget_refuses_every_attempt_before_the_ledger_and_is_never_seeded_or_ticked`.
  - AC20: `budgets_24_6::limit_edits_apply_at_the_next_boot_and_a_seeded_window_keeps_its_limit_and_spend`.
  - Unit: `budget_gate::tests` (standing; switch resolution; `refuse` needs a policy).
  - AC21-AC23: `check-failure-modes` and `check-env-contract` exit 0; the docs rows are written (ADR-074, ADR-046 pointer, ADR-071 amendment, run guide table and key list, `RELEASE-HOLDS.md` row `35-4.a`).
  - AC24: above.
- **Review pass 1 patches** (see the triage log): schema-1 Workers never consult the policy (`BudgetGate::without_entry`); the gate is resolved once before any store; `override_limit` refuses a zero-limit subject before the ledger; the launch-order test is strengthened to the last step before exec.
- **AC8 is not proven by a successful Worker start.** A live Worker needs the T3 substrate (`worker-cli-fixture`, a delegated cgroup); `cli_wrapper_exhaustion_17_9` and the other T3 tests skip here. The test asserts, in both orders, that the budgeted Worker passes the gate and every admission step and stops only at its own CLI lookup (`no-such-cli-35-4`), and that the other is refused `budget_absent` before `bind`.
- **Not run by the builder:** `cargo xtask prepush`; whole-package tests (`erasure_live_20_11.rs` did not compile at that time).
- **Environmental failures, unrelated to this change:** `spawned_scope_17_3c` (7 tests panic: `MAOS_17_2_CGROUP_MODE is required`) and `wasm_skill_authoring_20_8::signed::installed_signed_manifest_journals_verified_publisher_and_rejects_tamper` (`declared CPU or PID cap requires a writable delegated cgroup`).
- **Plant record (2026-12-22; `history://Main`, 35.4):** Main planted `budget_planted` in `budget_policy.rs`; `check-failure-modes` failed `code-unlisted` (25.64 s). The historical restore discarded the builder's uncommitted edits; `Pch354Impl` reapplied them and reported the affected checks passing. This was not the specified `budget_absent` plant.

## Plan Change Log

- **Evidence amendment (2026-12-22):** `Pch354Rev` reported the schema-1, pre-store gate, zero-budget override and live-Worker witness findings triaged below.

## Review Triage Log

Pass 1 (quick lens, reviewer terra, independent): 4 findings, high 1, medium 3; 4 patched, none rejected.

| # | Finding | Verdict | Route | Evidence |
|---|---------|---------|-------|----------|
| 1 | AC9: a policy entry named `cli_wrapper.schema1` would budget a schema-1 Worker | high | patch | `gate_cli_worker` skips the policy lookup when there is no identity (`BudgetGate::without_entry`); test `a_schema_1_worker_is_unbudgeted_under_both_switch_values` now includes a policy entry with that name and fails if the fix is reverted. |
| 2 | AC12: `maos run` resolved the gate after stores opened; `serve` validated then discarded the gate and re-read it later | medium | patch | One `BudgetGate::from_env()` in `main` before the store lock, retained and passed on; `check_budget_gate` deleted; `host_config_22_1` asserts `refuse` with no policy under `maos run` creates no home dir. |
| 3 | AC19-20: `override_limit` for a subject whose limit is now zero reached the ledger | medium | patch | Refused (`NotFound`) before the fence and the ledger; test `an_override_for_a_subject_whose_limit_is_now_zero_is_refused_before_the_ledger` runs the breach, zero-policy restart, override sequence. |
| 4 | AC8: the launch-order test never started the budgeted Worker | medium | patch (partial) | No live fixture here (T3 substrate); the test asserts the last observable step before exec in both orders and the plan states AC8 is not proven by a successful start. |

## Design Notes

- Order in `admit_inner`: `check_gated_pins` ... model provenance, **budget standing**, manifest declaration, `load_obj` (contract `launch_preflight.gates_in_order`), so story 7's preflight and the boot return the same first refusal code.
- `budget_refusal` has no env-only shortcut: the key and `MAOS_BUDGET_REFUSAL` are one setting (`HOST_SETTINGS` row), and `refuse` without a policy is refused at boot because no `BudgetControl` exists to run the guard's refusal branch (D1 A).
- Release after v1.2.0: flip the row to `Absent::Closed`, change `warn_is_the_v1_2_0_default_of_budget_refusal`, and re-derive `RELEASE-HOLDS.md` row `35-4.a`.

## Verification

**Commands:**
- `env -u CI -u GITHUB_ACTIONS cargo test -p maos-bin --lib host_config` and `--lib budget_gate` -- expected: 3 and 2 passed
- `env -u CI -u GITHUB_ACTIONS cargo test -p maos-bin --test budget_start_gate_35_4 --test host_config_22_1 --test budget_pricing_24_6` and `--test operator_plane_24 budgets_24_6` -- expected: 4, 22, 3 and 48 passed
- `cargo run -p xtask -- check-failure-modes`, `check-env-contract`, `check-ticket-tree`, `check-kernel-baseline` -- expected: exit 0
- `cargo run -p xtask -- kloc-check --json` -- expected: `maos-kernel-core` 22,948, no `over_budget`
