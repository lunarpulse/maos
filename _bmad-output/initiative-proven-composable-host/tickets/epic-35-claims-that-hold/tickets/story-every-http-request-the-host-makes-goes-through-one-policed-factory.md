---
id: 2
type: story
title: "Every HTTP request the Host makes goes through one policed factory"
parent: epic-35-claims-that-hold
covers: [R1]
after: [1]
refined: true
hitl: false
risk: high
---

# Every HTTP request the Host makes goes through one policed factory

## Description

Provider, registry, MCP, KMS, push, OTel, A2A, OAuth and OIDC clients are built only from one factory that applies the policy point, a private or loopback endpoint needs an `outbound_private` declaration or an existing equivalent per-endpoint flag, and a CI gate fails any unlisted connect site. It lists the raw-stream sites that story 3 replaces and publishes the configured-endpoint list that story 8's upgrade report reads.

This is lane A1a of the epic design (C-3, AD-18). It moves epic R1 and invariant INV-2 (mediated or refused) for every HTTP path, and leaves OKR-1 hole 1 `open`: the hole closes with story 3 (lane A1b, raw streams), which removes every `pending_connector` entry this story lists. Code cites below were re-measured at HEAD `97de5f06` (story 35.1 landed); the design's cites were read at `35a799a9` (corrections in Notes).

## Requirements

1. **An endpoint declaration is parsed and scoped** (R1; C1, C7)
   **Given** a Host file with `outbound_private = ["provider=http://127.0.0.1:11434", "mcp=https://mcp.corp.example:8443"]`, or the same elements joined by `,` in `MAOS_OUTBOUND_PRIVATE`
   **When** `maos serve` (file) or `maos run` (environment only) starts
   **Then** each element joins the declaration set of its class with exactly its scheme, host and port
   **And** `HOST_SETTINGS` holds `outbound_private` as a list key with environment name `MAOS_OUTBOUND_PRIVATE` and absent class `closed`, and a set `MAOS_OUTBOUND_PRIVATE` wins over the key
   **And** an element is refused before any store opens, exit 78 (`host_config_setting` from the Host file; a typed refusal naming `MAOS_OUTBOUND_PRIVATE` from the environment), when its class is not one of the eleven contract classes, it has no explicit port, it carries a path, query, userinfo or fragment, its scheme is not `http` or `https`, or it is `http` to anything but a literal loopback address (`localhost` included)
   Grounding: `crates/maos-bin/src/host_config.rs:76-129` (`HOST_SETTINGS`), `:543-560` (list joining), `:656-698` (`validate_setting`); `crates/maos-bin/src/effective_settings.rs:13-60`.

2. **The policy admits only what is declared** (R1; INV-2)
   **Given** a fixture resolver that answers a public-looking name with a private, a loopback, a link-local or a mixed public-and-private answer
   **When** a request goes through a policed port of class X
   **Then** an undeclared private answer is refused `outbound_private_refused` and an undeclared loopback answer `outbound_loopback_refused`
   **And** a declared endpoint (exact scheme, host and port in class X) is admitted with its private or loopback answer
   **And** a declaration differing in scheme, host or port, or declared in another class, admits nothing for X
   **And** a mixed answer is refused unless the endpoint is declared; link-local and reserved answers are refused even when declared
   **And** plain `http` to an undeclared endpoint is refused `outbound_http_refused`, literal loopback included
   Grounding: `crates/maos-domain/src/outbound.rs:153-198` (`OutboundPolicy`, class-wide `allow_private`, `allow_loopback_http`, `admit`), `:201-223` (every answer must pass), `:229-262` (`vet_url`), `:98-128` (codes).

3. **Inner adapters are built in one file** (R1; AD-18)
   **Given** the production tree at story close
   **When** the inner adapters are searched for
   **Then** every construction of `IoSubsystemAdapter`, `TimedHttp` (`new`, `default`, `for_oauth`, `scoped`) and the registry adapter (D-35.2-02) is in `crates/maos-bin/src/outbound_io.rs`
   **And** `outbound_io::for_class(class, &declarations, resolver)` returns `maos_domain::outbound::PolicedPort`, whose only constructor wraps a `PolicedIo`
   **And** `IoSubsystemPort` gains no required method
   Grounding (sites that move): `crates/maos-bin/src/main.rs:2534-2535` (raw kernel adapter shared as `io_arc`); `enterprise_identity.rs:1889` (KMS), `:2110-2114` (door OIDC); `a2a_outbound.rs:288-299`; `a2a_listener.rs:96-102` (A2A listener OIDC); `otel_wiring.rs:480-485`; `mcp_oauth.rs:351-356`; `butler_lanes.rs:693-711`; `spirit_eval/collect/drivers.rs:38-41,99-103`. Trait: `crates/maos-domain/src/ports/io_subsystem.rs:15-110`.

