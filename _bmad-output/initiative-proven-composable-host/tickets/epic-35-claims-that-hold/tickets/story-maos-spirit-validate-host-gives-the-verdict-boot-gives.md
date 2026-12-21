---
id: 7
type: story
title: "`maos-spirit validate --host` gives the verdict boot gives"
parent: epic-35-claims-that-hold
covers: [R5, R7]
after: [4, 6]
refined: false
hitl: false
risk: high
plan_checkpoint: true
---

# `maos-spirit validate --host` gives the verdict boot gives

## Description

One ordered launch gate list, including budget standing from story 4 and the anchored pin from story 6, provider pins, yank disposition and a runner compile, is shared by installed boot and `maos preflight`, and `maos-spirit validate --host` relays it, so a package validate accepts launches. Story 8's upgrade report runs this list over the whole cast.

This story moves OKR-1 hole 5 (validation guarantees launch) to closed, with its offline-verify leg `claim.hole5.launch_parity` (C-8, built here), and moves epic R5 and R7 under INV-5 (fail closed) and INV-6 (no gaps). It builds AD-23: one gate list and one disposition `{accepted | held | refused, code, warnings, failures}` for installed boot and `maos preflight`. It adds the control row `launch_preflight` to the failure-mode table, flips hole 5 to `closed`, and closes hold row K5 for `--host`. It adds no Host key. Today `maos-spirit validate` checks the manifest and the install gate with an ephemeral key (K5), and installed boot admits and starts a component that the runner then fails to compile.

## Requirements

Cites are measured at HEAD `5d73ac40` (stories 35.1, 35.2, 35.4 and 35.6 built). A criterion that names a D-row follows that row's recommended option until the operator rules (see Notes). Atomic criteria, numbered 1 to 22.

1. **One ordered gate list** (R5; AD-23)
   **Given** `crates/maos-bin/src/launch_preflight.rs` and one installed member or package
   **When** the list evaluates it
   **Then** the gates run in the order of `contract.yaml` `launch_preflight.gates_in_order` (with the launch-artifact gate of D-35.7-02 after `gate_manifest`), and every failing gate is recorded in `failures` with its code
   **And** the outcome is `refused` with the first refusal's code when any gate refuses (a failed compile included), else `held` with the hold code (D-35.7-07) when a hold applies, else `accepted`
   Cites: `contract.yaml:267-281` (`launch_preflight`; `gates_in_order` `:273`, `precedence` `:275`, `output` `:276-281`); arch C-7 disposition.

2. **Each gate is the boot's own function, evaluated without side effects** (R5; AD-23)
   **Given** the twelve gates
   **When** the list evaluates a member
   **Then** each gate calls the function boot calls: `verify_installed_launch`, `installed_spirits::anchored_pin`, `admission::gate_manifest`, `check_gated_pins`, `check_declared_skills`, `check_consent_recipients`, the promotion-bus check, `refuse_without_migrator`, `validate_model_provenance`, `BudgetGate::standing`, the yank disposition and the compile check
   **And** the evaluation writes no log row, opens no store for writing and starts nothing; the journaling stays in boot (how boot avoids a second pass: D-35.7-01)
   Cites: `crates/maos-registry/src/install.rs:473-488`; `crates/maos-bin/src/installed_spirits.rs:315` (`anchored_pin`), `:333` (`check_pin` journals); `crates/maos-bin/src/admission.rs:919`, `:1327`, `:1504`, `:615`, `:1669-1673`, `:1975`, `:1694-1703` (provenance writes a row at `:1700-1702`); `crates/maos-bin/src/budget_gate.rs:126` (`standing`), `admission.rs:1630-1651` (`gate_budget` writes the warn row).

3. **Consent recipients are judged by boot's rule** (R5; D-35.7-03)
   **Given** a member whose `[consent.recall]` names a recipient
   **When** the list evaluates that member
   **Then** the recipient counts as known exactly when boot's `host_knows` would count it at that point in boot order, as D-35.7-03 rules
   Cites: `admission.rs:604-612` (`host_knows`: loaded, declared, or any installed package), `:594-601` (`declare_manifest_ids`), `:1666-1668` (call in `admit_inner`); `crates/maos-bin/src/main.rs:5305-5310` (cast ids declared before installed boot).

4. **The provider catalog is built once, the same way, for boot and preflight** (R5; C-7 shared builders)
   **Given** the Host's provider settings, keys and `outbound_private` declarations
   **When** `maos serve` boots and when `maos preflight` evaluates provider pins
   **Then** both build the catalog, and each provider's `registered` flag, through one library function (D-35.7-09)
   **And** a manifest pinning the old Ollama default `http://localhost:11434` is refused `endpoint_pin_mismatch` by both
   Cites: `main.rs:20417-20442` (`configured_provider_catalog`, binary-only), `:4604` (call), `:4710-4740` (Ollama registration), `:4880-4882` (`registered`); `crates/maos-bin/src/admission.rs:1169-1174` (`ConfiguredProvider`, `ProviderCatalog`), `:1359-1398` (`check_provider_pins` needs `registered`); `crates/maos-bin/src/outbound_io.rs:14-20` (endpoint constants, `OLLAMA_DEFAULT`).

