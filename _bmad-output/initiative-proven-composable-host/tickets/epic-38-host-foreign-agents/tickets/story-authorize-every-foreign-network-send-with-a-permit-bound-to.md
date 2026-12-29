---
id: 3
type: story
title: "Authorize every foreign network send with a permit bound to the actual request"
parent: epic-38-host-foreign-agents
covers: [R3]
okrs: [OKR-3]
invariants: [INV-2, INV-3, INV-11]
context: [crates/maos-egress/src/proxy.rs, crates/maos-egress/src/upstream.rs, crates/maos-bin/src/egress.rs, crates/maos-bin/src/egress_usage.rs, crates/maos-bin/src/egress_budget.rs, docs/controls/failure-modes.toml]
after: [2, '35.3']
refined: false
hitl: false
risk: high
---

# Authorize every foreign network send with a permit bound to the actual request

## Description

A foreign run's proxy is built from a profile whose constructor takes an `OperationGate` by value, and holds credentials per exact vetted provider authority and none for any other destination. Before sending, the proxy builds one operation from the vetted destination, the effective head and the one buffered body it holds; the gate checks run liveness, capability and scope, policy and, as immediate refusals in this story, an active halt and a required approval, appends the decision row (with a Host-issued `operation_id`) and returns a one-use permit over the whole operation. The send recomputes the digest and re-reads halt and stop state at that instant. Free routes (non-POST, non-provider destinations, token counts, anything the meter calls Unmetered) are decided like billable ones. The meter still runs after the gate and reserves before upstream bytes; a zero budget refuses a paid attempt there, and a request with no output cap is refused `budget_liability` because the real agent sends `max_tokens` only when its model entry sets it. Existing CLI Worker proxies are unchanged. Refusals of a foreign lease, including those before the gate, log only a closed reason and Host-owned identifiers through a foreign sink, never the requested destination. The proxy's buffering, transfer-encoding and redirect refusals are preserved, and a streamed (server-sent events) reply is still forwarded chunk by chunk and settled from its final usage chunk. Adds the row `foreign_operation_gate` and the `foreign.<run>.op.<seq>` rows.

## Requirements

