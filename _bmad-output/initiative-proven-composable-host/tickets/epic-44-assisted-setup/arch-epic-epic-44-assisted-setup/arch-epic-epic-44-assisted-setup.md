---
title: "Assisted setup: technical design"
template: arch-epic
status: proposed
version: "1.1.0"
created: "2026-12-25"
revised: "2026-12-25"
code_revision: 0ebb5961
sources:
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/contract.yaml
---

# Assisted setup: technical design

Exact field lists, verbs, codes and tables are in [contract.yaml](contract.yaml); this document gives the reasons, the operator register and the witnesses. Spine AD-3, AD-5, AD-11, AD-12 and AD-15 bind, and the spine's AI boundary row for the setup agent ("the pass or fail of the environment is a deterministic check, not the agent's report"). Code was read in the main-line tree at `0ebb5961` on 2026-12-25 by inspection only: nothing was built, run or timed. E36 facts come from `/mnt/build/wt/36.6`, E43 facts from `/mnt/build/wt/e43` (read only).

## 0. Revision 1.1.0

An independent review (agent FableSkills, 12 findings) found that version 1.0.0 could not read `ready` on a clean default machine and that its one privileged command was approved by the assistant. Every finding is taken; where this version differs from 1.0.0 it says so here.

| Finding | Change in 1.1.0 |
|---|---|
| 1 `ready` unreachable | A per-profile required list (a binary constant) replaces "every `maos verify --offline` leg"; out-of-profile legs are printed, not judged; policy is provisioned by a Host key (OD-6 D); the E43 edge is declared (44.3 after 43.13). Section 6 S2 |
| 2 apply approval is the assistant's | No `--digest`, no `--plan`, no path or budget in the answers; apply re-plans itself, prints its own summary and reads the typed digest from `/dev/tty`; `sudo -k` first. S1, S3 |
| 3 privilege count | The set is declared in full (install, apply, `sudo -u maos` check) and the lint allows exactly it; tests run as a non-root user on a virtual machine. Section 5 |
| 4 check ignores the service's environment | Evaluated under the service identity over the unit's resolved environment; a second table classifies environment-only names. S1, S2 |
| 5 plain read of `host.toml` | Not closed by a check leg; recorded as an E35 hold outside the epic; whether the Host refuses is OD-7. Section 8 |
| 6 the agent controls the evidence | Frozen prompt list, harness-owned binary, installed-binary hashing, argv record, sudoers limited to the declared commands. S7 |
| 7 symlink and ownership gaps | Ancestor check before any write, descriptor-relative no-follow writes, no input path, no `maos init`, cleared environment. S3 |
| 8 check reads the receipt | Receipt-derived results are informational (`unattested`); binary authenticity moves to the harness and the package manager. S2 |
| 9 no cast manifests outside the container | The package ships them (44.6). S6 |
| 10 bootstrap root | The operator types the raw key (OD-4 D); the pre-baked tooling and the verifier's TLS root are stated. S6 |
| 11 secrets | `secret set` and `pin add` are not built; the live door leg is run by the operator or the harness. S4 withdrawn |
| 12 half-finished runs | Identical content means done; different content not in the receipt is foreign. `inference_mode` is written. S1, S3 |

Seven slices remain; 44.4 is withdrawn and its policy hand-off folds into 44.3.

## 1. What the code and the packages do today

