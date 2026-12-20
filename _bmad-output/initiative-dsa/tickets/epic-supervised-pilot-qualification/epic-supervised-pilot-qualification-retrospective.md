---
epic: epic-supervised-pilot-qualification
date: 2026-12-20
verdict: accepted-with-open-items
criteria: declared
headless: false
---

# Retrospective — Supervised pilot qualification on a hosted model

## Epic summary

Epic 3 recorded the operator's charter amendment, the `go` eligibility decision for `claude-haiku-5-5` with the revised prompt, and shipped a pilot catalog whose prompt digest and model pin a test enforces. It covers initiative R5 and requirements R1–R5 of the [epic file](epic-supervised-pilot-qualification.md).

| Ticket | Title | Status | Landed in |
| --- | --- | --- | --- |
| 3.1 | [Record the charter amendment and go decision](tickets/story-record-the-charter-amendment-and-go-decision.md) | done | docs commit `a0b7a1b9` on `main` |
| 3.2 | [Ship a pilot catalog bound to the qualified prompt and model](tickets/story-ship-a-pilot-catalog-bound-to-the-qualified-prompt-and-model.md) | done | [PR #77](https://github.com/lunarpulse/maos/pull/77), merge `81785627`; status commit `3aa3a1d9` |

- Unfinished tickets (`pending_tickets`): none. No ticket is at `built`.
- Going-in concerns: none were supplied before the run; the operator asked for the retrospective and the closure in one request.
- Range: both plans have no `baseline_revision` (they are 5- and 15-line stubs), so the range is inferred from first-parent history: `a0b7a1b9~1..3aa3a1d9` (four commits: `a0b7a1b9`, `23ba4dd8`, `81785627`, `3aa3a1d9`). The diff has 11 files, 768 insertions and 1 deletion; the only code is the new test `crates/maos-bin/tests/workflow_pilot_catalog_cli.rs` (269 lines). No file under `crates/` other than that test, `xtask/`, `Cargo.toml` or `Cargo.lock` changed.
- Board trace (`tickets.py trace` on the epic folder): `clean: true`; no uncovered IDs, dangling covers, drift or unmapped OKRs. The 3.2 plan row reports `missing_ids` R4 and R5 and four `missing_context` files with `legacy_done: true` (see F4).
- Evidence inventory. Read: epic file, both story files, both plans, the initiative file diff, the epic 2 retrospective, the retained bundle checksums, the three retained score files, the committed pilot catalog, test and README section. Missing: session logs (process-lesson analysis skipped), and the private case text and labels, which were deliberately not opened.

## Findings

| # | Finding | Source | Disposition |
| --- | --- | --- | --- |
| F1 | The go decision rests on bundles kept only in operator-local custody under `/mnt/build/dsa-eval-private`. `/mnt/build` is the scratch volume this programme prunes (worktrees and cargo targets are retired there). Git holds checksums only, so deleting the bundles leaves a decision that cannot be re-verified. | [3.1 retained bundles](tickets/story-record-the-charter-amendment-and-go-decision.md#evidence) | Fix now (operator action) |
| F2 | The `go` is eligibility on an examined, reused corpus with a model chosen after the Qwen failures. The one-sided 95% exact upper bound for 0 of 60 false-ready is 4.87%, the two revised runs are not independent, and one case failed both runs. The amendment discloses all of this and bounds the use to supervised, read-only comparison with a stop rule. | [3.1 disclosures and decision](tickets/story-record-the-charter-amendment-and-go-decision.md#charter-amendment-1-2026-12-19) | Accept as recorded; the first labeled pilot comparison is the real check |
| F3 | `examples/workflows/README.md:399` still says `workflow compare` does not collect live responses. That sentence came in with commit `1812b7bc` (2026-11-21), before live comparison shipped, and now contradicts the new pilot section (README lines 435–448) and the live-comparison section (line 115 onward). Epic 3 added the pilot section next to it without reconciling it. | README line 399; `git log -S` shows `1812b7bc`; found by the independent review and re-verified here | Fix now (one sentence) |
| F4 | The 3.2 plan is a 15-line acceptance note without requirement IDs or `context` files, so `trace` lists R4 and R5 as missing plan coverage (the same pattern as the imported plans of epic 1 tickets 1.1–1.4). The epic-level trace is clean and the story file carries R4 and R5 with a verification table. | `tickets.py trace` output; [3.2 plan](tickets/story-ship-a-pilot-catalog-bound-to-the-qualified-prompt-and-model-plan.md) | Accept; process lesson below |
| F5 | The README pilot example was not executed against the Anthropic API. The evaluation runs used the same catalog substitutions through the frozen runner, not the README commands. A copy-paste error in the procedure would show only at first use. | [3.2 plan, Not claimed](tickets/story-ship-a-pilot-catalog-bound-to-the-qualified-prompt-and-model-plan.md#operator-acceptance) | Defer to the first approved pilot dry run |
| F6 | The USD 50 spend cap is unverified against an invoice; only token counts were recorded. | [3.1 Notes, Assumption](tickets/story-record-the-charter-amendment-and-go-decision.md#notes) | Fix now (operator check) |
| F7 | The separate `multi-provider` workflow fails on `main` at every recent commit, including `3aa3a1d9`, with the pre-existing `TokenUsage.reasoning_tokens` compile error. It predates and is unrelated to this epic. | `gh run list --workflow multi-provider --branch main`; recorded in the 3.2 plan | Accept here; owner is the epic 32 work |

Lenses and what was checked clean:

- **Test strength (verification gap).** The independent reviewer found that the binding test hashes the parsed prompt's UTF-8 bytes, checks provider and model, and has planted-change cases for all three. The audit-row query uses the real `kind` field and the 3.2 plan records that it returned one row after one replayed inference, so the zero-call assertions are not vacuous. Clean.
- **Catalog boundary.** The pilot catalog differs from `examples/workflows/catalog.toml` only in comments and the extractor model and prompt; the provider was already `anthropic`. Nothing selects the pilot catalog implicitly. Clean.
- **Numbers and gates.** The 3.1 gate counts, token totals and latency aggregates match the retained score files; the gates match the approved 2.6 charter; the v5 Qwen `no_go` file is untouched by the diff. Clean.
- **Initiative consistency.** Initiative R5, its constraint and its note match the epic. Clean.

## Behavior verification

Run for this retrospective on a detached worktree of `origin/main` at `3aa3a1d9`, 2026-12-20:

- `cargo test -p maos-bin --test workflow_pilot_catalog_cli --test workflow_cli --test workflow_evidence_cli --test workflow_live_cli` exited 0. The pilot test file passed 4 of 4: pins, planted-drift failure, strict-replay plan and apply without a provider call, and live-mode refusal on `workflow run`. `workflow_live_cli` passed 11 and also asserts that `eval` and `apply` refuse live mode (test lines near 824). `workflow_cli` and `workflow_evidence_cli` passed.
- Both retained bundle manifests verified: `unseen-v5-haiku55` reports 25 OK lines and `unseen-v5-haiku55-repeat1` reports 18 OK lines, with no failing line. The `SHA256SUMS` digests equal the values recorded in 3.1 (`4ca4f770…1e5c` and `35719f43…69f7`).
- The frozen scorer (SHA-256 `c4fb4284…2f52`) was rerun with `--case-scores` on all three retained reports. Each output is byte-identical to its retained score file.
- Hosted discipline run `50508922354` concluded `success` on the exact PR head `23ba4dd8` (checked through the GitHub API).
- Not exercised: any live Anthropic call. Each new use needs its own operator approval of data and budget under the 3.1 decision, and none was given for this retrospective. The README pilot example was therefore not run (F5).

## Previous-retro follow-through

The previous epic is epic 2. Its [retrospective](../epic-evidence-quality/epic-evidence-quality-retrospective.md) has one action item.

| Item (owner) | Landed? | Evidence |
| --- | --- | --- |
| Before reusing the runner, exercise interrupted report writing and verify invalid-arm attempt reconciliation and caps; preserve the hook-deadline, incompletion and timeout counts separately; recreate targets on demand (future evaluation owner, if separately authorized) | Partly | The bundle's `run.json` records, for the old-prompt arm of run 1, `attempts_audit` 240, `attribution_rows` 240 and `attribution_ok` 240, and 3.1 records the same equality for every run. That is an aggregate reconciliation of attempts to audit rows. No evidence found that interrupted report writing or invalid-arm caps were exercised, and which runner script produced the runs is not stated in the retained protocol. |

## Action items

1. **Operator:** copy `/mnt/build/dsa-eval-private/unseen-v5-haiku55` and `unseen-v5-haiku55-repeat1` to durable operator-controlled storage that the build-volume maintenance never touches, and note the new location in the operator's own records (the bundles contain synthetic case text and must not go into Git). Verify with `sha256sum -c SHA256SUMS` after the copy. (F1)
2. **Maintainer of `examples/workflows/README.md`:** reword line 399 so it separates replay holdout controls from the explicitly authorized live comparison; proposed, not applied here. (F3)
3. **Operator, with an approved budget:** check the Anthropic console total for the three runs against the USD 50 cap and record the figure in story 3.1. (F6)
4. **Operator and a builder, when a pilot is wanted:** run the README pilot procedure once on a few synthetic cases with a small call cap, so the example is exercised before real use; each run needs a fresh approval of data and budget. Apply the stop rule to any labeled hold case. (F5, F2)
5. **Process (Sofia and builders):** a plan written for a story with `covers` should repeat its requirement IDs and `context` files before the ticket is marked done, so `trace` plan coverage is not left to a note. Proposed as a convention for later tickets; no earlier plan is rewritten. (F4)
6. **Future evaluation owner:** the epic 2 runner-reuse check above stays open until a runner is reused for a new evaluation.

Items 2 and 5 are spec or documentation reconciliations awaiting a human decision; the rest are operator actions. None was applied by this retrospective.

## Follow-up (2026-12-20)

Before the initiative was closed, the operator chose to clear the open items first.

| Action item | State |
| --- | --- |
| 1 — durable custody of the bundles | Done. Both bundles were copied outside `/mnt/build` and verified with `sha256sum -c` (see the 3.1 Notes). |
| 2 — README line 399 | Done by another change. Commit `d0689146` (2026-12-20, after this retrospective) removed the stale sentence and added a live-Anthropic note; no edit was needed here. |
| 3 — USD 50 spend check | Open. It needs the Anthropic console total, which no repository tool can read. The initiative closure records the cap as unverified. |
| 4 — approved pilot dry run | Done (2026-12-20); see the dry-run record below. |
| 5 — requirement IDs in plans | Open as a convention for later tickets. |
| 6 — runner reuse check | Open until a runner is reused. |

### Pilot dry run (2026-12-20)

The operator approved one dry run of the README pilot procedure: the three public synthetic cases of `examples/workflows/invoice-evidence-live-cases.json` (SHA-256 `fc70f42c2f78985cd9881c897ccbdb05afbe3a96f17037d1ef591f15041673ad`), a call cap of 6, and the Anthropic API. The README block was extracted verbatim and run with `catalog-pilot-haiku55.toml` in a fresh temporary home, using a `maos` binary built from `origin/main` at `756eaf61` (SHA-256 `9bc2819a44872f1849fe6c6308e2975926c6c3bec769cd56cf044ddeea1eb700`).

| Check | Observed |
| --- | --- |
| Cap below the requirement (`CALL_CAP=5`) | Refused before any inference: `live comparison may need more inference calls than MAOS_WORKFLOW_MAX_INFERENCE_CALLS=5`; exit 1, empty report. The required cap for 3 cases is 6 (3 cases × 1 repeat × 2 plans × 1 inference step). |
| Procedure with `CALL_CAP=6` | Exit 0 with no manual fix to the README commands. |
| Report | `workflow_comparison`, `format` 2, `mode` live, `repeat` 1, `max_inference_calls` 6, `cases_sha256` equal to the file above. |
| Calls | 6 `inference.call` audit rows, all with intent `infer:anthropic->anthropic:claude-haiku-5-5`; 3 calls per plan in the report; the cap was not exceeded. |
| Candidate plan | 3 of 3 passed (decision 3 of 3, evidence 3 of 3), 0 abstentions, 0 failed. No hold case was routed `ready_for_approval`, so the stop rule did not trigger. |
| Baseline plan | 1 of 3 passed: the baseline rules route the missing-order cases differently from the labeled candidate outcome by design; evidence passed 3 of 3. |
| Tokens and latency | 1,297 input and 170 output tokens per plan; maximum call time 774 ms (baseline) and 649 ms (candidate), far below the 30-second deadline. |
| Secret handling | A search for the `sk-ant` key prefix in the pilot home and the saved artifacts found no match. |

What this does and does not show: the README procedure works as written, and the cap pre-check and audit attribution behave as documented. Three public, easy synthetic cases are not a quality estimate and do not tighten any gate. The audit rows hold the excerpts, as the README warns. Artifacts (report, audit export, the README block, the refusal output, the case file, checksums) are kept in operator-local custody at `/home/lunarpulse/dsa-evidence-archive/2026-12-20-pilot-dryrun/`. Spend was not read from an invoice (action item 3 stays open).

## Decision records

One decision passes the test (hard to reverse, surprising without context, a real trade-off, no record yet): **qualify a hosted model by a dated charter amendment after a local-model `no_go`, selecting it after the failure, and reusing the examined corpus with an eligibility-only `go`.** Source: [3.1](tickets/story-record-the-charter-amendment-and-go-decision.md#charter-amendment-1-2026-12-19), commit `a0b7a1b9`, initiative R5. It is currently recorded only inside the story file. Proposed record: `adr-hosted-model-pilot-qualification.md` in `docs/decisions/`. The operator approved it on 2026-12-20 and it was written as [adr-hosted-model-pilot-qualification.md](../../../../docs/decisions/adr-hosted-model-pilot-qualification.md).

## Acceptance verdict

**accepted-with-open-items** (criteria declared; `pending_tickets` is empty). Against the epic's `Done when`:

1. Amendment and decision recorded with report, score and bundle checksums, and the v5 Qwen `no_go` record unchanged: met. The checksums verify, the scorer reproduces byte-for-byte, and the diff does not touch the 2.9 record.
2. A test fails when the pilot catalog prompt digest or model pin drifts, and hosted CI passes on the delivery commit: met. The test file passes 4 of 4 here and CI run `50508922354` succeeded on the delivery commit.
3. `workflow run`, `eval` and `apply` still refuse live mode, and the README states that pilot use is `workflow compare` plus human review: met (tests above and README lines 448 onward).
4. No activation, default-model change, deployment or automatic approval introduced: met. The code diff is one test file and a catalog example; no source, allowlist or default changed.

The open items are F1, F3, F5 and F6, which are operator or documentation follow-ups, and F2, which the recorded limits already bound. None blocks closing the epic. Closing the epic does not authorize real data, deployment, or any new paid inference.

## Open questions

- Where should the retained bundles live for the long term, and who owns that custody? The answer decides whether the `go` stays re-verifiable.
- Does the operator want the README pilot procedure exercised before the first real use, or only at the first approved pilot?
- Should the model-qualification decision be written as a standalone decision record?
