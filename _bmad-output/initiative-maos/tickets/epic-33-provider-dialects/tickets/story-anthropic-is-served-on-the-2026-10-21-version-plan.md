---
title: 'Anthropic is served on the 2026-10-21 version'
type: feature
ticket: 3
created: '2026-12-18'
status: done
baseline_revision: 'c545952bdec509356d72a5db036baa39839ee47f'
route: full
route_source: auto
risk: medium
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
followup_review_recommended: true
context:
  - _bmad-output/initiative-maos/tickets/epic-33-provider-dialects/evidence/anthropic-version-2026-10-21-2026-12-18.md
  - _bmad-output/initiative-maos/tickets/epic-33-provider-dialects/epic-33-provider-dialects.md
warnings: [oversized]
deferred:
  - summary: >-
      `stub_scenes::deadlines_kill_is_bounded_and_verdict_is_shared` failed once in the whole maos-bin run and passed twice alone.
    evidence: |-
      Not in the build-start red list; asserts a `<kill>` call inside a timing window (worker_terminal_facts_17_7/stub_scenes.rs:277) and does not touch the Anthropic path. A repeat of the whole suite on a quiet host would settle it.
    location: >-
      crates/maos-bin/tests/worker_terminal_facts_17_7/stub_scenes.rs:277
    severity: low (unverified)
---

<intent-contract>

## Intent

**Problem:** The first-party Anthropic driver still sends `anthropic-version: 2023-06-01` and, on 4.x models, a caller temperature the new version rejects; judge provenance and evaluation comparability must stay truthful when it flips.

**Approach:** Flip the header to `2026-10-21` for exactly the tool-free single-turn shapes the reviewed note and rulings D1-D6 cover, drop all sampling parameters (recording `SamplingNotSent`), refuse everything else before transport and budget reservation, and prove the delta against committed before-goldens.

## Boundaries & Constraints

**Always:** Before-goldens committed first and pinned by SHA-256; after-goldens derived from them by the stated delta; one profile fact (`served`) carries the version-bounded coverage with the note's source URLs and `verified = "2026-12-18"`; refusals are sanitized and precede transport and budget reservation on every entry point; `Applied` reports what was sent.

**Never:** Kernel source or baseline edits, new dependency/feature/WIT/CI, live calls, other providers' bytes, pin policy, existing cassettes/archives, Bedrock/Vertex, manual `enabled`/`adaptive` thinking, dated snapshots, Fable 5.2, family-grammar extrapolation, a universal `top_p`/`top_k` default, new response parsing. Later tickets 33.1 and 34.1 own Responses and tool turns.

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----------|--------------|---------------------------|----------------|
| Covered 4.x with temperature | `claude-sonnet-4-6`, `Some(0.25)`, cap 32000 | header `2026-10-21`, body equals before-golden minus `temperature`; `Applied` has `SamplingNotSent`, `greedy_applied=false` | Degrade proceeds |
| Covered 5.x, no temperature | `claude-haiku-5-5`, `None` | header flipped, every other byte equal to before | none |
| Zero temperature, Refuse | covered id, `Some(0.0)`, `Refuse` | one sanitized refusal from all four entry points | zero POSTs, zero reservations |
| Uncovered id | dated snapshot, 5.2, future 5.6, undated 4.5 Opus | refused as model refusal | zero POSTs |
| Cap outside served range | cap `0` or above the model ceiling | fixed sanitized refusal | zero POSTs |
| Judge evaluation | covered judge, requested 0.0 | per-evaluation `judge_applied` greedy false and `sampling_not_sent` | old cassettes unchanged |

</intent-contract>

## Code Map

