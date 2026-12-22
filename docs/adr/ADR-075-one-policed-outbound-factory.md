---
id: ADR-075
title: Every HTTP request the Host makes goes through one policed factory
status: Accepted
date: 2026-12-21
---

# ADR-075 — Every HTTP request the Host makes goes through one policed factory

## Decision

**Outbound HTTP is mediated or refused, by construction** (spine AD-3, epic 35 C-3 and AD-18, story 35.2, lane A1a). One function, `outbound_io::for_class(class, &declarations, resolver, flags, inner)` in `crates/maos-bin/src/outbound_io.rs`, builds every inner HTTP adapter, wraps it in `maos_domain::outbound::PolicedIo` and returns `maos_domain::outbound::PolicedPort`, whose only constructor takes a `PolicedIo`. Every HTTP consumer constructor takes `PolicedPort` and nothing else: provider (Anthropic, OpenAI, Gemini, Ollama), registry, MCP (Streamable HTTP, SSE, OAuth, the per-call Butler views), KMS, push, OTLP, A2A outbound, and OIDC discovery (the door and the A2A listener). `IoSubsystemPort` gains no required method. A compile-fail test (`crates/maos-notify-push/tests/policed_port_compile_fail_35_2.rs`, expensive, trybuild) shows an `IoSubsystemAdapter`, a `TimedHttp` and an `Arc<dyn IoSubsystemPort>` do not compile where a `PolicedPort` is required, with a positive control.

- **Declarations.** The Host key `outbound_private` (`MAOS_OUTBOUND_PRIVATE`, absent class `closed`, [ADR-071](ADR-071-host-configuration-file.md)) holds `<class>=<scheme>://<host>:<port>` elements, resolved once per boot before any store (`serve`: `host_config_setting`, exit 78; `maos run`: a typed refusal naming the variable). The eleven classes are `provider`, `registry`, `mcp`, `kms`, `push`, `otlp`, `a2a`, `oidc`, `siem`, `cohort`, `worker_egress`; the three stream classes parse now and take effect when story 3 lands. A declaration admits private and loopback answers, and plain `http` to its loopback literal, for exactly that scheme, host and port in that class. Mixed answers are refused unless declared; link-local and reserved answers are never admitted. Plain `http` is allowed only to a literal loopback address (`localhost` is a name). An undeclared endpoint gets the strict policy: public https only.
- **Existing flags are equivalent declarations.** `MAOS_MCP_<S>_ALLOW_PRIVATE`, `MAOS_MCP_<S>_OAUTH_ALLOW_PRIVATE`, `MAOS_OTLP_ALLOW_PRIVATE`, `MAOS_KMS_ALLOW_PRIVATE`, `[host.a2a] outbound_allow_private` and the registry's `development_http` keep admitting exactly what they admitted; with a declaration the allowance is the union (`Allowance { base, declared }`). What changed (D-35.2-07 A): plain `http` to a literal loopback address, admitted by code without any flag for KMS, OTLP, A2A and OAuth-MCP, now needs the flag or a declaration.
- **The gate.** `cargo xtask check-outbound-sites` parses `crates/*/src` and `spirits/*/src` and fails any connect, listen, DNS or adapter-construction site, and any dependency on a network client crate, that is not in `xtask/outbound-sites.toml` (schema `maos.outbound-sites.v1`, kinds `adapter`, `adapter_factory`, `vetted_connector`, `listener`, `operator_tool`, `pending_connector`, `fixture`, `resolver`). It fails a `pending_connector` entry once hole 1 is `closed`, an adapter construction outside `outbound_io.rs`, and any production use of the `#[doc(hidden)] maos_domain::outbound::fixture` helper (never listable). It runs in the `xtask-gates` job and `prepush`.
- **Configured endpoints.** `outbound_io::configured_endpoints(&EffectiveSettings, Option<&HostConfig>, registry_uri)` returns one `(class, endpoint)` per configured endpoint; story 8's `maos preflight --upgrade` reads it and reports each undeclared private endpoint with its fix.

## Amendments to the epic contract (operator rulings D-35.2-01, -02, -04, -08)

`contract.yaml` stays as written; this record is the amendment.

- **D-35.2-01 A.** An MCP server's OAuth issuer, metadata and token endpoints are class `mcp`, not `oidc` and not a new class. `inner_adapters`: `mcp` uses the kernel adapter for the static resource view and `TimedHttp` for the OAuth and Butler per-call views.
- **D-35.2-02 A.** The registry's inner adapter is a third adapter, `RegistryHttp` (operator CA, 64 MiB bodies, nonce-signed envelope), built only in `outbound_io::registry_port`; it gained `bind` and `never_follows_redirects`. The registry operator verbs (`maosctl spirit install`, `maos-spirit-cli` publish and yank) cannot reach `maos-bin`, so `McpSpiritRegistryClient::http` stays their constructor and is listed `operator_tool`; the Host uses `McpSpiritRegistryClient::over_port`.
- **D-35.2-04 A.** A connect in a sandboxed test-fixture binary or a test-harness crate's `src` is kind `fixture`, named by file and function, never in the Host process.
- **D-35.2-08 A.** OIDC keeps each caller's adapter: the door uses the kernel adapter, the A2A listener `TimedHttp`.
- **D-35.2-03 A.** The collective Postgres pool (`MAOS_LOOM_POSTGRES`, `deadpool_postgres`) is a Host connection outside the HTTP classes; it is `pending_connector` and story 3 owns it. `deadpool-postgres` and `tokio-postgres` are on the gate's network-crate list.
- **D-35.2-06 A.** An undeclared Ollama default is not registered; one `provider.ollama:provider_endpoint_undeclared` row is written to the Transparency Log and boot continues.

