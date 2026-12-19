---
title: "Epic 35 Claims that hold — epic technical design"
template: arch-epic
label: "Epic Technical Design"
version: 1.1.0
category: delivery
status: final
created: "2026-12-18"
updated: "2026-12-18"
code_revision: 35a799a9
amended: "2026-12-18, operator rulings on the design: E35-Q1 (no second warning exception; `maos preflight --upgrade` reports the closings), Worker requests without an output cap reserved at the price row's `max_output_tokens`, E35-Q2 (spine AD-3 and AD-4 wording applied), A1 split into lanes A1a and A1b."
companions:
  - contract.yaml
sources:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/epic-35-claims-that-hold.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/.memlog.md
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/solution-design-next-initiative-effort/solution-design-next-initiative-effort.md
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - RELEASE-HOLDS.md
  - docs/adr/ADR-062-mutating-operator-surface.md
  - docs/adr/ADR-069-kernel-core-envelope-through-v1.md
  - docs/adr/ADR-071-host-configuration-file.md
  - docs/adr/ADR-073-a2a-v1-http-listener.md
  - docs/compliance/control-map.md
  - docs/testing/proof-contract.md
  - crates/maos-bin/src (host_config, budget_control, budget_policy, egress_usage, worker_spawn, supervision, admission, installed_spirits, operator_trust, operator_wiring, enterprise_identity, a2a_listener, cert_rotation, yank_policy, verify, verify_exercises, main)
  - crates/maos-control/src/lib.rs
  - crates/maos-domain/src/outbound.rs
  - crates/maos-iac/src/adapter/transparency_log/budget_ledger.rs
  - crates/maos-registry/src (http, client, storage, validate, install, yank)
  - crates/maos-egress/src (proxy, upstream)
  - crates/maos-siem/src/tls_sink.rs
  - crates/maos-a2a-tcp/src/transport.rs
  - crates/maos-a2a-http/src/server.rs
  - crates/maos-spirit-cli/src/validate.rs
  - crates/maos-wasm-host/src/runner.rs
  - xtask/src (kloc_check, check_kernel_baseline, check_composition_root_completeness), xtask/kloc.toml, xtask/kernel-core-baseline.toml
reviewed: "Thorough depth: three independent reviewers (rubric walker, fresh reader, source reconciler) on the first draft, 29 findings; a second-round reviewer on the revision, 11 residual findings. All fixed in the document or recorded as claim boundaries and open questions; none dropped."
---

# Epic 35 Claims that hold — epic technical design

## Table of Contents

