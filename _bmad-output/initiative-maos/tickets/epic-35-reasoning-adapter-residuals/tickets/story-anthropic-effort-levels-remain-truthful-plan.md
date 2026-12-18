---
title: 'Anthropic effort levels remain truthful'
type: bugfix
ticket: '3'
created: '2026-12-18'
status: built
baseline_revision: '8643549e419de933ac828550e3d0f034a8744d5a'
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

**Problem:** The Anthropic driver already sends no effort level, but a model that cannot think on the request this driver builds recorded only `thinking_on_unavailable` for a requested level, so Applied never said the level itself was not carried, and no test pinned the outcome of every level, pin and policy.

**Approach:** Record `effort_not_carried` next to `thinking_on_unavailable` (after it, so the strict refusal text is unchanged), and pin the whole table (every served pin, every effort request, both policies) through the real driver, the recording wrapper, a guard spy and the real budget guard.

## Boundaries & Constraints

**Always:** No level other than off is ever recorded as applied; wire bytes of every request are unchanged; refusals precede the guard's reservation and any transport call on `complete`, `complete_recorded`, `check_intent` and `check_recording`; no model id, credential or prompt in a refusal.

**Never:** Guess an effort wire field (the reviewed evidence names none); change a default, price or pinned profile; add an enum or outcome variant; touch kernel source, baseline, cassettes, Spirit archives, goldens, dependencies, WIT or CI; ticket refs or chronology in comments. Siblings 35.5 and 35.6 own other files, 35.6 owns `anthropic_tool_turn.rs`.

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----------|--------------|---------------------------|----------------|
| Level, model thinks by default | minimal..max, degrade | thinking on, effort none, `[effort_not_carried]`, no `thinking` field | none |
| Level, model cannot think | minimal..max, degrade | thinking off, effort none, `[thinking_on_unavailable, effort_not_carried]` | none |
| Level, strict | same, refuse | refused with the first degradation, zero POST, zero reservations | typed `Serde` |
| Off / none | as before | switch, applied effort and bytes unchanged | as before |
| Unserved id or cap | dated, later, below baseline, cap 0 or above ceiling | refused before reservation and transport | `ModelPinRefused` / cap refusal |
| Credential equals the pin | key equal to a served id | refused first, nothing echoed | `ModelPinRefused` |

</intent-contract>

## Code Map

- `crates/maos-providers/src/anthropic.rs` -- `resolve_thinking` (the one production change), `resolve_with`, driver paths; tests `anthropic_effort_truth_*`.
- `crates/maos-providers/src/request_plan.rs` -- served table and step facts, read only; complete compact-versus-full equality is the `request_plan_parity_31_4` gate.
- `crates/maos-bin/tests/anthropic_effort_truth_35_3.rs` -- new: recording through the real driver, reopen, replay, drift, refusals.
- `crates/maos-bin/tests/operator_plane_24/budgets_24_6.rs` -- new test through the real budget guard and ledger.
- `crates/maos-providers/tests/fixtures/anthropic_wire_goldens_31_4.txt` -- committed default-byte goldens, read only.

## Tasks & Acceptance

**Execution:**
- [x] `crates/maos-providers/src/anthropic.rs` -- record `effort_not_carried` for a level on a model that cannot think; table, unservable, credential-collision and fixture-stand-in tests
- [x] `crates/maos-bin/tests/anthropic_effort_truth_35_3.rs` -- cassette record/replay with counting transport
- [x] `crates/maos-bin/tests/operator_plane_24/budgets_24_6.rs` -- real driver and recording wrapper under the real guard
- [x] story Verification and entry `verify` register the new commands

**Acceptance Criteria:**
- Given AC1-AC4 of the story, when the listed commands run, then each passes and each fails with its fix planted out.

## Implementation Notes

