# ADR-046: Cost Attribution and Reconciliation (FR64 / NFR-Cost-1)

## Status

**Accepted** — ratified at Story 9.3b Task 0 (2026-06-14). binding-v0.5. Supersedes the 2026-06-13 preflight stub; folds in Round-2 rulings (R2–R6, R8), the **sec-redteam sign-off** (SR-1…SR-5), the **operator decision** to ship the observability-not-invoice posture (2026-06-14), and pre-Task-0 closeouts (C0, C1, C2). Implementation pending (Story 9.3b). Determinism discipline inherited from [ADR-028](ADR-028-replay-determinism-trace-shape.md); GDPR machinery from [ADR-026](ADR-026-principal-memory-namespace.md). The kernel re-pin is dogfooded through [ADR-045](ADR-045-governance-audit-artifacts.md) §F6.

## Context

FR64 asks for per-Spirit/per-task/per-principal cost attribution in the Transparency Log; NFR-Cost-1 asks for ≥98% reconciliation against provider billing. Today `TokenUsage` + `ProviderAttribution` are returned by providers then **discarded** at the inference emission site (`crates/maos-kernel-core/src/inference/mod.rs:350`); there is **no pricing model** anywhere; `task` and `principal` are not in the inference ABI; reconciliation "against provider billing" is untestable in CI as written (the untestable-non-oracle failure mode killed in ADR-028 / Story 9.2b F3).

A sec-redteam review (3 adversarial lenses, 2026-06-14) examined the proposed lineage-derived attribution against the code and **falsified two load-bearing claims**, forcing a posture change:

- **The attribution source is influenced by the attributed party.** Principal is derived from the pid-keyed, lifetime-cumulative `principal_ids_for_spirit_pid` over `principal_index`. `validate_namespace_write` now rejects empty and NUL names, and principal-write enforcement authorizes by pid, not by individual principal. A Spirit authorized to write principal namespaces can influence its proxy set; "never caller-supplied" applies to the inference request, not the write path.
- **The source is lifetime-cumulative, not per-call.** `principal_ids_for_spirit_pid` = `SELECT DISTINCT principal_id … WHERE writer_spirit_pid = ?`, **no time/session bound**. `Resolved(single)` is the transient case; cumulative `Ambiguous` is the steady state for a multi-tenant Spirit; an inference-only Spirit returns `[]`.
- **No session-principal concept existed** at the 9.3b decision. Superseded by 20-14: the L1 reader reads schema 1 and 2, and the L2 kernel landing writes schema 2 frames from a root-bound session scope (a boot `MAOS_SESSION_PRINCIPAL`).
- The originally-named compensating control (reconcile per-principal vs provider invoices) is **structurally blind**: the provider bills a single host API key with no principal breakdown, so the only reconcilable quantity is the aggregate host total, which nets out all cross-principal mis-attribution.

**Operator decision (2026-06-14):** ship the **observability-not-invoice** posture. With no per-principal invoice emitted, the spoofable/smeared/blind-control risks cannot cause financial mis-billing — they degrade only a clearly-labeled, coverage-reported signal.

## Decision

### 0. POSTURE — cost attribution is a provenance-tagged OBSERVABILITY signal, NOT a per-principal invoice

This is the governing decision. Everything below serves it. FR64 v1.0 produces a cost *observability report* with honest coverage reporting and a `host-unallocated` pool; it does **not** emit a per-principal charge.

### 1. R4 — kernel emits RAW dimensional facts; money is computed read-time

Kernel-core **never multiplies tokens by price** (pricing is policy; policy mutates; a price baked into an append-only journal is wrong the moment the price-book changes). The journaled cost frame carries quantities + identity only — **no `cost_micro`/`usd_micros` field**. `ProviderPricingConfig` (static `(provider, model) → {input_per_1k, output_per_1k}` in micro-USD, loaded at init, **no live fetch**) is a *type* in `maos-domain`, *consumed* at reconcile-time in `maos-audit`, **never imported by kernel-core**.

### 2. R6 — extensible cost-frame shape; CPU-time / storage-I/O deferred to v1.1

Cost-dimension quantities ride `dimensions: BTreeMap<CostDimension, i64>` (integer units) on a `schema_version: u16`-stamped payload; identity (`provider`, `model`, `principal`, `spirit_pid`, `ts`) are explicit struct fields.

