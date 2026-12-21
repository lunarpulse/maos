---
id: 10
type: story
title: "Another face can mount on the shared TLS listener's async driver"
parent: epic-35-claims-that-hold
covers: [R2, R7]
after: [9]
refined: false
hitl: false
risk: medium
---

# Another face can mount on the shared TLS listener's async driver

## Description

The shared TLS endpoint from story 9 gains its async driver, with the same handshake deadline, connection cap and audience registry, so E39's MCP face composes onto it instead of building a second listener; as the last story it reruns story 8's exit journey on the final tree.

This story moves epic R2 (the listener is built once, here: epic Boundaries, AD-21) and R7 (the E35 exit: holes 1 to 5 closed, each with its offline-verify leg) under INV-2 (mediated or refused: the new bind is a named `listener` site), INV-5 (fail closed), INV-6 (no gaps), INV-9 (kernel envelope) and INV-10 (compatibility). It closes no OKR-1 hole itself: hole 2 closes in story 9 and hole 5 in story 7. It is the epic's exit story: it reruns C-9's journey, the five feature shapes, the compatibility checks and the kernel ledger on the final tree, records the OKR-1 reading, and settles the two E35 items in `_bmad-output/initiative-maos/deferred-work.md` as D-35.10-08 and D-35.10-09 rule. It adds no Host key, no absent class and no environment name; no production face mounts on the async driver before E39.

## Requirements

Cites are measured at HEAD `daf32b56` (stories 35.1 to 35.6 built; story 35.7 in build, its files uncommitted in the working tree; story 35.8 refined with D-rows pending; story 35.9 refined in parallel, no file at HEAD). What story 9 builds (`crates/maos-bin/src/tls_listener.rs`, `TlsEndpoint`, the sync driver, the audience registry, `[host.remote_door]`, the duplicate-audience code, `claim.hole2.operator`) and what story 8 builds (`claims_hold_35.rs`, `maos preflight --upgrade`) is forecast from the entries, C-5, C-9 and `contract.yaml`, and is re-measured when this story is planned. A criterion that names a D-row follows that row's recommended option until the operator rules (see Notes). Atomic criteria, numbered 1 to 21.

1. **A face outside the listener module mounts on the async driver** (R2; AD-21; C-5)
   **Given** a `TlsEndpoint` built through story 9's constructor from `{bind, tls_cert, tls_key, connections, handshake_secs, request_secs}`
   **When** a fixture face that lives outside `tls_listener.rs` and uses only its public API is served through the async driver
   **Then** a TLS client trusting the endpoint's certificate completes a handshake and the face receives the connection as `tokio_rustls::server::TlsStream<tokio::net::TcpStream>`
   **And** the face mounts through the face API of D-35.10-02
   Cites: `contract.yaml:194-214` (`tls_listener`; async driver `:207-210`), `:12` (consumer E39); `arch-epic-epic-35-claims-that-hold.md:264` (one endpoint), `:267` (async driver), `:284` (fixture face proof), `:538-542` (AD-21); pattern `crates/maos-a2a-http/src/server.rs:395-409` (`A2aServer::serve`), `:424-465` (`run_connection`). Forecast: story 9's `TlsEndpoint`.

2. **The async driver offers the endpoint's TLS terms and asks for no client certificate** (R2; C-5)
   **Given** the endpoint of criterion 1
   **When** a TLS 1.3-only client and a TLS 1.2-only client connect, each with a client-certificate resolver that records whether it is asked
   **Then** both handshakes complete with ALPN `http/1.1` and the endpoint's certificate
   **And** neither client's resolver is asked for a certificate
   Cites: `contract.yaml:199` (`tls: ring, 1.3 and 1.2, http/1.1, client_auth none`); `arch-epic-epic-35-claims-that-hold.md:264`. Contrast: the A2A server config offers optional client authentication (`crates/maos-a2a-http/src/server.rs:116-140` `PossessionVerifier`, `:180-194` `tls_server_config`), see D-35.10-04.

3. **A plaintext client never reaches the face** (R2; INV-5)
   **Given** the endpoint of criterion 1 with `connections = 1`
   **When** a client sends a plaintext HTTP/1.1 request to it
   **Then** the handshake fails, the face is never invoked, and a following TLS client completes a handshake on the freed permit
   Cites: `crates/maos-a2a-http/src/server.rs:427-436` (handshake failure ends the connection before the service); C-5 hole-2 proof "a plaintext connection fails the handshake" (`arch-epic-epic-35-claims-that-hold.md:281`).

