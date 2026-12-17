---
title: 'Spirit replay archives keep truthful unrecorded semantics'
type: feature
ticket: '4'
created: '2026-12-17'
status: built
baseline_revision: '0accffedd8e8150a66ef893607b2164fb08a2efd'
route: full
route_source: auto
risk: medium
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
followup_review_recommended: false
context:
  - _bmad-output/initiative-maos/tickets/epic-32-reasoning-intent-and-replay/tickets/story-spirit-replay-archives-keep-truthful-unrecorded-semantics.md
warnings: []
deferred: []
---

<intent-contract>

## Intent

**Problem:** A strict Spirit replay archive records the request side only, yet the four class reports built from it say nothing about the applied plan, so a reader can take the recorded request temperature for a sampling plan the provider applied.

**Approach:** Leave the v1 archive format and bytes untouched. The reader reports the applied state as unrecorded from one place (`Archive::applied`), and each report carries that state as one additive `applied` string rendered by the shared domain renderer.

## Boundaries & Constraints

**Always:** Archive bytes, `SCHEMA`, every `Raw*` struct, frozen packets, the 29.2 custody ledger, floors and committed cassettes stay byte-exact. Reports keep their ordering and every score, count and note byte. An empty `max_tokens` cell is scored wrong by each scorer, never fatal.

**Never:** No kernel src edit, no new dependency, feature, WIT or CI change, no new `StopReason`/`ProviderError`/`InferenceError`/`UnrecordedWhy` variant, no v2 archive, no live provider call. The recorded request temperature is never described as applied.

</intent-contract>

## Code Map

- `crates/maos-bench/src/spirit_replay/archive.rs` -- `Archive` gains a private `applied` set once in `read_selected`; `applied()` accessor; test-only `with_applied`.
- `crates/maos-domain/src/ports/inference.rs` -- `Applied::label()`, the single `recorded` / `unrecorded:<why>` renderer; `crates/maos-bin/src/inference_plan.rs` `applied_json` now uses it.
- `crates/maos-bench/src/spirit_replay.rs`, `spirit_replay/{hello_score,mira,nash_score}.rs` -- report structs gain `applied`; Orchestrator, Mira and Nash scoring split from archive reading so a test can score an archive that reports a different value.
- `docs/research/spirit-evaluation-protocol.md` -- one line stating the reports' `applied` field and that the request temperature is request-side only.

## Tasks & Acceptance

**Execution:**
- [x] `archive.rs`, domain renderer, four reports -- the unrecorded label from one place.
- [x] `archive_tests.rs` -- round trip with a pinned digest, v1 refuses plan keys at every level, `applied()` is unrecorded.
- [x] each scorer's tests -- label comes from the archive; empty `max_tokens` cell scores wrong.
- [x] docs line.

**Acceptance Criteria:**
- Given the v1 reader and writer, when this story lands, then no archive byte, schema or digest moves.
- Given a v1 document with a plan key at any level, when read, then it is refused at the schema stage.
- Given any v1 archive, when read, then `applied()` is `Unrecorded { PreS6Replay }`.
- Given the four reports, when produced, then each carries `applied` from `archive.applied()`.
- Given an empty `max_tokens` cell, when written, read, replayed and scored, then each scorer scores it wrong, not fatal.
- Given custody, floors, packets, the kernel, then they are byte-identical.

## Implementation Notes

Route full by size; no subagent tool exists in this session, so the implementation and each review lens run sequentially in the main session.

Reconciliation against HEAD (32.2, 32.3 landed since refinement): `PreS6Replay` is the landed variant name; the attribution-frame renderer lived as a `format!` inside `maos-bin` (`inference_plan::applied_json`), which `maos-bench` cannot reach, so it moved to `Applied::label()` in `maos-domain` (no new variant) and `applied_json` calls it. Cites measured at HEAD: `OrchestratorReport` `spirit_replay.rs:519`, Hello `hello_score.rs:130`, Mira `mira.rs:940`, Nash `nash_score.rs:612`; `stop_text`/`parse_stop` untouched. The 32.2/32.3 cassette and judge-provenance readers do not read these reports.

Consumer inventory for the four reports (grep over `crates`, `xtask`, `docs`): the only producer-side consumer is `crates/maos-bin/src/spirit_eval.rs:309` (`serde_json::to_string(&report)`, serialize only, no strict reader). `eval_spirit_replay_28_4` never parses a report (it asserts empty stdout on refusals and runs collection/replay by exit code). `xtask` `eval_report` reads `maos.eval.live/v1` result lines, not these reports (`rg archive_sha256 xtask` empty). No `deny_unknown_fields` reader of any of the four exists, so no strict reader needed an update. Docs: `spirit-evaluation-protocol.md` gains one line.

