---
type: epic
title: "Proof You Can Run (W10)"
parent: initiative-maos
covers: [R3]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-25-proof-you-can-run-w10.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/sprint-change-proposal-2026-11-13.md"]
companions: []
after: [epic-24-multi-operator-control-plane-w9]
risk: high
status: done
---

# Proof You Can Run (W10)

## Description
Fourth Enterprise-Fit lane epic. A buyer verifies the guarantees on their own install and reads a control map. The two original stories retain their archived keys. The 2026-12-09 operator ruling adds native story 25.3 after 25.1; the ticket tree owns dispatch order.

## Outcome
An installed Host verifies its own guarantees offline and writes a signed report; every control-map row cites an invariant or gate and an evidence command.

## Requirements
- R1 (parent R3; v6 25-1-maos-verify): maos verify — closes FR75.
- R2 (parent R3; v6 25-2-control-map): Control map — closes NFR-Comp-6.

## Constraints
- Epic 24 closed and the Epic 24 retrospective preflights this epic (lane rule 6).
- External prerequisite: 21-10-invariant-ledger-proofs supplies the callable predicates 25.1 runs. It is outside this initiative; its archived status is not proof the predicates are callable at the base 25.1 starts from.
- Lane rules (SCP 2026-11-13 §4): adapters stay outside the kernel behind existing ports; 24.3 and the narrowly scoped 25.3 T3 create fix are kernel changes. No new xtask gate; one hermetic exit per epic; each external standard pinned by version and re-read; a control is wired or labelled; each epic preflighted at the previous retrospective.
- Confidence rules 1–11 of the Epic 21 file bind and are not repeated.
- Kernel-Δ: original forecast 0 → +1 to +3 tokei for 25.3 only (one option in the shared T3 create argv); forecast total ≤22,921, below the unchanged 23,000 alarm and 24,000 envelope.

## Done when
- Each story's original acceptance criteria hold with independent review and recorded limits.
- `maos verify --offline` passes. The 25.1 verb is registered at `crates/maos-bin/src/verbs.rs:159-162` at `56ade1dea8` (formerly absent at `:92-140`, `1a57035e`); registration alone does not prove the hermetic exit.
- The epic retrospective is held as a refinement session that preflights the next epic; it is not implied by story completion.

## Boundaries
Closes: FR75, NFR-Comp-6. The migration changes records only; archived inputs are frozen evidence, not dispatch authority.

## References
- parent — _bmad-output/initiative-maos/initiative-maos.md, Requirements R3
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-25-proof-you-can-run-w10.md, Stories and Dependencies
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, epic-25
- proposal — _bmad-output/initiative-maos/archive-v6/planning-artifacts/sprint-change-proposal-2026-11-13.md, §3–§6

## Notes
- Unknown: Epic not started. Before refinement completes, the create/refine step must re-measure every cite recorded at HEAD 1a57035e against the current base and may tighten, not add uncited, criteria.
- Decision: ticket risk is mapped from the original size (L→high, M→medium, S–M→low); it is a migration assessment, not a source ruling.

## Preflight (Epic 24 outgoing)

