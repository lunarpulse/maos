# Epic 23 retrospective — 2026-12-07

## Epic summary and evidence inventory

**Machine verdict: rejected** — declared closure criteria are not yet met; this is not a rejection of the operator's local-evidence story rulings. The [epic](epic-23-standards-interop-w8.md#done-when) remains in progress. The ticket status query reports all 11 stories done, none merely built and no unfinished tickets: 23.0 outbound policy, 23.0b address binding, 23.2 OIDC, 23.1 MCP OAuth, 23.4 SIEM, 23.8 KMS, 23.3 OTLP, 23.5 A2A, 23.6 air-gap, 23.7 rotation, and 23.9 Butler execution. The [ticket entries](tickets/tickets.toml) describe their verification obligations. The dated 23.9 done note supersedes the older statement that it is still open in the [epic notes](epic-23-standards-interop-w8.md#notes).

The 2026-12-06 local-evidence ruling, extended to 23.9 on 2026-12-07, is **not new hosted or paid evidence**; the integration candidate is unmerged, and the v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review are deferred. The candidate's exit session, integrated measurements, gates and regressions are recorded in the [integration note](epic-23-standards-interop-w8.md#notes), not newly observed in this retrospective.

**Range and provenance limits.** The epic spans parallel branches, not a single serial baseline. The 23.1 plan records `e7eeb0f6`, 23.4 `be4a6ac6`, 23.9 `83cc5122`, and 23.3/23.5/23.6/23.7 `f41f79bb`; the four older 23.0/0b/2/8 plans do not record baselines. The branch history identifies candidate commits `830910eb` (23.1), `89e47a75` (23.3), `4c42dedf` (23.4), `497d012d` and `64877618` (23.5), `f9b352ff` (23.6), `cc7491b5` (23.7), and `f33366bc`/`bc5d444e` (23.9). Integration fixes are `eebbda33` and `c6551678`. These are attribution pointers, not a complete, deduplicated epic-wide diff; historical merged work also precedes the local candidates. No complete per-plan range recovery, aggregate dependency/duplication scan, or fresh full-diff review was performed. Conclusions below are limited to the cited records and commits; absence of further findings is not evidence that those views are clean. The available story and plan records, ticket inventory, epic closure notes and selected history were used; per-plant logs are not public evidence. No previous Epic 22 retrospective was found in the active ticket tree, so previous-action follow-through cannot be assessed.

## Findings

### Integration and verification gap

