---
id: 4
type: story
title: "A Spirit starts only with a budget, or with a logged warning in v1.2.0"
parent: epic-35-claims-that-hold
covers: [R3]
after: [1]
refined: true
hitl: false
risk: medium
---

# A Spirit starts only with a budget, or with a logged warning in v1.2.0

## Description

Every start path, CLI Workers keyed by class name before they load, checks the Spirit's budget entry: with the refusal switched on a Spirit without one is refused, under v1.2.0's default it starts with a warning row, and a zero budget refuses every paid router attempt. Story 5 holds Workers' spend at the proxy on top of this gate, and story 7's preflight calls it.

This story moves epic R3 and OKR-1 hole 3 (metering) without closing it: hole 3 closes in story 5, once Worker spend is held at the egress proxy and `claim.hole3.metering` re-derives it (epic Notes, OQ-4). It builds AD-19: one budget gate on every start path, keyed before load, a guard that follows the same switch, and a zero limit that refuses before any ledger access. It adds the Host key `budget_refusal`, the one setting whose absence means `warn` (epic C7, SQ-4), and opens the claim-boundary hold row for that default (epic R7, C3).

## Requirements

Each criterion names the code it changes or relies on, re-measured at `97de5f06`. A criterion marked with a D-row follows the recommended option of that row until the operator rules (see Notes).

1. **The switch is a Host key** (R3; epic C7)
   **Given** a Host file with `budget_refusal = "refuse"` and `MAOS_BUDGET_REFUSAL` unset
   **When** `maos serve` boots
   **Then** the process resolves `MAOS_BUDGET_REFUSAL` to `refuse`
   **And** with the variable also set to `warn`, the variable wins
   Code: `crates/maos-bin/src/host_config.rs:76-129` (`HOST_SETTINGS`), `:202-222` (`HostSection`), `:531-583` (`setting`), `:440-457` (overlay and effective view).

2. **An invalid switch value refuses the boot** (R3; epic C2)
   **Given** `budget_refusal`, or `MAOS_BUDGET_REFUSAL`, set to a value other than `warn` or `refuse`, or to an empty string
   **When** `maos serve` boots
   **Then** it exits 78 with `host_config_setting` before any store opens
   **And** under `maos run` the same environment value refuses the run before any Spirit starts
   Code: `host_config.rs:656-703` (`validate_setting`), `crates/maos-bin/src/main.rs:15325-15347` (`boot_host_config`, beside `check_budget_policy`), `main.rs:2600` (policy read at boot); empty-value precedent `crates/maos-bin/src/budget_policy.rs:208-209`.

3. **`warn` is the declared absent class, and only for this key** (R3; epic C7; AD-17)
   **Given** the Host setting list
   **When** its unit tests run
   **Then** `budget_refusal` is declared with absent class `warn`, and the existing test that forbids any other `warn` key passes
   **And** a test pins `warn` as the v1.2.0 default, so the release after v1.2.0 changes that test deliberately
   Code: `host_config.rs:757-783` (`EXPECTED`), `:794-823`.

4. **Refusal on: an unbudgeted topology or cast Spirit does not start** (R3; AD-19)
   **Given** `budget_refusal = "refuse"`, a budget policy, and a topology or Host-file cast member with no policy entry
   **When** the cast boots
   **Then** that Spirit is refused `budget_absent` before a pid is allocated
   **And** the existing rejection row is written for it
   Code: `crates/maos-bin/src/admission.rs:1608-1664` (`admit_inner`, before `load_obj` at `:1664`), `:881-897` (`emit_structural_rejection`); caller `main.rs:7376-7377`. Position in `admit_inner`: D3.

5. **Refusal on: `maos run` does not start an unbudgeted Spirit** (R3; AD-19)
   **Given** the refusal on and a native or WASM manifest whose Spirit has no policy entry
   **When** `maos run` starts it
   **Then** it is refused `budget_absent` and no pid is allocated
   Code: caller `main.rs:8300-8301` through `admit_inner`.