4. **Every HTTP consumer constructor takes the policed port** (R1; AD-18)
   **Given** the consumer constructors below
   **When** the workspace compiles
   **Then** each takes `PolicedPort` where it took `Arc<dyn IoSubsystemPort>` (or a generic port):
   - provider: `AnthropicProvider::new`, `new_with_default` (`crates/maos-providers/src/anthropic.rs:32,43`); `OpenAiProvider::new`, `compatible`, `compatible_with_default` (`openai.rs:39,56,76`); `GeminiProvider::new` (`gemini.rs:32`); `OllamaProvider::new`, `new_with_default` (`ollama.rs:30,40`)
   - mcp: `StreamableHttpTransport::new`, `with_oauth` (`crates/maos-mcp/src/transport/streamable_http.rs:145,184`); `SseTransport::new` (`sse.rs:18`); `ScopedIo` fields (`transport/mod.rs:30-31`); `OAuthClient::new` (`crates/maos-mcp/src/oauth/mod.rs:383`)
   - registry: `McpSpiritRegistryClient::http` (`crates/maos-registry/src/client.rs:54`)
   - kms: `HttpKms::new`, `pending_bearer` (`crates/maos-secrets/src/http_kms.rs:226,246`)
   - push: `MobilePushHttp::new` (`crates/maos-notify-push/src/lib.rs:67`)
   - otlp: `OtlpHttpSpanExporter::new` (`crates/maos-telemetry/src/otlp_http.rs:365`)
   - a2a: `A2aOutbound::new` (`crates/maos-bin/src/a2a_outbound.rs:305`)
   - oidc: `maos_sso::discovery::IoFetcher::new` (`crates/maos-sso/src/discovery.rs:145-151`)
   **And** a compile-fail test shows that passing an `IoSubsystemAdapter`, a `TimedHttp` or an `Arc<dyn IoSubsystemPort>` where `PolicedPort` is required does not compile
   **And** `maos-notify-push` builds no HTTP agent of its own and no longer depends on `ureq` (today `lib.rs:95-99`, `Cargo.toml:17`)

5. **Each HTTP class's real consumer refuses an undeclared private answer and admits a declared one** (R1; hole 1 witness, HTTP half)
   **Given** a fixture resolver answering a public name with a private address and a loopback fixture server behind it
   **When** each consumer below sends one request, first undeclared, then with its endpoint declared in its class
   **Then** the undeclared request is refused with an `outbound_*` code and no byte reaches the fixture
   **And** the declared request reaches the fixture

   | Class | Consumer exercised (production builder) |
   |---|---|
   | provider | Anthropic driver from the serve provider wiring (`main.rs:4613-4632`) |
   | registry | `McpSpiritRegistryClient::http` as selected at `main.rs:3730-3737` |
   | mcp | Researcher client (`main.rs:1627-1697`); Butler per-call views (`butler_lanes.rs:691-717`) |
   | kms | external KMS from `configure_kms` (`enterprise_identity.rs:1765,1872-1900`) |
   | push | `MobilePushHttp` dispatch (`maos-notify-push/src/lib.rs:76-108`) |
   | otlp | OTel exporter from `otel_wiring::install` (`otel_wiring.rs:443,480-487`) |
   | a2a | `A2aOutbound` from `wire_outbound` (`host_a2a.rs:517-533`) |
   | oidc | door discovery (`enterprise_identity.rs:2109-2120`); A2A listener discovery (`a2a_listener.rs:96-107`) |

6. **Ollama's default works only when declared** (R1; operator decision E35-Q1)
   **Given** `MAOS_OLLAMA_URL` unset
   **When** the Host builds its providers
   **Then** the Ollama default endpoint is `http://127.0.0.1:11434` (today `http://localhost:11434`, `main.rs:20361`, used at `:4600-4604,4707-4718`)
   **And** with `provider=http://127.0.0.1:11434` declared, an Ollama request reaches a fixture there
   **And** without the declaration, the Host behaves as D-35.2-06 rules and no Ollama request leaves the process
   **And** an explicit `MAOS_OLLAMA_URL=http://localhost:11434` is refused (`outbound_http_refused`: a name over plain `http`)

