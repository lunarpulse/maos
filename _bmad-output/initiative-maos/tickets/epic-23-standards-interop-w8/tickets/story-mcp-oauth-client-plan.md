---
title: 'MCP OAuth client hardening'
type: bugfix
ticket: 1
created: '2026-11-30'
status: done
baseline_revision: 'e7eeb0f642680c04287806fb7fafda9bbdd93ed0'
route: full
route_source: auto
risk: high
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
context: []
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Problem:** Rev231G2 found bounded-I/O, credential-isolation, freshness and daemon-proof defects. Legacy initialize cannot select typed insufficient-scope from its own response.

**Approach:** Fix the six findings and legacy 403 selection, preserving resource-bound OAuth and proving typed refusal at Butler.

## Boundaries & Constraints

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.

**Always:** Preserve original AC1–AC9 and their proof obligations except AC6g, as amended by later rulings. Keep secrets out of Spirit-visible output, errors, memory and logs; retain fail-closed outbound policy. Independent GPT review is required; Claude is supplementary. Merge only at the operator-chosen landing; tag and release/dispatch remain separate operator approvals. Use deterministic macOS-portable tests; one negative plant at a time, no retry-to-green. Fix defects rather than relabel them. Measure any kernel delta under ADR-069; never assume zero. Historical results apply only to their stated revisions.

**Never:** Implement D-23-1-08 redesign or claim production AC6g: both belong to 23.9. The v6 story closes only after 23.1 and 23.9. Do not replay initialize to obtain another header.

## I/O & Edge-Case Matrix

| Scenario | Input / state | Expected behavior |
|---|---|---|
| Deadline | Plain HTTP peer stops reading | Absolute write deadline returns typed timeout/refusal without credential leakage. |
| Rotation | Response reflects a bearer sent earlier in the invocation | Withhold it with typed reflection; disclose neither generation. |
| Framing | Bearer `1`, JSON-RPC id `1` | Deliver legitimate response; detect actual credential content including escaped JSON, SSE and errors. |
| Freshness | Caller receives a newly acquired generation and it is rejected | Freshness follows that generation; delayed 401s never invalidate newer ones. |
| Initialize | 403 with Bearer `insufficient_scope` challenge | Select typed refusal only from explicit `WWW-Authenticate` evidence in that same response, never unrelated headers or prior responses; no token mint or replay. Successful initialize retains its session ID. |
| Body cap | Secret-bearing response grows, exceeds cap or read fails | No reallocation leaves unwiped secret-bearing storage; retain cap and zeroization on all paths. |

</frozen-after-approval>

## Code Map

- `crates/maos-secrets/src/http_kms.rs`: `DeadlineSocket` bounds both TLS and plaintext OAuth I/O; `TimedHttp::request` and `read_capped` own deadlines and cap.
- `crates/maos-mcp/src/oauth/mod.rs`: `Lease`, `Cell::invalidate` and `OAuthClient::acquire` own freshness and single-flight.
- `crates/maos-mcp/src/transport/streamable_http.rs`: `Invocation`, `post_oauth`, `initialize` and `reflects_credential` own retries, inspection and legacy state.
- `crates/maos-domain/src/ports/io_subsystem.rs`: exchange exposes one selected header; preserve policy and same-response integrity if its seam changes.
- `crates/maos-journey-test/tests/mcp_oauth_23_1.rs`: reuse fixtures, gates, governed delivery and daemon witness.
- Superseded v6 story and evidence: `_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client.md` and `_bmad-output/initiative-maos/archive-v6/implementation-artifacts/23-1-mcp-oauth-client-evidence/README.md`.

## Tasks & Acceptance

**Execution:**
- [x] `crates/maos-secrets/src/http_kms.rs` — enforce plain-HTTP write deadline and avoid secret-bearing buffer reallocations; retain pinned routing and KMS behavior.
- [x] `crates/maos-mcp/src/oauth/mod.rs` and `crates/maos-mcp/src/transport/streamable_http.rs` — fix per-generation freshness and invocation-scoped reflection across rotation; distinguish framing from content.
- [x] `crates/maos-domain/src/ports/io_subsystem.rs`, `crates/maos-domain/src/outbound.rs`, `crates/maos-secrets/src/http_kms.rs`, `crates/maos-kernel-core/src/io/mod.rs` and `crates/maos-mcp/src/transport/streamable_http.rs` — support same-response challenge selection and successful session IDs; migrate affected adapters/callers without weakening policy; measure kernel delta.
- [ ] `crates/maos-secrets/tests/timed_http_bind_23_1.rs`, `crates/maos-journey-test/src/lib.rs` and `crates/maos-journey-test/tests/mcp_oauth_23_1.rs` — test the matrix with controlled interleavings and positive controls; observe typed refusal at the actual daemon's Butler, not just fixture contact or secret-free stderr.
- [x] `RELEASE-HOLDS.md` and `docs/maos.dev/run-maos.md` — complete applicable AC9 claims and instructions without claiming AC6g.
- [ ] `_bmad-output/initiative-maos/` — record current-revision proof, independent GPT review, isolated plants and removal, local/hosted/macOS evidence and limitations; preserve historical evidence.

