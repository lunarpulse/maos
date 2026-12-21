---
id: 9
type: story
title: "A remote operator directs the Host over TLS with a per-request assertion"
parent: epic-35-claims-that-hold
covers: [R2, R7]
after: [8]
refined: false
hitl: false
risk: high
plan_checkpoint: true
---

# A remote operator directs the Host over TLS with a per-request assertion

## Description

With SSO configured, a `[host.remote_door]` listener serves the operator door over TLS. It accepts only a valid operator assertion on each request, never the door bearer, and keys the same per-verb Cedar decisions on that principal. `maosctl` reaches it over https. The story builds the shared TLS endpoint that story 10 adds an async driver to, and it extends story 8's journey.

This story closes OKR-1 hole 2 (off-host operator) with its offline-verify leg `claim.hole2.operator` (C-8, built here). It builds epic R2 and moves R7 under INV-5 (fail closed), INV-6 (no gaps) and INV-10 (compatibility). It builds AD-21 for E35: `crates/maos-bin/src/tls_listener.rs` with one TLS endpoint (configuration, certificates, server configuration, connection permits, handshake deadline, audiences) and its sync driver. The door handler becomes generic over its stream and gains a `RemoteAssertion` admission mode. It adds the Host table `[host.remote_door]`, failure-mode rows of D-35.9-14, hold-ledger moves of D-35.9-16 and the decision records of D-35.9-17. Today the door binds loopback only and refuses any other bind (`crates/maos-control/src/lib.rs:1122-1127`), and no caller on another machine can direct a task (row B2).

## Requirements

Cites are measured at HEAD `daf32b56` (stories 35.1 to 35.6 built; story 35.7 in build, with its slice files uncommitted in the working tree: `main.rs`, `admission.rs` and `lib.rs` of `maos-bin` are modified there, so `main.rs` cites give the HEAD line and, where it differs, the working-tree line). Story 8 is refined but not built: `crates/maos-journey-test/tests/claims_hold_35.rs` and its helpers are forecast from the 35.8 story file and are re-measured when this story is planned. A criterion that names a D-row follows that row's recommended option until the operator rules (see Notes). Atomic criteria, numbered 1 to 29.

1. **The table is read and checked at load, as `[host.a2a]` is** (R2; C-2; D-35.9-06)
   **Given** a Host file with `[host.remote_door]` holding `bind`, `tls_cert`, `tls_key` and optionally `[host.remote_door.limits]`
   **When** `HostConfig::load` reads it
   **Then** an unknown key, a `bind` that is not `ip:port` or has port 0, an empty or unreadable certificate or key path, or a limit outside its bound refuses the boot with the code of D-35.9-06, exit 78, before any store opens
   **And** relative paths resolve from the Host file's directory
   Cites: `crates/maos-bin/src/host_config.rs:213-245` (`HostSection`, `deny_unknown_fields`; `a2a` `:241-244`), `:298-358` (`load_with`), `:153-182` (`HostConfigKind`); `crates/maos-bin/src/host_a2a.rs:296-345` (`admit`: bind, port 0, TLS paths), `:742-762` (`admit_file`); `contract.yaml:94-98` (`tables: host.remote_door`).

2. **An absent table opens nothing, and its absent class is declared** (R2; C-2; epic C7; D-35.9-01)
   **Given** a Host file with no `[host.remote_door]`
   **When** `maos serve` boots
   **Then** no off-host listener is bound and no TLS material is read
   **And** the table's absent class `closed` is declared where D-35.9-01 rules, and the absent-class unit test fails when that declaration is removed or changed
   Cites: `host_config.rs:73-78` (`Absent`), `:82-146` (`HOST_SETTINGS`, scalar keys only), `:846-900` (absent-class tests); `contract.yaml:98` (`absent: closed`).

3. **Each limit has a documented default and bound** (R2; C-2; D-35.9-02)
   **Given** `[host.remote_door.limits]` with `connections`, `handshake_secs` or `request_secs` absent
   **When** the table is admitted
   **Then** each absent key takes the default D-35.9-02 rules, and each key outside the bound D-35.9-02 rules is refused at load
   Cites: `crates/maos-control/src/lib.rs:280` (`REQUEST_READ_DEADLINE`, 5 s), `:293` (`MAX_WORKERS`, 16); `host_a2a.rs:139-152` (`A2aLimits::default`, `connections` 64), `:556-616` (`admit_limits`); `crates/maos-a2a-http/src/server.rs:197-230` (`ServerLimits`, handshake 5 s); arch "Deferred to bmad-build" (limits defaults).

4. **Without SSO the off-host door refuses the boot** (R2; AD-21 bind rule; D-35.9-07)
   **Given** `[host.remote_door]` and no effective SSO configuration (no `sso_*` key in the file and no `MAOS_SSO_*` name in the environment)
   **When** `maos serve --config` loads the file
   **Then** the boot is refused `host_config_remote_door_sso`, exit 78, before any store opens
   **And** SSO configured but down at boot is handled as D-35.9-07 rules
   Cites: `host_config.rs:626-668` (`check_sso_modes`, file plus environment); `crates/maos-bin/src/enterprise_identity.rs:441-443` (`sso_configured`, configured-down included), `:2015` (`SsoEnv`), `:2033` (`from_process`); `contract.yaml:99` (`refusal_codes`).

5. **A build without online adapters refuses the table** (R2; C-5)
   **Given** `[host.remote_door]` in a Host file
   **When** a build without the `online-adapters` feature loads it
   **Then** the boot is refused `remote_door_unsupported_build`, exit 78
   Cites: `host_config.rs:329-336` (the `[host.a2a]` precedent), `:180` (`a2a_unsupported_build`); `crates/maos-bin/Cargo.toml:36` (`online-adapters`).

6. **The loopback door is unchanged** (R2; epic Boundaries "must not change")
   **Given** `door_bind`, `MAOS_OPERATOR_HTTP_BIND` or `control.json` naming a non-loopback address, with or without `[host.remote_door]`
   **When** the loopback door binds
   **Then** it is refused exactly as today, and on loopback it keeps its constant-time bearer check, its 401 and its assertion rules
   Cites: `lib.rs:1116-1121` (empty bearer), `:1122-1127` (non-loopback refused), `:1595-1609` (bearer match, marker `door_authentication`); `host_config.rs:692-697` (`door_bind` loopback); `crates/maos-control/tests/ask_route_22_4.rs` `no_or_wrong_bearer_is_401_before_the_route_and_nothing_is_submitted`; `crates/maos-bin/tests/operator_door_24_1.rs:172` (`sso_on_every_request_needs_one_valid_assertion_and_never_falls_back_to_the_bearer`).

