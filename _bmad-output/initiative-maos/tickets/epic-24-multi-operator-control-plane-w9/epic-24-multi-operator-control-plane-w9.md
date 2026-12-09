---
type: epic
title: "Multi-Operator Control Plane (W9)"
parent: initiative-maos
covers: [R2]
sources: ["_bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md", "_bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml", "_bmad-output/initiative-maos/archive-v6/planning-artifacts/sprint-change-proposal-2026-11-13.md"]
companions: []
after: [epic-23-standards-interop-w8]
risk: high
status: done
---

# Multi-Operator Control Plane (W9)

## Description
Third Enterprise-Fit lane epic. A named operator and a policy decision on every door command; one inbox; approvals that wait for a human; budgets; automatic containment. Created by correct-course 2026-11-13 (SCP 2026-11-13, operator-approved). Six stories keep their original keys; the archived tracker is frozen history.

## Outcome
Every mutating door command names an operator and passes an operator-policy decision; pending decisions surface in one inbox; approvals hold for a human; budgets and containment act as policy.

## Requirements
- R1 (parent R2; v6 24-1-operator-principal-and-door-authz): Operator principal and door authorization — closes FR70, NFR-Ops-13, RELEASE-HOLDS v2.2 row 2.
- R2 (parent R2; v6 24-2-needs-you-inbox): The needs-you inbox — closes FR71 (inbox).
- R3 (parent R2; v6 24-3-interactive-approval-hold): Interactive approval hold — closes FR72.
- R4 (parent R2; v6 24-4-policy-driven-containment): Policy-driven containment — closes FR74.
- R5 (parent R2; v6 24-5-per-spirit-pdp-subjects): Per-Spirit PDP subjects — closes runbook docs/runbooks/ent-1-enterprise-daemon-posture.md:181 ("PDP subject granularity is per-posture").
- R6 (parent R2; v6 24-6-budgets-as-policy): Budgets as policy — closes FR73, NFR-Cost-2.

## Constraints
- Epic 23 closed and the Epic 23 retrospective preflights this epic (lane rule 6).
- 24.1 comes first: it creates the exit target and the operator principal; 24.3 AC1 and 24.6 AC2 write approval rows that name an operator.
- 24.6 reads spend from cost frames produced by 27.2 (reasoning-model adapter S2).
- Decision 2 (SCP 2026-11-13 §3): interactive approval is built with no Spirit-contract change; the Spirit keeps receiving capability-denied and succeeds on retry once approved. The unused auto-allow path is removed inside 21-10a I4 work.
- ADR-062 amendment: 22-4, 24.1. ADR-046 amendment: 24.6, 26.3.
- Lane rules (SCP 2026-11-13 §4): adapters stay outside the kernel behind existing ports (24.3 is the only kernel-touching story); no new xtask gate; one hermetic exit per epic; each external standard pinned by version and re-read; a control is wired or labelled; each epic preflighted at the previous retrospective.
- Confidence rules 1–11 of the Epic 21 file bind and are not repeated.
- Kernel-Δ: 24.3 only, forecast 0…+120 tokei [INFERENCE]; every other story forecast 0; measured at landing.

## Done when
- Each story's original acceptance criteria hold with independent review and recorded limits.
- `cargo test -p maos-bin --test operator_plane_24` passes. Created by 24.1 AC1 and extended by each later Epic 24 story; red at 1a57035e (no such target).
- The epic retrospective is held as a refinement session that preflights the next epic; it is not implied by story completion.

## Boundaries
Closes: FR70 and NFR-Ops-13, FR71, FR72, FR74, FR73 and NFR-Cost-2; runbook ent-1-enterprise-daemon-posture.md:181 (PDP subject granularity per posture); RELEASE-HOLDS v2.2 Reza claim-boundary row 2 → 24.1. The migration changes records only; archived inputs are frozen evidence, not dispatch authority.

## References
- parent — _bmad-output/initiative-maos/initiative-maos.md, Requirements R2
- source — _bmad-output/initiative-maos/archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md, Stories and Dependencies
- tracker — _bmad-output/initiative-maos/archive-v6/implementation-artifacts/sprint-status.yaml, epic-24
- proposal — _bmad-output/initiative-maos/archive-v6/planning-artifacts/sprint-change-proposal-2026-11-13.md, §3–§6