- **`BTreeMap`, never `HashMap`** — nondeterministic serialization order would break ADR-028 byte-identity replay on day one.
- v1.0 dimensions = `TokensIn`, `TokensOut`. **`UsdMicros` is NOT a journaled dimension** (money is read-time, §1).
- **CPU-time and storage-I/O are DEFERRED to v1.1** (neither exists today). The extensible shape makes the addition purely additive (new enum variant + new map key; absent keys were never serialized, so existing journaled frames stay byte-identical). A **forward-read-tolerance test** (a synthetic frame with an unmodeled dimension key the reader must tolerate, not panic) ships in v1.0 as the insurance on the deferral.

### 3. R3 — root-bound `task_ref` (20-14 amendment)

The 9.3b decision dropped `task_ref` because neither a request id nor an SCB
marker was an authoritative task source. Story 20-14 instead binds the root's
turn or pass scope to the minted token (D-20-14-01 A / -02 B). It never takes
the task from an inference request or fabricates a pid/time key. L1 added the
forward-compatible frame-body reader; L2 landed the writer: the root binds the scope on the cap-token ring at mint (`CapTokensShardRing::bind_cost_scope`) and the emission reads it by the verified token id, writing `task_ref` and `schema_version: 2`.

### 4. R2 / SR-4 — principal attribution: tagged, non-fabricating, count-not-members

Principal is resolved at emission via `principal_ids_for_spirit_pid(req.spirit_pid)` as `PrincipalRef::{ Unattributed | Resolved(id) | Ambiguous }`, carrying `attribution_source: write-target-proxy` + `attribution_confidence: {exact|ambiguous|unknown}`:

- empty ⇒ `Unattributed` / `unknown` (the frame still emits), single ⇒ `Resolved` / `exact`, N ⇒ **`Ambiguous` carrying a COUNT + `ambiguous` marker — never the member identifiers** (recording `{alice,bob,carol}` against one event is a cross-tenant linkage leak and multiplies the un-erasable channel).
- The kernel **never splits / pick-firsts / fabricates**.
- The field is **never named or typed "the authorizing principal"** — it is a write-target proxy, and the governance/audit record must not assert it as authority (it would be a plausible-looking falsehood with full append-only weight).

### 5. SR-1 / SR-2 — billing posture: observability, not invoice

- **Only high-confidence `Resolved(single)` is attributed to a principal.** `Ambiguous` + `Unattributed` cost rolls into an explicit **`host-unallocated`** line. **No N-way split, no per-principal charge.**
- The report surfaces an explicit **`attributable_fraction`** coverage metric (per-spirit + host-wide), so operators see the limitation instead of it being laundered into confident per-principal numbers.
- The proxy's pid-keyed, Spirit-influenced write-path caveat is acceptable **only because** no invoice is emitted; SR-1 per-principal write-path authorization remains a tracked follow-up (§10), not a 9.3b blocker.

### 6. R5 — integer micro-units; accumulate then round once

Cost is computed read-time in **integer micro-USD — no `f64` anywhere in the accumulation path**. Tokens are `u64`; `price_micro_per_1k` is `u64` ($0.003/1k = 3000). **Accumulate `tokens × price_micro_per_1k` as `u128`, divide `/1000` ONCE at the window boundary** — round-per-call-then-sum systematically under-bills (e.g. price 1 micro/1k, 600 tokens ×3 → per-call floor `0+0+0=0` vs sum-then-round `1800/1000=1`), a monotonic revenue leak. `u128` avoids overflow at scale. This is why §1's raw-facts split is *required*, not merely cleaner: per-call money in the journal would bake the leak in permanently.

### 7. F9 — independent oracle; the CI gate is exact, not fuzzy

