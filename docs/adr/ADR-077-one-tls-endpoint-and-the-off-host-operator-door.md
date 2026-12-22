---
id: ADR-077
title: One TLS endpoint, and the off-host operator door on it
status: Accepted
date: 2026-12-22
---

# ADR-077 — One TLS endpoint, and the off-host operator door on it

## Decision

**An operator off the Host's machine reaches the operator door only over TLS, with a verified per-request assertion as the only
credential, through one TLS endpoint that later faces share** (spine AD-21 and AD-4 as amended, epic 35 C-5 and C-8, story
35.9, lane A5; operator rulings D-35.9-01 to -20 at their recommended options, plan Questions 1 to 7). OKR-1 hole 2 (off-host
operator) is `closed` with the offline-verify leg `claim.hole2.operator`.

- **One endpoint (AD-21).** `crates/maos-bin/src/tls_listener.rs` is the only place the remote face's server configuration,
  certificate loading, connection permits, handshake deadline, audience registry and driver live: `load_pem` (the PEM loader
  the A2A listener now also calls; its behaviour is unchanged), `door_server_config` (ring, TLS 1.3 and 1.2, ALPN `http/1.1`,
  no client authentication), `AudienceRegistry`, and `SyncDriver::start`, which returns a `TlsServer` (`local_addr`,
  `counters`, `exited`, `shutdown`). The accept thread takes a permit with one atomic add **before** any handshake work and
  closes an over-cap connection unread; the worker thread then handshakes under `handshake_secs` and hands a `TlsConn` to the
  handler. `TlsConn` reads and writes in 200 ms slices that re-check a stop flag, so `shutdown()` joins every worker promptly.
  The async driver and E39's MCP face attach to this endpoint (story 10); no second listener design exists.
- **One handler (D-35.9, Q7).** `maos-control`'s door handler became `DoorHandler`, generic over a `DoorStream` trait the crate
  owns (`TcpStream` on loopback, `TlsConn` off-host), so `maos-control` gains no TLS dependency. The loopback acceptor and the
  TLS driver both call `DoorHandler::serve` with a `DoorMode`: `LoopbackBearer { token }` (the constant-time bearer match, the
  401 body, the assertion rules and the routes, unchanged) or `RemoteAssertion { request }`. A route, bound or Cedar query
  copied for the remote face would be a defect.
- **The remote mode (D-35.9-03 A, -04 A, -05 A).** Order: any `Authorization` header (one or many, any case) is 400
  `operator_bearer_offhost` before any verifier; a repeated assertion or an unparsable one is 401 `{"error":"unauthorized"}`;
  a missing assertion is 401 `operator_assertion_required`; then `OperatorCommandPort::authenticate_remote(&Assertion)`, which
  takes no `BearerAdmission` and can yield only a verified SSO principal (`OperatorAdmission::authenticate_remote`; `single-bearer`
  and `policy:<rule>` are unreachable from it): `Invalid` is 401, `Unavailable` (key set unhealthy, identity provider
  unreachable, no admission installed) is 503 `operator_unavailable`. `request_secs` is one deadline from handshake completion
  over reading the head and body; the route then runs under its own budget and the response write gets its own `request_secs`.
- **The table (D-35.9-01 A, -02 A, -06 A, -07 A, -08 A, -10 B).** `[host.remote_door]` (`bind`, `tls_cert`, `tls_key`, optional
  `[host.remote_door.limits]`: `connections` 16, `handshake_secs` 5, `request_secs` 5; bounds 1..=1,000 and 1..=60) is admitted
  at load by `host_remote_door.rs`; every shape error is `host_config_remote_door`, exit 78, before any store; the key must be a
  private regular file (no symlink, no group or other bit); a loopback `bind` is allowed. SSO is required: a table with no
  `sso_*` key in the file and no `MAOS_SSO_*` name is `host_config_remote_door_sso`; SSO configured but down binds and answers
  503. A build without online adapters refuses the table `remote_door_unsupported_build`. The absent class is declared `closed`
  in `HOST_TABLES` and a unit test fails when it changes. No scalar key and no `MAOS_*` Host name is added.
