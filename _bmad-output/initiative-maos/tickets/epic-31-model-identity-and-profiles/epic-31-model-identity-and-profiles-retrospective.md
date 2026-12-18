---
epic: epic-31-model-identity-and-profiles
date: 2026-12-18
verdict: rejected
criteria: declared
headless: true
---

# Model identity and profiles retrospective

## Epic summary

The [epic](epic-31-model-identity-and-profiles.md#requirements) requires trustworthy requested/returned identity, typed refusals, reviewed profiles and defaults, a common sampling resolver, pre-transport rejection of unknown models, and a human-governed offline steward. Its Done when also requires hermetic story exits and closure of Epic 27 F1–F5. The ticket-store `status` for this folder reports all six rows **done**, state **done**; `pending_tickets: []`; none remains merely built. The plans' historical Auto Run Result sometimes says built; the current ticket store controls completion.

### Inventory and attributed changes

`find` was queried for all six references. The first three entries were not pulled into separate story files (`file: null`); their descriptions and verify commands remain in [tickets.toml](tickets/tickets.toml). The other three have linked story files below. All six plans are present. No epic run folders or companions are listed; the orchestrator's session transcript is unavailable, so process conclusions use the plans' review/fix-round and Auto Run Result sections and commits, not a reconstructed conversation. The [previous epic's retrospective](../epic-30-spirit-prompt-adoption/epic-30-spirit-prompt-adoption-retrospective.md) is available.

The `git_evidence.py` pre-pass ran once per baseline range; boundaries follow successive plan baselines, with the final range cut at the last identified 31.6 fix rather than HEAD. These ranges can include unrelated commits, so the named commits, not every file in each interval, are the attribution. All six baselines are present in the mainline sequence.

| Ticket and evidence | Range; principal commits | Tests and verification record |
|---|---|---|
| 31.1 identity: [plan](tickets/story-requested-and-returned-model-are-recorded-separately-and-a-m-plan.md) | `c01a8c0..fb35331`; `e485c884`, `2fe36f7f`, `17fb8e23` | `model_attribution_f1`, `recorded_completion_28_4`, `manifest_model_pin_s1`, `model_attribution_cost_f1`; planted comparison removal failed; landing/hosted evidence in plan. |
| 31.2 typed errors: [plan](tickets/story-provider-refusals-and-partial-answers-carry-the-right-type-plan.md) | `fb35331..29a6a07`; `fc8b066e` | `provider_refusals_f2_f4` 6 and `inference_error_mapping_f2` 5; header-delay plant failed; measured kernel re-pin. |
| 31.3 profile/defaults: [plan](tickets/story-a-reviewed-profile-file-carries-the-provider-default-models-plan.md) | `29a6a07..28419671`; `d23bf702`, `417dc546` | `model_profiles_s3a` 11, manifest 11, residual 43, currency 21; exact-overlay plant failed; hosted image evidence at corrected landing. |
| 31.4 resolver: [story](tickets/story-one-resolver-decides-sampling-and-the-anthropic-off-switch.md), [plan](tickets/story-one-resolver-decides-sampling-and-the-anthropic-off-switch-plan.md) | `28419671..b2b91c64`; `9afb226b`, `9d046be2`, `32e0efc1` | `anthropic_5_5_live_leg_correction` 23, `model_resolver_s3b` 4, `eval_distill_18_3` 42, `request_plan_parity_31_4` 2; two sampling/off-switch plants red. Hosted image deferred. |
| 31.5 admission: [story](tickets/story-unknown-model-ids-are-refused-before-any-network-call.md), [plan](tickets/story-unknown-model-ids-are-refused-before-any-network-call-plan.md) | `b2b91c64..135ff99b`; `dfb9e3f5`, `2270274c`, `9e095ee5`, `08d34ac8` | `admitted_models_s1` 6, `model_profiles_s3c` 4, `known_models_s5` 7, parity 4, evaluation 43, wire 24, currency 21, profile diff 6; refusal and four diff plants red. |
| 31.6 steward: [story](tickets/story-the-model-profile-steward-procedure.md), [plan](tickets/story-the-model-profile-steward-procedure-plan.md) | `135ff99b..efba6463` inferred cut; `65164ff6`, `efba6463` | steward 9 passed/1 ignored, profile diff 7, currency 21, ignored regeneration helper passed, as recorded before fix round; three steward plants red. Later fix round explicitly says it was applied without compilation or testing by that builder. |

The ticket entries register the listed primary targets, including the added 31.4 parity target, in [tickets.toml:8–80](tickets/tickets.toml). The 31.6 ignored real-tree helper is a separate explicit plan command, not in ticket `verify`. These counts are historical reports, not results of this retrospective. The 31.5 plan records baseline-red environment-sensitive targets and additional host-prerequisite failures; they must not be conflated with proof that this epic fixed them. Hosted 31.4 image size and 31.5 image estimate were deferred at those checkpoints; 31.3's later corrected image evidence does not prove the later revision.

### Spec reconciliation

| Requirement | As-built evidence and disposition |
|---|---|
| R1 requested/returned and usage | [31.1 plan](tickets/story-requested-and-returned-model-are-recorded-separately-and-a-m-plan.md#implementation-notes): exact comparison, separate event, cost witnesses, no historical authentication. Live/replay boundary rechecked after review. Epic 27 F1/F5 mapped here. |
| R2 provider errors | [31.2 plan](tickets/story-provider-refusals-and-partial-answers-carry-the-right-type-plan.md#verification): typed refusal, malformed partial text, header retry, kernel mapping and witnesses. Epic 27 F2–F4 mapped here. |
| R3 defaults and currency | [31.3 plan](tickets/story-a-reviewed-profile-file-carries-the-provider-default-models-plan.md#implementation-notes): embedded data, default projection, admission, collector, offline currency; atomic cutover and parity evidence. |
| R4 resolver and byte parity | [31.4 plan](tickets/story-one-resolver-decides-sampling-and-the-anthropic-off-switch-plan.md#implementation-notes): pre-cutover wire goldens and common projection/judge provenance; fix round broadens literal-ID parity. Later dialect work intentionally changes the wire, so the original golden is not a blanket guarantee for HEAD. |
| R5 refusal/diff | [31.5 plan](tickets/story-unknown-model-ids-are-refused-before-any-network-call-plan.md#proof-planted-reds): shared validation, tripwire tests, expected-change/probe golden. Forward inheritance is deliberately allowed. |
| R6 steward | [31.6 plan](tickets/story-the-model-profile-steward-procedure-plan.md#intent): offline runbook, escalation and regeneration. Human approval is not established for subsequent actual escalation rows: F1 below. |
| D1 — narrowed scope | [31.4 plan](tickets/story-one-resolver-decides-sampling-and-the-anthropic-off-switch-plan.md#implementation-notes) records `claude-fable-6` as forward-inherited despite the story naming it unresolvable; mythos is not admitted and has no invented profile. Propose reconciling the story, rather than treating its incompatible examples as simultaneously satisfied. |
| D2 — explicit exception | 31.2 required a ruled kernel change, not zero growth: [epic Notes](epic-31-model-identity-and-profiles.md#notes) and [31.2 verification](tickets/story-provider-refusals-and-partial-answers-carry-the-right-type-plan.md#verification). |

## Findings

Severity counts: **1 high, 3 medium, 2 low**. Every item has an instance disposition and a prevention lesson; historical fixes are not counted as unresolved findings.

### Steward / adversarial boundary

**F1 — High, fix now: current escalation records do not establish the required human approval.** [Steward decision rows](../../../../xtask/model-profile-steward-decisions.toml) contain `operator-delegated (orchestrator ruling, operator instruction 2026-12-18)`, many explicitly saying the human must ratify. [The steward](../../../../xtask/src/model_profile_steward.rs#L798) uses an `is_person` string heuristic, and [the runbook](../../../../docs/runbooks/model-profile-steward.md#L103) requires a named human and reviewer confirmation; the delegated label is not such confirmation. The later [Anthropic review fix](../epic-33-provider-dialects/tickets/story-anthropic-is-served-on-the-2026-10-21-version-plan.md#review-fix-round) and [Responses plan](../epic-33-provider-dialects/tickets/story-openai-is-served-through-responses-with-no-server-side-storage-plan.md#operator-ratification-required) explicitly preserve ratification as open. A lexical check is not authentication. **Prevention:** make actual human review/ratification a release gate; never treat a machine-accepted label as evidence of a person.

**F2 — Medium, defer pending operator: original default has a dated retirement.** [31.3 Implementation Notes](tickets/story-a-reviewed-profile-file-carries-the-provider-default-models-plan.md#implementation-notes) preserve the OpenAI default and holdout for wire parity but cite vendor shutdown and require a separate migration decision. A currency gate is not a live availability guarantee. **Prevention:** steward retirement reviews must identify every shipped default and holdout and record the migration decision before retirement.

**F3 — Medium, defer: final-image and later-fix verification are not the landing evidence originally reported.** [31.4 review](tickets/story-one-resolver-decides-sampling-and-the-anthropic-off-switch-plan.md#review-triage-log) leaves hosted image size unmeasured; [31.6 fix round](tickets/story-the-model-profile-steward-procedure-plan.md#review-fix-round) explicitly delegates post-fix verification. Earlier green counts do not establish those later revisions. **Prevention:** associate nonzero focused results and image/CI artifacts with the exact final revision; don't inherit a prior green by proximity.

### Architecture, duplication and reconciliation

**F4 — Medium, defer with parity gate: compact/full resolver duplication is an ongoing drift seam.** [31.4 plan](tickets/story-one-resolver-decides-sampling-and-the-anthropic-off-switch-plan.md#implementation-notes) explains the handwritten request projection and sampling/off-switch rules; [31.5 plan](tickets/story-unknown-model-ids-are-refused-before-any-network-call-plan.md#review-triage-log) identifies another hand-maintained `known_models` grammar. Review fix `32e0efc1` expanded declared-ID parity and `08d34ac8` added predecessor probes, but sampled version domains are not mathematically exhaustive. Later dialect edits change shared profiles and projections ([33.3 plan](../epic-33-provider-dialects/tickets/story-anthropic-is-served-on-the-2026-10-21-version-plan.md#review-fix-round)); maintain this cross-epic seam. **Prevention:** generate compact projections from reviewed facts where image constraints permit, or require exhaustive declared-table plus boundary parity for every profile change.

**F5 — Low, fix now by spec reconciliation: conflicting forward-inheritance example.** D1 documents the `claude-fable-6` mismatch; [31.5](tickets/story-unknown-model-ids-are-refused-before-any-network-call-plan.md#implementation-notes) subsequently refuses genuinely unresolvable IDs. **Prevention:** derive examples from the declared grammar and check examples against executable acceptance criteria.

**F6 — Low, defer: large offline steward module concentrates policy and filesystem work.** `wc -l` at `c01a8c0` versus current tree: `xtask/src/model_profile_steward.rs` absent → 1,242 lines; `crates/maos-providers/src/model_profiles.rs` absent → 774; `crates/maos-bin/src/main.rs` 20,475 → 20,547. Size alone is not a defect; the [steward review fix](tickets/story-the-model-profile-steward-procedure-plan.md#review-fix-round) shows classification, approval, containment, locking and rollback in one file, making independent reasoning harder. **Prevention:** separate policy, evidence validation and transactional installation when that code next changes, retaining negative witnesses.

### Architecture delta and recurring defect classes

The epic changed `maos-domain`, `maos-providers`, `maos-bin`, `maos-bench`, `maos-kernel-core`, `maos-secrets`, and `xtask`; notable new modules include profile grammar/facts, compact request/admission projections, attribution and steward/diff. Imports and module declarations were inspected only around those seams, not as a complete dependency graph; no claim of cycle-freedom is made. `git diff --stat c01a8c0..HEAD -- crates/maos-kernel-core xtask/kernel-core-baseline.toml` is **not zero**: nine files, 450 additions/50 deletions including tests. The pinned physical source count changed 29,326 → 29,349 (+23); the operator-approved 31.2 exception records 22,948 Tokei lines below the 23,000 alarm. From 31.4 baseline `28419671..HEAD`, kernel stat is only the two-line 31.5 test-fixture substitution, separately ruled in the [31.5 plan](tickets/story-unknown-model-ids-are-refused-before-any-network-call-plan.md#review-triage-log); kernel source and pin did not change in that later range.

- Refusal before reservation and cap-liability masking: the [budget wrapper](../../../../crates/maos-bin/src/budget_control.rs#L609) now explicitly prechecks before reserving; 31.5's [review fix](tickets/story-unknown-model-ids-are-refused-before-any-network-call-plan.md#review-fix-round) changed refusal controls to reach the intended boundary. This is a scoped source check, not a complete proof of every route.
- Sampled versus exhaustive parity: F4; literal declared IDs were added in `32e0efc1`, while other domains are sampled. Credential/model echo: 31.1 boundary recheck and 31.5 `08d34ac8` add redaction and credential-shaped controls; no assertion that every possible string is safe.
- Live evaluation provenance versus unobserved replay: 31.1 review found and corrected a bare live evaluator; the later [32.4 fix](../epic-32-reasoning-intent-and-replay/tickets/story-the-judge-and-evaluation-reports-record-what-was-applied-plan.md#review-fix-round) distinguishes empty observation slots. Cross-epic revalidation remains scoped to these recorded seams.
- Unservable configs paying for upstream work and shipped pins newly refused: 31.5 added counting judge/survey tripwires; later [33.3 review fix](../epic-33-provider-dialects/tickets/story-anthropic-is-served-on-the-2026-10-21-version-plan.md#review-fix-round) records preflight and shipped-pin corrections. No independent exhaustive path audit here.
- Raw versus reserialized bytes and vendor captures belong to the continuation/dialect seams, not demonstrated by this epic's 31.4 serialized request goldens. [34.1 plan](../epic-34-continuations/tickets/story-the-first-tool-turn-keeps-its-continuation-state-plan.md#review-triage-log) defers reserialized artifact bytes; [33.1 evidence](../epic-33-provider-dialects/evidence/openai-responses-wire-2026-12-18.md) is documentation review, not human fixture review or live capture. Do not import those claims into R4.
- Zero-match filters: no such filter identified among this epic's registered named integration targets; not a whole-repo audit. The later [32.4 plan](../epic-32-reasoning-intent-and-replay/tickets/story-the-judge-and-evaluation-reports-record-what-was-applied-plan.md#review-triage-log) records a real zero-test `xtask --lib` filter. 31.4 parity registration was fixed in review. Chronology/ticket-reference source comments were corrected in `32e0efc1` and `efba6463`. Baseline failures and host-dependent tests are explicitly listed in the [31.5 plan](tickets/story-unknown-model-ids-are-refused-before-any-network-call-plan.md#implementation-notes); no fresh classification is claimed.

## Behavior verification

No runtime behavior or tests were executed in this retrospective; therefore there is no independent end-to-end observation or fresh test count. The tables above distinguish prior run claims from direct static inspection. No live provider calls or spend. The `bmad-review` skill was invoked and its three code-lens instructions loaded; with no delegated reviewers available, adversarial, edge and verification-gap analysis was applied inline only to the model-admission/budget boundary, resolver/parity, attribution/evaluation seam, steward/decision seam and cited cross-epic fix rounds, not exhaustively to the 113-file epic diff. All other paths, dependency cycles, final image and post-fix behavior remain unverified; no clean-wide-review claim is made.

## Previous-retro follow-through

[Previous epic 30 action items](../epic-30-spirit-prompt-adoption/epic-30-spirit-prompt-adoption-retrospective.md#action-items):

1. Test owners — run new tests in a fresh worktree: no evidence found that this is a standing practice across this epic; the 31.5 plan records a baseline comparison, not a general fresh-worktree gate.
2. Corpus owners — enroll `orchestrator-v3.json`, `mira-v2.json`, `nash-v4.json` in the hygiene ledger: no evidence found in the inspected xtask sources. This is not proof of non-completion elsewhere.
3. Operator/evaluation owners — decide whether to authorize post-adoption live smoke: no decision evidence found in this epic; no live call was made in the recorded 31.1–31.3 work.
4. Release/verification owners — obtain hosted evidence on eligible landing and preserve exact-landing/release decisions: 31.1 and 31.3 plans report hosted evidence for their own revisions, not Epic 30's exact landing; no evidence found that this closes the prior specific action.

The [Epic 27 retrospective](../epic-27-reasoning-model-adapter/epic-27-reasoning-model-adapter-retrospective.md#findings) is the specific source of this epic's F1–F5 carry-over: 31.1 addresses F1/F5 and 31.2 F2–F4, per the reconciliation above; this is distinct from the immediately previous epic 30.

## Action items

All are **proposed**, not applied:

1. **Operator and steward reviewer:** review and personally ratify or reject every delegated steward escalation row and the associated evidence; record real identity and decision, and prevent rollout from treating delegated strings as human approval (F1).
2. **Release/verification owner:** run the named focused exits after the last fix and obtain exact-revision image/hosted evidence, with nonzero counts and a disposition for baseline-red tests (F3).
3. **Profile/currency owner and operator:** decide the OpenAI default/holdout migration and document retirement handling (F2).
4. **Provider/profile owners:** preserve declared-ID, boundary/predecessor and projection parity gates across dialect changes; investigate generation instead of hand-maintained duplication (F4).
5. **Product owner:** reconcile the forward-inheritance example and accepted mythos boundary in the 31.4 story (F5).
6. **Steward maintainer:** consider splitting policy/evidence/installation responsibilities on the next substantive change while retaining transactional and negative tests (F6).

## Decision records

Proposed only; no human approval and no ADR written. Before adoption, check repository decision locations for an existing equivalent record (the scoped `adr-*.md` search found no profile/identity/steward match):

- **Exact returned identity and post-accounting refusal** — [31.1 Implementation Notes](tickets/story-requested-and-returned-model-are-recorded-separately-and-a-m-plan.md#implementation-notes), `e485c884`: exact match, unknown rather than invented identity, retain reservation when pricing cannot be bound, separate attribution event without changing historical receipts. Trade-off: truthful attribution and zero kernel growth over alias flexibility.
- **Compact runtime profile projections plus offline full resolver and parity** — [31.3 Plan Change Log](tickets/story-a-reviewed-profile-file-carries-the-provider-default-models-plan.md#plan-change-log), [31.4 Design Notes](tickets/story-one-resolver-decides-sampling-and-the-anthropic-off-switch-plan.md#design-notes), `417dc546`, `9d046be2`: preserve image cap and wire behavior by duplicating compact projections, guarded by parity. This is a continuing operational trade-off, not a claim of exhaustive equivalence.
- **Offline steward and human escalation** — [31.6 intent](tickets/story-the-model-profile-steward-procedure-plan.md#intent), `65164ff6`, `efba6463`: manual evidence and named-human escalation with transactional regeneration, no runtime discovery or scheduled job. Actual later delegated rows remain unratified (F1).

## Acceptance verdict

**rejected** — declared criteria, machine decision without human override. All tickets are finished and the 31.2 kernel growth has an explicit exception. The identity, refusal, projection and steward machinery have substantial recorded proof. However, R6's human-governed escalation is not demonstrated for the current checked-in decision rows; the records explicitly require ratification and the runbook requires a named human. Treating those rows as approved would silently accept an unmet governance condition. Final-revision behavior/image evidence is also narrowed as F3; F2 and F4–F6 remain open. A human can ratify or reject the actual decisions and decide acceptance with the remaining tracked items; this retrospective does not do so on their behalf.

## Open questions

- Which person ratifies or rejects each delegated escalation and the corresponding profile evidence? Does the operator accept the 31.4 inherited example and later dialect change?
- Is there a hosted final-revision image and focused post-fix proof not linked in the inspected plans? Is Epic 30's exact-landing release evidence available elsewhere?
- The 33.1 fixture was not reviewed by a human, and 34.1 audit gaps and 34.2 system-prompt refusal remain separate cross-epic ratification items; they are not closed by this retrospective.

## Assumptions

- Headless selection resolves `epic-31-model-identity-and-profiles` to this folder; `pending_tickets` is empty. The status command, not an interactive confirmation, decides finishedness.
- The machine verdict is **rejected** without human decision because actual steward decision rows lack demonstrated named-human approval; it is not forced by unfinished tickets.
- The six action items and three decision records above are proposed for their stated owners, not authorized work or approved decisions. The 31.6 final range is inferred and cut at `efba6463`; later shared-code changes are reviewed separately where cited.
- Prior recorded tests and CI are attributed to their stated revisions, not assumed to have run here or to apply unchanged to HEAD. Missing orchestrator logs limit process analysis; no team discussion was held.
