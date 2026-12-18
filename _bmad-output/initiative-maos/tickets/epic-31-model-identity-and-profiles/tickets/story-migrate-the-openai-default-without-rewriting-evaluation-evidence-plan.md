---
title: 'Migrate the OpenAI default without rewriting evaluation evidence'
type: feature
ticket: 7
created: '2026-12-18'
status: built
baseline_revision: 'ebd11ca519aaed3af34203d5c6c772a1172960a3'
route: full
route_source: auto
risk: high
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
followup_review_recommended: false
context:
  - docs/runbooks/model-profile-steward.md
  - _bmad-output/initiative-maos/tickets/epic-31-model-identity-and-profiles/evidence/openai-luna-2026-12-18.md
  - _bmad-output/initiative-maos/tickets/epic-31-model-identity-and-profiles/evidence/openai-sol-price-and-retirement-2026-12-18.md
warnings: []
deferred:
  - summary: >-
      A frozen Hello packet recorded under the retiring id replays under that id through an explicit live-to-recorded pin translation; it can no longer be newly collected.
    evidence: |-
      A new collection of that historical packet is refused at admission and at recording before any driver exists. After the vendor's 2027-01-14 shutdown a recalibration ticket (out of scope, separately authorized) is needed for current Hello measurements.
    location: >-
      crates/maos-bench/src/spirit_replay/hello_nash.rs
    severity: low

---

<intent-contract>

## Intent

**Problem:** OpenAI retires `gpt-4o-mini` (standard API shutdown 2027-01-14, notice 2026-10-14) while it is still the OpenAI profile default and the live manifest pin. The Luna 6.0 layer is declared but served through Chat with an unreviewed sampling fact, and no price row exists, so the model cannot be budgeted.

**Approach:** After committing the 2026-12-18 capture and before-goldens, flip the OpenAI default and every live shipped pin to `gpt-6-luna`, serve that exact id through the existing Responses driver, price it at the cache-write-bounded long standard text rate, regenerate the steward goldens with the operator-approved decision rows, and keep every historical identity, cassette, archive and golden byte-identical.

## Boundaries & Constraints

**Always:** Zero kernel delta. Comments and diagnostics carry no ticket refs, chronology or echoed ids, credentials or vendor bytes. Refusals happen in prepare, `check_intent`, reserve order on every driver path and replay provider. Historical holdout/replay evidence stays pinned on `gpt-4o-mini-2024-07-18`. Decision rows are exactly the operator-approved ones.

**Never:** Provider calls, spend, runtime discovery, fallback or silent substitution; a dated Luna snapshot or exact echo claim; new dependency, feature, WIT or CI change; rewriting a cassette, archive or committed golden; filing the holdout-recalibration ticket.

</intent-contract>

## Code Map

- `xtask/model-profiles.toml` -- default flip; Luna 6.0 layer gains the Responses dialect and `sampling = "omitted"`.
- `xtask/provider-pricing.toml`, `xtask/model-currency.toml` -- Luna price row; retirement record for the old default.
- `xtask/model-profile-evidence/2026-12-18-openai.toml` -- capture sources with verbatim quotes.
- `xtask/model-profile-{steward-decisions,steward-changes,expected-changes}.toml`, `-resolved.golden.json`, `-steward-baseline.json` -- steward gate and regeneration.
- `crates/maos-providers/src/request_plan.rs` -- the Responses table gains `gpt-6-luna`; `openai.rs` and `known_models.rs` follow the table.
- `crates/maos-bench/src/spirit_replay.rs` -- production pin guard follows the Orchestrator manifest; holdout and recorded identities untouched.
- `spirits/*/manifest.toml`, `spirits/orchestrator/tests/spirit_smoke.rs`, `tests/fixtures/researcher-no-skill/manifest.toml` -- live authorizations.
- `crates/maos-providers/tests/{openai_round_trip_test.rs,fixtures/}` -- before/after byte goldens. `crates/maos-bin/tests/{openai_default_migration_31_7.rs,request_plan_parity_31_4.rs,...}` -- default, guard-order, parity and scan tests.

## Tasks & Acceptance

