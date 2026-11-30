# Epic 23 — Standards Interop (W8)

**Status:** `backlog` — created by correct-course 2026-11-13 (`sprint-change-proposal-2026-11-13.md` §4–§6, operator-approved 2026-11-13). Second epic of the Enterprise-Fit lane (Epics 22–26). The lane starts after `v1.0.0` (decision 1); one minor release per epic. `sprint-status.yaml` is authoritative for status.

**Wave:** W8; 10 stories (Wave 0 `23-0` and its follow-up `23-0b`, plus `23-1`…`23-8`), ≈ 11.25 median-story units before `23-0` (S) and `23-0b` (S) `[INFERENCE]` · **Makes true:** MCP authorization, A2A v1.0, OpenTelemetry, OIDC discovery, network SIEM, external KMS, the enterprise posture in air-gap builds.

**Closes:** FR67 and NFR-Sec-20 (MCP authorization), NFR-Sec-18 extension (OIDC discovery), FR69, NFR-Obs-2 live and NFR-Obs-6 (OpenTelemetry), NFR-Aud-11 network half (SIEM), FR68 and `prd/success-criteria.md:51` (A2A v1.0; the one-session witness, ex 21-8), FR76 (air-gap), decision 3 (external KMS adapter); 21-3 AC2–AC4 and clause (c.2) of `RELEASE-HOLDS.md` § "Story 14-2 — mTLS rotation honesty clauses" (own-leaf rotation has no production caller) → `23-7`.

**Closes (added 2026-11-25, from the 23-7 story):** `23-7` also closes `RELEASE-HOLDS.md` row 20 (`:128`) and row 12 clause (iii) (`:90`), besides 21-3 AC2–AC4 and clause (c.2). **Stories created 2026-11-25:** `23-3`, `23-4`, `23-7` (open PROPOSED D-rows: D-23-3-06…15, D-23-4-06…15, D-23-7-02…11; none ruled; the stories stay `backlog` until they are).

**Hermetic exit command (CI, no secrets; red until green):**

```
cargo test -p maos-journey-test --test interop_session_23   # 1 — one session with an editor over ACP, an authorized MCP server and an A2A v1.0 peer; absorbs 21-8 (23-5 AC5)
```

**Exit-block provenance (measured at `1a57035e`):**
- Line 1 — `interop_session_23` is created by 23-5 AC5 (applied clarification, 2026-11-13: the proposal names no creating story; `23-5` closes `prd/success-criteria.md:51` and absorbs 21-8). **HEAD: red** — no such test target (`ls crates/maos-journey-test/tests` has no `interop_session_23.rs`); `cargo test` exits non-zero. Green when the one session of 23-5 AC5 passes against fixture servers.
- Shape: one `cargo test` line with a trailing `#` comment; no secret, key, human, wall-clock or network (the authorization server, MCP server and A2A peer are fixtures).