- Route full by the line estimate; no subagent tool, so the plan was implemented and reviewed in the main session.
- Evidence: the reviewed Anthropic note names no effort wire field for the version the driver sends (the profile lists supported levels, not an encoding), so per D1 no level reaches the wire. Before this change a model that cannot think recorded only `thinking_on_unavailable`; now `effort_not_carried` follows it. The first degradation, hence every strict refusal text, is unchanged.
- No wire byte changes, so no before/after goldens were needed: `anthropic_wire_goldens_31_4.txt` SHA-256 `e98e6e1d892fa785ad9e6b6dade3865b020f68b0952ace1678915f1d9b736802` before and after; the table test additionally asserts the exact body of every served pin for every request (`{model, max_tokens, messages}` plus at most the one reviewed switch). Delta for an explicit level: none.
- No enum or outcome variant added; consumers of `Degradation` (host journal, cassette reader, bench) take names only and their suites pass. Zero kernel arms; `check-kernel-baseline` passes at 29349 lines.
- Table completeness: the lib test names exactly `served_table()` in order (a new served pin without a row is red); the hand-written facts come from the evidence matrix, not from the tables under test. Compact-versus-full resolver equality stays in `request_plan_parity_31_4` (17 pass).
- Refusal ordering audited on `complete`, `complete_recorded`, `check_intent`, `check_recording` for 12 pins x 8 requests x 2 policies, plus unserved ids, out-of-range caps and a credential equal to a served id, all through a counting transport and a guard spy that reserves between `check_intent` and the exchange. Replay providers (fixture, cassette) have no wire and judge nothing about a level: the fixture stand-in publishes no applied record; a recording reopens with the recorded degradations and serves only its own request.
- Planted reds (each restored with `cp` from a copy and `cmp` confirmed; 6 plants, 2-24 s each including incremental rebuild): drop `effort_not_carried` from the cannot-think branch -> lib table red and maos-bin recording test red; claim the level in the thinks-by-default branch -> table red; `check_intent` skips resolution -> lib table and unservable tests red, maos-bin refusal test red, budget-guard test red.
- A transient lib failure appeared once while sibling builders were editing `anthropic_tool_turn.rs` and `known_models.rs`; two reruns and the whole crate were green.

## Plan Change Log

## Review Triage Log

### 2026-12-18 — Review pass
- verdicts: 3 findings — high 0, medium 0, low 2, false 0, maybe-false 1
- findings:
  - `[low]` `[reject]` the test table mirrors production branching for off requests — its facts are typed from the evidence matrix and an independent default-on/switch row per pin; a mirror of the branching is the contract being pinned, and a changed production fact is red.
  - `[low]` `[reject]` the recording wrapper has no `check_recording` override — it is not a driver and never answers that preflight; the wrapped driver is covered directly.
  - `[maybe-false]` `[defer]` replay drift is detected at `complete`, after a guard's reservation — pre-existing and stateful by design; severity would be medium if a replaying guard charged real spend, unverified; settle by reading what a guard charges for a replay provider.

## Design Notes