## Plan Change Log

## Review Triage Log

### 2026-12-17 — Review pass
No subagent tool exists in this session, so the quick lens ran as a sequential read of the full diff from the baseline against the plan and the story criteria.
- verdicts: 1 findings — high 0, medium 0, low 1, false 0, maybe-false 0
- findings:
  - `[low]` `reject` `Applied::label()` renders a recorded value as the bare word `recorded`, which no archive can produce — by design the archive constructs only the unrecorded state at one site, so the arm is unreachable from a report; a richer rendering would add surface nobody reads.

## Design Notes

`Applied::label()` is total: `recorded` for a recorded record, `unrecorded:<why>` otherwise. The archive can only construct `Unrecorded` (one site, `read_selected`), so a report cannot claim a recorded plan.

## Verification

**Commands:**
- `cargo run --locked --offline -p xtask -- check-kernel-baseline` -- expected: pass
- `cargo test --locked --offline -p maos-bench --lib spirit_replay::archive::archive_tests` -- expected: nonzero count, pass
- `cargo test --locked --offline -p maos-bench --lib spirit_reports_label_applied_unrecorded` -- expected: nonzero count, pass
- `cargo test --locked --offline -p maos-bench --lib empty_incomplete_cell_scores_wrong_not_fatal` -- expected: nonzero count, pass
- `cargo test --locked --offline -p maos-bin --test residual_closure_29 frozen_packet_hygiene_29_2` -- expected: nonzero count, pass
- `cargo test --locked --offline -p maos-bin --test eval_spirit_replay_28_4` -- expected: nonzero count, pass

## Auto Run Result

Status: built

Summary: the v1 Spirit replay archive is byte-for-byte unchanged; `Archive::applied()` reports `Unrecorded { PreS6Replay }` from the single site that builds an archive, and the Orchestrator, Hello, Mira and Nash reports each gain an `applied` string rendered by the new `Applied::label()` (also used by `inference_plan::applied_json`). An empty `max_tokens` cell is written, read, served and scored wrong by every scorer; the sweep found no fatal branch, so no scorer needed a fix.

Files changed:
- `crates/maos-domain/src/ports/inference.rs` -- `Applied::label()` and its test.
- `crates/maos-bin/src/inference_plan.rs` -- `applied_json` renders through `label()`.
- `crates/maos-bench/src/spirit_replay/archive.rs` -- `applied` field, `applied()`, test-only `with_applied`.
- `crates/maos-bench/src/spirit_replay.rs`, `spirit_replay/{hello_score,mira,nash_score}.rs` -- `applied` on the four reports; Orchestrator, Mira and Nash scoring split from reading.
- `crates/maos-bench/src/spirit_replay/{archive_tests,collection,collector}.rs` and the scorer test modules -- new tests.
- `docs/research/spirit-evaluation-protocol.md` -- the `applied` field and request-side temperature.

Review findings: patches applied 0, deferred 0, rejected 1 (the `recorded` arm of `label()`, unreachable from any archive).

Follow-up review recommendation: `false` (no patched entry).

Reconciliation with 32.2 and 32.3: neither touched the archive or the four reports; the cassette and judge-provenance readers do not read them. The only drift from the story text was the renderer, which lived in `maos-bin` and moved to `maos-domain` so `maos-bench` can reach it.

