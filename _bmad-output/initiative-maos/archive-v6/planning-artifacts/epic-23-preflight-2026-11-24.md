# Epic 23 (Standards Interop, W8) — preflight, 2026-11-24

**Status:** D-rows CONFIRMED by operator 2026-11-24, all "as recommended" (operator words: "kernel limit increased. non-kernel limit removed. 22 and 23 as suggested."). This document was a proposal when written; each D-row below now carries its ruling in the line under its table. D-23-1-03 is confirmed as recommended, which narrows the epic's AC3 wording ("tokens live in the `SecretStore`") to: client secret in the `SecretStore`, access token in memory only. Same ruling: the 22-9 kernel growth (+11 tokei, 22,154) is approved and the kernel size limit is raised (alarm 22,000 → 23,000, row 23,000 → 24,000 tokei); the non-kernel per-crate kloc ceilings are removed (decision 11, WP-23, PR #56), so the per-crate headroom figures in §2.1 and the ceiling-raise row D-23-0-01 are superseded for non-kernel crates. **Update 2026-11-25:** the D-rows opened by the story creations are CONFIRMED as recommended (D-23-0-03 A; D-23-2-04…09 A; D-23-8-06…10 A, which narrows D-23-8-03). Container publication is ruled GHCR only (no Docker Hub). The KMS plaintext-at-boot boundary (D-23-8-07) goes into the release notes. The operator wants the "4번 sheet" for the 21-4 small decisions; those stay open until it is answered. Story `23-0-online-adapters-skeleton-and-outbound-policy` (Wave 0) exists; the cite corrections of the 23-0, 23-2 and 23-8 stories were applied to this file on 2026-11-25 (marked "[2026-11-25]").
**Question answered:** can Epic 23 be started after Epic 22 lands, as written in `epics/epic-23-standards-interop-w8.md`, and what must be decided first?
**Lane position:** the Enterprise-Fit lane starts after `v1.0.0` and ships one minor release per epic (`sprint-change-proposal-2026-11-13.md` §3 decision 1). Lane rule 6 (each epic is preflighted at the previous retrospective) is satisfied early here, because Epic 22 is not yet `done`.

## 0. Method, pin and marking

