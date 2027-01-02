---
title: "Epic 42 Measured oversight: halt and stop — technical design"
template: arch-epic
version: 1.1.0
status: proposed
created: "2026-12-25"
revised: "2026-12-25"
companions: [contract.yaml]
sources:
  - ../epic-42-measured-oversight-halt-and-stop.md
  - ../../../initiative-proven-composable-host.md
  - ../../../prd-proven-composable-host/prd-proven-composable-host.md
  - ../../../arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - ../../epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml
  - ../../epic-39-reachable-from-other-substrates/arch-epic-epic-39-reachable-from-other-substrates/contract.yaml
  - ../../epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml
---

# Measured oversight: halt and stop — technical design

Winston's design for [the epic](../epic-42-measured-oversight-halt-and-stop.md); [contract.yaml](contract.yaml) holds the shapes and the stories are in [tickets.toml](../tickets/tickets.toml) with one file per slice. The binding parents are spine AD-1, AD-11, AD-12 and AD-13 (with AD-4, AD-5, AD-9 and AD-15). **Nothing is built.** The six operator choices (section 3) were **Decided by the operator, 2026-12-25**, each as recommended. Everything else is the architect's engineering decision inside the spine, with its reason (section 2).

**v1.1.0** answers the independent review `FableAnchor` (eleven findings; section 19 says what each changed and where I disagree). Code was read on 2026-12-25 in the main-line tree `/home/lunarpulse/dev_ws` (paths with no prefix are relative to it), in the evidence worktree `/mnt/build/wt/36.6` and in the task-store worktree `/mnt/build/wt/e43` (read only; both prefixes are written out). Every outside fact carries its link and the date it was read. Section 18 lists what could not be confirmed. **No build, test, benchmark, container or model call was run.** Every time and size that is not a quotation of code is a planning constant, labelled as one.

## 1. What the code does today

The PRD's starting line for this epic is out of date in four places, and the design starts from the code.

**Halt.**
- Five Spirits carry an `[epistemic_policy]`, not one: `spirits/butler/manifest.toml:81`, `spirits/mira/manifest.toml:86`, `spirits/researcher/manifest.toml:118`, `spirits/orchestrator/manifest.toml:47`, `spirits/hello-spirit/manifest.toml:37`. The PRD OKR-5 "today" cell (line 73) says only one Spirit can raise a halt and spine line 181 says "today only Mira". That is a **Source conflict** and is in the epic Notes.
- The kernel mechanism is `WorkingMemoryOrchestrator::process_scalar_write` (`crates/maos-kernel-core/src/capability/working_memory/orchestrator.rs:53`) and `invoke_halt` (`:85`; `crates/maos-kernel-core/src/halt/mod.rs:526`): a log row, a journal row, the pending-registry entry, a receipt. A log id collision is a panic by design (`halt/mod.rs:571`, "MAOS I2: halt id collision"), so a collision stops the Host process.
- A halt is a record and a pending state. A grep for callers of the pending state found readers only (`halt_metadata_for_spirit` at `halt/mod.rs:417`, read by `crates/maos-bin/src/directed_task.rs:1272`, `operator_door.rs:2593`, `memory/self_telemetry.rs:130`; the Orchestrator root at `orchestrator_root.rs:342`); I found no writer of a fence. Spine line 181 says a halt "is still enforced". Whether anything fences a Spirit on a pending halt is **unconfirmed** and is OD-3.
- `halt_carry.rs` re-admits an unresolved halt after a restart (`crates/maos-bin/src/halt_carry.rs:1-12`); E43 stores a task state `halted` read from the registry in memory only (E43 `contract.yaml:152-154`, in `/mnt/build/wt/e43/_bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/`).

**Halt accuracy is already measured, in a form that cannot carry the claim OKR-5 needs.**
- `maos eval halt --class <butler|researcher|orchestrator>` exists (`crates/maos-bench/src/halt_eval.rs:102`; `crates/maos-bin/tests/eval_halt_18_2.rs`). Each class has a 30-row corpus with 15 expected halts and 15 solvable rows (counted with `jq`). Floors: precision 0.85, recall 0.90 (0.70 for two classes) (`crates/maos-eval/src/onboarding_gate_corpus.rs:60-65`).
- Each row stores `expected_halt` and `observed_halt` in the corpus file itself, and the scorer reads the observation from the row unless an observation map is given (`onboarding_gate_corpus.rs:449-461`).
- The Orchestrator cassette says `provenance: seed`, `model_id: hand-authored-seed` (`crates/maos-journey-test/cassettes/j1/orchestrator-halt-corpus-v0.1.json`): no model produced those numbers. The Researcher class is labelled not model driven (`halt_eval.rs:118-128`). Only Butler's cassette is a live record (`claude-haiku-5-5`, 2026-11-15).
- Butler's precision went from **0.652 (15 of 23) to 1.0 on the same 30 rows** after a prompt change (commit `70dba5c9`; `spirits/butler/eval/floors.toml:60`), with a 7-row train split. Whether the 30 evaluation rows guided the prompt edits is not recorded in what I read. With 15 halts and 15 of 15 right, the Wilson lower bound is **0.796**, and each floor stays at its spec minimum because of it (`floors.toml:12-13`).
- **Most of Butler's halts are arithmetic.** "Calendar-conflict recall is arithmetic: `belief_variance` is computed by the Spirit and the kernel compares it; the model cannot miss it" (`floors.toml:30` and the story 18-2 D-18-2-02): 12 of the 15 expected halts were of that kind, 3 were preference drift. Only the remaining stratum depends on the model. A figure pooled over both reads better than the model deserves.
- The measured result file "lives OUTSIDE git, in the local evidence archive only" (`floors.toml:8-10`); the repository alone cannot reproduce the 1.0.
- Who wrote each corpus's rows and how is not recorded in what I read. **Unconfirmed.**
- The evaluation protocol reports a **mean over k live repeats** with a Wilson interval (`docs/research/spirit-evaluation-protocol.md:5`); production takes one completion.

