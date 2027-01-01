---
id: 5
type: story
title: "The MCP face runs one task behind an injected authenticator"
parent: epic-39-reachable-from-other-substrates
covers: [E39-REQ-06]
okrs: [OKR-3]
invariants: [INV-2, INV-3, INV-5, INV-11]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/asks/ask-e43.md, crates/maos-bin/src/tls_listener.rs, crates/maos-a2a-http/src/server.rs, crates/maos-mcp/src/transport/streamable_http.rs, xtask/outbound-sites.toml, docs/errors/error-catalog.json]
after: [0, 1, '35.10', '43.3']
refined: false
hitl: false
risk: high
---

# The MCP face runs one task behind an injected authenticator

## Description

Add the crate `crates/maos-mcp-server` (hyper, hyper-util, http-body-util, tokio, tokio-rustls, serde_json, `maos-reach`; no other `maos-*` crate) behind a new `[host.mcp]` table (absent means no listener), mounted on the shared async TLS driver as `Face::Mounted("MCP face")`: Streamable HTTP of 2026-07-28 (one POST per message, JSON answers only, protocol and method headers, `Mcp-Name`, `Origin` validated with an empty default allow-list), `server/discover`, `tools/list` per caller, and `tools/call` for the one tool `maos.run_task` whose `agent` and `text` are arguments and whose idempotency key is required in `params._meta['maos.reach/idempotency-key']` (16 to 128 characters), which needs the Tasks extension (else `MissingRequiredClientCapability`) and answers a `CreateTaskResult` only after the store commit. The credential check is an injected `Authenticator` trait (as in `maos-a2a-http`), so this story is testable before 39.6 gives it a real one. Add `Scope::Mcp` and peer-generic limits to the E43 store (an additive edit under E43's review, asks/ask-e43.md). Add the allow-list site to `xtask/outbound-sites.toml`, `host_config_mcp` to the controls table and the manual, and the control rows `reach_idempotency` and `reach_origin`.

## Requirements

- **E39-REQ-06a — Transport:** The MCP face shall accept one POST per message over the shared TLS endpoint, answer JSON only, require the protocol and method headers, validate `Origin` (empty allow-list by default, `403` on a foreign one) and answer an unknown method `404` with `-32601`.
- **E39-REQ-06b — Discover and list:** `server/discover` shall list `2026-07-28` and the Tasks extension; `tools/list` shall hold exactly `maos.run_task`, filtered by the caller's grants.
- **E39-REQ-06c — The one tool:** `maos.run_task` shall need the Tasks extension (else `-32021`), take `agent` and `text` as arguments and the key from `params._meta['maos.reach/idempotency-key']` (16 to 128 characters), and answer a `CreateTaskResult` only after the store commit.
- **E39-REQ-06d — Injected authenticator:** The credential check shall be an injected trait so the face is testable before 39.6.
- **E39-REQ-06e — Store scope:** `Scope::Mcp` and `mcp_*` limits shall be added to E43's store, additively, with `a2a_*` names unchanged, under the review of 43.3's owner.
- **E39-REQ-06f — Binding:** The face shall bind only when `recovery_state()` is `Pass1Done` or later and after the halt carry-over.
- **E39-REQ-06g — Structure:** The crate's dependency closure shall hold no `maos-control`, `operator_door` or halt resolver type.

## Acceptance from the design

- A fake authenticator is enough to prove every case; the real one is 39.6.
- The allow-list site for the MCP listener is added to `xtask/outbound-sites.toml`; `host_config_mcp` is in the controls table and the manual.
- Control rows `reach_idempotency` and `reach_origin` are added, closed.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-3`, `INV-5`, `INV-11`.
- Must not change: the kernel (ledger 0), E36's and E43's frozen bytes, the operator door, the outcome of any terminal task.
- Every control row this story adds goes into `docs/controls/failure-modes.toml` in this story, closed, with its fault test and its planted red.

## Verification

Over a real TLS connection with an in-repo client and a fake authenticator: discover lists 2026-07-28 and the tasks extension; a granted fake caller creates a task, the answer arrives after the store commit, and the same key after a kill returns the same task id; a call without the key, with a short key or with the key as an argument is refused `idempotency_key_required`; a call without the extension is -32021; a foreign `Origin` is 403; a mismatched protocol header or `Mcp-Name` is -32020; an unknown method is 404 with -32601; the response never carries a stream. A structure test fails when the crate's dependency closure holds `maos-control`, `operator_door` or a halt resolver type, or when `tools/list` holds more than one name. Planted reds: accept an unkeyed call; read the key from an argument; accept a foreign Origin; return before the commit; add `maos-control` to the manifest; add a tool `resolve_halt`. Kernel ledger: 0. The A2A tests still pass.

## References

- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#9-seam-m1-the-mcp-face
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml (mcp_face)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-3, AD-4)
- spec — https://github.com/modelcontextprotocol/modelcontextprotocol/blob/5f5440bb26a62e2cf3440b92da5a667efa03b267/docs/specification/2026-07-28/basic/transports/streamable-http.mdx (read 2026-12-25)
- spec — https://github.com/modelcontextprotocol/ext-tasks/blob/cc9aaac1047a9440b07486e38f37060bbebeef4c/specification/2026-07-28/tasks.md (read 2026-12-25)

## Notes

- Review of the task-store limits for the owner of 43.3 (commit `1e63b35a`, by the session that owns the Epic 43 fixes, 3441132, 2027-01-01, by reading): no objection to the behaviour. One room per Spirit for both outside faces keeps the operator door its half; the cost is that the two faces compete for it. The missing test for the shared room was added.
- Notification headers (2027-01-01). The pinned revision says "Every POST request to the MCP endpoint **MUST** include an `MCP-Protocol-Version` header" and, of a notification, "header requirements for notification POSTs are not defined by this revision" (`basic/transports/streamable-http.mdx`, MCP 2026-07-28). So a notification without the version header, or with a header that contradicts its body, is refused 400, and one that only lacks `Mcp-Method` is accepted.
- Ruled by the operator, 2027-01-01: `host_config_mcp` and the card codes are listed in `docs/controls/failure-modes.toml` and the manual, not in `docs/errors/error-catalog.json`, which is generated from the `E*` items of the source and holds no code of this kind.
- Decided by the operator, 2026-12-25: OD-1 A, OD-4 A (the server is hand-built; `rmcp` is not used). The review split the old 39.5 at authorization; this is the transport and tool half. The key is read from `_meta`, written by client code, because a tool argument is written by the caller's model and changes when the model retries (review, OD-8).
- Design: _bmad-output/initiative-proven-composable-host/tickets/epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates.md#17-stories-and-lanes