- **Independent golden cost vectors** (~15–20 scenarios), `expected_micro_usd` computed by a route that does **NOT import the pricing function** (anti-tautology), asserting **sum-then-round** (replicating the §6 accumulation order — this is what catches a reconcile that regresses to round-per-call). Coverage: single-call, multi-call, multi-provider, multi-model, zero-token, cache-hit.
- **Property tests** on aggregation + rounding (round-per-call vs sum-then-round drift, monotonicity, `.5`-boundary determinism, no `f64`).
- **CI gate = 100% / deterministic** against a committed synthetic price-book fixture (the arithmetic is exact-to-rounding; "≥98%" is NOT a CI threshold).
- **Operational ≥98% reconciliation = a weekly sampling runbook, explicitly NOT a CI gate, and re-scoped per SR-2 to an AGGREGATE price-book/token-count control** (`Σ(attributed) vs host-invoice-total`). It does NOT and cannot validate per-principal correctness (no external per-principal ground truth exists). The runbook text must state this limitation; no gate is labeled "best-effort". This layer catches a provider changing rates under you — which no synthetic fixture can.

### 8. SR-3 (CRITICAL) — extend the forget cascade to every new principal-bearing frame kind, in this story

Because `principal_id` is journaled (the point of the signal), it must stay erasable. The cascade (`MemoryManagerAdapter::forget_with_reason`, `crates/maos-kernel-core/src/memory/mod.rs:113`) is currently frame-kind-specific (Distillate only). It **must be extended** to cost-attribution and every principal-bearing governance frame, **landed in this story**:

- Insertion point (closeout C0): replicate the distillate-scrub step (`:208-227`) for cost/governance frames. Discovery is a **clean indexed query** (principal_id is a structured field, not a body scan). New `*_frames_for_principal` + `scrub_*` methods live in **maos-iac** (off-baseline); the kernel-core touch is the orchestration call only. Wire the redacted frame-ids into the cascade payload, `ForgetReceipt`, and the **erasure proof pre-tree** (`crates/maos-audit/src/erasure/proof.rs`).
- **Test:** emit a principal-bearing 9.3b frame for P → `forget(P)` → assert P absent from BOTH `principal_index` AND every 9.3b frame kind in the journal AND **byte-identity replay still passes post-scrub**.
- **If this cannot land in 9.3b, emit NO principal-bearing frames in 9.3b** — append-only + byte-identity replay makes any gap permanent and irreversible (no follow-up can fix it).

**20-14 L1 amendment (erasure scope, value-only; round 3).** The cascade scrubs string **values** after JSON decoding (so escape spellings such as `\u0061lice` and quoted principals match) and never deletes or rewrites object keys, so a principal id that equals a schema key name (`model`, `tokens`, `Resolved`) cannot damage any frame. For cost frames (kind 29) the erasable values are `principal.principal_id`, `task_ref`, `session_principal`, `provider` and `model`; a frame is selected when the forgotten principal matches any of them as a whole token, and all matching values in a selected frame become `[REDACTED]` while dimensions and schema fields stay (the frame remains parseable; a redacted provider/model is priced as unpriced). **Accepted trade-off:** a principal id equal to a real provider or model name erases that value in every frame carrying it; whole values are replaced, not substrings. Governance frames (kind 28) are **not** exempt: ADR-045's zero-principal-nexus note applies to `ModelProvenancePayload` only (`governance.rs:117-126`); spawned-frame authorization receipts quote guest frames and scope strings, so nested string values are value-scrubbed. Preserved by explicit field and value form, never by key name alone: the typed `/event/governance_type` tag (valid `GovernanceEventKind` variant), the ABI-extension `/event/status` (valid `RatificationStatus`), the ManifestDeclaration `/event/manifest_sha256` and `/event/publisher` (canonical colon-hex per `decode_declaration_bytes`), the fixed receipt fields `event`, `kernel_verdict`, `trusted_intent`, `trusted_origin`, and `sha256`, `supersedes`, `schema_content_hash` **only** when the value is a 64-digit hex digest (a non-canonical value there is erased; `register_schema_lifecycle` rejects non-canonical digests at ingress). A principal equal to any other kind-28 value, including a unit-variant tag inside quoted claims (for example `TaskAssign`), erases that value. Discovery (including the raw-bytes prefilter, which kinds 28 and 29 bypass), replacement and the late-window certification predicate use one function.

**Operator-visible privacy limits (not closed here; tracked in `deferred-work.md`):** matching is exact and case-sensitive on decoded values, so case variants (`ALICE@x`), zero-width or format-character infixes and homoglyphs of a principal id are not found by `forget` for any frame kind and are still certified as complete; the `from_spirit_id`, `to_spirit_id` and recipient columns of a row are outside erasure, so a Spirit named like a principal keeps that name in those columns.