**Gate and evidence.** This preflight records carry-forward, not Epic 24 closure or permission to release. Epic 24 stories 24.1–24.6 are built; 24.1 was recorded built at `49addb73`. Independent different-family reviews rejected 24.2–24.6; corrections are recorded in their plans, with two rounds for 24.3 and 24.5 and no delta review for 24.4. Closure requires human authorization and recorded evidence; if authorized, the qualifier is: Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred. The [Epic 24 outgoing retrospective requirement](../epic-24-multi-operator-control-plane-w9/epic-24-multi-operator-control-plane-w9.md#done-when) remains distinct from this section.

**Integrated verification:** Integrated candidate = merge of lane 1 (24.2/24.3/24.6) and lane 2 (24.4/24.5/25.1) at `7a8a7830` on `bmad/e24-integration`; `cargo check --workspace --all-targets` clean; `operator_plane_24` 95 passed; full `cargo test -p maos-bin --no-fail-fast` red only on pre-existing `spawned_scope_17_3c` (7 failed) and `wasm_skill_authoring_20_8` (1 failed: `signed::installed_signed_manifest_journals_verified_publisher_and_rejects_tamper`); `-p maos-a2a-core` red only on pre-existing `manifest_refusal_wire_23_7::denial_releases_the_shared_gate_before_the_slow_rejected_journal_append`; control, skill, cohort, a2a-tcp, iac, cli suites green; gates check-ticket-tree/env-contract/test-cost/dependency-closure/kernel-baseline/kloc-check/service-boundary pass; kernel 22,918 tokei (alarm 23,000, ceiling 24,000; 82 headroom); hosted CI not run (deferred to release); `done` needs a human with the qualifier text in the Epic 24 file.

### Delivered evidence and claim boundaries

- [24.1](../epic-24-multi-operator-control-plane-w9/tickets/story-operator-principal-and-door-authz-plan.md#implementation-notes-built) supplies principal × verb × target authorization and denial evidence for 25.2's human-oversight inventory; authorization is not human approval on every action, and shared-bearer mode does not identify a natural person. The [25.2 plan](tickets/story-control-map-plan.md#evidence-inventory-for-the-map) names the scoped witness. Neither plan establishes door authorization as a prerequisite for a `maos verify` run.
- [24.2](../epic-24-multi-operator-control-plane-w9/tickets/story-needs-you-inbox-plan.md#implementation-notes) supplies an authenticated, filtered inbox; [24.3](../epic-24-multi-operator-control-plane-w9/tickets/story-interactive-approval-hold-plan.md#implementation-notes) supplies approval holds; [24.4](../epic-24-multi-operator-control-plane-w9/tickets/story-policy-driven-containment-plan.md#implementation-notes) supplies policy containment; [24.5](../epic-24-multi-operator-control-plane-w9/tickets/story-per-spirit-pdp-subjects-plan.md#implementation-notes) supplies governed per-Spirit PDP subjects; [24.6](../epic-24-multi-operator-control-plane-w9/tickets/story-budgets-as-policy-plan.md#implementation-notes) supplies budget policy. These are local candidate mechanisms, not automatically verified 25.2 control rows: check the landing revision, actual mechanism and scoped witness before mapping.
- In particular, 24.4 revoke is proven only with a fixture ownership table: production revoke rules refuse `ownership_unproven` until a Host mint-site ownership source exists. Pause, unload and posture have production-path proof; structural-anomaly production and other limits remain in the plan. Do not claim production revoke enforcement.
- The integrated kernel measurement is 22,919 tokei (22,918 plus 25.3's +1), including 24.3's +50; alarm 23,000, ceiling 24,000, 81 lines to alarm. The [25.1 round-1 record](tickets/story-maos-verify-plan.md#implementation-notes) binds its I9 scan record to the kernel baseline `set_hash`: whenever the pin moves, re-scan, update the record and re-pin the manifest. The T3 create argv now carries `--pull=never` ([25.3](tickets/story-t3-offline-image-create-plan.md#implementation-notes)); kernel measured 22,919 tokei after it. Its offline witness observes proxy connections, not direct DNS/TCP, and can omit enforcement and the probe.

### Readiness and dispatch

| Story | Verdict | Remaining work and limits |
|---|---|---|
| [25.1 — maos verify](tickets/story-maos-verify-plan.md#implementation-notes) | **done by delegation, with risk** | No-skip hermetic exit needs the provisioned confined T3 substrate; pinned-probe execution and release packaging remain outstanding. |
| [25.2 — control map](tickets/story-control-map-plan.md#implementation-notes) | **done by delegation** | The operator authorized `mapped; primary text not verified locally`; clause locators remain unverified. |
| [25.3 — T3 offline image create](tickets/story-t3-offline-image-create-plan.md#implementation-notes) | **done by delegation, with risk** | No-pull create and evidence re-binding are recorded; live-runtime evidence and exact-landing review remain separate. Does not gate 25.2. |

**Closure (2026-12-10):** Epic 25 and stories 25.1-25.3 are done by operator delegation after a lenient subagent risk check (25.1 DONE-WITH-RISK, 25.2 DONE-OK, 25.3 DONE-WITH-RISK; no must-fix), at the level of local candidate implementation and recorded local evidence, with the residuals in the [retrospective register](epic-25-proof-you-can-run-w10-retrospective.md#residual-register) accepted for carry-forward. The declared no-skip `maos verify --offline` exit has not been demonstrated: on this host missing T3 enforcement is reported SKIPPED with a nonzero exit unless explicitly allowed; revisit when a provisioned confined T3 host is available. Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

**Integrated verification:** Candidate branch `bmad/e24-integration` at `8101ab1624` (plus docs commit that follows); `cargo check --workspace --all-targets` clean; full `cargo test -p maos-bin --no-fail-fast` after fixture rebuild red only on known pre-existing `spawned_scope_17_3c` (7 failed) and `wasm_skill_authoring_20_8` (1 failed); `-p maos-kernel-core` all green; `verify_25_1` 9 passed, 1 ignored; `control_map_25` 1 passed; T3 argv tests pass; gates check-ticket-tree/env-contract/test-cost/dependency-closure/kernel-baseline/kloc-check/service-boundary pass; kernel 22,919 tokei (alarm 23,000, ceiling 24,000; 81 headroom). Hosted CI not run, deferred to release. No-skip `maos verify --offline` exit not demonstrated on this host: provisioned confined T3 substrate needed (residual). `done` requires a human and the qualifier text above / Epic 24 closure style.
