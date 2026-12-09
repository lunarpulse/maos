---
epic: epic-25-proof-you-can-run-w10
date: 2026-12-09
verdict: rejected
criteria: declared
headless: true
---

# Epic 25 retrospective — Proof You Can Run

## Epic summary and evidence inventory

The [epic](epic-25-proof-you-can-run-w10.md#done-when) requires the original story criteria, independent review with recorded limits, a passing `maos verify --offline`, and a retrospective refinement session preflighting the next epic. Its intended outcome is an installed offline verifier with a signed report and a reproducible, bounded control map. The three story specifications and implementation records are [25.1 — maos verify](tickets/story-maos-verify.md) / [plan](tickets/story-maos-verify-plan.md#implementation-notes), [25.2 — control map](tickets/story-control-map.md) / [plan](tickets/story-control-map-plan.md#implementation-notes), and [25.3 — T3 offline image create](tickets/story-t3-offline-image-create.md) / [plan](tickets/story-t3-offline-image-create-plan.md#implementation-notes).

At the retrospective's status query, 25.1 was **ready-for-dev/backlog** and 25.2 and 25.3 were **built/review**. Subsequently all three were marked built and then done by operator delegation on 2026-12-10. The original query and machine rejection remain historical, not independent acceptance. The three stories and plans, [ticket entries](tickets/tickets.toml), epic and [previous retrospective](../epic-24-multi-operator-control-plane-w9/epic-24-multi-operator-control-plane-w9-retrospective.md) were read. There are no listed companions or run folders. The plan implementation notes record reviews, plants, focused tests and remaining limits; no complete independent session-log reconstruction was performed.

Both 25.1 and 25.2 plans share baseline `49addb732179e54ca212a0aa3e26bd6c9175c631`; 25.3 starts at `56ade1dea802c6355483ef94d5b65b09df2d196b`. Both are ancestors of candidate `8101ab1624`. The baseline interval `49addb73..56ade1de` includes Epic 24 work and the lane merge, including 25.1 round-one correction `100a77ba`; the later interval `56ade1de..8101ab1624` includes 25.2 and 25.3 as well as 25.1 round-two corrections. The latter endpoint is inferred from the candidate, not a final landing. The shared/parallel work and merge prevent treating either interval as a clean per-story diff; the intervals are provenance, not exclusive attribution. The `git_evidence.py` pre-pass reports 11 commits including one merge in the first range and two non-merge commits in the second. It is not a complete measurement of uncommitted candidate changes.

**Integrated verification:** Candidate branch `bmad/e24-integration` at `8101ab1624` (plus docs commit that follows); `cargo check --workspace --all-targets` clean; full `cargo test -p maos-bin --no-fail-fast` after fixture rebuild red only on known pre-existing `spawned_scope_17_3c` (7 failed) and `wasm_skill_authoring_20_8` (1 failed); `-p maos-kernel-core` all green; `verify_25_1` 9 passed, 1 ignored; `control_map_25` 1 passed; T3 argv tests pass; gates check-ticket-tree/env-contract/test-cost/dependency-closure/kernel-baseline/kloc-check/service-boundary pass; kernel 22,919 tokei (alarm 23,000, ceiling 24,000; 81 headroom). Hosted CI not run, deferred to release. No-skip `maos verify --offline` exit not demonstrated on this host: provisioned confined T3 substrate needed (residual). `done` requires a human and the qualifier text in the epic file / Epic 24 closure style.

## Findings

### Spec reconciliation and evidence boundaries

1. **Offline proof is not yet the declared no-skip exit.** [25.1](tickets/story-maos-verify-plan.md#implementation-notes) records the signed inventory, exact skip policy, local tests and red plants, but the no-skip run requires provisioned confined T3 and a pinned probe; the offline test sees proxy traffic only, allows missing enforcement and does not stage the probe. Thus it cannot establish absence of direct DNS/TCP attempts or a complete installed enforcement run. **Instance: fix before asserting that exit; prevention:** witness actual direct outbound attempts and require the provisioned installed path, not a staged substitute.
2. **The control map is a bounded, expressly unverified mapping, not verified primary-text compliance.** The [25.2 story](tickets/story-control-map.md#requirements) requires primary texts; the operator's 2026-12-09 alternative in the [plan](tickets/story-control-map-plan.md#implementation-notes) permits the label `mapped; primary text not verified locally`. The clause locators remain unverified and the AIUC-1 revision and candidate E015 remain unverified. The correction replaced aliases with actual witnesses and checks subject/gate/command triples. **Instance: defer primary-source verification under the ruling; prevention:** pin authorized editions and validate the clause before promoting the claim. The ruling does not make the original primary-text requirement true.
3. **The inspect-to-create image pull window has a narrowly scoped correction.** [25.3](tickets/story-t3-offline-image-create-plan.md#implementation-notes) records `--pull=never` in the shared T3 create builder, a red removal plant, and a stub-runtime missing-image refusal. Full independent review is reported APPROVE in the supplied review record; exact-landing review is separate. This is T3-specific: other direct creates in an impostor fixture and CI image checks are outside this change. No live Docker witness proves runtime behavior; the argv test checks policy before the image, not immediately after `create`. **Instance: defer live-runtime and stronger positional evidence; prevention:** scope offline claims to tested runtime paths and assert effective argv semantics.
4. **Kernel pin and verification evidence are coupled.** [25.3](tickets/story-t3-offline-image-create-plan.md#implementation-notes) records the I9 clean/control scans, re-bound set hash and re-pinned manifest. Every subsequent kernel pin move requires a fresh scan, updated I9 record and manifest digest; otherwise the evidence must not be claimed current. **Instance: maintain on landing; prevention:** treat code, pin and evidence as one change.

### Review process and classification

5. **Independent review found consequential defects in both the initial build and its corrections.** [25.1's record](tickets/story-maos-verify-plan.md#implementation-notes) says round one REJECT found 11 blocking findings, corrected in `100a77ba`; its different-family delta review REJECT found six more, corrected in round two. Several second-round findings concern correction-introduced fail-open classification or ordering: present probe validation, malformed versus missing lock/anchor, lock authentication before runtime availability, invalid versus missing digest, and an unconfirmed halt. Red plants are recorded for each correction. The two-round correction cap has been reached; a correction and a red plant are not an independent post-correction approval. **Instance: retain named survivors and avoid claiming review approval; prevention:** review a classification matrix across missing, malformed, tampered and unavailable inputs, including precedence when conditions coexist, before and after fixes.
6. **Control-map review improved semantic binding.** The supplied review record reports Light review REJECT with three findings, fixed in one correction round; the [plan](tickets/story-control-map-plan.md#implementation-notes) records fully qualified witnesses, per-subject triples and the unverified AIUC candidate. Its semantic plant was manual, not a Rust test failure. **Instance: defer exact-landing review; prevention:** review evidence-to-claim pairs, not only table shape. Earlier planning text saying the alternative ruling was not current is superseded by the later implementation-note ruling, not evidence of a present block.
7. **Classification depends on kernel error text.** The [25.1 round-two record](tickets/story-maos-verify-plan.md#implementation-notes) says lock-not-found and anchor-unset are recognized from kernel error text under shared variants. A wording change could affect the absence/invalid boundary. **Instance: defer typed classification to kernel/security ownership; prevention:** use stable typed error categories and test the consumer contract.

### Architecture and size

8. **Kernel budget is close to the alarm.** [25.3](tickets/story-t3-offline-image-create-plan.md#implementation-notes) records +1 tokei, **22,918 → 22,919**, with unchanged 23,000 alarm and 24,000 ceiling: **81 lines to alarm, 1,081 to ceiling**. Physical lines changed 29,325 → 29,326. These are recorded candidate measurements, not a fresh landing measurement. **Instance: remeasure at landing; prevention:** keep changes outside the kernel where possible and stop for the existing alarm ruling if a future change would cross 23,000.

The architecture and spec views above are restricted to recorded cross-ticket boundaries. No fresh complete dependency graph, duplication map, god-class measurement, independent full-diff lens review or session-log reconstruction was performed; absence of a finding in those views is not a clean result. The recorded reviews are not represented as a new retrospective review.

## Residual register

Owners are proposed roles; routes are not approvals. Every row is open and accepted for carry-forward by operator delegation.

| Source / residual | Proposed owner | Trigger | Next action |
|---|---|---|---|
| [25.1](tickets/story-maos-verify-plan.md#implementation-notes): no-skip exit not demonstrated | Runtime and verification owners | Provisioned confined T3 host available | Run the installed artifact offline without skip allowances, independently verify the signed inventory, and record artifact identity and result. |
| 25.1: direct DNS/TCP egress witness and installed probe | Verification owner | Provisioned confined T3 host and probe available | Observe direct DNS/TCP attempts and run the actual installed confined probe, distinguishing verifier dependencies from corpus traffic. |
| 25.1: probe pin row and `verify-assets` release packaging | Release owner | Before shipping the verifier | Package the assets and pinned probe, bind the manifest to shipped bytes, then verify the installed layout. |
| 25.1: lock-absence detected by kernel error text | Kernel security owner | Classification hardening | Replace or explicitly stabilize the absence/invalid classification contract and add targeted consumer witnesses. |
| [25.2](tickets/story-control-map-plan.md#implementation-notes): clause locators and AIUC-1 revision/E015 unverified | Standards owner/operator | Authorized pinned editions exist | Check each provision and candidate E015, retaining `mapped; primary text not verified locally` until confirmed; do not claim certification. |
| [25.3](tickets/story-t3-offline-image-create-plan.md#implementation-notes): live runtime no-pull and missing-image witness | Runtime/test owners | Supported live runtime available | Witness missing-image refusal without registry fetch on supported runtimes before claiming live behavior. |
| 25.3: adjacency after `create` and non-T3 creates | Runtime/test owners | Runtime contract and test hardening | Decide whether adjacency is contractual and add a focused assertion if so; non-T3 creates remain outside the claim. |
| 25.1 / 25.3: I9 and manifest bound to kernel pin | Kernel and verification owners | Each kernel pin move | Repeat clean and control scans, update and rebind the I9 record and manifest, and test stale/tampered refusal together. |
| All stories: exact-landing review and release obligations | Integration and release owners | Landing | Resolve exact-revision review and release obligations; retain hosted/macOS and paid-evidence limits. |

### Do not claim

- The no-skip exit passed, or direct egress was excluded.
- Shipped assets or the probe were verified.
- Primary standards or certification were verified.
- Live Docker behaviour or flag adjacency was witnessed.
- Every original criterion was met.
- The candidate landed or was release-approved.

## Behavior verification

No runtime flow, build, test, plant, gate or benchmark was executed by this retrospective. The integrated result reported above is distinct from its earlier focused plan reports and is not a no-skip installed-host or live-Docker observation.

## Previous-retro follow-through

The [Epic 24 action register](../epic-24-multi-operator-control-plane-w9/epic-24-multi-operator-control-plane-w9-retrospective.md#action-items-and-operator-rulings) distinguishes operator rulings from proposals; no evidence found is not proof of nonperformance.

| Prior action / owner | Follow-through |
|---|---|
| D-P-01: apply two-round review policy / review coordinator | Applied to 25.1; both REJECT rounds and fixes recorded in its [plan](tickets/story-maos-verify-plan.md#implementation-notes). |
| D-P-02: carry deep-defence survivors / security and story owners | Carried in the plans and this register; not all resolved. |
| D-P-03: batch human `done` decisions / product owner and approver | No Epic 25 human `done` decision evidenced by the status query. |
| D-P-04: preserve local-evidence qualifier / release operator | Qualifier retained below; no new hosted or release evidence implied. |
| D-P-05: parallel dispatch with dependencies; label 25.2 / lane orchestrator | 25.2 ruling and label are in its [implementation record](tickets/story-control-map-plan.md#implementation-notes); full execution history not reconstructed. |
| D-P-06: carry E22/E23 closure and release obligations / release and E22/E23 owners | Open proposal; no evidence of formal closure found. |
| D-P-07: determine actual review tier / review coordinator | Supplied record reports Light 25.2 and Full 25.3; exact-landing review remains outstanding. |
| D-P-08: retain kernel alarm and contingency / kernel owner/operator | Candidate measured 22,919, below unchanged alarm; no waiver implied. |
| D-P-09: preserve `journey_fleet` ordering / E26 owner | No evidence found of the E26 exit or its completion in this scope. |
| D-P-10: plan E27/E28 with gates / planning owner | No evidence found in this scope. |
| Reconcile 24.4 fixture-only revoke and 24.5 human-only producer / product owner | The [Epic 25 preflight](epic-25-proof-you-can-run-w10.md#delivered-evidence-and-claim-boundaries) retains those limits; no full spec reconciliation evidenced. |
| Arrange landing review, size and release evidence / release owner | Deferred; candidate measurement is not exact-landing approval. |
| Close missing witnesses / verification owner | 25.3 adds the recorded stub witness; direct egress and installed no-skip witnesses remain open. |
| Prior E23 carry-forward, including E22 closure and 23.7/23.9 survivors / respective owners | [E24 follow-through](../epic-24-multi-operator-control-plane-w9/epic-24-multi-operator-control-plane-w9-retrospective.md#previous-retro-follow-through) did not establish all underlying closure; no new evidence found here. |

## Action items

All items are **proposed**, not authorized or applied by this retrospective.

1. **Verification owner:** close the direct-egress and no-skip installed-host evidence gaps using the pinned probe and provisioned T3; record signed results and exact artifact identity.
2. **Release owner:** package and pin `verify-assets` and the probe; verify the shipped installed layout, not only a staged fixture.
3. **Kernel security owner:** replace the text-dependent lock/anchor absence classification with a stable typed contract and targeted failure-precedence witnesses.
4. **Standards owner/operator:** verify the control-map locators and AIUC-1 revision/E015 against authorized pinned primary editions; retain current labels until then. Ask the product owner to reconcile the original primary-text criterion with the ruling.
5. **Runtime/test owners:** witness no-pull behavior on supported live runtimes, assess argv placement assertion, and separately inventory non-T3 direct creates.
6. **Kernel and verification owners:** remeasure at landing and re-run/re-bind I9 scans and manifest whenever the kernel pin moves; observe the 23,000 alarm and 24,000 ceiling.
7. **Review coordinator:** adopt explicit failure-classification and mixed-condition matrices for initial and corrected security changes; preserve the two-round cap and record survivors rather than implying approval after a fix.
8. **Orchestrator and human approver:** review the integrated result and known reds, preflight the next epic with these boundaries, and decide any `done` in the authorized workflow. Do not conflate that decision with release approval.

## Decision records

The plans record the verifier's bounded observations, exact skip allowances, local signer, packaged assets and trusted audit bundle, plus the control-map ruling and T3 no-pull design. Existing ADR coverage was not exhaustively established, so no new ADR is asserted to pass the no-existing-record test. No decision record was approved or written in this headless run.

## Acceptance verdict

**Historical machine verdict: rejected; not accepted.** At the original query the completeness rule forced rejection because ticket **25.1** was unfinished; it has since been marked built, without rerunning the retrospective or changing its verdict. The declared no-skip offline exit is not demonstrated on a provisioned installed host; the direct-egress witness and release packaging remain incomplete, and the retrospective has not conducted a human refinement session preflighting the next epic. The 25.2 operator ruling permits labelled mapping but does not establish primary-text verification. These observations are not a human acceptance decision.

**Acceptance decision: accepted by operator delegation 2026-12-10 with residuals carried (see register).** The decision follows a lenient subagent risk check (25.1 DONE-WITH-RISK, 25.2 DONE-OK, 25.3 DONE-WITH-RISK; no must-fix) and applies to local candidate implementation and recorded local evidence only. The declared no-skip `maos verify --offline` exit has not been demonstrated: on this host missing T3 enforcement is reported SKIPPED with a nonzero exit unless explicitly allowed; revisit when a provisioned confined T3 host is available. The exact qualifier is:

> Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

This acceptance does not establish the original criteria or authorize a release.

## Open questions

- What exact landing revision and provisioned substrate will support the independent no-skip exit, egress witness and review?
- Which authorized standards editions and AIUC-1 revision substantiate the cited provisions?
- What next-epic refinement and release evidence will the human require separately from the local ruling?

## Assumptions

Headless selection was the explicitly named Epic 25 folder. The original status query supplied pending ticket 25.1 and built/review tickets 25.2 and 25.3; proceeding over 25.1 was not human confirmation. The recorded machine verdict remains rejected as historical; the later operator delegation accepts the candidate with residuals carried. All eight action items and proposed role owners are headless proposals; no ADR is proposed as approved or written. Supplied review verdicts, integrated results and known-red identification are contextual reports, not fresh retrospective observations. No primary-text verification, release authority or live-runtime behavior is assumed.