7. **Existing per-endpoint flags keep their meaning** (R1; C-3 declarations)
   **Given** each existing flag set alone: `MAOS_MCP_<S>_ALLOW_PRIVATE` (`mcp_oauth.rs:150-152,175-193,236-238`), `MAOS_MCP_<S>_OAUTH_ALLOW_PRIVATE` (`mcp_oauth.rs:323-331`), `MAOS_OTLP_ALLOW_PRIVATE` (`otel_wiring.rs:43,69-72`), `MAOS_KMS_ALLOW_PRIVATE` (`enterprise_identity.rs:1786,1881-1884`), `[host.a2a] outbound_allow_private` (`host_a2a.rs:80,527`), the registry's `development_http` opt-in (`crates/maos-registry/src/security.rs:17`, `http.rs:23-29`)
   **When** its consumer sends a request
   **Then** the flag admits exactly the destinations it admits at `97de5f06`
   **And** a flag together with an `outbound_private` declaration admits the union of both, and neither narrows the other

8. **Configured endpoints are listed for the upgrade report** (R1, consumed by R8 in story 8)
   **Given** a fixture configuration naming one endpoint per HTTP class
   **When** `outbound_io::configured_endpoints` is called with it (input per D-35.2-05)
   **Then** it returns one `(class, endpoint)` pair per configured endpoint: the five provider endpoints (`main.rs:20357-20361`, Ollama only when registered), the registry URI, each `MAOS_MCP_<S>_URI`, `MAOS_KMS_ENDPOINT`, `MAOS_OTLP_ENDPOINT`, `MAOS_SSO_DISCOVERY_ISSUER`
   **And** an unconfigured class contributes no pair

9. **The outbound-site gate passes on the tree and runs in CI** (R1; C1)
   **Given** the tree at story close
   **When** `cargo xtask check-outbound-sites` runs
   **Then** it exits 0, with `xtask/outbound-sites.toml` (schema `maos.outbound-sites.v1`) listing every finding by path, enclosing function and API with a contract kind and a reason, and listing the crates allowed to depend on a network client crate
   **And** the `xtask-gates` job of `discipline.yml` runs it and fails when it fails, and it is enrolled where `check-failure-modes` is (`xtask/src/main.rs:69,549,1448`; `.github/workflows/discipline.yml:128,202-205,6019,6198`; `xtask/gate-registry.toml:70`; `xtask/release-ready-required.toml:130`; `xtask/src/prepush.rs:39`)

10. **Raw-stream sites are listed for story 3, and only while hole 1 is open** (R1; lane boundary)
    **Given** `xtask/outbound-sites.toml` at story close
    **When** the gate reads it
    **Then** the `pending_connector` entries are exactly: `crates/maos-egress/src/upstream.rs` `connect` (`TcpStream::connect_timeout` `:90`, `ClientConnection::new` `:108`); `crates/maos-siem/src/tls_sink.rs` `connect` (`:285`) and `send` (`ClientConnection::new` `:342`); `crates/maos-a2a-tcp/src/transport.rs` `dial_once` (`TcpStream::connect` `:1078`); plus any site D-35.2-03 assigns to this kind
    **And** the gate fails a `pending_connector` entry when hole 1 is `closed` in `docs/controls/failure-modes.toml`

11. **The gate fails each kind of bypass** (R1; C1)
    **Given** xtask fixture trees, one planted change each
    **When** `cargo xtask check-outbound-sites` runs
    **Then** it fails, naming the cause, for: an unlisted `std::net::TcpStream::connect`; an aliased import (`use std::net::TcpStream as T; T::connect`); a listed site moved into another function of the same file; a stale entry; a new crate depending on `ureq` (or another listed network client crate); an `IoSubsystemAdapter::new` or `TimedHttp::for_oauth` outside `outbound_io.rs`; a `pending_connector` entry with hole 1 closed
    **And** the unlisted `TcpStream::connect` plant is also run once on the real tree at story close, as the proof contract requires

