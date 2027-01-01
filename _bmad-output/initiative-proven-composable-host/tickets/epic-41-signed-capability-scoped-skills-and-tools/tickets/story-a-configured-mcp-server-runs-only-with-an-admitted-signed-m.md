---
id: 3
type: story
title: "An MCP server a Spirit can call runs only with an admitted signed manifest, its tool list is checked within bounds, and a call outside the manifest is refused before the wire on both the call and the write path"
parent: epic-41-signed-capability-scoped-skills-and-tools
covers: [E41-REQ-04]
okrs: [OKR-4]
invariants: [INV-2, INV-5, INV-6]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml, crates/maos-mcp/src/lib.rs, crates/maos-mcp/src/client.rs, crates/maos-mcp/src/transport/streamable_http.rs, crates/maos-bin/src/mcp_live.rs, crates/maos-bin/src/butler_lanes.rs, crates/maos-bin/src/main.rs, crates/maos-bin/src/outbound_io.rs, crates/maos-bin/src/host_config.rs, crates/maos-domain/src/ports/mcp.rs, crates/maos-domain/src/ports/secret_store.rs, crates/maos-registry/src/client.rs, docs/controls/failure-modes.toml]
after: [1]
refined: false
hitl: false
risk: high
---

# An MCP server a Spirit can call runs only with an admitted signed manifest, its tool list is checked within bounds, and a call outside the manifest is refused before the wire on both the call and the write path

## Description

Today the Host builds a client for each of eight servers from an environment URI and a static bearer, an OAuth profile or neither (`crates/maos-bin/src/mcp_live.rs:47-130`) and calls tools by name pairs the drivers and the Spirit manifest supply. It never reads the server's tool list (`crates/maos-mcp/src/lib.rs:37-58`). This slice admits a server only with a signed manifest that names its endpoint, tools, schemas and effects, checks the list the server gives against it, and refuses a call outside the manifest before any byte is sent.

## Requirements

- **E41-REQ-04a — Build gate:** `live_mcp_client` shall build no client, whatever the authentication, for a configured URI whose server has no admitted manifest (`tool_admission_unadmitted`), whose origin differs from the manifest's (`tool_admission_endpoint_mismatch`), whose transport is stdio (`tool_admission_transport_unconfined`) or whose manifest fails any check of 41.1, and shall degrade to "unconfigured" with a log row, not a boot failure.
- **E41-REQ-04b — Admitted client type:** `live_mcp_client` shall return an `AdmittedMcpClient`, a newtype only the admission path can build, and Butler's `ServerEndpoint`, the Researcher's client and the WASM guest's tool clients of 38.8 (`mcp_live::tool_clients`, on `pch/e38d`) shall take that type, so a raw `McpClientImpl` cannot be left unwrapped.
- **E41-REQ-04c — Call gate:** A decorator over `McpClient::call` **and** `McpClient::prepare_write` shall refuse a tool not in the manifest, arguments that fail the **declared** schema and a suspended server, with zero requests reaching the server and a `tool_admission_*` code that survives the kernel adapter as a new `NotDispatchedReason` variant.
- **E41-REQ-04d — Descriptor check:** `McpClient::list_tools` (a default method that refuses) shall fetch `tools/list` through the call's own scoped I/O (the Researcher's client and the guest's tool clients get scoped I/O and a call wall as Butler's has), within 8 pages, 1 MiB and the smaller of 10 s and the call's remaining wall, one check in flight per server, a failed check cached 5 s and a good one 300 s.
- **E41-REQ-04e — Projected comparison:** Each declared tool shall be listed and its listed `inputSchema`, projected onto the ten supported keywords and stripped of everything else (descriptions at any depth, `$schema`, `format`, `default`, `anyOf`, `$ref`), shall equal the declared schema as parsed JSON.
- **E41-REQ-04f — Drift:** A declared tool that is missing, or whose projected schema differs, shall suspend the server in memory with a log row until the operator resumes it or admits a new version; the ledger shall not be written from a call path.
- **E41-REQ-04g — Unverifiable:** A check that cannot finish shall refuse that call `tool_admission_unverified` and shall never be remembered as good.
- **E41-REQ-04h — Untrusted text:** A tool's title, description, annotations and output schema shall be ignored and shall never reach anything the Host sends to a model.
- **E41-REQ-04i — All eight, and the registry:** The array of eight servers shall be `McpServer::ALL` beside an exhaustive match, so a ninth variant fails to compile until classified; the host-internal `spirit-registry` client shall be a printed, classified row.
- **E41-REQ-04j — No switch:** One Host key `tool_manifests_dir` shall be added, absent meaning closed; no key shall turn any check off.

