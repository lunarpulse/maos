---
title: 'Policy-driven containment'
type: feature
ticket: 4
created: '2026-12-07'
status: ready-for-dev
baseline_revision: '0f2c72a625ec743b12c127aa5f90b59099487408'
route: full
route_source: auto
risk: medium
review: ''
review_source: ''
lenses_ran: []
review_loop_iteration: 0
context: []
---

# Policy-driven containment

## Intent

Turn a real Observer signal into a journaled door command **only** when an operator-installed rule authorizes that signal, threshold, action and target. The Observer reports; the Host enforces. An operator inspecting the result must be able to distinguish a policy action from their own command and a stopped Spirit from a requested stop.

## Boundaries & Constraints

- [Story 24.4](story-policy-driven-containment.md), AC1–AC3; [epic](../epic-24-multi-operator-control-plane-w9.md), R4 and preflight lines 85–93, 112. Frozen evidence under `_bmad-output/initiative-maos/archive-v6/`: `planning-artifacts/prd/functional-requirements.md:121` (FR74), `planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md:69-76,94-100` (original three ACs and dependencies), `implementation-artifacts/sprint-status.yaml:467` (backlog, not dispatch authority). Live entry `tickets.toml:49-60`: id 4, after 1, medium. Epic 23's retrospective did **not** accept its landing; dispatch remains subject to the 24.1 dependency.
- Consume the verified operator identity and actor/provenance contract **owned by 24.1 plan**: in-process policy admission must be distinct from authenticated humans, single-bearer identity and the boot-bound Butler. Pin the landed envelope, authorization call and completion/journal linkage before implementing. Do not expose a public request field that can select a policy identity. Consume the single exit target created by 24.1. Provide later stories/integration with a policy-attributed command witness and reusable no-action contrast in that target; no new `after` edge, inbox row, approval flow or budget mechanism.
- No new kernel mediation, WIT contract, privilege for Observer, remote listener, feature, dependency or xtask gate. This is containment, not arbitrary command scripting. The four action families are not interchangeable: a posture change or one revoked token alone does not prove a stopped Spirit.

### Measured anchors (at baseline, not implementation evidence)

| Earlier cite or claim | Current anchor and consequence |
|---|---|
| `spirits/observer/src/lib.rs:370-383` at `1a57035e`; leaf's November note attributes conversion to those lines | Kind and notification **description hold**; concrete surface `:385-394`, conversion **`:370-383` → `:396-410`** (preflight `:396-405` stops at the constructor call). The notification omits `anomaly_kind`; do not recover it by parsing summary text. No cited Observer behavior is gone. |
| Real signal at the Host | `spirits/observer/src/lib.rs:565-599,718-775`: live hook, per-episode pre-halt warning, subject, confidence and kind. `:454-461`: typed anomaly activity has neither sequence nor generation. `crates/maos-bin/src/main.rs:859-871`: shared constructor installs a sink but **no watches**. `crates/maos-bin/src/hook_pump.rs:1632-1641`: output uses lossy `try_send`; a terminal line is not a reliable enforcement input. |
| Existing effectors | `crates/maos-bin/src/operator_door.rs:970-998,1064,1194-1196,1384-1411,2496-2531`: pause/unload are scheduler transitions, posture checks its ceiling, revoke takes a token ID (not a Spirit name). `:1123-1127`: effect precedes success journaling. `:3350-3374`: accepted task can outlive its waiter. `:3387-3412`: live status exposes PID, boot nonce and lifecycle. |
| Exit absent at historical base | `crates/maos-bin/tests/operator_plane_24.rs` still absent by file inspection. `crates/maos-bin/tests/observer_live_17_4.rs:276,372` exercise production Observer delivery, not policy containment. |

## Decisions (ruled)