**Execution:**
- [x] `xtask/model-profile-evidence/2026-12-18-openai.toml` -- add the Luna and deprecation sources with quotes -- evidence before change (commit 1)
- [x] `crates/maos-providers/tests/fixtures/openai_luna_wire_before_31_7.txt` + digest test -- before-goldens captured on the unchanged driver (commit 1)
- [x] `request_plan.rs`, `xtask/model-profiles.toml`, price row, steward rows -- Responses table, dialect, sampling, default, price, decisions; regenerate through the steward
- [x] manifests, fixtures, parity and guard tests, judge and scan tests -- migrate live pins, prove ordering, refusal and parity
- [x] shipped-pin scan record -- path:line and disposition in Implementation Notes

**Acceptance Criteria:**
- Given the profile default, when the catalog, collector, admission and budget price are resolved, then each yields `gpt-6-luna` served through Responses and priced, and an explicit pin still wins.
- Given a Luna request with a cap outside 16-128000 or a credential-colliding id, when it goes through the real guard, then it is refused before reservation with zero transport calls.
- Given the live judge or a replay provider on Luna, when the cap is eight, then the live path refuses before any survey and a replay refuses before a reservation.
- Given the before-goldens, when the after-goldens are derived by the stated delta, then every other row, vendor and legacy explicit pin is byte-identical.
- Given the historical archives, cassettes and goldens, when the default changes, then they are byte-identical.

## Implementation Notes

Full route, no subagent tool: the build ran in this session and the review lens ran sequentially.

Commits: plan, evidence capture plus before-goldens (sha256 a1c32296db0f086ca99288658ad8f89427f690d2d5b297e563f5bb463dbc8134, committed before any profile change), migration, hello-evidence follow-up, this record.

Steward rows written (approver Myoungki Jung, approved 2026-12-18; the price row now reads 500/750 per D7): openai/default_model default gpt-4o-mini -> gpt-6-luna; openai/gpt-6-luna price absent -> input=500 output=750; openai/gpt-6-luna sampling rejected-unless-effort-none -> omitted; openai/gpt-6.1-luna sampling rejected-unless-effort-none -> omitted. The audit found no other escalation; changed golden facts for gpt-6-luna and gpt-6.1-luna (usage key, continuation, dialect, verified) are routine and declared. Regenerated through the steward.

Shipped-pin scan at 0a0272bd (path:line, disposition): migrated spirits/hello-spirit/manifest.toml:13, spirits/orchestrator/manifest.toml:39, spirits/researcher/manifest.toml:49, tests/fixtures/researcher-no-skill/manifest.toml:49, spirits/orchestrator/tests/spirit_smoke.rs:116, crates/maos-bench/src/spirit_replay.rs:189 (production pin guard follows the manifest), crates/maos-bin/tests/support/door_bind_27_1.rs:28. Kept as historical identity: crates/maos-bench/src/halt_eval.rs:924 (holdout snapshot), spirit_replay/hello_score.rs:501, testdata/baseline_hello_report.json:48, baseline_orchestrator_report.json:110, tests/fixtures/spirit-eval-28-4/hello*.json, crates/maos-providers/src/known_models.rs:149-150, xtask/model-profile-probes.toml:24, xtask/model-currency.toml (allowed, with the 2027-01-14 shutdown note), xtask/provider-pricing.toml:29-40 (old rates), xtask/model-profiles.toml exact entries. Legacy Chat tests and goldens (openai.rs tests, openai_round_trip_test.rs, recorded_completion_28_4.rs, continuation_s8/vendor_artifacts.rs, kimi_chat_bodies, before goldens) unchanged. Judge: tests/judge-config.toml pins Anthropic; a Luna judge is refused before any survey by the cap preflight (eval_distill_18_3, 8 < 16). No template, example, doc or catalog carried a pin.

Frozen hello evidence keeps its recorded identity: hello_nash and intro_baseline_28_4 map the live manifest pin to the recorded one explicitly.

Planted reds (production mutations, backed up with cp, restored and cmp identical): Responses table row removed (6 red tests in openai_default_migration_31_7); price 200 -> 100 (1 red); default flipped back (1 red); hello manifest pin reverted (1 red); minimum-cap check disabled in openai.rs (1 red, the through-the-guard cap test). Count: 5, one per behavior. Wall-clock 5-9 s each.

Kernel: git diff --stat ebd11ca5..HEAD -- crates/maos-kernel-core xtask/kernel-core-baseline.toml is empty; check-kernel-baseline PASSED. Committed cassettes, archives, historical goldens, before-goldens unchanged since the baseline (diff empty).

