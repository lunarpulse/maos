---
id: 8
type: story
title: "An operator sees every upgrade refusal before switching binaries, and wave 1 exits through a journey"
parent: epic-35-claims-that-hold
covers: [R8, R7]
after: [3, 5, 7]
refined: true
hitl: false
risk: medium
---

# An operator sees every upgrade refusal before switching binaries, and wave 1 exits through a journey

## Description

`maos preflight --upgrade` lists, with fixes, every installed Spirit, endpoint and Worker price row v1.2.0 will refuse, reading story 2's endpoint list, story 5's price-row field and story 7's gate list, and a hermetic journey proves the claims of holes 1, 3, 4 and 5 together. Story 9 extends that journey and story 10 reruns it on the final tree.

This story builds epic R8 (operator decision 2026-12-18, design E35-Q1) and moves R7 under INV-5 (fail closed), INV-6 (no gaps) and INV-10 (compatibility). It closes no OKR-1 hole: it is the release precondition for the refusals stories 2, 3 and 6 already landed (C-7 release rule) and the wave-1 epic-exit journey of C-9, whose report check covers holes 1, 3, 4 and, once story 7 lands, 5. It adds a `--upgrade` mode to story 7's `maos preflight` verb, a failure-mode row for the report, a hold row and records. It adds no Host key.

## Requirements

Cites are measured at HEAD `daf32b56` (stories 35.1 to 35.6 built; story 35.7 in build: its slice 1-2 files are in the working tree, uncommitted). Surfaces story 7 builds (`maos preflight`, `launch_preflight.rs`, `provider_catalog.rs`, `maos.preflight.v1`, the exit rule) are forecast: they are cited from the 35.7 story and plan, not from code, and are re-measured when this story is planned. A criterion that names a D-row follows that row's recommended option until the operator rules (see Notes). Atomic criteria, numbered 1 to 23.

1. **`--upgrade` reads the Host file as `maos serve` does** (R8; C-7)
   **Given** `maos preflight --config <host.toml> --upgrade` on a network build of the new release
   **When** it runs
   **Then** it resolves the Host file, its overlay, older-file reconciliation and cast selection through the same function `maos serve` uses, and a bad file exits 78 with serve's `host_config_*` code
   **And** `--upgrade` combined with `--installed` or `--package` is handled as D-35.8-17 rules
   Cites (forecast): 35.7 story criterion 11 (`:93-98`); 35.7 plan slice 6 (`:123-129`: `host_config::resolve_for_serve`, `preflight_cmd.rs`). At HEAD: `crates/maos-bin/src/main.rs:15390` (`boot_host_config`), `crates/maos-bin/src/host_config.rs:451-469` (`env_overlay`, `effective_settings`), `:474` (`reconcile_older_files`), `:429-447` (`select_installed`).

2. **The report writes nothing and connects to nothing** (R8; INV-5)
   **Given** a running v1.1 or v1.2.0 Host and its data root
   **When** the report runs against it
   **Then** every file under the data root and registry root is byte-identical afterwards, no exclusive store lock is taken, no log row is written and no connection is opened
   **And** the only network traffic is name resolution through each class's own resolver (D-35.8-04)
   Cites (forecast): 35.7 story criterion 12 (`:100-105`). At HEAD: `crates/maos-iac/src/adapter/transparency_log.rs:944` (`open_read_only`); `crates/maos-bin/src/bounded_resolver.rs:103` (`BoundedResolver::os`), `:194` (`system`); `xtask/outbound-sites.toml` (`bounded_resolver` is the listed `resolver` site).

3. **Every installed cast member gets its launch disposition, in boot order** (R8; C-7 "Cast")
   **Given** a Host file whose cast lists installed members
   **When** the report runs
   **Then** each installed member is listed in boot order with story 7's disposition `{outcome, code, warnings, failures}`, computed by story 7's gate list and nothing else
   Cites (forecast): 35.7 story criteria 1, 9 and 11; 35.7 plan slice 3 (`:103-109`, `launch_preflight::evaluate`). Contract: `contract.yaml:287-288` (`upgrade_mode.reports.cast`).

4. **An unanchored installed Spirit is a finding with the pin entry as its fix** (R8; R4 consequence)
   **Given** an installed cast member whose publisher key no `publisher_pins_file` entry anchors (no file, or a file anchoring another name)
   **When** the report runs
   **Then** the member is `refused` with `installed_publisher_unanchored`
   **And** its fix line is the pin entry D-35.8-10 rules
   Cites: `crates/maos-bin/src/installed_spirits.rs:315` (`anchored_pin`, pure), `:333` (`check_pin`, journals); `crates/maos-registry/src/install.rs:167-172` (the `publisher_pin` entry `maosctl spirit install` prints); `docs/controls/failure-modes.toml:109-131` (`installed_publisher_pin`).

5. **Manifest cast members are evaluated too** (R8; D-35.8-19)
   **Given** a cast member named by a manifest path (not installed)
   **When** the report runs
   **Then** the member's disposition comes from the admission gates that need no signed package, as D-35.8-19 rules, in boot order
   Cites: `crates/maos-bin/src/host_config.rs:374-385` (`manifest_entries`); 35.7 story D-35.7-18 (`:235`, preflight reports installed members only).