7. **One TLS endpoint with the door's server configuration** (R2; AD-21)
   **Given** `[host.remote_door]` with a certificate chain and key
   **When** the endpoint is built
   **Then** its server configuration uses the ring provider, TLS 1.3 and 1.2, ALPN `http/1.1` and no client authentication
   **And** PEM loading is one function that the A2A listener also calls, with the A2A listener's behaviour unchanged
   Cites: `crates/maos-bin/src/a2a_listener.rs:516-529` (`tls_config`, the loader that moves); `crates/maos-a2a-http/src/server.rs:179-193` (`tls_server_config`: A2A's possession verifier `:184-189`, which the door does not use); `contract.yaml:194-202` (`tls_listener.endpoint`).

8. **The `tls_key` file passes the rule of D-35.9-10** (R2; INV-5)
   **Given** a `tls_key` path that is a symlink, is not a regular file, or is group- or world-readable
   **When** the table is admitted
   **Then** it is admitted or refused as D-35.9-10 rules, and a refusal names the key and the path, never the content
   Cites: `host_a2a.rs:742-762` (`admit_file`: readable file only), `:804` (`read_private_file`: no symlink, no group or other bits).

9. **A plaintext connection never reaches a route** (R2; hole 2 witness)
   **Given** a running remote door
   **When** a client sends a plaintext HTTP request to its port
   **Then** the TLS handshake fails, no HTTP response is written, no route runs and no command is submitted
   Cites: arch C-5 proof ("a plaintext connection fails the handshake"); `server.rs:8-9` (the A2A listener's equivalent).

10. **The connection cap holds, and a permit is freed on drop** (R2; AD-21)
    **Given** `connections` connections open at once
    **When** one more client connects
    **Then** that connection is closed before any handshake work, and after one open connection drops, the next connection is served
    Cites: `contract.yaml:198` (`connections`); `lib.rs:1147-1159` (today's loopback overflow path reads and authenticates the head on the acceptor thread before its 503, which the remote face must not copy).

11. **A stalled handshake is dropped at `handshake_secs` without holding up others** (R2; AD-21)
    **Given** a client that opens TCP and never completes the TLS handshake
    **When** `handshake_secs` elapse
    **Then** the connection is dropped and its permit freed
    **And** a second client that connects meanwhile completes its handshake and request without waiting for the first
    Cites: `contract.yaml:211-214` (`deadlines`); `server.rs:427` (A2A's handshake timeout).

12. **An idle or slow-drip request is dropped at the request deadline** (R2; hole 2 witness; D-35.9-03)
    **Given** a completed handshake followed by an incomplete request that stays idle, and another that sends one byte at a time inside every per-read timeout
    **When** the deadline D-35.9-03 rules passes
    **Then** each connection is dropped with its permit freed, no route runs
    **And** the next valid request on a new connection succeeds
    Cites: `lib.rs:1683-1707` (`read_within`: one whole-request deadline), `:280`, `:297-301` (route budgets 10 s and 30 s); `contract.yaml:213-214` (`deadlines.request`).

13. **One door handler serves both faces** (R2; AD-21)
    **Given** the door's request handler
    **When** the loopback door and the remote door each serve a request
    **Then** both run the same handler over a `DoorStream` (`TcpStream` on loopback, the sync driver's `TlsConn` remotely), with the same route table, head and body bounds, per-read timeouts, bounded drain and shutdown
    Cites: `lib.rs:1331-1341` (`Incoming`, `stream: &mut TcpStream` `:1337`), `:1438-1480` (`serve_connection`), `:1527` (`read_head`), `:1683` (`read_within`), `:3227` (`respond`), `:3275-3296` (`respond_and_close`); `contract.yaml:205` (`TlsConn`), `:219` (`handler`).

14. **An `Authorization` header off-host is refused before any credential is read** (R2; AD-4 as amended; E35-Q2)
    **Given** a TLS request to the remote door carrying any `Authorization` header, with or without a valid assertion
    **When** the door reads its head
    **Then** it answers 400 `operator_bearer_offhost`, no verifier is consulted, no route runs and nothing is submitted
    Cites: `contract.yaml:226` (`authorization_header_present`); spine AD-4 ("the off-host face never accepts the door bearer"); `lib.rs:1596-1609` (today's bearer match, loopback mode only).

15. **A missing assertion off-host is refused** (R2)
    **Given** a TLS request to the remote door with no `X-Maos-Operator-Assertion` header
    **When** the door authenticates it
    **Then** it answers 401 `operator_assertion_required`, and no route runs
    Cites: `contract.yaml:225`; `lib.rs:328` (`ASSERTION_HEADER`).

16. **An invalid or expired assertion off-host is refused** (R2; D-35.9-05)
    **Given** a TLS request whose assertion has a bad signature, a wrong issuer or audience, or a past `exp`
    **When** the door authenticates it
    **Then** it answers 401 with the body D-35.9-05 rules, and no route runs
    Cites: `contract.yaml:227`; `lib.rs:324` (`UNAUTHORIZED_BODY`), `:1504`; `crates/maos-bin/src/enterprise_identity.rs:562-586` (`verify_operator_assertion`).

17. **A verifier outage off-host is refused 503** (R2; INV-5; D-35.9-05)
    **Given** SSO configured and its verifier unavailable (key set unhealthy, identity provider unreachable, clock unreadable)
    **When** a TLS request with an assertion reaches the remote door
    **Then** it answers 503 with the body D-35.9-05 rules, and no route runs
    Cites: `contract.yaml:228`; `lib.rs:1506` (`operator_unavailable`); `enterprise_identity.rs:567-583`; `docs/runbooks/ent-2-operator-authorization-provisioning.md:101-103` (configured-but-down SSO is 503).

18. **The remote face never yields the shared-bearer principal** (R2; AD-21; D-35.9-04)
    **Given** the remote door's admission mode
    **When** any request is authenticated there
    **Then** the only principal it can produce is a verified SSO principal, through the method D-35.9-04 rules, and no remote request can produce `single-bearer` or a `policy:<rule>` actor
    Cites: `lib.rs:933-940` (`OperatorCommandPort::authenticate` takes the bearer witness); `crates/maos-bin/src/operator_wiring.rs:196-210` (`authenticate`; `single_bearer` when SSO is off); `crates/maos-bin/src/operator_door.rs:4227-4237`; `crates/maos-domain/src/ports/operator_principal.rs:173-180` (`BearerAdmission`), `:267` (`human_sso`), `:303` (`single_bearer`).

19. **A valid assertion gets the same Cedar decision on its principal** (R2; hole 2 witness; D-35.9-18)
    **Given** a trusted server certificate, a valid assertion and no bearer
    **When** a remote request names a verb
    **Then** the door journals the per-verb Cedar decision keyed on the asserted principal before submit, a permitted verb runs, and a denied verb answers 403 `operator_forbidden` with its decision row and no effect
    **And** the reply names the principal in `X-Maos-Operator`
    Cites: `operator_door.rs:3845-3849` (`admit`, `authorize`); `operator_wiring.rs:135-149` (the query: action, resource kind, resource id), `crates/maos-pdp/src/operator_policy.rs:105` (`evaluate`); `lib.rs:330` (`OPERATOR_HEADER`); `docs/adr/ADR-062-mutating-operator-surface.md:318-407` (Amendment 24.1).

20. **Refusals before authentication are recorded as D-35.9-12 rules** (R2; INV-6)
    **Given** refused handshakes, over-cap connections and 400 or 401 answers on the remote face
    **When** they occur
    **Then** each is recorded as D-35.9-12 rules, and an unauthenticated flood writes no Transparency Log row
    Cites: `docs/adr/ADR-073-a2a-v1-http-listener.md:35` ("authentication refusals are counters plus a rate-limited stderr line and never a row", D-23-5-24 A).

21. **Faces with equal audiences refuse the boot** (R2; AD-21 audience rule; D-35.9-09)
    **Given** `[host.remote_door]` (audience `sso_audience`) and a `[host.a2a]` listener whose effective audience equals `sso_audience` (a trailing `/` ignored)
    **When** `maos serve` boots
    **Then** the boot is refused with the code D-35.9-09 rules, through the audience rule D-35.9-09 places
    Cites: `host_a2a.rs:259-293` (`effective_audiences`, `refuse_door_audience`), `:857-872`; `a2a_listener.rs:303`; `main.rs:11588` HEAD (`door_audience` from `SsoEnv::from_process()`); `docs/adr/ADR-071-host-configuration-file.md:119-122`; `contract.yaml:202`.

22. **`maos serve` binds the remote door after admission, stops it first, and ends when it ends** (R2; INV-5)
    **Given** a `maos serve` Host with `[host.remote_door]` and SSO configured
    **When** it boots, and later receives SIGTERM
    **Then** the remote door binds only after the operator admission is installed on the door port, and refuses requests rather than serving them if the port has none
    **And** on SIGTERM it stops accepting and joins its workers before the audit drain, in the order the A2A listener stops
    **And** a remote door whose accept loop ends on its own ends the Host's serving loop
    Cites: `main.rs:3957-3959` HEAD, `:3955` working tree (`is_door_root`; `serve` has `run_args`, `:2285-2287`), `:4173` HEAD, `:4171` working tree (`operator_wiring::install`), `:4200` HEAD (`bind_with_commands`), `:11605-11613` HEAD (`a2a_exited`), `:11647-11660` HEAD (shutdown order, Trap 16); `lib.rs:1218-1231` (`shutdown`).

23. **`maosctl` reaches an https endpoint with an assertion and no bearer** (R2; AD-4; D-35.9-11, D-35.9-20)
    **Given** `MAOS_OPERATOR_HTTP_ENDPOINT=https://<host>:<port>`, `MAOS_OPERATOR_CA_FILE` and an assertion from `MAOS_OPERATOR_ASSERTION_FILE` or `--assertion-file`
    **When** an operator runs a door verb
    **Then** `maosctl` verifies the server certificate against that CA, sends the assertion header and no `Authorization` header, and maps the reply as it maps the loopback door's
    **And** a missing CA file, a missing assertion or a set `MAOS_OPERATOR_BEARER_TOKEN` is handled as D-35.9-11 rules, before any connection
    Cites: `crates/maos-cli/src/door_client.rs:32`, `:34`, `:37` (`ENV_ENDPOINT`, `ENV_TOKEN`, `ENV_ASSERTION_FILE`), `:60-66` (`DoorConfig`, a `SocketAddr`), `:351-380` (`resolve_endpoint`, both-or-neither), `:416-434` (`parse_loopback_endpoint`), `:440-462` (`exchange`; bearer header `:458`); `crates/maos-cli/Cargo.toml:19-20` (`tls` feature); `contract.yaml:231-235` (`client`).

24. **`maosctl` refuses an untrusted server and never falls back to the local home** (R2; INV-5)
    **Given** an https endpoint whose certificate does not chain to `MAOS_OPERATOR_CA_FILE`, or whose port refuses the connection
    **When** a door verb runs
    **Then** an untrusted certificate fails the handshake with no request byte sent
    **And** a refused connection is reported as an unreachable remote door, with no home-lock probe and no offline child against the local home
    Cites: `door_client.rs:713` (`door_class_connect_refused`, local home-lock probe), `:543` (`probe_home_lock`); arch C-5 proof ("the client refuses an untrusted server certificate").

25. **The hole-2 witness runs through a real TLS client and the configured listener** (R2, R7; hole 2; C-5 proof)
    **Given** `crates/maos-bin/tests/remote_door_35_9.rs` (name forecast), a scratch CA and server certificate, a static-JWKS SSO fixture and a provisioned Cedar policy
    **When** it drives the listener `maos serve` builds from `[host.remote_door]` with a real rustls client
    **Then** criteria 9 to 12, 14 to 17 and 19 hold through that listener, and the witness function named in the hole-2 row is one of its tests
    Cites: `crates/maos-bin/tests/a2a_listener_23_5.rs:194` (`rcgen` certificate), `:286-306` (rustls client); `crates/maos-bin/tests/operator_plane_24.rs:170` (JWT fixture `token`); arch C-5 proof list.

26. **`claim.hole2.operator` re-derives the witness offline, and the table closes hole 2** (R7; C-8; AD-24; D-35.9-13, D-35.9-14, D-35.9-15)
    **Given** `maos verify --offline`, with and without `--config`
    **When** the leg D-35.9-13 rules runs
    **Then** it passes when the production loader refuses `[host.remote_door]` without SSO and the production remote face refuses a request that carries a bearer and no assertion, and fails when either is admitted
    **And** `docs/controls/failure-modes.toml` shows hole 2 `closed` with that witness and leg, the control rows of D-35.9-14 and the families of D-35.9-15, and `cargo xtask check-failure-modes` passes
    Cites: `crates/maos-bin/src/verify_exercises.rs:38-48` (`Spec`), `:50` (`SPECS: [Spec; 16]`; story 7 forecasts 17), `:157-181` (hole legs), `:2124`, `:2143` (per-build variants); `crates/maos-bin/tests/verify_25_1.rs:25-46` (`LEGS: [&str; 20]`); `docs/controls/failure-modes.toml:97-107` (`door_authentication`), `:156-162` (hole 2 `open`), `:208-229` (families); `contract.yaml:297-301`.

27. **The journey adds an off-host `maosctl` call over TLS** (R7; C-9)
    **Given** story 8's `crates/maos-journey-test/tests/claims_hold_35.rs`, with real processes, one home, prebuilt binaries and loopback fixtures only
    **When** the journey runs with `[host.remote_door]` bound to a loopback address, a static-JWKS SSO fixture and a provisioned policy
    **Then** `maosctl` with an https endpoint, a CA file and an assertion gets a permitted verb's result
    **And** the same call with a bearer instead of an assertion is refused 400
    **And** the journey's offline report shows the hole-2 leg at `PASS`, with the closed-hole set equal to the table's
    Cites (forecast): 35.8 story criteria 18 and 20, D-35.8-16. At HEAD: `crates/maos-journey-test/tests/interop_session_23.rs:3-27` (pattern); `crates/maos-journey-test/src/host.rs:25-138` (`Binaries`, `Host`, `write_config_with`).

28. **The records name the face and what it does not claim** (R2, R7; epic C3; D-35.9-16, D-35.9-17, D-35.9-19)
    **Given** the tree at the end of this story
    **When** an operator reads the records
    **Then** `RELEASE-HOLDS.md` moves rows B1, B2 and 23-2.a and adds row 35-9.a as D-35.9-16 rules, the decision records of D-35.9-17 are written, the ENT-2 runbook and the run guide document `[host.remote_door]` and the `maosctl` https client, and `docs/testing/trust-boundary-paths.txt` is changed as D-35.9-19 rules
    **And** `MAOS_OPERATOR_CA_FILE` is registered, and `cargo xtask check-env-contract`, `check-outbound-sites` and `check-ticket-tree` pass
    Cites: `RELEASE-HOLDS.md:143` (B1), `:144` (B2), `:241` (23-2.a), `:487-514` (Epic 35 section, "Lifted by" notes `:494`, `:499`, `:504`); `docs/adr/ADR-062-mutating-operator-surface.md:409` (last amendment, 24.5); `docs/adr/ADR-071-host-configuration-file.md:307` (last amendment, 35.3); `docs/runbooks/ent-2-operator-authorization-provisioning.md:99-127`; `docs/maos.dev/run-maos.md:415`; `crates/maos-bin/src/env_contract.rs:965` (`MAOS_OPERATOR_HTTP_ENDPOINT`); `xtask/outbound-sites.toml:144-149` (`door_client` `operator_tool`), `:158-163` (door listener), `:137-142` (hole-1 leg listener).

29. **The five feature shapes compile, and compatibility holds** (R7; epic C6)
    **Given** the tree at the end of this story
    **When** the close checks run
    **Then** `maos-bin` compiles with `--no-default-features --features air-gap`, `--no-default-features`, `--features network`, `--no-default-features --features network,wasm-host` and the default features, and `maos-cli` compiles with and without its `tls` feature
    **And** `ABI_VERSION` stays 1 and `check-host-surface` passes
    Cites: `_bmad-output/initiative-maos/tickets/epic-29-residual-closure/epic-29-residual-closure-retrospective.md:19`; `crates/maos-bin/Cargo.toml:15-36` (features), `:54` (`maos-cli`, no default features); `crates/maos-spirit-abi/src/lib.rs:74`.

## Constraints

- One TLS endpoint design (AD-21): `tls_listener.rs` is the only place the remote face's server configuration, permits, handshake deadline and audience registration live; story 10 adds the async driver to it and E39's MCP face mounts on that. No second listener design, and no change to `A2aServer` beyond the shared PEM loader.
- One door handler: the remote face reuses the loopback door's routes, bounds and admission; a route, bound or Cedar query copied for the remote face is a defect.
- The shared door secret never travels off-host: the remote face refuses an `Authorization` header (400), and `maosctl` never writes one to an https endpoint (AD-4 as amended, E35-Q2).
- Additive settings only: one new table `[host.remote_door]`, absent class `closed`; no scalar key, no `MAOS_*` Host name (tables carry none, ADR-071 §2). The one new environment name is `maosctl`'s `MAOS_OPERATOR_CA_FILE`. `maos run` opens no off-host door (tables are `serve`-only). No setup step is added for a Host without the table (epic C8; OKR-8).
- `maos-cli` gains no `maos-control` edge and no `maos-kernel-core` edge (`door_client.rs:18-23`, `dep_kernel_core_free_test.rs`); the https client is a `maosctl` operator tool, outside the Host claim, listed in `xtask/outbound-sites.toml` as `operator_tool` with its connect, name resolution and `rustls::ClientConnection::new` sites.
- The listener is a `listener` site in `xtask/outbound-sites.toml`; `rustls` is not on the gate's network-crate list (`:29-30`), so no `[[dependent]]` entry is added.
- Shared files (`main.rs`, `host_config.rs`, `host_a2a.rs`, `a2a_listener.rs`, `verify_exercises.rs`, `failure-modes.toml`, `RELEASE-HOLDS.md`, ADR-062, ADR-071, `outbound-sites.toml`) take additions in this story's own functions, rows and paragraphs. Story 7 is editing `main.rs` in the working tree: rebase cites on what story 7 lands and record any difference in the plan.
- Story 8 is not built: before planning, re-measure every forecast cite into `claims_hold_35.rs`, its helpers and the hole-5 leg count (`SPECS`, `verify_25_1.rs` `LEGS`).
- Kernel forecast: 0 tokei (epic C5). Method: read the files this story touches: `crates/maos-control/src/lib.rs` (handler, `DoorStream`, admission mode; `maos-control` depends on `maos-kernel-core` but no kernel file changes), `crates/maos-bin/src/{tls_listener.rs (new), host_config.rs, host_a2a.rs, a2a_listener.rs, operator_wiring.rs, operator_door.rs, main.rs, lib.rs, verify_exercises.rs, env_contract.rs}`, `crates/maos-cli/src/door_client.rs` and `Cargo.toml`, `crates/maos-journey-test/tests/claims_hold_35.rs`, `xtask/outbound-sites.toml`, docs and `failure-modes.toml`. None is under `crates/maos-kernel-core`; the kernel calls made today (`cap_tokens::init_monotonic_base`) are unchanged. Measured at HEAD `daf32b56`: `kloc-check --json` `maos-kernel-core` 22,948 (alarm 23,000, envelope 24,000; 52 lines below the alarm), `check-kernel-baseline` passed (29,349 physical lines, 89 files, set hash `aad75377…`). Landing task: measure with `check-kernel-baseline --json` and `kloc-check --json`; on any nonzero delta, re-pin with `scripts/repin.py --apply --story 35-9` and write the HISTORY row in the same commit. A delta that would cross 23,000 stops the landing for an `ENVELOPE ALARM` D-row.
- Proof (`docs/testing/proof-contract.md:14-35`): at most one plant per criterion; one real-tree plant at close: make the `RemoteAssertion` mode accept a request with an `Authorization` header and no assertion, observe the hole-2 witness and `claim.hole2.operator` fail, restore from a copy, record the per-plant wall-clock.
- Trust boundary (epic C8; `proof-contract.md:61-68`): the PR owes one static review by a model family other than the author's (`Reviewed-by-family:` line).

## Boundaries

- Must not change: the loopback door's bind rule, bearer check, assertion rules and routes; what a Cedar decision depends on (D-35.9-18); the A2A listener's behaviour, codes and limits; the log is written before delivery; payloads stay out of the signed log (INV-11).
- Must not change: `maosctl` against a loopback `tcp://`, `http://` or bare endpoint, or `control.json` discovery.
- Out: the async driver and its fixture face (story 10); E39's MCP face; mutual TLS or DPoP sender binding (AD-4's later layer); certificate rotation without a restart; `maos shell` reaching a remote door; a Cedar context naming the face unless D-35.9-18 B is ruled.
- Out: the final-tree rerun of the journey, feature shapes and kernel ledger (story 10).
- Touch point: story 8's `claims_hold_35.rs` gains the off-host leg here; story 10 reruns it.
- Touch point: story 10 adds `tokio-rustls` as a `maos-bin` dependency for the async driver (it is a dev-dependency only at HEAD, `crates/maos-bin/Cargo.toml:156`).
- Touch point: E44's setup writes no `[host.remote_door]` by default (AD-4: off-host is off by default).

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/epic-35-claims-that-hold.md, sections Requirements (R2, R7), Constraints (C2, C3, C5, C6, C7, C8), Boundaries, Notes (E35-Q2)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-5--shared-tls-listener-and-the-off-host-door-face-area-a5-wave-2-hole-2 (AD-21)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-2--host-configuration-shape-area-a0-lands-the-shape-each-area-adds-its-keys (`[host.remote_door]`)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-8--claim-legs-in-maos-verify---offline-each-holes-area (`claim.hole2.operator`, AD-24)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-9--epic-exit-verification (journey)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml (host_configuration.tables, tls_listener, operator_door_remote, verify_offline_legs)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-4)
- architecture — docs/adr/ADR-062-mutating-operator-surface.md, Amendment — Story 24.1
- architecture — docs/adr/ADR-071-host-configuration-file.md, Amendment — Story 23-5 (audience rule, limits table)
- architecture — docs/adr/ADR-073-a2a-v1-http-listener.md (authentication refusals, TLS listener pattern)
- architecture — docs/testing/proof-contract.md, The rule; Plants; Review by path
- runbook — docs/runbooks/ent-2-operator-authorization-provisioning.md, 2. SSO for the operator door
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-an-operator-sees-every-upgrade-refusal-before-switching-bina.md, criteria 18 and 20, D-35.8-16 (journey, forecast)
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-every-control-declares-how-it-fails-and-the-host-has-one-set-plan.md, Implementation Notes (`HOST_SETTINGS`, families, `maos verify --config`)
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-every-http-request-the-host-makes-goes-through-one-policed-factory-plan.md, Implementation Notes (outbound-site kinds; D-35.2-04 `fixture`)

## Notes

- Risk high: a wrong remote face lets a network caller direct the Host, or lets the shared bearer travel off-host. Check beyond the criteria: the other-family trust-boundary review (epic C8) and the real-tree plant above.
- OKR-1 / INV-7: closes hole 2 (off-host operator) with `claim.hole2.operator`; moves R2 and R7; holds INV-5, INV-6, INV-10, INV-11. With this story and story 7, holes 1 to 5 are closed (OKR-1 Good for the epic).
- Reading (not open): the loopback door already verifies an assertion on every request when SSO is configured, and per-verb Cedar keys on the principal (Story 24.1, ADR-062 Amendment 24.1); the remote face adds TLS, the assertion as the only credential and the bind rule.
- Reading (not open): the A2A listener already refuses an effective audience equal to `MAOS_SSO_AUDIENCE` (`host_a2a.rs:857-872`, `a2a_listener.rs:303`), and the remote door's audience is `sso_audience`, so the entry's "audience equal to A2A's refuses boot" already holds at HEAD whenever SSO is set; D-35.9-09 decides where the rule lives.
- kloc forecast (method: read the touched files; production code, ungated, printed by `kloc-check`; working-tree sizes in brackets, which include story 7's uncommitted slices): `maos-bin` +580 to +990 [78,442] (`tls_listener.rs` 250 to 400: endpoint, PEM loader moved from `a2a_listener.rs` (−15 there), permits, sync driver and `TlsConn`, deadlines, audience registry; table admission 120 to 200; remote admission in `operator_wiring.rs` 30 to 60; `main.rs` wiring and shutdown 60 to 110; hole-2 leg 120 to 200); `maos-control` +80 to +160 [3,352] (`DoorStream`, admission mode, remote refusals); `maos-cli` +150 to +260 [8,440] (https endpoint, CA loading, rustls client, no-bearer rule, connect-refused branch); `maos-domain` 0 to +20; `maos-journey-test` src 0 to +60 [2,085]; `xtask` 0 [55,875] (TOML entries only); `maos-kernel-core` 0 [22,948]. Tests +900 to +1,500 (`remote_door_35_9.rs` 500 to 800; host-file tests 100 to 200; `maosctl` https tests 150 to 250; leg test 80 to 150; journey leg 100 to 200). Measured at `daf32b56` with `kloc-check --json` on the working tree.

### Open choices (D-rows; the operator rules, none is decided here)

| D-row | Question | Options | Recommendation | Evidence |
|---|---|---|---|---|
| D-35.9-01 | Where is the absent class of a table declared? `HOST_SETTINGS` holds scalar keys with environment names only. | **A** a `HOST_TABLES` list of `(table, Absent)` holding `[host.a2a]` and `[host.remote_door]`, both `Closed`, checked by the absent-class unit test. **B** a `HOST_SETTINGS` row with no environment name. **C** declared in ADR-071 only, with a test that an absent table binds nothing. | A | `host_config.rs:82-146` (scalar rows), `:241-244` (`[host.a2a]` "Absent: no listener" in a comment), `:846-900`; `contract.yaml:97`; epic C7. B breaks the `(key, env, absent)` shape every reader of `HOST_SETTINGS` uses. |
| D-35.9-02 | Defaults and bounds of `[host.remote_door.limits]`. | **A** `connections` 16 (the door's worker pool), `handshake_secs` 5, `request_secs` 5 (the door's read deadline); bounds 1..=1,000 connections, 1..=60 s. **B** A2A's: `connections` 64, `handshake_secs` 5, `request_secs` 5; connections 1..=1,000,000. **C** B with `request_secs` 10. | A | `lib.rs:280` (5 s), `:293` (16 workers); `host_a2a.rs:139-152`, `:556-616`; `server.rs:219-227`; arch "Deferred to bmad-build" ("start from A2A's 64 connections and 5 s handshake"). The sync driver spends one thread per connection, as the loopback door does. |
| D-35.9-03 | What does `request_secs` cover? Routes wait up to 10 s or 30 s for their kernel transition. | **A** one absolute deadline from handshake completion over reading the head and body (today's `REQUEST_READ_DEADLINE` meaning); the route runs under its own budget; the response write gets its own `request_secs` bound from its start. **B** one absolute deadline over the whole connection (read, route, write), so `request_secs` must exceed the 30 s long-route budget. **C** A, but the write shares what is left of the read deadline. | A | `contract.yaml:213-214` ("carried through every read and write"); `lib.rs:280`, `:297-301`, `:1683-1707`; `door_client.rs:441` (client read budget = route budget + 5 s). B lets a slow-drip client hold a permit for over 30 s; C cuts every long route. |
| D-35.9-04 | How does the remote face authenticate without the bearer witness? | **A** a new `OperatorCommandPort::authenticate_remote(&Assertion)` that fails closed by default; `OperatorAdmission::authenticate_remote` verifies with SSO required and never builds `single_bearer`. **B** one `authenticate(DoorCredential, Option<&Assertion>)` with `DoorCredential::{Bearer(BearerAdmission), Tls}`, replacing today's parameter. **C** mint a `BearerAdmission` on the remote path and rely on the SSO-required bind. | A | `lib.rs:933-940`; `operator_wiring.rs:196-210`; `operator_door.rs:4227-4237`; `operator_principal.rs:173-180`, `:303` (`single_bearer` needs the witness). C turns the witness into a lie and yields `single-bearer` if SSO is ever off at request time. |
| D-35.9-05 | Bodies of the remote face's 401 for an invalid or expired assertion and 503 for a verifier outage. | **A** the door's today: 401 `{"error":"unauthorized"}` and 503 `operator_unavailable`. **B** typed: 401 `operator_assertion_invalid`, 503 `operator_verifier_unavailable` (the one-shot codes), remote face only. **C** B on both faces (the loopback door's bodies change). | A | `lib.rs:324`, `:1504-1506`, `:1280` (`operator_unavailable` also means "policy unprovisioned"); `crates/maos-bin/src/operator_oneshot.rs:367`, `:406`; `door_client.rs:590` (`maosctl` maps 401); `contract.yaml:227-228` (status only). |
| D-35.9-06 | Refusal code of a malformed `[host.remote_door]` table. | **A** a new `host_config_remote_door` (as `host_config_a2a`). **B** `host_config_setting`. **C** `host_config_parse`. | A | `host_config.rs:179` (`host_config_a2a`), `:153-182`; `contract.yaml:99` lists only `host_config_remote_door_sso` and `remote_door_unsupported_build` for the table. |
| D-35.9-07 | SSO set in the file or environment but configured-down when the Host boots. | **A** bind; every request answers 503 until the verifier is healthy, as the loopback door does. **B** refuse the boot `host_config_remote_door_sso` when the enterprise runtime reports SSO configured-down. | A | `enterprise_identity.rs:441-443`, `:567-571` (configured-down is "unavailable"); ENT-2 `:101-103`. B makes a Host's start depend on its identity provider being reachable at boot. |
| D-35.9-08 | May `bind` be a loopback address? | **A** any `ip:port` with a nonzero port, loopback included (hermetic tests, a local TLS terminator). **B** refuse a loopback `bind`, since the loopback door serves loopback. | A | Criterion 27 and C-9 run on loopback fixtures only; `host_a2a.rs:331-336` (the A2A rule); `interop_session_23.rs:3-27`. |
| D-35.9-09 | Where does the equal-audience rule live, and with which code? | **A** this story builds the audience registry in `tls_listener`: the remote door registers `sso_audience`, the A2A listener registers its effective audiences through the same registry (its own check moves there), and a collision keeps `host_config_a2a` when an A2A audience is involved. **B** keep A2A's check where it is (it already refuses `sso_audience`), and story 10 builds the registry. | A | Entry 10: "the same handshake deadline, connection cap and audience registry"; `host_a2a.rs:284-293`, `:857-872`; `a2a_listener.rs:303`; `contract.yaml:202`. |
| D-35.9-10 | File rule for `tls_key`. | **A** A2A's: a readable regular file. **B** the private-file rule (`read_private_file`: no symlink, no group or other mode bit) for the door's key only. **C** B for the door and A2A (A2A's rule changes, a breaking change). | B | `host_a2a.rs:742-762`, `:804`; the door's key guards a credential-bearing endpoint. |
| D-35.9-11 | How does `maosctl` take an https endpoint, given the both-or-neither rule? | **A** `MAOS_OPERATOR_HTTP_ENDPOINT=https://<host>:<port>` alone; the pair rule applies to loopback forms only; with https a set `MAOS_OPERATOR_BEARER_TOKEN` is a configuration error, and `MAOS_OPERATOR_CA_FILE` and an assertion are required (each missing one a configuration error, exit 78). **B** A, but a set token is ignored. **C** a new name `MAOS_OPERATOR_REMOTE_ENDPOINT`, leaving the pair rule untouched. | A | `door_client.rs:351-380`, `:416-434`; `contract.yaml:232-235` (endpoint in `MAOS_OPERATOR_HTTP_ENDPOINT`, CA required, no bearer). B lets a misconfigured operator believe a token matters. |
| D-35.9-12 | How are refusals before authentication recorded? | **A** counters plus a rate-limited stderr line, never a Transparency Log row (ADR-073's rule for A2A). **B** one log row per refusal. **C** as the loopback door today: the response only. | A | `ADR-073-a2a-v1-http-listener.md:35` (D-23-5-24 A); an off-host face is reachable by any network caller, so B lets a flood grow the log. |
| D-35.9-13 | Mechanism of `claim.hole2.operator`. | **A** in process: the production `tls_listener` and door handler on a loopback scratch listener with a scratch certificate and a scripted verifier, a TLS client in the leg sending a bearer and no assertion (400) and no assertion (401), plus the production loader refusing the table without SSO; outbound-site entries for the leg's listener (`listener`) and client (`fixture`). **B** in memory: the door handler over an in-memory `DoorStream` (no socket, no TLS), plus the loader refusal. **C** A on `online-adapters` builds; elsewhere the leg reports the loader's `remote_door_unsupported_build` refusal as its evidence. | C | `verify_exercises.rs:2124`, `:2143` (per-build variants of hole 4); `xtask/outbound-sites.toml:137-142` (the hole-1 leg's listener); C-8 ("a TLS request with a bearer and no assertion is refused"); `ADR-075-one-policed-outbound-factory.md` D-35.2-04 A (`fixture` kind). The leg reads `EffectiveSettings`, which holds no table, so its evidence names the SSO state only. |
| D-35.9-14 | Which control rows hold the remote face? | **A** a new row `remote_operator_door` (`closed`; codes `operator_assertion_required`, `operator_bearer_offhost`, `host_config_remote_door_sso`, `remote_door_unsupported_build` and those of D-35.9-05/06; its tests; holds `35-9.a`; markers in `tls_listener.rs` and the remote branch of `maos-control`), and hole 2's `controls` = `door_authentication`, `remote_operator_door`. **B** widen `door_authentication` to both faces. | A | `failure-modes.toml:97-107`, `:156-162`; epic C2 ("a control this epic adds ... its failure-mode row"). |
| D-35.9-15 | Which refusal-code families are added? About 37 `operator_*` literals already exist in production code. | **A** none: the new codes are listed in the row and not family-enforced. **B** narrow families `remote_door_` and `host_config_remote_door_`. **C** `operator_` and `host_config_` families, with every existing literal assigned to a row or an ignore list. | B | `failure-modes.toml:208-229` (four families at HEAD; story 7's working tree adds `launch_` at `:258-261`); arch C-1 names `operator_` and `host_config_` as examples; `operator_oneshot.rs:354-444`, `shell_host.rs:255` (existing `operator_*` codes outside the door). C is a table-wide audit beyond this story. |
| D-35.9-16 | How do B1, B2 and 23-2.a move? With SSO off, the loopback door's principal stays the shared `single-bearer`. | **A** B1 lifted (24.1's principal and per-verb Cedar, plus this face) and B2 lifted (successor: this face), each in a "Lifted by 35.9" note; 23-2.a rewritten (off-host the assertion is the only credential; on loopback a bearer holder still chooses the assertion); new row 35-9.a (an assertion is a bearer credential until `exp`, no sender binding; rotation is a restart; `maosctl` is outside the Host claim; SSO off leaves `single-bearer` on loopback). **B** A, but B1 rewritten in place to the SSO-off boundary instead of lifted. **C** lift all three rows. | A | `RELEASE-HOLDS.md:143`, `:144`, `:241`, `:494`, `:499`, `:504` ("Lifted by" pattern); arch C-5 hold rows; C3. |
| D-35.9-17 | Which decision records? | **A** a new ADR for AD-21 (number read at landing; ADR-077 if story 7 takes ADR-076), an ADR-062 amendment "Epic 35, off-host operator face", an ADR-071 amendment for `[host.remote_door]`, and the index row. **B** the ADR-062 and ADR-071 amendments only, as C-5 lists. | A | Spine Contract index ("One ADR per AD, numbered from ADR-074", `arch-spine-proven-composable-host.md:315`); ADR-074 and ADR-075 (stories 4 and 2); 35.7 D-35.7-19 A. |
| D-35.9-18 | Does Cedar see which face a request came through? | **A** no: the same query (principal, action, resource), as C-5 and the contract say. **B** add a `door` context (`loopback` or `remote`) so a policy can keep verbs local-only. | A | `contract.yaml:230`; `operator_wiring.rs:135-149` (no context today); B is an additive later layer an operator can ask for without changing the claim. |
| D-35.9-19 | Is the door added to the trust-boundary path list? | **A** add `crates/maos-control/src/lib.rs`, `crates/maos-bin/src/tls_listener.rs`, `crates/maos-bin/src/operator_wiring.rs` and `crates/maos-cli/src/door_client.rs` to `docs/testing/trust-boundary-paths.txt`, so later changes owe the review. **B** one review for this story only; the list is unchanged. | A | Epic C8 ("the door owes one other-family review as a trust-boundary path"); `trust-boundary-paths.txt` lists no door file today; `proof-contract.md:61-68`. |
| D-35.9-20 | How does `maosctl` get its TLS client? `maos-cli` has no direct `rustls` dependency. | **A** an optional `rustls` dependency (ring, std, tls12) under `maos-cli`'s existing `tls` feature; without it an https endpoint is refused "unsupported in this build". **B** an always-on dependency. **C** reuse `maos-registry`'s TLS client. | A | `crates/maos-cli/Cargo.toml:19-20`; `crates/maos-bin/Cargo.toml:20` (`network` enables `maos-cli/tls`), `:54` (no default features: the air-gap shape stays TLS-free); `crates/maos-registry/Cargo.toml:31`, `:46`. C ties the door client to the registry crate. |

No kernel D-row: the forecast is 0, and HEAD sits at 22,948 tokei, 52 lines below the 23,000 alarm.

### Cites that drifted (design read at `35a799a9`; re-measured at HEAD `daf32b56`; the arch doc, contract and spine are not edited by this story)

| Cite in the source | Now |
|---|---|
| Arch Codebase grounding `maos-control/src/lib.rs:1116-1130` (empty bearer, loopback refusal); spine AD-4 and C-5 `lib.rs:1122-1125` | `:1116-1121` (empty bearer), `:1122-1127` (loopback refusal), `:1128` (bind) |
| Arch `serve_connection` `:1438-1508,1591-1610` | `serve_connection` `:1438-1480`, `authenticate` `:1485-1508`, bearer match `:1595-1609` |
| Arch per-read timeouts and drain `:1682-1707,3274-3295` | `read_within` `:1683-1707`, `respond_and_close` `:3275-3296` |
| Arch `operator_wiring.rs:185-210` | `authenticate` `:196-210` (doc from `:185`) |
| Arch `enterprise_identity.rs:559-585` (`verify_operator_assertion`), `:438-439` (`sso_configured`), `:2185-2192` (issuer split) | `:562-586`, `:441-443`, `:2222-2227` |
| Arch `operator_door.rs:3844-3902` (Cedar before submit), `:4225-4239` (`authenticate`) | `admit` `:3845`; `authenticate` `:4227-4237` |
| Arch `a2a_listener.rs:514-526`; `contract.yaml:200` "moved from a2a_listener.rs:514-526" | `tls_config` `:516-529` |
| Arch `door_client.rs:329-469` | `resolve_door` `:339`, `resolve_endpoint` `:351-380`, `parse_loopback_endpoint` `:416-434`, `exchange` `:440`, connect `:450` |
| Arch `host_config.rs:437-441` (`door_bind` loopback), `:53-68,125-155,334-344` (`HOST_SETTINGS`) | `:692-697`; `HOST_SETTINGS` `:82-146`, `Absent` `:73-78` |
| Arch main.rs A5 door wiring `:3940-4009,4180-4195` | HEAD `:3957-4045` (door configuration), `:4173` (`operator_wiring::install`), `:4200` (`bind_with_commands`); working tree (story 7) `:3955`, `:4171` |
| Arch contention sizes: `maos-control/src/lib.rs` 3,296, `operator_door.rs` 5,264, `host_config.rs` 517, `verify_exercises.rs` 2,039, `main.rs` 20,517 | 3,297; 5,265; 902; 2,871; 20,636 at HEAD (20,326 in the working tree) |
| Arch Stack: `tokio-rustls` 0.26.4 "already a `maos-bin` dependency" | a `[dev-dependencies]` entry only (`crates/maos-bin/Cargo.toml:156`); `rustls` is an optional normal dependency under `online-adapters` (`:36`, `:118`). Story 10's async driver adds it |
| Arch C-8 `verify_exercises.rs:35-44` (`SPECS`) | `SPECS: [Spec; 16]` at `:50` (17 once story 7 lands, forecast); `verify_25_1.rs:25` `LEGS: [&str; 20]` |
| Arch C-1 families include `operator_` and `host_config_` | `failure-modes.toml:208-229` holds `outbound_`, `budget_`, `installed_publisher_`, `publisher_pins_` only (D-35.9-15); story 7's uncommitted change adds `launch_` and moves `door_authentication` to `:97-108`, hole 2 to `:182-188` and the families to `:238-261` |
| `RELEASE-HOLDS.md:241,143,144` (23-2.a, B1, B2) | unchanged; Epic 35 section `:487-514` |
| `contract.yaml:232` `client.endpoint` in `MAOS_OPERATOR_HTTP_ENDPOINT` | that name is half of a both-or-neither pair with `MAOS_OPERATOR_BEARER_TOKEN` (`door_client.rs:351-380`); D-35.9-11 |

### Source observations

- Source conflict (contract against tree): `MAOS_OPERATOR_HTTP_ENDPOINT` must be set together with `MAOS_OPERATOR_BEARER_TOKEN`, and `parse_loopback_endpoint` refuses any non-loopback address, while the contract puts the https endpoint in that name with no bearer. D-35.9-11.
- Source conflict (design against tree): C-5 carries one absolute deadline "through every read and write" from handshake completion, but the door's long routes wait up to 30 s between the read and the write (`lib.rs:297-301`), so a literal reading cuts them or needs `request_secs` above 30 s. D-35.9-03.
- Source conflict (design against tree): C-2 gives `[host.remote_door]` the absent class `closed`, but absent classes are recorded only for scalar keys (`HOST_SETTINGS`), and `[host.a2a]` has none. D-35.9-01.
- Source conflict (design against tree): C-5's 503 "verifier unavailable" reuses a body the door also answers for an unprovisioned policy (`operator_unavailable`, `lib.rs:1280`, `:1506`). D-35.9-05.
- Source observation (entry against tree): the entry's "with an audience equal to A2A's, refuses to boot" already holds at HEAD whenever SSO is set (`host_a2a.rs:857-872`); the remote door adds a face to the rule, not the rule. D-35.9-09.
- Source observation (design against design): C-5 says B1 "closes with 24.1's principal and this face", but with SSO off the loopback door's principal is still the shared `single-bearer` (`operator_wiring.rs:208`). D-35.9-16.
- Source observation (process): the role's landing task asks for a kernel HISTORY row, but `xtask/kloc.toml` holds no HISTORY block and `scripts/repin.py:473` records history in the commit message (`proof-contract.md:73`); with a 0 forecast the task does not fire. The plan should say where the row goes if it does.
- Source observation (forecast): story 8 builds `claims_hold_35.rs`; story 7 adds the hole-5 leg (`SPECS` 17); both are re-measured when this story is planned.
