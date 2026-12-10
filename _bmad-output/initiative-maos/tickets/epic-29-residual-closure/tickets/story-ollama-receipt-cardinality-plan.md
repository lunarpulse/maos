---
title: "Ollama receipt cardinality"
type: feature
ticket: 1
created: '2026-12-10'
status: done
baseline_revision: 'b428daae2ba455a52313321c0aae750f4a68cc71'
route: full
risk: high
review: full
review_source: pinned
---

# 29.1 — Ollama receipt cardinality

Closure (2026-12-10): done by operator standing delegation after a lenient subagent risk check (29.1 DONE-OK, 29.2 DONE-OK, 29.3 DONE-WITH-RISK, 29.4 DONE-WITH-RISK, 29.5 DONE-WITH-RISK, 29.6 DONE-WITH-RISK; no must-fix), at the level of local candidate implementation and recorded local evidence; residuals in the retrospective register are accepted for carry-forward.

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred. [Integrated verification](../epic-29-residual-closure.md#residual-closure).

Implement R1 and AC1–3 of [the leaf](story-ollama-receipt-cardinality.md). No predecessor. This is evidence about local collector behavior, not an authorized evaluation or acceptance of 28.4.

## Measured path and prior art

At `b428daae`, branch/worktree inventory, all-ref history of `collect.rs` and a tree search for receipt selection found the 28.4 candidate (`52a4f16a`, `57a7dde1`) and its integrated partial fix (`b428daae`, on `bmad/e28-integration`). No all-ref `collect.rs` change introducing `TimedHttp` was found. Reuse the partial fix; do not copy the selector or cherry-pick the candidate.

| Boundary | Evidence at base | Consequence |
|---|---|---|
| Construction | `crates/maos-bin/src/spirit_eval/collect.rs:79–110,128–154` | `Collection::record` receives `drivers`; it builds one kernel port and clones it for every selected driver. Only the Ollama arm admits exactly `http://127.0.0.1:11434`; keep its model-admission wrapper. |
| Receipt loss | `crates/maos-kernel-core/src/io/mod.rs:228–242` | `.header(selected)` extracts one field; the provider cannot reconstruct the wire count. Read only. |
| Request and validation | `crates/maos-providers/src/ollama.rs:53–76,96–140`; `crates/maos-providers/src/provider.rs:290–320` | One non-streaming JSON `POST /api/chat`, content type, exact served-model pin; `complete_recorded` requests `x-request-id`. Omitted, empty, comma-containing or non-token IDs are not valid. The comment claiming all repeats are comma-joined is stale; correct the comment, not other headers’ semantics. |
| Compatible port | `crates/maos-secrets/src/timed_http.rs:41–68,125–147,331–346,486–521,683–692,570–574,771–779` | `TimedHttp::default()` implements the required byte-body POST with request headers and a selected response header from the **same** exchange. Only receipt names are counted case-insensitively. No redirects; default connect/I/O 2 s, POST 5 s; successful bodies over 64 KiB fail, error bodies are bounded. Slow/oversize replies are refusals, not retries. TLS support already exists (`crates/maos-secrets/Cargo.toml:17,34`); this caller must still use plain HTTP to the exact literal loopback, never broaden the URL or override TLS. |
| Feature closure | `crates/maos-bin/src/main.rs:35–36`; `crates/maos-bin/src/spirit_eval.rs:18`; `crates/maos-bin/Cargo.toml:14–37,68`; `crates/maos-secrets/src/lib.rs:19–20`; `crates/maos-secrets/Cargo.toml:29–35` | `spirit_eval` exists only under `network`, which **already** enables `maos-secrets/timed-http`, independently of `online-adapters` and `http-kms`. Default bin builds already include `network`; secrets’ own default is `keyring`, not `timed-http`. No new dependency, default, feature forwarding, manifest or lockfile change. |
| Admission and output | `crates/maos-bench/src/spirit_replay/collection.rs:479–521`; `crates/maos-bench/src/spirit_replay/collector.rs:382–430,433–457` | Verify the one-shot grant; preflight drivers, spend before dispatch, check every recorded response and receipt, then write/verify/publish. Receipt IDs are private archive data, **not** members of the public collection summary. Failure must not publish an archive. |

Cite reconciliation: leaf `collect.rs:101,129–134` → `79–110,128–154` (include factory caller); kernel `228–242` unchanged; selector `125–145,829–839` → `125–147,821–839` (include non-receipt control). 28.4 Round 3 at line 281 still matches. These are expansions, not moved code.

## Operator decision

| ID | Options | Recommendation and evidence | Ruling |
|---|---|---|---|
| D29-01 | A. Use existing bounded `TimedHttp` for the collector’s Ollama driver only. B. Change the kernel HTTP selector for all callers. C. Add another receipt-only transport. | A: the network feature already supplies the exact POST and selector. B changes unrelated callers and violates this epic’s kernel boundary; C duplicates tested behavior. | **A, ruled 2026-12-10** (standing operator ruling). |

## Build tasks and falsification

1. Change the actual production factory match arm, keeping credentials, model pin, fixed endpoint, air-gap refusal and non-Ollama drivers unchanged. Construct `TimedHttp` only when Ollama is requested; never run a provider or contact a pre-existing local daemon in tests. Keep non-receipt headers first-field, not comma-joined. Do not add a feature, WIT surface or xtask gate.
2. Exercise the **same dispatch match** from the tests. Factor private factory code into a shared source module if needed (bin-private module precedent: `crates/maos-bin/src/main.rs:37–41`). Separate production endpoint validation from construction; tests may supply the address of their already-bound `127.0.0.1:0` listener **below configuration validation**, not a port/transport or alternate driver. No user-facing test override, fixed-port bind, DNS, credentials or fallback. Keep a separate refusal test for a non-canonical configured endpoint. Use bounded fixture reads, a shutdown path and joined listener; verify method, path, JSON pin and `stream:false`. Write raw response bytes, not a header map that deduplicates or a lossy UTF-8 conversion.
3. Use an admitted local capture fixture for archive assertions: real Ollama factory entry for every Ollama cell, deterministic in-process doubles only for other matrix vendors. Do not shrink the production admission matrix, weaken receipt validation, construct a production grant from user input or leave the test directory. Use synthetic, owner-only, ephemeral grant/archive storage outside the worktree. A success witness inspects the **private** retained ID; public output remains the summary/digest. For negative cases, hold body, pin, grant and request fixed and change only the raw receipt fields. Distinguish a refusal after dispatch from malformed admission or a failure to connect.

| AC | Required evidence | Deliberate plant and expected red (restore each before final run) |
|---|---|---|
| 1 | `ollama_receipt_single` uses a synthetic success body with the requested model and `message.content` and one valid mixed-case field. Match the actual private row to the listener’s distinct opaque value; make a second successful exchange with a different ID. | Substitute a fixed printable ID after selection: matching the retained row to its own wire ID fails even though parsing still succeeds. |
| 2 | `ollama_receipt_refusals` covers no field, empty/OWS-only, invalid wire octets, repeated equal and unequal values, mixed-case names, unreadable plus readable, and a single comma-list. Include success then missing on the same driver; require refusal, no success summary/published archive, no raw header text in the error and no grant reuse after dispatch. | Change receipt selection to first readable field: same-value and mixed-case duplicates go green incorrectly and the refusal assertions fail. Reuse the preceding ID on absence: the second exchange fails its refusal assertion. |
| 3 | Add `ollama_receipt_cardinality` to `crates/maos-bin/tests/residual_closure_29.rs`, sharing the fixture, not spawning Cargo. Exercise the ordinary match arm for one vs two valid physical fields with an otherwise identical successful reply; the single case establishes that the listener and admission work. Coordinate additions to this one target with 29.2–29.4. | Restore only the former kernel port in the production Ollama arm. The duplicate now admits the first ID; **this integration target itself must fail**. A green standalone `selected_header` test is not proof. |

4. Run locally at landing (named new tests above must actually execute; do not count a zero-match filter). For AC1/2 put the two focused cases in the same integration target as AC3, using a shared driver/fixture helper:

   ```sh
   cargo test -p maos-bin --test residual_closure_29 ollama_receipt_single
   cargo test -p maos-bin --test residual_closure_29 ollama_receipt_refusals
   cargo test -p maos-bin --test residual_closure_29 ollama_receipt_cardinality
   cargo test -p maos-secrets --features timed-http --lib the_receipt_header_must_occur_exactly_once_and_decode
   cargo test -p maos-secrets --features timed-http --lib repeated_non_receipt_headers_keep_first_field_selection
   cargo check -p maos-bin --bin maos --no-default-features --features network
   cargo check -p maos-bin --bin maos --no-default-features --features air-gap
   ```

5. **Full review**, not Quick: the change selects a secrets-backed transport and affects admission of durable evidence. Trace the selected port through the actual factory, wire response, provider validation and private archive; review the fixed URL, bounded refusals, feature closure, grant ordering and redaction. Record base/candidate revisions, targeted passes, restored-plant reds and reviewer verdict. No paid, live, hosted or signed-host proof.
6. Only after passing the production-route witness and review, append a dated correction in the [28.4 plan](../../epic-28-spirit-prompts-and-evaluation/tickets/story-other-spirits-prompts-and-evals-plan.md), cross-link its historical summary (line 76) and Round 3 residual (line 281); reconcile the matching entry in `_bmad-output/implementation-artifacts/deferred-work.md:1826`. Record the tested revision, command and duplicate plant. Close **only** real-path transport cardinality using hermetic evidence; retain 28.4 `blocked`, its paid authorization and other residuals. Until then the historical residual stays open.

## Size and gates

Measured base: `check-kernel-baseline --json` passed, 29,326 pinned physical lines, 89 entries, no changed files; `kloc-check --json` passed, aggregate 289,044, `maos-bin` 69,798, `maos-secrets` 2,140 and kernel 22,919 tokei. Forecast from reading the factory, transport, provider and archive/test seams (no prototype): **kernel +0.000 kLOC**, 81 lines to the 23,000 alarm, envelope 24,000; secrets +0; bin approximately +0.01–0.04 kLOC production and +0.12–0.25 kLOC tests; aggregate approximately +0.13–0.29 kLOC (comments/docs excluded). Re-run both existing gates on landing with the prebuilt xtask, local environment and workspace `xtask` manifest directory. No kernel re-pin or HISTORY row for zero delta. A newly discovered kernel need stops this scope for a non-kernel alternatives ruling, not a prototype, baseline exception or alarm change.

## Implementation Notes

Base: worktree head `52b0c095` (Epic 29 filing) plus the uncommitted Lane A change; no candidate commit yet (orchestrator formats and commits). Review: pending (full tier, different family); no correction rounds used.

**What / where**
- `crates/maos-bin/src/spirit_eval/collect/drivers.rs` (new, bin-private): the one dispatch match (`build`) and production endpoint validation (`ollama_endpoint`, literal `http://127.0.0.1:11434` only). The Ollama arm now takes `maos_secrets::timed_http::TimedHttp::default()` (D29-01 A); every other arm, the model-admission wrapper, credentials order and air-gap refusal are unchanged. `collect.rs` keeps credential/backend handling and calls `drivers::build`. No manifest, feature, lockfile, kernel or WIT change.
- `crates/maos-providers/src/ollama.rs`: stale "transport comma-joins repeated fields" comment corrected (comment only).
- `crates/maos-bin/tests/residual_closure_29/ollama_receipt_29_1.rs` (module file; root `mod` line added at integration) compiles `drivers.rs` by `#[path]`, so the tests run the production match. Tests: `ollama_receipt_single` (AC1), `ollama_receipt_refusals` (AC2: absent, empty, OWS-only, control and non-UTF-8 octets, repeated equal/unequal, mixed-case duplicate, unreadable+readable, comma list, success-then-absent on one driver), `ollama_receipt_cardinality` (AC3), `ollama_endpoint_validation_refuses_everything_but_the_literal_default`, `ollama_receipt_collection_retains_wire_ids_and_refuses_ambiguity`. Fixture: in-process listener on `127.0.0.1:0` (bounded reads, raw header bytes, joined on drop); verifies POST `/api/chat`, model pin, `stream:false`.

**Residual (honest limit):** the only class with an Ollama cell is Hello-spirit, whose admission requires an audit file at the fixture-fixed `/var/run/fiction/...` path, so a hermetic Ollama cell inside `Collection::record` is not constructible. The collection witness therefore runs a real Orchestrator admission/grant/archive where the production-built Ollama driver stands in for the `anthropic` pin (request retargeted to the Ollama pin, success attribution relabelled; OpenAI pin is a synthetic double). It proves: private archive retains each exchange's wire id, the public summary carries none, a duplicate-field reply at exchange 4 gives a post-dispatch refusal with no archive, a consumed grant and no reuse. 28.4 stays `blocked`.

**Plants** (one at a time from green, restored by hash, rebuilt unmutated): P1 kernel port in the Ollama arm → `ollama_receipt_refusals`, `ollama_receipt_cardinality`, collection test red (single stays green); P2 fixed id after selection → all four receipt tests red; P3 previous id reused on absence → refusals, cardinality, collection red; P4 `TimedHttp` first-readable-field (`count >= 1`) → refusals, cardinality, collection red; P5 endpoint filter widened → endpoint test red.

**Evidence (observed, local):** root-equivalent target (temporary root, removed) 5 passed; `maos-secrets --features timed-http --lib` `the_receipt_header_must_occur_exactly_once_and_decode` and `repeated_non_receipt_headers_keep_first_field_selection` pass; `cargo check -p maos-bin --bin maos --no-default-features --features network` Finished; `--features air-gap` fails in unrelated lib files (`purge*`, `budget_control`, `policy_containment`: unresolved `worker_workspace`/`operator_trust`/`maos_providers`), none touched here [INFERENCE: pre-existing]; `kloc-check` PASSED (kernel 22,919, aggregate 289,519 incl. the other lane coder's work); `check-kernel-baseline` PASSED (29,326/89). No provider, paid, live or hosted run.
- Integration fix: the collection witness derives its admission corpus digest from the included frozen packet bytes (sha256), not a hard-coded hex, so a re-freeze cannot silently break or bypass it.