- **R3.01 — gate required:** The foreign proxy constructor shall require an `OperationGate` by value.
- **R3.02 — ungated build:** IF code constructs a foreign proxy without an `OperationGate`, THEN the compiler shall reject the build.
- **R3.03 — credential binding:** The foreign proxy shall hold each credential against one exact vetted provider authority.
- **R3.04 — provider credential:** WHEN sending to a vetted provider authority, the foreign proxy shall attach that authority's credential as `Authorization`.
- **R3.05 — no foreign credential:** IF a destination differs from a credential's exact authority, THEN the foreign proxy shall withhold that credential.
- **R3.06 — operation build:** WHEN preparing a send, the foreign proxy shall build one operation from the vetted destination, effective head, single buffered body.
- **R3.07 — liveness check:** WHEN an operation reaches the gate, the gate shall check run liveness.
- **R3.08 — capability and scope check:** WHEN an operation reaches the gate, the gate shall check capability and scope.
- **R3.09 — policy check:** WHEN an operation reaches the gate, the gate shall check policy.
- **R3.10 — scope refusal:** IF the request authority matches no declared scope, THEN the gate shall refuse `foreign_scope_denied`.
- **R3.11 — active halt:** IF a halt is active at decision time, THEN the gate shall immediately refuse `foreign_halt_active`.
- **R3.12 — approval required:** IF an operation requires approval, THEN the gate shall immediately refuse `foreign_approval_required`.
- **R3.13 — decision row:** WHEN deciding an operation, the gate shall append a `foreign.<run>.op.<seq>:decided` row carrying a Host-issued `operation_id`.
- **R3.14 — permit:** WHEN the gate allows an operation, the gate shall return a one-use permit over the whole operation.
- **R3.15 — decision first:** The foreign proxy shall send no upstream request without a prior decision row for it.
- **R3.16 — free routes:** The gate shall decide non-POST, non-provider, token-count, Unmetered requests the same way as billable requests.
- **R3.17 — single delivery:** WHEN an operation passes every check, the foreign proxy shall deliver the request to its destination exactly once.
- **R3.18 — operation header:** WHERE `foreign_operation_id_header = on` for a declared loopback witness, the foreign proxy shall send the operation id in `X-Maos-Operation-Id`.
- **R3.18a — header only there:** IF the destination is no declared loopback witness or the setting is not on, THEN the foreign proxy shall omit that header.
- **R3.19 — gate unavailable:** IF the gate is unreachable or returns an error, THEN the foreign proxy shall refuse the request with a typed code.
- **R3.20 — append failure:** IF the decision append fails, THEN the gate shall refuse `foreign_log_unavailable`.
- **R3.21 — silent refusal:** IF a request is refused before sending, THEN the foreign proxy shall open zero connections to its destination.
- **R3.22 — digest recheck:** WHEN sending a permitted operation, the foreign proxy shall recompute the operation digest.
- **R3.23 — state recheck:** WHEN sending a permitted operation, the foreign proxy shall re-read halt state at that instant.
- **R3.24 — stop recheck:** WHEN sending a permitted operation, the foreign proxy shall re-read stop state at that instant.
- **R3.25 — late halt:** IF a halt is raised after permit issuance, THEN the foreign proxy shall refuse with `foreign_run_not_live` or the halt code.
- **R3.26 — body binding:** IF the body differs from the permitted body, even at equal length, THEN the foreign proxy shall refuse `foreign_permit_mismatch`.
- **R3.27 — header binding:** IF a header changes after permit issuance, THEN the foreign proxy shall refuse the send.
- **R3.28 — permit reuse:** IF a permit is used a second time, THEN the foreign proxy shall refuse `foreign_permit_reused`.
- **R3.29 — wrong permit:** IF a permit was issued for another operation, THEN the foreign proxy shall refuse the send.
- **R3.30 — meter order:** WHEN the gate allows a paid request, the meter shall reserve budget before any byte goes upstream.
- **R3.31 — zero budget:** IF a paid POST arrives under a zero budget, THEN the meter shall refuse `budget_zero`.
- **R3.32 — output cap:** IF a paid POST lacks `max_tokens`, `max_completion_tokens`, any price-row ceiling, THEN the meter shall refuse `budget_liability`.
- **R3.33 — meter refusal row:** IF the meter refuses a decided operation, THEN the foreign sink shall append a refused row with the same `operation_id`.
- **R3.34 — stream forwarding:** WHEN a provider replies with server-sent events, the foreign proxy shall forward each chunk unmodified, in order, as it arrives.
- **R3.35 — stream settlement:** WHEN the final usage chunk arrives, the meter shall settle the attempt exactly once from that chunk.
- **R3.36 — closed refusal log:** IF a foreign lease request is refused at any stage, THEN the foreign sink shall log only a closed reason, Host-owned identifiers.
- **R3.37 — destination secrecy:** The foreign sink shall exclude the requested destination from every refusal row.
- **R3.38 — row content:** The foreign proxy shall keep path text, queries, headers, bodies out of every foreign row.
- **R3.39 — gate row:** The change shall add the `foreign_operation_gate` row.
- **R3.40 — corpus cap:** The corpus agent YAML shall set `max_tokens` in its model entry.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-3`, `INV-11` (the entry states no handles).
- Must not change: existing CLI Worker proxies.
- Must not change: the existing Worker forwarder remains a credential-free byte pipe.
- Must not change: the proxy's buffering, transfer-encoding and redirect refusals.
- Must not change: chunk-by-chunk forwarding of streamed replies, with settlement from the final usage chunk.
- Must not change: the meter runs after the gate and reserves before upstream bytes.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Gated delivery (R3.06–R3.09, R3.13–R3.18) | In-scope GET to a tool, POST to a provider, token-count POST; loopback witnesses, header on | Each arrives once, after one decided row whose operation id the stub receives | Counting stubs, decoded rows |
| Gate refusals (R3.11, R3.12, R3.19–R3.21) | Same three requests with gate unreachable, append failing, halt active, approval required | Typed refusals, including the named codes; zero connections, zero bytes | Counting stubs, response codes |
| Scope (R3.10) | Authority matching no declared scope | `foreign_scope_denied` | Response code, stub counts |
| Credentials (R3.03–R3.05) | One run sends to provider stub, then tool stub | Provider receives synthetic `Authorization`; tool receives none | Stub header capture |
| Send-time binding (R3.22–R3.29) | Late halt, equal-length body swap, changed header, reused permit, foreign permit | Each refused; the refused send delivers nothing | Fault injection, counting stubs |
| Budget (R3.30–R3.33, R3.40) | Paid POST at zero budget; paid POST with no output cap; corpus agent YAML | `budget_zero`, `budget_liability`; decided then refused row, same id; no arrival; YAML sets `max_tokens` | Counting stubs, decoded rows, YAML inspection |
| Streaming (R3.34, R3.35) | Three-chunk event stream with final usage chunk | Client gets unmodified chunks in order; one reservation, one settlement | Streaming stub, ledger rows |
| Refusal privacy (R3.36–R3.38) | Marker in authority, path, header for invalid head, unsafe resolution, scope, gate refusals | Marker absent from all four refusal rows; no path text, query, header or body | Decode all rows, search |
| Construction and row (R3.01, R3.02, R3.39) | Valid gated construction; inspect added rows | Gated proxy builds; `foreign_operation_gate` row exists | Compile test, row inspection |
| NEG: gate availability (R3.19, R3.21) | Gate returns an error; separate tests for GET, provider POST, count-tokens | Every route refused; zero bytes | One test per route class |
| NEG: decision log (R3.20) | Decision append fails | `foreign_log_unavailable`; zero bytes | Append fault injection |
| NEG: post-issuance halt (R3.23, R3.25) | Halt raised after permit, before write | `foreign_run_not_live` or halt code; zero bytes | Timed fault injection |
| NEG: body binding (R3.22, R3.26) | Body swapped for different content of equal length | `foreign_permit_mismatch`; zero bytes | Mutation test |
| NEG: header binding (R3.27) | One header changed after issuance | Refused; zero bytes | Mutation test |
| NEG: permit reuse (R3.28) | Two sends on one permit | Second refused `foreign_permit_reused`; no second arrival | Counting stub |
| NEG: credential scope (R3.05) | Send to tool stub | Provider key absent; test fails if present | Stub header capture |
| NEG: refusal sink (R3.36, R3.37) | Destination marker in a refused request | Marker in no decoded row; test fails if present | Decoded row search |
| NEG: ungated construction (R3.02) | Gate argument removed | Does not compile | Compile-fail test (trybuild style) |
| NEG: output cap (R3.32) | Provider POST with no cap, no price-row ceiling | `budget_liability`; zero bytes | Counting stub, decoded rows |

Verify: Against listening stubs, an in-scope GET to a declared tool destination, a POST to a declared provider and a token-count request each reach their stub once with a decision and never without one; with the gate unreachable, the log append failing, a halt active and approval required, the same requests are refused with typed codes and the stubs see zero connections and zero bytes; a halt raised after the permit was issued and before the write stops that request; a same-length replacement body, a changed header, a permit used twice and a permit for another operation are each refused; on one run the synthetic provider credential reaches the provider stub and does not reach the tool stub; a request outside the declared scope is refused `foreign_scope_denied`; a paid POST under a zero budget is refused `budget_zero` and one with no output cap `budget_liability`, each with no arrival and a refused row carrying the same `operation_id` as its decided row; a streamed provider reply reaches the client in order and the attempt settles once; a foreign proxy cannot be constructed without a gate (compile-fail test); a marker placed in a requested destination, path and header of refused requests (invalid head, unsafe resolution, out-of-scope, gate refusal) appears in no decoded refusal row; rows hold no path text, query, header or body.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/epic-38-host-foreign-agents.md
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml (operation_gate, debit, real_agent.request_shape)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents.md (D4, D10)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-3, AD-7)
- external — https://github.com/docker/docker-agent/blob/v1.174.0/pkg/model/provider/openai/client.go#L406-L439 (request shape: stream_options.include_usage, max_tokens only when configured; read 2026-12-25)

## Notes

- Fact that changed the story: the real agent sends `max_tokens` only when its model entry configures it and always streams, so the uncapped-request refusal and the streamed settlement are acceptance cases here, and the corpus agent YAML must set `max_tokens`.
- The existing worker forwarder (crates/maos-egress/src/forwarder.rs:1) is a credential-free byte pipe; the foreign forwarder that adds the bearer is the shim's, built in 38.5.