4. **A stalled handshake is dropped at `handshake_secs`** (R2; INV-5; entry verify)
   **Given** the endpoint with `handshake_secs = 1` and `connections = 1`
   **When** one client opens a TCP connection and sends nothing, and another sends a partial ClientHello and stops
   **Then** the server closes each connection once `handshake_secs` elapses, the face is never invoked, and a following TLS client completes a handshake on the freed permit
   Cites: `contract.yaml:212` (`handshake: driver, before the face sees the stream`); `arch-epic-epic-35-claims-that-hold.md:268`; `crates/maos-a2a-http/src/server.rs:427` (`tokio::time::timeout(handshake_timeout, acceptor.accept(..))`).

5. **A connection over the cap is refused** (R2; INV-5; entry verify; D-35.10-03)
   **Given** the endpoint with `connections = 2` and two handshaken connections held open by their clients
   **When** a third client connects
   **Then** the third connection is refused as D-35.10-03 rules, and the face is invoked exactly twice
   Cites: `contract.yaml:198` (`connections`); `crates/maos-a2a-http/src/server.rs:411-422` (`try_acquire_owned`, refused and counted), `:197-231` (`ServerLimits`, default 64); `crates/maos-bin/src/host_a2a.rs:124-142` (A2A `connections` default 64).

6. **Permits are freed when a connection drops** (R2; entry verify)
   **Given** the state of criterion 5
   **When** one held connection ends (its client closes, or the face returns)
   **Then** a new client completes a handshake and reaches the face without a restart of the driver
   Cites: `contract.yaml:214` (`permit_release: on connection drop`); `crates/maos-a2a-http/src/server.rs:417-420` (the permit lives as long as the connection task).

7. **Each connection has one absolute deadline** (R2; INV-5; D-35.10-01)
   **Given** the endpoint with `request_secs = 2` and a face that reads until its client stops
   **When** one client completes the handshake and stays idle, and another sends one byte at a time inside every read timeout
   **Then** each connection is dropped once handshake completion plus `request_secs` has elapsed, whatever progress its client makes, by the means D-35.10-01 rules
   **And** each permit is freed, and a following client is served
   Cites: `contract.yaml:213` (`request: one absolute deadline = handshake completion + request_secs`); `arch-epic-epic-35-claims-that-hold.md:268`, `:282` (sync-driver proof), `:541` (AD-21 "enforced by the face").

8. **Stopping the driver drops every connection** (R2; spine AD-13 consumed by E42)
   **Given** the async driver serving two open connections
   **When** its stop is triggered
   **Then** it accepts no further connection, both open connections are closed, and their permits are released
   Cites: `crates/maos-a2a-http/src/server.rs:395-409` ("Accept until `shutdown` resolves; open connections are then dropped"); `crates/maos-bin/src/a2a_listener.rs:155-168` (`A2aListener::shutdown`); `arch-epic-epic-35-claims-that-hold.md:539` (E42: stop reaches the door).

9. **A face with the door's audience refuses boot** (R2; AD-21 audience rule; entry verify)
   **Given** the audience registry with the off-host door's `sso_audience` registered as story 9 does
   **When** the fixture face registers an audience equal to it, and another fixture registers it with only a trailing `/` added
   **Then** each registration is refused with story 9's typed duplicate-audience code before the face's endpoint binds
   **And** a face with a distinct audience registers and binds
   Cites: `contract.yaml:202` (`audience_rule`); `arch-epic-epic-35-claims-that-hold.md:270`; `docs/adr/ADR-071-host-configuration-file.md:119-120` (the A2A rule this extends); `crates/maos-bin/src/host_a2a.rs:857-869` (`refuse_door_audience`: trailing `/` ignored). Forecast: story 9's registry and code.

10. **A face with an A2A listener's audience refuses boot** (R2; AD-21)
    **Given** a `[host.a2a]` listener table whose effective audiences are registered
    **When** the fixture face registers one of those audiences
    **Then** the registration is refused with the same typed code
    Cites: `crates/maos-bin/src/host_a2a.rs:261` (`effective_audiences`), `:289-293` (`refuse_door_audience` over them); `contract.yaml:202` ("remote door, A2A, MCP").

11. **The async driver exists only in an online-adapters build** (R2; epic C6; C-9)
    **Given** `crates/maos-bin/Cargo.toml` at the end of this story
    **When** `maos-bin` builds with `--no-default-features --features network,wasm-host` and with `--no-default-features --features air-gap`
    **Then** both builds compile without the async driver
    **And** `tokio-rustls` is a production dependency of `maos-bin` only through `online-adapters`, and `Cargo.lock` gains no package
    Cites: `crates/maos-bin/Cargo.toml:15` (default), `:36` (`online-adapters`), `:37` (`air-gap`), `:146`, `:156` (`tokio-rustls` is a dev-dependency only at HEAD); `crates/maos-bin/src/lib.rs:9-10` (`a2a_listener` under `online-adapters`); `Cargo.lock` (`tokio-rustls` 0.26.4 already resolved for `maos-bin`).

