---
epic: epic-26-worker-fleet-w11
date: 2026-12-09
verdict: rejected
criteria: declared
headless: true
---

# Epic 26 retrospective — Worker Fleet

## Epic summary and evidence inventory

The [epic](epic-26-worker-fleet-w11.md#done-when) requires each original story criterion with independent review and recorded limits, a passing `cargo test -p maos-journey-test --test journey_fleet`, and a retrospective refinement session preflighting the next epic. Its outcome is parallel, crash-reconciled, metered and capped Workers. Its requirements identify RELEASE-HOLDS rows 10 and 20 for reconciliation and workspace limits respectively; those rows remain open, not closed by this retrospective.

At the status query all four tickets were **in-review / review**, hence unfinished: [26.1 fan-out](tickets/story-concurrent-worker-fanout.md) / [plan](tickets/story-concurrent-worker-fanout-plan.md#implementation-notes), [26.2 reconciliation](tickets/story-crash-safe-delegation-reconciliation.md) / [plan](tickets/story-crash-safe-delegation-reconciliation-plan.md#implementation-notes), [26.3 egress metering](tickets/story-worker-egress-usage-metering.md) / [plan](tickets/story-worker-egress-usage-metering-plan.md#implementation-notes), and [26.4 workspace quota](tickets/story-worker-workspace-size-cap.md) / [plan](tickets/story-worker-workspace-size-cap-plan.md#implementation-notes). None was at built at this query. The later orchestrator status step is separate; the query is a historical snapshot, not confirmation of acceptance. The [ticket entries](tickets/tickets.toml) and [Epic 25 retrospective](../epic-25-proof-you-can-run-w10/epic-25-proof-you-can-run-w10-retrospective.md) provide context. The epic lists no companions; no run folders are listed in its folder.

The plans record baseline `8233ef9d5647ccb2a9fb25ecbce6c74b166c1deb` for 26.1 and 26.3, and `040b47ef5f84838d26462caa431e83a2d2f88835` for 26.2 and 26.4. The latter two were adopted from an earlier reviewed candidate and merged onto the Epic 24/25 base before correction; shared baselines and parallel adoption make those hashes insufficient to attribute exclusive per-story ranges. No complete commit-range reconstruction or independent full-diff review was performed here; the findings are limited to the epic and recorded plan evidence, not a clean bill for unexamined code. Session logs were not reconstructed; process observations attributed to the integration handoff are contextual, not independently established timing or root-cause measurements.

**Integrated verification:** Candidate branch `bmad/e26-integration` merges lane A (26.1/26.3) with lane B (26.2/26.4) onto the Epic 24/25 base. `cargo check --workspace --all-targets` was clean; seven xtask gates passed; kernel 22,919 tokei unchanged, against the 23,000 alarm (81 headroom). The hermetic `cargo test -p maos-journey-test --test journey_fleet` passed with live legs skipping. Full `cargo test -p maos-bin --no-fail-fast` was red only on known `spawned_scope_17_3c` (7) and `wasm_skill_authoring_20_8` (1). The per-package workspace run had four reds, all identical at the pre-Epic-24 baseline (Epic 23 origin): `maos-a2a-core` `manifest_refusal_wire_23_7::denial_releases_the_shared_gate_before_the_slow_rejected_journal_append`; `maos-audit` `fr4_classifier_16_2::every_writer_site_demanding_a_disposition_has_one`; `xtask` `check_cert_rotation_trigger::tests::every_derived_rotation_test_is_named_by_a_leg`; and `xtask` `container_packaging_22_3::statefulset_template_pins_probe_security_pvc_and_no_door_exposure`. Hosted CI was not run.

## Findings

### Spec reconciliation and cross-story boundaries

1. **A passing hermetic exit is not live fleet proof.** [26.1](tickets/story-concurrent-worker-fanout-plan.md#implementation-notes) records a passing `journey_fleet` target, with four Worker-running cases taking local T3 skips, and one pre-spawn refusal running. Its scheduler and actor/budget overlap witnesses are narrower than an actual multi-Worker run; stdout start/finish events measure an upper bound on live overlap. [26.2](tickets/story-crash-safe-delegation-reconciliation-plan.md#correction-round-1-2026-12-09), [26.3](tickets/story-worker-egress-usage-metering-plan.md#implementation-notes) and [26.4](tickets/story-worker-workspace-size-cap-plan.md#review-round-2-2026-12-09) likewise record live substrate gaps here. Earlier isolated signed-runner reports in the 26.2 and 26.4 plans are historical candidate evidence, not a no-skip run of this integrated revision or closure of the holds. **Instance: defer live claims and keep holds open; prevention:** distinguish skipped legs from passed live witnesses and bind no-skip results to the actual candidate.
2. **Reconciliation is durable but bounded.** [26.2](tickets/story-crash-safe-delegation-reconciliation-plan.md#implementation-notes) binds accepted routes and requires an authenticated durable reply, not an intake ACK, with no automatic replay. Its [round-two record](tickets/story-crash-safe-delegation-reconciliation-plan.md#correction-round-2-2026-12-09) retains a crash window between a local pre-send refusal and evidence retraction, and a fixed configured emitter rather than a per-host table; [the plan change log](tickets/story-crash-safe-delegation-reconciliation-plan.md#plan-change-log) carries 24.5's lost spent request IDs across receiver restart. **Instance: defer and explicitly track these limits; prevention:** model crash cuts around both send and retraction and specify host-to-emitter authority.
3. **Metering is not priced billing reconciliation.** [26.3](tickets/story-worker-egress-usage-metering-plan.md#round-2-correction-delta-review-rejected-round-1) records per-Worker usage and explicit unknowns, but Worker spend remains unpriced until a model is bound per Worker and Anthropic cache tokens are unread. Its fixture evidence is not actual Claude/Codex traffic or a paid-provider bill. **Instance: defer pricing and live-format claims; prevention:** bind trusted model identity and test the reader's known, unknown and unpriced outcomes against real supported streams.
4. **Quota protections have explicit filesystem and trust boundaries.** [26.4 review rounds](tickets/story-worker-workspace-size-cap-plan.md#review-round-1-2026-12-09) record canonical-path and mount-ID defenses, but Podman receives a pathname rather than an fd-bound mount source. The namespace removal guard is check-then-remove, not an in-kernel mount-ID deletion boundary. Round two's canonical-root rebinding and root-mount-ID checks lack host-independent witnesses; its composite action remains candidate-loaded with `uses: ./` and workflows requiring hostile-PR resistance must reference a protected ref. Live peak, exhausted-quota verdict attribution and E8 proof receipts remain outstanding. **Instance: defer and retain row 20; prevention:** exercise adversarial mount/path changes and review workflow trust roots as well as the provisioner.
8. **Journey verification missed an integration regression.** Epic 24's door-authorization change (24.1) broke 18+ `maos-journey-test` tests in `a2a_v1_23_5`, `butler_mcp_execution_23_9` and `journey_j0` because that crate was not in Epic 24's verification set. The journey harness fix in `crates/maos-journey-test/src/lib.rs` provisions `MAOS_OPERATOR_POLICY_FILE`; the SSO canary moved to `MAOS_OPERATOR_ASSERTION_FILE`; task-status owner scoping now returns 404 for a peer's a2a task. Add `maos-journey-test` to the standing verification set.
9. **Provisioning changes T3 compatibility.** Under ruled design D-26.4, quota provisioning is mandatory: an unprovisioned host refuses a T3 Worker before spawn instead of running uncapped. Existing T3 deployments must provision quota pools first. 26.3 Worker egress spend remains unpriced until a model is bound per Worker.

### Review and process

5. **Correction itself created new review work.** The different-family reviews and subsequent delta corrections are recorded in [26.1](tickets/story-concurrent-worker-fanout-plan.md#round-2-review-correction), [26.2](tickets/story-crash-safe-delegation-reconciliation-plan.md#correction-round-2-2026-12-09), [26.3](tickets/story-worker-egress-usage-metering-plan.md#round-2-correction-delta-review-rejected-round-1), and [26.4](tickets/story-worker-workspace-size-cap-plan.md#review-round-2-2026-12-09). Examples include 26.2's dispatch-evidence retraction after a pre-send refusal and 26.4's canonical-root rebinding after the prior ancestor defense. All four exhausted the two-round correction cap. A witnessed fix is not independent approval of the final correction. **Instance: carry residuals and exact-landing review; prevention:** review changed trust boundaries and failure ordering after each correction rather than assuming the first fix is complete.
6. **Candidate discovery matters.** The integration handoff reports that adopting the previously reviewed 26.2/26.4 candidate saved a build, while plans written without noticing existing candidate branches wasted effort. Their plans record the earlier approved branches and subsequent reconciliation ([26.2](tickets/story-crash-safe-delegation-reconciliation-plan.md#plan-change-log), [26.4](tickets/story-worker-workspace-size-cap-plan.md#plan-change-log)); the precise avoided and wasted work is not independently reconstructed from session logs. **Instance: accept the adopted candidate as provenance, not fresh approval; prevention:** inventory branches, prior reviews and baselines before drafting or dispatching plans.

### Kernel budget and scope of analysis

7. The [epic](epic-26-worker-fleet-w11.md#constraints) and [26.3 record](tickets/story-worker-egress-usage-metering-plan.md#implementation-notes) report **22,919 tokei**, zero Epic 26 kernel growth, **81 lines** below the 23,000 alarm and 1,081 below the 24,000 ceiling. This is recorded candidate evidence, not a fresh landing measurement. **Instance: remeasure on landing; prevention:** keep additions outside the kernel, obtain a ruling before crossing the alarm and rebind I9/manifest if the pin moves.

Architecture and specification observations are limited to recorded cross-ticket boundaries. No fresh dependency graph, duplication map, file-size/god-class analysis, full-diff lens review or independent session-log reconstruction was performed; absence of a finding is not a clean result. No new review is implied by the earlier reviewers' reports.

## Residual register

Owners are proposed roles, not assignments or acceptance. All rows remain open.

| Source / residual | Proposed owner | Trigger | Next action |
|---|---|---|---|
| [26.1](tickets/story-concurrent-worker-fanout-plan.md#implementation-notes), [26.2](tickets/story-crash-safe-delegation-reconciliation-plan.md#correction-round-1-2026-12-09), [26.3](tickets/story-worker-egress-usage-metering-plan.md#implementation-notes), [26.4](tickets/story-worker-workspace-size-cap-plan.md#review-round-2-2026-12-09): live overlap, crash cuts, egress legs and XFS quota witnesses skip on this host | Runtime and verification owners | provisioned signed-T3 host available | Run the applicable no-skip witnesses on the integrated revision, with XFS project quota for quota legs; record substrate, artifact identity, results and gaps. |
| [26.2](tickets/story-crash-safe-delegation-reconciliation-plan.md#correction-round-1-2026-12-09): RELEASE-HOLDS row 10 open | Delegation and release owners | Required signed crash evidence and release review available | Complete the hold's proof contract and independently adjudicate closure; do not close from local skips. |
| [26.4](tickets/story-worker-workspace-size-cap-plan.md#review-round-2-2026-12-09): RELEASE-HOLDS row 20 open, including peak/verdict attribution and E8 red/restored-green receipts | Quota and release owners | Provisioned signed-T3/XFS host and proof-contract run available | Run and retain the required witnesses and proof receipts, then independently adjudicate the hold. |
| [26.2](tickets/story-crash-safe-delegation-reconciliation-plan.md#plan-change-log): 24.5 spent request IDs lost on receiver restart | Identity and delegation owners | Receiver-restart replay hardening | Design durable replay protection and witness authenticated resubmission across restart; this story does not close it. |
| [26.2](tickets/story-crash-safe-delegation-reconciliation-plan.md#correction-round-2-2026-12-09): crash after pre-send refusal before evidence retraction can retain evidence of an unsent assignment | Delegation owner | Crash-consistency hardening | Resolve or explicitly rule on the window and add a deterministic crash-cut witness. |
| 26.2: configured emitter is one fixed identity, not a per-host mapping | Delegation and identity owners | Multi-host identity configuration | Specify and enforce host-to-emitter binding, including restart and negative cases. |
| [26.4](tickets/story-worker-workspace-size-cap-plan.md#review-round-1-2026-12-09): pathname passed to Podman and check-then-remove TOCTOU remain | Runtime and filesystem security owners | Mount-source and cleanup hardening | Assess fd-bound or equivalent atomic boundaries; exercise replacement and mount-race cases without overstating the existing guard. |
| [26.4](tickets/story-worker-workspace-size-cap-plan.md#review-round-2-2026-12-09): canonical-root rebinding and root-mount-ID checks have no host-independent witness | Quota test owner | Suitable bind-mount fixture or test seam available | Add targeted witnesses and run live mount tests; retain the evidence gap until then. |
| 26.4: action loaded from candidate checkout through `uses: ./` | CI security owner | Before using workflow as a hostile-PR boundary | Reference the action from a protected ref and review the workflow's entire privileged execution chain. |
| [26.3](tickets/story-worker-egress-usage-metering-plan.md#round-2-correction-delta-review-rejected-round-1): Worker spend unpriced until model bound per Worker; Anthropic cache tokens unread | Metering and provider owners | Trusted model binding and cache usage contract available | Bind trusted model identity, account for supported cache dimensions, and verify pricing and unknowns against real streams. |
| [26.1](tickets/story-concurrent-worker-fanout-plan.md#round-2-review-correction): settlement macro sequence and error routing in `main.rs` are compilation-only for the live path | Fleet test owner | Provisioned signed-T3 host available | Exercise settlement failures, sequence reservation and drain with live Workers; preserve per-section evidence. |
| All stories: exact-landing review and release obligations | Integration and release owners | Landing or release consideration | Review the exact revision and separately satisfy hosted/macOS, tag and release approval obligations. |

### Do not claim

- All original criteria, live Worker overlap, crash cuts, real egress legs or quota peak/verdict witnesses passed on this host.
- RELEASE-HOLDS rows 10 or 20 are closed, or historical candidate receipts prove this integrated revision.
- Receiver-restart replay is fixed, every pre-send refusal is crash-atomically retracted, or emitter authorization is per-host.
- Quota pathname or removal races are eliminated, or candidate-loaded `uses: ./` is a protected-ref workflow.
- Worker spend is priced, cache tokens are accounted for, or provider billing is reconciled.
- Two correction rounds constitute independent final-revision approval, or this retrospective is the required human refinement session.
- The candidate is merged, release-approved, tagged, or supported by new hosted, macOS or paid evidence.

## Behavior verification

This retrospective ran no build, test, runtime flow, plant, gate or benchmark. The plan records and supplied integration context are evidence reports, not new observations. Integrated results are recorded in the evidence inventory above. Historical isolated-runner results and local skipped legs must not be conflated with a fresh integrated no-skip run.

## Previous-retro follow-through

The [Epic 25 action items](../epic-25-proof-you-can-run-w10/epic-25-proof-you-can-run-w10-retrospective.md#action-items) were proposals. No evidence found is not proof an item was not done.

| Prior action / owner | Follow-through |
|---|---|
| Close direct-egress and no-skip installed-host gaps / verification owner | [Preflight](epic-26-worker-fleet-w11.md#preflight-epic-25-outgoing) carries both as unproved; no new closure evidence found. |
| Package and pin `verify-assets` and probe / release owner | [Preflight](epic-26-worker-fleet-w11.md#preflight-epic-25-outgoing) retains packaging and pin as outstanding. |
| Replace text-dependent lock/anchor classification / kernel security owner | [Preflight](epic-26-worker-fleet-w11.md#preflight-epic-25-outgoing) still notes text dependence; no replacement evidenced. |
| Verify control-map locators and AIUC revision; reconcile criterion / standards owner and operator | [Preflight](epic-26-worker-fleet-w11.md#preflight-epic-25-outgoing) retains unverified labels; no primary-text closure found. |
| Witness live no-pull, assess argv placement and inventory other creates / runtime and test owners | No new follow-through evidence found in the examined records. |
| Remeasure kernel and rebind I9 on pin moves / kernel and verification owners | [26.3](tickets/story-worker-egress-usage-metering-plan.md#implementation-notes) records unchanged kernel measurement; exact-landing remeasurement and any future rebind remain required. |
| Use classification and mixed-condition matrices; keep review cap / review coordinator | The four plans record two correction rounds and survivors; no evidence found that a formal matrix was adopted. |
| Review integrated result, preflight next epic and decide `done` / orchestrator and human approver | [Epic 25 preflight](epic-26-worker-fleet-w11.md#preflight-epic-25-outgoing) records the prior local ruling and this epic's ordering; this retrospective does not supply Epic 26's human acceptance or next-epic refinement. |

## Action items

All are proposed remediation or process work, not authorized or applied here; residual triggers and detailed next actions are in the register.

1. **Runtime and verification owners:** provision signed T3 and XFS quota, rerun all four live legs against the integrated revision, and retain artifact-bound no-skip evidence; keep both holds open pending their proof contracts.
2. **Delegation and identity owners:** address or obtain an explicit ruling on receiver-restart replay, the refusal/retraction crash window and per-host emitter binding, with targeted crash and identity witnesses.
3. **Quota and CI security owners:** harden pathname and cleanup races, establish canonical-root and root-mount-ID witnesses, and use protected-ref actions wherever hostile PRs are in scope.
4. **Metering and provider owners:** bind a trusted per-Worker model, assess cache token dimensions and verify pricing and unknowns with supported live streams.
5. **Fleet test owner:** witness live settlement, failure and drain paths including the compilation-only macro routes.
6. **Review coordinator and planning owner:** inventory existing candidate branches and reviews before planning; retain the two-round cap, identify fix-introduced regressions and request exact-landing review separately.
7. **Kernel and verification owners:** remeasure at landing, obey the alarm and rebind I9 and manifest if the kernel pin changes.
8. **Product owner and authorized approver:** conduct the human next-epic refinement, evaluate the integrated run and residuals, and separately decide `done` under the applicable delegation; do not treat it as release authorization.
9. **Verification owners:** add `maos-journey-test` to the standing verification set so door-authorization and other cross-crate changes exercise the journey harness.

## Decision records

The plans record trade-offs for fan-out, authenticated orphan reconciliation without replay, bounded stream observation and pre-provisioned XFS quotas. Existing decision-record coverage and exact landing commits were not exhaustively checked; no new ADR is asserted to meet the no-existing-record test. No decision record is proposed as approved or written in this headless run.

## Acceptance verdict

**Machine verdict: rejected; not accepted (historical).** Declared criteria applied to the original status query, which found 26.1, 26.2, 26.3 and 26.4 unfinished, forcing rejection. Live evidence skips on this host, both release holds remain open, and a headless document is not the required human next-epic refinement. Earlier candidate witness reports and corrections do not establish independent review of the exact final revision.

**Acceptance decision:** accepted by operator delegation 2026-12-10 with residuals carried (see register).

> Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

This qualified decision does not establish every original criterion or close a release hold.

## Open questions

- Which provisioned signed-T3/XFS host and exact candidate revision will produce the no-skip witnesses and formal hold evidence?
- Who will decide the reconciliation crash and replay boundaries and the quota pathname/cleanup race treatment?
- What trusted per-Worker model and cache-token contract will support priced usage?
- What next-epic preflight and exact-landing review will the authorized approver require?

## Assumptions

Headless selection is the explicitly named Epic 26 folder. The original status query returned all four tickets unfinished and forced the historical machine rejection. The action items and role owners are proposals, not assignments. The candidate-adoption and planning-effort observations are supplied integration context; no independent session-log reconstruction or quantitative saving is assumed. The subsequent qualified acceptance is by operator delegation. No decision record, hosted result, release approval, paid-provider evidence or live witness is assumed.