Verification (all with `env -u CI -u GITHUB_ACTIONS cargo ... --locked --offline`, exit 0 unless noted):
- `run -p xtask -- check-kernel-baseline`: PASSED (29349 lines, 89 files, pinned 29349).
- `test -p maos-bench --lib spirit_replay::archive::archive_tests`: 23 passed.
- `test -p maos-bench --lib spirit_reports_label_applied_unrecorded`: 4 passed (hello, mira, nash, orchestrator).
- `test -p maos-bench --lib empty_incomplete_cell_scores_wrong_not_fatal`: 6 passed (archive, collector, hello, mira, nash, orchestrator).
- `test -p maos-bin --test residual_closure_29 frozen_packet_hygiene_29_2`: 5 passed, unmodified.
- `test -p maos-bin --test eval_spirit_replay_28_4`: 15 passed, unmodified.
- Whole suites: `-p maos-bench -p maos-domain` all green (maos-bench lib 157 passed, 1 ignored); `-p xtask` 1399 passed, 0 failed; `-p maos-bin -p maos-eval` 2137 passed, 11 failed in 5 targets. Compared against the baseline revision: `crypto_real_boot_20_13` (1), `directed_task_22_4` (1), `spawned_scope_17_3c` (7) and `wasm_skill_authoring_20_8` (1) fail identically at the baseline; `worker_terminal_facts_17_7` failed one test (`stub_scenes::init_pidfile_invalid_forms_refuse_and_remove_only_receipt_cid`) in the loaded full run and passed 36/36 on two isolated reruns of this tree, so it is load flake, not this change.
- `cargo fmt --all --check`: clean. `cargo clippy -p maos-bench -p maos-domain -p maos-bin --all-targets -- --cap-lints warn`: no diagnostic on an added line (the listed ones are on pre-existing lines).
- Proofs: `git diff --stat 0accffed..HEAD` over `crates/maos-kernel-core`, `xtask/kernel-core-baseline.toml`, `crates/maos-bin/tests/residual_closure_29`, `spirits/*/eval` and `crates/maos-journey-test/cassettes` is empty; no `Cargo.toml`, WIT or CI file changed; no live provider call.

Planted reds (restored from a copy of the clean file, then `git diff --stat` empty; each cargo run took under 6 seconds):
1. Criterion 1: swapped the field order of `RawServed` and of its writer literal in `archive.rs`: `historical_archive_bytes_round_trip_and_stay_trusted` red (digest `e4583f47...` against pinned `e3ae49e4...`), green on restore.
2. Criterion 2: removed `deny_unknown_fields` from `RawCompletion`: `v1_refuses_a_recorded_plan_key_at_every_level` red, green on restore.
3. Criterion 4: hard-coded `"unrecorded:pre_s6_replay"` in the Mira report: `mira::spirit_reports_label_applied_unrecorded` red (left `pre_s6_replay`, right `not_captured`); the same hard-code in Hello, Nash and Orchestrator reds their three label tests.
4. Criterion 5: made the archive verifier refuse an empty completion: six `empty_incomplete_cell_scores_wrong_not_fatal*` tests red (archive, collector, hello, mira, nash, orchestrator).

Migrated tests: Hello's `an_empty_capped_completion_fails_its_pin_and_the_others_are_still_scored` was renamed `empty_incomplete_cell_scores_wrong_not_fatal_for_hello`, body unchanged, so the story's verify filter runs it. Mira's synthetic-archive helper was split into `archive_for` plus the replay wrapper to let a row be recorded capped; `write_archive` in the Nash tests delegates to `write_archive_capped`.

Residual risks: the story named the orchestrator tests in `spirit_replay.rs`; they sit in `collection.rs` tests because the production-collection helpers they need live there. The one-line `applied` field is the only evidence a reader gets that the archive carried no plan; a future capture that does record a plan needs its own versioned format.

## Review fix round

1. The four `spirit_reports_label_applied_unrecorded` tests no longer compare two reports from the same patched scorer. Each now asserts the serialized JSON carries `applied` with the expected string (`unrecorded:pre_s6_replay`, and `unrecorded:not_captured` for the swapped archive), removes that key, and compares the rest with a report captured from the scorer at `0accffedd8e8150a66ef893607b2164fb08a2efd` over the same synthetic archive. The captures were taken in a temporary detached worktree of that commit (separate `CARGO_TARGET_DIR`, both removed afterwards) and are checked in under `crates/maos-bench/src/spirit_replay/testdata/baseline_{hello,mira,nash,orchestrator}_report.json`. The shared check is `assert_applied_over_baseline` in `spirit_replay.rs`. The Orchestrator report holds `recorded_at` and `archive_sha256`, which differ on every collection; those two keys must be present but are not compared. The other three baselines are compared in full (two baseline runs of the Orchestrator capture differed only in those two keys).
2. Planted red for the empty-cell criterion, scorer-specific: Nash's `score_archive` was made to return an error for a completion whose digest is that of empty text. Only `empty_incomplete_cell_scores_wrong_not_fatal_for_nash` failed; the archive, collector, hello, mira and orchestrator tests stayed green (5 passed, 1 failed). The clean file was restored from a copy and `git diff --stat` matched the pre-plant state. This replaces the verifier-wide plant of entry 4 above, which reddened all six tests before any scorer ran.
