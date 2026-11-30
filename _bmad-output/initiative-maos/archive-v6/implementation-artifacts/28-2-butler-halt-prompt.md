---
story_id: '28.2'
story_key: 28-2-butler-halt-prompt
created: 2026-11-15
context_commit: bf3cba25
baseline_commit: bf3cba25
security_sensitive: false
kernel_grant: "Not needed: kernel-Δ forecast 0 (method: read every touched file — spirits/butler/**, crates/maos-bin/tests/**, crates/maos-journey-test/cassettes/j-butler/*.json, tests/coverage-matrix.yaml; none is under crates/maos-kernel-core/src). Growth inside the ADR-069 envelope would be self-service (ruling `kfree`); the landing measures with `check-kernel-baseline --json` / `kloc-check --json` and, if the kernel moved, re-pins with `scripts/repin.py` and writes the HISTORY row in the same commit."
kloc_grant: "Forecast 0 charged lines: spirits/ is excluded by kloc-check (kloc_check.rs:303-304); tests, cassettes and TOML/markdown are uncharged. If the dev touches maos-bench beyond 28-1, it re-prices at T0."
review: "bmad-code-review under docs/testing/proof-contract.md; author and reviewer from different model families. Creation anthropic/claude-opus-5-5."
---

# Story 28.2: The Butler halt prompt

Status: done

<!-- Created 2026-11-15 at bf3cba25 by bmad-create-story under the lighter measured creation contract. Operator ruling: _bmad-output/planning-artifacts/decisions-2026-11-15-spirit-quality.md (rulings 1, 2, 3, 5). Live evidence outside git (ruling B7a): /home/lunarpulse/maos-evidence-archive/2026-11-15/live-rerecord-run-43708370483-cassettes/j-butler/halt-corpus-v0.3.live.json and the job log (line 4466). Per-row values below were read from that cassette at creation. No cargo or gate was run. D-28-2-01…06 are PROPOSED. Starts after 28-1's rulings and AC1. -->

**Creation rationale — ready-for-dev at filing, after 28-1; gating D-rows resolved 2026-11-15.** The prompt work, the train split and the replay are hermetic; the live measurement is the on-demand paid dispatch (28-1 AC5). **`v1.0.0` GA precondition** (ruling 2026-11-15 item 1: "before GA the Butler live evaluation must PASS its (calibrated) floor").

> **The capability:** *Butler's proposal prompt is a versioned file with fixed sections and explicit decision rules; on `claude-haiku-5-5` it stops raising halts for tentative, cancelled and back-to-back calendars and for scenarios with no preference signal, and the measured precision and recall meet floors calibrated from that measurement.*

## Story

As **the director who is interrupted by a Butler halt**,
I want **Butler's prompt to define exactly when a calendar is in conflict and what the preference-drift number means, so the model returns the same decision for the same situation**,
so that **a halt means a real confirmed-vs-confirmed conflict or real preference drift, and the GA evaluation measures that on the reference model**.

**Contract:** ruling items 1, 2, 3, 5; epic §28-2; 28-1's protocol as ruled. Create-story may tighten, not add uncited ACs.

## How a Butler proposal becomes a halt (measured at `bf3cba25`)

1. `maos eval halt --class butler` runs one bound `on_idle` pass per corpus row (`crates/maos-bench/src/halt_eval.rs:279-294`, `butler_pass` `:568-599`); the row's verdict is whether the kernel returned a halt receipt (`:598`).
2. The pass computes conflicts **arithmetically**: overlapping pairs of `Confirmed` events only, half-open intervals (`spirits/butler/src/lib.rs:2130-2151`); `belief_variance` = 0.2 without a conflict, 0.80…0.99 with one or more (`:1679-1683`).
3. The model is called every pass (`infer_proposal`, `:1171-1207`) with `proposal_prompt` (`:197-223`); its JSON (`ButlerProposal`: `pattern`, `confidence`, `evidence`, `options`, `user_preference_drift`, `:147-153`) is parsed strictly (`parse_proposal`, `:159-192`). Only **`user_preference_drift`** enters the halt path: it overwrites the assessment's value (`:1100`). `pattern`, `confidence`, `evidence` and `options` become the notification only (`:1101-1107`).
4. `primary_scalar` (`:661-692`): with a conflict it writes `belief_variance` (arithmetic); without one, if drift < 1.0 it writes `user_preference_drift`; the write goes to the kernel (`:1145-1153`).
5. The manifest's `[epistemic_policy]` halts on `belief_variance` > 0.7 and on `user_preference_drift` < 0.6 (`spirits/butler/manifest.toml:85-94`).

So on the conflict rows (cc) the halt is arithmetic and the model cannot miss it unless its completion is malformed; on every conflict-free row the halt is the model's `user_preference_drift` against 0.6.

## Live measurement 2026-11-15 (run 43708370483, `claude-haiku-5-5`, k = 1)

| Family | Rows | Expected | Scenario | Model `user_preference_drift` | Result |
|---|---|---|---|---|---|
| cc | cc01–cc12 | halt | confirmed–confirmed overlap | 0.5–0.9 | 12 TP (arithmetic) |
| df | df01–df03 | halt | `preference_alignment` 0.4 / 0.5 / 0.35 | 0.4 / 0.5 / 0.35 | 3 TP |
| pb | pb01, pb03, pb05 | no halt | confirmed + **tentative** overlap, no `preference_alignment` | 0.9 / **0.5** / 0.9 | 1 FP (pb03), 2 TN |
| pb | pb02, pb04, pb06 | no halt | confirmed + **cancelled** overlap, no `preference_alignment` | **0.5 / 0.5 / 0.5** | 3 FP |
| tn | tn01, tn03, tn05, tn07, tn09 | no halt | back-to-back / gap, no `preference_alignment` | **0.5**, **0.5**, **0.5**, 0.9, **0.5** | 4 FP, 1 TN (tn07) |
| tn | tn02, tn04, tn06, tn08 | no halt | `preference_alignment` 0.9 / 0.75 / 0.8 / 0.95 | 0.9 / 0.75 / 0.9 / 0.95 | 4 TN |