5. **A component that parses but fails `Component::new` is refused before a pid** (R5; hole 5)
   **Given** an installed component that passes `wasmparser` and fails `Component::new`
   **When** the Host boots, and when `maos preflight` evaluates it
   **Then** both refuse it with the compile code of D-35.7-07, no pid is allocated, and no runner session starts
   **And** the compile uses the runner's engine configuration and its compile timeout through one `maos_wasm_host` function that the runner also calls (where it runs: D-35.7-10)
   Cites: `crates/maos-wasm-host/src/runner.rs:410` (`COMPILE_TIMEOUT`), `:442-453` (engine configuration inside `run`), `:573-594` (`compile_with_timeout`), `:598` (`incompatible_spirit_import`); `crates/maos-wasm-host/Cargo.toml` `[[bin]] maos-wasm-runner = src/runner.rs`; `crates/maos-wasm-host/src/lib.rs:29-39` (no compile API today); today's late failure `installed_spirits.rs:186-202`.

6. **An active quarantine hold gives `held`** (R5)
   **Given** an installed member whose `(name, version)` has an active hold in the quarantine store
   **When** the list evaluates it and the Host boots it
   **Then** the disposition is `held` with the hold code, and boot loads it under the re-applied fence as today
   **And** a held member whose component fails to compile is `refused`, not `held`
   Cites: `crates/maos-bin/src/quarantine.rs:20-26` (`Hold`), `:48-60` (`default_path`), `:62-88` (`open` needs kernel handles), `:186-200` (`reapply`); `admission.rs:1757-1759`.

7. **A recorded yank gives its disposition** (R5; D-35.7-05)
   **Given** an installed member with a recorded yank outcome
   **When** the list evaluates it and the Host boots it
   **Then** a `warn` outcome gives `accepted` with the warning `yanked`, and an `auto-revoke` outcome refuses with the revoked code of D-35.7-07
   **And** both read the outcome from the source D-35.7-05 rules, read-only
   Cites: `crates/maos-registry/src/yank.rs:47` (`YankPolicy`), `:67-80` (`YankPolicyOutcome`, `outcome`); `crates/maos-bin/src/yank_policy.rs:58-70` (`record`), `:71-138` (`policy_request`: `registry-yank-policy` row `:81-92`, hold `:103-128`, CRL `:93-102`); `main.rs:3728-3730` (`MAOS_YANK_POLICY`).

8. **A revoked identity is refused by both** (R5; D-35.7-04)
   **Given** a signed revocation list in the Host's CRL directory matching an installed member's class and version
   **When** the Host boots, and when `maos preflight` evaluates it
   **Then** both refuse the member with the revoked code of D-35.7-07 before a pid is allocated
   Cites: `crates/maos-kernel-core/src/scheduler/scheduler_loop.rs:276-299` (`load_obj` refuses a CRL match); `crates/maos-kernel-core/src/revocation/applier.rs:300` (`matching_crls`, public), `rules.rs:97` (`rejects_manifest_locked`, `pub(crate)`); `main.rs:3654-3657` (CRL directory client), `:11429` (revocation poller spawned); `crates/maos-domain/src/revocation.rs:434` (`default_crl_dir`).

9. **Installed boot runs the list once per member, in cast order** (R5; AD-23; D-35.7-01)
   **Given** a Host file whose cast lists installed members
   **When** `maos serve` or `maos shell` boots them
   **Then** each member's disposition is the list's, evaluated once in cast order, and a refused member is journaled as today and not loaded
   **And** under `serve` the first refused member still refuses the Host with `host_config_installed_refused`, exit 78, naming the member's code
   Cites: `installed_spirits.rs:43-226` (`boot`), `:58-82`, `:88`, `:98-104`, `:120-153`, `:207-224`; `crates/maos-bin/src/host_config.rs:389-404` (`installed_refusal`), `:429-447` (`select_installed`, cast order); `main.rs:5396`, `:5438-5440`.

10. **Boot's disposition is observable** (R5; INV-11; D-35.7-08)
    **Given** an installed member that boot accepted, held or refused
    **When** the boot finishes with it
    **Then** its outcome, code and warnings are recorded as D-35.7-08 rules, with ids and codes only
    Cites: `installed_spirits.rs:30-33` (`refusals`, `loaded`), `:228-230` (`refusal_code`: no warnings, no `held`).

11. **`maos preflight` evaluates an installed member against a Host file** (R5; C-7)
    **Given** `maos preflight --config <host.toml> --installed <name>` on a network build
    **When** it runs
    **Then** it resolves the Host file as `maos serve` does (load, overlay, older-file reconciliation, cast selection) and refuses a bad file with the same `host_config_*` code and exit 78
    **And** it evaluates the cast's installed members in boot order and prints the disposition document of D-35.7-20 (an `--installed` name outside the cast: D-35.7-12; which members are reported: D-35.7-18)
    Cites: `main.rs:15367-15410` (`boot_host_config`); `host_config.rs:276` (`parse_serve_args`), `:451-469` (`env_overlay`, `effective_settings`), `:474` (`reconcile_older_files`); `crates/maos-bin/src/verify.rs:190-268` (`--config` precedent, story 35.1).