**Acceptance Criteria:**
- Given each matrix case, when exercised through the relevant production path, then its stated outcome holds without credential disclosure on any stated surface.
- Given original AC1–AC9 except AC6g, when their applicable subcriteria and negative plants are exercised, then their observables hold; remove each plant before the next.
- Given a live daemon and a refusal-triggering fixture, when Butler invokes MCP, then typed refusal is observed at Butler without credential disclosure; this is not an AC6g scheduling claim.
- Given unavailable hosted/macOS or integration evidence, when recording results, then identify the missing leg rather than claiming success; retain AC8 pre-verification and one-hosted-round obligations.

## Implementation Notes

The resource POST goes through the kernel I/O adapter; discovery and token requests go through `PolicedIo<TimedHttp>`. Both preserve status-based selection from a single exchange. A successful legacy initialize keeps `Mcp-Session-Id`; only that initialize's own 403 Bearer challenge can supply `oauth_insufficient_scope`. The code remains typed through the client, kernel and Butler. The keyed daemon fixture observes an actual persisted MCP invocation on success and no canaries on the refusal paths.

## Plan Change Log

- Operator approved parallel local development. Worktree includes `main` at `040b47ef5f84838d26462caa431e83a2d2f88835`; local starting head is `83cc5122355fe13e5ab96654fb59e64bd75e1b9d`. Original plan baseline preserved. No push, hosted execution, tag or merge.
- 2026-12-01: the final local snapshot updates the HTTP/SSE credential-reflection scan in `streamable_http.rs` after the earlier review-triage record. The receipt below covers the updated scanner; independent GPT review is not recorded for this snapshot.

## Review Triage Log

- Port P1 (high, fixed): the inline TLS initializer matches `DeadlineTls`; verification now includes the library tests, not just integrations.
- Port P2 (high, fixed): OAuth selects the capped socket using the parsed scheme, not the raw URL prefix, while KMS keeps its existing route.
- Lease P1 (high, fixed): incomplete depth inspection withholds the body rather than treating it as clean.
- Lease P2 (high, fixed): JSON literal values are inspected as content.
- Lease P3 (high, fixed): OAuth HTTP errors no longer return a raw response body; JSON-RPC error codes that reach callers are inspected.
- Lease P4 (high, fixed): terminal rejection clears discovery only for the matching, still-fresh generation.
- Lease P5 (medium, fixed): generic HTTP errors are not proof that a generation was accepted.
- Lease P6 (high, fixed): credential reflection remains a terminal typed refusal through fallback selection and kernel mediation.
- Proof P1 (high, fixed): keyed daemon runs open the persisted audit database and verify a real successful invocation row.
- Proof P2 (high, fixed): the typed-refusal cases check whole stderr and persisted audit surfaces for fixture canaries.
- Proof P3 (medium, addressed by later journey witness): actual one-exchange positive and unrelated/missing-header controls pass; prior-response carryover was static review at this point, with a separate journey witness recorded below.
- Proof P4 (medium, fixed): slow-peer test distinguishes the subsecond configured deadline from the 60 s write budget and checks the sanitized error.
- Proof P5 (medium, evidence gap): fixed-capacity storage and wipe on failure are established by source inspection, not a runtime heap observation.

## Verification

Run focused tests and callers; every cargo command uses the following environment and offline lock discipline:

- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 cargo test --locked --offline -p maos-secrets --features http-kms --test timed_http_bind_23_1` — deadline and binding regressions pass.
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 cargo test --locked --offline -p maos-mcp --features oauth` — OAuth and transport regressions pass.
- `env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 cargo test --locked --offline -p maos-journey-test --test mcp_oauth_23_1` — journey and real Butler refusal witness pass.
- Perform applicable AC7 compatibility and AC8 build-shape, size, isolated plant, hosted and macOS obligations from the historical story with the same cargo environment and `--locked --offline`; record commands, results, revision and unavailable legs. Keep the one-hosted-round budget; avoid unrelated full suites.

**Pre-review snapshot receipts:** base `83cc5122355fe13e5ab96654fb59e64bd75e1b9d` plus working patch SHA-256 `7e2d83af9fd19a26f38149ecde318cf9d40ac429412a232d69bc64c31f1b2e44`. Linux: MCP OAuth 78 passed (68 library, 9 stdio, 1 concurrency); `mcp_oauth_23_1` 34 and `mcp_conformance_18_8` 15 passed; dev/release daemon builds passed and stripped release size was 39,284,696 B (41,943,040 B ceiling). The Apple Silicon cross-check was an OAuth-enabled MCP compile check, not a macOS runtime witness.

**Earlier local receipts:** `timed_http_bind_23_1` 10, `external_kms_23_8` 26, secrets library 4 and domain typed-error 1; kernel baseline 28,429 physical lines (+35), 22,210 tokei lines (24,000 ceiling), 89 files. The no-default-feature MCP compile and `mcp_oauth_unsupported_build_23_1` 3-pass receipts predate the final scanner snapshot. Restore the OAuth-enabled daemon before a journey if a no-online-adapters build has replaced the binary.

**Deferred:** The macOS target is not installed, and hosted Linux/macOS legs have not run. D-23-1-22 A accepts the loopback-HTTP journey plus the separate hermetic-CA HTTPS transport exchange; the full positive HTTPS resource-POST journey is not proved and remains a release hold. A live operator HTTPS run is only a release-time exception. Historical plant evidence applies only to its own revision. Zeroization of the owned preallocated buffer on error is reviewed statically; the local cap test proves delivery/refusal, not post-free heap state. AC6g and production scheduling remain with 23.9; `RELEASE-HOLDS.md` rows 23-1.a–e and exact-landing-revision independent review remain applicable. No release readiness, push, tag or merge is claimed.