| ID / question | Options and recommendation | Evidence and consequence |
|---|---|---|
| D-24-4-01 — Who may command what? | **A (recommend):** Host-minted `policy:<rule>` through 24.1 authorization, exact verb, observed subject and current incarnation; B impersonate the installing human; C trusted reconciler bypass. | FR74 and preflight authority row. B misattributes; C skips the decision. Under A, bind posture to a named non-escalating destination, revoke to one rule-pinned token with proven ownership by that incarnation; unknown/unprovable binding refuses. Check identity at execution under the same serialization as target replacement, not just when queuing. **RULED 2026-12-07: A — Host-minted `policy:<rule>` through 24.1 authorization, exact verb, observed subject and current incarnation.** |
| D-24-4-02 — Which configuration matches? | **A (recommend):** explicit operator-controlled boot-loaded TOML with unique bounded rule IDs, exact source/kind/subject, finite inclusive minimum confidence in `[0,1]`, one typed action; reject ambiguous overlaps and malformed configured files before enabling policy. Omitted config disables. B ordered first-match with hot reload and snapshots. | Observer supplies finite-range confidence, not a portable raw drift threshold. Keep watch parameters (tag, direction, band, scalar threshold) distinct from rule confidence. A label is selected from installed rules, never from observation text; no multiple actions for one match. B needs precedence and generation rules. Existing bin depends on observer, serde and toml (`crates/maos-bin/Cargo.toml:102,108-112`). **RULED 2026-12-07: A — explicit operator-controlled boot-loaded TOML with unique bounded rule IDs, exact source/kind/subject, finite inclusive minimum confidence in `[0,1]`, one typed action.** |
| D-24-4-03 — How does a production observation reach rules? | **A (recommend):** configure actual watches at the shared Observer constructor and fork typed observations into Host intake **before** lossy rendering; attach trusted producer/subject incarnation, sequence and monotonic receipt time at source, without parsing prose. B journal typed observations at emission, consume via a durable cursor. | Live activity has kind but no incident key; stdout and generic `AnomalyFlagged` alone are insufficient. Include the typed structural classification path where configured; a test-only `classify_signal` call is not a production producer. Preserve notification behavior when policy is absent. Bound intake and report overflow/unavailable as degraded, never as no matches or a successful stop. B trades durability for additional writes and recovery complexity. **RULED 2026-12-07: A — configure actual watches at the shared Observer constructor and fork typed observations into Host intake before lossy rendering.** |
| D-24-4-04 — What is one interval, and when is a signal stale? | **A (recommend):** configure a positive monotonic deadline interval (default 1 s); wake on intake, finish by observation time + interval, reject events older than the interval, from another boot/incarnation or with invalid time. B poll once per interval with a separately budgeted service margin inside the interval. | AC3 measures **effect**, not enqueue. Poll-only at the deadline leaves no time for work. Under A exercise just-after-tick arrival; at exactly the deadline a landed effect counts, a still-pending command does not. Stale/drop/deadline failures are visible, not evidence the bound held. **RULED 2026-12-07: A — configure a positive monotonic deadline interval (default 1 s); wake on intake, finish by observation time + interval.** |
| D-24-4-05 — How are duplicate work and uncertain outcomes handled? | **A (recommend):** durable unique admission keyed by rule generation, trusted observation identity and target boot; claim before submit, correlate terminal result, fail closed if claim fails; suppress duplicate/concurrent delivery, quarantine an interrupted or ambiguous claim (no automatic replay). B rely on idempotent effectors and retry until terminal. | Door runs after waiter loss and revoke-already-done conflicts. A can miss an action on crash between claim and submit: report unresolved, never completed; fresh non-stale episodes can act. B risks acting twice and cannot repair audit loss by resubmission. Keep pre-admission evidence separate from post-effect completion, including on restart. **RULED 2026-12-07: A — durable unique admission keyed by rule generation, trusted observation identity and target boot.** |

## I/O & Edge-Case Matrix

These witnesses implement the ruled options. They are negatives for AC1–AC3, not extra ACs.

