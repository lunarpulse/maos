---
title: 'pch/35.3 Raw-stream connections are vetted, and the outbound hole closes'
type: feature
ticket: 3
created: '2026-12-21'
status: built
baseline_revision: '1224f9aec0ab7b6c44cb92b054b4ce8720811c6d'
route: full
route_source: auto
risk: medium
review: quick # medium risk; the Cargo.lock change is a trust-boundary path, so the PR owes one other-family review
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 1
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-raw-stream-connections-are-vetted-and-the-outbound-hole-closes.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml
  - docs/adr/ADR-075-one-policed-outbound-factory.md
  - docs/adr/ADR-071-host-configuration-file.md
  - docs/controls/failure-modes.toml
  - docs/testing/proof-contract.md
  - docs/testing/trust-boundary-paths.txt
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** R1 and R7 (epic); INV-2 (mediated or refused), INV-5 (fail closed), INV-6 (no gaps); OKR-1 hole 1 (outbound) moves to `closed` with its leg `claim.hole1.outbound`; AD-18; C-1, C-3, C-5, C-6, C-8; operator rulings E35-Q1 and D-35.3-01 to -11 (recommended option for all 11: A, B, A, C, B, A, C, A, B, A, B).

**Problem:** Worker egress's upstream, the SIEM TLS sink, the cohort dial and the collective Postgres pool open raw sockets with their own address checks (or none): a cohort peer at any address is dialed, a literal loopback Worker upstream is admitted by code, and the store connects to whatever its connection string names. Eight `pending_connector` entries in `xtask/outbound-sites.toml` say so, and hole 1 cannot close.

**Approach:** `VettedAddrs` (`maos-domain`) is built only by vetting a destination under a class's `Allowance` and exposes no address; `connect_std` and `connect_tokio` are the Host's only raw stream connects. The four consumers connect only through it, a stream endpoint that answers private or loopback needs an `outbound_private` declaration in its own class (a twelfth class `postgres`, stream schemes `tls` and `tcp`), the gate loses `pending_connector` and gains `vetted_client`, and the leg `claim.hole1.outbound` re-derives the refusal offline so hole 1 flips to `closed`.

## Boundaries & Constraints

**Always:** INV-2, INV-5. One policy point (C1, AD-18): raw connects happen only in `VettedAddrs::connect_std` and `connect_tokio`; nothing is exempted in code, the Worker literal-loopback admission included. A public stream endpoint behaves as before. `maos-domain` gains `tokio` only behind an optional feature and no Postgres crate. No new required `IoSubsystemPort` method; `VettedUrl` keeps its API. Shared files take additions only. Kernel forecast 0.

**Never:** Change the HTTP factory, `PolicedPort` or the HTTP classes' admission; Worker egress's bearer checks, grant intersection, request limits, refusal journaling and usage hook order (connect, then `UsageSink::begin`, then the first byte); the SIEM sink's handshake, write and close-notify phases and its codes; cohort pinning, the per-dial scoped `ClientConfig`, courier fencing and partition bounds; listeners, `maosctl`'s door client, `maos migrate` and the registry operator verbs. Edit `RELEASE-HOLDS.md` rows other than 23-0.b, 23-0b.a, 35-2.a and the new 35-3.a (and the two sentences in 23-6.b and the air-gap runbook row that named story 3). Ship a warning release (E35-Q1). Write Worker metering (story 5) or `maos preflight --upgrade` (story 8).

## I/O & Edge-Case Matrix

