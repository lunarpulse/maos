---
title: A2A v1 Agent Card and JSON-RPC binding
type: feature
ticket: 5
created: '2026-12-05'
status: done
baseline_revision: f41f79bb419c1cfdfbf5e6d7fcdeb839ccdbcbcd
route: full
route_source: auto
risk: high
context: [docs/adr/ADR-062-mutating-operator-surface.md, docs/adr/ADR-071-host-configuration-file.md]
---

# 23.5 — A2A v1 Agent Card and JSON-RPC binding

<frozen-after-approval reason="operator-directed parallel implementation">

## Intent

Expose configured Spirits to authenticated external A2A v1.0 JSON-RPC peers under their public aliases; share consent policy with cohort intake without coupling the two wires or their trust models.

## Boundaries & Constraints

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

**Always:** authenticated alias-scoped consent and owner-bound task access; accepted log before delivery; external origin is `SpiritAuto` with `a2a-task:send` lineage, not door authority. Keep the original AC1–AC10 and D-rows in the historical story referenced by the native ticket. No CI/CD, live endpoints or release activity in this run.

**Never:** runtime startup when unconfigured or built without the umbrella; internal names/credentials in the public card or error; TOFU forgery, relaxed audience, unsigned first contact, network from request content, parallel consent implementation, cohort TCP changes, or kernel growth. The real authorized 23.1 MCP leg remains mandatory for AC5 and landing; the prerequisite for local evidence is the pinned local 23.1 candidate, not a 23.1 merge.

| Scenario | Observable result |
|---|---|
| Single or multiple exposed aliases | Signed public card at its own path; root card only for a sole alias; ES256 signature authenticates the canonical unsigned card, not a principal. |
| Missing/unsupported config or wrong credential | Absent means no listener; configured-but-unsupported fails boot; wrong credentials fail before JSON-RPC processing and produce no audit row. |
| Admitted peer task | Shared allowlist gates every method; ownership, bounds, idempotency, status, and queue isolation hold; door mint unchanged. |
| Outbound card verification fails | No SendMessage or redirect follows; pinned key and vetted destination are required. |
| Complete Epic exit | One real loopback ACP, 23.1 OAuth/MCP and A2A session in one home and Transparency Log. |

</frozen-after-approval>

## Code Map

- `crates/maos-a2a-core/src/router.rs`: extract only consent, leaving cohort authentication, framing and error order intact.
- `crates/maos-a2a-http`: HTTP/1, bounded parsing, ES256/JCS, pinned standards and credential verification contracts.
- `crates/maos-bin/src/{host_config,directed_task,spirit_session,operator_door,main}.rs`: authority, task claim, host wiring and independent credential verification. `maos-control` owns the operator route.
- `crates/maos-journey-test`: real previously authorized MCP fixture required for AC5. `packaging/`: opt-in listener and unchanged defaults.

## Tasks & Acceptance

- [x] Independently pass the mandatory pre-development listener-size spike: 39,305,032 B < 41,943,040 B; isolated candidate, not shipping source. The new ceiling does not waive this spike.
- [x] Implement signed cards, HTTP/1.1 TLS, shared consent, peer task authority, and the operator's pinned-card outbound gate locally.
- [x] Exercise one authenticated peer round-trip through an installed Spirit and compare its accept and delivery rows.
- [x] Settle D-23-5-26 at T0: Researcher cannot run as a native directed runner under `serve`, so the exit takes fallback A.
- [x] Run the real ACP/MCP/A2A exit (AC5) on the pinned integration revision.
- [x] Lift the `Host` helper (D-23-5-29 A) and author the journey witnesses `a2a_v1_23_5` for AC1 to AC4 and AC6 to AC8.
- [x] Measure the final tree against the approved cap.
- [x] Run the T7 proven-red plants and move the exit session onto the lifted helper; the evidence limitations below remain. AC9 hosted legs and AC10 landing records remain deferred: nothing was pushed, committed or run hosted.

