# Sprint Change Proposal — Epic 28 and workflow-record reconciliation

**Status: APPROVED for P1–P7 document/status correction only on 2026-11-18. See §7 for application and verification. D-CC28-01 remains deferred; engineering execution remains paused.**

- Workflow: `bmad-correct-course`; Batch presentation. Proposal authored/reviewed 2026-11-17; approval and application are prospective on 2026-11-18.
- Operator: Lunarpulse. Documents: English; conversation: Korean, as requested by the operator (overrides the local English communication default for this run).
- Baseline: remote `main` `c2426f975d187e59eca8e5fcef66dfcb0f81ce79`, verified by `git ls-remote` on 2026-11-17. Correction worktree: `/home/lunarpulse/dev_ws-course28`, branch `course-correction-e28-2026-11-17`.
- Current `/home/lunarpulse/dev_ws` is an older main checkout at `0afdc9ac`; do not reset, pull, merge, or overwrite its tracked artifacts to make this correction visible. Its operator-owned paths remain untouched. This proposal is intentionally visible there as a new file; approved artifact edits belong in the correction worktree.
- Request: “apply bmad course correction workflow for epic 28 and 그 밖의 누락·미완료”. This authorizes the workflow, not approval of an unseen SCP or paid/product execution.
- Scope of approval: the document/status corrections below and their handoff record. No product-code edits, product live-inference recording, hosted dispatch, tag, merge, push, destructive cleanup, review waiver, floor reduction, or declaration that remaining engineering is complete.
- Approval authorizes only the specified document/status application and handoff recording. The prior execution pause remains in force. Stages 1–5 describe subsequent routing, not permission to resume development, code reviews, paid recording, hosted dispatch, or landing; resume authorization must be recorded separately. The operator's present request separately authorizes this SCP's GPT review/refinement.

## 1. Issue summary

Epic 28 was created after the first live Spirit measurements exposed Butler false positives and a Researcher hedge-preservation miss. Operator-approved requirements and decisions exist; create-story activity exists. Prior completion of a complete Epic-28 correct-course analysis, approved SCP and application/handoff is **unproven**. This proposal supplies that missing prospective change-management record without calling the epic unauthorized or inventing historical workflow completion.

A second problem is conflation of distinct states: implemented, locally verified, independently reviewed, hosted-green, merged, and story/epic done. The latest main contains Epic 28, but the operator's older checkout does not. Even on latest main the Epic 27/28 headers and indexes lag their implemented stories. Story 28-3 has three local implementation commits while its story/tracker still say ready-for-dev; its independent review never finished. The session handoff still says no edits exist for both 28-3 and LoomFix, although LoomFix has merged.

### 1.1 Evidence and corrections to the preceding chat audit

| Evidence | Observed fact / limit |
|---|---|
| `decisions-2026-11-15-spirit-quality.md:10–30`; Epic 28; stories 28-1…28-4 | Requirements/D-rows approved: 28-1/28-2 GA-required, 28-3 GA-recommended only, k=5, floor=max(spec minimum, rounded-down Wilson lower bound). A decision memo is not a complete SCP. |
| Historical consult `CorrectionHistory`, 2026-11-17; retained `Epic28Creator` / `Epic28Scribe` transcripts | Creator actually loaded `bmad-create-story`; scribe applied decisions. No prior Epic-28 complete correct-course record demonstrated. |
| Same consult, `Review281` / `Review282` | **Both actually loaded `bmad-code-review`.** The previous chat's suggestion that they might have been only ad hoc reviews is corrected. 28-1 had workflow/halt/fixture workstreams and two correction rounds; 28-2 had floor-evidence/replay-control workstreams and final ship. Preserve the actual workflow activation, findings, correction rounds and ship verdicts. Explicit four-axis attestations and full customization compliance remain unproven. The retained reviewer records expressly report no builds/tests; separately recorded orchestrator verification must not be relabelled as reviewer re-execution. Reconcile existing evidence and perform only work still required by the applicable contract. |
| Same consult, `Dev281` / `Dev282` | Story-task implementation exists, but these retained child transcripts do not show `bmad-dev-story` activation. This is an execution-provenance gap, not evidence that the product was never tested. |
| Same consult, W0/W1a/W1b/W2/W3/W4 reviewers | Each inspected wave reviewer loaded `bmad-code-review`. W0–W4 are **not wholly unreviewed or wholly outside BMAD**. No explicit SCP/story-lifecycle waiver was found. |
| Same consult, `Review283` | Review loaded the skill and began inspection; config lookup failed in the worktree; no findings report or verdict. Cancellation on operator pause is recorded. No review completion claim is permitted. |
| Same consult, LoomFix | Missing independent-review evidence; Main's retained summary reports the promised review was skipped. The LoomFix developer transcript is not a review. |
| GitHub PR #22 / run 43823765832, re-read 2026-11-17 | PR merged 2026-11-16T08:12:33Z at `fad08ae018fc18a8498119f36b79c7a43614d7bb`; discipline attempt 1 concluded success, event pull_request. This is not a newly executed run. |
| GitHub PR #23 / run 43860007726, re-read 2026-11-17 | PR merged 2026-11-16T12:31:03Z at `c2426f975d187e59eca8e5fcef66dfcb0f81ce79`; discipline attempt 1 concluded success. Separate review closure remains outstanding. |
| `dev_ws-e283`, branch `e28-3-2026-11-16` | Local commits `4e293036` (T1/T3), `170c5bbb` (scorer), `c69ebd51` (judge repeat). Relative to main: three branch-only commits and one main-only LoomFix commit. Do not review a two-dot diff against a non-ancestor as the story's actual patch. |
| `/tmp/prepush-e283c.log:726–727` | Retained receipt: 82 checks, 10 skipped-with-reason, 0 red; 386.137 s (shell wall 387 s). This is local evidence, with substrate skips, not hosted or independent-review proof. |
| Butler report, local archive `2026-11-15/live-282-run1/art/refreshed-cassettes/eval-results/butler.report.json` | k=5, pass=true, cost USD 0.043811; report retained outside git. Do not imply a pristine unseen-family holdout or a confidence lower bound exceeding the floors. |
| `maos-grand-plan-2026-10-22.md:1–5` | Explicit historical reconstruction, **not a live tracker**. Absence of Epic 28 in historical text is not itself a defect. Add current navigation, do not rewrite historical snapshots. |

### 1.2 Model-policy evidence boundary

The November session roadmap records Sonnet dev/GPT review and says the GLM→GPT substitution was disclosed and accepted. Historical review activity corroborates the actual models. The original human wording and duration of that substitution were not recovered by the consult. Do not retroactively invalidate all November reviews solely against the October role table; equally, do not invent a permanent waiver. This SCP does not rewrite model policy. Future dev/review must resolve current customizations and the applicable recorded exception; an unavailable required reviewer is a named blocker, not permission to downgrade or self-review.