1. **The final tree exposed interactions that story-local closure did not cover.** `eebbda33` records the shared `TimedHttp` move and reapplied edits, telemetry writer resolution, timeout arm, three stale source-scan rosters/anchors after 23.5/23.7/23.9 moved code, home isolation, air-gap clock initialization, and the production posture-line correction. The same [integration note](epic-23-standards-interop-w8.md#notes) says the candidate exit passes. **Instance: fixed on candidate; revalidate at landing. Prevention:** integrate pinned predecessor contracts early and rerun affected consumers and source scans on the combined revision. A2A is host-file configured, not an environment variable, and is correctly absent from the 23.6 variable-based posture line under the 2026-12-07 operator decision.
2. **A story-done record did not mean every affected witness was green.** The 23.7 added rotation apply tables invalidated `approval_log_is_distinct_table`; `c6551678` updates the exact table list from ten to twelve after local story completion. `eebbda33` also records the combined-tree repair. **Instance: fixed on candidate; revalidate at landing. Prevention:** enumerate schema-wide consumers and run their narrow witnesses before recording done, then again on the integrated revision.
3. **Plant results need a valid baseline and the intended witness.** The [23.7 ledger](tickets/story-peer-identity-rotation-plan.md#proven-red-ledger--recorded-outcomes-and-remaining-gaps) distinguishes one-at-a-time hashed restores, timeout-red, green TLS validity-clock plants and earlier apparent reds caused by broken baseline tests. The [23.1 plan](tickets/story-mcp-oauth-client-plan.md#implementation-notes) also records a reflection plant that initially missed its journey witness and a non-production override plant. The [23.9 implementation notes](tickets/story-butler-mcp-execution-redesign-and-production-ac6g-proof-plan.md#implementation-notes) distinguish approximately 110 one-site reds from structural controls. **Instance: accept the recorded boundaries, not a blanket proof; defer remaining validity-clock witness gap. Prevention:** establish a green baseline, assert the mutated branch and named production path, classify timeout/structural controls separately, and restore by hash.

### Conformance and security boundary

4. **Independent review repeatedly found protocol-class defects after implementation.** [23.9's independent review](tickets/story-butler-mcp-execution-redesign-and-production-ac6g-proof-plan.md#independent-review-o6-non-claude) records five REJECT rounds followed by APPROVE, with fixes and planted witnesses for JSON-RPC envelope/duplicate members and SSE, content blocks and static-bearer reflection, among other concurrency and audit issues. [23.1's contract](tickets/story-mcp-oauth-client-plan.md#implementation-notes) separately distinguishes credential content from JSON-RPC framing and reports reflection fixes. **Instance: fixed in the reviewed local candidates, subject to exact-landing review. Prevention:** derive malformed-envelope, complete content-variant, escaped/reflected credential and transport matrices from pinned standards before coding; independently review the actual integrated revision.

### Architecture and size

5. **The kernel forecast missed the delivered cost.** The [23.9 measurements and ruling](tickets/story-butler-mcp-execution-redesign-and-production-ac6g-proof-plan.md#measurements-s5) show kernel +656 versus forecast +226–427 and domain +435 versus +120–220; D-23-9-47 A explicitly accepts those deltas. Kernel 22,868 leaves about 132 lines to the 23,000 alarm and 1,132 to the 24,000 ceiling. **Instance: accepted as-is by the operator; no implied waiver for future growth. Prevention:** Epic 24 must measure and allocate kernel headroom per slice, include review-driven seams in forecasts, and stop for a ruling at the alarm.
6. **Binary budget and listener proof are distinct.** The [23.5 size record](tickets/story-a2a-v1-agent-card-and-jsonrpc-binding-plan.md#verification) documents the 125% in-tree limit of 48,836,277 bytes and a separately passed listener-size spike; the [integration note](epic-23-standards-interop-w8.md#notes) records 42,719,672 bytes on the candidate. **Instance: accept the ruling and candidate measurement, not as landing measurement; remeasure the stripped integrated binary at landing. Prevention:** carry the actual limit, method and separate spike obligation, not the superseded 41,943,040-byte figure.

### Execution and scope

7. **Parallel verification can perturb time-sensitive evidence.** The [23.5 verification record](tickets/story-a2a-v1-agent-card-and-jsonrpc-binding-plan.md#verification) reports a connection-cap failure during two concurrent batches and two solo passes; this establishes interference as a concern, not a proven root cause for every concurrent compilation. **Instance: candidate evidence retained with qualification. Prevention:** one coordinated cargo/build owner and isolate timing-sensitive checks and mutation runs. The reported accidental relative-path edits in another checkout lack a public source in the reviewed record; they are a safety concern, not an independently established finding. Use explicit worktree paths and bounded file ownership regardless.
8. **Residuals are substantive, not silently waived.** [23.9's accepted residuals](tickets/story-butler-mcp-execution-redesign-and-production-ac6g-proof-plan.md#accepted-residuals-and-open-evidence) include a non-evicting gate map, a `Settling` lane closed until restart, lenient reads and pre-existing remote error text on stderr, and missing daemon-level witnesses for some paths. [23.7's ledger](tickets/story-peer-identity-rotation-plan.md#proven-red-ledger--recorded-outcomes-and-remaining-gaps) records the validity-clock gap; [23.5](tickets/story-a2a-v1-agent-card-and-jsonrpc-binding-plan.md#verification) records partial evidence, unexercised Helm/Docker and deferred hosted/landing legs. [23.1](tickets/story-mcp-oauth-client-plan.md#implementation-notes) records the full positive HTTPS resource-POST journey as an unproved release hold. **Instance: accept only to the extent of the explicit local rulings; defer release and landing obligations. Prevention:** carry each boundary by owner and exact revision; never promote a local acceptance into hosted or release evidence.

## Behavior verification

No runtime flow, build, test, gate or measurement was run for this retrospective. The integrated `interop_session_23` pass and binary size are **reported prior local evidence**, not an independent observation here ([integration note](epic-23-standards-interop-w8.md#notes)). Hosted, macOS, netns and exact-landing behavior were not exercised. Diff-scope adversarial, edge-case and verification-gap review was narrowed to the recorded independent reviews and integration regressions; no new full-epic `bmad-review` or exhaustive architecture/duplication analysis was performed.

## Previous-retro follow-through

No previous Epic 22 retrospective file was found in the active ticket tree; no prior action item can be marked landed from its absence. Epic 22 formal closure and its retrospective preflight remain external prerequisites, not satisfied by this retrospective ([epic constraints](epic-23-standards-interop-w8.md#constraints)).

## Action items

All items are proposed routing, not authorization to modify code, dispatch CI, merge or release.

| Owner | Target | Action |
|---|---|---|
| Integration owner | Operator-chosen exact landing revision, before closure | Resolve semantic merges; rerun `interop_session_23`, affected cross-story consumers including the 23.7 table witness and moved-code scan anchors, posture and air-gap slices; remeasure the stripped binary against 48,836,277 bytes; obtain independent review of that exact revision. Preserve the 23.5 listener-size spike as a separate obligation. |
| Epic 22 owner and release operator | Before Epic 23 closure and any release | Resolve formal Epic 22 and release gates and each applicable story-specific hold; arrange deferred hosted/macOS and 23.6 netns evidence where required; separately approve any landing, v1.1.0 tag and release. Track the 23.1 positive HTTPS resource-POST release hold rather than substituting its loopback proof. |
| Epic 24 planning owner | Before its first story | Consume the carry-forward below; budget the 132-line alarm headroom explicitly and obtain a fresh ruling if a proposed change would cross the alarm. No new xtask exit gate; retain one hermetic exit per epic. |
| Story and review owners | Before implementation and exact-revision review of each standards boundary | Specify pinned-protocol negative matrices for envelope, content variants, framing and credential reflection; use independent reviewers and named production-path, proven-red witnesses. |
| Verification owner | Before each story-done record and integrated landing | Enumerate schema consumers and moved-code scan anchors; run affected narrow witnesses on the final candidate. Establish a green baseline before each single-site plant, restore by hash, and record timeout-red, green or structural controls honestly. |
| Build orchestrator | Before concurrent story work | Assign one cargo/build coordinator; serialize mutations and timing-sensitive verification, use explicit integration-worktree paths and disjoint edit ownership. The wrong-checkout incident is reported, not independently verified by public evidence here. |
| Owners of 23.7 and 23.9 residuals | Epic 24 preflight and release-hold triage | Carry the validity-clock witness gap, lane restart/eviction and daemon-witness boundaries by named owner; decide explicitly whether release needs additional evidence or a specific operator acceptance. Do not represent existing local rulings as that new decision. |

## Decision records

The durable trade-offs include D-23-9-47 A (accept measured growth) and 23.7 ALT-1 (best-effort single-leaf rotation with manual recovery), already recorded in the [23.9 plan](tickets/story-butler-mcp-execution-redesign-and-production-ac6g-proof-plan.md#operator-decision-d-23-9-47--a-ruled-2026-12-07) and [epic notes](epic-23-standards-interop-w8.md#notes). A separate ADR may be considered if no existing decision record covers the 23.9 growth trade-off; existing ADR coverage was not exhaustively checked. No new decision record was approved or written in this headless run.

## Acceptance verdict

**rejected** — **not yet accepted**, using the epic's declared criteria, not a profiled substitute. All tickets report done under their applicable rulings, and the integrated local candidate reports a passing hermetic exit. However, [Done when](epic-23-standards-interop-w8.md#done-when) also requires formal Epic 22/release gates and story-specific holds resolved, and the exit at the operator-chosen landing; those are not established. This retrospective supplies the Epic 24 preflight input; consumption by Epic 24 is still required before its first story. Exact closure requires the landing-revision exit and independent review and applicable landing obligations; formal Epic 22 completion/retrospective preflight and release gates; resolution of applicable story holds and deferred hosted/macOS/netns evidence or an explicit operator ruling changing those obligations; and the separately authorized tag/release decisions. The operator has deferred tag and release, not approved them. A future human decision can override this machine verdict; no such epic-level acceptance was supplied here.

## Carry into Epic 24

- Treat Epic 23 as not yet accepted; do not mistake story-local done or this retrospective for formal Epic 22/release closure.
- Consume this retrospective before the first story and carry the exact landing, review, hosted and release holds.
- Kernel is 22,868 tokei: ~132 to alarm, 1,132 to ceiling; forecast, measure and seek a ruling at the alarm.
- Pin predecessor contracts and revisions; revalidate integrated consumers, table rosters and source-scan anchors after moves.
- Design standards conformance and credential-reflection negative matrices before implementation; review actual landing code independently.
- Make plants one-at-a-time, baseline-green, branch-reached and hash-restored; report structural, green and timeout results separately.
- Coordinate compilation and timing-sensitive tests; use explicit worktree paths and owned file boundaries.
- Preserve the 125% size cap and independently required listener spike; remeasure on landing.
- Carry accepted 23.7/23.9 residuals and their evidence limits; retain one hermetic exit per epic and add no xtask exit gates.

## Open questions

- Which operator-chosen landing revision and approvals will close the deferred exact-revision, hosted and release obligations? The local candidate is not that authorization.
- Whether existing decision records already cover D-23-9-47's growth trade-off was not exhaustively checked.
- Private session details and complete per-branch diff analysis were not independently reconstructed; execution-process conclusions are restricted to the public plan evidence above.

## Assumptions

Headless selection is the explicitly supplied Epic 23 folder. Ticket completeness is taken from its status query: no unfinished tickets. The rejected machine verdict follows the unmet declared closure criteria, not an assumed human override. All seven action items, their role owners and targets, and the possible ADR consideration are proposals made without interactive confirmation; no additional operator approval is implied. The 2026-12-07 operator decisions on the 23.6 posture line and D-23-9-47 A are binding inputs, not new decisions by this retrospective.