- `xtask/model-profiles.toml` -- `[providers.anthropic] api_version`; family layers gain `served`, docs, `verified`.
- `crates/maos-providers/src/model_profiles.rs`, `model_profiles/facts.rs` -- layer `served` field, load-time validation, `served_api_version` in resolved facts; `known_models.rs`/`admitted.rs` untouched (pin policy).
- `crates/maos-providers/src/request_plan.rs` -- `API_VERSION`, exact served table with output ceiling, `omit_temperature` retired; `PROFILE_VERIFIED`.
- `crates/maos-providers/src/anthropic.rs` -- header, `resolve` refusals (id, cap), sampling always omitted; `temperature_applied` retired.
- `crates/maos-bin/tests/request_plan_parity_31_4.rs`, `crates/maos-providers/tests/{model_resolver_s3b,anthropic_5_5_live_leg_correction,anthropic_2026_goldens}.rs`, `crates/maos-bin/tests/{reasoning_intent_applied_32_1,eval_distill_18_3}.rs` -- parity, goldens, refusal, provenance.
- Do not touch: `crates/maos-kernel-core`, `xtask/kernel-core-baseline.toml`, committed cassettes and Spirit archives, 31.4 and 33.2 before-goldens.

## Tasks & Acceptance

**Execution:**
- [x] Evidence inventory and plan committed before any fixture, profile, header or production edit
- [x] Before-goldens captured on the unchanged tree, SHA-pinned, committed; after-goldens derived and committed
- [x] Profile fact, projection, driver cutover, parity test
- [x] Goldens, delta, refusal, provenance and regression tests; migrate superseded tests
- [x] User-facing evaluation note and steward runbook entry
- [x] Planted reds, whole suites against baseline, kernel proof

**Acceptance Criteria:**
- Given the story's six criteria, when the verify commands and whole suites run, then every filter executes at least one test and no red is new against the build-start HEAD.

## Implementation Notes

No subagent tool exists in this run: the implementation and the review lenses are run sequentially by the builder.

Evidence inventory (before any fixture, profile, header or production edit). Note = `evidence/anthropic-version-2026-10-21-2026-12-18.md`.

| Note row | Reflected as |
|---|---|
| Version released; version history | `API_VERSION` in `request_plan`, profile `[providers.anthropic] api_version`, header; parity test pins both equal |
| Sampling removal, 400 even at defaults (versioning, migration guide) | Driver never sends `temperature`; `Applied` records `SamplingNotSent`, `greedy_applied=false`; `Refuse` intent refuses before transport |
| Thinking matrix, per model (thinking guide) | Existing `thinking.off` facts already equal the matrix; covered shapes O/D/B are those the driver can emit; the layer `served` fact lists the exact ids |
| Manual `enabled` + `budget_tokens` | Driver never emits it; not covered, not added |
| `max_tokens` strict ceiling per call; 128K / 64K (4.5) table | Served cap range `1..=max_output_tokens` per id (profile fact), refused outside; 300K batch ceiling and server-tool aggregates ignored; `max_tokens: 0` refused |
| Default sampling: temperature 1.0, `top_p` 0.99 for named models | User-facing comparability note; no numeric `top_p`/`top_k` assumed |
| `between_tools` only at `high` effort or below; `disabled` high-or-below on Opus 5 / Haiku 5.5 | Driver sends no effort field, so the switch rides the model default effort; parity test pins default effort at or below `high` for every served id that carries `max_effort` |
| Response blocks, stop reasons, usage | Parser unchanged (D5) |
| Not found: universal matrix / `top_p` `top_k` defaults / response delta | D1/D2 exact-id fail-closed; no universal default; no new parser |
| Platform scope (Bedrock restricts to 4.7+) | Excluded (D6); first-party `POST /v1/messages` only |

Rulings applied: Fable 5.2 and undated Opus 4.5 are named by the note but are not in the story's inventory table and the story says no new model is added, so they are refused; the two dated declared ids are refused (dated snapshot not established). Twelve ids are served.