### 1.3 Input discovery and loading

Workflow customization resolved successfully: no prepend/append hooks; persistent fact glob `**/project-context.md` produced no file in the project discovery. Config loaded from `_bmad/bmm/config.yaml`. PRD and Epics exist. No standalone UX design specification or `spec-*.md` planning document was discovered; the available coding-delegation UX analysis and architecture terminal sketches provide the relevant UX context. Optional `docs/index.md` was absent.

The 81 Markdown files in `prd/`, `epics/`, and `architecture-maos-minimal-opus/` were loaded through specialized reads: previously read inputs reused, remaining whole-file text scanned for scope/requirements/dependencies and impacts. Large reader omissions were retrieved in smaller exact ranges; the six initially truncated epic loads were reassembled to their reported source byte sizes. This is change-impact analysis, not a new semantic audit of every historical acceptance criterion or product implementation. Operative GA/Spirit clauses were inspected directly. Historical alternatives in the architecture directory contain review/memlog material, not a competing whole architecture specification.

Retrieval completeness and semantic impact review are distinct claims. The scoped conclusions below do not certify an exhaustive audit of historical acceptance criteria, implementation, or all outstanding work.

## 2. Impact analysis

### 2.1 Epic and story impact

| Vehicle | Current recorded state | Proposed correction / remaining work |
|---|---|---|
| Epic 28 | backlog despite implemented/reviewed stories | in-progress; retain four keys and existing exits. Distinguish historical creation measurements from the new current-state note. |
| 28-1 evaluation protocol | review; implementation, reviews and hosted success exist; stale pending dispatch comment | Stay review. Attach verified landing/live references and explicit remaining review-record checklist. Done only after unresolved proof/axis evidence is accounted for and normal closure checks pass. |
| 28-2 Butler | review; calibrated live cassette landed | Stay review. Preserve measured results and methodological limits. Same honest closure rule; no automatic done from CI alone. |
| 28-3 Researcher | ready-for-dev on main; local T1–T3 implementation | in-progress. Record branch/commits, local receipt and unfinished independent review. T0 complete; T1–T3 implemented locally but not accepted/landed. T4–T6 remain unchecked. Do not mark T2 fully accepted while workflow-level judge-repeat proof remains unverified. |
| 28-4 other Spirits | backlog inventory, ruled D-rows; AC creation still owed | Remain backlog. Re-create with per-Spirit ACs using create-story before activation; do not mint extra keys. |
| Epic 27 | backlog, 27-1/27-2 review, old hosted-pending comments | in-progress; keep both stories review. Existing code is on merged main; story-specific proof mapping and closure records still required. Do not blanket-close from a green aggregate. S3a–S9 remain unfiled until after GA. |
| ops-ci-release-ready | backlog intentionally: no story file | Remain backlog, explicitly distinguish a landed program from an active governed story. Existing-key create-story handoff is required before activation; do not change the gate or fabricate an already-created story. |
| LoomFix | code merged, deferred rows still say branch/hosted pending | Record merge/run facts, fix the stale location/proof wording, retain independent-review debt and unresolved timeout cause. Hosted-vs-local scheduling explanation is inference, not observed causal proof. |

### 2.2 All remaining epic order

- Epic 20 is a delivered recovery milestone; do not reopen all its historical stories in this correction.
- Epic 21 remains in-progress. GA engineering backlog includes 21-3 AC1, 21-6, 21-7, narrowed 21-9, 21-10, 21-12 and `later-registry-quarantine-closure`; 21-4 key removal still follows its owner/decision-row triage. None is promoted because rc.2 or CI restructuring landed.
- Epic 28's 28-1/28-2 join GA; 28-3 is recommended, not a new GA ordering edge. Epic 28 completion still owes the Researcher exit and the ruled 28-4 expansion before the epic retrospective.
- Epic 27's 27-2 is the named S2 usage-fix GA vehicle. 27-1 serves model pinning. Later adapter slices do not become GA prerequisites here.
- Epics 22→23→24→25→26 remain the approved after-GA Enterprise-Fit lane, preflighted at the previous retrospective. 25-1 still consumes 21-10 predicates; 22-5/24-6/26-3 still consume 27-2 spend. No new dependency on 28-3 or 28-4 is imposed.
- No epic is deleted, renumbered or added by this SCP. Existing parked v2.5 scopes and claim boundaries remain.
- Epic 20's completion does not close its outstanding action ledger. Retain E20-A1–A17 and carried E19-A4–A6 by their existing IDs, owners and recorded dispositions; E20-A15/A16 are already done, not new work. In particular, E20-A8's success-criteria remeasurement is owed before the GA decision, subject to reconciliation against retained evidence or an explicit superseding ruling. This correction does not order blanket re-execution.
- **Superseded 2026-11-24:** E20-A8 waived by operator 2026-11-24 (too restricted and time-consuming; no gate reads it; GA candidate report kept for the record). The "owed before the GA decision" clause in the preceding bullet is withdrawn; the text is kept as history.

### 2.3 PRD, architecture, UX and technical implications

- **PRD:** add a dated GA-set cross-reference for the existing Nov15 28-1/28-2 ruling. NFR-Test-4, Butler NFR-Onb-1 numerical floors and NFR-Aud-7 five metrics remain unchanged. A floor shortfall still requires a separate measured spec-change decision. No claim that every reference Spirit has a measured live baseline, or that NFR-Aud-8 corpus sizes are fulfilled by the small Epic28 corpus.
- **Architecture:** no component, port, ABI/WIT, kernel invariant, topology or database-schema change. Prompt/evaluation work stays outside the kernel. Architecture §6/§9.5 binding requirements and Appendix F are unchanged. Add one trace/navigation note to §6 only; do not weaken hedge/traceability/leakage requirements.
- **UX:** no new screen, input interaction, accessibility change or operator portal. Existing analysis's execution/completion/correctness distinction applies directly. 28-3's judge-repeat CLI is local unlanded implementation, not a newly shipped interface under this document correction.
- **CI/deployment:** do not change workflow YAML, retries, timeouts, gates or fixtures. W0–W4's landed changes remain; missing nightly/re-promotion/release proof is routed below. Do not spend money or launch a 26-hour chain as a side effect of updating documentation.
- **Model/provider contracts:** preserve Haiku 5.5 Butler, Sonnet 5.5 Researcher/judge and k=5 rulings. Do not change judge prompt, model currency or sampling behavior here.

## 3. Recommended approach

