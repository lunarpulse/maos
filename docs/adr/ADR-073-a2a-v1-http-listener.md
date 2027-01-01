---
id: ADR-073
title: Opt-in A2A v1.0 HTTP listener
status: Accepted design; local implementation pending full acceptance
date: 2026-12-05
---

# ADR-073 — Opt-in A2A v1.0 HTTP listener

## Decision

`maos serve` exposes signed A2A v1.0 cards and the JSON-RPC subset only when the operator configures `[host.a2a]` (ADR-071). It listens over TLS on its own socket. The local operator door retains its separate bearer and loopback boundary, and the cohort's mTLS/TCP wire remains unchanged.

Each exposed Spirit has one public alias. Its card lists that alias, its class description and version, and its JSON-RPC interface. The public well-known card exists only when exactly one alias is exposed. ES256 signs the canonical card with a Host-local key; the signature proves key possession, not operator identity. Operators distribute the public JWK out of band and rotate the key by replacing it and restarting. The private key is created with mode `0600`, stored under the MAOS data root and removed by `maos purge` (ADR-067).

The listener authenticates before reading or parsing a JSON-RPC body. A validated bearer must name the configured issuer/subject and match the target interface audience or an explicit configured audience. A presented client certificate proves key possession at TLS and is admitted only by its pinned fingerprint; it never falls back to bearer. Authentication refusals are counted, not audited as rows. Each admitted request then crosses the same typed consent gate as cohort intake, without cohort TOFU or delivery. Consent refusals use the primary log's rupture sink. Task reads and cancellation lookups disclose only the caller's own tasks on that alias.

A peer task is journaled before delivery, with origin `a2a` and the configured peer name as actor. An installed turn is `SpiritAuto` with `a2a-task:send` lineage; the bearer is never a local assertion. Queue quotas are separate from the local door. A blocking send is bounded; on timeout it returns the current task state and journals the boundary. `ListTasks` uses the bounded in-memory records; `GetTask` can read committed results after a restart.

Native peer turn (provisional reading of D-23-5-05 A and D-23-5-11 A; the operator kept on 2027-01-01 that a peer's turn raises no halt, the rest awaits a ruling): a peer's message to a native Spirit such as Mira is answered on a least-authority path. The peer's token is never an assertion, so the turn runs without one and uses no diagnosis memory, no advisory route and no scalar port; internal denial codes are not reported and the kernel halt is withheld, so a peer's severe signal is answered and journaled but never raises a halt under the Spirit's identity. The operator's own turn keeps all of these. The peer turn does keep Mira's Inference Port: a free-text send costs one completion on the operator's provider, minted under the Host's environment assertion (`MAOS_SSO_ASSERTION`) because the turn carries none of its own; that gains the peer no authority. Whether the peer turn keeps the Inference Port is part of what the operator's pending ruling covers, together with the assertion, memory and route above.

Outbound A2A is available only to the authenticated operator door. The configured peer card is fetched through the outbound policy, never following redirects. MAOS requires its pinned ES256 signature and a same-origin JSON-RPC interface before sending. It does not fetch a signing key from a card or accept a destination URL from the request.

## Scope

Single-turn text and JSON-RPC v1.0 only. No streaming, push, extended cards, gRPC, HTTP+JSON binding, client context IDs or task cancellation. Test fixtures are not a third-party interoperability or TCK claim. The operator door and cohort protocols are not A2A v1.0. AC5's editor path is the repository's ACP NDJSON server, not a claim of Zed compatibility.

## Boundaries

These are properties of the accepted design, not open defects; the code does not change them.

- **Who a peer task names.** The peer's `TaskAssign` row carries the local shell pseudo-address as `from`, by design: the armed-slot claim of the directed-task path requires it. The peer's identity is the `actor` of the accept row (`task.<id>:accepted`, origin `a2a`), which is the row to read for "who sent this".
- **Connection cap.** `connections` bounds the listener, not a source. There is no per-source bound: 64 unauthenticated connections, renewed as they close, deny admitted peers until the handshake and header-read deadlines close them. Operators who need per-source limits apply them in front of the port (firewall, proxy); the listener does not claim to.
- **Task quotas.** Directed tasks of origin `a2a` are capped at 8 queued per peer, 128 across the Host and, per exposed Spirit, half of that Spirit's queue (16 of 32 under the defaults; the room is derived, not configured). The cap is separate from the door's, so peers together can never take the other half of a Spirit's queue and a full `a2a` queue never refuses the operator's own `ask` (D-23-5-22 A). `peer_queued` above the per-Spirit room is refused at configuration, so no single peer may exceed it. A peer at the room (`peer_queued = 16`, admitted) can take a Spirit's whole `a2a` room and shut other peers out of it, but never the door's half. A peer over a cap is refused typed (`RateLimited` on the wire); the door keeps its room.
- **What is journaled.** Authentication refusals are counters plus a rate-limited stderr line and never a row (D-23-5-24 A): an unauthenticated flood must not grow the Transparency Log. Only an admitted identity writes rows. A denial of an admitted peer is one rupture row per denial, including a certificate-authenticated peer that asks for an alias that is not exposed. A bearer peer on an alias with no audience cannot be authenticated at all (the audience is the alias's interface URL), so that request is refused as an authentication failure, without a row. A denial row carries the peer name, the intent and the path alias (validated `[a-z0-9-]`, at most 63 characters); a task's reply row carries what the Spirit's answer contains. An admitted peer's journal growth is therefore bounded by the per-peer rate limit: at most `rate_per_sec` admitted requests per second per peer (default 10, burst 20), each writing at most a few rows. The rate limit is the operator's knob; no further mechanism bounds it.
