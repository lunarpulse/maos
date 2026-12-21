---
id: 3
type: story
title: "Raw-stream connections are vetted, and the outbound hole closes"
parent: epic-35-claims-that-hold
covers: [R1, R7]
after: [2]
refined: false
hitl: false
risk: medium
---

# Raw-stream connections are vetted, and the outbound hole closes

## Description

Worker egress upstream, the SIEM sink and cohort TCP connect only through vetted addresses, the Worker literal-loopback exemption becomes a declaration, and the outbound hole closes with its offline-verify leg. It replaces the raw-stream sites story 2 left on the gate's allow-list, and story 5 builds its proxy metering on this connect path.

This is lane A1b of area A1 (operator 2026-12-18: two outbound lanes, hole 1 closes with the raw-stream lane). It moves OKR-1 hole 1 (outbound) to closed with its re-derived leg `claim.hole1.outbound` (C-8, built here), and moves epic R1 and R7 under INV-2 (mediated or refused), INV-5 (fail closed) and INV-6 (no gaps). Story 2 left eight `pending_connector` entries in `xtask/outbound-sites.toml`: the three stream connectors the design names, the Worker egress DNS lookup, and the collective Postgres pool that ruling D-35.2-03 A handed to this story. Every one is replaced or ruled on here; the gate refuses any `pending_connector` once hole 1 is `closed`. No new Host key: stream-class declarations go through story 2's `outbound_private` (`MAOS_OUTBOUND_PRIVATE`, absent class `closed`), which already parses `siem`, `cohort` and `worker_egress` but applies them nowhere.

## Requirements

Cites are measured at HEAD `5d73ac40` (stories 1, 2, 4 and 6 landed). Atomic criteria, numbered 1 to 15. D-rows are in Notes; a criterion that names one follows the operator's ruling.

1. **One raw connector, built only by vetting** (R1; AD-18)
   **Given** `maos_domain::outbound::VettedAddrs`
   **When** any crate obtains one
   **Then** it comes only from a vetting function that takes a class's `Allowance` (base policy plus that class's declarations), a host, a port and a `ResolveHost`; it exposes no address; it connects only through `connect_std(deadline)` and, behind a new optional `tokio` feature of `maos-domain`, `connect_tokio(deadline)`
   **And** every answer must pass, a mixed public and private answer is refused unless the endpoint is declared, a link-local or reserved answer is refused whatever is declared, and all attempts share one deadline that ends in `TimedOut`
   Cites: `crates/maos-domain/src/outbound.rs:274-286` (`vet_host_port`, class-wide only), `:297-346` (`Allowance`, URL vetting only), `:113` (marker); `crates/maos-domain/Cargo.toml` (no `tokio`); `contract.yaml:118-121` (`outbound.streams`).

2. **A stream endpoint is declared in its own class** (R1; D-35.3-02)
   **Given** an `outbound_private` element for a stream class
   **When** the Host file or `MAOS_OUTBOUND_PRIVATE` is loaded
   **Then** it is accepted or refused under the scheme rule D-35.3-02 settles, it admits private and loopback answers for exactly that host and port in that class, and a declaration in another class admits nothing
   **And** HTTP-class declarations parse and match exactly as story 2 landed them
   Cites: `crates/maos-domain/src/outbound_declaration.rs:150-199` (`Endpoint::parse`, http or https only), `:21-50` (eleven classes), `:337-376` (`Declarations`).

3. **A Worker's loopback upstream needs a declaration** (R1; C-3 Worker egress)
   **Given** a CLI Worker granted a literal loopback destination `127.0.0.1:<port>`
   **When** it sends a request through its egress proxy
   **Then** without `worker_egress=http://127.0.0.1:<port>` the proxy refuses it with reason `unsafe-upstream-resolution` and a loopback fixture records no connection
   **And** with that declaration the request reaches the fixture over plain http (scheme rule for a declared destination: D-35.3-03)
   Cites: `crates/maos-egress/src/proxy.rs:1179-1205` (`vetted_addresses`, the code exemption at `:1183-1188`), `:884-898` (refusal), `:921-927` (connect).

