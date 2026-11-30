---
story_id: '23.2'
story_key: 23-2-oidc-discovery-and-key-rotation
created: 2026-11-24
context_commit: 576bce70
baseline_commit: 576bce70
security_sensitive: true
kernel_grant: "Not needed: kernel-Δ forecast 0 tokei (range 0…0 over every D-row option). Method: I read the files the story touches; no prototype. Every change sits in maos-sso, maos-bin, maos-control and maos-cli. The one kernel seam the story uses is IoSubsystemPort::http_get (crates/maos-kernel-core/src/io/mod.rs:104-119: 2xx body, any other status an Err; redirects refused by the agent built with .redirects(0), :73). It is used as is. No new port method, no timeout change on the shared agent (D-23-2-07 keeps the fetch off the mint path for that reason). check-kernel-baseline --json at 576bce70: passed, actual = pinned = 28,324 physical lines, 89 files, set hash a7fe3f91…; kloc-check --json: maos-kernel-core 22,143 tokei (22,154 after the 22-9 merge). Operator ruling 2026-11-24: kernel alarm 23,000, row 24,000. A forecast of 0 crosses neither, so no D-row is owed."
kloc_grant: "Forecast in tokei (source plus inline tests; tests/ excluded), estimated by reading the files; no prototype. Measured with the prebuilt kloc-check --json at 576bce70 (passed, alarm true, aggregate 215,968). maos-sso 391 → +250…+450 (discovery document and JWKS parsing, the TTL key cache with an injected clock, refresh limiter, issuer and URL checks, the Fetcher trait). maos-bin 44,851 → +150…+330 (fetcher adapter over IoSubsystemPort behind the 23-0 outbound policy, refresher thread, verifier build from env, SupplyAssertion seam at worker_spawn.rs:420, door carrier in operator_door.rs and directed_task.rs, three env-contract entries). maos-control 1,707 → +10…+30 (Ask field, body parse, redacting wrapper). maos-cli 7,374 → +15…+35 (maosctl ask --assertion-file under D-23-2-09 A). maos-domain 10,890 → 0…+15. xtask +1 (one test file added to the oidc-verify leg of check-enterprise-identity; no new gate). Non-kernel per-crate ceilings are removed (decision 11, confirmed 2026-11-24): these figures are a forecast for the printed size table, not a budget."
review: "bmad-code-review under docs/testing/proof-contract.md. Author and reviewer come from different model families. Identity verification and a new credential carrier on the operator door make it security-sensitive; the reviewer reads AC3's redaction plants line by line. Created by anthropic/claude-opus-5-5."
---

# Story 23.2: OIDC discovery and key rotation

Status: ready-for-dev

