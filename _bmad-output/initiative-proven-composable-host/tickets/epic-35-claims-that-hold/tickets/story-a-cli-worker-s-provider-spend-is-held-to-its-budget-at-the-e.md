---
id: 5
type: story
title: "A CLI Worker's provider spend is held to its budget at the egress proxy"
parent: epic-35-claims-that-hold
covers: [R3, R7]
after: [3, 4]
refined: false
hitl: false
risk: high
plan_checkpoint: true
---

# A CLI Worker's provider spend is held to its budget at the egress proxy

## Description

The Worker meter reserves a bounded liability before the first upstream byte, refuses an unbound model, an unpriced route, several completions or an over-budget call, prices a missing output cap at the price row's ceiling, and settles on observed usage, so each attempt has one debit owner and the metering hole closes. It builds on story 4's gate and on story 3's vetted proxy connect (same proxy connection handler), and story 8's upgrade report reads its new price-row field.

This story closes OKR-1 hole 3 (metering) with its re-derived offline-verify leg `claim.hole3.metering` (C-8, built here), and moves epic R3 and R7 under INV-5 (fail closed), INV-6 (no gaps) and INV-11 (ids and codes only in the log). It builds AD-20: a budgeted CLI Worker's provider POST is checked and reserved by `WorkerMeter` against the same budget policy, ledger, window, halt and epoch rules as a router attempt, before any request byte reaches the provider. It flips the `budget_spend_guard` row of the failure-mode table from `open_hole = 3` to `closed` (the `budget_refusal` switch and its SQ-4 ruling stay), closes hole 3, rewrites hold row 35-4.a and opens the Worker-enforcement claim boundary (epic R3 "opens a new hold row", C3). Today the meter only observes: "Nothing here reserves, settles or refunds a budget: the guarded driver is the sole debit owner" (`crates/maos-bin/src/egress_usage.rs:11-12`).

No Host key is added (the switch `budget_refusal` landed in story 4), so there is no ADR-071 amendment, no `HOST_SETTINGS` row and no `check-env-contract` change. No `xtask/outbound-sites.toml` entry is added or replaced: the Worker upstream `pending_connector` entries (`outbound-sites.toml:189-208`) are story 3's.

## Requirements

Cites are measured at HEAD `5d73ac40` (stories 1, 2, 4 and 6 built). Story 3 lands first and rewrites the proxy's vetting and connect (`proxy.rs:884-950`); the builder re-reads those lines at pickup. A criterion marked with a D-row follows that row's recommended option until the operator rules (see Notes). Atomic criteria, numbered 1 to 25.

1. **A price row may pin an output ceiling** (R3; contract `budget.policy_changes`)
   **Given** a budget policy whose price row carries `max_output_tokens`
   **When** the policy is parsed
   **Then** a value in `1..=100,000,000` (the `max_input_tokens` bound) is accepted, an absent field is accepted, and zero or a larger value refuses the file
   **And** `version` stays 1, the router never reads the field, and the price book identity treats it as D-35.5-04 rules
   Cites: `crates/maos-bin/src/budget_policy.rs:43-51` (`RawPrice`, `deny_unknown_fields`), `:62-69` (`Price`), `:140-142` (input bound), `:228-248` (`price_book_id`); `crates/maos-bin/src/budget_control.rs:240-247` (`budget_price_book` on a book change).

2. **A Worker's subject is bound by the daemon, never by the request** (R3; AD-19, AD-20)
   **Given** a schema-2 Worker whose `[cli_wrapper] class_name` has a policy entry
   **When** its egress proxy is created
   **Then** its meter is bound to that class name as the budget subject, through the path D-35.5-02 rules
   **And** a Worker the gate found unbudgeted (`warn`), and every schema-1 Worker, gets a meter bound to no subject
   Cites: `crates/maos-bin/src/worker_spawn.rs:1116-1120` (identity read, gate), `:1458` (`bind`), `:1480-1491` (`EgressHandle::spawn`); `crates/maos-bin/src/egress.rs:147-215` (`spawn`, meter built at `:180-187`); `crates/maos-bin/src/egress_usage.rs:195-224` (`WorkerMeter`, no subject today).

3. **Two Workers charge their own subjects in either launch order** (R3; AD-19)
   **Given** two budgeted Workers with different class names
   **When** they are spawned in one order, and again in the reversed order, and each makes one provider call
   **Then** each call's `budget_attempt` row names its own Worker's class name as subject
   Cites: `crates/maos-iac/src/adapter/transparency_log/budget_ledger.rs:19-28` (`budget_attempt.subject`); scope of the live start: D-35.5-09.