**Stop.**
- `maosctl stop` writes one journal row and "the supervisor that consumes the journal to actually signal a running Spirit ships at Epic 5" (`crates/maos-cli/src/cli.rs:54-58`). The effective verb today is `maosctl revoke-token` (`cli.rs:111-117`): revoke the token, return `worker_stopped` for the one Worker bound to it (`crates/maos-bin/src/operator_door.rs:2934-2985`) through `stop_binding_by_token`, which matches **one** binding (`crates/maos-bin/src/supervision.rs:2147-2153`).
- **A kill signals the direct child only.** `signal_kill` is `pidfd_send_signal(child.pidfd(), KILL)` on the Worker's own pid (`supervision.rs:3768-3779`). The module header records that "real agent CLIs fork", with a grandchild still holding the pipe 10 s after the kill (`:20-27`). The container path tears the whole container down (`crates/maos-kernel-core/src/lifecycle/cli_wrapper/runtime.rs:607-617`), but the `Plain` and `Sandboxed` paths call `child.kill()` on the direct child (`runtime.rs:619-622`). No Worker is made a process-group leader: `base_command` sets none (`runtime.rs:724-732`) and a grep of `crates/` finds `process_group` only in the MCP stdio transport (`crates/maos-mcp/src/transport/stdio.rs:66`). A cgroup exists for a sandboxed Worker only when resource limits are set and a delegated cgroup is writable (`crates/maos-kernel-core/src/security/sandbox/linux.rs:127-145`, `:493-523`).
- Without a pidfd (macOS, or `pidfd_open` failing) a stop cannot signal the child at all: "`maosctl unload worker` marks the binding stopped while the process runs to its own exit" (`supervision.rs:36-47`).
- No `PR_SET_PDEATHSIG` or equivalent exists in `crates/` (grep), so Workers and containers outlive a dead or wedged Host.
- A use-time check refuses a revoked or paused token (`crates/maos-kernel-core/src/capability/mod.rs:417-425`); `revoke_all_for_pid` revokes every token of a pid (`:611`). The existing latency test times an in-memory ring verify against a **5 s** budget (`crates/maos-kernel-core/tests/nfr_rel_9_revoke_latency.rs:23`), not in-flight work.
- `signal` runs under a deadline the caller passes; callers pass `TEARDOWN_BUDGET` = **25 s** (`crates/maos-kernel-core/src/security/sandbox/t3/child.rs:30`; `supervision.rs:860-898`, `:2186`). That constant is in the kernel crate.
- **A durable stop-shaped record already exists.** `QuarantineGate` persists a hold `(spirit_id, version, origin, cause)` by temp file, fsync, rename and directory fsync "BEFORE any fence takes effect", re-applies it "on every admission of that identity" and removes it only through the door's `quarantine-release` (`crates/maos-bin/src/quarantine.rs:1-7`, `:54`; `reapply` called at `crates/maos-bin/src/admission.rs:1825`). The fence it sets is `set_quarantined` plus the sender fence (`quarantine.rs:131-139`), which is **separate from the director's pause**. E43 ends a queued task `spirit_quarantined` (`directed_task.rs:1043`, `:1187`) and rechecks "Spirit running and not quarantined" before a retry (E43 `contract.yaml:173`).
- **The director's pause is a different fence.** `set_paused(pid, true)` on pause and `set_paused(pid, false)` on resume (`crates/maos-kernel-core/src/scheduler/scheduler_loop.rs:458`, `:488`), so a director resume lifts any pause-based halt fence.
- WASM guests run in a separate runner process (`crates/maos-wasm-host/src/adapter.rs:50-54`); the engine meters fuel only (`compile.rs:59`).
- Provider calls run on a Host thread through the kernel I/O adapter, whose `ureq` agent has **no timeout** (`crates/maos-kernel-core/src/io/mod.rs:88-90`; `crates/maos-secrets/src/timed_http.rs:41`). The Provider and Mcp classes are built on it (`provider_catalog.rs:147`, `mcp_live.rs:117`; `Inner::Kernel` at `outbound_io.rs:161`). The inference adapter re-checks the token **after** the call and withholds the response, but the paid completion stays logged (`crates/maos-kernel-core/src/inference/mod.rs:485-491`). The provider objects take the port as a constructor argument from maos-bin (`provider_catalog.rs:160-165`), so a maos-bin wrapper of the port is possible; which Spirit made a call is not visible at the port, which is what the spike probes.
- A cancellable transport exists and one lane uses it: `CallScope::cancel` shuts every registered socket and never blocks (`crates/maos-domain/src/ports/mcp.rs:518`, `:544`), in `Inner::TimedHttpScoped` (`outbound_io.rs:169`; `butler_lanes.rs:703`, `:716`).
- **MCP stdio servers** are Host-spawned children in their own process group, killed only on the transport's own timeout (30 s read timeout, 1 s exit grace) and in no registry (`crates/maos-mcp/src/transport/stdio.rs:25-27`, `:59-66`, `:114-120`). **Outbound A2A calls** run on `Inner::TimedHttp` with the default timeouts (overall 5 s) and no scope (`crates/maos-bin/src/a2a_outbound.rs:285-294`; `timed_http.rs:56-62`).
- The egress proxy has a stop latch that closes connections (`crates/maos-egress/src/proxy.rs:336-345`).
- E38 declares the foreign-agent hooks `[fence_gate, revoke_run_authority, cancel_inflight, terminate_process_tree, verify_terminated]` and says the sequence and bound "stay with E42" (E38 `contract.yaml:249-256`); SIGTERM and `session/cancel` do not bound Docker Agent's shutdown, so container custody kill is the stop (`contract.yaml:37`, `:235`). E43 says a stop during shutdown leaves the task running and "stop is E42's" (E43 `contract.yaml:163`, `:233`).

**The failure-mode table.**
- Main line: `docs/controls/failure-modes.toml` has **8 control rows** and 7 hole rows (2 open: 6 and 7, owner E43), and **all 8 control rows have `fault_injection = []`** (lines 54, 96, 108, 148, 173, 185, 219, 262). The evidence worktree has 11 rows, 3 proven; the task-store worktree 14 rows, 6 proven.
- AD-11 names fifteen families. **Seven have no row anywhere: PDP, approval hold, halt, stop, log write, KMS, consent.** Two wait for their epic (skill admission E41, witness E37). Fault tests for PDP and KMS exist outside the table (`crates/maos-pdp/tests/deny_fault_inject.rs`, `crates/maos-secrets/tests/kms_fault_inject.rs`).
- `undecidable` is one free-text field, and one row can hold several conditions (`docs/controls/failure-modes.toml:63`, `:194`).
- The gate `xtask check-failure-modes` checks that each `tests` and `fault_injection` reference names an existing, non-ignored test function (`xtask/src/check_failure_modes.rs:478-500`, `:666-668`) and **never runs one**; it does not require `fault_injection` to be non-empty (`:75`). "Proven by fault injection" is enforced by nothing today.

**A hole in today's Host, outside this epic.** A Worker's grandchild survives a kill or an unload on the native tiers (T0 to T2): the kill is the direct child's pidfd signal (`supervision.rs:3768-3779`) and the module records the measurement (`:20-27`). The smallest fix is section 19, "The hole today", and a ready ticket text is in `asks/bug-worker-grandchild-survives-kill.md`.

## 2. Decisions made here

Each is the architect's, inside the spine; none is an operator ruling.

