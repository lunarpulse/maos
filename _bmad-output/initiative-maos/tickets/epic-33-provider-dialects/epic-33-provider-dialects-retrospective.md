---
epic: epic-33-provider-dialects
date: 2026-12-18
verdict: rejected
criteria: declared
headless: true
---

# Provider dialects retrospective

## Rerun

2026-12-18, triggered by operator ratification `e68f2f59` and the 32.2 fix `d94a8852`. Previous verdict **rejected**; new verdict **rejected**. These commits are the complete `e321d25f..d94a8852` log; the original epic implementation ranges below remain cut at their historical endpoints, not extended to include later unrelated work.

- **F1, high — changed:** the operator accepted a specific exception, not a retroactive human review. [33.1 criterion 1 and Boundaries](tickets/story-openai-is-served-through-responses-with-no-server-side-storage.md) do not themselves provide an exception. [Plan item (e)](tickets/story-openai-is-served-through-responses-with-no-server-side-storage-plan.md#operator-ratification-required) records Myoungki Jung's acceptance of independent recomputation in place of human review and of the ordering exception. Its introductory “no approval” sentence is stale. The human-decision rule recognizes this exception for that checkpoint; the literal human review remains unperformed.
- **F2, medium — closed:** `e68f2f59` changes 42 approver rows to name the operator and ratification date in [the decision file](../../../../xtask/model-profile-steward-decisions.toml); the 33.1 plan item (e) also confirms the six OpenAI decisions. Historical plan demands for ratification are superseded. Preserve the named-approval gate.
- **F3, medium — still open:** [`parse_openai_response`](../../../../crates/maos-providers/src/openai.rs#L763) still requires string content before reading stop reason and usage. [Later Kimi evidence](../epic-34-continuations/evidence/kimi-assistant-message-continuation-2026-12-18.md) describes nullable content generally and `length`, but does not establish that combination in an actual capped reply. Risk is conditional, not a demonstrated zero charge; defer pending evidence and a scoped handling decision.
- **F4, medium — still open:** [34.2 plan](../epic-34-continuations/tickets/story-the-remaining-vendors-keep-their-continuation-artifacts-plan.md#review-fix-round) still defers system-prompt refusal and effective-request audit gaps. No acceptance found; these are outside this tool-free epic.
- **F5, low — still open:** the [33.3 timing/baseline record](tickets/story-anthropic-is-served-on-the-2026-10-21-version-plan.md#implementation-notes) and [33.1 plan](tickets/story-openai-is-served-through-responses-with-no-server-side-storage-plan.md) remain unresolved, not proven provider regressions.

**F6, high — new blocking evidence gap:** [33.3's description](tickets/story-anthropic-is-served-on-the-2026-10-21-version.md) requires a person to review the independently derived golden diff before cutover. The [plan's golden record](tickets/story-anthropic-is-served-on-the-2026-10-21-version-plan.md#implementation-notes) describes independent script derivation and diffing, but does not identify a person or their approval. The [vendor note](evidence/anthropic-version-2026-10-21-2026-12-18.md) explicitly is not authorization. No such review or specific exception was found in the inspected records; this is an evidence gap, not proof no review occurred. The 33.1 exception and sampling ratifications do not encompass this distinct gate. **Disposition:** locate the pre-cutover person-review evidence or request a specific operator decision; prevent recurrence with named approval recorded against the diff before cutover.

**Evidence scope:** both vendor notes cite retrieved sources but are not live calls or personal fixture approvals; the Anthropic note explicitly lacks an exhaustive header-qualified compatibility matrix and the Responses note has five documented gaps. The [Anthropic story](tickets/story-anthropic-is-served-on-the-2026-10-21-version.md#notes) records delegated bounded rulings D1–D6, not vendor guarantees; the operator's steward-row ratification does not independently ratify every such ruling. No runtime test or vendor call was run in this rerun. Original test observations below are from the first run.

## Epic summary

[The epic](epic-33-provider-dialects.md) declares R1 Responses, R2 Kimi Chat, R3 the independently reviewed Anthropic version flip, zero kernel growth, hermetic story exits and this retrospective. `tickets.py status` reports all three stories `status: done`, `state: done`; none remains built or unfinished (`pending_tickets: []`). Done status is not proof of the separate human checkpoint.

| Story and entry | Build evidence and scope | Tests, verify and residual evidence |
|---|---|---|
| [33.2 Kimi](tickets/story-kimi-reasoning-is-requested-on-chat.md), [entry 2](tickets/tickets.toml), [plan](tickets/story-kimi-reasoning-is-requested-on-chat-plan.md) | Baseline `c9ee0f63`; range `c9ee0f63..c545952b`, 11 non-merge commits. Before-byte capture `7d8a761b`, projection `a62c755c`, driver `7ac84341`, review fix `904f553a`. The range also contains other stories' ticket/evidence work and must not all be attributed to Kimi. | Fake-transport before/after bodies, Kimi reasoning response and parity tests. Plan Auto Run Result records nonzero counts 7, 1, 1, 1, 1, 10 and kernel gate; entry registers these filters. Implementation Notes records five planted categories; Review fix round adds budget and credential plants. Null-content settlement uncertainty deferred. |
| [33.3 Anthropic](tickets/story-anthropic-is-served-on-the-2026-10-21-version.md), [entry 3](tickets/tickets.toml), [plan](tickets/story-anthropic-is-served-on-the-2026-10-21-version-plan.md), [vendor evidence](evidence/anthropic-version-2026-10-21-2026-12-18.md) | Baseline `c545952b`; range `c545952b..405d5384`, 10 non-merge commits. Inventory `eab5e475`, before bytes `7a95e60f`, independently derived after bytes `e9a05722`, cutover `f5349580`, review fixes `a53e067d`. | 378 before and 324 after cases, served-table and response/receipt tests, provenance and budget tests. Plan Verification records counts 8, 3, 10, 1 and 6; its Review fix round registers additional budget, preflight and overlay filters in the entry and story. Implementation Notes and Review fix round record plants, including a stray table row, provenance and budget masking. Timing failure deferred; 36 delegated sampling rows need ratification. |
| [33.1 Responses](tickets/story-openai-is-served-through-responses-with-no-server-side-storage.md), [entry 1](tickets/tickets.toml), [plan](tickets/story-openai-is-served-through-responses-with-no-server-side-storage-plan.md), [vendor evidence](evidence/openai-responses-wire-2026-12-18.md) | Baseline `405d5384`; range `405d5384..df1f652b`, 9 non-merge commits. Inventory `0b3e61a0`, before bytes `9af7f4d0`, profile `7dd92bf1`, wire `612ac48d`, review fixes `df1f652b`. Cut at last implementation/review commit; later shared done-status commit `d676611f` and continuation changes are not attributed to this range. | Before/after fixtures, incomplete-usage, exact model/receipt, generic 400, parity, budget and judge tests. Plan Auto Run Result records 15 nonzero exit counts and kernel gate; Review fix round registers three additional filters in the entry and story. Implementation Notes lists 22 planted mutations, Review fix round four more. Human fixture authorization and six delegated steward rows await operator ratification; telemetry timing failure deferred. |

The range pre-pass used `git_evidence.py` once for each stated range with the respective story reference; all baselines are on the mainline and each range has zero merges. Range endpoints follow build order rather than ticket order; the final cut is inferred from the last epic review fix, not a recorded terminal baseline. Epic 34 subsequently changed shared providers, so comparisons to current `HEAD` are labeled separately. The entry `find` output exposes empty description/verify after pull; [tickets.toml](tickets/tickets.toml) retains the original registration and the stories hold the expanded criteria. No run folders or companion files are declared. Orchestrator session logs are unavailable; process observations below are limited to plans, evidence notes and named commits, not reconstructed discussions.

The following sections preserve first-run evidence; the Rerun section above supersedes stale first-run statements about pending ratification and records the new F6.
## Findings

### Spec reconciliation and adversarial lens

- **F1 — High, changed:** human review was bypassed but the operator accepted the specific exception; see Rerun for evidence, limits and prevention.
- **F2 — Medium, closed:** 36 Anthropic and six OpenAI steward rows were ratified; see Rerun for evidence and prevention.
- **F3 — Medium, conditional: a Kimi capped reply with explicit null content loses usable usage.** [Kimi plan deferred item and Review Triage](tickets/story-kimi-reasoning-is-requested-on-chat-plan.md#review-triage-log) and [`parse_openai_response`](../../../../crates/maos-providers/src/openai.rs) show the parser requires a string before reading finish reason or usage. Empty string works; whether Kimi emits null at `length` is unestablished. This predates the change and is not evidence of a real vendor response or necessarily a zero charge. **Disposition:** defer pending vendor evidence and a scoped Kimi-only handling decision; preserve receipt validation and never substitute reasoning content. Prevention: inventory null/empty metering cases against vendor evidence before dialect changes.
- **F4 — Medium, boundary/open decision: later continuation work narrows service and audit.** [34.2 review fix round](../epic-34-continuations/tickets/story-the-remaining-vendors-keep-their-continuation-artifacts-plan.md#review-fix-round) records a system prompt refused on OpenAI, Gemini and Kimi tool turns as an operator ratification item, and notes the kernel journal lacks the effective request's tool definitions/results. [34.1 review fix round](../epic-34-continuations/tickets/story-the-first-tool-turn-keeps-its-continuation-state-plan.md#review-fix-round) retains an analogous audit limitation. These are not failures of epic 33's explicitly tool-free scope; they limit cross-epic claims. **Disposition:** defer to continuation owner/operator, with explicit acceptance or remediation and no claim of full request audit. Prevention: make boundary contract and D-row scope changes explicit before closure.
- **F5 — Low: baseline and timing evidence is not uniformly clean.** [33.3 Implementation Notes](tickets/story-anthropic-is-served-on-the-2026-10-21-version-plan.md#implementation-notes) records ten baseline-equal failures and one newly observed timing failure that passed twice alone. [33.1 plan deferred](tickets/story-openai-is-served-through-responses-with-no-server-side-storage-plan.md) records a different telemetry timing failure, passing isolated and twice at target level, with baseline causality unverified. **Disposition:** defer to test-infrastructure owner; isolate/reproduce under controlled conditions without labeling either as a proven provider regression. Prevention: keep a named baseline and require nonzero test counts.

### Requirement-to-implementation reconciliation

| Criteria | Landed evidence and limits |
|---|---|
| Epic R1 and 33.1 criteria 2–7: selected Responses family, stateless flag, bounded cap/effort, partial/empty incomplete with usage, generic rejection and recorded model/receipt | `612ac48d`, `df1f652b`, [33.1 plan Evidence Inventory and Review fix round](tickets/story-openai-is-served-through-responses-with-no-server-side-storage-plan.md#evidence-inventory); [Responses note Not found](evidence/openai-responses-wire-2026-12-18.md#not-found). Mini and Kimi remain Chat; exact returned-model equality and missing-usage refusal are project policies, not vendor guarantees. `store:false` does not mean zero vendor retention. |
| 33.1 criterion 1 and 8: pre-cutover fixtures, human review, nonzero exits and plants | Capture `9af7f4d0`, [plan Implementation Notes](tickets/story-openai-is-served-through-responses-with-no-server-side-storage-plan.md#implementation-notes) and Auto Run Result; **criterion 1 human review unmet**, see F1. The plan records nonzero exits and plants; this retrospective independently ran only three filters below, not the full chain or the plants. |
| Epic R2 and 33.2 criteria 1–9: Kimi Chat wire, exact deltas, intent, parity, accounting and consumers | `7d8a761b`, `a62c755c`, `7ac84341`, `904f553a`; [Kimi plan](tickets/story-kimi-reasoning-is-requested-on-chat-plan.md#implementation-notes). Unsupported efforts degrade or refuse, not rounded; fixed sampling omitted. Null content remains F3; consumer inventory and non-Kimi byte preservation are recorded in the plan, not independently replayed here. |
| Epic R3 and 33.3 criteria 1–6: distinct version flip, reviewed before/after goldens, early refusal, truthful applied state and response regression | `7a95e60f`, `e9a05722`, `f5349580`, `a53e067d`; [Anthropic note](evidence/anthropic-version-2026-10-21-2026-12-18.md) and [plan](tickets/story-anthropic-is-served-on-the-2026-10-21-version-plan.md#review-fix-round). Only named tool-free shapes are served; no universal cross-version response compatibility is established. Delegated decisions remain F2. |
| Epic Done when: exact hermetic exits at landing; retrospective | Per-story plans report revisions, counts, plants and failures as above; independently this run exercised only targeted fake-transport tests. This file records the retrospective; F1 leaves the separate story gate unmet. |

### Architecture, duplication and size

The aggregate `git diff --stat c9ee0f63..df1f652b -- crates xtask` touches providers, bin budget/replay and integration tests, bench judge, eval and xtask profile/steward files: 52 files, +6,938/−637. Provider source alone: nine files, +797/−146. This is the epic span, not isolated per-story churn. New architecture facts are profile layer `served` and `dialect`, with compact provider projections and bin parity tests; no dependency graph tool was run, so cycle/layer conclusions are narrowed to these files. `git diff --stat c9ee0f63..6c006534 -- crates/maos-kernel-core xtask/kernel-core-baseline.toml` returned empty: kernel delta is zero even including later work.

The duplication map is deliberate but drift-prone: the full profile and [`request_plan`](../../../../crates/maos-providers/src/request_plan.rs) separately encode Anthropic served IDs/ceilings, Responses IDs/caps/efforts, and Kimi facts; [`request_plan_parity_31_4`](../../../../crates/maos-bin/tests/request_plan_parity_31_4.rs) compares projections. The Anthropic first sampled check missed a planted extra row; [33.3 review fix](tickets/story-anthropic-is-served-on-the-2026-10-21-version-plan.md#review-fix-round) replaced it with exact table comparison. Kimi uses profile grammar and effort projection while Responses and Anthropic use bounded tables; those differences reflect their cited contracts, not independently established duplication defects. Across 31–34, resolver and steward own facts; dialect drivers use projections, and 34's `tool_turn.rs` adds continuation-specific ownership and raw-byte rules. This view is limited to these shared seams, not a whole-program clone search.

Measured `wc -l` at first baseline → epic-end → current `6c006534`: `openai.rs` 601 → 929 → 1,102; `request_plan.rs` 198 → 362 → 416; `anthropic.rs` 1,142 → 1,122 → 1,252; `model_profiles.rs` 636 → 768 → 774; parity integration test 336 → 967 at epic-end. Later `tool_turn.rs` did not exist at baseline and is 1,224 lines now; its growth belongs to 34, not 33. Size is a maintenance signal, not by itself a god-file defect.

### Edge cases, verification hygiene and recurring classes

The available `bmad-review` code-lens instructions were loaded and applied inline, narrowed to driver/projection, budget-to-intent and live-judge seams plus the named test evidence; independent lens delegation and an exhaustive line-by-line epic-diff review were not available in this run. F1–F5 consolidate actionable sourced outcomes; no clean finding is implied for unchecked paths. The plan review-fix rounds, not missing orchestrator logs, support these observations:

| Class | Finding in this epic / disposition |
|---|---|
| Refusal after budget; credential/model echo | Found and patched in Kimi `904f553a`: common credential-aware preflight and intent before reservation; [Kimi review fix](tickets/story-kimi-reasoning-is-requested-on-chat-plan.md#review-fix-round). Responses cap boundary and conservative settlement patched in `df1f652b`. |
| Cap liability masks driver refusal | Found and patched in [33.3 review fix](tickets/story-anthropic-is-served-on-the-2026-10-21-version-plan.md#review-fix-round): raise policy ceiling and assert specific driver refusal plus zero calls and reservations. |
| Sampled versus exhaustive parity | Found and patched in 33.3 review: initial stray-row plant passed, then exact full-table parity red; see same plan. |
| Live provenance unobserved; unservable configs pay for surveys | Found and patched in `a53e067d` and `df1f652b`: observed live line, preflight before surveys, including Sol judge's cap below the Responses minimum. |
| Shipped pins refused | Found and patched in `a53e067d`; replay-only catalog exception remains documented in the [33.3 plan](tickets/story-anthropic-is-served-on-the-2026-10-21-version-plan.md#review-fix-round). |
| Raw vs reserialized bytes; synthetic vendor fixtures | No epic-33 continuation claim: epic excludes continuation. [34.1 review fix](../epic-34-continuations/tickets/story-the-first-tool-turn-keeps-its-continuation-state-plan.md#review-fix-round) records raw artifact-byte correction; [34.2 plan](../epic-34-continuations/tickets/story-the-remaining-vendors-keep-their-continuation-artifacts-plan.md#implementation-notes) calls its fixtures synthetic, not captured vendor traffic. Epic 33 before-byte fixtures are local driver captures, not vendor captures; no live call was made. |
| Verify registration, zero matches, plants | 33.1 and 33.3 fix rounds say newly added filters were registered in both entry and story; 33.2 Auto Run Result reports nonzero counts. Exact registration is in [entries](tickets/tickets.toml), and historical counts and plants in each plan. Counts were not independently checked for every filter; Cargo can succeed with zero matches. |
| Chronology/ticket-reference comments | [33.3 triage](tickets/story-anthropic-is-served-on-the-2026-10-21-version-plan.md#review-triage-log) reports cleanup; no comprehensive current-tree chronology audit was performed. |
| Delegated approvers; flaky/baseline reds | Present, see F2 and F5. No claim that a steward string constitutes ratification. |

## Behavior verification

At current code including epic 34, with `env -u CI -u GITHUB_ACTIONS CARGO_TARGET_DIR=/mnt/build/cargo-maos CARGO_BUILD_JOBS=4 cargo test --locked --offline`:

- `-p maos-providers --test kimi_round_trip_test kimi_reasoning_wire`: **7 passed**.
- `-p maos-providers --test openai_round_trip_test responses_incomplete`: **3 passed**.
- `-p maos-providers --test anthropic_5_5_live_leg_correction anthropic_version_2026_10_21`: **8 passed**.

These exercise fake transport, not an end-to-end running application or a vendor. No live call, spend, full suite, planted mutation, or complete verify-chain rerun was performed here. The reports above are historical builder observations, not this run's results. Behavior-check scope is therefore narrowed; vendor documentation and synthetic examples do not establish actual remote behavior.

## Previous-retro follow-through

The [previous epic 32 retrospective](../epic-32-reasoning-intent-and-replay/epic-32-reasoning-intent-and-replay-retrospective.md#action-items) now exists; its seven proposed actions were checked:
1. **Evaluation maintainer + product owner — repeat denominator:** `d94a8852` changes [`distill_eval.rs`](../../../../crates/maos-bench/src/distill_eval.rs) to aggregate first passes in the sidecar; [`eval_distill_18_3.rs`](../../../../crates/maos-bin/tests/eval_distill_18_3.rs) asserts record and offline replay equality at repeat counts 2 and 3. No test was rerun here.
2. **Ticket-store maintainer — strict legacy replay verify:** registered in the [32.3 entry](../epic-32-reasoning-intent-and-replay/tickets/tickets.toml) by `d94a8852`; general nonzero enforcement is not established.
3. **Product owner + evaluation maintainer — live and v2 replay provenance reconciliation:** later behavior is described in [32.2's review](../epic-32-reasoning-intent-and-replay/tickets/story-the-judge-and-evaluation-reports-record-what-was-applied-plan.md#review-fix-round); no explicit operator/spec reconciliation found.
4. **Human operator — steward rows and 33.1 fixture review:** rows ratified; the review was not performed, but its substitution and ordering were accepted as an exception (F1–F2).
5. **Provider and cassette maintainers — malformed published-count invariant and effort degradation:** no evidence found of a decision and test closing both; [32.1 plan](../epic-32-reasoning-intent-and-replay/tickets/story-reasoning-intent-and-applied-reach-every-caller-plan.md#review-triage-log) records degradation and the [32.3 plan](../epic-32-reasoning-intent-and-replay/tickets/story-journey-cassettes-record-the-applied-plan-plan.md) records the invariant risk.
6. **Test infrastructure owner — baseline reds, flakes and hosted image cap:** no evidence found of full remediation or exact-revision image measurement; [31.4 plan](../epic-31-model-identity-and-profiles/tickets/story-one-resolver-decides-sampling-and-the-anthropic-off-switch-plan.md#review-triage-log) records the image deferral.
7. **Engineering lead — cassette separation and registered seam witnesses:** one legacy replay witness is registered (item 2); no evidence found of the module assessment or a general requirement.

The previous 32 retrospective's own follow-through recorded the 31 action section empty at inspection, plus hosted-image and steward carry-overs. The completed [31 retrospective](../epic-31-model-identity-and-profiles/epic-31-model-identity-and-profiles-retrospective.md#action-items) now records six proposals: steward ratification landed (F2); exact-revision image/final-fix evidence, retirement decision, general parity policy, forward-inheritance spec reconciliation and steward separation have no demonstrated complete disposition in the evidence inspected. Its earlier epic 30 follow-through records fresh-worktree practice, corpus ledger enrollment, live-smoke authorization and exact-landing hosted evidence as not established; no new evidence of closure was located in this scoped rerun.

## Action items

All are proposals, not applied or assigned to a named individual:

1. **Operator and provider owner — evidence/decision, F6:** locate and record the person who reviewed the Anthropic before/after golden diff before cutover, or request a specific operator decision about the missing evidence and ordering.
2. **Engineering lead — prevention, F1–F2:** require recorded named-human approval of fixtures and steward escalations at the gate; do not treat independent recomputation or a delegated label as a human review.
3. **Provider owner — evidence then remediation, F3:** establish whether Kimi `length` can contain null content with usage; if supported, implement/test only that case preserving usage, receipt checks and secrecy; otherwise document a bounded refusal policy.
4. **Continuation and audit owners — spec reconciliation, F4:** present 34.2's three-wire system-prompt refusal and both effective-request journal gaps to the operator for explicit acceptance or remediation; do not represent digest-only replay as a full audit transcript.
5. **Test-infrastructure owner — process, F5:** investigate the two timing observations with isolated baseline comparisons and track the four baseline-red targets separately; enforce nonzero verify counts and guard-specific negative tests in subsequent stories.

## Decision records

Proposed only; user approval was not given and no ADR file was written. Check for an existing ADR before creating either:

- **Bounded profile-selected dialects, fail closed rather than extrapolate** — proposed from [33.3 Design Notes](tickets/story-anthropic-is-served-on-the-2026-10-21-version-plan.md#design-notes), [33.1 Design Notes](tickets/story-openai-is-served-through-responses-with-no-server-side-storage-plan.md#design-notes), commits `214e9135`, `7dd92bf1`. Trade-off: explicit version/ID coverage and table parity versus future family convenience when vendor compatibility is not established.
- **Stateless Responses with strict receipt and usage policy** — proposed from [33.1 intent contract](tickets/story-openai-is-served-through-responses-with-no-server-side-storage-plan.md) and `612ac48d`, `df1f652b`. Trade-off: refuse legitimate alias echoes or incomplete replies without usage rather than weaken receipt/accounting; `store:false` only disables API retrieval storage. Existing-record duplication was not exhaustively checked, so these are candidates, not approved new records.

## Acceptance verdict

**rejected** — declared criteria. All tickets are done, so the unfinished-ticket fail-safe does not apply. The operator accepted the specific 33.1 exception (F1), but this did not perform the review; 42 steward rows were ratified (F2). Separately, the 33.3 person-review requirement is not evidenced or excepted (F6). The 33.1 decision does not authorize substituting for 33.3. Thus the required review is not demonstrated and the machine verdict remains rejected. F3–F5 remain open. No general human acceptance of the epic is recorded.

## Open questions

- Where is the 33.3 pre-cutover person-review record, or what specific disposition does the operator give that gap?
- Does the reviewed Kimi contract permit null content on a capped reply, and if so how should actual usage be preserved?
- Will the operator accept 34.2's system-prompt narrowing and the effective-request audit gaps, or require additional work?
- The complete filter chain, vendor interoperability, historical process discussions, independent exhaustive diff review, and actual running-system behavior remain unobserved in this retrospective.

## Assumptions

- The explicit headless slug resolves to this epic; `status` is authoritative for ticket completion, not human approval. No pending ticket was inferred.
- `df1f652b` is the last epic-specific implementation/review commit; `d676611f` records shared done status. Later continuation work is separately attributed.
- Machine verdict is rejected because the distinct 33.3 person-review checkpoint is not evidenced or excepted, not because unfinished tickets exist. The 33.1 exception is accepted only to its explicit scope.
- Each of the five action items and both ADR candidates is proposed without human approval; role owners are suggested, not confirmed assignments. No decision location or ticket was modified.