Run notes (observed):
- Baseline at c545952bdec509356d72a5db036baa39839ee47f: xtask 1399 passed, maos-providers 200, maos-bench 161, maos-eval 131, maos-bin 2008 passed with 10 failed tests in the four known red binaries (`crypto_real_boot_20_13`, `directed_task_22_4`, `spawned_scope_17_3c`, `wasm_skill_authoring_20_8`); list saved and compared.
- After (c3bcf1c2 less the last two test-only commits, whole suites): xtask 1399, maos-providers 206 (208 at HEAD), maos-bench 161, maos-eval 131, maos-bin 2010 passed; the same 10 reds plus one timing test (`stub_scenes::deadlines_kill_is_bounded_and_verdict_is_shared`) that passed twice alone (deferred, unrelated).
- Design: the profile gains a layer fact `served = { api_version, ids }` (not merged, not inherited); the loader checks it against the provider `api_version` and the layer's `declares`; resolved ids it names carry `served_api_version`. The driver's compact table (`request_plan::SERVED`, ceilings from `max_output_tokens`) is pinned to it by the parity test, including an exhaustive spelling scan. Twelve ids are served; dated snapshots, Fable 5.2, undated Opus 4.5, later undeclared versions and every other grammar match are refused with the existing sanitized model refusal; a cap outside `1..=ceiling` or a requested temperature under `Refuse` is refused with fixed text. No enum or error variant was added, so no consumer or kernel arm changed.
- `RequestPlan::omit_temperature` and `anthropic::temperature_applied` were removed: sampling is omitted for every served id, so neither carries a decision any more (callers were tests only).
- Golden evidence: before-set `anthropic_wire_before_33_3.txt` (378 cases, 14 declared ids x 3 temperatures x 3 intents x 3 caps, header and body) captured on c545952b through a counting transport and pinned by SHA-256 together with the earlier `anthropic_wire_goldens_31_4.txt` (162 cases); the after-set was derived from the before-set with an independent script (header flip, deletion of `temperature`/`top_p`/`top_k`; 324 cases kept, 54 dated-id cases have no after line), diffed (only the 54 removed lines and the header comment differ outside the stated delta) and committed before the cutover. Live bytes equal the after-set line for line; the earlier set is checked by structural delta (72 served cases) and refusal (90 cases).
- Steward: evidence file `xtask/model-profile-evidence/2026-12-18-anthropic.toml`; 36 routine fact changes were declared, the golden regenerated and the declaration file emptied again. No escalation (no sampling or thinking fact moved in the profile).
- Unchanged by this run: kernel source and baseline (proof below), committed cassettes, Spirit archives, `kimi_chat_bodies/*`, `anthropic_wire_goldens_31_4.txt` (digest-pinned).

Migrated tests and why:
- `anthropic_5_5_live_leg_correction`: the earlier byte-golden test pinned the old header and 4.x temperature, so it became the delta-or-refused check; `sampling_parameters_are_omitted...` now covers served ids only; `older_models_keep_their_requested_temperature` and the forward-inheritance test pinned the superseded contract and were replaced by the served-table tests; the configured default and the quoted header example moved to the served spelling and the sent version.
- `model_resolver_s3b`: the omit flag became the served flag. `known_models_s5`: Anthropic grammar-only ids are no longer served by the driver. `error_body_rejection_live_leg` and the driver unit tests: dated configured default became `claude-haiku-4-5`. `request_plan_parity_31_4`: sampling parity replaced by served and shape parity. `reasoning_intent_applied_32_1`: `profile_verified` follows the reviewed date. `model_profile_diff_s3c`: its planted tree also trims the served ids the layer declares.

Planted reds (real tree, restored from a copy; plant / red / restore wall-clock): sampling reintroduced (0s/2s/0s, 5 reds), thinking type changed (0s/1s/0s, 3), cap changed (0s/1s/0s, 6), greedy claimed (0s/1s/0s, 1), header reverted (0s/2s/0s, 3), cap refusal skipped (0s/1s/0s, 1), served table gained an id (0s/6s/0s, parity red after the exhaustive scan was added; the first version stayed green and was strengthened), judge provenance greedy claim (0s/5s/0s, 1), preflight skipped so refusal follows the reservation (0s/12s/0s, 2), credential check dropped from the preflight (0s/~2s/0s, 1), switch gains a budget field (0s/~2s/0s, 5), served check removed (0s/~2s/0s, 4). Each restore was confirmed with an empty `git diff --stat`.

Proofs: `git diff --stat c545952b..HEAD -- crates/maos-kernel-core xtask/kernel-core-baseline.toml` is empty; `check-kernel-baseline` PASSED (29349 lines, 89 files, pinned 29349); `git diff --stat c545952b..HEAD -- crates/maos-providers/tests/fixtures/kimi_chat_bodies crates/maos-providers/tests/fixtures/anthropic_wire_goldens_31_4.txt crates/maos-journey-test spirits` is empty. rustfmt `--check` clean for maos-providers, maos-bin and xtask; clippy (lints capped to warnings because of a baseline deny in `maos-bin/src/purge.rs`) shows nothing on added lines after one fix.