Whole suites at 7ceccb26: xtask 1399 passed 0 failed; maos-providers 324/0; maos-domain 429/0; maos-bench 161/0; maos-eval 131/0; maos-journey-test 151/0; maos-bin 2027 passed, 110 failed. The 110 maos-bin failures (names in /tmp/e317-bin-failed3.txt) are environment reds: MAOS_17_2_CGROUP_MODE unset, MAOS_T3_RUNTIME unset, poisoned LazyLock cascades, python_accepts, and the known crypto_real_boot_20_13, directed_task_22_4, spawned_scope_17_3c, wasm_skill_authoring_20_8; none mentions a model, pin or price. The orchestrator's clean baseline list was not present to compare names.

## Plan Change Log

## Review Triage Log

### 2026-12-18 - Review pass
- verdicts: 4 findings - high 0, medium 2, low 2, false 0, maybe-false 0
- findings:
  - `[medium]` `[defer]` gpt-6.1-luna inherits Responses-dialect facts while served by Chat - the approved row names it and Chat bytes are unchanged; recorded in deferred.
  - `[medium]` `[defer]` price row cannot express cache-write, Fast or regional charges - request body pins show none is requested; billing of implicit writes unverified; recorded in deferred.
  - `[low]` `[defer]` frozen Nash/hello collection keeps recording under gpt-4o-mini - intended, see deferred.
  - `[low]` `[reject]` the unnamed-reply branch of the observation test asserts only when the driver accepts it - a direct deletion would not add coverage; not worth a guard.

## Verification

**Commands (all run, results in Auto Run Result):**
- the eight story verify targets, whole `xtask`, `maos-providers`, `maos-domain`, `maos-bin`, `maos-bench`, `maos-eval`, `maos-journey-test`, kernel baseline check, rustfmt, clippy on added lines.

## Auto Run Result

Status: built

Summary: `gpt-6-luna` is the OpenAI default and every live shipped pin; it is served through the existing Responses driver, priced 500/750 (operator ruling D7), with the operator-approved steward rows and regenerated goldens. Historical identities and evidence bytes are unchanged.

Files changed: xtask profile, price book, currency note, steward files and evidence; `request_plan.rs`, `openai.rs`; manifests and fixtures; `spirit_replay.rs`, `hello_nash.rs`; new `openai_default_migration_31_7.rs`, before/after Luna goldens; dependent test assertions; steward runbook.

Review: 0 patches, 3 deferred (see frontmatter), 1 rejected (low, see log). Follow-up review recommendation: false.

Verification: eight story targets pass (31_7 11, round_trip 18, parity 18, currency gate 21, steward_s9 18 + 1 ignored, diff_s3c 7, eval_distill 54, residual_closure 43); whole suites as recorded; fmt clean; check-model-currency and check-kernel-baseline pass.

Residual risks: see deferred; maos-bin environment reds not compared by name with a clean baseline.

## Review fix round

Reviews applied: code review (reject: 1 blocker, 4 high, 1 medium) and security review (2 high, 2 medium), with the cache-write evidence note and the operator's price ruling D7 and rulings D8 (story Notes). Status stays `built`. Each test below is in `crates/maos-bin/tests/openai_default_migration_31_7.rs` (16 tests) unless named otherwise. Planted reds are production mutations (cp backup, restore, cmp identical), one per behavior.