## Acceptance from the design

- No new dependency: the schema subset is ten keywords and a declared schema using any other is refused `tool_admission_schema_unsupported` (OD-9).
- A signature on a remote server attests the publisher's declaration, not the code behind the origin; a server that fetches code at run time is a stdio or container server and is refused (OD-3). A hostile server can list exactly the declared set and behave otherwise; the check detects honest drift only, and a change to a dropped schema keyword is undetected.
- The kernel adapter is untouched: it calls the decorated client and passes `NotDispatched` through.

## Invariants & Boundaries

- Binding invariants: `INV-2` (mediated or refused), `INV-5` (fail closed), `INV-6` (no gaps)
- Must not change: `maos-kernel-core`; the outbound policy of E35 (the check uses the call's own scoped I/O, class `mcp`).
- Must not change: any existing implementer of `McpClient` (the new method has a default) and no new `Scope` variant.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E41-REQ-04a | No manifest; an unpinned signer; an origin differing from the URI; stdio | Client unbuilt, zero bytes sent, a row | Loopback server counting requests |
| E41-REQ-04b | A raw client returned from `live_mcp_client` | Does not compile | Compile-fail test |
| E41-REQ-04c | A tool not in the manifest; bad arguments; a suspended server, on `call` and on `prepare_write` | Refused with its `tool_admission_*` code, zero requests received | Loopback count |
| E41-REQ-04d, E41-REQ-04g | A server that never answers, one that answers late, one with nine pages, under Butler and under the Researcher | A refused call in bounded time, one check in flight, one negative cache entry | Bounded-time test |
| E41-REQ-04e | A listing whose raw schemas carry `$schema`, `format`, `default`, `anyOf` and nested descriptions | Admitted, not suspended, when it projects to the declared schemas | Frozen case |
| E41-REQ-04f | A renamed tool; a changed projected schema; an extra tool | Suspended on the next check, in memory plus a log row, no ledger write; the extra tool ignored | Frozen cases |
| E41-REQ-04h | A listing with instructions in a description | Nothing of it in any outbound byte | Capture test |
| E41-REQ-04i | A ninth `McpServer` variant | Does not compile until classified | Compile-fail test |
| Planted reds | Build the client of a server with no manifest, or return a raw client; compare names only, compare unprojected schemas, or accept a call when the listing times out; wrap `call` and leave `prepare_write` open | Each fails a named test | Planted red |

Verify: Run the tool-admission tests against the loopback server (all pass; the Butler lanes and the Researcher still call a fully admitted server), apply each of the three groups of planted edits (each fails a named test), revert, and run `cargo xtask check-failure-modes` (pass).

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/epic-41-signed-capability-scoped-skills-and-tools.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools.md#7-seam-s3-tool-server-admission-and-the-descriptor-check
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml (manifest.tool_server, tool_descriptor_check, host_configuration, controls)
- spec — https://modelcontextprotocol.io/specification/2025-06-18/server/tools (read 2026-12-25)
- spec — https://modelcontextprotocol.io/specification/2025-06-18/basic/security_best_practices (read 2026-12-25)

## Notes

- Code anchors (main `6c84279b`): the wrap sites are `mcp_live.rs:47`, `crates/maos-bin/src/butler_lanes.rs:735-750` and `crates/maos-bin/src/main.rs:1559-1598` (the Researcher discards the call policy there, so it has no scoped I/O or wall today); the write lane is `crates/maos-kernel-core/src/mcp/mod.rs:318-436` and `crates/maos-mcp/src/lib.rs:49-58`; the kernel adapter's rewrite of errors is `mcp/mod.rs:455-462` and `:340-346`; `NotDispatchedReason` is `crates/maos-domain/src/ports/mcp.rs:172-186`; the protocol probe that already speaks `tools/list` is `crates/maos-mcp/src/transport/streamable_http.rs:701-728`; the array of eight is `crates/maos-bin/src/outbound_io.rs:374-386`; the registry client is `crates/maos-registry/src/client.rs:84-103` (wired at `main.rs:3766`); the unconfined stdio spawn is `crates/maos-mcp/src/transport/stdio.rs:56-70`.
- Decided by the operator, 2026-12-25, and shaping this story: OD-2, OD-3, OD-7 and OD-9. No 38.2 edge: nothing here consumes it. The plan checkpoint runs the projected equality against one recorded `tools/list` per server that the operator supplies; no server was contacted in the design. If a projected answer is unstable the story stops, because the fix is the manifest, not the comparison.