4. **A Worker grant authorizes; only a declaration admits a private answer** (R1)
   **Given** a Worker granted a host name whose answer is private
   **When** it sends a request through its egress proxy
   **Then** without a `worker_egress` declaration for that host and port the request is refused with no upstream connection, and with one it reaches the fixture
   **And** a declared destination the Worker is not granted is still refused, and a mixed answer for an undeclared name is still refused
   Cites: `crates/maos-egress/src/proxy.rs:1208-1217` (`vet_resolved`, public only today); `crates/maos-bin/src/egress.rs:168` (`Allowlist::intersect` of requested and granted); `crates/maos-domain/src/host_grant.rs:23-26` (`EgressDestination` carries host and port only).

5. **The Worker upstream connects only through `VettedAddrs`** (R1; story 5's seam)
   **Given** the proxy's upstream connection
   **When** it is opened
   **Then** the socket comes from `VettedAddrs::connect_std` under the proxy's `io_timeout`, the per-request upstream registration still runs before the first byte, and no other DNS lookup runs in `maos-egress` (where the resolver lives: D-35.3-04)
   Cites: `crates/maos-egress/src/upstream.rs:76-123` (`Connection::connect`, raw connect `:90`, TLS `:108`); `crates/maos-egress/src/proxy.rs:186` (`register_upstream`), `:1219-1235` (`resolve_bounded`, 10 s); `crates/maos-bin/src/supervision.rs:3118` (`EgressHandle::start`), `crates/maos-bin/src/egress.rs:170-191` (`ProxyConfig`).

6. **The SIEM sink refuses an undeclared private collector** (R1)
   **Given** `MAOS_SIEM_ENDPOINT` naming a collector whose answer is private or loopback
   **When** the sink delivers a batch
   **Then** without `MAOS_SIEM_ALLOW_PRIVATE` or a `siem` declaration the delivery fails with the `outbound_*` code and the collector records no connection
   **And** a declaration alone reaches the collector, the flag alone keeps its meaning, and the boot vet uses the same allowance as each send
   Cites: `crates/maos-bin/src/enterprise_identity.rs:1346-1351` (flag), `:1391-1398` (boot vet), `:1546-1555` (sink per tick); `crates/maos-siem/src/tls_sink.rs:327-342` (vet per send, TLS), `:276-294` (raw connect `:285`).

7. **The SIEM sink keeps its failure codes** (R1; INV-5)
   **Given** a sink whose connect budget is zero, or whose collector does not answer within it
   **When** it delivers through `VettedAddrs::connect_std`
   **Then** it fails `siem_sink_timeout`, and a refused connection fails `siem_sink_connect_failed`, as today
   **And** the test seam that hands addresses to a connector follows D-35.3-05
   Cites: `crates/maos-siem/src/tls_sink.rs:176-179` (`Connector`), `:237-243` (`with_connector`), `:276-294`; tests `crates/maos-siem/tests/tls_sink_23_4.rs:1850,1912`.

8. **A cohort peer at a private or loopback address needs a declaration** (R1; E35-Q1)
   **Given** a cohort peer whose `tls://` endpoint is a private or loopback address
   **When** the transport routes a frame to it
   **Then** without a `cohort` declaration for that address and port the route is refused before any socket is created, with a typed transport refusal carrying the `outbound_*` code, and a loopback fixture records no connection
   **And** with the declaration the dial proceeds through `VettedAddrs::connect_tokio`, still polled under the send ticket and bounded by the partition window
   Cites: `crates/maos-a2a-tcp/src/transport.rs:1013-1019` (`dial_addr`, literal `SocketAddr` only), `:1320` (call), `:1056-1110` (`dial_once`, raw connect `:1078`); bind sites `crates/maos-bin/src/main.rs:3254,14189,15537,15957,19756`.

9. **The collective Postgres pool is vetted, or its boundary is recorded** (R1; D-35.3-01)
   **Given** `MAOS_LOOM_POSTGRES` naming a TCP host whose address is private or loopback
   **When** `maos serve` opens the collective store
   **Then** under D-35.3-01 A the pool's connections come from `VettedAddrs::connect_tokio` in its class, an undeclared endpoint refuses the boot at schema init with the `outbound_*` code in the message and no connection at the fixture, a declared one reaches it, and a Unix-socket host is unchanged
   **And** under any other ruling the pool is named in criterion 13's boundary row, and no `pending_connector` entry remains for it
   Cites: `crates/maos-loom-lite/src/store.rs:314-386` (`LoomLiteStore::new`, `Config::new` `:334`, `create_pool` `:375-377`); `crates/maos-bin/src/main.rs:2882-2912` (store, schema init refuses boot); deadpool-postgres 0.14.1 `Manager::from_connect` and `Connect` (`Cargo.lock:1160-1161`).

10. **The gate lists vetted connectors and no pending ones** (R1; C1)
    **Given** `xtask/outbound-sites.toml` at the end of this story
    **When** `cargo xtask check-outbound-sites` runs
    **Then** it passes with no `pending_connector` entry, with `vetted_connector` entries exactly for `VettedAddrs::connect_std` and `connect_tokio` in `crates/maos-domain/src/outbound.rs`, and with the TLS sessions over vetted streams listed under the kind D-35.3-06 settles
    **And** xtask fixture tests fail each of: a raw `TcpStream::connect` added beside a `VettedAddrs` use in a connector crate, a `tokio::net::TcpStream` connect through an alias, and a `vetted_connector` entry outside `outbound.rs` (the kind's future: D-35.3-11)
    Cites: `xtask/outbound-sites.toml` (eight `pending_connector` entries: `transport.rs` `TcpA2ATransport::dial_once`; `proxy.rs` `resolve_bounded`; `upstream.rs` `Connection::connect` ×2; `store.rs` `LoomLiteStore::new` ×2; `tls_sink.rs` `TlsSink::connect`, `TlsSink::send`), `[[dependent]] maos-loom-lite deadpool-postgres` reason; `xtask/src/check_outbound_sites.rs:89-99` (kinds), `:979-993` (kind placement), `:1114-1125` (`pending-connector-hole-closed`).

11. **Offline verify re-derives hole 1** (R7; C-8)
    **Given** `maos verify --offline` on any Host
    **When** the leg `claim.hole1.outbound` runs
    **Then** for each HTTP class through `outbound_io::for_class` (and `registry_port`) and for each stream class through `VettedAddrs` vetting, with a fixture resolver defined in the leg, an undeclared private answer is refused with an `outbound_*` code, and the leg reports `PASS` only when every class refuses (what else it judges and reports: D-35.3-07; builds without `network`: D-35.3-08)
    **And** the leg is an `id` in `verify_exercises::SPECS`, `maos verify --list` lists it, and the leg-id list pinned by `verify_25_1.rs`, the leg table in `verify.rs` and the leg sentence of `docs/compliance/control-map.md` name it
    Cites: `crates/maos-bin/src/verify_exercises.rs:38-47` (`Spec`), `:50` (`SPECS: [Spec; 14]`), `:155-164` (claim-leg convention, hole 4); `crates/maos-bin/src/outbound_io.rs:150-205` (`for_class`, `network` only), `:221-245` (`registry_port`); `crates/maos-bin/src/verify.rs:18,166-179`; `crates/maos-bin/tests/verify_25_1.rs:25-44`; `docs/compliance/control-map.md:34-35`.

12. **The failure-mode table says hole 1 is closed** (R7; epic C2)
    **Given** `docs/controls/failure-modes.toml` at the end of this story
    **When** `cargo xtask check-failure-modes` runs
    **Then** it passes with hole 1 `closed`, a `witness` `path::fn` naming this story's stream witness, and `verify_leg = "claim.hole1.outbound"`
    **And** the `outbound_policy` row's `guards` says raw streams connect only through `VettedAddrs`, its `tests` add one witness per stream class, its switch ruling names the stream classes, and every new production file holding an `outbound_*` literal carries `// maos-control: outbound_policy`
    Cites: `docs/controls/failure-modes.toml:15-47` (row), `:135-141` (hole 1), `:197-200` (family); `xtask/src/check_failure_modes.rs:551-640` (closed-hole rules).

13. **The hold ledger records the closing and what stays** (R7; epic C3)
    **Given** `RELEASE-HOLDS.md` at the end of this story
    **When** an operator reads rows 23-0.b, 23-0b.a and 35-2.a
    **Then** they say every Host connection is vetted and bound, OKR-1 hole 1 is closed with `claim.hole1.outbound`, and a boundary row keeps what stays: the classifier's second-octet documentation disagreement, no positive trusted-issuer round trip through the bound path, `maosctl` and `maos migrate` as operator tools outside the Host claim, and the scanner's stated limits (placement: D-35.3-10)
    Cites: `RELEASE-HOLDS.md:218` (23-0.b), `:220` (23-0b.a), `:487-497` (Epic 35 section, 35.6 lift note), `:502` (35-2.a).

14. **The upgrade report sees the stream endpoints** (R8 input; D-35.3-09)
    **Given** a Host with stream endpoints configured
    **When** `outbound_io::configured_endpoints` runs
    **Then** it lists one `(class, endpoint)` pair for each stream endpoint the ruling on D-35.3-09 includes, and still none for an unconfigured class
    Cites: `crates/maos-bin/src/outbound_io.rs:245-330`; `crates/maos-bin/src/env_contract.rs:670` (`MAOS_LOOM_POSTGRES`), `:745` (`MAOS_SIEM_ENDPOINT`), `:870` (`MAOS_COHORT_DAEMON_CONFIG`).

15. **Records say what changed, and nothing else moves** (R1; C6)
    **Given** the landed change
    **When** an operator reads the records and the existing suites run
    **Then** ADR-075 carries an amendment for `VettedAddrs`, the stream classes and any contract amendment a D-row ruling makes; ADR-071's `outbound_private` amendment and the run guide state the stream-class lines to add; `BREAKING.md` has a dated entry with a `**Migration:**` line for each new upgrade refusal; `cargo xtask check-breaking-md` passes
    **And** a public stream endpoint behaves as before, and existing stream tests keep their assertions (changed inputs only: a loopback fixture now declares itself or passes a permissive base)
    Cites: `docs/adr/ADR-075-one-policed-outbound-factory.md:27,32`; `docs/adr/ADR-071-host-configuration-file.md:226-`; `docs/maos.dev/run-maos.md:434`; `BREAKING.md:19` (story 2's entry).

## Constraints

- One policy point (C1, AD-18): raw connects happen only in `VettedAddrs::connect_std` and `connect_tokio`; a private or loopback stream endpoint is reachable only through an `outbound_private` declaration or an existing equivalent flag (`MAOS_SIEM_ALLOW_PRIVATE`); nothing is exempted in code, the Worker literal-loopback admission included.
- No new required `IoSubsystemPort` method, and `VettedUrl` keeps its API: the kernel adapter imports it (`crates/maos-kernel-core/src/io/mod.rs:44`).
- `maos-domain`'s closure gains no Postgres crate (`xtask/src/check_dependency_closure.rs:42-67`); `tokio` arrives only behind the optional feature. A `Cargo.lock` change is a trust-boundary path (`docs/testing/trust-boundary-paths.txt`), so the PR owes one other-family review.
- No warning release for the new stream refusals (E35-Q1, 2026-12-18); story 8's report lists them.
- Shared files (`main.rs`, ADR-071, ADR-075, `verify_exercises.rs`, `failure-modes.toml`, `RELEASE-HOLDS.md`, `outbound-sites.toml`) take additions in this story's own functions, rows and entries; lanes integrate one at a time (epic Notes, RSK-5). Story 5 waits on this story because both change the egress proxy's connection handler.
- Kernel forecast: 0 tokei (epic C5). Method: read the touched files. None is under `crates/maos-kernel-core`; the only kernel file naming the outbound module imports `VettedUrl` (`io/mod.rs:44`), which this story does not change. Measured at HEAD `5d73ac40` with the prebuilt xtask: `kloc-check --json` kernel 22,948 tokei (alarm 23,000, envelope 24,000, `over_budget` empty); `check-kernel-baseline --json` passed, 29,349 physical lines, 89 files, set hash `aad75377…`. Landing task: measure with `check-kernel-baseline --json` and `kloc-check --json`; if either moves, re-pin with `scripts/repin.py` and write the HISTORY row in the same commit.
- Proof (`docs/testing/proof-contract.md`): at most one real-tree plant per criterion; one at close: add `std::net::TcpStream::connect("127.0.0.1:9")` beside the `VettedAddrs` use in `crates/maos-siem/src/tls_sink.rs`, observe `check-outbound-sites` fail, restore with `git checkout --`, record the per-plant wall-clock. The other gate cases are xtask fixture tests.

## Boundaries

- Must not change: the HTTP factory, `PolicedPort`, the HTTP classes' admission, or the scanner's existing rules except the kinds a D-row ruling touches.
- Must not change: Worker egress's bearer checks, grant intersection, request limits, refusal journaling, and its usage hook order (connect, then `UsageSink::begin`, then the first byte); story 5 changes that handler next.
- Must not change: the SIEM sink's handshake, write and close-notify phases and its codes; cohort pinning, the per-dial scoped `ClientConfig` (never cached), courier fencing and partition bounds.
- Must not change: listeners, `maosctl`'s door client, `maos migrate` and the registry operator verbs (`operator_tool` entries stay).
- Must not change: `RELEASE-HOLDS.md` rows other than 23-0.b, 23-0b.a, 35-2.a and the new boundary row.
- Out: `maos preflight --upgrade` (story 8 reads `configured_endpoints`); Worker metering (story 5); E44 writing declarations at setup.
- Touch point: story 5 builds the Worker meter on criterion 5's connect path; story 8's journey asserts the report's closed holes equal the table's; story 10 reruns it.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/epic-35-claims-that-hold.md, sections Requirements (R1, R7, R8), Constraints (C1, C2, C3, C5, C6, C7, C8), Notes (two outbound lanes, E35-Q1, story plan)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-3--outbound-on-every-path-area-a1-hole-1 (AD-18; lane A1b), sections Codebase grounding (Outbound), Code contention and lanes, Kernel forecast
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-8--claim-legs-in-maos-verify---offline-each-holes-area (`claim.hole1.outbound`)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml (outbound.streams, outbound.lanes, outbound.allow_list, verify_offline_legs)
- architecture — docs/adr/ADR-075-one-policed-outbound-factory.md, Amendments; Boundaries
- architecture — docs/adr/ADR-071-host-configuration-file.md, Amendment — Epic 35, story 35.2 (`outbound_private`)
- architecture — docs/controls/failure-modes.toml (row `outbound_policy`, hole 1, family `outbound_`)
- architecture — docs/testing/proof-contract.md, The rule; Plants
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-every-http-request-the-host-makes-goes-through-one-policed-factory-plan.md, Implementation Notes (slice 4b inventory, slice 5 allow-list, review patches) and Design Notes (D-35.2-03 A)

## Notes

- Risk medium: the change is narrow per connector, but every private or loopback cohort peer, Worker loopback upstream and (under D-35.3-01 A) collective store is refused from this release on until declared, so a wrong rule cuts a cohort or a Worker off at upgrade.
- Reading (not open): C-8, `contract.yaml:300` and the entry's verify line have this story build `claim.hole1.outbound`, and C-1 lets hole 1 close only with that leg in `SPECS`; the leg and the flip land together here.
- Reading (not open): the leg cannot use `maos_domain::outbound::fixture` (the gate fails any production use, `xtask/outbound-sites.toml` header); it defines its own fixture resolver in `verify_exercises.rs`.
- Assumption: existing stream tests that dial loopback fixtures (55 files name `tls://127.0.0.1`, 22 of them in `crates/maos-a2a-tcp/tests` and 15 in `crates/maos-bin/tests`; 49 `127.0.0.1` uses in `crates/maos-egress/tests`) pass an `Allowance` whose base admits private answers, as the SIEM tests already pass `OutboundPolicy::strict().allow_private()` (`crates/maos-siem/tests/tls_sink_23_4.rs:1844`); no assertion changes.
- Assumption: declarations reach the proxy through `EgressHandle::start` (`supervision.rs:3118`), the SIEM sink through `configure_siem_from_env` (`main.rs:2649`), the cohort transport through its bind options (five bind sites, criterion 8), and the store through `StoreConfig` (`main.rs:2882`), all from the `outbound_declarations` resolved once before any store (`main.rs:2269-2279`).
- kloc forecast (method: read the touched files; production code, ungated, printed by `kloc-check`; HEAD sizes in brackets): `maos-domain` +120 to +200 [15,026] (`VettedAddrs`, stream vetting on `Allowance`, two connect methods, scheme or class additions per D-35.3-01/02); `maos-egress` −20 to +20 [1,877] (`resolve_bounded` and the address loop go, the allowance and resolver come in); `maos-siem` −15 to +10 [2,171]; `maos-a2a-tcp` +20 to +50 [3,860]; `maos-loom-lite` +40 to +80 [5,293] under D-35.3-01 A (a `deadpool_postgres::Connect` over `connect_tokio`); `maos-bin` +150 to +260 [75,653] (hole-1 leg 100 to 170, wiring 30 to 50, `configured_endpoints` 20 to 60); `xtask` +40 to +120 [55,727] (kind and pairing rule, fixture tests); `maos-kernel-core` 0 [22,948].

### Open choices (D-rows; the operator rules, none is decided here)

| D-row | Question | Options | Recommendation | Evidence |
|---|---|---|---|---|
| D-35.3-01 | How is the collective Postgres pool (`MAOS_LOOM_POSTGRES`), handed to this story by D-35.2-03 A, policed? | **A** a twelfth class (`postgres`), pool connections through `VettedAddrs::connect_tokio` via deadpool's `Manager::from_connect` and `tokio_postgres` `connect_raw`; a Unix-socket host unchanged; contract `classes` and `streams.users` amended in ADR-075. **B** a kind `backend` (operator-named backend) with the pool named outside the Host claim in the boundary row. **C** split the pool into its own later story; hole 1 closes only then and this story's verify line changes. | A | R1 says every outbound connection; `store.rs:314-386` connects through `deadpool_postgres` with `NoTls` (`:375-377`); deadpool-postgres 0.14.1 has `Manager::from_connect` and a `Connect` trait; the domain closure must stay Postgres-free (`check_dependency_closure.rs:42-67`), which A keeps (the `Connect` impl lives in `maos-loom-lite`); the contract has eleven classes (`contract.yaml:104`); E35-Q1's upgrade list does not name the pool. |
| D-35.3-02 | What scheme does a stream-class declaration carry? | **A** reuse `http`/`https`: a TLS stream is `https`, a plaintext one `http`, so a plaintext stream is declarable only on a literal loopback address. **B** add `tls` and `tcp` schemes accepted only in stream classes (`siem`, `cohort`: `tls`; the Postgres class: `tcp`); `worker_egress` keeps `http`/`https` because its upstream is HTTP; contract `declaration.form` amended in ADR-075. **C** stream classes match host and port only and ignore the scheme. | B | The parser accepts only http and https (`outbound_declaration.rs:156-199`); cohort endpoints are written `tls://` (`transport.rs:1013-1019`); the SIEM sink names itself `tls://host:port` (`tls_sink.rs:298-304`); the store is plaintext only (`store.rs:306-330`), so A refuses a declared private database; C makes a declaration's scheme meaningless in four classes. |
| D-35.3-03 | Which scheme does the Worker proxy use for a declared destination? | **A** today's rule: a literal loopback destination is `http`, every other destination `https`; a declaration matches only when it names that scheme. **B** the matching declaration's scheme decides; an undeclared destination is `https`. | A | `vetted_addresses` picks the scheme from the host form (`proxy.rs:1179-1205`); a grant carries host and port only (`host_grant.rs:23-26`); C-3's example is `worker_egress=http://127.0.0.1:<port>`. B lets a declaration downgrade nothing (http is loopback-only) but adds a second scheme source. |
| D-35.3-04 | Where does Worker egress resolve names once its upstream goes through `VettedAddrs`? | **A** the Host's `bounded_resolver` (2 s deadline) injected through `ProxyConfig`; `resolve_bounded` and its allow-list entry are deleted. **B** keep `resolve_bounded` (10 s) as a `ResolveHost` in `maos-egress`, listed kind `resolver` (a second operating-system DNS site). **C** A's single resolver, built in `maos-bin` with the egress's 10 s deadline. | C | `proxy.rs:1219-1235` (`RESOLVE_TIMEOUT` 10 s, helper thread); `crates/maos-bin/src/bounded_resolver.rs:46` (2 s), `:196`; the allow-list's `resolver` kind is "the one operating-system DNS lookup behind the policy" (`outbound-sites.toml`); A shortens a Worker's resolve deadline fivefold. |
| D-35.3-05 | What happens to the SIEM sink's connector test seam, which receives a `SocketAddr` and so contradicts "exposes no addresses"? | **A** delete `with_connector`; the two tests observe through the fake collector and the close hook. **B** replace it with a `#[doc(hidden)]` post-connect hook that receives the stream `VettedAddrs` opened (send-buffer tuning still possible; the zero-budget case asserts the code and zero accepts). **C** a `#[doc(hidden)]` connector override on `VettedAddrs` in `outbound::fixture`. | B | `tls_sink.rs:176-179`, `:237-243`, `:276-294`; uses `tls_sink_23_4.rs:1850` (observes the bound), `:1912` (sets `SO_SNDBUF`); C puts a raw connect path into the type whose purpose is to have none. |
| D-35.3-06 | Which allow-list kind fits a client session built over a vetted stream (rustls `ClientConnection::new` in `upstream.rs` and `tls_sink.rs`; the deadpool calls under D-35.3-01 A)? | **A** a new kind `vetted_client`, accepted only in a file that also calls `VettedAddrs::connect_*`. **B** list them `adapter`. **C** drop `ClientConnection::new` and the deadpool constructors from the gate's API list, since they open nothing (narrows `contract.yaml` `gate.apis`). | A | Kinds `check_outbound_sites.rs:89-99`, placement rules `:979-993`; `vetted_connector` is reserved to `outbound.rs`; `adapter` means an inner HTTP adapter (`outbound-sites.toml` header); the registry's own TLS session is `adapter` because it is one. |
| D-35.3-07 | What does `claim.hole1.outbound` judge and report besides the refusal? | **A** refusal only, as C-8 writes it. **B** also that the same answer is admitted when declared (vetting admits; for HTTP the error is not `outbound_*`), so a rule that refuses everything fails the leg. **C** B, plus evidence text with the number of this Host's declarations per class, never their values and never judged. | C | C-8 table (`arch-epic…md:343-349`); the hole-4 leg judges both refused and kept (`verify_exercises.rs` `hole4_judge`) and reports the Host's pins file without judging it (D-35.6-05 C); producers receive the effective settings read-only (`verify_exercises.rs:44-46`). |
| D-35.3-08 | What does the leg do in builds without `network` (air-gap, no defaults), where `for_class` and `registry_port` do not exist? | **A** run the domain rule (`Allowance` URL vetting and `VettedAddrs` vetting) for every class and name in the evidence the HTTP consumers this build lacks. **B** `SKIPPED` in those builds. **C** `FAIL` in those builds. | A | `outbound_io.rs:150,221` (`#[cfg(feature = "network")]`); hole 4 runs the pure rule without `network` (`verify_exercises.rs` second `hole4`); `SKIPPED` is never a pass (`control-map.md:36`); C-9 keeps the air-gap shape. |
| D-35.3-09 | Which stream endpoints does `configured_endpoints` (story 8's report input) gain? | **A** the environment-configured ones: SIEM (`MAOS_SIEM_ENDPOINT`) and, under D-35.3-01 A, the store (`MAOS_LOOM_POSTGRES` host and port). **B** A plus cohort peers from `MAOS_COHORT_DAEMON_CONFIG` and Worker egress grants of loopback or private destinations (the function gains those inputs). **C** none; story 8 reads every stream source itself. | B | `outbound_io.rs:245-330` (HTTP classes only today); `env_contract.rs:670,745,870`; R8 lists every endpoint the release refuses; E35-Q1 names cohort endpoints; D-35.2-05 A precedent (the function reads more than settings). |
| D-35.3-10 | Where does the ledger record the closing and what stays? | **A** rewrite 23-0.b and 23-0b.a in place (C-3), add a "Lifted by 35.3" note for 35-2.a to the Epic 35 section, and add row 35-3.a for what stays. **B** rewrite 35-2.a in place as the remaining boundary. **C** rewrite 23-0.b and 23-0b.a only; 35-2.a's successor column points at them. | A | C-3 "Hold rows" says 23-0.b and 23-0b.a are rewritten; the 35.6 precedent lifted a row with a note and added its own (`RELEASE-HOLDS.md:494-497,503`); 35-2.a's title says hole 1 stays open (`:502`), which becomes false. |
| D-35.3-11 | What happens to the `pending_connector` kind once no entry uses it? | **A** keep the kind and its rule (an entry fails while hole 1 is closed). **B** remove the kind, its rule and its test; the strict schema then refuses the word; contract `allow_list.site.kind` amended in ADR-075. | B | `check_outbound_sites.rs:1114-1125` and test `a_pending_connector_needs_hole_one_open`; `contract.yaml:128-129`; reopening hole 1 would need a new ruling anyway; dead kinds invite a second lane. |

No kernel D-row: the forecast is 0 and HEAD sits at 22,948 tokei, below the 23,000 alarm.

### Cites that drifted (design read at `35a799a9`; re-measured at HEAD `5d73ac40`; the arch doc is not edited by this story)

| Cite in the design | Now |
|---|---|
| `crates/maos-egress/src/upstream.rs:80-95` (story 2 had `:76-97`) | `Connection::connect` `:76-123`; raw connect `:90`; TLS session `:108` |
| `crates/maos-egress/src/proxy.rs:1182-1217`; literal loopback `:1182-1200`; public-only `:1202-1217` (story 2 had `:1179-1216`) | `vetted_addresses` `:1179-1205` (exemption `:1183-1188`); `vet_resolved` `:1208-1217`; `resolve_bounded` `:1219-1235`; call `:884`; connect `:921-927` |
| `crates/maos-siem/src/tls_sink.rs:329-342` (story 2 had `:276-296,334-342`) | `connect` `:276-294` (raw connect `:285`); vet per send `:334-337`; TLS `:342`; seam `:176-179,237-243` |
| `crates/maos-a2a-tcp/src/transport.rs:1078` | unchanged; `dial_once` `:1056`; `dial_addr` `:1013-1019`, called `:1320` |
| `outbound.rs` `vet_host_port` `:263-275` | `:274-286`; `Allowance` (new, story 2) `:297-346` |
| `verify_exercises.rs:35-44`, producer `fn(&Path)` | `Spec` `:38-47`, `fn(&Path, &EffectiveSettings)`; `SPECS: [Spec; 14]` `:50`; claim-leg convention `:155-164` |
| `RELEASE-HOLDS.md:218,220` | unchanged; story 2 added 35-2.a at `:502` |
| C-3 `streams.users`: three connectors | eight `pending_connector` entries in `xtask/outbound-sites.toml`: the three, plus `proxy.rs` `resolve_bounded` (DNS) and `store.rs` `LoomLiteStore::new` ×2 (D-35.2-03 A) |

### Source observations

- Source conflict (story 2's landing against the design): C-3 and `contract.yaml` `outbound.streams.users` name three raw-stream users; story 2's allow-list hands this story five sites more, the Worker DNS lookup and the Postgres pool (D-35.3-01, D-35.3-04).
- Source conflict (design against code): C-3 says `VettedAddrs` comes from `vet_host_port` "for a class and its declarations"; the declaration grammar admits only `http` and `https`, while cohort and SIEM endpoints are `tls://` and the store is plaintext (D-35.3-02).
- Source conflict (design gap): C-3 reserves `vetted_connector` to the two connect methods but the TLS sessions built over those streams stay sites the gate watches, with no kind that fits them (D-35.3-06).
- Source conflict (wording): epic R1 says this "closes" rows 23-0.b and 23-0b.a; C-3 says they are rewritten and keep carried boundaries (criterion 13).
- Source conflict (design against code): C-8 has the leg use "a fixture resolver"; story 2's gate fails any production use of `maos_domain::outbound::fixture`, so the leg defines its own.
- Observation: E35-Q1's upgrade list names provider, registry, MCP and cohort; this story also refuses an undeclared Worker loopback upstream and, under D-35.3-01 A, an undeclared private store. The ruling's "no second warning exception" covers them; epic C8's "no manual setup step" is met only once E44 writes declarations (AD-18 binds E44).