6. **A provider pin computed over the old Ollama default gets the recomputed pin** (R8; 35.2 plan Question 2 A)
   **Given** a cast member whose `provider_endpoint_pin` is the SHA-256 of `http://localhost:11434`
   **When** the report runs
   **Then** the member is `refused` with `endpoint_pin_mismatch`
   **And** its fix line names the pin over `http://127.0.0.1:11434`
   Cites: `crates/maos-bin/src/outbound_io.rs:20` (`OLLAMA_DEFAULT`); `BREAKING.md:110-115` (the migration text); 35.7 story criterion 4 (`:46-52`, both refuse the old-default pin); story 2 plan Question 2 (`story-every-http-request-the-host-makes-goes-through-one-policed-factory-plan.md:402`).

7. **Every configured endpoint is judged now, by the rule boot applies** (R8; C-7 "Endpoints")
   **Given** the effective settings, the Host file, the operator registry configuration and the Worker grants of D-35.8-05
   **When** the report runs
   **Then** it judges every `(class, endpoint)` pair `outbound_io::configured_endpoints` returns, resolving names with the class's resolver (D-35.8-04) and the allowance boot builds for that class (D-35.8-03)
   **And** a pair boot would admit is not a finding
   Cites: `crates/maos-bin/src/outbound_io.rs:284-385` (`configured_endpoints(settings, host, registry_uri, worker_grants)`), `:93-112` (`cohort_policy`, `postgres_policy`); `crates/maos-registry/src/install.rs` `operator_config` (called at `main.rs:3681`); `crates/maos-domain/src/outbound.rs:298-355` (`Allowance`, `vet_url`, `vet_host_port`); `crates/maos-bin/src/mcp_oauth.rs:212` (`server_policy`), `crates/maos-bin/src/enterprise_identity.rs:1782` (`configure_kms`); `crates/maos-bin/src/main.rs:36` (`mod otel_wiring`, binary-only).

8. **An undeclared private or loopback endpoint is a failure with the exact declaration** (R8; R1 consequence)
   **Given** a configured endpoint whose answer is private or loopback and that no declaration or flag admits
   **When** the report runs
   **Then** the endpoint is a failure with the `outbound_*` code boot or first use would give
   **And** its fix line is the one `outbound_private` element `<class>=<scheme>://<host>:<port>` that admits exactly that endpoint
   Cites: `crates/maos-domain/src/outbound_declaration.rs:27-40` (twelve classes), `:188` (`Endpoint::of_host_port`), `:217` (`Endpoint::parse_for`); `docs/controls/failure-modes.toml:22-32` (`outbound_*` codes); `BREAKING.md:84-115`.

9. **An endpoint no declaration can admit gets a fix that is not a declaration** (R8)
   **Given** a configured endpoint that plain `http` names by host name (for example an explicit `MAOS_OLLAMA_URL=http://localhost:11434`), or that answers link-local or reserved
   **When** the report runs
   **Then** the endpoint is a failure with its `outbound_*` code
   **And** its fix line says what to change (the literal loopback address, or a different endpoint) and prints no `outbound_private` element
   Cites: story 2 plan Implementation Notes slice 2 (an explicit `http://localhost:<port>` is refused `outbound_http_refused` and cannot be declared); `crates/maos-domain/src/outbound.rs:298-355`.

10. **The undeclared Ollama default is reported as boot treats it** (R8; D-35.8-01)
    **Given** a Host with `MAOS_OLLAMA_URL` unset and no `provider=http://127.0.0.1:11434` declaration
    **When** the report runs
    **Then** it reports `provider_endpoint_undeclared` whose fix line is `provider=http://127.0.0.1:11434`, by the means D-35.8-01 rules; the severity is `warning`, and `failure` only when something on the Host uses Ollama (a cast member naming the provider, a setting that selects it, or live inference mode with no other provider; operator ruling R9, 2026-12-22)
    Cites: `crates/maos-bin/src/outbound_io.rs:116-120` (`ollama_default_declared`), `:124-149` (`write_provider_endpoint_undeclared`, the boot row and its fix text), `:302-317` (the default is listed only when declared); `crates/maos-bin/src/main.rs:4711-4726` (boot does not register it); `contract.yaml:124` (`boot_rows`).

11. **A stream source the report cannot read is a failure, not a clean report** (R8; INV-5)
    **Given** `MAOS_COHORT_DAEMON_CONFIG` names a file that cannot be read or parsed
    **When** the report runs
    **Then** the report lists that file as a failure naming its setting, and exits as D-35.8-02 rules for a failure
    Cites: `crates/maos-bin/src/outbound_io.rs:351-357`, `:421-441` (`cohort_peer_endpoints`: "the upgrade report reports that file itself"); `crates/maos-bin/src/env_contract.rs:870`.

12. **Worker grant destinations are judged** (R8; D-35.8-05, D-35.8-06)
    **Given** the Host grants file and its granted egress destinations
    **When** the report runs
    **Then** each granted destination D-35.8-05 and D-35.8-06 select is judged in class `worker_egress`, and an undeclared private or loopback one is a failure whose fix is the `worker_egress=<scheme>://<host>:<port>` element
    Cites: `crates/maos-bin/src/outbound_io.rs:358-371` (literal loopback or private IPv4 grants only); `crates/maos-bin/src/worker_spawn.rs:580-605` (`read_host_grants`, `MAOS_HOST_GRANTS`); `crates/maos-domain/src/host_grant.rs:23-26` (`EgressDestination`), `:86-96` (`HostGrant.permitted_egress_destinations`).