4. **An unpriced route is refused for a budgeted Worker** (R3; contract `budget.worker.checks_in_order[0]`)
   **Given** a budgeted Worker
   **When** it POSTs to a bound provider on a route outside that provider's inference routes
   **Then** the proxy refuses it `budget_route_unpriced` before forwarding
   **And** an Anthropic `/v1/messages/count_tokens` POST is forwarded with no reservation and no cost row
   Cites: `crates/maos-bin/src/egress_usage.rs:71-82` (`ProviderKind::route`), `:347-358` (today: a typed `RouteUnmetered` unknown, `count_tokens` free at `:351`).

5. **A model other than the bound one is refused** (R3; contract `checks_in_order[1]`)
   **Given** a budgeted Worker
   **When** its request's top-level `model` differs from the model the daemon bound to its grant for that provider, or its grant binds no model for that provider
   **Then** the proxy refuses it `budget_model_unbound` before forwarding
   **And** the request's `model` text appears in no row (INV-11)
   Cites: `crates/maos-bin/src/egress_usage.rs:116-191` (`ModelBindings`, `resolve`), `:201-202` (`models`, snapshotted at admission); `crates/maos-bin/src/worker_spawn.rs:618` (`bound_models`).

6. **A bound model without a price row is refused** (R3)
   **Given** a budgeted Worker whose bound model has no price row for its provider in the policy
   **When** it POSTs an inference request
   **Then** the proxy refuses it `budget_unpriced` before forwarding
   Cites: `crates/maos-bin/src/budget_policy.rs:251-256` (`price`); router precedent `crates/maos-bin/src/budget_control.rs:325-329`.

7. **An oversized body is refused** (R3; contract `checks_in_order[2]`, `body_max_bytes`)
   **Given** a budgeted Worker's inference request
   **When** its body is longer than the price row's `max_input_tokens` bytes, or longer than 4 MiB
   **Then** the proxy refuses it `budget_liability` before forwarding
   Cites: `crates/maos-egress/src/proxy.rs:51` (request body bound 8 MiB), `:835-880` (whole body buffered before resolution and connect); router precedent `crates/maos-bin/src/budget_control.rs:362-367`.

8. **The output cap is the request's own, else the row's ceiling** (R3; operator E35-Q3; contract `checks_in_order[3]`)
   **Given** a budgeted Worker's inference request
   **When** the meter resolves its output cap
   **Then** it reads `max_tokens` for Anthropic messages, `max_completion_tokens` or `max_tokens` for chat, and `max_output_tokens` for responses
   **And** a request without its route's cap is reserved at the price row's `max_output_tokens`
   **And** a request without a cap whose price row has no `max_output_tokens` is refused `budget_liability` before forwarding

9. **Several completions are refused** (R3; contract `checks_in_order[4]`)
   **Given** a budgeted Worker's chat request
   **When** it sets `n` above 1
   **Then** the proxy refuses it `budget_liability` before forwarding

10. **A liability above `M` is refused** (R3; contract `checks_in_order[5]`)
    **Given** a budgeted Worker's inference request
    **When** `price(max_input_tokens, output cap)` exceeds the policy's `max_attempt_micro_usd`
    **Then** the proxy refuses it `budget_liability` before forwarding
    Cites: router precedent `crates/maos-bin/src/budget_control.rs:368-371`; `crates/maos-bin/src/budget_policy.rs:92`, `:183` (`max_attempt_num`).

11. **A body the meter cannot judge is refused** (R3; INV-5; D-35.5-03)
    **Given** a budgeted Worker's inference request
    **When** it carries a `Content-Encoding`, is not one JSON object, repeats a top-level key, has an absent or non-string `model`, or a cap or `n` that is not a non-negative integer
    **Then** the proxy refuses it before forwarding with the code D-35.5-03 rules
    Cites: `crates/maos-egress/src/proxy.rs:558-570` (`parse_head` refuses only a request `Transfer-Encoding`).

12. **The proxy never rewrites a Worker's request** (R3; contract `request_rewritten: false`)
    **Given** a budgeted Worker's request that passes every check
    **When** it is forwarded
    **Then** the provider receives the Worker's body byte for byte

13. **A zero budget refuses every Worker attempt before the ledger** (R3; AD-19; contract `budget.zero.paths`)
    **Given** a Worker whose class name's configured limit is zero
    **When** it makes a provider call that passes the request checks
    **Then** the proxy refuses it `budget_zero` with no request byte forwarded
    **And** no `budget_attempt`, `budget_limit` or `egress_attempt_pending` row is written
    Cites: router precedent `crates/maos-bin/src/budget_control.rs:316-318`, `:524-526` (zero subjects never ticked).