### 9. AC6 — erasure↔lifecycle join (shared `schema_id`)

The erasure record stamps `schema_id` + `schema_version` (the schema in force at erasure-execution time, read from the [ADR-045](ADR-045-governance-audit-artifacts.md) §R10 registry — **closeout C2: AC6 depends on R10, sequence R10 → AC6**), via additive fields on `ForgetReceipt` + the cascade payload (both already extensible), bytes-identical for existing entries (mirrors 9.2b F1). The lifecycle stream and the erasure stream key off **one canonical `schema_id`** covering the set of erasure-class lineage ids (Art.17 / legal-hold / retention), with a test that fails on a divergent `schema_id` for the same claim.

### 10. SR-5 — proxy debt recorded; the real fix is per-call principal binding

The 9.3b write-target reverse-lookup proxy is not an authority. Story 20-14
landed per-call binding through the root's token-bound scope (L2): a bound
`MAOS_SESSION_PRINCIPAL` is journaled as `session_principal`, `Exact`, and the
proxy is not queried; with none bound the proxy remains the tagged
`write_target_proxy` fallback. The session principal is operator asserted at
boot, not an authenticated end-user identity.

SR-1 write-path authorization remains a separate follow-up: `validate_namespace_write`
does not establish per-principal authority. The 20-14 session binding does not
close that debt.

## Consequences

- **Kernel-core delta ~60–100 LOC** (closeout C1 — supersedes the stub's ~70–120 *and* Round-2's ~46–64): FR64 emission ~28–40 + FrameKind 28 ~18–24 + **SR-3 forget-orchestration call + AC6 erasure-payload stamp ~15–35** (both touch `forget_with_reason`). Bulk of cost-compute/pricing/scrub work stays off-baseline (maos-domain/maos-audit/maos-iac). **Re-pin target ~21400–21440** (from 21336), jointly with FR62 (FLAG-Winston), recorded as the first ratified `AbiExtensionProposal`.
- NFR-Cost-1 splits into a deterministic CI claim (100% vs synthetic price-book) and an operational claim (aggregate ≥98% vs real invoices, runbook) — errata applied to `requirements-inventory.md`.
- The cost report is **coverage-honest, not an invoice**: a real `attributable_fraction` < 1 is expected and surfaced, not hidden.
- The SR-5 / R3 binding is landed by 20-14 (reader in L1, token-bound writer in
  L2); the proxy remains a tagged fallback. No
  `InferenceRequest` correlation id is introduced.

## Gate

- **CI cost-reconcile oracle**: integer micro-units (no `f64`), independent golden vectors (no import of the pricing fn, assert sum-then-round), rounding/aggregation property tests, 100% vs synthetic price-book fixture.
- **Billing-posture assertions**: no billable/attributed record for cardinality ≠ `Resolved(single)`; `Ambiguous` journals a count not members; `attributable_fraction` surfaced.
- **SR-3 forget-cascade coverage test**: `forget(P)` clears P from `principal_index` + all 9.3b principal-bearing frames + byte-identity replay passes.
- **Forward-read-tolerance test** for an unmodeled cost dimension (R6 deferral insurance).
- `cargo xtask check-kernel-baseline` green at the jointly re-pinned figure (~21400–21440).

## Sign-off required

sec-redteam on **F8 (principal semantics)** and **F9 (cost oracle)**. **Recorded 2026-06-14: F8 = SIGNED OFF under the observability-not-invoice posture** (SR-1, SR-2, SR-4, SR-5 satisfied by scope; **SR-3 is the one Critical blocking gate** dev must clear). F9 oracle design signed off (R5/R6/§7).

## Amendment — Story 24.6: budgets as policy and the overshoot bound

**Scope.** Enforcement is of PRICED inference attempts routed through `MultiProviderRouter`
drivers of a budgeted Spirit, not of tokens, CLI report rows or invoices. Worker CLI egress and
every other path that does not pass a registered driver are excluded: the bound makes no claim
about them. A daemon with `MAOS_BUDGET_POLICY_FILE` wraps EVERY registered driver
(`guard_providers`); an unguarded driver would be a billable path outside the bound.