13. **A budgeted Worker's bound model without an output ceiling is a warning** (R8; C-7 "Worker price rows")
    **Given** a budgeted Worker subject of D-35.8-07 whose grant binds a model whose price row has no `max_output_tokens`
    **When** the report runs
    **Then** it reports the warning `budget_output_cap_unbounded` naming the subject, provider and model
    **And** its fix line names the price row and the `max_output_tokens` field to add
    Cites: `crates/maos-bin/src/budget_policy.rs:64-76` (`Price.max_output_tokens`), `:265` (`price`), `:103` (`budgets`); `crates/maos-bin/src/worker_spawn.rs:618-650` (`bound_models`), `:1242-1262` (attested image, signing key, grant lookup), `:1298-1304` (the call); `crates/maos-bin/src/egress_usage.rs:131-210` (`ModelBindings`); `contract.yaml:191` (`warning_codes`).

14. **A budgeted Worker's missing binding or price row is reported** (R8; D-35.8-08)
    **Given** a budgeted Worker subject whose grant binds no model for a granted provider, or binds a model with no price row
    **When** the report runs
    **Then** it reports each case with the code its calls would be refused with, as D-35.8-08 rules
    Cites: `crates/maos-bin/src/worker_spawn.rs:653-685` (`unbound_providers`, `warn_unbound_models`); `crates/maos-bin/src/egress_usage.rs:100-109` (`default_providers`); `BREAKING.md:19-45` (Story 35.5 entry).

15. **Every unbudgeted subject is listed** (R8; C-7 "Budget standing"; D-35.8-09)
    **Given** the Host's budget policy and `budget_refusal`
    **When** the report runs
    **Then** every subject of D-35.8-09 with no policy entry is listed with its subject, as a warning under `warn` and a failure `budget_absent` under `refuse`
    Cites: `crates/maos-bin/src/budget_gate.rs:79` (`from_env`), `:126` (`standing`), `:24` (`SCHEMA1_WORKER_SUBJECT`); `crates/maos-bin/src/worker_spawn.rs:1058-1093` (`gate_cli_worker`); `crates/maos-bin/src/main.rs:14143` (cohort `worker_manifest`).

16. **The report is one document with one exit rule** (R8; D-35.8-02, D-35.8-11)
    **Given** any report run
    **When** it finishes
    **Then** it prints the document D-35.8-11 rules, each finding carrying its section, subject, code, severity and fix line, and exits with the code D-35.8-02 rules
    **And** the report states that boot's own decision stays authoritative and that name resolution may change before boot
    Cites: `contract.yaml:284-296` (`upgrade_mode`; exit `:292`, authority `:293`); 35.7 story D-35.7-13 (`:230`) and D-35.7-20 (`:237`); 35.7 plan Design Notes (`:202`, `:209`).

17. **The fixture Host gets each finding, then a clean report that boot agrees with** (R8 witness)
    **Given** a fixture Host with an undeclared Ollama default, an unanchored installed Spirit and a budgeted Worker whose bound model's price row has no `max_output_tokens`
    **When** the report runs, the three fixes it prints are applied, and the report runs again
    **Then** the first run lists exactly those three findings, each with its code and fix line
    **And** the second run reports no finding and exits 0, and `maos serve --config` on the same Host file accepts the same cast
    Cites: `arch-epic-epic-35-claims-that-hold.md:336` (C-7 upgrade proof); `crates/maos-bin/tests/support/installed_shell_20_9.rs:178-213` (`Options`, `boot_installed_with`); `tests/harness/registry_20_1.rs:221` (`write_pins`), `:247` (`anchor_fixture`).

18. **The wave-1 journey runs real processes over one home** (R7; C-9)
    **Given** `crates/maos-journey-test/tests/claims_hold_35.rs`, prebuilt binaries from the current tree and loopback fixtures only
    **When** it runs
    **Then** a Spirit's provider call to an undeclared loopback endpoint is refused and the fixture provider sees no connection
    **And** with `budget_refusal = "refuse"` an unbudgeted Spirit does not start
    **And** a pinned installed Spirit boots, and a package and registry-root ledger rewritten to another publisher are refused `installed_publisher_mismatch`
    **And** `maos-spirit validate --host` gives the outcome and code boot gives for one accepted and one refused package
    Cites: `crates/maos-journey-test/tests/interop_session_23.rs:3-27` (pattern: one home, real processes, prebuilt binaries); `crates/maos-journey-test/src/host.rs:25-138` (`Binaries`, `Host`, `set_boot_env`, `write_config_with`); `crates/maos-journey-test/tests/support/binaries.rs:7-40` (staleness check); 35.7 story criterion 16 (`validate --host`, forecast).

19. **The journey's Worker over-budget call is refused at its proxy** (R7; C-9; D-35.8-14)
    **Given** a budgeted CLI Worker whose subject is already over its limit
    **When** the Worker makes a provider call through its egress proxy in a real process
    **Then** the call is answered 503 with the refusal code and the fixture provider sees no request byte, under the substrate rule D-35.8-14 rules
    Cites: `crates/maos-bin/tests/egress_budget_35_5.rs` `after_a_breach_a_worker_call_is_refused_503_with_no_upstream_byte` (in-process witness); `crates/maos-bin/tests/cli_wrapper_exhaustion_17_9.rs:140` (`require_t3`); story 5 plan Implementation Notes slice 6 (`:232`, the live test was not run).