### 2026-12-05 independent GPT review and repairs

`OAuthSnapshotReview` (GPT-6.2 Astra) reviewed the bound pre-review snapshot, found two issues and independently rechecked the fixes. The selected header's owned copy is now wiped if its body read fails (`Zeroizing<String>`, existing locked version), and a scalar ID receives the reflection exception only for valid JSON integer text. The response metadata and successful ownership transfer contract are unchanged. Both findings are statically resolved; no post-free heap observation is claimed.

Focused offline checks passed on the repaired OAuth tree: MCP reflection tests **14**, kernel `io_exchange_18_8` **6**, loopback `mcp_oauth_23_1` legacy initialize challenge control **1**. The receipt later contains an unrelated SIEM test-fixture failure, not an OAuth failure. Previous response-header carryover was static evidence at this snapshot; the later journey witness is recorded below. No daemon live run or hosted dispatch was recorded for this snapshot.

The repaired kernel measured **22,212 / 24,000** code lines in `xtask kloc-check --json`, `passed: true`. Release size and exact landing-revision proof are not inferred from this count.

**Policy disposition:** On 2026-12-06 the operator ruled D-23-1-13-R option A, amending D-23-1-06 A: the candidate selects `WWW-Authenticate` only from the same legacy initialize 403, preserves `Mcp-Session-Id` on success, types only Bearer `insufficient_scope`, and neither mints a token nor repeats initialize. AC6g remains 23.9.

### 2026-12-06 Evidence closure pass

Scope: tests and records only, on the uncommitted candidate (base `83cc5122355fe13e5ab96654fb59e64bd75e1b9d` plus the working tree). This pass itself ran no cargo, test, build or hosted command; the orchestrator's observed results are recorded in "Verification record (2026-12-06)" below, and expectations not listed there remain `[INFERENCE]`. The 2026-12-05 review and pre-review receipts apply only to their stated revisions. The later 2026-12-06 local-evidence ruling closes the story subject to the deferred items.

**Product code read, no defect found.** I read `DeadlineSocket` and `read_capped` (`crates/maos-secrets/src/http_kms.rs`), `Cell::invalidate`, `reject`, `after_unauthorized` (`crates/maos-mcp/src/oauth/mod.rs`) and `post_oauth`, `initialize`, `challenge_selected` (`crates/maos-mcp/src/transport/streamable_http.rs`). The same-response rule holds on the read path: the challenge is taken only from the exchange of the POST in hand, and only when that POST asked for `WWW-Authenticate` or is an initialize 403. `Invocation` stores bearers, never headers, so no state carries a header between responses. No source edit was made.

**New witnesses (all in `crates/maos-journey-test/tests/mcp_oauth_23_1.rs`).** They use a small `scripted::Scripted` resource port behind the production `IoSubsystemPort` seam (via the new `transport_over`, which `transport_with` now delegates to); discovery and token requests stay on the real `PolicedIo<TimedHttp>` against `OAuthFixture`. The scripted port applies the adapter contract (`response_header` except 403, where an initialize selects `forbidden_header` from that same response), so it cannot make a carry-over true by construction.