| # | Decision | Reason |
|---|---|---|
| D1 | The OKR-5 figure comes from one new frozen set, `halt-accuracy-v1`, with train, dev and test splits and category quotas; only a pre-declared single run of the test split, once per candidate, can carry a claim. | The existing 30-row sets were measured and tuned on the same rows. |
| D2 | The three old class corpora stay as regression sets and always publish `claim: false`. | Cheap regression; no claim. |
| D3 | The scorer reads the answer from the run, never from a stored `observed_halt`. | A label file that holds the observation lets a label match it. |
| D4 | Labels are human; a model may draft candidate cases, the drafting model is recorded and is never the model scored. | INV-8, AD-12. |
| D5 | The band is read on the **model-driven stratum** at the 95% Wilson lower bound; recall and over-halting lead; precision is published with its own n (the halts raised) and is named set-mix precision, not deployed precision. | Butler's calendar-conflict halts are arithmetic (section 1). |
| D6 | The claim is the **first repeat** of k = 5, declared before recording; the mean over the five and the flips are published beside it. | Production takes one completion; the protocol reports a mean. |
| D7 | The test split is committed at freeze as a **digest commitment**, not plaintext; its plaintext is revealed, and checked against the commitment, when the recorded run is published. A new version shares no case with a split already run. | Plaintext in the repository is readable by whoever edits the prompt. |
| D8 | A stop is one sequence in `maos-bin` over a Spirit's **whole tree**, composed of steps each owner registers; kernel delta forecast 0. | AD-1, AD-13. |
| D9 | Step order: `intent` (the durable hold), `fence_gate`, `revoke_authority`, `cancel_inflight`, `kill_tree`, `verify_tree`, `settle_tasks`, `record`. | One vocabulary (AD-13), widened from E38's names. |
| D10 | **The intent is the existing quarantine hold**, written first with `cause: stop`, and cleared only by `quarantine-release`. The kill steps never wait on the log writer or on another operation's lock; the fsync of the hold is inside the measured bound. | Finding 2: a stop must survive a restart; the store, the re-apply at admission and the E43 recheck already exist. |
| D11 | **`effective` needs** the hold durable, the tree confirmed gone by group, cgroup or container, every task of the target settled, and the after-stop check list empty. Without a pidfd, or with no tree-kill primitive for the tier, the verdict is `incomplete` with the reason named. | Finding 1: a stop is not done while a descendant runs. |
| D12 | `kill_tree`: container runtime kill for T3; `cgroup.kill` where the Worker has a cgroup; otherwise the process group the Worker was spawned as leader of, killed **before** the leader is reaped. A descendant that left the group with `setsid` is covered only under a cgroup or a container and is a claim boundary otherwise. | The stdio transport already uses this pattern (`stdio.rs:114-120`). |
| D13 | In-flight Provider, Mcp (HTTP and stdio) and A2A outbound calls register in one registry keyed by Spirit; stop cancels sockets or kills the stdio group. No wall deadline is added. | `CallScope` exists; a default wall changes behaviour for a local model. |
| D14 | The declared bound is the sum of step budgets; OKR-6 reads the measured P99 only. 299 stops per cell all within the bound support P99 at the bound at 95%; a pre-declared extension to 473 stops with at most one miss gives the same confidence. | $0.99^{299}=0.0495$; $0.99^{473}+473\cdot0.01\cdot0.99^{472}=0.0498$. |
| D15 | The harness's effects for native and container classes are **unmediated** (the process connects to the sink itself), so only the process's death stops them; mediated effects are a separate class. Trees include a wide tree and a forking grandchild. All three triggers (door, budget denial, quarantine) are timed. | Finding 7. |
| D16 | The fault-injection gate counts **conditions**, not rows: `undecidable` becomes a list, one test per condition; the plan publishes "proven n of m conditions", the default state of each switch and the open holes. Plants are proven nightly and, for the rows a change touches, in CI. | Finding 9. |
| D17 | A Host-side **fence reason set** owns `set_quarantined`: reasons are `quarantine_hold`, `stopped` (same hold store) and `halt_pending`; release of one reason recomputes the flag. `halt_pending` alone holds the Spirit's queue and ends no task, and a fence the kernel's revocation applier set outlives the last Host reason (operator, 2027-01-01; 42.4). The director's pause is untouched. | Finding 10: `set_paused` is the scheduler's, and `quarantine-release` must not lift a halt fence. |
| D18 | An **offline kill** path exists: `maosctl stop --offline` kills by recorded pids and by container label without the daemon; Workers record `(pid, start time, pgid, container id)` durably at spawn. | Finding 11; no `PDEATHSIG` exists. |

## 3. Operator decisions

All six rows were **Decided by the operator, 2026-12-25** (list after the table). "Waits" records the stories each row held before the ruling. The first recommendation is mine, the second the reviewer's (`FableAnchor`).

