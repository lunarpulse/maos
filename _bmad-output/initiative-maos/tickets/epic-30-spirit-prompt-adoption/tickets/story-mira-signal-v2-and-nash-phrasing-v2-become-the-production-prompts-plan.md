---
title: "Mira signal-v2 and Nash phrasing-v2 become the production prompts"
type: feature
ticket: 1
created: '2026-12-12'
status: done
baseline_revision: '57df2f99789a16a4d6f5a9c838644c64eb519f66'
risk: medium
review: full
review_source: pinned
---

# 30.1 — Mira signal-v2 and Nash phrasing-v2 become the production prompts

Implement [the five acceptance criteria](story-mira-signal-v2-and-nash-phrasing-v2-become-the-production-prompts.md). No live port, credential, grant, hosted job or private archive is required. The risk is not template authoring: it is silently changing which bytes a historical version means.

## Preflight and impact at the baseline

Measured with repository-wide symbol, version, prompt-literal and SHA searches, raw-file SHA-256, and inspection of callers, readers, fixtures and tests. The version is exposed by constants/replay metadata, not a new field in a task reply or memory key.

| Binding | Production before → after | Historical packet → current packet (raw SHA-256 prefix) |
|---|---|---|
| Mira | `signal-v1` `19187eaf7eb586005a07a1be72463ab6b92e0b2c4ade811184dcb91a5e91b866` → `signal-v2` `4b34e1073478eaa7ff4a405808b20f063e6682c2dbd43f5011eda18552c31bfb` | `mira.json` `67520620` → `mira-v2.json` `98d68f65`; both retain `oracle-witness-v1` |
| Nash | `phrasing-v1` `86f9fc3d83da50156c82078143f5321b595615338471e1e7b736a3dc4b9a8020` → `phrasing-v2` `f39801f6931f135cbf6404d36b633488901f6aa04ab28a2d427b18463550de4f` | `nash-v3.json` `715c25e0` → `nash-v4.json` `c082207e`; both retain `oracle-witness-v3` |

- **Production and storage.** `crates/maos-bin/src/native_task.rs:254` → `spirits/mira/src/task.rs:394,401` → `extract_signal` → `extract_signal_with_prompt` (`:327–337,356`); public exports in `spirits/mira/src/lib.rs:46–48`. Direct JSON is not rendered. Memory keys derive from the encoded subject, not template version (`task.rs:132–150,407–416`); no migration. `crates/maos-bin/src/loopback_cast.rs:338–345` → `spirits/nash/src/lib.rs:286–325`: default currently selects V1; deterministic no-port return and existing facts suffix stay. No Nash versioned storage key. Preserve manifest output shapes/model allowlists/eval pins: `spirits/mira/manifest.toml:42,61,75`, `spirits/nash/manifest.toml:38,57,67`. No price or provider routing change.
- **Spirit red risks.** `spirits/mira/tests/signal_baseline_28_4.rs:800–825` and `spirits/nash/tests/phrasing_baseline_28_4.rs:975–1012` explicitly assert production v1 and inequality with V2: these must change. Other captures follow the const (`signal_baseline_28_4.rs:361`, `phrasing_baseline_28_4.rs:800`); `spirits/mira/tests/task_handler_22_8.rs:165,208,228,302` exercises strict errors, prefix and keys; `spirits/nash/tests/phrasing_22_8.rs:56,66,73,85` exercises the fix suffix, no port and errors. All are authored completions, not measurements. Host concurrency probe `crates/maos-bin/tests/native_task_22_8.rs:649–654` extracts a caller marker from the incident suffix, not from template bytes.
- **Evaluation and CLI.** Under `crates/maos-bench/src/spirit_replay/`, `mira.rs:53–89,123–182` binds version, template, packet and digest; controls at `:468–480` use the default, while archive requests must use the explicit revision. `hello_nash.rs:40–119,601–622` maps Nash revision to its compiled selector and packet; `nash_score.rs:312–314,424` uses the default for controls and explicit revision for row replay. Harden current/historical captures in `mira.rs:1029–1041,1428–1462,1485–1536` and `hello_nash.rs:803–853` (currently assumes V2 differs from production). Keep `collection.rs:707,786,854,1198–1227` and `nash_score.rs:897–919` as refusal/replay witnesses. `crates/maos-bin/src/spirit_eval.rs:33–38,225–234` consumes these plans; `admission.rs:11,20,30` is the no-evidence Nash v3 diagnostic, not the new-collection selector. Do not promote a synthetic replay into CLI admission. `crates/maos-bench/Cargo.toml:23–26` describes these dependencies; no dependency edits.
- **Cassette audit.** Inventory of `crates/maos-journey-test/cassettes/**`: j0/provider Shell intros, j1 Founder/Orchestrator, Butler and Researcher recordings are other request streams. Only `j5/always-on.json` identifies Mira: agent-authored `seed`, three ordered responses for Mira/Nash, all SHA values zero and lengths zero. `crates/maos-bin/src/cassette_replay.rs:73–94,174–183` rejects zero for exact workflow mode but skips hash/length comparison for that sentinel in ordinary replay. Existing J5 readers: `crates/maos-journey-test/tests/journey_always_on.rs:22`, `a2a_v1_23_5.rs:46`, `interop_session_23.rs:85`. No entry binds the old rendered production bytes. Do not change J5, weaken exact workflow replay or re-record a live cassette.
- **Custody and docs.** `tests/fixtures/spirit-eval-28-4/` holds inputs/oracles, not recorded production requests; preserve all bytes including the historical pairs and superseded `nash.json`. `tests/corpora/MANIFEST.toml:70–76` describes the unrelated generated safety corpus. `crates/maos-bin/tests/residual_closure_29/frozen_packet_hygiene_29_2.rs:28–38,118–136,225–249` pins original/portable packet bytes and scans sources for private locators, not template bytes. It does not yet enroll the three newer packets; that separate E28 retrospective action is not a red caused by adoption. `docs/` has no literal `signal-v1`/`phrasing-v1` at this revision. `docs/research/spirit-evaluation-protocol.md:116,120` describes version/digest and rendered request verification; no schema change. `docs/testing/proof-contract.md:198–206,222` names the old hermetic targets, not a template digest. Add an adoption proof note outside the machine-read command block (`crates/maos-bin/tests/residual_closure_29/verification_set_29_4.rs:322–349`). Preserve historical evidence and unrelated v1 prompts.