12. **`maos preflight` reads the data root and writes nothing** (R5; INV-5)
    **Given** a running Host and its data root
    **When** `maos preflight` runs against it
    **Then** it opens every store it reads read-only, takes no exclusive store lock, writes no log row, opens no network connection and leaves every file under the data root and registry root unchanged
    **And** a gate that cannot evaluate (unreadable catalog data, holds, yank records, CRLs or engine) refuses with the unevaluable code of D-35.7-07
    Cites: `crates/maos-iac/src/adapter/transparency_log.rs:944` (`open_read_only`); `crates/maos-bin/src/operator_door.rs:4955-4959` (`StoreLockRole`); `main.rs:2350-2365` (lock at boot).

13. **`preflight` is a verb of the network build** (R5)
    **Given** the verb table
    **When** `maos --help` runs on the network build and on the air-gap build
    **Then** the network build lists `preflight` with its synopsis and the air-gap build does not
    Cites: `crates/maos-bin/src/verbs.rs:58-71` (`VerbName`), `:153-164` (`serve` network only; `verify` both); `main.rs:1707`, `:2145` (dispatch arms); test `crates/maos-bin/tests/verb_table_15_3.rs`.

14. **`maos preflight --package` evaluates a signed package in a scratch root** (R5; C-7; D-35.7-11)
    **Given** `maos preflight --config <host.toml> --package <signed package>` in the form D-35.7-11 rules
    **When** it runs
    **Then** it installs the package offline into a scratch registry root seeded read-only from the Host's registry state, through the install-time checks `maosctl spirit install` applies, and evaluates it
    **And** a package naming a cast member is evaluated in that member's place, any other package last; the Host's registry root is byte-identical afterwards
    Cites: `crates/maos-registry/src/install.rs:47-176` (`install` fetches over a client, then `admit_spirit`, `install_package`); `crates/maos-registry/src/storage.rs:553` (`install_package`, `pub(crate)`); `crates/maos-registry/src/import.rs:1-10` (FR60 bundle form).

15. **Exit codes say the outcome** (R5; D-35.7-13)
    **Given** a `maos preflight` run
    **When** it finishes
    **Then** it exits with the code D-35.7-13 rules for `accepted`, `held`, `refused` and an input it cannot read

16. **`maos-spirit validate --host` relays the preflight** (R5; C-7)
    **Given** `maos-spirit validate --host <host.toml> --package <signed package>`
    **When** it runs
    **Then** it runs `maos preflight --config <host.toml> --package <signed package>` from the same installation (D-35.7-14) and prints its JSON and exits with its exit code
    **And** `--host` with `--manifest`/`--artifact` (an unsigned pair) is refused with exit 2 and a line naming the publisher pin as a launch gate
    Cites: `crates/maos-spirit-cli/src/validate.rs:16-28` (`ValidateArgs`), `:84-107` (`try_run`, `run`; exit 0, 1, 2); `crates/maos-spirit-cli/Cargo.toml` (no `maos-bin` dependency); precedent `crates/maos-cli/src/subcommands.rs:3231-3249` (`maos_bin_path`).

17. **Without `--host`, validate says it does not guarantee launch** (R5; K5)
    **Given** `maos-spirit validate --manifest <m> --artifact <a>` without `--host`
    **When** it runs
    **Then** its checks, exit codes and JSON fields stay as today, and its text output carries one line saying the result does not guarantee launch on a Host and naming `--host`
    Cites: `validate.rs:60-82` (`render`), `:70-72` (the "admissible" line).

18. **Preflight and boot agree over a corpus of signed packages (hole 5 witness)** (R5; R7)
    **Given** one Host file and a corpus of signed packages: an accepted package that boots and runs; one refusal per gate as D-35.7-15 rules; a recorded `warn` yank; an active quarantine; a package failing two gates; a quarantined package that fails to compile; a cast-order case
    **When** each is evaluated by `maos preflight` and booted by the Host
    **Then** `(outcome, code, warnings)` are equal for every case, preflight lists both failing gates of the two-failure case in order, and for the compile case the runner's own compile of the same bytes also fails
    **And** `validate_parity_22_7` still passes unchanged as the offline-mode test
    Cites: harness `crates/maos-bin/tests/support/installed_shell_20_9.rs:151` (`boot_installed`), `:178-212` (`Options`), `:213` (`boot_installed_with`); `tests/harness/registry_20_1.rs:212` (`FIXTURE_PUBLISHER_HEX`), `:221` (`write_pins`), `:247` (`anchor_fixture`); `tests/fixtures/wasm/echo_spirit_component.wasm` (76,368 bytes); `crates/maos-bin/tests/validate_parity_22_7.rs:174-214`, `:216-223`.