## Boundaries

Hole 1 stays `open`. Worker egress's upstream connect and its literal-loopback rule, the SIEM TLS sink and cohort A2A TCP are raw streams and stay `pending_connector`; story 3 (lane A1b) replaces them through `VettedAddrs`, removes every `pending_connector` entry, adds `claim.hole1.outbound` to `verify_exercises::SPECS`, flips the hole, and amends this ADR. Listeners and operator tools are only listed. Claim boundaries of the gate: a site is keyed by file, function and API with a `count` (default 1), so a second connect in a listed function is a finding; build scripts (`build.rs`, or the `[package] build` path) are scanned like sources, and an `include!` of `OUT_DIR` output is itself a listed site (kind `build_generated`) because generated code is outside the scanner's reach; a dependency inherited with `workspace = true` is resolved through `[workspace.dependencies]` (a `package =` rename included) before the network-crate check. Paths resolve per file; a rename that crosses files is caught only where a `pub use` re-exports a watched name. A `Default::default()` is recognised as an adapter construction where the type is visible in the same file (a typed `let`, `static` or `const`, a function's return type, an in-file struct's field or `..Default::default()` rest, the `<T as Default>::default` form, and `Default::default` as a value in those positions); the scan is conservative there (any adapter name inside the declared type counts), but an adapter produced by inference across files, through a generic, or behind a trait object is the listed site that built it and is not seen. [RELEASE-HOLDS](../../RELEASE-HOLDS.md) row 35-2.a states what the release does not claim.

## Amendment — story 35.3 (lane A1b, hole 1 closes)

Amended 2026-12-21 by `pch/35.3`, in the same change as the code it governs. It supersedes the sentences above that
say hole 1 stays `open`, that the stream classes only parse, that a raw-stream site is `pending_connector`, that the
Postgres pool is story 3's, and that `configured_endpoints` takes three arguments; `contract.yaml` stays as written and
this record is its amendment.

- **`VettedAddrs`.** `maos_domain::outbound::VettedAddrs` is the one value a raw stream connects through. It comes only from
  vetting a destination under a class's `Allowance` (`Allowance::vet_host_port(scheme, host, port, &resolver)`, or
  `StreamPolicy::vet`, an `Allowance` plus the resolver a consumer holds); it exposes no address (its `Debug` prints a
  count); and it connects only through `connect_std(deadline)` and, behind the optional `tokio` feature of `maos-domain`,
  `connect_tokio(deadline)`, where `deadline` is an `Instant` shared by every attempt: a deadline that passes before or
  during an attempt ends in `TimedOut`, any other failure in the last attempt's error. Every answer must pass, a mixed
  public and private answer is refused unless the endpoint is declared, and a link-local or reserved answer is refused
  whatever is declared. `maos-domain` gains `tokio` only behind that feature and no Postgres crate.