**Disposition:** the predicted reds are selector assertions in Rust, not committed live recordings. Neither hand-authored data nor a live fixture needs rebinding. If a missed hand-authored fixture binds current production, recompute only its request binding offline and document provenance. Never alter an authentic receipt or relabel a v1 capture. If an authentic recording unexpectedly blocks a current-version test, record its path, failing witness and historical identity as a named residual (owner: Spirit evaluation maintainer; trigger: separately authorized acquisition); do not spend, fake a pass or count the blocked witness as green.

## Tasks

1. **Mira (AC1–2):** In `spirits/mira/src/task.rs` embed `prompts/signal-v2.txt` once as `SIGNAL_PROMPT`, version `signal-v2`; expose explicitly historical V1 text/version from `spirits/mira/prompts/signal-v1.txt`. Update `spirits/mira/src/lib.rs` exports and the callers enumerated above. Replace evaluation-only V2 references with the production constants, not a second include. Preserve both files verbatim and `extract_signal_with_prompt` for historical replay.
2. **Nash (AC1–2):** In `spirits/nash/src/lib.rs` bind `PHRASING_PROMPT` and version to `spirits/nash/prompts/phrasing-v2.txt`/`phrasing-v2`; retain explicit V1 constants bound to `spirits/nash/prompts/phrasing-v1.txt`. `PhrasingPromptRevision::V2` must return the production pair; `V1` returns only the historical pair. Change `architect_phrased` to select V2, keep `architect_phrased_with` and the renderer/parser shared. Migrate V2-only constant references and obsolete API comments; no byte copy, fallback or runtime toggle.
3. **Replay (AC2–3):** Update `crates/maos-bench/src/spirit_replay/{mira,hello_nash,nash_score}.rs` to distinguish ordinary capture from historical selection. Preserve both SHA pairs in the table; change the production association, not any of the four digest values. V2 maps to production text/version and its existing current packet; V1 to historical text/version and its existing historical packet. Keep exact rendered-request, packet, label and model checks and historical admission refusal. Exercise `collection.rs` as inventoried. A swapped version/hash, wrong packet or changed request must fail even when the reply is valid.
4. **Witnesses and proof (AC1–4):** Replace old-default assertions in the two Spirit baseline tests and the two replay modules above. Capture real default requests with in-memory ports, verify full template plus unchanged suffix against the independently measured pins, verify reported versions, and compare explicit V1 and V2 captures. Exercise both 22.8 Spirit tests and hash-bound synthetic archive witnesses. Update `docs/testing/proof-contract.md` with the new current versions, replay-only pairs, no-spend commands and evidence limits. Do not revise the dated 28.4 plan or its private receipt identities. Do not change the corpus manifest, model manifests, price book, custody ledger or cassettes.
5. **Exit (AC5):** Run the commands below; record revision, pass/fail/ignored counts and any environment skip separately. Inspect changed paths for kernel, WIT, lockfiles/dependencies, environment and gate changes. Measure `check-kernel-baseline --json` and `kloc-check --json`. Forecast from reading the touched files: +0 kernel lines (+0.000 kLOC); 22,919 tokei, 81 headroom to alarm, 1,081 to envelope. Unchanged baseline means no `scripts/repin.py` or HISTORY edit; do not re-pin away a deviation.

