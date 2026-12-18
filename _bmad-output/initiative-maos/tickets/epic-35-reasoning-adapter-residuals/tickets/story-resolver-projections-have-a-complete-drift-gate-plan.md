---
title: 'Resolver projections have a complete drift gate'
type: feature
ticket: '4'
created: '2026-12-18'
status: built
baseline_revision: 'e64da496a96c6bac0985e26ac9c4795c4198f5bd'
route: full
route_source: auto
risk: medium
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
followup_review_recommended: false
context: []
warnings: []
deferred: []
---

<intent-contract>

## Intent

**Problem:** The compact runtime projections (Anthropic step table, Kimi plan, Responses table, known-model families, continuation table) are compared with the full profile resolver over hand-picked version grids. A grid is sampled evidence: an added, missing or altered row between grid points, or a default-on threshold hard-coded outside any table, drifts silently.

**Approach:** The version grammar is finite (one or two digit numbers), so the gate enumerates the whole grammar space of every family on both implementations, normalizes each into one row table and fails on any added, missing or altered row; it derives the partition boundaries from both implementations by scanning, compares them with each other and with the reviewed file, and compares single-edit malformed neighbours of every boundary id. The compact side gains one complete step table (default-on folded into it) so no fact stays outside a table.

## Boundaries & Constraints

**Always:** Wire bytes, defaults, profile facts, prices, retirement decisions, cassettes and archives stay unchanged; comments and diagnostics carry no ticket references, chronology, ids, credentials or untrusted strings; no new dependency, feature, WIT, CI, live call or kernel source change.

**Never:** Claim a sampled grid is exhaustive; add profile facts; touch the drivers, guard order or goldens (nothing here changes them); touch other stories' files (35.1, 35.2, 35.3).

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----------|--------------|---------------------------|----------------|
| Complete table | the union of the profile's and the compact tables' families and exact ids x every (major, minor) 0..=99, every legal zero-padded or unpadded spelling of each component (bare-major forms included), dated and undated, declared and exact ids | one row table per implementation; equal | diff lists added/missing/altered rows |
| Partition | version scan of both implementations | identical change points, equal to the reviewed baseline/`at` set; compact steps subset of it | red naming the family and boundary |
| Inventory | families (provider, shape, baseline) and exact ids of the compact tables and of the profile | equal; any difference is red, counts only | red with counts, never ids |
| Malformed | single-edit neighbours (delete; insert or substitute each of the 128 ASCII characters and three non-ASCII widths) of boundary ids in every legal spelling | both implementations resolve or refuse alike | red naming the spelling class |
| Planted drift | compact-only or full-only row change | gate reports the row | n/a |

</intent-contract>

## Code Map

- `crates/maos-providers/src/request_plan.rs` -- Anthropic `FAMILIES` steps, `thinking_default_on` thresholds, `kimi`, `responses_table`, `continuation_kind`; compact side of the gate.
- `crates/maos-providers/src/known_models.rs` -- non-Anthropic grammar and baselines; a read-only `inventory()` accessor exposes the family and exact tables to the gate.
- `crates/maos-bin/tests/request_plan_parity_31_4.rs` -- existing named parity tests (lines 193, 612 stay); add the complete-table, partition, malformed and drift-witness tests.
- `crates/maos-providers/src/model_profiles.rs`, `xtask/model-profiles.toml` -- full resolver and reviewed file (read only).

## Tasks & Acceptance

**Execution:**
- [x] `crates/maos-providers/src/request_plan.rs` -- fold `thinking.default_on` into the step table and expose `anthropic_steps()` -- the compact side has one complete table with no threshold outside it
- [x] `crates/maos-bin/tests/request_plan_parity_31_4.rs` -- complete-table diff, derived partitions, malformed neighbours, drift witnesses -- AC1-AC3
- [x] plan and ticket entry -- register the new filters in `verify`

**Acceptance Criteria:**
- Given every declared and grammar-admissible id of every provider family including unsupported rows, when the gate compares compact and full tables, then the row sets are equal and any added, missing or altered row is reported.
- Given the finite version grammar, when partitions are derived from both implementations, then change points are identical and equal the reviewed boundaries, with endpoints, predecessors, successors, interiors and malformed neighbours agreeing.
- Given a compact-only or a full-only change, when the gate runs, then each is red.
- Given default requests, when generated, then vendor bytes are unchanged (no driver or builder is touched); committed goldens, cassettes and archives are byte-identical.

## Implementation Notes

Implemented in the main session: no subagent tool is available in this run, so the quick lens ran as a sequential self-review.