| Test | Closes | Bug it can fail for |
|---|---|---|
| `a_prior_responses_challenge_never_types_a_later_initialize_403` | Proof P3 (prior-response carry-over, previously static) | A client that remembers an earlier response's `WWW-Authenticate` (here the authorized probe's 400) or reads a challenge the 403 did not carry, and so types a plain 403 or a 403 with an unrelated `Bearer realm` challenge as `oauth_insufficient_scope`. Two positive controls (the 403's own header says `insufficient_scope`) prove the script can produce the typed code. Also asserts one token request, no replayed initialize, and zero POSTs reaching the real MCP fixture. |
| `an_earlier_generations_bearer_echoed_after_rotation_is_withheld_whole` | Matrix row "Rotation" through the production path | A scanner that compares a response only with the current generation: after `tok-1` is revoked and `tok-2` minted, the 200 echoing `tok-1` is delivered. Control (no echo) delivers. Asserts neither token appears in the error's `Display` or `Debug`. |
| `a_bearer_equal_to_the_json_rpc_id_is_framing_only_where_it_is_the_id` | Matrix row "Framing" through the production path (fixture prefix `""` mints bearer `1`, `CALL_ID` is 1) | Block 1: a scanner that flags the framing id refuses a legitimate response. Block 2 is a case table over one script with a control (`ok`, delivered) and four refusals, each expecting `oauth_credential_reflected` and exactly the POSTs `tools/call anon`, `tools/call 1`: string content `1` (a text-level exemption); number `1` outside the id slot (`structuredContent.count`, kills exempting every number equal to the id); a nested member named `id` (`structuredContent.id`, kills matching `id` at any depth); error code `1` (kills exempting an error code, which reaches the caller). No other `1` appears in any reply because bearer matching is substring. The first version of block 2 echoed the bearer as a JSON string only, so it could not fail for the "every number equal to the id" plant: that plant (E231-P7b) was observed **green** on this test and red only on the unit test. Review finding H1; fixed by the table. |

**Acceptance map.** Legend: **W** = witness exists (file::test); **(a)** written this pass and included in the observed journey suite; **(b)** orchestrator-observed local verification, commands below; **(c)** needs hosted CI, a live IdP or MCP, or an operator ruling. Journey tests are in `crates/maos-journey-test/tests/mcp_oauth_23_1.rs` (`J::`); `timed_http_bind_23_1` is `crates/maos-secrets/tests/`; `U::` are unit tests inside `crates/maos-mcp/src`.

| Criterion | Witness or reason |
|---|---|
| Matrix: Deadline | W `timed_http_bind_23_1::a_plain_http_write_to_a_slow_peer_ends_at_the_absolute_deadline`, `a_plain_http_exchange_inside_the_deadline_keeps_its_host_and_body`; J::`held_token_headers_and_body_both_fail_typed`. The sanitized-error and subsecond-versus-60 s claims are the 2026-12-05 Proof P4 repair; rerun (b). |
| Matrix: Rotation | (a) J::`an_earlier_generations_bearer_echoed_after_rotation_is_withheld_whole`; U::`every_bearer_of_the_invocation_is_withheld_across_rotation`. |
| Matrix: Framing | (a) J::`a_bearer_equal_to_the_json_rpc_id_is_framing_only_where_it_is_the_id`; U::`a_framing_id_equal_to_the_bearer_is_not_a_reflection`, `only_the_id_this_client_sent_is_framing`, `only_a_valid_json_integer_id_is_framing`, `credential_content_is_found_in_any_json_position_and_spelling`, `credential_content_is_found_in_sse_events`, `invalid_utf8_and_trailing_garbage_fail_closed`. |
| Matrix: Freshness | W U::`freshness_follows_the_generation_not_the_holder`, `a_stale_rejection_cannot_evict_new_discovery`, `only_success_or_an_explicit_scope_refusal_proves_authentication`. A delayed 401 racing a newer generation is covered at unit level only; a journey interleaving of it is not written (needs a held MCP response gate the fixture lacks; adding one means editing `crates/maos-journey-test/src/lib.rs`, outside this pass). Recorded as a unit-level witness, not as journey proof. |
| Matrix: Initialize | W J::`a_legacy_initialize_403_is_insufficient_scope_only_for_a_real_bearer_challenge` (same-response, unrelated header, no challenge; drives the real kernel `IoSubsystemAdapter`, session id kept via J::`a_legacy_server_401_on_initialize_takes_the_well_known_path_then_the_handshake_completes`); (a) J::`a_prior_responses_challenge_never_types_a_later_initialize_403` (transport only: its scripted port re-implements the adapter rule, and since M1 it pins that the probe's 400 really returned `WWW-Authenticate`); U::`the_challenge_is_read_only_from_the_selected_header`. Contract coverage of non-production overrides: timed_http_bind_23_1::`only_a_403_selects_the_forbidden_header_from_that_same_response`. The production rule is `IoSubsystemAdapter::post_exchange` (`crates/maos-kernel-core/src/io/mod.rs`, `match (status, forbidden_header)`); its isolated plants are E231-P10/P11. **Acceptance of the narrow exception is open: see D-23-1-13-R.** |
| Matrix: Body cap | W timed_http_bind_23_1::`the_body_cap_refuses_a_2xx_and_truncates_other_statuses`, `a_body_exactly_at_the_cap_is_delivered_whole`. Zeroization of the preallocated buffer is **static-only** (see below). |
| AC1 a-e | W J::`a_401_leads_to_discovery_a_resource_bound_token_and_a_successful_retry`, `the_scope_comes_from_the_challenge_then_the_prm_then_nothing`, `without_a_challenge_the_well_known_uris_are_tried_path_inserted_then_root`, `an_issuer_with_a_path_uses_the_three_metadata_urls_in_the_specified_order`, `openid_configuration_is_accepted_when_rfc8414_answers_404`, `a_legacy_server_401_on_initialize_takes_the_well_known_path_then_the_handshake_completes`, `the_extension_is_declared_for_the_oauth_server_only`. |
| AC2 a-c | W J::`a_token_never_reaches_another_server_across_expiry_and_renewal`, `only_the_mcp_endpoint_sees_the_token_and_only_the_token_endpoint_the_secret`, `a_binding_that_does_not_hold_is_refused_before_any_secret_is_sent`. |
| AC3 | W J::`a_token_and_a_secret_appear_in_no_row_response_or_error`, `the_oauth_error_text_is_a_code_and_the_server_config_is_not_in_it`, `daemon_stderr_and_persisted_spirit_surfaces_do_not_echo_oauth_credentials`, `a_keyed_daemon_journals_its_mcp_invocation_without_any_credential`. In-memory-only token is a design claim of D-23-1-03 A; zeroization static-only. |
| AC4 | W J::`a_401_without_oauth_configured_stays_unauthorized_and_makes_no_discovery`. Read-only `grep -rnE "authorization_endpoint\|code_verifier\|device_code\|registration_endpoint" crates/maos-mcp/src` printed no match on this tree today (observed 2026-12-06); rerun on the landing tree (b). |
| AC5 | W J::`a_challenge_url_the_policy_refuses_is_never_connected_to`, `remote_and_mixed_cleartext_resource_configurations_are_refused_at_the_root`, `a_valid_https_configuration_does_not_admit_cleartext_discovery`, `a_token_endpoint_the_policy_refuses_receives_no_secret`, `a_redirect_is_never_followed_and_its_location_never_printed`; timed_http_bind_23_1::`a_changed_second_answer_does_not_move_the_connection`, `a_bound_port_refuses_a_different_host_or_port_and_never_connects`, `a_bound_plain_http_exchange_keeps_its_pinned_route`. |
| AC6 a-f | W a: J::`another_server_finishes_while_the_leader_and_waiter_are_pending`, `held_token_headers_and_body_both_fail_typed`; b: `an_authorization_server_that_is_down_at_boot_recovers_without_a_restart`; c: `a_revoked_token_is_renewed_once_and_a_rejecting_server_is_not_looped`, `the_modern_probe_and_legacy_initialize_share_the_retry_budget`; d: `expiry_renews_before_sending_and_a_token_without_expires_in_lives_until_a_401`, `a_401_after_proactive_renewal_rediscovers_at_the_advertised_url`; e: `an_insufficient_scope_answer_aborts_without_a_token_request`; f: `malformed_answers_are_refused_typed_and_no_authorized_request_follows`. |
| AC6 g | Not claimed here: production AC6g belongs to 23.9 (frozen intent). The daemon refusal witness J::`the_daemon_reports_insufficient_scope_typed_for_a_real_challenge_only` is a typed-refusal-at-Butler observation, not an AC6g claim. |
| AC7 | W J::`a_bearer_and_oauth_together_leave_the_server_unconfigured`, `incomplete_or_invalid_oauth_configuration_refuses_that_server_with_a_code`, `undecodable_oauth_setting_is_never_treated_as_absent`; `crates/maos-bin/tests/mcp_oauth_unsupported_build_23_1.rs` (no-default-features shape). Static-path candidate results are recorded below. |
| AC8 build shapes, gates, fuzz, size, 10x busy-loop | **(b)**, results below. Hosted run id, macOS runtime and the one hosted round are **(c)**. |
| AC8 HTTPS journey | D-23-1-22 A accepts the loopback-HTTP OAuth journey plus the separate positive hermetic-CA HTTPS transport exchange `pinned_https_verifies_the_url_name_and_delivers_credentials_only_over_tls`. A full positive HTTPS resource-POST journey is not proved and was not required by original AC8; it remains a release-time hold (`RELEASE-HOLDS.md` 23-1.d). A live operator run is only a release-time exception. |
| AC9 | W `RELEASE-HOLDS.md` rows `23-1.a`-`23-1.e` and the `docs/maos.dev/run-maos.md` env table were read present on this tree (task already `[x]`). Re-derivation at landing is the integration owner's step. |
| Plan task `[ ]` proof tests | Test matrix has witnesses as qualified above; the box remains open. |
| Plan task `[ ]` records | Local isolated plants are recorded below; hosted and macOS legs remain open (c). |

**Zeroization, stated honestly.** Fixed-capacity storage (`Zeroizing::new(vec![0_u8; CAPACITY])` in `read_capped`, wiped on every exit; discarded over-cap tail zeroed; selected header in `Zeroizing<String>`) is established by reading source only. No test observes freed heap, and none should claim to: a post-free read is undefined behavior or allocator-dependent. Behavioral tests prove delivery, refusal and cap boundaries, not wipe. The 2026-12-05 review reached the same static conclusion. One reading note: `Vec::truncate` keeps capacity and `mem::take` hands the allocation to the caller, so the returned body is the caller's to wipe; no OAuth path reads `read_capped` output into an unwiped second buffer on the paths I read, `[INFERENCE]` for paths I did not open.

**Candidate-delta flags.** `crates/maos-kernel-core/Cargo.toml` gains `zeroize = "1"` and `Cargo.lock` gains the matching `maos-kernel-core` edge. The crate is already in the workspace lock graph for `maos-mcp`/`maos-secrets`, `[INFERENCE]` from the lock hunk showing only an added edge. The current fuzz-lock and release-size results and the landing-time limit-file decision are recorded below.

**Verification commands for the orchestrator (b).** Prefix every cargo line with `ENVP='env -u CI -u GITHUB_ACTIONS CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=<target dir>'` and keep `--locked --offline`. Run from the repository root.

1. New and existing journey tests. `$ENVP cargo test --locked --offline -p maos-journey-test --test mcp_oauth_23_1`. Result: see verification record below.
2. AC7 static path. `$ENVP cargo test --locked --offline -p maos-journey-test --test mcp_conformance_18_8` expects 15 passed; `$ENVP cargo test --locked --offline -p maos-mcp --features oauth,fixture_replay --test streamable_http_concurrency_18_8 --test stdio_transport_test --test mcp_client_trait_test` expects all passed, none changed (`fixture_replay` is required by the third test; observed). The 15-test count in the frozen text spans two files; record each file's own count.
3. AC7 unsupported build. `$ENVP cargo test --locked --offline -p maos-bin --no-default-features --features network,wasm-host --test mcp_oauth_unsupported_build_23_1` expects 3 passed. Then `$ENVP cargo tree --locked --offline -p maos-bin --no-default-features --features network,wasm-host -i maos-mcp -e features | rg -c oauth` expects `0` matches (no OAuth feature on the path), `[INFERENCE]` about exact output; the observable is "no `oauth` feature edge".
4. AC8 build shapes, each `$ENVP cargo check --locked --offline` with: `-p maos-bin`; `-p maos-bin --features network`; `-p maos-bin --features wasm-host`; `-p maos-bin --no-default-features`; `-p maos-bin --no-default-features --features network,wasm-host`; `-p maos-mcp --features oauth --all-targets`; `-p maos-mcp`. Expected: exit 0 each; record the seven exit codes.
5. AC8 gates, each `$ENVP cargo run --locked --offline -p xtask -- <gate>`: `check-composition-root-completeness --json`, `check-env-contract --json` (the frozen story expected 162 to 194 under D-23-1-10 B; record the observed count), `check-dependency-closure --json`, `check-kernel-baseline --json`, `kloc-check --json` (last receipt 22,212 of 24,000, passed), `check-test-cost --json`. Plus `cargo deny check` and `cargo fmt --all --check`. Expected: exit 0; any failure is a finding, not a retry.
6. AC8 daemon tests under a key file. `umask 077; KEY=$(mktemp); head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n' > "$KEY"; MAOS_AUDIT_KEY="$KEY" $ENVP cargo test --locked --offline -p maos-journey-test --test mcp_oauth_23_1 daemon; rm -f "$KEY"`. The daemon tests already export their own fixture key to the child; this is the hosted-CI job-wide shape. Expected: the three tests whose names contain `daemon` pass. Build the daemon first with `$ENVP cargo build --locked --offline -p maos-bin -p maos-cli` (the helper refuses a stale binary).
7. AC8 fuzz lock (D-23-1-15 A). In `crates/maos-kernel-core/fuzz`, `cargo +nightly fuzz build` finished OK offline in 55 s. The fuzz `Cargo.lock` gained exactly one line, the `zeroize` edge: the intended D-23-1-15 A lock change.
8. AC8 concurrency: the four concurrency tests ran 10 times under 16 busy loops, with host load before the run at 8; 10/10 runs passed, four tests each. `[INFERENCE]` that these four are the complete set of new concurrent tests (AC2 a, AC6 a, c; AC6 g is not claimed).
9. AC8 size: `cargo build --locked --release -p maos-bin --bin maos`, rustc 1.100.0, 174 s. Unstripped 52,132,344 B; stripped 39,293,528 B. The 2026-12-06 ruling raises the in-tree ceiling to 48,836,277 B, superseding the older ruled 41,943,040 B ceiling for that gate. It lifts D-23-1-16 A's prohibition on editing the limit; the orchestrator changed `tests/integration/release-size-limit`. This individual measurement is not an integrated binary measurement; re-measure at landing. Stories 23.3 and 23.5 individually measured 39,737,816 B and 40,154,704 B; 23.5's independent listener-size spike is not waived.
10. macOS compile check: not run because the target is not installed. Hosted macOS runtime remains a separate leg.

**Isolated per-guard plants (b).** The plant descriptions and intended anchors follow; the observed results and restoration method are in the verification record below. Individual expected outcomes not explicitly reported there remain `[INFERENCE]`.

| ID | Plant (file, symbol) | Expected red |
|---|---|---|
| E231-P1 | `maos-secrets/src/http_kms.rs`, `impl Write for DeadlineSocket::write`: drop `time_left(self.deadline)?` so the write timeout is `self.io_timeout` alone | `timed_http_bind_23_1::a_plain_http_write_to_a_slow_peer_ends_at_the_absolute_deadline`. Bound the run with a shell `timeout 120`; a hang is a red, not a pass. |
| E231-P2 | same file, `read_capped`: replace the `if !truncate { return Err(..) }` branch with truncation for every status | `the_body_cap_refuses_a_2xx_and_truncates_other_statuses` |
| E231-P3 | `maos-secrets/src/http_kms.rs` `http_post_exchange_with_forbidden_header` (`TimedHttp` override): select `forbidden_header` for every status. **No production path reaches this override** (and none reaches the `PolicedIo` override in `maos-domain/src/outbound.rs`): the only production caller is `streamable_http.rs`, through the kernel adapter. This plant checks contract coverage only and is not evidence for the production rule; use E231-P10/P11 for that. | `timed_http_bind_23_1::only_a_403_selects_the_forbidden_header_from_that_same_response` |
| E231-P4 | `maos-mcp/src/transport/streamable_http.rs`: add `last: Option<String>` to `Invocation`, store every non-empty `exchange.header` in `post_oauth`, and for a 403 initialize use `exchange.header.or(last)` as the challenge | J::`a_prior_responses_challenge_never_types_a_later_initialize_403` (case 1; case 2 keeps its own header and stays green) |
| E231-P5 | same file, `post_oauth`: `scope_refused = exchange.status == 403 && challenge.is_some()` (drop the `insufficient_scope` check) | J::`a_prior_responses_challenge_never_types_a_later_initialize_403` (case 2: a 403 `Bearer realm` challenge is not typed). `a_legacy_initialize_403_is_insufficient_scope_only_for_a_real_bearer_challenge` has no such case (its variants are `InsufficientScope`, `UnrelatedHeader`, `NoChallenge`). |
| E231-P6 | same file, `Invocation::remember`: `self.sent.clear()` before the push (current generation only) | J::`an_earlier_generations_bearer_echoed_after_rotation_is_withheld_whole` (`reflect=true`) and U::`every_bearer_of_the_invocation_is_withheld_across_rotation` |
| E231-P7a | same file, `reflects_credential`: stop exempting the expected framing id | J::`a_bearer_equal_to_the_json_rpc_id_is_framing_only_where_it_is_the_id` (first block) and U::`a_framing_id_equal_to_the_bearer_is_not_a_reflection` |
| E231-P7b | same file, `reflects_credential`/`json_reflects`: drop the `slot == Slot::Id` guard so a number equal to the id is exempt in any position | J::`a_bearer_equal_to_the_json_rpc_id_is_framing_only_where_it_is_the_id` and U::`only_the_id_this_client_sent_is_framing`; see verification record for the initial gap and rerun. |
| E231-P8 | `maos-mcp/src/oauth/mod.rs`, `Cell::invalidate`: drop the generation-id comparison (evict whatever token is current) | U::`a_stale_rejection_cannot_evict_new_discovery` and `freshness_follows_the_generation_not_the_holder` |
| E231-P9 | same file/streamable_http: `proves_authentication` returns `true` for every status | U::`only_success_or_an_explicit_scope_refusal_proves_authentication` |
| E231-P10 | `crates/maos-kernel-core/src/io/mod.rs` `IoSubsystemAdapter::post_exchange`: never select the forbidden header (`_ => response_header`) | J::`a_legacy_initialize_403_is_insufficient_scope_only_for_a_real_bearer_challenge` |
| E231-P11 | same site: select `forbidden_header` for every status | J::`a_legacy_server_401_on_initialize_takes_the_well_known_path_then_the_handshake_completes` |

The frozen story's own historical plants (`archive-v6/.../23-1-mcp-oauth-client-evidence/proven-red/`: P1a no `resource`, P1b issuer by prefix, P2a shared token cache, P2b no issuer membership, P3 token body in error, P5 unpoliced port, P8 bind without pinned resolver, P6a no single-flight, P6b no retry budget, P7 bearer conflict) are **not** re-run by this pass; each must be re-planted on this candidate with the witnesses in the acceptance map (P6g is 23.9). The archived reds are evidence of their own revision only.

**Decision: D-23-1-13-R — RULED option A by operator, 2026-12-06.**

| Field | Content |
|---|---|
| Question | Accept the narrow exception to D-23-1-06 A: on legacy `initialize`, besides `Mcp-Session-Id`, read `WWW-Authenticate` **from that same response only when its status is 403**, and type it `oauth_insufficient_scope` only when it is a Bearer challenge with `error="insufficient_scope"` (D-23-1-13 A)? |
| Provenance | The seam is a narrowed form of the declined **D-23-1-06 B** (widen the port across maos-domain, `PolicedIo`, `TimedHttp` and the kernel adapter; forecast +10..+25 kernel lines, archived story D-23-1-06 row). Option A was ruled on 2026-12-06. |
| Option **A, accept** | Keep the candidate. On a legacy server the `initialize` 403 with an explicit Bearer `insufficient_scope` challenge becomes the typed refusal; no token is minted, initialize is not replayed, the successful initialize keeps its session id. Cost, measured: the kernel pin moved from 28,394 to 28,434 physical lines (**+40**; `io/mod.rs` +38/-2, `mcp/mod.rs` +5/-1). Not all of it is the seam: the `mcp/mod.rs` typed-error mapping and the `Zeroizing` hold of the selected header (the 2026-12-05 repair) are separate; the tokei share is `[UNVERIFIED]`. Four touch points carry the seam: `IoSubsystemPort`, `PolicedIo`, `TimedHttp` and the kernel adapter; the `PolicedIo` and `TimedHttp` overrides are on no production path. D-23-1-06 A is amended in the plan record. |
| Option **B, reject** | Revert the seam. Only the `initialize` step loses the typed refusal: its 403 becomes a plain `HttpStatus 403`. Legacy `tools/call` and notifications already request `WWW-Authenticate` and stay typed. The seam lines go; the typed-error mapping and the 2026-12-05 `Zeroizing` repair are not recovered by B. The I/O matrix row "Initialize" and the Intent sentence on legacy initialize are narrowed by a plan change; the "Initialize" tests (J initialize-403 and the new carry-over test) are removed or rewritten. |
| Option **C, read the challenge on any initialize status** | Reverses D-23-1-06 A's fallback: an initialize 401 would then carry a server-supplied `resource_metadata` that drives discovery, instead of the well-known URIs. Requires rewriting the initialize-401 journey scenario (the `never-read` URL case in `a_legacy_server_401_on_initialize_takes_the_well_known_path_then_the_handshake_completes`) and the matrix row. It need not add kernel lines (widening the status match), and a 401's own header is still same-response, so it does not reopen carry-over; the cost is the discovery-source change. |
| Recommendation | **A.** It restores the typed refusal on the one step that lost it, with the smallest rule (403, same response, exact `insufficient_scope`), the +40 lines leave the kernel at 28,434 physical lines under the ADR-069 envelope (tokei 22,212 of 24,000 at the last measure), and independent review recommended it. B is acceptable if the operator prefers D-23-1-06 A unamended. |
| Disposition | Operator ruled A on 2026-12-06; D-23-1-06 A is amended by this narrow exception. |

**Decision: D-23-1-22 — RULED option A by operator, 2026-12-06.** The "full HTTPS journey" was named only in this plan's "Still open" note, not in the original AC8. The original AC8 has no HTTPS leg; original AC9(e) and D-23-1-18 A already rule loopback-http fixtures, with a hold row in `RELEASE-HOLDS.md` (`23-1.d`/`23-1.e`).

| Field | Content |
|---|---|
| Question | Does the story owe a positive full-stack HTTPS OAuth journey, and if so how is it evidenced? |
| Option **A, confirm AC9(e)/D-23-1-18 A** | No HTTPS journey is owed. The hermetic proof is the loopback-http journey plus the one positive hermetic-CA HTTPS exchange that exists, `oauth_transport_tests::pinned_https_verifies_the_url_name_and_delivers_credentials_only_over_tls` in `crates/maos-secrets/src/http_kms.rs`. The pinned-route tests in `timed_http_bind_23_1` prove routing and refusal, not a handshake. Cost: the resource-POST half over TLS (kernel agent) has no positive exchange; it stays a documented hold. |
| Option **B, live proof** | One operator-run check against a real HTTPS IdP and MCP server on the bundled webpki roots, recorded with date, revision and redacted outcome. Cost: operator-owned IdP and MCP, a secret, an external run; cannot be done offline or by a delegate. |
| Option **C, hermetic CA journey** | Needs more than root injection. `TimedHttp` already has crate-private root injection and `rcgen` is already a dev-dependency of `maos-secrets`, so those are cheap. But an https issuer requires an https resource (`crates/maos-mcp/src/oauth/mod.rs`), and the resource POST uses the kernel ureq agent, which has no root hook. So C needs a kernel trust hook (ADR-069 lines) plus a cross-crate hook through `Wiring`, and a fresh independent review. The "no private-CA setting" it would touch is `RELEASE-HOLDS.md` `23-1.d`, not part of this plan's frozen block. |
| Recommendation | **A**: the original ACs do not require the journey, the exchange that matters (credentials only over verified TLS) has a hermetic positive test, and C spends kernel lines on test plumbing. Take **B** only if the operator wants a release-time live exception. |
| Disposition | Operator ruled A on 2026-12-06. The resource-POST HTTPS journey remains unproved and a release-time hold; B is only a release-time live operator exception. |

**Deferred after local-evidence closure:** Hosted Linux and macOS receipts, the first hosted run id and the one-hosted-round budget; macOS target/runtime; independent review of the exact landing revision; AC6g owned by 23.9; and release claim boundaries 23-1.a–e, including the positive HTTPS resource-POST hold and the release-time live HTTPS exception. AC9 rows exist but must be re-derived on the landing tree; their presence does not prove the held claims.

### Verification record (2026-12-06)

Orchestrator-observed in the local verification run (hosted CI not run):

- Journey `mcp_oauth_23_1`: 37 passed after the review-driven five-case framing table and the header-selection pin (`Scripted::selections`). The table covers a delivered control, string, number outside the id slot, nested member named `id`, and error code 1.
- Plants were applied one at a time, in place, with hashed restore; all were restored. P1–P9, including P7a/P7b, went red on intended tests earlier, except that the first P7b run turned only the unit test red while the journey test stayed green (a test gap). After the table rewrite P7b was red on both `a_bearer_equal_to_the_json_rpc_id_is_framing_only_where_it_is_the_id` (journey) and `transport::streamable_http::tests::reflection::only_the_id_this_client_sent_is_framing` (unit). Kernel-adapter P10 (never selects forbidden header) was red on `a_legacy_initialize_403_is_insufficient_scope_only_for_a_real_bearer_challenge`; P11 (selects it for every status) was red on `a_legacy_server_401_on_initialize_takes_the_well_known_path_then_the_handshake_completes`. Total: 12 plants, every anchor unique. Plant wall-clock times were not supplied.
- Commands 7–9 and their results are recorded above.
- AC7 static: `mcp_conformance_18_8` 15, `streamable_http_concurrency_18_8` 2, `stdio_transport_test` 9 and `mcp_client_trait_test` 1 passed. Unsupported build: 3 passed, no `oauth` feature edge on the path. Seven build shapes: exit 0. Gates: composition-root, env-contract, dependency-closure, `kloc-check` and `check-test-cost` passed; `check-kernel-baseline` first FAILED (28,434 versus pinned 28,429, `io/mod.rs`) and passed after guarded re-pin `scripts/repin.py --apply --story 23-1`. `cargo deny` and rustfmt check passed. Daemon tests under a 0600 key file passed.
- Remaining unrun platform legs: macOS target (not installed), hosted Linux and hosted macOS. No hosted run ID is available. The operator ruled both decisions above on 2026-12-06.

**Independent review of this pass (summary).** Verdict: no production defect; one test defect (H1, fixed above). M1 fixed: the scripted port now records the header it was asked to select and whether the reply held it, and the carry-over test asserts the authorized probe's 400 returned `WWW-Authenticate` exactly when `prior` is set. M2 recorded: P3 plants a non-production override, so P10/P11 on the real adapter are added and the Initialize row is relabelled. M3 and M4: both D-rows restated above. Open low items: L3 (a carry-over that remembers only the parsed 401 challenge is not covered, because `unauthorized()` never carries an `error=`; optional extra case: anonymous 401 with `Bearer error="insufficient_scope", resource_metadata=...`, a plain 400, a bare 403, expecting a plain 403).