12. **The failure-mode table records the policy truthfully** (R1; C2, INV-5)
    **Given** `docs/controls/failure-modes.toml` at story close
    **When** `cargo xtask check-failure-modes` runs
    **Then** it passes, and the `outbound_policy` row (`:15-36`) says HTTP comes only from the factory and raw streams are pending story 3, names at least one per-class witness test from criterion 5, and carries `switch = { key = "outbound_private", absent = "closed" }`
    **And** the `outbound_` family (`:163-165`) ignores the literal `"outbound_private"`, `outbound_io.rs` carries the `// maos-control: outbound_policy` marker if it holds an `outbound_*` code, and hole 1 (`:104-110`) stays `open`

13. **The new name, key and docs are registered** (R1; C7)
    **Given** the new key and environment name
    **When** `cargo xtask check-env-contract` runs
    **Then** it passes with `MAOS_OUTBOUND_PRIVATE` registered (`crates/maos-bin/src/env_contract.rs`, pattern at `:799-803`)
    **And** ADR-071 carries "Amendment — Epic 35, story 35.2 (`outbound_private`)" after the 35.1 amendment (`docs/adr/ADR-071-host-configuration-file.md:147-186`): form, classes, absent `closed`, literal-loopback rule, equivalent flags, `maos run` through the environment name
    **And** the Host key table (`docs/maos.dev/run-maos.md:411-452`) gains the `outbound_private` row, and the Ollama default and the air-gap runbook line (`docs/runbooks/ag-1-air-gap-deployment.md:83`, "not governed by the outbound policy") are corrected

14. **A public HTTPS endpoint behaves as before** (R1; C6)
    **Given** each class's existing tests against a public HTTPS endpoint, with no declaration
    **When** they run after the change
    **Then** their assertions pass unchanged (only the construction of the port they inject may change, per D-35.2-09)

## Constraints

- One policy point (C1, AD-18): only `outbound_io.rs` builds inner adapters; consumers take `PolicedPort`; a private or loopback endpoint is reachable only through `outbound_private` or an existing per-endpoint flag; nothing is exempted in code.
- The contract shapes are fixed by `contract.yaml` (`outbound.classes`, `declaration.form`, `allow_list.site`, kinds, `configured_endpoints`); change them only through the epic design, except where an operator ruling on a D-row below amends them.
- Additive integration (epic Notes, RSK-5): `main.rs`, `host_config.rs`, ADR-071 and `failure-modes.toml` get additions in their own functions, keys and rows; story 4 and story 6 lanes integrate the same files one lane at a time.
- Kernel (C5): forecast 0 tokei, no file under `crates/maos-kernel-core/src` changes. The landing measures with `env -u CI -u GITHUB_ACTIONS CARGO_MANIFEST_DIR=$PWD/xtask /mnt/build/cargo-maos/debug/xtask check-kernel-baseline --json` and `kloc-check --json`; if any kernel file changed after all, it re-pins with `scripts/repin.py` and writes the HISTORY row in the same commit.
- Plants follow `docs/testing/proof-contract.md`: at most one real-tree plant per AC, one at close (criterion 11), restored with `git checkout --`; the rest are xtask fixture tests.
- The diff touches trust-boundary paths (`crates/maos-secrets/**`, `crates/maos-sso/**`, `crates/maos-registry/**`, `Cargo.lock`; `docs/testing/trust-boundary-paths.txt`), so the PR owes one other-family review.

## Boundaries