- **Stream users.** Worker egress upstream (`worker_egress`, `connect_std`), the SIEM TLS sink (`siem`, `connect_std`), the
  cohort dial (`cohort`, `connect_tokio`) and the collective Postgres pool (`postgres`, `connect_tokio` through
  deadpool's `Manager::from_connect`). The contract's `streams.users` named three; story 2 handed over the Worker DNS
  lookup and the pool.
- **D-35.3-01 A.** A twelfth class `postgres`. Every pool connection to a TCP host is `VettedAddrs::connect_tokio` and the
  protocol runs over that stream with `tokio_postgres` `connect_raw` (plaintext, v1.5 NoTls-only); an undeclared private or
  loopback endpoint refuses the boot at schema init with the `outbound_*` code in the message and no connection at the
  fixture. A Unix-socket host keeps deadpool's own connector. `StoreConfig::outbound` is `None` by default and then refuses
  every TCP host.
- **D-35.3-02 B.** A stream class declares in its own scheme: `siem` and `cohort` take `tls`, `postgres` takes `tcp`,
  `worker_egress` keeps `http` and `https` (its upstream is HTTP), and the HTTP classes are unchanged. A declaration admits
  exactly its host and port in its class; `declaration.form` is `<class>=<scheme>://<host>:<port>` with the scheme the
  class's. `http` stays loopback-literal only.
- **D-35.3-03 A.** The Worker proxy's scheme is today's rule: a literal loopback destination is plain `http`, every other
  destination `https`; a declaration matches only the scheme the proxy will use. The code exemption for a literal loopback
  destination is gone: it is `worker_egress=http://127.0.0.1:<port>`.
- **D-35.3-04 C.** Worker egress resolves names through the Host's `BoundedResolver`, built in `maos-bin` with the egress's
  10 s deadline and injected through `ProxyConfig::outbound`; `resolve_bounded` and its allow-list entry are deleted.
- **D-35.3-05 B.** The SIEM sink's connector seam is deleted; the existing post-connect `CloseStage::BeforeHandshake` hook
  (it receives the stream `VettedAddrs` opened) replaces it in tests.
- **D-35.3-06 A.** A new allow-list kind `vetted_client` for a client session or pool built over a vetted stream (rustls
  `ClientConnection::new`, the deadpool constructors); the gate accepts it only in a file that calls `.connect_std(` or
  `.connect_tokio(` on a receiver that is knowably a `VettedAddrs` (it names the type or a `vet*` call, or is a name bound in the same function from a parameter typed `VettedAddrs` or a `let` typed or built from one); a call on a field, on a value of unknown type or inside a macro body does not count. `vetted_connector` is exactly `VettedAddrs::connect_std` and `connect_tokio` in `outbound.rs`.
- **D-35.3-07 C, D-35.3-08 A.** The leg `claim.hole1.outbound` refuses an undeclared private answer for each HTTP class
  (through `outbound_io::for_class` and `registry_port`) and each stream class, and checks the same answer is admitted when
  declared; it reports the number of this Host's declarations per class, never their values and never judged. Without
  `network` it runs the domain rule only and says which HTTP consumers the build lacks.
- **D-35.3-09 B.** `outbound_io::configured_endpoints(settings, host, registry_uri, worker_grants)` also lists the SIEM
  collector, the TCP collective store, every cohort peer of `MAOS_COHORT_DAEMON_CONFIG` and each literal loopback or private
  Worker egress grant, as the `<scheme>://host:port` a `worker_egress` declaration takes (`http` for a loopback literal,
  `https` otherwise).
- **D-35.3-11 B.** The kind `pending_connector`, its rule and its test are removed; the strict schema refuses the word.
- **Hole 1 is `closed`** with `claim.hole1.outbound`; rows 23-0.b and 23-0b.a are rewritten, 35-2.a is lifted and 35-3.a
  keeps what stays (`RELEASE-HOLDS.md`). The collective store's and Worker egress's former raw connects were the last
  `pending_connector` entries. A new stream refusal has no warning release (E35-Q1): see `BREAKING.md` 2026-12-21.


## Amendment — story 35.8 (the upgrade report reads the factory's rules)

Amended 2026-12-21 by `pch/35.8`, in the same change as the code it governs. It corrects the signature of
`configured_endpoints` and the two rules that decided what it lists; `contract.yaml` stays as written and this record is its
amendment.

- **Signature (D-35.8-18 A).** `outbound_io::configured_endpoints(settings, host, registry_uri, worker_grants)` takes four
  parameters; the three-parameter form above predates story 35.3.
- **The Ollama default (D-35.8-01 B).** `configured_endpoints` lists the Ollama endpoint only when it is registered
  (`MAOS_OLLAMA_URL`, or the default once `provider=http://127.0.0.1:11434` is declared), as story 35.2 built it. The
  upgrade report adds the undeclared default itself, by boot's own rule (`ollama_default_declared`), as
  `provider_endpoint_undeclared` whose fix is that declaration. Its severity follows boot, which only logs the row
  (operator ruling R9, 2026-12-22): a `warning` unless something on this Host uses Ollama (a cast member naming the
  `ollama` provider, `MAOS_DEFAULT_PROVIDER=ollama`, or live inference mode with no other provider), then a `failure`.
- **Worker grants (D-35.8-05 A, -06 A).** `worker_grants` is every grant of the Host (the built-in grants and every
  `[[grant]]` of `MAOS_HOST_GRANTS`), and every granted destination is listed, a name or a public address included, as
  `http://host:port` for a literal loopback address and `https://host:port` otherwise. The report resolves a granted name with
  the Worker's resolver (10 s) and classifies the answer; a private or loopback answer needs a `worker_egress` declaration.
- **The judge (D-35.8-03 A, -04 A).** `outbound_io::Judge::vet(class, endpoint)` returns the refusal an endpoint would meet:
  the class's flags (`flag_policy` for KMS, OTLP, A2A and a static MCP server, `registry_flags`, the SIEM flag) plus its
  declarations, and the class's own resolver (`bounded_resolver::system`, `RegistryResolver`, literal-only for `cohort`,
  the Worker egress's 10 s resolver). The boot builders call the same flag functions.
- **An unreadable cohort config.** `cohort_peer_endpoints` still returns nothing for a file it cannot read; the report reads
  it through `cohort_config` and lists the file as a failure naming `MAOS_COHORT_DAEMON_CONFIG`.