<!-- Created 2026-11-24 by bmad-create-story under the lighter measured creation contract. Code cites measured at 576bce70 (main after PR #54, Epic 22 stories 22-1..22-6), worktree /home/lunarpulse/dev_ws-wp23 (branch wp23-bless-2026-11-24, clean at that commit). The 22-7..22-9 merge is not on that tree; none of its files is touched here (22-9's kernel +11 is noted only in the kernel figure). Inputs: epics/epic-23-standards-interop-w8.md §23-2 (:54-60), stories table (:34), Dependencies (:116, :118), lane rules (:21); epic-23-preflight-2026-11-24.md §3.2 (:112-132), D-23-1-04/-05 (:107-108), §4 (:298-305), §5 (:307-343), §6 (:351, :361), §7 (:372-393); 22-4 story (D-22-4-02 :72, :87, :124). The file name `23-2-oidc-discovery.md` was set by the assignment; the tracker key is `23-2-oidc-discovery-and-key-rotation` (sprint-status.yaml:441). -->

**Readiness.** Status is `ready-for-dev`; D-23-2-01…03 were confirmed 2026-11-24 and D-23-2-04…10 were confirmed 2026-11-25. The shared rulings D-23-0-02 A, D-23-1-04 A, D-23-1-05 A and D-23-6-02 A still apply. Development starts only after 23-0b merges (D-23-2-10 A).

> **The capability:** *an operator points MAOS at an OIDC issuer instead of pasting a JWKS. MAOS fetches the issuer's discovery document and keys and picks up a rotated signing key by itself. Past the cache TTL it refuses to serve stale keys. A door `ask` can carry the asserting principal's own assertion, so one daemon no longer presents a single process-wide identity for every mint. Static keys still work with no network, for air-gap.*

## Story

As **the operator of an enterprise Host with SSO configured**,
I want **the verifier to follow my identity provider's published keys, and a directed task to carry its own assertion**,
so that **key rotation at the IdP does not stop issuance or need a restart, and a task's capability mints are attributed to the principal who asked, not to one shared environment value.**

**Contract:** epic §23-2 AC1 (`epic-23-standards-interop-w8.md:59`: "Discovery with refresh on an unknown key id, failing closed past the cache TTL") and AC2 (`:60`: "The assertion can be supplied per request. Static keys remain for air-gap"), as narrowed by D-23-2-01 A, -02 A and -03 A (CONFIRMED). Create-story may tighten ACs but may not add an uncited AC. AC1–AC2 tighten epic AC1. AC3 tightens the first sentence of epic AC2 and AC4 its second. AC5 is the ADR-051 amendment the epic names (`:56`, `:118`) and the claim boundary from preflight §6 (`:361`).

## Inventory at HEAD (`576bce70`)

**Verifier (static keys only).**
- `OidcVerifier` (`crates/maos-sso/src/lib.rs:56-62`) holds `keys: HashMap<String, Jwk>` (kid → key), the algorithm allowlist, trusted issuers and the expected audience. `from_static_jwks` (`:128-165`) parses once; keys never change after build. `verify_real` (`:187-235`): unknown or absent `kid` → `IdentityError::JwksUnavailable` (`:194-195`); `leeway = 0`, `exp` and `nbf` enforced (`:204-222`); exact-membership issuer and audience re-checks (`:227-232`). `is_healthy` = keys, algorithms and issuers non-empty (`:252-256`). `sso-fault-inject` stubs verification and is barred from release builds by a `compile_error!` (`:9-10`, `:240-244`).
- `maos-sso` dependencies: `maos-domain`, `base64`, `jsonwebtoken` 9, `serde`, `serde_json`, `thiserror` (`crates/maos-sso/Cargo.toml:30-35`). No I/O. Feature `sso-fault-inject` (`:54`).
- Port: `IdentityAssertionPort` is sync, with `verify` and `is_healthy` (`crates/maos-domain/src/ports/identity_assertion.rs:51-63`). `IdentityError` has nine variants, including `JwksUnavailable` (`:29-48`).
- Tests (8 files, 22 `fn`s): `crates/maos-sso/tests/{alg_negatives, claims_failclosed, fault_inject, fixtures, identity_provenance, identity_source_blind, oidc_verify, principal_governs}.rs`. Gate `check-enterprise-identity` (`xtask/src/check_enterprise_identity.rs`): the oidc-verify leg runs `oidc_verify`, `alg_negatives`, `claims_failclosed` (`:187-196`); the principal-provenance leg (`:198-222`); the fault-inject leg (`:261-271`).

**Composition root.**
- `build_sso_verifier` (`crates/maos-bin/src/enterprise_identity.rs:505-530`; fn `:508`) reads `MAOS_SSO_JWKS`, `MAOS_SSO_ISSUERS`, `MAOS_SSO_AUDIENCE`, `MAOS_SSO_ALGS` (default `RS256,ES256`).
- `EnterpriseConfig::from_env` (`:78-90`) turns SSO on when **any** `MAOS_SSO_*` variable is present (`:80`). `EnterpriseRuntime::from_env` (`:174-223`) builds the verifier and demotes SSO to `ConfiguredDown` if the build fails or the verifier is unhealthy (`:185-192`). `from_ports` (`:231-251`) is the injection constructor the daemon proofs reuse.
- `verify_principal_for_issuance` (`:307-337`): `Disabled` → `Ok(None)`. `Available` checks `is_healthy()` on **every** call and then `verify`. `ConfiguredDown` denies. `persist_identity_asserted` (`:343-369`) writes the out-of-kernel `identity.asserted` row (subject, issuer, capability key).
- Env contract: the five `MAOS_SSO_*` names (`crates/maos-bin/src/env_contract.rs:561-585`). Runbook table `docs/runbooks/ent-1-enterprise-daemon-posture.md:37-47`, example `:135-138`, troubleshooting `:170`.

**The one assertion read, ten mint callers.**
- `issue_enterprise_governed_capability` (`crates/maos-bin/src/worker_spawn.rs:407`; `#[cfg(feature = "network")]` `:406`) reads `std::env::var("MAOS_SSO_ASSERTION")` (`:420-424`) and verifies it (`:425-427`) on **every** mint while SSO is configured. After the kernel mint it persists `identity.asserted` and revokes the token if the persist fails (`:465-479`). Absent assertion → `GovernedMintError::SsoAssertionMissing` (`:370-371`).
- Its signature (`spirit_pid, scope, ttl_secs, posture_hash, intent_class`) carries no caller identity. Ten production callers: `main.rs:4297`, `:8637`, `:9935`, `:12816`; `recall_mediation.rs:118`; `skill_authoring.rs:112`; `spirit_session.rs:2268` (inside `fn mint`, `:2261-2300`, the per-scope mint of a Spirit's outgoing frame); `worker_spawn.rs:505`, `:990`; `workflow.rs:794`. (`cross_team_crossing.rs:1097` is test code, below `#[cfg(test)]` `:964`; `main.rs`' test module starts at `:16405`.)

**The door `ask` path (22-4), the one carrier.**
- Wire: `OperatorCommand::Ask { spirit_id, text, idempotency_key }` (`crates/maos-control/src/lib.rs:402-406`); `OperatorCommand` derives `Debug` (`:330-331`); body parse `:1765-1777`.
- Door: dispatch `crates/maos-bin/src/operator_door.rs:1046-1052`; `ask_command` (`:2879-2985`) checks the pid, the text, the registry, quarantine and `Running`, then calls `DirectedTasks::accept` in `spawn_blocking` (`:2948-2950`). The receipt row `operator.ask.<operation_id>:<outcome>` names the task (`:3217-3279`, verb `:3578`).
- Registry: `crates/maos-bin/src/directed_task.rs`. `ORIGIN_DOOR` `:22`, `ACTOR_DIRECTOR` `:24` ("until 24-1 replaces it with the operator principal"), `TaskRecord` `:103`, private `Live { record, text, key_hash }` (holds the request text in memory until the task starts), `accept` `:365-468` (the record is built with `origin: ORIGIN_DOOR` at `:422`; log before deliver `:444-455`), pump `:494-…`. One task runs per Spirit at a time (`running` slot). The accept row's payload is `task_id, spirit_id, origin, actor, accepted_ns` only (`TaskLog::write_accepted` `:760-773`). A task interrupted by a restart is never delivered again (`:13-15`).
- Frame: `PortRunner::run` (`crates/maos-bin/src/installed_spirits.rs:363-394`) → `run_turn` (`:302-359`). `run_turn` takes the port's `serialize()` guard (`spirit_session.rs:167`), so turns are serial per port. It then mints the `TaskAssign` as `FrameOrigin::HumanAuthored` (`installed_spirits.rs:343`) from the host pseudo-address. That is D-22-4-02 A (CONFIRMED 2026-11-23, `22-4-directed-task-ingress.md:72`, `:87`; trust mapping `:124`): operator authority, door-bearer holder only.
- CLI: `maosctl ask` → `dispatch_ask` (`crates/maos-cli/src/subcommands.rs:386-…`), `AskArgs` (`crates/maos-cli/src/cli.rs:934-…`), body `door_client::AskRequest { text, idempotency_key }`.

**The HTTP seam.** `IoSubsystemAdapter` holds one `ureq` 2.12.1 agent built `AgentBuilder::new().redirects(0)` (`crates/maos-kernel-core/src/io/mod.rs:63-74`) with **no read timeout**. `http_get` (`:104-119`) returns the body of a 2xx and an `Err` for anything else (3xx included). `maos-bin` has no direct HTTP client dependency.

## Current-tree corrections: read before implementing (OLD → NEW)

This run edits neither the epic nor the preflight. Main applies these rows.

| Source | OLD | NEW at `576bce70` |
|---|---|---|
| Epic §23-2 `:58` | `enterprise_identity.rs:505-530`, `worker_spawn.rs:420` (measured at `1a57035e`) | Unchanged at `576bce70`: doc `:505-507`, fn `:508-530`; env read `:420-425`, verify `:426-427` |
| Preflight §3.2 `:116` | "`maos-sso` has no I/O dependency (`maos-domain`, `base64`, `jsonwebtoken`, `serde`, `thiserror`)" | Add `serde_json` (`crates/maos-sso/Cargo.toml:34`). Still no I/O dependency |
| Preflight §3.2 `:117` | `worker_spawn.rs:~415-430` | fn `:407`, env read `:420-425`, verify `:426-427` |
| Preflight D-23-2-01 `:128` | "a `SupplyAssertion` seam used at the single production mint site" | One **assertion-read** site (`worker_spawn.rs:420`) and **ten** production callers of `issue_enterprise_governed_capability` (list above). The seam goes at the read site; the callers keep their signatures under D-23-2-04 A |
| Preflight §3.1 `:88` / §1 `:58` | `kernel-core/src/io/mod.rs:104-118`; `IoSubsystemAdapter` at `:104,134` | impl `:103`; `http_get` `:104-119`; `http_post_exchange` `:134-176`; agent `:73` (`redirects(0)`, no read timeout) |
| Preflight D-23-0-02 `:303`, §7.1 `:376-378` | "landed by the first story that needs it … `23-2` lands it first" | 23-0 (Wave 0) lands the shared outbound-URL policy module and the `online-adapters` feature. 23-2 consumes them and inlines no policy. [UNVERIFIED: no 23-0 story file exists at creation, so the module's path and API are named by 23-0] |
| Preflight §2.1 `:37` | kernel alarm 22,000, row 23,000 | Operator ruling 2026-11-24: alarm 23,000, row 24,000 (implemented by WP-23). Kernel 22,143 on main, 22,154 after the 22-9 merge |
| Preflight §2.1 `:38-56` | per-crate ceilings (maos-bin 45,500 …) | Removed (decision 11 CONFIRMED 2026-11-24; WP-23 `xtask bless` plus a printed size table). Only the kernel envelope stays |
| Assignment brief | file `23-2-oidc-discovery.md` | Tracker key `23-2-oidc-discovery-and-key-rotation` (`sprint-status.yaml:441`). This file keeps the assigned name; Main decides whether to rename it |

## Kernel and kloc pricing: forecast at creation

**Kernel:** forecast **0** tokei. Method: I read the touched files (`kernel_grant`). The landing still measures: `check-kernel-baseline --json` and `kloc-check --json`. If either shows a kernel change, the landing re-pins with `scripts/repin.py` and writes the HISTORY row in the same commit. A kernel change is not expected; if one appears, it is a defect in the change set (preflight §7.4) and is reported, not re-pinned. **kloc:** see `kloc_grant`. maos-sso about doubles (391 → 641…841). `[INFERENCE]` estimates.

## Decisions

### Confirmed (operator, 2026-11-24, "as recommended")

| ID | Ruling | What it fixes for this story |
|---|---|---|
| D-23-2-01 | **A** | `SupplyAssertion` seam with two sources: the process environment (static; air-gap) and an optional `assertion` carried by the door `ask`. Claim boundary: the principal is **asserted, not authenticated at the door**, until 24-1 |
| D-23-2-02 | **A** | Key TTL 3,600 s; past the TTL, fail closed (stale keys are never served); refresh on an unknown `kid` at most once per 30 s; injected clock; values configurable |
| D-23-2-03 | **A** | The configured issuer must equal the document's `issuer` exactly; https only (loopback http only through an injected fetcher in tests); `jwks_uri` may be on another host but must pass the D-23-1-04 policy; algorithm allowlist unchanged (RS256, ES256; `none` and HS256 refused) |
| D-23-1-04 / D-23-0-02 | **A** | One shared outbound-URL policy (https only; loopback, link-local and private refused unless explicitly allowed; no redirects), landed by 23-0 and reused here |
| D-23-1-05 | **A** | New configuration uses registered env names (`check-env-contract`), not a Host-file key |
| D-23-6-02 | **A** | Discovery code sits behind the `online-adapters` umbrella (23-0) from its first commit |

### Forced by measurement: CONFIRMED by the operator 2026-11-25 (D-23-2-04…09, all A, as recommended)

| ID | Question | Options | Recommendation and evidence | Status |
|---|---|---|---|---|
| **D-23-2-04** | How a carried assertion reaches the mints of *its* task. `issue_enterprise_governed_capability` has ten callers and no caller-identity parameter (`worker_spawn.rs:407`) | **A** *Turn scope.* The pump installs the task's assertion in a per-pid scope for exactly the duration of `PortRunner::run` (`installed_spirits.rs:371`) and clears it on every exit path (drop guard). `SupplyAssertion` resolves pid → scoped assertion, else the environment. The door also verifies the assertion at accept: an invalid one is refused typed `sso_assertion_invalid` and nothing is queued. Every mint verifies again · **B** *Frame lineage.* Thread the originating frame id through all ten callers and look the assertion up by lineage · **C** A, with no verification at accept (mints only) | **A.** Turns are already serial per port (`serialize()`, `spirit_session.rs:167`; one `running` slot per Spirit in `directed_task.rs`), so the scope is exact for frames the Spirit sends during the turn, and no caller signature changes. Boundary to state: a lifecycle hook (idle, schedule, consolidate) that mints on the same pid *during* a task turn also uses the task's assertion. B is exact but touches ten call sites and the lineage of non-task mints. Verifying at accept gives the asker a typed refusal before an expired or forged assertion is queued | **CONFIRMED A** (operator 2026-11-25) |
| **D-23-2-05** | A door `ask` with no `assertion` while SSO is configured | **A** fall back to the environment assertion (today's behaviour, byte-identical for 22-4 callers) · **B** a door task without its own assertion never uses the environment one; its mints fail `SsoAssertionMissing` | **A.** It keeps every 22-4 test and script unchanged, and the environment assertion is the air-gap static path D-23-2-01 A keeps. B would make SSO-configured Hosts reject every existing `maosctl ask` | **CONFIRMED A** (operator 2026-11-25) |
| **D-23-2-06** | Configuration surface for discovery (D-23-1-05 A: env names) | **A** `MAOS_SSO_DISCOVERY_ISSUER` (one https issuer URL; the document is `<issuer>/.well-known/openid-configuration`), which must also be listed in `MAOS_SSO_ISSUERS`. It is mutually exclusive with `MAOS_SSO_JWKS`: both set leaves SSO configured-down with a typed reason. Tuning: `MAOS_SSO_JWKS_TTL_SECS` (default 3600) and `MAOS_SSO_JWKS_MIN_REFRESH_SECS` (default 30). Three new registered names (env contract 156 → 159) · **B** as A, but static keys may seed the cache and are kept beside discovered keys (union; static keys never expire) · **C** discovery for every entry of `MAOS_SSO_ISSUERS` | **A.** One issuer per Host matches today's single `MAOS_SSO_AUDIENCE`. B mixes two trust lifetimes in one cache and makes "fail closed past TTL" untrue for static kids. C multiplies fetches and the 30 s limiter per issuer for no stated need. Note: any `MAOS_SSO_*` turns the SSO arm on (`enterprise_identity.rs:80`), so a tuning knob set alone yields configured-down (fail closed); AC4 pins this | **CONFIRMED A** (operator 2026-11-25) |
| **D-23-2-07** | Where the HTTP fetch runs. The shared `ureq` agent has no read timeout (`io/mod.rs:73`), and mints run on runtime workers (`spirit_session.rs:2268`) | **A** a background refresher thread owns every fetch. `verify` never does I/O: on an unknown `kid` it requests a refresh (subject to the 30 s limiter) and waits at most a bounded time (default 2 s, injected) for that refresh, then re-checks or fails `JwksUnavailable` · **B** inline, single-flight fetch inside `verify` · **C** A with no wait: the first request with a new `kid` always fails, a later one succeeds | **A.** A hung IdP can then stall only the refresher, never a mint; the TTL still fails everything closed. It needs no timeout change on the kernel-owned agent (kernel 0). C would turn every rotation into one visible refusal per Spirit; B blocks a runtime worker on an unbounded read | **CONFIRMED A** (operator 2026-11-25) |
| **D-23-2-08** | Boot when the issuer or `jwks_uri` is unreachable | **A** boot with SSO `Available` and an empty key cache. `is_healthy()` is false until the first successful fetch, so every issuance is denied (`verify_principal_for_issuance`, `enterprise_identity.rs:315-324`); the refresher keeps retrying at the minimum interval and the Host recovers without a restart · **B** demote to `ConfiguredDown` at boot, as a failed static build does today (`:185-192`); recovery needs a restart | **A.** Under service mode (22-2) an IdP outage at boot would otherwise need an operator restart after the IdP returns. Both fail closed. A also makes "unhealthy past TTL" and "unhealthy at boot" one state | **CONFIRMED A** (operator 2026-11-25) |
| **D-23-2-09** | How `maosctl ask` supplies the assertion | **A** `--assertion-file <path>`: maosctl reads the file and sends it in the body; the value never appears in argv · **B** maosctl reads `MAOS_SSO_ASSERTION` from its own environment automatically · **C** no CLI flag; the HTTP body only | **A.** Argv is world-readable through `/proc`. B inherits an ambient credential silently (the PR #54 lesson-3 class). C leaves the carrier unwired for the operator's own client (lane rule 5) | **CONFIRMED A** (operator 2026-11-25) |

### D-23-2-10 — CONFIRMED A (operator 2026-11-25, “as recommended”)

Status remains `ready-for-dev`; development starts only after 23-0b merges. The table preserves the original options and recommendation.

| ID | Question | Options | Recommendation and evidence | Status when proposed |
|---|---|---|---|---|
| **D-23-2-10** | Depends on 23-0b: the shared outbound policy does not bind a host-name connection to the vetted addresses. `PolicedIo::vet` (`crates/maos-domain/src/outbound.rs:327-332`, read on the 23-0 branch `dev_ws-e230`, PR #59) vets every DNS answer but discards the result; the inner kernel adapter (`io/mod.rs:73`, `redirects(0)`) resolves the name again, so DNS rebinding (TTL 0) defeats the policy for host names (RELEASE-HOLDS 23-0.a). Literal-IP URLs and worker egress are unaffected. OIDC discovery fetches the issuer document and a `jwks_uri` by host name, and the document is attacker-influenceable (a compromised or mis-registered issuer chooses `jwks_uri`) | **A** 23-2 development starts only after the binding story 23-0b merges, and AC2's "the 23-0 policy classes … private" is then proven against the bound connection · **B** start now behind the 23-0 `PolicedIo`, accept the residual and state it in AC2 and in RELEASE-HOLDS (no SSRF claim for host names) | **A.** An issuer URL is not set by the operator alone: `jwks_uri` comes from a remote document, so a rebinding answer reaches internal addresses with an attacker-chosen path. 23-2 is Wave A and not on the 23-8 critical path, so waiting costs schedule, not scope. [INFERENCE] the exploit reach; the code facts are read | **PROPOSED A** (not ruled; the operator has not answered) |

## Acceptance Criteria

1. **AC1 (command; epic AC1; D-23-2-02 A, D-23-2-07).** `cargo test -p maos-sso --features discovery --test oidc_discovery_23_2` and `cargo test -p maos-bin --test enterprise_identity_wiring --test directed_task_22_4` pass, and `check-enterprise-identity` is green with the new test file in its oidc-verify leg. All tests use an injected `Fetcher` and an injected clock; no socket, no sleep. Observables:
   - a) discovery: issuer document → `jwks_uri` → keys, and an assertion signed by a published `kid` verifies;
   - b) rotation: an assertion with an unknown `kid` causes exactly one fetch and then verifies, with no restart;
   - c) rate limit: a second unknown `kid` within 30 s of the last refresh causes **no** fetch (fetch counter) and fails `JwksUnavailable`; after the clock passes 30 s, one fetch;
   - d) TTL: with the clock past 3,600 s since the last successful fetch and the fetcher failing, **every** assertion fails closed, including one whose `kid` was cached; when the fetcher recovers, verification resumes;
   - e) a hung fetch (the fetcher blocks on a held gate) delays `verify` by no more than the bounded wait and then fails `JwksUnavailable` (D-23-2-07 A).

   **Proven red:** serving cached keys past the TTL must fail d); removing the limiter must fail c). Each is run once and recorded under `23-2-oidc-discovery-and-key-rotation-evidence/proven-red/<AC>/`.