| Input / fault | Observable result and witness |
|---|---|
| Valid rule for each verb; confidence below, equal, above minimum | Typed matcher skips below; equality matches. Door adapter checks exact target, posture or bound token, policy principal and correlated terminal journal; query real lifecycle/posture/token effect. A different Spirit, token or generation remains unchanged. |
| Absent config / empty rules / valid rules for other source, subject or kind | Observer still reports the same event; zero policy submissions, effect and completion rows; fixture Spirit remains Running. Configured but unreadable/invalid is a configuration failure, not the absent case. |
| Duplicate ID, overlap, malformed envelope, unknown verb/field, invalid confidence, forged source or payload claiming `policy:…` | Reject before command; validated Host source metadata wins over payload. Bad summary containing command-like text or a secret sentinel must neither select a verb/target nor appear in command provenance or error/audit output. Inspect all command-facing fields, not just status code. |
| Reused PID/name, unowned token, upward posture, denied action, stale signal | No submit for policy denials or stale binding; preserve specific door refusal if execution rejects after admission. Never broaden revoke to all grants. |
| Duplicate concurrent delivery / two ticks / restart / replacement during admission | At most one claim and effect per admitted event; no command to successor. A fresh episode may act again. Race witness synchronizes after identity lookup and before effect. |
| Cancellation on either side of submit; admission store or completion journal fails | Failure before admission: no effect. After dispatch: inspect by correlated ID, do not synthesize success or retry on timeout. Landed effect plus missing completion is reported as incomplete, not as no effect. Restart must not blindly resubmit. |
| Real drift on watched scalar just after tick; healthy delivery vs saturated queue | Observe Running before input and Paused by the first deadline under healthy conditions. On loss, lateness or actuator failure expose degraded/failed outcome, not a green timing witness. Do not cross the independent kernel halt threshold in this fixture. |

## Tasks & Acceptance

1. Pin 24.1's landed contract and operator rulings; bind read-only Host config and typed policy actor outside the kernel. Feed the same pre-halt drift through production hook/watched Observer in the enabled and disabled cases. Bind source metadata at trusted delivery (namespace filtering alone is not authorization).
2. Wire typed rules, bounded intake, time and dedup admission to the existing authorized command path. Persist operation correlation across cancellation, distinguish terminal states and verify actual effect; retain per-command error semantics. Run the matrix against the parser, adapter and bin; never substitute fabricated anomaly JSON or a direct scheduler invocation for the exit.
3. Extend **one** `cargo test -p maos-bin --test operator_plane_24` session with temp Host config/store, isolated identities, real daemon/door and CLI; control the clock/tick and observe completion without a sleep-based grace interval. Original ACs and discriminating single-site plants:

| AC | Proof layer and observable result | One-site plant that must turn the named witness red |
|---|---|---|
| **AC1** Rule maps signal and threshold to pause, posture, revoke or unload; submit as `policy:<rule>`. | Unit boundary table; production command adapter for all four variants with separate targets/tokens and bounded effects; bin exit verifies actual decision, correlated journal and outcome for the configured pause actor rather than the installer. | Replace policy actor at submission with a human actor: same eligible event cannot yield the expected machine-attributed journal row. |
| **AC2** No rule, no action. | Adapter and bin exit deliver the *same genuine eligible drift* under no containment rules; keep Observer watch active independently. Inspect submission counter/ledger, journal and live status through a full interval: no policy command, Spirit Running. Repeat with nonmatching rule. | Replace no-match return with submission of a pause for the observed target; assert attempted submissions even if 24.1 later denies it. |
| **AC3** Drift fixture with rule stops the Spirit within one reconcile interval. | Bin exit starts a Running fixture Spirit, emits an in-band scalar at a known monotonic time via the live hook, obtains the Observer anomaly, then reads live `Paused` for the same boot by the deadline; control Spirit stays Running. Journal-only completion cannot pass. | Delay eligible dispatch by one additional full interval: original first-deadline state assertion fails without waiting a second tick. |

