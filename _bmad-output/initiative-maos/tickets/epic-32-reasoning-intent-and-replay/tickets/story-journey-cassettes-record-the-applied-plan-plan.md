---
title: 'Journey cassettes record the applied plan'
type: feature
ticket: '3'
created: '2026-12-17'
status: built
baseline_revision: '8f9174a28ad2f402b7552cd6b57a71d631291cc1'
route: full
route_source: auto
risk: medium
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
followup_review_recommended: true
context:
  - _bmad-output/initiative-maos/tickets/epic-32-reasoning-intent-and-replay/tickets/story-journey-cassettes-record-the-applied-plan.md
warnings: []
deferred:
  - summary: >-
      A judge-only or distill replay over a v2 recording still reports its judge calls as `unrecorded` / `pre_s6_replay`, although the v2 entries carry the recorded `applied`.
    evidence: |-
      By design here: replay never republishes `applied` and the result line is derived from the cassette's replay, which observes no wire exchange (32.2 owns judge and report provenance). A later change may let the result line read the entry's recorded `applied`.
    location: >-
      crates/maos-bench/src/distill_eval.rs:1589
    severity: low
  - summary: >-
      A driver that published `reasoning_tokens` above the reply's output tokens would be recorded into a file the v2 reader refuses.
    evidence: |-
      Real drivers cannot: `reasoning_breakdown` in crates/maos-providers/src/provider.rs refuses a count above `output_tokens` before publishing. Only a stub that breaks that contract reaches it; unverified beyond that read.
    location: >-
      crates/maos-bin/src/cassette_replay.rs (CassetteRecorder::record)
    severity: low (unverified)
---

<intent-contract>

## Intent

**Problem:** A journey cassette records the prompt hash but not what the caller asked for or what the provider applied, so a changed temperature, output cap, model or effort between recording and replay replays silently.

**Approach:** New recordings are `maos.journey.cassette/v2` entries carrying the canonical request-side plan digest, the recorded `Applied`, and the optional reasoning-token breakdown; strict replay compares the digest for v2 entries only. Every committed v1 cassette stays byte-exact and is labeled by the reader (`seed` or `unrecorded-v1`).

## Boundaries & Constraints

**Always:** committed cassettes, pinned SHAs and frozen fixtures stay byte-identical; v1 parses exactly as before; nothing defaults for a v2 entry; diagnostics name an entry index, never a value; the kernel source and baseline are untouched.

**Never:** rewrite, re-pin or re-record a committed cassette (stop `blocked on operator ruling for cassette rewrite` if a criterion needs it); touch Spirit archives or frozen packets; add a domain variant, dependency, feature, WIT or workflow change; make a live provider call; invent a continuation handle.

</intent-contract>

## Code Map

Re-measured at the build start (HEAD `8f9174a2`, after 32.1 and 32.2); the story's line cites predate 32.2.

