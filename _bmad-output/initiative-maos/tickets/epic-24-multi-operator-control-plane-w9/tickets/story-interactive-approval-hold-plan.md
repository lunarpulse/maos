---
title: 'Interactive approval hold'
type: feature
ticket: 3
created: '2026-12-07'
status: draft
baseline_revision: '0f2c72a625ec743b12c127aa5f90b59099487408'
route: full
route_source: auto
risk: high
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
context: []
---

# Interactive approval hold — 24.3

## Intent

Close FR72 ([leaf](story-interactive-approval-hold.md), epic R3). On a mediated capability request, let a human decide **whether the Spirit may retry**, not perform the action on the Spirit's behalf. The first call returns the existing denial promptly. The door can resolve a pending request; it cannot mint. Only a matching retry can mint, after the human decision is durable and subject to ordinary mediation.

## Boundaries & Constraints

- Source of all three ACs: archived `planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md:60-67,96-99`, `implementation-artifacts/sprint-status.yaml:466` (paths under `_bmad-output/initiative-maos/archive-v6/`). Proposal `planning-artifacts/sprint-change-proposal-2026-11-13.md:79,97,112,213,228`: operator-side hold, no guest/WIT/SDK retry id, blocking human prompt, new error or auto-allow. No new dependency, feature, service, protocol standard or xtask gate. No change to policy deny precedence, quotas or token verification. No automatic execution/replay of an operation.
- [Epic preflight](../epic-24-multi-operator-control-plane-w9.md#creation-order-readiness-and-forecast), lines 85–91: only `after: [1]`. Consume the **verified operator identity** (owned by 24.1 plan), its per-request authorization of verb × target, denial/completion and approval provenance, and its hermetic `operator_plane_24` test target. Never substitute the boot-bound Butler principal, a machine policy actor, a constant director label or an actor supplied in a body. Pin the landed 24.1 contract before implementation; predecessor epic closure is outstanding.
- Provide 24.2 a read projection of live pending approvals (opaque stable id, safe target/intent summary, expiry, authorized `approve`/`deny` links); distinguish empty from unavailable. 24.6 may reuse the named decision-row shape, not capability-grant authority. Agree projection and verbs in parallel: no new build edge to/from 24.2 or 24.6. No inbox/watch implementation, budget overrides, Butler pick changes, ADR-062/046 amendment, or release acceptance here.

### Baseline and corrected citations (read, not executed)

| Recorded anchor | At baseline revision |
|---|---|
| `crates/maos-kernel-core/src/capability/mod.rs:221-223` | HOLDS. `:197-235` reaches the quota charge; **actual mint** is `:247-262`. The two port entry points converge at `:457-473,498-514`; verification `:342-372` independently checks current entitlement. |
| `crates/maos-bin/src/main.rs:3443`, `crates/maos-kernel-core/src/security/approval.rs` | **GONE** (`1bf300c7`, I4); no `ApprovalManager` under `crates/`. No manager to revive. |
| `wit/spirit.wit:342-347,381` | HOLDS: recall and skill error variants, not a generic grant/request-id carrier. `crates/maos-bin/src/skill_authoring.rs:125-135` maps denial to the guest. |
| Archived `xtask/kloc.toml:264` / `xtask/kernel-core-baseline.toml:514`, 20,429 / 23,000 | Superseded → `xtask/kloc.toml:1-6`: 24,000 ceiling, 23,000 alarm; `xtask/kernel-core-baseline.toml:1-9`: 29,266 **physical formatted lines**, not tokei. Integrated 22,868 tokei is prior local measurement in [23.9 plan](../../epic-23-standards-interop-w8/tickets/story-butler-mcp-execution-redesign-and-production-ac6g-proof-plan.md#measurements-s5), `:1443-1448,1486-1489` (+656 vs forecast up to +427). |
| Historical exit red (target absent) | `crates/maos-bin/tests/operator_plane_24.rs` still absent at baseline; no command rerun. 24.1 creates it. |

### Kernel forecast and placement

Read `capability/mod.rs:124-141,155-185,197-262,342-372,457-514` under `crates/maos-kernel-core/src/`. This is a synchronous issuer: its inputs are pid, **full** scope, requested token TTL, posture hash and intent class; no operation payload, guest request id, durable approval store or operator principal. `cap_policy/mod.rs:171-250` denies undeclared/forbidden scopes before approval-class evaluation. `maos-domain`'s `ports/capability.rs:17-27,65-79` already routes issuance; it does **not** supply a durable grant API. Do not implement this as an outer allowlist: a bare `PolicyDenied` no longer distinguishes an ordinary deny from a hold there.

**[INFERENCE] Not demonstrated to fit the 132 lines.** Read-based net production tokei budget, narrower placement than an in-kernel queue: optional root-bound admission hook and fail-closed setup (+12–24); exact request coordinates, incarnation binding/invalidation (+15–32); branching at the current three-line refusal, ensuring pending/decision errors never reach quota (+12–24); final deadline/admission/fence checks around quota/refund and mint (+18–38); wiring and review-driven corrections across entry points (+10–25). Total **+67…+143**, or **22,935…23,011**: upper end 11 above alarm, 989 below ceiling. Original 0…+120 leaves only 12 lines at its high end and does not account for all of those sites. No prototype, no measured delta. Keep all matching, durable state transitions and time policy in the host adapter behind mediated issuance. D-24-3-01 must be ruled before build.

This plan's **22,935…23,011** supersedes the epic preflight's **22,988** high-end estimate; **D-24-3-01 (ENVELOPE ALARM)** is the required operator ruling.

Non-kernel production tokei deltas [INFERENCE], by work item: `maos-iac` +120…250 (pending index, compare-and-set, atomic approval audit/read); `maos-domain` +20…55 (request/admission values, I4); `maos-bin` +85…180 (identity binding, lifecycle, composition and dispatch); `maos-control` +40…90 (typed verbs/validation); `maos-cli` +25…60 (commands). `maos-capability` 0…+30 if the selected deadline rule needs a mint-time check beside the token clock. Other crates forecast zero. Tests excluded; not allocations of headroom or gate measurements.

## I/O & Edge-Case Matrix

Expected outcomes below are for the recommendations; change the relevant witnesses if the operator selects another option. `id` names a server-created pending generation. Bind the complete selector, intent class, approval class, posture, Spirit instance (boot/load generation + pid) and requested authority, not just the action key. The human's `--intent` is rationale, not an assertion of guest intent. An unchanged guest cannot distinguish two otherwise identical calls: a grant authorizes a capability retry, **not** a specific external effect.

| Input / boundary | Observable outcome |
|---|---|
| First required request / repeated equivalent requests | One live id and finite deadline; existing guest denial; no token or quota debit while pending. Repetition does not extend expiry. Non-approval deny never opens a row. |
| Missing/wrong type/duplicate id or verdict, blank/oversize intent, supplied actor, unauthorized scope or verb | Reject before transition, no mint/usable grant. Bound input using the door contract; no raw request, credential, operator assertion or control characters reflected in errors, logs or inbox. Decision evidence retains the accepted intent, not auth headers. |
| Authenticated `SingleBearer` attempts approval despite a matching Cedar permit | Eligibility is owned by [24.1 principal decision D-24-1-02](story-operator-principal-and-door-authz-plan.md), not this handler. Option A recommends denial; the operator has not ruled. With the real CLI and door against a live pending id, observe a typed denial journaled under the explicitly shared actor, the request still pending, no grant and no mint on the Spirit's retry. |
| Valid approve / deny on pending id | Compare-and-set on unexpired pending generation. Exactly one durable I4 row naming verified actor, target, capability, intent and verdict; positive grant visible only after commit. Negative verdict never grants. Unknown/stale id is not success; authorization precedes existence disclosure. |
| Same pid, different load/boot, selector, class, posture, expired id or older pending generation | No transfer; no mint on that grant. Changed policy deny, pause/quarantine, context exhaustion or quota exhaustion still prevents issuance. Inspecting the row never consumes it. |
| Simultaneous approve/deny, duplicate command, concurrent retries | One decision wins, one explicit conflict; at most one consumption and one mint on the winning generation under D-24-3-02 option A. A later, genuinely new request needs its own decision. |
| Audit/storage write fails, unavailable clock, rollback, commit response lost, disconnected door caller, stopped retry | Failed transaction yields no grant; uncertain commit is not proof of rollback. Re-read durable state by id; never redeliver action, auto-restore grant or infer success. See D-24-3-03 and D-24-3-04. Pending or consumed rows survive as evidence; old instance has no authority after restart. |
| Deterministic clock just before / at / after deadline, including delay between admission and issuance | Only before deadline can a pending row resolve or an approved retry mint. Equality is expired. Reject without positive token on stale admission; TTL cannot slide forward by retry, restart or late approval. |

## Decisions — operator ruling required

| ID / question | Options and consequence | Recommendation and evidence |
|---|---|---|
| D-24-3-01 **ENVELOPE ALARM** — where does admission live? | A move state, request matching and atomic claim behind existing mediated-issuer ports into the host adapter; keep only the synchronous bounded admission/deadline bridge in kernel and require revised upper bound strictly below 23,000 before landing. B split adapter/store/door from kernel landing and reforecast the integrated remainder (neither part alone closes FR72). C explicitly raise alarm under ADR-069, retain 24,000 ceiling. | **A** first; if the bound cannot be demonstrated, return to operator for B/C, not a silent exception. Read-based high end 23,011 above. No database driver, queue, SQL, HTTP or policy parser belongs in kernel. |
| D-24-3-02 — what does one approval authorize? | A exact instance/authority tuple plus one opaque pending generation, single claim, coalesce indistinguishable retries. B same binding, reusable until deadline (many mints); C class-wide allow (different targets can borrow it). | **A**. Port inputs above lack a guest request nonce; correlate to one outstanding generation per exact tuple. Do not claim payload-level uniqueness or invent a WIT field. Reboot/unload invalidates eligibility; never bind to recycled pid alone. |
| D-24-3-03 — TTL and restart semantics? | A one fixed five-minute deadline from first observation; no extension on approve/retry; expiry gates grant redemption, not retroactive revocation of already-issued tokens. B separate finite pending and grant windows, with grant starting on approval and granted token capped to that deadline. | **A** as proposed default (not a sourced duration). Capabilities already have independent 60/300/900 s mint caps (`crates/maos-capability/src/cap_tokens/mod.rs:155-169`). Use a boot-bound monotonic deadline for authority; persist expiry metadata for display, fail closed on clock/instance uncertainty. Never compare monotonic values across boots. Both alternatives require a deadline check at the issuance linearization point. |
| D-24-3-04 — decision/claim durability and uncertain outcomes? | A transactional conditional resolution and I4 insert on the same SQLite connection, durable single-use claim before token publication; no automatic restoration even if later mint fails. B two writes with durable prepare/finalize and explicit reconciliation; incomplete state cannot mint. C best-effort audit or retry unknown effects (can grant without evidence or double mint). | **A**. `crates/maos-iac/src/adapter/transparency_log.rs:2892-2928` currently inserts only a validated decision row, not a coupled state transition. Share the validated insert **inside** the transaction; avoid nested locks. Admit/authorize before consumption. Distinguish not-consumed conflict (409) from consumed/unconfirmed outcome (500 on a door command); guest still sees ordinary denial. See 23.9 plan `:1398-1404,1428-1439`. A new explicit request/decision is safer than reviving a lost claim. |

## Tasks & Acceptance

1. Pin 24.1 identity, allowed verbs, failure envelope, door completion and exit revision. Agree pending projection with 24.2. Trace a real guest call through the issuer; start with the skill author path and set `per_capability_approval` on its declared scope (policy lookup `cap_policy/mod.rs:236-251`). Do not confuse this capability decision with admission of a skill. Retain existing direct-issuer deny behavior when no adapter is wired.
2. Add externally stored pending generation and decision/claim transitions under the ruled key and clock policy. Validate envelopes before mutation. Dispatch `maosctl approve <id> --intent "<why>"` and corresponding `deny` through 24.1's real door; do not copy `crates/maos-bin/src/operator_door.rs:897-920`'s fixed `DIRECTOR`/positive-only row. A process-local mutex or `audit.try_send` is not the commit barrier. Use bounded synchronous work, never wait in mediation for the human. Recheck lifecycle, policy, time and fences at claim/issue, preserving quota refund on failed issuance. Never expose a post-consumption failure as safely replayable.
3. Extend the one test target; three original criteria only. Use an isolated real door/CLI, real SQLite and production issuer, local identity fixture, deterministic clock/barriers and an actual mediated guest path. Observe both token count/issuance and durable state; do not infer order from wall timestamps or mere command success.

| Criterion and source | Proof layer and observable result | One-site plant required red |
|---|---|---|
| **AC1** pending with TTL; authenticated approve/deny, named intent/decision durable before mint (leaf §Requirements 1) | Adapter transaction tests + bin command + `operator_plane_24`: first denial creates one pending id with deadline; issue both commands on distinct ids, query committed I4 rows from another reader, match operator/intent/verdict; decision itself mints nothing. Hold resolution before commit, attempt retry: no token until a positive commit; force audit insert failure: no visible grant or mint. Concurrent opposing commands have one winner. | Omit the transactional decision insert while publishing the approved state. The real CLI/readback and row-before-token witness must fail on missing durable evidence, not just a status mismatch. |
| **AC2** existing denial then matching successful retry inside approved window; unchanged Spirit contract (leaf §Requirements 2, proposal decision 2) | Kernel issuer/adapter + bin guest boundary + same exit: record guest `capability-denied`, approve its exact pending id; retry the same operation/instance, observe positive issuance and successful guest operation (not a new approval from the guest). Wrong selector/actor or subsequent deny cannot redeem it; concurrent retries cannot exceed the ruled use count. No ABI/WIT diff. | Restore the unconditional `PolicyDenied` in the `RequireApproval` arm: first refusal stays correct; only the post-approval positive retry fails. |
| **AC3** expiry is denial (leaf §Requirements 3) | Clock-controlled adapter unit tests + bin exit: attempt to resolve pending at the deadline, and separately retry a positively resolved grant at deadline and after restart. Denial/no new token, no renewed old id. Advance clock between claim and issuance; distinguish a fresh pending generation from reviving the expired one. | Change the final deadline rejection from `now >= deadline` to `now > deadline`; force equality at that check, independently of earlier checks. The expiry-at-mint witness turns red. |

4. Exercise the remaining matrix with adapter faults, crash/reopen and controlled interleavings (including cancellation before/after commit and after claim). Check the schema-wide `approval_log_is_distinct_table` consumer in `crates/maos-iac/tests/support/transparency_log_unit.rs`, existing quota/approval refusal in `crates/maos-kernel-core/tests/issuance_quota_window_17_9.rs:550`, guest error mapping, capability/CLI and table-roster consumers on the integrated revision. Preserve unrelated deny/allow behavior. Update each real affected witness without weakening it.

## Review gate

A **non-Claude** reviewer must independently trace from an actual Spirit retry and authenticated CLI resolution through the SQLite commit to every reachable mint entry point. Verify exact authority/instance binding despite no WIT request id, pending vs grant TTL, decision authenticity, atomicity and consume-before-publication, uncertain commit/no replay, same-clock equality and pause/deny/expiry during slow admission. Inspect red witnesses and rollback behavior; reject a fake adapter-only journey, post-hoc audit, actor supplied by CLI, or a silent kernel alarm crossing. Record exact revision, findings and limits; local review is not release approval.

## Verification

Implementation owner: use a green baseline on the combined tree, run `cargo test -p maos-bin --test operator_plane_24` plus the scoped adapter, kernel, CLI and schema consumers. Run each one-site plant alone against its named witness, confirm branch reached and intended assertion fails, restore by hash, rerun green. Record green/timeout/structural evidence separately; coordinate compilation and timing tests with the build owner. No new exit target or xtask gate.

At landing run `check-kernel-baseline --json` and `kloc-check --json`, compare integrated before/after tokei, re-pin exact formatted kernel with `scripts/repin.py --apply --story 24-3`, verify both gates and record the **HISTORY row** (before → after, delta, reason, story) in the same landing commit message, the current pin history convention (`scripts/repin.py:4-21`). Reforecast before reaching the alarm; a ceiling change requires a separate operator decision. Recheck affected production/stripped binary size against the integrated 48,836,277-byte limit at landing; this is not the separate 23.5 listener spike or hosted proof. No new release claim.

## Implementation Notes

Draft only. No implementation, prototype, gate, test, fresh tokei, independent review or plant result. The remaining blockers are the 24.1 contract and operator rulings, including the projected alarm crossing. The retrospective's accepted local evidence does not settle Epic 23 closure, exact-landing review, hosted legs or release.

## Plan Change Log

- 2026-12-07 — Created baseline draft for FR72 from original AC1–AC3; corrected dead manager and old budget anchors, identified the missing durable seam and surfaced the alarm risk.
