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
      gpt-6.1-luna inherits the 6.0 layer's sampling, usage-key and continuation facts but is not selected for Responses, so those facts do not describe its Chat request.
    evidence: |-
      The approved decision row for gpt-6.1-luna sampling follows the story; the Chat request bytes for that id are unchanged (before-golden rows keep their bytes). A later layer for 6.1 would restate the Chat facts.
    location: >-
      xtask/model-profiles.toml:237
    severity: medium
  - summary: >-
      The single price row cannot express cache writes, Fast, regional or Batch/Flex charges; whether implicit caching bills write rates on a request that carries no retention parameter is not established by the evidence.
    evidence: |-
      The request body is golden-pinned to model, input, output cap, reasoning effort and store:false, so none of those modes is requested. If the vendor bills implicit cache writes (long 12h 500 against the 200 row) input spend could be understated up to 2.5x; the evidence notes do not say. Settling it needs vendor billing documentation.
    location: >-
      xtask/provider-pricing.toml
    severity: medium (unverified)
  - summary: >-
      Live collection call sites that replay the frozen Nash/hello evidence still send the recorded gpt-4o-mini identity.
    evidence: |-
      They keep the original identity by design; the id stays served and allowed until the vendor's 2027-01-14 shutdown, after which a recalibration ticket (out of scope) is needed.
    location: >-
      crates/maos-bench/src/spirit_replay/hello_nash.rs
    severity: low

---

<intent-contract>

## Intent

**Problem:** OpenAI retires `gpt-4o-mini` (standard API shutdown 2027-01-14, notice 2026-10-14) while it is still the OpenAI profile default and the live manifest pin. The Luna 6.0 layer is declared but served through Chat with an unreviewed sampling fact, and no price row exists, so the model cannot be budgeted.

**Approach:** After committing the 2026-12-18 capture and before-goldens, flip the OpenAI default and every live shipped pin to `gpt-6-luna`, serve that exact id through the existing Responses driver, price it at the conservative long standard text rate, regenerate the steward goldens with the operator-approved decision rows, and keep every historical identity, cassette, archive and golden byte-identical.

## Boundaries & Constraints

**Always:** Zero kernel delta. Comments and diagnostics carry no ticket refs, chronology or echoed ids, credentials or vendor bytes. Refusals happen in prepare, `check_intent`, reserve order on every driver path and replay provider. Historical holdout/replay evidence stays pinned on `gpt-4o-mini-2024-07-18`. Decision rows are exactly the four operator-approved ones.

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

Steward rows written (approver Myoungki Jung, approved 2026-12-18, exactly four): openai/default_model default gpt-4o-mini -> gpt-6-luna; openai/gpt-6-luna price absent -> input=200 output=750; openai/gpt-6-luna sampling rejected-unless-effort-none -> omitted; openai/gpt-6.1-luna sampling rejected-unless-effort-none -> omitted. The audit found no other escalation; changed golden facts for gpt-6-luna and gpt-6.1-luna (usage key, continuation, dialect, verified) are routine and declared. Regenerated through the steward.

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

Summary: `gpt-6-luna` is the OpenAI default and every live shipped pin; it is served through the existing Responses driver, priced 200/750, with the four operator-approved steward rows and regenerated goldens. Historical identities and evidence bytes are unchanged.

Files changed: xtask profile, price book, currency note, steward files and evidence; `request_plan.rs`, `openai.rs`; manifests and fixtures; `spirit_replay.rs`, `hello_nash.rs`; new `openai_default_migration_31_7.rs`, before/after Luna goldens; dependent test assertions; steward runbook.

Review: 0 patches, 3 deferred (see frontmatter), 1 rejected (low, see log). Follow-up review recommendation: false.

Verification: eight story targets pass (31_7 11, round_trip 18, parity 18, currency gate 21, steward_s9 18 + 1 ignored, diff_s3c 7, eval_distill 54, residual_closure 43); whole suites as recorded; fmt clean; check-model-currency and check-kernel-baseline pass.

Residual risks: see deferred; maos-bin environment reds not compared by name with a clean baseline.