## Plan Change Log

## Review Triage Log

### 2026-12-18 - Review pass
- verdicts: 5 findings - high 0, medium 2, low 2, false 0, maybe-false 1
- findings:
  - `[medium]` `[patch]` The served-table drift check sampled only declared and boundary ids, so a table entry for an unlisted id (a planted `claude-fable-5-2`) stayed green - the exhaustive spelling scan was added and the plant is now red.
  - `[medium]` `[patch]` No test pinned the thinking shapes a served model can be sent, nor the refusal of an unserved configured default - `thinking_shapes_stay_inside_the_covered_table` and `an_unserved_configured_default_is_refused_before_the_wire` were added and planted.
  - `[low]` `[patch]` Added comments and a test name carried ticket references and chronology - rewritten; the new profile and runbook text names none.
  - `[low]` `[patch]` A new budget test used field assignment after `Default::default()` (clippy) - rewritten as struct initialization.
  - `[maybe-false]` `[defer]` One timing test in maos-bin failed once in the whole run - see `deferred`.

## Design Notes

Coverage is the exact declared undated ids of the note's matrix (12 ids); everything else the profile resolves is refused. The driver sends no effort field, so a `disabled`/`between_tools` switch always goes out at the model's default effort (at or below `high` for those models); the parity test pins that. Sampling is omitted for every served id because the version removes it.

## Verification

**Commands:**
- `cargo test --locked --offline -p maos-providers --test anthropic_5_5_live_leg_correction anthropic_version_2026_10_21` -- 8 passed
- `... anthropic_2026_goldens` -- 3 passed
- `cargo test --locked --offline -p maos-providers --test recorded_completion_28_4` -- 10 passed
- `cargo test --locked --offline -p maos-bin --test eval_distill_18_3 judge_applied` -- 1 passed
- `cargo test --locked --offline -p maos-bin --test request_plan_parity_31_4` -- 6 passed
- `cargo run --locked --offline -p xtask -- check-kernel-baseline` -- PASSED

## Auto Run Result

Status: built