A level has no reviewed wire field, so `effort` in Applied stays `None` for every level except off. Off keeps `Some(Off)` because the switch (or the model's own off default) is what the wire carries.

## Verification

**Commands:**
- `cargo test --locked --offline -p maos-providers --lib anthropic_effort_truth` -- 4 pass
- `cargo test --locked --offline -p maos-providers --lib` / `-p maos-providers` -- all green (92 lib, 3 ignored)
- `cargo test --locked --offline -p maos-bin --test anthropic_effort_truth_35_3` -- 2 pass
- `cargo test --locked --offline -p maos-bin --test operator_plane_24 anthropic_effort_truth` -- 1 pass (rebuild `maos-bin`/`maos-cli` first); whole target 114 pass
- `cargo run --locked --offline -p xtask -- check-kernel-baseline` -- exit 0

## Auto Run Result

Status: built

- Summary: a requested effort level is never recorded as applied; a model that cannot think now records `effort_not_carried` after `thinking_on_unavailable`; the whole pin x level x policy table is pinned through the real driver, a recording wrapper, a guard spy and the real budget guard.
- Files: `crates/maos-providers/src/anthropic.rs`, `crates/maos-bin/tests/anthropic_effort_truth_35_3.rs`, `crates/maos-bin/tests/operator_plane_24/budgets_24_6.rs`, story Verification, entry `verify`, this plan.
- Review: one quick lens, run sequentially in the main session (no subagent tool); 3 findings (2 low rejected, 1 maybe-false deferred).
- Follow-up review recommended: false.
- Verification: maos-providers lib 92 passed / 3 ignored; whole crate green; maos-bin `anthropic_effort_truth_35_3` 2 passed; `operator_plane_24` 114 passed; `reasoning_intent_applied_32_1` 12; `request_plan_parity_31_4` 17; maos-bin lib 146; maos-bench lib 157; `directed_task_22_4` 11 passed; whole-`maos-bin` failing-test-name comparison against baseline: see `epic-35-reasoning-adapter-residuals/evidence/maos-bin-baseline-comparison-2026-12-18.md`; `check-kernel-baseline` PASSED; `cargo fmt --all --check` clean.
- Residual risks: a vendor effort wire field, once reviewed, would need its own encoding and table rows.

## Review fix round 2

| Finding | Fix | Test | Planted red |
|---|---|---|---|
| Replay drift accepted by `check_intent`, reserved, then `complete` errors without usage and the reservation stays charged | `CassetteReplayProvider::check_intent` now judges the request against the entry at the cursor (prompt, plan, exhaustion; strict only) through the same `judge` that `complete` uses, reading the cursor without advancing it or printing; non-strict replay still serves drift | `anthropic_effort_truth_a_drifted_replay_request_is_refused_before_a_reservation` (real guard and ledger: three drifted levels leave no attempt row and no spend change, the cursor is unmoved, the matching request then uses the sole admission); lib `cassette_replay_intent_refuses_known_drift_and_exhaustion_without_moving_the_cursor` | `check_intent` back to the continuation refusal only -> both tests red (a reservation row is written; the drifted intent is accepted) |
| Credential-collision test had no failing production mutation | The test also calls the driver's own `complete` and `complete_recorded` | `anthropic_effort_truth_a_credential_that_collides_with_the_pin_is_refused_first` | `AnthropicProvider::check_intent` passes `None` for the credential -> red at the `check_intent` entry; `AnthropicProvider::complete` passes `None` -> red at `driver_complete` |
| Fixture-replay test had no failing production mutation | none needed in the test | `anthropic_effort_truth_a_fixture_replay_stand_in_claims_no_level` | `FixtureReplayProvider::complete` publishes an observation whose applied record carries the requested level -> red on the empty-slot assertion |

Each plant was restored with `cp` and confirmed with `cmp`. The whole-`maos-bin` baseline comparison is in `epic-35-reasoning-adapter-residuals/evidence/maos-bin-baseline-comparison-2026-12-18.md`.

## Review fix round 3

| Finding | Fix | Test | Planted red |
|---|---|---|---|
| P2: with one remaining replay entry, two matching in-flight requests both pass preflight and reserve; the second completion finds the replay exhausted and keeps its reservation | ACCEPTED LIMIT, not fixed. A typed undispatched outcome would need a change to the guard/driver contract beyond this story. A replay has no vendor transport and spends nothing at the vendor, so the retained charge is virtual. The limit is documented on the replay preflight | `operator_plane_24 anthropic_effort_truth_replay_two_matching_requests_on_one_entry_both_reserve_and_the_loser_keeps_its_reservation`: two threads held after preflight, real guard; one served and settled at 900, the other exhausted with 103000 reserved and unsettled (ledger rows pinned exactly) | replay `check_intent` made to refuse -> red (1 failed). The test pins current behavior; it does not claim the interleaving is prevented |

No new filter: selected by the registered `anthropic_effort_truth` filter (3 `operator_plane_24` tests). Verification: `operator_plane_24` whole 122 passed; `-p maos-providers` whole green; `check-kernel-baseline` PASSED (29349). Whole-binary baseline comparison: `epic-35-reasoning-adapter-residuals/evidence/maos-bin-baseline-comparison-2026-12-18.md`.