20. **The journey's offline report closes exactly the table's holes** (R7; C-8, C-9)
    **Given** the journey's home after the legs above
    **When** it runs `maos verify --offline --config <host.toml>`
    **Then** the set of holes N with a `claim.hole<N>.*` leg at `PASS` equals the set of `[[hole]]` rows with `status = "closed"` in `docs/controls/failure-modes.toml`
    **And** the `claim.hole3.metering` evidence names the Host's `budget_refusal` value
    Cites: `crates/maos-bin/src/verify.rs:197` (`USAGE`, `--config`), `:256` (`resolve_settings`); `crates/maos-bin/src/verify_exercises.rs:50` (`SPECS: [Spec; 16]`), `:158`, `:166`, `:174` (hole 4, 1, 3 legs), `:2491` (the `warn` sentence); `docs/controls/failure-modes.toml:146-205` (holes 1, 3, 4 `closed`; 2, 5, 6, 7 `open` at HEAD; 5 forecast `closed` by story 7).

21. **The five feature shapes compile and compatibility holds** (R7; epic C6; C-9)
    **Given** the tree at the end of this story
    **When** the close checks run
    **Then** `maos-bin` compiles with `--no-default-features --features air-gap`, `--no-default-features`, `--features network`, `--no-default-features --features network,wasm-host` and the default features
    **And** `ABI_VERSION` is 1, `abi-diff` against `abi-baseline/v1-pre-bump.txt` and `check-host-surface` pass, and a v1.1 audit bundle verifies as D-35.8-15 rules
    Cites: `_bmad-output/initiative-maos/tickets/epic-29-residual-closure/epic-29-residual-closure-retrospective.md:19` (the five shapes); `crates/maos-spirit-abi/src/lib.rs:74`; `xtask/src/prepush.rs:56` (`abi-diff`); `xtask/src/check_host_surface.rs:45` (`abi-baseline/maos-host-v1.txt`); `crates/maos-bin/src/verify.rs:183` (`audit.bundle`), `:491` (export path).

22. **The failure-mode table holds the report's codes** (R7; epic C2; D-35.8-12)
    **Given** `docs/controls/failure-modes.toml` at the end of this story
    **When** `cargo xtask check-failure-modes` and `check-outbound-sites` run
    **Then** both pass, with `budget_output_cap_unbounded` and every other new code listed in the row D-35.8-12 rules and that row's marker on every production file holding one
    **And** `xtask/outbound-sites.toml` gains no entry
    Cites: `docs/controls/failure-modes.toml:55-94` (`budget_spend_guard`), `:212-229` (families); `contract.yaml:191`.

23. **The records name the command and what it does not claim** (R8; R7; epic C3; D-35.8-13, D-35.8-18)
    **Given** the tree at the end of this story
    **When** an operator reads the records
    **Then** the run guide documents `maos preflight --upgrade` before an upgrade, the hold ledger carries the row D-35.8-13 rules, the three `BREAKING.md` pointers to "story 35.8" name the shipped command, and the decision records of D-35.8-18 are amended
    **And** `cargo xtask check-env-contract`, `check-breaking-md` and `check-ticket-tree` pass
    Cites: `docs/maos.dev/run-maos.md:415` (Serve a standing Host), `:850` (Budgets on a CLI Worker); `RELEASE-HOLDS.md:487-514` (Epic 35 section; rows 35-4.a, 35-5.a, 35-3.a, 35-6.a); `BREAKING.md:45`, `:75`, `:115`; `docs/adr/ADR-075-one-policed-outbound-factory.md:17`; `docs/release/tag-procedure.md:77` (Pre-tag checklist).

## Constraints