## Notes
- Unknown: Epic not started. Before refinement completes, the create/refine step must re-measure every cite recorded at HEAD 1a57035e against the current base and may tighten, not add uncited, criteria.
- Decision: ticket risk is mapped from the original size (L→high, M→medium, S–M→low); it is a migration assessment, not a source ruling.

## Preflight (2026-12-07, from the Epic 23 retrospective)

**Gate and evidence.** This is the lane-rule-6 preflight, not an Epic 23 closure or a release approval. The Epic 23 closure notes still identify its exit at the operator-chosen landing, Epic 22 formal/release gates and the retrospective as outstanding (`tickets/epic-23-standards-interop-w8/epic-23-standards-interop-w8.md:68-75`). Its integrated candidate is local and unmerged. Stories 23.1, 23.3–23.7 and 23.9 are done under the 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred. Do not dispatch 24.1 until Epic 23's closure gate is actually satisfied. No push, merge, tag or release is implied. The Epic 23 retrospective carry list was not present when this preflight was drafted; the lessons below are derived from its closure notes and 23.9 plan, not attributed to a completed retrospective.

### Re-measurement of the recorded 1a57035e cites

The table checks the claims and code anchors recorded in this epic and all six story leaves, not a fresh execution of the historical commands. Paths are relative to the repository root. A moved line does not by itself prove the whole original behavior; story plans must re-measure at their own base.

| Recorded claim / anchor | Current tree | Result |
|---|---|---|
| 24.1 shared bearer constant-time comparison, `crates/maos-control/src/lib.rs:1064` | `crates/maos-control/src/lib.rs:1255` | **MOVED** |
| 24.1 loopback-only refusal, `crates/maos-control/src/lib.rs:697` | `crates/maos-control/src/lib.rs:888-891` | **MOVED** |
| 24.1 v2.2 row 2, `RELEASE-HOLDS.md:76` | `RELEASE-HOLDS.md:82`, still open and assigned to 24.1 | **MOVED** |
| 24.2 sole halt route, `crates/maos-control/src/lib.rs:1247` | resolve route at `crates/maos-control/src/lib.rs:1508`; `maosctl halt list` reads recent log entries, not a live halt endpoint (`crates/maos-cli/src/cli.rs:77,848-850`) | **MOVED** |
| 24.3 RequireApproval → PolicyDenied, `crates/maos-kernel-core/src/capability/mod.rs:221-223` | same lines | **HOLDS** |
| 24.3 auto-allow `ApprovalManager`, `crates/maos-bin/src/main.rs:3443` and `crates/maos-kernel-core/src/security/approval.rs` | deleted by 21-10 I4; neither manager nor old file remains | **GONE** |
| 24.4 notification-only Observer, `spirits/observer/src/lib.rs:370-383` | same lines and conversion at `:396-405` | **HOLDS** |
| 24.5 request `principal_attributes`, `crates/maos-domain/src/ports/policy_decision.rs:112` | same line | **HOLDS** |
| 24.5 attributes not modeled into Cedar, `crates/maos-pdp/src/adapter.rs:75-76` | same lines; `Context::empty()` at `:87` | **HOLDS** |
| Epic / 24.5 per-posture subject limit, `docs/runbooks/ent-1-enterprise-daemon-posture.md:181` | `docs/runbooks/ent-1-enterprise-daemon-posture.md:274` | **MOVED** |
| 24.6 `PolicyTable::update`, `crates/maos-kernel-core/src/capability/cap_policy/mod.rs:251` | `crates/maos-kernel-core/src/capability/cap_policy/mod.rs:283-285` | **MOVED** |
| 24.6 `per_spirit_capability_deny`, `crates/maos-kernel-core/src/capability/cap_policy/mod.rs:42` | same line | **HOLDS** |
| 24.6 deny read, `crates/maos-kernel-core/src/capability/cap_policy/mod.rs:141-144` | `crates/maos-kernel-core/src/capability/cap_policy/mod.rs:171-181` | **MOVED** |
| Epic / 24.1 `crates/maos-bin/tests/operator_plane_24.rs` absent at 1a57035e | target file remains absent; no cargo command was run for this preflight | **HOLDS** |