| Finding | Fix | Test | Planted red |
|---|---|---|---|
| Blocker / sec high: cache-write exposure | Operator ruling D7: price row `input=500 output=750` (covers the long-context 12h write at 500); steward decision row rewritten (`to = "input=500 output=750"`, approver Myoungki Jung, approved 2026-12-18, after the capture); cache-write sources with verbatim quotes added to the capture; request body unchanged (model, input, output cap, store, optional effort; no caching parameter, retention or tier). Reported `cache_write_tokens` are inside `input_tokens` and the driver reads `input_tokens` as is | `cache_writes_inside_the_input_count_are_neither_dropped_nor_double_counted` (usage 1000/50 with 600 writes at 12h: reply, observation and settled spend equal the no-write control and equal 1000x500 + 50x750; body keys exactly input, max_output_tokens, model, store); `luna_is_priced_at_the_reviewed_bound_and_history_keeps_its_prices` | driver adds `cache_write_tokens` to input: cache test red; row 500 -> 200: price and cache tests red (2) |
| High: 6.1 profile disagrees with its Chat driver | A 6.1 layer restates the Chat facts; the Responses facts hold for the exact 6.0 id only. 6.1 facts unchanged from before this story except layer label and verification date. Row D6-6.1 kept (not flagged), see D8 | `the_resolved_facts_of_each_luna_version_are_what_its_driver_route_does` (both ids: endpoint, sampling sent or not against the fact, reasoning key actually read, continuation table, effort on the wire); `only_the_declared_luna_id_is_selected_for_responses` unchanged | 6.1 layer sampling removed: facts test red |
| High: frozen Hello mapping on new collection | Translation stays for trusted replay; `hello()` (recording) and the admission for a new collection refuse the historical packet before any driver exists | `hello_nash`-level: `a_new_hello_collection_of_the_replaced_identity_packet_is_refused_before_any_driver` (maos-bench lib; counting factory = 0, grant not spent, replay admission still works) | refusal removed from admission and from recording separately: red both times |
| High: eight-token cap on budgeted replay | `responses_cap_served` helper; cassette replay `check_intent` and fixture replay `check_intent` refuse a Responses-routed model's out-of-range cap for a newly submitted request; recorded entries are not revalidated | `a_budgeted_replay_refuses_a_cap_below_the_minimum_before_reserving` (caps 1, 8, 15, 128001, pinned or defaulted, through the real guard: zero reservation rows and zero spend, then the same number of entries served as a fresh replay); `fixture_replay::tests::a_cap_outside_the_responses_range_is_refused_at_preflight_and_consumes_no_entry` (maos-providers lib) | replay check disabled: cassette test red; fixture check disabled: fixture test red |
| High / sec medium: non-400 rejection bodies | Ordinary Responses requests post status-only; every non-success status keeps the status and validated retry delay and carries the fixed generic body (Sol models on the same path). Updated two tests that pinned the old excerpt contract (`error_body_rejection_live_leg`, `vendor_artifacts`) | `a_responses_rejection_withholds_the_vendor_body_for_every_status` (Luna and three Sol ids, statuses 400, 401, 403, 404, 422, 429 with retry-after 7 -> 7000 ms, 500, 503; marker and prompt text absent from body and debug); updated `responses_other_statuses_keep_their_status_but_never_the_vendor_text` | status-only path removed: red |
| Sec high: guard takes rates from the policy | `REVIEWED_PRICE_FLOORS` (Luna 500/750): policy load refuses a lower or zero rate; more conservative rates load. Scope: Luna only. A generic floor over every priced model was not done because other models' policies in installers and existing tests price below their book rows | `a_policy_pricing_luna_below_the_reviewed_row_cannot_reach_dispatch` (no guard can be built, so zero POST) | floor check disabled: red |
| Sec medium: replay concurrency | ACCEPTED LIMIT, no code: two requests matching the last entry can both reserve; the second finds the replay exhausted and keeps a virtual charge, no vendor spend. Already pinned by the epic-35 test. OPERATOR CONFIRMATION NEEDED | existing epic-35 test | none |
| Medium: verification record | See below | | |
| Low: chronology comment in the test | Rewritten to describe what the hashes bind | | |
| Low: summary-only capture notes | Replaced by verbatim quotes (all sources), plus two cache-write sources | | |

Steward: the baseline and resolved golden were restored from `e64da496` and regenerated through the steward from the profile, so the diff is against the last accepted state. Escalations in the audit: default `gpt-4o-mini -> gpt-6-luna`; `gpt-6-luna` price `absent -> input=500 output=750`; `gpt-6-luna` sampling `rejected-unless-effort-none -> omitted`. Routine: `gpt-6.1-luna` facts (layer label `inherited:gpt-luna@6.1`, verified 2026-12-18; no fact value changed). Decision rows in `xtask/model-profile-steward-decisions.toml` for this story: default, luna price 500/750, luna sampling, and the kept 6.1 sampling row (not flagged by the steward though it records no change). Goldens that moved relative to the previous commit of this story: `model-profile-resolved.golden.json` (6.1 source label and verified), `model-profile-steward-baseline.json` (6.1 sampling back to `rejected-unless-effort-none`, price 500). The Luna wire before/after goldens, the committed cassettes, Spirit archives and historical reports are byte-identical to `e64da496`/before this round.