- **The composition root (Q2, Q6).** After `operator_wiring::install` and after the cast registered, the root claims the door's
  and A2A's audiences in one `AudienceRegistry` (equal audiences, a trailing `/` ignored, refuse the boot `host_config_a2a`,
  D-35.9-09 A; the registry calls `host_a2a::refuse_door_audience`), then starts the endpoint; its `exited()` is a `select!`
  arm beside the A2A listener's, and shutdown joins it right after the A2A listener and before the audit drain, so the handler's
  `Arc`s are released first (Trap 16). `maos run` opens no off-host door.
- **Refusals before authentication (D-35.9-12 A).** Failed and timed-out handshakes, over-cap connections and 400 and 401
  answers are counters and a rate-limited stderr line (counts only), never Transparency Log rows, as ADR-073 rules for A2A.
- **`maosctl` (D-35.9-11 A, -20 A).** `MAOS_OPERATOR_HTTP_ENDPOINT=https://<host>:<port>` alone, with `MAOS_OPERATOR_CA_FILE`
  and an assertion, verifies the certificate against that CA and sends the assertion header and no `Authorization` header; a set
  `MAOS_OPERATOR_BEARER_TOKEN`, a missing CA file or assertion, or a build without the `tls` feature is a configuration error
  (exit 78) before any connection; an untrusted certificate fails the handshake with no request byte; an unreachable door is exit
  69 and never the local home-lock probe or the offline child. The client is an operator tool listed in
  `xtask/outbound-sites.toml` as `operator_tool` and sits outside the Host claim.
- **Cedar is unchanged (D-35.9-18 A).** The per-verb decision is the loopback door's query on the asserted principal, journaled
  before submit; no face context is added.
- **The proof (D-35.9-13 C, -14 A, -15 B).** `remote_door_35_9.rs` drives the listener `maos serve` builds from the table with a
  real rustls client; the hole-2 witness is `a_bearer_and_no_assertion_is_refused_400`. The leg `claim.hole2.operator`
  (`verify_hole2.rs`) re-derives it in process on a loopback scratch listener with a scratch certificate and a scripted
  verifier, and fails when the loader admits the table without SSO or the door admits a bearer or an unauthenticated request;
  without online adapters it reports the loader's `remote_door_unsupported_build` refusal, and without `network` it is SKIPPED.
  The failure-mode row is `remote_operator_door` (`closed`); the families `remote_door_` and `host_config_remote_door_` are
  enforced.

## Boundaries

What stays, and is named, is `RELEASE-HOLDS.md` row 35-9.a: an assertion is a bearer credential until its `exp` with no sender
binding; the client is not authenticated at the TLS layer and a certificate change needs a restart; Cedar cannot tell the faces
apart, and an assertion valid at one face is valid at the other; refusals before authentication leave counters, not rows; the
sync driver is a thread per connection under a cap, so availability under attack is not claimed; the door binds after the cast
registered and only under `maos serve`; `maosctl` is outside the Host claim; with SSO off the loopback door's principal is still
the shared `single-bearer`.

## Consequences

- The async driver (story 35.10, below) is built; E39's MCP face adds a handler to it and inherits the permit, deadline and
  audience rules.
- `maos-control/src/lib.rs`, `tls_listener.rs`, `operator_wiring.rs` and `maosctl`'s `door_client.rs` are trust-boundary paths
  (`docs/testing/trust-boundary-paths.txt`): later changes owe the other-family review.
- No `BREAKING.md` entry: the table and `MAOS_OPERATOR_CA_FILE` are additive, and a Host without the table behaves as before.

## Amendment — Epic 35, story 35.10 (the async driver)

Amended 2026-12-22 by `pch/35.10` (E35 C-5, AD-21; operator rulings D-35.10-01 to -12 at their recommended options), in the same
change as the code it governs. Story 35.9's decision above stands; this records what the second driver adds.