6. **Refusal on: installed boot does not start an unbudgeted Spirit** (R3; AD-19)
   **Given** the refusal on and an installed cast member with no policy entry
   **When** `maos serve` boots
   **Then** the installed Spirit is refused `budget_absent`
   **And** the Host's boot refusal names `budget_absent` as that member's code
   Code: `crates/maos-bin/src/installed_spirits.rs:145`, `main.rs:5381-5384`, `main.rs:5421-5424` (exit 78 with the member's code), `host_config.rs:378-394` (`installed_refusal`).

7. **Refusal on: an unbudgeted CLI Worker is refused before it is bound** (R3; AD-19; SQ-5)
   **Given** the refusal on and a schema-2 Worker manifest whose `[cli_wrapper] class_name` has no policy entry
   **When** any Worker start path runs it
   **Then** it is refused `budget_absent` before `supervision.bind`
   **And** no Spirit control block, `lifecycle.load` row or child process exists for it
   **And** the refusal is recorded as D5 rules
   Code: `crates/maos-bin/src/worker_spawn.rs:1038` (`run_cli_wrapper_manifest`), `:1071` (identity read), `:1410` (`bind`); callers `main.rs:6925`, `:6990`, `:7753`, `crates/maos-bin/src/delegation.rs:1084`.

8. **A Worker's subject is its class name, not its launch order** (R3; AD-19)
   **Given** the refusal on and two schema-2 Workers with different `class_name`s, only one of them with a policy entry
   **When** they start in one order, and again in the reversed order
   **Then** in both orders the budgeted Worker starts and the other is refused
   Code: `worker_spawn.rs:1071`; the ordinal id is assigned later inside `bind` (`crates/maos-bin/src/supervision.rs:2300-2342`).

9. **A schema-1 Worker is unbudgeted** (R3; contract `budget.subject`)
   **Given** a schema-1 Worker manifest (no `class_name`)
   **When** it starts with the refusal on, and again with `warn`
   **Then** it is refused `budget_absent` with the refusal on
   **And** it starts with one warning row under `warn`, naming the subject D10 rules
   Code: `crates/maos-manifest/src/manifest.rs:5142-5157` (`take_worker_identity`: `None` below schema 2).

10. **The manifest `[budget]` section is not a money budget** (R3; contract `budget.never_reads`)
    **Given** the refusal on and a manifest with a `[budget]` section and no policy entry
    **When** it starts
    **Then** it is refused `budget_absent`
    Code: `crates/maos-manifest/src/manifest.rs:1172-1203` (`Budget`: context window and time caps).

11. **`maos shell`'s Spirit passes the same gate** (R3; AD-5 "every start path"; D2)
    **Given** the refusal on and no policy entry for `hello-spirit`
    **When** `maos shell` starts
    **Then** `hello-spirit` is refused `budget_absent` before the scheduler loads it
    Code: `main.rs:5524-5532` (loaded straight into the scheduler, outside `admit_inner`).

12. **Refusal on with no policy file** (R3; epic C2; D1)
    **Given** `budget_refusal = "refuse"` and no budget policy file (key and variable both absent)
    **When** `maos serve` boots, or `maos run` starts
    **Then** it refuses with a typed code naming the missing policy before any store opens (`host_config_setting`, exit 78, under `serve`)
    Code: `main.rs:2600`, `:2775-2786` (no `BudgetControl` without a policy), `host_config.rs:343-347`.

13. **Default `warn`: an unbudgeted Spirit starts with one warning row** (R3; SQ-4)
    **Given** `budget_refusal` absent and a Spirit with no policy entry, on each start path of criteria 4 to 7 and 11
    **When** it starts
    **Then** it runs
    **And** exactly one log row `budget.<subject>:unbudgeted` is written for that start, carrying ids only (INV-11), in the frame kind D6 rules
    **And** exactly one stderr line names the subject and the `budget_refusal` switch
    Code: row pattern `crates/maos-bin/src/directed_task.rs:1300-1309` (`task.<id>:<outcome>`); `admission.rs:1608`, `worker_spawn.rs:1038`.

14. **Default `warn` with no policy file keeps today's runtime** (R3; SQ-4)
    **Given** no budget policy and `budget_refusal` absent
    **When** the Host boots its cast
    **Then** every Spirit starts with its warning row
    **And** no budget controller exists and every provider call is forwarded as today
    Code: `main.rs:2775-2786`, `:4873-4877`.

15. **A Spirit with an entry starts without a warning** (R3)
    **Given** a policy entry for the Spirit, with any limit including zero
    **When** it starts under either switch value
    **Then** it runs and no `unbudgeted` row or stderr line is written for it

16. **The router guard follows the switch** (R3; AD-19)
    **Given** a budget policy and a running Spirit with no entry
    **When** it makes a router attempt
    **Then** under `refuse` the attempt is refused `budget_absent` before anything is reserved
    **And** under `warn` the attempt is forwarded unmetered, as today
    Code: `crates/maos-bin/src/budget_control.rs:283-285` (unbudgeted branch of `resolve`), `:631-634` (`GuardedProvider::complete`).

17. **The policy accepts a zero limit** (R3; AD-19; contract `budget.policy_changes`)
    **Given** a policy whose budget entry has `limit_micro_usd = 0`
    **When** it is parsed
    **Then** it is accepted; a limit above the existing maximum is still refused
    Code: `budget_policy.rs:173-175`; the existing assertion `crates/maos-bin/tests/budget_pricing_24_6.rs:52` (zero rejected) changes with it.

18. **A zero budget refuses every router attempt before the ledger** (R3; AD-19)
    **Given** a Spirit whose configured limit is zero
    **When** it makes a router attempt
    **Then** the attempt is refused `budget_zero`
    **And** no `budget_reserve` or `budget_attempt` row and no `budget_limit` window row is written
    Code: `budget_control.rs:265-305` (`resolve`), `:355-400` (`reserve`, seeding at `:383-385`); `crates/maos-iac/src/adapter/transparency_log/budget_ledger.rs:115-139` (`budget_limit` seeds with `INSERT OR IGNORE`).

19. **A zero subject is never seeded or ticked** (R3; AD-19)
    **Given** a policy with a zero-limit subject
    **When** reconciliation ticks run, and when an override is attempted for that subject
    **Then** no `budget_limit` row and no halt episode exists for it
    Code: `budget_control.rs:458-462` (`tick`), `:467-537` (`reconcile_locked`, seeding at `:491`), `:579-619` (`override_limit`, reconcile at `:608-614`).

20. **Limit edits take effect at the next boot, under the ledger's window rule** (R3; contract `same_window_reactivation`)
    **Given** policy edits between restarts within one UTC month
    **When** the Host restarts after each edit
    **Then** positive then zero refuses `budget_zero` despite the seeded window
    **And** zero then positive admits
    **And** positive, then zero, then a different positive resumes under the first recorded limit and spend
    Code: `budget_ledger.rs:115-139`.

21. **The failure-mode row records the switch** (R6; epic C2; AD-16)
    **Given** the tree at the end of this story
    **When** `cargo xtask check-failure-modes` runs
    **Then** it passes with the `budget_spend_guard` row carrying `switch = { key = "budget_refusal", absent = "warn", ruling = … }`, a row-level `ruling` (operator SQ-4, 2026-12-18), codes `budget_absent` and `budget_zero`, and this story's tests
    **And** the row stays `open_hole = 3` and hole 3 stays `open`
    **And** `budget_refusal` is in the `budget_` family's `ignore` list (a Host key, not a code)
    **And** one real-tree plant, a `"budget_absent"` literal in a file without the row's marker, fails the check (proof contract)
    Code: `docs/controls/failure-modes.toml:37-65` (row), `:120-126` (hole 3), `:168-171` (family); check rules `xtask/src/check_failure_modes.rs:458-530`.

22. **The warn default is a recorded claim boundary** (R7; epic C3)
    **Given** the tree at the end of this story
    **When** an operator reads `RELEASE-HOLDS.md`
    **Then** a row placed and numbered as D7 rules says a v1.2.0 Host with the default `warn` may run unbudgeted Spirits, each logged, and that hole 3 is not closed by this story
    **And** that row id is in the `holds` of the `budget_spend_guard` row and of hole 3
    Code: `RELEASE-HOLDS.md:207-213` (section format), `:479` (last section); no Epic 35 section exists.

23. **The new name, key and rules are registered and recorded** (R3; epic C7)
    **Given** `MAOS_BUDGET_REFUSAL` and the `budget_refusal` key
    **When** `cargo xtask check-env-contract` runs
    **Then** it passes with `MAOS_BUDGET_REFUSAL` registered as user-facing
    **And** ADR-071 carries an amendment for `budget_refusal`, and the AD-5 decision record lands as D8 rules
    **And** the run guide's Host-key table lists `budget_refusal` with its values, its `warn` absent class and the release after v1.2.0 refusing by default
    Code: `crates/maos-bin/src/env_contract.rs:969-973` (beside `MAOS_BUDGET_POLICY_FILE`), `docs/adr/ADR-071-host-configuration-file.md:147` (35.1 amendment), `docs/maos.dev/run-maos.md:443`, `:457-459`.

24. **The kernel does not grow** (epic C5; INV-9)
    **Given** the tree at the end of this story
    **When** `check-kernel-baseline --json` and `kloc-check --json` run
    **Then** no file under `crates/maos-kernel-core` has changed and its tokei count equals the baseline (22,948 at `97de5f06`)

## Constraints

- `budget_standing(subject)` is a side-effect-free function over the loaded policy (or none) and the switch, returning `Budgeted`, `Unbudgeted` or `Refused`; callers write rows and lines. Story 7's preflight calls it unchanged (contract `launch_preflight.gates_in_order`, `upgrade_mode.reports.budget_standing`).
- The guard and the start gate read the same switch value, resolved once per boot; a policy or switch change takes effect at the next boot (AD-19).
- Codes are `budget_absent` and `budget_zero` exactly; refusals carry ids and codes, never payload (INV-11).
- Shared files (`main.rs`, `host_config.rs`, `admission.rs`, ADR-071, `failure-modes.toml`, `RELEASE-HOLDS.md`) take additions only, in this story's own functions, keys and rows (epic Notes, RSK-5); stories 6 and 7 also edit `admission.rs`.
- Kernel forecast 0 tokei (C5). Method: read the touched files. Every change is in `crates/maos-bin` (`host_config.rs`, `budget_policy.rs`, `budget_control.rs`, `admission.rs`, `worker_spawn.rs`, `delegation.rs`, `main.rs`, `env_contract.rs`), its tests, `docs/` and `RELEASE-HOLDS.md`; the transparency-log writer is in `maos-iac` (`crates/maos-iac/src/adapter/transparency_log.rs:1415-1470`), and the kernel `cli_wrapper` functions and `PolicyTable` are called unchanged. Landing measures with `check-kernel-baseline --json` and `kloc-check --json`; if the measured delta is not zero, the same commit re-pins with `scripts/repin.py` and writes the `kloc.toml` HISTORY row.

## Boundaries

- Must not change: Worker egress metering or the proxy; `WorkerMeter`, `BeginOutcome`, `reserve_egress`, price-row `max_output_tokens` and the Worker zero-budget refusal are story 5 (`crates/maos-bin/src/egress_usage.rs:11-12` stays true until then).
- Must not change: hole 3's status or `claim.hole3.metering`; story 5 closes hole 3 and adds the leg.
- Must not change: what a budgeted Spirit's attempts cost, reserve or settle; the window, halt, override and tick rules for non-zero subjects.
- Must not change: the budget policy's file protection, its `version` (stays 1) or `MAOS_BUDGET_POLICY_FILE`'s meaning.
- Must not change: `maos run` reading no Host file; it reaches the switch through `MAOS_BUDGET_REFUSAL`.
- Touch point: story 7 calls `budget_standing` from `launch_preflight` and reports unbudgeted subjects as warnings; owner: story 7.
- Touch point: the release after v1.2.0 flips the absent class to `closed` and its pinned-default test; owner: the operator's release process.
- Touch point: E38 starts foreign agents and WASM model imports through the same gate; E44 writes entries and the switch.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/epic-35-claims-that-hold.md, sections Requirements (R3, R7), Constraints (C2, C3, C5, C7), Notes (SQ-4, SQ-5, zero-budget decision)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-4--budget-precondition-warning-zero-budget-and-worker-enforcement-area-a2-hole-3 (AD-19)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-2--host-configuration-shape-area-a0-lands-the-shape-each-area-adds-its-keys (AD-17, `budget_refusal`)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md#c-7--shared-launch-preflight-area-a4-hole-5 (gate order)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml (budget.subject, budget.standing, budget.outcomes, budget.zero, budget.policy_changes, host_configuration.keys)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-5, AD-15)
- architecture — docs/adr/ADR-071-host-configuration-file.md
- architecture — docs/adr/ADR-046-cost-attribution-and-reconciliation.md, section Amendment — Story 24.6
- architecture — docs/testing/proof-contract.md
- prior story — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/tickets/story-every-control-declares-how-it-fails-and-the-host-has-one-set-plan.md (Implementation Notes: what 35.1 landed)

## Notes

- Risk medium: a wrong gate placement leaves a start path unmetered or refuses the whole first-party cast; the default `warn` keeps v1.2.0 Hosts running either way.
- OKR-1 / INV-7: moves hole 3 (metering) and INV-5; closes no hole.
- Proof: at most one plant per criterion; the real-tree plant at close is criterion 21's.
- Forecast, non-kernel (method: read the touched files): `maos-bin` production +140 to +220 code lines (gate and switch about 60, admission and Worker gates about 60, guard and zero rules about 15, Host key about 12, boot wiring about 30); tests +500 to +650 (one new integration file for criteria 4 to 20, unit tests, `host_config_22_1.rs`, and 19 test constructors of `AdmissionDeps` if D4 rules A). Kernel: 0 (22,948 tokei at `97de5f06`; alarm 23,000; envelope 24,000; `check-kernel-baseline` passed with 29,349 pinned lines).
- Existing tests this story changes on purpose: `crates/maos-bin/tests/budget_pricing_24_6.rs:52` (zero limit now accepted); `host_config.rs:757-783` (`EXPECTED` gains `budget_refusal`).

### Decision rows (operator rules; none decided here)

| # | Open choice | Options | Recommendation | Evidence |
|---|---|---|---|---|
| D1 | `budget_refusal = "refuse"` with no budget policy file | A: boot refuses with a typed code (`host_config_setting`, 78, under `serve`) before any store opens. B: boot proceeds; every Spirit is refused `budget_absent` at its start. C: B plus one boot stderr line. | A | No `BudgetControl` exists without a policy (`main.rs:2775-2786`), so under B the guard's switch branch (`budget_control.rs:283-285`) never runs and any path outside the start gates (D2) reaches the router unmetered; A keeps `refuse` meaning a controller is present. The contract table (`budget.outcomes`) does not cover this case. |
| D2 | Start paths outside `admit_inner` and `run_cli_wrapper_manifest` | A: gate `maos shell`'s `hello-spirit` (`main.rs:5524-5532`); record the harness-only `MAOS_ONE_SHOT` arm (`main.rs:11200-11234`, registered `HarnessOnly`) and the daemon control identity's policy bootstrap (`main.rs:14419-14460`, called at `:14520`; no scheduler load) as not Spirit starts. B: gate all three. C: gate none; add them to the hold row. | A | AD-5 says every start path; the shell loads a router-using Spirit straight into the scheduler. With D1 A the guard still refuses the other two's unbudgeted router attempts under `refuse`. |
| D3 | Where `budget_standing` runs in `admit_inner` | A: after model provenance (`admission.rs:1649-1658`), before the manifest declaration event (`:1659`) and `load_obj` (`:1664`). B: inside the early-gates closure (`:1617-1634`), as C-4's "early gate" wording reads. | A | C-7's `gates_in_order` puts `budget_standing` after `model_provenance`; story 7's parity compares the first refusal code, so A keeps preflight and boot in one order. Both are before a pid exists. |
| D4 | How `admit_inner` receives the policy and switch | A: a required (non-`Option`) field on `AdmissionDeps` (`admission.rs:1435-1451`); 6 constructors in `main.rs`, 19 in tests. B: an `Option` field whose `None` skips the gate. C: a process-wide value set once at boot. | A | B leaves a production caller able to skip the gate; C hides the dependency from the 25 constructors and from story 7's preflight. |
| D5 | How a refused CLI Worker is recorded | A: a vetter-key rejection row keyed by `class_name`/`class_version` (`emit_vetter_key_event`, `admission.rs:69-117`) plus a `WorkerFailureReason` with public code `budget_absent` (`worker_spawn.rs:83-107`). B: `WorkerFailureReason` and the error line only. C: a `budget.<subject>:refused` row beside the warn row. | A | The "existing structural-rejection path" C-4 names writes nothing for a `[cli_wrapper]` manifest: `manifest_identity` needs `[class]` (`admission.rs:857-870`), so `emit_structural_rejection` (`:881-897`) is silent. A gives Workers the row every other refusal leaves. |
| D6 | Frame kind of the `budget.<subject>:unbudgeted` row | A: `TelemetryEvent` with that target and ids-only payload, as `task.<id>:<outcome>` (`directed_task.rs:1300-1309`). B: a vetter-key admission `GovernanceEvent` with an `unbudgeted` note. | A | The contract fixes the row name, not the kind; A matches the existing `<noun>.<id>:<outcome>` rows. |
| D7 | Placement and id of the new hold row | A: a new section "Claim boundaries — Epic 35 release (claims that hold)" after `:479`, Epic 23 table shape, row `35-4.a`. B: append to the Epic 23 section (`:207-213`). | A | The Epic 23 section is scoped to Epic 23 stories; its rows "carry the story key". Stories 3, 5, 6 and 9 edit or add rows too, so one Epic 35 section serves them. |
| D8 | Decision record for AD-5 | A: this story writes the next free ADR from ADR-074 for AD-5 (start precondition, warn release, zero budget); story 5 amends it with Worker enforcement. B: this story amends ADR-046's Story 24.6 section; story 5 writes the AD-5 ADR. C: both A and a one-line pointer in ADR-046. | C | Spine rule "One ADR per AD, numbered from ADR-074" (spine `:315`); no ADR above 073 exists (`docs/adr/`); ADR-046 `:122-140` scopes enforcement to budgeted Spirits, which `refuse` changes. Arch "Spine impact" leaves the number to landing. |
| D9 | One subject namespace for Spirit ids and Worker class names | A: one namespace: a policy entry budgets whichever Spirit id or Worker `class_name` carries it (contract as written). B: Worker entries take a prefix (`worker.<class_name>`; `.` is a legal id character, `budget_policy.rs:98-104`). | A | Contract `budget.subject` keys both in one `budgets` map; B changes the policy format E44 writes. A collision shares one budget; record it in the ADR. |
| D10 | Subject a schema-1 Worker's row and refusal name | A: the fixed subject `cli_wrapper.schema1`. B: the scheduler id `worker-N`, known only after `bind` (`worker_spawn.rs:1410`). C: the manifest's `[cli_wrapper] command`. | A | A schema-1 Worker has no stable identity (`manifest.rs:5150-5157`); B is not known before the gate and is a launch ordinal; C is a path, not an id (INV-11). |

No kernel D-row: the forecast is 0, under the 23,000 alarm.

### Cites corrected (epic design read at `35a799a9`, re-measured at `97de5f06`; the epic file and arch doc are not edited by this story)

| Arch or epic cite (OLD) | HEAD (NEW) | What |
|---|---|---|
| `budget_policy.rs:156` (arch C-4, epic Notes source conflict) | `budget_policy.rs:173-175` | zero-limit range check |
| `budget_policy.rs:172-205`, `:194` | `:190-226`, `:211` | `from_env`/`from_var`, protected read |
| `budget_control.rs:220-222` | `:283-285` | unbudgeted branch, now in `resolve` |
| `budget_control.rs:198-272` | `:230-400` | `admit`, `prepare`, `resolve`, `bound`, `reserve` |
| `budget_control.rs:277-312` | `:407-448` | `before_dispatch`, `settle`, `settle_usage` |
| `budget_control.rs:314-391` | `:458-537` | `tick`, `reconcile_locked` |
| `budget_control.rs:490-512` | `:631-634` | `GuardedProvider` forwards unmetered |
| `budget_control.rs:526-536` | `:708-719` | `guard_providers` |
| `budget_ledger.rs:110-137` | `:111-139` | `budget_limit` seeding |
| `main.rs:2575`, `:2750-2763` | `:2600`, `:2775-2786` | policy read, `BudgetControl::open` |
| `main.rs:4110-4135` | `:4133-4157` | resolver and tick |
| `main.rs:4846-4851` | `:4873-4877` | `guard_providers` call |
| `main.rs:5347` | `:5381-5384` | installed boot |
| `main.rs:7118-7127,7341-7361` | `:7153`, `:7376-7377` | topology gate and admission |
| `main.rs:7691-7722` | `:7720-7760` (call `:7753`) | standalone Worker fork |
| `main.rs:7835-7844,8263-8286` | `:7871`, `:8300-8301` | `maos run` native and WASM |
| `admission.rs:1607-1643`, `:1617-1633` | `:1608-1644`, early gates `:1617-1634` | `admit_inner` |
| `installed_spirits.rs:96-152` | `:97-150` (admission `:145`) | installed admission |
| `host_config.rs:53-68,125-155,334-344,437-441` | `:76-129`, `:202-222`, `:440-457`, `:662-667` | 35.1 reshaped the file |
| `worker_spawn.rs:1038-1161`, `:1071`, `:1410-1412`; `egress_usage.rs:11-12`; `manifest.rs:1175-1203` | unchanged | — |

### Source conflicts

- Source conflict: arch C-4 calls the start precondition "an early gate" of `admit_inner`; contract `launch_preflight.gates_in_order` places `budget_standing` after `model_provenance`. D3.
- Source conflict: arch C-4 logs a refusal "through the existing structural-rejection path", which is silent for `[cli_wrapper]` manifests (`admission.rs:857-897`). D5.
- Source conflict: AD-5 and C-4 list topology, `maos run`, installed, first-party and CLI Workers; `maos shell` loads `hello-spirit` outside all of them (`main.rs:5524-5532`). D2.
