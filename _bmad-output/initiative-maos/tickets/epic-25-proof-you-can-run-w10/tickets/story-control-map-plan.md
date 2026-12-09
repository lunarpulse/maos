---
title: 'Control map'
type: feature
ticket: 2
created: '2026-12-08'
status: done
baseline_revision: '49addb732179e54ca212a0aa3e26bd6c9175c631'
route: full
route_source: auto
risk: low
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
context: []
---

# 25.2 — Control map

## Intent and boundaries

A buyer can select a control, see exactly what MAOS demonstrated, reproduce that evidence, and see what remains their responsibility. [Leaf AC1–AC2](story-control-map.md#requirements); [epic R2](../epic-25-proof-you-can-run-w10.md#requirements); archived `25-2-control-map` is the section of `_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-25-proof-you-can-run-w10.md` beginning at line 46; tracker `archive-v6/implementation-artifacts/sprint-status.yaml:473` under the same initiative. This is supporting evidence, not certification, legal advice, a finding that the operator complies, or a change to any runtime control.

**Ordering:** inventory can start now; accept 25.2 only **after 25.1** supplies the built `maos verify --offline` and its actual verdict/report vocabulary. Epic 25 itself is after Epic 24. The existing entry and leaf both say `after: []`; they do not enforce the 25.1 exit dependency. Do not infer independent acceptance from that field, or implement a second verifier here. The [E24 outgoing preflight](../epic-25-proof-you-can-run-w10.md#preflight-epic-24-outgoing) records carry-forward, not E24 closure. The [E23 retrospective](../../epic-23-standards-interop-w8/epic-23-standards-interop-w8-retrospective.md#acceptance-verdict) accepts local story evidence under its rulings, not hosted interoperability, exact-landing review, formal closure or release.

### Re-measured at the baseline

| Old claim / cite | Current evidence; allowable claim |
|---|---|
| `STABILITY.md:77–83` (later `:88–90`) | → scope heading `:75`, operator boundary `:84`, existing SOC 2 / ISO 27001 / FedRAMP rows `:88–90`. Keep them intact; link the new map, do not broaden their scope. `docs/compliance/` exists; `control-map.md` does not. |
| No installed top-level verify, `crates/maos-bin/src/verbs.rs:92–140` | → `VERBS` at `:90`, last entries at `:146,152`; still absent. Source observation, not a failed command. |
| E24 preflight reported no `operator_plane_24` target | → `crates/maos-bin/tests/operator_plane_24.rs:601,1440,1625,1685,1889`; [24.1 plan](../../epic-24-multi-operator-control-plane-w9/tickets/story-operator-principal-and-door-authz-plan.md#implementation-notes) is **built**. `docs/adr/ADR-062-mutating-operator-surface.md:318–321` labels its amendment proposed; the test, not the proposal alone, is evidence. |
| E23 delivered evidence | 23.4 SIEM and 23.6 air-gap posture: `docs/adr/ADR-051-enterprise-identity-at-rest-siem.md:139,150,153`; `crates/maos-bin/tests/airgap_posture_23_6.rs:394–406`. Supports a local projected record in a file, **not** lossless remote retention, namespace corroboration or delivery SLA. |

### Evidence inventory for the map

- **Record-keeping:** cite the 23.4/23.6 mechanisms above and run `cargo test -p maos-bin --features network --test airgap_posture_23_6 -- the_local_key_seal_round_trips_and_the_siem_file_receives_a_record --exact`. The local test proves the stated seal/forward behavior. Operator selects records, retention duration, sink access, backup and review; the legacy file sink can miss late rows and replay records. Do not equate SIEM export with complete statutory record-keeping.
- **Human oversight:** 24.1 authorizes a principal × verb × target before submission and records denied attempts. Run `cargo test -p maos-bin --test operator_plane_24 -- ac2_only_the_permitted_triple_reaches_submit_and_a_denial_leaves_one_row_and_no_effect --exact`. Cite the story, ADR and exact witness above. Permission to act is not a pending approval, a human approval on every action, or an organizational oversight process; shared-bearer mode does not identify a natural person. Operator configures identity/policy, trains and designates overseers, acts on evidence and checks outcomes.
- Use these anchors for a **specific** ISO, NIST or AIUC provision only if the pinned provision actually calls for that mechanism. Do not map by similar terminology alone. For installed evidence name the precise 25.1 verdict and limitation: a passing offline run is not a substitute for a SIEM or operator authorization test it does not execute. Distinguish a source-tree command from a command on an installed Host; require the named test to have run (not zero tests selected).
- **Planned/not yet claimable at this revision:** 24.2 needs-you inbox; 24.3 interactive approval hold; 24.4 policy-driven containment; 24.5 per-Spirit PDP subjects; 24.6 budgets as policy. All five adjacent plans say `ready-for-dev`, not built. Keep these in prose outside the controls table. Promote only after checking a delivered story on the target revision, its actual mechanism/ADR, and a passing scoped witness. Never present an operator obligation or a roadmap item as shipped enforcement.

## Decisions — ruled

| ID / question | Options | Recommendation and evidence |
|---|---|---|
| D-25-2-01 — How are standards admitted with local evidence only? | A: obtain authorized local primary editions and record issuer, edition/date, locator, clause and access date; hold AC1 for any missing text. B: choose an alternative dated **primary** edition available locally and record its applicability/differences before mapping; still hold if absent. | **A.** Candidate source identities: EU Regulation (EU) 2024/1689 (record-keeping and human oversight); ISO/IEC 42001:2023; NIST AI RMF 1.0 (NIST AI 100-1); AIUC-1 requires a dated issuer revision or immutable snapshot. No primary editions identified in this base. No clause numbers verified by this plan. Do not guess, substitute marketing/secondary summaries, redistribute licensed ISO text or treat a moving homepage as a pin. Resolve at story creation before ready-for-dev; a ruling is not the source. |
| D-25-2-02 — What contract does the one in-crate test read? | A: one fixed-column Markdown table, checked directly, plus separate prose for unclaimed items. B: typed in-crate data rendered into the checked-in document and a single rendered-output equality test. | **A.** The requested buyer artifact is Markdown; explicit columns and a small allowlist of supported evidence pairs suffice without a generator or second source of control descriptions. |

- D-25-2-01 — RULED 2026-12-08: A as recommended — obtain authorized pinned local primary editions and record issuer, edition/date, locator, clause and access date before citing clauses; hold AC1 for missing text.
- D-25-2-02 — RULED 2026-12-08: A as recommended — use one fixed-column Markdown table checked directly, plus separate prose for unclaimed items.

**Unblock option for the operator:** Alternatively, authorize publishing the map with each clause labelled `mapped; primary text not verified locally`, with no claim of clause verification. This alternative would make AC1 buildable; it is not the current ruling.

## I/O & edge-case matrix (proposed A)

| Input | Observable output or rejection |
|---|---|
| Pinned provision + delivered mechanism + working specific witness | One row with framework/edition, exact primary locator, mechanism and bounded claim, named invariant or gate, copyable evidence command, operator-owned action; state configuration and proof scope. |
| Unknown provision, missing issuer text, control merely configured or planned | Not a delivered row. Identify source or capability gap separately; missing required framework/provision blocks AC1. |
| Well-formed table but blank owner, unknown gate, unrelated command, duplicated row or missing framework | Fail on the offending control/field (or missing category); no pass on headers only. Validate each row, not just a document-wide string search. |
| Installed verifier unavailable, failed, or skipped a leg | Say exactly which evidence is unavailable; no implicit pass or certification. A skip cannot substantiate the skipped control. |

## Tasks, acceptance and slices

1. **S1 — Source and claim audit.** Resolve D-25-2-01 before dispatch. Read all four primary texts locally and record the exact issuer locators, versions and applicable provision identifiers. Cross-check each candidate against the current delivered story, decision record and exact test on the landing revision. Read 25.1's report fields before citing any installed verdict. Keep dated source metadata, not copies of restricted material.
2. **S2 — AC1 (R2), publish the bounded map.** Given the four verified sources and the evidence inventory, when a buyer opens `docs/compliance/control-map.md`, then they can find both EU subjects and at least one supported mapping for each of ISO/IEC 42001, NIST AI RMF and AIUC-1; every row has all six fields above. Verify: `cat docs/compliance/control-map.md`; reviewer follows every source locator, runs each distinct row command once locally and matches the actual assertion/verdict to the claim. On the combined 25.1 artifact run `maos verify --offline` once: exit 0 with every verdict printed, without secrets/network. This is the **only epic exit**, not a blanket control assertion.
3. **S3 — AC2 (R2), enforce NFR-Comp-6.** Given the actual checked-in Markdown (not a parallel example), when `cargo test -p maos-bin --test control_map_25 -- every_control_has_evidence --exact` runs, then exactly one test passes. Implement that one std-only in-crate test in `crates/maos-bin/tests/control_map_25.rs`. Under A, isolate the named table, require exact header, width, required fields, unique row keys and all five subject categories; match each invariant/gate and its exact command as a pair against the reviewed delivered witnesses. Reject unknown pairs even when both strings are nonempty. In the same test exercise malformed in-memory inputs and assert rejection by field/row; never execute document-provided shell. The test checks structure and approved pairs, not the truth of legal interpretation.
4. **S4 — Local review and measures.** After S2/S3 and the 25.1 landing, run the focused checks above. One different-family reviewer, at most two correction rounds; record surviving limits. One coordinated build owner, batch plants individually on a green baseline, restore by hash; a timeout, unrelated failure or zero selected tests is not evidence. Focused verification per round; at most one story-level suite against the pinned known-red list. No hosted job or second exit.

### Named plants (exactly one per AC)

| AC | Single-site change | Required red |
|---|---|---|
| AC1 — `claim-planned-hold` | Change the delivered 24.1 oversight row to claim the 24.3 interactive hold is enforced; leave its real 24.1 witness unchanged. | Source-to-claim review rejects it: permission/denial proof does not show an approval wait. Record manual semantic rejection, not a supposed Rust failure. |
| AC2 — `accept-unpaired-command` | Disable the validator's pair-membership check only. | The single test's negative case pairs a real gate with the other row's valid command; expected mismatch rejection disappears and the test fails. Restore and repeat green. |

## Risks, budget and deferred work

**Low implementation risk:** docs plus one in-crate test; incorrect claims remain consequential. Review legal scope, evidence prerequisites and operator duties separately from table syntax. No new dependency, feature, WIT, xtask gate, listener, kernel prototype or runtime behavior. No new authorization, durability or secret-handling branch: no extra plants.

**Forecast [INFERENCE]:** reading `STABILITY.md`, the existing compliance directory, `maos-bin` test layout and the two delivered fixture paths shows only documentation and one new test target are needed. Production Rust **+0.000 kloc**, test Rust approximately **+0.06–0.12 kloc** (table scan, approved pairs, malformed-input cases); kernel **+0 tokei**, 22,868 → 22,868, 132 below the 23,000 alarm and 1,132 below the 24,000 envelope. At landing measure `check-kernel-baseline --json` and `kloc-check --json`; if a governed pin changes, use `scripts/repin.py` and record the HISTORY row in the same commit. No kernel budget decision.

**Deferred, not evidence:** external certification, paid/hosted trials, CI, exact-revision release approval, undelivered E24 controls, and any expansion of 25.1's verification legs. Missing primary sources and a missing 25.1 artifact are acceptance blockers, not deferred ACs.

## Implementation Notes

**Closure (2026-12-10):** Epic 25 and stories 25.1-25.3 are done by operator delegation after a lenient subagent risk check (25.1 DONE-WITH-RISK, 25.2 DONE-OK, 25.3 DONE-WITH-RISK; no must-fix), at the level of local candidate implementation and recorded local evidence, with the residuals in the [retrospective register](../epic-25-proof-you-can-run-w10-retrospective.md#residual-register) accepted for carry-forward. The declared no-skip `maos verify --offline` exit has not been demonstrated: on this host missing T3 enforcement is reported SKIPPED with a nonzero exit unless explicitly allowed; revisit when a provisioned confined T3 host is available. Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

**Integrated verification:** Candidate branch `bmad/e24-integration` at `8101ab1624` (plus docs commit that follows); `cargo check --workspace --all-targets` clean; full `cargo test -p maos-bin --no-fail-fast` after fixture rebuild red only on known pre-existing `spawned_scope_17_3c` (7 failed) and `wasm_skill_authoring_20_8` (1 failed); `-p maos-kernel-core` all green; `verify_25_1` 9 passed, 1 ignored; `control_map_25` 1 passed; T3 argv tests pass; gates check-ticket-tree/env-contract/test-cost/dependency-closure/kernel-baseline/kloc-check/service-boundary pass; kernel 22,919 tokei (alarm 23,000, ceiling 24,000; 81 headroom). Hosted CI not run, deferred to release. No-skip `maos verify --offline` exit not demonstrated on this host: provisioned confined T3 substrate needed (residual). `done` requires a human and the qualifier text in the epic file / Epic 24 closure style.

**Ruling (2026-12-09, operator):** unblock with the documented option — every standards clause is labelled `mapped; primary text not verified locally`; no clause verification is claimed. D-25-2-01 A (pinned primary editions) is superseded for this story by that ruling; the labelling is the limit, not a defect.

**Built.** `docs/compliance/control-map.md` (five rows: EU record-keeping Art. 12 and human oversight Art. 14, ISO/IEC 42001 Annex A.6.2.8, NIST AI RMF GOVERN 3.2, AIUC-1 with no clause cited; installed-verification and not-claimable prose outside the table) and the single std-only test `crates/maos-bin/tests/control_map_25.rs::every_control_has_evidence`. Locators are from secondary knowledge and are unverified. Rows map to two delivered witnesses only (23.4/23.6 seal + SIEM file; 24.1 door authorization); 24.2–24.6 stay prose. Production Rust +0; no dependency, feature, gate or kernel change.

**Verified (local, one image).** `control_map_25 every_control_has_evidence --exact` 1 passed; the two cited witnesses each 1 passed (`airgap_posture_23_6` with `--features network`; `operator_plane_24` AC2). **Plant `accept-unpaired-command`:** pair-membership check disabled → the test's negative cases went red; source hash-restored, green rerun. **Plant `claim-planned-hold`:** manual semantic review only (not a Rust failure): a 24.1 row claiming the 24.3 approval hold is enforced is not supported by the permission/denial witness; the committed row states the opposite.

**Limits / open.** Clause locators unverified; AIUC-1 revision unpinned. NIST and ISO rows reuse the same two mechanisms by ruling-level judgement, not by verified provision text. `maos verify --offline` was not run here; the map states it does not execute these two witnesses. 25.1 acceptance, an independent different-family review and exit-time re-pin remain with the orchestrator; Epic 25 exit still depends on 25.1.

**Correction round 1.** The `23.6-seal-siem` / `24.1-door-authz` aliases are replaced by the fully qualified test witnesses (`airgap_posture_23_6::the_local_key_seal_round_trips_and_the_siem_file_receives_a_record`, feature `network`; `operator_plane_24::ac2_only_the_permitted_triple_reaches_submit_and_a_denial_leaves_one_row_and_no_effect`). The test now validates each subject's `(subject, gate, command)` against a per-subject table, and a whole-pair swap (NIST row carrying the ISO row's gate and command) is an in-memory negative case. The AIUC-1 row names candidate requirement E015 (log model activity) as unverified secondary knowledge, still labelled `mapped; primary text not verified locally`; pinning a revision and confirming E015 stay operator-owned, so AIUC-1 coverage is not claimed.