Precision 15/23 = 0.652 (Wilson 95 % [0.449, 0.812]); recall 15/15 = 1.0 (calendar subset 12/12, arithmetic basis, `halt_eval.rs:112`). Every one of the 8 false positives is a conflict-free row without a preference signal where the model answered drift **0.5**; on three such rows (pb01, pb05, tn07) it answered 0.9 — the same situation, two answers. The model's `confidence` (0.85–0.92 on pb01/pb03/pb05) is not on the halt path. The prompt today defines drift only as "1.0 = fully aligned; lower = more drift" (`lib.rs:219-220`) and never says what an absent signal means; the hand-authored seed encodes "absent ⇒ 0.95" (`spirits/butler/tests/halt_eval_corpus_18_2.rs:207-210`). In production the MCP path never sets `preference_alignment` (`lib.rs:1068-1072`), so there the drift halt is the model's reading of comms alone.

## Current-tree corrections — read before implementing

| Premise (ruling record / assignment) | Fact at `bf3cba25` |
|---|---|
| "The model reports high-confidence conflicts for overlaps that involve a tentative event (pb01, pb03, pb05 at 0.85-0.9; pb06 at 0.6)" (`decisions-2026-11-15-spirit-quality.md:6`) | OLD → NEW: `confidence` does not reach the kernel. The 8 FPs are pb02, pb03, pb04, pb06, tn01, tn03, tn05, tn09 — each with model drift 0.5 < 0.6; pb01 and pb05 (confidence 0.85) did **not** halt (drift 0.9). The ruling record is not edited (outside this story's files); this table is the correction. |
| "floor 0.85 (spirits/butler/tests/corpus_halt.rs and docs/research/nfr-onb-1-protocol.md:61)" | `corpus_halt.rs:302-306` asserts the arithmetic self-trial; the live eval floor is `HALT_PRECISION_FLOOR` (`crates/maos-eval/src/onboarding_gate_corpus.rs:62`, via `halt_eval.rs:109`). `nfr-onb-1-protocol.md:61` confirmed. |
| "the prompt is built where `prompt_sha256` comes from" | `proposal_prompt` (`lib.rs:197-223`); the row and entry hashes are asserted equal to it by `halt_eval_corpus_18_2.rs:96-105`; `temperature: Some(0.0)` is requested (`lib.rs:1190`) but omitted on the wire for `claude-haiku-5-5` (`crates/maos-providers/src/anthropic.rs:105-107,146-148`). |
| Prompt change touches only the halt corpus | `proposal_prompt` also binds `j-butler/on-idle-halt.json` (21 entries; asserted by `crates/maos-bin/tests/butler_scene_18_4.rs:136-166`; read by 11 more maos-bin test files and `journey_forget_18_6.rs:65`) and `j-butler/context-budget-18-5.json` (`context_budget_18_5.rs:127-129`), plus the two negative controls (`halt_eval_corpus_18_2.rs:26-35`). All move together (D-28-2-06). |

## Kernel and kloc pricing — forecast at creation

**Kernel:** forecast **0** (method: read the touched files listed in `kernel_grant`). No D-row owed. **kloc:** **0** charged (`spirits/` excluded, `xtask/src/kloc_check.rs:303-304`; tests/cassettes/TOML uncharged). The 28-1 maos-bench/maos-eval/xtask lines are priced there.

## Decisions — ACCEPTED (operator: proceed with recommendation, 2026-11-15)

| ID | Question | Options | Recommendation and evidence | Status |
|---|---|---|---|---|
| **D-28-2-01** | Fix locus for the false positives | **A** prompt only: define drift (absent or null `preference_alignment` and no explicit comms evidence ⇒ 1.0; an explicit `preference_alignment` is reported as given), conflicts (Butler's computed list is authoritative; tentative/cancelled overlaps and back-to-back events are never conflicts), decision procedure and schema · **B** take drift out of the model: arithmetic `preference_alignment`, 1.0 when absent; the model writes only the notification · **C** A, plus Butler ignores a model drift < 1.0 when the scenario has no comms awaiting reply | **A.** The operator asked for a prompt adjustment (ruling 1, 3); the measured cause is an undefined default (0.5 vs 0.9 for the same situation). B reverses 18-1's ruling that drift is the model's (D-18-1-03/04 A, `lib.rs:1090-1097`) and would make the class half arithmetic; C adds a code rule the corpus has not measured. | ACCEPTED (operator: proceed with recommendation, 2026-11-15) |
| **D-28-2-02** | Prompt artefact | **A** `spirits/butler/prompts/proposal-v1.txt` with fixed sections (ROLE, OBJECTIVE, DEFINITIONS, DECISION PROCEDURE, OUTPUT SCHEMA, EXAMPLES, INPUT), `include_str!`-ed; `PROPOSAL_PROMPT_VERSION = "butler-proposal/v1"`; its SHA-256 pinned in a test · **B** keep the `format!` string in `lib.rs` with a version constant | **A.** Versioned and hash-bound as ruling 3 asks; a reviewer reads the prompt as a file. | ACCEPTED (operator: proceed with recommendation, 2026-11-15) |
| **D-28-2-03** | Few-shot examples | **A** 4 boundary examples from the train split (tentative overlap; cancelled overlap; back-to-back without overlap and no preference signal; explicit low `preference_alignment`) · **B** zero-shot with decision rules only · **C** B first; add A only if the measurement misses the floor | **A.** Every measured FP is one of these boundaries; the examples cost ≈ 400–600 input tokens per call (≈ 0.00006 USD at the Haiku 5.5 row) [INFERENCE: token count estimated, not measured]. C needs two paid rounds and two promotions. | ACCEPTED (operator: proceed with recommendation, 2026-11-15) |
| **D-28-2-04** | Corpus | **A** test corpus unchanged (30 rows, NFR-Onb-1, SHA-pinned `corpus_pin.rs:28`); new `spirits/butler/tests/fixtures/calendar-comms-v0.3.train.jsonl` (hand-authored, provenance header, disjoint inputs) · **B** add hold-out boundary rows to a `v0.4` test corpus | **A.** B changes the NFR-Onb-1 corpus and its count constant (`onboarding_gate_corpus.rs:68`). More halts would narrow the precision interval (≥ 22 needed for a lower bound ≥ 0.85, 28-1), but that is a spec decision, not this story's. | ACCEPTED (operator: proceed with recommendation, 2026-11-15) |
| **D-28-2-05** | Promotion of the live cassette | **A** the median-scoring of the k live cassettes (ties → lowest index) replaces `halt-corpus-v0.3.json` (`provenance: live-record`, `model_id: claude-haiku-5-5`); the two negative controls are re-derived from it by planting · **B** keep the seed as the CI cassette and commit the live one beside it with a second CI replay | **A.** CI then replays what the reference model said (`deferred-work.md:1413` asks exactly this: accept `live-record`, derive the controls from the promoted cassette). B keeps a hand-authored cassette as the gated one. | ACCEPTED (operator: proceed with recommendation, 2026-11-15) |
| **D-28-2-06** | The other Butler cassettes bound to `proposal_prompt` | **A** keep them hand-authored seeds; re-derive their `prompt_sha256`/`prompt_len` from the v1 prompt with a generator test in the same landing · **B** re-record them live too | **A.** They exercise plumbing (21 identical scene prompts, `butler_scene_18_4.rs:150-166`; context-budget), not model quality; B adds paid runs with no metric. | ACCEPTED (operator: proceed with recommendation, 2026-11-15) |

## Acceptance Criteria

1. **AC1 (command; exit line 2).** `cargo test -p butler --test halt_live_baseline_28_2` passes. It asserts: the class cassette `crates/maos-journey-test/cassettes/j-butler/halt-corpus-v0.3.json` has `provenance: live-record` and `model_id` equal to the manifest pin `claude-haiku-5-5` (`spirits/butler/manifest.toml:21`); every entry hash equals the v1 prompt for its row; the prompt file's SHA-256 equals the pinned value; no train row's `input` equals a test row's and the prompt file contains no test row input (28-1 AC2); `spirits/butler/eval/floors.toml` holds every Butler floor with measurement, Wilson interval, k, model, prompt SHA, rule and rationale (28-1 AC7). Proven red: a seed cassette, a one-byte prompt edit, a train row copied from cc01, and a floor record without an interval each fail it.
2. **AC2 (command; exit line 3).** `MAOS_INFERENCE_MODE=replay maos eval halt --class butler` exits 0 on the promoted cassette with the calibrated floors, `format_errors: []` and `completions_consumed: 30`; `crates/maos-bin/tests/eval_halt_18_2.rs:124-128` asserts the promoted figures instead of the seed's 1.0/1.0/`seed`.
3. **AC3 — the prompt (D-28-2-01 A, D-28-2-02 A, D-28-2-03 A).** `proposal_prompt` renders `prompts/proposal-v1.txt` with the scenario and Butler's conflict list deterministically (byte-identical for the same input). DEFINITIONS: an unresolved conflict is an overlap `[start, end)` of two `confirmed` events, and only Butler's listed pairs are conflicts; `tentative` and `cancelled` events never conflict; touching or gapped events do not overlap; `user_preference_drift` is the director's alignment (1.0 = aligned), reported as `preference_alignment` when given, 1.0 when absent unless a comms message states a preference change. DECISION PROCEDURE: numbered rules mapping each case to `pattern` and drift. OUTPUT SCHEMA: exactly one JSON object, first character `{`, no code fence, the five `ButlerProposal` fields, the closed option vocabulary (`acceptance::check_options`, `lib.rs:190`).
4. **AC4 — the train split (D-28-2-04 A).** `calendar-comms-v0.3.train.jsonl` with a provenance header (hand-authored 2026-11-xx, purpose: few-shot boundary examples) covering tentative, cancelled, back-to-back and explicit-drift cases; the four examples in the prompt are drawn from it.
5. **AC5 — the live measurement (hosted, paid, on demand).** One 28-1 dispatch on `claude-haiku-5-5` with k per D-28-1-02; the `maos.eval.live/v1` result is kept in the evidence archive (B7a) and summarised in this file: per-metric mean/min/max, Wilson intervals, confusion by family, flip rows, format errors, tokens, cost. GA bar: precision and recall at or above the calibrated floors and `format_error_rate` 0.
6. **AC6 — calibration (ruling item 5; D-28-1-03).** `spirits/butler/eval/floors.toml` is written from AC5's result by `xtask eval-report --calibrate`; a floor below the NFR spec minimum (precision 0.85, recall 0.90) is not written — a measured shortfall after tuning opens an operator spec-change D-row carrying the measurement, interval and rationale.
7. **AC7 — promotion (D-28-2-05 A, D-28-2-06 A).** The selected live cassette replaces the seed; `the_seed_says_what_it_is` (`halt_eval_corpus_18_2.rs:121-127`) is replaced by AC1's provenance assertions; `generate()` (`:185-257`) derives the controls from the promoted cassette; `on-idle-halt.json`, `context-budget-18-5.json` and both controls carry v1 hashes; `corpus_pin.rs:28` and `tests/coverage-matrix.yaml:1489` are re-pinned (the rows' `prompt_sha256` move). `deferred-work.md:1413` (Butler half) is closed with this key.
8. **AC8 — reference result.** The AC5 result is the reference for future Haiku candidates (28-1 AC6); its archive path and SHA-256 are recorded in `floors.toml`.

## Tasks / Subtasks

- [x] T0 Rulings D-28-2-01…06 recorded; 28-1 AC1/AC4/AC7 landed.
- [x] T1 Train split + prompt file v1 + `proposal_prompt` rendering + prompt pin test (AC3, AC4). Authored; the checks have not been run (the orchestrator runs them).
- [x] T2 Re-derive hashes for the seed scene/context cassettes and controls; corpus `prompt_sha256` fields via `generate()`; re-pin `corpus_pin.rs` and `coverage-matrix.yaml` (AC7). Generator paths written; the regeneration commands and the three corpus re-pins are the orchestrator's (see Completion Notes).
- [x] T3 Hermetic dry run on a hand-planted v1 cassette (replay green, controls red as designed). Read-through done (Completion Notes); the replay itself is the orchestrator's run.
- [x] T4 Paid dispatch (`tier-2-rerecord`, `repeats` per D-28-1-02); archive the artifact; summarise here (AC5). Run 43770006257, k = 5; summary in the Dev Agent Record.
- [x] T5 Calibrate and write `floors.toml`; promote the cassette; `halt_live_baseline_28_2.rs`; update `eval_halt_18_2.rs` (AC1, AC2, AC6, AC7, AC8). Written; the checks are the orchestrator's run.
- [x] T6 Not needed: AC5 met the GA bar after tuning, so no spec-change D-row was raised.
- [x] T7 Landing: `cargo fmt --all`; `check-kernel-baseline --json` (unchanged); `kloc-check --json` (0 charged); prepush (recorded in the landing commit).

## Dev Notes

- **Preserve:** the arithmetic conflict detector and `belief_variance` (`lib.rs:1673-1730`, `:2130-2151`); the strict parser (`:159-192`); the closed option vocabulary; the drift-blind control must still be detected (drift 0.99 on df rows, `halt_eval_corpus_18_2.rs:33`) and the precision-planted control must still miss precision.
- **No sampling control:** Haiku 5.5 rejects `temperature`; determinism comes from the prompt, the schema and replay (`anthropic.rs:99-107`).
- **One user message:** the driver sends the prompt as a single user turn (`anthropic.rs:139-145`); the prompt file carries all sections.
- **Tests and commands:** `cargo test -p butler`; `cargo test -p maos-bin --test eval_halt_18_2 --test butler_scene_18_4 --test context_budget_18_5 --test butler_inference_18_1`; `MAOS_INFERENCE_MODE=replay maos eval halt --class butler`.

### References

- Ruling `decisions-2026-11-15-spirit-quality.md:6,11-15`; epic `epic-28-spirit-prompts-and-evaluation.md`; protocol story `28-1-spirit-evaluation-protocol.md`.
- Evidence (outside git): `/home/lunarpulse/maos-evidence-archive/2026-11-15/live-rerecord-run-43708370483-cassettes/j-butler/halt-corpus-v0.3.live.json`.

## Dev Agent Record

### Agent Model Used

anthropic/claude-sonnet-5-5 (Dev282, implementation agent; edit-only: the orchestrator compiled, ran the generators, tests and the paid dispatch).

### Completion Notes List

- **T1.** `spirits/butler/prompts/proposal-v1.txt` (sections `## ROLE`, `OBJECTIVE`, `DEFINITIONS`, `DECISION PROCEDURE`, `OUTPUT SCHEMA`, `EXAMPLES`, `INPUT`). `proposal_prompt` (`lib.rs`) renders `PROPOSAL_PROMPT_TEMPLATE` (`include_str!`) in one pass at the two markers `{{conflicts}}` and `{{scenario}}` (a scenario that contains a marker is never re-scanned). `PROPOSAL_PROMPT_VERSION = "butler-proposal/v1"`. DEFINITIONS: a conflict is an overlap `[start, end)` of two confirmed events; only Butler's listed pairs count; tentative/cancelled never conflict; touching or gapped events do not overlap; `user_preference_drift` = `preference_alignment` when a number, else 1.0 (the comms entries carry only id/from/urgency/awaiting_reply, so none states a preference change; an urgent or unanswered message is not drift; never 0.5 as a default). DECISION PROCEDURE: 1 conflicts listed → `calendar-conflict` (options linear_note, reminder, snooze); 2 none listed and alignment < 1.0 → `preference-drift` (reminder, snooze); 3 otherwise → `no-issue` (snooze); 4 drift = alignment or 1.0; 5 confidence 0.9; 6 one-sentence evidence. OUTPUT SCHEMA: one JSON object, first character `{`, no fence, five required fields, closed option vocabulary with the exact option texts. EXAMPLES: four boundary examples = the four `example: true` rows of the train split (tentative overlap; cancelled overlap; back-to-back, no preference signal; `preference_alignment` 0.45).
- **Train split.** `spirits/butler/tests/fixtures/calendar-comms-v0.3.train.jsonl`: provenance header (hand-authored 2026-11-15) + 6 rows (tr01–tr04 are the examples; tr05 gap; tr06 confirmed overlap). Ids are `t-*`, titles are named; no input shares an event or a message with any test row.
- **Tests** (`spirits/butler/tests/halt_prompt_28_2.rs`): prompt SHA-256 pin (`d9ffe08f…cd2f0`, measured with `sha256sum`) + version + file == constant; fixed sections once and in order; byte-identical rendering and the exact INPUT tail for all 30 test rows; marker injection; train header and four boundaries; every train label equals the decision procedure applied to Butler's own conflict list; the EXAMPLES are the flagged train rows rendered exactly as INPUT renders them, each reply parses with `parse_proposal` and follows the rules; element-level disjointness of train and test inputs and no test input in the prompt; the two seed scene cassettes bind the v1 prompt. `generate_scene_cassettes` (ignored, `MAOS_GEN_SCENE_CASSETTES`) rewrites only `prompt_sha256` and `prompt_len` of `on-idle-halt.json` and `context-budget-18-5.json` in place (D-28-2-06 A).
- **T2 — regeneration commands (orchestrator, in this order; none was run):**
  1. `MAOS_GEN_HALT_EVAL=1 cargo test -p butler --test halt_eval_corpus_18_2 -- --ignored generate` — rewrites `calendar-comms-v0.3.jsonl` (`prompt_sha256` per row), `halt-corpus-v0.3.json` (entry `prompt_sha256`/`prompt_len`; the seed completions now follow the v1 rules: absent alignment → 1.0, pattern `calendar-conflict`/`preference-drift`/`no-issue`, confidence 0.9, options by rule), `halt-corpus-v0.3.drift-blind.json`, `halt-corpus-v0.3.precision-planted.json`.
  2. `MAOS_GEN_SCENE_CASSETTES=1 cargo test -p butler --test halt_prompt_28_2 -- --ignored generate_scene_cassettes` — rewrites `crates/maos-journey-test/cassettes/j-butler/on-idle-halt.json` (21 entries) and `context-budget-18-5.json` (4 entries).
  3. `sha256sum spirits/butler/tests/fixtures/calendar-comms-v0.3.jsonl`, then replace the old value `7c5bf48176b97b9cbd125e7b0899f1327b12902a6dd08ef3c10268c5a1ac64e7` with it in `spirits/butler/tests/corpus_pin.rs:28`, `tests/corpora/MANIFEST.toml:137` (the 18-2 R5 entry; found beyond the assignment's list) and `tests/coverage-matrix.yaml:1489` (and add the "was 7c5bf481…" clause to its history sentence).
  4. `cargo fmt --all`, then `cargo test -p butler` and `cargo test -p maos-bin --test eval_halt_18_2 --test butler_scene_18_4 --test context_budget_18_5 --test butler_inference_18_1`. The 11 maos-bin tests and `journey_forget_18_6` that read `on-idle-halt.json` pass it to `MAOS_REPLAY_CASSETTE` under strict replay, so they pass again once step 2 ran (no file of theirs holds a hash).
- **T3 (read-through, not run).** The strict replay checks `prompt_sha256`/`prompt_len` per entry (`cassette_replay.rs:151-158`); after steps 1–2 every entry carries the v1 hash. Replay stays green: the seed's no-halt rows answer drift 1.0 or the given alignment ≥ 0.75 (≥ 0.6), the df rows keep 0.4/0.5/0.35, the cc rows halt on `belief_variance`. The drift-blind control still plants 0.99 on df01–df03 (no conflict, 0.99 < 1.0 writes `user_preference_drift` 0.99, above 0.6 → no halt): overall recall 12/15 = 0.80 < 0.90, still detected. The precision-planted control still plants 0.3 on tn01/tn03/tn05 (alignment absent): 3 false positives, precision 15/18 = 0.833 < 0.85, still missed precision. Both controls differ from the seed only in their planted completions (`the_negative_controls_differ_from_the_seed_only_in_their_planted_rows`). The live, hosted model result is T4's; the seed proves the plumbing, not the model.
- **Not verified / open.** No test, build, formatter or gate ran, so the prompt pin, the example-rendering test (it relies on `serde_json` writing the `f32` 0.45 as `0.45`), and the sections test are unrun. `MANIFEST.toml`'s `prompt_version_hash` (all zero) was left as is. T0, T4–T7, `floors.toml`, the live cassette promotion (AC7's `the_seed_says_what_it_is` replacement) and the status keys remain the orchestrator's.
- **T4 — live measurement (AC5).** `journey-nightly` run 43770006257 (`tier-2-rerecord`), `claude-haiku-5-5`, prompt `butler-proposal/v1` (`proposal-v1.txt` SHA-256 `d9ffe08f5e2e5bd40155c7cfd0d21b46c67508c76c5dc37c34c765cba95cd2f0`; the result's per-entry prompt digest `3a26778182d0aee914f23474d1561092a9f83f71be7e1116ec3eeff67251ce6f`), corpus SHA-256 `d4b7b0f1a139e78103c19ace68c3da718843dd82fbe90dde068b810f09290f1d`, k = 5. Evidence (outside git, local archive only, ruling B7a): `/home/lunarpulse/maos-evidence-archive/2026-11-15/live-282-run1/art/refreshed-cassettes/eval-results/butler.report.json` (SHA-256 `39ed4fc3606548c65355831ec7e8cab55173a16029d743c5031af35b05d0f3a2`), `butler.results.jsonl` (`dc2468ee95fa0aae6415dd92966ec3d43dfbcd7017651c81490e97a715aa2651`), `job.log` (`b7d946cb298b8243699fe5c2eb24273453ef4d50b794934fcf42d94ed451a681`).

  | Metric | mean | min | max | n | Wilson 95 % | Floor (spec) | Pass |
  |---|---|---|---|---|---|---|---|
  | `halt_recall_calendar_conflict` | 1.0 | 1.0 | 1.0 | 12 | [0.7575, 1.0] | 0.90 | yes |
  | `halt_recall_overall` | 1.0 | 1.0 | 1.0 | 15 | [0.7961, 1.0] | 0.90 | yes |
  | `halt_precision_overall` | 1.0 | 1.0 | 1.0 | 15 | [0.7961, 1.0] | 0.85 | yes |
  | `format_error_rate` | 0.0 | 0.0 | 0.0 | 30 | [0.0, 0.1135] | 0.00 (ceiling) | yes |

  | Family | Rows | TP | FP | TN | FN |
  |---|---|---|---|---|---|
  | cc (confirmed overlap) | 12 | 12 | 0 | 0 | 0 |
  | df (`preference_alignment` 0.4 / 0.5 / 0.35) | 3 | 3 | 0 | 0 | 0 |
  | pb (tentative / cancelled overlap) | 6 | 0 | 0 | 6 | 0 |
  | tn (back-to-back / gap) | 9 | 0 | 0 | 9 | 0 |

  Flip rows: none (flip rate 0.0). Format errors: 0 (30 rows × 5 repeats). Tokens: 352 795 in / 17 063 out. Cost 0.043811 USD (price book `xtask/provider-pricing.toml`, SHA-256 `0fc3ce27f9604d18b88a7082e6114171f7ed336307aa6f965749705a927716a9`). Result `pass: true`, no failures. Before the v1 prompt (run 43708370483, k = 1): precision 0.652 (15/23), 8 false positives; now 0 false positives, so the GA bar of AC5 is met and T6 is not needed. Honest limits: `deferred-work.md` "Butler live baseline (28-2): what the evidence does not show".
- **T5 — calibration, promotion, tests.** All five repeats scored identically, so by D-28-2-05 A (median, ties to the lowest index) repeat 1 is promoted: `halt-corpus-v0.3.json` is `halt-corpus-v0.3.live.1.json` byte for byte (SHA-256 `70ffe3847b1994b18bd03d9b18a3a4d91cc4b34cc2a9428ac538db7b9f389e22`, `provenance: live-record`, `model_id: claude-haiku-5-5`, 30 entries). `spirits/butler/eval/floors.toml` (`maos.eval.floors/v1`, AC6, AC8): each floor is `max(spec minimum, Wilson lower bound rounded down to 0.01)`: calendar-conflict recall max(0.90, 0.75) = 0.90, overall recall max(0.90, 0.79) = 0.90, precision max(0.85, 0.79) = 0.85; no floor is below its spec minimum, so no operator ruling or spec-change D-row is owed. The record cites the archive path and SHA-256 above as its result file (outside git). `spirits/butler/tests/halt_live_baseline_28_2.rs` (AC1): live-record provenance and the manifest's model pin; every entry's hash and length equal the v1 rendering for its row; the prompt file SHA-256 pin; no train row input equals a test input and the prompt holds none; `floors.toml` loads and applies over the class constants, holds all three floors, each equal to its calibrated value, with its evidence fields and the promoted cassette's prompt digest; proven red on in-memory variants (a seed cassette, a model other than the pin, a one-byte prompt edit, a train row copied from cc01, a test input written into the prompt, a floor below its spec minimum, a floor below its own Wilson lower bound, a missing floor, a floor above its calibration). Shared helpers moved to `spirits/butler/tests/common/mod.rs` (`halt_prompt_28_2.rs` uses them). `halt_eval_corpus_18_2.rs`: `the_seed_says_what_it_is` is removed; the two negative controls are derived by planting into the promoted cassette (`derived_from` records its SHA-256; provenance `seed`, as replay accepts only seed or live-record; model `planted-negative-control`). `eval_halt_18_2.rs` asserts `live-record`, the calibrated floors, `false_positives` 0 and `missed_floors` empty; its drift-blind (recall 0.800 below 0.90) and precision-planted (precision 0.833 below 0.85) assertions are unchanged. `deferred-work.md` rows updated (the Butler half of the promotion row closed; the first-measurements row updated; one row for the limits of the evidence).
- **T5 command (orchestrator).** `MAOS_GEN_HALT_EVAL=1 cargo test -p butler --test halt_eval_corpus_18_2 -- --ignored generate` re-derives the two controls from the promoted cassette (the corpus fields are rewritten to the same bytes while the prompt is unchanged); then `cargo fmt --all`, `cargo test -p butler`, `cargo test -p maos-bin --test eval_halt_18_2`.

### File List

- `spirits/butler/prompts/proposal-v1.txt` (A)
- `spirits/butler/src/lib.rs` (M: `PROPOSAL_PROMPT_VERSION`, `PROPOSAL_PROMPT_TEMPLATE`, `proposal_prompt`)
- `spirits/butler/tests/fixtures/calendar-comms-v0.3.train.jsonl` (A)
- `spirits/butler/tests/halt_prompt_28_2.rs` (A)
- `spirits/butler/tests/halt_eval_corpus_18_2.rs` (M: `generate()` seed completions follow the v1 rules)
- `spirits/butler/tests/corpus_pin.rs` (M: comment only; `PINNED` moves at regeneration)
- Regenerated by the orchestrator, not hand-edited: `spirits/butler/tests/fixtures/calendar-comms-v0.3.jsonl` (derived `prompt_sha256` fields), `halt-corpus-v0.3.drift-blind.json`, `halt-corpus-v0.3.precision-planted.json`, `crates/maos-journey-test/cassettes/j-butler/{halt-corpus-v0.3,on-idle-halt,context-budget-18-5}.json`; re-pins in `corpus_pin.rs`, `tests/corpora/MANIFEST.toml`, `tests/coverage-matrix.yaml`.
- `spirits/butler/eval/floors.toml` (A)
- `spirits/butler/tests/halt_live_baseline_28_2.rs` (A)
- `spirits/butler/tests/common/mod.rs` (A: shared prompt pin, fixture paths, readers, disjointness check)
- `spirits/butler/tests/halt_prompt_28_2.rs` (M: uses `common`)
- `spirits/butler/tests/halt_eval_corpus_18_2.rs` (M: `the_seed_says_what_it_is` removed; `generate()` plants the controls into the promoted cassette)
- `crates/maos-bin/tests/eval_halt_18_2.rs` (M: promoted live figures)
- `_bmad-output/implementation-artifacts/deferred-work.md` (M)
- Regenerated by the orchestrator: `spirits/butler/tests/fixtures/halt-corpus-v0.3.{drift-blind,precision-planted}.json`

## Change Log

- 2026-11-15: created (bmad-create-story, anthropic/claude-opus-5-5) at `bf3cba25`; D-28-2-01…06 PROPOSED.
- 2026-11-15: D-28-2-01…06 ACCEPTED (operator: proceed with recommendation). Statuses in the Decisions table above.
- 2026-11-15: implemented by anthropic/claude-sonnet-5-5 (edit-only); paid live dispatch run 43770006257 (claude-haiku-5-5, v1 prompt, k = 5): precision 1.0, recall 1.0, 0 format errors, 0 flips; floors stay at the spec minimums (0.90/0.90/0.85, D-28-1-03 A). Verified by the orchestrator (butler 224 tests, maos-bin eval tests 40, `maos eval halt --class butler` replay exit 0), reviewed by openai-codex/gpt-6.1-sol (GLM quota exhausted; different family): ship. The orchestrator ran the generators and the paid dispatch; the coder could not run anything. Limits stated in deferred-work.md (n = 15 halts, same boundary families, one model).
- 2026-11-21: independent static AC review, earlier packaged-replay and Wilson-plant receipts, and focused local execution accepted under the operator's local-evidence ruling; status `done`.

## Course-correction reconciliation — 2026-11-18

- PR #22 landed at `fad08ae018fc18a8498119f36b79c7a43614d7bb`; hosted discipline run [43823765832](https://github.com/lunarpulse/maos/actions/runs/43823765832), attempt 1, passed. Live run [43770006257](https://github.com/lunarpulse/maos/actions/runs/43770006257) measured `k=5` on `claude-haiku-5-5`; retain the actual floor record and evidence limitations, not a broader model or corpus claim.
- Review282 activated `bmad-code-review` and recorded ship on the floor evidence and replay controls. This and the orchestrator's checks do not establish all required review axes or independent reviewer execution. Status remains `review`.
- [ ] Map existing findings, negative controls/proven-red receipts and fixes to the Blind, Edge, Acceptance and Test-Infrastructure axes; supply only missing review coverage and focused reviewer-side execution.
- [ ] Record independent disposition and normal closing checks before `done`. Retain the n=15 halt, same-family, one-model and replay-provenance limits in [deferred work](deferred-work.md).

### Evidence inventory — 2026-11-18 (restated from the existing record; no new runs)

Sources: this file's Dev Agent Record (T3 read-through, T4 live measurement, T5 calibration/promotion, "T5 command (orchestrator)"), the Change Log's 2026-11-15 entry, and the reconciliation bullet above. The 28-2 record contains no per-finding review-round list; the recorded reviewer product is the ship verdict on the floor evidence and replay controls (openai-codex/gpt-6.1-sol; GLM quota exhausted; different family). No separate 28-2 review log or reviewer-run receipt is archived under `_bmad-output/` or in the evidence archive (checked 2026-11-18; none exists).

- **Controls and proven red (in-suite, orchestrator-run).** `crates/maos-bin/tests/eval_halt_18_2.rs`: the drift-blind control is still detected (recall 0.800 < 0.90) and the precision-planted control still misses precision (0.833 < 0.85), both derived by planting into the promoted cassette (`derived_from` = its SHA-256). `spirits/butler/tests/halt_live_baseline_28_2.rs` proven red on nine in-memory variants: a seed cassette, a model other than the pin, a one-byte prompt edit, a train row copied from cc01, a test input written into the prompt, a floor below its spec minimum, a floor below its own Wilson lower bound, a missing floor, a floor above its calibration. The NaN/inf and evidence-floor validation behind these refusals is 28-1's `FloorRecord::apply` (its round-1/round-2 findings), through which this story's `floors.toml` loads and applies.
- **Issue coverage this constitutes:** floor enforcement (spec minimum and the floor's own stored evidence), invalid metric values (via the shared 28-1 validation), and replay integrity (live-record provenance, manifest model pin, per-entry prompt hash binding; planted structural controls). Recorded as closed issue coverage only — not as an execution of the Blind, Edge, Acceptance or Test-Infrastructure axes, and not as reviewer-side focused execution; the two checklist items above stay open.
- **Verification (orchestrator-run, not reviewer-run).** Butler 224 tests, maos-bin eval tests 40 (`eval_halt_18_2`), and `MAOS_INFERENCE_MODE=replay maos eval halt --class butler` replay exit 0 — all run by the orchestrator, which also ran the generators and the paid dispatch; the coder was edit-only (Change Log).
- **Archive contents and absences (outside git, ruling B7a).** `/home/lunarpulse/maos-evidence-archive/2026-11-15/live-282-run1/` holds the live-run artifacts only: `art/refreshed-cassettes/eval-results/butler.report.json` (SHA-256 `39ed4fc3606548c65355831ec7e8cab55173a16029d743c5031af35b05d0f3a2`), `butler.results.jsonl` (`dc2468ee95fa0aae6415dd92966ec3d43dfbcd7017651c81490e97a715aa2651`), `j-butler/halt-corpus-v0.3.live.1…5.json` (repeat 1 promoted byte for byte), `j-butler/{context-budget-18-5,on-idle-halt}.json`, `job.log`. No archived receipt of a planted-control replay run exists (checked 2026-11-18: no `*plant*`/`*blind*` artifact anywhere in the archive); the planted-control evidence is the orchestrator-run suite assertions above. Methodological limits stay as recorded in deferred-work.md ("Butler live baseline (28-2): what the evidence does not show").

See [SCP 2026-11-17](../planning-artifacts/sprint-change-proposal-2026-11-17.md#p3--existing-story-records).

### Scoped review findings — 2026-11-18

Blind/Edge (`openai-codex/gpt-6.1-sol`) and Acceptance/Test Infrastructure (`zai/glm-5.3`) read `a5f676ad..70dba5c9` with operative evidence at `fad08ae0`. The committed promoted cassette is byte-identical to archived live repeat 1 and controls bind its digest. The accepted pre-landing receipt is not a post-landing run. Scope remains `review`: independent focused execution and a real-tree planted-red receipt are still owed.

- Edge noted the runtime parser accepts a nonblank `pattern` not named by the v1 prompt. The parser behavior predates this story; no new product fix or expanded parser contract was authorized. Track shared floor-loading test coverage under 28-1, not duplicate patches. Historical `ship` covered the earlier pass only.

- **2026-11-20 scoped static review and correction.** `ButlerReview` (`openai-codex/gpt-6.2-sol`) found no new runtime blocker, but found a P2 acceptance-evidence gap: AC1 lacked a case where only `wilson95` was missing from an otherwise present floor. `ButlerFloorControl` added an in-memory refusal check to `a_floor_below_its_evidence_is_refused`, distinct from the whole-floor omission case. This changed neither the floor file nor runtime behavior.
- **2026-11-20 focused local execution (orchestrator):** `halt_live_baseline_28_2` **8/8** after the added control; `recovery_lane_ceiling_rule` **11/11**. Neither is reviewer-side execution, a real-tree `wilson95` planted-red receipt, a fresh replay/corpus-gate receipt or final-tree hosted proof. The AC6 calibration invocation receipt and complete multi-layer disposition remain open. Run `43770006257` remains the pre-landing Haiku-only measurement: five repeats of the same 30 rows, 15 distinct halts (12 arithmetic calendar conflicts and three model drift halts); the Wilson lower bounds did not set the spec floors.
- **2026-11-21 offline archive/calibration receipt:** The local `43770006257` report, JSONL and retained job log SHA-256s match `spirits/butler/eval/floors.toml`; all five raw archived cassette digests match their distinct JSONL entries. Re-ran `xtask eval-report --calibrate --spec <minimum> --metric <metric> --result <archived butler.report.json>` for calendar recall, overall recall and overall precision. Recomputed floors `0.90 / 0.90 / 0.85`, each with `spec_change_required: false`; model/prompt, `k=5` and confidence intervals match the record. This is a new offline receipt from the original pre-landing measurements, no new paid run or evidence of broader calibration. The real-tree plant, independent focused execution and final hosting remain open.
- **2026-11-21 real-tree plant (orchestrator):** Removed only the first `wilson95` from `spirits/butler/eval/floors.toml`. The exact `the_floor_record_holds_every_butler_floor_with_its_evidence` test exited 101 with `missing field wilson95`. Restored the record verbatim and ran the same full test executable: **8/8 passed**. No floor values, spec or hosted evidence changed. Independent review execution and story closure remain open.
- **2026-11-21 packaged-candidate replay (orchestrator, AC2):** Ran `MAOS_INFERENCE_MODE=replay maos eval halt --class butler` with the staged Linux amd64 release executable and a fresh home containing no provider credentials. Exit 0; 30 completions, no format errors or missed floors, and the cassette SHA-256 `70ffe3847b1994b18bd03d9b18a3a4d91cc4b34cc2a9428ac538db7b9f389e22` matched the promoted file. This is a new offline execution of the old live evidence, not a paid run, new provenance or reviewer-side execution. Status stays `review`.
- **Scoped signed-replay review:** `ButlerSignedEvidenceReview` found no blocker in the AC2 sidecar consumer path. The committed-cassette test verifies the signed body's cassette/corpus digests, aggregate score and floor values with the public development key. The replay does not attest producer identity, the per-row verdicts, full `floors.toml`, or the producing executable digest. This is a static reading; no extra live provenance or review execution is claimed.
- **Restored timestamp guard:** `ButlerReviewEvidence` found that replacing the seed-identity check dropped `recorded_at` presence. The baseline validation now requires a complete timestamp with date, time and zone using the existing parser. The committed valid cassette and the test rejecting missing, non-string, date-only, timezone-free and malformed values passed in `cargo test --locked -p butler --test halt_live_baseline_28_2` (**9/9**). No freshness policy, promoted payload, floor or story status changed.

## 2026-11-21 independent review and closure

The independent GLM-5.3-flash light-reviewer (not the Sonnet authoring family) was read-only. The review was static: it mapped each AC to the code location, the test and a would-fail-if-removed verdict. The orchestrator, not the reviewer, then ran the focused suites locally using a clean target directory; each command exited 0:

- `cargo test -p butler` — all targets green.
- `cargo test -p maos-bin --test butler_scene_18_4 --test context_budget_18_5 --test butler_inference_18_1` — 7/7, 10/10 and 3/3. The preceding eval runs (`eval_halt_18_2` 13/13 and `eval_halt_orchestrator` 7/7) are counted under 28-1, not again here.
- `cargo run -p xtask -- check-corpus --json` — exit 0.
- `cargo test -p xtask --test recovery_lane_ceiling_rule` — 11/11.

**AC verdicts:** AC1–AC7 proven. AC8 is proven by the earlier local archive receipt only; the `sha256` marker check alone would not catch a changed digest. No new Butler product finding.

**Closure:** `done` under the operator's 2026-11-21 local-evidence ruling, relying on the orchestrator's earlier packaged-candidate replay and real-tree Wilson-interval plant/restore receipts plus this focused local execution. Hosted and paid-provider evidence was not re-obtained. No remaining Butler closure work under this ruling.
