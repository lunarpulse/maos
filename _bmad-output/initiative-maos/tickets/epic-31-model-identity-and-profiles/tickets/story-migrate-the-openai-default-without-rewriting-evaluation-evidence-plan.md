---
title: 'Migrate the OpenAI default without rewriting evaluation evidence'
type: feature
ticket: '31.7'
created: '2026-12-18'
status: ready-for-dev
baseline_revision: 'ebd11ca519aaed3af34203d5c6c772a1172960a3'
route: full
route_source: auto
risk: high
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
followup_review_recommended: false
context:
  - docs/runbooks/model-profile-steward.md
  - _bmad-output/initiative-maos/tickets/epic-31-model-identity-and-profiles/evidence/openai-luna-2026-12-18.md
  - _bmad-output/initiative-maos/tickets/epic-31-model-identity-and-profiles/evidence/openai-sol-price-and-retirement-2026-12-18.md
warnings: []
deferred: []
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
- [ ] `xtask/model-profile-evidence/2026-12-18-openai.toml` -- add the Luna and deprecation sources with quotes -- evidence before change (commit 1)
- [ ] `crates/maos-providers/tests/fixtures/openai_luna_wire_before_31_7.txt` + digest test -- before-goldens captured on the unchanged driver (commit 1)
- [ ] `request_plan.rs`, `xtask/model-profiles.toml`, price row, steward rows -- Responses table, dialect, sampling, default, price, decisions; regenerate through the steward
- [ ] manifests, fixtures, parity and guard tests, judge and scan tests -- migrate live pins, prove ordering, refusal and parity
- [ ] shipped-pin scan record -- path:line and disposition in Implementation Notes

**Acceptance Criteria:**
- Given the profile default, when the catalog, collector, admission and budget price are resolved, then each yields `gpt-6-luna` served through Responses and priced, and an explicit pin still wins.
- Given a Luna request with a cap outside 16-128000 or a credential-colliding id, when it goes through the real guard, then it is refused before reservation with zero transport calls.
- Given the live judge or a replay provider on Luna, when the cap is eight, then the live path refuses before any survey and a replay refuses before a reservation.
- Given the before-goldens, when the after-goldens are derived by the stated delta, then every other row, vendor and legacy explicit pin is byte-identical.
- Given the historical archives, cassettes and goldens, when the default changes, then they are byte-identical.

## Implementation Notes

Full route, no subagent tool: the build runs in this session and the review lenses run sequentially.

## Plan Change Log

## Review Triage Log

## Verification

**Commands:**
- the eight story verify targets, whole `xtask`, `maos-providers`, `maos-domain`, `maos-bin`, `maos-bench`, `maos-eval`, `maos-journey-test`, kernel baseline check, rustfmt, clippy on added lines.