14. **After a breach a Worker call is refused with no upstream byte (hole 3 witness)** (R3; SQ-5)
    **Given** a budgeted Worker whose subject has a pending halt after a reconciliation tick found spend above the limit
    **When** it makes a provider call
    **Then** the proxy answers HTTP 503 with `budget_halted` as the body
    **And** no request byte reaches the provider, and no upstream connection is opened when D-35.5-01 rules A
    **And** the refusal is recorded as D-35.5-05 rules
    Cites: `crates/maos-bin/src/budget_control.rs:388-428` (`reserve`: window, halt, epoch, admissions, outstanding), `:491-570` (`tick`, episode at `:531-538`); `crates/maos-egress/src/proxy.rs:921-947` (today: connect, then `begin`), `:719-755` (`refuse`, empty body at `:751`); harness `crates/maos-egress/tests/usage_26_3.rs:447` (`watching_peer`, counts upstream bytes).

15. **A Worker reservation passes the router's admission rules** (R3; AD-20)
    **Given** a budgeted Worker request that passes the request checks
    **When** the meter reserves it
    **Then** it is refused with the router's code when the window regressed, the price book changed, the subject is halted or fenced, its epoch is closed, its admissions or outstanding counts are full, or the ledger cannot be written
    **And** an admitted reservation counts in its subject's admission and outstanding counts (the `(C + K) × M` bound)
    **And** the epoch is rechecked before the first request byte only if D-35.5-07 rules B
    Cites: `crates/maos-bin/src/budget_control.rs:240-247`, `:388-428`, `:440-455` (router `before_dispatch`).

16. **Reservation, pending record, then the first byte, under one id** (R3; contract `order`, `attempt_id`)
    **Given** a budgeted Worker request admitted by the meter
    **When** it is dispatched
    **Then** a `budget_attempt` row in state `reserved` is written first, then the `egress_attempt_pending` row, then the first request byte
    **And** both rows carry the attempt id the meter minted
    Cites: `crates/maos-bin/src/egress_usage.rs:227-265` (`open` mints the id at `:231`, writes the pending row); `crates/maos-iac/src/adapter/transparency_log/budget_ledger.rs:201-229` (`budget_reserve`); `crates/maos-iac/src/adapter/transparency_log/egress_attempt.rs:81` (`egress_attempt_begin`).

17. **A missing cap on a pinned row is reserved at the ceiling and refunded at settle** (R3; operator E35-Q3)
    **Given** a price row with `max_output_tokens` and a budgeted Worker request with no output cap
    **When** the call completes with readable usage
    **Then** the request is forwarded unchanged
    **And** the reservation equals `price(max_input_tokens, max_output_tokens)`
    **And** the settled amount equals the observed usage priced by the same row

18. **A failed pending write releases the reservation** (R3; contract `pending_write_fails`)
    **Given** a budgeted Worker request whose reservation was written
    **When** the `egress_attempt_pending` write fails
    **Then** the reservation is marked `not_dispatched`, nothing is forwarded, and the Worker gets HTTP 502
    Cites: `crates/maos-iac/src/adapter/transparency_log/budget_ledger.rs:184-198` (`budget_not_dispatched`); `crates/maos-egress/src/proxy.rs:951-965` (`usage-journal-unavailable`, 502).

19. **Release only before the first request byte** (R3; contract `stream_end`)
    **Given** a reserved and journaled Worker attempt
    **When** dispatch stops before any request byte is written
    **Then** the attempt ends `NotSent` and its reservation is marked `not_dispatched`
    **And** when dispatch stops after the first request byte, or the provider answers with a failure status, the reservation stays charged
    Cites: `crates/maos-egress/src/proxy.rs:84-96` (`StreamEnd`, no `NotSent` today), `:948-949` (latch, then `send`), `:962`, `:979`, `:986` (every failure is `NotDelivered` today); existing test `crates/maos-egress/tests/usage_26_3.rs:419` (`a_write_that_fails_mid_send_is_still_one_outcome`).

20. **Settlement prices observed usage; unknown stays charged** (R3; AD-20)
    **Given** a dispatched budgeted Worker attempt
    **When** its reply ends with complete, readable usage
    **Then** the `budget_attempt` row is settled at that usage priced by the row, and its outstanding slot is freed
    **And** when the usage is unknown (interrupted, client gone, encoded, missing, oversize, a crash recovered at the next start), the row stays charged at its reservation
    Cites: `crates/maos-bin/src/egress_usage.rs:740-777` (`Reader::finish`); `crates/maos-iac/src/adapter/transparency_log/budget_ledger.rs:235-261` (`budget_settle`); `crates/maos-bin/src/egress.rs:276` (`take_lease_and_recover_dead_roots`).

21. **One debit owner per attempt** (R3; AD-20)
    **Given** a budgeted subject
    **When** a Worker makes one provider call, and a native Spirit makes one router call
    **Then** the Worker call yields exactly one `budget_attempt` row and one cost frame with the same attempt id
    **And** the native call yields exactly one `budget_attempt` row and no egress cost frame
    Cites: `crates/maos-bin/src/budget_control.rs:665-740` (`GuardedProvider`); `crates/maos-bin/src/egress_usage.rs:268-332` (`Ticket`, cost frame).

