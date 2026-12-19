---
epic: epic-governed-workflow-runtime
date: 2026-12-17
verdict: accepted-with-open-items
criteria: declared
headless: true
---

# Retrospective — Governed workflow runtime

## Epic summary

All four tickets are `done`; `pending_tickets` is empty (`tickets.py status`), so the unfinished-ticket rule does not force **rejected**. Every ticket was imported as historical work: each plan states "Imported as historical work, not a new implementation or acceptance run" and carries no `baseline_revision`.

| Ticket | State | Range (recovered from the merge commit; plans record no baseline) |
|---|---|---|
| [1.1 Approve local topologies and hand off governed evidence](tickets/story-approve-local-topologies.md) | done, imported | [PR #25](https://github.com/lunarpulse/maos/pull/25) `de16fa0a^1..de16fa0a` (9 files, dependency gate only) then [PR #24](https://github.com/lunarpulse/maos/pull/24) `ea8c51b6^1..ea8c51b6` (41 files; `maos-bin/src/workflow.rs` +749, `maos-topology/src/catalog.rs` +408). PR #24's first parent is `de16fa0a`, so #25 landed first. |
| [1.2 Compare labeled candidates before activation](tickets/story-compare-before-activation.md) | done, imported | [PR #26](https://github.com/lunarpulse/maos/pull/26) `25536dec^1..25536dec` (10 files, +493/−53). |
| [1.3 Run a bounded live model comparison](tickets/story-bounded-live-comparison.md) | done, imported | [PR #30](https://github.com/lunarpulse/maos/pull/30) `562ab03e^1..562ab03e` (11 files; `workflow_live_cli.rs` +728, `workflow.rs` +359/−38). |
| [1.4 Keep inference call tokens valid through the drain window](tickets/bug-token-ttl-covers-drain-window.md) | done, imported | [PR #42](https://github.com/lunarpulse/maos/pull/42) `2398d248^1..2398d248` (`fb6612e1`; `workflow.rs` +7/−2, README +5/−1). |

All five merge commits are ancestors of `origin/main`. Evidence inventory:

- **Available:** epic file, initiative file, four story files, four plans (imported stubs), [migration record](../../migration-record.md#closure-crosswalk), `git_evidence.py` output for the five ranges, the current `maos-bin` workflow test files, and the later [Epic 2 retrospective](../epic-evidence-quality/epic-evidence-quality-retrospective.md).
- **Missing:** plan baselines (all four plans), session logs, any run folder or `companions:`, a previous epic retrospective (this is the first epic), and the hosted CI logs for PRs #24–#30 (cited by the migration record, not re-opened here).
- **Narrowed:** the `bmad-review` lens pass was not run. The diff is 5 merged PRs and about 70 files; I read the 1.4 fix in full and the runtime test inventory, not every hunk of PRs #24, #26 and #30. Findings below are limited to what those reads support.

## Findings

### Aggregate views

| # | Finding | Source | Disposition |
|---|---|---|---|
| F1 | **Ticket 1.4's verification is not reproducible from the repository.** Its `verify` is "a 65-second provider response yields a case abstention and report; a 160-second provider response fails closed without a report". The fix commit changed only `workflow.rs` and the README; no test pins the 150 s token (`TOKEN_TTL_SECS`) or the 120 s drain (`DRAIN_SECS`), and `grep -rn "did not settle\|TOKEN_TTL\|DRAIN_SECS" crates/maos-bin/tests` returns nothing. The 65 s and 160 s results exist only as the operator's recorded injected-delay run in the story note. A future change that restores the 60 s token would pass every committed test. | `git show fb6612e1 --stat`; `crates/maos-bin/src/workflow.rs:43-46`, `:762-771`; grep above; [story 1.4 Notes](tickets/bug-token-ttl-covers-drain-window.md#notes) | **Fix now**: propose a regression test (see action item 1). Prevention: a `verify` line that names a delay beyond a test's practical runtime needs an injectable clock or constant in the ticket's scope. |
| F2 | **Story 1.1 and the closure crosswalk misattribute PR #25.** The note says #25 "resolv[ed] the dependency gate and extend[ed] workflow authorization guard coverage". The #25 diff is `Cargo.lock`, `deny.toml`, `maos-bench` and `maos-wasm-host` manifests, and `deferred-work.md`: dependency and bench changes only, with no workflow or guard file. The guard change (`test(workflow): include the host in the manifest scope guard`, `fe6afbf6`) is in PR #24. | `git diff --stat de16fa0a^1 de16fa0a`; `git show --stat fe6afbf6`; [story 1.1 Notes](tickets/story-approve-local-topologies.md#notes); [crosswalk row 1.1](../../migration-record.md#closure-crosswalk) | **Fix now (docs)**: spec reconciliation through `bmad-agent-po` (action item 2). No impact on the epic's criteria. |
| F3 | **The token TTL duplicates the hook deadline as a literal.** `TOKEN_TTL_SECS = 30 + DRAIN_SECS` encodes "the dispatcher abandons an inference hook after 30 s" in a comment and a bare `30`. If the dispatcher default changes, the token again expires before the drain ends, which is the F1 failure mode. I did not locate a dispatcher constant to reference, so whether the literal can be replaced is unverified. | `crates/maos-bin/src/workflow.rs:43-46` | **Defer**: fold into action item 1; the regression test is the guard. |
| F4 | **Imported plans have no `baseline_revision`.** Every range above is recovered from merge commits, and #24/#25 are out of ticket order on `main` (#25 is #24's first parent). Provenance is reliable here only because the migration record lists the merge SHAs. | all four plans' frontmatter; `git log -1 --format=%P ea8c51b6` | **Accept**: expected for an import. Prevention: none beyond the crosswalk. |

### Lenses

- **Contract / adversarial:** governance behavior is consistent with the code read. Live `end_run` waits up to `DRAIN_SECS` and then records the fixed fault `an inference call did not settle`; `reject()` maps provider and capability failures to fixed text rather than a vendor body (`workflow.rs:724-799`). I found no contradiction with the epic's R3 and R4.
- **Edge cases:** one worst case is stated, not checked. Because the drain is per run, a provider that keeps answering between 30 s and 150 s makes each case wait up to 120 s. The README documents this wait (`examples/workflows/README.md`, "Limitations"). **Accept**: a documented bound, not a defect.
- **Verification gap:** F1 only. Stories 1.1–1.3 map to named tests that exist and pass (below); 1.4 does not.

## Behavior verification

Command, run once after reading the diff, on the working tree at `cd764da2` (6 commits behind `origin/main`):

`cargo test -p maos-bin --test workflow_cli --test workflow_evidence_cli --test workflow_live_cli`

Result: exit 0. `workflow_cli` 1 passed, `workflow_evidence_cli` 4 passed, `workflow_live_cli` 8 passed.

| Epic requirement | Observed |
|---|---|
| R1 local topology, strict replay, authorization | `approved_revisions_control_dispatch_and_schema`, `invalid_replay_never_dispatches_the_reviewer` and `operator_policy_denies_inference_before_dispatching_the_consumer` pass. |
| R2 compare without activating, wrong quote fails | `comparison_grades_intermediate_evidence_without_activating_the_candidate` and `approved_reroute_changes_only_the_missing_order_terminal` pass. |
| R3 live only in `compare`, pins, call cap | `only_compare_may_run_live`, `comparison_refuses_before_any_call`, `governance_failures_abort_without_a_report_or_a_provider_call` and `mismatched_or_missing_model_aborts_live_workflow_after_accounting` pass. |
| R4 abstain after 30 s, fail closed if unsettled | **Not exercised by a committed test** (F1). Indirect, partial corroboration: the Epic 2 v5 holdout produced valid reports with candidate maxima of 39.49 s and 30.06 s and typed hook-deadline counts of 11 and 1. Those calls ran longer than 30 s but far shorter than the 150 s token, so they do not test the 65 s or 160 s boundaries. |

Limits: the tree has uncommitted changes (`Cargo.lock`, `xtask/`, `examples/workflows/README.md`, three test files outside `maos-bin`' workflow tests), so this run does not certify the committed state. The 1.2 note's "23 local passes and one PostgreSQL-dependent test skipped" and the hosted CI runs were not re-run. The 8 live tests now exceed the five recorded in 1.3's note because later Epic 2 work added tests; this is expected.

## Previous-retro follow-through

None to follow through on: this is the first epic of the initiative, so there is no previous retrospective file. The later Epic 2 retrospective's only action item (interrupted report writing in the experiment runner) concerns Epic 2 code and is not a prior commitment of this epic.

## Action items

All items are proposals; this retrospective applied none.

1. **Add a committed regression test for 1.4** (owner: `bmad-agent-dev`, operator to approve as a new bug ticket). Make the drain and token TTL injectable for tests, for example by paused tokio time or a test-only constant, so one test proves that a slow-but-settled call yields an abstention and a complete report, and an unsettled call yields no report. Derive `TOKEN_TTL_SECS` from the dispatcher's hook-deadline constant if one exists (F3). Constraint: no change to the 30 s deadline or to token revocation.
2. **Reconcile the PR #25 attribution** (owner: `bmad-agent-po` through the user): reword the 1.1 Notes and the crosswalk row so that #25 is the dependency gate only and the manifest scope-guard extension (`fe6afbf6`) is credited to #24. Evidence attached: F2.
3. **Close Epic 1** (owner: `bmad-agent-po`, user confirms): the epic file still says `status: in-progress`; this retrospective does not change it.
4. **Process lesson:** when a story's `verify` names a delay too long for a unit test, the ticket should say how the delay is injected, and the fix should land with that injection point. Otherwise the check stays a one-time manual run.

## Decision records

None proposed. The TTL choice (hook deadline plus drain) is documented in the code comment, the commit message and the README, and is easy to reverse. The "live inference only in `compare`" rule is already recorded in the initiative's constraints. No decision here is both hard to reverse and unrecorded.

## Acceptance verdict

**Accepted-with-open-items**, against the **declared** `Done when` in the [epic file](epic-governed-workflow-runtime.md):

- *Landed proof covers local execution, handoff authorization, no activation during comparison, and live call bounds:* **met**. Merge commits are on `origin/main`, and the 13 workflow CLI tests above pass.
- *A delayed but settled response can yield an abstention and a complete report; an unsettled response fails closed:* **met by recorded evidence, not by a repeatable check** (F1). The code (`TOKEN_TTL_SECS`, `end_run`) matches the claim and the later Epic 2 runs corroborate the abstention path, but the 65 s and 160 s cases are not in the test suite.
- *Operator closure records exit evidence and remaining limitations:* **met** by the [closure crosswalk](../../migration-record.md#closure-crosswalk).

No blocking finding is open and no ticket is unfinished. The open items are action items 1 and 2.

## Open questions

- Should the F1 regression test be a new bug ticket in this epic (which would reopen it) or a ticket in the initiative's next epic? I assumed the second; the operator decides.
- The PR #24 and #26 hunks were read only by diffstat and top-file volume; a full `bmad-review` pass would be needed to claim the code is clean.

## Assumptions

- The epic was resolved from the invocation "the Epic 1 retrospective" to `initiative-dsa/tickets/epic-governed-workflow-runtime`, the folder whose `tickets.toml` id is 1.
- The user gave no going-in concerns, so I ran without the interactive prompt and treated the run as headless; no confirmation was invented.
- `pending_tickets` was empty. The machine verdict was rendered with no human decision, and an operator override is welcome.
- Ranges were recovered from the PR merge commits in the migration record because no plan has a baseline.
- No ADR was written, and no tree file other than this document was edited.

## Closure addendum — 2026-12-19

The original findings and verdict above describe the retrospective date and remain historical. The operator subsequently approved ticket 1.5 in this epic, then explicitly requested that ticket 1.5 be marked done and Epic 1 be closed.

| Item | Resolution |
|---|---|
| F1 / action item 1: missing repeatable late-response regression | Closed by [PR #75](https://github.com/lunarpulse/maos/pull/75), merge `198962d513418a47eb4a83172deaeee236562033`. The fake-provider CLI tests cover settled abstention with a complete counted report and an unsettled fail-closed run without a report. The exact minted-token test and planted token/drain regressions are recorded in the [1.5 plan](tickets/story-pin-the-call-token-lifetime-and-drain-bound-with-a-regressio-plan.md#operator-acceptance). |
| F3: duplicated hook-deadline literal | Closed in the same PR: the shipped deadline derives from `HookDispatcher::DEFAULT_TIME_CAP_SECONDS`; the token lifetime derives from deadline plus drain, preserving 30/120/150 seconds. |
| F2 / action item 2: PR #25 attribution | Closed in story 1.1 and the [closure crosswalk](../../migration-record.md#closure-crosswalk): #25 is the dependency gate; the runtime and scope guard belong to #24. |
| Action item 3: explicit epic closure | Completed on the operator's request; Epic 1 is `done`, and its Closure section maps R1–R4 and the exit criteria to evidence. |
| F4 and process lesson | Historical import-baseline limits remain accepted. Ticket 1.5 records a baseline and the scaled injection/verification contract; no new implementation is deferred. |

[Discipline run 50485829599](https://github.com/lunarpulse/maos/actions/runs/50485829599) passed on the exact PR head `f78a6422c5e1cb8353d0436613a300ee9906949c`. This resolves the retrospective's actionable open items without claiming a new full audit of the historical PRs or green results for the separate, pre-existing failing `multi-provider` workflow. The local release-only override test was compiled, not executed. Existing runtime and operating limits remain in force; closing the epic does not authorize deployment or close the initiative.
