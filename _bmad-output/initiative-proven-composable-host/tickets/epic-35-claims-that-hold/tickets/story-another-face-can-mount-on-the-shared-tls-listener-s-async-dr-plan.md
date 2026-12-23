---
title: 'pch/35.10 Another face can mount on the shared TLS listener''s async driver'
type: feature
ticket: 10
created: '2026-12-22'
status: built
baseline_revision: '78b0e3b01b4642d99bbfec292e283bc5147e6650'
route: full
route_source: pinned
risk: medium
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-another-face-can-mount-on-the-shared-tls-listener-s-async-dr.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-a-remote-operator-directs-the-host-over-tls-with-a-per-reque-plan.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml
  - crates/maos-bin/src/tls_listener.rs
  - docs/adr/ADR-077-one-tls-endpoint-and-the-off-host-operator-door.md
  - docs/controls/failure-modes.toml
  - docs/testing/proof-contract.md
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** R2, R7 (epic 35); INV-2 (mediated or refused: the new bind is a named `listener` site), INV-5 (fail closed), INV-6 (no gaps), INV-9 (kernel envelope), INV-10 (compatibility); OKR-1 (no hole changes status here; the exit reading is holes 1 to 5 closed); AD-21, AD-24; C-5, C-9. Story: [story-another-face-can-mount-on-the-shared-tls-listener-s-async-dr.md](story-another-face-can-mount-on-the-shared-tls-listener-s-async-dr.md). Operator rulings: every D-35.10-01..12 at the recommended option, i.e. D-01 A, D-02 C, D-03 A, D-04 A, D-05 A, D-06 A, D-07 A, D-08 A, D-09 A, D-10 A, D-11 A, D-12 A.

**Problem:** The shared TLS endpoint story 35.9 built has only a synchronous driver, so E39's MCP face would have to build a second listener, and nothing yet reruns the epic's claims together on the final tree: the exit journey, the five feature shapes, the compatibility checks and the kernel ledger.

**Approach:** Add the endpoint's async driver to `tls_listener.rs` with the sync driver's face-mount shape, handshake deadline, permit cap and audience registry, enforce `request_secs` in the driver, settle the two deferred E35 items (the kernel-owned code site through a table field, the live Worker start by running the tests where the substrate exists), record the exit in the release, ADR, proof-contract and plan records, and rerun the epic's gates on the final tree.

## Boundaries & Constraints

**Always:** One endpoint: the async driver reuses the config type, PEM loader, server configuration, permit type, counters and audience registry of story 35.9; a second copy of any of them is a defect. INV-5: a failed or stalled handshake, an over-cap connection and a connection past its deadline are closed before or without reaching a route. The sync driver, the door face, `[host.remote_door]`, the loopback door and the A2A listener behave as before. Shared files take additions only (`main.rs`, `host_config.rs`, ADR-071, `verify_exercises.rs`, `failure-modes.toml`, `RELEASE-HOLDS.md`, `xtask/outbound-sites.toml`). Kernel forecast 0 tokei (22,948 of the 23,000 alarm): a change that would grow `crates/maos-kernel-core/src` stops the work and is reported. Tests are hermetic and loopback-only with scratch certificates and bounded waits, never fixed sleeps as oracles.