- `crates/maos-bin/src/cassette_replay.rs` -- `parse` l.36, `complete_ref` l.160, `CassetteRecorder::record` l.291 and `flush` l.321, `attributed_to_pin` l.401 (the 32.2 replay-safe guard: a published observation decides, an empty slot needs the reply's own model to name the pin, no slot is not held to it), `CassetteRecordProvider::complete` l.463. The story cited `record` l.325-355 and `complete` l.445-470.
- `crates/maos-bin/src/model_attribution.rs` -- `intent_json` l.88 and `applied_json` l.103 (story: l.78-120). Binary module (also `#[path]`-included by `tests/model_attribution_cost_f1.rs` and `tests/reasoning_intent_applied_32_1.rs`); both helpers move to the library.
- `crates/maos-bin/src/inference_plan.rs` (new) -- the one definition of `intent_json`, `applied_json`, `plan_sha256`.
- `crates/maos-bin/src/main.rs` -- composition sites, unchanged: coverage prints from the library constructors.
- Readers that must accept v2 (none checks `schema_version`, none rejects unknown entry keys, re-measured): `crates/maos-bench/src/distill_eval.rs` l.999, l.1026, l.1337-1356; `crates/maos-bench/src/halt_eval.rs` l.806-815; `crates/maos-eval/src/distill_replay.rs` l.500, l.1313-1330, l.1394-1459; `xtask/src/eval_report.rs` l.1860, l.2342-2350 (survey signature over prompt hash and text only), l.2917; `xtask/src/eval_report/halt_evidence.rs` l.177-188.
- Live-baseline identity checks `spirits/researcher/tests/distill_live_baseline_28_3.rs:93`, `spirits/butler/tests/halt_live_baseline_28_2.rs:64`; provenance gate `crates/maos-journey-test/tests/cassette_provenance_15_6.rs`.
- Frozen, never edited: `crates/maos-journey-test/cassettes/**`, `examples/workflows/*.cassette.json`, `xtask/tests/fixtures/eval-report/*`, `spirits/*/tests/fixtures/*.json`, `crates/maos-bench/src/spirit_replay/`, `tests/fixtures/spirit-eval-28-4/`, `crates/maos-kernel-core`.

## Tasks & Acceptance

**Execution:**
- [x] `crates/maos-bin/src/inference_plan.rs`, `model_attribution.rs`, `lib.rs` -- move the intent/applied shapes into the library and add `plan_sha256` over an explicit-key-order canonical string -- one definition for the frame and the recorder (Boundary A)
- [x] `crates/maos-bin/src/cassette_replay.rs` -- v2 reader, per-entry label, `PlanCoverage`, `recorded_plan`, strict plan comparison for v2 entries only -- Boundary A
- [x] `crates/maos-bin/src/main.rs`, `researcher_root.rs` -- print the coverage line at the replay CLI sites (`maos eval` halt, distill and judge-repeat survey, workflow replay, the legacy port path) -- Boundary A
- [x] `crates/maos-bin/src/cassette_replay.rs` -- recorder writes v2 with the slot's truth; `tests/inference_mode_15_6.rs` moves to v2 -- Boundary B
- [x] witnesses over a v2 fixture: `maos-bin` `eval_distill_replays_v2_recording`, `maos-bench` `halt_eval_reads_v2_cassette`, `maos-eval` `distill_replay_reads_v2_cassette`, `xtask` `eval_report_reads_v2_cassette` -- Boundary C
- [x] live-baseline identity checks accept v1 or v2; `cassette_provenance_15_6.rs` validates v2; `committed_cassettes_stay_v1_and_labeled` -- Boundary C
- [x] consumer disposition list and existing-test migration list (Implementation Notes); ADR-064 names the v2 cassette

**Acceptance Criteria:** the ten criteria of the story, unchanged. Criterion 1 held throughout: no committed cassette, pinned SHA or frozen fixture changed, so the stop condition never fired.

## Implementation Notes

- Reconciliation with 32.2 (measured at HEAD `8f9174a2`): the recorder already refuses to record a reply whose captured pair mismatches through `attributed_to_pin` (a published observation decides; an empty slot needs the reply's own model to name the pin; no slot is not held to it). v2 keeps that guard and adds fields only. 32.2's replayed `judge_applied` stays `unrecorded`/`pre_s6_replay` over a v2 recording because replay never republishes `applied`. The story's line cites for `parse`/`complete_ref`/`record`/`flush`/`CassetteRecordProvider::complete` and `model_attribution.rs` helpers had moved; the Code Map holds the measured ones. Every reader named in criterion 7 still checks no `schema_version` and rejects no unknown entry key (re-measured by reading each, then proven by the four witnesses).
- Digest key order is written out in `plan_canonical_json` instead of relying on the map type; `serde_json` here preserves insertion order only because some dependency enables `preserve_order`, so the pinned digests must not depend on that. A test asserts the canonical intent equals `intent_json` as a value.
- The reader refuses with fixed text naming the entry index and key (`v2 requires plan_sha256 ...`, `v1 entries carry no plan keys`); the schema and provenance refusals no longer echo the offending value.
- `PlanLabel` stays private to the cassette module; no domain enum gained a variant, so no `UnrecordedWhy` consumer needed a new arm.
- The coverage line is printed by the replay CLI sites, not by the library constructors: a first version printed it inside `for_workflow_bytes`/`from_file`, which put it on the stderr of `xtask eval-report` (it replays cassettes in-process) and broke `halt_historical_gate_28_1`'s "stderr starts with eval-report:" contract (found by the whole-suite run, fixed, then covered by `workflow_replay_says_how_many_entries_skip_the_plan_check` and the eval witness).
- Witness fixtures: `maos-bench`, `maos-eval` and `xtask` build `v2_fixture_from(v1)` by adding the three keys per entry with deterministic values. `maos-bin` replays through the real request path, whose plan digests only a recording can supply, so it records through the stub router, then derives the v1 twin by removing the keys (`v1_twin_of`); the recording is itself the v2 file.
- The distill fixture report in `xtask` has no per-entry zero-hash guard, so the wildcard assertion in `eval_report_reads_v2_cassette` runs for the halt report only; the distill case asserts report parity.

### Consumer disposition (`rg 'journey.cassette' crates xtask spirits`, after the recorder switched)

- `crates/maos-bin/src/cassette_replay.rs` -- reader accepts v1 and v2; recorder writes v2.
- `crates/maos-bin/tests/inference_mode_15_6.rs:246,341,376` -- hand-built v1 input to the v1 parser: stays v1 by design. `:312` asserts recorder output: migrated to v2.
- `crates/maos-bin/tests/j_researcher_survey_18_3.rs:815` -- v1 test input: stays.
- `crates/maos-journey-test/tests/cassette_provenance_15_6.rs` -- gate now validates v1 and v2; v1 inputs stay.
- `crates/maos-journey-test/tests/recording_source_15_6.rs:55` -- a hand-written stand-in that proves only the harness-selected path: stays v1, not recorder output.
- `xtask/tests/spirit_eval_protocol_28_1.rs:2190` -- offline v1 recordings feeding the v1 parser: stays; v2 witness added.
- `spirits/butler/tests/halt_eval_corpus_18_2.rs:252` -- v1 test input: stays.
- `spirits/butler/tests/halt_live_baseline_28_2.rs:64`, `spirits/researcher/tests/distill_live_baseline_28_3.rs:93` -- identity checks accept v1 or v2 (and refuse another schema).
- `spirits/orchestrator/tests/halt_corpus_19_1.rs:180` -- asserts the committed file is v1: unchanged.
- committed cassettes, `examples/workflows/*.cassette.json`, eval-report fixtures, Spirit fixtures -- v1 data: byte-identical.
- `maos-bench` `distill_eval.rs`/`halt_eval.rs`, `maos-eval` `distill_replay.rs`, `xtask` `eval_report.rs`/`halt_evidence.rs` -- accept both (witnessed). `docs/adr/ADR-064-one-inference-mode-selector.md` -- states v1 committed, v2 recorded. `.github/workflows/discipline.yml` reads committed v1 files with `jq`: unchanged.

### Existing tests that changed

- `crates/maos-bin/tests/inference_mode_15_6.rs` (`record_provider_flushes_complete_v2_entry_to_requested_path`) -- reads recorder output: asserts v2 and the three keys.
- `crates/maos-bin/tests/cohort_daemon_smoke_13_5c.rs` -- its scanned-source list and array length count every `src/*.rs`; the new `inference_plan.rs` is listed.
- `crates/maos-journey-test/tests/cassette_provenance_15_6.rs` (`corpus_gate_accepts_a_sidecar_only_beside_a_legal_cassette`) -- its minimal cassette gains `schema_version` v1 because the gate now requires a supported schema.
- `spirits/butler/tests/halt_live_baseline_28_2.rs`, `spirits/researcher/tests/distill_live_baseline_28_3.rs` -- identity check accepts v1 or v2.
- Kept unedited: `eval_halt_*`, `eval_distill_18_3` replays of the committed cassettes, `xtask` eval-report fixtures and their tests. The record-then-replay tests in `eval_distill_18_3`, `eval_halt_18_2` and `model_attribution_cost_f1` now run over v2 recordings and stay green without edits.

### Planted reds (proof contract: one plant per AC unless named; wall-clock is touch to red, then restore plus green)

| # | Plant (in place, restored with `cp` from a copy) | Red | Time |
|---|---|---|---|
| 4a | `cassette_replay.rs` `complete_ref`: plan comparison made `false &&` | `cassette_v2_plan_drift_is_refused_strictly_without_advancing` | 5 s / 4 s |
| 4b | same site: v1 entries compared against an empty digest | `cassette_v2_unrecorded_history_skips_only_the_plan_comparison` | 4 s / 3 s |
| 6 | `CassetteRecorder::record`: observation ignored | `cassette_v2_records_applied_and_incomplete_stop`, `cassette_v2_round_trip_and_plan_drift` | 3 s / 4 s |
| 5 | `main.rs` workflow replay site: coverage `eprintln!` removed | `workflow_replay_says_how_many_entries_skip_the_plan_check` | 15 s / 13 s |
| 7a | `CassetteReplayPort::parse` rejects any non-v1 entry key | `eval_distill_replays_v2_recording` | 6 s / 6 s |
| 7b | `halt_eval.rs` `check_replay_cassette` rejects `plan_sha256` | `halt_eval_reads_v2_cassette` | 5 s / 2 s |
| 7c | `distill_replay.rs` `check_recording` rejects `plan_sha256` | `distill_replay_reads_v2_cassette` | 3 s / 2 s |
| 7d | `xtask/src/eval_report.rs` completion check rejects `plan_sha256` | `eval_report_reads_v2_cassette` | 3 s / 2 s |
| 8 | `cassette_provenance_15_6.rs`: plan-key search disabled | `cassette_provenance_rejects_v2_missing_plan` | 6 s / 1 s |
| 1 | `cassettes/j0/shell-intro.json` `schema_version` set to v2 in place (restored from a copy; `git diff --stat` over the cassette dirs empty afterwards) | `committed_cassettes_stay_v1_and_labeled` names the file | 0 s (no rebuild) / 1 s |

Counts: 10 plants, one per AC 1, 4 (two), 5, 6, 8 and one per family for AC 7 (4 plants). A first 7d plant in `halt_evidence.rs` was not on the witness's path and stayed green; it was moved to `eval_report.rs` and went red.

## Plan Change Log

## Review Triage Log

### 2026-12-17 -- Review pass
- verdicts: 6 findings -- high 0, medium 2, low 2, false 1, maybe-false 1
- findings (the quick lens was run sequentially by the builder; no subagent tool exists in this harness):
  - `[medium]` `[patch]` the library constructors printed the coverage line, so `xtask eval-report` (which replays in-process) printed it too and `halt_historical_gate_28_1` lost "stderr starts with eval-report:" -- found by the whole-suite run; the print moved to the CLI replay sites and is covered by an eval and a workflow test.
  - `[medium]` `[patch]` the new source file was missing from `cohort_daemon_smoke_13_5c`'s scanned list and its array length -- the test no longer compiled; listed and counted.
  - `[low]` `[patch]` clippy diagnostics on added test lines (`clone` to slice, needless `mut`, complex type) -- fixed.
  - `[low]` `[reject]` "the distill witness in `xtask` has no wildcard assertion" -- that report path has no per-entry zero-hash guard today, so there is nothing for a v2 entry to keep; parity is asserted instead.
  - `[maybe-false]` `[defer]` a driver breaking the reasoning-token contract would record an unreadable file -- real drivers refuse that count first (`reasoning_breakdown`); recorded as a low unverified deferral.
  - `[low]` `[defer]` a v2 judge recording replays as `unrecorded`/`pre_s6_replay` -- by the story's ruling that replay never republishes `applied`; belongs to a later provenance change.

## Design Notes

The label is derived by the reader and the bytes never move: `seed` for provenance `seed`, `unrecorded-v1` for any other v1 entry, `recorded` for every v2 entry. Only the first two skip the strict plan comparison, and the load line says how many.

```
{"intent":{"effort":null,"if_unsatisfiable":"degrade_and_record","determinism":{"kind":"provider_default","temperature":null}},"model":null,"max_tokens":1024}
  sha256 = 99a3fdfd17841bec52ae2876669517f835ce4ecc7b89d9c9ba7aefc5ea747bb5
```

## Verification

**Commands (all `env -u CI -u GITHUB_ACTIONS cargo ... --locked --offline`, HEAD `e4a95e44` plus the clippy edit):**
- `cargo run -p xtask -- check-kernel-baseline` -- PASSED (maos-kernel-core/src = 29349 lines, 89 files, pinned 29349); `git diff --stat 8f9174a2..HEAD -- crates/maos-kernel-core xtask/kernel-core-baseline.toml` empty.
- `cargo test -p maos-bin --lib cassette_v2_` -- 12 passed
- `cargo test -p maos-bin --test eval_distill_18_3 eval_distill_replays_v2_recording` -- 1 passed
- `cargo test -p maos-bin --test eval_distill_18_3` -- 50 passed
- `cargo test -p maos-bench --lib halt_eval_reads_v2_cassette` -- 1 passed; `... halt_eval` -- 7 passed
- `cargo test -p maos-eval --lib distill_replay_reads_v2_cassette` -- 1 passed
- `cargo test -p xtask --test spirit_eval_protocol_28_1 eval_report_reads_v2_cassette` -- 1 passed
- `cargo test -p maos-journey-test --test cassette_provenance_15_6` -- 8 passed; `cargo test -p maos-journey-test committed_cassettes_stay_v1_and_labeled` -- 2 passed (the committed-corpus test and its refusal twin)
- Whole suites: `maos-bin` 2000 passed / 10 failed in 4 targets (`crypto_real_boot_20_13`, `directed_task_22_4`, `spawned_scope_17_3c`, `wasm_skill_authoring_20_8`), the same 10 tests that fail at the baseline `8f9174a2`; `maos-journey-test` 150 passed / 0 failed (after rebuilding `maosctl`, which the harness refuses to use when sources are newer); `maos-bench`, `maos-eval`, `butler`, `researcher` green; `xtask` green except `halt_historical_gate_28_1` (4 tests), red at the baseline too; `xtask --bin xtask` has one racy `check_judge_config` test that failed once at the baseline and once at HEAD with a different name, and passed 440/440 twice on the final tree.
- `cargo fmt --all --check` clean; `cargo clippy --all-targets -- --cap-lints warn` over the touched crates shows no diagnostic on an added line.
- `git diff --stat 8f9174a2..HEAD` over `crates/maos-journey-test/cassettes`, `examples/workflows`, `xtask/tests/fixtures/eval-report`, `spirits/*/tests/fixtures`, `tests/fixtures`, `crates/maos-bench/src/spirit_replay` is empty.

## Auto Run Result

Status: built

Summary: new recordings are `maos.journey.cassette/v2` (plan digest, recorded `applied`, optional reasoning tokens, the cut-off stop as it came); the reader accepts v1 byte-for-byte and v2, labels each entry, compares the plan digest for v2 entries only and says at load how many entries skipped it; every consumer in the story's list is witnessed over a v2 fixture; the provenance gate and live-baseline identity checks accept v2.

Files changed: `crates/maos-bin/src/inference_plan.rs` (new: intent/applied shapes and `plan_sha256`), `crates/maos-bin/src/{cassette_replay,model_attribution,lib,main,researcher_root}.rs`, tests in `crates/maos-bin/tests/{eval_distill_18_3,inference_mode_15_6,workflow_evidence_cli,cohort_daemon_smoke_13_5c}.rs`, `crates/maos-bench/src/halt_eval.rs`, `crates/maos-eval/src/distill_replay.rs`, `crates/maos-journey-test/tests/cassette_provenance_15_6.rs`, `spirits/{butler,researcher}/tests/*_live_baseline_*.rs`, `xtask/tests/spirit_eval_protocol_28_1.rs`, `docs/adr/ADR-064-one-inference-mode-selector.md`.

Review findings: patches applied 3 (medium 2, low 1); deferred 2 (low); rejected 1 (low, reason in the triage log).

Follow-up review recommendation: true. Two medium patches were applied on a first pass; the unverified risk is the coverage line on the legacy port path (`researcher_root.rs`), which no test drives.

Verification performed: the commands above, with the planted reds in the table.

Residual risks: the four red `maos-bin` targets and `halt_historical_gate_28_1` are baseline reds, not touched by this change; no live provider call was made, so a real recording through the host composition (slot installed by `ModelAttributionPort`) is covered by the stub-router record tests, not a live run.

## Review fix round

Findings from the independent review, each with its witness and planted red.

1. Legacy Researcher replay binds the manifest's model pin for the first declared provider, as recording does (`researcher_root.rs`, via `pinned_model`). Witness `researcher_8_14c::researcher_32_3_strict_legacy_replay_round_trips_a_v2_recording_and_refuses_drift`: a v2 recording (digests computed for the pinned model) replays strictly to success with `recorded=4 unrecorded-v1=0 seed=0`; the same recording planned without the pin is refused with `plan drift at seq 0`. Planted red: binding `None` fails the round trip.
2. The v2 `applied` reason grammar is lowercase letters, digits and underscore; `cassette_v2_reads_back_every_unrecorded_reason_the_writer_renders` round-trips both domain variants. Planted red: the old letters-only grammar rejects `pre_s6_replay`.
3. The replay port no longer prints a strict error; it returns it and the CLI sites (`eval_failed`, the spirit pass error) emit it. Non-strict warnings are unchanged. Witness `halt_historical_gate_28_1::a_v2_recording_of_another_plan_is_refused_by_the_gate_alone`: the Spirit's own refusal line, then one `eval-report:` line, no `CASSETTE STRICT ERROR`. Planted red: the restored early `eprintln!` fails it. The Butler Spirit prints its own `butler: on_idle pass refused:` line first, so the stricter "stderr starts with `eval-report:`" shape of `assert_ungated` cannot hold for a replay that reaches the Spirit; the test asserts the two-line order instead.
4. `maos eval distill` prints one coverage line summed over the drivers that served entries (`served_plan_coverage`: the survey driver, a judge-repeat survey driver and the seed controls). `eval_distill_replays_v2_recording` expects `seed=<committed entries>` beside the recording and, for a seed-only replay, the seed count once. Planted red: counting only the first driver gives `seed=0`.
5. `cassette_provenance_15_6` also enumerates the five committed fixture cassettes by path (any schema string), applies the provenance gate to every committed cassette, requires an `entries` array on v1 and v2 (empty array legal; absent, null, object, string refused) and refuses v2 keys on v1 entries. Planted red: `halt-corpus-v0.3.live.json` set to `/v9` fails `committed_cassettes_stay_v1_and_labeled`; restored with `cp`, `git diff --stat` empty.
6. `plan_sha256` returns `Result<String, &'static str>`; NaN and both infinities are refused with a fixed text before a recording is spent and before a plan is compared. Finite digests and the +/-0 greedy equivalence are unchanged (`cassette_v2_plan_digest_is_fixed` untouched). Planted reds: removing the check fails both new tests; replacing either call site's refusal with a default fails `cassette_v2_refuses_a_non_finite_temperature_when_recording_and_comparing`.
7. A supplied malformed `prompt_sha256` shows as `<malformed>` in a drift; the provenance gate no longer prints the illegal value; an `applied` object or reason over 4096 bytes is refused naming entry and key; cassette files over 64 MiB are refused by the shared reader (`read_cassette_bytes`, also used by `maos eval halt`). Planted reds: each guard removed fails its test.

Checks: see the Dev Agent Record of the review round in the orchestrator's report; `halt_historical_gate_28_1` keeps the same four baseline reds (the result line carries neither `judge_temperature_applied` nor `judge_applied`).
