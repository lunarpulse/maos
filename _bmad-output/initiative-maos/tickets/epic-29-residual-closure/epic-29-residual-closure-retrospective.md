---
epic: epic-29-residual-closure
date: 2026-12-10
verdict: accepted
criteria: declared
headless: true
---

# Residual closure retrospective

## Epic summary and evidence inventory

The [epic](epic-29-residual-closure.md#requirements) selects six local corrections, not new release or live-evaluation authorization. Its declared [completion criteria](epic-29-residual-closure.md#done-when) include independent review, integrated no-network controls and posture witnesses, the shared exit, and durable disposition of unclosed residuals.

The earlier `tickets.py status` snapshot reported six stories and three apparent duplicate plan-file rows unfinished. The six plans are now done under operator delegation; status is distinct from local evidence and the duplicate-discovery issue is not represented as a new successful status-tool run.

Evidence: the [epic](epic-29-residual-closure.md), [ticket registry](tickets/tickets.toml), the six linked story plans below, the [standing proof contract](../../../../docs/testing/proof-contract.md#standing-local-verification-set-epic-29-story-294), the [deferred register](../../../implementation-artifacts/deferred-work.md#deferred-from-epic-25-closure-2026-12-10), and the [previous retrospective](../epic-28-spirit-prompts-and-evaluation/epic-28-spirit-prompts-and-evaluation-retrospective.md). The plan baselines are `b428daae` for 29.1–29.5 and `52b0c095` for 29.6; implementation notes also describe concurrent uncommitted lanes. These shared baselines do **not** establish disjoint implementation ranges or a final integrated revision. No complete epic diff, commit-volume pre-pass, run-folder output, or independent session-log inventory was established for this retrospective; absence of findings in those sources is not a clean result. Individual historical correction ranges are listed in the [29.5 matrix](tickets/story-round-two-re-review-plan.md#ac1--review-matrix).

**Integrated verification:** The candidate `bmad/e29-integration` combines three lanes (29.1/29.3, 29.2/29.4, 29.6) on the Epic 28 base and the 29.5 fix round of 22 findings across two worktrees. `cargo check --workspace --all-targets` was clean; five feature shapes (`--no-default-features --features air-gap`, `--no-default-features`, `--features network`, `--no-default-features --features network,wasm-host`, default) compiled; seven xtask gates passed. Kernel tokei was unchanged at 22,919 (alarm 23,000, headroom 81). `cargo test -p maos-bin --test residual_closure_29` passed 41 after the 29.6 standing-row witness. `cargo test --workspace --exclude maos-bin` was green without failures; the four Epic-23-origin reds fixed were `manifest_refusal_wire_23_7` denial, `fr4_classifier_16_2`, the xtask rotation roster and `container_packaging_22_3`. `cargo test -p maos-bin --no-fail-fast` was red on environment-bound `spawned_scope_17_3c` (7) and `wasm_skill_authoring_20_8` (1), plus deterministic integration failure `bounded_postures_2b::cross_host_nonce_path_cannot_inherit_the_loopback_zero_sentinel`: 29.5 B2/B3 moved loopback `prepare_outbound` into `route_staged`, breaking the source-window oracle; repointing it passed 8/8. Hosted CI was not run and there was no paid/live execution. No integrated revision SHA was supplied.

## Findings

### Architecture and specification reconciliation

1. **Collector and packet boundaries are narrower than live acceptance.** The [29.1 implementation](tickets/story-ollama-receipt-cardinality-plan.md#implementation-notes) selects bounded `TimedHttp` only for the Ollama collector, requires exactly one receipt field and retains loopback endpoint validation. Its collection witness substitutes the production-built Ollama driver in an Orchestrator admission because the Hello fixture requires a fixed audit location. The [29.2 implementation](tickets/story-frozen-packet-hygiene-plan.md#implementation-notes) re-freezes five affected basis strings, retains Hello v2 bytes and updates strict bindings; historical Git custody remains distinct from a new evaluation. **Disposition:** accept the scoped local design, defer native Hello collection evidence and all live acceptance. Prevention: name substituted consumers and evidence class in the exit.
2. **Recovery and pricing are conservative by construction.** [29.3](tickets/story-worker-egress-metering-residuals-plan.md#implementation-notes) records a durable pre-dispatch attempt, nonce-specific lease recovery and pricing only when exactly one grant names the resolved command; ambiguous bindings stay unpriced. The shared budget driver remains the debit owner. The plan records that the verified lock signer is not exposed outside the kernel, and that deterministic lock-before-publication and permission-error witnesses remain incomplete. **Disposition:** accept the fail-closed authority limit; defer the named witness gaps. Prevention: review failure cuts and authority provenance, not just successful usage totals.
3. **The verification contract broadens coverage but is not a green run.** [29.4](tickets/story-verification-set-and-known-reds-plan.md#implementation-notes) records the A2A denial permit ordering, audit writer shape, seven rotation enrollments and conditional A2A-only chart checks. The [contract](../../../../docs/testing/proof-contract.md#known-environment-bound-reds-not-fixed-masked-or-counted-as-passes) retains two cgroup-dependent reds and an absent Researcher target, the latter a red rather than an environment skip. **Disposition:** defer substrate and missing-target proof; prevent recurrence with explicit named inventory and honest executed/skip counts.
4. **Offline compilation was an integration blind spot.** [29.6](tickets/story-air-gap-build-repair-plan.md#implementation-notes) bisects the air-gap and bare build break to `49addb73` (24.1), with good parent `f8dbcba0`; later errors accumulated. Its local record reports five feature shapes compiling, while operator trust remains available offline and provider/SSO dispatch is feature-gated. Offline one-shot admission still refuses. **Disposition:** accept the scoped repair subject to final integrated evidence; retain unwitnessed joins and purge-caller paths. Prevention: make independent feature-shape controls standing, separate from bootable posture tests.
5. **Correction deltas can introduce defects.** The [29.5 fix log](tickets/story-round-two-re-review-plan.md#notes) records A1–A7, B1–B6, C1–C6 and D1–D3 fixed in one round, including send-stage typing, mount traversal, whole-event SSE validation and private staging. The [29.3](tickets/story-worker-egress-metering-residuals-plan.md#implementation-notes) and [29.4](tickets/story-verification-set-and-known-reds-plan.md#implementation-notes) records describe successive independent review rejections and corrections. The 29.5 plan still says no review was executed and does not yet record a common candidate, ten final verdicts, or fix-delta verdict: do not convert the fix log into final approval. **Disposition:** fix the evidence gap before claiming R5; prevention: bind each final review and correction-delta check to the actual candidate.
6. **Source-window oracles break on refactors.** The integrated `bounded_postures_2b` failure arose when 29.5 moved `prepare_outbound` into `route_staged`; the repointed oracle passed 8/8. The deterministic failure did not itself establish a behavioral regression. Replace source-window checks with behavioral witnesses.

### Process observations and analysis limits

- The [29.4 plan](tickets/story-verification-set-and-known-reds-plan.md#measured-base-and-prior-art) identifies the E24 journey regression as outside earlier scoped selections; the [29.6 bisect](tickets/story-air-gap-build-repair-plan.md#implementation-notes) independently shows a longstanding feature-shape break. Broader verification found risks that story-local checks missed. **Disposition:** add and maintain cross-cutting selection; do not equate enrollment with execution.
- Parallel lanes shared integration files and started from common baselines; [29.1](tickets/story-ollama-receipt-cardinality-plan.md#implementation-notes) and [29.6](tickets/story-air-gap-build-repair-plan.md#implementation-notes) explicitly describe uncommitted lane changes. Existing candidates were adopted rather than rebuilt ([29.1 prior art](tickets/story-ollama-receipt-cardinality-plan.md#measured-path-and-prior-art), [29.2 prior art](tickets/story-frozen-packet-hygiene-plan.md#measured-base-and-prior-art)). Coordinate integration and isolate mutation plants before attributing failures. Session logs were not independently inspected; no stronger causal claim about concurrency is made.
- The [29.4 review corrections](tickets/story-verification-set-and-known-reds-plan.md#implementation-notes) show why a hand-rolled Helm approximation must reject unmodelled constructs; even its structural inspection is not a real render. Helm was unavailable on the recorded host. Concurrent chart mutation and rendering are not synchronized, so a render must not be treated as a stable-snapshot witness without isolation. **Disposition:** defer real-render and snapshot evidence; use a stable tree when rendering.
- Architecture claims above are limited to the documented seams. Full dependency-graph delta, duplication, absolute file-size growth, pattern divergence, epic-wide adversarial/edge-case/verification-gap review and runtime behavior exercise were not performed here. Existing story reviews are not a substitute for a new epic-wide review. No checked-clean conclusion is implied.

## Residual register

The following residuals are accepted for carry-forward under operator standing delegation. Owners and triggers remain as listed; re-ownership is not a fix. The [deferred-work handoff](../../../implementation-artifacts/deferred-work.md#deferred-from-epic-29-closure-2026-12-10) points to this register.

| Source / residual | Proposed owner | Trigger | Next action |
|---|---|---|---|
| [29.1](tickets/story-ollama-receipt-cardinality-plan.md#implementation-notes): actual Hello Ollama cell cannot be constructed in the hermetic collection fixture; substituted admission is narrower | Collector and Hello maintainers | Portable authorized Hello audit fixture or approved real-path validation | Exercise native Hello admission with wire receipts; preserve the loopback and grant boundaries. |
| [29.2](tickets/story-frozen-packet-hygiene-plan.md#implementation-notes): sweep H/W/T dispositions remain owner-routed; library admission replaces CLI record-mode witness; 28.4 remains blocked | Corpus and collector owners | Approved scope for retained hygiene hits or authorized CLI/live work | Triage the [sweep](tickets/frozen-packet-hygiene-sweep.tsv) by disposition; retain history and do not represent library admission as a CLI record-mode run. |
| [29.3](tickets/story-worker-egress-metering-residuals-plan.md#implementation-notes): verified signer unavailable outside kernel; multiple grants naming one command are unpriced; invalid grants file binds nothing | Egress and admission owners | Supported authority interface or grant configuration change | Preserve single-grant fail-closed pricing; assess any new authority interface without claiming provider execution or invoice proof. |
| [29.3](tickets/story-worker-egress-metering-residuals-plan.md#implementation-notes): no deterministic lock-before-publish witness; root user cannot establish permission-error refusal | Egress daemon and test owners | Injectable publication barrier or non-root fixture | Witness the ordering and permission-error path without weakening lease or error handling. |
| [29.4](tickets/story-verification-set-and-known-reds-plan.md#implementation-notes): real Helm rendering unavailable; hand renderer has deliberate construct limits; unsynchronized render can observe concurrent chart changes | Packaging and test owners | Helm-capable host and stable isolated candidate | Render both A2A states on an immutable snapshot, inspect actual output and keep fail-closed construct handling. |
| [29.4 proof contract](../../../../docs/testing/proof-contract.md#known-environment-bound-reds-not-fixed-masked-or-counted-as-passes): seven `spawned_scope_17_3c` failures and signed `wasm_skill_authoring_20_8` failure need delegated cgroup v2 | Runtime and verification owners | Delegated host or relevant path change | Run the named delegated witnesses and compare first causal failures; undelegated runs are not proof. |
| [29.4 proof contract](../../../../docs/testing/proof-contract.md#known-environment-bound-reds-not-fixed-masked-or-counted-as-passes): Researcher `distill_live_baseline_28_3` target absent; manual red-row transition | Researcher and verification owners | Target lands | Run the actual target, then remove the specific known-red entry and retain the standing command. |
| [29.5 B2/B3](tickets/story-round-two-re-review-plan.md#fix-round-295-epic-split-dispatch-evidence-and-purge-mounts-fix295b): loopback bridge marks only pre-intake refusals; TCP handshake failures conservatively count as possibly transmitted | Loopback/A2A maintainer | Non-TCP production router or send-stage contract change | Trace each bridge stage and add typed marking only where non-transmission is provable. |
| [29.5 D3](tickets/story-round-two-re-review-plan.md#fix-round-295--283-and-284-coder-d): without `O_TMPFILE`, fallback creates then unlinks an empty file in the vetted directory | 28.4 collector owner | Collection host filesystem lacks `O_TMPFILE` | Evaluate the fallback on that filesystem and its directory-race exposure; preserve private staging. |
| [29.5 C6](tickets/story-round-two-re-review-plan.md#fix-round-295-egress-metering-and-grant-parsing-fix295c): nonce-collision retry lacks deterministic hermetic witness | Egress daemon maintainer | Injectable nonce source | Force a collision and prove publication never replaces another lease and retries safely. |
| [29.5](tickets/story-round-two-re-review-plan.md#notes): final candidate, ten per-row verdicts and independent fix-delta check not recorded in the plan | Independent reviewer and integration owner | Stable integrated candidate | Record each original finding, revision-bound verdict, correction and independent delta disposition; route any survivor with evidence. |
| [29.6](tickets/story-air-gap-build-repair-plan.md#implementation-notes): purge-caller busy-slot behavior and `has_attributed_resolution_of` join not witnessed; offline one-shot remains refusal | Purge and operator-plane owners | Suitable controlled busy-slot/join fixture or offline one-shot requirement | Add consumer-visible witnesses for the two gaps; separately decide any new offline admission requirement without a permissive fallback. |
| [Epic boundary](epic-29-residual-closure.md#boundaries): 25.1 probe pin row/packaging and lock-absence error-text classification | Offline verifier and packaging owners | Before shipping for the pin/asset; classification hardening for lock absence | Pin and package the actual probe asset; classify absence by typed cause rather than fragile error text. |
| [Epic boundary](epic-29-residual-closure.md#boundaries): 26.2 receiver replay, pre-send evidence and emitter mapping | A2A and Worker fleet owners | Restart hardening, crash-consistency work, and multi-host configuration, respectively | Add durable receiver replay protection, refine pre-send evidence, and bind emitters to multi-host configuration. |
| [Epic boundary](epic-29-residual-closure.md#boundaries) and [existing register](../../../implementation-artifacts/deferred-work.md#deferred-from-epic-26-closure-2026-12-10): 26.4 mount/cleanup races, unproven mount checks and protected-ref provisioning | Workspace/purge and CI security owners | Filesystem hardening, suitable bind-mount fixtures, and hostile-PR use, respectively | Harden race boundaries, run real mount witnesses, and source provisioning from a protected ref. |
| [Existing register](../../../implementation-artifacts/deferred-work.md#deferred-from-epic-26-closure-2026-12-10): signed-T3/XFS witnesses and 25.1 no-skip verifier | Runtime and verification owners | Provisioned confined signed-T3/XFS host | Run fleet, two-host crash, egress, quota and no-skip proof contracts; assess release holds separately. |
| [Existing register](../../../implementation-artifacts/deferred-work.md#deferred-from-epic-28-integration-2026-12-10): 28.3/28.4 paid/live authorization and independent labels | Operator, evaluation and corpus owners | Separate authorization, eligible revision, cost ceiling and independently admitted evidence | Decide each Researcher and Spirit live stage separately; do not dispatch or claim acceptance from local tests. |
| [Epic done when](epic-29-residual-closure.md#done-when): exact integrated revision and separate no-network `run` refusal and posture-profile execution evidence not supplied with this closure | Integration and verification owners | Stable landing candidate | Record revision-bound outcomes and distinguish compile controls, runtime posture witnesses and unrun work. |

## Do not claim

- Do not claim that the entire integrated run was green or that the final fix delta received an independent exact-landing approval.
- Do not claim paid or live provider execution, independent labels, floor calibration, 28.4 acceptance, hosted CI, macOS, signed-T3/XFS or release-hold clearance from hermetic evidence.
- Do not call a missing Researcher target a skip, a cgroup red a pass, an approximation a real Helm render, or compile-only air-gap evidence an executed enterprise posture.
- Do not claim a configured model is the provider's actual served model, that unpriced is zero cost, or that Worker metering adds a second budget debit.
- Do not claim the substituted Hello collection witness exercised a native Hello Ollama cell, or that a packet digest change is a new measurement.
- Do not claim a merge, v1.1.0 tag, release approval or exact-landing-revision review.

## Behavior verification

This retrospective did not itself run tests, builds, runtime flows, mutation plants, paid calls or hosted jobs. The integrated results supplied for closure are recorded above; the two substrate reds and missing Researcher target remain distinct from unexecuted checks.

## Previous-retro follow-through

Against the [seven prior actions](../epic-28-spirit-prompts-and-evaluation/epic-28-spirit-prompts-and-evaluation-retrospective.md#action-items):

1. Release owner/reviewer: historical correction review and fixes are recorded in [29.5](tickets/story-round-two-re-review-plan.md#notes), but exact landing review and hosted discipline remain unproven; no final 29.5 verdict is recorded there.
2. Operator/evaluation lead: separate paid/live authorization remains [open](../../../implementation-artifacts/deferred-work.md#deferred-from-epic-28-integration-2026-12-10).
3. Prompt/corpus owners: no evidence found here of resolving the prior floor miss, independent admission or source conflicts; local re-freeze is not that resolution.
4. Collector owner: [29.1](tickets/story-ollama-receipt-cardinality-plan.md#implementation-notes) addresses selected transport cardinality and [29.5 D3](tickets/story-round-two-re-review-plan.md#fix-round-295--283-and-284-coder-d) changes staging; portability, fallback and final independent disposition remain open.
5. Protocol owner: no evidence found here that descriptive halt-copy counting was resolved.
6. Corpus/Butler owners: [29.2](tickets/story-frozen-packet-hygiene-plan.md#implementation-notes) records the deliberate re-freeze, pin changes and basename floor paths; live evaluation remains separate.
7. Test lead: lane notes record individual hash-restored plants; no independent session-level evidence was inspected to establish that concurrency isolation was systematically adopted.

## Action items

Open actions retain the indicated roles and triggers; closure does not imply their completion.

1. **Integration owner:** record the exact landing revision and any outstanding runtime posture results, preserving red/skip/unrun distinctions.
2. **Independent reviewer:** record the ten integrated correction verdicts and one allowed fix-delta review, or route each unresolved finding with revision-bound evidence.
3. **Deferred-work owner:** maintain the linked register and reconcile remaining rows against scoped implementation, not as live-proof closure.
4. **Verification and packaging owners:** maintain cross-epic journey and feature-shape controls; run real Helm on a stable isolated candidate and arrange delegated cgroup and missing Researcher-target follow-through.
5. **Egress and test owners:** design deterministic lease-order/collision and non-root permission witnesses, preserving fail-closed pricing and recovery.
6. **Collector and filesystem owners:** resolve native Hello fixture limits, `O_TMPFILE` fallback and purge busy-slot/join witnesses under their stated triggers.
7. **Test lead:** isolate concurrent mutation plants and shared artifacts; retain red/restoration evidence and compare against a stable candidate before labeling a failure flaky.
8. **Operator and release owner:** retain independent live-authorization, hosted, signed-host, exact-landing and release decisions; do not promote local evidence into those decisions.
9. **Test owners:** replace source-window oracle tests with behavioral witnesses that survive refactoring while detecting consumer-visible regressions.

## Decision records

The epic already records the decisions and alternatives in its [rulings](epic-29-residual-closure.md#decisions-ruled-2026-12-10-standing-operator-rule-as-recommended); the plans cite ADR-046 for model authority. No new ADR is proposed or written: a complete decision-to-commit mapping and repository-wide existing-record search were not established, and headless execution cannot approve an additional record.

## Acceptance verdict

**Acceptance: accepted by operator standing delegation 2026-12-10 with residuals carried (see register).** The prior machine verdict was rejected on unfinished-ticket status; operator delegation accepts the local candidate with the named risks, not a new hosted or paid proof. Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

## Open questions

- What exact landing revision and remaining runtime posture results will be recorded, and will the status tool's three unnumbered plan rows be reconciled?
- What independent verdict applies to each final 29.5 correction and its fix delta?
- Which owners accept the proposed deferred-work handoffs, and when will the necessary host, fixture and separate live authorizations be available?

## Assumptions

- The explicitly named folder is the selected epic; the historical machine verdict remains distinct from the operator's delegated acceptance.
- Residual owners and triggers remain as recorded; no new ADR is approved or written by this retrospective.
- The process observations about concurrency are limited to the cited lane records and the reported unsynchronized render limitation; no session-log audit or complete diff attribution is implied.