- [Context and inherited spine](#context-and-inherited-spine) — holes 1 to 5, OKR-1 bands, binding AD-n, operator decisions
- [Codebase grounding](#codebase-grounding) — live seams at `35a799a9`, drift against the spine and the hold ledger
- [Story seam contracts](#story-seam-contracts) — C-1 to C-9: failure-mode table, host configuration, outbound, metering, door, pin, preflight, claim legs, epic exit
- [Data schema and migrations](#data-schema-and-migrations) — new operator files, budget policy changes, log rows, upgrade and rollback
- [Component and state flows](#component-and-state-flows) — start-path budget gate, Worker attempt, off-host request; code contention and lanes
- [AI and probabilistic boundaries](#ai-and-probabilistic-boundaries) — spend breaker only
- [Invariants and decisions](#invariants-and-decisions) — AD-16 to AD-24, kernel forecast
- [Stack](#stack) — no new crate, no new feature flag
- [Spine impact and deferred](#spine-impact-and-deferred) — amendments applied, proposed, deferred to build
- [Open questions](#open-questions)
- [Assumptions](#assumptions)

## Context and inherited spine

Driving ticket: [Epic 35 Claims that hold](../epic-35-claims-that-hold.md) (refined; R1 to R7, C1 to C8, dated operator decisions in its Notes). Parent: [initiative](../../../initiative-proven-composable-host.md) R1. Spine: [architecture spine](../../../arch-spine-proven-composable-host/arch-spine-proven-composable-host.md). Sizing: [effort assessment](../../../solution-design-next-initiative-effort/solution-design-next-initiative-effort.md), C2-1. Product bands: [PRD](../../../prd-proven-composable-host/prd-proven-composable-host.md) OKR-1 and Epic map E35. No `prd-epic` or UX companion exists. Machine-readable shapes: [contract.yaml](contract.yaml).

**Target band.** **Claims without holes (OKR-1):** for this epic Passable is holes 1 to 3 closed and Good is holes 1 to 5 closed, each with a re-derived witness (operator decision OQ-4, 2026-12-18). The initiative's Good reads once E43 closes holes 6 and 7.

| Hole | Slice | Epic R | Hold rows moved | `maos verify --offline` leg |
|---|---|---|---|---|
| 1 | Outbound on every path | R1 | 23-0.b, 23-0b.a (`RELEASE-HOLDS.md:218,220`) | `claim.hole1.outbound` |
| 2 | Off-host operator | R2 | 23-2.a, B1, B2 (`:241,143,144`) | `claim.hole2.operator` |
| 3 | Metering | R3 | new row (opened) | `claim.hole3.metering` |
| 4 | Publisher pin | R4 | 17, 22-9.f (`:127,203`) | `claim.hole4.publisher_pin` |
| 5 | Validation guarantees launch | R5 | K5 (`:179`) | `claim.hole5.launch_parity` |
| 6, 7 | Atomic accept and key rows; durable A2A `messageId` map | E43 | E43's | E43 adds its legs |

**Invariants in force** (cited, not restated): kernel invariants I1 to I14 (INV-1), mediated or refused (INV-2), fail closed (INV-5), no gaps (INV-6), no drift (INV-7), kernel envelope (INV-9), compatibility (INV-10), payloads out of the signed log (INV-11).

**Binding spine decisions** (read-only here; amendments in [Spine impact](#spine-impact-and-deferred)): kernel ledger (AD-1), one outbound path (AD-3), off-host door with TLS and a per-request assertion (AD-4), unmetered Spirit refused (AD-5), task store owns accept (AD-9; holes 6 and 7 are E43's), failure-mode table (AD-11), one configuration file with additive keys (AD-15). Consumed forward: one signature object (AD-2) shapes the pin key format; one stop sequence (AD-13) reaches the door later.

**Operator decisions carried** (epic Notes, 2026-12-18): the first control story lands the failure-mode table and host-configuration shape alone and first, because E36 and E43 wait only on it; wave 1 is outbound, metering, publisher pin and validation, wave 2 the off-host door; SQ-4 one warning release for budgets; SQ-5 Worker spend held at the egress proxy; OQ-6/SQ-6 same-story kernel offset recorded in ADR-069; OQ-4 the hole bands above.

**Operator rulings on this design** (2026-12-18, design review): the other closings at upgrade take no warning release, and `maos preflight --upgrade` reports each with its fix (E35-Q1; C-7); a Worker request with no output cap is reserved at its price row's `max_output_tokens`, and refused only when the row has none (C-4); the spine's AD-3 and AD-4 wording is amended (E35-Q2); outbound is two lanes, A1a (HTTP) then A1b (raw streams).

## Codebase grounding

Re-read at `35a799a9`. Every spine citation for this epic is still at its line; what drifted is the hold ledger's prose and some premises, listed per area.

**Outbound.**

| Seam | Live code |
|---|---|
| Policy point | `PolicedIo<P, R>` (`crates/maos-domain/src/outbound.rs:357-399`) vets a URL, binds a host name to the vetted addresses through `IoSubsystemPort::bind`, refuses an inner port that follows redirects. `classify_ip` (`:24-93`); every DNS answer must pass (`:200-220`); `vet_host_port` for non-HTTP sinks (`:263-275`); refusal codes `outbound_*` (`:99-127`). |
| Private allowance | Class-wide only: `allow_private()` admits private and loopback, `allow_loopback_http()` literal loopback (`outbound.rs:151-197,233-254`). Per-endpoint operator flags exist: `MAOS_MCP_<S>_ALLOW_PRIVATE` (`crates/maos-bin/src/mcp_oauth.rs:148-152,175-200`), `MAOS_OTLP_ALLOW_PRIVATE` (`otel_wiring.rs:43`), `MAOS_KMS_ALLOW_PRIVATE`, `[host.a2a] outbound_allow_private`. |
| Inner adapters | Kernel `IoSubsystemAdapter` (`crates/maos-kernel-core/src/io/mod.rs:74-137`, `ureq`, redirects off, `bind` implemented). `maos-secrets` `TimedHttp` (`crates/maos-secrets/src/timed_http.rs:335-452`), already inner to the policed OAuth, A2A, OTel and Butler paths. |
| Unpoliced today | Raw `IoSubsystemAdapter::new()` at `crates/maos-bin/src/main.rs:2509` feeds the five provider drivers (`:4590-4689`), the Researcher MCP clients (`:5172`, `:1564-1661`) and Butler's initial MCP clients (`:7975`). Registry uses its own HTTP over `TcpStream::connect_timeout` (`crates/maos-registry/src/http.rs:295`, selected at `main.rs:3667-3712`). KMS vets once, then uses unwrapped `TimedHttp::default()` (`crates/maos-bin/src/enterprise_identity.rs:1782-1889`). Mobile push builds its own `ureq` agent (`crates/maos-notify-push/src/lib.rs:95-104`). OIDC discovery builds its own kernel adapter (`enterprise_identity.rs:2105-2118`). |
| Ollama default | Registered at `http://localhost:11434` when `MAOS_OLLAMA_URL` is unset (`main.rs:4576-4581,4683`; constants `:20322-20326`): a loopback endpoint reached by code default. |
| Raw-stream connectors | Worker egress upstream connects to addresses it vetted itself (`crates/maos-egress/src/upstream.rs:80-95`, `proxy.rs:1182-1217`); SIEM sink vets with `vet_host_port` per send (`crates/maos-siem/src/tls_sink.rs:329-342`); cohort TCP connects to signed-manifest peers with pinned TLS and **no classification** (`crates/maos-a2a-tcp/src/transport.rs:1078`). Operator tools: `maosctl` door client (`crates/maos-cli/src/door_client.rs:450`), Postgres migration (`crates/maos-cli/src/subcommands.rs:1142`, `crates/maos-loom-lite/src/migration.rs:260`). |
| Gates | `xtask/src/check_*.rs`, registered in `xtask/src/main.rs:12-110`, run in `.github/workflows/discipline.yml:110-168`. No connect-site gate exists; `check_air_gap` scans binary symbols only. Pattern to copy: `check_composition_root_completeness.rs:21-170` (scan against a TOML allow-list, `syn` for structure). |
| Ledger drift | `RELEASE-HOLDS.md:220` (23-0b.a) says OIDC is the one shipped `PolicedIo` path; A2A, MCP OAuth, OTel and Butler are policed too (`a2a_outbound.rs:293`, `mcp_oauth.rs:351`, `otel_wiring.rs:480`, `butler_lanes.rs:693,703`). |

**Metering.**

| Seam | Live code |
|---|---|
| Opt-in per Host | `BudgetPolicy::from_env()` returns `None` when `MAOS_BUDGET_POLICY_FILE` is unset (`crates/maos-bin/src/budget_policy.rs:172-205`); then no `BudgetControl` (`main.rs:2575,2750-2763`) and no guarded driver (`main.rs:4846-4851`). The file is read through the protected installer-file reader (`budget_policy.rs:194`). |
| Unbudgeted Spirit | `self.policy.budgets.get(&spirit) else { return Ok(None) }` (`crates/maos-bin/src/budget_control.rs:220-222`); `GuardedProvider` forwards unmetered (`:490-512`). |
| Zero refused | `if !(1..=MAX_LIMIT).contains(&budget.limit_micro_usd)` (`budget_policy.rs:156`). Money is micro-USD per Spirit per UTC month (`:1-7`). |
| Window seeding | `budget_limit` seeds `(subject, window)` with `INSERT OR IGNORE` and never re-seeds; only an override changes it (`crates/maos-iac/src/adapter/transparency_log/budget_ledger.rs:110-137`). A policy edit mid-month does not change the seeded limit. |
| Guard | `admit` pins the model, bounds liability at the model's input ceiling plus the request's `max_tokens`, refuses above `M`, reserves (`budget_control.rs:198-272`); `before_dispatch`; `settle` (`:277-312`); `tick` halts on `spend > limit` (`:314-391`); `guard_providers` wraps every driver (`:526-536`). |
| Worker egress | Meters and journals, never debits: "Nothing here reserves, settles or refunds a budget: the guarded driver is the sole debit owner" (`crates/maos-bin/src/egress_usage.rs:11-12`). `begin` meters POSTs to daemon-bound provider destinations; any other POST to them is a potentially paid `Unmetered` unknown, except Anthropic `count_tokens` (`:335-360`). The meter mints its own attempt id (`:218-258`). Proxy hook `UsageSink::begin` runs after the upstream connect and before the first byte; every `Err` becomes one 502; a declined dispatch finishes the observer `NotDelivered` (`crates/maos-egress/src/proxy.rs:98-119,921-979`). Report-time pricing uses a separate TOML (`xtask/provider-pricing.toml`). |
| Start paths | Shared `admit_inner` early gates (`crates/maos-bin/src/admission.rs:1607-1643`) serve topology and first-party cast (`main.rs:7118-7127,7341-7361`), `maos run` native and WASM (`main.rs:7835-7844,8263-8286`), installed (`main.rs:5347`, `installed_spirits.rs:96-152`), spawned lifecycle and workflow. **CLI Workers fork before it** to `run_cli_wrapper_manifest` (`main.rs:7691-7722`, `crates/maos-bin/src/worker_spawn.rs:1038-1161`). |
| Worker identity | The stable identity is the schema-2 `[cli_wrapper] class_name`/`class_version`, read at `worker_spawn.rs:1071` (`maos-manifest/src/manifest.rs:5139-5167`). The scheduler id `worker`, `worker-2`, … is an ordinal assigned inside `supervision.bind`, which loads **and starts** the Spirit (`crates/maos-bin/src/supervision.rs:2320-2342`; `worker_spawn.rs:1410-1412`). |
| Name clash | Manifest `[budget]` is `maos_manifest::Budget`: context window and time caps (`crates/maos-manifest/src/manifest.rs:1175-1203`). Money budgets are keyed by Spirit id in the policy file. |

**Door.**

| Seam | Live code |
|---|---|
| Loopback door | Sync std-thread HTTP server; empty bearer refused; non-loopback bind refused, "operator HTTP must bind a loopback address" (`crates/maos-control/src/lib.rs:1116-1130`). `serve_connection(stream: TcpStream, …)` reads the head (bearer checked in constant time inside it), then authenticates the assertion before routing (`:1438-1508,1591-1610`); per-read socket timeouts, bounded drain and shutdown (`:1682-1707,3274-3295`). Header `X-Maos-Operator-Assertion` (`:328`). |
| Principal | With SSO configured an absent assertion is invalid; with SSO off the principal is the single bearer (`crates/maos-bin/src/operator_wiring.rs:185-210`); `EnterpriseRuntime::verify_operator_assertion` (`enterprise_identity.rs:559-585`); per-verb Cedar on the principal before submit (`operator_door.rs:3844-3902`, `crates/maos-pdp/src/operator_policy.rs:105-158`). SSO is environment-configured (`enterprise_identity.rs:1982-2207`; issuers split on commas `:2185-2192`; static JWKS and discovery exclusive `:2149-2163`); `sso_configured()` includes configured-but-down (`:438-439`). |
| TLS pattern | `a2a_listener.rs:347-385,514-526`: PEM chain and key into `rustls::ServerConfig`, tokio listener, `A2aServer::serve` with connection semaphore and handshake timeout (`crates/maos-a2a-http/src/server.rs:179-227,386-434`). `A2aServer` is not generic over a handler. `cert_rotation.rs` rotates the **cohort TCP** identity (`:308-526`), not an HTTP listener; the A2A listener loads its certificate once at start. |
| Client | `maosctl` door client accepts loopback endpoints and plain TCP only (`crates/maos-cli/src/door_client.rs:329-469`). |
| Ledger drift | B1 (`RELEASE-HOLDS.md:143`) and 23-2.a (`:241`) predate Story 24.1's principal and per-verb Cedar; B2 (`:144`) predates the A2A listener. |

**Publisher pin and validation.**

| Seam | Live code |
|---|---|
| Pin check | `check_pin` compares the verified publisher with `default_installed_publisher` (`crates/maos-bin/src/installed_spirits.rs:305-336`, call `:318`): absent pin admits and journals `installed_publisher_pin_absent`; mismatch or unreadable refuses `installed_publisher_mismatch` (`admission.rs:436`). |
| Pin location | `<registry root>/installed-pins.json`, one publisher plus per-version digests per name (`crates/maos-registry/src/storage.rs:9-50,415-430`), written by install in the same root as the packages; install refuses a publisher change (`:553-662`). |
| Protection primitive | `operator_trust::read_installer_file` (`crates/maos-bin/src/operator_trust.rs:700-738`): trusted owner and ancestors (root in a release build; also the invoking uid in a debug build), no symlink, not group or world writable, bounded read from the verified descriptor. Used by the budget policy and the containment rules (`policy_containment.rs:378`). Not a signing-key API; the audit key is deliberately distinct from publishing keys (`crates/maos-domain/src/audit_key.rs:1-4`). |
| Validate | `maos-spirit validate` (`crates/maos-spirit-cli/src/validate.rs:1-105`) runs pure `maos_registry::validate` (`crates/maos-registry/src/validate.rs:65-112`) with an ephemeral key and no runtime endpoint; the parity test compares manifest and install verdicts only (`crates/maos-bin/tests/validate_parity_22_7.rs:190-225`). |
| Launch gates | Installed boot: `verify_installed_launch` (signature, compliance envelope, held component, promotion evidence; `crates/maos-registry/src/install.rs:467-526`), `gate_manifest`, then `admit_inner`'s gates: provider pins `check_gated_pins` (`admission.rs:1267-1378`, `:1618`), declared skills, consent recipients, promotion bus, archived-predecessor migrator, model provenance (`:1617-1658`). Yank policy is `warn`, `quarantine` or `auto-revoke` (`crates/maos-registry/src/yank.rs:47-76`); a quarantine outcome writes a durable hold (`crates/maos-bin/src/yank_policy.rs:77-122`) that launch re-applies after load (`admission.rs:1703-1705`). Runner compile: `Component::new` in private `compile_with_timeout` (`crates/maos-wasm-host/src/runner.rs:412-458,573-592`). |

**Controls, verification and the kernel.**

| Seam | Live code |
|---|---|
| Control map | Markdown evidence table (`docs/compliance/control-map.md:19-45`), pinned by `crates/maos-bin/tests/control_map_25.rs`. No machine-readable control or failure-mode table exists. |
| Offline verify | Code-defined legs (`crates/maos-bin/src/verify.rs:143-175,346-374`); local-exercise `SPECS` whose producer takes only a scratch path and whose `limit` is static (`verify_exercises.rs:35-44`); schema `maos.verify-report.v1`; verdicts `PASS`, `FAIL`, `SKIPPED`. No hole legs. |
| Kernel gate | tokei 14.0.0 over `maos-kernel-core` (`xtask/src/kloc_check.rs:1-18,270-340`), alarm 23,000, ceiling 24,000 (`xtask/kloc.toml`); exact physical pin 29,349 lines with per-file hashes (`xtask/kernel-core-baseline.toml:1-8`). Last recorded tokei 22,919 (Epic 26 retrospective, not a HEAD measurement). ADR-069 has no 2026-12-18 amendment yet (`docs/adr/ADR-069-kernel-core-envelope-through-v1.md:105-121`). |
| Host file | ADR-071; `HOST_SETTINGS` maps scalar `[host]` keys to registered `MAOS_*` names; `deny_unknown_fields`; a set environment name overrides its key; tables carry no environment name (`crates/maos-bin/src/host_config.rs:53-68,125-155,334-344`). `maos run` reads no Host file (ADR-071 §1). `door_bind` must be loopback (`host_config.rs:437-441`). |
| Contention sizes | `main.rs` 20,517; `operator_door.rs` 5,264; `maos-control/src/lib.rs` 3,296; `admission.rs` 2,071; `worker_spawn.rs` 2,067; `verify_exercises.rs` 2,039; `budget_control.rs` 537; `host_config.rs` 517 lines. |

## Story seam contracts

Nine contracts. Each names its failure mode and the test that proves it; [contract.yaml](contract.yaml) holds the machine-readable shapes. An "area" (A0 to A5) is a slice of work for lane ordering, not a story; Sofia slices.

### C-1 — Failure-mode table and its minimum check (area A0, lands first)

- **Path and schema:** `docs/controls/failure-modes.toml`, schema id `maos.failure-modes.v1`, strict TOML (unknown keys refused).
- **`[[control]]` row:** `id` (snake_case, unique), `title`, `guards`, `failure_mode`, `undecidable` (what it does when it cannot decide), `ruling`, optional `switch` (`key`, `absent`, `ruling`), `codes` (its refusal codes), `tests` (`path::fn`, at least one), `fault_injection` (may stay empty until E42), `holds`, `owner`.
- **`failure_mode` values:** `closed`; `unwitnessed_continue` (only the control `witness`, AD-11); `open_hole` (a control that is open today in a recorded way: it must name an `open_hole` id whose `[[hole]]` row is `open`, and a hole cannot be `closed` while any control names it). `ruling` is required for `unwitnessed_continue` and for a `switch` whose absent value opens the control.
- **`[[hole]]` row:** `id` 1 to 7, `name`, `controls` (ids that must resolve to rows), `status` (`open` or `closed`), `witness` (`path::fn`, required when closed), `verify_leg` (required when closed; must be `claim.hole<id>.<name>` with the row's own id), `holds`, `owner`.
- **`[[family]]` row:** a refusal-code prefix that belongs to controls (`outbound_`, `budget_`, `installed_publisher_`, `publisher_pins_`, `operator_`, `host_config_`, …; pattern `^[a-z]+(_[a-z]+)*_$`) with an `ignore` list for literals that are not codes (for example ledger table names).
- **Markers:** each enforcement site carries `// maos-control: <id>`.
- **Minimum check** `cargo xtask check-failure-modes` fails when: a marker names no row; a row has no marker; a row has no test, or a named test's file lacks `fn <name>`; a ruling the rules above require is missing; `unwitnessed_continue` is on any id but `witness`; an `open_hole` names a closed or missing hole; a hole's `controls` do not resolve; a closed hole's witness function does not exist or its `verify_leg` is not an `id` in the `SPECS` array of `crates/maos-bin/src/verify_exercises.rs`; **a string literal in production source that exactly matches a family prefix pattern is not listed in any row's `codes`, or appears in a file that does not carry the marker of the row listing it** (this is how an unmarked control, or an unmarked second site of a known control, is found). It reads source only and runs nothing. An unreadable or unparsable table fails the check (closed).
- **Seed (A0):** rows and markers for controls that exist today with existing tests, described truthfully: outbound policy where applied (`closed`), budget spend guard (`open_hole` → 3, since an unbudgeted Spirit runs unmetered), loopback door authentication (`closed`), installed publisher pin (`open_hole` → 4, since an absent pin admits), A2A pin store fence (`closed`); all seven holes `open`; families for the seeded codes. Areas A1 to A5 flip their own rows to `closed` in the story that closes the hole.
- **Proof:** xtask fixture tests, one planted failure each: a marker with no row; a row whose test function is missing; a new `"budget_planted"` literal with no row; an `open_hole` naming a closed hole; a closed hole whose `verify_leg` is not in `SPECS`; a hole pointing at another hole's leg. Plus the proof-contract plant in the real tree at story close; wired into the `xtask-gates` job of `discipline.yml`.

### C-2 — Host configuration shape (area A0 lands the shape; each area adds its keys)

Rule (AD-17): every Host setting is declared once in `HOST_SETTINGS` with its environment name and an **absent class**: `closed` (a security setting whose absence leaves the guarded capability off or refusing), `default(<value>)` (an operational setting with a documented default that opens no control), or `warn` (allowed only for `budget_refusal`, the SQ-4 exception). A unit test fails when an entry lacks a class, when any entry other than `budget_refusal` is `warn`, or when a key named in a `failure-modes.toml` `switch` is not `closed` (or is not `budget_refusal`). Existing keys are classed `default` (home, region, crypto provider, inference mode, audit rotation) or `closed` (`door_bind`: absent, the door takes the loopback default).

**List values** are TOML arrays; an element containing `,` is refused at load (the environment form splits on commas, `enterprise_identity.rs:2185-2192`), then the array is joined with `,`. **Tables** carry no environment name and apply to `maos serve` only.

| Key | Env name | Absent class | Lands in |
|---|---|---|---|
| `budget_policy_file` (path) | `MAOS_BUDGET_POLICY_FILE` | `closed`: no policy, so no Spirit has a budget entry | A0 (existing behaviour) |
| `sso_issuers` (list), `sso_audience` | `MAOS_SSO_ISSUERS`, `MAOS_SSO_AUDIENCE` | `closed`: required whenever any `sso_*` key is set | A0 |
| `sso_jwks_file` (path) **or** `sso_discovery_issuer` | `MAOS_SSO_JWKS` (inline JWKS JSON), `MAOS_SSO_DISCOVERY_ISSUER` | `closed`: exactly one when SSO is on; both set refuses boot (existing rule). The Host file names a JWKS **file**; load reads it (64 KiB bound, must parse as JSON) and places its JSON in `MAOS_SSO_JWKS`, which `from_static_jwks` parses (`enterprise_identity.rs:2193-2195`); a set `MAOS_SSO_JWKS` still wins | A0 |
| `sso_algs` (list) | `MAOS_SSO_ALGS` | `default(RS256,ES256)` | A0 |
| `sso_jwks_ttl_secs`, `sso_jwks_min_refresh_secs` | `MAOS_SSO_JWKS_TTL_SECS`, `MAOS_SSO_JWKS_MIN_REFRESH_SECS` | `default(existing values)`; discovery only | A0 |
| `budget_refusal` (`warn` or `refuse`) | `MAOS_BUDGET_REFUSAL` | **`warn` in v1.2.0**; `closed` (refuse) from the release after | A2 |
| `outbound_private` (list of `"<class>=<url>"`) | `MAOS_OUTBOUND_PRIVATE` | `closed`: no private or loopback endpoint in any class | A1 |
| `publisher_pins_file` (path) | `MAOS_PUBLISHER_PINS_FILE` | `closed`: every installed Spirit refused | A3 |
| `[host.remote_door]` table (`bind`, `tls_cert`, `tls_key`, `[host.remote_door.limits]` `connections`, `handshake_secs`, `request_secs`) | none (table) | `closed`: no off-host listener | A5 |

- **SSO modes:** no `sso_*` key set means SSO disabled (assertions refused; the off-host door cannot bind; the loopback door keeps its single-bearer principal). Static mode is `sso_jwks_file` with issuers and audience; discovery mode is `sso_discovery_issuer` with issuers and audience. Any other combination refuses boot, as the verifier does today.
- **Budget file folds in by reference, not inline.** The policy stays a JSON file read through `read_installer_file`: its protection (root-owned in a release build) is what stops a writer of the Host file or data root from raising limits, and its price book identity is pinned per window. Inlining it would drop that protection or force the Host file under it. `maos run` reaches it through the same environment name.
- **Failure mode:** an invalid value, an unknown key, a configured table on a build that cannot serve it, or a set-but-empty path refuses boot with a typed `host_config_*` code, exit 78, before any store opens (ADR-071 §4).
- **Proof:** `crates/maos-bin/tests/host_config_22_1.rs` extended per key (round trip to the environment name, absent behaviour, a bad value refused); for SSO, the **effective verifier configuration** (not just the overlay) in disabled, static, discovery and invalid combinations, and an issuer containing a comma refused; the absent-class unit test; `check-env-contract` registers each new name. Each key is an ADR-071 amendment in the story that adds it.

### C-3 — Outbound on every path (area A1, hole 1)

- **One policy point, two shapes.** Every connection the Host process opens is decided by `maos_domain::outbound`: HTTP requests through `PolicedIo`, raw streams through `VettedAddrs`.
- **Endpoint classes:** `provider`, `registry`, `mcp`, `kms`, `push`, `otlp`, `a2a`, `oidc`, `siem`, `cohort`, `worker_egress`. One class's declaration never admits another class's request.
- **Declarations:** an `outbound_private` entry admits private and loopback answers for exactly that declared scheme, host and port within its class. Plain `http` is admitted only for a **literal** loopback address (`127.0.0.1`, `[::1]`); `localhost` is a name and is resolved and vetted like any name, so a declaration for a local server is written with the literal (the Ollama default constant becomes `http://127.0.0.1:11434`). A mixed public and private answer is refused unless the endpoint is declared. Existing per-endpoint flags (`MAOS_MCP_<S>_ALLOW_PRIVATE`, `MAOS_OTLP_ALLOW_PRIVATE`, `MAOS_KMS_ALLOW_PRIVATE`, `[host.a2a] outbound_allow_private`, the SIEM opt-in, the registry's development loopback opt-in) keep their exact current meaning and are folded into the same declaration set for their one configured endpoint; either source admits, neither narrows the other. Undeclared requests get the strict policy: public HTTPS only.
- **Worker egress:** a host grant **authorizes** a destination; it does not admit private addresses. Today every answer for a granted name must be public (`proxy.rs:1202-1217`), and that stays. The proxy's literal-loopback HTTP admission (`proxy.rs:1182-1200`) is a code exemption, so it becomes a `worker_egress=http://127.0.0.1:<port>` declaration; a granted destination that resolves privately needs both its grant and a declaration.
- **HTTP factory:** `crates/maos-bin/src/outbound_io.rs` is the only place an inner adapter (`IoSubsystemAdapter`, `TimedHttp`) is constructed. `outbound_io::for_class(class, &declarations, resolver) -> PolicedPort` returns `maos_domain::outbound::PolicedPort`, a type whose only constructor wraps a `PolicedIo`. Every consumer constructor (provider drivers, MCP transports, registry, KMS, push, OTel, A2A, OAuth, OIDC clients) takes `PolicedPort` instead of `Arc<dyn IoSubsystemPort>`, so a raw adapter cannot be passed to one: the type system enforces it, and the gate guards the factory file. Providers and MCP (Researcher and Butler) use the kernel adapter as inner; registry, KMS, push, OTel, A2A, OAuth and OIDC use `TimedHttp`. Existing construction sites (`main.rs:2509`, `a2a_outbound.rs`, `mcp_oauth.rs`, `otel_wiring.rs`, `butler_lanes.rs`, `enterprise_identity.rs` for OIDC and KMS) move to the factory. The registry's own connector (`http.rs:295`) is removed and its client takes the factory's `registry` port. A provider endpoint the policy cannot admit is not registered; boot journals `provider_endpoint_undeclared`.
- **Raw-stream connector:** `maos_domain::outbound::VettedAddrs` is a newtype only vetting functions construct (from `vet_host_port` for a class and its declarations). It exposes no addresses; it connects: `VettedAddrs::connect_std(deadline) -> io::Result<std::net::TcpStream>` and, behind a new optional `tokio` feature of `maos-domain`, `VettedAddrs::connect_tokio(deadline)`. These two methods are the only raw connect calls outside the inner adapters, listeners and operator tools. Worker egress upstream (`upstream.rs:80-95`), the SIEM sink (`tls_sink.rs:329-342`) and cohort TCP (`transport.rs:1078`, which keeps its pinned, cancellable future through `connect_tokio`) use them; cohort peers are vetted in class `cohort`, so a private peer needs a declaration.
- **`OutboundPolicy` change:** gains the endpoint-scoped private allowance beside today's class-wide one.
- **Port rule:** no new required method on `IoSubsystemPort`; the kernel adapter implements that trait, so a required method would be a kernel edit. A needed operation is a default method or lives on `TimedHttp`.
- **Lanes (operator, 2026-12-18).** A1 is two lanes in order:
  - **A1a, HTTP:** `PolicedPort`, the endpoint-scoped allowance, `outbound_private`, `outbound_io.rs`, every HTTP consumer constructor (providers, registry, MCP, KMS, push, OTel, A2A, OAuth, OIDC), `outbound_io::configured_endpoints` for the upgrade report (C-7), and the gate with its allow-list. The raw-stream sites A1b replaces are listed with kind `pending_connector`; the gate accepts that kind only while hole 1 is `open` in `failure-modes.toml`.
  - **A1b, raw streams:** `VettedAddrs` and the `tokio` feature, the Worker egress upstream and its literal-loopback declaration, the SIEM sink and cohort TCP. It removes every `pending_connector` entry, adds `claim.hole1.outbound`, and closes hole 1.
- **Gate** `cargo xtask check-outbound-sites` parses production sources (`crates/*/src`, `spirits/*/src`; `#[cfg(test)]` items, `tests/`, `benches/`, `examples/` excluded) with `syn`, resolving each file's `use` aliases, and finds every call resolving to a network API: `std::net::TcpStream::connect*`, `tokio::net::TcpStream::connect`, `tokio::net::TcpSocket`, `socket2` connects, `ureq` agent and request constructors, `tokio_postgres::connect`, `rustls::ClientConnection::new`, `reqwest`, `hyper_util` client builders, `IoSubsystemAdapter::new`, `TimedHttp::new` or `default`, and `TcpListener::bind`. Each finding must match an entry in `xtask/outbound-sites.toml` by **file, enclosing function path and API** (no counts, so substituting one site for another in the same file fails). Entry kinds: `adapter` (inside the two inner adapters), `adapter_factory` (`outbound_io.rs` only), `vetted_connector` (only the two `VettedAddrs` connect methods in `maos-domain/src/outbound.rs`), `listener`, `operator_tool` (`maosctl`'s door client and Postgres migration; not opened by `maos serve` or `maos run`), `pending_connector` (a raw-stream site A1b replaces; accepted only while hole 1 is `open`). A second rule lists the crates allowed to depend on network client crates (`ureq`, `reqwest`, `hyper-util` client, `tokio-postgres`, `socket2`); a new such dependency elsewhere fails. Stale entries fail.
- **Failure mode:** unresolvable, mixed-answer, unbound or undeclared private requests are refused with the existing `outbound_*` codes (closed); the gate fails on any unlisted finding.
- **Proof (hole 1 witness).** Component tests per class, each with a fixture resolver answering a public name with a private address, through the class's real consumer:

| Class | Consumer exercised | Refused undeclared | Admitted when declared |
|---|---|---|---|
| provider | Anthropic driver; Ollama driver at `127.0.0.1` | yes | Ollama |
| registry | registry client | yes | yes |
| mcp | Researcher transport; Butler client | yes | yes |
| kms, push, otlp, a2a, oidc | their clients through the factory | yes | one each |
| siem, cohort, worker_egress | their connectors through `VettedAddrs` | yes | yes |

Plus: a declaration for one class does not admit another class; a mixed answer is refused; a granted Worker destination resolving privately without a declaration is refused; gate fixture plants for an unlisted `TcpStream::connect`, an aliased import (`use std::net::TcpStream as T; T::connect`), a same-file substitution into a different function, a raw `TcpStream::connect` added beside a `VettedAddrs` use in a connector crate, and a new `ureq` dependency in another crate; a compile-fail test that a raw adapter cannot be passed where `PolicedPort` is required; the CI gate run and a real-tree plant at close.
- **Hold rows:** 23-0.b and 23-0b.a are rewritten to say every Host connection is vetted and bound. **Boundaries carried forward:** the classifier's /16 documentation-block disagreement (unchanged); no positive trusted-issuer HTTPS round trip through the bound path is proven (23-0b.a's existing limit; row 23-2.b); `maosctl`'s operator-tool connections are outside the Host claim.

### C-4 — Budget precondition, warning, zero budget and Worker enforcement (area A2, hole 3)

**Budget subject.** Native, WASM, installed, first-party and `maos run` Spirits: the admitted Spirit id (`gated.spirit_id`). CLI Workers: the schema-2 `[cli_wrapper] class_name`, known at `worker_spawn.rs:1071` **before** `supervision.bind` loads and starts anything; a schema-1 Worker manifest has no stable identity and is unbudgeted. The money controls never read the manifest `[budget]` section.

**Start precondition.** One function `budget_standing(subject) -> Budgeted | Unbudgeted | Refused` over the loaded policy (or none) and the `budget_refusal` switch, called as an early gate by `admit_inner` and by `run_cli_wrapper_manifest` before `supervision.bind`.

| Policy entry | Switch | Outcome |
|---|---|---|
| Present (any limit, zero included) | either | Starts; metered |
| Absent | `refuse` | Not started: `budget_absent`, logged through the existing structural-rejection path |
| Absent | `warn` (v1.2.0 default) | Starts unmetered; one log row `budget.<subject>:unbudgeted` and one stderr line naming the subject and the switch |

**Guard follows the switch.** `BudgetControl::admit`'s unbudgeted branch (`budget_control.rs:220-222`) returns `Ok(None)` only under `warn`; under `refuse` it refuses `budget_absent`. Under `warn` with no policy file there is no controller, as today.

**Zero budget.** The policy accepts `limit_micro_usd = 0` (`budget_policy.rs:156` becomes `0..=MAX_LIMIT`). The guard checks the **configured** limit in the loaded policy before touching the ledger: zero refuses `budget_zero` with no reservation and no window row. Zero-limit subjects are never seeded or ticked. A policy change takes effect at the next boot, as every policy change does today. Raising a zero limit is a policy edit (a zero budget opens no halt to override). **Same-window reactivation:** a window row, once seeded, keeps its limit and spend (the ledger's existing rule, `budget_ledger.rs:110-137`); so positive, then zero, then a different positive in one month resumes under the first recorded limit and spend, and the new configured limit applies from the next window, or now through the existing override. A subject first seeded after it was zero seeds at its configured limit.

**Worker enforcement at the egress proxy (SQ-5).**

- **Binding:** `WorkerMeter` is created with the Worker's budget subject (bound by the daemon at admission, never by the request or reply) and its PID.
- **Request liability before forwarding.** For a POST to a daemon-bound provider destination whose subject is budgeted, the proxy buffers the request body (at most `MAX_BUFFERED`, 4 MiB; larger is refused `budget_liability`) and passes it to `begin`. Then:
  - The request's top-level `model` must equal the daemon-bound model for that destination, else `budget_model_unbound`.
  - The body length must not exceed the price's `max_input_tokens`, else `budget_liability` (a token is at least one byte, as in the router).
  - The output cap is the request's own field for its route (`max_tokens` for Anthropic messages; `max_completion_tokens` or `max_tokens` for chat; `max_output_tokens` for responses), because that is the cap the provider receives and enforces. A request without one is reserved at its price row's `max_output_tokens` (operator, 2026-12-18); a request without one whose price row has no `max_output_tokens` is refused `budget_liability`. The proxy never rewrites a Worker's request.
  - **Price row field:** the budget policy's price row gains optional `max_output_tokens` (positive, the same bound as `max_input_tokens`): the operator's pinned ceiling on what one attempt of that model may be billed for in output. The router never reads it (its requests always carry `max_tokens`).
  - A chat request asking for more than one completion (`n` above 1) is refused `budget_liability`; the formula prices one.
  - The liability is `price(max_input_tokens, output cap)`, where the output cap is the request's own or, when absent, the row's `max_output_tokens`. Above `M` is refused `budget_liability`, exactly as the router refuses.
- **Unknown routes:** any other POST to a bound provider (today an `Unmetered` unknown, `egress_usage.rs:350-358`) is refused `budget_route_unpriced` for a budgeted subject; `count_tokens` stays free. Unbudgeted subjects under `warn` keep today's behaviour.
- **Reservation handle.** `begin` returns `Result<BeginOutcome, JournalError>` with `BeginOutcome::{Metered(observer), Unmetered, Refused(code)}`, replacing `io::Result<Option<…>>`. The meter mints the attempt id (as today) and passes it to `BudgetControl::reserve_egress(id, subject, pid, provider, model, liability)`, which applies the same window, halt, fence, epoch, admissions and outstanding checks as `admit` and writes `budget_reserve`. Then the meter writes `egress_attempt_pending(id)`.
  - If that write fails, the meter releases the reservation (`budget_not_dispatched`) and returns `Err(JournalError)`: 502, as today.
  - `Refused(code)` makes the proxy answer HTTP 503 with the code as the body; no upstream byte is written.
  - **Release only before the first request byte.** `StreamEnd` gains `NotSent` (no request byte written), which releases the reservation as not dispatched. `NotDelivered` (today used for any failure in the send-and-read chain, `proxy.rs:947-964`) now means "possibly delivered" and settles as a typed unknown, so the reservation stays charged.
  - Settlement on stream end prices observed usage (`settle_egress`). A typed unknown, a crash or an interrupted stream leaves the reservation charged (the existing never-refund rule).
- **One debit owner per attempt.** A router attempt is debited only by `GuardedProvider`; a Worker attempt only by `WorkerMeter`. A Worker's provider HTTP leaves through its proxy and never enters the router; a native call leaves through `PolicedIo` and never enters a proxy. The reservation id equals the egress attempt id. `egress_usage.rs:11-12` is rewritten to say so.

**Failure mode:** closed when switched on: an unreadable ledger, an unknown subject, an unpriced model or route, an unbound model or an unbounded liability refuses. Under v1.2.0's `warn` default an unbudgeted subject runs unmetered: an operator-ruled exception recorded in its control row's `switch`, and as a claim boundary.

**Proof (hole 3 witness):**
- **Refusal on:** a Spirit with no entry does not start on each start path (topology, `maos run`, installed boot, CLI Worker before bind).
- **Refusal off:** it starts and the `unbudgeted` row is written.
- **Name clash:** a manifest with a `[budget]` section and no policy entry is still unbudgeted.
- **Worker identity:** two Workers with different `class_name`s launched in reversed order charge their own subjects.
- **Zero budget:** a router attempt and a Worker attempt are refused `budget_zero` with no `budget_attempt` row; a positive-to-zero edit refuses after restart despite a seeded window; a zero-to-positive edit admits after restart; positive, zero, then a different positive in one window resumes under the first recorded limit and spend.
- **Worker over budget:** after a breach tick a Worker provider call is refused at the proxy with no upstream byte.
- **Worker request shape:** a substituted model, an oversized body, a missing output cap on a price row without `max_output_tokens`, `n` above 1, a liability above `M`, and an unknown paid route are each refused before forwarding.
- **Missing cap, ceiling pinned:** a request with no output cap on a price row with `max_output_tokens` is forwarded unchanged, its `budget_reserve` liability equals `price(max_input_tokens, max_output_tokens)`, and settlement refunds the difference to observed usage.
- **Handle failures:** a failed pending write and a dispatch declined before the first request byte each leave no charged reservation; a failure after the request was sent leaves the reservation charged.
- **No double charge:** one Worker call yields exactly one `budget_attempt` row and one cost frame with the same id; one native call yields one `budget_attempt` row and no cost frame.
- **Default pinned:** a test pins v1.2.0's default `warn`; the release after v1.2.0 changes that test deliberately.

**Claim boundary opened** (new `RELEASE-HOLDS.md` row): with v1.2.0's default `warn`, a Host may run unbudgeted Spirits, each logged; hole 3's closure is witnessed with the refusal switched on. Enforcement trusts the provider to honour the output cap it was sent, the same trust the router places in `max_tokens`. For a Worker request sent with no output cap, the bound is as true as the operator's pinned `max_output_tokens`: the provider applies its own default limit, and a pin below that limit lets one attempt settle above its reservation (as a `max_input_tokens` pin below the model's real context does today).

### C-5 — Shared TLS listener and the off-host door face (area A5, wave 2, hole 2)

- **`crates/maos-bin/src/tls_listener.rs`** (feature `online-adapters`), built once here:
  - **One endpoint**, `TlsEndpoint`: config `{ bind, tls_cert, tls_key, connections, handshake_secs, request_secs }`; PEM loading shared with the A2A listener (moved from `a2a_listener.rs:514-526`); a `rustls::ServerConfig` with the ring provider, TLS 1.3 and 1.2, ALPN `http/1.1` and **no client authentication**; a connection-permit pool; the audience registry.
  - **Two drivers** over that endpoint:
    - **Sync driver:** std threads, rustls `StreamOwned` over `std::net::TcpStream`. It yields a `TlsConn` that implements `Read + Write` plus `set_read_timeout`, `set_write_timeout` and `shutdown` on the underlying socket. The door uses it.
    - **Async driver:** tokio and `tokio-rustls`, the `A2aServer::serve` pattern. It yields `tokio_rustls::server::TlsStream<TcpStream>`. E39's MCP face uses it; A5 proves it with a fixture face.
  - **Deadlines:** both drivers enforce `handshake_secs` before the face sees the stream. From handshake completion, the connection has one absolute deadline, `request_secs`, carried through every read and write (each socket timeout is set to the time remaining); at the deadline the face drops the connection, whatever progress the client is making, and the permit is released on drop.
  - **Certificates** load at start; rotation is a restart, as for the A2A listener today.
- **Audience rule:** every face declares an audience; boot refuses two faces (off-host door, A2A, E39's MCP face) with equal audiences, extending ADR-071's A2A rule.
- **Door face:**
  - The door's request handler becomes generic over a `DoorStream` trait (`Read + Write` plus the timeout and shutdown calls) implemented for `TcpStream` and `TlsConn`, so its existing per-read timeouts, bounded drain and shutdown apply unchanged. It takes an admission mode: `LoopbackBearer(token)` (today's behaviour, bearer checked in `read_head`) or `RemoteAssertion`.
  - Under `RemoteAssertion` the assertion is the only credential. No assertion answers 401 `operator_assertion_required`; an `Authorization` header answers 400 `operator_bearer_offhost`, so the shared door secret never travels off-host.
  - Verification uses the same `OperatorAdmission` path with SSO required. The principal drives the same per-verb Cedar decision before submit. An unavailable verifier answers 503. The audience is `sso_audience`.
- **Bind rule:** `[host.remote_door]` without SSO configured refuses boot `host_config_remote_door_sso`; on a build without online adapters, `remote_door_unsupported_build`; absent table, no listener. The loopback door and its refusal at `maos-control/src/lib.rs:1122-1125` are unchanged. `maos run` has no off-host door (tables are `serve`-only).
- **Client:** `maosctl` accepts an `https://` endpoint with `MAOS_OPERATOR_CA_FILE` (required; absent refuses) and a required assertion, and sends no bearer to an `https` endpoint. That connect is the `operator_tool` entry for the door client.
- **ADR-062 amendment** "Amendment — Epic 35, off-host operator face": two faces, one route table; off-host is TLS plus assertion only, binds only with SSO configured, never accepts the bearer; mutual TLS stays a later additive layer (AD-4).
- **Failure mode:** closed: no SSO, no bind; verifier down, 503; missing, bad or expired assertion, 401; an incomplete request is dropped at `request_secs`.
- **Proof (hole 2 witness):** an integration test through the configured listener and a real TLS client:
  - **Passes:** a trusted certificate and a valid assertion with no bearer gets a Cedar decision keyed on its principal.
  - **Refused:** a plaintext connection fails the handshake; the client refuses an untrusted server certificate; a missing assertion gets 401; an `Authorization` header gets 400; an expired assertion gets 401; a verifier outage gets 503.
  - **Deadlines:** an idle incomplete request and a slow-drip request that keeps making partial progress are each dropped at the absolute `request_secs` deadline with their permits freed, and the next valid request succeeds.
  - **Boot:** `[host.remote_door]` without SSO refuses boot with the typed code, and duplicate audiences refuse boot.
  - **Async driver:** a fixture face shows the handshake timeout and the connection cap.
  - **Review:** trust-boundary path, one other-family review (C8).
- **Hold rows:** B1 closes with 24.1's principal and this face; B2's successor is this face; 23-2.a is rewritten. **Boundary that stays:** an assertion is a bearer credential until its `exp`; sender binding (mutual TLS or DPoP) is the later layer.

### C-6 — Publisher-pin contract (area A3, hole 4; consumed by E38 and E41)

- **Location and protection:** an operator-authored JSON file named by `publisher_pins_file`, read once at boot through `operator_trust::read_installer_file` (root-owned in a release build, trusted ancestors, no symlink, 256 KiB bound). Anchored to file ownership, not a signature (AD-22).
- **Schema** `version: 1`, `pins: [{ kind, name, keys: [{ algorithm, public_key }] }]`. `kind` is `spirit` now; E38 and E41 add kinds such as `skill` and `tool` additively. `algorithm` is `ed25519` now and names the AD-2 algorithm, so E37's set extends it. Several keys per entry allow rotation. Unknown fields are refused.
- **Port in `maos-domain`** (`maos_domain::publisher_trust`), so admission code outside `maos-bin` (E41's) can depend on it: `PinKind`, `PublisherKey { algorithm, public_key }`, `PinRefusal::{Unanchored, Mismatch}`, and `trait PublisherTrustPort { fn keys(&self, kind, name) -> Result<&[PublisherKey], PinRefusal>; fn check(&self, kind, name, key: &PublisherKey) -> Result<(), PinRefusal>; }`. `maos-bin/src/publisher_trust.rs` implements it from the file. A verifier that holds an AD-2 signature with a `key_id` looks up its candidates with `keys` and matches the key id E36 derives from each `public_key`, then calls `check` with the key that verified. A two-key rotation fixture under `crates/maos-bin/tests/fixtures/publisher-pins/` is published for E41 to reuse.
- **Boot:** `check_pin` (`installed_spirits.rs:305-336`) becomes the anchored check only: no anchor refuses `installed_publisher_unanchored`; a key not in the entry refuses `installed_publisher_mismatch`. The registry-root ledger keeps its install-time role (one publisher and per-version digests, publisher change refused at install) and is no longer read at boot. Rotation is: add the new key to the anchored entry, `release_installed_pin` (existing), reinstall. A configured but unprotected, unreadable or invalid file refuses boot (`publisher_pins_unprotected`, `publisher_pins_invalid`), as the budget policy does.
- **Who writes it:** the operator, as root. `maos registry install` prints the pin entry for the installed package's publisher key and writes nothing outside the registry root; E44's setup writes it for the Spirits it installs.
- **Failure mode:** closed: unreadable, unprotected or absent anchors refuse the Spirit or the boot.
- **Proof (hole 4 witness):**
  - **Both rewritten:** a package re-signed by another key **and** a rewritten `installed-pins.json` in the registry root are refused at boot `installed_publisher_mismatch`.
  - **Refused:** a Spirit with no anchor is refused `installed_publisher_unanchored`; a group-writable pins file refuses boot.
  - **Admitted:** the pinned key boots; after rotation the second anchored key boots.
- **Hold rows:** 17 and 22-9.f close. **Boundary that stays:** a writer with root or installer authority, and a debug build (which trusts the invoking uid).

### C-7 — Shared launch preflight (area A4, hole 5)

- **Launch** means: the boot of the Host its host file describes. The preflight answers whether that boot would run the package.
- **One gate list**, `crates/maos-bin/src/launch_preflight.rs`. It is evaluated over the inputs boot reads: the host file, the data root read-only (registry, pins, archive, quarantine holds, recorded yank outcomes, revocations), the build's provider catalog and the runner's engine configuration. Installed boot calls it for each installed member, and `admit_inner`'s early gates call the same gate functions for the other start paths. **Preflight evaluates the whole cast in boot order**, as boot does, so a member that fails its own gates is not counted as loaded when a later member's consent recipients are checked (boot resolves recipients through the scheduler, `admission.rs:1620-1624`); a `--package` not in the cast is evaluated last. Order within one member:
  1. `verify_installed_launch` (signature, compliance envelope against the Host's endpoint and crypto provider, held component, promotion evidence).
  2. Anchored publisher pin (C-6).
  3. `gate_manifest`.
  4. Provider pins against the Host's catalog.
  5. Declared skills.
  6. Consent recipients, against the members already accepted or held earlier in boot order.
  7. Promotion-bus availability.
  8. Archived-predecessor migrator.
  9. Model provenance under the Host's policy.
  10. Budget standing (C-4).
  11. Yank disposition: `warn` adds the warning `yanked`; `auto-revoke` or a revoked identity refuses; `quarantine` or an active hold sets the hold flag.
  12. Runner compile.
- **Disposition:** `{ outcome: accepted | held | refused, code, warnings, failures }`. Any refusal, including a failed compile, gives `refused` with the first refusal as `code`; otherwise the hold flag gives `held` (boot loads the component under its quarantine hold) with the hold reason as `code`; otherwise `accepted` (boot loads and runs it). `failures` lists every failing gate.
- **Shared builders:** the boot provider catalog (`main.rs:20322-20364`) moves into the library so `serve` and preflight build it the same way. `maos_wasm_host` exposes `compile_check(bytes, &EngineConfig)` over the runner's engine configuration and its `Component::new` call.
- **Upgrade report (operator, 2026-12-18; E35-Q1).** `maos preflight --config <host.toml> --upgrade` runs the new binary read-only against the running Host's data root, before the operator switches binaries, and reports every closing E35 brings that would bite at boot or first use:
  - **Cast:** the disposition of every installed member in boot order (the list above), so an unanchored pin shows as `installed_publisher_unanchored`.
  - **Endpoints:** every endpoint boot would build a client or connector for, from `outbound_io::configured_endpoints` (code defaults such as Ollama's included; cohort peers from the signed manifest; Worker grants of cast Workers), resolved and classified now. An undeclared private or loopback answer is a failure with its `outbound_*` code and the exact `outbound_private` line that admits it.
  - **Worker price rows:** each budgeted Worker subject's bound model whose price row has no `max_output_tokens` is a warning `budget_output_cap_unbounded`: its requests without an output cap will be refused.
  - **Budget standing:** every unbudgeted subject is a warning, so the operator sees what the release after v1.2.0 refuses.
  - The report exits nonzero when any member is refused or any endpoint fails. Name resolution can change between the report and boot; boot's own decision stays authoritative.
  - **Release rule:** v1.2.0 does not ship A1's or A3's refusals without this report; release notes and E44's setup name the command.
- **`maos preflight --config <host.toml> (--installed <name> | --package <signed package>)`**. `--package` installs into a scratch registry root seeded read-only from the Host's registry state (yank records, holds, revocations, promotion records), through the registry's own offline install, then evaluates the list. `maos-spirit validate --host <host.toml> --package <signed package>` runs `maos preflight` from the same installation and relays its JSON. Without `--host`, validate behaves as today and prints that it does not guarantee launch. `--host` refuses an unsigned manifest and artifact pair, because the publisher pin is a launch gate.
- **Failure mode:** closed: a gate that cannot evaluate (unreadable catalog, holds, yank records or engine) refuses with its code.
- **Proof (hole 5 witness):** a parity test over a corpus of signed packages, comparing `(outcome, code, warnings)` from `maos preflight` with the installed boot's disposition, and the runner's result for the compile case, on the same host file. Cases:
  - **Accepted:** an accepted package that boots and runs.
  - **Refused, one per gate:** provider-pin mismatch, unpinned provider, stale provenance, missing migrator, unanchored pin, unbudgeted with refusal on, revoked, and a component that passes `wasmparser` but fails `Component::new`.
  - **Yank:** a recorded `warn` yank (accepted with warning) and an active quarantine (`held`).
  - **Two failures at once:** a package failing two gates gets the same first code from both, and the full `failures` list from preflight; a quarantined package whose component fails to compile is `refused`, not `held`.
  - **Cast order:** a member whose consent recipient fails its own gates gets the same verdict from preflight and boot.
  - `validate_parity_22_7` stays as the offline-mode test.
  - **Upgrade report:** a Host fixture with an undeclared Ollama default, an unanchored installed Spirit and a Worker price row without `max_output_tokens` gets each finding with its code and fix line; after the fixes, the report is clean and boot accepts the same cast.
- **Hold row:** K5 closes for `--host`. **Boundaries that stay:** validate without `--host`; a yank the Host has not yet observed (both launch and preflight read the Host's recorded state); Spirits loaded later through `maosctl load` are outside "launch".

### C-8 — Claim legs in `maos verify --offline` (each hole's area)

Each area that closes a hole adds one local-exercise leg to `verify_exercises::SPECS` that re-derives its witness in process, offline, through the production builders (not hand-built fixtures of the control):

| Leg | Re-derives |
|---|---|
| `claim.hole1.outbound` | `outbound_io::for_class` for each HTTP class and `VettedAddrs` vetting for each stream class refuse a private answer from a fixture resolver |
| `claim.hole2.operator` | the off-host endpoint without SSO refuses to bind; a TLS request with a bearer and no assertion is refused |
| `claim.hole3.metering` | `budget_standing` refuses with the switch on; the guard refuses a zero budget; `WorkerMeter::begin` refuses an over-budget Worker attempt on a scratch ledger |
| `claim.hole4.publisher_pin` | the anchored check refuses a scratch registry root with both package and ledger rewritten |
| `claim.hole5.launch_parity` | preflight and the boot path agree on an accepted fixture and a refused one |

- **Spec change:** the `SPECS` producer gains a read-only view of the effective Host settings, resolved the way boot resolves them, so the hole-3 leg reports the Host's actual switch.
- **Hole-3 verdict:** `PASS` means the refusal mechanism was re-derived switched on. Under `warn`, the leg's evidence starts with "this Host does not refuse unbudgeted Spirits (budget_refusal = warn, the v1.2.0 default)", so a passing leg never reads as active protection.
- **Linkage:** a closed hole names its leg, and the C-1 check fails if the leg is not in `SPECS`. Holes 6 and 7 get legs from E43.

### C-9 — Epic exit verification

- **Hermetic journey** `crates/maos-journey-test/tests/claims_hold_35.rs` (real processes, one home, loopback fixtures, prebuilt binaries, as `interop_session_23` does). Wave 1:
  - a Spirit's provider call to an undeclared private endpoint is refused;
  - with `budget_refusal = "refuse"`, an unbudgeted Spirit does not start, and a Worker's over-budget call is refused at its proxy;
  - a pinned installed Spirit boots, and a rewritten package plus ledger is refused;
  - `maos-spirit validate --host` agrees with boot.

  A5 extends it with an assertion-authenticated off-host `maosctl` call over TLS.
- **Report:** the journey runs `maos verify --offline` and asserts the closed-hole legs in the report equal the `closed` holes in `failure-modes.toml`, and that the hole-3 leg reports the switch state. At E35's exit the table shows holes 1 to 3 closed for Passable and 1 to 5 for Good; holes 6 and 7 close only through E43's own rows and legs, which the same equality then covers.
- **Feature shapes compile:** air-gap with no defaults; no defaults; `network`; no defaults with `network,wasm-host`; default (the Epic 29 matrix, `_bmad-output/initiative-maos/tickets/epic-29-residual-closure/epic-29-residual-closure-retrospective.md:19`).
- **Compatibility (C6):** `ABI_VERSION` stays 1 (`crates/maos-spirit-abi/src/lib.rs:134`); the `abi-baseline` snapshot is unchanged; an audit bundle issued by v1.1 still verifies (the existing `audit.bundle` leg over a committed fixture).
- **Per story (C4):** each story names the OKR-1 hole or invariant it moves, edits its `failure-modes.toml` rows and `RELEASE-HOLDS.md` rows in the same change (C2, C3), and records its kernel tokei delta (0 forecast).

## Data schema and migrations

No SQLite table or column is added or changed. Worker reservations reuse `budget_attempt` (`budget_ledger.rs:184-251`) under the meter's attempt id.

| Artifact | Change | Compatibility |
|---|---|---|
| `docs/controls/failure-modes.toml` | New, `maos.failure-modes.v1` (C-1) | Repository file; read by xtask only |
| `xtask/outbound-sites.toml` | New, `maos.outbound-sites.v1` (C-3) | Repository file |
| Publisher pins file | New operator file, `version: 1` (C-6) | Additive kinds and algorithms; an older binary has no reader |
| Budget policy JSON | `limit_micro_usd` may be 0; price rows gain optional `max_output_tokens`; `version` stays 1 | A v1.1 binary refuses a file holding 0 or the new field (boot refused, closed) |
| Host file | New keys and `[host.remote_door]` (C-2) | A v1.1 binary refuses unknown keys (`host_config_parse`, closed) |
| Log rows and codes | `budget.<subject>:unbudgeted`; refusals `budget_absent`, `budget_zero`, `budget_model_unbound`, `budget_route_unpriced` (with the existing `budget_*` set); `provider_endpoint_undeclared`; `installed_publisher_unanchored`, `publisher_pins_unprotected`, `publisher_pins_invalid`; preflight warning `budget_output_cap_unbounded`; `operator_assertion_required`, `operator_bearer_offhost`; `host_config_remote_door_sso`, `remote_door_unsupported_build` | Ids and codes only, no payload (INV-11) |
| Verify report | New leg ids under `maos.verify-report.v1` | Additive legs |

**Upgrade consequences** (release notes; no warning release, operator ruling E35-Q1; `maos preflight --upgrade` lists each before the switch, C-7):
- An installed Spirit with no anchored pin is refused.
- A provider, registry, MCP or cohort endpoint that resolves to a private or loopback address is refused until declared, including Ollama's code default, which becomes `127.0.0.1` and needs a declaration.
- A budgeted CLI Worker request with no output cap is reserved at its price row's `max_output_tokens`, and refused when the row has none; a request asking for several completions is refused.
- A Worker reaching a literal-loopback HTTP destination needs a `worker_egress` declaration besides its grant.
- With no budget policy, every Spirit starts with a warning row in v1.2.0.

**Rollback:** each area's change is a code revert; no data migrates, so stores stay readable. Operator files written for v1.2.0 make a v1.1 binary refuse to boot rather than run with a weaker setting.

## Component and state flows

**Start path, every Spirit kind** (the subject is the Spirit id, or a Worker's `class_name`, resolved before load).

```mermaid
flowchart TD
  S[Start request: topology, maos run, installed, first-party, CLI Worker before bind] --> G{Policy entry for subject?}
  G -- yes --> OK[Start; metered]
  G -- no --> W{budget_refusal}
  W -- refuse --> R[Refuse budget_absent; rejection row]
  W -- "warn (v1.2.0 default)" --> U[Start unmetered; row budget.subject:unbudgeted]
```

**One budgeted Worker provider attempt at the egress proxy.**

```mermaid
sequenceDiagram
  participant Wk as CLI Worker
  participant Px as Egress proxy
  participant Mt as WorkerMeter (subject bound at admission)
  participant BC as BudgetControl
  participant TL as Transparency Log
  participant Up as Provider
  Wk->>Px: POST to bound provider
  Px->>Up: connect (VettedAddrs)
  Px->>Px: body already buffered (max 4 MiB)
  Px->>Mt: begin(attempt, body)
  Mt->>Mt: route known? model bound? output cap (request, else price max_output_tokens)? n = 1? liability within input ceiling and M?
  alt refused by request shape
    Mt-->>Px: Refused(code)
    Px-->>Wk: 503 code, no upstream byte
  else shape ok
    Mt->>BC: reserve_egress(id, subject, pid, liability)
    alt zero, halted, epoch closed, admissions, outstanding, ledger down
      BC-->>Mt: refusal code
      Mt-->>Px: Refused(code)
      Px-->>Wk: 503 code, no upstream byte
    else reserved
      BC->>TL: budget_reserve(id)
      Mt->>TL: egress_attempt_pending(id)
      alt pending write fails
        Mt->>BC: not_dispatched(id)
        Px-->>Wk: 502
      else declined before the first request byte (NotSent)
        Mt->>BC: not_dispatched(id)
      else forwarded
        Px->>Up: request
        Up-->>Px: reply stream (or failure: NotDelivered, charged)
        Px-->>Wk: reply
        Mt->>BC: settle_egress(id, usage or unknown)
        Mt->>TL: cost frame(id)
      end
    end
  end
```

**One off-host door request.**

```mermaid
sequenceDiagram
  participant C as maosctl (https, CA file, assertion)
  participant L as tls_listener (sync driver)
  participant D as Door handler (RemoteAssertion)
  participant A as OperatorAdmission
  participant P as Cedar PDP
  C->>L: TLS handshake (handshake_secs, permit)
  L->>D: TlsConn (one absolute deadline: handshake + request_secs)
  D->>D: read head; Authorization present? 400 operator_bearer_offhost
  D->>A: verify assertion (SSO required)
  alt missing or invalid
    A-->>C: 401
  else verifier down
    A-->>C: 503
  else principal
    D->>P: per-verb decision (logged)
    P-->>D: permit or deny
    D-->>C: route result
  end
```

### Code contention and lanes

| Shared file | Areas that edit it | What each touches |
|---|---|---|
| `crates/maos-bin/src/main.rs` | A1, A2, A3, A4, A5 | A1: IO wiring `:2509`, providers `:4576-4689`, MCP `:1564-1661,5172,7975`, registry `:3667-3712`, KMS `:2634`; A2: budget `:2575,2750,4110-4135,4846`; A3 and A4: installed boot `:5347`, catalog `:20322-20364` (moves out), `preflight` verb beside the `verify` dispatch; A5: door wiring `:3940-4009,4180-4195` |
| `crates/maos-bin/src/host_config.rs` | A0, A1, A2, A3, A5 | A0: absent-class column, list values, `budget_policy_file`, `sso_*`; then one key or table each |
| `docs/adr/ADR-071-host-configuration-file.md` | A0, A1, A2, A3, A5 | One amendment per key |
| `crates/maos-bin/src/admission.rs` | A2, A3, A4 | A2: budget early gate in `admit_inner` `:1617-1633`; A3: `installed_publisher_unanchored` beside `:436`; A4: gate functions shared with `launch_preflight.rs` |
| `crates/maos-bin/src/budget_control.rs`, `budget_policy.rs` | A2 | Switch branch `:220-222`, configured-zero check, `reserve_egress`, `settle_egress`, tick skips zero subjects; `:156` |
| `crates/maos-bin/src/worker_spawn.rs`, `egress_usage.rs`, `egress.rs`; `crates/maos-egress/src/proxy.rs` | A2 (E38 later) | Worker precondition before bind; meter subject binding; request checks; `BeginOutcome`; `StreamEnd::NotSent`; 503 body |
| `crates/maos-egress/src/proxy.rs` (classification `:1182-1217`), `upstream.rs`; `crates/maos-siem/src/tls_sink.rs`; `crates/maos-a2a-tcp/src/transport.rs` | A1 | `VettedAddrs` connects; Worker literal-loopback rule becomes a declaration |
| `crates/maos-domain/src/outbound.rs`, `Cargo.toml`; `crates/maos-providers`, `maos-mcp`, `maos-registry`, `maos-secrets` constructors | A1 | `VettedAddrs`, `PolicedPort`, endpoint-scoped allowance, optional `tokio` feature; consumer constructors take `PolicedPort` |
| `crates/maos-bin/src/installed_spirits.rs` | A3, A4 | A3: anchored `check_pin`; A4: boot calls the gate list |
| `crates/maos-registry/src` (`client.rs`, `http.rs`, `install.rs`) | A1, A3, A4 | A1: client over the factory, `http.rs` connector removed; A3: install prints the pin entry; A4: scratch install for `--package` |
| `crates/maos-control/src/lib.rs`, `operator_wiring.rs`, `operator_door.rs` | A5 | `DoorStream` and admission mode; remote admission; `operator_door.rs` only if `OperatorCommandPort::authenticate` (`:4225-4239`) needs the mode |
| `crates/maos-bin/src/verify_exercises.rs`, `verify.rs` | A1 to A5 | Producer gains the settings view (first area to land); one leg each |
| `docs/controls/failure-modes.toml`, `RELEASE-HOLDS.md` | A0 to A5 | Own rows only |
| `xtask/src/main.rs`, `.github/workflows/discipline.yml` | A0, A1 | One gate each |

**A1's two lanes in the table above.** A1a: `main.rs` (IO wiring, providers, MCP, registry, KMS), `host_config.rs` and ADR-071 (`outbound_private`), `maos-domain/src/outbound.rs` (`PolicedPort`, allowance), consumer constructors, `maos-registry`, `xtask/src/main.rs` and `discipline.yml`. A1b: `maos-domain/src/outbound.rs` and `Cargo.toml` (`VettedAddrs`, `tokio` feature), `maos-egress` proxy and upstream, `maos-siem`, `maos-a2a-tcp`, `xtask/outbound-sites.toml` (removing `pending_connector`), `verify_exercises.rs` (the hole-1 leg).

**Recommended order.**
- **A0 first and alone.** E36 and E43 unblock on it.
- **Wave 1:** A1a then A1b (outbound), A2 (metering) and A3 (pin) as three lanes, integrating `main.rs` and `host_config.rs` additively, one lane at a time. A1b follows A1a because both edit `outbound.rs` and the allow-list.
- **A4 (validation) after A1a, A2 and A3:** its gate list includes A2's and A3's gates, and its upgrade report reads A1a's `configured_endpoints`.
- **Wave 2:** A5 (door), which builds `tls_listener.rs` before E39 starts.
- **Cross-epic:** E36 and E43 also edit `host_config.rs`, ADR-071 and `failure-modes.toml` (additive rows and keys). E38 later edits `egress_usage.rs` and `worker_spawn.rs` for foreign-agent metering. E43 owns `directed_task.rs`, which E35 does not touch.

## AI and probabilistic boundaries

No model, agent loop, retrieval or judge is added or changed. The only AI-adjacent mechanism is the spend breaker on provider calls (spine AD-5), and it is deterministic: admission, liability, reservation, settlement, halt and refusal never depend on model output. Model-reported usage only settles a reservation, and a typed unknown keeps the reservation charged.

## Invariants and decisions

Local decisions continue above the spine's highest id (AD-15); no sibling `arch-epic` exists yet. Each is checked against OKR-1's bands and the invariants it touches.

### AD-16 — One failure-mode table at a fixed path, held to code by markers and code families
- **Binds:** E35 to E44 (every story that adds or changes a control); E42 completes fault-injection coverage.
- **Prevents:** A control shipping with no declared failure mode; a table that drifts from the code; a hole marked closed with dangling evidence; E36 and E43 waiting on a moving path.
- **Rule:** `docs/controls/failure-modes.toml`, schema `maos.failure-modes.v1` (C-1). Modes are `closed`, `unwitnessed_continue` (witness only) and `open_hole` (tied to an open hole). Enforcement sites carry `// maos-control: <id>`. `cargo xtask check-failure-modes` enforces markers, rows, named tests, rulings, hole references, `SPECS` legs and code families as C-1 lists. Holes are `[[hole]]` rows in the same file.
- **Why:** AD-11 and INV-5. OKR-1 Excellent (every hole held by fault injection) needs this list to count against.

### AD-17 — Every Host setting declares an absent class; one `warn` exception
- **Binds:** E35, E36, E37, E38, E43, E44.
- **Prevents:** A security key whose absence silently opens a control; a second exception added unnoticed; lossy list encoding; per-epic environment variables.
- **Rule:** `HOST_SETTINGS` records each key's environment name and absent class (`closed`, `default(<value>)`, `warn`); a unit test allows `warn` only on `budget_refusal` and requires every key named by a control `switch` to be `closed` or that one key. List elements containing `,` are refused, then joined with `,`. Tables are `serve`-only. The budget policy is referenced by `budget_policy_file` and stays a protected JSON file. SSO folds in as `sso_*` keys over the existing `MAOS_SSO_*` names, with the modes C-2 lists.
- **Why:** AD-15 and the SQ-4 decision. OKR-8 needs one place to configure; `maos run` keeps working through the environment names.

### AD-18 — One policy point; HTTP from one factory, streams through `VettedAddrs`; private only by declaration
- **Binds:** E35 (builds); E37 (witness), E38 (ACP agents), E39, E40 (cloud registry), E44 (writes declarations).
- **Prevents:** Raw IO reaching a consumer; a code-default private endpoint; a new client or connector outside the policy point; one class's declaration opening another.
- **Rule:** Only `outbound_io.rs` constructs inner adapters, and it returns only `PolicedPort` for a class; consumer constructors take `PolicedPort`. Raw connects happen only in `VettedAddrs::connect_std` and `connect_tokio`. A private or loopback endpoint is reachable only through an `outbound_private` entry or an existing per-endpoint flag naming its scheme, host and port; plain HTTP only for literal loopback; a Worker grant authorizes a destination but admits no private address. `xtask/outbound-sites.toml` lists every network-API call by file, enclosing function and API with a kind; `cargo xtask check-outbound-sites` resolves aliases with `syn`, checks the network-crate dependency list, and fails on any unlisted or stale finding. No new required `IoSubsystemPort` method.
- **Why:** AD-3 and INV-2. OKR-1 Passable's outbound hole is closed only while nothing bypasses, which the gate enforces in CI; `maosctl`'s operator-tool connections are named outside the Host claim.

### AD-19 — The budget precondition is one gate on every start path, keyed before load
- **Binds:** E35; E38 (foreign agents and WASM model imports start through the same gate); E44 (writes entries and the switch).
- **Prevents:** A start path that skips the precondition, CLI Workers above all; a Worker budget keyed to a launch-order ordinal; the guard and admission disagreeing about an unbudgeted subject; a zero budget that lets attempts through or is stuck in a seeded window.
- **Rule:** `budget_standing(subject)` runs in `admit_inner` and in `run_cli_wrapper_manifest` before `supervision.bind`. The subject is the Spirit id, or the Worker's schema-2 `class_name`. The guard's unbudgeted branch follows the same switch. A configured zero limit is refused `budget_zero` before any ledger access, and zero subjects are never seeded or ticked. The money controls never read the manifest `[budget]` section.
- **Why:** AD-5 as amended (SQ-4, SQ-5) and INV-5. Hole 3 counts closed with the refusal witnessed switched on (OQ-4).

### AD-20 — One debit owner per attempt; Workers are held at the proxy with a bounded liability
- **Binds:** E35; E38 (container and ACP Workers use the same proxy path).
- **Prevents:** Double charging; Worker spend that is only observed; a Worker call whose cost can exceed its reservation; a refusal indistinguishable from a journal failure; a second price book for enforcement.
- **Rule:** Router attempts are debited by `GuardedProvider` and Worker attempts by `WorkerMeter`. For a budgeted subject, `begin` sees the buffered request and refuses an unknown paid route, a model other than the bound one, a request with `n` above 1, a request without an output cap whose price row has no `max_output_tokens`, or a liability above the input ceiling or `M`; a request without an output cap is otherwise priced at the row's `max_output_tokens`; the proxy never rewrites the request. The meter mints the id, `reserve_egress` reserves the computed liability from the budget policy's price book, and `begin` returns `Result<BeginOutcome, JournalError>`. A refusal is HTTP 503 with its code; a journal failure is 502. A reservation is released only on a failed pending write or `NotSent`; anything after the first request byte settles on observed usage or stays charged.
- **Why:** SQ-5 decision and INV-5. Reserving the same bounded liability the router reserves keeps the excess bound `(C + K) × M` true for every attempt.

### AD-21 — One TLS endpoint with sync and async drivers; the off-host door is an assertion-only face
- **Binds:** E35 (builds `tls_listener.rs`, both drivers and the door face); E39 (MCP face on the async driver); E42 (stop reaches the door).
- **Prevents:** A second TLS listener design; lost request deadlines across an I/O bridge; the door bearer travelling off-host; an off-host bind without SSO; faces sharing an audience.
- **Rule:** `tls_listener` (C-5) owns config, certificates, server config, permits, handshake deadline and audiences; the sync driver yields `TlsConn` with socket timeouts, the async driver yields a `tokio-rustls` stream. Each connection has one absolute deadline, handshake completion plus `request_secs`, enforced by the face across all reads and writes. The door handler is generic over `DoorStream`; its `RemoteAssertion` mode accepts only a valid operator assertion, refuses an `Authorization` header, uses the same routes and per-verb Cedar, and binds only when SSO is configured. The loopback door is unchanged.
- **Why:** AD-4 and INV-5; OKR-1 Passable's operator hole closes. E44's default (no `[host.remote_door]`) stays loopback-only, so setup gains no step.

### AD-22 — The publisher pin is anchored to installer file ownership, behind a domain port
- **Binds:** E35 (builds); E38 and E41 (use `PublisherTrustPort` for their admission kinds).
- **Prevents:** A writer of the registry root running a package by rewriting both package and pin; E41 inventing a second publisher trust source or a key lookup that disagrees with E35's.
- **Rule:** Pins live in the file named by `publisher_pins_file`, read through `read_installer_file`, keyed by `(kind, name)` with `{algorithm, public_key}` keys (C-6). The port (`keys`, `check`) lives in `maos-domain`. An installed Spirit without an anchored pin is refused. The registry-root ledger keeps its install-time role only.
- **Why:** Hole 4 and INV-5. Rejected: signing pins with an operator key. No operator signing-key API exists, the audit key is deliberately separate from publishing keys, and a new key would add a manual setup step (C8) while a key the Host user can read protects no more than ownership does.

### AD-23 — Validation and launch run one gate list with one disposition
- **Binds:** E35; E38 and E41 (their new admission gates join the list).
- **Prevents:** `validate` accepting a package that boot refuses or holds; a new launch gate added only on one side; two meanings of "held".
- **Rule:** `launch_preflight` is the ordered gate list and disposition `{accepted | held | refused, code, warnings, failures}` (C-7), evaluated over the whole cast in boot order, with any refusal winning over a hold; it is called by installed boot and by `maos preflight`, and `admit_inner` uses the same gate functions. `maos-spirit validate --host` runs `maos preflight` from the same installation. A new launch gate is added to the list and gets a parity corpus case.
- **Why:** Hole 5 (K5) and INV-6.

### AD-24 — Each closed hole is a re-derived leg in offline verify, and the exit journey checks the set
- **Binds:** E35 (holes 1 to 5), E43 (holes 6 and 7).
- **Prevents:** A hole marked closed in prose with nothing re-deriving it on the operator's machine; a report that implies protection the Host has switched off.
- **Rule:** A hole is `closed` only with a `claim.hole<N>.<name>` leg in `SPECS` that re-derives its witness through production builders (C-8). The hole-3 leg reports the Host's switch. The epic-exit journey (C-9) asserts the report's closed set equals the table's.
- **Why:** OKR-1's measurement ("`maos verify --offline` control map"), R7 and INV-6.

### Kernel forecast (AD-1)

Forecast for every area is **0 tokei lines** in `maos-kernel-core`, matching the effort assessment (C2-1). AD-1 asks for a rejected non-kernel alternative only where a forecast is nonzero; none is. The table records the kernel-side option each area turns down and what to watch.

| Area | Forecast | Kernel option turned down | Watch item |
|---|---|---|---|
| A0 table and configuration | 0 | none | Markers are comments; none is planned inside the kernel crate (one would change the physical pin) |
| A1a outbound, HTTP | 0 | Make the kernel `IoSubsystemAdapter` police itself: kernel growth, and it duplicates `PolicedIo` in `maos-domain` | A new required `IoSubsystemPort` method forces a kernel impl; AD-18 forbids it. The adapter is constructed only in `outbound_io.rs`, its definition is untouched |
| A1b outbound, raw streams | 0 | none | none |
| A2 metering | 0 | Enforce the precondition in the scheduler's `load_obj`: kernel growth and a re-pin for a check admission already owns | The budget deny keeps using the kernel `PolicyTable` unchanged; `run_cli_wrapper_manifest` uses kernel `cli_wrapper` functions unchanged |
| A3 pin | 0 | none | none |
| A4 validation | 0 | none (compile check lives in `maos-wasm-host`) | none |
| A5 door | 0 | none | none |

If a story finds it must touch the kernel, it brings its own net tokei delta to zero or below in the same story by moving kernel production code out of the crate or deleting it (OQ-6; compaction in place does not count), lands only after the ADR-069 amendment, and owes the re-pin, the I9 scan record and a trust-boundary review (C5).

## Stack

No new crate. One new optional feature: `maos-domain` gains `tokio` (the workspace's tokio 1.53.3, `net` and `time`) for `VettedAddrs::connect_tokio`, enabled by `maos-a2a-tcp`. Versions from `Cargo.lock` at `35a799a9`.

| Name | Version | Use here |
|---|---|---|
| rustls | 0.23.46 (ring) | `tls_listener` server config and sync driver (`StreamOwned`); registry, KMS and push client TLS via `TimedHttp` |
| tokio-rustls | 0.26.4 | `tls_listener` async driver (already a `maos-bin` dependency) |
| syn | 2.0.117 (`xtask`: `2.0`, features `full`, `visit`) | Outbound-site gate parsing (already used by `check_composition_root_completeness`) |
| ureq | 2.12.1 | Unchanged inside the two inner adapters; `maos-notify-push`'s own agent is removed |
| wasmtime | 48.0.11 | `compile_check` over the runner's engine configuration |
| tokei (gate) | 14.0.0 | Kernel measurement |

`tls_listener.rs` compiles only with `online-adapters`, so the air-gap shape is unaffected; C-9's five-shape compile checks it.

## Spine impact and deferred

**Applied to the [spine](../../../arch-spine-proven-composable-host/arch-spine-proven-composable-host.md) with this design** (decisions from the epic's Notes, 2026-12-18):

- **AD-1:** each positive-delta story brings its own net tokei delta to zero or below in the same story by re-homing or removing kernel production code; compaction in place does not count. The ruling lives in ADR-069 as a dated amendment with a decisions record (OQ-6).
- **AD-5:** one warning release (SQ-4); zero budgets refused before reservation; CLI Workers held at the egress proxy, with one debit owner per attempt (SQ-5); the precondition covers the first-party cast and `maos run`.
- **AD-15:** the one exception: an absent `budget_refusal` means warn, in v1.2.0 only.
- **Open questions:** SQ-4, SQ-5 and SQ-6 closed, citing the epic's Decision lines; the zero-budget assumption marked resolved.
- **Capability map:** the E35 row and E35 slice table updated.
- **Contract index:** rows for the control table (`docs/controls/failure-modes.toml`), the publisher-pin contract, the operator door off-host API and the host configuration keys updated, and a new row for the shared TLS listener; each points to [contract.yaml](contract.yaml).

**Applied after the operator's rulings on this design (2026-12-18):**

- **AD-3 wording (E35-Q2).** "No network connection is opened except through `maos_domain::outbound`: HTTP through `PolicedIo` from one factory, raw streams through `VettedAddrs`; operator tools outside the Host process are allow-listed by name." The gate's allow-list names the factory, the vetted connectors, the listeners and the operator tools.
- **AD-4 wording (E35-Q2).** The assertion is the only credential off-host; the off-host face never accepts the door bearer (AD-21).
- **AD-5.** A Worker request with no output cap is reserved at its price row's `max_output_tokens`, and refused when the row has none.
- **AD-15.** The other closings at upgrade take no warning release (E35-Q1); `maos preflight --upgrade` reports them.

**Deferred to `bmad-build` (per story, against the code at build time):**
- the exact `IoSubsystemPort` operations the registry client needs over `TimedHttp`;
- the `maos preflight` JSON fields beyond `outcome`, `code`, `warnings`, `failures`;
- which existing tests seed each A0 row;
- `[host.remote_door.limits]` defaults (start from A2A's 64 connections and 5 s handshake);
- where in the proxy the body is buffered relative to the upstream connect;
- ADR numbers for AD-3's, AD-5's and AD-11's ADRs under the spine's "one ADR per AD from ADR-074" convention, allocated when each lands.

## Open questions

| # | Question | Who | Needed by |
|---|---|---|---|
| E35-Q1 | **Closed 2026-12-18 (operator): no second warning exception; `maos preflight --upgrade` reports each closing with its fix (C-7).** Closing holes 1 and 4 changes behaviour at upgrade outside the budget exception: installed Spirits without an anchored pin are refused (A3); private or loopback provider, registry, MCP and cohort endpoints, including Ollama's default, are refused until declared (A1); budgeted Workers whose CLIs send no output cap need a price cap (A2). AD-15 and C7 make all of these closed with no warning release; release notes and E44's setup carry the fix. Confirm no second warning exception. | Operator | Before A1, A2 and A3 are planned |
| E35-Q2 | **Closed 2026-12-18 (operator): both applied to the spine.** Apply the two proposed spine wording amendments (AD-3 policy point; AD-4 no bearer off-host)? | Operator, Winston | Closed |
| E35-Q3 | **Closed 2026-12-18 (operator).** A Worker request with no output cap: refuse, or reserve at a pinned ceiling? Ruling: reserve at the price row's `max_output_tokens`; refuse when the row has none (C-4) | Operator | Closed |

## Assumptions

- [ASSUMPTION: The registry client's needs (GET and POST with bodies and size bounds) fit `IoSubsystemPort` over `TimedHttp` without a new required trait method; if not, the operation is added as a default method (AD-18).]
- [ASSUMPTION: The egress proxy already holds the whole request body before it sends (`connection.send(&outgoing, &body)`, `proxy.rs:948`), so passing it to `begin` adds no buffering; Worker request bodies above 4 MiB under a budget are refused `budget_liability` (C-4).]
- [ASSUMPTION: The CLI Workers in use ask for a single completion; a Worker CLI that sends `n` above 1 has its budgeted runs refused at the proxy. A missing output cap no longer refuses when the price row pins `max_output_tokens` (E35-Q3).]
- Checked, not assumed: the only kernel file that names `IoSubsystemPort` is `crates/maos-kernel-core/src/io/mod.rs` (the adapter's impl), so moving consumer constructors to `PolicedPort` touches no kernel file.
- [ASSUMPTION: `loom-lite`'s Postgres migration is not reachable from `maos serve` or `maos run`; if A1 finds it is, it moves to a `VettedAddrs` connector instead of an `operator_tool` entry.]
- [ASSUMPTION: Recorded yank outcomes, quarantine holds and revocations can be read without starting the daemon, so `maos preflight` evaluates the same state boot does (C-7).]
- [ASSUMPTION: The prebuilt `target/debug/xtask` binary's `check-ticket-tree` pass is a valid check for these files while the `maos-providers` compile errors reported at `39f1a590` stand (reported by the operator, not rerun here).]