| ID | Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----|----------|--------------|---------------------------|----------------|
| AC1 | Vetting | class allowance, host, port, resolver | `VettedAddrs`; every answer passes; mixed refused unless declared; link-local/reserved refused declared or not; one deadline, `TimedOut` | `outbound_*` code |
| AC2 | Stream declaration | `siem=tls://..`, `cohort=tls://..`, `postgres=tcp://..`, `worker_egress=http(s)://..` | parses; admits exactly host and port in its class; other class admits nothing | wrong scheme for the class refused at boot, no echo |
| AC3-5 | Worker upstream | grant `127.0.0.1:<p>`; granted name answering private | undeclared: 403 `unsafe-upstream-resolution`, fixture 0 connections; declared reaches it; ungranted-but-declared refused | resolver is the injected one; no OS DNS in `maos-egress` |
| AC6-7 | SIEM sink | `MAOS_SIEM_ENDPOINT` private/loopback | undeclared: `outbound_*`, 0 connections; declaration alone or flag alone admits; zero budget `siem_sink_timeout`, refused `siem_sink_connect_failed` | codes unchanged |
| AC8 | Cohort peer | `tls://127.0.0.1:<p>` | undeclared: typed refusal before any socket; declared: dial through `connect_tokio` under the send ticket and the partition window | `TcpTransportError::OutboundRefused` |
| AC9 | Postgres pool | `MAOS_LOOM_POSTGRES` TCP host private/loopback | undeclared: boot refused at schema init with the code, 0 connections; declared reaches; Unix socket unchanged | `StoreConfig::outbound = None` refuses every TCP host |
| AC10 | Gate | real tree; fixture trees | passes with no `pending_connector`; fails raw connect beside a vetted use, aliased tokio connect, `vetted_connector` outside `outbound.rs`, `vetted_client` without a vetted connect | findings name the cause |
| AC11 | Leg | `maos verify --offline` | `claim.hole1.outbound` PASS only when every class refuses and admits when declared | build without `network` runs the domain rule |
| AC12-15 | Records | `check-failure-modes`, `check-breaking-md`, docs | hole 1 `closed` with witness and leg; holds rows; ADRs; `BREAKING.md` entry with `**Migration:**` | — |

</frozen-after-approval>

## Code Map

- `crates/maos-domain/src/outbound.rs` -- `VettedAddrs`, `StreamPolicy`, `Allowance::vet_host_port`, `fixture::{LoopbackResolver, private_stream_policy}`
- `crates/maos-domain/src/outbound_declaration.rs` -- twelfth class, `Scheme::{Tls, Tcp}`, `OutboundClass::schemes`, `Endpoint::{parse_for, of_host_port}`
- `crates/maos-egress/src/{proxy,upstream}.rs` -- `ProxyConfig::outbound`, `vetted_addresses`, `Connection::connect(&VettedAddrs)`; `resolve_bounded` gone
- `crates/maos-bin/src/{egress,supervision}.rs` -- `worker_outbound[_over]`, `EgressHandle::start(.., StreamPolicy)`, `RootSupervision::arm_declared`
- `crates/maos-siem/src/tls_sink.rs`, `crates/maos-bin/src/enterprise_identity.rs` -- `Allowance` instead of `OutboundPolicy`, `SiemEnv::declared`, seam removed
- `crates/maos-a2a-tcp/src/{transport,error}.rs` -- `with_outbound`, `cohort_outbound`, `dial_target`, `OutboundRefused`
- `crates/maos-loom-lite/src/store.rs` -- `StoreConfig::outbound`, `VettedConnect` (deadpool `Connect`), `error_chain`
- `crates/maos-bin/src/{outbound_io,verify_exercises,verify,main}.rs` -- policies, `configured_endpoints`, the leg, wiring
- `xtask/src/check_outbound_sites.rs`, `xtask/outbound-sites.toml` -- `vetted_client`, `.connect_*` detection, `pending_connector` removed
- `docs/controls/failure-modes.toml`, `RELEASE-HOLDS.md`, `BREAKING.md`, ADR-071, ADR-075, run guide, control map

## Tasks & Acceptance

**Execution:**

- [x] Domain: `VettedAddrs`, `StreamPolicy`, stream declarations (AC1, AC2)
- [x] Consumers: Worker egress, SIEM sink, cohort transport, Postgres pool (AC3-AC9)
- [x] Gate and allow-list (AC10); verify leg and `configured_endpoints` (AC11, AC14)
- [x] Records and tests (AC12, AC13, AC15); existing tests' inputs updated (declarations or a permissive base), assertions kept

**Acceptance Criteria:**