## Verification

Use focused offline package/fixture tests on the changed adapter and its callers. Do not call the epic exit verified without the real 23.1 leg, nor claim hosted/landing evidence from local tests.

The following is orchestrator-observed local run evidence (hosted CI not run), offline with `--locked` on the indicated candidate trees.

**Wire and Host.** In the story's own tree: the HTTP adapter's `listener` 9 and `wire_and_cards` 21; `maos-bin` `a2a_outbound_23_5` 20, `a2a_authority_23_5` 15, `a2a_listener_23_5` 14, `host_a2a_config_23_5` 15, `a2a_door_glue_23_5` 7, `directed_task_22_4` 11, `a2a_view_23_5` 4, `native_task_22_8` 9 and 3 library tests; `maos-control` `a2a_send_route_23_5` 7 over a real TCP socket; the journeys `a2a_v1_23_5` 9, `journey_always_on` 1 and `guards_meta` 4. Both the existing door task and the admitted TLS peer task complete against the real installed WASM fixture, and the four session-claim tests pass. The no-umbrella refusal and the air-gap compile are covered. Helm and Docker were absent, so the opt-in files were authored, not deployed or rendered.

**Exit session, AC5**, on the pinned integration revision: the 23.1 precursor `83cc5122355fe13e5ab96654fb59e64bd75e1b9d` plus main `f41f79bb` plus the uncommitted 23.5 candidate, re-derived without a commit. One test, one home, one Transparency Log: `maos acp-server` over NDJSON through the real resolvers; Researcher's live MCP path (`maos run spirits/researcher/manifest.toml --live --once`, `MAOS_MCP_WEB_URI`) against 23.1's `ConformantMcp` and `OAuthFixture`, first without a credential, then with a static bearer (no discovery, no token request, no `McpInvocation` row), then with OAuth (one token request, the issued bearer on the wire, `McpInvocation` rows in the shared log); a `serve` Host exposing Mira, whose card the fixture peer verifies against the pinned key before `SendMessage` and `GetTask`; and one outbound send plus a poll through the real door after the peer's card verifies, with a forged-card peer refused and never sent to. No canary reaches any process output or file. T0 settled D-23-5-26 for A: the Host refuses Researcher as a host Spirit, her MCP is wired only for `maos run --live`, and `spirits/researcher` has no task handler, so the one-Spirit chain "peer task, Spirit, protected MCP" is not claimed.

**Integrated verification** on that tree: `a2a_v1_23_5` 9, `interop_session_23` 1, `journey_always_on` 1, `guards_meta` 4, `mcp_oauth_23_1` 31, `a2a_outbound_23_5` 20, `a2a_authority_23_5` 15, `a2a_listener_23_5` 14, `a2a_view_23_5` 4, `host_a2a_config_23_5` 15, `a2a_door_glue_23_5` 7, `directed_task_22_4` 11, `native_task_22_8` 9, `a2a_send_route_23_5` 7; `check-ticket-tree` passes. The connection-cap witness failed once in an earlier pass while two verification batches ran concurrently and passed alone twice after: it depends on six held sockets outliving the handshake deadline.

**Build shapes and gates** on the final tree: the five `cargo check -p maos-bin` shapes and `maos-a2a-http --all-targets` pass, as do composition-root completeness (11 adapters, 20 constructions), the env contract (165 variables), the workspace count (61), the service boundary, the dependency closure, the stability matrix, the kernel baseline, the ticket tree and `cargo deny`. `rustfmt --check` passes on every changed file except the recall-probe WASM guest, which is not rustfmt-clean at the base commit either and keeps its base formatting. `check-air-gap` reports the std `TcpListener` and `getaddrinfo` symbols that CI already records as an advisory observation; the netns witness is hosted-only.