The 2026-11-30 remeasurements in the leaves are historical: the bearer, loopback, halt, hold row and runbook lines have moved again. The archived epic supplies all six stories' ACs and dependencies (`archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md:42-100`); no separate archived 24-1…24-6 story files were found under either archived implementation or planning artifacts. The original proposal's decision 2 and lane rules remain binding (`archive-v6/planning-artifacts/sprint-change-proposal-2026-11-13.md:79,95-97,213-234`); Epic 21's retrospective is the lane-rule precedent (`archive-v6/implementation-artifacts/epic-21-retro-2026-11-23.md`), and the previous preflight is `archive-v6/planning-artifacts/epic-23-preflight-2026-11-24.md`.

### Creation order, readiness and forecast

**Graph, not an added gate.** Exact story `after` edges are 24.1 → each of 24.2, 24.3, 24.4 and 24.5; 24.1 and 27.2 → 24.6. The epic itself follows Epic 23. 27.2 is done under the 2026-11-21 local-evidence ruling (`archive-v6/implementation-artifacts/27-2-provider-usage-fixes.md:2-3,101`), not proof that budgets are implemented. Create 24.1 first. The other five creators may investigate and draft in parallel with 24.1, but must not treat their `after` edges as satisfied or land integration against a guessed principal contract. Recommend creating 24.3 and 24.6 next to expose the approval/accounting risks, then 24.2, 24.4 and 24.5; their development can overlap after the shared contract is settled.

**24.1 — principal and door authorization.** First create the exit target and settle a verified operator identity type, assertion validation, single-bearer identity, verb/target mapping and provenance carried through completion and approval rows. Its contract must distinguish an authenticated human operator from a policy actor and from the Butler's boot-bound principal; provide it to 24.2 for authenticated reads/decision links, 24.3 and 24.6 for named approval/override rows, 24.4 for `policy:<rule>` attribution, and 24.5 for authenticated attributes in context. The Cedar deny must precede submit, journal a typed 403, and also cover the two one-shots. Forecast kernel **0**: door and identity composition are outside the kernel; likely `maos-control`, `maos-bin`, `maos-cli`, `maos-domain`, `maos-pdp` and existing SSO, audit and one-shot composition. Reuse existing Cedar and SSO dependencies; no new dependency or feature is justified yet.

**24.2 — needs-you inbox.** After 24.1, aggregate live pending halts, skills, re-pins, approvals and budget halts with their actual decision verbs; polling `--watch` must not convert an unavailable source into an empty list. The 24.3 and 24.6 producers may be developed in parallel: their row and verb contracts need agreement, but no 24.3 → 24.2 or 24.6 → 24.2 edge is recorded. Use 24.1's identity for door access, not a new principal definition. Forecast kernel **0**; likely `maos-control`, `maos-bin`, `maos-cli`, existing audit/store interfaces; no new dependency/feature anticipated.

**24.3 — interactive approval.** After 24.1, persist a TTL-bound pending request; resolve it with the authenticated operator and intent, durably record the decision before mint, deny on expiry, and preserve the existing Spirit `capability-denied` and retry contract (`wit/spirit.wit:347,381`). The present mediation path immediately returns `PolicyDenied` on `RequireApproval` before quota and mint (`crates/maos-kernel-core/src/capability/mod.rs:197-235`); the removed auto-allow manager is not a reusable implementation. Use 24.1's principal and audit contract, and agree pending-row and verb shape with 24.2. Revised forecast kernel **+67…+143 tokei [INFERENCE]**, contingent on the draft plan's seam and durable queue and decision logic outside kernel; likely `maos-kernel-core`, `maos-capability`, `maos-domain`, `maos-bin`, `maos-control`, `maos-cli` and existing audit storage. No new dependency/feature is justified yet.

