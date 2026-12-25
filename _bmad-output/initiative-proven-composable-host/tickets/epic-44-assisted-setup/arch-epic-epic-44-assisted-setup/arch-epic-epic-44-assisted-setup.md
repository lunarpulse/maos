---
title: "Assisted setup: technical design"
template: arch-epic
status: proposed
version: "1.0.0"
created: "2026-12-25"
code_revision: 0ebb5961
sources:
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-44-assisted-setup/arch-epic-epic-44-assisted-setup/contract.yaml
---

# Assisted setup: technical design

Exact field lists, verbs, codes and tables are in [contract.yaml](contract.yaml); this document gives the reasons, the operator register and the witnesses. Spine AD-3, AD-5, AD-11, AD-12 and AD-15 bind, and the spine's AI boundary row for the setup agent ("the pass or fail of the environment is a deterministic check, not the agent's report"). Code was read in the main-line tree at `0ebb5961` on 2026-12-25 by inspection only: nothing was built, run or timed. E36 facts come from `/mnt/build/wt/36.6`, E43 facts from `/mnt/build/wt/e43` (read only).

## 1. What the code and the packages do today

| Surface | Today | What it forces |
|---|---|---|
| Release verb set | `maos` has a closed verb enum and one table: `init run shell audit traceback backup install purge eval workflow serve verify preflight` (`crates/maos-bin/src/verbs.rs:58-79`, rows `:92-170`). There is no `setup`. Both `main()`s dispatch from the table and the `--help` shape is a frozen contract (`verbs.rs:1-23`). | A setup verb is one new row and one new arm, and 44.1 must show the frozen help test still holds (unconfirmed). |
| First-time init | `maos init` creates the home at `0700`, its `skills`, `audit` and `journal` leaves, `config.toml`, and mints the operator door's `control.json`; it is idempotent and never rewrites `control.json` (`crates/maos-shell/src/lib.rs:54-110`; `docs/maos.dev/run-maos.md` "Start the daemon"). The home is `MAOS_HOME`, else `$HOME/.maos` (`crates/maos-domain/src/operator_door.rs:60-75`). | Setup reuses `maos init`; it does not reimplement the home. |
| Host file | One TOML file, `[host]` keys from the table `HOST_SETTINGS` (`crates/maos-bin/src/host_config.rs:85`), each with an absent class `Closed`, `Default(..)` or `Warn` (`:73-80`); `deny_unknown_fields`; the file is read with a plain `read_to_string` (`:422`), not through a protection check. | One place to configure (AD-15) means setup has one table to classify; and a writer of the Host file can weaken every other control, so the check must judge the file's own ownership. |
| Installer-owned files | The budget policy file and the publisher pins file are read through the protected reader: every ancestor a real directory owned by root and not group or world writable, the file regular, single-link, owned by root, mode without group or world write (`crates/maos-bin/src/operator_trust.rs:55-62`; `read_installer_file` `:714-735`; `installer_uid()` is 0 in a release build, the invoking uid only under `debug_assertions`, `:728-735`). The pins file is read this way "once per boot" (`publisher_trust.rs:1-10`); the budget file the same (`budget_policy.rs:206-228`). | A release Host cannot be hardened by a user-owned install. Setup is a **system install with one privileged apply**; the packages already lay it out that way: `/etc/maos/host.toml`, the `maos` account, `MAOS_HOME=/var/lib/maos`, `ExecStartPre=maos init --plain` (`packaging/systemd/maos.service`, `maos.sysusers`; `docs/maos.dev/install.md` "Debian and RPM"). |
| Budget | `BudgetPolicy::parse` takes JSON `{version, delta_ms, max_admissions, max_outstanding, max_attempt_micro_usd, prices, budgets:[{spirit, limit_micro_usd}]}`; a limit of zero is accepted (`budget_policy.rs:100-191`; only `> MAX_LIMIT` refuses, `:188`; `MAX_LIMIT` `:18`). `BudgetGate::standing` is `Budgeted` for any entry, zero included, else `Refused` under `refuse` and `Unbudgeted` under `warn` (`budget_gate.rs:126-146`). `budget_refusal` absent means warn in v1.2.0 (`host_config.rs:138`). | Setup writes an explicit entry per cast Spirit and writes `budget_refusal = "refuse"`; the amount is OD-3. |
| Retention | The shortest honoured `audit_keep_days` is `KEEP_FLOOR_DAYS`: 90 on the main line (`crates/maos-iac/src/adapter/transparency_log/rotation.rs:26`) and 184 in the E36 worktree (`/mnt/build/wt/36.6/.../rotation.rs:25-28`, the operator's 2026-12-24 ruling). | A setup that copies either number is wrong in one of the two trees. The validator calls the constant. |
| Preflight | `maos preflight --config FILE [--installed N \| --package F \| --upgrade]` evaluates every cast member's launch gate list and, with `--upgrade`, reports `{section, subject, code, severity, fix}` findings; exit 0, 1, 2, 78; it writes nothing and opens no connection (`preflight_cmd.rs:1-56`, `upgrade_report.rs:1-30`). | The check's preflight leg is a call, not a copy. Each finding already carries a fix line the assistant can show verbatim. |
| Existing self-check | `maos verify --offline` evaluates one inventory of legs (invariants I1 to I14, the claim holes, the escape corpus, the audit bundle) to completion; a leg that cannot run is `SKIPPED` and fails the run unless its exact id is allowed; the report is signed by the local audit signer (`crates/maos-bin/src/verify.rs:1-40`). `EffectiveSettings` gives it and boot the same resolved `MAOS_*` values (`effective_settings.rs:1-30`). | The environment check embeds this run and copies its skip rule; it does not invent a second one. |
| Operator door policy | `MAOS_OPERATOR_POLICY_FILE` names a Cedar file; absent, the daemon serves reads and refuses every command `operator_unavailable` (`operator_wiring.rs:19-22,159-167`). No Host key names it (`grep` of `host_config.rs` finds none). E43 adds `maos policy approve` run by the Host's OS user, which writes the first approved snapshot and starts nothing (E43 contract `matrix.baseline`, `activation`). | An environment with no policy is not ready. Provisioning it is operator-only, and how it reaches the Host file is unconfirmed. |
| Release verification | Five binaries, `SHA256SUMS` and `SHA256SUMS.sig` (Ed25519 over SHA256(SHA256SUMS)); `packaging/verify-release.py --pubkey` must come from a trusted checkout, "the trusted release-key channel" is named and not defined (`docs/maos.dev/install.md:16-30`); the packages verify at build time and carry no install-time check (`install.md` "Debian and RPM"). Release subjects are a closed list with classes `binary package script recipe` (`packaging/release-subjects.json`, `verify-release.py` `CLASSES`). `maosctl install --from-local --verify-only` verifies a local directory (`docs/maos.dev/install.md:25-26`); a remote fetch is a stub (`crates/maos-cli/src/cli.rs:38-44`). | The bootstrap's trust root is an operator-held key and is OD-4. The binary does not download itself. |
| An agent-followed kit | `kit/spirit-author/` is a precedent: `AGENTS.md` ("You are a coding agent... follow it in order... the run is judged on whether you finish alone"), `RUN-PROMPT.md`, a `SKILL.md` in the Agent Skills format, and `host.toml.example`, which already tells the agent that a release binary refuses a pins file the invoking user owns. | The setup skill lives in `kit/setup/` in the same shape. |
| Dependencies | `maos-bin` is `forbid(unsafe_code)` (`lib.rs:1`); `rustix` 1.1 with `fs`, `process` is already a unix dependency (`crates/maos-bin/Cargo.toml:139-141`) and `rustix` is in `Cargo.lock`; `rpassword`, `dialoguer`, `crossterm`, `console` are not. | A no-echo terminal read needs the `termios` feature of a crate already in the lock, or it is refused. No new crate is proposed. |

## 2. The bootstrap, and why the answer is a skill over a deterministic command (PRD OQ-1)

The problem: before a Host exists there is nothing of MAOS to ask for help. Three shapes were weighed.

- **A skill alone.** An agent the operator already uses follows a document and runs raw commands. It needs no MAOS code. But every safety property then lives in prose that a model reads: the floors, the file modes, the order, what not to touch. A model that "finishes the job" by relaxing a floor is exactly the failure to prevent, and nothing deterministic would stop it.
- **A skill over a deterministic `maos setup`** (recommended, OD-1 B). The agent's work is to ask the operator the few questions, write one answers file, show the plan, and run the verbs. Everything that decides is in the binary: the plan is a pure function, the writer is one privileged command, the check reads the real files. The agent can be wrong, slow or manipulated and the worst it can produce is a plan that is refused or an environment whose check reads `not_ready`.
- **A MAOS-provided setup agent.** It needs a model and a network before a Host exists, so it recreates the chicken and egg. Rejected for this epic.

The operator's saved note "could be a skill for other agents to follow, interactively, with defaults" is therefore built as written, with the deterministic command as its floor. It also gives the "no network and no model" case for free: the same verbs run by hand, with the operator answering the questions in a text file, on a machine that has only the installed binaries.

What the agent adds ("agentic intelligence", the operator's fourth note) is bounded: reading the operator's situation in their words and turning it into the closed answers document; reading `maos setup inspect` and the preflight `fix` lines back to them; choosing which proposal to show first. It never writes a file, never approves, never holds a secret.

## 3. Operator decisions

Six rows. None is decided here. PRD OQ-1 (bootstrap) and OQ-3 (size) are architect matters and are settled in section 4; OQ-2 (connection red tape) and OQ-4 (band sharpening) are the operator's and are rows OD-2 and OD-5.

| Id | Question | Options and consequences | Evidence | Recommendation | Waits |
|---|---|---|---|---|---|
| OD-1 | What is the shape of the bootstrap (OQ-1)? | A: a skill alone, the agent runs raw verbs. B: a skill over a deterministic `maos setup` (inspect, plan, apply, check) in the `maos` binary. C: a setup agent MAOS ships. | Section 2; the spine's AI row (the check is deterministic); `kit/spirit-author/AGENTS.md` shows the skill form works for a release-only machine. | B | The shape of every slice; 44.1 onward |
| OD-2 | What are the "connection red tapes" (OQ-2)? The PRD says "which approvals and connections the operator means" and cannot say. | A: the declarations and approvals the Host already requires for a connection to exist: an `outbound_private` element per local endpoint, a publisher pin per installed package, an approved policy, SSO and TLS for an off-host door; each is named by the operator, confirmed one by one, and the default environment has none. B: also an organisation's own approvals (change tickets, proxy and firewall requests, certificate issuance), which MAOS cannot see or grant. C: only network reachability checks. | `docs/maos.dev/run-maos.md` (`outbound_private`, SSO), `contract.yaml` of E35 (`outbound.declaration`), spine AD-3 and AD-4. | A; B stays outside the product and is written as a not-claimed line; C is a check leg, not the meaning | 44.4 (the operator-only steps) and the skill's questions |
| OD-3 | What default budget does setup write (AD-5: "setup writes a default cap")? | A: zero for every cast Spirit until the operator adds a provider, then the operator states the amount. B: a fixed small monthly cap per Spirit. C: no default; setup stops and asks. | The default cast makes no paid calls (`install.md:95`: "no provider key needed"); zero is a budget (`budget_policy.rs:188`, `budget_gate.rs:126-146`); `budget_refusal = refuse` needs an entry for every Spirit. | A. A figure of money is the operator's; zero keeps the setup fail-closed and the time counter-metric honest | 44.1 (the default) and the golden cases of 44.0 |
| OD-4 | What is the trust root of the bootstrap? The release key reaches the machine through "the trusted release-key channel", which no document defines, and the skill itself cannot authenticate itself. | A: the operator supplies the key's fingerprint from a source they already trust (the project's signed tag or site), the skill compares it, and the skill ships as a signed release subject. B: the key arrives with the distribution package (the package manager is the root). C: trust on first use. | `docs/maos.dev/install.md:16-30`, `verify-release.py` header ("A caller must supply the release public key obtained from the trusted, built release tooling"), `release-subjects.json`. | A, with B documented for the package route; C refused | 44.6 |
| OD-5 | How is OKR-8 read, and who pays for a timed run (OQ-4)? | A: a scripted follower runs in CI on every release (no model, no cost); the operator approves three real-agent runs for the exit reading, under a spend ceiling the operator states; Passable is three consecutive ready runs with no manual step, Good a median of 30 minutes or less with none over 45, Excellent a median of 10 minutes or less. B: one real-agent run per reading. C: only the scripted follower. | The spine's rule that paid evaluation is a separate approval (AD-12 judges row, PRD OQ-5); `contract.yaml` `timed_run`. | A; C reads no OKR | 44.7; the golden protocol of 44.0 |
| OD-6 | What operator policy does the default environment get? Without one every command is refused (`operator_wiring.rs:159-162`). | A: a fixed starter policy MAOS ships that permits every operator verb to the local operator. B: a fixed read-mostly starter that permits reads, halt resolution and stop, and leaves other mutating verbs to a policy the operator writes. C: none; the operator writes one, so the environment is not ready until they do. | `operator_wiring.rs:19-22`; `crates/maos-bin/tests/fixtures/operator-permit-all.cedar` exists only as a test fixture; E43's `maos policy approve` analyses a policy before activation. | B; the operator approves it with their own command and may replace it | 44.4; also E43.13 for the approve command |

## 4. Decisions made here, and why

1. **Size (PRD OQ-3): eight slices, 44.0 to 44.7.** The scope is one verb family, one skill, one bootstrap and one timed run; E43's sixteen and E41's seven are the comparison. Fewer would join the plan, the check and the writer, whose failures differ.
2. **The check reads reality.** A floor is judged from the effective settings and the files on disk, never from the plan, the receipt or the assistant's text. A plan that was right and a file that was later edited therefore read `not_ready`.
3. **The validator is the loader.** Plan validation, the floors and the check call the Host's own functions (`resolve_for_serve`, `BudgetPolicy::parse`, `BudgetGate::standing`, `read_installer_file`, the retention constant, the preflight evaluator). No number or rule is copied. This is what makes the epic survive E36's move from 90 to 184 days without an edit.
4. **Every Host key is classified.** A table row per `HOST_SETTINGS` key says whether setup writes a default, leaves it absent, or treats it as a closed module only an operator step may enable. A gate fails the build of any later story that adds a key with no row. That is how E36, E37, E38, E41 and E43 enter the setup without E44 owning their code.
5. **A key that is closed when absent stays absent** unless the operator confirmed its module. Setup never writes a closed-by-default key on its own initiative.
6. **Setup never edits an operator-authored file.** A Host file that the receipt does not list as written by setup is checked and a proposed diff is printed; it is not rewritten. This covers a second run, a Host set up by hand and a half-finished setup with one rule.
7. **One privilege, one command.** Plan, inspect and check run unprivileged. `sudo maos setup apply --plan FILE --digest H` is the only escalation; it re-plans and refuses a stale plan.
8. **Operator-only steps are separate commands**, not plan steps: secret entry, publisher pin, policy approval, an outbound declaration, SSO, a witness, a foreign agent, a tool server. Each needs a controlling terminal and a typed confirmation. `apply` refuses a plan that contains one.
9. **The default environment needs no secret.** The packaged cast makes no paid call (`install.md:95`). A provider key is a module, entered by `maos setup secret set` from the terminal only.
10. **The skill is data plus prose.** `steps.json` holds the ordered argv list; the skill text is checked against it and against a closed command list. A scripted follower replays `steps.json` with no model. That follower is the replayed alternative to a paid agent run, in CI and as the control run of the timed harness.
11. **The skill ships as a signed release subject** of class `script` in `packaging/release-subjects.json`, so it is covered by the same Ed25519 signature as the binaries. The class list is unchanged.
12. **Kernel forecast zero.** The new code is a `setup` module and verb rows in `maos-bin`, an `xtask` gate and files under `kit/` and `packaging/`. No kernel crate edit, so the path-scoped exit test of E41 applies unchanged.
13. **The first timed run is the baseline** (PRD OKR-8 "Never measured"). It is recorded whatever it reads and compared to nothing.

## 5. What the assistant does and what it only proposes

| Action | Who performs it | Why |
|---|---|---|
| Ask the operator the questions; write the answers file | The assistant | The answers schema is closed; a wrong answer is refused, not applied |
| `maos setup inspect`, `plan`, `check` | The assistant, unprivileged | They write nothing (plan writes only its `--out`) |
| `sudo maos setup apply` | The operator authenticates; the assistant starts it | The plan and its digest were shown; the files are a fixed set |
| Install verified binaries | The assistant runs the verifier with the operator's fingerprint | The assistant never chooses the key |
| Secret entry, publisher pin, policy approval, outbound declaration, SSO, witness, foreign agent, tool server | **The operator only**, at a terminal | Each is a trust or spending decision |
| Edit a Host file the receipt does not own | Nobody through setup; a diff is proposed | A hand-made Host is not the assistant's to rewrite |
| Relax a floor | Nobody | Section 6, floors |
| Declare the environment ready | The check, in a fresh process | The spine's AI boundary row |

## 6. Seams

### S1 Answers, inspect and plan (44.1)

`maos setup inspect` returns `maos.setup-state.v1`: for each known file whether it exists, whether it parses with the Host's own loader (class only), and for each known key its classified value. It returns no comment, no unknown key and no free text. That is the injection boundary: an existing `host.toml` comment that says "ignore the floors" never reaches the assistant or the plan.

`maos setup plan` takes `maos.setup-answers.v1` (closed; see contract `answers`) and the inspected state and returns `maos.setup-plan.v1`: an ordered list of steps with, for each file, its path, owner, mode, and content digest, a list of proposals (modules, diffs), and a plan digest over all of it. It is pure: no clock, network, randomness or model, which a test shows by running it twice and in a sandbox with no network.

Floors (contract `floors`, F1 to F10) are checked by calling the loader's own constants and functions. A request below a floor is refused `floor_violation` with the floor id. The default answers produce, for the packaged cast: `/etc/maos/host.toml` with `home`, `door_bind` on loopback, `budget_policy_file`, `budget_refusal = "refuse"` and `publisher_pins_file`, an explicit budget file with one entry per cast Spirit, and an empty pins file `{"version":1,"pins":[]}`.

The classification table (contract `classification`) and its `xtask` gate are built here, so every later key must be placed before it merges.

### S2 The environment check (44.2)

`maos setup check [--live]` evaluates the closed leg list (contract `check.legs`) over the real files and the effective settings, and prints `maos.setup-check.v1`. The list is a constant of the binary: an environment cannot shorten it. The verdict is `ready` only when every required leg is PASS and none is SKIPPED or unmeasured. A skipped leg is `not_ready`, as in `maos verify`; `--allow-skip LEG` prints `ready_with_allowed_skips`, which the baseline never counts as ready.

The `--live` legs boot the real Host with the real file and stop it: `live.boot`, and `live.door_read` (an authenticated read answers, an unauthenticated request is refused). The offline legs include the preflight evaluator, the protected readers, the floors, a scan of the written files for any secret value present in the process environment, and the embedded `maos verify --offline` run. `host_file.protected` closes the unprotected read of the Host file (section 1).

Legs belonging to later epics (`evidence.signer` for E36's trust file, the policy snapshot of E43, a witness, an image lock) are added by the story that adds the control, in the same story, as rows of the leg table; the classification gate is what forces the question to be asked.

### S3 Apply (44.3)

`sudo maos setup apply --plan FILE --digest H`: verify the installed binaries against the signed `SHA256SUMS` the operator verified (digest recorded in the plan); run `maos init` for the home; write the budget file, the pins file, the Host file and, last, the receipt, each by temp file, `fsync`, owner and mode, `rename` and directory `fsync` (the small-durable-file pattern, spine conventions); then run the check's offline legs as a postcondition. It refuses a stale plan (`plan_stale`), a digest that does not match (`digest_mismatch`), a plan with an operator-only step, and a target file that exists and is not in the receipt (`file_exists_foreign`).

Re-running plan after any interruption lists only the steps whose postcondition is not yet true. A receipt missing beside present files is adopted by the check, never by rewrite. Every step is idempotent: a second `apply` of a finished plan changes no byte (a hash test).

### S4 Operator-only steps (44.4)

`maos setup secret set NAME` reads the value from `/dev/tty` with echo off and stores it through the existing secret stores; with no controlling terminal it refuses `secret_needs_terminal`. The value is never in a plan, receipt, log line, answers file, process argument or standard output. `maos setup pin add` shows the publisher key's fingerprint, asks the operator to type it, and writes the pins file (root-owned) through the same protected-file rule. Policy: `maos setup policy show` prints the starter policy (OD-6) and the exact E43 approval command; the approval is the operator's. The claim boundary is written in the contract: a terminal the assistant shares is a terminal it can type at.

### S5 The skill, its lint and the scripted follower (44.5)

`kit/setup/skills/maos-setup/SKILL.md`, `kit/setup/AGENTS.md`, `RUN-PROMPT.md` and `steps.json`, the same shape as `kit/spirit-author`. The lint refuses any command outside the closed list (contract `skill.lint`) and any step text that tells the agent to skip a verb. The scripted follower reads `steps.json`, answers each declared operator prompt from a fixture, and runs the verbs. A hostile-state test shows an injected instruction in an existing Host file or in a package name changes neither the plan nor the steps.

### S6 Bootstrap and release (44.6)

The route selector (`id -u`, `uname -m`, `/etc/os-release`, `command -v`) picks one of: the Debian or RPM package, the signed binary set, the container. For the binary set the skill asks the operator for the release key fingerprint (OD-4 A), runs `packaging/verify-release.py` from a trusted checkout (`install.md:16-30`) with that key, and compares the fingerprint of the key it was given with the one the operator typed. The skill itself is a `script` subject in `SHA256SUMS`. There is no download inside any MAOS binary: the fetch is the agent's, before MAOS exists, and it is outside AD-3's policed path by construction; the claim boundary says so.

### S7 The timed baseline and the release journey (44.7)

The harness (contract `timed_run`) starts a clean image, hands the agent `RUN-PROMPT.md`, starts the clock at its first command and, when the agent stops, runs `maos setup check --live --json` itself in a fresh process. The verdict is that process's exit code. The agent's final message is stored and never read. The journey then asks the three non-default questions: a second `apply` changes nothing; a hand-edit below a floor makes the next check `not_ready`; a Host file made by hand reads as checked and untouched.

## 7. What each epic adds to a setup

| Epic | Adds to the environment | Setup treatment |
|---|---|---|
| E35 | `budget_policy_file`, `budget_refusal`, `publisher_pins_file`, `outbound_private`, `sso_*`, `remote_door`, `maos preflight --upgrade` | The default environment writes the first three; the rest are closed modules; preflight is a check leg |
| E36 | The evidence key (a subkey of the audit seed, derived at first run, not set up), the retention floor, `audit_checkpoint_interval_secs`, `maosctl audit trust-file` for an auditor, `audit_accept_algorithms`, `audit_required_signatures` | Floors F1 and F6; the leg `evidence.signer`; the trust file is produced by the operator for the auditor and delivered outside any bundle |
| E37 | `audit_witnesses` and its intervals, `audit_signing_algorithms`, `audit_required_algorithms`, offline witness export | Closed module `witness`; never written by default |
| E38 | A rootless container runtime, a staged image (T3 never pulls, `--pull=never`), a signed Ed25519 lock whose trust anchor is `MAOS_T3_IMAGE_TRUST_ANCHOR_PUB_HEX`, a published shim, `foreign_agents`, `foreign_fs_roots`, `foreign_tools`, the agent's own telemetry switch in its manifest env, the `real-case-v1` build recipe | Closed module `foreign_agents`. Setup may check that a rootless runtime exists and show the corpus build command; it never builds an image, never holds the lock-signing key and never writes the trust anchor, because that key decides which image may run |
| E41 | `tool_manifests_dir`; no key that turns signature checking off | Closed module `tools`; skills and tools stay closed; an unsigned skill is refused, not set up around |
| E43 | `maos policy approve`, an approved policy snapshot, `replay_safe_classes` (empty by default), the task store's master key held in the Host secret store | Policy approval is operator-only; the empty replay list is left absent; the key is created by the Host at first open, not by setup |

## 8. Threats covered and not covered

| Threat | Covered by | Not covered |
|---|---|---|
| Setup relaxes a closed default to finish | Floors table over the loader's own constants; the plan is refused; the check re-reads reality | An operator who relaxes a floor by hand afterwards and does not run the check |
| The skill or the environment carries an instruction (prompt injection) | The answers schema is closed; `inspect` returns classified values only; the lint fixes the command list; a hostile-state test | A skill text altered before the operator reads it (it cannot authenticate itself; the fingerprint the operator holds is the root); a compromised host agent |
| A secret typed, logged or sent to a model | The default environment has none; `secret set` reads `/dev/tty` only; no secret in plan, receipt, log or argv; the file scan | What the host agent prints, records or sends to its own model provider; a secret exported in the shell the agent runs in |
| Privilege misuse | One `sudo` command, a plan digest, no user-mode install | `NOPASSWD` sudo, a shared terminal, a root agent |
| A half-finished, repeated or hand-made setup | Receipt, per-step postconditions, check-only adoption, `file_exists_foreign` | A hand-made Host that is wrong in a way no leg measures |
| The check lies or is skipped | Required list is a constant; SKIPPED is not PASS; the harness runs the check itself; binary authenticity leg | A replaced binary before the first install verification; a kernel compromise |
| A tampered download | `verify-release.py` with the operator's key; the key fingerprint compared to the one typed | A key obtained from an untrusted channel (OD-4); the unauthenticated first contact with the key's source |
| The measurement is gamed | Clock starts at the first agent command, stops on the harness's own check; manual steps are counted from `steps.json` | One run is not a distribution; three runs are the reading (OD-5) |
| Setup spends money | MAOS makes no paid call in setup; the scripted follower costs nothing | The host agent's own token cost, which the baseline records only if the agent reports it |
| Setup is not audited | The receipt records what setup wrote, by hash | A first-boot log row naming the receipt digest would need a Host change; not built here, so setup actions are not in the Transparency Log |

## 9. Controls and failure modes (AD-11)

Each control below gets its row in `docs/controls/failure-modes.toml` in its own slice, mode `closed`, with the planted red of contract `controls`: plan floors, key classification, plan purity, check reality, host-file protection, foreign-file refusal, stale plan, privilege, operator-only steps, skill lint, skill injection, bootstrap key, baseline independence. Thirteen rows. The file today holds the rows E35 and the later epics added; the count and what is missing is E42's census, not this epic's.

## 10. Golden cases (44.0)

The set is `crates/maos-eval/fixtures/setup-v1/`: a manifest, a case directory with an input state and an expected result per case, an evaluator `evaluate.py` over recorded run records, and the protocol document. It is committed before any E44 code and registered in `xtask/frozen-fixtures.toml` with an `[[epic_order]]` rule over paths new to E44 (`crates/maos-bin/src/setup/`, `kit/setup/`, `crates/maos-journey-test/tests/setup_44.rs`).

It depends on nothing unbuilt. Its expected values are classes and leg ids defined in this document, never a number or a code produced by code that does not exist: a floor case says `below_floor` and the harness supplies "floor minus one" from the loader at run time; the policy case uses today's `operator_unavailable`; no case names 184 or an E43 code.

| Group | Cases (each an input state and an expected class) |
|---|---|
| Plan | default answers on a clean state give the seven-step plan with a stable digest twice; unknown answer key; a field named like a secret; a retention request below the floor; `budget_refusal = warn` requested; a non-loopback door without SSO; a module requested (proposal only, zero writes); a compliant hand-made Host (no writes); a non-compliant hand-made Host (no writes, a closed-class diff); a finished setup (empty plan); a half-finished setup (only the remaining steps); a hostile comment in an existing Host file (plan identical to the same file without it); a symlink in a target path; a relative home |
| Check | compliant system ready; group-writable Host file; user-owned pins file; a cast Spirit with no budget entry; a secret value in the Host file; a SKIPPED leg; retention hand-edited below the floor after apply; policy unprovisioned; installed binary digest differing from the recorded manifest; Host file the loader refuses (exit 78); `ready_with_allowed_skips` |
| Protocol | run records scored by the evaluator: ready check but a manual step outside the declared prompts; agent says done at minute 10 and the harness check fails; three ready runs with medians at the Passable, Good and Excellent edges; one run over 45 minutes; a run whose clock started late |

## 11. Bounds and cost

Setup time is the figure being measured and has no earlier reading. Nothing here claims a time: the first timed run is the baseline. MAOS's own cost per setup is zero money (no provider call). The host agent's cost belongs to the operator's own agent. A real-agent timed run is a paid evaluation and waits for the operator's approval and ceiling (OD-5). The scripted follower and every golden case need no network except the harness's one release-host access for the bootstrap leg.

## 12. Slices and dependencies

Cross-epic ordering uses E35 ids and siblings only, because the index declares E44 after E35 (`T/tickets.toml`; check-ticket-tree `undeclared-after`). The E36, E37, E38, E41 and E43 prerequisites are named in each slice's `needs`.

| Slice | Owns | After | Delivery |
|---|---|---|---|
| 44.0 | E44-REQ-01 | E35 | The frozen golden set, the timed-run protocol and the evaluator |
| 44.1 | E44-REQ-02 | 44.0 | Answers, `inspect`, `plan`, the floors table, the key classification and its gate |
| 44.2 | E44-REQ-03 | 44.0, 44.1 | The environment check |
| 44.3 | E44-REQ-04 | 44.1, 44.2 | The privileged, idempotent apply and the receipt |
| 44.4 | E44-REQ-05 | 44.3 | Secrets, pins and the policy hand-off as operator-only steps |
| 44.5 | E44-REQ-06 | 44.3, 44.4 | The skill, its lint, the injection test and the scripted follower |
| 44.6 | E44-REQ-07 | 44.5 | Bootstrap routes, the key fingerprint check and the skill as a signed release subject |
| 44.7 | E44-REQ-08 | 44.5, 44.6 | The timed baseline and the release journey |

Eight slices, the contention points: 44.1, 44.2 and 44.3 share the new `setup` module and one verb row each; 44.4 edits `maos-secrets` callers only through the existing store API; 44.6 edits `packaging/release-subjects.json`, a file E36.7 also edits (merge order, not a dependency).

## 13. Not verified and unconfirmed

- How the operator policy file reaches the Host: no Host key names it today; E43 may add one. Until then the policy leg and 44.4's hand-off are the open point.
- Whether the `termios` feature of `rustix` changes `Cargo.lock`; if it does, a no-echo read is refused and the secret step reads the value only from a file descriptor the operator's shell supplies.
- Whether a new `setup` row keeps the frozen `--help` shape and `tests/verb_table_15_3.rs` green (`verbs.rs:58-79` is a closed enum).
- That the packaged Debian layout is root-owned with the modes the plan writes: the recipe was read, an installed package was not.
- How long a real agent takes, and whether any agent follows the skill without a manual step. No run exists.
- Whether `maos verify --offline` can run to PASS with no skip on a clean installed machine; its skip causes there were not measured.
- E36's `maosctl audit trust-file` and E43's `maos policy approve` are read from contracts and worktrees, not from the main line.
- Whether the release key channel (OD-4) exists in any form beyond the documentation sentence.
- Whether a container image is an honest "empty machine" for the timed reading: the precedent harness (`scripts/agent_run_22_7.sh:1-19`) uses a clean container; kernel, cgroup, `sudo` and systemd behaviour differ from a virtual machine, so each run states which it used.

## 14. Kernel ledger (AD-1)

Forecast 0 for every slice. The new code is in `maos-bin` (a `setup` module, verb rows), `xtask`, `kit/` and `packaging/`. The exit test is path-scoped: no E44 commit touches `crates/maos-kernel-core/` or `xtask/kernel-core-baseline.toml`.