- No new Host key, absent class or environment name; the report reads the names boot reads (`MAOS_HOST_GRANTS`, `MAOS_COHORT_DAEMON_CONFIG`, the operator registry configuration) and no other. No warning release (E35-Q1, 2026-12-18).
- One implementation per rule: launch dispositions come only from story 7's list, endpoint judgements only from the allowance and resolver boot uses (D-35.8-03, D-35.8-04), Worker bindings only from the function launch uses (D-35.8-07). A second copy of a rule is a defect.
- Read-only: the report opens every store read-only, writes no row and no file, takes no exclusive lock and opens no connection; name resolution is the only network traffic.
- Shared files (`main.rs`, `host_config.rs`, `outbound_io.rs`, `worker_spawn.rs`, `verify_exercises.rs`, `failure-modes.toml`, `RELEASE-HOLDS.md`, `BREAKING.md`, ADR-071, ADR-075, story 7's ADR) take additions in this story's own functions, rows and paragraphs; `configured_endpoints` changes only as D-35.8-01 and D-35.8-06 rule, with `outbound_provider_35_2.rs:326` and `outbound_streams_35_3.rs:164` updated where a ruling changes what they pin.
- Story 7 is in build: before planning, re-measure every forecast cite (verb, module and function names, `maos.preflight.v1` fields, exit codes, ADR number) against what story 7 landed; a difference is recorded in the plan, not silently absorbed.
- Kernel forecast: 0 tokei (epic C5). Method: read the files this story touches (`crates/maos-bin/src/{preflight_cmd.rs,outbound_io.rs,worker_spawn.rs,budget_gate.rs,host_config.rs,main.rs,otel_wiring.rs}`, one new report module, `crates/maos-journey-test/{src,tests}`, docs and `failure-modes.toml`). None is under `crates/maos-kernel-core`. Kernel APIs are called unchanged (`TransparencyLogAdapter::open_read_only`, the `cli_wrapper` functions `run_cli_wrapper_manifest` already uses). Measured at HEAD `daf32b56`: tokei 22,948 (alarm 23,000, envelope 24,000), physical pin 29,349 lines, 89 files, set hash `aad75377…`, `check-kernel-baseline` passed. Landing task: measure with `check-kernel-baseline --json` and `kloc-check --json`; on any nonzero delta re-pin with `scripts/repin.py --apply --story 35-8` and write the `kloc.toml` HISTORY row in the same commit.
- Proof (`docs/testing/proof-contract.md`): at most one plant per criterion; one real-tree plant at close: make the endpoint judge admit every private answer, observe criterion 17's first run lose its endpoint finding, restore from a copy, record the per-plant wall-clock.

## Boundaries

- Must not change: what boot, first use or the proxy decide; the report observes them and never feeds a decision back.
- Must not change: `maos preflight` without `--upgrade` (story 7's verb, document and exit rule); `maos-spirit validate`.
- Must not change: the endpoint classes, the declaration grammar and each per-endpoint flag's meaning (stories 2 and 3); the price-row grammar and `price_book_id` (story 5).
- Must not change: `RELEASE-HOLDS.md` rows other than the new row of D-35.8-13; hole rows of `failure-modes.toml` (no hole moves here).
- Out: hole 2 and the off-host door, and the journey's TLS `maosctl` leg (story 9); the final-tree rerun of the journey, feature shapes and kernel ledger (story 10); E44 writing declarations, pins and price rows at setup; Workers launched later through `maosctl load` or a delegation the Host file does not name, beyond D-35.8-07's ruling.
- Touch point: story 7's `launch_preflight` list and `maos.preflight.v1` are this story's cast input; story 9 extends `claims_hold_35.rs`; story 10 reruns it.
- Touch point: the v1.2.0 release notes (release process) name the command (C-7 release rule); this story writes the pre-tag check of D-35.8-13.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/epic-35-claims-that-hold.md, sections Requirements (R7, R8), Constraints (C2, C3, C5, C6, C7), Done when, Notes (E35-Q1)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-7--shared-launch-preflight-area-a4-hole-5 (upgrade report, AD-23)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-9--epic-exit-verification (AD-24)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#data-schema-and-migrations (Upgrade consequences)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml (launch_preflight.upgrade_mode, outbound.configured_endpoints, budget.warning_codes, verify_offline_legs, epic_exit)
- architecture — docs/adr/ADR-075-one-policed-outbound-factory.md, Configured endpoints
- architecture — docs/testing/proof-contract.md, The rule; Plants
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-maos-spirit-validate-host-gives-the-verdict-boot-gives.md, criteria 1, 4, 9, 11, 12, 16 and D-35.7-13, -18, -20 (forecast surfaces)
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-maos-spirit-validate-host-gives-the-verdict-boot-gives-plan.md, slices 3 and 6, Design Notes
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-every-http-request-the-host-makes-goes-through-one-policed-factory-plan.md, Implementation Notes (slice 2, review patches: `configured_endpoints` and Ollama), Question 2
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-raw-stream-connections-are-vetted-and-the-outbound-hole-closes-plan.md, Implementation Notes (stream endpoints, review patch 5)
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-a-cli-worker-s-provider-spend-is-held-to-its-budget-at-the-e-plan.md, Implementation Notes (slices 1, 6), Risk Register rows 6 and 7
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-a-rewritten-package-and-pin-cannot-run-an-installed-spirit-plan.md, Implementation Notes (install output, harness)

## Notes

- Risk medium: a wrong report misleads an operator before an upgrade (a missed finding becomes a refused boot or refused calls after the switch; a false finding blocks an upgrade), but boot stays authoritative and the report writes nothing. A wrong journey hides a claim regression; story 10 reruns it.
- OKR-1 / INV-7: moves R8 (the release precondition of holes 1 and 4's refusals) and R7 (the wave-1 exit, holes 1, 3, 4 and 5 checked together); moves INV-5, INV-6, INV-10. No hole changes status.
- Reading (not open): story 2 published `configured_endpoints` for this report (35.2 criterion 8), story 3 added the stream classes and Worker grants (35.3 criterion 14, D-35.3-09 B), story 5 added `max_output_tokens` and left the warning `budget_output_cap_unbounded` and the upgrade report here (35.5 story `:212-213`, plan `:320`), story 6 left `anchored_pin` pure and the install pin entry (35.6 plan Implementation Notes), story 2's Question 2 A added the old-default pin case here.
- Reading (not open): `BREAKING.md:45`, `:75`, `:115` already promise "story 35.8 lists" price rows, undeclared endpoints and each undeclared endpoint; criterion 23 rewrites them to the shipped command.
- kloc forecast (method: read the touched files; production code, ungated, printed by `kloc-check`): `maos-bin` +500 to +850 (report module 300 to 450: sections, findings, fix lines, document; `--upgrade` arm in `preflight_cmd.rs` 40 to 80; class allowance in `outbound_io.rs` 40 to 90 with the OTLP flag rule moved out of `otel_wiring.rs`, net −20 to +30 there; `configured_endpoints` 0 to +40 per D-35.8-01 and D-35.8-06; Worker binding reader extracted from `run_cli_wrapper_manifest` 60 to 120, about −30 in place); `maos-journey-test` src +50 to +150; `maos-kernel-core` 0; `xtask` 0. Tests +1,100 to +1,700 (`claims_hold_35.rs` 600 to 900; `maos-bin` report tests 500 to 800). Measured on the working tree at `daf32b56` (story 7 slices 1-2 uncommitted): `maos-bin` 77,936, `maos-journey-test` 2,085, `maos-domain` 15,195, `maos-kernel-core` 22,948.

### Open choices (D-rows; the operator rules, none is decided here)

| D-row | Question | Options | Recommendation | Evidence |
|---|---|---|---|---|
| D-35.8-01 | `configured_endpoints` omits the undeclared Ollama default (35.2 review patch), so the report cannot find it there. How is it reported? | **A** `configured_endpoints` lists the default whenever `MAOS_OLLAMA_URL` is unset, and the report judges it like any endpoint (`outbound_http_refused`). **B** `configured_endpoints` unchanged; the report adds the code-default finding with boot's own rule (`ollama_default_declared`) and boot's code `provider_endpoint_undeclared`. **C** `configured_endpoints` returns each pair with a `registered` flag. | B | `outbound_io.rs:302-317`, `:116-149`; `main.rs:4711-4726` (boot does not refuse, it does not register); `outbound_provider_35_2.rs:326` pins today's list; `contract.yaml:124` names `provider_endpoint_undeclared`. A reports a refusal boot never makes. |
| D-35.8-02 | Exit rule and severities of `--upgrade`. | **A** 0 unless a member is refused or an endpoint fails (held and warnings exit 0), 1 otherwise, 2 input unreadable (the contract's words). **B** story 7's rule: 1 when any member is held or refused or any endpoint or source fails, 0 with warnings only, 2 input unreadable. **C** B plus 3 for warnings only. | B | `contract.yaml:292`; 35.7 D-35.7-13 A (`story-maos-spirit-validate-host-gives-the-verdict-boot-gives.md:230`; plan `:202`). One exit rule for one verb; a held member does not act after the switch either. |
| D-35.8-03 | Which allowance judges an endpoint? Flags (`MAOS_MCP_<S>_ALLOW_PRIVATE`, `MAOS_OTLP_ALLOW_PRIVATE`, `MAOS_KMS_ALLOW_PRIVATE`, `[host.a2a] outbound_allow_private`, registry `development_http`) admit without a declaration. | **A** one library function per class returning the allowance boot builds (flags plus declarations); boot builders call it, and the OTLP flag rule moves out of the binary-only `otel_wiring`. **B** the report re-reads the flags itself. **C** declarations only; a flagged endpoint is reported as a failure naming its flag. | A | `mcp_oauth.rs:212` (`server_policy`, library), `enterprise_identity.rs:1782` (`configure_kms`, library), `main.rs:36` (`mod otel_wiring`, binary); 35.2 criterion 7 (flags keep their meaning). B is a second rule; C reports false failures. |
| D-35.8-04 | How are names resolved, and what is an unresolved name? | **A** each class's own resolver as boot or first use builds it (`bounded_resolver::system`, `RegistryResolver`, literal-only for cohort, `BoundedResolver::os(10 s)` for Worker egress), same deadlines; unresolved is a failure `outbound_unresolved`. **B** A, but unresolved is a warning (it may resolve at boot). **C** classify literals only; names are listed as judged at first use. | A | C-7 "resolved and classified now"; `bounded_resolver.rs:103,194`; 35.3 plan Implementation Notes (cohort literal-only resolver, Worker resolver 10 s); `failure-modes.toml:29` (`outbound_unresolved`). |
| D-35.8-05 | Whose Worker grants feed the endpoint list? | **A** every grant in `MAOS_HOST_GRANTS` plus the built-in grants (Host-wide). **B** only grants a Worker the Host file names matches (cast `[cli_wrapper]` members, cohort `worker_manifest`). | A | Grants are Host-wide, keyed by attested image and signing key (`host_grant.rs:86-96`; `worker_spawn.rs:580-605`); delegated Workers use them too (`delegation.rs:1087`). |
| D-35.8-06 | `configured_endpoints` lists only literal loopback or private IPv4 grants; a granted name that resolves privately is refused at the proxy without a declaration. | **A** list every granted destination (names too) and let the report classify it under D-35.8-04. **B** keep literals only; names are a stated limit in the hold row. | A | `outbound_io.rs:358-371` ("a granted name is not classifiable without resolving it"); 35.3 criterion 4 (private answer for a granted name needs a declaration); `outbound_streams_35_3.rs:164` pins today's list. |
| D-35.8-07 | Which Workers' price rows does the report examine? | **A** every schema-2 `[cli_wrapper]` manifest the Host can launch from its configuration (cast manifest members and the cohort `worker_manifest`), through one function extracted from `run_cli_wrapper_manifest` (identity, grant lookup, CLI resolution, `bound_models`). **B** every `[grant.egress_models]` binding in the grants file, whatever Worker uses it. **C** A, plus B's bindings for Workers the file does not name, marked as such. | A | `worker_spawn.rs:1242-1262`, `:1298-1304`, `:618-650`; `main.rs:14143` (cohort `worker_manifest`); contract `upgrade_mode.reports.worker_price_rows` ("each budgeted Worker subject's bound model"). B ties no binding to a budgeted subject. |
| D-35.8-08 | Does the Worker section also list missing bindings and unpriced bound models? | **A** yes: `budget_model_unbound` per granted default provider with no binding (the rule of `unbound_providers`) and `budget_unpriced` per bound model with no price row, as warnings. **B** only `budget_output_cap_unbounded`, as the contract says. | A | Story 5 plan Risk 6 (`:333`, "the report lists only price rows ... not missing bindings") and Question 5 B (`worker_spawn.rs:653-685`); `BREAKING.md:19-45`; R8 "every ... Worker price row the new release will refuse". |
| D-35.8-09 | Which subjects does the budget-standing section list? | **A** every subject the Host file starts: installed members, manifest cast members by Spirit id, `[cli_wrapper]` cast Workers by class name, the cohort `worker_manifest`, schema-1 Workers as `cli_wrapper.schema1`; a warning under `warn`, a failure `budget_absent` under `refuse`. **B** installed members only (story 7's `unbudgeted` warning). | A | `budget_gate.rs:24,126`; `worker_spawn.rs:1058-1093`; 35.7 D-35.7-06 A (`unbudgeted` warning) covers installed members only; C-7 "every unbudgeted subject". |
| D-35.8-10 | Fix line for an unanchored installed Spirit. | **A** the `publisher_pin` entry for the key of the package on disk (what `maosctl spirit install` prints), marked "derived from the installed package; confirm the key with its publisher". **B** name the Spirit and the pins file; print no key. **C** print the key's fingerprint only. | A | `install.rs:167-172`; row 35-6.a (the anchor holds only against a writer who cannot write the pins file, `RELEASE-HOLDS.md:514`). A writer who rewrote the package before the report would see their key printed: the confirmation line is the guard. |
| D-35.8-11 | Shape of the report document. | **A** one document `maos.preflight-upgrade.v1`: the Host file path, `members` (story 7's disposition per member), `endpoints`, `workers`, `subjects`, each finding `{section, subject, code, severity, fix}`. **B** story 7's `maos.preflight.v1` with an optional `upgrade` object. **C** text only. | A | 35.7 D-35.7-20 A (`maos.preflight.v1`, members only); arch "Deferred to bmad-build" (JSON fields). A keeps story 7's document unchanged. |
| D-35.8-12 | Which failure-mode row lists the report's codes (`budget_output_cap_unbounded` is a `budget_` family literal)? | **A** add the codes to `budget_spend_guard` and put its marker on the report file. **B** a new control row `upgrade_report` (`closed`: a source it cannot read is a failure, never a clean report), listing its codes and tests, with the hold row of D-35.8-13. | B | `failure-modes.toml:212-229` (families; a family literal needs a row and that row's marker in its file); epic C2 ("a control this epic adds ... its failure-mode row"); C-7 release rule makes the report a release control. |
| D-35.8-13 | Which records carry the report and its limits? | **A** a new hold row 35-8.a (what the report does not claim: resolution and Host state may change before boot, Workers outside the Host file, a Host file edited after the report; boot authoritative), the run-guide section, the three `BREAKING.md` pointers rewritten, and one pre-tag checklist line that v1.2.0 is not tagged without the verb. **B** A without the pre-tag line (the release process owns it). **C** no hold row; the run guide states the limits. | A | `RELEASE-HOLDS.md:487-492` (section rule: each row is a release-notes line); `docs/release/tag-procedure.md:77`; C-7 release rule ("v1.2.0 does not ship A1's or A3's refusals without this report"). |
| D-35.8-14 | The journey's Worker over-budget call needs the T3 substrate (a delegated cgroup, `worker-cli-fixture`). | **A** that leg is gated by `require_t3` (SKIP locally, fails closed where CI declares the substrate); the rest runs everywhere. **B** the whole journey requires the substrate. **C** the leg runs in process (real proxy and meter, fixture upstream, no Worker process). | A | `cli_wrapper_exhaustion_17_9.rs:140`; story 5 plan Implementation Notes slice 6 (`:232`, live test not run) and Risk 7 (`:334`, "story 8's journey makes the real-process over-budget call"). C repeats story 5's witness. |
| D-35.8-15 | No committed v1.1 audit bundle fixture exists, so "an audit bundle issued by v1.1 still verifies" has no input. | **A** commit a bundle exported by the `v1.1.0` tag's binary (with its exporter public key) as a fixture and verify it with the current verifier. **B** verify a bundle the current binary exports, and record the missing v1.1 check in the hold row. **C** defer the check to story 10's final-tree rerun under A. | A | C-9 compatibility; `verify.rs:183,491` (the leg reads `<home>/audit-export/audit-bundle.json`); `crates/maos-audit/tests/fixtures/` holds no bundle; tag `v1.1.0` exists. A costs one release build of the tag. |
| D-35.8-16 | What does the journey compare for the closed-hole check? | **A** holes with a `claim.hole<N>.*` leg at `PASS` against `status = "closed"` rows (a failing leg fails the journey). **B** holes with a leg present, any verdict, against closed rows. | A | C-9 "closed-hole legs in the report equal the closed holes"; `verify_exercises.rs:50,158-181`; `failure-modes.toml:146-205`. B passes a closed hole whose leg fails. |
| D-35.8-17 | `--upgrade` together with `--installed` or `--package`. | **A** refused as a usage error, exit 2. **B** allowed: the upgrade report plus the named member or package evaluated as story 7 does. | A | `contract.yaml:285` (`upgrade_mode.command` takes `--config` only); one question per run. |
| D-35.8-18 | Which decision records are amended? | **A** an amendment to story 7's decision record (ADR-076 forecast) for `--upgrade`, and an ADR-075 amendment correcting the `configured_endpoints` signature and the Ollama-default and Worker-grant rules of D-35.8-01 and D-35.8-06. **B** ADR-071 amendment only (a reader of the Host file). **C** a new ADR. | A | `ADR-075-one-policed-outbound-factory.md:17` (three parameters; HEAD has four); 35.7 D-35.7-19 A (ADR-076, number read at landing). |
| D-35.8-19 | Manifest (not installed) cast members: story 7 reports installed members only, but an old-default Ollama pin or `budget_absent` under `refuse` refuses a manifest member at boot. | **A** evaluate manifest members through the gates of story 7's list that need no signed package (manifest, provider pins, skills, consent, promotion bus, migrator, provenance, budget) and report their disposition. **B** installed members only (R8 names installed Spirits), manifest members in the budget section of D-35.8-09 only, the rest a stated limit. | A | 35.7 D-35.7-18 A (`:235`); `host_config.rs:374-385`; `admission.rs` `admit_inner` runs the same gates for manifest members (35.7 story criterion 2). |

No kernel D-row: the forecast is 0 and HEAD sits at 22,948 tokei, below the 23,000 alarm.

### Cites that drifted (design read at `35a799a9`; re-measured at HEAD `daf32b56`; the arch doc, contract and ADRs are not edited by this story)

| Cite in the source | Now |
|---|---|
| `contract.yaml:134` `outbound_io::configured_endpoints(&settings)` | `configured_endpoints(settings, host, registry_uri, worker_grants)` at `outbound_io.rs:284-289`, body to `:385` |
| `ADR-075-one-policed-outbound-factory.md:17` `configured_endpoints(&EffectiveSettings, Option<&HostConfig>, registry_uri)` | four parameters (`worker_grants` added by 35.3); stream classes and Worker grants listed (`outbound_io.rs:345-371`) |
| C-7 "code defaults such as Ollama's included" | the default is listed only when declared (`outbound_io.rs:302-317`, 35.2 review patch) |
| `contract.yaml` `outbound.classes` (11) | 12 classes, `postgres` added (`outbound_declaration.rs:27-40`) |
| C-7 "Worker grants of cast Workers" | flat `worker_grants` list; literal loopback or private IPv4 only (`outbound_io.rs:358-371`) |
| C-9 `crates/maos-spirit-abi/src/lib.rs:134` (`ABI_VERSION`) | `:74` |
| C-9 "the `abi-baseline` snapshot" | `abi-baseline/v1-pre-bump.txt` through `abi-diff` (`xtask/src/prepush.rs:56`, `.github/workflows/discipline.yml:643`) and `abi-baseline/maos-host-v1.txt` through `check-host-surface` (`xtask/src/check_host_surface.rs:45`) |
| C-9 "the existing `audit.bundle` leg over a committed fixture" | the leg reads `<home>/audit-export/audit-bundle.json` (`verify.rs:183,491`); no committed v1.1 bundle exists (D-35.8-15) |
| C-8 `verify_exercises.rs:35-44` (`SPECS`) | `SPECS: [Spec; 16]` at `:50`; legs hole 4 `:158`, hole 1 `:166`, hole 3 `:174`; `verify_25_1.rs:25` `LEGS: [&str; 20]` |
| `RELEASE-HOLDS.md:218,220` (23-0.b, 23-0b.a), `:127` (17), `:203` (22-9.f), `:179` (K5) | unchanged; Epic 35 section `:487-514` |
| Epic 29 retrospective `:19` (five shapes) | unchanged |
| `contract.yaml:191` `warning_codes: [budget_output_cap_unbounded]` | not in code at HEAD; no `failure-modes.toml` row lists it (D-35.8-12) |

### Source observations

- Source conflict (code against design): C-7 and `BREAKING.md:115` expect the undeclared Ollama default in `configured_endpoints`; 35.2's review patch removed it (`outbound_io.rs:302-317`), and boot does not refuse it but leaves it unregistered with row `provider_endpoint_undeclared` (`main.rs:4711-4726`). D-35.8-01.
- Source conflict (contract against built story): the upgrade exit rule ("nonzero when any member is refused or any endpoint fails", `contract.yaml:292`) and story 7's ruled rule (held exits 1, D-35.7-13 A) differ. D-35.8-02.
- Source conflict (design against tree): C-9's committed v1.1 audit-bundle fixture does not exist. D-35.8-15.
- Source conflict (design against built story): C-7 lists only price rows without `max_output_tokens`; story 5 made a missing `[grant.egress_models]` binding and a missing price row refuse every budgeted Worker call (`budget_model_unbound`, `budget_unpriced`; 35.5 plan Risk 6). D-35.8-08.
- Source conflict (design against built story): C-7's Worker grants are "of cast Workers", but grants are Host-wide and `configured_endpoints` lists only literal-address grants. D-35.8-05, D-35.8-06.
- Source observation (built story): flags that admit private endpoints live partly in the binary-only `otel_wiring` module (`main.rs:36`), so a library report cannot apply boot's OTLP rule without moving it. D-35.8-03.
- Source observation (entry against design): the entry's verify line names "ABI and v1.1 bundle checks", and C-9 names the `abi-baseline` snapshot; the tree has two ABI baselines and two gates (drift table above).
- Source observation (forecast): story 7's surfaces are in build; its plan's slice 6 resolves the Host file through a new `host_config::resolve_for_serve` that this story reuses (35.7 plan `:124`).