- Must not change: the raw-stream connectors (Worker egress upstream and its literal-loopback rule `crates/maos-egress/src/proxy.rs:1179-1216`, the SIEM sink, cohort TCP); story 3 replaces them through `VettedAddrs`. Stream-class declarations (`siem`, `cohort`, `worker_egress`) parse here and take effect in story 3.
- Must not change: hole 1's status, `verify_exercises::SPECS` (story 3 adds `claim.hole1.outbound`), or any listener's behaviour; listeners and operator tools (`crates/maos-cli/src/door_client.rs:450`, `subcommands.rs:1142`, `crates/maos-loom-lite/src/migration.rs:260`) are only listed.
- Must not change: what an existing per-endpoint flag admits (criterion 7), redirects never followed, host names bound to their vetted answers, response caps and timeouts of each consumer, except as D-35.2-02 and D-35.2-08 rule.
- Must not change: `ABI_VERSION`, the five feature shapes compiling (air-gap included; `outbound_io.rs` compiles out with the adapters it builds).
- Touch point: `RELEASE-HOLDS.md` rows 23-0.b and 23-0b.a are rewritten by story 3 when hole 1 closes; rows whose text this story makes false follow D-35.2-10.
- Touch point: story 8's `maos preflight --upgrade` reads `configured_endpoints` and reports each undeclared private endpoint with its fix.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/epic-35-claims-that-hold.md, sections Requirements (R1, R8), Constraints (C1, C2, C4, C5, C7), Notes (E35-Q1, two outbound lanes)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-3--outbound-on-every-path-area-a1-hole-1 (AD-18; lane A1a), sections Codebase grounding (Outbound), Data schema and migrations (upgrade consequences), Code contention and lanes, Kernel forecast
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml (outbound; host_configuration.keys `outbound_private`)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-3, AD-15; ADR convention row)
- architecture — docs/adr/ADR-071-host-configuration-file.md
- architecture — docs/controls/failure-modes.toml (row `outbound_policy`, hole 1, family `outbound_`)
- architecture — docs/testing/proof-contract.md
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-every-control-declares-how-it-fails-and-the-host-has-one-set-plan.md (Implementation Notes: what 35.1 landed)

## Notes

- Risk high: every outbound HTTP client changes construction at once (8 consumer crates, about 35 test files with mock ports), and a wrong admission rule either reopens hole 1 or refuses a working operator endpoint at upgrade with no warning release. Check beyond the criteria: the other-family review of the trust-boundary paths, plus one `maos run --live` against a local Ollama fixture with and without the declaration, recorded with its exit and log line.
- Decision (operator 2026-12-18, epic Notes): outbound is two lanes; this story is A1a (HTTP); hole 1 closes with story 3.
- Decision (operator 2026-12-18, E35-Q1): undeclared private or loopback provider, registry and MCP endpoints, Ollama's default included, are refused at upgrade with no warning release; story 8 reports them.

### Open decisions (operator rules; none decided here)

