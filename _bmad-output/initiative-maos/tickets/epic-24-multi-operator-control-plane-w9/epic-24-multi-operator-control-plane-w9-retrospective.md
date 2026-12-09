---
epic: epic-24-multi-operator-control-plane-w9
date: 2026-12-08
verdict: rejected
criteria: declared
headless: true
---

# Epic 24 retrospective — 2026-12-08

## Epic summary and evidence inventory

**Machine verdict at retrospective: rejected; not accepted.** The [epic](epic-24-multi-operator-control-plane-w9.md#done-when) declares original story criteria, independent review with limits, one `operator_plane_24` exit, and a retrospective refinement session preflighting the next epic. Its E23 closure constraint remains distinct from a local build. The [E25 outgoing preflight](../epic-25-proof-you-can-run-w10/epic-25-proof-you-can-run-w10.md#preflight-epic-24-outgoing) reports local verification, not acceptance.

**Integrated verification:** Integrated candidate = merge of lane 1 (24.2/24.3/24.6) and lane 2 (24.4/24.5/25.1) at `7a8a7830` on `bmad/e24-integration`; `cargo check --workspace --all-targets` clean; `operator_plane_24` 95 passed; full `cargo test -p maos-bin --no-fail-fast` red only on pre-existing `spawned_scope_17_3c` (7 failed) and `wasm_skill_authoring_20_8` (1 failed: `signed::installed_signed_manifest_journals_verified_publisher_and_rejects_tamper`); `-p maos-a2a-core` red only on pre-existing `manifest_refusal_wire_23_7::denial_releases_the_shared_gate_before_the_slow_rejected_journal_append`; control, skill, cohort, a2a-tcp, iac, cli suites green; gates check-ticket-tree/env-contract/test-cost/dependency-closure/kernel-baseline/kloc-check/service-boundary pass; kernel 22,918 tokei (alarm 23,000, ceiling 24,000; 82 headroom); hosted CI not run (deferred to release); `done` needs a human with the qualifier text in the epic file.

The ticket-store status query for this epic reports 24.1 operator principal **built/review** at `49addb73`; 24.2 inbox **in-progress**; 24.3 approval **ready-for-dev/backlog**; 24.4 containment, 24.5 per-Spirit subjects and 24.6 budgets **in-progress**. Thus `pending_tickets` is **24.2, 24.3, 24.4, 24.5, 24.6**, even though the plans report local implementation and verification. No status was changed here. The stale status is not evidence that implementation is absent, nor do local implementations automatically change ticket status. [Entries and original verification](tickets/tickets.toml) cover R1–R6.

The six [24.1](tickets/story-operator-principal-and-door-authz-plan.md), [24.2](tickets/story-needs-you-inbox-plan.md), [24.3](tickets/story-interactive-approval-hold-plan.md), [24.4](tickets/story-policy-driven-containment-plan.md), [24.5](tickets/story-per-spirit-pdp-subjects-plan.md), and [24.6](tickets/story-budgets-as-policy-plan.md) plans record a shared planning baseline `0f2c72a625ec743b12c127aa5f90b59099487408`; 24.1's built commit is `49addb73`. These are provenance anchors, **not six recovered per-story diff ranges**: parallel lane work and integration-candidate edits are not all represented by independent committed ranges. No complete deduplicated epic diff, per-plan `git_evidence` measurement, new full-diff review, dependency graph, duplication map or god-class analysis is claimed. Review observations below are limited to recorded review and correction notes, not a new review of the integrated tree. The epic lists no companions; no run folder is present in its directory. Session logs were not independently reconstructed; process observations are limited to the public plan records and supplied operator rulings, not inferred motives. The prior [Epic 23 retrospective](../epic-23-standards-interop-w8/epic-23-standards-interop-w8-retrospective.md) and this epic's [preflight](epic-24-multi-operator-control-plane-w9.md#preflight-2026-12-07-from-the-epic-23-retrospective) are available.

## Findings

### Process, review and plants

1. **Two lanes increase throughput but make integration an independent evidence boundary.** The [build policy](epic-24-multi-operator-control-plane-w9.md#build-policy-adopted-2026-12-08) calls for separate worktrees and target directories, focused checks, one coordinated full suite per story against known reds, and one `done` sheet per epic. The [24.5 plan](tickets/story-per-spirit-pdp-subjects-plan.md#implementation-notes) lists shared files needing additive integration with 24.3; the integrated result is recorded above. **Prevention:** pin shared contracts, reconcile shared files and witnesses on the combined tree, and keep a single coordinated verification owner.
2. **Different-family review was productive, not a pass stamp.** 24.1 had two REJECT reviews, fixes and a non-blocking delta recommendation. 24.2–24.6 each received one different-family REJECT review; 24.3 and 24.5 also had a second correction round, reaching the cap, while 24.4 has no delta review of its correction ([24.1 plan](tickets/story-operator-principal-and-door-authz-plan.md#implementation-notes-built); [E25 preflight](../epic-25-proof-you-can-run-w10/epic-25-proof-you-can-run-w10.md#preflight-epic-24-outgoing)). Decision 5 caps corrections at two, not the number of recorded defects. Blocking classes are unauthorized effect or read; durable row with wrong or absent actor; credential/assertion reaching response, log or row; unknown state failing open; and duplicated or lost effect without typed evidence ([policy](epic-24-multi-operator-control-plane-w9.md#build-policy-adopted-2026-12-08)). **Instance: defer** survivors to the register; a rejected review followed by fixes is not an approval or exact-landing review. **Prevention:** record reviewer, rounds, fixed findings, unreviewed corrections and owners rather than extending review indefinitely.
3. **Defects crossed trust, state and timing boundaries.** Reviews found per-target disclosure and unavailable-policy leakage, generation and fence races, redaction and identifier exposure in [24.3](tickets/story-interactive-approval-hold-plan.md#implementation-notes); source attribution, stale identity, authority escalation, deadline and durable-outcome gaps in [24.4](tickets/story-policy-driven-containment-plan.md#implementation-notes); replay, wrong intake, diagnostic errors and ambiguous sends in [24.5](tickets/story-per-spirit-pdp-subjects-plan.md#implementation-notes); and wrong subject, spend ceilings, dispatch expiry, concurrency and durable override ordering in [24.6](tickets/story-budgets-as-policy-plan.md#implementation-notes). The second 24.3 and 24.5 rounds found defects in or around earlier corrections: policy checks and refund/secret handling, and replay fallback, reply correlation and failure classification. **Instance: fixes reported locally, survivors deferred**; no claim that the integrated revision was independently re-reviewed. **Prevention:** test corrections against empty and populated state, concurrency, changed identity, replay, unknown effects and actual stored/returned data.
4. **Mutation counts are not proof unless the intended branch is reached.** The policy requires one plant per AC plus named authorization, durability and secret extras, batched per story. [24.1](tickets/story-operator-principal-and-door-authz-plan.md#implementation-notes-built) records initially green plants whose witnesses were tightened and rerun red; [24.3](tickets/story-interactive-approval-hold-plan.md#implementation-notes) records a redundant guard that kept the first mutation green until the whole condition was planted. [24.4](tickets/story-policy-driven-containment-plan.md#implementation-notes), [24.5](tickets/story-per-spirit-pdp-subjects-plan.md#implementation-notes) and [24.6](tickets/story-budgets-as-policy-plan.md#implementation-notes) report red and hash-restored batches. **Instance: accept the recorded bounded results, not an exhaustive mutation claim. Prevention:** baseline green, mutate one site, demonstrate intended assertion, restore by hash, rerun; distinguish green, unrelated red, timeout and structural controls.

### Architecture, specification and evidence limits

5. **Authority and live producers have narrower boundaries than their names suggest.** [24.4](tickets/story-policy-driven-containment-plan.md#implementation-notes) proves revoke with a fixture ownership table only: production refuses `ownership_unproven`; pause, unload and posture have production-path proof. Its structural anomaly has no live producer. [24.5](tickets/story-per-spirit-pdp-subjects-plan.md#implementation-notes) implements a **human-only door command** for the governed digest read, not a Spirit-originated ABI operation; production provisions no operator attribute allowlist. [24.6](tickets/story-budgets-as-policy-plan.md#implementation-notes) uses durable attempt reservations rather than summing uncorrelatable kernel frames; its bound assumes the provider honors input and output ceilings, and does not cover a lying provider. **Instance: defer** the named gaps and preserve the explicit fail-closed/limited claims; **prevention:** map each claimed control to its actual production producer, authority and independently observed effect. Proposed spec reconciliation belongs to the product owner, not this retro.
6. **Kernel headroom is real but small.** The [23 retrospective](../epic-23-standards-interop-w8/epic-23-standards-interop-w8-retrospective.md#architecture-and-size) recorded 22,868 tokei; [24.3's correction record](tickets/story-interactive-approval-hold-plan.md#implementation-notes) reports 22,918 after +50, including review-driven growth. The E25 preflight carries 22,918, alarm 23,000, ceiling 24,000: **82 to alarm and 1,082 to ceiling**. D-24-3-01 kept the alarm, with non-kernel placement and a stop/ruling if it would be crossed. The two 24.3 residual races require registry/scheduler or kernel-wide serialization decisions, not a claim that they fit the remaining budget. **Instance: defer** a kernel-lane decision and exact-landing measurement; **prevention:** allocate, measure and seek a ruling before crossing the alarm. No independent measurement was made here.
7. **Offline is an evidence contract, not merely a local digest check.** [25.1's round-1 record](../epic-25-proof-you-can-run-w10/tickets/story-maos-verify-plan.md#implementation-notes) reports that kernel-pinned T3 argv lacks `--pull=never`: image inspection mitigates but leaves an inspect-to-create pull window. Its offline test observes proxy connections, not direct DNS/TCP, may omit enforcement and does not stage the probe. Kernel pin changes also require a new I9 scan record and manifest re-pin. **Instance: defer** to the kernel and verification owners; **prevention:** test actual outbound attempts and the installed confined path, not only a proxy or a staged substitute. This is an E25 carry-forward, not an E24 defect.

## Per-story residual register

Each row is a distinct open limit or recorded design boundary; owners are proposed roles and actions are routing, not authorization. Shared hosted, release and exact-landing limits are separately tracked under acceptance.

| Story and source | Residual / scope | Owner | Next action |
|---|---|---|---|
| [24.1](tickets/story-operator-principal-and-door-authz-plan.md) | Installer registry pins name and device/inode, not file content | Identity owner | Assess content pinning against installer-store trust boundary; retain the stated limitation until resolved. |
| 24.1 | Non-attributing journal downgrades and fails closed at resume | Audit owner | Inventory journal implementations and add attributed support or retain explicit refusal. |
| 24.1 | Debug-only trust-directory seam | Identity owner | Keep confined to debug builds; verify release configuration at landing. |
| 24.1 | Missing operator policy causes `operator_unavailable` | Deployment owner | Provision and document the required policy; do not call this an enabled default. |
| 24.1 | Exit uses `maosctl` mtime, not build provenance | Verification owner | Bind exit to the built artifact/revision at landing. |
| 24.1 | Unknown key id is `JwksUnavailable` | Identity owner | Decide whether the distinction needs stronger typing and a witness. |
| 24.1 | No full no-default-features/air-gap builds or backed Postgres journeys | Verification owner | Run applicable feature and backed journeys before their claims or release. |
| 24.1 | Pending RELEASE-HOLDS row and landing size/evidence | Release owner | Resolve the hold and measure at the operator-chosen landing. |
| [24.2](tickets/story-needs-you-inbox-plan.md#implementation-notes) | No distinct policy action for aggregate read; authentication and per-verb/target filters apply | Authorization owner | Decide whether a separate read permission is required; retain the current boundary. |
| 24.2 | Exit applies only approval and budget decisions, not skill, halt and re-pin decisions | Verification owner | Add integrated decision-path witnesses or keep the producer-specific evidence explicit. |
| 24.2 | Re-pin store attached directly, not through cohort startup | Cohort owner | Exercise actual cohort daemon composition before claiming that integration. |
| [24.3](tickets/story-interactive-approval-hold-plan.md#implementation-notes) | R-a: same-PID publication swap between bind and spend; generation re-derived, registry guard released before SQLite | Kernel/scheduler owner | Design final identity comparison under registry lock and obtain kernel-budget ruling. |
| 24.3 | R-b: deny/fence can arrive between final check and publication; `still_entitles` does not revoke previously issued tokens | Kernel security owner | Decide serialization/revocation semantics and kernel-wide lock or equivalent under an explicit ruling. |
| 24.3 | Guest WASM crossing not driven; host mint and mapping are the present witness | Skill-authoring owner | Repair the known-red guest harness and prove the actual crossing. |
| 24.3 | Uncertain decision reconciled by list, no authorized lookup by ID | Approval owner | Evaluate an authorized lookup and typed unknown-outcome workflow. |
| 24.3 | Repeated-key branch lacks dedicated plant; poisoned-fence branch lacks witness | Verification owner | Add targeted witnesses when a safe test seam exists; preserve AC1 overlap qualification. |
| 24.3 | Pending quota non-debit is kernel-gate evidence, not exit evidence; spent grants are not restored after failed mint | Approval owner | Preserve ruled single-use semantics and add an exit witness if that stronger claim is needed. |
| [24.4](tickets/story-policy-driven-containment-plan.md#implementation-notes) | Production revoke lacks mint-site ownership and refuses `ownership_unproven`; fixture only | Containment/Host owner | Obtain a ruling and design trusted Host mint-site ownership evidence; do not advertise production revoke. |
| 24.4 | Revoke has no Spirit lock; incarnation check lacks that serialization | Containment owner | Design an appropriate ownership/serialization boundary with the revoke follow-up. |
| 24.4 | Structural anomaly matcher has no production producer | Observer owner | Wire and witness a trusted live source or keep it labelled unavailable. |
| 24.4 | Scalar attribution starts at pump receipt, not emission | Observer/kernel owner | Evaluate an incarnation-bound emission-to-receipt contract under kernel constraints. |
| 24.4 | Reconciler lacks shutdown owner and stop/join | Runtime owner | Own cancellation and join on shutdown. |
| 24.4 | Per-boot claim set unbounded; timed-out door lock can leave binding | Containment owner | Bound/prune claims and release abandoned bindings without admitting replays. |
| 24.4 | Fixture directly drives hook and reconciler; no daemon-exit witness | Verification owner | Exercise daemon scheduling and shutdown end to end; retain separate pump witness. |
| 24.4 | Log failure leaves outcome/loss in memory and stderr only | Audit owner | Decide and implement durable failure handling or explicitly accept the evidence loss. |
| 24.4 | Reinstalling the same runtime object does not advance door publication identity | Runtime owner | Decide whether same-object replacement must invalidate bindings; witness chosen semantics. |
| [24.5](tickets/story-per-spirit-pdp-subjects-plan.md#implementation-notes) | Human-only door producer; no Spirit-originated read | Product/Spirit owner | Keep scope explicit; propose a separately governed Spirit producer only if required. |
| 24.5 | No production operator-attribute allowlist; identity keys only | Identity owner | Provision a trusted allowlist if attribute policy is needed and test production composition. |
| 24.5 | Strict cross-Host clock comparison | Operations owner | Specify and monitor clock synchronization; test skew limits. |
| 24.5 | Existing PID-0/control-PID Cedar rules do not match collective subjects | Policy owner | Migrate applicable policies using ENT-1 section 8 before enabling governed reads. |
| 24.5 | Guarded audit failure can occur after local mint | Audit owner | Preserve typed outcome and documented ordering; decide whether stronger atomicity is required. |
| 24.5 | Duplicate attribute names decode last-wins | Identity owner | Decide and implement rejection or document the trusted decoding contract. |
| 24.5 | Verified assertion audience not separately attested | Identity owner | Assess binding audience into the delegation and witness cross-audience refusal. |
| 24.5 | Production `refresh_once` permit/default-deny path not exercised by fixture | PDP owner | Add an integrated refresh and local mint-owner policy witness. |
| 24.5 | Receiver restart clears spent IDs, permitting replay within delegation lifetime | Cohort owner | Persist unexpired spent IDs or bind delegation to receiving incarnation. |
| 24.5 | Bare test state without replay clock skips time check | Cohort owner | Require a test clock or explicitly limit such state to non-production fixtures. |
| 24.5 | Pruned 4,096-entry pending-grant fallback lacks dedicated full-window witness | Verification owner | Exercise the pruning threshold and every delegation time boundary. |
| [24.6](tickets/story-budgets-as-policy-plan.md#implementation-notes) | No real billed-provider proof | Budget owner | Obtain approved provider evidence separately; never call the local fixture a billing proof. |
| 24.6 | Kernel cost frames not cross-checked with reservation ledger | Accounting owner | Design correlation/reconciliation or retain ledger-only scope. |
| 24.6 | Mid-attempt rollover charges admission window | Budget owner | Confirm policy semantics and document/witness boundary. |
| 24.6 | Hot-swap generation absent from stable Spirit budget subject | Budget owner | Decide whether stable identity or per-generation accounting is required. |
| 24.6 | Explicit cassette replay before wrapping consumes real ledger | Runtime owner | Separate replay accounting from live durable spend and witness mode selection. |
| 24.6 | Non-door workflow can return `budget_unavailable` for unbudgeted traffic because installation and wrapping differ | Runtime owner | Align guard and resolver/tick composition across workflows. |
| 24.6 | Provider can report above enforced ceilings; finite overshoot bound assumes honest provider | Budget owner | Enforce or contractually establish provider limits; otherwise do not claim the bound. |
| [25.1](../epic-25-proof-you-can-run-w10/tickets/story-maos-verify-plan.md#implementation-notes) | Kernel T3 create lacks `--pull=never`; inspect-to-create pull window | Kernel security owner | Obtain kernel-lane ruling, close the window, then re-scan I9 and re-pin assets. |
| 25.1 | Offline witness sees proxy only, may skip enforcement and omits probe | Verification owner | Observe direct DNS/TCP as well; run the pinned probe with provisioned T3 and no skip allowance. |
| 25.1 | Installed `verify-assets` release packaging absent; test stages layout | Release owner | Package and verify the installed artifact before release claims. |
| [25.2](../epic-25-proof-you-can-run-w10/tickets/story-control-map-plan.md) | Primary standards text not verified locally | Standards owner/operator | Unblocked by operator ruling with the label `mapped; primary text not verified locally`; verify against authorized pinned editions when available. |

## Behavior verification

No runtime flow, test, build, mutation, gate or measurement was run by this retrospective. The integrated result above is supplied evidence, not this retro's observation. Hosted, macOS, paid interoperability, exact-landing and release evidence were not exercised. Aggregate and adversarial/edge/verification-gap examination is restricted to the cited recorded findings; no fresh comprehensive diff review or behavior check was performed.

## Previous-retro follow-through

The seven actions in the [Epic 23 retrospective](../epic-23-standards-interop-w8/epic-23-standards-interop-w8-retrospective.md#action-items) are tracked separately; absence of evidence is not proof of nonperformance.

| Prior action and owner | Follow-through evidence |
|---|---|
| Integration owner: exact-landing merges, integrated consumers, size, review and separate listener spike | No exact-landing evidence found; E24/E25 preflights keep those obligations deferred. |
| Epic 22 owner and release operator: formal E22/release gates and applicable holds | Still external obligations; the [E24 preflight](epic-24-multi-operator-control-plane-w9.md#preflight-2026-12-07-from-the-epic-23-retrospective) does not claim closure. |
| Epic 24 planning owner: consume carry-forward and budget kernel headroom | Landed as preflight and measured local 24.3 record; alarm not waived. |
| Story/review owners: negative matrices, independent reviewers and proven-red production witnesses | Landed in part in the six plans and review/plant ledgers; exact-landing review remains deferred. |
| Verification owner: schema consumers, moved scans and valid plants | Plans record hash-restored plants and affected roster fixes; the supplied combined-tree result is recorded above. |
| Build orchestrator: single cargo coordinator, isolated lanes and file ownership | [Build policy](epic-24-multi-operator-control-plane-w9.md#build-policy-adopted-2026-12-08) prescribes two isolated lanes; complete execution history not independently reconstructed. |
| Owners of 23.7/23.9 residuals: validity-clock, lane recovery and daemon witnesses | E24 preflight carries inherited boundaries; no evidence found that all underlying residuals or release holds were closed. |
| Epic 22 owner: formal Epic 22 closure and retrospective preflight, carried from E23's previous-retro section | No evidence found that these were completed; not a gate on the separately ruled local `built` work. |

## Action items and operator rulings

The 2026-12-09 operator rulings are recorded below. Role assignments and implementation steps remain proposed routing. D-P-06, D-P-08, D-P-09 and D-P-10 remain open and unruled; their descriptions are proposals, not approvals. None of these rulings grants release or overrides an unresolved safety boundary.

| ID / owner | Ruling and next action |
|---|---|
| D-P-01 — review coordinator | **Ruled YES/accepted.** Apply decision 5 to local E24+: one different-family review, at most two correction rounds, named survivors. Preserve the five blocking classes and distinguish a fix from reviewer approval. |
| D-P-02 — security and story owners | **Ruled YES/accepted.** Carry deep-defence survivors in the residual register to owned closure or explicit operator acceptance; do not erase them merely because the correction cap was reached. |
| D-P-03 — product owner and human approver | **Ruled YES/accepted.** Collect `done` decisions in an epic batch after the applicable local correction process; reconcile store state through the normal authorized workflow. |
| D-P-04 — release operator | **Ruled YES/accepted.** Apply the standing local-evidence extension for E24–E26 without upgrading it to hosted, paid or landing evidence; use the exact qualifier below for `done`. |
| D-P-05 — lane orchestrator | **Ruled YES/accepted.** E25 and E26.1/26.3 may proceed in parallel with E24; pin dependencies and preserve story-specific boundaries. The operator separately unblocked 25.2 with the label `mapped; primary text not verified locally`. |
| D-P-06 — release and E22/E23 owners | **Open/unruled.** Proposed: carry E23/E22 formal closure and release obligations separately, not as satisfied or waived. |
| D-P-07 — review coordinator | **Ruled YES; applied with D-P-01.** Determine review depth by actual change tier; for 25.1 inspect its actual diff for Light versus Full rather than assuming either ([E25 preflight](../epic-25-proof-you-can-run-w10/epic-25-proof-you-can-run-w10.md#readiness-and-dispatch)). |
| D-P-08 — kernel owner/operator | **Open/unruled.** Proposed: use the 24.3 kernel contingency, stopping for a ruling if the measured plan would cross 23,000; keep the 24,000 ceiling and assess R-a/R-b and 25.1's pull window without presuming a waiver. |
| D-P-09 — E26 owner | **Open/unruled.** Proposed: preserve `journey_fleet` ordering and avoid claiming the missing exit is green. |
| D-P-10 — planning owner | **Open/unruled.** Proposed: plan E27/E28 as a batch, retaining their actual dependency, review and closure gates. |

**Additional operator rulings (2026-12-09):** The `raw_value` feature is to be reverted; no new features. 25.2 is unblocked with `mapped; primary text not verified locally` labeling. The kernel `--pull=never` story was opened as Epic 25 ticket 25.3.

Additional proposed actions: **Product owner** reconcile 24.4's fixture-only revoke and 24.5's human-only producer against the original criteria without overstating them. **Release owner** arrange landing-revision exit, review, feature/hosted evidence, size and applicable holds separately from local build. **Verification owner** close the register's missing witnesses. These are proposals, not edits or approvals.

## Decision records

The trade-offs in D-24-3-01 (unchanged kernel alarm and externalized admission), the 24.4 fail-closed revoke boundary, and 24.6 reservation ledger/provider ceilings are documented in their respective plans. Existing ADR coverage was not exhaustively checked; no additional ADR is asserted to pass the no-existing-record test. Consider a separate ADR after checking existing records and selecting the eventual kernel serialization or production ownership design; no new ADR was approved or written in this headless run.

## Acceptance verdict

**Accepted by operator delegation 2026-12-09 with residuals carried (see register).** The original machine completeness verdict was rejected at the retrospective; it is retained as historical evidence, not a fresh review or proof that every original production claim is met. The six stories are `done` under the delegated decision, and the residual register remains open.

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred. Operator delegated the done decision on 2026-12-09 after a subagent risk check (24.1/24.2 done-ok; 24.3-24.6 done-with-recorded-residuals; no must-fix).

## Carry into Epic 25 and 26

- Keep 24.4 revoke, 24.5 human-only producer and 24.6 provider-ceiling limitations visible in control maps and buyer claims.
- Keep 25.1's direct-egress witness, T3 provisioning, packaging and I9 re-pin obligations; kernel `--pull=never` is Epic 25 story 25.3. 25.2 is unblocked with `mapped; primary text not verified locally` labeling.
- Preserve the integrated result and E24 shared contracts; no new xtask gate. Create E26's `journey_fleet` in 26.1 before relying on it.
- Preserve 22,918/23,000/24,000 kernel budget and seek a ruling on any alarm crossing or kernel-lock contingency.

## Open questions

- What additional exact-landing verification will the human require beyond the recorded integrated result?
- What exact landing revision will meet the separate release gates, and how will the carried residuals be resolved?
- Which kernel serialization and Host token-ownership designs can be accommodated without an unruled alarm crossing?
- When will authorized standards editions be available to verify 25.2's primary text?

## Assumptions

Headless selection is the explicitly named Epic 24 folder. The original status query supplied the five then-unfinished refs; their later `built` status and the supplied integrated result are recorded above. The original machine verdict is rejected under the mandatory completeness rule; the separate operator-delegated acceptance is recorded above. D-P-06, D-P-08, D-P-09 and D-P-10 remain open and unruled. No session-log reconstruction, exact-landing evidence or release authorization is assumed.
