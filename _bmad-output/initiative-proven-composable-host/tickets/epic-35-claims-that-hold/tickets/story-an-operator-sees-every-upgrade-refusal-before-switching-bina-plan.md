---
title: 'pch/35.8 `maos preflight --upgrade` lists every refusal before the switch; wave 1 exits through a journey'
type: feature
ticket: 8
created: '2026-12-21'
status: built
baseline_revision: 'c9e0f400b48da1e99722a27cd23ed962b9571bf8'
route: full
route_source: auto
risk: medium
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-an-operator-sees-every-upgrade-refusal-before-switching-bina.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml
  - docs/adr/ADR-075-one-policed-outbound-factory.md
  - docs/adr/ADR-076-validation-and-launch-run-one-gate-list.md
  - docs/controls/failure-modes.toml
  - docs/testing/proof-contract.md
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** R8, R7 (epic); INV-5 (fail closed), INV-6 (no gaps), INV-10 (compatibility); OKR-1 holes 1, 3, 4, 5 (checked together by the journey; no hole changes status); AD-23, AD-24; C-7, C-8, C-9; operator rulings E35-Q1 and the 19 D-35.8 rulings (recommended option for all 19, ruled 2026-12-21).

**Problem:** v1.2.0 refuses an undeclared private or loopback endpoint, an unanchored installed Spirit, an old-default Ollama pin and (under `refuse`) an unbudgeted subject, and a Worker price row without an output ceiling spends unboundedly priced calls refused at the proxy. An operator learns each only after switching binaries, and the wave-1 claims (holes 1, 3, 4, 5) are checked one at a time, never together over one home.

