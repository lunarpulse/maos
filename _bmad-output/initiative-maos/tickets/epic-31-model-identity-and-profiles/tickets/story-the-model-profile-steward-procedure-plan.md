---
title: 'The model-profile steward procedure'
type: feature
ticket: 6
created: '2026-12-16'
status: built
baseline_revision: '65631699be45aff9c63f391e59820ff95494e849'
route: full
route_source: auto
risk: low
review: thorough
review_source: auto
lenses_ran: [correctness-boundary, test-quality, secret-echo-recheck]
review_loop_iteration: 2
followup_review_recommended: false
context: ['{project-root}/docs/testing/proof-contract.md']
warnings: []
deferred: []
---

<intent-contract>

## Intent

**Problem:** Model facts (defaults, prices, pinned behavior, retirements) change at the vendors. Nothing written tells a person or agent how to collect dated evidence, compare resolved facts, and escalate the changes that need an operator, so updates would be ad hoc.

**Approach:** An out-of-runtime procedure plus an offline, fail-closed `xtask model-profile-steward` check. It takes a dated evidence note and two revisions of the reviewed profile, currency and price files, reuses the 31.5 resolved-facts diff, classifies every change, lists escalations, and emits a reviewable report that is never an approval.

## Boundaries & Constraints

**Always:** Offline and local files only; no network, no spend, no runtime discovery. The evidence note carries no credentials. Every changed resolved row needs evidence naming that `(provider, id)`; evidence with no changed row is stale. One-snapshot evidence supports an `exact` boundary only. Default, price, retirement and behavior changes are listed as escalations. The report states approval is required and never approves. Existing report file is never overwritten.

**Never:** Scheduled or CI network collection (operator ruling below: manual only). Rewriting historical goldens (`anthropic_s3b_pre_cutover*.tsv`). Kernel, WIT, dependency, feature, env-var, gate or CI changes. Touching the user's dirty main checkout.

## I/O & Edge-Case Matrix

| Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----------|--------------|---------------------------|----------------|
| Documented change | One changed id with full evidence | Report lists row, kinds, evidence URL; exit 0 | No error expected |
| One snapshot, family claim | `boundary = "family"` with one id | Refused naming the entry | Exit 1 |
| Escalation kinds | Default, price, retirement, or behavior change | Named in `escalations` | Report still produced |
| Unrelated change | Changed row with no evidence | Refused naming provider:id | Exit 1 |
| Stale evidence | Evidence id with no changed row | Refused | Exit 1 |
| Credential-looking text | Evidence quote/excerpt contains a key or bearer token | Refused without echoing it | Exit 1 |
| Bad evidence | Non-https URL, bad date, empty quote, unknown field | Refused naming the entry | Exit 1 |
| Report exists | `--report` path exists | Refused, file untouched | Exit 1 |

</intent-contract>

## Code Map

- `xtask/src/model_profile_diff.rs` -- 31.5 resolved-facts diff; expose its before/after row computation for reuse, keep its CLI behavior unchanged.
- `xtask/src/model_profile_steward.rs` -- new: evidence schema, price/default/retirement classification, report.
- `xtask/src/main.rs` -- register `ModelProfileSteward` beside `ModelProfileDiff` (~lines 77, 440, 1417).
- `xtask/tests/model_profile_steward_s9.rs` -- new: drives the real `xtask` binary against real profile/currency/price files, as `model_profile_diff_s3c.rs` does.
- `docs/runbooks/model-profile-steward.md` and `docs/runbooks/model-profile-evidence.template.toml` -- new procedure and template.
- Reuse `xtask/src/check_model_currency.rs::{parse_data, Data}`; prices are in `xtask/provider-pricing.toml` (`[[entries]]` provider, model, input/output micro-USD per 1k).

## Tasks & Acceptance

**Execution:**
- [x] Procedure runbook and evidence template, manual-only collection, no spend.
- [x] `xtask model-profile-steward` with the evidence schema and checks above.
- [x] Hermetic tests for every matrix row; one planted red.

**Acceptance Criteria:**
- Given a changed id with source quote, URL, access date and endpoint excerpt, when evaluated, then the report records it and no credential appears.
- Given evidence for one snapshot, when it claims a family boundary, then it is refused; an exact claim passes.
- Given a default, price, retirement or behavior change, then the escalation list names it; an unrelated unexpected change fails.
- Given changed facts, when the report is produced, then it is reproducible, reviewable, and approval stays required.

## Implementation Notes

- Decision (2026-12-16, delegated): scheduled network collection does not run anywhere and no spend is authorized. Evidence is collected by a person or agent on demand, by hand; the tool is offline. Runtime discovery stays excluded. Revisit only on an explicit operator ruling.
- Decision (2026-12-16, delegated): the reproducible diff report is the regenerated golden; historical Anthropic goldens are never rewritten.

## Plan Change Log

## Review Triage Log

### 2026-12-16 - Independent review, three rounds

- Round 1 (code and tests): credential text could reach error output; evidence URLs were loosely validated; credentials in TOML comments were missed; explicit retirement-list changes were not classified; provenance was hidden by price; several tests could pass without the guarded behavior. All patched.
- Round 2: decoded URL paths could carry a key; numeric hosts and bad percent escapes passed; `accessed` could post-date `collected`; retirements were read from a second copy of the policy file. All patched.
- URLs are now restricted to `https://host[:port]/path` with no userinfo, query or fragment; query-dependent facts go in `endpoint_excerpt`.
- Planted red: set the family check to accept one id (`distinct.len() < 1`); `a_family_claim_with_one_id_is_refused_and_with_two_ids_passes` failed (23 passed, 1 failed, exit 101). Restored byte for byte.

## Verification

**Commands:**
- `cargo test --locked --offline -p xtask --test model_profile_steward_s9 --test model_profile_diff_s3c` -- every named filter runs at least one test.
- `cargo run --locked --offline -p xtask -- check-model-currency`, `check-ticket-tree`, then scoped `xtask prepush --json` before pushing `main`.
- Final focused run: steward 26, diff 12, currency gate 21 tests passed; `check-model-currency`, `check-ticket-tree` and `check-kernel-baseline` (29,349 lines) passed. No live provider call or spend; scheduled collection stays off.
- Required: scoped `prepush` and the exact `main` CI run before closure.