22. **An unbudgeted Worker under `warn` keeps today's metering** (R3; SQ-4)
    **Given** `budget_refusal` absent and a Worker with no policy entry, or a schema-1 Worker
    **When** it POSTs to a bound provider
    **Then** its calls are metered and journaled as before, including typed `RouteUnmetered` unknowns, and no `budget_attempt` row is written
    Cites: existing tests `crates/maos-bin/tests/egress_usage_26_3.rs:777`, `crates/maos-bin/tests/residual_closure_29/egress_metering_29_3.rs:1528` (`budget_worker_metering_and_recovery_never_move_the_24_6_ledger`; stays true for an unbudgeted Worker).

23. **Offline verify re-derives hole 3** (R7; C-8; AD-24)
    **Given** `maos verify --offline` on any Host
    **When** the leg `claim.hole3.metering` runs
    **Then** it re-derives in process, through the production code on a scratch ledger, that `BudgetGate::standing` refuses an unbudgeted subject under `refuse`, the router guard refuses a zero budget `budget_zero`, and `WorkerMeter::begin` refuses an over-budget Worker attempt
    **And** it reports `PASS` only when all three refuse, and under the Host's `warn` its evidence starts "this Host does not refuse unbudgeted Spirits (budget_refusal = warn, the v1.2.0 default)"
    **And** the leg is an `id` in `verify_exercises::SPECS`, `maos verify --list` lists it, and the leg list pinned by `verify_25_1.rs` and the leg sentence of `docs/compliance/control-map.md` name it (a build without `network`: D-35.5-10)
    Cites: `crates/maos-bin/src/verify_exercises.rs:38-47` (`Spec`), `:50` (`SPECS: [Spec; 14]`), `:157-164` (hole-4 leg, the shape to copy), `:2126-2143` (hole-4 non-`network` variant); `crates/maos-bin/src/effective_settings.rs:13-54`; `crates/maos-bin/tests/verify_25_1.rs:25-44` (`LEGS`); `docs/compliance/control-map.md:34-35`; contract `verify_offline_legs` `:302`.