## Evidence and decisions

Source: `_bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/tickets/story-other-spirits-prompts-and-evals-plan.md`. Citation reconciliation (shorthand → measured headings at base): “Mira signal-v2 candidate” → **Mira signal prompt v2 candidate**, line 307; “Nash phrasing-v2 candidate” → **Nash phrasing prompt v2 candidate**, line 158; joint acquisitions → lines 395–405. These are dated historical facts, not stale production instructions to rewrite.

Operator ruling 2026-12-12: adopt these two measured revisions as a separate production story. No open choice or D-row. The local operator-run Mira collection had one draw on each of 14 cells: raw format 12/12, 71/72 field cells, 11/12 whole rows, both abstentions and 5/5 controls. Nash: one draw for each of 12 advisories, 32/32 actions, zero unsupported assertions or extra actions, 60/60 non-fix fields, 4/4 controls, all gates passed. Agent-family independent labeling/adjudication; no variance estimate, human-label claim, hosted authentication or billing proof. R1 v1 measurements remain misses. A post-adoption live smoke is optional, not authorized or required; no paid run in this story.

## Hermetic exit at implementation (not run at filing)

Use replay only, no record mode or credentials. Keep ignored live tests disabled. The package runs include both Spirit baseline/22.8 tests and the bench synthetic archive cases; record those named witnesses, not just package totals.

```sh
cargo test -p mira --locked --offline
cargo test -p nash --locked --offline
cargo test -p maos-bench --locked --offline
cargo test -p maos-bin --locked --offline --test native_task_22_8 --test eval_spirit_replay_28_4 --test residual_closure_29 --test manifest_model_pin_s1 --test smoke_mira_nash_tcp_8_13
MAOS_INFERENCE_MODE=replay cargo test -p maos-journey-test --locked --offline --test journey_always_on
cargo test -p xtask --locked --offline --test spirit_eval_protocol_28_1 --test model_currency_gate --test prepush_20_16
cargo xtask check-kernel-baseline --json
cargo xtask kloc-check --json
cargo xtask check-ticket-tree --json
```

The xtask targets cover existing protocol/price, manifest currency and proof-doc selection; none pins either production template. The 29.2 custody witness needs local Git history, not provider access. No new gate.

## Closure evidence (2026-12-13)

Mira `signal-v2` and Nash `phrasing-v2` are the production prompts, with the digests in the preflight table unchanged. `spirits/mira/src/task.rs` and `spirits/nash/src/lib.rs` include each v2 file once; V2 evaluation revisions reference those production constants, while `SIGNAL_PROMPT_V1` and `PHRASING_PROMPT_V1` remain for historical replay. Production parsers, manifest pins, memory keys, response shapes, all four template digests and all four packet digests are unchanged.

Independent GPT-family review returned ACCEPT-WITH-FIXES. Both P2s were fixed: Nash replay controls run under each row's revision with a witness test, and the duplicate Mira baseline-test include was removed.

Story 28.3 introduced a clean-checkout regression: `eval_distill_18_3::the_promoted_name_is_refused_for_a_seed_copy_and_an_uncalibrated_recording` depended on a git-ignored local archive through the committed floors record. It now uses a scratch workspace root, retains the refusals and adds a positive control. The Epic 28 candidate branch without this fix is red on a clean checkout for that one test.

**Orchestrator-observed local verification:** `cargo check --workspace --all-targets` was clean. Tests passed for `mira`, `nash`, `maos-bench`, `researcher`, `orchestrator`; maos-bin targets `native_task_22_8`, `eval_spirit_replay_28_4`, `residual_closure_29`, `manifest_model_pin_s1`, `smoke_mira_nash_tcp_8_13`, `eval_distill_18_3`; `maos-journey-test` all targets and `journey_always_on` under replay; and xtask targets `spirit_eval_protocol_28_1`, `model_currency_gate`, `prepush_20_16`, `ci_shape_18_0`. No failures were reported. Seven xtask gates passed; kernel tokei remained 22,919. Exact landing revision and individual test counts were not supplied.

Adoption rests on the 2026-12-12 operator-run local live measurements: one draw per cell and agent-family independent labels/adjudication, not hosted or billing evidence. No post-adoption live smoke was run; it was optional and unauthorized. No new paid spend. Hosted CI was not run. The 29.2 frozen-packet hygiene ledger still does not enroll `orchestrator-v3.json`, `mira-v2.json` or `nash-v4.json`.

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.