- AC1: `vetted_addrs_35_3::an_undeclared_private_or_loopback_stream_destination_is_refused_and_a_declared_one_is_admitted`, `a_mixed_answer_is_refused_unless_declared_and_link_local_or_reserved_never_passes`, `a_connect_goes_only_to_a_vetted_address_and_a_passed_deadline_is_a_timeout_before_any_attempt`, `the_tokio_connect_has_the_same_rules`
- AC2: `vetted_addrs_35_3::a_stream_class_declares_in_its_own_scheme_and_http_classes_are_unchanged`, `a_stream_declaration_admits_exactly_its_class_and_endpoint`; `outbound_declaration_35_2` unchanged but for the class list input
- AC3-AC5: `upstream_vetting_35_3` (3 tests) in `maos-egress`
- AC6, AC7: `tls_sink_23_4::a_siem_declaration_alone_admits_exactly_its_collector`, `a_refused_connection_keeps_its_code_through_the_vetted_connect`, `the_connect_phase_has_its_own_bound`; `siem_network_23_4::online::a_siem_declaration_admits_exactly_its_collector_at_boot`
- AC8: `outbound_cohort_35_3` (2 tests) in `maos-a2a-tcp`
- AC9: `store_outbound_35_3` (2 tests) in `maos-loom-lite`
- AC10: xtask `check_outbound_sites` fixture tests and the real-tree run
- AC11: `claim_hole1_outbound_35_3` (2 tests), `verify_25_1` leg list
- AC12: `check-failure-modes` with the witness `outbound_streams_35_3::every_stream_class_refuses_an_undeclared_loopback_destination_before_any_byte`
- AC13, AC15: records (read); `check-breaking-md`
- AC14: `outbound_streams_35_3::configured_endpoints_lists_the_stream_endpoints_and_none_for_an_unconfigured_class`

## Implementation Notes

Built at `1224f9ae`. Rulings: the recommended option of every D-row (A, B, A, C, B, A, C, A, B, A, B).

**Landed.**
- `maos-domain`: `VettedAddrs` (private `Vec<SocketAddr>`, `Debug` prints a count, `connect_std(Instant)` and, behind the new optional `tokio` feature, `connect_tokio(Instant)`: one deadline for every attempt, `TimedOut` when it passes), `StreamPolicy` (an `Allowance` plus the resolver a consumer holds), `Allowance::vet_host_port(scheme, host, port, &resolver)`; `outbound_declaration`: twelfth class `postgres`, `Scheme::{Tls, Tcp}`, `OutboundClass::schemes`, `Endpoint::{parse_for, of_host_port}`; a declaration matches scheme, normalised host and port. `fixture::{LoopbackResolver, private_stream_policy}` for tests. `OutboundPolicy::vet_host_port` (addresses only) stays because `outbound_policy_23_0` pins it; no consumer calls it any more. `Cargo.lock`: one line (`tokio` under `maos-domain`), a trust-boundary path.
- Worker egress: `ProxyConfig::outbound: StreamPolicy`; `vetted_addresses` picks `http` for a literal loopback IPv4 and `https` otherwise (D-35.3-03 A) and vets through the policy; `Connection::connect` takes `&VettedAddrs`; `resolve_bounded`, `vet_resolved` and the code exemption are gone. `maos-bin`: `egress::worker_outbound[_over]` (strict plus `worker_egress` declarations, `BoundedResolver::os(10 s)`), `EgressHandle::start(.., StreamPolicy)`, `RootSupervision::arm_declared` (`arm` keeps its signature, no declarations), `SupervisorSeams::egress_outbound`.
- SIEM: `TlsSink::new(.., impl Into<Allowance>, ..)`, `with_connector` and `Connector` deleted (D-35.3-05 B: the existing `CloseStage::BeforeHandshake` hook receives the stream); `SiemEnv::declared`, `configure_siem_from_env(&Declarations)`; the boot vet and every send use one `Allowance`.
- Cohort: `TcpA2ATransport::with_outbound`, `cohort_outbound(base, declared)` (literal-only resolver), `dial_addr` returns the address and its `VettedAddrs` before any socket, `TcpTransportError::OutboundRefused(code)`, the dial polls `connect_tokio(now + partition)` under the send ticket; a `TimedOut` connect is still `PartitionTimeout`. `maos-bin` wires five bind sites (`cohort_policy`).
- Postgres: `StoreConfig::outbound: Option<StreamPolicy>` (`None` refuses every TCP host); a TCP host builds the pool with `Manager::from_connect(VettedConnect)`: vet, `connect_tokio`, then `connect_raw(stream, NoTls)`; a refusal or failed connect is a `Failed` stream whose first write errors, so the pool's error carries the `outbound_*` code (`error_chain` joins the causes into `StoreError::Pool`); a Unix-socket host keeps `create_pool`.
- Gate: `vetted_client` added (needs a `.connect_std(`/`.connect_tokio(` call in the file), `pending_connector`, its rule and test removed (D-35.3-11 B); allow-list has 2 `vetted_connector` and 6 `vetted_client` entries and no pending ones.
- Leg `claim.hole1.outbound` (`SPECS: [Spec; 15]`), hole 1 `closed` with witness and leg, `outbound_policy` row, `configured_endpoints(.., worker_grants)` (SIEM, TCP store, cohort peers from the daemon config, literal loopback or private Worker grants), `outbound_io::{cohort_policy, postgres_policy, declaration_env}`.
- Records: ADR-075 amendment, ADR-071 amendment, ADR index row, run-guide key row and example, `BREAKING.md` 2026-12-21 entry, `RELEASE-HOLDS.md` (23-0.b, 23-0b.a rewritten; 35-2.a removed with a "Lifted by 35.3" note; 35-3.a added), `env_contract` text, control map leg list, `verify.rs` leg table.