- `request_plan.rs`: the default-on thresholds lived outside the step table; they are now `thinking_default_on` on each `Step` (opus and sonnet gain a 5.0 step with the unchanged plan), `anthropic_steps()` exposes the complete table. Behavior is unchanged: the gate compares every id with the full resolver before and after.
- The first partition draft assumed every change point is a reviewed boundary; exact ids (served, Responses, tool-turn pins) are points of their own, so the allowed set is the reviewed boundaries plus each exact id and its successor.
- Date values are compared on four representatives (`00000000`, `99999999`, `20260230`, `19700101`) plus the shape edits; neither parser reads a date's value (digit classes only). This is a stated shape argument, not an exhaustive claim over 10^8 values.
- The continuation column of the full row is read only for declared ids (the profile's inherited fact on an undeclared later id is not a driver capability); the compact table pins them to the reviewed model constants.
- Planted reds (restored byte-identical with `cp`, `cmp` clean): (1) compact-only extra opus step at 8.3: tables, partitions, neighbours, old grid red (touch-to-red 62s incl. build); (2) full-only kimi layer at 8.3 in the profile file: tables, partitions, neighbours, kimi grid red (15s); (3) compact `number()` rejecting a leading zero: only `single_edit_malformed_neighbours_of_every_boundary_resolve_alike` red (10s). The drift-witness test stays green under plants 2 and 3 by design (it exercises the gate function on a table and its mirror).
- No driver, builder, golden, cassette, archive or kernel file changed, so the default wire bytes and the guard order `prepare -> check_intent -> reserve` are those the existing suites pin; shipped live pins remain checked by `every_shipped_*_pin_*`.

## Plan Change Log

## Review Triage Log

### 2026-12-18 — Review pass
- verdicts: 3 findings — high 0, medium 0, low 1, false 2, maybe-false 0
- findings:
  - `[low]` `[reject]` Snapshot-date values are compared on four representatives, not all 10^8 — both parsers read only digit classes (`is_date8`, the grammar's digit class); fixing it means an enumeration of no decision; the shape edits (7, 9 digits, non-digit) are exhaustive around it.
  - `[false]` `[reject]` Continuation column read only for declared ids could hide a drift on an inherited id — the compact side answers by exact reviewed constants (`GEMINI_TOOL_TURN_MODEL`, `KIMI_TOOL_TURN_MODEL`, served and Responses tables), and the table test fails on any compact row for an undeclared id (an added row).
  - `[false]` `[reject]` Folding default-on into steps changes behavior — the exhaustive gate compares every id of all four families with the profile before and after; green.

## Auto Run Result

Status: built

- Summary: the compact projections and the full resolver are compared as complete normalized tables over every id of every family grammar (10 grammars x 12,210 spellings, dated and undated, plus declared, exact and foreign ids; 170k+ ids), the version partitions are derived from both implementations by scanning and checked against the reviewed boundaries and exact ids, and single-edit malformed neighbours of every boundary resolve alike.
- Files: `crates/maos-providers/src/request_plan.rs` (default-on folded into the step table, `anthropic_steps()`), `crates/maos-bin/tests/request_plan_parity_31_4.rs` (+4 tests: complete tables, partitions, malformed neighbours, drift witness), `tickets.toml` entry and story (`-p maos-providers` suite added to verify), this plan.
- Review: patches applied 0, deferred 0, rejected 3 (rows above). followup_review_recommended: false.
- Verification: parity target 16 passed (4 new); `maos-bin --lib` 146 passed; `maos-providers` whole suite all targets ok (lib 77 passed, 3 ignored, 0 failed); `check-kernel-baseline` PASSED (29349 lines, 89 files, pinned 29349); clippy on `maos-providers` and `maos-bin --tests` shows no warning in the touched files; rustfmt --check clean on both source files. Whole `maos-bin`: 185 targets ok, 17 targets red (139 tests), every panic is a missing fixture (`maos-wasm-runner`, `recall_probe.wasm`, `maosctl`, ... not provisioned in this target dir), a missing `MAOS_17_2_CGROUP_MODE`, or a poisoned lock after those; none reaches request-plan code, so they are environment reds. The whole-`maos-bin` failing-test-name comparison against a clean baseline is recorded by the orchestrator in the epic's evidence file `epic-35-reasoning-adapter-residuals/evidence/maos-bin-baseline-comparison-2026-12-18.md`.
- Residual risks: dates are classed, not enumerated (stated above); the whole-`maos-bin` baseline comparison lives in the epic evidence file named above.

## Design Notes

Row (normalized, both sides): resolves, served cap, driver-sent and accepted off switch, default-on, Kimi plan, Responses plan, serviceable, continuation kind. The compact step table is coarser than the profile layers on purpose (a layer that changes no driver fact has no step); the gate compares decisions per id, and requires every compact step to sit on a reviewed boundary.

## Verification

**Commands:**
- `cargo test --locked --offline -p maos-bin --test request_plan_parity_31_4` -- expected: all pass, nonzero count
- `cargo test --locked --offline -p maos-bin --test request_plan_parity_31_4 a_row_mismatch_reports_ordinal_and_field_names_not_values` -- expected: 1 passed
- `cargo test --locked --offline -p maos-providers --lib inventory_probes_stay_inside_the_version_grammar` -- expected: 1 passed
- `cargo test --locked --offline -p maos-bin --lib`
- `cargo test --locked --offline -p maos-bin`
- `cargo test --locked --offline -p maos-providers`
- `cargo run --locked --offline -p xtask -- check-kernel-baseline`

## Review fix round

Files touched: `crates/maos-bin/tests/request_plan_parity_31_4.rs`, `crates/maos-providers/src/known_models.rs` (additive `#[doc(hidden)] inventory()` accessor and its mirror test), this plan, the story's primary-files line. Measured: parity target 17 passed in 7.8 s of test time (39 s with build); `maos-providers` whole suite ok (lib 92 passed, 3 ignored); the complete table now covers 12,210 spellings per grammar (each component padded or not independently, bare majors included).

| Finding | Fix | Test | Planted red |
|---|---|---|---|
| P1 universe seeded from the profile alone | scan universe is the union of the profile's and the compact tables' grammars (runtime `inventory()` families, `anthropic_steps()` families) and exact ids; inventories must be equal | `the_compact_and_reviewed_inventories_are_equal`, `the_complete_normalized_tables_agree_over_the_whole_grammar_space` | compact-only exact id: both red; compact-only family: both red |
| P1 padded spellings missing | `Grammar::spellings` enumerates padded and unpadded per component, bare majors included | complete table, malformed neighbours | compact `number` rejecting a padded spelling: complete table and neighbours red |
| P2 neighbour alphabet | delete, and insert/substitute all 128 ASCII characters; non-ASCII as three widths, justified in the doc comment from the byte-wise predicates of both parsers | `single_edit_malformed_neighbours_of_every_boundary_resolve_alike` (over 1,000,000 probes) | compact accepting a tab as the minor separator: neighbours and tool-turn admission red |
| P2 boundary arithmetic | checked arithmetic for `index - 1`, `index + 1`, `hi - 1`, `hi - 2`; only indices inside `0..10_000` are used | partition and neighbours tests (no underflow at `hi == 1` or `0.0`, no `100.x` after `99.99`) | n/a (arithmetic domain) |
| P2 raw ids in drift output | report is kind, row ordinal and differing field names only | `the_gate_reports_added_missing_and_altered_rows_from_either_side` asserts the exact-entry report names no id and no fact value | n/a |
| P2 baseline | recorded by the orchestrator, see Verification | n/a | n/a |

Accessor drift: `known_models::tests::the_inventory_mirrors_what_admission_decides` checks every listed exact id and each family's baseline and its predecessor against `check`.

## Review fix round 2

Measured: parity target 18 passed; `maos-providers` lib `known_models` 8 passed. The whole-`maos-bin` failing-test-name comparison against a clean baseline is in `epic-35-reasoning-adapter-residuals/evidence/maos-bin-baseline-comparison-2026-12-18.md`.

| Finding | Fix | Test | Planted red |
|---|---|---|---|
| Drift diagnostics print raw facts through `assert_eq!` on `Row` `Debug` | every row comparison in the partition, date, neighbour and constancy checks goes through `assert_rows_equal`, which reports the context, the probe ordinal and the differing field names only | `a_row_mismatch_reports_ordinal_and_field_names_not_values` (changed off-switch string and effort level never appear) | report built from the rows' `Debug`: that test red (1 failed) |
| Inventory mirror probes leave the version grammar (minor 100 after `*.99`, major underflow at `0.0`) | `neighbours` computes successor, next major and predecessor in the index space `0..=9999` and skips nonexistent ones | `inventory_probes_stay_inside_the_version_grammar` (baselines `0.0`, `99.99`, `5.99`, `99.0`), `the_inventory_mirrors_what_admission_decides` uses it | index space widened past `99.99`: edge test red (1 failed). The mutated line is in the test module's helper, the only place the probes are computed. |