**Units.** Money is integer micro-USD. A price is micro-USD per 1,000 tokens, so spend is a
weighted numerator `Σ(tokens × price)` compared with `1,000 × limit` without intermediate
rounding. A budget breaches on strict `spend > limit`; equality is not a breach. The window is the
UTC calendar month `[start, end)` of the wall clock; a limit applies per configured Spirit id and
window (not per boot/PID), with an immutable price book per policy file; a new window starts at
zero with no carryover and closes any pending halt of an earlier window.

**Covered attempts and timing origin.** Each actual `Provider::complete` attempt (a fallback
list that repeats the primary id is several attempts) is admitted by the guard BEFORE the driver
is reached and durably reserved at its worst-case liability: prompt bytes (a token carries at
least one byte) × input price + `max_tokens` × output price, which must be ≤ `M`. The timing
origin of an epoch is the last SUCCESSFUL reconciliation tick. Admission closes `Δ` after it even
if the reconciler stalls; a tick renews the epoch only if the subject is within its limit with
no pending halt.

**Unknown expenditure.** A successful attempt settles at the priced actual usage of its
response. A failed, cancelled or crashed attempt is not a refund: its reservation stays charged
as unknown spend and is never released by elapsed time. A restarted controller admits nothing
until its first successful tick and re-derives its restrictive state (pending halts and their
denies) from the ledger before serving.

**Derivation.** Let the last settled tick find `spend ≤ limit`. Admissions after it are at most
`K` per epoch, and at most `C` attempts are in flight at once; every attempt is charged at most
`M` (settlement above the reservation can only come from a provider ignoring `max_tokens`, which
the reservation cannot cover and which this amendment does not claim to). Hence the excess over
the limit before admission shuts is at most `(C + K) × M`; with attempts already outstanding at
the tick counted in its spend at their reservation, the tested sequence is `K × M ≤ (C + K) × M`.
No new paid attempt starts later than `Δ` after the last successful tick, whatever the
reconciler does; attempts already in flight may settle later. Hermetic values: `Δ = 1 s`,
`K = 2`, `C = 1`, `M = 1,000` micro-USD (excess ≤ 3,000 micro-USD); production values are explicit
policy values. No claim bounds invoice variance or provider-side billing.

**Override and restart.** An override raises the absolute limit of ONE subject and window for the
halt it names, with the version it read; the new limit, the version step, the halt's resolution
and the Approval Decision Log row (verified actor, intent, subject, old and new limits, versions)
commit in one transaction, and headroom exists only after that commit. A budget halt lives in
its own `bh-` id namespace and is resolvable only by the budget verb (human-only: a shared
bearer is refused). A coincident PDP deny on the same key survives the budget's release (the
deny sets are composed from per-source state, not swapped wholesale); restart restores the
decision, never a second increment.

## Amendment — Story 26.3: Worker egress usage metering

**Observation point.** Each Worker's egress proxy (created by the daemon with the Worker's PID
and task id bound) may observe the reply stream it already forwards to that Worker, with a
bounded, format-aware reader (D-26-3-01 A, ruled 2026-12-10). Only attempts whose request was fully
sent upstream to a daemon-configured provider endpoint (the public Anthropic and OpenAI hosts by
default) on a route that provider serves for inference (`/v1/messages` and its OpenAI-compatible
`/v1/chat/completions` for Anthropic, read in the chat schema and charged as Anthropic;
`/v1/chat/completions` and `/v1/responses` for OpenAI) are metered; refusals before dispatch,
health checks, other routes and granted hosts that merely answer on an inference path are not.
The reader retains two counts and flags; never headers, URLs, bodies, credentials or the reply's
`model` text (a row's provider is the configured endpoint's family and its model is the fixed
`unavailable`, so an operator prices Worker spend under that model until a daemon-configured model
is bound to the Worker). It buffers at most 4 MiB of one JSON document, SSE line or leading
whitespace, and reads only the route's designated fields without building the rest of the reply. There is no second
TLS interception layer and no extra provider request. Forwarding is unchanged.