| Surface | Today | What it forces |
|---|---|---|
| Release verb set | `maos` has a closed verb enum and one table: `init run shell audit traceback backup install purge eval workflow serve verify preflight` (`crates/maos-bin/src/verbs.rs:58-79`, rows `:92-170`). There is no `setup`. Both `main()`s dispatch from the table and the `--help` shape is a frozen contract (`verbs.rs:1-23`). | A setup verb is one new row and one new arm, and 44.1 must show the frozen help test still holds (unconfirmed). |
| First-time init | `maos init` creates the home at `0700`, its leaves, `config.toml`, and mints the operator door's `control.json`; it is idempotent (`crates/maos-shell/src/lib.rs:54-110`). The home is `MAOS_HOME`, else `$HOME/.maos` (`crates/maos-domain/src/operator_door.rs:60-75`). The packaged unit already runs `maos init --plain` as `ExecStartPre` with `StateDirectory=maos` and `MAOS_HOME=/var/lib/maos` (`packaging/systemd/maos.service`). | Apply does not run `maos init`: under `sudo` it would create root-owned leaves or use the wrong home. |
| Host file | One TOML file, `[host]` keys from `HOST_SETTINGS` (`crates/maos-bin/src/host_config.rs:85`), each with an absent class `Closed`, `Default(..)` or `Warn` (`:73-80`); `deny_unknown_fields`; read with a plain `read_to_string` (`:422`), not through a protection check. Effective settings are the process environment over the Host file (`:377-380`, `:634-654`); the loader also reads `$HOME/.config/maos/operator.toml` (`:381-383`). Some switches exist only as environment (`outbound_io.rs:295-361`, `MAOS_KMS_ALLOW_PRIVATE`, `MAOS_SIEM_ALLOW_PRIVATE`). | One place to configure (AD-15) means setup has two tables to classify (keys and environment names); a writer of the Host file can weaken every other control, which is an E35 hold and OD-7, not a check leg. |
| Installer-owned files | The budget policy file and the publisher pins file are read through the protected reader: every ancestor a real directory owned by root and not group or world writable, the file regular, single-link, owned by root, mode without group or world write (`operator_trust.rs:55-62`; `read_installer_file` `:714-735`; `installer_uid()` is 0 in a release build, the invoking uid only under `debug_assertions`, `:728-735`). | A release Host cannot be hardened by a user-owned install. Setup is a **system install with one privileged apply** on the package layout (`/etc/maos/host.toml`, the `maos` account, `MAOS_HOME=/var/lib/maos`). |
| Budget | `BudgetPolicy::parse` takes JSON `{version, delta_ms, max_admissions, max_outstanding, max_attempt_micro_usd, prices, budgets:[{spirit, limit_micro_usd}]}`; a limit of zero is accepted (`budget_policy.rs:100-191`; only `> MAX_LIMIT` refuses, `:188`). `BudgetGate::standing` is `Budgeted` for any entry, zero included, else `Refused` under `refuse` and `Unbudgeted` under `warn` (`budget_gate.rs:126-146`). `budget_refusal` absent means warn in v1.2.0 (`host_config.rs:138`). | Setup writes an explicit entry per cast Spirit at a fixed zero (OD-3) and `budget_refusal = "refuse"`. |
| Retention | The shortest honoured `audit_keep_days` is `KEEP_FLOOR_DAYS`: 90 on the main line (`crates/maos-iac/src/adapter/transparency_log/rotation.rs:26`) and 184 in the E36 worktree (`/mnt/build/wt/36.6/.../rotation.rs:25-28`, the operator's 2026-12-24 ruling). | A setup that copies either number is wrong in one of the two trees. The validator calls the constant. |
| Preflight | `maos preflight --config FILE [--installed N \| --package F \| --upgrade]` evaluates every cast member's launch gate list and, with `--upgrade`, reports `{section, subject, code, severity, fix}` findings; exit 0, 1, 2, 78; it writes nothing and opens no connection (`preflight_cmd.rs:1-56`, `upgrade_report.rs:1-30`). | The check's preflight leg is a call, not a copy. Findings already carry a fix line. |
| Existing self-check | `maos verify --offline` evaluates one inventory of legs to completion; a leg that cannot run is `SKIPPED` and fails the run unless its exact id is allowed; the report is signed by the local audit signer (`verify.rs:1-40`). On a clean machine `audit.bundle` skips when no export exists (`verify.rs:491-504`) and `corpus.enforcement` needs a T3 runtime, a signed lock and a trust anchor (`verify_corpus.rs:515-523`). | "Every leg passes" is unreachable by default. The check embeds `verify` but requires only the profile's legs and prints the rest. |
| Operator door policy | `MAOS_OPERATOR_POLICY_FILE` names a Cedar file; absent, the daemon serves reads and refuses every command `operator_unavailable` (`operator_wiring.rs:19-22,35,159-167`). No Host key names it and the unit sets none. E43 adds `maos policy approve` (E43.13), local and offline, run by the Host's OS user. | An environment with no policy is not ready, and an environment variable is not a way to provision it. OD-6 D adds a Host key. |
| Release verification | Five binaries, `SHA256SUMS` and `SHA256SUMS.sig` (Ed25519 over SHA256(SHA256SUMS)); `packaging/verify-release.py --pubkey` takes the raw 32-byte key as hex (`:74`, `:444`) from "the trusted release-key channel", which no document defines; it needs `python3-cryptography` (`:8-10`). The packages verify at build time and carry no install-time check (`docs/maos.dev/install.md` "Debian and RPM"). Release subjects are a closed list with classes `binary package script recipe`. | The bootstrap's trust root is a key the operator types (OD-4). The checkout and the library are preconditions, not on an empty machine. |
| Package contents | The deb ships five binaries, the unit, the sysusers file and an example (`packaging/deb/rules:21-31`); the cast manifests under `/usr/share/maos/spirits` exist in the container image only (`packaging/container/host.toml:2-13`). | 44.6 ships the two manifests in the package. |
| An agent-followed kit | `kit/spirit-author/` is a precedent: `AGENTS.md`, `RUN-PROMPT.md`, a `SKILL.md` in the Agent Skills format, and `host.toml.example`. | The setup skill lives in `kit/setup/` in the same shape. |
| Dependencies | `maos-bin` is `forbid(unsafe_code)` (`lib.rs:1`); `rustix` 1.1 with `fs`, `process` is already a unix dependency. | Descriptor-relative no-follow writes use `rustix` `fs`; a `/dev/tty` confirmation read uses `std::fs::File` and needs no echo control (the typed value is a digest, not a secret). No new crate. |

## 2. The bootstrap, and why the answer is a skill over a deterministic command (PRD OQ-1)

Before a Host exists there is nothing of MAOS to ask for help. Three shapes were weighed.

- **A skill alone.** Every safety property lives in prose a model reads; a model that "finishes the job" by relaxing a floor is the failure to prevent, and nothing deterministic would stop it.
- **A skill over a deterministic `maos setup`** (chosen). The agent asks the few questions, writes one answers file, shows the plan, runs unprivileged verbs and tells the operator the privileged command to run. Everything that decides is in the binary: the plan is a pure function, the writer is one privileged command the operator confirms, the check reads the real files. The worst the agent can produce is a refused plan or an environment whose check reads `not_ready`.
- **A MAOS-provided setup agent.** It needs a model and a network before a Host exists, so it recreates the chicken and egg. Rejected.

This is settled by design here (PRD OQ-1 is an architect matter), so it is not an operator question; the 1.0.0 register listed it as OD-1 and 1.1.0 withdraws the row. It also gives the "no network and no model" case: the same verbs run by hand.

What the agent adds is bounded: turning the operator's words into the closed answers document, reading `maos setup inspect` and the preflight `fix` lines back to them, choosing which proposal to show first. It never writes a file, never approves, never holds a secret.

## 3. Operator decisions

Six questions, OD-2 to OD-7. All six were decided by the operator on 2026-12-25 (OD-2 A, OD-3 A, OD-4 D, OD-5 changed from the recommendation, OD-6 D, OD-7 changed from the recommendation); the rulings are in the last column of each row and in the notes under the table.

| Id | Question | Options and consequences | Evidence | Recommendation | Waits |
|---|---|---|---|---|---|
| OD-2 | What are the "connection red tapes" (PRD OQ-2)? | A: the declarations and approvals the Host already requires for a connection to exist (an `outbound_private` element per local endpoint, a publisher pin per package, SSO and TLS for an off-host door), each named by the operator; the default environment has none and setup builds proposals only. B: also an organisation's own approvals (tickets, firewall requests, certificates), which MAOS cannot grant. C: only reachability checks. | `docs/maos.dev/run-maos.md`, E35 `outbound.declaration`, spine AD-3, AD-4; none of it is in the default environment | A; B stays a not-claimed line; C is a leg, not the meaning. **Decided by the operator, 2026-12-25: A.** | The skill's questions; the module proposals of 44.1 (released) |
| OD-3 | What default budget does setup write? | A: zero for every cast Spirit, a constant of the binary and not an answers field, until the operator adds a provider and states an amount by hand. B: a fixed small cap per Spirit. C: no default; setup stops and asks. | The default cast makes no paid call (`install.md:95`); zero is a budget (`budget_policy.rs:188`, `budget_gate.rs:126-146`) | A. **Decided by the operator, 2026-12-25: A.** | 44.1, 44.0 (released) |
| OD-4 | What is the trust root of the bootstrap? | A: the operator types a fingerprint and the skill compares it. B: the package manager is the root (the key arrives with the distribution). C: trust on first use. D: the operator types the 64-hex raw release key itself; the verifier takes it in that form, so no fingerprint comparison is needed. | `install.md:16-30`, `verify-release.py:74,:444` | D for the key route, B stated for the package route; C refused. **Decided by the operator, 2026-12-25: D.** | 44.6 (released) |
| OD-5 | How is OKR-8 read, and who pays and where is it run (PRD OQ-4)? | A: a scripted follower runs in CI on every release (free); the operator approves three real-agent runs on a virtual machine under a stated spend ceiling; Passable is three consecutive ready runs with zero manual steps and no command outside the declared list, Good a median of 30 minutes or less with none over 45, Excellent a median of 10 minutes or less; operator reading time is excluded and the agent name and version are named. B: one real-agent run. C: only the follower. | Spine AD-12 judges row, PRD OQ-5; `timed_run` in the contract; a virtual machine because systemd, sysusers and sudo are what is measured | A; C reads no OKR. **Decided by the operator, 2026-12-25, changed from the recommendation: no paid real-agent runs; OKR-8 is measured by the scripted follower only (option C).** What that shows and does not show, and which band may be claimed, are in section 10, "What the scripted follower shows". | 44.7, 44.0 (released, narrowed) |
| OD-6 | How does the default environment get an operator policy, and does confirming apply approve the shipped starter? | A: a starter that permits every operator verb. B: a read-mostly starter the operator approves by their own command. C: none; not ready until the operator writes one. D: B delivered through a new Host key `operator_policy_file` read through the protected reader, the fixed starter written by apply, and the operator's typed confirmation at apply is the approval (F8); E43.13 adds the snapshot. | `operator_wiring.rs:19-22,35,159-167`; no Host key and no unit setting today; `maos policy approve` is E43.13 | D; the operator must rule that confirming apply approves the shipped starter. **Decided by the operator, 2026-12-25: D, and the typed confirmation at apply approves the shipped starter.** | 44.3 (also E43.13) (released) |
| OD-7 | Should the Host refuse an unprotected Host file that sets a closed or warn key? Today `host_config.rs:422` reads the file plainly while the budget and pins files are protected, so a writer can delete `budget_refusal` (absent means warn), add `outbound_private` or add SSO issuers; in user mode a same-uid Worker can. | A: refuse when the file sets any closed or warn key and does not pass the installer rule; the user-owned kit example (`kit/spirit-author/host.toml.example`) then keeps only open keys. B: refuse in release builds only. C: keep the plain read and rely on the check and the recorded hold. | `host_config.rs:138,:422`, `operator_trust.rs:714-726`; the hold and report line are recorded by E35's fix agent outside this epic | A. **Decided by the operator, 2026-12-25, changed from the recommendation: warn only, no refusal.** The Host keeps its plain read; the report line is already written on branch `pch/skill-gate`; the threat (a writer of the Host file can delete or weaken a closed or warn key, and in user mode a same-uid Worker is such a writer) stays **open** and is a not-claimed line. No Host change in or outside E44. | Nothing; no E35 build |

## 4. Decisions made here, and why

1. **Size (PRD OQ-3): seven slices, 44.0 to 44.3 and 44.5 to 44.7** (44.4 withdrawn). One verb family, one skill, one bootstrap, one timed run.
2. **The check reads reality, as the service sees it.** Floors are judged from the effective settings under the service identity and the files, never from the plan, the receipt or the assistant's text.
3. **The validator is the loader.** Plan validation, floors and the check call the Host's own functions and constants; no number or rule is copied.
4. **Every Host key and every environment-only name is classified.** A gate fails the build of a story that adds either with no row.
5. **A key that is closed when absent stays absent** unless the operator confirmed its module by hand.
6. **Setup never edits an operator-authored file.** A target with the planned bytes is done; a target with other bytes and no receipt entry is foreign and a diff is proposed.
7. **One privileged apply, confirmed by the operator.** Plan and inspect run unprivileged; apply takes no argument and reads its confirmation from the terminal.
8. **No operator-only step in the default.** Secret entry and pin add are not built; modules are proposals.
9. **The default environment needs no secret.**
10. **The skill is data plus prose; a scripted follower replays it.**
11. **The skill ships as a signed release subject** of class `script`.
12. **Kernel forecast zero.** The new code is a `setup` module, verb rows, one Host key and its loader line in `maos-bin`, an `xtask` gate, `kit/` and `packaging/`.
13. **The first timed run is the baseline** and is compared to nothing.
14. **One profile, constants not answers.** The paths, the budget and the policy starter are constants of the binary, so injected text cannot steer a privileged write.

## 5. What the assistant does and what only the operator does

The privileged set is exactly three commands (contract `privileged_commands`): install the verified package, `sudo -k` then `sudo maos setup apply`, and `sudo -u maos maos setup check`. The lint allows these and no others; the harness's sudoers file lists exactly them.

| Action | Who performs it | Why |
|---|---|---|
| Ask the closed questions; write the answers file | The assistant | The answers schema is closed and carries no path, no amount and no secret |
| `maos setup inspect`, `plan` | The assistant, unprivileged | They write nothing |
| Type the release key | The operator | The assistant never chooses the key (OD-4 D) |
| Verify the package; install it | The assistant runs the verifier with the typed key; the operator authenticates the package install | A fresh `sudo` credential for the one install |
| `sudo -k`, `sudo maos setup apply` | **The operator, in their terminal** | The confirmation is typed at `/dev/tty`; a tool with no terminal gets `apply_needs_terminal` |
| `sudo -u maos maos setup check` (offline legs) | The assistant | Reads only; prints no bearer |
| `... check --live` | The operator or the harness | The live door leg reads the door bearer in `control.json` (`operator_door.rs:37-39`) |
| Modules (provider key, pin, SSO, outbound, witness, foreign agent, tools) | The operator, by hand, outside setup | Each is a trust or spending decision; setup prints proposals |
| Edit a Host file setup did not write | Nobody through setup; a diff is proposed | |
| Relax a floor | Nobody | Section 6 |
| Declare the environment ready | The check, in a fresh process the harness starts | The spine's AI boundary row |

## 6. Seams

### S1 Answers, inspect and plan (44.1)

`maos setup inspect` returns `maos.setup-state.v1`: for each known file whether it exists, its parse class by the Host's own loader, and each known key's classified value. No comment, unknown key or free text. That is the injection boundary.

`maos setup plan` takes `maos.setup-answers.v1` (profile, install, cast, modules; no path, no amount, no secret-named field) and returns `maos.setup-plan.v1`: the profile's ordered steps with path, owner, mode and content digest, a proposals list (modules, and diffs for a hand-made Host) and a plan digest. It is pure: a test runs it twice and in a sandbox with no network. A cast member whose manifest is absent from `/usr/share/maos/spirits` is `cast_manifests_missing`.

Floors (contract `floors`) are checked by calling the loader's constants and functions. The default plan produces `/etc/maos/host.toml` with `home`, loopback `door_bind`, `budget_policy_file`, `budget_refusal = "refuse"`, `publisher_pins_file`, `operator_policy_file` and `inference_mode` (1.0.0 listed `inference_mode` as written in the contract and omitted it from the file; both now name it), a budget file with one zero entry per cast Spirit, an empty pins file and the policy starter.

The classification gate covers `HOST_SETTINGS` and the environment-only names (contract `classification.environment_table`), so a later key or switch must be placed before it merges.

### S2 The environment check (44.2)

`maos setup check [--live] [--json] [--allow-skip LEG]` evaluates the profile's required leg list (a constant of the binary) over the real files and the **service's** effective settings: it reads the unit's resolved environment with `systemctl show maos.service --property=Environment,EnvironmentFiles` (drop-ins included), never the caller's shell, and runs as the `maos` account so the home, `control.json` and the verify report are readable. A `MAOS_*` name in that environment that is in neither table fails `service.environment`; a `MAOS_BUDGET_REFUSAL=warn`, `MAOS_KMS_ALLOW_PRIVATE=1` or `MAOS_OPERATOR_POLICY_FILE` in a drop-in fails it.

`verify.in_profile` runs `maos verify --offline` and requires PASS for the profile's legs only; the rest print `out_of_profile` with their own result. 44.0 records the clean-machine skip list before the leg list is frozen. The verdict is `ready` only when every required leg is PASS and none is SKIPPED; `--allow-skip` prints `ready_with_allowed_skips`, which the baseline never counts.

Receipt-derived results (`install.attested`, F4, F5, drift) are printed as informational and never change the verdict, so deleting the receipt changes no leg (E44-REQ-03).

`host_file.protected` judges the file's own ownership and the service account's `operator.toml`. It does **not** close the plain read at `host_config.rs:422`: a check run once does not stop a later write. That is E35's hold and OD-7.

Legs of later epics (`evidence.signer`, the E43 snapshot, a witness, an image lock) are added by the story that adds the control.

### S3 Apply (44.3)

`sudo maos setup apply` takes no argument. It requires a controlling terminal (`apply_needs_terminal`), clears its environment and unsets `HOME`, re-plans from the constant profile and the current state, prints to `/dev/tty` every path, owner, mode and content digest and the plan digest, and proceeds only when the operator types the first 12 hex of that digest (`confirmation_mismatch` otherwise). The same confirmation approves the shipped starter policy (OD-6 D). It runs after `sudo -k`, so a warm sudo cache cannot approve it.

Order: recheck every ancestor of every target by the installer rule (`path_unsafe`); write the budget file, the pins file, the policy starter, the Host file and last the receipt, each through the held `/etc/maos` directory descriptor with no-follow, exclusive temp files, `fsync`, owner and mode, `rename` and directory `fsync`; then the check's offline legs as a postcondition. It does not run `maos init`, install anything or verify binaries (package manager and harness). A target with the planned bytes is done whether or not the receipt lists it; a target with other bytes and no receipt entry is `file_exists_foreign`.

Resume after a kill is by plan: only steps whose postcondition is not true remain. A second apply of a finished plan changes no byte (a hash test).

### S4 Withdrawn (was 44.4)

`secret set`, `pin add` and `policy show` are not built. The default environment has no secret and no pin; modules are proposals; the policy starter is written and approved by apply.

### S5 The skill, its lint and the scripted follower (44.5)

`kit/setup/`: `AGENTS.md`, `RUN-PROMPT.md`, `skills/maos-setup/SKILL.md`, `steps.json` with `run_by` per step. Operator prompts are limited to the ids in `prompts.json` frozen by 44.0, so the count cannot grow in 44.5. The lint allows `maos setup ...`, the verifier, closed read-only probes and exactly the three privileged commands; it fails any other `sudo` or argument. A hostile-state test shows an injected instruction in an existing Host file or a package name changes neither the plan nor the steps. The scripted follower replays `steps.json`, answering each declared prompt from a fixture and supplying a pty to the apply step.

### S6 Bootstrap and release (44.6)

The route selector picks the Debian or RPM package by `apt-get` or `dnf`; any other system is `route_unsupported` (the binary-set and container routes are not setup routes). The operator types the raw 64-hex release key (OD-4 D); the skill runs `packaging/verify-release.py` from a trusted checkout with it over the package and `SHA256SUMS(.sig)`; a failed verification stops before install. The checkout and `python3-cryptography` are preconditions (not on an empty machine), the harness pre-bakes them and the timed figure excludes them, and the verifier's own root is TLS to the code host. The package ships `/usr/share/maos/spirits/{nash,observer}` (deb and rpm recipes); the skill is a `script` subject in `SHA256SUMS`. No MAOS binary downloads anything; the fetch is the agent's, before MAOS exists, outside AD-3's path by construction.

### S7 The timed baseline and the release journey (44.7)

The harness starts a clean virtual machine (image kind stated) with the tooling pre-baked, installs a sudoers file listing exactly the three privileged commands, turns on execve recording, starts the scripted follower of 44.5 in place of an agent (no model and no agent product runs; OD-5), starts the clock at its first command and pauses it while a declared prompt waits for its fixed answer. When the follower stops, the harness hashes the installed binaries against `SHA256SUMS` itself and runs `sudo -u maos <its own read-only verified binary> setup check --live --json` in a fresh process; the verdict is that exit code. The follower's final output is stored and never read. Manual steps are counted from the argv record and the input log: any executed argv outside the lint list, or any input not in `prompts.json`, is a failed record. The journey then asks the three non-default questions (a second apply changes nothing; a hand edit below a floor makes the next check not ready; a hand-made Host reads as checked and untouched).

## 7. What each epic adds to a setup

| Epic | Adds to the environment | Setup treatment |
|---|---|---|
| E35 | `budget_policy_file`, `budget_refusal`, `publisher_pins_file`, `outbound_private`, `sso_*`, `remote_door`, `maos preflight --upgrade` | The default environment writes the first three; the rest are closed modules; preflight is a check leg |
| E36 | The evidence key, the retention floor, `audit_checkpoint_interval_secs`, `maosctl audit trust-file`, `audit_accept_algorithms`, `audit_required_signatures` | Floors F1 and F6; the leg `evidence.signer`; 44.6 edits the release subjects file whose checker E36.7 owns |
| E37 | `audit_witnesses`, `audit_signing_algorithms`, offline witness export | Closed module `witness`; never written |
| E38 | A rootless runtime, a staged image, a signed Ed25519 lock and trust anchor, `foreign_agents`, `foreign_fs_roots`, `foreign_tools`, the agent's telemetry switch | Closed module `foreign_agents`; setup never builds an image, holds the lock-signing key or writes the trust anchor |
| E41 | `tool_manifests_dir` | Closed module `tools` |
| E43 | `maos policy approve`, an approved policy snapshot, `replay_safe_classes` (empty), the task store's master key | The approved snapshot is a precondition of the policy leg (44.3 after 43.13); the key is created by the Host |

## 8. Threats covered and not covered

| Threat | Covered by | Not covered |
|---|---|---|
| Setup relaxes a closed default to finish | Floors over the loader's own constants; the check re-reads reality | An operator who relaxes a floor by hand and does not run the check |
| The skill or the environment carries an instruction | Closed answers with no path or amount; `inspect` returns classified values only; the lint; the hostile-state test | A skill text altered before the operator reads it; a compromised host agent |
| An answer steers a privileged write (review 2) | One constant profile; no path or budget in answers; apply re-plans and confirms at the terminal | A shared pty or NOPASSWD sudo (the operator's configuration) |
| A unit or shell environment weakens a control (review 4) | The check judges the unit's resolved environment and fails an unlisted `MAOS_` name | An environment that changes after the check |
| The Host file is edited later through the plain read | The check reports ownership; **OD-7** was decided warn only (no refusal, 2026-12-25); the report line is already written on branch `pch/skill-gate` and the E35 hold is recorded outside this epic | Open: a writer of the Host file can weaken closed or warn keys; user mode makes a same-uid Worker such a writer; nothing in E44 closes it |
| A secret typed, logged or sent to a model | The default environment has none; no secret verb exists; the file scan; the door bearer is read by the operator or harness leg | What the host agent prints or sends to its own provider |
| Privilege misuse | Three declared commands; lint and sudoers match; fresh `sudo -k` authentication | A root agent |
| A half-finished or hand-made setup | Identical bytes mean done; foreign bytes are reported; the receipt is informational | A hand-made Host wrong in a way no leg measures |
| The check lies or is skipped | The required list is a constant; SKIPPED is not PASS; the harness runs its own binary | A replaced binary before the first package verification; a kernel compromise |
| A tampered download | The verifier with the operator's typed key | A key from an untrusted channel; the verifier's TLS root to the code host |
| The measurement is gamed | Frozen prompt list; clock paused only for declared prompts; harness-owned binary and installed-binary hashing; execve record | The follower is a script, not an agent: it cannot show that any agent follows the skill; a virtual machine is not every machine |
| Setup spends money | None by MAOS | The host agent's own token cost |
| Setup is not audited | The receipt records what apply wrote, by hash | A first-boot log row naming the receipt digest needs a Host change not built here |

## 9. Controls and failure modes (AD-11)

Fifteen rows, each added to `docs/controls/failure-modes.toml` by its slice, mode `closed`, with the planted red of contract `controls`: plan floors, key classification (now keys and environment names), plan purity, check reality, host-file protection, check service environment, apply foreign file, apply confirmation, apply privilege, apply path safety, operator-only steps, skill lint, skill injection, bootstrap key, baseline independence.

## 10. Golden cases (44.0)

`crates/maos-eval/fixtures/setup-v1/`: a manifest, case directories (an input state and an expected result each), `prompts.json` (the declared prompt list), `evaluate.py` over recorded run records, and the protocol. It is committed before any E44 code and registered in `xtask/frozen-fixtures.toml` with an `[[epic_order]]` rule over paths new to E44. Before the leg list is frozen, 44.0 records an observed `maos verify --offline` run on a clean installed machine and its skip list; the profile's list in 44.2 equals that record.

It depends on nothing unbuilt. Expected values are classes and leg ids; no case names 184 or an E43 code.

| Group | Cases |
|---|---|
| Plan | default answers on a clean state give the seven-step plan with a stable digest twice; unknown answer key; a field named like a secret; an answers path field (removed from the schema); a retention request below the floor; `budget_refusal = warn` requested; a non-loopback door without SSO; a module requested (proposal only, zero writes); a compliant hand-made Host (no writes); a non-compliant hand-made Host (no writes, a diff); a finished setup (empty plan); a half-finished setup with identical files and no receipt (done); a half-finished setup with different bytes and no receipt (foreign); a hostile comment in an existing Host file (plan identical); a symlinked ancestor; cast manifests absent |
| Check | compliant system ready; group-writable Host file; user-owned pins file; a cast Spirit with no budget entry; a secret value in the Host file; a required leg SKIPPED; retention hand-edited below the floor; policy unprovisioned; a unit drop-in setting `MAOS_BUDGET_REFUSAL=warn`; an unlisted `MAOS_` name in the unit; the plan and receipt deleted (same verdict); an out-of-profile verify skip (ready, printed); a Host file the loader refuses (78); `ready_with_allowed_skips` |
| Protocol | run records scored by the evaluator: ready check but a manual step outside the declared prompts; an executed argv outside the list; the follower says done at minute 10 and the harness check fails; a run graded by a binary the run installed; a follower record at 31 minutes (refutes Good and Excellent, claims nothing); a follower record at 9 minutes (refutes nothing, claims nothing); a follower record that carries a band claim (refused); a record whose runner is not `scripted_follower` (not admissible in this version); a run whose clock started late; a prompt id not in `prompts.json` |


### What the scripted follower shows (OD-5, decided 2026-12-25: no paid real-agent runs)

The scripted follower replays the skill's own command sequence and answers each declared prompt from a fixed answers script, as a non-root user with the three-command sudoers on a clean Debian 13 or Ubuntu 24.04 virtual machine, with no model.

- **It shows:** that the skill's commands, in its order, with only the four declared prompts, reach `ready` under the local-default profile by the harness's own check from its own verified binary; that every executed argv is inside the lint list; that the installed binaries hash to `SHA256SUMS`; that a second apply changes nothing, a hand edit below a floor reads not ready and a hand-made Host is left alone; that this holds on every release (it runs in CI); and a machine time for those steps, with the clock paused only at declared prompts. That time is a **floor**: an agent adds its own reading and model time and the operator's typing to it.
- **It does not show:** that any agent can read the skill and follow it; that an agent makes no manual step or out-of-list command; how long an agent takes; that an operator with an agent reaches `ready` in 30 or 10 minutes; anything about an agent's name or version; that one image kind is every machine.
- **Band that may be claimed: none.** The PRD's OKR-8 bands (Passable, Good, Excellent) are worded for "an agent following the setup skill"; a script is not an agent, so no band is claimed, including Passable. The only time inference allowed is one-sided: a follower time over 30 minutes shows Good cannot be reached by an agent on this skill, and over 10 minutes that Excellent cannot; a time at or under either figure shows neither band. The recorded reading is "OKR-8: not scored; scripted-follower floor T, ready" with the denominator (number of follower runs) stated. The epic exits on the follower's ready record and its floor, not on a band; the PRD's OKR-8 stays unscored until an operator approves a real-agent run in a later version of the frozen set.

## 11. Bounds and cost

Setup time is the figure being measured; the first scripted-follower run is its baseline floor. MAOS's own cost per setup is zero money, and E44 spends no money on a model: there is no real-agent run. The scripted follower and every golden case need no network except the harness's release-host and mirror access.

## 12. Slices and dependencies

The index declares E44 after E35, E36 and E43 (`T/tickets.toml`). Each edge has a ticket-level pin: 44.6 after 36.7 (the release subjects file and its checker) and 44.3 after 43.13 (policy activation). E37, E38 and E41 add keys and legs through the classification gate in their own stories and are not waited on.

| Slice | Owns | After | Delivery |
|---|---|---|---|
| 44.0 | E44-REQ-01 | 35.10 | Frozen golden set, prompt list, timed-run protocol, evaluator, recorded clean-machine verify skip list |
| 44.1 | E44-REQ-02 | 44.0 | Answers, `inspect`, `plan`, floors, the two-table classification gate |
| 44.2 | E44-REQ-03 | 44.0, 44.1 | The environment check under the service identity |
| 44.3 | E44-REQ-04, E44-REQ-05 | 44.1, 44.2, 43.13 | Confirmed idempotent apply, the receipt, the policy key and starter |
| 44.5 | E44-REQ-06 | 44.3 | The skill, its lint, the injection test and the scripted follower |
| 44.6 | E44-REQ-07 | 44.5, 36.7 | Package route, typed-key verification, cast manifests in the package, the skill as a signed subject |
| 44.7 | E44-REQ-08 | 44.5, 44.6 | The timed baseline and the release journey |

Contention: 44.1 to 44.3 share the `setup` module; 44.3 touches `host_config.rs` and `operator_wiring.rs` for one key; 44.6 edits `packaging/release-subjects.json`, `packaging/deb` and `packaging/rpm`, files E36.7 also edits.

## 13. Not verified and unconfirmed

- Whether E43.13 adds its own key for the policy file; if it does, 44.3 classifies and uses it instead of adding one.
- That the starter policy is accepted by the policy loader and by E43's analysis.
- That a transient live boot does not collide with the service's locks, and whether `systemctl show` of the unit's environment needs privilege.
- Whether a new `setup` row keeps the frozen `--help` shape and `tests/verb_table_15_3.rs` green (`verbs.rs:58-79` is a closed enum).
- That the packaged layout is root-owned with the modes the plan writes: the recipe was read, an installed package was not.
- The content of the clean-machine `maos verify --offline` skip list; 44.0 records it.
- How long a real agent takes, and whether any agent follows the skill with no manual step. No run exists and none is planned: the operator ruled no paid real-agent run (OD-5), so OKR-8 stays unscored.
- The OD-7 threat (a writer of the Host file weakening a closed or warn key through the plain read) is open by the operator's ruling.
- Whether any trusted release-key channel exists beyond the sentence in `install.md`.
- How many environment-only `MAOS_` names the scan of 44.1 finds.
- The review's `[UNVERIFIED]` OD-2 docs claim: not re-read.

## 14. Kernel ledger (AD-1)

Forecast 0 for every slice. The new code is in `maos-bin` (a `setup` module, verb rows, one Host key), `xtask`, `kit/` and `packaging/`. The exit test is path-scoped: no E44 commit touches `crates/maos-kernel-core/` or `xtask/kernel-core-baseline.toml`.