2. **AC2 (trust of discovery; D-23-2-03 A, D-23-1-04 A).** Refused, each with a typed error and no key loaded:
   - a document whose `issuer` differs from the configured issuer by any byte (plants: a trailing `/`, a case change, another host);
   - an `http` issuer;
   - an `http` `jwks_uri`;
   - a `jwks_uri` that the 23-0 policy classes as loopback, link-local or private when no allowance is configured;
   - a 3xx answer from either URL.

   A `jwks_uri` on another public https host is accepted. Discovered keys obey the allowlist: an assertion with `alg: none` or HS256 is refused even when its `kid` is present. The tests live in `oidc_discovery_23_2.rs`; the policy classes come from 23-0's module, never a local copy. **Proven red:** replacing the exact issuer compare with a prefix compare must fail the trailing-slash plant.
3. **AC3 (per-request assertion; epic AC2, first sentence; D-23-2-01 A, D-23-2-04, -05, -09).**
   - Carrier: `POST /v1/spirits/{id}/ask` takes an optional `assertion`, and `maosctl ask --assertion-file` sends it.
   - Attribution: mints made during that task's turn verify **that** assertion, and their `identity.asserted` rows carry its `sub` and `iss`, while a mint outside the turn on the same Host carries the environment's principal. A task without `assertion` uses the environment (D-23-2-05 A).
   - Refusal: an invalid assertion is refused at accept, typed `sso_assertion_invalid`, and nothing is queued.
   - Confidentiality, proven with a canary assertion: the assertion appears in no Transparency Log row (accept, `TaskAssign`, reply, terminal, the `operator.ask` receipt), in no `GET /v1/tasks/{id}` body, in no error string and in no `Debug` output of `OperatorCommand` (a redacting wrapper). It also never reaches the Spirit: the `TaskAssign` payload is unchanged.
   - Replay: an idempotent replay with a different assertion returns the first task and does not re-bind it.

   Tests: `crates/maos-bin/tests/directed_task_22_4.rs::{an_ask_with_its_own_assertion_mints_under_that_principal, an_ask_without_an_assertion_uses_the_environment, an_invalid_assertion_is_refused_before_anything_is_queued, an_asks_assertion_appears_in_no_row_reply_or_error}`; `crates/maos-cli` unit test for `--assertion-file`. Tests that boot a daemon remove `MAOS_AUDIT_KEY` and every inherited `MAOS_SSO_*`. **Proven red:** resolving the environment before the turn scope must fail the first test; writing the assertion into the accept row must fail the canary test.