**Direct adjustment; Moderate scope (backlog/record reconciliation, PO/DEV handoff).** Preserve implemented value and honest evidence; correct current-state artifacts and route unfinished acceptance/review work through normal workflows.

| Option | Effort [INFERENCE] | Risk | Decision |
|---|---|---|---|
| Direct adjustment | Low for documents; medium for subsequent review/proof closure | Low product risk; moderate record-drift risk | Recommended. No product change in this application. |
| Roll back Epic28/W0–W4 | High | High: removes working prompts/evaluation/CI fixes without evidence that rollback solves governance | Rejected. Technical defects, if found by review, get their own exact fixes. |
| Reduce PRD/MVP/GA scope | Medium | High: hides acceptance gaps and contradicts approved floors/GA rulings | Rejected. No scope reduction requested. |

No calendar completion date is claimed. Document application can finish in this workflow; engineering closure depends on reviewer availability, actual findings, separately authorized live recording and CI substrate. Re-promotion requires the timing cause to be fixed and ten consecutive qualifying green `ci-nightly.yml` runs of each affected job. Count actual run IDs, SHAs, attempts and job results; retain intervening failures and do not rerun a failure to manufacture a streak. One dispatch supplies at most one qualifying result, not ten. This proposal adds no distinct-night or minimum-calendar-duration requirement.

### Decision D-CC28-01 — GA perf wording conflict

**Recommendation for a separate explicit decision:** preserve the implemented B1/RELEASE-HOLDS policy: ABSENT is allowed with the exact GA notes line `Perf verdicts: ABSENT`; FAIL/INDETERMINATE are refused; GA requires both aggregate and release-ready. An affirmative **retain B1** decision prospectively supersedes the contradictory Nov14 memo sentence, without rewriting its historical quote or claiming perf measured. **Request all-PASS revision** means revise this SCP before that policy change: real release-workflow/tag-procedure work needs a named engineering owner. **Defer** preserves the recorded conflict and implemented behavior without superseding either historical ruling. Document/status approval and D-CC28-01 are recorded independently; silence or a request for review is never approval.

## 4. Detailed change proposals (OLD → NEW)

All application paths are repository-relative to `/home/lunarpulse/dev_ws-course28`. Planning artifacts are under `_bmad-output/planning-artifacts/`; implementation artifacts are under `_bmad-output/implementation-artifacts/`. The bounded manifest below is authoritative. Root-checkout and development-branch copies are not additional application targets except for the expressly scoped root supersession banner; later branch integration is a separate handoff. All unchanged ACs and historical snapshots are retained.

### P1 — sprint-status.yaml

File: `_bmad-output/implementation-artifacts/sprint-status.yaml`.

- OLD `last_updated: 2026-11-15` → NEW `last_updated: 2026-11-18`, actual application date (the Nov17 draft proposed Nov17).
- OLD `epic-27: backlog` → NEW `epic-27: in-progress` (same key, no new slices).
- OLD `epic-28: backlog` → NEW `epic-28: in-progress`.
- OLD `28-3-researcher-distill-prompt: ready-for-dev` → NEW `28-3-researcher-distill-prompt: in-progress`.
- Keep 27-1/27-2/28-1/28-2 `review`, 28-4 and epic retrospectives `backlog`, ops-ci-release-ready `backlog`. No done flips.
- Replace 28-1's “hosted proof of the k-repeat dispatch PENDING” comment with “k-repeat live evidence run 43770006257; merged PR #22 at fad08ae0; discipline 43823765832 success; closure remains pending review/proof-record reconciliation under SCP 2026-11-17”.
- Update 28-2/28-3 comments with current landing/local-only evidence and the SCP link; do not replace measured limits with a completion claim.
- Update ops-ci-release-ready comment's old hosted-pending LoomFix summary: “LoomFix merged c2426f97, run 43860007726 success; independent review debt and timeout cause remain open; existing-key story creation/activation required under SCP 2026-11-17.” Retain other open work and deliberate backlog explanation.
- Replace current unqualified hosted-pending summaries for 27-1/27-2 with “Implementation is on merged main; story-specific hosted evidence mapping and review-contract closure remain pending under SCP 2026-11-17.” Do not invent successful execution of either exit target.
- OLD `epic-28-retrospective: backlog` comment saying it preflights 28-4 → NEW keep `backlog`, with “Performed after accepted Epic28 scope and exits complete. Before 28-4 activation, create-story re-measures/re-creates the existing record under the proved 28-1/28-2 method; that story preflight is not completion of this epic retrospective.” This removes a retrospective/preflight dependency cycle.

Rationale: authoritative status must reflect work begun, without prematurely certifying closure.

### P2 — Epic 28 and epic index

File: `_bmad-output/planning-artifacts/epics/epic-28-spirit-prompts-and-evaluation.md`.

- OLD header “**Status:** `backlog` — filed 2026-11-15 …” → NEW current header “**Status:** `in-progress` — filed 2026-11-15; reconciled by SCP 2026-11-17. Operator-approved Nov15 scope is retained; this SCP is the prospective correct-course record. `sprint-status.yaml` remains authoritative.” Preserve the filing provenance in the following paragraph.
- OLD table 28-1/28-2 `ready-for-dev` → NEW `review` with merged code/CI references and outstanding closure record; 28-3 `ready-for-dev` → `in-progress`, local branch only; 28-4 stays backlog.
- Add dated current-state/closure note: reviews 281/282 actually activated code-review; missing explicit axes/re-execution evidence must be resolved, not silently waived. Researcher T4/T5 are tasks within 28-3; no 28-5 exists.
- Keep the historical `bf3cba25` exit-provenance block explicitly historical. Keep all five exit commands and the distinction between GA-critical 28-1/28-2 and recommended 28-3.
- Replace the live Dependencies summary's unqualified Epic27 hosted-pending phrase with the same merged-main/story-specific-proof-mapping boundary used in P1/P4. Do not alter the historical creation measurement.

File: `_bmad-output/planning-artifacts/epics/index.md`.

- OLD Epic27 and Epic28 index entries `backlog` → NEW `in-progress`.
- OLD 28.2 index “live precision 0.652 vs 0.85” → NEW “v1 live precision 1.0; historical 0.652 before tuning; review closure pending”.
- OLD 28.3 “GA membership D-28-3-01” → NEW “GA-recommended only; D-28-3-01 ruled B; local implementation in-progress”.
- Replace the current Epic27 index's unqualified “hosted proof pending” with “implementation on merged main; story-specific hosted evidence mapping and review-contract closure pending under SCP 2026-11-17”.
- Add this SCP and the corrected session roadmap to navigation; retain Nov12/13 SCP links.

### P3 — existing story records

Files: `_bmad-output/implementation-artifacts/28-1-spirit-evaluation-protocol.md` and `_bmad-output/implementation-artifacts/28-2-butler-halt-prompt.md`.