12. **The new bind is a named listener site and the table holds the driver's tests** (R2; R6; epic C1, C2; D-35.10-05)
    **Given** the tree at the end of this story
    **When** `cargo xtask check-outbound-sites` and `cargo xtask check-failure-modes` run
    **Then** both pass, with one `listener` entry for the async driver's bind and no other new `outbound-sites.toml` entry
    **And** the failure-mode row of D-35.10-05 names the async driver's handshake, cap and deadline tests, and its marker is on the async driver's code
    Cites: `xtask/outbound-sites.toml:12` (`listener` kind), `:79-84` (the A2A listener's entry, the pattern); HEAD `docs/controls/failure-modes.toml:97-107` (`door_authentication`), `:156-162` (hole 2); `xtask/src/check_failure_modes.rs:9-19` (rules).

13. **The exit journey passes on the final tree** (R7; C-9)
    **Given** `crates/maos-journey-test/tests/claims_hold_35.rs` with story 8's wave-1 legs and story 9's off-host `maosctl` leg, and prebuilt binaries from the final tree
    **When** it runs
    **Then** every leg passes, except a substrate-gated leg, which is reported as D-35.8-14 rules and is not counted as a pass
    Cites: `arch-epic-epic-35-claims-that-hold.md:357-363` (wave 1; A5's TLS leg); 35.8 story criteria 18 to 20 (forecast); `crates/maos-journey-test/tests/interop_session_23.rs:3-27` (pattern); `crates/maos-journey-test/src/host.rs:25` (`Binaries`), `:47` (`Host`).

14. **The offline report closes exactly holes 1 to 5** (R7; C-8, C-9; OKR-1)
    **Given** the journey's home after its legs
    **When** it runs `maos verify --offline --config <host.toml>`
    **Then** the set of holes with a `claim.hole<N>.*` leg at `PASS` equals the set of `[[hole]]` rows with `status = "closed"`, and both are {1, 2, 3, 4, 5}
    **And** holes 6 and 7 stay `open` with owner `E43`, and the `claim.hole3.metering` evidence names the Host's `budget_refusal` value
    Cites: `crates/maos-bin/src/verify.rs:197` (`USAGE`, `--config`), `:256` (`resolve_settings`); `crates/maos-bin/src/verify_exercises.rs:50` (`SPECS: [Spec; 16]`), `:158`, `:166`, `:174` (holes 4, 1, 3 at HEAD; 2 and 5 forecast from stories 9 and 7); HEAD `docs/controls/failure-modes.toml:146-205` (holes 1, 3, 4 closed; 2, 5, 6, 7 open); `contract.yaml:306-309`.

15. **The five feature shapes compile on the final tree** (R7; epic Done when; C-9)
    **Given** the final tree
    **When** `maos-bin` is checked with `--no-default-features --features air-gap`, `--no-default-features`, `--features network`, `--no-default-features --features network,wasm-host` and the default features
    **Then** each of the five compiles
    Cites: `_bmad-output/initiative-maos/tickets/epic-29-residual-closure/epic-29-residual-closure-retrospective.md:19`; `contract.yaml:310`; `docs/testing/proof-contract.md:232-236` (air-gap compile control and posture runs).

16. **Compatibility holds on the final tree** (R7; epic C6; INV-10)
    **Given** the final tree
    **When** the compatibility checks run
    **Then** `ABI_VERSION` is 1, `abi-diff` against `abi-baseline/v1-pre-bump.txt` and `check-host-surface` pass, and a v1.1 audit bundle verifies as D-35.8-15 rules
    Cites: `crates/maos-spirit-abi/src/lib.rs:74`; `.github/workflows/discipline.yml:624-642` (`abi-diff`); `xtask/src/check_host_surface.rs:45`; `crates/maos-bin/src/verify.rs:183` (`audit.bundle`); `contract.yaml:311`.

17. **The epic's kernel ledger nets to zero or below** (R7; epic C5, Done when; INV-9)
    **Given** the epic base `35a799a9` and the final tree
    **When** `check-kernel-baseline --json` and `kloc-check --json` run and `git diff --numstat 35a799a9 -- crates/maos-kernel-core/src` is read
    **Then** the `maos-kernel-core` tokei count is at most 22,948 and the net diff of kernel production lines is zero or below
    **And** the exit record of D-35.10-11 lists each E35 story's recorded kernel delta
    Cites: `xtask/kloc.toml:5` (envelope 24,000, alarm 23,000); `xtask/kernel-core-baseline.toml:3` (29,349 lines), `:9` (set hash); `docs/adr/ADR-069-kernel-core-envelope-through-v1.md:105-121` (2026-11-24 amendment). Measured: `crates/maos-kernel-core/src` unchanged from `35a799a9` to HEAD (only three kernel test files changed); tokei 22,948 at both.

18. **The upgrade report is on the tree that carries the refusals** (R8; epic Done when)
    **Given** the final tree, which carries the outbound and publisher-pin refusals
    **When** the exit record is written
    **Then** it shows `maos preflight --config <host.toml> --upgrade` run on a fixture Host and the pre-tag line of D-35.8-13 present
    Cites: `epic-35-claims-that-hold.md:59`; `arch-epic-epic-35-claims-that-hold.md:326` (release rule); `docs/release/tag-procedure.md:77` (Pre-tag checklist); 35.8 story criteria 16 and 23 (forecast).

19. **The two deferred E35 items are settled** (R6; R3; INV-6; D-35.10-08, D-35.10-09)
    **Given** `_bmad-output/initiative-maos/deferred-work.md` entries for the kernel-owned `outbound_unbound_refused` site and story 4's AC8
    **When** this story closes
    **Then** each entry is closed with its evidence or rewritten with its new owner and trigger, as D-35.10-08 and D-35.10-09 rule
    Cites: `_bmad-output/initiative-maos/deferred-work.md:1-3` (kernel site), `:5-8` (AC8); `crates/maos-kernel-core/src/io/mod.rs:131`; HEAD `docs/controls/failure-modes.toml:30`, `:210` ("frozen and outside the scan"); `xtask/src/check_failure_modes.rs:21-22`, `:36`, `:316`; `crates/maos-bin/tests/worker_budget_subject_35_5.rs:397` (`mod live`), `:669`, `:676`.

20. **The records carry the exit** (R7; epic C3; D-35.10-06, D-35.10-07, D-35.10-10, D-35.10-11)
    **Given** the tree at the end of this story
    **When** an operator reads the records
    **Then** `RELEASE-HOLDS.md`, the shared-listener ADR, the proof contract's standing set and the exit record carry what D-35.10-06, D-35.10-07, D-35.10-10 and D-35.10-11 rule
    **And** `cargo xtask check-ticket-tree` passes, and so does `verification_set_29_4` when the standing set changes
    Cites: `RELEASE-HOLDS.md:487-514` (Epic 35 section; rows 35-4.a, 35-5.a, 35-3.a, 35-6.a); `docs/testing/proof-contract.md:192-253` (standing set); `crates/maos-bin/tests/residual_closure_29/verification_set_29_4.rs`; `docs/adr/ADR-062-mutating-operator-surface.md` (amendments to `:409`).

21. **A regression the rerun finds is handled as ruled** (R7; INV-6; D-35.10-12)
    **Given** a red found by criteria 13 to 17 on the final tree
    **When** the story handles it
    **Then** it is fixed or reported as D-35.10-12 rules, and the exit record names it with its cause and outcome
    Cites: `docs/testing/proof-contract.md:14-26` (one run on the final tree), `:47-50` (closing re-runs the tree-bound tests).

## Constraints

- No new Host key, absent class or environment name; the fixture face is test code, and no production face mounts on the async driver in E35 (E39 owns the MCP face; epic Boundaries).
- One endpoint: the async driver reuses story 9's config type, PEM loader, server config, permit pool and audience registry; a second copy of any of them is a defect (AD-21 "Prevents: a second TLS listener design").
- The sync driver, the door face, `[host.remote_door]`, the loopback door and its refusal at `crates/maos-control/src/lib.rs:1122-1127` are unchanged. The A2A listener changes only as D-35.10-04 rules.
- Story 9 is refined in parallel and story 7 is in build: before planning, re-measure every forecast cite (module, type and function names, the duplicate-audience code, the failure-mode row, leg ids, ADR numbers) against what landed; a difference is recorded in the plan, not silently absorbed.
- Shared files (`crates/maos-bin/Cargo.toml`, `tls_listener.rs`, `failure-modes.toml`, `outbound-sites.toml`, `RELEASE-HOLDS.md`, `proof-contract.md`, `deferred-work.md`, story 9's ADR) take additions in this story's own functions, rows and paragraphs.
- Review by path: if `docs/testing/trust-boundary-paths.txt` lists the listener file when this story lands, the change owes one other-family review (proof contract, Review by path; epic C8).
- Kernel forecast: 0 tokei (epic C5). Method: read the files this story touches (`crates/maos-bin/src/tls_listener.rs`, `crates/maos-bin/Cargo.toml`, one new test file under `crates/maos-bin/tests/`, `crates/maos-journey-test/tests/claims_hold_35.rs` only for a D-35.10-12 fix, `xtask/src/check_failure_modes.rs` under D-35.10-08 A, `docs/controls/failure-modes.toml`, `xtask/outbound-sites.toml`, `RELEASE-HOLDS.md`, `docs/testing/proof-contract.md`, `_bmad-output/initiative-maos/deferred-work.md`, story 9's ADR). None is under `crates/maos-kernel-core`. Under D-35.10-08 B the kernel gains one marker comment in `src/io/mod.rs`: 0 tokei, +1 physical line, pin moves. Measured at HEAD `daf32b56` (working tree with story 7's files): tokei 22,948 (alarm 23,000, envelope 24,000), physical pin 29,349 lines, 89 files, set hash `aad75377…`, `check-kernel-baseline` passed, `kloc-check` passed. Landing task: measure with `check-kernel-baseline --json` and `kloc-check --json`; on any nonzero delta re-pin with `scripts/repin.py --apply --story 35-10` and write the `kloc.toml` HISTORY row in the same commit.
- Proof (`docs/testing/proof-contract.md`): one run on the final tree; at most one plant per criterion; one real-tree plant at close: remove the handshake timeout from the async driver, observe criterion 4's test fail, restore from a copy, and record the per-plant wall-clock.
- Tests are hermetic and loopback-only, use self-signed certificates generated in the test (`rcgen`, already a `maos-bin` dependency through `network`, `crates/maos-bin/Cargo.toml:27`, `:88`), and wait with bounded liveness checks, never fixed sleeps as oracles.

## Boundaries

- Must not change: what the door, the sync driver, the A2A listener (beyond D-35.10-04), boot or the proxy decide; the journey's legs are rerun, not rewritten, except under D-35.10-12.
- Must not change: `RELEASE-HOLDS.md` rows other than what D-35.10-06 rules; hole rows of `failure-modes.toml` (no hole moves here).
- Out: the MCP face and any production face on the async driver (E39); mutual TLS at any face (spine AD-4); certificate rotation without restart (C-5); holes 6 and 7 (E43); fault injection across every control (E42); tagging v1.2.0 and its release notes (the operator's release process); the ADR-069 amendment recording the 2026-12-18 OQ-6 ruling (operator touch point, epic Boundaries).
- Touch point: story 9's `tls_listener.rs`, registry and ADR are this story's base; story 8's `claims_hold_35.rs` and `maos preflight --upgrade` are rerun and checked, not extended.
- Touch point: E39 consumes the async driver (`contract.yaml:12`; initiative `tickets.toml:48`, "35.2 and 35.10"); a deadline or face API that E39's streaming responses cannot use is an E39 discovery, not a change here.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/epic-35-claims-that-hold.md, sections Requirements (R2, R7), Constraints (C1, C2, C3, C5, C6, C8), Done when, Boundaries, Notes (story plan decision on story 10)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-5--shared-tls-listener-and-the-off-host-door-face-area-a5-wave-2-hole-2 (AD-21, async driver)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-9--epic-exit-verification (AD-24)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#kernel-forecast-ad-1
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml (tls_listener, operator_door_remote, verify_offline_legs, epic_exit)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-4; Contract index row "Shared TLS listener and `TlsFace`")
- architecture — docs/adr/ADR-071-host-configuration-file.md, `[host.a2a]` audience rule
- architecture — docs/adr/ADR-069-kernel-core-envelope-through-v1.md, Amendments 2026-11-12, 2026-11-24
- testing — docs/testing/proof-contract.md, The rule; Plants; Review re-execution; Standing local verification set
- record — RELEASE-HOLDS.md, Claim boundaries — Epic 35 release
- record — _bmad-output/initiative-maos/deferred-work.md, entries from stories 35.1 and 35.4
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-an-operator-sees-every-upgrade-refusal-before-switching-bina.md, criteria 18 to 23 and D-35.8-13, -14, -15, -16
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-a-cli-worker-s-provider-spend-is-held-to-its-budget-at-the-e-plan.md, Implementation Notes (slice 6, live Worker tests), Risk Register row 7
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-every-control-declares-how-it-fails-and-the-host-has-one-set-plan.md (the kernel-site deferral)

## Notes

- Risk medium: no Host behaviour changes and no production face uses the async driver in E35, but E39 inherits its handshake, cap, deadline and audience behaviour, and a wrong exit rerun misstates OKR-1 for the epic. Check beyond the criteria: the exit record's hole set is read back against `failure-modes.toml` by a second reader before the epic retrospective.
- OKR-1 / INV-7: moves R2 (the listener built once, both drivers) and R7 (the exit reading: Good when holes 1 to 5 are closed with legs, Passable when 1 to 3); moves INV-2, INV-5, INV-6, INV-9, INV-10. No hole changes status here.
- Reading (not open): story 8 leaves the final-tree rerun of the journey, feature shapes and kernel ledger here (35.8 Boundaries); D-35.8-14 (substrate-gated Worker leg) and D-35.8-15 (v1.1 bundle; its option C moves the check here) bind criteria 13 and 16 as ruled.
- Reading (not open): E35 kernel ledger to date is zero: `git diff --stat 35a799a9 HEAD -- crates/maos-kernel-core/src` is empty; only `tests/anthropic_error_body_live_leg.rs`, `tests/inference_error_mapping_f2.rs` and `tests/io_redaction_and_status_20_4.rs` changed (6 lines each way, outside tokei and the pin).
- kloc forecast (method: read the touched files; production code, ungated, printed by `kloc-check`): `maos-bin` +120 to +230 (async accept loop 40 to 70; handshake timeout and permit 20 to 40; deadline per D-35.10-01 15 to 40; stop handle 20 to 40; async side of the face API 15 to 40); under D-35.10-04 B a further +60 to +120 in `maos-bin` and −50 to −100 in `maos-a2a-http`. `xtask` 0, or +30 to +70 under D-35.10-08 A. `maos-journey-test` 0 (a D-35.10-12 fix only). `maos-kernel-core` 0. Tests +350 to +600 (the async-driver test file), `xtask` tests +30 to +60 under D-35.10-08 A. Measured on the working tree at `daf32b56`: `maos-bin` 78,442, `maos-a2a-http` 2,155, `maos-journey-test` 2,085, `xtask` 55,875, `maos-kernel-core` 22,948.

### Open choices (D-rows; the operator rules, none is decided here)

| D-row | Question | Options | Recommendation | Evidence |
|---|---|---|---|---|
| D-35.10-01 | Who enforces the absolute `request_secs` deadline on the async driver? | **A** the driver runs the face's connection future under `tokio::time::timeout_at(handshake completion + request_secs)` and drops it at the deadline. **B** the driver hands the face the stream and the deadline, and the face enforces it. **C** the driver yields a deadline-carrying wrapper implementing `AsyncRead + AsyncWrite` that fails every read and write past the deadline (changes the yielded type in `contract.yaml:209`). | A | AD-21 says "enforced by the face" (`arch-epic…md:541`); C-5 says "each socket timeout is set to the time remaining", a sync-driver mechanism (`:268`); the entry's verify line names no async deadline. A cannot be forgotten by E39's face and keeps the contract's yielded type; E39's streaming responses would end at `request_secs` (Boundaries touch point). |
| D-35.10-02 | The face API both drivers mount through. | **A** one `TlsFace` trait (the spine's Contract index name): name, audience, and one entry per driver. **B** one free function per driver taking a handler, with audience registration a separate call. **C** the face API story 9 lands for the sync driver, with an async counterpart of the same shape. | C | Spine Contract index `arch-spine…md:397` names `TlsFace`; the arch doc and `contract.yaml:194-214` name no face type; story 9 is refined in parallel and its sync face is the first consumer. One API for E39. |
| D-35.10-03 | What happens to a connection over the cap? | **A** closed before the handshake and counted, as `A2aServer` does. **B** held in the accept queue until a permit frees or `handshake_secs` elapses. | A | `crates/maos-a2a-http/src/server.rs:411-422`; C-5 "the `A2aServer::serve` pattern" (`arch-epic…md:267`). B lets idle connections queue past the cap. The sync driver should follow the same rule (story 9). |
| D-35.10-04 | Does the A2A HTTP listener move onto the shared endpoint? | **A** no: A2A keeps `A2aServer` (optional client certificates for pinned peers, its own limits); only the PEM loader is shared (story 9), and the ADR of D-35.10-07 records A2A as the one other TLS accept loop. **B** yes: A2A's accept, handshake and permit loop moves onto the async driver, and the endpoint gains an optional-client-authentication mode. **C** A now, plus a ticket in E39 to move A2A when the MCP face lands. | A | C-5's endpoint has "no client authentication" (`arch-epic…md:264`); A2A offers optional client auth (`server.rs:116-140`, `:180-194`); spine AD-4 "Prevents a second TLS listener design" and "serves the door and, by composition, the MCP face" (`arch-spine…md:213-214`) names no A2A move; B grows this story's risk on a shipped listener (ADR-073). |
| D-35.10-05 | Which failure-mode row carries the async driver? | **A** the row story 9 adds for the shared endpoint (or the off-host door) gains the async tests, and its marker goes on the async driver's code. **B** a new control row `tls_listener` (both drivers: handshake, cap, deadline, audience; `closed`), separate from door authentication. | A | Epic C2 (a control this epic adds has its row in the story that adds it); HEAD `failure-modes.toml:97-107` (`door_authentication`, loopback bearer only); story 9 owns the first row for the endpoint. B fits only if story 9 put the endpoint inside the door row. |
| D-35.10-06 | What does `RELEASE-HOLDS.md` get at the exit? | **A** no new row; an "Epic 35 exit" paragraph in the section lead: holes 1 to 5 closed with their legs, the rows that stay (35-3.a, 35-4.a, 35-5.a, 35-6.a and those stories 7 to 9 add), and that no face but the door is served off-host before E39. **B** A plus row 35-10.a: the async driver is proven by a fixture face only. **C** no edit. | A | `RELEASE-HOLDS.md:487-509` (section rule: each row is a release-notes line; "Lifted by" paragraphs); epic C3 (a story that closes or opens a claim edits its row); this story opens and closes no claim; Done when "`RELEASE-HOLDS.md` show each closed hole". |
| D-35.10-07 | Where is the async driver's rule recorded? | **A** an amendment to the ADR story 9 writes for the shared listener: the deadline rule (D-01), face API (D-02), over-cap rule (D-03) and the A2A position (D-04). **B** no ADR change; C-5 and AD-21 suffice. | A | Spine "one ADR per AD from ADR-074" (`arch-epic…md:617`); HEAD has ADR-074 and ADR-075 (`docs/adr/`); ADR-062 holds the door's amendments to `:409`; E39 needs a stable record of the driver it mounts on. |
| D-35.10-08 | The kernel-owned `outbound_unbound_refused` site is outside `check-failure-modes` (deferred by story 1). How is it settled? | **A** a row field naming code sites outside the scan (for example `external_sites = ["crates/maos-kernel-core/src/io/mod.rs"]` on `outbound_policy`); the gate checks each named file holds a listed code and needs no marker there; the kernel is untouched. **B** the gate scans `maos-kernel-core` and the site gets a `// maos-control: outbound_policy` marker (0 tokei, +1 physical line, self-service re-pin; the kernel-touching duties of epic C5 apply). **C** not here: the entry moves to E42 (fault-injection coverage of every control). | A | `deferred-work.md:1-3` ("settle in a later E35 story that touches the outbound row"); HEAD `failure-modes.toml:30`, `:210`; `check_failure_modes.rs:21-22`, `:36`, `:316`; the only family literal in the kernel is `io/mod.rs:131` (grep at HEAD). Operator ruling `kfree` (`decisions-2026-11-12-dedrift.md:33`) makes B self-service, but "frozen" in the table and gate predates it. |
| D-35.10-09 | Story 4's AC8 (a budgeted CLI Worker starts live in both launch orders) is still open. | **A** this story runs `worker_budget_subject_35_5.rs::live::a_budgeted_worker_starts_in_launch_order_reviewer_then_auditor` and `…_auditor_then_reviewer` where the T3 substrate exists (`MAOS_T3_RUNTIME`) and closes the entry on green; with no substrate, the run is recorded as `SKIP` and the entry is carried to the epic retrospective. **B** not here: the entry stays open for E42 or the retrospective. **C** this story waits on a provisioned substrate (`hitl: true`: a person provisions it). | A | `deferred-work.md:5-8` ("closes when those two have run green once where the substrate exists"); `worker_budget_subject_35_5.rs:10-11`, `:397`, `:669`, `:676`; story 5 plan Risk 7; D-35.8-14 (same substrate for the journey's Worker leg). |
| D-35.10-10 | Does the proof contract's standing local set gain E35 rows? | **A** yes: an `# E35` block naming `claims_hold_35`, `check-failure-modes`, `check-outbound-sites` and each closed hole's witness target, with `verification_set_29_4` updated in the same change. **B** no: the package row `cargo test -p maos-journey-test` already runs the journey. | A | `docs/testing/proof-contract.md:192-253` (E24 to E28 rows; "a change that breaks a cross-crate journey owned by another epic is not seen"); the hole witnesses live in `maos-bin`, outside the package row. |
| D-35.10-11 | Where does the epic's exit evidence live? | **A** a table in this story's plan Implementation Notes: each epic "Done when" line with its command, commit and result on the final tree, which the retrospective reads. **B** a separate exit file in the epic folder. **C** none; the retrospective derives it. | A | `epic-35-claims-that-hold.md:55-60` (Done when); status and evidence live in the plan (Sofia's tree rules); C-9 "Per story (C4)" (`arch-epic…md:367`). |
| D-35.10-12 | The rerun finds a red caused by an earlier E35 story. | **A** fix it here when the fix lies in E35-owned files and surfaces; outside them, stop, report, and leave this story blocked. **B** always stop and reopen the owning story. **C** always fix it here. | A | Proof contract: a story owes one run on its final tree (`proof-contract.md:14-26`); epic C3 (no story closes on an unwitnessed claim); the decision record "story 10 reruns the exit journey" (`epic-35-claims-that-hold.md:100`). |

No kernel D-row: the forecast is 0 tokei (0 tokei and +1 physical line under D-35.10-08 B), and HEAD sits at 22,948, below the 23,000 alarm.

### Cites that drifted (design read at `35a799a9`; re-measured at HEAD `daf32b56`; the arch doc, contract and ADRs are not edited by this story)

| Cite in the source | Now |
|---|---|
| C-5 PEM loading "moved from `a2a_listener.rs:514-526`" | `tls_config` at `crates/maos-bin/src/a2a_listener.rs:517-530` |
| Grounding "`A2aServer::serve` with connection semaphore and handshake timeout (`server.rs:179-227,386-434`)" | `tls_server_config` `:180-194`; `ServerLimits` `:197-231`; `A2aServer::new` `:365-389`; `serve` `:395-409`; `spawn_connection` `:411-422`; `run_connection` `:424-465` (handshake timeout `:427`) |
| Stack: `tokio-rustls` 0.26.4 "already a `maos-bin` dependency" | a dev-dependency only (`crates/maos-bin/Cargo.toml:146`, `:156`); production use only through `maos-a2a-http` (`crates/maos-a2a-http/Cargo.toml:25`) |
| C-9 `crates/maos-spirit-abi/src/lib.rs:134` (`ABI_VERSION`) | `:74` |
| C-9 "the `abi-baseline` snapshot" | `abi-baseline/v1-pre-bump.txt` through `abi-diff` (`.github/workflows/discipline.yml:624-642`) and `abi-baseline/maos-host-v1.txt` through `check-host-surface` (`xtask/src/check_host_surface.rs:45`) |
| C-9 "the existing `audit.bundle` leg over a committed fixture" | the leg reads the Host's own export (`verify.rs:183`); no committed v1.1 bundle exists (D-35.8-15) |
| C-8 `verify_exercises.rs:35-44` (`SPECS`) | `SPECS: [Spec; 16]` at `:50`; legs hole 4 `:158`, hole 1 `:166`, hole 3 `:174` |
| Grounding "Last recorded tokei 22,919 (Epic 26 retrospective)" | 22,948 at HEAD and at `35a799a9` (kernel sources unchanged across E35) |
| Spine AD-4 "today it refuses every non-loopback bind, `lib.rs:1122-1125`" | `crates/maos-control/src/lib.rs:1122-1127` |
| `failure-modes.toml` (story 7's working tree adds 31 lines) | cites here are HEAD lines (`git show HEAD:docs/controls/failure-modes.toml`) |
| `RELEASE-HOLDS.md:143,144` (B1, B2), `:179` (K5), `:218,220` (23-0.b, 23-0b.a), `:241` (23-2.a) | unchanged; Epic 35 section `:487-514` |

### Source observations

- Source conflict (design against design): AD-21 puts the absolute deadline on the face (`arch-epic…md:541`), C-5 describes it as socket timeouts set to the time remaining (`:268`), which only the sync driver has, and C-5's async proof names only the handshake timeout and the cap (`:284`). D-35.10-01.
- Source conflict (spine against design): the spine's Contract index names a `TlsFace` (`arch-spine…md:397`); the arch doc and `contract.yaml` name no face type. D-35.10-02.
- Source conflict (spine against tree): AD-4 "prevents a second TLS listener design" (`arch-spine…md:213`), but the shipped A2A listener keeps its own accept loop and a server config that offers client certificates (`server.rs:116-140`, `:395-465`), which C-5's endpoint (no client authentication) cannot host unchanged. D-35.10-04.
- Source conflict (table against ruling): `failure-modes.toml:210` and `check_failure_modes.rs:21-22` call `maos-kernel-core` "frozen"; operator ruling `kfree` (2026-11-12) made kernel growth inside the envelope self-service. D-35.10-08.
- Source observation (record): ADR-069 carries amendments dated 2026-11-12, 2026-11-13 and 2026-11-24 only (`:74`, `:92`, `:105`); the 2026-12-18 OQ-6 ruling (each story's own kernel delta zero or below) that epic C5 says a kernel-touching story lands after is not recorded, and no 2026-12-18 decisions record exists under `_bmad-output/planning-artifacts/`. The epic names the operator as owner (epic Boundaries); with a 0 forecast no criterion here depends on it, but the epic retrospective will read it.
- Source observation (tree): `maos-bin`'s own `tokio` dependency lists no `net` feature (`crates/maos-bin/Cargo.toml:105`); the A2A listener's `tokio::net` use compiles through feature unification with `maos-a2a-http` (`crates/maos-a2a-http/Cargo.toml:24`). The async driver can rely on the same unification under `online-adapters`, or name `tokio/net` there; the plan records which.
- Source observation (forecast): story 9's entry says it "builds the shared TLS endpoint that story 10 adds an async driver to"; whether story 9 also builds the audience registry for faces other than the door and A2A is read from story 9 at planning (criteria 9 and 10).