4. **AC4 (static keys remain; epic AC2, second sentence; D-23-2-06).**
   - With only `MAOS_SSO_JWKS` set, every existing `maos-sso` and `maos-bin` SSO test passes unchanged.
   - Under the 23-0 build without `online-adapters`, the static path works and no discovery symbol is linked.
   - With both `MAOS_SSO_JWKS` and `MAOS_SSO_DISCOVERY_ISSUER` set, or with a tuning knob set alone, SSO is configured-down with a typed reason and issuance is denied.
   - A discovery issuer missing from `MAOS_SSO_ISSUERS` is configured-down.

   Tests: `enterprise_identity_wiring.rs::{static_jwks_still_verifies_without_discovery, jwks_and_discovery_together_are_configured_down, a_tuning_knob_alone_is_configured_down}`. The four feature builds (`-p maos-bin` default, `--features network`, `--features wasm-host`, `--no-default-features`, plus 23-0's "without `online-adapters`") compile. **Proven red:** taking discovery when both are set must fail the second test.
5. **AC5 (records; epic `:56`, `:118`; preflight §6 `:351`, `:361`).**
   - `docs/adr/ADR-051-enterprise-identity-at-rest-siem.md` gains its own dated section "Amendment — Story 23-2" (landing order; no shared section edited). It states: discovery and rotation, the TTL and limiter, the trust rules of D-23-2-03 A, the two assertion sources, and the turn-scope binding with its hook boundary.
   - Runbook `ent-1-enterprise-daemon-posture.md:37-47` gains the three env names and the discovery mode; its troubleshooting table (`:170`) gains the stale-keys and refresh-limited refusals.
   - `env_contract.rs` gains the three entries; the run-maos env table lists them.
   - `RELEASE-HOLDS.md` gains, in the Epic 23 release section and in landing order, the boundary rows: (a) the principal is asserted, not authenticated at the door, until 24-1; (b) the production https fetch to a live IdP is not exercised by any hermetic test (fixtures inject the fetcher); (c) a lifecycle hook that mints during a task turn uses the task's assertion (D-23-2-04 A); (d) no SAML, no SCIM.

## Tasks / Subtasks

- [ ] T0 Branch from main after 22-7…22-9, 23-0 and 23-0b merge (D-23-2-10 A). Confirm the outbound-policy and bound port APIs and the umbrella feature.
- [ ] T1 maos-sso: feature `discovery` (off by default; enabled by maos-bin's `online-adapters`). Add a `Fetcher` trait (`fn get(&self, url) -> Result<Vec<u8>, …>`) and a `Clock` trait (monotonic seconds). Parse the discovery document (`issuer`, `jwks_uri`; exact issuer compare; https check) and the JWKS. Add a key cache with TTL and a refresh limiter, and a `DiscoveringVerifier` implementing `IdentityAssertionPort` that reuses `verify_real`'s claim checks unchanged (factor them out; do not duplicate). `is_healthy` = configuration valid and unexpired keys present. No I/O crate dependency (AC1, AC2).
- [ ] T2 maos-bin, `enterprise_identity.rs`: build the discovering verifier from the D-23-2-06 env names; enforce the exclusivity and membership rules; add a fetcher adapter over `IoSubsystemPort::http_get` that applies the 23-0 policy before every request; add the refresher thread and the bounded wait (D-23-2-07), with a shutdown path; boot with an empty cache under D-23-2-08 A. All of it is behind `online-adapters` (AC1, AC2, AC4).
- [ ] T3 maos-bin, `worker_spawn.rs:420`: the `SupplyAssertion` seam (turn scope, then the environment). maos-control: `Ask.assertion` as a redacting wrapper type (its `Debug` prints `<redacted>`) and the body parse. `operator_door.rs` `ask_command`: verify at accept and refuse typed. `directed_task.rs`: hold the assertion in `Live` (in memory only; never in `TaskRecord`, rows or `to_row`) and install the turn scope around `runner.run`. maos-cli: `--assertion-file` (AC3).
- [ ] T4 Tests: the new `crates/maos-sso/tests/oidc_discovery_23_2.rs` (added to the oidc-verify leg, `check_enterprise_identity.rs:187-196`); additions to `enterprise_identity_wiring.rs` and `directed_task_22_4.rs`; the maos-cli unit test. Each proven red is run once and recorded.
- [ ] T5 Records (AC5): ADR-051 amendment, runbook, env contract and run-maos entries, the `RELEASE-HOLDS.md` rows (written by the integration owner at landing).
- [ ] T6 Landing: `cargo fmt --all`. Run `check-kernel-baseline --json` and `kloc-check --json`, expecting kernel 0. If the kernel moved, stop and report (preflight §7.4); a re-pin with `scripts/repin.py` and the HISTORY row in the same commit applies only if the operator then keeps the change. Then run the preflight §5.1 local list, checks 1–4 (four feature builds plus "without `online-adapters`", `check-composition-root-completeness`, `check-env-contract`, `check-enterprise-identity`) and check 6 (the touched `maos-bin` tests once with a random 0600 `MAOS_AUDIT_KEY` file), the AC1 command, `check-test-cost` and prepush.

## Dev Notes

- **Preserve.**
  - `leeway = 0` and explicit `exp`/`nbf` (`maos-sso/src/lib.rs:204-222`); the post-decode issuer and audience re-checks (`:227-232`).
  - The `sso-fault-inject` `compile_error!` guard and its gate leg (`:9-10`; `check_enterprise_identity.rs:261-271`); `release-graph-absence` stays green.
  - The per-call `is_healthy()` check before `verify` (`enterprise_identity.rs:315-324`); the `identity.asserted` persist-or-revoke order (`worker_spawn.rs:465-479`).
  - 22-4's guest-visible contract: the `TaskAssign` stays `HumanAuthored` from `@maos-shell` with the existing success-criteria string (D-22-4-04 A). The assertion is host-side only.
  - The accept row's payload keys (`directed_task.rs:760-773`) and log-before-deliver (`:444-455`).
- **Do not reuse `HumanAuthored` for anything new.** This story does not change who may mint it. Only the door-bearer holder asks (D-22-4-02 A). A carried assertion adds a *principal for issuance*; it grants no authority to anyone who lacks the bearer. 23-5's peers must not take this path (D-23-5-05).
- **Ambient environment (PR #54 lesson 3).** Any `MAOS_SSO_*` variable switches SSO on (`enterprise_identity.rs:80`). Tests that boot a daemon or build `EnterpriseRuntime::from_env` clear every `MAOS_SSO_*` and `MAOS_AUDIT_KEY` and set only what they assert. Prefer `from_ports` (`:231`) with injected ports over process-env mutation; the daemon proofs already do (13.5a).
- **No timing assumptions (lesson 4).** TTL, limiter and bounded wait read the injected clock. The hung-fetch test holds a gate and asserts that `verify` returned an error while the gate is still held; it never measures elapsed time.
- **Feature combinations (lesson 1).** Every new item in maos-bin is under `online-adapters`; the static path compiles in every combination. `check-composition-root-completeness` runs in each.
- **JSON order.** maos-bin builds enable serde_json `preserve_order`; tests parse rows and compare by key (22-9 lesson 1).
- **Hot files** (preflight §7.3): `enterprise_identity.rs`, `env_contract.rs`, `operator_door.rs`, `main.rs`, `Cargo.toml`, `RELEASE-HOLDS.md`, ADR-051 have one integration owner. 23-4, 23-6 and 23-8 also amend ADR-051, each in its own section.
- **Hosted-only legs:** none unique (preflight §5.2 `:333`). Pre-verify here: checks 1–4 and 6 of §5.1. The hosted run adds nothing this host cannot run, except the standard feature matrix and `cargo deny` (no new dependency is planned).
- **External standards (lane rule 4), re-read and pinned at implementation:** OpenID Connect Discovery 1.0 (§4 obtaining configuration, §4.3 issuer identical to the URL prefix, §3 `jwks_uri` REQUIRED); RFC 7517 (JWK, `kid`); RFC 8414 is not used. Pin the errata revision in the ADR amendment.
- **Not in scope.** SAML, SCIM; authenticating the operator at the door (24-1); A2A inbound bearer verification (23-5 consumes this verifier); MCP OAuth (23-1); air-gap witness (23-6); `Cache-Control`-driven TTL (D-23-2-02 B, not ruled).
- **Depends on 23-0b (D-23-2-10 A, confirmed 2026-11-25).** Do not start until 23-0b merges: issuer and JWKS fetches by name must use the bound connection. As the first consumer, 23-2 wires the production `ResolveHost` (D-23-0b-06 a); 23-0b supplies the binding, not the production resolver.

### References

- Epic `epics/epic-23-standards-interop-w8.md:21`, `:34`, `:54-60`, `:116`, `:118`.
- Preflight `epic-23-preflight-2026-11-24.md:107-108`, `:112-132`, `:298-305`, `:307-343`, `:351`, `:361`, `:372-393`.
- 22-4 story `22-4-directed-task-ingress.md:36`, `:72`, `:87`, `:106`, `:124`. 22-9 story (format, lessons) `:150-154`.
- ADR-051 (`docs/adr/ADR-051-enterprise-identity-at-rest-siem.md:20-24` §1, `:67` Gate). ADR-069 (kernel envelope; ruling 2026-11-24). Ruling `kfree` `decisions-2026-11-12-dedrift.md`.
- `sprint-status.yaml:441`.

## Dev Agent Record

### Agent Model Used

Created by `anthropic/claude-opus-5-5`. Not yet implemented.

### Completion Notes List

- Creation gates, run with the prebuilt `/mnt/build/cargo-maos/debug/xtask` at `576bce70`: `kloc-check --json` exit 0, passed, alarm true, aggregate 215,968 (maos-sso 391, maos-bin 44,851, maos-control 1,707, maos-cli 7,374, maos-domain 10,890, maos-kernel-core 22,143); `check-kernel-baseline --json` passed, 28,324 = pinned, 89 files. No cargo was run.

### File List

## Change Log

- 2026-11-24: created by bmad-create-story (anthropic/claude-opus-5-5). Code cites at `576bce70`. D-23-2-01…03 recorded as CONFIRMED (operator 2026-11-24); D-23-2-04…09 PROPOSED. The OLD → NEW rows are for Main to apply; this run did not edit the epic, the preflight or the tracker.
- 2026-11-25: operator ruling: D-23-2-04…09 CONFIRMED A (all as recommended). All D-rows of this story are now ruled; the story stays ready-for-dev. File renamed to `23-2-oidc-discovery-and-key-rotation.md` to match the tracker key (a pointer remains at the old name).
- 2026-11-25: added the "Depends on 23-0b" note and D-23-2-10 (PROPOSED A: start only after 23-0b merges; B: start now and accept the residual) after the 23-0 independent security review. Nothing else changed; D-23-2-01…09 rulings are as before.
- 2026-11-25: clarification of the 2026-11-25 ruling line above: D-23-2-04…09 are CONFIRMED, but D-23-2-10 is PROPOSED (not ruled), so "all D-rows of this story are now ruled" was inaccurate; the story stays ready-for-dev and T0 does not start until D-23-2-10 is ruled and 23-0b merges.
- 2026-11-25: operator confirmed D-23-2-10 A as recommended. Status stays `ready-for-dev`; development starts only after 23-0b merges.