- **The async driver (D-35.10-02 C).** `tls_listener.rs` gains `AsyncDriver::start(&EndpointConfig, AsyncHandler)`, the async
  counterpart of `SyncDriver::start` with the same shape: one `EndpointConfig`, the one server configuration
  (`door_server_config`: ring, TLS 1.3 and 1.2, ALPN `http/1.1`, no client authentication), the one permit type, the same
  `Counters`. A face is a handler: `Handler` (`Fn(TlsConn, &Counters)`) on the sync driver, `AsyncHandler`
  (`Fn(AsyncConn, Arc<Counters>) -> future`, built with `async_face`) on the async one, where `AsyncConn` is a guard around
  `tokio_rustls::server::TlsStream<tokio::net::TcpStream>` behind a guard (below). The driver returns an `AsyncTlsServer` (`local_addr`, `counters`,
  `connections`, `exited`, `shutdown`). It exists only in an `online-adapters` build (`dep:tokio-rustls` and `tokio/net` join that
  feature; `Cargo.lock` gains no package). No face but the door is mounted on the shared endpoint in E35 (the A2A listener has its own accept loop and its own `[host.a2a].bind`); E39's MCP face is the next consumer.
- **The deadline (D-35.10-01 A).** The driver, not the face, enforces `request_secs`: it runs the face's future under
  `timeout_at(handshake completion + request_secs)` and drops it at the deadline, which closes the stream and frees the permit,
  whatever progress the client makes. A face cannot forget it. A face whose responses outlive `request_secs` (E39's streaming
  replies) is an E39 discovery and is not served by this deadline as written.
- **Over the cap (D-35.10-03 A).** The accept loop takes the permit with one atomic add before any handshake work; an over-cap
  connection is closed unserved and counted (`over_cap`), on both drivers. A stalled or failed handshake is counted
  (`handshake_timeout`, `handshake_failed`) and frees its permit. A fatal `accept` error ends the loop and resolves `exited()`; a
  stop the root asked for does not. Stopping the async driver drops every open connection.
- **Audiences (D-35.10-02 C).** `AudienceRegistry` gains `Face::Mounted(&'static str)` for a face other than the door and A2A.
  Two different faces claiming equal audiences (a trailing `/` ignored) refuse the boot with the same `host_config_a2a` code,
  before either binds; the door-against-A2A pair keeps its message.
- **A2A stays where it is (D-35.10-04 A).** The A2A listener keeps `A2aServer` (optional client certificates for pinned peers, its
  own limits); only `load_pem` is shared. It is the one other TLS accept loop, and the endpoint has no client-authentication
  mode. Moving it onto the shared endpoint is not decided here.
- **The failure-mode row (D-35.10-05 A).** `remote_operator_door` carries the async driver's tests; its marker sits on
  `AsyncDriver::start`. The new bind is a `listener` entry in `xtask/outbound-sites.toml`.
- **The proof.** `tls_async_35_10.rs` mounts a fixture face that uses only the public API and drives a real rustls client:
  handshake and terms, plaintext and stalled handshakes, the cap and the freed permit, the absolute deadline against an idle and a
  one-byte-at-a-time client, the stop, the registry, and the accept-error rule. It proves the driver; no production face runs on it.
- **The connection is the driver's, not the handler's (review patch).** A face may move its `AsyncConn` into a task of its own and
  return, so the deadline cannot be "the handler future ends". `AsyncConn` is a guard (`tls()` reaches the rustls stream): its
  reads, writes, flushes and shutdown fail with `TimedOut` once the connection's absolute deadline passes or the driver stops,
  and the connection's permit stays held until the guard is dropped or that deadline, whichever comes first, so a moved
  connection can neither outlive the deadline or the stop nor let a new one exceed the cap. A moved connection that never does
  I/O keeps its socket open until it is dropped (its permit is freed at the deadline); the driver cannot close a stream it no
  longer holds.
- **`shutdown()` keeps its handle until the task has finished,** so a shutdown future dropped part-way does not detach the accept
  task; the next call waits for it, and `Drop` aborts.