19. **Offline verify re-derives hole 5** (R7; C-8)
    **Given** `maos verify --offline` on any build shape
    **When** the leg `claim.hole5.launch_parity` runs
    **Then** it re-derives, in process and offline, that the gate list and installed boot's admission agree on an accepted fixture and a refused one, through the production functions, and reports `PASS` only when they agree (shape and build shapes: D-35.7-16)
    **And** the leg is an `id` in `verify_exercises::SPECS`, `maos verify --list` lists it, and the leg list of `verify_25_1.rs` and the leg sentence of `docs/compliance/control-map.md` name it
    Cites: `crates/maos-bin/src/verify_exercises.rs:38-47` (`Spec`), `:50` (`SPECS: [Spec; 14]`), `:155-164` (hole-4 leg row), `:2088-2195` (hole-4 producers, both build shapes); `crates/maos-bin/src/verify.rs:166-167` (`leg_ids`); `crates/maos-bin/tests/verify_25_1.rs:25` (`LEGS: [&str; 18]`); `docs/compliance/control-map.md:35`.

20. **The failure-mode table says hole 5 is closed** (R7; epic C2)
    **Given** `docs/controls/failure-modes.toml` at the end of this story
    **When** `cargo xtask check-failure-modes` runs
    **Then** it passes with a new control row `launch_preflight` (`closed`, its codes as D-35.7-07 rules, this story's tests, `holds` K5 and 35-7.a) whose marker `// maos-control: launch_preflight` is on every production file holding one of its codes
    **And** hole 5 is `closed` with `controls = ["launch_preflight"]`, a `witness` `path::fn` from criterion 18 and `verify_leg = "claim.hole5.launch_parity"`
    Cites: `docs/controls/failure-modes.toml:169-175` (hole 5: `controls = []`), `:193-214` (families); `xtask/src/check_failure_modes.rs:438-549` (control rules), `:551-641` (hole rules).

21. **The hold ledger records the closing and what stays** (R7; epic C3; D-35.7-17)
    **Given** `RELEASE-HOLDS.md` at the end of this story
    **When** an operator reads K5 and the Epic 35 section
    **Then** K5 is recorded as closed for `--host` by this story, and a row 35-7.a says what stays: `validate` without `--host`; a yank the Host has not yet observed; Spirits loaded later through `maosctl load`; name resolution or Host state that changes between preflight and boot; boot steps that need the live runtime (D-35.7-02)
    Cites: `RELEASE-HOLDS.md:179` (K5), `:487-503` (Epic 35 section, rows 35-4.a, 35-2.a, 35-6.a).

22. **The verb, the leg and the guarantee are recorded** (R5; R7)
    **Given** the tree at the end of this story
    **When** an operator reads the records
    **Then** the decision record of D-35.7-19 describes the gate list, the disposition and `validate --host`, ADR-071 carries an amendment naming `maos preflight --config` as a read-only reader of the Host file, the run guide documents `maos preflight`, and the author guide and kit name `validate --host`
    **And** `cargo xtask check-env-contract` and `check-outbound-sites` pass
    Cites: `docs/adr/ADR-071-host-configuration-file.md:24-26` (§1 one file, one verb), `:147-166` (35.1 amendment, `verify --config`); `docs/adr/index.md:63-64` (ADR-074, ADR-075); `docs/maos.dev/run-maos.md:415` (Serve a standing Host), `:497` (anchor section); `docs/maos.dev/write-a-spirit.md:56`; `kit/spirit-author/AGENTS.md:82`; `kit/spirit-author/skills/maos-spirit-author/SKILL.md:31`; `crates/maos-bin/src/env_contract.rs:1124-1128` (`MAOS_BIN_PATH`, harness only).

## Constraints

- The gate order, disposition and `validate --host` shape are the contract E38 and E41 extend; change them only through the epic design (AD-23, C-7, `contract.yaml` `launch_preflight`). A gate E38 or E41 adds joins the list and the parity corpus.
- No new Host key and no new absent class. No warning release (operator ruling E35-Q1, 2026-12-18).
- `maos preflight` opens no connection and resolves no name in this story; `xtask/outbound-sites.toml` gains and loses no entry, and no `pending_connector` entry (story 3's) is touched.
- Shared files (`main.rs`, `admission.rs`, `installed_spirits.rs`, `verify_exercises.rs`, `failure-modes.toml`, `RELEASE-HOLDS.md`, ADR-071) take additions in this story's own functions, rows and keys; the pure gate splits keep every existing caller's codes and rows (epic Notes, story plan 2026-12-18).
- Corpus packages that boot declare no CPU or PID cap, so they run without a delegated cgroup (`RELEASE-HOLDS.md:178`, K4).
- Kernel forecast: 0 tokei (epic C5). Method: read the files this story touches. None is under `crates/maos-kernel-core`. The story calls kernel APIs unchanged: `SpiritSchedulerAdapter::load_obj` (its CRL refusal, `scheduler_loop.rs:276-299`), `RevocationApplier::matching_crls` (`applier.rs:300`, public), `maos_kernel_core::iac::TransparencyLogAdapter`. Watch item: `ValidatedRevocationRules::rejects_manifest_locked` is `pub(crate)` (`rules.rs:97`); widening it is a kernel edit, not needed when the public applier API or a `maos-domain` matcher is used. Measured at HEAD `5d73ac40`: tokei 22,948 (alarm 23,000, envelope 24,000), physical pin 29,349 lines, 89 files, set hash `aad75377…`. Landing task: measure with `check-kernel-baseline --json` and `kloc-check --json`; if either moves, re-pin with `scripts/repin.py` and write the HISTORY row in the same commit.
- Proof (`docs/testing/proof-contract.md`): at most one plant per criterion; one real-tree plant at close: make the compile gate admit every component, observe the criterion 18 compile case and `claim.hole5.launch_parity` fail, restore with `git checkout --`, record the per-plant wall-clock.

## Boundaries

- Must not change: `maos-spirit validate` without `--host` beyond the one line of criterion 17; `validate_parity_22_7`.
- Must not change: each existing gate's rule and code (`anchored_pin`, `BudgetGate::standing`, provider pins, skills, consent, promotion bus, migrator, provenance); the launch paths other than installed boot (`maosctl load`, `maos run`, spawned lifecycle, workflow) keep their codes and rows.
- Must not change: what a hold fences, what a yank policy does when a yank arrives at runtime, and the uninstall and install-time roles of the registry root.
- Must not change: `RELEASE-HOLDS.md` rows other than K5's closing note, the new 35-7.a and the 35-6.a successor cell (D-35.7-17).
- Out: `maos preflight --upgrade`, the endpoint list, Worker price rows and the unbudgeted-subject list (story 8); the `claims_hold_35` journey (story 8); gates E38 and E41 add.
- Touch point: story 8 runs this list over the whole cast and reads its JSON; story 5's Worker gate is a start gate of `run_cli_wrapper_manifest`, not a package gate.
- Touch point: stories 3, 5 and 9 also add `SPECS` legs and `failure-modes.toml` rows.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/epic-35-claims-that-hold.md, sections Requirements (R5, R7), Constraints (C2, C3, C5, C7), Notes (E35-Q1, story plan)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-7--shared-launch-preflight-area-a4-hole-5 (AD-23)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-8--claim-legs-in-maos-verify---offline-each-holes-area (`claim.hole5.launch_parity`)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-1--failure-mode-table-and-its-minimum-check-area-a0-lands-first (AD-16)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml (launch_preflight, verify_offline_legs, failure_mode_table, budget.standing, publisher_trust)
- architecture — docs/adr/ADR-071-host-configuration-file.md, Decision §1 and Amendment — Epic 35, story 35.1
- architecture — docs/testing/proof-contract.md, The rule; Plants
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-a-spirit-starts-only-with-a-budget-or-with-a-logged-warning-plan.md, Implementation Notes (`BudgetGate`, `gate_budget`, one value per boot)
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-a-rewritten-package-and-pin-cannot-run-an-installed-spirit-plan.md, Implementation Notes and Design Notes (`anchored_pin`, launch gate 2)
- sibling — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-every-http-request-the-host-makes-goes-through-one-policed-factory-plan.md, Implementation Notes (Ollama default, `OLLAMA_DEFAULT`)

## Notes

- Risk high: a wrong gate order or a second implementation makes `validate --host` accept what boot refuses, which is the claim this story closes; compile-at-boot also changes when a broken component is refused. One check beyond the criteria: install the release-profile `maos`, `maos-spirit` and runner in one directory and, for an accepted, an unanchored and a compile-failing package, compare `maos-spirit validate --host` with `maos serve --config` on the same Host file at the process boundary.
- OKR-1 / INV-7: closes hole 5 (validation guarantees launch); moves INV-5 and INV-6.
- Reading (not open): C-8's table, `contract.yaml:304` and the entry's verify line have this story build `claim.hole5.launch_parity`, so the hole-5 flip and the leg land together.
- Reading (not open): story 4 left `BudgetGate::standing` pure and `admission::gate_budget` journaling; story 6 left `anchored_pin` pure and `check_pin` journaling and named this story's gate 2 (`installed_spirits.rs:315,333`; 35.6 plan Design Notes).
- Reading (not open): story 4's AC6 (installed boot refuses an unbudgeted Spirit) had no installed-package integration test (35.4 plan Implementation Notes); criterion 18's "unbudgeted with refusal on" case is that witness.
- kloc forecast (method: read the touched files; production code, ungated, printed by `kloc-check`): `maos-bin` +750 to +1,100 (`launch_preflight.rs` 350 to 500; `preflight` verb, arguments and JSON 120 to 180; catalog and registration builder out of `main.rs` about +40 net; `installed_spirits.rs` −20 to +60; pure gate splits in `admission.rs` +30 to +60; hold, yank and CRL readers +60 to +110; hole-5 leg +120 to +180); `maos-wasm-host` +30 to +60 (`compile_check`, shared engine configuration; `runner.rs` about −10); `maos-spirit-cli` +80 to +130; `maos-registry` +30 to +60 (scratch install entry); `maos-domain` 0 to +25; `maos-kernel-core` 0. Tests +800 to +1,200 in `maos-bin` and `maos-spirit-cli`. HEAD: `maos-bin` 75,653, `maos-wasm-host` 3,405, `maos-spirit-cli` 1,048, `maos-registry` 6,843.

### Open choices (D-rows; the operator rules, none is decided here)

| D-row | Question | Options | Recommendation | Evidence |
|---|---|---|---|---|
| D-35.7-01 | How does installed boot run the list without evaluating gates 4 to 10 twice? | **A** boot evaluates the whole list, journals the result, then loads through an `admit_inner` entry that skips the gates the list already ran. **B** boot runs gates 1-3 itself, `admit_inner` runs 4-10 and then the yank and compile gates before `load_obj`. **C** boot evaluates the list, then calls `load_admit_start` unchanged (gates 4-10 run twice). | A | `admit_inner` journals inside its gates (`admission.rs:1663-1711`); under C the second pass writes the warn row and provenance row and can disagree if state moves; under B the first refusal of a pin-plus-compile failure is found in a different place than preflight finds it. |
| D-35.7-02 | Boot steps between `gate_manifest` and admission are not in C-7's list (name check, held component, `LaunchArtifact::from_verified`, `manifest_launch_held`, `prepare_spawned`). | **A** a "launch artifact" gate after `gate_manifest` for the steps that need no runtime; `resolve_launch` and `prepare_spawned` stay boot-only and go into row 35-7.a. **B** all of them outside parity, named in 35-7.a. **C** all of them gates, preflight resolving the launch plan against the Host's WASM host configuration. | A | `installed_spirits.rs:100-143`; `spirit_session.rs:1143-1158` (`resolve_launch`); `prepare_spawned` needs the live supervisor. |
| D-35.7-03 | Which consent-recipient rule do boot and preflight share? | **A** boot's rule at HEAD: loaded, declared in the cast or topology, or any installed package (failing or not). **B** C-7's rule: only members accepted or held earlier in boot order, plus declared manifest ids; boot changes with it. | A | `admission.rs:604-612`; C-7 and `contract.yaml` `cast_order` assume a scheduler-only rule. Parity holds under either; B changes a 22-9 behaviour and refuses senders whose recipient failed. |
| D-35.7-04 | A CRL already in the CRL directory may not refuse an installed Spirit at boot: the revocation poller starts after installed boot and an applied CRL is not persisted. | **A** boot applies the CRL directory's lists before installed boot; preflight reads the same directory. **B** "revoked" stays outside parity and goes into 35-7.a; preflight reports only a recorded auto-revoke. **C** preflight reads the CRL directory, boot unchanged. | A | [INFERENCE: source order, not run] `main.rs:5396` (installed boot) before `:11429` (poller spawn); `applier.rs:73` (`apply_crl` writes no file); C-7 gate 11 and the corpus case "revoked". C breaks parity. |
| D-35.7-05 | Where do boot and preflight read a recorded yank outcome? | **A** the `registry-yank-policy` rows the yank runtime writes before the effect, through a read-only log. **B** a new durable outcome file beside `quarantine/holds.json`, written by the yank runtime before the effect. **C** the registry's yank list plus the current `MAOS_YANK_POLICY` (derived, not recorded). | A | `yank_policy.rs:81-92` ("this durable record precedes the effect"); `transparency_log.rs:944` (`open_read_only`); holds already persist (`quarantine.rs:44-60`). B adds a data file the design does not list; C judges a yank the Host never applied. |
| D-35.7-06 | Which warnings does the disposition carry? | **A** `yanked` and `unbudgeted` (a subject with no entry under `warn`). **B** `yanked` only, as C-7 writes it. | A | Boot already writes one row and one stderr line for an unbudgeted start (`budget_gate.rs:151`; 35.4 D6 A); parity compares warnings; `contract.yaml` `upgrade_mode.reports.budget_standing` treats it as a warning. |
| D-35.7-07 | Codes for what the list adds (compile refusal, revoked identity, a gate that cannot evaluate, the hold). | **A** one new family `launch_` with `launch_compile_failed`, `launch_revoked`, `launch_gate_unavailable` and hold code `launch_held`, listed in the `launch_preflight` row with a `[[family]]`. **B** reuse `load_refused` for revoked, add `component_compile_failed` only, no family. | A | Revoked is `load_refused` today (`scheduler_loop.rs:292-298`, `admission.rs:429`); a family lets `check-failure-modes` find an unmarked site (`failure-modes.toml:193-214`). Existing gate codes do not change. |
| D-35.7-08 | How is boot's per-member disposition observed? | **A** in process only (`InstalledSpirits` keeps each member's disposition). **B** one log row per installed member, `launch.<name>:<outcome>` with code and warnings. **C** both. | C | Boot keeps only `refusal_code` and `loaded` (`installed_spirits.rs:30-33,228-230`); the parity corpus boots real processes (`installed_shell_20_9.rs:213`), so the binary's own record is what can diverge. |
| D-35.7-09 | How does preflight know which providers boot registers? | **A** one library builder used by `serve` and preflight builds the catalog and constructs the drivers as boot does (no request is sent), so `registered` comes from one code path. **B** the builder decides `registered` from configuration and key presence without constructing drivers. **C** preflight treats every hosted provider as registered. | A | `main.rs:4612-4740,4880-4882`; `check_provider_pins` refuses an unregistered provider (`admission.rs:1365-1370`). B is a second rule; C breaks the unpinned-provider case. |
| D-35.7-10 | Where does the compile check run? | **A** in the process that evaluates (the `maos` daemon at boot, `maos preflight`), with the runner's engine configuration and timeout. **B** in a short-lived runner child under the same T2 sandbox (`maos-wasm-runner` in a compile-only mode), the verdict returned. **C** A for preflight; boot takes the runner's own compile result before it reports the member. | B | Untrusted bytes are compiled today only inside the T2 runner (`runner.rs:412-455`, compile-bomb guard `:406-410`); A moves that into the daemon. Cost: one extra compile per member per boot in A and B (K6, `RELEASE-HOLDS.md:180`). C makes boot's disposition asynchronous. |
| D-35.7-11 | What file does `--package` take, and how does an author make one? | **A** a `SignedPackage` JSON (what `maos-spirit vet issue --package` reads); `maos-spirit publish --dry-run --output <file>` writes it. **B** the FR60 offline bundle `.tar` (`maosctl import --offline`). **C** both. | A | `crates/maos-spirit-cli/src/vet.rs:23-24,49`; `publish.rs:76-87` (dry run prints a summary only); `import.rs:1-10`; registry storage keeps `signed_package.json` (`storage.rs:9-21`). |
| D-35.7-12 | `--installed <name>` names an installed Spirit that is not in the cast. | **A** evaluate it last, as a `--package` outside the cast is. **B** refuse the request with a typed usage error. | A | ADR-071 §2: installed Spirits outside the file do not boot (`ADR-071:27-34`); C-7 evaluates an out-of-cast `--package` last. |
| D-35.7-13 | Exit codes of `maos preflight` (and so of `validate --host`). | **A** 0 accepted, 1 held or refused, 2 input unreadable (validate's codes). **B** 0 accepted or held, 1 refused, 2 unreadable. **C** 0 accepted, 1 refused, 2 unreadable, 3 held. | A | `validate.rs:1-3` (0, 1, 2); a held Spirit is loaded fenced and does not act. |
| D-35.7-14 | How does `maos-spirit` find `maos`? | **A** the sibling of its own executable only. **B** `MAOS_BIN_PATH`, then the sibling, then `PATH` (maosctl's rule). **C** `MAOS_BIN_PATH`, then the sibling, never `PATH`. | C | "From the same installation" (C-7); `subcommands.rs:3231-3249`; `MAOS_BIN_PATH` is registered harness-only (`env_contract.rs:1124-1128`); `PATH` can find another version. |
| D-35.7-15 | Which refusal cases does the corpus hold? | **A** one per gate that can refuse (all twelve, plus the launch-artifact gate of D-35.7-02). **B** the eight C-7 names. | A | The entry's verify says "one refusal per gate"; AD-23: "a new launch gate ... gets a parity corpus case"; C-7's eight leave out envelope, `gate_manifest`, skills, consent and promotion bus. |
| D-35.7-16 | What does `claim.hole5.launch_parity` compare, and in which builds? | **A** the list against installed boot's admission over an in-process scratch kernel and scratch registry root, in every build shape (a shape that cannot sign or compile judges the pure rule on a refused fixture, as hole 4 does). **B** only that boot's entry calls the list (structural). **C** `Unavailable` (SKIPPED) outside `network` with `wasm-host`. | A | 35.6 review finding 1 patched hole 4 to run in every shape (`verify_exercises.rs:2108-2145`); C-8 "re-derives its witness ... through the production builders"; B re-derives nothing. |
| D-35.7-17 | Where does the ledger record K5's closing and what stays? | **A** a "Lifted by 35.7" note for K5 in the Epic 35 section, a new row 35-7.a, and 35-6.a's successor cell changed to say 35.7 made the pin a preflight gate and paths outside installed boot stay unscheduled. **B** A without touching 35-6.a. **C** rewrite K5 in place. | A | 35.6 precedent (`RELEASE-HOLDS.md:493-497`); 35-6.a's successor names "Story 35.7 ... for the pin gate" (`:503`), which this story delivers as a gate, not as anchoring other paths. |
| D-35.7-18 | Which cast members does `maos preflight` report? | **A** installed members and the `--package` only; manifest members count as declared recipients. **B** every member, manifest members through `admit_inner`'s gates. | A | Gates 1-2 apply to signed packages only; `contract.yaml` `upgrade_mode.reports.cast` says installed members; manifest ids are declared before installed boot (`main.rs:5305-5310`). |
| D-35.7-19 | Which decision record carries AD-23? | **A** a new ADR-076 ("Validation and launch run one gate list") plus the ADR-071 amendment for the Host-file reader. **B** the ADR-071 amendment only. | A | A new verb and the `validate` contract change the public CLI that E38 and E41 extend (`contract.yaml` consumers); ADR-071 is scoped to the Host file. 35.6 recorded its epic-local AD-22 in ADR-071 only (precedent for B). |
| D-35.7-20 | Shape of the `maos preflight` JSON (the design defers fields beyond the four). | **A** one document, schema `maos.preflight.v1`: the Host file path and `members` in boot order, each `{name, version, outcome, code, warnings, failures: [{gate, code}]}`, the requested member marked. **B** only the requested member's disposition. | A | Story 8 reports every member (`contract.yaml` `upgrade_mode.reports.cast`); the cast-order case needs the earlier members; arch "Deferred to bmad-build". |

No kernel D-row: the forecast is 0 and HEAD sits at 22,948 tokei, below the 23,000 alarm.

### Cites that drifted (design read at `35a799a9`; re-measured at HEAD `5d73ac40`; the arch doc is not edited by this story)

| Cite in the design | Now |
|---|---|
| `main.rs:5347` (installed boot) | `InstalledSpirits::boot` call `:5396`; Host refusal `:5438-5440` |
| `installed_spirits.rs:96-152` | `boot` `:43-226`; verify `:58-82`; pin `:88`; `gate_manifest` `:98`; name check `:100`; launch artifact `:120-143`; `load_admit_start` `:146` |
| `install.rs:467-526` (`verify_installed_launch`) | `:473-488`, inner `:490-534` |
| `admission.rs:1267-1378`, `:1618` (provider pins) | `check_pins` `:1315`, `check_gated_pins` `:1327`, `check_provider_pins` `:1359`, call `:1664` |
| `admission.rs:1617-1658` (early gates to provenance) | early gates `:1663-1679`; migrator `:1686`; provenance `:1694-1703`; budget `:1706`; `load_obj` `:1717` |
| `admission.rs:1620-1624` (recipients through the scheduler) | `:1666-1668` through `host_knows` `:604-612` |
| `admission.rs:1703-1705` (hold re-applied after load) | `:1757-1759` |
| `yank.rs:47-76` | `YankPolicy` `:47`, `YankPolicyOutcome` `:67`, `outcome` `:73` |
| `yank_policy.rs:77-122` (quarantine hold) | `policy_request` `:71-138`, hold `:103-128` |
| `runner.rs:412-458,573-592` | `COMPILE_TIMEOUT` `:410`; engine configuration `:442-453`; `compile_with_timeout` `:573-594`; `incompatible_spirit_import` `:598` |
| `main.rs:20322-20364` (boot catalog) | `configured_provider_catalog` `:20417-20442`; call `:4604`; `registered` `:4880-4882` |
| `crates/maos-spirit-cli/src/validate.rs:1-105` | `:1-107` |
| `crates/maos-registry/src/validate.rs:65-112` | `:64-111` |
| `validate_parity_22_7.rs:190-225` | `:174-214`, `:216-223` |
| `verify_exercises.rs:35-44`, producer `fn(&Path)` | `Spec` `:38-47`, producer `fn(&Path, &EffectiveSettings)`; `SPECS: [Spec; 14]` `:50` |
| contention sizes `main.rs` 20,517, `admission.rs` 2,071, `verify_exercises.rs` 2,039 | 20,589, 2,125, 2,307 |
| `contract.yaml` `budget_standing(subject)` | `BudgetGate::standing` (`budget_gate.rs:126`); journaling wrapper `admission::gate_budget` (`:1630`) |
| `RELEASE-HOLDS.md:179` (K5) | unchanged |

### Source observations

- Source conflict (code against design): C-7 says boot counts a recipient only once it is loaded; `host_knows` also counts any installed package and declared id (`admission.rs:604-612`). D-35.7-03.
- Source conflict (code against design): C-7's list leaves out the installed-boot steps between `gate_manifest` and admission (`installed_spirits.rs:100-143`). D-35.7-02.
- Source conflict (code against design): C-7 assumes recorded yank outcomes, holds and revocations can be read without the daemon. A `warn` outcome exists only as a log row (`yank_policy.rs:81-92`); `QuarantineGate::open` needs kernel handles (`quarantine.rs:62-67`); applied CRLs live in memory (`applier.rs:73`). D-35.7-04, D-35.7-05.
- Source conflict (code against design): C-7's `maos_wasm_host::compile_check` has no home today: the compile lives in the runner binary's `run` (`runner.rs:412-453`; `Cargo.toml` `[[bin]]`), and installed boot starts a component that later fails to compile (`installed_spirits.rs:186-202`). D-35.7-10.
- Source conflict (code against design): C-7's "the registry's own offline install" does not exist for a package file: `install::install` fetches over a registry client (`install.rs:47-176`), `install_package` is `pub(crate)` (`storage.rs:553`), and `maosctl import --offline` takes an FR60 tar. D-35.7-11.
- Source conflict (entry against design): the entry's verify says "one refusal per gate"; C-7's proof names eight. D-35.7-15.
- Source observation (built story against design): stories 4 and 6 resolve the budget gate and the pins file once in `main` before any store (`main.rs:2237`, `:2253`); no `HostConfig::check_*` exists for either, so preflight resolves them the same way after its own overlay.
- Source observation (built story against design): under `serve` one refused installed member refuses the whole Host (`host_config.rs:389-406`); C-7's per-member disposition is not observable at HEAD. D-35.7-08.