- **Product citations** were read from `main` = `576bce70` (PR #54, Epic 22 stories 22-1..22-6) with `git show 576bce70:<path>` / `git grep 576bce70`, so they are main, not the work in progress. The worktree `/home/lunarpulse/dev_ws-e22789` also holds the 22-7..22-9 merge in progress (53 staged or modified paths, `RELEASE-HOLDS.md` unmerged); no file there was read for a citation.
- **Specifications** were re-read on 2026-11-24: MCP authorization 2026-07-28 and its stable extension `io.modelcontextprotocol/oauth-client-credentials`; A2A v1.0 ("What's New in v1.0"); OpenTelemetry GenAI agent-span conventions (status Development). They were read through web pages and search; I did not read the normative A2A proto or the OTLP specification. Lane rule 4 still requires each story to re-read and pin its own standard.
- **kloc** is the output of the prebuilt `/mnt/build/cargo-maos-eint/debug/xtask kloc-check --json`, run from the worktree above (exit 0, `passed: true`, `alarm: true`, aggregate 216,382). **The numbers include the uncommitted 22-7..22-9 merge in progress** [UNVERIFIED how much of each crate it accounts for]. The JSON carries measured sizes and an empty `over_budget` list, **not the ceilings**. The ceilings come only from the raw `xtask/kloc.toml`, which I did not read. Where I name a ceiling I say where it comes from.
- `[UNVERIFIED]` = not confirmable from what I read. `[INFERENCE]` = my reading. Hosted behaviour is never claimed.
- No cargo, test or gate other than `kloc-check` was run.

## 1. Answer

**Not startable as written. Seven of eight stories are startable after their D-rows are taken; one (`23-6`) rests on a premise the repository's own doctrine contradicts and must be re-scoped first.** No story is blocked by missing code on `main`; every seam the epic names exists. The sizes are in range except `23-5`, which is larger than L–XL if it is the first HTTP server in the product that is neither loopback nor hand-rolled.

| Story | Verdict | What decides it | D-rows |
|---|---|---|---|
| `23-1` MCP OAuth client | startable after D-rows | the base 2026-07-28 flow needs a browser; the daemon grant is a *separate stable extension*; `SecretKey` is a closed enum | D-23-1-01..05 |
| `23-2` OIDC discovery and rotation | startable after D-rows | where a "per request" assertion comes from; shares one outbound-URL policy with 23-1/3/4/8 | D-23-2-01..03 |
| `23-3` OTel wiring, GenAI projection | startable after D-rows | `TraceSink` has no agent/tool/model span; row timestamps are a monotonic clock [corrected 2026-11-25: row `timestamp_ns` is wall-clock `SystemTime`, `transparency_log.rs:3558-3566`]; release size limit | D-23-3-01..05 |
| `23-4` SIEM network sink, watermark | startable after D-rows | the current watermark is a monotonic-clock value and the export reads a `VACUUM INTO` copy; the 22-6 rotation floor | D-23-4-01..05 |
| `23-5` A2A v1.0 card and binding | startable after D-rows; **largest unknown** | HTTP stack, non-loopback listener, card-signing key, and inbound authority (`HumanAuthored` must not be reused) | D-23-5-01..08 |
| `23-6` posture in air-gap | **needs re-scoping** | "air-gap build" is a compile-shape control by ruling D-20-2-01 A | D-23-6-01..02 |
| `23-7` peer identity rotation | startable after its own D-row | ADR-063 is already ratified for SAN scoping; the epic's D-row would amend it | D-23-7-01 |
| `23-8` external KMS adapter | startable after D-rows | sync port; no production reader of sealed rows found | D-23-8-01..05 |
| cross-cutting | — | `maos-bin` growth, one shared outbound policy, ADR/hot-file ownership | D-23-0-01..02 |

## 2. Baselines (re-measured)

### 2.1 kloc, `kloc-check --json`, tokei lines

| Crate | Now | Epic 23 forecast (this document) | Ceiling |
|---|---:|---:|---|
| `maos-kernel-core` | 22,143 | **0** (rule 1); +11 pending from 22-9 → 22,154 | [2026-11-25] alarm 23,000, row 24,000 (operator ruling 2026-11-24; ADR-069 amendment in the WP-23 PR), was alarm 22,000, row 23,000. Headroom to the row after 22-9: 1,846 |
| `maos-bin` | 44,851 | +1,070 … +2,470 (sum of §3) | [2026-11-25] removed (decision 11, WP-23 PR #56): no ceiling to raise (was 45,500). The forecast is recorded only |
| `maos-iac` | 10,889 | 0 | [2026-11-25] removed (decision 11) (was 11,000) |
| `maos-control` | 1,707 | 0..+40 | [2026-11-25] removed (decision 11) (was 1,900) |
| `maos-domain` | 10,890 | +20 … +110 | [UNVERIFIED] |
| `maos-audit` | 9,285 | +50 … +120 (23-4 id cursor) [corrected 2026-11-25 by the 23-4 story; was +40 … +120] | [UNVERIFIED] |
| `maos-secrets` | 536 | +250 … +480 (23-8, 23-1) | [UNVERIFIED] |
| `maos-mcp` | 1,174 | +500 … +900 (23-1) | [UNVERIFIED] |
| `maos-sso` | 391 | +250 … +450 (23-2) | [UNVERIFIED] |
| `maos-siem` | 447 | +350 … +650 (23-4) [corrected 2026-11-25 by the 23-4 story; was +250 … +500] | [UNVERIFIED] |
| `maos-telemetry` | 547 | +500 … +900 (23-3) [corrected 2026-11-25 by the 23-3 story; was +350 … +700] | [2026-11-25] the 650 ceiling is removed (decision 11); it was seen once in a `grep` hit on `xtask/kloc.toml:62` at `576bce70` |
| `maos-a2a-core` | 5,265 | +60 … +150 (23-5), +30 … +80 (23-7) | [UNVERIFIED] |
| `maos-a2a-tcp` | 1,508 | +80 … +200 (23-7) | [UNVERIFIED] |
| `maos-cohort` | 5,873 | +100 … +250 (23-7) | [UNVERIFIED] |
| `maos-persistence` | not re-measured here | +40 … +90 (23-7; added 2026-11-25 by the 23-7 story) | [UNVERIFIED] |
| `maos-wasm-host` | not re-measured here | +1 … +3 (23-7; added 2026-11-25 by the 23-7 story) | [UNVERIFIED] |
| `maos-journey-test` | 944 | +300 … +600 (23-1 fixture authorization server, 23-5 exit) | [UNVERIFIED] |
| new crate (23-5) | 0 | +1,200 … +2,200 | no per-crate kloc row (decision 11); included automatically in `kloc-check` |
| `xtask` | 42,583 | 0 (rule 2; a workspace-count bump is a data edit) | [UNVERIFIED] |

How to read the ceilings: PR #39 (2026-11-22) set every non-kernel ceiling to measured +10 % ("lean-gates amendment" in `session-roadmap-2026-11-16.md`); three were raised on 2026-11-23 (above). For a crate untouched since, headroom is about 10 % of its size at that date [UNVERIFIED per crate]. Whether these ceilings count test code is not stated in anything I read [UNVERIFIED]; forecasts are source plus inline tests, excluding `tests/` and `examples/`.
Lean-gates decision D7 (remove all per-crate ceilings except the kernel envelope): [2026-11-25] ruled as decision 11 (operator 2026-11-24; WP-23, PR #56). Every "[UNVERIFIED]" ceiling in the table above is moot, and only the kernel row stays.

**Kernel row.** The epic's forecast of kernel-Δ 0 holds for every story *provided* the HTTP I/O seam is not widened (see D-23-1-04 and §3.1: `IoSubsystemAdapter` lives in `crates/maos-kernel-core/src/io/mod.rs:104,134`; a new port method would add roughly 20–40 tokei there). With 22-9 the row has 846 tokei of room under the old 23,000 row; [2026-11-25] under the ruled 24,000 row (alarm 23,000) it has 1,846. Epic 24's `24-3` is the lane's one planned kernel story.

**Release size.** `tests/integration/release-size-limit` holds `39069022` bytes on `main` (commit `7615cf15`). The 21-9 story recorded a post-correction stripped default build of 37,162,512 bytes (`21-9-wasm-host-default-on.md:346`; GNU strip 2.44). That leaves about 1.9 MB (5 %) before Epic 22's growth, which I did not measure [UNVERIFIED]. Any dependency that lands in the default release binary (`opentelemetry-otlp`/`tonic`/`prost`, `hyper` server, JWS/JCS code) spends that margin. `roadmap` W0-5 says "34 MiB"; the data file says 37.26 MiB. Use the data file.

[corrected 2026-11-25: the 23-3 story measured the release size at 23-0: 38,524,752 bytes (not the 37,162,512 of the 21-9 story), and 38,651,088 bytes after 23-8 lands, leaving 417,934 bytes of headroom against the limit 39,069,022. The "1.9 MB" margin above does not hold; 23-3 and 23-4 spend what is left.]

### 2.2 What Epic 22 provides or constrains (landed on `main`, unless marked)

| Epic 22 story | Provides to Epic 23 | Constrains Epic 23 |
|---|---|---|
| `22-1` host file (ADR-071) | one file with the standing cast; a boot reconciler | `HostSection` is `#[serde(deny_unknown_fields)]` (`host_config.rs:~110`), every new key is an ADR-071 amendment and an env-contract entry; `22-1` added "no model-default key" |
| `22-2` service mode, probes | systemd unit, sysusers, probes (`maosctl status`) | the unit has no address-family or IP restriction I could find [UNVERIFIED: I grepped for `IPAddress`, `RestrictAddressFamilies`, `PrivateNetwork`, `SocketBind` in `packaging/` and `Dockerfile`, 0 hits] |
| `22-3` image, compose, Helm | `packaging/{compose,helm,container}` | the chart renders **no Service and no `containerPort`** (`packaging/helm/maos/values.yaml:8`, `README.md:20`); probes are `exec: maosctl status`. A non-loopback listener (`23-5`) adds packaging surface that only hosted legs prove |
| `22-4` directed tasks | `DirectedTasks::accept(spirit_id, text, key)` (`directed_task.rs:415`), `TaskRecord` (`:105`), task id = ULID of the `TaskAssign` frame, durable rows `task.<ulid>:accepted/<state>`, `GET /v1/tasks/{id}` | `ORIGIN_DOOR`/`ACTOR_DIRECTOR` constants (`:24`, `:26`); the file already says "23-5 adds its own origin". `accept` takes no origin. The door mints the frame as `HumanAuthored` operator authority (D-22-4-02 A, `22-4-directed-task-ingress.md:72,124`): **a peer must not take that path** (D-23-5-05) |
| `22-5` agents/session view | `maosctl agents` (eight columns), session view | scripts and tests compare id and state columns only (PR #54 lesson 5) |
| `22-6` audit store (ADR-072) | rotation into signed segments; `RotationFloor` registry (`audit_rotation.rs:3,51,75,80`); "23-4 should take the global insertion id as its watermark and register a floor" (`22-6-bounded-audit-store.md:131`) | a booted Host with `MAOS_AUDIT_KEY` seals rows older than `audit_rotate_days` (30) at its first policy check: rows leave the live log. Every test that counts live rows or boots a daemon must remove the key (lesson 3) |
| `22-7` domain Spirit kit (review, not landed) | a template/kit for agent authors | a WASM guest has `recall`, `context`, `skills` imports only (`22-7-domain-spirit-kit.md:36`): **no MCP import**. The MCP leg of the exit session needs a rust-inproc Spirit (Butler/Researcher drivers in `maos-mcp/src/drivers/`) or a Worker, not a kit WASM Spirit |
| `22-8` always-on scene (review, not landed) | `journey_always_on` harness, `host.toml` generator, process-boot helpers in `maos-journey-test`, `native_task.rs` | creates exit line 1 of Epic 22; `interop_session_23` should reuse its boot helper rather than add a second one [UNVERIFIED: helper names are in the unmerged branch] |
| `22-9` WASM residuals (review) | the +11 kernel tokei (22,154) | CONFIRMED by operator 2026-11-24; kernel row raised to 24,000 (alarm 23,000), so the headroom Epic 23 plans against is 1,846 tokei (24,000 − 22,154) instead of 846 |

**Merge precondition.** The 22-7..22-9 branches must be confirmed and merged (or consciously left out) before any Epic 23 branch is cut. Epic 23 stories touch the same hot files as the 22-7..22-9 merge (§7.3).

## 3. Per-story preflight

Citations are `main` at `576bce70` unless marked. "Drift" means the epic file's citation moved.

### 3.1 `23-1-mcp-oauth-client` — FR67, NFR-Sec-20 · L

**Re-measured HEAD.**
- One static bearer per server. `StreamableHttpTransport` (`crates/maos-mcp/src/transport/streamable_http.rs`) holds `bearer: Option<String>` (`:47`), trims it in `new` (`:52-67`), refuses non-visible-ASCII (`:83-88`), sends `Authorization: Bearer` on **every** request. A 401 is `McpTransportError::Unauthorized` (`transport/mod.rs:46-49`); there is no retry path.
- Wiring: `crates/maos-bin/src/main.rs:1262-1312` reads `secrets.get(SecretKey::McpBearer(server))`, builds the transport over `Arc<dyn IoSubsystemPort>`, one client per server. Env: `MAOS_MCP_<SERVER>_BEARER` and `_URI` for eight closed servers (`env_contract.rs:114-155` bearers, `:156-195` URIs).
- `rg -il oauth crates/maos-mcp/src` = 0. `maos-mcp` depends on `maos-domain`, `serde`, `serde_json`, `thiserror` only (no HTTP crate; HTTP goes through `IoSubsystemPort`).
- The HTTP port: `http_get` returns the body of a 2xx and an `Err` for any other status (`kernel-core/src/io/mod.rs:137-152`); `http_post_exchange` returns status, body and **one named response header**, with 3xx returned as data (`:167-208`); `bind` is at `:124-135`. The port can return `WWW-Authenticate`, but the transport always asks for `Mcp-Session-Id` (`streamable_http.rs:103`), so it does not read the challenge today. The metadata `GET`s work for 2xx; a form `POST` to a token endpoint works. **No kernel change is required** if non-2xx metadata responses may be treated as one coarse failure (the fallback order of RFC 8414 continues on any failure).
- `SecretKey` is a **closed** enum of 13 values (`maos-domain/src/ports/secret_store.rs:9-20`, `ALL :56-70`; purge enumerates only these). Any new credential (client secret per server) is a new variant and flows through purge, uninstall and `maos_uninstall_16_4` [INFERENCE from the doc comment `:8`: "so purge never enumerates or deletes operator-owned keyring entries"].
- Fixture to extend: `maos_journey_test::ConformantMcp` (`crates/maos-journey-test/src/lib.rs:602`), modern and legacy eras, bearer canary.

**Specification re-read (MCP 2026-07-28 authorization).** The base flow is authorization-code plus PKCE with a browser; the server returns 401 with `WWW-Authenticate: Bearer resource_metadata=…, scope=…`; the client reads RFC 9728 protected-resource metadata, then RFC 8414 or OIDC discovery of the authorization server; sends the RFC 8707 `resource` parameter in authorization and token requests "regardless of whether authorization servers support it"; records the issuer and checks `iss` (RFC 9207); registers by pre-registration, Client ID Metadata Document, or (deprecated) DCR. The **daemon grant is not in the base spec**: it is the stable extension `io.modelcontextprotocol/oauth-client-credentials` (2026-07-28): client secret or RFC 7523 JWT assertion (recommended; `aud` is the authorization-server issuer only), the client declares the extension in `_meta`, and the extension's SDK samples **pin the expected issuer** so credentials are never sent to another authorization server the MCP server advertises. Also required: pre-registered credentials are keyed by issuer (`client-registration`, "Authorization Server Binding").

**Epic 22 dependencies.** None hard. `22-1` supplies the Host file if the config surface goes there (D-23-1-05). `22-8`'s harness can host the exit leg. A WASM kit Spirit cannot call MCP (§2.2), so the exit session's MCP caller is a first-party Spirit.

**Size forecast.** `maos-mcp` +500…+900 (discovery, PRM, AS metadata, token request, cache, challenge handling); `maos-domain` +20…+50 (new `SecretKey` variants, one error variant); `maos-bin` +120…+300 (wiring, env contract entries: 162 at story creation on `7628b3b9`); `maos-secrets` 0…+30; `maos-journey-test` +150…+350 (fixture authorization server). Kernel 0.

**Proposed AC tightening (create-story may do this; ACs not added).** AC1: the 401 → PRM → AS metadata → token → success chain against a fixture AS and fixture MCP server, with the `resource` value asserted on the token request. AC2: a token minted for server A is never sent to B, and an AS other than the pinned issuer is refused (plant both). AC3: see D-23-1-03 (token versus client-secret storage). AC4: client-credentials with a pre-registered client; browser flow stays a labelled non-claim.

**D-rows.**

| ID | Decision | Options | Recommended |
|---|---|---|---|
| **D-23-1-01** | Which grant(s) | **A** client-credentials extension only (daemon, pre-registered client, pinned issuer). **B** A plus authorization-code+PKCE with a browser. **C** B plus Client ID Metadata Documents and DCR | **A.** A daemon has no browser (epic AC4 already says a browser flow is a D-row); the base-spec flow becomes an explicit non-claim |
| **D-23-1-02** | Client authentication to the token endpoint | **A** client secret from the `SecretStore`. **B** RFC 7523 JWT assertion signed with a private key (extension "recommended"; `ring` is already in the tree). **C** both | **A** first; JWT assertion named as the follow-up. A secret is a long-lived credential, so the pinned issuer (D-23-1-04) is mandatory. The extension's text and example put the secret in the request body, while its metadata rule names `client_secret_basic`; D-23-1-14 A settles the exact method as `client_secret_basic` |
| **D-23-1-03** | Where tokens live (epic AC3 says "tokens live in the `SecretStore`") | **A** client secret in the `SecretStore` (new closed `SecretKey` variant per server); access token only in a zeroizing in-memory cache, re-fetched when expired (client-credentials has no refresh token); plants prove neither appears in any Spirit memory, log row or error. **B** also persist access tokens in the `SecretStore` | **A.** Persisting a short-lived token adds a keyring/encrypted-file write on every refresh for no recovery value. This narrows the epic's AC3 wording, so it needs the operator's word |
| **D-23-1-04** | Outbound-URL policy for server-supplied discovery URLs (PRM, AS metadata, token endpoint come from an untrusted MCP server) | **A** https only; refuse loopback, link-local and private ranges unless the server's config names an explicit `allow_private`; no redirects (the adapter already refuses them); issuer pinned by config. **B** any https URL | **A**, implemented once and shared by 23-1, 23-2, 23-3 (OTLP endpoint), 23-4 and 23-8 (§D-23-0-02). Enterprise MCP servers are usually on private addresses, hence the explicit opt-in. The IO port stays as is; no kernel change. [2026-11-25, PROPOSED not ruled: story `23-0b` (D-23-0b-01 A) is the one exception, a change to the `IoSubsystemPort` seam in `io/mod.rs` (forecast +22…+40 kernel lines) so the connection is bound to the vetted addresses; every other story keeps kernel 0] |
| **D-23-1-05** | Config surface for client id, secret, issuer, scope per server | **A** registered env names `MAOS_MCP_<S>_CLIENT_ID`, `_ISSUER`, secret via `SecretStore`/env like the bearer today (about 16–24 new registered names; `check-env-contract`). **B** a `[mcp.<server>]` table in the Host file (ADR-071 amendment, `deny_unknown_fields`) | **A** (matches the 18-8 pattern and `22-1`'s "no new Host key unless needed"). The closed eight-server set stays; a ninth server is not in scope |

**Ruling 2026-11-24: D-23-1-01, D-23-1-02, D-23-1-03, D-23-1-04 and D-23-1-05 are each CONFIRMED by operator 2026-11-24 (as recommended).** D-23-1-03 narrows the epic's AC3 wording, and that narrowing is confirmed.

**Hosted-only legs.** `fuzz-build` is affected because `crates/maos-kernel-core/fuzz/Cargo.toml:26` depends on `maos-mcp`; the release-size check is also affected. Hermetic fixtures cover the flow. Standard hosted risks: the feature-combination builds (§5), `check-env-contract` and the keyring: the hosted runner has no secret-service, so any test touching the keyring backend must use the env or encrypted-file store (same path 18-8 used).

### 3.2 `23-2-oidc-discovery-and-key-rotation` — NFR-Sec-18 extension · M

**Re-measured HEAD.**
- Static keys only: `build_sso_verifier` (`crates/maos-bin/src/enterprise_identity.rs:505-530`) reads `MAOS_SSO_JWKS`, `MAOS_SSO_ISSUERS`, `MAOS_SSO_AUDIENCE`, optional `MAOS_SSO_ALGS` (RS256, ES256).
- `OidcVerifier::from_static_jwks` (`maos-sso/src/lib.rs:128`) builds a `kid`→key map; `govern_authorization` (`:167`) rejects an unknown `kid` as `JwksUnavailable` (`:194-195`). `maos-sso` has no I/O dependency (`maos-domain`, `base64`, `jsonwebtoken`, `serde`, `thiserror`); keeping it so is the cleanest way to stay offline-capable.
- One process-wide assertion: `issue_enterprise_governed_capability` (`worker_spawn.rs:~415-430`, assertion read at `:420`) calls `std::env::var("MAOS_SSO_ASSERTION")` for **every** capability mint. `EnterpriseRuntime::verify_principal_for_issuance` is at `enterprise_identity.rs:307`.
- The mint takes `spirit_pid`, `scope`, `ttl`: it has no caller identity. Epic AC2 "the assertion can be supplied per request" therefore needs a carrier that does not exist yet.

**Epic 22 dependencies.** `22-4`: the door `ask` could carry an assertion (D-23-2-01). `22-1`: new SSO keys (issuer discovery URL) go through the Host-file or env decision of D-23-1-05.

**Size forecast.** `maos-sso` +250…+450 (discovery document, JWKS fetch behind an injected fetcher, TTL cache, refresh on unknown kid with a minimum interval, injected clock); `maos-bin` +120…+300; `maos-domain` 0…+20. Kernel 0.

**D-rows.**

| ID | Decision | Options | Recommended |
|---|---|---|---|
| **D-23-2-01** | The per-request assertion carrier | **A** a `SupplyAssertion` seam used at the single production mint site, with two sources: the process environment (static; air-gap) and an optional `assertion` carried by the door `ask` request on the task record. **B** the seam only; carriers arrive with 23-5 (A2A bearer) and 24-1 (operator principal). **C** keep the environment only | **A**, with the claim boundary that the *principal is asserted, not authenticated at the door* until `24-1`. Lane rule 5 (wired or labelled) is met by one real carrier. The overlap with `24-1` is real: if the operator prefers no door change before Epic 24, choose B and label AC2 "seam proven, carriers 23-5/24-1" |
| **D-23-2-02** | Cache and refresh policy | **A** fixed defaults: key TTL 3,600 s, hard fail-closed past TTL (stale keys never served), refresh on unknown `kid` at most once per 30 s, injected clock. **B** follow the document's `Cache-Control` | **A**, values configurable. Tests inject the clock (lesson 4: no real-time fixtures) |
| **D-23-2-03** | Trust of discovery | **A** configured issuer must equal the document's `issuer` exactly; https only (loopback http only through an injected fetcher in tests); `jwks_uri` may be another host but passes the D-23-1-04 policy; algorithm allowlist unchanged (RS256, ES256; `none` and HS256 refused). **B** accept the document's issuer | **A** |

**Ruling 2026-11-24: D-23-2-01, D-23-2-02 and D-23-2-03 are each CONFIRMED by operator 2026-11-24 (as recommended).**

**Hosted-only legs.** None unique. Static-key verifier tests (`maos-sso/tests/*`) must keep passing under `check-enterprise-identity` (ADR-051 §Gate, seven legs, including `release-graph-absence` for `sso-fault-inject`).

### 3.3 `23-3-otel-wiring-and-genai-projection` — FR69, NFR-Obs-2 live, NFR-Obs-6 · M–L

**Re-measured HEAD.**
- `IacBusAdapter::with_trace_sink` is defined at `crates/maos-iac/src/adapter.rs:144` (doc `:94`); drift: epic cites `:127`. No production caller. No crate lists `maos-telemetry` as a dependency (workspace member at `Cargo.toml:55`; its own manifest; `xtask/kloc.toml`).
- `maos-telemetry` has `OtelTraceSink`, `SPAN_SCHEMA` (`schema.rs`), an `otlp` feature (`opentelemetry-otlp` 0.32 with gRPC `tonic` 0.13, optional), the `otel-airgap-fixture` binary, and `tests/otel_gates.rs` (`gate_otel_airgap_*`, `gate_otel_zero_when_off_*`, and the "kernel-core tree has no otel" test). The `workspace-test-suite` steps at `.github/workflows/discipline.yml:5426-5441` run the `gate_otel_airgap_` tests under strace (cite measured at `38f5f426`).
  - [corrected 2026-11-25 by the 23-3 story: the `otlp` feature asks for `tonic` 0.13, but the exporter uses `tonic` 0.14.6 and `prost` 0.14.4 and pulls its default HTTP, metrics and logs features; `cargo deny` would fail on the duplicates (`deny.toml:54`), unseen today because `all-features = false`.]
- `TraceSink` (`maos-domain/src/ports/trace_sink.rs:182`) has three methods: `iac_frame_span`, `capability_span`, `halt_event`. **There is no agent, tool or model span and no token attribute** (`IacFrameSpanAttrs :111`, `CapabilitySpanAttrs :122`, `HaltSpanAttrs :133`). The zero-principal-nexus rule (AC-5/R2-5) forbids principal attributes.
  - [corrected 2026-11-25 by the 23-3 story: only `iac_frame_span` has a production caller (`adapter.rs:619`).]
- Cost frames: `CostFrameBody` (`maos-domain/src/cost.rs:123`) carries `task_ref: Option<String>` beside `CostAttributionPayload` (provider, model, `dimensions: BTreeMap<CostDimension, i64>`); the kernel writes it at `maos-kernel-core/src/inference/mod.rs:454`; `maos-cli/src/subcommands.rs:5425-5436` reads it. So "token counts equal the cost frames" has a row to equal. The task id is the `TaskAssign` frame ULID (22-4).
  - [corrected 2026-11-25 by the 23-3 story: kind 9, 18 and 29 rows carry no directed-task id; `task_ref` is `<spirit>.pass:<ulid>`, `hello-spirit.run` or `workflow:<id>`, not the `TaskAssign` ULID.] New facts: kind 9 rows store the prompt (`inference/mod.rs:379`) and kind 18 rows the tool arguments (`mcp/mod.rs:115`), and redaction only masks secret patterns; an MCP transport failure (`mcp/mod.rs:105`) and a 429 (`:340-356`) write no call row; no call row has a duration.
- **Clock domain.** The SIEM exporter stamps its watermark with `maos_kernel_core::capability::cap_tokens::monotonic_now_ns()` (`main.rs:224-241`), and `AuditFilter.since_ns` filters on row `timestamp_ns`. OTLP needs Unix-epoch times; whether row timestamps are wall-clock or monotonic is not stated where I looked [UNVERIFIED: the table has `timestamp_ns INTEGER` and `boot_nonce`; the exporter treats them as one domain]. This decides whether a span can be placed in real time (D-23-3-03).
  - [corrected 2026-11-25 by the 23-3 story: the [UNVERIFIED] above is resolved: row `timestamp_ns` is wall-clock `SystemTime` (`transparency_log.rs:3558-3566`), so D-23-3-03 A needs no boot offset. The watermark clock is a different matter, see §3.4.]
- Dependencies already in `Cargo.lock`: `opentelemetry`, `opentelemetry_sdk`, `opentelemetry-otlp`, `tonic` (two versions), `prost`, `hyper` 1.10.1, `h2`, `reqwest`, `ureq`. They are in the lock because `maos-telemetry` is a member; **no shipped binary links them today** [INFERENCE from "no crate depends on maos-telemetry"].

**Specification re-read (GenAI semantic conventions, Development).** `gen_ai.operation.name` values include `invoke_agent` (span name `invoke_agent {gen_ai.agent.name}`, kind INTERNAL for in-process, CLIENT for remote), `create_agent`, `chat`; tool spans are "execute tool"; usage attributes `gen_ai.usage.input_tokens` / `output_tokens`; `gen_ai.provider.name` has well-known values (`anthropic`, `openai`, …); message and instruction attributes are **Opt-In**; `gen_ai.agent.name` must be low-cardinality. The conventions now live in `open-telemetry/semantic-conventions-genai` and reference base semantic-conventions v1.45.0. The status is Development, so attribute names can still change: pin the repository tag in the story.

[corrected 2026-11-25 by the 23-3 story: pin is `semantic-conventions-genai` v0.1.0 (tag commit `d0e74ba6c48b`, released 2026-11-21, Development, depends on semconv v1.45.0). Its type names are `gen_ai.client.inference`, `gen_ai.execute_tool` and the internal `invoke_agent`; `gen_ai.provider.name` is no longer required on `invoke_agent` (#289).]

**Epic 22 dependencies.** `22-4` (task id, origin), `22-6` (rotation: the projector reads rows through the merged segment view, and registers a rotation floor if it lags). `22-5` session view may share the row reader [UNVERIFIED].

**Size forecast.** `maos-telemetry` +350…+700 (GenAI projector, OTLP export, pinned schema table; likely past the 650 ceiling seen earlier); `maos-bin` +200…+400 (install the sink when an endpoint is set, the projector task, env names); `maos-domain` 0…+40. Kernel 0 if D-23-3-02 A. Release size: see D-23-3-01. [corrected 2026-11-25 by the 23-3 story: `maos-telemetry` +500…+900; `maos-bin` +250…+450; the 650 ceiling no longer exists (decision 11); release size: see §2.1.]

**D-rows.**

| ID | Decision | Options | Recommended |
|---|---|---|---|
| **D-23-3-01** | OTLP transport | **A** the existing `otlp` feature (gRPC, `opentelemetry-otlp` + `tonic` + `prost`) compiled into the default binary. **B** OTLP/HTTP with JSON or protobuf over the existing `IoSubsystemPort` (`ureq`), a small exporter in `maos-telemetry`, no `tonic`. **C** OTLP only in a non-default feature, not in the release binary | **A if the measured stripped size stays inside `release-size-limit`, else B.** The story's first task measures the default build both ways (§5). I did not measure; the 1.9 MB margin of §2.1 may not hold. If neither fits, the operator decides between raising the limit and C |
| **D-23-3-02** | Where GenAI spans come from | **A** a projector outside the kernel reads **redacted** rows (and cost frames), emits `invoke_agent`, tool and chat spans after the rows commit (epic AC2, rule 1). **B** extend the live `TraceSink` port with agent/tool/model spans and emit from the kernel/iac sites | **A.** B changes `maos-domain`, `maos-iac` and kernel inference emit sites (kernel Δ). Consequence of A: a span exists only after its rows commit, never in flight, and the projector must be restart-safe (cursor, D-23-4-03 style) |
| **D-23-3-03** | Time anchoring for projected spans | **A** the projector anchors row `timestamp_ns` to wall time with a boot offset it records at start, and documents a skew bound; a clock step is visible as a skewed span, not hidden. **B** add a wall-clock column (a TL schema change; ADR-072 and the kernel TL adapter) | **A**; confirm first whether row timestamps are monotonic (the first task of the story). [corrected 2026-11-25: they are wall-clock `SystemTime` (`transparency_log.rs:3558-3566`), so A needs no boot offset.] |
| **D-23-3-04** | Content capture | **A** never: names, provider, model, operation, token counts, status only; the Opt-In message/instruction/tool-definition attributes are never emitted. **B** an opt-in knob | **A.** A knob is a leak channel; the redaction guarantee (NFR-Obs-6) is cheapest as "not emitted" |
| **D-23-3-05** | Endpoint and credentials | **A** `MAOS_OTLP_ENDPOINT` (+ optional auth bearer in the `SecretStore`, a new closed key), unset = no socket, https required except loopback (D-23-1-04). **B** the standard `OTEL_EXPORTER_OTLP_*` names | **A.** The standard names would need registration in the env contract and invite ambient inheritance from the host's environment |

**Ruling 2026-11-24: D-23-3-01, D-23-3-02, D-23-3-03, D-23-3-04 and D-23-3-05 are each CONFIRMED by operator 2026-11-24 (as recommended).** D-23-3-01 is confirmed with its stated condition (A if the measured stripped size stays inside `release-size-limit`, else B).

**External services.** A hosted collector (Grafana Cloud, Datadog, etc.) needs an account and credentials. The hermetic exit uses an in-process fixture collector. A live proof against a vendor collector is optional operator lane, not an exit.

**Hosted-only legs.** (1) `otel-airgap` under strace (`discipline.yml:~5370`): must still pass with the sink installable; extend its fixture to boot the daemon with no endpoint. (2) `cargo deny` and the stripped-size check on the release build. (3) Packaging: the `network` build gains new crates; `macos-check` compiles them (skip if the roadmap's macOS deferral holds) [UNVERIFIED].

### 3.4 `23-4-siem-network-sink-and-durable-watermark` — NFR-Aud-11 network half · M

**Re-measured HEAD.**
- File sink only: `maos-siem/src/lib.rs:16-18` (doc), `forward_to_file :308`, `forward_to_file_with_port :324`. The manifest has `siem-fault-inject` and no network dependency. The doc already says a network sink "MUST be TLS-only and live behind a feature flag".
- Process-local watermark: `main.rs:208-241` `forward_audit_to_siem_once`, a `Mutex<Option<u64>>`; doc `:220` ("resets on restart"); consumer `spawn_siem_export_consumer :254` (60 s interval); the cohort daemon uses the same fn. Drift: epic cites `:222-224`. Runbook `docs/runbooks/ent-1-enterprise-daemon-posture.md:180` ("process-local").
- [corrected 2026-11-25 by the 23-4 story: the cohort daemon also forwards inline inside the A2A digest-read commit (`main.rs:12900-12912`). Consumer `:243-279`; spawns `:10018-10028` and `:13246-13266`; inline forward `:12860-12876`.]
- **Two defects the epic does not name.**
  1. The stored value is `monotonic_now_ns()` at export time, not the highest exported row. A monotonic clock is not comparable across boots, so *persisting this value as is would be wrong*; it also advances past rows written after the read but before the stamp [INFERENCE].
     - [corrected 2026-11-25: the watermark clock is the Unix time read at boot plus elapsed (`cap_tokens/mod.rs:46-75`), not an arbitrary monotonic origin. The real defect: the watermark is the export time while rows are stamped by several clocks, so a late-inserted row with an older stamp is skipped.]
  2. The live-WAL export reads a **`VACUUM INTO` copy** (`enterprise_identity.rs:426`; `forward_audit_to_siem :392`). `transparency_log` has `frame_id BLOB PRIMARY KEY` and no `INTEGER PRIMARY KEY` (`maos-audit/src/lib.rs:2676-2690`), so rows are addressed by an implicit rowid, and ADR-072 says `VACUUM` "may renumber rowids". Snapshot rowids therefore may not match live rowids. `22-6`'s recommendation ("take the global insertion id as the watermark") is right for the live file and unsafe through the snapshot.
     - [corrected 2026-11-25: only plain `VACUUM` may renumber rowids; bundled SQLite 3.45.0 copies rowids on `VACUUM INTO` (`sqlite3.c:135136-135140`, read, not run; story 23-4 AC3 proves it). The DDL cite `maos-audit/src/lib.rs:2676-2690` is a test fixture; the production table is `crates/maos-iac/src/adapter/transparency_log.rs:568-581`.]
- Rotation (22-6): the exporter reads the live log; a booted Host with the audit key seals rows older than 30 days into segments, so a sink that has been down longer than that **loses the rows** from its view unless the exporter holds a floor or reads segments. `RotationFloor` (`audit_rotation.rs:51`) is the existing mechanism; `AuditFilter` (`maos-audit/src/lib.rs:140`) has `since_ns` and no id cursor.
  - [corrected 2026-11-25 by the 23-4 story: the export already reads sealed segments together with the live file (`crates/maos-audit/src/lib.rs:392-403`, `segment.rs:659-705`); rows leave the view only when a segment EXPIRES (opt-in, 90-day minimum, no floor, `rotation.rs:934-937`). So "loses the rows" above is stale; D-23-4-05's premise is stale, see D-23-4-06 (PROPOSED) in the 23-4 story.]

**Specification.** RFC 5424 framing is already produced; RFC 5425 is syslog over TLS. Other collectors (Splunk HEC, Elastic) use HTTPS POST. `rustls` 0.23 with `ring` and `tokio-rustls` are already in `maos-bin` and `maos-a2a-tcp`.

[corrected 2026-11-25 by the 23-4 story: RFC 5425 adds octet-count framing (§4.3), has no application acknowledgement, and the receiver must answer `close_notify` (§4.4); RFC 9662 §4 updates the required ciphers; `rustls` cannot offer the static-RSA CBC suite.]

**Epic 22 dependencies.** `22-6` (segments, floor), `22-2` (service restart is the case the durable watermark exists for).

**Size forecast.** `maos-siem` +250…+500 (TLS sink, framing, bounded buffer, reconnect); `maos-bin` +100…+250 (cursor persistence, floor registration, config); `maos-audit` +40…+120 (an id cursor). Kernel 0. [corrected 2026-11-25 by the 23-4 story: `maos-audit` +50…+120; `maos-siem` +350…+650. Env contract: 159 registered (162 once 23-8 lands); 23-4 adds 4-5.]

**D-rows.**

| ID | Decision | Options | Recommended |
|---|---|---|---|
| **D-23-4-01** | Wire protocol of the one network sink | **A** RFC 5425 syslog over TLS (reuses the RFC 5424/CEF frames). **B** HTTPS POST (HEC-style). **C** both | **A.** Generic, smallest delta from today's output; HEC-style is a named non-claim |
| **D-23-4-02** | TLS trust and client auth | **A** server authentication against an operator-supplied CA bundle (no system roots), optional client certificate, plaintext refused, https/TLS only. **B** system roots as well | **A.** Matches ADR-051 ("TLS-only") and the air-gap posture. The sink needs the D-23-1-04 policy only for host class, not discovery. [added 2026-11-25 by the 23-4 story: `vet_host_port` (`crates/maos-domain/src/outbound.rs:255-272`) returns the vetted addresses, so the sink can connect only to them.] |
| **D-23-4-03** | The watermark | **A** a persisted cursor keyed by the **last exported `frame_id`**, advanced only after the sink acknowledges, resumed through the live log's order; the snapshot is read in its own order (preserved by `VACUUM INTO` [UNVERIFIED], so the story plants a renumbering test). **B** `since_ns` of the highest exported row (needs clock-step handling) | **A**, stored beside the audit store, with the claim "at-least-once; duplicates only for the batch in flight at a crash". The epic's "a restart no longer re-sends" must be read that way. [corrected 2026-11-25: `VACUUM INTO` preserves rowids in bundled SQLite 3.45.0 (`sqlite3.c:135136-135140`, read not run); story 23-4 AC3 proves it. RFC 5425 has no application acknowledgement, so "acknowledges" needs the story's definition.] |
| **D-23-4-04** | Delivery semantics and buffering | **A** at-least-once, bounded in-memory buffer with the existing sink-down fail-closed error surface (`SiemSinkDown { buffered }`). **B** an on-disk spool | **A** |
| **D-23-4-05** | Rotation versus a lagging sink | **A** the exporter registers a `RotationFloor` at its persisted cursor, which lapses after a bounded period with a journaled `siem.gap` row (so a dead sink cannot defeat FR79's bound). **B** export also reads sealed segments | **A.** B is more code and a second reader of signed segments. State the gap behaviour as a claim boundary. [corrected 2026-11-25: the premise is stale; the export already reads sealed segments with the live file (`crates/maos-audit/src/lib.rs:392-403`, `segment.rs:659-705`), so B is mostly present; rows leave only when a segment expires (`rotation.rs:934-937`). See D-23-4-06 (PROPOSED) in the 23-4 story.] |

**Ruling 2026-11-24: D-23-4-01, D-23-4-02, D-23-4-03, D-23-4-04 and D-23-4-05 are each CONFIRMED by operator 2026-11-24 (as recommended).**

**External services.** A real SIEM is not needed; the fixture is an in-process TLS server (`rcgen` is already a dependency of `maos-bin`). A live collector (Splunk, Elastic, rsyslog) is optional operator lane.

**Hosted-only legs.** None unique; the 22-6 lesson applies: any test that boots a daemon or counts live rows must remove `MAOS_AUDIT_KEY` or tolerate sealing.

### 3.5 `23-5-a2a-v1-agent-card-and-jsonrpc-binding` — FR68, `success-criteria.md:51` · L–XL (largest unknown)

**Re-measured HEAD.**
- Wire: length-delimited JSON-RPC over mTLS TCP (`maos-a2a-tcp/src/transport.rs:1-12`), 4-byte length prefix, 1 MiB cap; TOFU pinning (`verifier.rs`); `build_server_config` at `:1332`. No Agent Card anywhere: `git grep -i 'agent.\?card'` over `crates` and `docs` = 0.
- Intake: `A2ARouterCore::handle_intake` (`maos-a2a-core/src/router.rs:1287`) runs TOFU, boot-nonce restart, consent granter then expiry, fail-closed unclassified consent, accept-allowlist with rupture row, cohort consent verdict; `handle_intake_verified` (`:1750`) binds `frame.from.host_id` to the TLS peer (the cross-host arm). `22-4-directed-task-ingress.md:43` lists the order.
- Product HTTP servers are hand-written on `std::net::TcpListener`: `maos-control/src/lib.rs:834` (loopback only; `:859` refuses a non-loopback bind and an empty bearer), `maos-registry/src/server.rs:136`. No crate in the workspace declares `axum`; `hyper` 1.10.1, `h2`, `http`, `httparse` are in the lock only as transitive dependencies. `hyper` is reachable only through `maos-telemetry`, not linked into the release binary at `38f5f426`.
- No JSON canonicalization (RFC 8785) crate in the lock: I looked for `serde_jcs`, `json-canon`, `serde_json_canonicalizer`, `olpc-cjson`; none found.
- `maos-a2a` (307 tokei) is a loopback adapter and pairing helper; the TCP crate is the live wire.
- Packaging: no port is published by the chart or compose file (§2.2).
- "ACP": `maos-acp` describes itself as "Agent Communication Protocol server (NDJSON over stdio)", "ratified by Zed" (`lib.rs:3-7`); `acp-server` mode is wired at `maos-bin/src/main.rs:9427-9445`. Whether the PRD's "ACP editor surface" (FR9, FR14) is this NDJSON server or Zed's Agent Client Protocol is not stated in the files I read [UNVERIFIED]; the exit session must say which it drives.

**Specification re-read (A2A v1.0.1, tag `3303592588e3`; wire `1.0`).** Breaking changes from v0.3: `SendMessage`, `GetTask`, `ListTasks`, `CancelTask`, `SubscribeToTask`, `GetExtendedAgentCard` renamed; `kind` discriminators removed; enums are `SCREAMING_SNAKE_CASE` (`TASK_STATE_COMPLETED`, `ROLE_USER`); timestamps ISO 8601 UTC with milliseconds; `protocolVersion` moved into each `AgentInterface`; `supportedInterfaces[]` replaces `preferredTransport`/`additionalInterfaces`; **Agent Card signing is JWS (RFC 7515) over an RFC 8785 JSON Canonicalization of the card** (`AgentCardSignature`); security schemes include mutual TLS and OAuth device code; HTTP+JSON paths lost the `/v1` prefix; the card is served at `/.well-known/agent-card.json`; "servers MUST only return tasks visible to the caller". JSON-RPC uses `application/json` (§9.1); a missing `A2A-Version` means 0.3 and must be refused with `VersionNotSupportedError` (§3.6.2); `SendMessage` is blocking by default (§3.2.2). The §8.5 sample card uses `security`, but the normative proto's JSON field is `securityRequirements`.

**Epic 22 dependencies.** `22-4`: inbound requests land as directed tasks (`accept`, `TaskRecord`, durable rows, `GET /v1/tasks/{id}`). `22-4`'s own text: "Peer → Spirit stays on A2A (`router.rs:1287` chain) and, from 23-5 on, lands in the same registry with its own origin." `22-8`: the harness. `22-3`: the chart and compose files need a port. `22-1`: the listener's configuration (Host file amendment).
`23-1` and (D-23-5-02) `23-2` are dependencies of the exit session: the MCP leg is `23-1`; inbound authentication through the OIDC verifier is `23-2`.

**Size forecast.** New crate +1,200…+2,200; `maos-a2a-core` +60…+150; `maos-bin` +250…+500; `maos-journey-test` +150…+250 (the exit); workspace members 60 → 61; no per-crate `kloc.toml` row (decision 11). Kernel 0.

**D-rows.**

| ID | Decision | Options | Recommended |
|---|---|---|---|
| **D-23-5-01** | HTTP stack for the new listener (and its TLS) | **A** hand-rolled HTTP/1.1 like `maos-control`, plus `tokio-rustls`. **B** `hyper` 1.x server (+ `hyper-util`, `tokio-rustls`), new direct dependency in a new crate `maos-a2a-http` behind a `maos-bin` feature. **C** `axum` | **B.** Hand-parsing HTTP on a non-loopback, TLS-facing port is the wrong place to economise; `hyper`/`h2`/`http` are already in the lock, but adding them to the shipped binary is a size and `cargo deny` event (§2.1) |
| **D-23-5-02** | Exposure and caller authentication | **A** off by default; enabled by a Host-file section (ADR-071 amendment); TLS mandatory; callers authenticated by a bearer JWT verified through the 23-2 OIDC verifier, or by mTLS against pinned peer certificates (the existing TOFU store); refuse to bind a non-loopback address without one configured. **B** bearer only. **C** mTLS only | **A.** Both because cohort peers keep mTLS (AC4) and enterprise peers use SSO |
| **D-23-5-03** | Agent Card signing key and canonicalization | **A** a dedicated card-signing key (a file, `0600`, generated at `maos init` or on first enable; not `MAOS_AUDIT_KEY`, not the cohort manifest key), JWS `ES256` or `EdDSA` [algorithm choice for the story], RFC 8785 canonicalization implemented for the card's value space (strings, booleans, integers; floats refused) and tested against the RFC's published vectors. **B** reuse the cohort manifest signer. **C** unsigned card | **A.** Key custody is new surface: it joins `maos_roots`/purge (ADR-067) and the env contract. B couples two trust domains. C is not v1.0 enterprise-ready (signature is a v1.0 theme) and contradicts AC1 |
| **D-23-5-04** | Which Spirits are exposed | **A** a list in the Host-file section, e.g. `expose = ["mira"]`; the card is built read-only from the manifest. **B** a manifest field (a manifest schema bump: schema 8 was ratified for 21-9). **C** every directable cast member | **A.** No manifest-schema change, default none, no per-Spirit opt-in leakage |
| **D-23-5-05** | Inbound authority | **A** a new origin `a2a`, actor = the authenticated peer identity; the task frame is **peer-authored**, not `HumanAuthored`, so it passes the consent chain of `handle_intake` (default deny). **B** reuse the door's operator-authority mint | **A.** B would hand every authenticated remote peer the operator's authority (D-22-4-02 A is explicitly "only the holder of the door bearer"). This is the epic's real security risk; AC2's "consent and log-before-deliver are unchanged" is only true under A |
| **D-23-5-06** | Admission of external peers | **A** an allowlist of peer identities (JWT issuer+subject, or client-cert fingerprint) in the Host-file section; default deny; each admitted peer is a consent subject. **B** any authenticated peer | **A** |
| **D-23-5-07** | Binding subset | **A** JSON-RPC binding; `SendMessage` (non-streaming), `GetTask`, `ListTasks`, `CancelTask` returns not cancelable because 22-4 has no cancellation (D-23-5-20), the signed card; `capabilities.streaming = false`, no push notifications, no extended card; gRPC and HTTP+JSON bindings not offered. **B** also streaming (`SubscribeToTask`, SSE) | **A**, declared in the card so a peer sees the boundary. `A2A-Version` header handling and the v1.0 error taxonomy are in scope |
| **D-23-5-08** | The exit session's "editor over ACP" | **A** drive the repository's `maos-acp` NDJSON server as shipped and say so. **B** implement Zed's Agent Client Protocol (new work) | **A**, with the boundary "compatibility with Zed's Agent Client Protocol is not claimed" unless the operator says the two are one thing |

**Ruling 2026-11-24: D-23-5-01, D-23-5-02, D-23-5-03, D-23-5-04, D-23-5-05, D-23-5-06, D-23-5-07 and D-23-5-08 are each CONFIRMED by operator 2026-11-24 (as recommended).** D-23-5-01 is confirmed at its recommendation B; D-23-5-08 at A with the stated boundary.

**External services.** None required. A conformance run against a third-party A2A peer or the A2A TCK would be the only independent evidence; no such account is needed, but I do not know whether a TCK for v1.0.1 exists [UNVERIFIED]. The exit uses a fixture peer written by the project, so it proves self-consistency, not interoperability: the claim boundary says so (§6).

**Hosted-only legs.** (1) `check-composition-root-completeness` in the `network` / default / `--no-default-features` combinations (the PR #54 round-1 failure class: new code compiled by default but not under another feature set). (2) The new crate: workspace-count tests, `kloc` row, `check-service-boundary`, dependency-closure (`check-dependency-closure`: HTTP and JWS crates must stay out of `maos-kernel-core` and `maos-domain`), `cargo deny`. (3) `prove-compose.sh` / `prove-helm.sh` (docker, kind, helm): the listener needs a Service, a `containerPort`, a NetworkPolicy question and a compose `ports:` entry, all of which only hosted legs exercise. (4) The systemd unit and the deb witness do not change unless the unit gains address restrictions [UNVERIFIED: I found none]. (5) `air-gap-netns-witness` must still show zero outbound connections with the listener *disabled* (default).

### 3.6 `23-6-enterprise-posture-in-air-gap` — FR76 (air-gap) · M — **re-scope**

**Re-measured HEAD and the premise.**
- `network` feature (`crates/maos-bin/Cargo.toml`) lists `dep:maos-sso` and `dep:maos-siem`; `air-gap = []` (`:36`); `default` (`:15`) includes `online-adapters`. **`maos-secrets` is not optional** (`:67`, `features = ["encrypted-file"]`; keyring stack added for unix at `:138`), so the runbook's sentence that `maos-secrets` is "compiled out of `air-gap` builds" (`ent-1-enterprise-daemon-posture.md:206`) is stale. The `enterprise_identity` module requires `network` (`lib.rs:48-49`).
- **The air-gap doctrine distinguishes the deployment from the compile-shape control.** `docs/runbooks/ag-1-air-gap-deployment.md` (D-20-2-01 A): *deploy the shipped default build in a host-enforced network namespace*; "network isolation, not a feature flag, is the security boundary"; `--no-default-features --features air-gap` "is a **compile-shape control only**", whose `run` refuses with `BuildShapeUnsupported` (exit 2) (`main.rs:1579-1587`). The `main()` for that build offers only `init`, `run` (refused), `backup`, `audit`, `install`, `purge` (`main.rs:1479-1521`; `verbs.rs:94-136`). The bootable removability profile is the separate build without `online-adapters` under D-23-6-01 A.
- The enterprise posture *already* works in the default build when run under a network namespace: static-JWKS SSO, at-rest seal (local master key) and the SIEM file sink are all environment-driven and need no network. What has never been proved is that, under the netns witness, with the enterprise groups configured, the daemon makes no outbound connection.

**Epic 22 dependencies.** `22-3` (image), `22-2` (service) are how an air-gapped operator runs it; the `air-gap-netns-witness` hosted job (`discipline.yml:5022-5045`) is the existing behavioural proof.

**Size forecast.** `maos-bin` +80…+250 (feature restructuring, config refusals, tests); Cargo-feature edits; docs. Kernel 0.

**D-rows.**

| ID | Decision | Options | Recommended |
|---|---|---|---|
| **D-23-6-01** | What "air-gap build" means for FR76 | **A** the shipped default build under the host's network namespace is the deployment (D-20-2-01 A stands); `23-6` (i) proves the enterprise posture with static keys, seal and file sink under the netns witness with zero outbound connections, (ii) introduces one compile-time umbrella feature, `online-adapters`, for the adapters that dial out (OIDC discovery, MCP OAuth, the TLS SIEM sink, OTLP, the A2A HTTP listener), (iii) keeps a CI-built profile `network` without `online-adapters` as the compile-time proof that they are removable, (iv) leaves `--no-default-features` as the compile-shape control. **B** make the `--no-default-features` build bootable with the enterprise posture (reverses D-20-2-01 A and ADR-067's air-gap doctrine). **C** A and B | **A.** B is an operator-level reversal and would need a new ADR; C doubles it. The epic's AC1 then reads: "a build without `online-adapters` boots, accepts SSO with static keys, the seal and the file sink, and the online adapters are absent" |
| **D-23-6-02** | Feature topology, **decided before any other Epic 23 story writes code** | **A** one umbrella, `online-adapters`, in `default`; each adapter's code sits behind it from its first commit. [2026-11-25 reading, from story 23-0: `online-adapters = ["network"]` and `default = ["network", "online-adapters", "wasm-host"]`; **`network` does NOT enable the umbrella**, otherwise the D-23-6-01 A (iii) profile "`network` without `online-adapters`" cannot be built. Replaces "in `default` through `network`".] **B** one feature per adapter (five) | **A.** Lesson 1 of PR #54 (a gate not behind the feature that owns it) is the cheapest failure to avoid: fewer features means fewer combinations to build, and 23-6 then reduces to the witness, the runbook correction and the posture claim. The KMS (23-8) is the sixth adapter behind the umbrella (D-23-8-09 A, 2026-11-25) |

**Ruling 2026-11-24: D-23-6-01 and D-23-6-02 are each CONFIRMED by operator 2026-11-24 (as recommended).**

**Hosted-only legs.** `air-gap-netns-witness` (needs `sudo -n`, `unshare`, `setpriv`, `strace`; the runbook says a local missing prerequisite returns 77 "NOT RUN" and "is not passing evidence"). It consumes the dev-signed `release-dry-run` default binary. The enterprise-posture extension must run there. Pre-verify what can be: the posture boot with the enterprise groups set, run under `strace -f -e trace=network` if this host permits it [UNVERIFIED: no sudo here].

### 3.7 `23-7-peer-identity-rotation` — 21-3 AC2–AC4, 14-2 clause (c.2) · M

**Re-measured HEAD.**
- `swap_serving_cert` is at `maos-a2a-tcp/src/transport.rs:548` (doc `:538-547`: "there is NO production caller"); drift: epic cites `:541`. Callers: `t_14_2_rotation_scene.rs:210`, `t_10_4b_rotation_real_timing.rs:539,1241` (tests only).
- [corrected 2026-11-25 by the 23-7 story: `transport.rs:548` is confirmed; the refusal path is `:1015-1074`, `build_server_config` `:1332-1354`.]
- `RELEASE-HOLDS.md:110` (row 2: clause (c.2) "stands: `swap_serving_cert` has no production caller") and `:240` (the clause text); target `23-7`. [corrected 2026-11-25 by the 23-7 story: the clause (c.2) text is at `RELEASE-HOLDS.md:254-264`, not `:240`. `23-7` also closes row 20 (`:128`) and row 12 clause (iii) (`:90`).]
- 21-3 AC1 landed: `FilePinStore` (`maos-persistence`), `main.rs:13244`, `maos-bin/tests/durable_pins_21_3.rs`. `T_grace`: `main.rs:13393` `cold_deployment_t_grace()`.
- ADR-063 is **ratified** (2026-09-08, Story 15-5): "unconditionally chooses SAN" listen-side scoping and a typed post-grace reason (`RuptureReason::CertPostGraceReject`, not yet present: `git grep CertPostGraceReject` = 0). The epic's D-row (enterprise PKI versus the choreography) therefore *amends a ratified ADR* if it chooses PKI.
- AC2 text of 21-3 raises `T_grace` to about 65 s and re-derives two 14-2a legs (`cert_rotation_trigger_14_2a.rs:720-732`, `maos-cohort/tests/cert_rotation_14_2a.rs:723-742`, a Blocking equality leg) [line numbers are the epic's, from 2026-11-12; not re-counted]. [corrected 2026-11-25 by the 23-7 story: `cert_rotation_trigger_14_2a.rs` is 336 lines, so `:720-732` does not exist; its legs are at `:220` and `:249-275`; the cohort leg `:723-742` is correct (fn at `:724`).]
- **Gate trap (recorded 2026-11-25 by the 23-7 story).** The `"063"` arm in `xtask/tests/decision_adrs_and_provisioning.rs:588-614` requires `CertPostGraceReject` to be absent and the flat listen-side literal to be present. It must change in the same commit as the code, or the gate goes red.

**Epic 22 dependencies.** `22-1` boot reconciler; `22-2` service reload (`ExecReload`); an operator verb would be an ADR-062 mutating door verb (no principal until `24-1`). [corrected 2026-11-25 by the 23-7 story: no `ExecReload` exists (`maos.service` runs `maos serve`; the cohort daemon runs as `MAOS_ONE_SHOT=cohort-a2a-daemon`). ADR-062 (lines 61-64, 193, 234-235) says serving-leaf replacement never gains an operator POST mutation route, so a door verb would amend ratified ADR-062 (D-23-7-02 open, PROPOSED).]

**Size forecast.** `maos-bin` +150…+350; `maos-a2a-tcp` +80…+200; `maos-cohort` +100…+250 (if the choreography); `maos-a2a-core` +30…+80; `maos-domain` +3…+10 (the variant). Kernel 0 (`RuptureReason` lives in `maos-domain`).

**D-row.**

| ID | Decision | Options | Recommended |
|---|---|---|---|
| **D-23-7-01** | Who issues and rotates peer certificates | **A** the enterprise's own PKI: MAOS loads certificate and key from operator-managed files and reloads them through a production trigger (a door verb callable from `ExecReload`, or a signal) that calls `swap_serving_cert`; the signed-manifest choreography stays for pin promotion; the typed post-grace refusal (`CertPostGraceReject`) is still added. Requires an **ADR-063 amendment** (SAN scoping becomes a PKI profile, not a MAOS-issued leaf). **B** complete 21-3 AC2–AC4 as written: manifest reissue drives `swap_serving_cert`, `T_grace` ≈ 65 s, SAN-scoped listen side, every peer leaf reissued | **A.** Enterprise-Fit buyers run a PKI; B is the larger, hosted-heaviest option (cohort scenes, two Blocking timing legs) and was already moved out of GA for cost. The post-grace typed refusal is required either way (epic AC1) |

**Ruling 2026-11-24: D-23-7-01 is CONFIRMED by operator 2026-11-24 (as recommended).**

**External services.** None. Tests use `rcgen`.
**Hosted-only legs.** The `maos-a2a-tcp` rotation scenes (`t_14_2_rotation_scene`, `t_10_4b_rotation_real_timing`, `t_14_2a_*`) are timing tests; PR #54 lesson 4 applies: no fixture may assume elapsed time; hold a gate instead. Pre-verify by running the touched `maos-a2a-tcp` and `maos-cohort` tests locally, three times.

### 3.8 `23-8-external-kms-adapter` — decision 3 · S–M

**Re-measured HEAD.**
- The port: `KeyManagementPort` (`maos-domain/src/ports/key_management.rs:21`), sync, three methods: `wrap_data_key`, `unwrap_data_key`, `is_healthy`; errors `KmsError` (`Unavailable`, `MalformedKey`, `Crypto`, `MalformedPayload`).
- Reference adapter `LocalMasterKeyKms` (`maos-secrets/src/lib.rs:422`), `seal_at_rest` (`:462`), `open_at_rest` (`:528`); the composition root builds it from `MAOS_KMS_MASTER_KEY` (`enterprise_identity.rs: build_local_kms`, `env_contract.rs:557`). `seal_row_at_rest` (`enterprise_identity.rs:278`) checks `is_healthy()` **on every sealed write** and refuses with `KmsSealedWriteRefused` when down.
- `is_healthy` is called synchronously on the write path; a network-backed adapter needs a cached health state with a bounded timeout, or every write stalls.
- **No production reader of sealed rows.** `git grep open_at_rest` outside tests finds only `EncryptedFileSecretStore` (`maos-secrets/src/lib.rs:352`); `maos-loom-lite/src/seal.rs:118` says "the paired unseal lives at the composition root, out of scope". So the "unwraps through it" half of AC1 is provable through `EncryptedFileSecretStore` and a seal→open round trip, but sealed Collective rows are write-only in the product today [UNVERIFIED: I searched `maos-bin` and `maos-loom-lite` source only].
- **[2026-11-25] Findings of the 23-8 story (re-measured at `576bce70`; not seen here).** (1) **Serve-path plaintext leak:** the serve `main()` installs the loom-lite seal hook only if `at_rest_seal_hook()` is `Some` (`main.rs:2474-2480`), and that returns `None` when KMS is not healthy at that moment (`enterprise_identity.rs:467-481`), so a configured KMS that is down or malformed yields plaintext Collective rows; the cohort daemon refuses this (`main.rs:13054-13062`). ADR-051 forbids it: D-23-8-07 A. It goes into the release notes. (2) **Encrypted-file coupling:** `MAOS_SECRETS_BACKEND=encrypted-file` requires the local master key (`main.rs:3796-3815`) and the secret store is built after the enterprise runtime (`:2287`): D-23-8-08 A. (3) **KMS behind `online-adapters`:** D-23-6-01 A's list omits the KMS although it dials out: D-23-8-09 A. Also: `IoSubsystemAdapter` has no timeouts (`io/mod.rs:70-74`), so "timeouts bounded" needs a maos-secrets transport (D-23-8-06 A); a typed `422` refusal must not flip health (D-23-8-10 A narrows D-23-8-03).
- `examples/` holds `example-spirit`, `example-spirit-ts`, `incident-triage-ts`, `workflows`; `examples/*` is excluded from kloc by design (Epic 15–21 preflight R2 §2).

**Epic 22 dependencies.** None.

**Size forecast.** `maos-secrets` +250…+450 (HTTP adapter over an injected `IoSubsystemPort`, health cache, `maos.kms.v1` encoding); `maos-bin` +50…+120; `examples/` outside kloc. Kernel 0. No new dependency if the adapter uses `IoSubsystemPort`.

**D-rows.**

| ID | Decision | Options | Recommended |
|---|---|---|---|
| **D-23-8-01** | Endpoint transport and trust | **A** HTTP(S) JSON to an operator-run endpoint: loopback `http` allowed, any other host requires `https` plus an optional bearer from the `SecretStore`; D-23-1-04 policy; timeouts bounded. **B** Unix-domain socket (the `IoSubsystemPort` does not support it; a new transport). **C** https only | **A** |
| **D-23-8-02** | Wire format and the reference sidecar's KMS | **A** a tiny MAOS-defined, versioned `maos.kms.v1` (`POST /wrap`, `/unwrap`, `GET /health`, base64 fields); reference sidecar for **OpenBao Transit** (open-source Vault fork) under `examples/`. **B** speak Vault Transit directly. **C** a PKCS#11/SoftHSM sidecar | **A + OpenBao.** The sidecar translates; the release binary carries no vendor API (decision 3, "ruling `drop` stays true"). OpenBao is licensed for this use (MPL-2.0 [UNVERIFIED: check at story creation]) and needs no account |
| **D-23-8-03** | `is_healthy` semantics | **A** a periodic probe (default 10 s, 2 s timeout) sets a cached state; a failed wrap/unwrap flips it down at once; the injected clock makes tests deterministic. **B** probe on every call | **A.** B stalls every sealed write on a slow endpoint |
| **D-23-8-04** | Selection and conflict | **A** `MAOS_KMS_ENDPOINT` beside `MAOS_KMS_MASTER_KEY`; both set is a boot refusal. **B** endpoint wins silently | **A** |
| **D-23-8-05** | AC1's "unwraps" and sealed-row readers | **A** prove wrap and unwrap through the endpoint with a seal→`open_at_rest` round trip and the `EncryptedFileSecretStore`; label sealed Collective rows write-only in the claim boundary until a reader exists (lane rule 5). **B** add a production reader in this story | **A** (B is a new feature with its own claim) |

**Ruling 2026-11-24: D-23-8-01, D-23-8-02, D-23-8-03, D-23-8-04 and D-23-8-05 are each CONFIRMED by operator 2026-11-24 (as recommended).** D-23-8-02 is confirmed as A + OpenBao. **Ruling 2026-11-25: D-23-8-06…10 (opened by the 23-8 story) are each CONFIRMED A (as recommended); D-23-8-10 A narrows the wording of D-23-8-03 ("a failed wrap/unwrap flips it down" becomes: availability failures only).**

**External services.** The reference sidecar's live proof needs an OpenBao container image pull (network, no account). The hermetic exit for AC1 uses an in-process fixture endpoint; the sidecar run is a hosted or operator leg.

**Hosted-only legs.** `kms-fault-inject` and `check-enterprise-identity` (`release-graph-absence`) must stay green; the `examples/` sidecar needs no release job. A container-based sidecar proof (docker pull of an OpenBao image) would be a new hosted-only leg; avoid wiring it into a required gate (lean-gates admission rule: a new guard enters as `nightly`).

## 4. Cross-cutting D-rows

| ID | Decision | Options | Recommended |
|---|---|---|---|
| **D-23-0-01** | `maos-bin` growth (forecast +1,070…+2,470 against about 649 of headroom under the 45,500 ceiling) | **A** raise the ceiling per story as 22-6 did ("increase the limit", 2026-11-23): the story states measured need, the operator rules. **B** carve the enterprise adapters into a new crate so `maos-bin` stays a composition root (each new crate costs a row and a count bump; rule 1 already allows adapters outside the kernel). **C** wait for lean-gates D7 (no per-crate ceilings) | **A now, C when ruled.** B is better engineering but changes crate topology mid-lane; revisit at the Epic 23 retrospective |
| **D-23-0-02** | One shared outbound-endpoint policy (D-23-1-04) | **A** one small module reused by 23-1, 23-2, 23-3, 23-4, 23-8, landed by the first story that needs it, with a plant for each class (loopback, link-local, private, redirect, http). **B** each story inlines its own | **A.** Five inlined copies would each need their own SSRF plant and would drift. [2026-11-25: §7.1 Wave 0 supersedes "23-2 lands it first": `23-0-online-adapters-skeleton-and-outbound-policy` lands it, and 23-2 is its first consumer. Home: `maos_domain::outbound`. Under D-23-0-03 A (2026-11-25) it also replaces Worker egress's `public_ip` classifier (`maos-egress/src/proxy.rs:1087-1117`), which this preflight did not see.] |
| **D-23-0-03** | *(opened by story 23-0, 2026-11-24)* Worker egress already has an outbound IP classifier (`public_ip`); D-23-0-02 A would create a second | **A** one classifier: egress calls `maos_domain::outbound::classify_ip(..) == IpClass::Public`, `public_ip` is deleted, ADR-061 gets an amendment. **B** leave egress alone. **C** B plus an equivalence test | **A.** CONFIRMED A by operator 2026-11-25 |

**Ruling 2026-11-24: D-23-0-01 and D-23-0-02 are each CONFIRMED by operator 2026-11-24 (as recommended).** D-23-0-01 is confirmed at "A now, C when ruled"; decision 11 (WP-23, PR #56) is now ruled, so D-23-0-01 resolves as C: no non-kernel ceiling exists to raise. **Ruling 2026-11-25: D-23-0-03 is CONFIRMED A (as recommended).**

ADR numbering: next free number on `main` is `ADR-073`; whether 22-7..22-9 take it is [UNVERIFIED]. Re-check `docs/adr/` at branch time. Amendment ownership for ADR-051 is in §7.3.

## 5. Hosted-only legs and how to pre-verify them

PR #54 needed four hosted rounds: (1) `check-composition-root-completeness` (feature combination), (2) `dh_installsysusers` absent at debhelper compat 13, (3) ambient `MAOS_AUDIT_KEY`, (4) a restart test relying on elapsed time, `witness-deb.sh` comparing whole `agents` lines, and config-files state after `dpkg -r`. Epic 23 touches **no deb/rpm/arch/systemd surface** except through `23-5`'s port (compose/Helm) and `23-6`'s witness, so the packaging class is small. The feature-combination and ambient-environment classes are large.

### 5.1 Local gate list, run before each PR (one cargo process per agent)

Environment per the PR #54 rules: `unset CI GITHUB_ACTIONS MAOS_17_2_CGROUP_MODE; export CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/mnt/build/cargo-maos-<name> MAOS_FIXTURE_DIR=$CARGO_TARGET_DIR/maos-fixtures`; `cargo run --locked -q -p xtask -- build-test-fixtures` before `maos-bin` tests.

| # | Check | Command | Catches |
|---|---|---|---|
| 1 | Feature builds | `cargo check --locked -p maos-bin` (default) ; `… --features network` ; `… --features wasm-host` ; `… --no-default-features` ; and `--no-default-features --features network,wasm-host` (= "without `online-adapters`"). [2026-11-25: with the defaults on, the first three are the same build; the distinct CI shapes are default, `--no-default-features --features network` (`discipline.yml:1046`), `--no-default-features` (`:691`), `--no-default-features --features air-gap` and the new `network,wasm-host`. No leg builds `wasm-host` without `network`.] | round-1 class: code not behind the feature that owns it |
| 2 | Composition-root completeness | `cargo run --locked -q -p xtask -- check-composition-root-completeness` | the same, in the form CI runs |
| 3 | Env contract | `cargo run --locked -q -p xtask -- check-env-contract` | every new `MAOS_*` name registered (165 at `38f5f426`); D-23-5-16 A keeps the count unchanged for 23-5. |
| 4 | Enterprise identity gate | `check-enterprise-identity` (ADR-051; seven legs) | 23-2/4/6/8 |
| 5 | kloc | `kloc-check --json` | ceiling breaches before CI |
| 6 | Audit-key run | the touched `maos-bin` tests once with a random 0600 hex `MAOS_AUDIT_KEY` file set | round-3 class: sealing moves rows out of the live log. Mandatory for 23-3, 23-4 |
| 7 | Size | `cargo build --release -p maos-bin` then strip and compare with `tests/integration/release-size-limit` | mandatory for 23-3 (D-23-3-01) and 23-5 (D-23-5-01) |
| 8 | Dependency checks | `cargo deny check` if installed; `check-dependency-closure` | new crates |
| 9 | Timing | run each touched timing test three times; derive in-flight state from a held gate, not elapsed time | round-4 class (restart test) |
| 10 | Scripts | any script comparing `maosctl agents` output parses id and state columns only | round-4 class |

### 5.2 Hosted-only legs per story

| Story | Hosted-only legs | Pre-verification possible here |
|---|---|---|
| `23-1` | `fuzz-build` and release-size check | checks 1–3; fixture AS/MCP in-process |
| `23-2` | none unique | checks 1–4 |
| `23-3` | `otel-airgap` under strace (`discipline.yml:5426-5441`); stripped-size and `cargo deny` on the release build; macOS compile of new crates [UNVERIFIED] | check 7 locally; `cargo test -p maos-telemetry --test otel_gates gate_otel_airgap_` if `strace` exists here [UNVERIFIED] |
| `23-4` | none unique | checks 1, 6 |
| `23-5` | `prove-compose.sh` (docker/compose), `prove-helm.sh` (kind/helm) with the new port; new-crate gates; `air-gap-netns-witness` with the listener off | render the chart (`helm template`) and the compose file text locally if `helm` is installed [UNVERIFIED]; the container legs themselves are hosted-only. **Reason from text:** the listener defaults off, so the chart and compose need the port only when the operator enables it: ship the Service/port as an opt-in values block so the default render is unchanged and the existing proofs do not move |
| `23-6` | `air-gap-netns-witness` (needs `sudo -n`, `unshare`, `setpriv`, `strace`, the dev-signed default binary) | none: no sudo on this host. The extension is the story's one unavoidable hosted round |
| `23-7` | cohort/a2a-tcp rotation scenes (timing) | checks 9, repeated runs |
| `23-8` | none required; an optional OpenBao container proof (do not gate on it) | in-process fixture endpoint |

### 5.3 Budget

Budget one hosted round for the first PR that carries the `online-adapters` feature skeleton (feature-combination class), one for `23-5`'s container legs, one for `23-6`'s netns witness. A plan that keeps the first two stories' hosted legs separate from the others should land the other six stories in one or two rounds [INFERENCE from PR #54: rounds 2 and 4 came from packaging, rounds 1 and 3 from features and environment].

## 6. What Epic 23 claims for the next minor release, and the boundaries it adds

**One minor release for the whole epic** (decision 1), cut when the exit `cargo test -p maos-journey-test --test interop_session_23` is green and every landed story has its hosted legs green. The version number is the minor after Epic 22's [UNVERIFIED: `v1.0.0` is not yet tagged at the last tracker read, and Epic 22's release is not cut]. No partial release if `23-5` slips; the epic's exit is `23-5`'s.

**Claims** (each tied to the recommended D-rows):
1. MAOS authenticates to an MCP server that advertises OAuth protected-resource metadata, using client credentials with a pre-registered client, a pinned issuer and the RFC 8707 `resource`; tokens are never sent to another server or authorization server.
2. SSO accepts OIDC discovery with key rotation and fails closed past a TTL; a per-request assertion can be supplied through one carrier.
3. OTLP export of GenAI-convention spans projected from redacted rows, one trace per task whose token counts equal the cost frames; off means no socket.
4. SIEM export over TLS (RFC 5425 syslog) with a persisted cursor: at-least-once, no re-send of acknowledged rows across a restart.
5. An opt-in A2A v1.0 listener serves a signed Agent Card for each exposed Spirit and accepts `SendMessage`/`GetTask` from admitted peers as directed tasks with their own origin; the cohort mTLS wire is unchanged.
6. The enterprise posture (static-key SSO, at-rest seal, SIEM file sink) boots and runs in a build without the online adapters and under a network namespace, with zero outbound connections in the witness.
7. The host's own peer certificate can be rotated in production, and a post-grace refusal is typed (closes clause (c.2), `RELEASE-HOLDS.md:110,240`).
8. At-rest sealing can use an external KMS through one generic endpoint; no vendor backend is in the binary.

**Claim boundaries to add** (`RELEASE-HOLDS.md` rows, `STABILITY.md` where the surface is stable):
- MCP: the client-credentials extension only; no user-delegated browser flow, no Client ID Metadata Documents, no dynamic registration; stdio servers use environment credentials; eight named servers; credentials are long-lived secrets and compromise is silent until rotated.
- OIDC: no SAML, no SCIM; the principal is asserted, **not authenticated at the door** until `24-1`.
- OTel: GenAI conventions are Development status and pinned by tag; spans appear after their rows commit; no content attributes ever; wall-clock placement has a stated skew bound; a vendor collector is not part of the exit.
- SIEM: syslog over TLS only; at-least-once; a sink down longer than the floor's lapse produces a journaled gap and rows sealed into segments before delivery are not re-exported. [corrected 2026-11-25 by the 23-4 story: the export reads sealed segments with the live file, and rows leave the view only when a segment expires (opt-in, 90-day minimum, no floor, `rotation.rs:934-937`); see D-23-4-06 (PROPOSED).]
- A2A: JSON-RPC binding subset only; no streaming, push notifications, extended card, gRPC or HTTP+JSON bindings; verified against project fixtures, **not against a third-party peer or a conformance suite** [UNVERIFIED that one exists for v1.0.1]; the listener is off by default; external peers are default-deny; the card signature proves possession of the card key, not the identity of the operator.
- Air-gap: the deployment is still the default build under a network namespace; `--no-default-features` stays a compile-shape control.
- Peer rotation: depends on D-23-7-01; under A the certificate lifecycle is the operator's PKI.
- KMS: sealing scope is ADR-051's (loom-lite Collective rows and identity rows), not the Transparency Log; sealed Collective rows are write-only until a reader exists; the example sidecar is not a release artifact and is not security-reviewed.
- Throughout: assurance is AI-agent review only; no external penetration test; no ECCN determination (`RELEASE-HOLDS.md`).

**Claims to retire** when the stories land: `ent-1-enterprise-daemon-posture.md:180` (process-local watermark) and `:182` (air-gap cannot take this posture; also stale on `maos-secrets`); `RELEASE-HOLDS.md:110` row 2 and `:240` (c.2); the "no Agent Card" and static-bearer statements; `prd/success-criteria.md:50` (three-protocol coherence) once the exit is green.

## 7. Ordering and parallelization (to minimise hosted rounds)

### 7.1 Order

0. **Before any Epic 23 branch:** the operator confirms the 22-7..22-9 D-rows and the 22-9 kernel +11, and those branches merge (or are consciously held). Epic 23 branches cut from that main. D-23-6-02 (the feature topology) and D-23-0-02 (the shared outbound policy) are taken first.
1. **Wave 0 (one small commit, any lane):** story `23-0-online-adapters-skeleton-and-outbound-policy` (ready-for-dev, D-rows confirmed 2026-11-25): the `online-adapters` feature skeleton in `maos-bin/Cargo.toml` (`online-adapters = ["network"]`, in `default`; `network` does not enable it), the shared outbound-policy module (`maos_domain::outbound`) with its plants, Worker egress moved onto the same classifier (D-23-0-03 A), and the ADR/RELEASE-HOLDS amendment headings carrying 23-0's own content, in one PR with check 1–3. This is the round that proves the feature combinations once. Wave A: `23-8` and `23-2` are ready-for-dev (D-rows confirmed 2026-11-25).
2. **Wave A (library stories, no packaging, one PR):** `23-8` (self-contained in `maos-secrets`), `23-2` (`maos-sso`), then `23-1` (`maos-mcp`; reuses 23-2's policy and the `ConformantMcp` fixture).
3. **Wave B (audit-reading stories, one PR):** `23-4` then `23-3`. Both read the merged segment view; do `23-4` first so the cursor/floor idiom exists for the projector.
4. **Wave C (cohort wire):** `23-7`, its own PR so a timing failure there cannot hold waves A and B.
5. **Wave D (the packaging-touching stories, last):** `23-5` (needs `23-1`; uses `23-2` for inbound auth), then `23-6` (witness and docs, which needs every online adapter to exist so the umbrella feature is complete). The exit test lands with `23-5`.

### 7.2 Parallelism

Independent after Wave 0: `23-8`, `23-2`→`23-1`, `23-4`, `23-3` (starts with its measurement and clock questions), and `23-5`'s new crate and card/JCS work (no shared files until integration). `23-5`'s integration waits for `23-1`, `23-2`, `22-4`. The old "`23-6` waits for everything" ordering was superseded by D-23-6-03 A (2026-11-26): start after `23-2`, with later adapters adding their own matrix and witness rows. `23-7` implementation is paused pending protocol/state-machine design and independent GPT adversarial review. Practical limit: one cargo process per agent and one integration owner for the hot files below. Do not run more than four story lanes at once.

### 7.3 Hot files (one integration owner)

`crates/maos-bin/src/{main.rs, enterprise_identity.rs, env_contract.rs, host_config.rs, operator_door.rs, supervision.rs, lib.rs}`, `crates/maos-bin/Cargo.toml`, `Cargo.lock`, `RELEASE-HOLDS.md`, `docs/adr/ADR-051-…md`, `docs/runbooks/ent-1-…md`, `xtask/kloc.toml` (edited through the repo's tooling, never by raw read here). The ADR-051 amendment is written by `23-2`, `23-4`, `23-6`, `23-8`: each appends its own dated "Amendment — Story 23-N" section in landing order (the ADR-062 pattern from 22-4); do not edit one shared section. `RELEASE-HOLDS.md` took conflicts in PR #54 and in the 22-7..22-9 merge; each story adds its rows only when it lands, in landing order, by the integration owner.

### 7.4 Stop conditions

Stop and ask rather than widen scope if: a story needs a kernel-core line (it is the `IoSubsystemPort` and `TraceSink` seams that would tempt it; the one exception is `23-0b`, PROPOSED D-23-0b-01 A, not ruled, forecast +22…+40 lines in `io/mod.rs`, and it stops for the operator's ruling like any other kernel line); a release-binary size breach; [2026-11-25: there is no non-kernel ceiling to pass after decision 11; the kernel row (24,000) is the only size stop] a D-row's recommended option fails in the story's first measurement.

## Stories created 2026-11-25

- `23-3-otel-wiring-and-genai-projection`: open PROPOSED D-rows D-23-3-06…15 (none ruled; the story stays `backlog`).
- `23-4-siem-network-sink-and-durable-watermark`: open PROPOSED D-rows D-23-4-06…15 (none ruled; the story stays `backlog`).
- `23-7-peer-identity-rotation`: open PROPOSED D-rows D-23-7-02…11 (none ruled; the story stays `backlog`).

## 8. Not verified

- Every hosted behaviour (deb/rpm/arch, systemd, cgroup, container, kind/helm, strace, netns); no hosted run read.
- Per-crate kloc **ceilings** except the three named in the Epic 22 landing record and one `grep` hit for `maos-telemetry` (650); whether kloc counts test code; how much of the current kloc is the 22-7..22-9 merge in progress.
- Release binary size after Epic 22 (last record 37,162,512 bytes at the 21-9 candidate), and the size effect of the OTLP, `hyper` and JWS/JCS code.
- Whether `VACUUM INTO` preserves row order (assumed; D-23-4-03 requires a planted test); whether TL `timestamp_ns` is monotonic or wall-clock. [corrected 2026-11-25: `VACUUM INTO` copies rowids in bundled SQLite 3.45.0 (`sqlite3.c:135136-135140`, read not run; story 23-4 AC3 proves it); `timestamp_ns` is wall-clock `SystemTime` (`transparency_log.rs:3558-3566`).]
- Whether any production reader of sealed Collective rows exists outside `maos-bin` and `maos-loom-lite` source.
- What "ACP" means in the PRD (the repository's NDJSON `maos-acp` versus Zed's Agent Client Protocol).
- The 22-8 helper names (unmerged), whether 22-4 supports task cancel (for D-23-5-07), the next free ADR number after 22-7..22-9, A2A 1.0.1 patch-level differences from 1.0, the existence of a v1.0.1 conformance suite, OpenBao's license, and the v1.x version number of the Epic 23 minor release.
- Specifications were read from public pages on 2026-11-24 and are not pinned by commit here; each story pins its own.
- Counts: members of the workspace at `576bce70` (48 `crates/*` plus `xtask`: `grep -c "crates/" Cargo.toml` printed 48); env-contract entries: 159 (`check-env-contract --json` at `576bce70`, 2026-11-24; this document first said 156 from the Epic 22 landing record).

### Review of 23-0 (2026-11-25)

An independent security review of 23-0 (PR #59) found no P0. P1: DNS rebinding for host names (the policy vets every DNS answer but the kernel IO adapter resolves the name again); recorded as RELEASE-HOLDS 23-0.a and carried by `23-0b` (PROPOSED, D-23-0b-01…07 not ruled). P2: loopback-by-name, fixed. Five P3 findings were fixed or recorded. Source: the review report and the 23-0 / 23-2 / 23-8 stories; this record did not re-read the code.