| # | Open choice | Options | Recommendation | Evidence |
|---|---|---|---|---|
| D-35.2-01 | Which class an MCP server's OAuth endpoints (issuer, metadata, token) belong to | A `mcp` (the server's class); B `oidc`; C a new `oauth` class | A | `mcp_oauth.rs:323-331` builds one policy per MCP server for both views; `butler_lanes.rs:691-717` pairs the resource and OAuth views; `contract.yaml` `outbound.classes` has no `oauth` |
| D-35.2-02 | The registry's inner adapter. The design says `TimedHttp`, but the registry needs an operator CA, 64 MiB bodies and a nonce-signed response envelope; `TimedHttp` trusts webpki roots only and caps bodies at 64 KiB | A `RegistryHttp` becomes a third inner adapter, built only in `outbound_io.rs`, gaining `bind` and `never_follows_redirects`; `contract.yaml` `inner_adapters` amended. B `TimedHttp` gains a CA bundle and a per-instance body cap, and the registry's nonce and envelope move to a wrapper above the port. C the kernel adapter as inner, with the envelope wrapper as in B | A | `crates/maos-registry/src/http.rs:18-57` (CA, dev opt-in), `:205-240` (64 MiB cap, signed envelope at `:224-237`), `:277-301` (own connect at `:295`); `crates/maos-secrets/src/timed_http.rs:37,66-71` (64 KiB, "no CA-bundle setting"); spine AD-3 Why: the registry connect "must move behind the bound port"; design Assumption on the registry fitting `TimedHttp` does not hold |
| D-35.2-03 | The collective Postgres store pool, reachable from `maos serve` (`MAOS_LOOM_POSTGRES`), is a Host connection outside the HTTP and stream classes and outside the gate's API list (`deadpool_postgres` `create_pool`) | A list it as `pending_connector` and add the pool call and `deadpool-postgres` to the gate's API and crate lists; story 3 then owns it (its scope grows). B a new kind `backend` (operator-pinned backend, `operator_trust.rs:279-292`) with a claim boundary in 23-0.b. C add a `postgres` class now, vetted connect in story 3 | A | `crates/maos-loom-lite/src/store.rs:314,375-377`; `main.rs:2837,2905-2911`; `contract.yaml` `gate.apis` and `network_crates` omit deadpool; design Assumption covered the migration only |
| D-35.2-04 | A connect in a sandboxed test-fixture binary fits no contract kind (`spirits/worker/src/bin/worker-probe-fixture.rs:183,220`, built as `[[bin]] worker-probe-fixture`) | A a new kind `fixture` (named by file and function, reason required, never in the Host process). B exclude `src/bin/*fixture*` from the scan by rule. C list as `operator_tool` | A | `contract.yaml` `allow_list.site.kind` enum; the scan covers `spirits/*/src/**`; B hides future sites by path; C misnames it |
| D-35.2-05 | The input of `configured_endpoints`. The design passes `&settings`, but A2A peers live in the `[host.a2a]` table (no environment name) and the registry URI may come from `~/.config/maos/operator.toml` | A `configured_endpoints(&EffectiveSettings, Option<&HostConfig>)` plus the registry's resolved operator config. B settings only; story 8 reads A2A peers and the disk registry itself. C settings only; A2A and disk registry left out with a claim boundary | A | `crates/maos-bin/src/effective_settings.rs:13-60` (`MAOS_*` names only); `host_a2a.rs:76-90` (`outbound` peers, `card_url`); `crates/maos-registry/src/install.rs:530-555` |
| D-35.2-06 | What the Host does when Ollama's default endpoint is not declared | A do not register the default Ollama driver and write the boot row `provider_endpoint_undeclared`; boot continues. B register it and refuse each request at call time (`outbound_loopback_refused`), plus the row. C refuse boot | A | `contract.yaml` `outbound.boot_rows: [provider_endpoint_undeclared]` names a row, not a refusal; `main.rs:4600-4604` (`ollama_is_explicit`), `:4707-4718` (default registration does not set `live_provider_available`) |
| D-35.2-07 | Literal-loopback plain `http` admitted by code today without any flag for KMS, OTel, A2A outbound and static or OAuth MCP | A strict per C-3: needs a declaration (fixtures and dev setups add one; story 8 reports it). B keep the code admission and record it as a claim boundary on hole 1. C keep it only where an existing flag is set | A | `enterprise_identity.rs:1881`, `otel_wiring.rs:69`, `a2a_outbound.rs:289`, `mcp_oauth.rs:236,327-330`; C-3 "Undeclared requests get the strict policy: public HTTPS only" and C1 "never exempted in code"; but the E35-Q1 ruling and the design's upgrade list name only provider, registry, MCP and cohort, so these classes break at upgrade without a ruling |
| D-35.2-08 | The OIDC inner adapter. The design says `TimedHttp` (64 KiB cap); the door's discovery uses the kernel adapter (10 MiB) and accepts bodies up to 256 KiB | A keep each caller's adapter (door: kernel; A2A listener: `TimedHttp`); `contract.yaml` `inner_adapters` amended. B `TimedHttp` for both; key sets over 64 KiB are refused at the door from now on. C `TimedHttp` with a per-instance cap of 256 KiB for `oidc` | A | `enterprise_identity.rs:2110-2114`; `a2a_listener.rs:96-102`; `crates/maos-kernel-core/src/io/mod.rs:47`; `crates/maos-sso/src/discovery.rs:77` (`MAX_BODY_BYTES` 256 KiB); `timed_http.rs:37` |
| D-35.2-09 | How existing tests that inject mock ports build a `PolicedPort` | A wrap mocks in `PolicedIo` with a fixture resolver and a declaring policy (mocks declare `never_follows_redirects` and `bind`); no bypass. B a `PolicedPort` test constructor behind a `test-support` feature of `maos-domain`, with the gate failing a production crate that enables it. C keep a crate-private constructor taking `Arc<dyn IoSubsystemPort>` for in-crate unit tests | A | about 35 test files implement `IoSubsystemPort` (e.g. `crates/maos-providers/tests/*`, `crates/maos-telemetry/tests/otlp_http_23_3.rs`, `crates/maos-bin/src/main.rs:20457-20510`); AD-18 "whose only constructor wraps a `PolicedIo`"; B's feature unification can reach production builds |
| D-35.2-10 | Which `RELEASE-HOLDS.md` rows this story edits, given that it makes parts of them false while hole 1 stays open | A story 2 rewrites the parts it makes false (23-0b.a's "does not cover" list loses providers, MCP, registry and KMS; 23-8.c's unbound KMS; 23-6.b's provider, registry and static-MCP line), story 3 rewrites 23-0.b and 23-0b.a at close. B story 2 edits none; story 3 rewrites all four. C story 2 edits only 23-8.c | A | `RELEASE-HOLDS.md:218,220,223,266`; epic C3 (a story that changes a claim edits its row in the same story) |
| D-35.2-11 | Which story writes the AD-3 ADR (spine: one ADR per AD, numbered from ADR-074; ADR-074 is unallocated) | A this story writes it (factory, declarations, gate), story 3 amends it with `VettedAddrs`. B story 3 writes it when hole 1 closes. C no ADR in E35; ADR-071's amendment suffices | A | spine ADRs row (arch-spine line 315); `docs/adr/` ends at ADR-073; the design defers ADR numbers to "when each lands" |
| D-35.2-12 | Where the `maos eval` collector gets its Ollama permission and inner adapter (it builds providers in the `maos` binary, with its own `TimedHttp` for Ollama) | A the collector goes through `outbound_io` in class `provider` and reads `MAOS_OUTBOUND_PRIVATE` like `maos run`; the factory takes an inner-adapter choice for this one caller. B its existing exact-match `MAOS_OLLAMA_URL` check counts as an equivalent per-endpoint flag. C list the collector as `operator_tool` with its own adapters | A | `crates/maos-bin/src/spirit_eval/collect/drivers.rs:17-25,38-41,99-103`; `main.rs:2234-2242` (in the `maos` binary); `contract.yaml` `equivalent_existing_flags` does not list `MAOS_OLLAMA_URL`; C breaks criterion 4 |

No D-row is needed for the kernel: the forecast is 0, below the 23,000 alarm.

### Kernel forecast

- Forecast: **0 tokei** in `maos-kernel-core`. Method: read the touched kernel surface. The only kernel file naming `IoSubsystemPort` is `crates/maos-kernel-core/src/io/mod.rs` (`:40` re-export, `:74-137` adapter and its `bind`); the adapter is only constructed elsewhere (`main.rs:2534`, `enterprise_identity.rs:2111`, `spirit_eval/collect/drivers.rs:40`), and those calls move to `outbound_io.rs`. `PolicedPort` lives in `maos-domain`; no required trait method is added. Kernel tests that build providers over mock ports (for example `crates/maos-kernel-core/tests/inference_error_mapping_f2.rs`) may change; tests are outside the tokei production count and outside the exact pin (`xtask/kernel-core-baseline.toml` root is `crates/maos-kernel-core/src`).
- Measured at `97de5f06` with the prebuilt xtask: `kloc-check --json` kernel 22,948 tokei (alarm 23,000, 52 lines of headroom; envelope 24,000); `check-kernel-baseline --json` passed, 29,349 physical lines, set hash `aad75377…`.

### Size forecast (not gated; method: read the touched files and comparable gates)

- `xtask` +600 to +900 (`check_outbound_sites.rs` with fixture tests, sized between `check_composition_root_completeness.rs` 338 lines and `check_failure_modes.rs` 1,062; `outbound-sites.toml`).
- `maos-bin` +250 to +450 (`outbound_io.rs` factory and `configured_endpoints`; `outbound_private` key; call sites shrink as policies move into the factory).
- `maos-domain` +120 to +250 (`PolicedPort`, endpoint-scoped allowance, declaration parser).
- `maos-registry` +20 to +60 under D-35.2-02 A (`bind`, redirect declaration); `maos-notify-push` −10 to −20 (own agent removed); `maos-providers`, `maos-mcp`, `maos-secrets`, `maos-sso`, `maos-telemetry` about 0 (signature changes).

### Task slices for the plan (stay in the plan)

This does not fit one session. Each slice compiles and passes on its own, consumer crates migrating with their callers and mock tests:

1. Domain and key: `PolicedPort`, endpoint-scoped allowance, declaration parser and the eleven classes; `outbound_private` in `HOST_SETTINGS`, env contract, ADR-071 amendment, docs row (criteria 1, 2, 13).
2. Factory and providers: `outbound_io.rs`, `configured_endpoints`, provider constructors, serve provider wiring, Ollama default, eval collector (criteria 3, 4 provider, 5 provider, 6, 8).
3. MCP: transports, `OAuthClient`, `ScopedIo`, Researcher and Butler wiring, `mcp_oauth` (criteria 4, 5, 7 for MCP).
4. Remaining classes: registry, KMS, push, OTel, A2A, OIDC (criteria 4, 5, 7, 14).
5. Gate and records: `check-outbound-sites`, allow-list with `pending_connector` entries, CI enrolment, compile-fail test, `failure-modes.toml` row, hold rows per D-35.2-10, real-tree plant, kernel measurement (criteria 9 to 12).

### Corrected cites (design read at `35a799a9` → HEAD `97de5f06`)

- `outbound.rs` `PolicedIo` `:357-399` → `:358-467`; `classify_ip` `:24-93` → `:23-93`; every answer `:200-220` → `:201-223`; `vet_host_port` `:263-275` → `:264-275`; codes `:99-127` → `:98-128`; class-wide allowance `:151-197,233-254` → `:153-198,229-262`.
- `main.rs` raw adapter `:2509` → `:2534-2535` (spine AD-3 still cites `:2509`); providers `:4590-4689` → `:4596-4720`; Researcher MCP `:5172` → `:5206-5207`, builders `:1564-1661` → `:1506-1720`; Butler `:7975` → `:8008`; registry selection `:3667-3712` → `:3690-3738`; KMS `:2634` → `:2664`; Ollama default `:4576-4581,4683` → `:4600-4604,4707-4718`; constants `:20322-20326` → `:20357-20361`; size 20,517 → 20,552 lines.
- `enterprise_identity.rs` OIDC `:2105-2118` → `:2109-2120`; KMS `:1782-1889` → `:1782-1900` (unwrapped `TimedHttp::default()` at `:1889`).
- `a2a_outbound.rs:293` → `:288-299`; `host_config.rs` `HOST_SETTINGS` `:53-68` → `:76-129`, size 517 → 824 lines.
- `maos-egress` `upstream.rs:80-95` → `:76-97`; `proxy.rs:1182-1217` → `:1179-1216`; `maos-siem` `tls_sink.rs:329-342` → `:276-296,334-342`.
- `discipline.yml` `xtask-gates` `:110-168` → `:115-340` (35.1 plan), `check-failure-modes` step `:202-205`.
- Unchanged: kernel adapter `io/mod.rs:74-137`; `timed_http.rs:335-452` (constructors `:346-391`); `registry/src/http.rs:295`; `notify-push/src/lib.rs:95-104`; `a2a-tcp/src/transport.rs:1078`; `door_client.rs:450`; `subcommands.rs:1142`; `migration.rs:260`; `mcp_oauth.rs:351`; `otel_wiring.rs:43,480`; `butler_lanes.rs:693,703`; `RELEASE-HOLDS.md:218,220`.
- Not in the design's grounding (new or missed): the `maos eval` collector (`spirit_eval/collect/drivers.rs:38-41,99-103`); the A2A listener's OIDC discovery over `TimedHttp` (`a2a_listener.rs:96-102`); `TimedHttp::for_oauth` as a constructor (`timed_http.rs:359`; used at `mcp_oauth.rs:352`, `butler_lanes.rs:694,704`), missing from the gate's API list; the collective Postgres pool (D-35.2-03); the Worker probe fixture (D-35.2-04); listeners `maos-domain/src/operator_door.rs:516`, `maos-registry/src/server.rs:136`, `maos-egress/src/forwarder.rs:32`, `maos-journey-test/src/lib.rs:367-1395`.

### Source conflicts

- Source conflict: design Assumption "the registry client's needs fit `IoSubsystemPort` over `TimedHttp`" and `contract.yaml` `inner_adapters.timed_http: [registry, …]` vs `crates/maos-registry/src/http.rs` (operator CA, 64 MiB, envelope) and `timed_http.rs:66-71`; D-35.2-02.
- Source conflict: `contract.yaml` `inner_adapters.timed_http` includes `oidc` vs the door's kernel-adapter discovery and its 256 KiB body limit; D-35.2-08.
- Source conflict: design Data schema "Upgrade consequences" and E35-Q1 list provider, registry, MCP and cohort, while C-3's strict rule also newly refuses undeclared literal-loopback KMS, OTel and A2A; D-35.2-07.
- Source conflict: design grounding says OIDC discovery "builds its own kernel adapter" as unpoliced; at HEAD it is already wrapped in a strict `PolicedIo` (`enterprise_identity.rs:2110-2114`), only built outside the factory.
- Source conflict: `contract.yaml` `configured_endpoints(&settings)` cannot see `[host.a2a]` peers or a disk-configured registry; D-35.2-05.