**Actor and row.** The sink is bound at proxy creation: the PID (envelope and payload) and the
task id come from the daemon, never from the reply. The Worker's principal is not bound there, so
it is written `Unattributed`/`Unknown` (reported `host-unallocated`), not the orchestrator. One
`CostAttribution` frame (`intent` `cost:worker-egress`) is confirmed per attempt on every exit
path; an unconfirmed write is typed failure evidence on the proxy and is never retried against the
provider. Metering writes no budget-ledger row and does not reconcile frames against the 24.6
ledger.

**Unknown semantics.** Usage is the provider's validated input and output token counts (a
non-negative integer within `u32`; latest cumulative value wins, so a restated final SSE event is
not billed twice; reasoning tokens are already inside the output count). Both counts must come
from one usage object under the route's own keys (`input_tokens`/`output_tokens`, or
`prompt_tokens`/`completion_tokens` on chat completions); only Anthropic's split across
`message_start` (input) and `message_delta` (output) is allowed. A stream counts only with the
route's completion evidence (Anthropic `message_delta` and `message_stop`, chat `[DONE]`,
Responses `response.completed`); events are valid only in order (Anthropic start, deltas, stop; one usage object and one completion per chat or Responses reply), and contradictory evidence (an early stop, a second start, a duplicate completion, a recognized `event:` name that disagrees with its data) is `invalid`; a provider error event, by name or by data, is `invalid` and sticky; a stream that ends
without the evidence is `missing`. If both counts are not read, the frame
carries no dimensions and a closed `usage_unknown` reason (`missing`, `invalid`, `oversize`,
`unsupported`, `interrupted`, `client_gone`, `not_delivered`). The reader counts these attempts in
`usage_unknown`, apart from known zero, an unknown principal confidence, a decode warning and an
absent row, and prices nothing for them. Frames without the marker read as before.

**Unpriced.** No model is bound to a Worker, so a known row with positive tokens carries an
`unpriced` marker and no numeric cost; `maosctl audit cost-reconcile` counts them per row as
`unpriced`, apart from a known zero, and every cost figure it prints is priced-only.

**Limits.** This is observability, not an invoice or enforcement: the 24.6 bound `(C + K) × M`
still covers guarded, priced driver attempts only and assumes the provider honors its output
ceiling; a failed or crashed attempt is not a refund. A provider failure status is recorded as
`not_delivered` (unknown, not asserted unbilled); the observer is armed before the request write, and dispatch admission is checked under the lock that latches a failure and shuts every registered connection, so no write starts after a latch. Anthropic cache-token dimensions are not read (27.2 semantics).

## Amendment — Story 29.3: write-ahead attempts and a daemon-bound model

**Write before dispatch.** Each metered inference attempt (a POST on a bound provider endpoint,
inference or otherwise unreadable, never count-tokens) gets a daemon-minted opaque attempt id and a
pending row in the Transparency Log database (`egress_attempt_pending`), committed under WAL with
`synchronous=FULL` before the proxy writes the first request header. A row holds the id, the owner
process and boot, the Worker pid, the dispatch time and the typed-unknown cost body the attempt
becomes if nothing settles it: no URL, query, route, header, prompt, reply, credential or free-form
error. If the commit fails the request is refused with the closed reason `usage-journal-unavailable`
and nothing is sent; the next request asks the journal again. A cut between the commit and the
write is conservative evidence of uncertainty, not a claim that the provider accepted or billed it.
Cost: one extra synchronous WAL commit per metered dispatch; no latency target is claimed (the
focused test records median and p95 against an unmetered request on the same fixture).

**Settle once, recover never by resending.** Settlement inserts the normal kind-29
`cost:worker-egress` frame (original boot, Worker pid and dispatch time) and removes the pending
row in one transaction conditional on the row; a failed transaction keeps neither and nothing is
retried upstream. When a daemon starts, before it accepts Workers, rows left by a prior owner become
the stored unknown with the closed reason `attempt_unsettled`, no dimensions and no cost; a row owned
by the running process and boot is never reclaimed, and a second pass finds nothing. A recovered
attempt is attributed to its dispatch month. `maosctl audit cost-reconcile` reads the unresolved
rows of its month even before any restart, as the same unknown, and reads each attempt once: the
pending rows are read first and an attempt whose frame is already settled is collapsed by its attempt
id. It never mutates, retries or debits. A historical database without the table has none. A forget
of a principal or task identity also scrubs pending rows with the cost-frame predicate, so a
forgotten value cannot come back through recovery (a held principal is left as is).

