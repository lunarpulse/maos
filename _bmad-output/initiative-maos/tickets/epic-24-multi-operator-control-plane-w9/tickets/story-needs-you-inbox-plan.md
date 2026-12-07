---
title: 'The needs-you inbox'
type: feature
ticket: 2
created: '2026-12-07'
status: draft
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

# 24.2 — The needs-you inbox

## Intent

Give the operator one answer to “what needs my decision, and how do I decide it?” `maosctl inbox` reads pending work, not past decisions. `--watch` repeats the same read. Reading does not grant permission, resolve anything or promise that a decision will still be pending when acted on.

## Boundaries & Constraints

- Scope: [leaf AC1–AC2](story-needs-you-inbox.md#requirements), [epic R2 and preflight](../epic-24-multi-operator-control-plane-w9.md#requirements). Frozen sources: `archive-v6/planning-artifacts/epics/epic-24-multi-operator-control-plane-w9.md:52–58`, `archive-v6/implementation-artifacts/sprint-status.yaml:465`, and `archive-v6/planning-artifacts/sprint-change-proposal-2026-11-13.md:111,218,226` under `_bmad-output/initiative-maos/`. FR71 list/session already belongs to 22.5. No new dashboard, decision engine, CLI mutation, external standard, dependency, feature or xtask gate.
- Creation is not dispatch. The [Epic 23 retrospective](../../epic-23-standards-interop-w8/epic-23-standards-interop-w8-retrospective.md#carry-into-epic-24) rejects formal closure. The preflight edge list (epic lines 85–91) records **24.1 → 24.2 only**. Consume the **verified operator identity** (owned by 24.1 plan), authenticated door read, existing verb/target authorization on subsequent decisions and the hermetic exit target. Never substitute an actor field, machine policy actor or Butler boot principal; authenticate each poll. Pin the actual 24.1 revision/contract before integration.
- Provide to 24.3 and 24.6 the inbox projection contract (class, stable producer selector, decision verb/required arguments, source availability) and shared exit assertions. 24.3 supplies live unexpired approval requests and its approve/deny command; 24.6 supplies budget-breach identity, live halt and authorized override verb. Neither becomes a new `after` edge. Agree selectors with the owners before wiring. A missing producer can demonstrate unavailability, **not** acceptance of the five-class journey. No fabricated pending records or duplicate approval/budget stores.

### Re-measurement at the baseline

| Recorded anchor | Current evidence and consequence |
|---|---|
| Halt resolve in `crates/maos-control/src/lib.rs:1247` (archive); `:1449` (leaf remeasurement) | Both → **`:1508`**, the sole `v1/halts` match; it needs `spirit_id`, `resolution` and, for some resolutions, rationale. No live list there. Preflight `crates/maos-cli/src/cli.rs:77,848–850` holds; actual `HaltOp::List` calls `halt_list_reader` at `crates/maos-cli/src/subcommands.rs:2431,2494–2517` and queries historical `epistemic.halt`. Do not repurpose this as pending state. |
| “Three separate lists”, no `inbox` | Holds for halt history, skills list and A2A re-pin list, **not** three complete live feeds: skills GET/decision `crates/maos-control/src/lib.rs:1666,1635`; re-pin GET/decision `:1358,1390`; CLI selectors in `crates/maos-cli/src/cli.rs:264–282,411–439,847–870`. No inbox variant in that CLI. |
| Where the live reads actually exist | `crates/maos-bin/src/operator_door.rs:632,2168–2175,2223–2242` holds the registry and validates halt ownership. `crates/maos-kernel-core/src/halt/mod.rs:234,300–312,417–444` already exposes metadata, pending IDs and state: metadata **alone** includes terminal rows and some legacy pending IDs have no metadata. Use the registry without changing it. |
| Reconciled skills and re-pin availability | `operator_door.rs:3461–3467,3727–3758` reads queue + approval journal; the existing skills status path also migrates legacy rows and can journal on read. Use read-only projection/reconciliation, not that mutation path (`crates/maos-cli/src/subcommands.rs:1649–1677` distinguishes unreadable log). `crates/maos-bin/src/repin_door.rs:122–141` returns `None` when no store, whereas an installed empty store returns `Some([])`; `crates/maos-control/src/lib.rs:2282–2300` maps absence to 404. `crates/maos-bin/src/main.rs:13743–13760` installs the real mesh store in cohort mode. Expired requests stay listed by that store, not actionable (`crates/maos-a2a-core/src/tofu.rs:627–640`). |
| Approval and budget feeds / exit | Producer obligations are archived Epic 24 lines 65,90–91. An approval decision log is **not** a pending approval queue; an ordinary halt resolution is **not** a budget override. No inbox wiring or `crates/maos-bin/tests/operator_plane_24.rs` at baseline; 24.1 creates the latter. No historical runtime red is claimed here. |
| Why a budget breach must not advertise generic halt resolution | `crates/maos-bin/src/operator_door.rs:2223–2244,2257–2266,2288–2304` checks Spirit ownership, parses `authorized_override` and submits to the generic resolver. `crates/maos-kernel-core/src/halt/resolver.rs:147–159` maps it to `Overridden` for a pending halt. Suppressing the hint does not guard a direct request: that route-side rule is **owned by the 24.6 plan, D-24-6-***. |

## Decisions — operator ruling required

The matrix and tasks below describe the recommended branches, not rulings. Record the choice and adjust witnesses before implementation.

| ID / question | Options and consequences | Recommendation and evidence |
|---|---|---|
| D-24-2-01 — What does a partial read mean? | A: mark each failed/uninstalled source unavailable, keep healthy rows, incomplete one-shot exits nonzero and watch retries source errors. B: fail the whole snapshot, losing healthy work. C: render empty, falsely claiming no work. | **A.** The re-pin port distinguishes absent from installed/empty; skill audit reads can fail. Door-wide auth failure is never a partial success: stop, no rows, no cached output. |
| D-24-2-02 — Where does aggregation run? | A: an authenticated read-only `GET /v1/inbox` over the selected daemon’s existing `OperatorCommandPort`; each producer supplies its local projection. B: CLI fan-out to separately configured authenticated doors (requires explicit endpoint/credential binding for each). | **A**, keeps one authority and never forwards credentials or discovers peers. Baseline re-pins are cohort-owned; show unavailable where not installed, prove the five-class positive on a real composition with all producers attached. If real deployment cannot co-locate them, return to this row; do not make the positive test rely on a test-only composition. |
| D-24-2-03 — Which identity and action does a row advertise? | A: typed class + exact producer decision selector and allowed verb forms; sort by class then stable selector, classify a budget halt once by producer identity, omit resolved/expired work; flag incomplete ownership instead of manufacturing a selector. B: concatenate raw lists, leaving duplicate budget halts, ambiguous skills or stale nonces to the operator. | **A.** Skill revision entry IDs disambiguate a skill name; re-pin needs peer **and observed nonce**; halt needs owner and ID. Use 24.3’s request ID and 24.6’s breach/override binding, not display text or PID alone. Hints are structured data, not executable shell strings. |
| D-24-2-04 — What does polling promise? | A: immediate full snapshot, then fresh authenticated snapshots a fixed one second after each completed attempt, no overlap or stale replay; interrupt ends the loop. B: retain last-known-good rows on failure, marked stale, with adaptive backoff; more state and ambiguous actionability. | **A.** AC2 calls for polling, not push or event history. A gap between sources is possible; no globally atomic or lossless event-stream claim. Source failure recovers on next poll; invalid auth ends watch. |
| D-24-2-05 — Who can see each target and decision hint? | A: require the aggregate read permission, then filter each target and verb at the door using the verified operator’s 24.1 policy; omit rows with no permitted decision. B: grant an explicit host-wide inbox read that discloses all selectors, counts and hints to its holders; deny unauthorized mutations only on submit. | **A.** The inbox lists exact selectors, and 24.1 distinguishes operators by verb and target. Classify budget halts before filtering; compute counts from visible rows only, on every poll, before serialization. This costs policy checks but prevents disjoint operators learning about one another’s work. A hint never replaces submit-time authorization. |

## I/O & Edge-Case Matrix

| Input or transition | Observable output / negative witness |
|---|---|
| Healthy, pending vs terminal | Show halt resolve (Spirit, halt ID, caller supplies kind); skill approve/reject by exact entry; `a2a repin approve/reject` by peer with observed boot nonce; approval approve/deny by exact request with required intent; budget override using the 24.6 selector and inputs. No credential or fabricated rationale. Five seeded decisions, five distinct targets; equivalent generic halt for the same breach is not a sixth decision. All healthy but empty is distinguishable from any unavailable source. |
| Budget halt also present in the generic registry | Its **only** candidate hint is the 24.6 budget override; it never advertises `halt resolve` (including `authorized_override`). If the operator cannot raise that budget, omit the row from their decisions and count. Do not fall back to an ordinary halt when the budget source is unavailable: if classification cannot be verified, report incomplete rather than suggesting a generic resolution. |
| Incomplete content | Resolved halt with retained metadata, admitted/rejected skill, expired/replaced re-pin, expired/consumed approval and cleared breach are not actionable. Missing halt owner or undecodable required source data is incomplete, not a guessed action. Two same-named revisions or cross-class equal IDs do not merge. |
| Envelope / reflection | Reject unauthenticated read before returning rows or counts. On wrong method, malformed snapshot, unknown class or missing required field never report successful empty; no mutation, raw response body, untrusted control characters, bearer or assertion reflected to terminal/diagnostics. Render selectors as data and use known verbs. |
| Ordering / concurrency | A decision committed between two polls disappears on the next healthy snapshot; one superseding re-pin has the new nonce. Older snapshots cannot overwrite newer ones. A decision made from an earlier view still passes the producer’s live auth and stale-target checks. Reading and watching do not consume or retry it. |
| Failure / cancellation | With one failed source, show other sources and identify the failed class; recover without showing old rows as current. On skill journal failure do not infer pending from unreconciled store data. A legacy store poll must not migrate/journal it. A cancelled watch issues no further poll or decision; dropping a client does not undo another operator’s committed decision. |

## Tasks & Acceptance

1. Pin predecessor read/auth contract and register the ruled read on the real daemon and CLI. Reuse read-only owner projections behind the door; keep producers responsible for deciding. Pin 24.3/24.6 selector/verb versions and verify them against the actual parser/door. Test cohort and uninstalled re-pin configurations. Do not turn incomplete sources into default vectors.
2. **AC1 — `maosctl inbox` lists all five pending classes with their decision verbs** (leaf AC1). Given isolated real sources containing pending, terminal and colliding IDs, when the authenticated CLI reads the real door, then assert exact `(class, selector, verb, required args)` sets, not substring counts. Apply advertised paths as a separately authorized operator with explicit decision inputs; observe the exact producer transition, not just a parsed verb. Reads alone leave source state and decision/journal counts unchanged. **Proof:** unit projections for every class and negative content case; door adapter tests for method/auth, empty vs unavailable and journal error; bin CLI render/error witnesses; shared `cargo test -p maos-bin --test operator_plane_24` with all five real producers and source failure. **One-site plants:** omit budget rows from the production aggregator → exact five-class exit fails; replace missing re-pin store with a healthy empty list → partial-source exit fails; map skill entry selector to base name → revision witness fails. Run separately.
   **AC1 visibility witness (door adapter and the same hermetic exit, D-24-2-05 A):** Seed an ordinary halt H and budget breach B whose halt is also present in the generic registry. Both operators may read the inbox. One may resolve ordinary halts but cannot raise budgets; the other may override B but cannot resolve H. With both decisions pending, assert exact results in the door payload and CLI: first operator count 1, H + ordinary resolve only, no B selector or resolve hint for B; second count 1, B + budget override only, no generic resolve or H selector. Remove H: first sees count 0, second still sees count 1. Check before either operator submits anything. **Independent one-site plants:** bypass the per-target filter → disjoint counts/selectors fail; append generic resolve to the budget row’s candidate verbs → the exact hints or row counts fail. No mutation-route protection is inferred from these tests.
3. **AC2 — `maosctl inbox --watch` polls** (leaf AC2). Given a first successful snapshot, change a live decision, fail one source for the next poll, then restore it. Require distinct authenticated GETs from the same CLI invocation, the changed rows, source-specific failure and fresh recovery; cancel, advance another interval and observe no request or write. **Proof:** unit test with controlled tick and request counter (no overlapping requests); CLI/bin test for termination, redaction and denied subsequent read; extend the same hermetic exit with actual daemon state changes and bounded poll synchronization. **One-site plant:** replay the initial response instead of issuing the next GET in the production watch loop → second-read count and changed-row witness turn red. No second exit target or network service.
4. Landing owner measures `check-kernel-baseline` and `kloc-check --json`; if a governed pin changed, re-pin with `scripts/repin.py` and record the HISTORY row in the same commit. Preserve the integrated stripped binary limit (48,836,277 bytes); a CLI read is not a new listener-size spike or evidence for prior release holds.

## Review gate

A non-Claude reviewer checks the actual landing diff and real daemon/CLI path: inspect each source for accidental writes, missing-source defaults and stale/ambiguous targets. Verify denial precedes disclosure, no reflection, no credential forwarding, and that every advertised verb reaches the owner’s actual decision path. Reject proof based on historical halt rows, fake producers, approval history, synthetic budget labels, or a test-only port. Review the partial/recovery and cancellation witnesses, including the 24.3/24.6 integrated revision and restored one-site reds.

## Verification

Implementation-time only: use one build owner, isolated temp state, local identity and producer fixtures, controlled ticks and bounded rendezvous; no paid or hosted dependency. Run the narrow unit/adapter/bin witnesses and the one shared `operator_plane_24` exit. Start each plant from a green baseline, reach the production branch, require the named assertion to fail, restore by hash and rerun green. Record a timeout, unrelated failure or structural inspection separately; none proves a plant. Revalidate affected consumers on the combined revision. No run, measurement, independent review, release or landing approval is claimed by this draft.

## Implementation Notes

**Forecast [INFERENCE], not measured implementation:** kernel **+0 tokei**: pending IDs/state/metadata and existing door-held registry suffice. No Spirit ABI, capability, audit schema or scheduler changes. From 22,868 this story projects 22,868 (132 to alarm, 1,132 to 24,000); does not allocate another story’s headroom. Production Rust forecast: `maos-control` +0.08–0.15 kloc (typed projection/route); `maos-bin` +0.12–0.24 (five read projections and reconciliation); `maos-cli` +0.08–0.16 (parse, render, poll), total +0.28–0.55 kloc, excluding tests and 24.1/24.3/24.6 producer work. Derived by reading the route/owner/CLI paths above; no prototype. Reforecast if producer placement changes. No kernel line decision requested.

## Plan Change Log

- 2026-12-07 — Drafted against the pinned integration revision. Re-measured both superseded halt anchors, distinguished history from live state, and retained two original criteria. All four D-rows await operator ruling.
- 2026-12-07 — Added open visibility decision D-24-2-05, the two-operator AC1 witness and the budget-only hint boundary with 24.6. Five D-rows await ruling; AC1–AC2 unchanged.
