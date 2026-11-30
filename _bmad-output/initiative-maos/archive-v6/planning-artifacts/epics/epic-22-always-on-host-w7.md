# Epic 22 — The Always-On Host (W7)

**Status:** `backlog` — created by correct-course 2026-11-13 (`sprint-change-proposal-2026-11-13.md` §4–§6, operator-approved 2026-11-13). First epic of the Enterprise-Fit lane (Epics 22–26). The lane starts after `v1.0.0` (decision 1); one minor release per epic. `sprint-status.yaml` is authoritative for status.

**Wave:** W7; 9 stories, ≈ 10.5 median-story units `[INFERENCE]` · **Makes true:** One config file, one service, one image or chart; the standing cast returns after a restart; other systems can hand a Spirit work; the disk stays bounded.

**Closes:** FR77 (Host file and standing cast), FR76 (service, packaging), FR78 (directed task), FR71 (list, session), FR79 (bounded audit store), NFR-Ops-14 (image size and idle memory, values set at `22-3`), NFR-Onb-1 for agent authors (ex 21-11), journey J5, `prd/success-criteria.md:9` first 30 minutes (owner `22-8`; not measured at `v1.0.0`, claim boundary 6 of the proposal's §2); 21-3 AC6; 21-4 AC2's unregistered-variable finding; the J4 pair from the binary (ex 21-1 AC2 and AC3, ex 21-13). Re-owned rows: `deferred-work.md` F1–F5 (20-9 hosted-proof findings), `DiscardSuccessor` journals `SwapInFired`, spawned swap refuses a still-starting component, `LifecycleCallers` has no unwind cleanup, swap-invariant refusal has no WASM witness → `22-9` (rows and line numbers in §22-9); also `RELEASE-HOLDS.md` rows 13, 14, 15 and 17 (successor `22-9-wasm-form-residuals`, `e51b6877:121-123,125`), the candidates row 16 (`:124`) and 21-9 M1–M5 (closure matrix `:132`).

**Hermetic exit command (CI, no secrets; red until green):**

```
cargo test -p maos-journey-test --test journey_always_on   # 1 — Host boots from host.toml with Mira and Nash, Mira takes a task, the advisory reaches Nash under consent, restart keeps cast, memory and pending halt (22-8 AC1)
```

**Exit-block provenance (measured at `1a57035e`):**
- Line 1 — `journey_always_on` is created by 22-8 AC1. **HEAD: red** — no such test target (`ls crates/maos-journey-test/tests` has no `journey_always_on.rs`); `cargo test` exits non-zero. Green when the scene of 22-8 AC1 passes.
- Shape: one `cargo test` line with a trailing `#` comment; no secret, key, human, wall-clock or network. The first-30-minutes measurement (22-8 AC3) is an operator-lane leg and is not in the exit.

**Kernel-Δ:** forecast 0, except the `22-9` rows (+10…+22 tokei under the recommended rulings: `DiscardSuccessor` +2…+6, the carried F6-revert row +8…+16 under D-22-9-03 A, F3 0 under D-22-9-07 B; +2…+32 over every option). Measured at landing: +11 (22143 → 22154), implemented at the recommended answers and awaiting operator confirmation.

**Lane rules (proposal §4, binding for Epics 22–26).** (1) Adapters stay outside the kernel behind existing ports; `24-3` is the only kernel-touching story. (2) No new `xtask` gate; an exit is a `cargo test` target or a `maos` verb created by a named AC. (3) One hermetic exit per epic. (4) Each external standard is pinned by version in its story, which re-reads the specification. (5) A control is wired or it is labelled. (6) Each epic is preflighted at the previous retrospective.

**Confidence rules.** Rules 1–11 are those printed in `epic-21-multi-host-on-live-substrate-w6.md` under **Confidence rules** and **Confidence rule 11**; they bind here and are not repeated.

**Risks (proposal §4).** `22-6` must rotate the audit store without weakening log-before-deliver or the detector that assumes row ids only grow. T3 Workers need rootless podman, which a pod does not give by default, so `22-3`'s chart excludes them. Assurance stays AI-agent review only.

---

## Stories

| Key | Story | Closes · size |
|---|---|---|
| `22-1-host-config-and-standing-cast` | Host configuration file and standing cast | FR77; 21-3 AC6; 21-4 AC2 · L |
| `22-2-service-mode-and-probes` | Service mode and probes | FR76 (service) · M |
| `22-3-image-compose-and-helm` | Image, compose file and Helm chart | FR76 (packaging), NFR-Ops-14 · M |
| `22-4-directed-task-ingress` | Directed task ingress | FR78 · M |
| `22-5-agents-list-and-session-view` | Agents list and session view | FR71 (list, session) · M |
| `22-6-bounded-audit-store` | Bounded audit store | FR79 · M–L |
| `22-7-domain-spirit-kit` | Domain Spirit kit | NFR-Onb-1 for agent authors (ex 21-11) · M |
| `22-8-always-on-scene` | Always-on scene | J5; first 30 minutes; J4 pair from the binary (ex 21-1, 21-13) · M |
| `22-9-wasm-form-residuals` | WASM form residuals | The 21-9 rows moved by the proposal's §2 · M |

AC1 is the command and what the operator observes. `bmad-create-story` re-measures every cite and may tighten, not add uncited ACs.

### 22-1-host-config-and-standing-cast — Host configuration file and standing cast

*Closes · Δ:* FR77; 21-3 AC6 (region against the cohort manifest); 21-4 AC2's unregistered-variable finding · size L · kernel-Δ forecast 0. Writes the new ADR for the Host configuration file and architecture §11.6 "Standing Host (server)" in `11-deployment-topologies.md` (`22-3` completes it).

- *HEAD at `1a57035e`, cites re-measured at `eba34d1f` (22-1 creation, 2026-11-23; OLD→NEW table in `22-1-host-config-and-standing-cast.md`):* `maos run <topology>` enters a continuous serving loop with a safe shutdown on ctrl_c/SIGTERM (`crates/maos-bin/src/main.rs:6320-6335`). Configuration is spread over 127 `EnvVar {` entries in `crates/maos-bin/src/env_contract.rs`, `~/.config/maos/operator.toml` (`crates/maos-kernel-core/src/security/operator_config.rs:58-63`) and `<home>/config.toml` (`crates/maos-bin/src/crypto_provider.rs:64`). No restore of Spirits loaded over the door was found `[INFERENCE: grep-negative]` — `rg -i 'restore|rehydrat|auto.?load' crates/maos-bin/src` returns 106 lines at `eba34d1f` (80 at `1a57035e`); by their symbols they name backup restore, hot-swap and manifest restore, not a boot-time cast restore, and they were not each read. `MAOS_OPERATOR_HTTP_ENDPOINT` is read as `ENV_ENDPOINT` (`crates/maos-cli/src/door_client.rs:32`) and is absent from `env_contract.rs` (`grep -c` = 0). Region: `Region::resolve_home` (`crates/maos-domain/src/region.rs:89`, env read `:97`) and `TeamEntry.region` (`crates/maos-cohort/src/manifest.rs:156`).
- *Correction at application, 2026-11-13 (the proposal's §1 said the grep above returns 0 and that only the topology file's cast returns; both are wrong):* a restart already brings back **installed** Spirits on two roots. The daemon enumerates the installed manifests when it is a shell root or a serving root with no run arguments and no `MAOS_ONE_SHOT` (`crates/maos-bin/src/main.rs:4485-4491`) and boots each one through `InstalledSpirits::boot` (`main.rs:4555-4556`; `crates/maos-bin/src/installed_spirits.rs:16`). Under `maos run <topology>` that list is empty (`main.rs:4487`), so only the topology's Spirits return. Whether a Spirit loaded with `maosctl load` and never installed survives a restart was not measured. The story therefore starts from two existing boot paths (topology, installed set) and gives them one declared source; it is not a first restore mechanism.
- **AC1 (command).** `maos serve --config <host.toml>` boots the Host and the Spirits the file names; after a kill and restart the same cast is running, read back by `maosctl agents`.
- **AC2.** Every setting has one documented key; the environment overrides a key and never replaces the file; a `MAOS_*` read with no key or registry entry fails a test (the 21-4 AC2 finding: `MAOS_OPERATOR_HTTP_ENDPOINT`, `crates/maos-cli/src/door_client.rs:32`).
- **AC3.** An invalid file, or a region that disagrees with the cohort manifest (21-3 AC6), is a typed boot refusal.
- **AC4.** `maos run <topology>` keeps working.

### 22-2-service-mode-and-probes — Service mode and probes

*Closes · Δ:* FR76 (service) · size M · kernel-Δ forecast 0.

- *HEAD at `1a57035e`, cites re-measured at `7b40a0da` (main) and `00696863` (22-1 branch) at 22-2 creation, 2026-11-23; OLD→NEW table in `22-2-service-mode-and-probes.md`:* no systemd unit: `rg -il 'systemd|ExecStart' packaging docs/runbooks docs/maos.dev` = 0 on both trees; `packaging/` holds `deb`, `rpm`, `homebrew` and `aur` recipes. No `maosctl status` verb (`crates/maos-cli/src/cli.rs`; the only `Status` is the nested `OrchestratorOp::Status`, `:873`). `GET /v1/daemon` reports `audit_degraded`, which is set only when the cap-audit channel closes (`crates/maos-capability/src/cap_audit/mod.rs:70-75`); it does not test that the audit store is writable.
- **AC1 (command).** The deb and rpm install a systemd unit; `systemctl start maos` serves and `stop` drains.
- **AC2.** `maosctl status` exits 0 only when the daemon answers and its audit store is writable, so an exec probe needs no unauthenticated route.
- **Not in scope.** The unbounded local Worker join at shutdown (`RELEASE-HOLDS.md:89` row 11; was `:85`), which is kernel lifecycle work.

### 22-3-image-compose-and-helm — Image, compose file and Helm chart

*Closes · Δ:* FR76 (packaging), NFR-Ops-14 · size M · kernel-Δ forecast 0. Completes architecture §11.6.

- *HEAD at `1a57035e`, cites re-measured at `7b40a0da` at 22-3 creation, 2026-11-23 (OLD→NEW table in `22-3-image-compose-and-helm.md`):* the image has an entrypoint (`Dockerfile:21`, volume `:20`; were `:20`, `:19`) and no documented run (`rg -i 'docker run|compose' docs/maos.dev/run-maos.md docs/runbooks` = 0). No Helm chart (`packaging/helm` absent). The binary bound is stated only for the release binary: 39,069,022 B in `tests/integration/release-size-limit`, read at `xtask/src/prepush.rs:20` and checked at `:641-682` (was 35,651,584 B at `prepush.rs:509`); idle memory and image size are not measured (`discipline.yml:4885` prints the image size and asserts nothing). The tag workflow already builds and pushes a `linux/amd64,linux/arm64` image to `ghcr.io` with `packages: write` (`.github/workflows/container.yml:85`, `:117-127`), but every publication step waits for the Docker Hub secrets (`:13`, `:88`). The runtime image holds `maos` and `maos-wasm-runner` only (`Dockerfile:16-17`), so it has no `maosctl`.
- **AC1 (command).** The release publishes a multi-arch image to the GitHub registry (the push exists, `container.yml:117-127`; its gating is D-22-3-02); a compose file runs a Host with a persistent home.
- **AC2.** `packaging/helm/maos` deploys a Host with a persistent volume and `host.toml` plus secrets from values; the door stays loopback.
- **AC3.** Image size and idle memory are measured and written into NFR-Ops-14.
- **AC4.** The chart states that T3 Workers are not supported in a pod.

### 22-4-directed-task-ingress — Directed task ingress

*Closes · Δ:* FR78 · size M · kernel-Δ forecast 0. Writes the ADR-062 amendment (with `24-1`).

- *HEAD at `1a57035e`; cites corrected at `2e1e3d02` (22-4 story OLD→NEW, operator-confirmed 2026-11-23):* the door's Spirit commands are `spirit_command` (`crates/maos-control/src/lib.rs:1526-1648`, `"start"` `:1534` … `"hot-swap-precheck"` `:1631`); two text-carrying routes exist, `pick` (`:1551-1574`) and `POST /v1/orchestrator/{id}` (`:1350-1365`), but neither returns a result, so no door route hands a task and reads an answer. The shell reaches installed Spirits only inside its own process (`crates/maos-shell/src/lib.rs:548-549`, trait default `:286-288`, `dispatch_installed`); the turn is `installed_spirits.rs:187-282`.
- **AC1 (command).** `maosctl ask <spirit> "<text>"` returns a task id; `maosctl task show <id>` returns the result or the halt that stopped it.
- **AC2.** The door route is a new `OperatorCommand`, so it gets an operation id and a completion row.
- **AC3.** A Spirit that is not running is a typed refusal. Network callers arrive through `23-5`, not through the door.

### 22-5-agents-list-and-session-view — Agents list and session view

*Closes · Δ:* FR71 (list, session) · size M · kernel-Δ forecast 0.

- *HEAD at `1a57035e`; cites corrected at `2e1e3d02` (22-5 story OLD→NEW, operator-confirmed 2026-11-23):* `GET /v1/daemon` exists (`crates/maos-control/src/lib.rs:1183-1200`) and its only CLI consumers are the branch-only `maosctl agents` (22-1) and `maosctl status` (22-2) (`rg -c 'v1/daemon|daemon_status' crates/maos-cli/src` = 0 on main); the in-flight task ledger is `task_assignments_in_flight` (`crates/maos-kernel-core/src/scheduler/control_block.rs:404`, init `:483`; record `crates/maos-domain/src/ports/task.rs:11-23`, which has no start time); `crates/maos-bin/src/delegation.rs:719,788` are the host-B intake (`accept_inbound` `:660`) and outcome (`journal_inbound_outcome` `:768`) rows and call `deliver_typed(frame, 0, None)` by operator ruling D-20-3c-03 A (2026-11-01); the host-A sites `:459` and `:590` already name their emitter since 20-3c AC6.
- **AC1 (command).** `maosctl agents` prints one row per Spirit: id, pid, state, form, originator, current task, age, and spend (FR71, `prd/functional-requirements.md:118`; source in Dependencies). Sources: `GET /v1/daemon` (`crates/maos-control/src/lib.rs:1183-1200`) and a new read route over the in-flight ledger (`crates/maos-kernel-core/src/scheduler/control_block.rs:404`); no such route exists today (D-22-5-02).
- **AC2.** `maosctl agents show <id>` renders that pid's log rows; `--follow` polls.
- **AC3.** Host-A delegation rows (`crates/maos-bin/src/delegation.rs:459`, `:590`) journal at the emitter's pid (20-3c AC6). The host-B intake and outcome rows (`delegation.rs:719,788`) stay at pid 0 by the standing operator ruling D-20-3c-03 A, pinned at `crates/maos-bin/tests/two_host_delegation_2b.rs:596-597`; corrected 2026-11-23 (D-22-5-09 A), no code change.

### 22-6-bounded-audit-store — Bounded audit store

*Closes · Δ:* FR79 · size M–L · kernel-Δ forecast 0. Writes the new ADR for audit-store rotation.

- *HEAD at `1a57035e`; cites corrected at `2e1e3d02` (22-6 story OLD→NEW, operator-confirmed 2026-11-23):* the Transparency Log is never pruned (the only `DELETE FROM transparency_log` is a test, `crates/maos-audit/src/backup.rs:286-289`), but forget rewrites bodies in place (`transparency_log.rs:1735`); the only `VACUUM INTO` is the transient SIEM snapshot (`enterprise_identity.rs:426`) and no retention exists. The escape detector's exactly-once paragraph is `crates/maos-bin/src/escape_detector_consumer.rs:15-22` (quote at `:18-19`; cursor start `:263-266`, advance `:202`; read `crates/maos-escape-detector/src/lib.rs:273-306`). It is not the only consumer that assumes ids only grow: the progress stamper (`supervision.rs:3251-3254`), forget `through_rowid` (`erasure/proof.rs:136-146`, `operator_door.rs:2600-2625`), the ratification seq (`maos-audit/src/lib.rs:540-577`) and the forget sweep windows (`transparency_log.rs:1930-1960`) do too.
- **AC1 (command).** A retention policy rotates the Transparency Log's sealed prefix into a signed segment; under D-22-6-02 A the live file and its insertion-id sequence continue, so "a new segment" is the logical one. `maosctl audit verify-bundle` accepts each segment alone; it gains a segment schema, because today it reads only `maos.audit-bundle.v1` JSON (`crates/maos-cli/src/cli.rs:620-631`, `sealed_export.rs:336-375`).
- **AC2.** A query that spans segments reads them in order.
- **AC3.** Log-before-deliver holds across a rotation, and the escape detector's cursor (`crates/maos-bin/src/escape_detector_consumer.rs:15-22`) survives it; both have a planted red.

### 22-7-domain-spirit-kit — Domain Spirit kit

*Closes · Δ:* NFR-Onb-1 for agent authors (ex 21-11, simplified) · size M · kernel-Δ forecast 0. D-21-PF-21 and D-21-PF-22 are superseded.

- *Scope (proposal §2, row 21-11).* The kit, a working `maos-spirit validate`, one domain Spirit example, three recorded agent runs. No N=12 trial and no clean-VM attestation; the human-denominator legs of the gate are deleted, not extended.
- *HEAD at `1a57035e`, cites re-measured at `b7e8a5d5`:* `maos-spirit validate` and `inspect` exit 1 (`crates/maos-spirit-cli/src/bin/maos-spirit.rs:107-114`, "not yet implemented": validate `:107-110`, inspect `:111-114`). `check-third-party-trial`: N=12 floor `xtask/src/check_third_party_trial.rs:538` (`:538-543`), ≥10 successes `:453-456`, `Participant` has no author-kind field (`:34-43`); the other human-denominator legs are the strata counts (`:19-31`, `:36`), the stratum derivation and floors (`:459-514`, `strat_floors` `:493-499`) and the Wilson CI (`:63-80`, `:516-534`, `:586-587`); it is enrolled at `.github/workflows/discipline.yml:284-294` (comment `:284-290`; outputs `:146`; summaries `:5424`, `:5466`, `:6054`; required list `:5951`) and in `xtask/gate-registry.toml:100`, `:292-296`, `xtask/prepush.rs:70`, `xtask/release-ready-required.toml:142`, `check_ship_gate_completeness.rs:28`. Kit sources: only `templates/spirit-ts` can meet AC1 (`templates/spirit-rust` is `rust-inproc`/T0/`local`, `manifest.toml:7-8`, `:30`, a form the registry refuses, `crates/maos-registry/src/admission.rs:247-249`, and a native class is not directable, D-22-4-03 A); `docs/maos.dev/write-a-spirit.md` is the Rust path and keeps its pinned line (`nfr_onb_1_gate.rs:34`).
- **AC1 (command).** An agent given only the shipped kit generates, builds and componentizes a domain Spirit from `templates/spirit-ts`, signs and publishes it (`maos-spirit publish` does both in one step, `publish.rs:97-160`), installs it (`maosctl spirit install`) and loads it (`[[host.spirits]] installed = "<name>"` under `maos serve`, 22-1; not `maosctl load`, which is in-process only, `main.rs:10744`), and it answers `maosctl ask`.
- **AC2.** `maos-spirit validate` works (it exits 1 today, `crates/maos-spirit-cli/src/bin/maos-spirit.rs:107-114`). Two admission gates exist, install and boot, and `maos-spirit-cli` can reach only the install one (`maos-bin` depends on `maos-spirit-cli`, `crates/maos-bin/Cargo.toml:86`); `validate` therefore reuses the install gate and mirrors the boot gate's manifest checks (D-22-7-04).
- **AC3.** Three agent runs are recorded with their transcripts and labelled as agent-authored.
- **AC4.** The human-denominator legs of `check-third-party-trial` are removed.

### 22-8-always-on-scene — Always-on scene

*Closes · Δ:* journey J5; `prd/success-criteria.md:9` first 30 minutes (operator-lane leg); the J4 pair from the binary (ex 21-1 AC2 and AC3; ex 21-13, not created) · size M · kernel-Δ forecast 0 (`spirits/`, `maos-bin`, `maos-journey-test`).

- *Scope (proposal §2, rows 21-1 and 21-13).* From 21-1, AC2 (inference seams) and AC3 (in-process router) are kept; AC1's 50-incident cassette and closure-rate line are cut, so the J4 closure rate stays not measured. The cassette-source choice moves with the story (2026-11-12 proposal §12). The first-30-minutes measurement is owned here (2026-11-12 proposal, ruling on item 1).
- **AC1 (command).** `cargo test -p maos-journey-test --test journey_always_on` boots from `host.toml` with Mira and Nash, hands Mira a task, sees her advisory reach Nash through the in-process router under typed-intent consent, restarts the Host, and finds the cast, the memory and a pending halt intact. This AC creates exit line 1. "Intact" is defined by the story (a SIGTERM drain closes a pending halt with a `planned_unload` receipt and the registry is in memory, `supervision.rs:125-131`, `halt/mod.rs:101-115`, so a pending halt is carried over at boot, D-22-8-05; Mira and Nash had no durable memory, so "the memory" is Mira's per-subject record, D-22-8-06).
- **AC2.** Mira and Nash gain inference seams (21-1 AC2) and the topology loader gains the router (21-1 AC3). The two carried ACs, cites re-measured at `1a57035e` and corrected at `b7e8a5d5` (`main.rs` cites at that commit; `f9089003` differs by a few lines):
  - *21-1 AC2.* A prompt→`AnomalySignal` adapter feeds Mira (`spirits/mira/src/lib.rs:274` `diagnose(&AnomalySignal)` takes a signal, not a prompt); Mira and Nash gain inference seams (`grep -cE 'Inference|provider' spirits/mira/src/lib.rs spirits/nash/src/lib.rs` = 0 for each): manifests gain `[capabilities.required] provider.complete` (the section Butler already declares, `spirits/butler/manifest.toml:19-21`, so no manifest-schema change); the Decision-I smoke assertions are inverted (`spirits/mira/tests/spirit_smoke.rs:99-103, 128-133`; `spirits/nash/tests/spirit_smoke.rs:89-92`) and the manifest comments updated (`spirits/mira/manifest.toml:17-18`, `spirits/nash/manifest.toml:14-15`); the topology `LoadedSpiritKind::Mira`/`Nash` arms (`crates/maos-bin/src/main.rs:6070-6119`; Mira gets only the `EpistemicScalarPort` adapter, `:6094-6115`) wire the deferred inference port as 18-1 does for Butler, with the Researcher arm (`Some(LoadedSpiritKind::Researcher)`, `:6806`) as the template, under the 15-6 selector; provenance: `spirits/mira/manifest.toml:67-68` (`covered_model_id = "maos.mira.deterministic-diagnostic-v1"`) is updated to the recorded model, and `spirits/nash/manifest.toml` gains a `[model_provenance]` section (it has none, `grep -c model_provenance` = 0). Spirit code is uncharged (`xtask/src/kloc_check.rs:303-304`, `-e spirits`).
  - *21-1 AC3.* The `maos run` topology path routes Mira's advisory to Nash through an in-process `LoopbackA2ARouter`, new in the topology loader: today the topology arms (`crates/maos-bin/src/main.rs:6070-6119`) load both Spirits into one scheduler with no router between them, and every `LoopbackA2ARouter::new` site in `main.rs` is inside a smoke function (`:14465, 14523, 14592` in `smoke_a2a_loopback_6_3`, fn `:14388`; `:14723` in `smoke_a2a_consent_vocab_8_7`, fn `:14660`; `:14908` in `smoke_a2a_fail_closed_8_8`, fn `:14853`). The template is `smoke_a2a_consent_vocab_8_7` (`:14660`; `ADMIT_INTENT = "diagnosis-handoff:read-only-evidence"`, `DENY_INTENT = "code-mutation-directive"`, `:14678-14679`; loopback in-process, the J3 daemons already prove TCP). Peer configs come from a new `[[topology.a2a_peers]]` section of the topology file (the parser rejects unknown keys, `spirits/topologies/j4-mira-nash.toml:4-5`; allowlists are not manifest fields, `spirits/nash/manifest.toml:16-17`) carrying each Spirit's `accept_allowlist`. A second topology `spirits/topologies/j4-mira-nash-deny.toml`, whose Nash allowlist excludes the advisory intent, produces the kind-22 `RuptureReason::IntentAllowlistMismatch` row (`crates/maos-domain/src/frame.rs:415`). `A2ARouterCore::handle_intake` (`crates/maos-a2a-core/src/router.rs:1287`) emits that row only to an installed rupture sink (`router.rs:1560-1587`, `:410`), and `LoopbackA2ARouter` cannot install one (`crates/maos-a2a/src/adapter.rs:37-71`), so the scene installs `CohortRuptureLogSink` (`digest.rs:392-406`) through a new `LoopbackA2ARouter::install_rupture_sink` passthrough; `crates/maos-journey-test/tests/journey_j4.rs:116` (`j4_earned_consent_rupture_typed_oracle_deferred`, `:118`) is un-ignored against it. Accept path first, deny path second.
- **AC3.** Operator lane, never blocking and never in the exit: a blank-context agent deploys the released image and completes one task in 30 minutes or less. This is the first-30-minutes measurement of `prd/success-criteria.md:9`.

### 22-9-wasm-form-residuals — WASM form residuals

*Closes · Δ:* the 21-9 rows moved by the proposal's §2 (21-9 AC10 and the part of AC11 that is not the FR11 row), plus `RELEASE-HOLDS.md` rows 13, 14, 15 and 17 and the candidates row 16, and 21-9 M1–M5 · size M · kernel-Δ forecast +10…+22 tokei under the recommended rulings (`DiscardSuccessor` +2…+6, F6-revert +8…+16 under D-22-9-03 A, F3 0 under D-22-9-07 B; +2…+32 over every option; the earlier +2…+16 omitted the carried F6-revert row), measured at landing: +11 (22143 → 22154), awaiting operator confirmation.

- *Rows (titles as in `deferred-work.md`; line numbers re-measured 2026-11-23 in the docs worktree copy, which carries the dispositions; the copy at main `e51b6877` is 21 lines lower: F1–F5 `:1740-1744`, `DiscardSuccessor` `:1666`, still-starting `:1678`, `LifecycleCallers` `:1722`, swap-invariant `:1762`, FR11 `:1686`; the proposal printed `:1738-1742` and `:1760`).* The FR11 row "A hot-swapped spawned successor writes no FR11 archive record" (`:1707`) stays with `21-9-wasm-host-default-on` for GA.

| Row | Title | What 21-9 AC10 / AC11 specify |
|---|---|---|
| `:1761` | F1: a denied `author()` in the shipped TypeScript example ends the session with `OutOfFuel` | The denial declines without `OutOfFuel` (runner fuel 10,000,000, `crates/maos-bin/src/main.rs:2586-2590`, value `:2589`; runner default `crates/maos-wasm-host/src/runner.rs:164`) |
| `:1762` | F2: the successor's `swap-in` `console.log` never reaches `spirit.diagnostic` | Pre-warm `console.log` journaled as `spirit.diagnostic` (`Prewarm::next_stdout`, `crates/maos-bin/src/spawned_lifecycle.rs:236-238`; the drop is in `next_stdout_on`, `:317`) or the README claim corrected |
| `:1763` | F3: for a spawned Spirit under `maos run`, `idle` fires once per quiescence and nothing re-arms it | Re-arm decided (`crates/maos-kernel-core/src/scheduler/idle_watchdog.rs:126-128`) or documented as once per quiescence |
| `:1764` | F4: shutdown-time `lifecycle_session_ended` panic caught by the telemetry pump | A trigger after session end is dropped like BUSY. The row quotes `supervision.rs:2749` from the run-43217945522 log; the site is `crates/maos-bin/src/supervision.rs:2905` (`panic!("lifecycle_{code}")` with `SESSION_ENDED`, `spawned_lifecycle.rs:23`), and the BUSY drop it should mirror is `:2898-2904` |
| `:1765` | F5: a guest `setTimeout` (positive monotonic-clock deadline) is expected to panic the T2 runner | Guest timers supported or refused typed, with an external-deadline witness (`crates/maos-wasm-host/src/runner.rs:382-393`, driverless ambient runtime `:390-392`) |
| `:1687` | The `DiscardSuccessor` consumer hard-codes the journaled phase `SwapInFired` | The abort row journals its real phase (`crates/maos-kernel-core/src/hot_swap/saga.rs:128-130`; raised at `hot_swap/coordinator.rs:433-445` in phase `SnapshotTaken` (`:344`), and at `:475` and `:613` in phase `SwapInFired` (`:463`)) |
| `:1699` | A spawned swap waits for a component that is still starting | The door waits for readiness (D-21-PF-15 A, already ruled A) or the retry stays documented; the open point is the bound: the pre-warm wall (90 s, `spawned_lifecycle.rs:32`) exceeds the upgrade route's 30 s (`crates/maos-control/src/lib.rs:282`, `:507`), see D-22-9-10 |
| `:1743` | `LifecycleCallers` has no unwind cleanup and its joins are bounded, not guaranteed | `LifecycleCallers` (`spawned_lifecycle.rs:1234-1281`; run arm `main.rs:7082`, `:7400`) gets an unwind guard |
| `:1783` | The swap-invariant refusal has no WASM-component witness | One `swap_invariants` vector in `spawned_swap_20_9` (`crates/maos-bin/tests/spawned_swap_20_9.rs`, which exists: 27 tests at creation, budget exception 450 s `xtask/test-budgets.toml:48-52`; it holds no `swap_invariants` vector today) |

- **AC1 (command).** The rows above are each closed with its witness or kept with a stated reason, as 21-9 AC10 and AC11 specify.

## Dependencies

- `v1.0.0` is tagged and the Epic 21 retrospective preflights this epic (lane rule 6). `22-1` opens the epic (proposal §7 step 5).
- Host file and model choice (2026-11-12 proposal, ruling block item 5): the Host file that `22-1` adds carries no model-default key; the served model stays manifest pin > profile `default_model` > `Unconfigured`.
- Spend figures for `22-5` come from story S2 of the reasoning-model adapter, which lands before GA. The adapter's later stories (Epic 27, keys assigned at their own story creation) run beside this lane, with no order against it.
- `22-7` and `22-8` use `maosctl ask` from `22-4`; `22-8` AC1 boots from the Host file of `22-1`; `22-8` AC3 deploys the image of `22-3`. `22-9` follows `21-9-wasm-host-default-on`, which keeps the GA rows. Only installed WASM-component cast members can be asked (D-22-4-03 A): Mira is a native class, topology members are in-process only (`crates/maos-bin/src/main.rs:5993`) and no native class handled a `TaskAssign` at `b7e8a5d5`. The earlier text, that `22-8` AC1's task goes to a component Spirit and a native class gets a typed 409 `spirit_not_directable`, contradicts J5 (`prd/user-journeys.md:315`: "hands the diagnostic Spirit a task") and `RELEASE-HOLDS.md:128` (B3 successor: "`22-8-always-on-scene` (adds the native leg for Mira and Nash)"). `22-8` adds a native directed leg for Mira (D-22-8-02/03 A, implemented at the recommended answers, operator confirmation pending); Nash and every other native class stay a typed 409 `spirit_not_directable`.
- `23-5` brings network callers to the task path of `22-4`.
- Open D-row for this preflight (proposal §10): the numbering of the lane's minor releases, because "v1.1" and "v1.5" already name PRD phases with other content.
- **2026-11-25:** No numbered ID, option set, or recommendation is recorded for this release-numbering D-row here or in the proposal §10. The one-minor-release-per-epic policy stands, but no release number is inferred from the operator's “as recommended” ruling. A tag or release cut requires a separate explicit operator go.
- Architecture: §11.4 and §11.5, owed since `15-full-spectrum-v2-2.md:129`, are outside this lane; the gap goes to the Epic 21 retrospective.

## Operator rulings 2026-11-24

- "kernel limit increased. non-kernel limit removed. 22 and 23 as suggested." Stories 22-7, 22-8 and 22-9: every D-row CONFIRMED as recommended (stories stay `review`, PR #55). 22-9 AC9 (D-22-9-09) is option B: guest timers unsupported, typed refusal `guest_timers_unsupported`, after the hosted T2 SIGSEGV of option A (`d9b42530`; RELEASE-HOLDS 22-9.h).
- The 22-9 kernel growth (+11 tokei, 22,143 → 22,154; physical 28,324 → 28,339) is approved; the kernel limit is raised (alarm 22,000 → 23,000, row 23,000 → 24,000 tokei). Non-kernel per-crate kloc ceilings are removed (decision 11, WP-23, executed after PR #55 merges), including the per-story ceiling raises this epic recorded.
- Epic 23 preflight (`epic-23-preflight-2026-11-24.md`): every D-row confirmed as recommended; D-23-1-03 narrows the epic's AC3 wording ("tokens live in the `SecretStore`"): confirmed.
- Not answered, still open: container publication (DOCKERHUB_* or GHCR-only) and the 21-4 small decisions (I14 owner, OQ-11, D13, D4a, 21-9 AC8e witness, 21-10 AC10/I9 caller, 27-1).