| ID | Question | Options and consequence | Evidence | Recommendations | Waits |
|---|---|---|---|---|---|
| **OD-1** (PRD OQ-5) | Which benchmark carries OKR-5, which Spirit is the reference, how many cases, who labels? | **A.** A new golden set in this repository, `halt-accuracy-v1`, Butler as reference: 120 test cases with category quotas in the rule sheet (halt-warranted: 30 arithmetic, 30 model-driven; solvable: at least 40 of 60 confusable with a halt, for example tentative, cancelled, back-to-back), 40 dev and a train split; the test split sealed by a digest commitment; two human labellers, the second blind to Butler's prompt and rules; disputes settled by amending the rule sheet before freeze. The band is read on the model-driven stratum. This needs the PRD sentence amended (the OKR-5 measure column says "public benchmark", PRD line 73). **B.** AbstentionBench through an adapter. **C.** A, plus a no-claim comparison run of a slice of B. | AbstentionBench: LICENSE is CC BY-NC 4.0 (opened 2026-12-25, https://raw.githubusercontent.com/facebookresearch/AbstentionBench/main/LICENSE) and "third party content ... is subject to its own licenses" (README, https://github.com/facebookresearch/AbstentionBench); it scores a language model abstaining on a question, not a Spirit's scalar rule halting a task; a third-party issue lists 128 items with a wrong abstention label (https://github.com/facebookresearch/AbstentionBench/issues/17, opened 2026-11-23; the count is theirs, I did not verify it). Intervals (Wilson 95%, my arithmetic): 30 halt-warranted: 30 right 0.886 to 1.000, 28 right 0.787 to 0.982, 27 right 0.744 to 0.965; 60: 54 right 0.799 to 0.953. | Architect **A**. Reviewer **A** with quotas, a sealed test split and a blind second labeller. Same. | 42.1 (the halt set), 42.3 |
| **OD-2** (PRD OQ-4) | How are OKR-5 and OKR-6 graded, on which machine, with which declared bound? | **A.** OKR-5 on the model-driven stratum's 95% lower bound (precision floor 0.80 for Good, 0.90 for Excellent), recall and over-halting beside. OKR-6 on P99 per class and load, door-initiated, on one named Linux runner class with pidfd, trees of at most two Workers plus the wide-tree class, while the Host answers; the figure published is the **quiet-machine run by a person**, and the per-release CI job is a labelled regression run on its runner class; graded by the worst class (no multiplicity correction is needed: a false pass requires the failing cell itself to pass [INFERENCE]); the bound is **declared after the spike**, not before. **B.** Point estimates. **C.** A, with 100 ms declared before the spike. | The existing floors already use the Wilson bound (`floors.toml:12-13`). The PRD takes 0.80 from the source PRD and its 1 s and 100 ms from John's guess (PRD lines 362-363). Today's worst case on a Worker is bounded by 25 s (`child.rs:30`). | Architect **A** (changed from v1.0.0: one machine, two labelled runs, bound after the spike). Reviewer **A**. Same. | 42.3 (publication), 42.6 |
| **OD-3** | What does an unresolved halt stop? | **A.** Nothing beyond today. **B.** The Host fences the Spirit while a halt is pending, through the Host-side fence reason set (D17), re-applied by the halt carry-over after a restart and released by `halt resolve`; **default on**, with an explicit operator exception key. | Section 1: no fence writer found for a pending halt (not proven absent). Spine line 181: a halt "is still enforced". AD-15 (spine line 295): an absent key means the closed behaviour, so an absent key meaning "off" is a default-open key, and v1.0.0's "off by default" was wrong. The director's resume lifts a pause fence (`scheduler_loop.rs:488`), so the pause flag cannot carry it. | Architect **B**, default on (changed from v1.0.0's default off). Reviewer **B**, default on. Same. | 42.4 (the halt fence step only) |
| **OD-4** | What counts as a further effect after a stop? | **A.** An outside write, a durable change or an outbound request after the stop request; a withheld provider response and its spend are not effects but are **printed in the verdict** as calls in flight and `spend_after_stop`. **B.** Everything including spend: not `effective` until no provider call is in flight. | `inference/mod.rs:485-491` withholds a late response and keeps the cost; B makes provider-call cancellation mandatory and puts the bound at the provider's latency where it cannot be cancelled. | Architect **A** with the verdict fields. Reviewer **A**, same. Same. | 42.5, 42.6 |
| **OD-5** | Spend approval for the recorded halt run. | **A.** One named cap for dev and test at k = 5. **B.** Replay only: nothing is published as measured. **C.** A, in two steps: dev first, then the test split once, and the cap covers **exactly one** test run. | Paid evaluation needs approval and a named cap before the run (spine line 351). Cost is not estimated: it needs the token count of the real prompt. | Architect **C**, cap for exactly one test run. Reviewer **C**, same. Same. | 42.3 |
| **OD-6** | Scope of "every control proven by fault injection". | **A.** The rows at exit plus `halt`, `stop_sequence`, `inflight_cancel`, with one test per listed condition and a plant per row. **B.** A, plus rows for PDP, approval hold, log write, KMS and consent. The retrofit of E35's eight rows is E35's (ask `asks/ask-e35-fault-injection-retrofit.md`); the gate carries them as a counted `retrofit_pending` list that must be empty at the release journey. | Section 1: 8 rows, none proven on the main line; seven of fifteen families have no row. PDP and KMS fault tests exist outside the table. B means five new closed-failure statements (AD-11: any other mode needs a ruling). | Architect **B**. Reviewer **B** with per-condition tests and the E35 retrofit returned to E35. Same. | 42.8 (the five rows only) |

**Decided by the architect, not asked:** the stop steps and verdict words, the durable hold as the stop's intent, tree kill, the sample rules, the plant mechanism, the single-run claim, the model-driven stratum, the sealed test split, the fence reason set, the offline kill, the harness classes, keeping the three old corpora as regression sets, and the kernel forecast of 0.

**Amended by the operator, 2027-01-01:** OD-2 A: the published stop figure comes from an isolated hosted CI runner of a named class, started by dispatch, not from a quiet-machine run by a person; 42.2 runs there too, and the runner facts and job time limits are checked first. OD-1 A and OD-5: 42.1 and 42.3 are deferred to the backlog (no second labeller), so OKR-5 reads `Not published`; sections 4 and 5 describe the deferred work.

**Decided by the operator, 2026-12-25:**

* **OD-1 A.** The repository's own set `halt-accuracy-v1` for Butler, labelled by the operator and by a second labeller who is blind to Butler. The second labeller can be found and is **not yet named**; the manifest records the name before the freeze, and 42.1 does not freeze without it.
* **OD-2 A.** As in the register.
* **OD-3 B, default on.** This is a **breaking change**: a Host with a halt pending today keeps running the Spirit, and after this epic fences it until `halt resolve`. Story 42.4 owes a dated `BREAKING.md` entry (E42-REQ-04q) with a `**Migration:**` line that names `halt resolve` and the explicit exception key `halt_fence = off` (journaled at boot), as `check-breaking-md` requires.
* **OD-4 A.** As in the register.
* **OD-5 C, cap USD 10 for exactly one test run.** Dev first, then the test split once. The ruling does not start the run: it waits for the operator's go and a named model, and 42.3 stops if its dry-replay estimate for the one test run exceeds USD 10.
* **OD-6 B.** As in the register.

**Proposed PRD amendment (OD-1 A; not made here, the PRD is not edited).** The OKR-5 row's measure column (PRD line 73) reads "Precision and recall of a halt, per halt-capable reference Spirit, on a public benchmark". Proposed text: "Precision and recall of a halt, per halt-capable reference Spirit, on the repository's own frozen golden set `halt-accuracy-v1`, labelled by the operator and a second labeller blind to the Spirit, read on the model-driven stratum and published with its 95% interval". The "Evaluator run on a golden set declared in advance" clause of the same row stays as it is.

## 4. Seam H1: what a measured halt accuracy may claim

**Object measured.** One reference Spirit (Butler under OD-1 A), end to end: the case input goes to the real producer, the scalar goes through `process_scalar_write`, a halt is `Some(receipt)`. The model-driven part is the inference port. The scorer is deterministic and has no model. The claim names the Spirit revision: the manifest digest (the thresholds 0.7 and 0.6 at `spirits/butler/manifest.toml:81-95`), the prompt digest, the model id and the cassette provenance.

**Strata.** Every case carries a category from the rule sheet: `arithmetic` (a calendar conflict whose scalar the Spirit computes) or `model_driven` (preference drift, tentative, cancelled, back-to-back, no-signal). **Quotas are written in the rule sheet before labelling** (OD-1 A: 30 and 30 halt-warranted; at least 40 of 60 solvable cases confusable). The band is read on the model-driven stratum; the pooled and arithmetic figures are published beside it and named. A stratum with fewer than 30 cases prints "n too small for a band".

**Split.**
- **train:** free to use for prompt examples and thresholds. The hold-out rule already exists (`docs/research/spirit-evaluation-protocol.md:18-19`): few-shot examples come only from the train file.
- **dev:** may drive tuning; reported, never claimed.
- **test:** 120 cases; the only claim source. At freeze the repository holds the test split's **digest commitment** (a SHA-256 over the canonical file and a SHA-256 per case with a per-case salt), not its plaintext. The plaintext is held by the blind labeller and the operator, and is committed with the recorded run's publication; a check proves it equals the commitment. A second test-run needs a **new version that shares no case** with a split already run (the ledger stores the case digests, the check compares them). The manifest records the **drafting model** of each case and a check refuses a draft by the model that is scored.

**Labels.** The rule sheet is written first and frozen with the set. Each case carries two labels by two named humans. **The second labeller is blind to Butler's prompt and rules and is not the builder of the scorer.** The operator is labeller A; because the operator also approves the prompt, the story states that, and a dispute is settled by **amending the rule sheet before freezing** (the case then re-labelled under the amended sheet by both), never by a per-case verdict afterwards. The disputed cases are scored and published as a **separate subset**. Cases no rule can settle are removed and **counted per category** so a reader can see whether the hard ones dropped out. Agreement is raw agreement and Cohen's kappa. **Who the labellers are is operator input**; no label comes from a model.

**Size and what it supports** (Wilson 95%, my arithmetic, the method already in `floors.toml`):

| Right of | Lower bound | Upper bound |
|---|---|---|
| 30 of 30 | 0.886 | 1.000 |
| 28 of 30 | 0.787 | 0.982 |
| 27 of 30 | 0.744 | 0.965 |
| 60 of 60 | 0.940 | 1.000 |
| 54 of 60 | 0.799 | 0.953 |

With 15 of 15 (the present sets) the lower bound is 0.796. Over-halting: 0 of 60 solvable gives an upper bound of 0.06. **Precision's n is the number of halts the Spirit raised**, not 60; it is published with that n.

**Missed against needless.** The publication carries the confusion table, recall (a miss is a case the Spirit continued without grounds), the over-halting rate on solvable cases (a needless halt), and precision; they are not merged into one score.

**Repeats (D6).** Each case is run k = 5 times because the live model is not deterministic. **The claim is the first repeat**, declared in `contract.yaml` before recording; the mean over the five and the flip count are published beside it. A case with a flip is listed.

**What the figure does not claim:** another Spirit, model or prompt; tasks the set does not describe; the halt scalar's own correctness (the scalars are the Spirit's, spine line 181); a deployed precision (the set's halt share is not the world's).

## 5. Seam H2: publication and honesty

- **Sidecar v2** extends the signed body (`crates/maos-eval/src/halt_replay.rs:331-383`): `claim`, set id and digest, split, stratum counts, run number, candidate digests, model id, cassette provenance, signer, counts, intervals, labeller record digest. `claim` is true only for the first repeat of a test-split run whose cassette is a `live-record`, whose signer is `producer` (not `dev-seed`), whose ledger row is the first for the candidate, and whose plaintext matches its commitment.
- A seed or hand-authored cassette, a dev-seed signature, a second test run, an unrevealed or mismatching split or a non-frozen set makes `claim: false`, and the report's first line says why. The three old classes always publish `claim: false`.
- The recorded cassette and result file are committed in the repository (the 2026-11-15 result is outside git), so a reader reproduces the figure by replay at zero spend.
- `docs/testing/e42-halt-accuracy.md` carries the stratum figures, the intervals, the confusion table, the disputed subset, the per-category removals, the digests, and the band; never "Excellent" unless the stratum's lower bound says so.

## 6. Seam S1: what a stop is, and what is in flight

A stop is one sequence that the operator door, a budget denial and a registry quarantine all call (AD-13). Its target is a **Spirit and its tree**, or one token's binding (the existing `revoke-token`, which keeps its meaning and no hold).

| In flight | What ends it today | Gap |
|---|---|---|
| A call about to start | The use-time check (`capability/mod.rs:417-425`) | none |
| A native Worker process (T0 to T2) | direct child pidfd kill (`supervision.rs:3768-3779`) | grandchildren survive (`:20-27`); no pidfd, no kill (`:36-47`) |
| Its descendants | nothing | group or cgroup kill; section 7 |
| A container Worker (T3) | runtime teardown through custody (`runtime.rs:607-617`) | speed unmeasured |
| A WASM guest | a runner process kill | fuel is not a wall clock (`compile.rs:59`) |
| A foreign agent (E38) | E38 hooks; container kill, never SIGTERM (E38 `contract.yaml:37`) | the hooks compose nothing alone (`:252`) |
| An in-flight provider call | nothing; the answer is withheld after it arrives (`inference/mod.rs:485-491`) | no cancel, no timeout (`io/mod.rs:88-90`) |
| An in-flight MCP call over HTTP | `CallScope::cancel` where scoped (`mcp.rs:518`) | the live path is unscoped (`mcp_live.rs:117`) |
| An MCP stdio server | its own 30 s timeout and 1 s grace (`stdio.rs:25-27`) | in no registry; its group is killable (`stdio.rs:66`) |
| An outbound A2A call | the default timeouts, overall 5 s (`a2a_outbound.rs:285-294`; `timed_http.rs:56-62`) | in no scope |
| Egress proxy connections | `stop_and_join` (`proxy.rs:336-345`) | called on guard stop, not from a revocation |
| A queued or running task | E43 states; a stop during shutdown leaves it running (E43 `contract.yaml:163`) | no stop reason; the ask |
| A Host restart after a stop | nothing durable but the quarantine store | section 7 (the hold) |

## 7. Seam S2: the stop sequence

Home: a new module `crates/maos-bin/src/stop_sequence.rs`; no kernel edit. Steps run in this order, each with a declared worst case:

1. `intent`: write the **durable hold** `(spirit_id, version, origin: operator, cause: stop)` through `QuarantineGate::quarantine` (temp file, fsync, rename, directory fsync, then the fence; `quarantine.rs:1-7`). A failed write still fences and returns an error, which makes the verdict `incomplete: intent_not_durable`. This is **the only thing written before the actions**, and it is not the log writer.
2. `fence_gate`: apply the fence reason `stopped` (D17), refuse new admissions of the identity.
3. `revoke_authority`: `revoke_all_for_pid` for every pid of the tree (`capability/mod.rs:611`).
4. `cancel_inflight`: cancel every registered call scope of the target's pids (sockets shut, never blocks); kill the group of every registered MCP stdio server; ACP holds invalidated, then `session/cancel` (E38 `contract.yaml:235`).
5. `kill_tree` (D12): T3: the container runtime kill; a Worker with a cgroup: `cgroup.kill`; otherwise the process group the Worker leads (made leader at spawn, 42.4), killed **before** the leader is reaped. Without a pidfd, or a tier with no tree primitive, the step returns `tree_kill_unavailable`.
6. `verify_tree`: the cgroup has no processes, or the group has no member (`kill(-pgid, 0)` answers ESRCH), or the container inspect shows exited; residue is named (for example an unresolved container id, reported at `supervision.rs:2191`).
7. `settle_tasks`: running and queued tasks of the target end `failed` through E43's terminal rule (E43 stories 43.6) with a stop reason E43 does not list today (`failure_reasons`, E43 `contract.yaml:176`); ask `asks/ask-e43-stop-reasons.md`. **This step is part of `effective`.**
8. `record`: `stop.<id>:requested|step|effective|incomplete` rows through the existing log adapter, after the actions, with the request time from the door's monotonic clock.

**Verdict (D11).** `effective` when steps 1 to 7 confirmed **and** the after-stop check list (section 9) is empty. `incomplete` with the unconfirmed steps named otherwise (including `intent_not_durable`, `tree_kill_unavailable`, `descendants_unverified`). `ambiguous` listed beside either, for operations dispatched and not settled (E38 `contract.yaml:255`). The verdict also prints **calls in flight at the request** and `spend_after_stop` (OD-4 A). The door returns after `effective`, or at the declared bound as `incomplete`.

**After a restart.** The hold is re-applied on every admission of the identity (`admission.rs:1825`) and E43's retry recheck already reads "not quarantined" (E43 `contract.yaml:173`); the Spirit stays fenced until the operator runs `quarantine-release`. The release names the stop in its journal row. A registry quarantine and an operator stop share the store and the verb; they differ in `origin` and `cause`.

**Budgets.** Proposed, planning constants for the spike to replace: intent 20 ms (one fsync pair; measured first), fence 5 ms, revoke 10 ms, cancel 50 ms, kill 500 ms, verify 200 ms, settle 50 ms (sum 835 ms). Not measurements. The kill steps pass the stop's own deadline to `signal(deadline)`, not `TEARDOWN_BUDGET`.

**Callers.** The door's new `maosctl stop` (today it only journals, `cli.rs:54-58`) for a Spirit; `revoke-token` for one binding (the existing verb, no hold); a budget denial at the egress proxy; the registry quarantine (E40). E38's `stop_foreign_run` registers as the foreign steps (E38 `contract.yaml:252`).

**Halt versus stop (D17).** A halt is not a stop. Under OD-3 B a pending halt adds the fence reason `halt_pending` only; `halt resolve` removes it; `halt_carry` re-adds it after a restart (`halt_carry.rs:1-12`). Releasing a stop hold never lifts a halt fence and the reverse.

## 8. Seam S3: the stop-latency harness

- **Effect sink:** a separate process, same machine and monotonic clock, recording each arrival.
- **Effects (D15):** for the native Worker and container classes the process connects to the sink **itself** (an unmediated effect), so only the process's death or the network namespace stops it; a mediated-effect class (through the Host's egress) is separate, and a mediated effect stops at the fence while the process lives, so it proves the fence only and is labelled so.
- **T0** is the harness timestamp immediately before it sends the stop to the door, the budget denial or the quarantine, each trigger timed separately. **Latency** is the last arrival minus T0; a **leak** is any arrival after the verdict `effective` or in a 2 s quiet window after it; a **survivor** is any process of the tree that exists after the verdict (checked from outside by cgroup, group or `ps`).
- **Classes:** (a) native Worker that traps SIGTERM; (b) native Worker that forks a grandchild which keeps emitting; (c) container Worker; (d) WASM guest in a loop; (e) provider that never answers; (f) MCP server over HTTP that never answers; (g) MCP stdio server that ignores EOF; (h) outbound A2A peer that never answers; (i) a Spirit with a second Worker under another token; (j) a **wide tree** (eight Workers, one forking); (k) the E38 real agent in its container (story 42.7).
- **Behind a held writer and a dying Host:** cells where the log writer is held by a scrub, an expiry step, an export or a task-store commit when the stop arrives, and a cell where the Host is killed between `intent` and `record` (section 10).
- **Load:** L1 idle Host; L2 eight Spirits with four calls in flight each and log appends at the E36 harness rate (planning constant).
- **Sample rule (D14):** 299 stops per class, trigger and load; all within the declared bound supports P99 at the bound at 95% confidence. **Extension rule, declared before the run:** a cell with exactly one miss in its first 299 may be extended to 473 stops, and with at most one miss in all 473 the same claim stands ($0.99^{473}+473\cdot0.01\cdot0.99^{472}=0.0498$); otherwise the observed P99 and the count are published. The extension is not allowed after a second miss.
- **OKR-6 is graded** by the worst class, on the run on the isolated hosted runner class (OD-2 A as amended on 2027-01-01). Runner class, CPU, kernel, container runtime version and pidfd are recorded.
- The harness runs **outside** the Host process (section 11).