**Final tree size** (GNU strip 2.44, rustc 1.100.0): the individual 23.5 `maos` binary strips to 40,154,704 B, under the 2026-12-06 in-tree ceiling of 48,836,277 B (125%). This supersedes the older 41,943,040 B ruled ceiling for the in-tree gate. It is not an integrated binary measurement; re-measure the integrated release binary at landing. The independently passed listener-size spike is not waived.

**Proven red (T7).** One deliberate mutation per acceptance criterion, each restored byte-identically afterwards, fails exactly its witness: AC1 a card signed by a throwaway key; AC2 the director instead of the peer as the accept row's actor; AC3 a forged card that verifies; AC4 a peer turn with the operator's memory, route and halt; AC5 (integration tree) OAuth never wired; AC6 an unpinned certificate admitted; AC7 a wrong typed error, a token bucket never spent and an in-flight cap never enforced; AC8 a refused bearer echoed in the 401 body. AC8's witness presents two refused bearer canaries so that the echo has something to find. Two earlier plants that stayed green were defects of the plant or of the witness and were corrected before this record: the rate-limiter plant disabled nothing, and the AC8 witness had no refused bearer to leak.

**Reviews.** Three independent read-only reviews. The first found the privacy construction sound and one High, since fixed: for native Mira a peer task was an operator task in everything but the accept row. Its other findings are closed: an audience equal to the door's SSO audience is refused for every effective audience; an unexposed alias or a non-admitted peer earns exactly one rupture row for a certificate peer while a bearer peer stays 401 with no row; a panicked accept-row write rolls back and its repeat wait is bounded; authentication failures are counted and reported; every pinned key is tried regardless of `kid` while `jku` stays refused; outbound-only configuration; the bearer file rules; strict peer replies; format characters; the key directory; the `reply_unavailable` lifecycle. The second found that one closure had let peers fill an exposed Spirit's queue: the `a2a` room is now derived (half of `per_spirit`, 16 under the defaults), no peer cap may exceed it and the door always keeps its half. It also found that a peer's severe message raised Mira's kernel halt: the peer turn now runs on a Mira without the scalar port, and the in-flight, chunked-body, blocking-bound and audience witnesses were strengthened. The third confirmed those closures and left seven Low items, all closed: the room keeps the door's slot for every queue size, the effective-audience rule exists once, the configured blocking bound and the listener's audience check have tests, the crate in-flight test cannot hang, and ADR-071 and ADR-073 match the code. Accepted and documented: the rupture row is written on the async worker (bounded by the per-peer rate limit), there is no per-source connection bound, and the `sender` parameter is accepted and ignored.

**Evidence boundaries.** AC2 e is evidenced at authority level under default limits, not at journey level. AC8 is partial: MCP server name and host-ID canaries are unavailable under `serve`. Helm and Docker were not exercised. AC9 hosted legs and AC10 landing records are deferred; no hosted leg is claimed.

## Implementation Notes

The 2026-12-06 in-tree size ceiling applies at landing, where the integrated release binary must be re-measured.

AC5 ran against the actual protected MCP route and OAuth fixture of the pinned local 23.1 candidate, not a substitute static bearer. The witness ran on the pinned composite integration tree: 23.1 precursor plus main plus the uncommitted 23.5 candidate; it is not proof of the later merged tree. The exit session and its fixture peer (`interop_session_23.rs`, `support/a2a_peer_23_5.rs`) require 23.1's fixture. At landing, resolve the documented semantic conflict: 23.1 adds `IoError::Timeout`, so the exhaustive match in `a2a_outbound.rs` needs an arm.

**2026-12-06 operator ruling.** The native peer turn's least authority is ratified: the peer gets no assertion, diagnosis memory, advisory route, internal denial codes or halt; the Inference Port is retained (ADR-073). `jku` stays refused. AC2 c is amended: for a bearer peer presenting an unexposed alias or not admitted, answer 401 and write no rupture row (certificate-peer behaviour stays separately defined).