**Never:** Add a Host key, an absent class or an environment name. Mount a production face on the async driver (E39 owns the MCP face). Move the A2A listener onto the shared endpoint or add a client-authentication mode to it (D-35.10-04 A). Touch `crates/maos-kernel-core`. Move any hole row, rewrite `RELEASE-HOLDS.md` rows, or edit the arch doc or contract. Run the real-tree plant (the orchestrator's). Fix a red outside E35-owned files (D-35.10-12 A: stop and report).

## I/O & Edge-Case Matrix

| ID | Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----|----------|--------------|---------------------------|----------------|
| R2-01 | Face mounts | `EndpointConfig` plus an `AsyncHandler` built outside `tls_listener.rs` | handshake completes, the face receives `AsyncConn`, a guard around `tokio_rustls::server::TlsStream<TcpStream>` | bind or TLS material error is `host_config_remote_door`, nothing left running |
| R2-02 | Terms | TLS 1.3-only and TLS 1.2-only clients | both complete with ALPN `http/1.1` and the endpoint's certificate; no client certificate requested | — |
| R2-03 | Plaintext | HTTP bytes, no ClientHello | handshake fails, face never invoked, permit freed | counter `handshake_failed` |
| R2-04 | Stalled handshake | TCP open and silent; partial ClientHello | closed at `handshake_secs`, face never invoked, permit freed | counter `handshake_timeout` |
| R2-05 | Over the cap | `connections` held, one more | closed unserved before any handshake work | counter `over_cap` |
| R2-06 | Permit freed | a held connection ends | a new client is served without restarting the driver | — |
| R2-07 | Absolute deadline | idle client; one byte per 100 ms | dropped at handshake completion + `request_secs`, permit freed, next client served | the face's future is dropped (D-01 A) |
| R2-08 | Stop | two open connections, stop | no further accept, both closed, permits released | `shutdown()` returns after the permits are free |
| R2-09 | Equal audience | a mounted face claims the door's or an A2A audience (a trailing `/` ignored) | refused `host_config_a2a` before its endpoint binds | — |
| R2-10 | Accept failure | fatal accept error; a stop the root asked for | fatal ends the loop and `exited()` resolves; a requested stop does not resolve it | retryable and exhaustion errors do not end the loop |
| R7-01 | Exit rerun | the final tree | journey, five shapes, compatibility, kernel ledger, gates as in the exit table | a red in E35-owned files is fixed here, otherwise reported |
| R6-01 | Kernel-owned site | `outbound_policy.external_sites` | the gate reads each file for one of the row's codes; no marker; the kernel is untouched | missing, in-scan or code-less site is a finding |

</frozen-after-approval>

## Code Map

Re-measured at HEAD `78b0e3b0` (stories 35.1 to 35.9 committed; the working tree was clean when this plan was written). Differences from the story's `daf32b56` cites:

- `crates/maos-bin/src/tls_listener.rs` (718 lines at HEAD): 35.9's `Face { Door, A2a }`, `AudienceRegistry::claim` (calls `host_a2a::refuse_door_audience` for the door/A2A pair), `Counters`, `Handler = Arc<dyn Fn(TlsConn, &Counters)>`, `serve_door`, `EndpointConfig { bind, cert, key: KeySource, limits }`, `Permit`, `TlsConn`, `SyncDriver::{start, start_with_acceptor}`, `TlsServer { local_addr, counters, exited, shutdown }`, `ExitGuard`, `EXHAUSTION_ERRNOS`. The face API is "a handler plus `EndpointConfig` plus `Driver::start`"; 35.9 added no `TlsFace` trait, so D-35.10-02 C is an async counterpart of that shape.
- The audience-duplicate code is `host_config_a2a` (`HostConfigKind::A2a`), kept for every refusal. `AudienceRegistry` skipped any pair that was not door against A2A, so a third face could not clash; 35.10 adds `Face::Mounted(&'static str)`.
- `crates/maos-bin/Cargo.toml`: `tokio-rustls` was a dev-dependency only; `tokio` lists no `net` feature (the A2A listener's `tokio::net` use relies on feature unification through `maos-a2a-http`). This story makes `tokio-rustls` an optional dependency and adds `dep:tokio-rustls` and `tokio/net` to `online-adapters`.
- `xtask/outbound-sites.toml`: one `listener` entry for the sync driver's bind (`SyncDriver::start`); the async bind is a second entry.
- `docs/controls/failure-modes.toml`: 35.9's row `remote_operator_door` (`closed`, holds `35-9.a`) carries the sync driver's tests and the marker on `SyncDriver::start`; hole 2 `closed`. Holes 1 to 5 are `closed`, 6 and 7 `open` (owner E43).
- `xtask/src/check_failure_modes.rs` (1,062 lines at HEAD): `Control` had no external-site field; `production_sources` skips `maos-kernel-core` (`FROZEN_CRATE`).
- `crates/maos-kernel-core/src/io/mod.rs:131` holds `Err(std::io::Error::other("outbound_unbound_refused"))`.
- `verify_exercises.rs` `SPECS` is 18 and `verify_25_1.rs` `LEGS` 22 after 35.9; this story changes neither.
- `docs/adr/ADR-077-one-tls-endpoint-and-the-off-host-operator-door.md` (35.9's ADR, number read at landing) is the listener ADR D-35.10-07 amends. `docs/testing/trust-boundary-paths.txt` lists `tls_listener.rs` (35.9, D-19 A), so the change owes one other-family review.
- `crates/maos-bin/tests/residual_closure_29/verification_set_29_4.rs` parses the proof contract's standing block with a closed grammar (package, target, features, verify, eval, check); a `cargo run -p xtask` row was not an allowed shape.
- `crates/maos-journey-test/tests/claims_hold_35.rs` (35.8, extended by 35.9): the `boot` helper.
- Deferred-work entries: kernel site (story 1) and AC8 of 35.4 (live Worker start).

## Tasks & Acceptance

**Execution:**
- [x] `crates/maos-bin/src/tls_listener.rs`, `crates/maos-bin/Cargo.toml` -- `AsyncDriver`, `AsyncHandler`/`async_face`, `AsyncTlsServer`, `Face::Mounted`, shared `endpoint_tls` and `accept_failure` -- AC1-10
- [x] `crates/maos-bin/tests/tls_async_35_10.rs` -- the async driver's witnesses through a fixture face -- AC1-10
- [x] `xtask/outbound-sites.toml`, `docs/controls/failure-modes.toml` -- the async bind's `listener` entry; the async tests on `remote_operator_door`; `external_sites` on `outbound_policy` -- AC12, AC19
- [x] `xtask/src/check_failure_modes.rs` -- `external_sites` support and three fixture tests -- AC19 (D-35.10-08 A)
- [x] `RELEASE-HOLDS.md`, `docs/adr/ADR-077-*.md`, `docs/adr/index.md`, `docs/testing/proof-contract.md`, `verification_set_29_4.rs`, `_bmad-output/initiative-maos/deferred-work.md` -- the exit records -- AC19, AC20
- [x] `crates/maos-journey-test/tests/claims_hold_35.rs` -- fix the `boot` helper race the rerun found -- AC21 (D-35.10-12 A)
- [x] the epic-exit evidence table below -- AC13-18, AC21 (D-35.10-11 A)

**Acceptance Criteria:**
- AC1 to AC21 of the story hold as written, each with the test or check named in the AC map below.
- Kernel tokei delta shall be 0 (22,948); `git diff --numstat 35a799a9 -- crates/maos-kernel-core/src` shall be empty.

## Implementation Notes

### What landed

- **Async driver (D-35.10-01 A, -02 C, -03 A).** `tls_listener.rs`: `AsyncDriver::start(&EndpointConfig, AsyncHandler) -> AsyncTlsServer` (an `async fn`; it binds with `tokio::net::TcpListener::bind` and spawns the accept task on the caller's runtime), `AsyncDriver::start_with_acceptor` (the test seam, as the sync driver's), `AsyncConn` (a guard around `tokio_rustls::server::TlsStream<TcpStream>`, see Review patches), `AsyncHandler = Arc<dyn Fn(AsyncConn, Arc<Counters>) -> FaceFuture>`, `async_face(closure)`, `AsyncTlsServer { local_addr, counters, connections, exited, shutdown }`. The accept loop takes a `Permit` (the sync driver's type: one `fetch_add`) before any handshake work and drops an over-cap stream unserved, counting `over_cap`; each connection is a task in a `JoinSet` that runs `timeout(handshake_secs, accept)` and then `timeout_at(handshake completion + request_secs, handler(conn, counters))`, so the face cannot forget the deadline and a slow-drip client cannot extend it. Stop sets a flag and notifies the loop, which leaves the select and calls `connections.shutdown().await` (every connection future is dropped, closing its stream and freeing its permit); `shutdown()` returns after that. A server dropped without `shutdown()` aborts the accept task, whose `JoinSet` aborts the connections. `exited()` is the sync driver's `ExitGuard`: it fires only when the loop ends while the stop flag is unset.
- **One endpoint, not two (the story's Constraint).** Shared with the sync driver by extraction, not copy: `endpoint_tls(config)` (cert and key to the one `ServerConfig`; `SyncDriver::start` now calls it) and `accept_failure(&io::Error)` (`Retry` / `Backoff` / `Fatal`; the sync accept loop now decides through it, keeping its own log lines). `Counters`, `Permit`, `EndpointConfig`, `KeySource`, `door_server_config`, `ExitGuard` are used as they were.
- **Audience registry.** `Face::Mounted(&'static str)` for a face other than the door and A2A. Door-against-A2A still calls `host_a2a::refuse_door_audience` (its message and test unchanged); any other pair of different faces with equal audiences (trimmed, trailing `/` ignored) is refused `host_config_a2a`. The same face repeating an audience is allowed, as before. The composition root's door/A2A claims are untouched (`main.rs` is not edited by this story).
- **Cargo.** `tokio-rustls` 0.26 (ring, tls12, no default features) is an optional dependency; `online-adapters` gains `dep:tokio-rustls` and `tokio/net` (the plan's recorded choice for the `net` observation: named explicitly, not left to feature unification); the dev-dependency `tokio` gains `io-util` for the test's `tokio::io::split`. `Cargo.lock` is unchanged (`git diff Cargo.lock` empty: the package was already resolved as a `maos-bin` dev-dependency). `cargo tree -p maos-bin -e normal -i tokio-rustls`: in `--no-default-features --features network,wasm-host` it is reached only through `maos-a2a-tcp`; in `--no-default-features --features air-gap` it is absent; in the default build `maos-bin` is a direct dependent.
- **D-35.10-04 A.** The A2A listener is unchanged; ADR-077's amendment records it as the one other TLS accept loop. `git diff -- crates/maos-bin/src/a2a_listener.rs crates/maos-a2a-http` is empty.
- **D-35.10-05 A.** The row 35.9 added, `remote_operator_door`, carries five async tests (handshake stall, cap, absolute deadline, plaintext, audience); its marker `// maos-control: remote_operator_door` sits on `AsyncDriver::start`'s bind, beside the sync driver's. `xtask/outbound-sites.toml` gains one `listener` entry (`AsyncDriver::start`, `TcpListener::bind`), no other.
- **D-35.10-08 A.** `Control.external_sites` (`xtask/src/check_failure_modes.rs`): each named file must lie outside the scan (a path under `crates/*/src` or `spirits/*/src` other than `maos-kernel-core` is `external-site-scanned`: it needs a marker), be readable (`external-site-unreadable`), and hold one of the row's `codes` as a production string literal, test code excluded (`external-site-code-missing`). `outbound_policy` names `crates/maos-kernel-core/src/io/mod.rs`. Fixture tests: `a_code_site_outside_the_scan_is_accounted_by_its_row_and_needs_no_marker`, `an_external_site_that_is_gone_or_holds_no_code_of_the_row_fails`, `an_external_site_inside_the_scan_is_refused_so_the_marker_rule_stays_the_only_way_in`. The kernel is untouched. The deferred entry is closed with this evidence.
- **D-35.10-09 A.** Run on the final tree with `MAOS_T3_RUNTIME` unset: `worker_budget_subject_35_5 live` printed `SKIP: T3 live::a_budgeted_worker_starts_in_launch_order_{reviewer_then_auditor,auditor_then_reviewer}: signed test substrate not provisioned; run scripts/provision_t3_tests.py and source its t3.env` and both "passed" as skips. `podman` is installed here, but no signed T3 image or `t3.env` is provisioned (provisioning is a person's job, not done here). Recorded as `SKIP`, not a pass; `deferred-work.md` item stays open with the update line and carries to the epic retrospective. The 35.8 AC19 item (the real Worker's over-budget call) needs the same substrate and stays where 35.8 left it.
- **D-35.10-06 A.** `RELEASE-HOLDS.md`: an "Epic 35 exit (35.10)" paragraph in the section lead; no row added or changed.
- **D-35.10-07 A.** ADR-077: "Amendment — Epic 35, story 35.10 (the async driver)", plus its Consequences line and the index row.
- **D-35.10-10 A.** `docs/testing/proof-contract.md` standing set: an `# E35` block (the exit journey `claims_hold_35`, one target per closed hole's witness: `outbound_streams_35_3`, `remote_door_35_9`, `egress_budget_35_5`, `wasm_form_residuals_22_9`, `launch_parity_35_7`, plus `tls_async_35_10`, and the two `cargo run --locked --offline -p xtask -- check-*` gates) and a limits bullet. `verification_set_29_4.rs`: `Selection::Xtask`, the nine new required selections, the xtask subcommand-name resolution, and the `cargo run … -p xtask -- check-*` parse shape. `verify_25_1` and `operator_plane_24` (the leg runs) were already rows.
- **D-35.10-12 A: one red found and fixed.** The first final-tree run of `claims_hold_35` failed at its leg 2 (`assert_eq!(code, Some(78))`, line 509 at that time, a refusing boot); five reruns and two more after the fix passed. Cause **[INFERENCE]** (the panic text was not captured): the `boot` helper (35.8's file, E35-owned) returns once a launch row per member has landed and treats a Host that has not yet exited as one that stays up (`None`); a refusing boot writes its row and then exits 78, so the row can be seen first. Fix: after the rows land, wait up to 3 s for the exit before concluding the Host stays up (`wait_until` in `boot`). The helper is the only change to the journey; no leg was rewritten. The first (red) run followed a fresh `cargo build` of the binaries in the same shell command.

### AC map

| AC | Proof (`crates/maos-bin/tests/tls_async_35_10.rs` unless stated) |
|---|---|
| 1 | `a_face_outside_the_module_mounts_through_the_public_api_and_gets_the_tls_stream` (the face receives `AsyncConn`; `tls()` is the rustls stream and shows ALPN) |
| 2 | `the_async_driver_offers_tls13_and_tls12_with_alpn_http11_and_asks_for_no_client_certificate` (a recording `ResolvesClientCert`) |
| 3 | `a_plaintext_client_never_reaches_the_face_and_its_permit_is_freed` (`connections = 1`) |
| 4 | `a_stalled_handshake_is_dropped_at_handshake_secs_and_its_permit_is_freed` (silent and partial-ClientHello clients, `connections = 1`, one after the other because the cap is 1) |
| 5 | `a_connection_over_the_cap_is_closed_unserved_and_counted` (face invoked exactly twice) |
| 6 | `a_permit_is_freed_when_a_connection_drops_without_restarting_the_driver` |
| 7 | `each_connection_has_one_absolute_deadline_whatever_progress_its_client_makes` (`request_secs = 2`: both cut between 1.8 s and 4.5 s) |
| 8 | `stopping_the_driver_drops_every_open_connection_and_frees_their_permits` |
| 9 | `a_face_with_the_doors_audience_refuses_with_the_duplicate_audience_code` (equal, trailing `/`, either order, distinct accepted); "before the endpoint binds" holds by construction: the claim returns the error before a driver is constructed, and the test does not start a driver on the refused claim |
| 10 | `a_face_with_the_audience_of_an_a2a_listener_refuses_and_a_distinct_one_binds` (real `[host.a2a]` table through `HostConfig::load`) |
| 11 | `cargo check -p maos-bin --lib --bin maos` in `--no-default-features --features network,wasm-host` and `--no-default-features --features air-gap` Finished; `cargo tree` as above; `Cargo.lock` unchanged |
| 12 | `check-outbound-sites` PASSED (one added `listener` entry), `check-failure-modes` PASSED (the row names the five async tests; marker on `AsyncDriver::start`) |
| 13 | `claims_hold_35` 1 passed (see the exit table) |
| 14 | the journey's leg 5 (PASS `claim.hole<N>` legs equal the table's closed rows; `claim.hole3.metering` names `budget_refusal = refuse`); table read: holes 1 to 5 `closed`, 6 and 7 `open`, owner E43 |
| 15 | five-shape `cargo check`, below |
| 16 | `ABI_VERSION` 1, `check-host-surface` PASSED, `abi-diff` red environmentally (below), `v1_1_bundle_35_8` 2 passed |
| 17 | `check-kernel-baseline`, `kloc-check --json`, empty `git diff --numstat 35a799a9 -- crates/maos-kernel-core/src` |
| 18 | `preflight_upgrade_35_8` 11 passed (fixture Host: three findings, a clean second report, then boot agrees) and the pre-tag item 8 grep found `--upgrade` in `maos preflight --help` |
| 19 | the two deferred entries, above |
| 20 | the records, above; `check-ticket-tree` PASSED; `verification_set_29_4` 6 passed |
| 21 | the journey `boot` fix, above |

Also unchanged and green: `tls_listener_35_9` 14, `a2a_listener_23_5` 14, `host_remote_door_35_9` 10, `remote_door_35_9` 16 (the sync driver, A2A and the door after the shared-function extraction).

### Epic-exit evidence (D-35.10-11 A)

Final tree = baseline `78b0e3b0` plus this story's working-tree changes (not yet committed; the orchestrator commits). All commands `env -u CI -u GITHUB_ACTIONS`.

| Epic "Done when" line | Command | Result |
|---|---|---|
| OKR-1: holes 1 to 5 closed (Good), each with its re-derived witness | `cargo test -p maos-bin --test outbound_streams_35_3 --test remote_door_35_9 --test egress_budget_35_5 --test wasm_form_residuals_22_9 --test launch_parity_35_7` | 3, 16, 21, 8, 5 passed; table: holes 1 to 5 `closed`, 6 and 7 `open` (E43) |
| `maos verify --offline` and `RELEASE-HOLDS.md` show each closed hole; hole 3 counts closed with the refusal switched on; v1.2.0's default `warn` is a recorded boundary | `cargo test -p maos-bin --test verify_25_1` (9 passed); `cargo test -p maos-journey-test --test claims_hold_35` (leg 5: PASS hole legs equal the closed rows, `claim.hole3.metering` names `budget_refusal = refuse`) | pass; `RELEASE-HOLDS.md` "Epic 35 exit (35.10)" and row 35-4.a |
| Failure-mode table and check exist, a row and test per control this epic adds; the outbound gate fails a planted unrouted connect in CI | `check-failure-modes` PASSED; `xtask check_failure_modes` unit tests 17 passed; `check-outbound-sites` PASSED | pass; the planted-connect failure was proven by story 3's plant (its plan) and is a CI job (`discipline.yml`), not rerun here |
| Hermetic exit journey; feature shapes, air-gap included, still compile | `cargo test -p maos-journey-test --test claims_hold_35` (1 passed, 15 to 20 s, after the helper fix: 3 runs); `cargo check -p maos-bin --lib --bin maos` in `--no-default-features --features air-gap`, `--no-default-features`, `--features network`, `--no-default-features --features network,wasm-host`, default; `cargo check -p maos-cli` and `--no-default-features`; `airgap_posture_23_6` 7 passed in the default and in `--no-default-features --features network,wasm-host` | all Finished, exit 0; a first, red journey run is described under D-35.10-12 |
| `maos preflight --upgrade` ships in the release that carries the outbound and publisher-pin refusals | `cargo test -p maos-bin --test preflight_upgrade_35_8` (11 passed); `maos preflight --help \| grep -q -- --upgrade` against the debug `maos` (the tag procedure's item 8 command) | pass; tagging is the operator's |
| Kernel ledger nets to zero or below, each story's own delta too | `check-kernel-baseline`: PASSED (29349 lines, 89 files, pinned 29349); `kloc-check --json`: `passed: true`, `maos-kernel-core` 22,948, `over_budget: []`; `git diff --numstat 35a799a9 -- crates/maos-kernel-core/src` empty | E35 net delta 0. Per story, from each plan: 35.1 0, 35.2 0, 35.3 0, 35.4 0, 35.5 0, 35.6 0, 35.7 0, 35.8 0, 35.9 0, 35.10 0 |
| Compatibility (story AC16) | `ABI_VERSION = 1` (`maos-spirit-abi/src/lib.rs`); `check-host-surface` PASSED (0 added, 2 removed); `cargo test -p maos-audit --test v1_1_bundle_35_8` 2 passed; `abi-diff` | `abi-diff` exits 1 with a `cargo_public_api` backtrace: the known environmental red, not a diff, and not E35-owned; **not run to a verdict** |
| Other gates | `check-env-contract` PASS (222 names); `check-ticket-tree` PASSED; `check-breaking-md` PASS; `check-test-cost` PASS; `check-composition-root-completeness` PASS; `verification_set_29_4` 6 passed | pass |

Checks beyond the table: `tls_async_35_10` 11 passed (two earlier runs, then the table's run); `tls_listener_35_9` 14; `a2a_listener_23_5` 14; `host_remote_door_35_9` 10; the T3-gated `worker_budget_subject_35_5 live` 2 "passed" as `SKIP`.

### Unproven, open, and deviations

- **AC13, partly:** the substrate-gated Worker leg (35.8 AC19, D-35.8-14) is not in the journey; it is reported as 35.8 ruled and is not counted as a pass.
- **D-35.10-09:** the two live Worker tests did not run live (substrate not provisioned). The deferred entry stays open and carries to the retrospective.
- **AC16:** `abi-diff` did not reach a verdict (environmental). `ABI_VERSION`, `check-host-surface` and the v1.1 bundle did.
- **AC9:** the "before it binds" clause is a property of the call order, not a test that binds and fails; the composition root claims audiences before binding (35.9), and no production face mounts on the async driver.
- **Not proven by a hermetic test:** `request_secs` for a face whose response legitimately outlives it (E39's streaming replies); a deadline expiry is not counted in `Counters` (the sync driver's 408 and the driver's drop leave no counter either); the async `Backoff` branch (the sync one is covered; the async test drives EMFILE once through the shared classifier).
- **Plant record (2026-12-22; `history://Main`):** Main raised the async permit cap in `tls_listener.rs`; `a_connection_over_the_cap_is_closed_unserved_and_counted` failed (10 passed, 1 failed); backup restored (10.38 s). An initial attempt changed no plant site and all 11 tests passed. The planned handshake-timeout plant has no evidenced run.
- **Review record (2026-12-22; `agent://Pch3510Rev`):** one independent reviewer reported three findings, all patched as in the triage below. The transcript identifies the reviewer as terra; it does not establish a second independent other-family review.
- **Deviation from the plan text:** none in behaviour, except the review patch to `AsyncConn` (see Review patches). The face API is the "async counterpart of the sync shape" (D-02 C), so there is no `TlsFace` trait; the spine's contract-index name is not implemented.

### Review patches

- **1.** `AsyncConn` changed from the raw `TlsStream` to a guard (`tls()` reaches the stream; `AsyncRead`/`AsyncWrite` fail with `TimedOut` after the deadline or stop). Per connection the task owns a `Release` (frees the permit and cancels the guard's token when the task ends or is aborted at stop) and, after the handler returns, waits for the guard's drop or the deadline before ending, so a moved connection holds its permit. **Contradiction with story AC1 as written:** the face receives this guard, not the bare `TlsStream`; the story's wording ("receives the connection as `TlsStream<TcpStream>`") no longer holds literally, and `tls()` is the access to it. A moved connection that does no I/O keeps its socket until dropped.
- **2.** `shutdown()` awaits the handle by reference and clears it only after completion.
- **3.** Wording only.
- Tests added to `tls_async_35_10.rs` (now 15): the four above. Not run against the reverted code (no revert allowed); each is built to fail on it: the old raw type has no `tls()`, the permit test expects the cap to hold after the handler returned, the deadline and stop tests need the guard's I/O to fail, and the shutdown test asserts zero connections after the second call.

## Plan Change Log

## Review Triage Log

Review `quick`, one independent reviewer (terra); 3 findings, all patched.

| # | Severity | Finding | Disposition |
|---|---|---|---|
| 1 | HIGH | The async handler owned a raw stream and could move it into a spawned task; the driver then dropped the handler future and freed the permit while the connection lived on (past `request_secs`/stop, cap exceeded) | patched: `AsyncConn` is a guard whose I/O fails at the deadline or stop and whose permit is held until it drops or the deadline; tests `..._moves_into_its_own_task_{ends_at_the_deadline,keeps_its_permit_until_the_deadline,ends_at_the_stop}` |
| 2 | MED | `AsyncTlsServer::shutdown` took the accept handle before awaiting, so a cancelled shutdown detached the task and the next call returned at once | patched: handle kept until the task finished; test `a_cancelled_shutdown_leaves_the_next_one_to_wait_for_the_connections`; the sync `TlsServer::shutdown` blocks in `join` and cannot be cancelled, so it is unchanged |
| 3 | MED | `RELEASE-HOLDS.md` said no face but the door is served off-host, but the A2A listener accepts a non-loopback `[host.a2a].bind` | patched: statement limited to the shared endpoint, A2A's own bind named; same fix in ADR-077's amendment |

## Design Notes

- **Where the deadline sits.** The sync driver's deadline lives in the handler (`read_within`, `request_secs` over the head and body) because a blocking read needs a socket timeout; the async driver wraps the whole face future instead, so the bound covers reading and writing and needs nothing from the face. A face that must stream past `request_secs` needs a design of its own (E39).
- **Why the same `Permit`.** Both drivers count connections with one atomic add and release on drop. The async connection task owns the permit, so an abort at stop releases it without any driver code.
- **The stop.** `wake.notify_one()` plus a flag, not a channel: the accept loop is the only waiter, and `notify_one` stores a permit if the loop is not waiting yet, so a stop requested before the loop first awaits is not lost.

## Verification

**Commands (scoped; `env -u CI -u GITHUB_ACTIONS`):**
- `cargo test -p maos-bin --test tls_async_35_10 --test tls_listener_35_9 --test a2a_listener_23_5 --test host_remote_door_35_9 --test remote_door_35_9` -- expected: all pass (11, 14, 14, 10, 16)
- `cargo test -p xtask --bin xtask check_failure_modes` -- expected: 17 passed
- `cargo run -p xtask -- check-failure-modes`, `check-outbound-sites`, `check-ticket-tree`, `check-kernel-baseline`, `kloc-check --json` -- expected: PASSED, `maos-kernel-core` 22,948
- `cargo test -p maos-bin --test residual_closure_29 verification_set` -- expected: 6 passed
- `cargo build -p maos-bin -p maos-cli -p maos-spirit-cli`, then `cargo test -p maos-journey-test --test claims_hold_35` -- expected: 1 passed
- five-shape `cargo check -p maos-bin --lib --bin maos` -- expected: Finished each

**Manual checks:**
- `git diff --numstat 35a799a9 -- crates/maos-kernel-core/src` is empty.
- Read the table's hole rows against the offline report: closed set {1, 2, 3, 4, 5}, holes 6 and 7 `open` with owner E43.