- Summary: Anthropic is served on `anthropic-version: 2026-10-21` for twelve exact ids; `temperature`, `top_p` and `top_k` are never sent and a requested temperature is recorded as `sampling_not_sent` with `greedy_applied=false`; every other id, an out-of-range cap and a temperature under `Refuse` are refused before transport and before the budget reservation on all four entry points. A profile `served` layer fact (with the note's source URLs and `verified = "2026-12-18"`) carries the coverage; judge provenance and the evaluation comparability note follow.
- Files changed: `xtask/model-profiles.toml` (version, `served` layers), `crates/maos-providers/src/{model_profiles.rs,model_profiles/facts.rs,request_plan.rs,anthropic.rs}`, golden and evidence data under `xtask/` and `crates/maos-providers/tests/fixtures/`, the provider, bin and xtask tests listed above, `docs/research/spirit-evaluation-protocol.md`, `docs/runbooks/model-profile-steward.md`.
- Review: quick lens run by the builder (no subagent tool): 4 patched (2 medium, 2 low), 1 deferred, 0 rejected.
- Follow-up review recommended: true - two medium findings were patched in-run and no independent reviewer has read the profile loader change or the served-table mirror.
- Verification: see Verification and Implementation Notes; baseline and whole-suite comparison recorded there.
- Residual risks: whole maos-bin was not re-run after the last two test-only commits (their binaries and the verify commands were); the deferred timing test.

## Review fix round

An independent review rejected the first build; this round applies every finding. Frontmatter stays `status: built`.

- **1 Live distill result line.** The result line now carries the judge provenance of its recording: the observed aggregate of the first pass of each finding for a live record, and the same aggregate read back from the recording's per-entry applied records for a replay (`Provider::recorded_applied`, implemented by the cassette replay driver; v1 and seed entries are `unrecorded:pre_s6_replay`, so historical evidence keeps its previous line). The sidecar still aggregates every pass; for one pass the two are equal. `xtask` re-derives and accepts the line (strict comparison and the `calls == judge_calls` rule). The old test that pinned `unrecorded` now asserts the line equals the sidecar (`recorded`, `greedy_applied` false, `sampling_not_sent`).
- **2 Live judge preflight.** A live (record) run refuses a judge the sent version does not serve before any survey is paid for, through `request_plan::serviceable` (the driver's own served table; no transport). Replay stays independent of the served set. Test counts survey and judge calls separately: both zero; the committed seed still replays under the same config.
- **3 Shipped examples.** `templates/spirit-rust` and `examples/example-spirit` pin `claude-haiku-5-5`; `xtask/model-currency.toml` replacements name served ids and its comments state that `allowed` is currency, not driver service. `examples/workflows/catalog.toml` keeps the dated pin because its committed cassettes were recorded against it (replay only); the workflow README now says live Anthropic use needs an isolated copy with a served id. No cassette, fixture or catalog byte changed. A parity test scans the real manifests, templates, examples and catalogs: every Anthropic pin is served, except the one replay catalog pin that a committed cassette names.
- **4 Sampling contract.** New profile sampling value `removed` (effective behavior on the provider's sent `api_version`); every Anthropic sampling declaration says it (redundant later redeclarations dropped; the Opus 4.5 baseline also cites the versioning and migration sources, `verified` 2026-12-18). The steward's pinned comparison already includes `sampling`, so the 36 Anthropic pinned ids escalate: 36 sampling decision rows were recorded in `xtask/model-profile-steward-decisions.toml`. **The approver on them is `operator-delegated (orchestrator ruling, operator instruction 2026-12-18)`; it is not a personal approval and the human operator must ratify or reject these rows.** The golden and baseline were regenerated through the steward; the parity test asserts `removed` for every declared Anthropic id.
- **5 Served table.** The parity test compares the complete runtime table (`request_plan::served_table`) with the flattened `served` declaration entry for entry (ids, ceilings, cardinality, duplicates); the sampled-spelling search is gone. Planted stray entry is red.
- **6 Budget spy.** The policy ceiling is raised so the worst-case liability passes; the test asserts the driver's own refusals (cap range, sampling under `Refuse`) and adds priced dated and future ids (`ModelPinRefused`), all with zero POSTs, spend and reservations. The `operator_plane_24` filter was added to entry 3 `verify` and to the story's verify line, together with the two new filters below.
- **7 Omitted-effort evidence.** Vendor documentation does state the defaults (Effort page, retrieved 2026-12-18): Opus 5 `high`, Sonnet 5.5 `high`, Haiku 5.5 `medium`, all within the "high or below" bound of their switches. They are quoted in an addendum to the evidence note; no id was removed from the served table and no golden row changed. Default-intent requests send the switch for Sonnet 5.5 and Haiku 5.5; Opus 5's `disabled` is only sent for an explicit Off intent.
- **8 Exact overlay on a served id.** Rejected at load (`an exact entry would drop the served fact`); loader test plus planted red.
- **9, 10** The comparability note names the four models whose earlier requests carried a temperature; the evidence and chronology comments describe the current invariants only.

New verify filters (entry 3 and the story): `-p maos-bin --test operator_plane_24 a_request_the_sent_api_version`, `-p maos-bin --test eval_distill_18_3 a_judge_the_sent_version`, `-p maos-providers --test model_profiles_s3a an_exact_overlay`.

Planted reds this round (plant, red, restore from a copy; restores confirmed by `git diff --stat`): line provenance forced `unrecorded` (6+ reds in `eval_distill_18_3`); live judge preflight disabled (1); shipped template back to the dated pin (1); Fable baseline sampling back to `non-default-rejected` (1); stray served-table entry (1); driver cap refusal removed (budget spy, 1); overlay check disabled (1).

## Operator exception (2026-12-18)

The operator (Myoungki Jung) explicitly excepts this ticket from any separate pre-cutover person review of the before-goldens and vendor evidence. The independent reviewer's recomputation of the goldens and its review of the profile facts against the checked-in evidence note stand in for it, as recorded in the review rounds above. The exception covers the review step only; the facts remain documented-shape facts from `evidence/anthropic-version-2026-10-21-2026-12-18.md`, and no live vendor validation was performed.