**Approach:** `maos preflight --config <host.toml> --upgrade` reads the Host file as `serve` does and prints one document, `maos.preflight-upgrade.v1`: members in boot order (story 7's list for installed members, its no-package gates for manifest members), every configured endpoint judged by the allowance and resolver boot uses, Worker bindings and price rows, every unbudgeted subject, each finding with its section, subject, code, severity and fix line, exit rule B. A hermetic journey over real processes (`claims_hold_35.rs`) proves the four closed holes together and the closed-hole legs of `maos verify --offline` equal the closed rows of the failure-mode table.

## Boundaries & Constraints

**Always:** INV-5, INV-6, INV-10. Read-only: no write, no exclusive lock, no connection (name resolution through each class's own resolver is the only traffic). One implementation per rule: launch dispositions only from story 7's list, endpoint judgements only from the allowance and resolver boot builds (D-35.8-03/04), Worker bindings only from the functions launch uses (D-35.8-07). Boot's own decision stays authoritative. No Host key, no environment name, no class. Shared files additive only. Nothing under `crates/maos-kernel-core/src`. English only.

**Never:** change what boot, first use or the proxy decide; change `maos preflight` without `--upgrade` or `maos-spirit validate`; change classes, the declaration grammar, a flag's meaning, the price-row grammar or `price_book_id`; change `RELEASE-HOLDS.md` rows other than 35-8.a; move a hole row; hole 2, the TLS `maosctl` leg (story 9); the final-tree rerun (story 10); fabricate a v1.1.0 bundle.

## I/O & Edge-Case Matrix

| ID | Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----|----------|--------------|---------------------------|----------------|
| R8-1 | Clean Host | fixture Host, every endpoint admitted, all pinned, priced | no finding, exit 0, boot accepts the cast | no error |
| R8-2 | Three findings | undeclared Ollama default, unanchored installed Spirit, budgeted Worker with an uncapped price row | exactly those three findings with code and fix; after the fixes a clean run and `maos serve` agrees | exit 1 on the first run |
| R8-3 | Bad Host file | invalid `host.toml` | serve's `host_config_*` code | exit 78 |
| R8-4 | Usage | `--upgrade` with `--installed` or `--package` | usage error naming the rule | exit 2 |
| R8-5 | Undeclarable endpoint | `MAOS_OLLAMA_URL=http://localhost:11434`; link-local answer | failure with its `outbound_*` code; fix says what to change, no `outbound_private` element | exit 1 |
| R8-6 | Unreadable source | `MAOS_COHORT_DAEMON_CONFIG` or `MAOS_HOST_GRANTS` unreadable | failure naming the setting, never a clean report | exit 1 |
| R8-7 | Old-default pin | member pin = sha256(`http://localhost:11434`) | `refused` `endpoint_pin_mismatch`, fix names the pin over `http://127.0.0.1:11434` | exit 1 |
| R8-8 | Warnings only | unbudgeted subjects under `warn`, uncapped price row | warnings with fix lines | exit 0 |
| R7-1 | Journey | real processes over one home | refused undeclared loopback, unbudgeted Spirit refused under `refuse`, pinned Spirit boots, rewritten package refused, `validate --host` equals boot; closed-hole legs equal closed rows; Worker over-budget call 503 (T3 only) | fail the journey |

</frozen-after-approval>

## Code Map

- `crates/maos-bin/src/preflight_cmd.rs` -- story 7's verb (`parse_args`, `run`, `Report`, exit codes); gains `--upgrade`.
- `crates/maos-bin/src/launch_preflight.rs` -- the gate list; gains `evaluate_manifest` over the same gate functions.
- `crates/maos-bin/src/outbound_io.rs` -- factory, `configured_endpoints`; gains the shared class allowance and `judge`.
- `crates/maos-bin/src/otel_wiring.rs`, `enterprise_identity.rs`, `a2a_outbound.rs` -- boot builders; call the shared flag rule.
- `crates/maos-bin/src/worker_spawn.rs` -- `run_cli_wrapper_manifest`, `bound_models`, `unbound_providers`; gains the shared binding readers.
- `crates/maos-bin/src/upgrade_report.rs` (new) -- findings, sections, document, exit rule.
- `docs/controls/failure-modes.toml` -- new control `upgrade_report`.
- `crates/maos-journey-test/{src,tests}` -- `claims_hold_35.rs`.

## Tasks & Acceptance

**Execution:**
- [x] `crates/maos-bin/src/upgrade_report.rs` (new, `network`, marker `upgrade_report`) -- findings, sections, document `maos.preflight-upgrade.v1`, exit rule B, fix lines -- AC 1-16
- [x] `crates/maos-bin/src/preflight_cmd.rs` -- `--upgrade` flag (usage error with `--installed`/`--package`), `with_host`/`HostRun`/`run_upgrade`, `Source::Manifest`, `LaunchFacts` -- AC 1, 3, 16
- [x] `crates/maos-bin/src/launch_preflight.rs` -- `admission_gates` extracted, `evaluate_manifest` -- AC 5
- [x] `crates/maos-bin/src/outbound_io.rs` -- `flag_policy`, `registry_flags`, `allow_private_flag`, `otlp_allow_private`, `Judge`, `cohort_config`, every Worker grant listed -- AC 7-12
- [x] `otel_wiring.rs`, `enterprise_identity.rs`, `a2a_outbound.rs`, `mcp_oauth.rs` -- boot builders call the shared flag functions -- AC 7
- [x] `crates/maos-bin/src/worker_spawn.rs`, `host_a2a.rs`, `maos-domain/src/host_grant.rs` -- `try_read_host_grants`, `take_worker_section`, `parse_worker_config`, `grant_signing_key`, `worker_view`, `unbound_providers` pub; `outbound_allow_private()`, `grants()` -- AC 12-14
- [x] `docs/controls/failure-modes.toml` -- control `upgrade_report` (closed), hold `35-8.a` -- AC 22
- [x] `RELEASE-HOLDS.md`, `docs/maos.dev/run-maos.md`, `BREAKING.md`, `docs/release/tag-procedure.md`, ADR-075 and ADR-076 amendments -- AC 23
- [x] `crates/maos-audit/tests/fixtures/v1.1.0/`, `tests/v1_1_bundle_35_8.rs` -- AC 21 (v1.1 bundle)
- [x] `tests/preflight_upgrade_35_8.rs`, `tests/outbound_judge_35_8.rs`, `outbound_streams_35_3.rs` (pins D-35.8-06) -- AC 1-17
- [x] `crates/maos-journey-test/tests/claims_hold_35.rs`, `Cargo.toml` -- AC 18, 20 (AC 19 open, below)

**Acceptance Criteria:** the story's 23 criteria; the AC-to-test map is in Implementation Notes.

## Implementation Notes

Built on HEAD `c9e0f400` (stories 35.1 to 35.7 committed). Re-measured against 35.7 at HEAD: verb `maos preflight`, `preflight_cmd.rs`, `launch_preflight.rs`, `provider_catalog.rs`, ADR-076 and the `maos.preflight.v1` fields and exit codes (0/1/2/78) are as the story cited; no difference to record except that `Args` gained `upgrade` and `MemberReport` gained `facts`.

### What was built

- **Report.** `upgrade_report::build` over `preflight_cmd::HostRun` (the one Host-file resolution and dependency build, `with_host`, now shared by `run` and `run_upgrade`). Document `maos.preflight-upgrade.v1` (D-11 A): `members`, `endpoints`, `workers`, `subjects`, `findings`, plus the `authority` sentence. Exit rule B (D-02): 1 for a held or refused member or a failing endpoint or source, 0 for warnings only; 2 and 78 are `preflight_cmd`'s. `--upgrade` with `--installed` or `--package` is exit 2 (D-17 A).
- **Members in boot order.** Installed members first, in cast order (what `preflight` already did and what boot does: `InstalledSpirits::boot` precedes the topology run), then manifest members in cast order. A manifest member is `launch_preflight::evaluate_manifest`: `gate_manifest` then `admission_gates` (gates 5 to 11, extracted from `evaluate` and called by both; no behaviour change, `launch_preflight_35_7` and `launch_parity_35_7` unchanged and green). A manifest with `[cli_wrapper]` is a Worker, not a member.
- **Class allowance shared with boot (D-03 A).** `outbound_io::{flag_policy, registry_flags, allow_private_flag, otlp_allow_private}`; the OTLP, KMS, SIEM, A2A, static MCP and registry builders call them (the OTLP "exactly `1`" rule left the binary-only module). `outbound_io::Judge::vet(class, endpoint)` builds the class's allowance and resolver (D-04 A): `RegistryResolver` for the registry, `bounded_resolver::system` for the other HTTP classes and the SIEM, `cohort_policy`, `postgres_policy` and `egress::worker_outbound` (10 s) for the stream classes; the MCP flag is read through `mcp_oauth::server_policy` itself. `Judge::resolver` replaces every resolver for tests.
- **`configured_endpoints`.** D-01 B: unchanged for Ollama; the report adds `provider_endpoint_undeclared` by `ollama_default_declared`, as a `warning`, or a `failure` when something on the Host uses Ollama (R9: `upgrade_report::ollama_use`). D-06 A: every granted destination is listed (`worker_grants` is every grant of the Host, built-ins included: D-05 A); `outbound_streams_35_3.rs` updated, the only pin that changed. `cohort_config` returns the cohort file's peers and `worker_manifest` and an error the report turns into a failure naming `MAOS_COHORT_DAEMON_CONFIG`.
- **Workers (D-07 A, D-08 A).** `worker_spawn::{take_worker_section, parse_worker_config, grant_signing_key}` are the parts of `run_cli_wrapper_manifest` the report shares (the launch function calls them; error text and order unchanged); `worker_view` composes them with `bound_models` and `resolve_cli_binary`/`select_worker_cli`. It does not repeat `spirit_host.resolve_launch`, which sits between those two in launch (identity for a native subprocess). Findings: `budget_model_unbound` (`unbound_providers`, now `pub`), `budget_unpriced`, `budget_output_cap_unbounded`, warnings, only for the providers the Worker both requests and its grant permits, only for a subject with a policy entry. `try_read_host_grants` returns what `read_host_grants` swallowed; the latter prints the same line.
- **Subjects (D-09 A).** Installed and manifest members that got as far as a manifest (by Spirit id), `[cli_wrapper]` Workers by class name, schema-1 Workers as `cli_wrapper.schema1`, the cohort `worker_manifest`. A warning `unbudgeted` under `warn`, failure `budget_absent` under `refuse`. The budget gate's own verdict inside a member's disposition is shown in `members[].failures` but produces no second finding.
- **Fix lines.** Pin entry (D-10 A) is the JSON entry `maosctl spirit install` prints, for the publisher key of the package on disk, "confirm it with the publisher"; the old-default pin (AC6) is recomputed over `http://127.0.0.1:11434`; an undeclarable endpoint (name over `http`, link-local, reserved, unresolved, invalid) never prints an `outbound_private` element. Endpoints are shown as `scheme://host:port` only, never userinfo, path or query.
- **Records.** Control row `upgrade_report` (closed, D-12 B) lists its seven codes; hold row 35-8.a with six numbered limits; run-guide section "See every upgrade refusal before switching binaries"; the three `BREAKING.md` pointers rewritten; pre-tag checklist item 8; ADR-075 and ADR-076 amendments (D-18 A).

### The v1.1.0 audit bundle (D-15 A) — obtained, not fabricated

`git archive v1.1.0` into a separate directory, `cargo build --offline --release -p maos-cli --bin maosctl` and `-p maos-bin --bin maos` there (both built offline from the local registry cache), then a v1.1.0 `maos run` of `boot_loud_unlisted_halt_manifest.toml --once` over an empty home and `maosctl audit keygen` / `audit sealed-export`. The bundle (12 entries), the exporter public key and `README.md` (tag, commit `f9d3a8b9`, commands) are in `crates/maos-audit/tests/fixtures/v1.1.0/`; the throwaway signing seed is not kept. `v1_1_bundle_35_8.rs` verifies it with the current `verify_bundle` and shows an altered entry and a changed key fail. `maos-audit` is byte-identical between `v1.1.0` and HEAD (`git diff v1.1.0 HEAD -- crates/maos-audit/src` is empty). Limit: the check is the library verifier with the committed public key, not `maos verify --offline`'s `audit.bundle` leg, which derives the key from the local exporter seed.

### Deviation and open item: AC19 (Worker over-budget call in a real process)

Not built. D-35.8-14 A asks for a real Worker process making a provider call through its proxy, gated by `require_t3`. No fixture CLI makes a provider call (`worker-cli-fixture` makes none; `worker-probe-fixture` runs its admission probe only), the T3 substrate its container image would need is not provisioned here, and adding a posting mode to the fixture changes a signed T3 image outside this story's files. A blind T3 body would fail closed in any CI that declares the substrate, so none was written. What proves it today: `egress_budget_35_5::after_a_breach_a_worker_call_is_refused_503_with_no_upstream_byte` (in process, real proxy and meter) and the journey's leg 5, where `claim.hole3.metering` is `PASS` and its evidence names "an over-budget Worker attempt refused budget_halted" (scratch ledger). `claims_hold_35.rs` says so in its header. This is D-35.8-14's story-5 Risk 7 left open, not closed.

### AC to test map

| AC | Proof |
|---|---|
| 1 | `preflight_upgrade_35_8::upgrade_takes_neither_member_selector_and_a_bad_host_file_is_refused_as_serve_refuses_it` (exit 2 usage; 78 and the same `host_config_*` as `serve`) |
| 2 | `...::the_report_writes_nothing_under_the_data_root_or_registry_root` (tree hash beside a live log); no connection: the report's only network type is the class resolver (`check-outbound-sites` passes with no new entry) |
| 3, 4 | `...::the_fixture_host_gets_each_finding_then_a_clean_report_and_boot_agrees` (cast order, disposition, pin entry with the package's key) |
| 5, 6 | `...::a_manifest_member_with_the_old_default_pin_gets_the_recomputed_pin` |
| 7, 8, 9 | `...::an_endpoint_boot_would_refuse_is_a_failure_and_one_it_would_admit_is_not`; `outbound_judge_35_8` (each class's flag, declaration, resolver; MCP equal to `server_policy`); unit `declaration_for` tests in `upgrade_report.rs` |
| 10 | the fixture test (`provider_endpoint_undeclared`, fix `provider=http://127.0.0.1:11434`) |
| 11, 12 | `...::an_unreadable_source_is_a_failure_and_worker_grants_are_judged` |
| 13, 14 | `...::a_budgeted_workers_binding_and_price_row_are_checked`; the fixture test (`budget_output_cap_unbounded`) |
| 15 | `...::every_unbudgeted_subject_is_listed_as_the_switch_rules` |
| 16 | the fixture test (document, authority sentence, exit 1 then 0) and the cases above |
| 17 | the fixture test: three findings exactly, three fixes, clean second report, then a real `maos serve` on the same Host file writes `launch.good:accepted` and no `provider_endpoint_undeclared` row |
| 18 | `claims_hold_35::wave_1_claims_hold_together_over_one_home` legs 1 to 4 (undeclared loopback refused with `outbound_http_refused` and zero fixture connections, plus the declared control; `refuse` refuses `unbudgeted` with `budget_absent`; the pinned Spirit boots; the rewritten package and ledger `installed_publisher_mismatch`; `validate --host` equals boot for one accepted and one refused package) |
| 19 | **unproven** (above) |
| 20 | the journey's leg 5 (`claim.hole<N>` legs at `PASS` equal the closed rows; `claim.hole3.metering` names `budget_refusal = refuse`) |
| 21 | five-shape `cargo check -p maos-bin --lib --bin maos`; `v1_1_bundle_35_8`; `ABI_VERSION` and `abi-diff`/`check-host-surface` are untouched by this story and were not run |
| 22 | `check-failure-modes`, `check-outbound-sites` PASS; `xtask/outbound-sites.toml` unchanged |
| 23 | the records above; `check-env-contract`, `check-breaking-md`, `check-ticket-tree` PASS |

### Checks run (all with `env -u CI -u GITHUB_ACTIONS`; an earlier set ran in a shell whose `HOME` and `MAOS_*` I had left exported and was rerun clean)

`cargo test -p maos-bin --test` preflight_35_7 10, launch_parity_35_7 5, verify_25_1 9, host_config_22_1 26, outbound_provider_35_2 13, outbound_classes_35_2 12, outbound_mcp_35_2 6, outbound_online_35_2 7, outbound_streams_35_3 3, otel_wiring_23_3 15, launch_preflight_35_7 12, budget_start_gate_35_4 4, egress_budget_35_5 21, claim_hole3_metering_35_5 3, worker_budget_subject_35_5 6, publisher_pins_35_6 1, preflight_upgrade_35_8 8, outbound_judge_35_8 4, cohort_daemon_smoke_13_5c 8 passed and the known red `composition_root_does_not_seed_manifest_scopes`; `--lib` (upgrade_report, preflight_cmd, outbound_io, launch_preflight, worker_spawn, verify_exercises) 26 passed; `--bin maos otel_wiring` 9; `cargo test -p maos-audit --test v1_1_bundle_35_8` 2; `cargo test -p maos-journey-test --test claims_hold_35` 1 (15 s). `cargo check -p maos-bin --lib --bin maos` Finished in the default, `--no-default-features`, `--no-default-features --features network`, `--no-default-features --features network,wasm-host` and `--no-default-features --features air-gap` shapes; `cargo check -p maos-journey-test --tests` Finished. `check-failure-modes`, `check-env-contract`, `check-outbound-sites`, `check-breaking-md`, `check-test-cost`, `check-kernel-baseline`, `check-composition-root-completeness`, `check-ticket-tree` PASS. The runner fixture was stale (the `host_grant.rs` accessor) and was rebuilt with `build-test-fixtures`.

### For the orchestrator

- Kernel: `git diff --stat -- crates/maos-kernel-core/src` empty; `check-kernel-baseline` 29,349 lines, 89 files; `kloc-check --json` passed, `maos-kernel-core` 22,948 (unchanged), `maos-bin` 81,173 (was 79,876: +1,297 against a forecast of +500 to +850; the report module, `Judge` and the shared worker readers are the growth).
- The real-tree plant (AC17's endpoint finding): in this fixture the endpoint finding is the undeclared Ollama default, which comes from `ollama_default_declared`, not from `Judge::vet`. A plant that admits every private answer in `Judge::vet` (`flags` returning `flag_policy(true)` for every class) turns `an_endpoint_boot_would_refuse_is_a_failure_and_one_it_would_admit_is_not` and `outbound_judge_35_8` red but leaves AC17's first run unchanged; the plant that turns AC17 red is the `provider_endpoint_undeclared` push in `upgrade_report::build`. The story's wording ("observe criterion 17's first run lose its endpoint finding") does not match what was built (D-35.8-01 B).
- Environment dependence: every run resolves the four hosted vendors; where no resolver is reachable `preflight_upgrade_35_8` sets those four `outbound_unresolved` findings aside and asserts the exit code only when none appeared (names resolved in this sandbox).
- `Cargo.lock` changed (journey dev-dependencies `maos-registry`, `maos-spirit-cli`, `hex`, `toml`). Not run by the builder: `abi-diff`, `check-host-surface`, `prepush`, the real-tree plant.
- **Evidence amendment (2026-12-22):** `history://Main` records Main suppressing the Ollama-default finding in `upgrade_report.rs`: `the_fixture_host_gets_each_finding_then_a_clean_report_and_boot_agrees` failed (7 passed, 1 failed); backup restored (10.55 s). `Pch358Rev` reported five findings, four patched and one deferred as in the triage below.

### Review patches

Independent review (terra): five items; patched 1, 2, 3 and 5, deferred 4.

1. `outbound_io::Judge::mcp_endpoints` returns one row per MCP server and field (`McpEndpoint {server, endpoint, oauth_issuer}`) and `vet_mcp` judges a row with its own server's `server_policy`; `upgrade_report` judges MCP rows through them (subject and endpoint carry `(MCP server <STEM>)`) and takes no MCP pair from `configured_endpoints`. Test: `two_mcp_servers_on_one_url_are_judged_each_by_its_own_flag` (same URL, WEB with the flag admitted, ARXIV refused `outbound_loopback_refused`).
2. A grants-file `permitted_tier` error is now `grant[i].permitted_tier: not a sandbox tier` (location only; this also fixes the stderr line `read_host_grants` prints). `worker_view` returns `WorkerProblem`, four fixed reasons, never a parser's text; the operator-registry-configuration finding and the Worker-section finding are fixed text too. A grep of `upgrade_report.rs` finds no other parser text from an operator file. Test: `a_value_refused_in_the_grants_file_is_never_echoed_into_the_report`.
3. `worker_subject` calls `worker_view` (strict parse, command resolution) for every named Worker; only `price_rows` needs a budget entry. Test: `an_unbudgeted_worker_that_launch_would_refuse_is_reported_unusable` (an unresolvable command and a malformed `[cli_wrapper]`, under `warn`, each `worker_manifest_unusable` plus `unbudgeted`, exit 1).
4. **Deferred, AC19** (a real Worker process's over-budget call): no fixture CLI posts to a provider through its proxy and no signed T3 image for one exists; named in the journey header, this plan, `RELEASE-HOLDS.md` row 35-8.a (6) and a new entry in `_bmad-output/initiative-maos/deferred-work.md` beside the 35.4 AC8 one.
5. `preflight_upgrade_35_8` no longer filters vendor findings or skips the exit assertion: every whole-report case first resolves the four hosted names and, if they do not, prints `SKIP: no DNS for hosted vendor names` and returns (`tests/harness/ci.rs::skip_unless`: on a runner that declares CI it runs on and fails); findings and exit codes are asserted unfiltered. The document header of the test says so.

Re-run: `preflight_upgrade_35_8` 11, `outbound_judge_35_8` 4, `preflight_35_7` 10, `launch_parity_35_7` 5, `outbound_mcp_35_2` 6, `outbound_classes_35_2` 12, `egress_budget_35_5` 21, `worker_budget_subject_35_5` 6, `budget_start_gate_35_4` 4, `host_config_22_1` 26, `two_host_delegation_2b` 7, `claims_hold_35` 1, `--lib` (upgrade_report, preflight_cmd, outbound_io, worker_spawn) 13 passed; `check-failure-modes`, `check-outbound-sites`, `check-breaking-md`, `check-test-cost`, `check-kernel-baseline`, `check-env-contract`, `check-ticket-tree` pass; five-shape `cargo check` Finished; `cargo check -p maos-bin --tests --keep-going` only the known E0382. Kernel delta 0.

## Plan Change Log

## Review Triage Log

Pass 1 (independent review, terra): 5 findings, 4 patched, 1 deferred.

| # | Verdict | Route | Evidence / action |
|---|---|---|---|
| 1 | medium | patch | `mcp_flags` judged every row with the first matching server's policy; rows now carry their server (`mcp_endpoints`, `vet_mcp`); test `two_mcp_servers_on_one_url_are_judged_each_by_its_own_flag` |
| 2 | medium | patch | a refused `permitted_tier` value reached the fix line; fixed reasons and location only (`WorkerProblem`, `grant[i].permitted_tier`); test `a_value_refused_in_the_grants_file_is_never_echoed_into_the_report` |
| 3 | medium | patch | strict parse and command resolution ran only for budgeted Workers; every named Worker is validated now; test `an_unbudgeted_worker_that_launch_would_refuse_is_reported_unusable` |
| 4 | medium | defer | AC19: needs a fixture CLI that posts through its proxy and a signed T3 image (outside this story); recorded in the journey header, plan, RELEASE-HOLDS 35-8.a and deferred-work.md |
| 5 | medium | patch | the AC17 witness filtered vendor findings; now a visible SKIP without DNS (fails on a CI-declared runner) and unfiltered assertions otherwise |

## Verification

**Commands:**
- `env -u CI -u GITHUB_ACTIONS cargo test -p maos-bin --test preflight_35_7 --test launch_parity_35_7 --test verify_25_1 --test host_config_22_1 --test preflight_upgrade_35_8` -- expected: pass
- `cargo run -p xtask -- check-failure-modes`, `check-env-contract`, `check-outbound-sites`, `check-breaking-md`, `check-test-cost`, `check-kernel-baseline`, `check-ticket-tree` -- expected: pass
- `cargo check -p maos-bin --lib --bin maos` in the five feature shapes, `cargo check -p maos-journey-test --tests` -- expected: finish