**Deviations / decisions.**
- `connect_*` take an `Instant` deadline, not a duration: Worker egress shares one deadline with its TLS handshake.
- The SIEM seam needed no new hook: the close hook already runs after connect, so `with_connector` was deleted and two tests moved to it. `the_connect_phase_has_its_own_bound` now asserts the zero-budget code and zero sockets; the nonzero-budget bound is the existing black-hole test.
- `RELEASE-HOLDS.md` 23-6.b and the air-gap runbook row each named "until story 3"; both sentences were corrected beyond the four named rows.
- Existing tests' inputs: `with_outbound(fixture::private_stream_policy())` after every in-process `TcpA2ATransport::bind*`, `support::outbound()` in the egress proxy tests, `worker_outbound_over(.. allow_loopback_http())` in the egress daemon tests, `outbound: Some(fixture::private_stream_policy())` in every `StoreConfig` literal, declarations (`declaration_env`) in the child environments of the processes that dial loopback cohort peers or a loopback store, and the `outbound_declaration_35_2` class list. `t_2c_fault_windows` dialed TEST-NET-1 (`192.0.2.1`), a reserved class that is refused whatever is declared; its peer is now `10.255.255.1` (assertions unchanged).
- Worker name lookups share one `BoundedResolver` worker thread (queue depth 4) where each request had its own thread; the 10 s deadline is kept (D-35.3-04 C).

**Measured.** `git diff --stat -- crates/maos-kernel-core` empty; `check-kernel-baseline` PASSED (29349 lines, 89 files, pinned 29349); `kloc-check --json` kernel 22,948, `over_budget` empty.

**Not run / not proven.** The real-tree plant (the orchestrator runs it); live-Postgres tests (`MAOS_TEST_POSTGRES*`), `#[ignore]` suites (cohort mesh, churn), `operator_plane_24`, journey tests, T3 and cgroup tests; the ordinary-process cohort tests that spawn `maos` were given declarations by input, not each re-run (`two_host_delegation_2b`, `f4_pairing`, `cross_team_*`, `epic_args_19_1`, `root_shutdown_unload_16_3`, `operator_oneshot_24_1` were). Pre-existing red: E0382 in `erasure_live_20_11.rs`; `cohort_daemon_smoke_13_5c::composition_root_does_not_seed_manifest_scopes` lists 5 `maos-bin/src` files (35.1 to 35.6 additions) its source scan does not name.

### Review patches