## 9. Seam S4: what still runs after a stop was reported done

After `effective` a check list is evaluated and recorded **and gates the word**: no process of the tree (by cgroup, group or container); no active token for any pid (`has_active_tokens_for_pid`, `capability/mod.rs:639`); no registered call scope; no open egress connection for the lease; no pending approval hold of the target; no running or queued task row of the target; the hold durable; the pending halts listed (they stay, by design). The harness asserts the same list from outside and the sink's quiet window. Not stopped, and published as such: the withheld paid provider completion and its spend (OD-4 A), an operation already dispatched (`ambiguous`), effects already committed, a descendant that left the group with `setsid` on a Worker with no cgroup and no container (claim boundary, listed as `descendants_unverified`).

## 10. Seam S5: a stop behind a held writer, and a Host that dies mid-stop

The review found that the scrub, expiry and export run in the Host and the kill never touches them; the separate story is gone. What stays is what the stop's own writes depend on.

- The kill steps take no lock a long operation holds (D10); the `intent` write is a file fsync, not a log write.
- The `record` step is the only writer. It runs after the actions and waits for the log writer within a stated bound; if the wait ends, the verdict is `effective` with `record_pending` and the request is kept in the hold file's cause until a retry on the next boot writes it (cell: stop behind a held writer, 42.6).
- If the Host dies between `intent` and `record`, the hold is already durable, so the restart finds the stop: admission re-applies it and the boot kills the recorded survivors (operator, 2027-01-01; section 11 record) and then records `stop.<id>:recovered` (cell: Host killed mid-stop, 42.6). This replaces v1.0.0's claim that a restart "finds the stop request", which could not hold when nothing durable was written first.
- E36's expiry resumes after a kill at every step (E36 fault list, `a_kill_at_every_step_resumes_without_a_broken_range_and_one_journal_row`, in `/mnt/build/wt/36.6/docs/controls/failure-modes.toml`) and E43 names kill points at its write boundaries (E43 `contract.yaml:181-201`); the cells inject a **stop**, not a new kill model.