**Kernel-Δ:** forecast 0 for every story except 23-0b. 23-0b (outbound connection binding, PROPOSED D-23-0b-01 A, not ruled) is the one seam that may change `crates/maos-kernel-core/src/io/mod.rs` (forecast +22…+40 kernel lines); every other Epic 23 story keeps kernel 0. Kernel envelope (operator ruling 2026-11-24, ADR-069 amendment in the WP-23 PR): alarm 23,000, row 24,000. The non-kernel kloc ceilings are removed (decision 11, WP-23 PR #56): there is no per-crate ceiling to raise; only the kernel row stays.

**Lane rules (proposal §4, binding for Epics 22–26).** (1) Adapters stay outside the kernel behind existing ports; `24-3` is the only kernel-touching story. [2026-11-25, PROPOSED not ruled: `23-0b` is the one further exception, limited to the `IoSubsystemPort` seam in `io/mod.rs` (+22…+40 kernel lines, forecast), pending the operator's ruling on D-23-0b-01 A; all other Epic 23 stories keep kernel 0.] (2) No new `xtask` gate; an exit is a `cargo test` target or a `maos` verb created by a named AC. (3) One hermetic exit per epic. (4) Each external standard is pinned by version in its story, which re-reads the specification. (5) A control is wired or it is labelled. (6) Each epic is preflighted at the previous retrospective.

**Confidence rules.** Rules 1–11 are those printed in `epic-21-multi-host-on-live-substrate-w6.md` under **Confidence rules** and **Confidence rule 11**; they bind here and are not repeated.

**Risks (proposal §4).** `23-5` (a second A2A wire and a non-loopback listener) is the largest unknown. Assurance stays AI-agent review only.

---

## Stories

| Key | Story | Closes · size |
|---|---|---|
| `23-0-online-adapters-skeleton-and-outbound-policy` | Wave 0: `online-adapters` umbrella (D-23-6-02 A) and shared outbound policy (D-23-0-02 A; lands Worker egress's classifier under D-23-0-03 A) | none (precondition of 23-1…23-8) · S |
| `23-0b-outbound-connection-binding` | Outbound connection binding: a host-name URL that passed the outbound policy connects only to the addresses the policy vetted (closes RELEASE-HOLDS 23-0.a, DNS rebinding; design D-23-0b-01, PROPOSED A: the vetted set travels through `IoSubsystemPort`, kernel-Δ forecast +22…+40; 0 under option D) | none (closes claim boundary 23-0.a) · S |
| `23-1-mcp-oauth-client` | MCP OAuth client | FR67, NFR-Sec-20 · L |
| `23-2-oidc-discovery-and-key-rotation` | OIDC discovery and key rotation | NFR-Sec-18 extension · M |
| `23-3-otel-wiring-and-genai-projection` | OpenTelemetry wiring and GenAI projection (story created 2026-11-25) | FR69, NFR-Obs-2 live, NFR-Obs-6 · M–L |
| `23-4-siem-network-sink-and-durable-watermark` | SIEM network sink and durable watermark (story created 2026-11-25) | NFR-Aud-11 network half · M |
| `23-5-a2a-v1-agent-card-and-jsonrpc-binding` | A2A v1.0 Agent Card and JSON-RPC binding | FR68; `success-criteria.md:51` · L–XL |
| `23-6-enterprise-posture-in-air-gap` | Enterprise posture in air-gap builds | FR76 (air-gap) · M |
| `23-7-peer-identity-rotation` | Peer identity rotation (story created 2026-11-25) | 21-3 AC2–AC4; 14-2 clause (c.2); RELEASE-HOLDS rows 20 and 12 (iii) · M |
| `23-8-external-kms-adapter` | External KMS adapter | Decision 3 · S–M |

AC1 is the command and what the operator observes. `bmad-create-story` re-measures every cite and may tighten, not add uncited ACs.

### 23-1-mcp-oauth-client — MCP OAuth client

*Closes · Δ:* FR67, NFR-Sec-20 · size L · kernel-Δ forecast 0. Specification re-read at story creation (lane rule 4): MCP 2026-07-28 is the current revision (spec pages pinned at `2bbace557bbf`, editorial change 2026-11-24); the client-credentials extension became stable at ext-auth `a90221ae4e42` (2026-10-23).

- *Measured at `7628b3b9`:* one static bearer per server (`crates/maos-bin/src/env_contract.rs:114-155`, `MAOS_MCP_*_BEARER`; URI rows `:156-195`). `crates/maos-mcp/src/transport/streamable_http.rs`: struct `:42-50`, bearer field `:47`, `new` `:52-67`, header `:89-98`, 401 mapping `:111`. `rg -il oauth crates/maos-mcp/src` = 0.
- **AC1 (command).** Against a fixture authorization server and MCP server, a 401 leads to discovery, a token naming that server as its resource, and a successful call.
- **AC2.** Server A's token is never sent to server B (plant).
- **AC3.** The client secret lives in the `SecretStore`; the access token lives only in memory. Neither appears in Spirit memory or log rows (D-23-1-03 A).
- **AC4.** The daemon grant is client-credentials with a pre-registered client; a browser flow is a D-row.

### 23-2-oidc-discovery-and-key-rotation — OIDC discovery and key rotation

*Closes · Δ:* NFR-Sec-18 extension · size M · kernel-Δ forecast 0. Writes its part of the ADR-051 amendment.

- *HEAD at `1a57035e`:* static keys from the environment (`crates/maos-bin/src/enterprise_identity.rs:505-530`, `build_sso_verifier` from `MAOS_SSO_JWKS`); one process-wide assertion (`crates/maos-bin/src/worker_spawn.rs:420`, `MAOS_SSO_ASSERTION`).
- **AC1 (command).** Discovery with refresh on an unknown key id, failing closed past the cache TTL.
- **AC2.** The assertion can be supplied per request. Static keys remain for air-gap.

### 23-3-otel-wiring-and-genai-projection — OpenTelemetry wiring and GenAI projection

*Closes · Δ:* FR69, NFR-Obs-2 live, NFR-Obs-6 · size M–L · kernel-Δ forecast 0. GenAI semantic conventions pinned by version (*search synthesis*: the conventions are in Development status). [corrected 2026-11-25: re-read at story creation: the OpenTelemetry GenAI semantic conventions are the repository `semantic-conventions-genai` v0.1.0 (tag commit `d0e74ba6c48b`, released 2026-11-21, Development, depends on semconv v1.45.0); that is the pin.]

- *HEAD at `1a57035e`:* `with_trace_sink` (`crates/maos-iac/src/adapter.rs:127`) has no production caller (`rg -n with_trace_sink crates` outside tests: the definition and its doc line `:79` only); no crate depends on `maos-telemetry` (it is a workspace member only, `Cargo.toml:54`). [corrected 2026-11-25 at `0e5e9221`: definition `adapter.rs:144`, doc `:94`, `Cargo.toml:55`; only `iac_frame_span` has a production caller (`adapter.rs:619`).]
- **AC1 (command).** With an OTLP endpoint set the daemon installs the sink; unset, it opens no socket.
- **AC2.** Agent, tool and model spans use GenAI names at a pinned version, projected from redacted rows outside the kernel.
- **AC3.** One trace per task whose token counts equal the cost frames.

### 23-4-siem-network-sink-and-durable-watermark — SIEM network sink and durable watermark

*Closes · Δ:* NFR-Aud-11 network half · size M · kernel-Δ forecast 0. Writes its part of the ADR-051 amendment.

- *HEAD at `1a57035e`:* file sink only (`crates/maos-siem/src/lib.rs:16-18`); process-local watermark (`crates/maos-bin/src/main.rs:222-224`; runbook `docs/runbooks/ent-1-enterprise-daemon-posture.md:180`). [corrected 2026-11-25 at `0e5e9221`: the watermark is `forward_audit_to_siem_once` (`crates/maos-bin/src/main.rs:212-241`); consumer `:243-279`; spawns `:10018-10028` and `:13246-13266`; inline forward `:12860-12876`.]
- **AC1 (command).** A TLS-only network sink behind a feature.
- **AC2.** A persisted watermark; a restart no longer re-sends.

### 23-5-a2a-v1-agent-card-and-jsonrpc-binding — A2A v1.0 Agent Card and JSON-RPC binding

*Closes · Δ:* FR68; `prd/success-criteria.md:51` (three-protocol coherence; absorbs 21-8) · size L–XL · kernel-Δ forecast 0. Specification: A2A v1.0.1 (tag `3303592588e3`), wire version `1.0`. The new crate bumps the workspace count 60 → 61; there is no per-crate kloc row (decision 11). Writes the new ADR for the A2A HTTP listener.

- *HEAD at `1a57035e`:* length-delimited JSON-RPC over mTLS TCP (`crates/maos-a2a-tcp/src/transport.rs:3-8`); no Agent Card anywhere (`rg -il 'agent.?card' crates` = 0); intake is `A2ARouterCore::handle_intake` (`crates/maos-a2a-core/src/router.rs:1287`).
- **AC1 (command).** The Host serves a signed card for each exposed Spirit, built from its manifest.
- **AC2.** An inbound A2A v1.0 request maps to a typed-intent frame and passes the shared consent chain in `maos-a2a-core` (D-23-5-10 A), without requiring cohort intake. Consent and log-before-deliver are unchanged; it lands as a `22-4` task.
- **AC3.** Outbound, a peer's card signature is verified before first contact.
- **AC4.** The mTLS wire stays for cohort peers.
- **AC5.** *(applied clarification, 2026-11-13: the proposal makes this the epic's exit and names no creating story.)* `cargo test -p maos-journey-test --test interop_session_23` runs one session with an editor over ACP, an authorized MCP server and an A2A v1.0 peer; it absorbs 21-8 and creates exit line 1.

### 23-6-enterprise-posture-in-air-gap — Enterprise posture in air-gap builds

*Closes · Δ:* FR76 (air-gap) · size M · kernel-Δ forecast 0. Writes its part of the ADR-051 amendment.

- *Measured at `38f5f426`:* `maos-sso` and `maos-siem` sit under the `network` feature (`crates/maos-bin/Cargo.toml`; `default` `:15`; `air-gap` `:36`; stale runbook sentence at `docs/runbooks/ent-1-enterprise-daemon-posture.md:206`). Topology ruled by D-23-6-02 A: `online-adapters = ["network","maos-secrets/http-kms","maos-sso/discovery"]` (`:35`), in `default`; `network` does NOT enable the umbrella.
- **AC1 (command).** A build without `online-adapters` boots, accepts SSO with static keys, the seal and the file sink, and the online adapters are absent. The netns witness exercises the shipped default build with zero outbound attempts (D-23-6-01 A).

### 23-7-peer-identity-rotation — Peer identity rotation

*Closes · Δ:* 21-3 AC2–AC4 (moved out of GA by the proposal's §2); `RELEASE-HOLDS.md` Story 14-2 clause (c.2) · size M · kernel-Δ forecast 0. [added 2026-11-25 by the 23-7 story: also RELEASE-HOLDS row 20 (`:128`) and row 12 clause (iii) (`:90`).]

- *HEAD at `1a57035e`:* `swap_serving_cert` (`crates/maos-a2a-tcp/src/transport.rs:541`) has no production caller (doc `:538`); the 21-3 AC2–AC4 text and its ADR-063 choice stay in `epic-21-multi-host-on-live-substrate-w6.md` §21-3. [corrected 2026-11-25 at `0e5e9221`: `transport.rs:548`, doc `:537-547`.]
- **AC1 (command).** Decided first as a D-row: peer certificates issued and rotated by the enterprise's own PKI, or the existing choreography completed as 21-3 AC2–AC4 specify. Either way the own-leaf swap gets a production caller and the post-grace refusal is typed.

### 23-8-external-kms-adapter — External KMS adapter

*Closes · Δ:* decision 3 (no vendor backend in-tree; one generic adapter) · size S–M · kernel-Δ forecast 0. Writes its part of the ADR-051 amendment.

- *HEAD at `576bce70`:* the port forwards three calls: `wrap_data_key`, `unwrap_data_key` and `is_healthy` (`crates/maos-domain/src/ports/key_management.rs:21-38`; methods `:26`, `:32`, `:37`). Findings of the 23-8 story: (1) a serve-path plaintext leak: the loom-lite hook is installed only if `at_rest_seal_hook()` is `Some` (`crates/maos-bin/src/main.rs:2474-2480`), so a configured KMS that is down or malformed at that moment yields plaintext Collective rows (cohort refuses, `:13054-13062`): D-23-8-07 A; (2) the encrypted-file secret backend is coupled to the local master key and the secret store is built after the enterprise runtime (`main.rs:3796` vs `:2287`): D-23-8-08 A; (3) the KMS dials out and is placed behind `online-adapters` (the sixth adapter; D-23-8-09 A). The kernel `IoSubsystemAdapter` has no timeouts (D-23-8-06 A: a maos-secrets transport). D-23-8-10 A narrows "a failed wrap/unwrap flips health down" to availability failures.
- **AC1 (command).** With an endpoint configured, the at-rest seal wraps and unwraps through it; the endpoint down means sealed writes are refused, as ADR-051 requires.
- **AC2.** A reference sidecar for one open-source KMS lives under `examples/`, outside the release binary.

## Dependencies

- Epic 22 is done and its retrospective preflights this epic (lane rule 6).
- `23-5` AC2 lands inbound requests as `22-4` tasks. `23-5` depends on `23-2` for the bearer verifier and resolver, and on `23-1` for the outbound transport and the authorized MCP server of exit AC5; it does not depend on `23-3`, `23-4`, `23-7` or `23-8`. Per D-23-6-03 A (2026-11-26), `23-6` starts after `23-2`, not after `23-5`; each later adapter extends its matrix and witness.
- Topology ruled by D-23-6-02 A and landed by `23-0` (Wave 0): every online adapter (OIDC discovery `23-2`, MCP OAuth `23-1`, TLS SIEM sink `23-4`, OTLP `23-3`, A2A HTTP listener `23-5`, external KMS `23-8`) sits behind `online-adapters` from its first commit. `23-6` proves removability and runs the netns witness (D-23-6-01 A). `23-0` lands the shared outbound-endpoint policy; `23-2` is its first consumer.
- `23-0b` stacks on `23-0` (PR #59) and binds host-name connections to the addresses the outbound policy vetted (RELEASE-HOLDS 23-0.a). `23-1` and `23-2` depend on `23-0b`: both fetch server-supplied URLs by host name. `23-1` also depends on `23-2` for the production `ResolveHost`, not for JWKS: the OAuth client does not validate its access tokens. `23-8` does not depend on `23-0b` (its endpoint is operator-configured and it has its own transport, D-23-8-06 A).
- `23-7` starts with its D-row (enterprise PKI or the 21-3 choreography); `21-3-durable-tofu-and-self-leaf-rotation` keeps AC1 for GA.
- [added 2026-11-25, from the 23-3, 23-4 and 23-7 stories] `23-3` depends on `23-0`, `23-8` (transport) and `23-4` (cursor and floor idiom). `23-4` and `23-3` do not wait for `23-0b` (PROPOSED D-23-4-13 A, D-23-3-09 A). `23-7` is its own PR (Wave C).
- ADR-051 amendment: `23-0` first (umbrella and outbound policy), then `23-0b` (connection binding, if ruled and landed; PROPOSED), then `23-2`, `23-4`, `23-6`, `23-8`, each in its own dated section in landing order (preflight §7.3). New ADR for the A2A HTTP listener: `23-5`.