**Daemon-bound model.** The optional `[grant.egress_models]` table of a `[[grant]]` in the operator's
host-grant file (`provider = "model"`, providers `anthropic` and `openai`, identifiers of at most 128
characters from `[A-Za-z0-9._:+-]` (no `/` or `@`, so no URI or userinfo form)) binds a model to the exact `(attested_image, signing_key_id)`
of that grant. A duplicate grant key (bound or not), an unsupported provider or a malformed, oversized or
token-shaped identifier (a run of 32 or more hex digits in either case, or a credential prefix)
rejects the whole set, which then binds nothing. The grants file is read once and capped at 1 MiB
(a larger file is refused and only built-in grants apply). The binding for the admitted grant is snapshotted
into the Worker's meter at spawn (later changes reach only later Workers) and applies to attempts on
that provider's endpoint. A verified publisher identity is not available outside the kernel, so pricing applies only when the
resolved command is the grant's attested image AND exactly one grant (built-in or operator) names
that command; with two or more candidate grants the manifest's author would choose the model, so
the row stays unpriced. The row's model is the configured pair; neither the request, the reply's
`model`, the Worker environment nor a manifest field selects it, and the reply still supplies only
token counts. The row stores raw validated counts and no money: the report prices them at read time
from the operator's price book with the existing lookup. A bound row with no price, a Worker with no
binding, or a binding for another provider is explicitly unpriced; a measured zero is known;
incomplete usage is an unknown with a reason and no dimensions, priced or not.

**Controls and limits.** The model is the operator's configuration of what a grant runs, not
evidence of what the provider billed: a Worker whose provider serves a different model than the
configured one is priced at the configured rate, and nothing here enforces or verifies that. Neither
the journal, the observer, recovery nor the report reserves, settles, refunds, halts or rotates a
price book; the 24.6 guarded driver is the debit owner of router attempts, and a Worker whose subject
the daemon bound to a budget has its meter as the debit owner of its own attempts (Amendment —
Epic 35, story 35.5); an unbudgeted Worker is metered, never held. Cache-token dimensions, live pricing and invoice reconciliation remain
out of scope.

Example (`MAOS_HOST_GRANTS`, then `maosctl audit cost-reconcile --pricing prices.toml`):

```toml
[[grant]]
attested_image = "agent-cli"
signing_key_id = "Vendor"
permitted_egress_destinations = ["api.anthropic.com"]

[grant.egress_models]
anthropic = "model-a"          # priced from the book's (anthropic, model-a) entry at report time
```

A Worker admitted on that grant reports a row `anthropic/model-a` with its token counts and a price;
a Worker on a grant without the table reports `anthropic/unavailable` with the count and `UNPRICED`;
an attempt a dead daemon never finished reports as `unknown` with no tokens and no price.

## Amendment — Epic 35, story 35.4

Amended 2026-12-21 by `pch/35.4`. The enforcement scope above (budgeted Spirits only) changes when `budget_refusal` is `refuse`: a Spirit with no policy entry is then refused at start and at a router attempt (`budget_absent`), and a zero limit is a valid budget that refuses every attempt (`budget_zero`). The decision is [ADR-074](ADR-074-budget-precondition-to-start.md).

## Amendment — Epic 35, story 35.5

Amended 2026-12-21 by `pch/35.5`. The statement above that Worker CLI egress is not budget-governed holds only for a Worker with no budget subject (`warn`-unbudgeted, or schema 1): it is metered and journaled exactly as before. A schema-2 Worker whose class name has a policy entry is bound to that subject at spawn, and its meter reserves, refuses and settles its provider POSTs in the 24.6 ledger before the upstream connect (one debit owner per attempt: `WorkerMeter` for Workers, the guarded driver for router calls). For such a Worker the egress cost frame and the `budget_attempt` row share one attempt id, and settlement also reads the Anthropic cache-creation and cache-read input counts, priced at the row's input rate. The decision is [ADR-074](ADR-074-budget-precondition-to-start.md), Amendment — Story 35.5.