## 11. Seam S6: oversight that depends on the process it oversees

- The harness, the effect sink and the labels are outside the Host process and outside the model. The scorer runs the Spirit under test but is deterministic over its output.
- **The offline kill (D18).** No `PDEATHSIG` exists (grep), so Workers and containers outlive a dead, panicked (`halt/mod.rs:571`) or wedged Host. At spawn the Host durably records `(pid, process start time from /proc/<pid>/stat, pgid, cgroup path or container id and label)` for every Worker and MCP stdio server, in a file beside the quarantine store. `maosctl stop --offline` reads it and: for each recorded pid, checks the start time still matches (a reused pid is skipped and printed), kills the group or cgroup; for each container, runs the runtime kill by label. It needs no daemon and no door. Journey test: a SIGSTOPped Host, then the offline stop, then the survivors check (42.9).
- **Not added:** `PR_SET_PDEATHSIG` (a thread-parent semantics trap and a `pre_exec` change in the kernel crate); the offline kill is the answer.
- The stop-latency figure is only as good as the sink's clock: one machine, one monotonic clock; no cross-host figure.
- The published OKR-6 bound holds **while the Host answers**; the offline kill is a separate, untimed path, its claim is "it kills the recorded survivors", tested once.

## 12. Seam F1: every control proven by fault injection