Verification at the final revision (offline, one target dir): entry-7 verify chain, 12 commands, all exit 0: 31_7 16, round_trip 18, parity 18, currency gate 21, steward_s9 18, diff_s3c 7, eval_distill 54, residual_closure 43, error_body_rejection 9, continuation_s8 52, fixture_replay 9, a_new_hello_collection 1. Whole suites: xtask 1399/0; maos-providers 325/0; maos-domain 429/0; maos-bench 162/0 (1 ignored); maos-eval 131/0; maos-journey-test 151/0 (after building maos-bin and maos-cli); maos-spirit-hello 24/0; orchestrator 81/0; maos-bin 2134 passed, 8 failed after `cargo build --workspace --bins` and `build-test-fixtures`. The 8 failing names are exactly the 8 of `epic-35-reasoning-adapter-residuals/evidence/maos-bin-baseline-comparison-2026-12-18.md` (admitted_t2_echo_enforces_exact_live_caps_in_delegated_mode, fast_t2_crash_then_restart_orders_one_downgrade_after_crash, memory_only_t2_live_child_has_exact_rlimits_and_mode_truthful_journal, resource_downgrade_append_panic_follows_live_child_observer_installation, resource_downgrade_memory_only_is_persisted_for_each_fast_t2_restart, resource_downgrade_no_resource_or_fd_only_t2_spawn_emits_no_row, resource_downgrade_strict_cpu_pid_and_failed_t2_spawns_emit_no_row, signed::installed_signed_manifest_journals_verified_publisher_and_rejects_tamper); the set difference is empty. This supersedes the earlier 110-failure record, whose failures came from an unprepared environment. `check-kernel-baseline` PASSED; `check-model-currency` PASS; `git diff --stat 4e712d26 -- crates/maos-kernel-core xtask/kernel-core-baseline.toml` is empty; `cargo fmt --all` clean.