Independent review (terra): five findings, all patched; each fix has a test written to fail without it, except where stated.
1. **HIGH, vetting on the async workers.** `VettedConnect` ran `policy.vet` (a resolver that blocks up to its deadline) inside the async connector. It now runs in `tokio::task::spawn_blocking`; a failed join is a refusal. Test `a_slow_resolver_does_not_stall_other_tasks_on_the_runtime` (current-thread runtime, a 500 ms resolver, a ticker task whose worst gap must stay under 300 ms).
2. **MED, keepalive options.** `apply_socket_options` applies what `tokio_postgres` applied to its own socket: no-delay, `keepalives` (idle, interval, retries) and the Linux `tcp_user_timeout`, through `socket2::SockRef` (`maos-loom-lite` gains `socket2`, listed as a `dependent` and its `TcpKeepalive::new` as a `vetted_client` site). Unit test `the_configured_keepalive_reaches_the_vetted_socket` (idle, interval, and `keepalives=0`).
3. **MED, what counts as a vetted connect.** The gate records `.connect_std`/`.connect_tokio` only on a receiver that names `VettedAddrs` or a `vet*` call, or a name bound in the same function from a parameter typed `VettedAddrs` or a `let` typed or built from one; fields, unknown types and macro bodies do not count. Test `only_a_receiver_knowably_vetted_counts_as_a_vetted_connect`. ADR-075 and row 35-3.a state the boundary.
4. **MED, factory admission.** The hole-1 leg now also drives each HTTP class's production port (`for_class`, `registry_port`) with the witness endpoint declared (the name answers loopback and reaches only a scratch listener of the leg, which hangs up) and fails when that request is refused by the policy. `hole1_http` takes the factory as a parameter; test `the_hole_1_leg_fails_a_factory_that_ignores_declarations_or_admits_everything`. The scratch listener is a listed `listener` site.
5. **MED, Worker endpoints.** `configured_endpoints` lists a Worker grant as `<scheme>://host:port` with the proxy's scheme (`http` loopback literal, `https` private); the test parses each as a `worker_egress` declaration.

**Checks.** `cargo test -p maos-loom-lite` (all suites, `store_outbound_35_3` 3 tests); `cargo test -p xtask --bin xtask check_outbound_sites` 23 passed; `check-outbound-sites`, `check-failure-modes`, `check-ticket-tree`, `check-kernel-baseline` pass; `claim_hole1_outbound_35_3` 2, `verify_25_1` 9, `outbound_streams_35_3` 3 passed; `maos-bin --lib verify_exercises` 8 passed; `cargo check -p maos-bin --tests --keep-going` has only the known E0382. Reverts were not run.

## Plan Change Log

- **Evidence amendment (2026-12-22):** `history://Main` records an unlisted `TcpStream::connect` in `effective_settings.rs`: `check-outbound-sites` failed `unlisted-site`, backup restored, then PASSED (54.57 s including fmt check). `Pch353Rev` reported five findings, recorded as patched in the triage below; this output does not establish a separate other-family review.

## Review Triage Log

Independent review (terra), one pass: 5 findings (1 high, 4 medium), **5 patched, 0 rejected**. See `### Review patches` under Implementation Notes.

| # | Verdict | Route | Evidence |
|---|---|---|---|
| 1 | high | patch | vet moved to `spawn_blocking`; `a_slow_resolver_does_not_stall_other_tasks_on_the_runtime` |
| 2 | medium | patch | `apply_socket_options`; `the_configured_keepalive_reaches_the_vetted_socket` |
| 3 | medium | patch | receiver check in the gate; `only_a_receiver_knowably_vetted_counts_as_a_vetted_connect` |
| 4 | medium | patch | `hole1_http` over each factory path; `the_hole_1_leg_fails_a_factory_that_ignores_declarations_or_admits_everything` |
| 5 | medium | patch | `<scheme>://host:port` Worker endpoints; `configured_endpoints_lists_the_stream_endpoints_and_none_for_an_unconfigured_class` |

## Design Notes

The eleven rulings are the recommended option of each D-row (operator, all approved). Where the story file and the refiner's summary differed, the story file won.

## Verification

**Commands:**

- `cargo xtask check-outbound-sites`, `check-failure-modes`, `check-env-contract`, `check-ticket-tree`, `check-kernel-baseline`, `check-composition-root-completeness`, `check-breaking-md` -- expected: pass
- `cargo test -p xtask --bin xtask check_outbound_sites` -- expected: pass
- scoped crate tests of every crate touched