**24.4 — policy containment.** After 24.1, consume a real Observer signal, apply a rule file and threshold, and submit the chosen pause/posture/revoke/unload command as `policy:<rule>`; no rule means no action and a drift fixture must stop the Spirit within one reconcile interval. A machine policy actor is not an authenticated person: use 24.1's actor/provenance contract without impersonating one. Forecast kernel **0**: compose existing commands outside it; likely `maos-bin`, `maos-control`, Observer integration and policy/config parsing, with `maos-domain` only if the actor contract requires it. No new dependency/feature anticipated.

**24.5 — per-Spirit PDP subjects.** After 24.1, pass the originating Spirit identity and the authenticated operator's attributes separately to the governed collective operation. The adapter already constructs a `Spirit` principal from `spirit_pid`, but the daemon supplies its control-Spirit pid and Cedar context is empty (`crates/maos-pdp/src/adapter.rs:68-87`; runbook `:274`); simply changing the adapter's label cannot fix provenance. Use 24.1's principal attributes contract, not the Butler boot principal as a substitute. Forecast kernel **0**, conditional on originating identity being available at the existing non-kernel composition boundary; likely `maos-bin`, `maos-domain`, `maos-pdp` and collective runtime. If the real operation cannot carry that identity without a kernel change, stop and seek an explicit lane-rule ruling rather than claim the forecast held. No new dependency/feature anticipated.

**24.6 — budgets.** After both 24.1 and 27.2, reconcile priced cost frames per Spirit, install a per-Spirit inference deny and halt on breach, and require the 24.1 operator and an approval row for an override; state and test the actual overshoot bound. 27.2 fixes provider usage, including Gemini thinking tokens, but does not supply a money field or guarantee complete durable accounting. Frames carry raw input/output quantities, PID, provider, model and timestamp (`crates/maos-domain/src/cost.rs:86-111`), generated from provider usage (`crates/maos-kernel-core/src/inference/mod.rs:444-480`); pricing is read-time and Worker CLI egress spend is excluded (`crates/maos-cli/src/subcommands.rs:5549-5560,5696`). Forecast kernel **0** using existing policy-table and audit interfaces; likely `maos-bin`, `maos-control`, `maos-cli`, `maos-audit` and policy/config code. Use a concurrent-safe update rather than losing another writer's policy (`crates/maos-kernel-core/src/capability/cap_policy/mod.rs:283-295`); reconcile the original AC's named `update()` with this requirement in a D-row. No new dependency/feature anticipated.

**Kernel budget.** The integrated measurement is 22,868 tokei, alarm 23,000 and ceiling 24,000; 132 lines remain to the alarm and 1,132 to the ceiling. The historical 0…+120 forecast implied a high end of 22,988; the draft 24.3 plan revises this to **+67…+143, or 22,935…23,011**, crossing the alarm by 11 lines at the high end. D-24-3-01 **ENVELOPE ALARM** requires an operator ruling; the forecast does not establish that implementation can fit below the alarm. This is an estimate, not measured code or permission to spend the margin. The 23.9 implementation actually added 656 against its +226…+427 forecast; the operator accepted that delta and domain +435 (D-23-9-47 A, `tickets/epic-23-standards-interop-w8/tickets/story-butler-mcp-execution-redesign-and-production-ac6g-proof-plan.md:1443-1448,1486-1489`). At landing measure again. If the implementation cannot stay under the alarm, obtain an explicit operator ruling on the measured increase, revised forecast and remaining ceiling before proceeding; if it exceeds the ceiling or needs a different kernel-touching story, obtain a separate ceiling/lane-rule decision. Do not quietly change either limit or present the forecast as a guarantee.

**Draft creation outcomes.** The six plans contain 29 D-rows needing operator rulings before any story becomes `ready-for-dev`; address 24.3's alarm D-row and 24.1's offline-trust and validity D-rows first.

- 24.1: [operator principal and door authorization plan](tickets/story-operator-principal-and-door-authz-plan.md) — 7 D-rows.
- 24.2: [needs-you inbox plan](tickets/story-needs-you-inbox-plan.md) — 4 D-rows.
- 24.3: [interactive approval hold plan](tickets/story-interactive-approval-hold-plan.md) — 4 D-rows.
- 24.4: [policy-driven containment plan](tickets/story-policy-driven-containment-plan.md) — 5 D-rows.
- 24.5: [per-Spirit PDP subjects plan](tickets/story-per-spirit-pdp-subjects-plan.md) — 3 D-rows.
- 24.6: [budgets as policy plan](tickets/story-budgets-as-policy-plan.md) — 6 D-rows.