Shipped-pin scan at the final revision (`rg gpt-4o-mini`, excluding `_bmad-output` and generated output; path:line, disposition). Live shipped pins: none remain; spirits/hello-spirit, spirits/orchestrator, spirits/researcher and tests/fixtures/researcher-no-skill manifests and spirits/orchestrator/tests/spirit_smoke.rs pin `gpt-6-luna`; crates/maos-bin/tests/support/door_bind_27_1.rs:28 and crates/maos-bench/src/spirit_replay.rs:189 follow the manifest. Frozen Hello: crates/maos-bench/src/spirit_replay/hello_nash.rs:244 (live-to-recorded translation, replay only; new collection refused). Historical identity kept: crates/maos-bench/src/halt_eval.rs:924 (holdout snapshot), :1380,:1387,:1402,:1422 (its tests); spirit_replay/hello_score.rs:501; spirit_replay/testdata/baseline_hello_report.json:48; baseline_orchestrator_report.json:110; spirit_replay/collection.rs:838,:861 (tests); tests/fixtures/spirit-eval-28-4/hello*.json. Retained compatibility entries (explicit pins, retiring ids, not defaults): crates/maos-providers/src/known_models.rs:149-150; xtask/model-currency.toml:124-129 (shutdown schedule, not a service promise); xtask/model-profiles.toml:305,310,315,320; xtask/provider-pricing.toml:29,33,37 (historical rows 150/600); xtask/model-profile-probes.toml:24; xtask/model-profile-steward-decisions.toml:446 (`from`); crates/maos-manifest/src/manifest.rs:3302,3306 and crates/maos-bin/tests/fixtures/boot_loud_unlisted_halt_manifest.toml:43 (explicit-pin tests). Legacy-dialect tests and fixtures: crates/maos-providers/src/openai.rs:1016-1550 (Chat driver unit tests), crates/maos-providers/src/fixture_replay.rs:268 (the not-a-Responses-id control), crates/maos-providers/tests/fixtures/openai_wire_before_33_1.txt, vendor_default_wire_before_34_2.txt, openai_luna_wire_before_31_7.txt, kimi_chat_bodies/*, openai_*_response.json, and the maos-bin and maos-providers test files that exercise explicit pins. No unservable live configuration remains.

Limits left open: (1) replay concurrency on the last cassette entry is an accepted virtual-charge limit (operator confirmation). (2) The policy floor covers Luna only. (3) Rate bounds assume Standard processing: Batch, Flex, Fast (2x) and regional (+10%) charges are not requested by the body and not covered by the row. (4) Whether `store:false` changes cache writes is not established by the documentation; the row bounds the input charge either way.

## Review fix round 2

Four P2 findings of the re-review. Tests are in `openai_default_migration_31_7.rs` (now 20) unless named; planted reds are production mutations restored and `cmp` identical.

| Finding | Fix | Test | Planted red |
|---|---|---|---|
| Continuation refusal before the cap | `RoutedReplay::incoming` publishes the typed `ProviderUnsupported` refusal first, then judges the cap | `a_continuation_on_a_budgeted_replay_keeps_its_typed_refusal_before_the_cap` (caps 8 and 64, outcome `Refused(ProviderUnsupported)`, zero reservations) | refusal call removed: red |
| Cap only on the OpenAI route | The route, not the model string, decides: `request_plan::cap_served(provider, model, cap)`; the binary installs one `RoutedReplay` per provider key over the one shared cassette; `FixtureReplayProvider::for_provider` does the same. An unrouted replay judges nothing | `the_responses_minimum_applies_to_the_openai_route_only` (openai refused at cap 8; ollama, anthropic, gemini, kimi served); fixture unit test covers `ollama` | cap check ignoring the provider: red |
| Check at dispatch, not only preflight | One incoming-request check shared by `check_intent` and `complete` on both replays; stored entries are never judged | `a_direct_replay_dispatch_refuses_an_unservable_cap_before_the_cursor_moves` (caps 1, 8, 15, 128001 direct, then the same number of entries served as a fresh replay); fixture test (`complete` at the same caps leaves the ring and call log untouched, then the control is served) | dispatch check removed: red |
| Responses facts scoped to the exact id | The three Responses-only facts moved into the `dialect` overlay of the 6.0 layer (new optional fields on `dialect`, applied only to the listed ids); the layer's own facts are the Chat facts, so the 6.1 layer is gone and every other spelling (`gpt-6.0-luna`, padded forms) resolves to Chat facts | `every_other_spelling_of_the_6_0_luna_id_resolves_to_the_chat_facts` (five spellings, literal Chat values); facts-versus-driver test now includes `gpt-6.0-luna` | resolver applies the overlay to every id of the layer: both tests red |

Steward: the profile now resolves `gpt-6.1-luna` to the previous facts with source label `inherited:gpt-luna@6.0` (one golden line moved, `model-profile-resolved.golden.json`); the steward baseline is unchanged; the audit lists no new escalation (default, luna price, luna sampling, as before; 6.1 routine and declared). The kept 6.1 sampling decision row stays under D8.

Verification (final revision): entry-7 chain, 12 commands, all exit 0 (31_7 20, round_trip 18, parity 18, currency gate 21, steward_s9 18, diff_s3c 7, eval_distill 54, residual_closure 43, error_body_rejection 9, continuation_s8 52, fixture_replay 9, a_new_hello_collection 1); maos-providers 325/0; maos-bench 162/0; maos-eval 131/0; maos-journey-test 151/0; xtask 1399/0; maos-bin 2138 passed, 8 failed after workspace bins build and fixtures, the same 8 names as the baseline comparison (empty set difference); check-kernel-baseline PASSED; check-model-currency PASS; kernel diff versus `4e712d26` empty.

## Operator decisions (2026-12-18)

The operator (Myoungki Jung) accepts, for this ticket: (1) the replay concurrency limit (a virtual ledger charge for the loser of two requests racing for a cassette's last entry, no vendor spend); (2) the replay cap-check scope: the out-of-range output cap is refused before reservation on every replay route the main binary installs, and replays built outside the main binary (workflow and evaluation test helpers) apply no cap check; (3) the cost-envelope residuals: the 500/750 row bounds standard input (including long-context cache writes) and standard output, and does not bound Batch, Flex, Fast or regional-processing charges (the request sends none of them), the policy floor applies to Luna only, and whether `store:false` changes cache writes is not documented (the 500 input rate bounds the input side either way). The operator accepts 31.7 as done.