## Implementation order (slices)

- **S1 — Rule and identity contract:** own Host configuration and matching in `crates/maos-bin/src/main.rs` and the policy authorization seam in `crates/maos-bin/src/operator_door.rs`; pin 24.1's landed actor, authorization and journal contract first. Produce the typed rule/action and policy actor contracts. Compilation checkpoint: the Host configuration, matcher and actor compile against the landed 24.1 interfaces. Plants: none; AC1 actor-substitution plant belongs to S3.
- **S2 — Trusted observation intake:** own Observer production delivery in `spirits/observer/src/lib.rs` and Host constructor/intake in `crates/maos-bin/src/main.rs` and `crates/maos-bin/src/hook_pump.rs`. Install watches and produce the typed, incarnation-bound observation contract before lossy rendering. S2 can proceed in parallel with S1 once shared Host interfaces are agreed. Compilation checkpoint: Observer and Host intake compile together. Plants: none; AC2 and AC3 plants belong to S3.
- **S3 — Admission, effects and exit:** own integration with `crates/maos-bin/src/operator_door.rs` and `crates/maos-bin/tests/operator_plane_24.rs`; consume S1's rule/actor contracts and S2's observation contract for bounded intake, deadlines, durable admission, correlation and the real door exit. Compilation checkpoint: the integrated bin and exit test compile against both contracts. Plants: AC1 substitute a human actor, AC2 submit a pause on no match, and AC3 delay dispatch by an additional full interval; run each separately as specified in Verification.

## Review gate

A **non-Claude** reviewer traces source→trusted signal→bounded authorization→door→effect→journal on the landing revision. Verify watch installation, distinction between rule threshold and kernel halt, identity reuse and token ownership at execution, no actor injection/reflection, cancellation and failed-audit outcomes, loss visibility, and that a tick/journal without a stop fails AC3. Reject a fixture-only signal path or an unproven live structural producer advertised as wired.

## Verification

- Forecast by reading the Observer producer, Host constructor/sink and four door handlers above: **kernel +0 tokei**, integrated 22,868 → 22,868 (132 below alarm 23,000; 1,132 below ceiling 24,000), no kernel D-row. Outside kernel, planning estimate **+0.35–0.70 kLOC production**: Host configuration/matching and input ~0.12–0.22, reconciler/admission/correlation ~0.18–0.38, Observer/door glue ~0.05–0.10; witnesses additional ~0.25–0.50 kLOC. Forecast only, not measured implementation. No new dependency/feature expected. Do not solve a missing identity/ownership seam by growing kernel in this story.
- At landing measure `check-kernel-baseline` and `kloc-check --json`; record actual scoped deltas. If measured pins change, re-pin with `scripts/repin.py` and write the HISTORY row in the same commit. Revalidate touched schema rosters and source-scan anchors, measure the integrated stripped binary against 48,836,277 bytes (not the separate listener spike).
- One build coordinator; green baseline first, one reached plant at a time, restore by hash, then rerun the affected witness and integrated exit. Record behavioral red vs timeout, green or structural-only; no hosted/paid/release or exact-landing approval implied by a local pass.

## Implementation Notes

Planning evidence only. The default constructor does not install watches; the reporting queue can drop. A target name or token string alone does not prove current ownership. Resolve these at the non-kernel composition boundary and demonstrate production delivery before claiming containment. If current ports cannot preserve the incarnation binding, report that gap for a ruling; do not silently weaken the claim.

## Plan Change Log

- 2026-12-07 — Drafted against the recorded integration revision; three original ACs retained. Decisions unresolved; no implementation, gate, measurement or runtime verification performed.
- 2026-12-07 — D-rows ruled (recommendations; D-24-3-01 behind ports, alarm not raised); status ready-for-dev