OLD: last implementation/ship notes without the final PR22 landing and explicit remaining governance boundary.

NEW: append a dated “Course-correction reconciliation — 2026-11-17” section with PR22 SHA/run, live-run reference, positive review activation evidence, and open closure checklist: identify coverage of Blind/Edge/Acceptance/Test-Infrastructure axes; map existing proven-red evidence; supply missing focused-review execution evidence under current contract; retain methodological limitations; normal closing checks before done. All remain `review`. No historical verification numbers are rewritten as new runs.

File: `_bmad-output/implementation-artifacts/28-3-researcher-distill-prompt.md`.

- OLD `Status: ready-for-dev` → NEW `Status: in-progress`.
- OLD unchecked T0 → NEW checked T0 (rulings resolved and 28-1 landed).
- Keep T1/T2/T3 unchecked in this main-derived record but annotate “implemented locally, acceptance/landing pending” with exact current commits `4e293036`, `170c5bbb`, `c69ebd51`. This avoids importing the branch's overstated acceptance checkboxes.
- T4/T5/T6 remain unchecked. Add T6 prerequisite: integrate latest main without overwriting local work; review the proper merge-base diff; complete independent review and any review fixes before live dispatch/promotion/landing.
- OLD Dev Agent Record `<set by dev at story start>` → NEW first model-shaped token in `### Agent Model Used` is `zai/glm-5.3`, explicitly qualified as implementer attribution recorded in retained branch history, not independently re-attested runtime identity. State that the dispatched Dev283 Sonnet agent stopped on 429 before editing and is not credited as implementer. Record local commits, retained prepush receipt with substrate skips, and absence of hosted/live/promotion proof or completed review. Do not import the branch's incomplete five-entry File List as a complete manifest: the actual three-dot patch contains 20 files across evaluator, CLI, cassette, journey-test, prompt, records and KLOC changes; list that complete branch-qualified scope.
- Add an explicit supersession note for the local branch record's obsolete `beb63d2e`/`22157f32` references and early UNVERIFIED/no-edit statements. The corrected story is the handoff source at integration; merge these record changes into the dev branch before any next development/landing, rather than blindly replaying a stale dispatch brief.
- Preserve `context_commit: bf3cba25` as creation provenance. Record original implementation base `fad08ae018fc18a8498119f36b79c7a43614d7bb`; later integrated review base/head are separate facts to record when they exist. Before integration, the three-dot branch comparison excludes main-only LoomFix removal; after integration, bind review to the ancestor base/final head including conflict resolutions.

### P4 — Epic 27 state and evidence boundary

Files: `_bmad-output/planning-artifacts/epics/epic-27-reasoning-model-adapter.md`, `_bmad-output/implementation-artifacts/27-1-manifest-model-pin-to-wire.md` and `_bmad-output/implementation-artifacts/27-2-provider-usage-fixes.md`.

OLD header backlog → NEW in-progress; retain both stories review. Add a dated reconciliation section to the epic and both story records; update story `updated` dates, not historical implementation dates. Preserve completed cross-family review rounds and finding dispositions. Explicitly retain the stories' recorded fact that the Blind/Edge/Acceptance net **was not run**; inventory Test-Infrastructure coverage and reviewer-side focused execution, assigning only missing work to the independent reviewer. Current summaries say implementation is on merged main, while story-specific hosted evidence mapping and review-contract closure remain pending under this SCP. Keep original pending-proof statements only as explicitly dated history. Neither aggregate success nor a merged commit checks a story's hosted-proof checkbox without mapping its named test target. Later S3a–S9 remain unfiled/after GA. Do not change ACs or declare spend-dependent future epics complete.

### P5 — PRD and architecture trace; no UX redesign

File: `_bmad-output/planning-artifacts/prd/project-scoping-phased-development.md`, immediately after the existing Nov13 GA-set paragraph and before Phase v1.x.

OLD: no dated Epic28 addition at that location.

NEW paragraph:

> **[DELTA-2026-11-17, SCP 2026-11-17; records the operator's 2026-11-15 Spirit-quality ruling.]** The GA set above additionally requires `28-1-spirit-evaluation-protocol` and `28-2-butler-halt-prompt`; the named S2 usage-fix vehicle is `27-2-provider-usage-fixes`. `28-3-researcher-distill-prompt` is GA-recommended only (D-28-3-01 B); `28-4` is not GA. Requirement floors are unchanged. Measured small-corpus live passes, offline replay, independent review and complete PRD compliance are distinct claims. Current evidence and remaining work are in `session-roadmap-2026-11-16.md`; tracker status remains authoritative.

File: `_bmad-output/planning-artifacts/architecture-maos-minimal-opus/6-reference-spirits.md`.

OLD: no Epic28 evaluation trace note.

NEW dated navigation note after the opening paragraph: Epic28 versions/hash-binds prompts and evaluates them outside the kernel under the unchanged §6 and §9.5 contracts; see SCP, protocol and session roadmap. No architecture decision, invariant, numeric floor or public ABI changes in this correction.

Intentionally unchanged: PRD functional/NFR numbers, success-criteria thresholds, architecture §9.5/Table9.5-1 and Appendix F, UI/UX analysis/wireframes, source code, cassettes and workflow YAML. This is not an unrequested global historical-spec cleanup.

File: `RELEASE-HOLDS.md`, existing-vehicle navigation only. In GA-tag procedure item 1, OLD “the reasoning-model adapter story S2 (usage fixes; its key is filed at story creation)” → NEW “`27-2-provider-usage-fixes` (reasoning-model adapter design S2; existing story in `review`)”. In claim-boundary rows 7–8, link to the already-filed Epic27 and identify S4 as an unfiled post-GA slice rather than saying the epic will be filed in the future. Preserve every claim boundary, GA criterion and perf rule; a separately approved D-CC28-01 resolution is recorded in its decision memo, not hidden in this navigation edit.

### P6 — CI plan, perf ruling and deferred-work records

Files: `_bmad-output/planning-artifacts/ci-release-ready-program-2026-11-14.md` and `_bmad-output/planning-artifacts/decisions-2026-11-14-release-ci.md`.

- Add a dated current reconciliation section: W0–W4 landed and reviewed; not a claim that their story lifecycle was followed. Existing-key `ops-ci-release-ready` must go through create-story before activation. LoomFix PR23 is merged/hosted-green but independent review debt remains. Preserve release-ready rehearsal and nightly proof gaps.
- Append a prospective D-CC28-01 resolution only if the operator separately selects retain B1: current behavior retained, contradictory Nov14 all-PASS sentence superseded for current planning, original statement preserved as history. If deferred, append only an unresolved-conflict/implemented-behavior cross-reference; no policy resolution is claimed.

File: `_bmad-output/implementation-artifacts/deferred-work.md` (the two final LoomFix-related rows only, plus a dated corrective-work cross-reference).

- OLD timeout row “Status: observability implemented, root cause still open, hosted proof pending.” → NEW “Status: observability landed in c2426f97 (PR #23), discipline 43860007726 success; independent-review reconciliation pending under SCP 2026-11-17; timeout root cause remains open.” No claim the timeout is fixed.
- OLD migration row “Hosted 2-core runners passed by scheduling: …” → NEW “[INFERENCE] Runner concurrency/scheduling is a plausible explanation for the hosted/local difference, not observed causal proof.” Preserve the separately observed shared-environment/different-lock defect and local results.
- OLD migration row “Status: fixed in branch, hosted proof pending.” → NEW “Status: shared-lock fix landed in c2426f97 (PR #23), discipline 43860007726 success; independent-review reconciliation pending; hosted/local scheduling attribution remains inference.”
- Add a dated cross-reference assigning the pending corrective reviews/governance to the existing ops key and this SCP; no assertion that a new story was created or old debt eliminated.

### P7 — current hierarchical roadmap and historical navigation

File: `_bmad-output/planning-artifacts/session-roadmap-2026-11-16.md` (new in main-derived correction tree; replaces the obsolete handoff's current-state claims, not its underlying historical evidence).

OLD: main=fad08ae0; no edits for 28-3/LoomFix; re-dispatch both; automatic done-flips; ephemeral local:// briefs; stale model policy claimed accepted without original approval provenance.

NEW: the stage plan in §5 below, with commit/run/branch-qualified states, positive actual review evidence, explicit missing gates and ownership, no automatic done flips, no reimplementation of merged LoomFix, and no ephemeral brief dependency. Preserve useful release/CI/live evidence pointers and limits, E20-A1–A17 and carried E19-A4–A6 with their existing statuses, and the pending CODEOWNERS-owner, macOS-runner-pinning, example-Spirit artifact-decoupling and timing-policy decisions. Their existing owner or operator-decision requirement is retained; this SCP neither resolves them nor authorizes execution. Current routing is resolved before later execution, not inferred from an old brief.

File: `_bmad-output/planning-artifacts/maos-grand-plan-2026-10-22.md`.

OLD: authority paragraph links only to current tracker.

NEW: append a navigation sentence beneath that paragraph: “For the dated 2026-11-17 current roadmap and Epic27/28/workflow reconciliation, see session-roadmap-2026-11-16.md and sprint-change-proposal-2026-11-17.md. The historical body below remains unchanged.”

The old root handoff exists on disk but is absent from root HEAD. Preserve its body verbatim and add only a dated local supersession banner linking to the corrected worktree file; this banner is expressly part of document approval. Do not stage that root file, change root tracked artifacts, advance root main, or delete dev worktrees/local commits. The Researcher branch already tracks the roadmap path, so later integration must deliberately reconcile the add/add conflict: keep the corrected current roadmap and useful original evidence as dated history, never blindly choose an entire “ours” or “theirs” file.

Later branch-integration targets also include `_bmad-output/planning-artifacts/dev283-dispatch-brief-2026-11-16.md` and `_bmad-output/planning-artifacts/loomfix-dispatch-brief-2026-11-16.md`, both committed by `4e293036`. Preserve their bodies and prepend: “HISTORICAL — NOT AN EXECUTION ORDER. Superseded by SCP 2026-11-17 and the reconciled session roadmap. Do not redispatch this brief. Researcher implementation exists locally; LoomFix is merged.” Replace current resume pointers with the reconciled story/roadmap. These branch edits are not performed by the Stage0-only approval.

### Bounded Stage0 application manifest

In the correction worktree, only the following repository-relative artifacts may change:

- `_bmad-output/implementation-artifacts/sprint-status.yaml`
- `_bmad-output/implementation-artifacts/28-1-spirit-evaluation-protocol.md`
- `_bmad-output/implementation-artifacts/28-2-butler-halt-prompt.md`
- `_bmad-output/implementation-artifacts/28-3-researcher-distill-prompt.md`
- `_bmad-output/implementation-artifacts/27-1-manifest-model-pin-to-wire.md`
- `_bmad-output/implementation-artifacts/27-2-provider-usage-fixes.md`
- `_bmad-output/implementation-artifacts/deferred-work.md` — named rows/cross-reference only
- `_bmad-output/planning-artifacts/sprint-change-proposal-2026-11-17.md` — approved copy/application record
- `_bmad-output/planning-artifacts/sprint-change-proposal-2026-11-17-review.md` — durable review/disposition record
- `_bmad-output/planning-artifacts/session-roadmap-2026-11-16.md` — new current roadmap
- `_bmad-output/planning-artifacts/epics/epic-28-spirit-prompts-and-evaluation.md`
- `_bmad-output/planning-artifacts/epics/epic-27-reasoning-model-adapter.md`
- `_bmad-output/planning-artifacts/epics/index.md`
- `_bmad-output/planning-artifacts/prd/project-scoping-phased-development.md`
- `_bmad-output/planning-artifacts/architecture-maos-minimal-opus/6-reference-spirits.md`
- `_bmad-output/planning-artifacts/ci-release-ready-program-2026-11-14.md`
- `_bmad-output/planning-artifacts/decisions-2026-11-14-release-ci.md`
- `_bmad-output/planning-artifacts/maos-grand-plan-2026-10-22.md`
- `RELEASE-HOLDS.md` — existing-vehicle navigation only

The root proposal/review are authoring artifacts; after approval keep their decision/application facts synchronized with the correction copies. The root handoff receives only the explicitly approved local banner. No other root or dev-branch file is an immediate target.

### Document-only verification after approval

Parse YAML, check local relative links and exact status agreement across tracker/stories/epics/index, and compare the changed-path inventory with the bounded manifest. From the correction worktree, use the existing `/mnt/build/cargo-maos-parity/debug/xtask`, without Cargo, for `check-dev-record-completeness --stories-dir _bmad-output/implementation-artifacts --sprint-status _bmad-output/implementation-artifacts/sprint-status.yaml --json`, `check-dev-model-tier --json`, `check-review-findings-resolved --stories-dir _bmad-output/implementation-artifacts --sprint-status _bmad-output/implementation-artifacts/sprint-status.yaml --json`, `check-epic-close-coherence --json` and `check-decision-register --json`. Record executable provenance limits and actual exits; any marker-only gate pass is not proof of independent review. Do not add `check-exit-commands` until its subprocess/build requirements are verified safe for this no-Cargo application. Do not change source, fixtures, gates or policy merely to force a green result. No story done flips occur here.

## 5. Implementation handoff — hierarchical multi-session roadmap

Stage labels group work; they are not a single blocking queue, additional story IDs or new dependencies. After Stage0, the required governance/GA lane and optional Researcher lane may advance independently once separately authorized to resume. An unmet 28-3 development, reviewer-availability, paid-dispatch or promotion gate pauses only 28-3, not GA engineering or release proof. Each future session reads this SCP, corrected roadmap, tracker and owning story; resolves current config/customization, verifies branch/base and resumes the first unmet gate in its selected lane. Reconcile each review/proof obligation before its owning closure or affected landing. No project-wide landing barrier is introduced; a pause never makes unfinished work done.

### Stage 0 — Corrective governance (this workflow)

- 0.1 Orchestrator: complete impact analysis and checklist; present this whole SCP.
- 0.2 Operator: confirm Incremental/Batch mode; approve/revise the complete document/status proposal and separately decide or defer D-CC28-01. Neither silence nor starting/reviewing the workflow is approval.
- 0.3 Orchestrator/docs role: after explicit document approval, apply P1–P7 in the isolated correction tree, conditional on the separately recorded perf decision; preserve review/backlog states lacking closure evidence and run document/YAML/link/contract consistency smoke checks. No done flip, Cargo invocation, hosted or product live-inference run in this application.
- 0.4 Record exact approval, applied paths, verification result and subsequent handoff in §7. This correct-course closes when these artifacts and routing are complete, **not** when all future engineering is finished.

### Stage 1 — Reconcile each owning change's review/proof-record debt

- 1.1 PO/story-creator: create the measured story for the existing `ops-ci-release-ready` key; distinguish already-landed W0–W4 from remaining ACs. Then activate it normally. Reuse the key and real evidence; do not invent past create-story/dev-story execution. If required model unavailable, record blocker; no silent substitution.
- 1.2 Reviewer: reconcile 28-1/28-2's actual bmad-code-review workstreams against required review axes and focused re-execution contract. Reuse existing findings, fixes and evidence; perform only missing work. Record unresolved findings in their owning story; no green-CI-only done flip.
- 1.3 Reviewer: independent review of the actual LoomFix patch at c2426f97 against its parent, including stderr/stdout contract and shared MAOS_HOME lock consumers. Keep timeout cause unknown. Developer patches only concrete accepted findings, with focused verification once on the changed final tree.
- 1.4 PO/reviewer: map Epic27's two existing exit commands to actual retained hosted evidence; close only after story ACs/review/proof records are satisfied. No need to rebuild unchanged code merely to reconstruct a note when retained evidence suffices.
- 1.5 Docs closer: only after closure criteria, perform the contract's status-sensitive checks, update story/tracker consistently and record final-tree CI/push evidence under normal landing procedure. This stage may wait for reviewer/model availability; do not call it complete now.

### Stage 2 — Finish Story 28-3, without confusing branch implementation with acceptance

**Optional lane:** none of Stage2.0–2.5 becomes a GA prerequisite through this roadmap.

- 2.0 Integrator: reconcile correction records into `dev_ws-e283`, integrate the main-only LoomFix change without discarding local edits, and bind review to the actual story diff/base. Do not rerun the interrupted original dispatch as if no code exists.
- 2.1 Developer: activate `bmad-dev-story`, resolve config/customizations and current model routing; inventory T1–T3 against existing ACs. The three local commits are implementation, not a finished story. Close any actual omissions, including strict malformed-output accounting, unchanged five-metric/zero-leakage gate semantics, floor-record validation and judge-repeat workflow execution path, by the story's existing contract—not by accepting prior completion labels.
- 2.2 Independent reviewer: finish `bmad-code-review` on the integrated final implementation with required axes and author/reviewer separation. The cancelled Review283 is not a verdict. Fix concrete findings and exercise only affected behavior.
- 2.3 T4/AC5: on separately authorized paid dispatch, k=5 full repeats plus judge-only repeat; archive actual inputs/output, cost, prompt/model identity, agreement and all failure results. No retry-to-green or invented measurement. If paid execution is not authorized/available, T4 stays pending.
- 2.4 T5/AC1,2,6,7: calibrate at unchanged minima, promote the ruled median live cassette, re-pin survey/verdict/corpus evidence, implement/run the named live-baseline and replay proofs. A post-tuning shortfall opens a measured spec-change D-row; this proposal cannot pre-approve a floor reduction.
- 2.5 T6: focused proof, required local prepush, final independent review disposition and normal hosted landing. Only then consider done. GA still does not wait for this recommended story by new decree.

### Stage 3 — GA engineering and release-proof closure

- 3.1 DEV/PO: execute remaining GA stories 21-3 AC1,21-6,21-7,narrowed21-9,21-10,21-12 and quarantine closure, using create-story→dev-story→code-review as applicable. Their backlog is not erased by release/CI success. Triage 21-4's residual owner/decision rows before key removal/epic close.
- 3.2 CI story owner: obtain valid hosted ci-nightly proof, fix any test timing causes and record ten consecutive qualifying green runs for each affected nfr-rel-11/expensive-tests job before re-promotion/GA. Observed since drafting: both jobs failed `Record the nightly result` in hosted runs 43881024403 and 44108052560 on `c2426f97`; no inference about test-body outcomes. Restore valid result recording. Record run IDs, SHAs, attempts and actual job results; retain failures and prohibit retry-to-green. One dispatch yields at most one qualifying result; no calendar minimum. Keep advisory jobs advisory and the example-Spirit artifact dependency intact unless separately changed and proven.
- 3.3 CI story owner: resolve the existing user-facing rc package-name defect through the deferred row's bounded implementation or documented-rename option, retaining signature/hash verification and focused regression evidence. Separately obtain missing hosted proof of already-landed container/docs-site changes; do not reimplement them or call the user-facing defect fixed because the container job is green. Retain flake A–E classification, ledger-binding/timing-policy and local/hosted-parity debt; preserve no-retry-to-green and observation/inference distinctions.
- 3.4 Tag lane: first land all intended code, CI re-promotion, version/release-note and story/tracker closure changes. Freeze the exact candidate main SHA, obtain its required discipline checks and actual T3 chain, and complete non-publishing release rehearsal/precondition checks on that same SHA. A subsequent main change, including documentation-only changes, invalidates the frozen candidate and requires the applicable exact-SHA checklist again. Tag only with separate operator authorization; record publication afterward without rewriting tagged evidence. Do not dispatch/tag from this document workflow. Perf evidence and the no-external-pen-test/no-ECCN boundaries remain explicit nonclaims.

### Stage 4 — Later epic progression (Enterprise-Fit and adapter slices after GA)

- 4.1 Epic21 retrospective preflights Epic22; then Epic22→23→24→25→26 with each prior retrospective/preflight. Existing scope/dependencies remain.
- 4.2 Epic27 retrospective preflights unfiled S3a–S9; create actual keys then. S2 already has key27-2; do not list S2 as an uncreated future slice.
- 4.3 Epic28's non-GA expansion: after 28-2 is done and proves the method, create-story re-measures/re-creates the existing 28-4 record with ruled ACs/exit lines before activation. This story preflight is not completion of the epic retrospective; the retrospective follows accepted Epic28 scope/exits. Preserve D-28-4-02 B, D-28-4-03 A and D-28-4-04 A: non-model Spirits remain out of scope until they gain a model call, Worker quality stays with Epic26, digest is inventory-only. “Per-Spirit ACs” authorizes no excluded prompt/live-evaluation work. 28-4 is not 28-3 T4/T5 and is not newly constrained to after GA.

### Stage 5 — Retained non-gating/post-tag backlog; no destructive side effects

- 5.1 Test-velocity B: reconcile 20-15/20-16 retrospective D-rows, advisory-vs-binding budgets and two-tier substrate work against already landed W0–W4 before proposing any remaining change. Locate and retain the actual no-retry-to-green ruling; do not re-open settled approvals by vague labels.
- 5.2 Test-velocity C: inventory xtask artifact, rust-cache shared-key/save-if-main and cargo-deny push-path items against landed work; create measured remaining stories only for real gaps.
- 5.3 Test-velocity E: target pruning/worktree cleanup remains separately controlled. Cargo idleness alone is not authorization to delete caches, evidence or operator files; assess ownership/active jobs and obtain destructive-operation approval.
- 5.4 Third-set SCP B1–B8: preserve approvals, reconcile item-by-item applied vs residual work against current tree. Do not repeat applied edits or call an approved proposal fully implemented without evidence.
- 5.5 Flake program: reuse classification/root-cause findings and existing CI owner; unresolved policy tradeoffs go to explicit rulings, not silent changes of deadlines/floors/retries.
- 5.6 Carry-forward ledger: keep E20-A1–A17 and E19-A4–A6 identifiable, with existing done/open dispositions unchanged until evidence supports a correction. E20-A8 remains a pre-GA evidence obligation. Keep CODEOWNERS ownership, `macos-latest` pinning, example-Spirit artifact decoupling and timing-policy choices explicitly pending; name the existing owner/decision requirement and do not silently resolve or execute them.
- **Superseded 2026-11-24:** E20-A8 waived by operator 2026-11-24 (too restricted and time-consuming; no gate reads it; GA candidate report kept for the record); it is no longer a pre-GA evidence obligation (closed-by-waiver). The rest of 5.6 stands.

### Crosswalk of the nine paused task-ledger items

These are the nine previously paused task-ledger entries, not a claim that five regrouped bullets exhaust all project work. Existing approvals/statuses take precedence over stale task shorthand.

| Paused ledger item | Retained route / owner / boundary |
|---|---|
| B: retro D-rows 20-15/20-16, R3 per-binary budgets advisory, two-tier substrate tests; locate no-retry-to-green ruling | 5.1, orchestrator/PO; reconcile landed work before proposing residual changes |
| C: xtask artifact, rust-cache shared-key/save-if-main, cargo-deny advisories off push path | 5.2, orchestrator/CI owner; inventory first, no duplicate implementation |
| E: prune target when Cargo idle | 5.3, operator-controlled destructive action; not authorized here |
| GA perf ABSENT change D-E20-10 plus re-own two recurring flakes D-E20-2 | D-CC28-01 records only any new conflict decision; D-E20-10/E20-A15 stay done; actual residual flakes route to 3.3/5.5 under CI owner |
| Third-set approved SCP B1–B8 items | 5.4, existing named owners/PO; retain approvals and prove applied/residual split |
| Adapter S2–S9 story creation after SCP | 1.4 for already-filed27-2/S2 closure; 4.2 for unfiled S3a–S9 after GA, story-creator; no duplicate S2 |
| Flake A–E program, timing policy, cold-swap race, nonce/ledger, rerun ambiguity | 3.3/5.5, CI owner/operator policy decisions; preserve already-landed cold-swap fix and open limits |
| Flip 28-1/28-2 done with run43823765832 | 1.2/1.5, independent reviewer then docs closer; run alone does not authorize done |
| Story28-3 dev/live measurement/floors | Optional Stage2, owning DEV/reviewer/operator; no GA blocking edge or implicit resume/spend authorization |

### Handoff acceptance and responsibilities

| Recipient | Responsibility | Observable completion |
|---|---|---|
| Orchestrator/PO | Stage0 document application; lifecycle ownership; ensure later branch records reconcile | Approved SCP, consistent tracker/story/epic/index/current roadmap, application/check log |
| Story-creator | Existing ops key and later 28-4/adapter story creation | Measured story record with real ACs/owners/decision rows, no retrospective fabrication |
| Developer | Only named remaining product/CI tasks | Full owning AC behavior, focused evidence, normal dev record; no new scope by assumption |
| Independent reviewer | Missing axes/execution evidence and cancelled/skipped review closure | Actual report/verdict with tree/base, author separation, findings disposition and required proof |
| Docs closer | Final status changes after gates | Matching story/tracker status and exact CI/closing evidence, not simply a prose “ship” |
| Operator | Complete-SCP decision, subsequent material policy/spend/tag/destructive choices | Explicit recorded decision; unapproved operations remain pending |

## 6. Change-navigation checklist

`[x]` analysis complete; `[N/A]` not applicable; `[!]` future approval/application or execution gate, with owner above. A future engineering gate is not disguised as a blocker to writing an honest proposal.

| Item | Status | Result |
|---|---|---|
| 1.1 Triggering story | [x] | 28-1/28-2 live floor miss and 28-3 stale lifecycle, plus operator's workflow audit request |
| 1.2 Core problem | [x] | Emerging measured requirement plus execution/approval/status-provenance drift; not a strategic product pivot |
| 1.3 Evidence | [x] | §1.1 source docs, historical consult, GitHub metadata and retained receipt |
| 2.1 Current epic viability | [x] | Epic28 viable under existing numerical/GA decisions |
| 2.2 Epic changes | [x] | Status and trace reconciliation; no extra epic or deleted story |
| 2.3 Remaining epics | [x] | §2.2 reviews Epic21–28 and spend/invariant dependencies |
| 2.4 Invalidated/new epics | [x] | Assessed: no planned epic is invalidated and no new epic is required. |
| 2.5 Order/priority | [x] | Each review/proof obligation binds its owning closure or affected landing; no global landing barrier or new GA edge to28-3. |
| 3.1 PRD | [x] | Add scoped GA trace; all floors retained |
| 3.2 Architecture | [x] | Existing components/ABI/invariants unchanged; trace note only |
| 3.3 UI/UX | [x] | Available UX context assessed: no interaction, screen or accessibility revision is required. |
| 3.4 Secondary artifacts | [x] | Tracker, stories, CI plan, decision memo, deferred rows, live roadmap and historical navigation |
| 4.1 Direct adjustment | [x] | Viable and recommended; low document/medium later closure effort, inference |
| 4.2 Rollback | [x] | Evaluated, rejected; high cost/risk without governance benefit |
| 4.3 MVP review | [x] | Evaluated, scope reduction rejected; not necessary |
| 4.4 Selection | [x] | Direct adjustment, Moderate PO/DEV handoff |
| 5.1 Issue summary | [x] | §1 |
| 5.2 Impact/adjustments | [x] | §2/§4 |
| 5.3 Recommendation | [x] | §3 |
| 5.4 MVP/action plan | [x] | No new reduction; §5 stages |
| 5.5 Agent handoff | [x] | §5 responsibilities and evidence requirements |
| 6.1 Checklist review | [x] | Both GPT reports reconciled in the durable review record; retained nine-task crosswalk, action ledger and explicit remaining gates are accounted for. |
| 6.2 Proposal accuracy | [x] | Integration-owner consistency smoke passed: 26 checklist IDs, nine paused-task rows, 19 bounded manifest paths, normalized paths and required authorization/lane boundaries. This is not an independent second review or product proof. |
| 6.3 Operator approval | [x] | Nov18 explicit document approval after Batch review, P1–P7 only; D-CC28-01 remains deferred. |
| 6.4 Sprint-status update | [x] | P1 applied in the correction worktree; no done flips. See the application receipt. |
| 6.5 Final handoff | [x] | Current roadmap and owner routing recorded. Engineering execution remains paused. |

## 7. Workflow execution log and application record

- 2026-11-17: loaded skill, resolved customization, loaded config and full checklist. Batch was used to present this draft; an explicit operator selection of Incremental or Batch is not recorded. This presentation choice is not approval or a workflow waiver. No activation hooks were configured. Persistent project-context glob had no discovered file.
- 2026-11-17: verified remote main and created a separate main-based correction worktree; no root tracked-file update or checkout advancement.
- 2026-11-17: two Anthropic scouts failed at startup with 429, before research/edits. An explicit alternate-model retry was refused because per-call model override is disabled. Analysis continued inline; no tool setting/policy was changed.
- 2026-11-17: `CorrectionHistory` completed a read-only consult using the original session source. Positive workflow/review evidence and missing-provenance boundaries are incorporated above.
- 2026-11-17: read-only GitHub metadata and retained local evidence inspected. No new tests, builds, hosted or paid dispatch.
- Initial checkpoint (2026-11-17): approval, application and verification were pending; §5 was the proposed handoff.

### Independent proposal review requested

- 2026-11-17: the operator answered the complete-proposal approval form with “delegate the proposal to gpt-6.1-sol to review and refine”. This is a review/refinement instruction, **not approval**.
- Two configured reviewer passes completed: `ReviewScpProcess` (workflow/approval/evidence boundaries) and `ReviewScpEdits` (artifact changes, dependencies and executable handoff). Findings and dispositions are recorded in `sprint-change-proposal-2026-11-17-review.md` and incorporated before renewed approval.
- Input-load inventory: 13 PRD files, 42 epic-directory files and 26 architecture files. Six initially truncated epic reads were completed through smaller exact ranges with reconstructed byte sizes matching reader metadata. The available coding-delegation UX analysis was also read through its remaining sections.
- No existing artifact correction, story done flip, product change, build/test, hosted dispatch, paid inference, push, merge, tag or cleanup was authorized by that answer.
- `ReviewScpProcess` and `ReviewScpEdits` both completed on configured/runtime `openai-codex/gpt-6.1-sol`, each recommending revision before approval. Their concrete findings are incorporated into the refined proposal and recorded with dispositions in `sprint-change-proposal-2026-11-17-review.md`. No independent second review of the refinements or approval is claimed.
- Refined-proposal consistency smoke: PASS (53,978-byte proposal before this log/checklist update; 26 checklist IDs; nine paused-task crosswalk rows; 19 Stage0 manifest paths; normalized application paths and explicit pause/optional-lane/ten-run/exact-SHA/separate-perf-decision boundaries). This was a throwaway document check, not Cargo, product tests, a project gate, or evidence of completed code review.
- Renewed decision form on 2026-11-17 returned `mode=batch`, `document_decision=hold`, `perf_decision=defer`, no conditions. At that checkpoint only the proposal and review record were authored; no approval or application was claimed. The Nov18 decision below supersedes the document hold only.

### Operator approval and scope — 2026-11-18

- Operator: “문서 정정 — 승인”. This supersedes the earlier document hold in the Batch form. D-CC28-01 defer is unchanged; no execution, CI dispatch, product/paid run, integration, commit, push, merge, tag or cleanup approval was given.
- Apply the approved Moderate PO/DEV document handoff only, to the P1–P7 bounded manifest in `dev_ws-course28` and the scoped root banner/authoring copies. Dates record today’s application, not a retrospective workflow claim. Hosted nightly evidence obtained read-only after drafting updates the recorded fact of execution; it changes no gate or policy.
- Application: P1–P7 in the correction worktree (19 manifest paths), plus the original-checkout handoff banner and synchronized authoring copies. No historical body rewrite, `done` flip or research-branch integration. The correction-worktree roadmap (`session-roadmap-2026-11-16.md`) and §5 route remaining work to PO/story creator, developer, independent reviewer, CI/release owner and docs closer upon separate authorization.
- Verification: PASS. YAML parsed; three status transitions and the application date are the only tracker data changes; action items and all closure statuses remain intact. Story, epic and index states agree. Checked all 19 manifest paths, 38 new local links including the root banner, and matching authoring copies.
- Prebuilt `/mnt/build/cargo-maos-parity/debug/xtask` (local executable dated Nov16, not rebuilt or attested at the correction SHA): `check-dev-record-completeness`, `check-dev-model-tier`, `check-review-findings-resolved`, `check-epic-close-coherence`, and `check-decision-register` all exited 0 and reported pass. Dev-record completeness reported existing dispositioned ownerless rows, not new violations. These are document/gate-parser checks, not evidence that outstanding independent reviews, exit commands, CI or paid runs happened.
- Stage0 document application and handoff complete in the isolated worktree. Original tracked checkout and remote main unchanged; nothing committed, pushed or merged. The next engineering handoff requires explicit resume authorization. The pending perf choice remains independent.