24. **The failure-mode table says hole 3 is closed** (R7; epic C2; AD-16)
    **Given** `docs/controls/failure-modes.toml` at the end of this story
    **When** `cargo xtask check-failure-modes` runs
    **Then** it passes with `budget_spend_guard` `closed` (no `open_hole`), its `switch` and `ruling` unchanged, its `codes` adding `budget_model_unbound` and `budget_route_unpriced`, its `guards` text describing Worker enforcement, and its `tests` naming this story's witness tests
    **And** hole 3 is `closed` with a `witness` `path::fn` (criterion 14's test) and `verify_leg = "claim.hole3.metering"`, and every production file holding a `budget_*` code carries `// maos-control: budget_spend_guard`
    **And** one real-tree plant (the meter admitting a halted subject) fails criterion 14's test and the leg (proof contract)
    Cites: `docs/controls/failure-modes.toml:49-84` (row), `:151-157` (hole 3), `:202-205` (family); `xtask/src/check_failure_modes.rs:551-640` (closed-hole rules), `:643-720` (code scan); markers today `crates/maos-bin/src/budget_control.rs:151`, `crates/maos-bin/src/budget_gate.rs:67`.

25. **The hold ledger and the records say what holds** (R7; epic C3)
    **Given** `RELEASE-HOLDS.md` and the decision records at the end of this story
    **When** an operator reads them
    **Then** row 35-4.a no longer says hole 3 is open, a row placed as D-35.5-08 rules records what Worker enforcement does not claim (provider honours the cap it was sent; a missing cap is bounded only by the pinned `max_output_tokens`; non-POST requests and non-provider destinations are not metered; replies without readable usage stay charged), and that row id is in the `holds` of the row and of hole 3
    **And** ADR-074 carries the Worker-enforcement amendment, ADR-046 and ADR-061 carry pointer amendments, the run guide documents `max_output_tokens` and Worker enforcement, and `egress_usage.rs:11-12` states the meter is the debit owner of Worker attempts
    Cites: `RELEASE-HOLDS.md:487-503` (Epic 35 section), `:501` (35-4.a); `docs/adr/ADR-074-budget-precondition-to-start.md:21-23` ("this ADR is amended there"); `docs/adr/ADR-046-cost-attribution-and-reconciliation.md:170`, `:218`, `:265-268` ("Worker CLI egress is not itself budget-governed"); `docs/maos.dev/run-maos.md:845-846` ("does not enforce a budget on Worker CLI egress").

## Constraints

- One debit owner per attempt: router attempts only through `GuardedProvider`, Worker attempts only through `WorkerMeter` (AD-20). The reservation uses the budget policy's price book; no second price book (`xtask/provider-pricing.toml` stays report-time only).
- Order is fixed by the contract: request checks, `budget_reserve`, `egress_attempt_pending`, first request byte. Release only on a failed pending write or `NotSent`; anything after the first request byte settles on observed usage or stays charged (the never-refund rule).
- `UsageSink::begin` returns `Result<BeginOutcome, JournalError>` with `BeginOutcome::{Metered(observer), Unmetered, Refused(code)}`; a refusal is HTTP 503 with its code as the body, a journal failure is 502 (contract `budget.worker`). Codes and ids only, never request or reply text (INV-11).
- Shared files (`main.rs`, `budget_control.rs`, `verify_exercises.rs`, `failure-modes.toml`, `RELEASE-HOLDS.md`, ADR-074) take additions in this story's own functions and rows; `proxy.rs` is edited after story 3 has landed its connect change (epic Notes, "story 5 waits on story 3").
- Kernel forecast: 0 tokei (epic C5). Method: read the files this story touches. None is under `crates/maos-kernel-core`: the meter names `maos_kernel_core::iac::transparency_log::TransparencyLogAdapter`, a re-export of `maos-iac` (`crates/maos-kernel-core/src/iac.rs:13`), and the controller names the kernel `PolicyTable` (`budget_control.rs:38`), both unchanged; the ledger methods it calls already exist in `maos-iac`. Measured at HEAD `5d73ac40`: tokei 22,948 (alarm 23,000, envelope 24,000), physical pin 29,349 lines, 89 files, set hash `aad75377…`. Landing task: measure with `check-kernel-baseline --json` and `kloc-check --json`; if either moves, re-pin with `scripts/repin.py` and write the `kloc.toml` HISTORY row in the same commit.
- Proof (`docs/testing/proof-contract.md`): at most one plant per criterion; one real-tree plant at close (criterion 24), restored with `git checkout --`, wall-clock recorded.

## Boundaries

- Must not change: the router's guard, reservation, settlement or zero and switch rules built by stories 24.6 and 35.4; the start gate `BudgetGate::standing`.
- Must not change: what an unbudgeted or schema-1 Worker's metering journals (Story 26.3, 29.3 rows and recovery).
- Must not change: the proxy's authorization, body deadline, vetting and connect rules (story 3 owns the connect), its credential handling, or its 403 refusals.
- Must not change: the ledger schema (`budget_attempt` is reused under the meter's id; no table or column added), the policy `version` (1), or the policy file's protection.
- Must not change: `RELEASE-HOLDS.md` rows other than 35-4.a and the new row.
- Out: the preflight warning `budget_output_cap_unbounded` and the upgrade report's Worker price rows (story 8); container and ACP Workers on the same proxy path (E38); E44 writing price rows.
- Touch point: story 3 replaces the proxy's vetting and connect in the same handler; story 8 reads the price row's `max_output_tokens` and its journey makes a real-process over-budget Worker call (C-9); story 7's preflight calls `BudgetGate::standing` unchanged.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/epic-35-claims-that-hold.md, sections Requirements (R3, R7), Constraints (C2, C3, C5), Notes (SQ-5, E35-Q1, E35-Q3, OQ-4, story plan)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-4--budget-precondition-warning-zero-budget-and-worker-enforcement-area-a2-hole-3 (AD-20; Worker enforcement, Proof, Claim boundary)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-8--claim-legs-in-maos-verify---offline-each-holes-area (`claim.hole3.metering`)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md, section Component and state flows (budgeted Worker attempt sequence)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml (budget.worker, budget.policy_changes, budget.zero, budget.debit_owner, verify_offline_legs)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-5)
- architecture — docs/adr/ADR-074-budget-precondition-to-start.md, Boundaries
- architecture — docs/adr/ADR-046-cost-attribution-and-reconciliation.md, Amendments 24.6, 26.3 and 29.3
- architecture — docs/adr/ADR-061-worker-egress-and-scoped-credential.md
- architecture — docs/testing/proof-contract.md, The rule; Plants
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-a-spirit-starts-only-with-a-budget-or-with-a-logged-warning-plan.md, Implementation Notes (what story 4 landed)
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-a-rewritten-package-and-pin-cannot-run-an-installed-spirit-plan.md, Implementation Notes (the first claim leg's shape)
- deferred — _bmad-output/initiative-maos/deferred-work.md, item "AC8 of pch/35.4" (live Worker start)

## Notes

- Risk high: a wrong rule either lets a Worker's provider spend run past its budget (the claim hole 3 closes) or refuses every budgeted Worker call at upgrade; the proxy is a trust boundary for money and request content.
- Check beyond the criteria: one independent review of the proxy and meter diff by a reviewer of another model family, aimed at request smuggling past the meter (encodings, duplicate keys, cap fields) and at a second debit path.
- OKR-1 / INV-7: closes hole 3 (metering); moves INV-5, INV-6, INV-11.
- Reading (not open): C-8 and the entry's verify line build `claim.hole3.metering` here, so the row flip, the hole flip and the leg land together; C-1 forbids a closed hole while its control is `open_hole`.
- Reading (not open): ADR placement was ruled by story 4's D8 C ("story 5 amends it [ADR-074] with Worker enforcement"); no new ADR number is needed.
- Reading (not open): a provider failure status is `NotDelivered` today (`proxy.rs:979`); the contract makes `NotDelivered` "possibly delivered", so such an attempt stays charged, as a router attempt whose driver returns an error stays charged (`budget_control.rs:458-480`). The hold row records it.
- Reading (not open): the arch's build-time deferral "where in the proxy the body is buffered relative to the upstream connect" is settled by the code: the whole body is buffered before resolution and connect (`proxy.rs:835-880`, then `:884`). Where `begin` runs is D-35.5-01.
- Assumption: the CLI Workers in use send a single completion and their routes are in `ProviderKind::route`; a budgeted Worker whose CLI calls another paid route is refused `budget_route_unpriced` (arch Assumptions).
- Assumption: a budgeted Worker's grant binds a model for each provider it calls (`[grant.egress_models]`); without one every call is refused `budget_model_unbound`. Story 8's upgrade report lists only price rows without `max_output_tokens` (contract `:290`), not missing bindings.
- kloc forecast (method: read the touched files; production code, ungated, printed by `kloc-check`): `maos-bin` about +330 to +480 (request checks, `BeginOutcome` and the budget observer in `egress_usage.rs` about 150 to 200; `reserve_egress` and `settle_egress` in `budget_control.rs` about 60 to 90; price row field about 12 to 18; subject and controller binding in `egress.rs`, `worker_spawn.rs` and `main.rs` about 25 to 45; the hole-3 leg about 80 to 120); `maos-egress` about +40 to +80 (`BeginOutcome`, `JournalError`, `NotSent`, `begin` position, 503 body); `maos-iac` 0; `maos-kernel-core` 0. Measured at `5d73ac40`: `maos-bin` 75,653, `maos-egress` 1,877. Tests add about 700 to 1,000 lines (one new integration file for criteria 2 to 22, additions to `usage_26_3.rs`, `budget_pricing_24_6.rs`, `verify_25_1.rs`).
- Existing tests this story changes on purpose: `crates/maos-egress/tests/usage_26_3.rs` (the `UsageSink` impl at `:53` follows the new `begin`; `:272`, `:441` `NotDelivered` assertions stay for after-first-byte failures); `crates/maos-bin/tests/verify_25_1.rs:25` (`LEGS` gains the leg).

### Open choices (D-rows; the operator rules, none is decided here)

| D-row | Question | Options | Recommendation | Evidence |
|---|---|---|---|---|
| D-35.5-01 | Where does `begin` run relative to the upstream connect? | **A** after the body is buffered and the destination vetted, before the connect: a budget refusal opens no upstream connection; a connect failure after the reservation ends `NotSent` (released). **B** where it runs today, after the TCP connect and TLS handshake: a refusal sends no request byte, but the handshake has reached the provider. | A | Epic verify line and contract `order` say "no upstream byte"; today `Connection::connect` completes the TLS handshake (`upstream.rs:76-122`, handshake `:111-115`) before `begin` (`proxy.rs:921-947`). The body is already whole before resolution (`proxy.rs:835-880`). Story 3 rewrites the connect in the same closure. |
| D-35.5-02 | How does the meter reach the controller and the Worker's subject? | **A** `EgressHandle::bind_budget(Arc<BudgetControl>)` set once at boot after the root is armed (pattern `fence_senders`), and `EgressHandle::spawn` takes the subject (`Some` only when the gate returned `Budgeted`). **B** `run_cli_wrapper_manifest` gains an `Option<Arc<BudgetControl>>` argument and passes `{subject, control}` to `spawn`. **C** the controller rides on `BudgetGate`. | A | One controller per boot (`main.rs:2751-2765`) and one egress root per armed supervision (`supervision.rs:3116-3137`; armed at `main.rs:5351`, `:5938`, `:11027`, all after the controller); setter precedent `egress.rs:131`, `supervision.rs:3124-3125`. B edits 4 production and 6 test callers (`main.rs:6952,7018,7783`, `delegation.rs:1087`). C breaks `BudgetGate`'s side-effect-free value and its `static UNCONFIGURED`. |
| D-35.5-03 | What does the meter do with a budgeted request it cannot judge: a request `Content-Encoding`, a body that is not one JSON object, a repeated top-level key, an absent or non-string `model`, a cap or `n` not a non-negative integer, a chat request carrying both `max_tokens` and `max_completion_tokens`? | **A** refuse each before reservation: `budget_model_unbound` for an absent or non-string `model`, `budget_liability` for the rest; both chat caps present reserve at the larger. **B** as A, but both chat caps present is refused `budget_liability`. **C** as A, but an unreadable body is `budget_route_unpriced`. | A | INV-5; the proxy forwards a request `Content-Encoding` unread (`proxy.rs:558-570` refuses only `Transfer-Encoding`); with a repeated key the meter and the provider may read different values; the contract lists the checks but not these shapes (`contract.yaml:174-180`). |
| D-35.5-04 | Does `max_output_tokens` enter the price book identity? | **A** no: it bounds reservations and never re-prices recorded spend. **B** yes, appended only when present: adding it mid-month refuses every budgeted attempt `budget_price_book` until the next window. **C** yes, always: every existing book's id changes at upgrade, so the current window refuses. | A | `price_book_id` (`budget_policy.rs:228-248`) is "pinned with each durable window so a changed book can never re-price a window's recorded spend"; a mismatch refuses (`budget_control.rs:240-247`); reservations are stored per row (`budget_ledger.rs:19-28`). E35-Q3 makes adding the field the operator's upgrade fix. |
| D-35.5-05 | How is a Worker budget refusal recorded? | **A** the proxy's existing durable refusal row (`SandboxBlock`, intent `sandbox.block.egress.<destination>`, reason the budget code), confirmed before the 503. **B** a telemetry row `budget.<subject>:<code>` from the meter, and no sandbox block. **C** both. | A | `refuse` confirms every refusal through the sink before answering (`proxy.rs:719-755`; `JournalSink`, `egress.rs:444-474`); a router refusal writes no row (`budget_control.rs:152-160`). |
| D-35.5-06 | Does a Worker subject's halt publish a kernel deny? | **A** no: the proxy's reservation check is the enforcement; the halt row's `deny_published` stays false for a subject no scheduler id carries, and the run guide says so. **B** the resolver maps a Worker class name to its live Worker pids and publishes the deny to them. | A | `publish_locked` resolves subjects by scheduler id (`budget_control.rs:576-600`; `pid_of` is `resolve_pid`, `main.rs:4125-4132`); a Worker's id is the ordinal `worker-N` (`supervision.rs:2320-2326`); a Worker's provider spend leaves only through its proxy (AD-20). `deny_published` is shown by the door (`crates/maos-control/src/lib.rs:2802`). |
| D-35.5-07 | Is the epoch rechecked immediately before the first request byte, as the router's `before_dispatch` does? | **A** no: `reserve_egress` applies the checks of `admit`; the reservation counts in `C`, so the `(C + K) × M` bound holds. **B** yes: a closed epoch at that point ends the attempt `NotSent` and refuses it `budget_epoch_closed`. | A | Contract: `reserve_egress` "applies the same window, halt, fence, epoch, admissions and outstanding checks as `admit`" (`admit` = `prepare` + `reserve`, `budget_control.rs:256-266`); the router recheck is separate (`:440-455`). B adds a second hook between `begin` and `send`, and under D-35.5-01 A the connect sits in that gap. |
| D-35.5-08 | Where does the ledger record hole 3's closing and what stays? | **A** rewrite 35-4.a in place to the `warn` boundary only (its hole-3 sentence and successor "story 35.5 closes hole 3" removed), add row 35-5.a for Worker enforcement's limits, and a "Closed by 35.5" note in the section header. **B** leave 35-4.a as written and let 35-5.a supersede its hole-3 sentence. | A | `RELEASE-HOLDS.md:487-503` (story 6's "Lifted by 35.6" note is the precedent); 35-4.a says "This story does not close OKR-1 hole 3 … story 35.5 … closes the hole" (`:501`); arch C-4 "Claim boundary opened". |
| D-35.5-09 | How far is a live Worker proven here (story 4's deferred AC8, and the subject bound at spawn)? | **A** in-process witnesses only: a real proxy, meter and scratch ledger driven through `EgressHandle::spawn` with two subjects; the deferred item stays open and story 8's journey makes the real-process Worker call. **B** A, plus one live-Worker test that skips without the T3 substrate (as `cli_wrapper_exhaustion_17_9` does) and closes deferred AC8 where the substrate exists. **C** the story closes only after a live run. | B | The CLI lookup runs before `bind` and the egress spawn (`worker_spawn.rs:1219`, `:1458`, `:1481`), so story 4's test stopped there; the deferred item names this story's launch path (`deferred-work.md:5-7`); C-9 puts a Worker over-budget call in story 8's journey. |
| D-35.5-10 | What does `claim.hole3.metering` judge in a build without `network` (no router guard, no Worker egress)? | **A** `BudgetGate::standing` only, with evidence naming the build. **B** the leg is unavailable there (`SKIPPED`). | A | `egress_usage` and `egress` compile only with `network` and `unix` (`lib.rs:87-90`); the controller's guard is `network`-only (`budget_control.rs:78-123`); the hole-4 leg runs a reduced rule without `network` (`verify_exercises.rs:2126-2143`); `SKIPPED` is never a pass. |

No kernel D-row: the forecast is 0 and HEAD sits at 22,948 tokei, below the 23,000 alarm.

### Cites that drifted (design read at `35a799a9`; re-measured at HEAD `5d73ac40`; the arch doc is not edited by this story)

| Cite in the design | Now |
|---|---|
| `egress_usage.rs:335-360` (`begin`, `Unmetered` unknowns) | `begin` `:334-378`; unlisted route `:347-358`; `count_tokens` `:351` |
| `egress_usage.rs:218-258` (meter mints its id) | `open` `:227-265`, id `:231` |
| `egress_usage.rs:350-358` (`Unmetered` unknown) | `:355-358`, `Unmetered::finish` `:387-389` |
| `proxy.rs:98-119` (`UsageSink::begin` hook) | `StreamEnd` `:84-96`; `Attempt` `:100-105`; `UsageSink` `:108-113`; `UsageObserver` `:116-120` |
| `proxy.rs:921-979` (hook after connect, 502, `NotDelivered`) | connect `:921`; `begin` `:935-947`; latch `:948`; send `:949`; 502 `:951-965`; `NotDelivered` `:962`, `:979`, `:986` |
| `proxy.rs:947-964`; `proxy.rs:948` (`connection.send`) | `:951-965`; `:949` |
| `proxy.rs:1182-1217` (Worker classification) | `vetted_addresses` `:1179-1206`, `vet_resolved` `:1208-1218` (story 3 replaces) |
| `budget_control.rs:220-222` (unbudgeted branch) | `resolve` `:291-339`, branch `:309-314`, zero `:316-318` |
| `budget_control.rs:198-272` (`admit`) | `admit` `:256-266`; `bound` `:347-381`; `reserve` `:388-428` |
| `budget_control.rs:277-312` | `before_dispatch` `:440-455`; `settle` `:458-461`; `settle_usage` `:465-480` |
| `budget_control.rs:314-391` | `tick` `:491-497`; `reconcile_locked` `:500-570`; `publish_locked` `:576-600` |
| `budget_policy.rs:156` (zero refused) | zero accepted since story 4; upper bound `:174` |
| `budget_ledger.rs:184-251` (`budget_attempt` reuse) | schema `:19-28`; `budget_not_dispatched` `:184-198`; `budget_reserve` `:201-229`; `budget_settle` `:235-261` |
| `worker_spawn.rs:1071` (identity read), `:1410-1412` (`bind`), `run_cli_wrapper_manifest` `:1038` | `:1116`; gate `:1120`; `bind` `:1458`; egress spawn `:1481`; fn `:1082` |
| `main.rs:2575,2750-2763` | gate `:2237`; controller `:2751-2765`; resolver and tick `:4123-4149`; `guard_providers` `:4889-4891` |
| `verify_exercises.rs:35-44` | `Spec` `:38-47`; `SPECS: [Spec; 14]` `:50` (story 3 adds a leg first) |
| `RELEASE-HOLDS.md` "new row (opened)" for hole 3 | opened by story 4 as 35-4.a `:501` in the Epic 35 section `:487-503` |
| `egress_usage.rs:11-12` | unchanged |

### Source observations

- Source conflict (assignment wording): the request named C-5 and AD-21; those are the TLS listener (story 9). Ticket 5's design is C-4's "Worker enforcement" and AD-20, as `tickets.toml` references it.
- Source conflict (design against built story 4): C-4 and contract `start_gate_callers` name `budget_standing(subject)`; story 4 built it as `BudgetGate::standing` with `without_entry` for schema-1 Workers (`budget_gate.rs:126-145`). This story calls the built function.
- Source conflict (design against code): C-4's "buffers the request body (at most `MAX_BUFFERED`, 4 MiB)" names the meter's reply-buffer constant (`egress_usage.rs:28`); the proxy's request bound is 8 MiB (`proxy.rs:51`). Criterion 7 keeps 4 MiB as the budgeted limit.
- Source conflict (design against code): the arch grounding and sequence diagram put `begin` after the connect, while contract `order` and the entry's verify line say "no upstream byte". D-35.5-01.
- Source conflict (code against design): `egress_usage.rs:11-12`, ADR-046's 26.3 and 29.3 amendments (`:265-268`), the run guide (`:845-846`) and the test name `budget_worker_metering_and_recovery_never_move_the_24_6_ledger` state that Worker egress is never budget-governed; this story changes that for budgeted Workers (criterion 25; the test stays true for unbudgeted ones, criterion 22).
- Source observation: story 4's Implementation Notes record AC8 proven only up to the Worker's CLI lookup (`deferred-work.md:5-7`), which is before the egress spawn this story binds; D-35.5-09.