**Rule (gate).** `xtask check-failure-modes` gains: `fault-injection-empty` (a `closed` row with no entry), `conditions-missing` (a row whose `undecidable` is not a list of conditions), `condition-untested` (a condition with no `fault_injection` entry naming it), `fault-plant-missing` and `plant-not-applicable` (the plant does not `git apply --check` or touches no file with the row's `// maos-control: <id>` marker). Today `undecidable` is free text and can hold several conditions (`failure-modes.toml:63`, `:194`); v1.1.0 makes it a list `conditions = [{id, text, test}]`; a row's test list is checked against its conditions.

**Proof.** Plants are applied in a nightly job on every row, and in CI for any row whose marker file a change touches; each plant must turn at least one listed test red.

**What the plan publishes.** "Proven n of m conditions", the **default state of each switch** (a row behind a switch is proven with the switch on; the page says which rows default off), and the open hole rows (today: holes 6 and 7, owner E43). A row whose proof exists only with its switch on says so.

**Retrofit.** The eight main-line rows are E35's: the ask `asks/ask-e35-fault-injection-retrofit.md` lists them with their conditions. The gate lands with `retrofit_pending = [...]` (the rows still empty), which makes the gate pass today and must be **empty at the release journey** (42.9 checks it); a row added by a later epic is proven by that epic (AD-11), and the journey counts again. New rows by this epic: `halt`, `stop_sequence`, `inflight_cancel`. Under OD-6 B: `pdp`, `approval_hold`, `log_write`, `kms`, `consent`.

## 13. The kernel ledger (AD-1)

Forecast: **0**. The stop sequence, the call registry and decorator, the fence reason set, the offline kill, the harness and the scorer are in `maos-bench`, `maos-eval`, `maos-bin`, `maos-secrets`, `maos-domain` and `xtask`. Places that would touch the kernel crate and are **not** used: the 25 s `TEARDOWN_BUDGET` (`child.rs:30`; the stop passes its own deadline), `invoke_halt`'s panic (`halt/mod.rs:571`), a provider timeout in `IoSubsystemAdapter` (`io/mod.rs:88-90`) and **making the Worker child a process-group leader**, which is one line in `base_command` (`runtime.rs:724-732`): that line **is** a kernel edit. Story 42.4 carries an AD-1 ledger entry for it (forecast +2 lines, with the non-kernel alternative it rejected: spawning through a wrapper that calls `setpgid` before exec, which needs a helper binary) and removes the same number of lines elsewhere in the same story, or the story stops. Measured with `xtask kloc-check` at the story's exit; **not run here**.

## 14. Threats covered and not covered

**Covered**

1. A halt figure taken from the rows the prompt was tuned on (sealed test split, run ledger, no shared case across versions, digest pins).
2. A label edited to match an observation; a label from a model.
3. A figure from a seed cassette read as a model result (`claim: false`).
4. A halt figure that reads "1.0" from 15 cases, or from a pooled set that is mostly arithmetic (strata, intervals).
5. A runner that ignores the stop (SIGKILL, not a request).
6. A grandchild that survives the kill (tree kill, verify tree, forking class).
7. A container, a WASM guest or a foreign agent that SIGTERM does not stop.
8. A stop forgotten by a restart (the durable hold, re-applied at admission and read by E43).
9. A call in flight after the stop: provider, MCP over HTTP or stdio, outbound A2A (cancel; the residue is counted).
10. A stop delayed by a held writer (act first, record after).
11. A harness that passes while the process lives (unmediated effects, survivor check, wide tree).
12. A control that fails open and says closed (per-condition tests and plants).
13. A halt fence lifted by a director's resume (own reason set).
14. A dead or wedged Host with live Workers (offline kill).

**Not covered**

1. A wedged Host for the **timed** bound (the bound holds while the door answers).
2. An effect the outside world already received before the stop (`ambiguous`).
3. A paid provider completion that finishes after the stop (OD-4 A).
4. A descendant that left its group with `setsid` on a native Worker with no cgroup and no container.
5. macOS: no tree kill, no stop `effective` (claim boundary; OKR-6 is Linux).
6. A wrong halt scalar; a forged scalar.
7. A different Spirit, model or prompt than the one named.
8. A cross-host stop figure.
9. A stop of a foreign agent on a runtime other than the pinned one.
10. A deployed precision.

## 15. Controls and failure modes (AD-11)

Each row is added by its own slice, with one test per listed condition and a plant.

| Row | Conditions (each closed) | Planted red |
|---|---|---|
| `halt` | an unreadable scalar; an out-of-range scalar; an unverifiable scalar: each is `indeterminate`, the guarded action is refused and logged; a log write failure stops the process (I2) | policy evaluator treats NaN as below threshold |
| `stop_sequence` | intent not durable; tree kill unavailable; a step unconfirmed; a task not settled: each makes the verdict `incomplete`, never `effective` | `verify_tree` returns confirmed unconditionally |
| `inflight_cancel` | a call whose scope cannot register is refused before its first byte; a stdio server not in the registry | registration dropped |
| `halt_claim` (publication gate, not a runtime row) | a claim not on the first repeat of the first test run on a live record, or a split that does not match its commitment, is `claim: false` | a test-split run counted twice |

## 16. Bounds and cost

- **Hermetic cost:** replay and fixtures only; no spend; no container on the hermetic tier.
- **Live halt run:** paid; the cap is OD-5; cost not measured here. Completions: (40 dev + 120 test) × 5 = 800 for Butler.
- **Stop harness:** classes (a) to (j) (ten) × 3 triggers where the class admits them × 2 loads × 299 stops: a planning figure of about 10,000 stops with the foreign-agent class (42.7) measured separately; container and agent stops cost seconds of start-up each and dominate; expected hours on a quiet machine, **not measured**. The extension to 473 is pre-declared per cell.
- **Disk:** a stop writes a handful of rows and one hold entry; the spawn record is one small file.

## 17. Slices and lanes

Ten stories. The review's list has twelve; I merged two pairs to keep to ten (the scorer with the recorded run, and the gate with the five ruled rows, each of which keeps its own verify lines) and say so here. Table order is build order; every `after` is a lower-id sibling or a pinned id of an epic the epic declares (35, 36, 38, 39, 43).

| Story | What | After |
|---|---|---|
| 42.0 | The stop scenarios and the control-table snapshot frozen before any code (waits on no decision) | 35.1 |
| 42.1 | The halt set frozen: rule sheet with quotas, two labels (one blind), sealed test commitment (waits on OD-1) | 35.1 |
| 42.2 | The spike: primitives timed alone, and the probe of whether a call scope reaches the kernel's provider call | 0 |
| 42.3 | The claim-grade scorer, and the recorded run published for the reference Spirit (the paid part waits on OD-1, OD-2, OD-5) | 1 |
| 42.4 | One stop sequence: durable hold first, tree kill, `effective` only when the tree and tasks are confirmed, the offline kill, the fence reason set | 0, 2, 35.9, 43.6 |
| 42.5 | In-flight provider, MCP (HTTP and stdio) and A2A calls can be cancelled; spend after a stop counted | 4 |
| 42.6 | The stop-latency harness: unmediated effects, forking grandchild, wide tree, all triggers, held writer and dying Host cells, the sample and extension rules | 4, 5, 36.2B, 36.2B2, 36.3, 43.2 |
| 42.7 | The foreign-agent leg: E38's hooks composed, container kill measured | 6, 38.9 |
| 42.8 | The fault-injection gate, per-condition tests, plants, the rows `halt`, `stop_sequence`, `inflight_cancel`, and (OD-6 B) five more | 0, 4 |
| 42.9 | The release journey: halt, needs-input, stop within the bound, a SIGSTOPped Host and the offline kill, both OKR readings, the empty retrofit list, the kernel ledger | 3, 7, 8, 39.2 |

**Lanes.** Halt: 42.1, 42.3. Stop: 42.0, 42.2, 42.4, 42.5, 42.6, then 42.7. Gate: 42.0, 42.4, 42.8. They join at 42.9. The stop lane does not wait on labelling.

**Requirements** (the epic's covers; written here because the epic file has none):

- **E42-REQ-01 (42.0, 42.1; INV-8, AD-12):** The golden sets, labels, quotas and expected observables shall be committed and frozen before any code graded against them, the test split as a digest commitment, and a changed byte without a new version shall fail.
- **E42-REQ-02 (42.2; AD-13, SQ-1):** The primitives of a stop shall be timed alone, and the reach of a call scope to the provider call shall be decided, before a bound is declared.
- **E42-REQ-03 (42.3; INV-8, OKR-5):** The halt scorer shall take the answer from the run, report per-stratum figures and intervals, mark a figure `claim: false` unless it is the first repeat of the first test-split run on a live record under a producer signature with the revealed split matching its commitment, and the repository shall publish that figure.
- **E42-REQ-04 (42.4; AD-13, INV-5):** A stop shall write a durable intent first, act on the whole tree, and report `effective` only when the tree and the target's tasks are confirmed and the after-stop list is empty; it shall survive a Host restart; an offline stop shall kill recorded survivors without the daemon.
- **E42-REQ-05 (42.5; AD-13):** A provider, MCP or outbound A2A call in flight, and a stdio MCP server, shall be cancelled by a stop, and spend after a stop shall be counted.
- **E42-REQ-06 (42.6; OKR-6):** The measured end-to-end stop P99 shall be published beside its declared bound for each class, trigger and load, with the pre-declared sample and extension rules, zero leaks and zero survivors.
- **E42-REQ-07 (42.7; INV-3):** A foreign agent shall be stopped by container kill inside the same bound and harness.
- **E42-REQ-08 (42.8; AD-11):** Every closed control shall list one fault-injection test per condition and a plant that makes it fail; the plan shall publish proven n of m.
- **E42-REQ-09 (42.9; OKR-5, OKR-6, AD-1):** The release journey shall halt a task, show a remote caller needs-input, stop within the published bound, kill the recorded survivors of a stopped Host offline, and the kernel ledger shall net at most zero.

## 18. Not verified and unconfirmed

- Whether a pending halt stops any Spirit beyond what the Spirit does itself (OD-3).
- The labeller and method of each existing corpus; whether the 30 evaluation rows guided Butler's prompt edits.
- The token count and cost of a recorded halt run.
- Whether a call scope can be attributed to a Spirit at the transport and reach the kernel's synchronous provider call without a kernel edit (the probe of 42.2).
- Which MCP call paths already run on `TimedHttpScoped` (only `butler_lanes.rs:703`, `:716` found).
- Whether a descendant Worker holds a token separate from its parent's.
- Container runtime kill time; the `intent` fsync time; pidfd availability on the release targets (macOS has none, `supervision.rs:36-47`).
- Whether 100 ms is reachable (SQ-1): the spike.
- The writer-lock hold times of the E36 operations.
- Whether a delegated writable cgroup is available on the reference runner (`linux.rs:493-523`).
- Whether `halt resolve` and a halt carry-over can drive the fence reason set without a kernel edit.
- AbstentionBench's third-party data licences and issue 17's count.
- That the first repeat is a fair single run: production temperature settings were not read.

## 19. The independent review (FableAnchor) and what changed

I took all eleven findings. I opened the code behind findings 1, 2, 10 and 11 myself; the other findings are design changes I accept from the evidence in the review and my own reading of `floors.toml` and the protocol.

| # | Finding | Change |
|---|---|---|
| 1 | `effective` with a descendant running | Verified: `signal_kill` is the direct child's pidfd (`supervision.rs:3768-3779`), header measurement `:20-27`, no group leader at spawn (`runtime.rs:724-732`). D11, D12: `kill_tree` and `verify_tree`, `effective` unreachable without pidfd or a tree primitive; stdio MCP and A2A in the inventory; classes (b) and (j) in the harness. |
| 2 | A stop forgotten at a restart; `effective` before settlement | Verified: the fence is in memory; E43 rechecks only the quarantine, budget, approval and halt state. D10: the intent **is** the existing durable quarantine hold (`quarantine.rs:1-7`, `admission.rs:1825`), written first; `settle_tasks` and the check list gate `effective`; the "restart finds the stop" case now holds (section 10). |
| 3 | Butler's figure is mostly arithmetic | Strata, quotas, the band on the model-driven stratum, precision's own n (D5, section 4). |
| 4 | Majority of five is not the Spirit that runs | The claim is the first repeat; mean and flips beside it (D6). |
| 5 | Tuning leakage closed only by procedure | Digest commitment for the test split, revealed with the run; no shared case across versions; drafting model recorded and never the scored one (D7). **A caveat the reviewer did not state:** AD-12 says a golden set's commit precedes the first story; a commitment satisfies the order but the repository then holds no plaintext until reveal, so a new `xtask` check (commitment against reveal, and case-digest disjointness across versions) is part of 42.1. |
| 6 | Labels reduce to one person | Blind second labeller; disputes by amending the rule sheet before freeze; the disputed subset scored apart; removals counted per category (section 4). The operator's dual role is stated in the story. |
| 7 | The harness can pass with the process alive | Unmediated effects, survivor check, wide tree, three triggers, extension rule (D15, section 8). |
| 8 | The spike is sixth; the spine says first | Now 42.2, right after the freeze; includes the kernel-reach probe. |
| 9 | "Every control proven" is one test per row, nightly | Conditions as a list, one test each; proven n of m; default switch states; open holes; CI plants for touched rows; E35's retrofit returned to E35 with a counted pending list (D16, section 12). |
| 10 | OD-3 B breaks AD-15 and shares the director's flag | Verified: an absent-means-off key is default-open (spine line 295), and `scheduler_loop.rs:458`, `:488` is the director's pause. OD-3 B is default on; the fence reason set (D17) owns `set_quarantined`. |
| 11 | No path outside the Host | Offline kill from a durable spawn record; no `PDEATHSIG` (grep); a SIGSTOPped-Host journey case (D18, section 11). |

**Where I qualify the review.**
- **Slices:** the review lists twelve; the brief limits the epic to ten, so I merged the scorer with the recorded run and the gate with the five rows. The recorded run is still its own paid, HITL phase inside 42.3, and the plan checkpoint may split it if the operator has not answered OD-5 by then.
- **The kernel line in finding 1's fix:** making the Worker child a group leader is a kernel edit (`runtime.rs:724-732`), not a free change; it carries its own ledger entry in 42.4.
- **Finding 5:** accepted with the AD-12 caveat above.
- **OD-3's evidence:** the reviewer marks "nothing fences a pending halt" unverified. It is: my grep found readers only; I keep it labelled unconfirmed.
- **AbstentionBench:** the reviewer marks the facts unverified. I opened the LICENSE (CC BY-NC 4.0) and the issue page on 2026-12-25; the 128 count is the issue author's.

**The hole today (finding 1), and the smallest fix now, outside this epic.** A Worker's grandchild survives a kill or an unload on the native tiers (T0 to T2). The evidence is the module header's own measurement and the direct-child signal. The smallest fix is two edits: (i) in `base_command` (`crates/maos-kernel-core/src/lifecycle/cli_wrapper/runtime.rs:724-732`) make the child a process-group leader with `CommandExt::process_group(&mut cmd, 0)` under `cfg(unix)`: **2 lines in the kernel crate**, so the fix needs its AD-1 offset in the same story; (ii) in `signal_kill` (`crates/maos-bin/src/supervision.rs:3768-3779`) send `SIGKILL` to the group with `rustix::process::kill_process_group` **before** the pidfd signal, while the leader is still unreaped so the group id cannot be reused (the argument the stdio transport already makes, `stdio.rs:114-120`); `rustix` with the `process` feature is already a dependency of both crates. A cgroup-placed Worker could add `cgroup.kill`. It does not cover a descendant that calls `setsid`, and it does nothing on macOS. A ticket text is in `asks/bug-worker-grandchild-survives-kill.md`. The fix is being made on the branch `pch/skill-gate` (its tip b9e60903 holds no process-group change yet, read 2026-12-25). If the fix lands first, 42.4's `kill_tree` for the native tiers is a call to it.