**Closure (2026-12-09):** 24.1, 24.2, 24.3, 24.4, 24.5 and 24.6 and the epic are `done`, with residuals carried in the [retrospective register](epic-24-multi-operator-control-plane-w9-retrospective.md#per-story-residual-register). Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred. Operator delegated the done decision on 2026-12-09 after a subagent risk check (24.1/24.2 done-ok; 24.3-24.6 done-with-recorded-residuals; no must-fix).

### Decisions to surface in story creation

These are proposals for operator-ratified story D-rows, not new rulings or acceptance criteria.

| Story / question | Options | Recommendation |
|---|---|---|
| 24.1: door identity and assertion | A validate each assertion with existing SSO and bind the verified principal through submit, with a clearly labelled single-bearer operator when SSO is off; B trust a caller-provided identity; C reuse a process-wide asserted identity | **A**; B/C do not establish the requested operator axis. Define failure, expiry and deny auditing, and retain loopback protection. |
| 24.1: Butler principal and ordering | A authorize operator × verb × target before submit while preserving Butler boot principal as a separate axis and preserving existing typed failures; B replace `principal_unbound` with operator identity; C run Butler action before authorization | **A**; 409 `principal_unbound` and `butler_not_found` precede writes (`crates/maos-bin/src/operator_door.rs:2454-2483`). Specify precedence between 403 and existing 404/409 without collapsing their meanings. |
| 24.1 / 24.3: consumed decisions and audit | A preserve 23.9's admission-before-consumption and its distinction between not-consumed 409 and consumed/unknown 500; B automatically retry or restore a consumed decision; C map all errors to a generic denial | **A**; the 23.9 plan records the precise door codes at `tickets/epic-23-standards-interop-w8/tickets/story-butler-mcp-execution-redesign-and-production-ac6g-proof-plan.md:1434-1439`. Approval admission must not replay a remote write or claim an unknown outcome was not sent. |
| 24.3: approval grant binding and expiry | A bind a durable, expiring grant to exact Spirit, scope, intent and request identity, consume or reuse only as explicitly ruled, and fail closed on write/clock failure; B a broad class-wide allow; C blocking the Spirit or adding a WIT error | **A**, with the single-use versus bounded-window reuse and crash/restart atomicity explicitly decided; C violates decision 2 and B risks privilege widening. Confirm decision row precedes mint even under concurrency. |
| 24.2: incomplete sources | A return source-specific unavailable/error status and preserve other sources; B show empty for a failed source; C fail the entire inbox | **A**; agree stable IDs and decision verbs with 24.3/24.6, and poll without inventing live halt state. |
| 24.4: policy authority | A explicit `policy:<rule>` actor authorized for a bounded action/target and journaled separately from humans; B impersonate the operator who installed the rule; C bypass authorization | **A**; decide threshold, deduplication, stale signals and reconcile interval, without granting rule files unrestricted authority. |
| 24.5: subject and context | A originate a verified Spirit identity at the collective entry and separately map authenticated operator attributes to Cedar context, preserving the existing posture and fail-closed behavior; B continue using the daemon control pid; C use the operator as the Spirit subject | **A**, after proving provenance at the actual daemon call path; B retains the runbook limit and C conflates axes. The 23.6 posture line deliberately does **not** list A2A: it is Host-file configured, not a posture variable (`docs/runbooks/ent-1-enterprise-daemon-posture.md:287-295`). |
| 24.6: accounting completeness and price | A use priced raw frames with explicit window, provider/model prices, boot/PID identity, missing-price and incomplete-frame failure behavior; B sum tokens as money; C silently count missing/invalid frames as zero | **A**; 27.2's provider counters are necessary but not sufficient. Decide whether the desired enforcement can honestly be bounded when frame insertion/serialization is not guaranteed (`crates/maos-kernel-core/src/inference/mod.rs:472-480`) and Worker CLI spend is excluded; if not, seek an operator ruling rather than promise a bound. |
| 24.6: concurrent deny and overshoot | A use the existing retry-safe policy mutation and preserve other deny sources, with a bound derived from reconcile interval and bounded concurrent in-flight spend; B blind snapshot `update()`; C state an unmeasured bound | **A**, subject to a ruling reconciling AC1's literal `update()` wording with `mutate()`'s RCU semantics; decide grant/override lifetime, restart recovery and halt durability. No finite bound is justified without bounded request cost and concurrency. |

### Epic 23 lessons binding this work

- Budget from the integrated tree, not a forecast or an individual branch. The 23.9 +656 kernel result exceeded its upper forecast and required D-23-9-47 A; the local integrated measurement is not an exact-landing measurement. Preserve the 23,000 alarm and 24,000 ceiling, and remeasure every story at landing.
- Define effect and audit ordering, concurrency and cancellation before writing a plan. The 23.9 implementation separates inspection from consuming the exact notification; a committed decision can be consumed even when a later send is not dispatched or its outcome is unknown. A dropped socket cannot undo a remote effect (`story-butler-mcp-execution-redesign-and-production-ac6g-proof-plan.md:1398-1404,1428-1439`). Exercise negative and race witnesses, not only a successful local path.
- Keep local, hosted, independent review and release evidence distinct. The integrated exit is local; do not convert the local-evidence ruling into hosted, macOS, paid interoperability, tag, exact-landing review or release evidence. Keep configured controls wired or visibly labelled, including the existing posture/A2A visibility boundary.
- Preserve the Spirit contract and trust boundaries: a per-request operator, a Spirit subject, the Butler boot principal, and a policy actor are different identities. Existing authority and fail-closed error semantics must survive composition. Pin and re-read any external standard actually used by a story; no external standard or dependency is newly selected by this preflight.

### Risks and hermetic exit sketch

Risks needing explicit ownership in story plans: stale line citations and stale claims; incomplete SSO/one-shot coverage; authz ordering that masks Butler outcomes or leaks existence; approval replay, double mint, TTL/restart races and audit failure; policy updates that overwrite concurrent denies; unverified source identity on collective operations; missing prices, missing frames, PID reuse and unbounded in-flight budget overshoot; no-rule containment or reconciliation failure mistaken for success; incomplete inbox sources mistaken for empty; and an integrated kernel delta over forecast. Preserve `ADR-062` amendment ownership in 24.1 and `ADR-046` in 24.6.

One hermetic session, `cargo test -p maos-bin --test operator_plane_24`, is created by 24.1 and extended by every later story, without a new xtask gate. It should start the real local door and CLI with isolated temporary storage, deterministic clock/pricing and local identity/enterprise fixtures; no hosted service or paid credential. In that session observe: verified SSO and labelled bearer identities, allowed and typed-denied operator × verb × target with completion/journal/approval evidence and both protected one-shots; all five inbox classes with decision verbs, watch polling and source failure; pending approval, intent/operator row before mint, denied Spirit retry then approved retry, expiry, and a concurrent/restart or audit-failure negative; rule/no-rule drift containment within one interval and `policy:<rule>` attribution; two originating Spirits under the same posture producing distinguishable PDP decisions with principal context; and priced 27.2-shaped frames causing per-Spirit deny and halt, authorized override with row, concurrent policy preservation and a measured overshoot bound. Also assert existing Butler no-consume/consumed door distinctions and no duplicate remote effect where the new authorization crosses that path. These fixture observations prove the integrated local path, not hosted interoperability or release readiness.

## Build policy (adopted 2026-12-08)

- Reviews follow operator decision 5: one different-family review, at most two correction rounds, then record survivors as residuals. Blocking classes only: unauthorised effect or read; durable row naming the wrong actor or no actor; credential or assertion reaching a response, log or row; fail-open on unknown state; effect duplicated or lost without typed evidence.
- Use one mutation plant per AC plus named extras for authorization, durability and secret branches, in one batch per story. Run focused verification per round and one full suite per story against a pinned known-red list.
- Use two lanes with separate worktrees and target directories. Mark `built` after round-1 fixes; collect `done` signatures on one sheet per epic.
- Evidence is local; CI is deferred to release.
