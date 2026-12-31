# Breaking Changes

This file is the **CI-enforced** ledger of breaking changes to the MAOS ABI and
manifest surface (NFR-Maint-7). Every breaking change MUST land with a dated
`## YYYY-MM-DD` entry below, and every entry MUST carry a `**Migration:**` line
describing how a Spirit author / operator adapts. The `check-breaking-md`
discipline gate fails CI when an entry is missing its migration path.

Entry taxonomy (newest first):

- `## YYYY-MM-DD — <short title>` heading
- prose describing what changed and why
- `**Migration:**` — the concrete steps to adapt

The ABI Stability Triple and the compatibility window live in
[`STABILITY.md`](./STABILITY.md) (generated from workspace state). This file is
the human-authored change ledger that complements it.

## 2026-12-31 — A peer's Agent Card is verified by the specification's procedure: upgrade a called peer before its caller (Story 39.3, ships in `v1.2.0`)

**What changed.** The Host verifies a peer's signed Agent Card by the A2A specification's canonical form (default values
removed over a closed field table) against the keys pinned for that peer, and by nothing else. A peer running a release
before this change signs its card in a form this check does not accept, so an upgraded Host refuses to call it until it
upgrades (operator ruling, 2026-12-29). A caller on the earlier release still accepts an upgraded peer's card. No setting
avoids the refusal.

**Migration:** Upgrade a Host only after every peer it calls. Hosts that call each other need one upgrade window:
[`docs/release/v1.2.0.md`](docs/release/v1.2.0.md), "A2A fleets". `maos preflight --upgrade` does not contact peers and
cannot report this.

## 2026-12-31 — The default OpenAI model is `gpt-6-luna`, called through the Responses API (ships in `v1.2.0`)

**What changed.** With no model pin, `v1.1.0` sent `gpt-4o-mini` to `/v1/chat/completions`. The default in the reviewed
model profiles is now `gpt-6-luna`, which is sent to `/v1/responses` with response storage disabled. The admitted model
ids are unchanged, and `gpt-4o-mini` can still be pinned; the vendor lists it as shutting down on 2027-01-14.

**Migration:** To keep a model, pin it in the manifest (`openai.<model>`). An OpenAI-compatible endpoint that serves only
Chat Completions does not serve the new default.

## 2026-12-31 — A Worker's run ends when the Worker does, even if another process holds its output open

**What changed.** After a Worker exits, the Host reads its output until the streams close, until they are silent for 2 s,
or for 10 s, whichever comes first. Before, a process outside the Worker's group (one that called `setsid`, or a helper of
the container runtime) that kept the streams open held the run, and the cleanup after it, for as long as it lived.

**Migration:** None for a Worker that waits for what it starts. Output that a detached process writes after the Worker
exited may be missing from the log.

## 2026-12-28 — the policy tool and its solver are part of a release (Story 43.14)

**What changed.** A release now holds six programs per target and the pinned cvc5: `maos-policy-check-<target>` and
`maos-cvc5-<target>` are new signed subjects with SBOM and provenance (six programs and the solver per target). The
`.deb`, `.rpm`, PKGBUILD and formula install `maos-policy-check` in the binary directory and cvc5 as
`libexec/maos/cvc5`, with cvc5's licence. A source build's policy tool is now `target/<profile>/maos-policy-check`
(it was `policy-check`).

`maos-okr-report.json` (the crash and model report) is a new signed subject listed in `SHA256SUMS-packages`.

**Migration:** A script that downloads or counts release assets must take the new names. Point
`POLICY_CHECK_BIN` at `maos-policy-check`, or install the package and set nothing.

## 2026-12-28 — `maos preflight` reports the policy tool and solver (Story 43.14)

**What changed.** `maos preflight` adds `policy_tool_finding` to its document, and `maos preflight --upgrade` adds a
`policy` finding: `policy_check_unavailable` (warning) when `maos-policy-check` or cvc5 is absent,
`policy_check_platform_unsupported` (warning) where no cvc5 is pinned, and `policy_check_digest_mismatch` (failure,
non-zero exit) when the solver is not the pinned one. The Host now also looks for the packaged `maos-policy-check`
beside `maos` and for `libexec/maos/cvc5` beside the binary directory.

**Migration:** A tool that reads either document must accept the new key and section. Install the policy tool and the
pinned solver from the release, or set `POLICY_CHECK_BIN` and `POLICY_CHECK_CVC5`.

## 2026-12-28 — A task store and a log restored out of step refuse the start, and `maosctl backup` includes the store (Story 43.11)

**What changed.**

1. A daemon whose task store and transparency log do not agree, or whose store database or local sealing key is
   missing beside its marker, exits 78 naming `task_store_out_of_step`. Before, the store was refused and the daemon
   served without task intake. This includes a store put back alone to before a task was delivered or erased;
   an offline `maosctl forget` refuses such a store, and one whose database is missing, too. It also includes a log put
   back alone to before a task ended.
2. `maosctl backup create` in a home with a task store needs the Host stopped, and writes `<dest>.tasks.sqlite3`,
   `<dest>.tasks.marker` and `<dest>.manifest.json` beside the log backup. `backup restore` checks the manifest and
   the key custody, refuses a home that already holds a store, and restores both. The signer state it restores is the one
   saved with the backup.

**Migration:** Stop the Host before `backup create`, keep the three files with the log backup, and keep
`<MAOS home>/secrets/task-store-master.key` (or the KMS key) separately: without it the restored store does not open.

## 2026-12-28 — `forget` erases the principal's directed tasks, ended tasks are removed after their retention, and the task store's schema is version 3 (Story 43.10)

**What changed.**

1. `maosctl forget --principal <p>` also erases what the directed tasks submitted by `<p>` hold (`<p>` is the tagged
   operator key, for example `operator:single-bearer`, or an A2A peer's name): request, result, data key and
   idempotency keys. A task still waiting or running ends `failed` `erased`. A retry of an erased key is refused
   `task_store_key_erased` until the task's replay deadline. The answer carries `tasks: {erased, pending}`; `pending` makes the
   whole answer `pending` (terminal code 5). A legal hold keeps the tasks.
2. A task's row, and its sealed result, are now removed `result_retention_days` (default 30) after it ended.
3. The store migrates to schema 3 on first open. An older binary refuses it.

**Migration:** Read a result you want to keep before its retention ends, or raise `[host.tasks].result_retention_days`.

## 2026-12-25 — A directed task's `TaskAssign` frame id is its attempt's id, every ended task has a terminal row, and the log keeps a permanent claim per task row (Stories 43.4 and 43.5, `pch/e43`)

**What changed.** Each dispatch of a directed task is an attempt with an id of its own. The visible differences from the previous build:

1. The `TaskAssign` frame id, the reply row's correlation (`maos.task-reply/<hex>`) and the `task.orphaned` key (`turn:<id>`) of a directed task are the **attempt's id**, not the task's id. A tool that looked a task's assignment or reply row up by the task id now finds none; the attempt ids of a task are in the task store (`attempt` table), and `task show` is unchanged.
2. The log row `task.<id>:accepted` is written once, by an append-once operation, and a table `transparency_log_task_events` (key task id and event kind) keeps a permanent claim for it, so a repeat writes nothing even after the row's segment expired. A task ended in any state (`completed` included) now gets one terminal row `task.<id>:<state>`, and the rows `task.<id>:claims_retired` and `task.store:opened` are new. A claim is deleted after the task's replay window by a retirement that leaves the metadata row `task.<id>:claims_retired`.
3. The first start of this build, on a store the previous build wrote, writes one more acceptance row for **every** task that store holds, one more terminal row for every ended task (completed ones included) and, for a task past its replay window, a `task.<id>:claims_retired` row, each with pid 0 and the task's `actor` again (also for a principal forgotten since; the older rows keep their own treatment). The older build set no marker and no claim, and the rows are metadata. A store this build created, or one imported from the log, is not affected.
4. Two additive `[host.tasks]` keys: `replay_safe_classes` (default empty: nothing is re-run) and `max_dispatches` (default 2, at most 16); a class this Host does not know and a count outside the range are refused at start with `host_config_setting`. Nothing re-runs a task yet: recovery by class arrives with story 43.8.

**Migration:** query the log's `TaskAssign` and reply rows of a task by its attempt ids (read them from the task store), not by the task id. Expect one extra acceptance and terminal row per live task at the first start, and the new `task.<id>:claims_retired` and `task.store:opened` intents in audit exports and alert rules that match on `task.` prefixes. Leave `replay_safe_classes` unset unless story 43.8 is in the build.

## 2026-12-25 — Directed tasks commit to a sealed task store before they are acknowledged: queued tasks run after a restart, a reused key with other text is refused, and the task error vocabulary is closed (Story 43.3, `pch/e43`)

**What changed.** The operator door's `ask` and the A2A `SendMessage` accept a task only through one sealed SQLite store, `<MAOS home>/tasks/`, with its master key in `<MAOS home>/secrets/task-store-master.key` (or the configured KMS). The visible differences from the previous build:

1. A task that was queued and never started when the Host stopped is **run after the restart**; before, it was lost from memory. A task left running is failed `interrupted_effect_unknown` and is never run again.
2. An idempotency key (door `--key`, A2A `messageId`) is matched with a request fingerprint: the same key with other text, or for another Spirit, is **409 `key_conflict`** (A2A: `-32602`). The retry of an identical request answers the original task even when its Spirit is now paused, quarantined or unloaded. A key names its task for the task's life and `[host.tasks].replay_window_days` (default 7) after it ends.
3. `ask_in_progress` and `task_log_unreadable` are no longer answered. New refusals: `task_store_fenced`, `task_store_unavailable`, `task_store_locked`, `task_store_full`, `task_store_quota`, `task_store_key_erased`, `task_seal_unavailable`, `task_seal_invalid`. `GET /v1/tasks/{id}` answers 503 with the store's code when the store cannot be read (it was 404 for a task it could not look up).
4. A task's `reason` is a **closed set** of 21 codes; a reason outside it is shown `dispatch_refused`. `task show` and `ask` answers carry `operation_id` and, once a task ends, `replay_until_ns`.
5. The rows `task.key.*` and the correlation `operator.ask.replay:<hash>` are no longer written; an older binary's rows are imported once, at the first start, from the audit trail.
6. New on-disk state: the task store directory and the master key file. They hold the task text and results, sealed. Back up and restore the MAOS home as one unit; a store restored without its key file cannot be opened (`task_seal_unavailable`).
7. Only a root that serves an operator door or an A2A listener opens the store, and it holds the store lock while it runs: a second root on the same home (`maos run`, `maos shell`) refuses asks with `task_store_locked`, and `maos serve` waits 10 s for its predecessor and then fails its start naming the lock (exit 75).
   Tasks an earlier process accepted are run again only by a daemon (`maos serve`, the cohort daemon). On a home with
   no daemon, a task accepted by `maos run` or `maos shell` that was not finished stays queued until one starts.

**Migration:** clients that retried an `ask` with the same `--key` and different text must send a new key; handle 409 `key_conflict` and 503 `task_store_*` and stop matching on `ask_in_progress` or `task_log_unreadable`. Treat `reason` as one of the closed set. Include `<MAOS home>/tasks/` and `<MAOS home>/secrets/task-store-master.key` in backups of the MAOS home. Run one serving root per MAOS home. A store fenced after an uncertain commit stays refused until an operator stops the Host, reviews the task by its key, and overwrites `<MAOS home>/tasks/task-store.fence` in place with the two lines `maos.task-store.fence.v1` and `state=clear` (see `docs/maos.dev/run-maos.md`).

## 2026-12-25 — Once an operator policy is approved, the Host serves the approved snapshot and never the configured file (Story 43.13, `pch/43.13`)

**What changed.** A new local offline command, `maos policy approve --policy <file> --matrix <file>`, runs the operator-policy analysis
(Story 43.12: the `policy-check` tool over a pinned cvc5, three checks against the approval matrix) and, only if it passes, records an
approved snapshot under `<MAOS home>/operator-policy/`. From then on the Host serves the snapshot, **not** the file named by
`MAOS_OPERATOR_POLICY_FILE`: that file is a candidate, and a candidate that is refused, that passes but was never approved, or that could
not be analysed leaves the snapshot running and is reported at boot (`policy_rejected`, `policy_change_pending`, or the code of what
stopped the analysis). The workflow for a change is: edit the file, run `maos policy approve`, restart the Host. There is no door verb
and no live reload. Each boot writes one Transparency Log row (`operator.policy_boot`) with the source, policy, matrix and analyser digests.

**What is gated, and what is not.** Only the policy the daemon's operator door evaluates. The installer-pinned trust record's
policy that the one-shots `legal-hold-release` and `collective-erase` evaluate, and the enterprise PDP policy
(`MAOS_PDP_POLICY_FILE`, `MAOS_PDP_POLICY_INLINE`), are not analysed and are unchanged. Integrity rests on file ownership: the snapshot,
`policy-check` and cvc5 must be owned by root or the Host's user and writable by no one else; a process running as the Host's user can replace them.

**What unset means now.**
- No snapshot, `MAOS_OPERATOR_POLICY_FILE` unset: unprovisioned, as before (every command `operator_unavailable`).
- No snapshot, file set and valid: the Host boots from the file exactly as before and prints `policy_unapproved`, **unless** an
  analysis already refused that exact file (`maos policy approve` printed a counterexample or an unsupported construct): then it prints
  `policy_rejected` and serves nothing until another file is approved or this one is approved again after the matrix or analyser changed.
- A snapshot exists and the variable is unset: the snapshot is served (`policy_file_not_configured`). **Unsetting the variable no longer
  disables commands.** To drop the approved policy, stop the Host and remove `operator-policy/approved.json` **and** `operator-policy/adopted`
  from the MAOS home (removing only the first refuses the boot with `policy_snapshot_invalid`, because a policy was approved and its snapshot is gone).
- A damaged, foreign-owned or other-writable snapshot refuses the boot (`policy_snapshot_invalid`, exit 78) and never falls back to the file.

**Migration:** to keep running today's policy, do nothing: it is served from the file with the `policy_unapproved` warning. To adopt the
gate, install `policy-check` next to `maos` (or set `POLICY_CHECK_BIN`) and the pinned cvc5 (`POLICY_CHECK_CVC5`), write an approval matrix
(start from `docs/samples/operator-policy/`), keep the policy and matrix files owner-only (mode 0600, not symlinks, at most 1 MiB), and as the
Host's user run `maos policy approve --policy <file> --matrix <file>`. A policy that widens the approved baseline is refused until the matrix
is edited first, and a changed matrix needs `--accept-matrix-change <sha256>` (the refusal prints both digests). To roll back, approve the
older file again; to remove, see above. `maos preflight --upgrade` reads neither policy file and cannot name any of this.

## 2026-12-25 — A Cedar policy that calls `isInRange` with two or more ranges is refused at load (Story 43.12, `pch/43.12`)

**What changed.** The workspace moves from Cedar 4.11.2 to 4.16.0 (the one version the policy analyser needs), and Cedar 4.15.0
stabilised RFC 99, a variadic `isInRange`: `addr.isInRange(range1, range2)`. At 4.11.2 such a call errored at every evaluation, and
Cedar skips an erroring policy, so the operator policy answered `unavailable` (HTTP 503) and the enterprise PDP
(`MAOS_PDP_POLICY_FILE`, `MAOS_PDP_POLICY_INLINE`) decided from the other policies (a `permit` that errored denied; a `forbid` that
errored allowed). At 4.16.0 the same policy would start to evaluate, and decisions would change. To keep every decision identical,
both loaders (`OperatorPolicy` and the enterprise adapter) now refuse such a policy **at load**, with an `invalid policy` error that
names the policy and the clause and echoes none of its text. A call with one range is unchanged.

**Migration:** search the operator policy file (`MAOS_OPERATOR_POLICY_FILE`) and the enterprise PDP policy for `isInRange(` calls with
two or more arguments, and write one range per call joined with `||`, for example `a.isInRange(r1, r2)` becomes
`a.isInRange(r1) || a.isInRange(r2)`. The operator policy then fails to load (the Host refuses to start on it, as for any invalid operator policy) and the enterprise PDP reports its policy invalid and fails closed, until the policy is rewritten.
`maos preflight --upgrade` does not name it: it reads the Host file (`host.toml`) and its cast, not the operator or PDP policy files.

## 2026-12-25 — A Worker's whole process group dies with it, and a registry yank list needs a consistent head and cannot replay (`pch/skill-gate`)

**What changed.**

1. Every Worker the Host spawns on the native tiers (T0 to T2, Linux and macOS) now leads its own process group. A stop, an
   unload, a root shutdown, a timeout, a crash cleanup or a dropped bridge kills the Worker's whole group, so a grandchild that
   holds the Worker's pipes no longer outlives it (before, the run stayed blocked until the grandchild exited). The reaper kills
   what an exited leader left in its group before it reaps the leader, and while it pumps a Worker's output it does so within
   100 ms of the leader's exit (a supervisor stop signals the leader only). A Worker that calls `setsid` leaves the group and is
   not reached; the container tier (T3) is unchanged.
   A Worker no longer receives a terminal's Ctrl-C directly; the Host's own shutdown stops it. A Host killed without running
   its shutdown (SIGKILL, abort) leaves the Worker groups running.
2. The registry client and the poller (every yank source) refuse a yank list that carries no authenticated head (`RegistryError::HeadMissing`) and a head below the
   list's own last entry (`HeadBelowEntries`); both stop the poll with the error in the Host log and move no cursor. The registry
   server always sent a head, so only a hostile or broken registry sees the refusal.
3. A signed yank is applied once per `(publisher key, nonce)`: the Host keeps the applied set beside the yank cursor
   (`yank_applied.json`, next to `yank_cursor.json`), and a signed entry served again under a new sequence is journaled
   `yank-replay` and ignored while its hold exists or the operator's release of it is recorded (in `holds.json`), including after a
   restart; if the hold store was lost or restored from an older copy, the repeat rebuilds the hold. A newly signed yank
   (a new nonce) acts again. Nonces applied before this release are not recorded: the first boot after the upgrade keeps the
   existing cursor (it is not discarded, so nothing the Host already processed is delivered again), but a hold released
   before the upgrade can be re-imposed once by a replay under a new sequence; release it again and the nonce stands.
   Rolling back: an older binary refuses a `holds.json` that records a release (unknown field `released`); delete that
   field before you start it.

**Detection.** `yank-replay`, `yank-head-inconsistent` and `HeadMissing` lines in the Host log and Transparency Log; a Worker's
stop now ends its grandchildren (`ps -o pgid` shows one group per Worker).

**Migration:** No manifest or key changes. A Worker that deliberately daemonizes a helper in its own group must `setsid` it (the
helper is then outside the Host's stop). A registry operator must serve `head` on every yank list (the shipped server does). After
the upgrade, if a previously released hold comes back, run `quarantine-release` again; no other action is needed.

## 2026-12-25 — A hot swap runs the launch's skills gate, and a successor that dropped `skill.author.self` can no longer author or propose (`pch/skill-gate`)

**What changed.** Two refusals an operator could not see before:

1. A hot swap (`maosctl spirit upgrade`, any policy, spawned or in-process successor) now runs the same skills gate a launch runs
   (`check_declared_skills`), before anything is fenced. A successor manifest whose `[skills] uses` names a skill the operator has
   not admitted (never discovered, pending, revoked) is refused `skill_unavailable`, and one that asks for more capability than it
   declares is refused `skill_escalation`. The predecessor keeps running unchanged. Before, the successor ran.
2. After a swap, a Spirit whose new manifest no longer declares `[capabilities.required.skill] author_self = true` gets
   `capability-denied` from the guest `skills.author` and `skills.propose` imports, with the same typed denial a recall it did not
   declare gets. Before, the call reached the skill port and minted under the predecessor's wider policy, and a Pending queue entry
   could result.

**Who is affected.** Operators who swap in a successor listing a skill that is not admitted at swap time, and authors whose successor
drops `author_self`. `ABI_VERSION`, the guest wire and the manifest schema are unchanged.

**Detection.** The swap refusal names `skill_unavailable: <id>` or `skill_escalation: <id>` in the `maosctl spirit upgrade` error; the denial
shows as `skill.author.refused:capability-denied` in the audit log and as `capability-denied` to the guest.

**Migration:** Before swapping, admit every skill the successor lists (`maosctl skills approve <id>`) or remove it from the successor's
`[skills] uses`; if the successor must still author skills, keep `[capabilities.required.skill] author_self = true` in its manifest.

## 2026-12-25 — The audit retention floor is 184 days, and `MAOS_AUDIT_KEEP_DAYS` is validated at boot (Story 36.5, `pch/36.6`)

**What changed.** `audit_keep_days` (Host file) and `MAOS_AUDIT_KEEP_DAYS` below 184 days now refuse the boot with
`host_config_setting` (exit 78); the floor was 90 (operator decision OD-2 B, 2026-12-24). A Host that ran with 90 to 183 days
in its file or its environment no longer starts. The variable is now checked at boot like the file key: a value that is not a
positive whole number refuses the boot too (it used to be refused once a minute by the rotation task while the Host ran).
An empty variable still means unset. Unset keeps every segment and `maosctl audit status` reads `unbounded_unset`.

**Migration:** before switching binaries run `maos preflight --config <host.toml> --upgrade`: it lists `audit_keep_days_below_floor`
with its fix. Set `audit_keep_days = 184` or more (or `MAOS_AUDIT_KEEP_DAYS=184`), or remove the key and the variable to keep
every audit segment. Segments already expired stay expired; segments sealed earlier still verify.

## 2026-12-25 — New `principal.forget` and `principal.forget.intent` rows carry no principal id (Story 36.6-B, `pch/36.6`)

**What changed.** The kernel's forget rows no longer name the forgotten principal (operator ruling, 2026-12-25). The
`principal.forget.intent` row body was `{"principal_hex": "<colon-grouped hex of the id>", "reason": …}` and is now
`{"reason": …, "form": 2}`; the `principal.forget` row body lost its `principal_id` field and still names its intent in
`completed_from_intent`. The id is kept in a table of the Host's log database (`forget_open`) from the intent until the
completion row, and is deleted with it. Rows written before this change are not rewritten: an evidence bundle, an audit export
or a `maosctl audit query` over such a log still shows both fields on those rows. Readers outside the Host that see the change:
an auditor's or a SIEM's script that reads `principal_id` from a `principal.forget` row or `principal_hex` from a
`principal.forget.intent` row finds neither on a new row; the bundle format, the receipts and `tools/verify-evidence/verify.py`
are unchanged. The stored `completed_report` of an `operator.forget.<op>:completed` row no longer holds `principal_id`
(top level and the receipt's copy); a replay still answers with both, filled from the caller's request. A new
`principal.forget.held` row has `hold_id` where it had `principal_id`. A new `principal.uninstall.scope` row is
`{"spirit_id", "form": 2}` where it had `principal_ids`, and the `principal.uninstall.held` terminal row has
`held_principals` and `erased_principals` counts where it had `held_principal_ids` and `erased_principal_ids` (the
operator's answer keeps the lists). A Host older than this change reads a new intent row
as a malformed intent: it refuses an evidence export,
keeps every segment at expiry and leaves that forget open (it does not complete or lose it); a current Host completes it.

**Migration:** match a forget by its intent id instead of the principal: the completion row's `completed_from_intent` is the
colon-grouped hex of the `frame_id` of its `principal.forget.intent` row. A script that must still handle old logs accepts
both shapes (`principal_id` / `principal_hex` present on rows written before the change, absent after). To find out whether a
given person was forgotten, repeat the forget at the Host (it is idempotent and answers from the durable report), not the log.
Do not downgrade the Host while a forget is open.

## 2026-12-25 — `maosctl audit replay` refuses a schema v1 bundle unless `--accept-legacy` (Story 36.6, `pch/36.6`)

**What changed.** `maosctl audit replay <bundle>` used to replay any JSON bundle with `entries` and exit 0. A bundle of
schema `maos.audit-bundle.v1` has no checkpoint marker, so nothing in it is verified against a signed head
(E36-REQ-82, -132): replay now refuses every entry as legacy and exits **3** without `--accept-legacy`, and with the flag
replays them and exits **5**. Replay's exit 3 means "legacy refused"; it is not the standalone verifier's exit 3 (a pass on
the backfill attestation). Only a file whose `schema_version` is exactly `maos.trajectory.v1` is replayed without a head, exit 0, and it now prints
one stderr line, "nothing in it is verified"; every other JSON with `entries` (a renamed schema, no schema) is legacy, one
stderr line per refused entry. `--trust` and `--accept-tail` on such a file exit 2. The input limits of the standalone
verifier now apply to every file replay reads (legacy and trajectory files included): JSON nested deeper than 16 levels
(replay allowed 128), integers of more than 20 digits, documents over 64 MiB, and the other limits of the verifier give exit
2 with `input_limit`; there are no `--max-*` flags, the limits are fixed. The trace-shape document
(ADR-028) is byte-identical for the same entries; labels and typed codes are printed on stderr beside it. The command also
gains `--trust`, `--accept-tail` and `--accept-legacy`, and reads evidence bundles (directory, tar, tar.gz): see
`docs/maos.dev/run-maos.md`, "Replay an evidence bundle". No other caller of `audit replay` exists in the tree.

**Migration:** a script or pipeline that replays a schema v1 audit bundle (`maos.audit-bundle.v1`, from `sealed-export`) and
expects exit 0 must pass `--accept-legacy` and accept exit 5 as its success status, or move to an evidence bundle
(`maosctl audit export-evidence --out <bundle> --audit-bundle <file>`) and replay it with `--trust <trust.json>`, where a
verified replay exits 0. Replay a trajectory bundle exactly as before.

## 2026-12-25 — `maosctl audit verify-segments` without a key no longer passes (Story 36.2-C, `pch/36.2-C`, ships in `v1.2.0`)

**What changed.** `maosctl audit verify-segments <dir>` with none of `--seed`, `--pubkey` or `--trust` used to check the
chain and the file digests, skip every signature and exit 0. A script could not tell "signatures are good" from "nobody
looked". It still checks the chain and the digests, prints `signatures not checked`, and now exits 2. It exits 2 as well
when a key was given but none could be derived for a segment's region.

**Migration:** pass the key the segments were signed with: `--seed <key>` on the Host, `--pubkey <hex>` elsewhere, or
`--trust <file>` with a manifest pin. A job that reads exit 0 as "chain intact" without a key must be given one.

## 2026-12-21 — Installed boot runs one launch gate list: a component that cannot compile is refused before a pid, and a revocation list is read before boot (Story 35.7, `pch/35.7`, ships in `v1.2.0`)

**What changed.** Installed boot now evaluates one ordered gate list per cast member before it loads anything
([ADR-076](docs/adr/ADR-076-validation-and-launch-run-one-gate-list.md)), the same list `maos preflight --config <host.toml>`
and `maos-spirit validate --host <host.toml> --package <package>` evaluate, and OKR-1 hole 5 (validation guarantees launch)
is closed. Four things an operator can see differ from `v1.1.0` and the earlier `v1.2.0` builds:

1. A component the runner cannot compile (the engine refuses it, or it imports an unsupported `maos:spirit` major) is
   refused **before a pid exists** with the code `launch_compile_failed`. It used to start and fail inside the runner
   session. The check runs `maos-wasm-runner --compile-check` in a short sandboxed child, so each installed member is
   compiled twice per boot; a runner that cannot be started refuses the member `launch_gate_unavailable`.
2. Boot reads the revocation list file (`latest.signed.json` in the CRL directory, `MAOS_CRL_PATH`) **before** installed boot.
   A signed list that matches an installed member's class and version refuses it `launch_revoked` (the poller started after
   installed boot and applied it to the kernel only). A list file that is present and does not verify (signed by another key, or
   `MAOS_CRL_TRUST_ANCHOR_PUB_HEX` unset) refuses **every** installed member `launch_gate_unavailable`; the poller used to log
   it and boot anyway. A recorded `auto-revoke` yank outcome refuses its member `launch_revoked`, a recorded `warn` outcome boots
   it with the warning `yanked`.
3. A member refused at boot now writes one `launch.<name>:refused` telemetry row (and one `launch.<name>:accepted` or `:held`
   row per member that boots), carrying the member, the outcome, the code and the warnings, ids and codes only, plus the
   vetter-key row `admission rejected: <code>` for a `launch_*` refusal. The stderr line, the first refusal's existing
   code and `host_config_installed_refused` (exit 78 under `serve`) are unchanged.
4. A member that fails more than one gate has every failing gate evaluated, and `maos preflight` lists all of them, but boot
   journals only the first, as before.

**Who is affected.** Operators whose cast holds an installed component the runner cannot compile, whose CRL directory holds a
stale, foreign-signed or anchor-less `latest.signed.json`, or whose scripts read the old late session failure. `ABI_VERSION`
(`1`), the guest wire (`wit/`), the manifest schema and every Host key are unchanged; no key was added and there is no warning
release.

**Detection.** `maos preflight --config <host.toml>` prints the disposition of every installed member before the Host
boots; at boot the stderr line `maos: installed spirit '<name>' refused at boot: <code>` and the `launch.<name>:refused` row
name it.

**Migration:** Run `maos preflight --config <host.toml>` (and `maos-spirit validate --host <host.toml> --package <package>`
before publishing) and fix what it lists: rebuild or replace a component whose code is `launch_compile_failed`; for a CRL
file that is present and unverifiable, remove it, replace it with a list signed by the trust anchor, or set
`MAOS_CRL_TRUST_ANCHOR_PUB_HEX`; make `maos-wasm-runner` available beside `maos` where `launch_gate_unavailable` names the
compile child. Scripts that expected the late runner-session failure should read the refusal at boot instead. Re-run the Host;
no other change is needed.

## 2026-12-21 — A budgeted CLI Worker is refused unless its grant binds the model, a price row prices it and its requests carry a cap (Story 35.5, `pch/35.5`, ships in `v1.2.0`)

**What changed.** A CLI Worker whose `[cli_wrapper] class_name` has an entry in the budget policy now has its provider spend
held at its egress proxy ([ADR-074](docs/adr/ADR-074-budget-precondition-to-start.md), amended), and OKR-1 hole 3 (metering)
is closed. `v1.1.0` and the earlier `v1.2.0` builds metered such a Worker and never refused it. Its `POST` to a provider the
daemon meters is now refused (HTTP 503, the code as the body, no upstream byte) unless the request's `model` is the model its
grant binds (`[grant.egress_models]`, exactly one grant naming its command), the policy has a price row for that model, the
route is `/v1/messages`, `/v1/chat/completions` or `/v1/responses`, and the request carries an output cap or the price row
pins the new optional `max_output_tokens` (1 to 100,000,000). The proxy also refuses (`budget_route_unpriced`) a request
whose input the body does not bound or whose features the provider bills apart: a remote image URL or file reference
(`image_url` not an inline `data:` URI, `file_id`, `file_url`, a `source` of `"type":"url"`), `previous_response_id`,
`conversation`, `container`, a stored `prompt` object, `web_search_options`, `mcp_servers`, and any `tools` entry that is
not a plain function (or, on the responses route, custom) tool, so hosted web search, code execution, file search and
computer use are refused; a request repeating any top-level key is refused `budget_liability`. A Worker with no policy entry, a schema-1 Worker and a Host on
the default `budget_refusal = warn` are unchanged.

**Who is affected.** Operators whose budget policy names a Worker class name: a Worker whose grant binds no model for a
provider, whose CLI calls a second model, whose requests carry no output cap against a price row without `max_output_tokens`,
or whose bound model has no price row, or that sends remote image URLs, chains by `previous_response_id` or enables a
hosted tool. `ABI_VERSION` (`1`), the guest wire (`wit/`), the manifest schema and the policy
`version` (1) are unchanged.

**Detection.** The Worker's provider calls fail with HTTP 503 and one of `budget_model_unbound`, `budget_route_unpriced`,
`budget_unpriced` or `budget_liability` as the body, and the Transparency Log holds a `sandbox.block.egress.<destination>`
row with the code as its reason. A Worker spawned with a budget and no bound model for a provider it can reach prints one
`maos: warn: Worker class ... binds no model` line. A budgeted Worker with no budget controller bound does not start.
`maos preflight --config <host.toml> --upgrade` lists each budgeted Worker's missing model binding (`budget_model_unbound`), unpriced bound model (`budget_unpriced`) and price row without `max_output_tokens` (`budget_output_cap_unbounded`), with the line that fixes it.

**Migration:** For each budgeted Worker class name: bind its model in the operator's `MAOS_HOST_GRANTS` file with
`[grant.egress_models]` (`anthropic = "claude-…"`, the exact string the CLI sends, one model per provider); add a price row for
that provider and model to the budget policy; and add `"max_output_tokens": N` to the row (at or above the CLI's own default
output cap) so a request with no cap is reserved at that ceiling. Make the Worker send images inline (base64 `data:`),
resend its history instead of `previous_response_id` or `conversation`, and use only its own function tools; a Worker that
needs a remote URL, a stored conversation or a hosted tool cannot be budgeted. To keep a Worker unheld, remove its entry from the budget
policy (it is then metered only, under `warn`). Re-run the Host; no other change is needed.

## 2026-12-21 — A private or loopback raw-stream endpoint needs an `outbound_private` declaration (Story 35.3, `pch/35.3`, ships in `v1.2.0`)

**What changed.** The raw streams the Host opens now connect only through `maos_domain::outbound::VettedAddrs`
([ADR-075](docs/adr/ADR-075-one-policed-outbound-factory.md), amended), and OKR-1 hole 1 (outbound) is closed. A cohort
peer, a Worker's upstream, the SIEM collector and the collective Postgres store (`MAOS_LOOM_POSTGRES`, a TCP host) that
answers a private or loopback address is reachable only when `outbound_private` declares the exact endpoint in its class
(`cohort=tls://addr:port`, `worker_egress=http://127.0.0.1:port` or `https://host:port`, `siem=tls://host:port`,
`postgres=tcp://host:port`), or, for the SIEM sink, when `MAOS_SIEM_ALLOW_PRIVATE` is set as before. `v1.1.0` dialed a
cohort peer at any address, admitted a literal loopback Worker upstream by code, and connected the store to whatever its
connection string named; there is no warning release for this change (operator ruling E35-Q1, 2026-12-18). A link-local or
reserved answer is refused whatever is declared. A public endpoint behaves as before, and a Unix-socket Postgres host is
unchanged.

**Who is affected.** Operators whose cohort peers, Worker destinations, SIEM collector or collective store sit on private
or loopback addresses (an in-enclave cohort, a lab Worker proxy to a local fixture, a Postgres on the same host or
network). Hosts that reach only public addresses are unaffected. `ABI_VERSION` (`1`), the guest wire (`wit/`) and the
manifest schema are unchanged.

**Detection.** The cohort route is refused before any socket with a typed `outbound_*` refusal; a Worker request is refused
`unsafe-upstream-resolution`; the SIEM delivery fails with the `outbound_*` code; `maos serve` with a refused store stops at
schema init (`maos: loom-lite schema init failed: ... outbound_private_refused`). `maos preflight --config <host.toml> --upgrade` lists
each undeclared endpoint (every pair `outbound_io::configured_endpoints` returns, Worker grants included) with the one
`outbound_private` element that admits it.

**Migration:** Add one `outbound_private` element per private or loopback stream endpoint, in the Host file or in
`MAOS_OUTBOUND_PRIVATE` (comma-joined): `cohort=tls://10.0.1.7:9443` for each cohort peer address and port,
`worker_egress=http://127.0.0.1:8080` (or `https://host:port` for a granted name that resolves privately) for each such
Worker destination, `siem=tls://10.0.0.5:6514` for the collector (or keep `MAOS_SIEM_ALLOW_PRIVATE=1`), and
`postgres=tcp://10.0.2.9:5432` for the store's host and port. Re-run the Host; no other change is needed.

## 2026-12-21 — A private or loopback endpoint needs an `outbound_private` declaration (Story 35.2, `pch/35.2`, ships in `v1.2.0`)

**What changed.** Every HTTP request the Host makes (provider, registry, MCP, KMS, OTLP, A2A, OAuth and OIDC) now goes
through one policed factory ([ADR-075](docs/adr/ADR-075-one-policed-outbound-factory.md)). A private or loopback
endpoint, and plain `http` to a literal loopback address, is reachable only when the exact `class=scheme://host:port`
is declared in the new Host key `outbound_private` (`MAOS_OUTBOUND_PRIVATE`, absent means none) or an existing
per-endpoint flag admits it (`MAOS_MCP_<S>_ALLOW_PRIVATE`, `MAOS_MCP_<S>_OAUTH_ALLOW_PRIVATE`, `MAOS_OTLP_ALLOW_PRIVATE`,
`MAOS_KMS_ALLOW_PRIVATE`, `[host.a2a] outbound_allow_private`, the registry's `development_http`). `v1.1.0` admitted
literal-loopback `http` for KMS, OTLP, A2A and OAuth-MCP without a flag, left the Researcher's MCP servers unpoliced, and
admitted any provider and registry endpoint; there is no warning release for this change (operator ruling E35-Q1,
2026-12-18). The default Ollama endpoint is now `http://127.0.0.1:11434` (it was `http://localhost:11434`; a name over
plain `http` is never admitted), so a Spirit pinned with `provider_endpoint_pin` to the old default is refused
`endpoint_pin_mismatch` and needs the new pin. Raw-stream connectors (Worker egress upstream, SIEM sink, cohort TCP)
are unchanged here; hole 1 stays open until story 3.

**Who is affected.** Operators whose Host reaches a provider, registry, MCP server, KMS sidecar, OTLP collector, A2A peer
or OIDC issuer on a private or loopback address, an in-host Ollama at the default endpoint, or a Researcher MCP server on a
private address. Hosts that reach only public `https` endpoints are unaffected. `ABI_VERSION` (`1`), the guest wire
(`wit/`) and the manifest schema are unchanged.

**Detection.** The request is refused with `outbound_private_refused`, `outbound_loopback_refused` or
`outbound_http_refused`; a static MCP URI or a KMS or OTLP endpoint refuses the boot (`mcp_static_uri_refused`, exit 78,
and the KMS and OTLP endpoint refusals); an undeclared Ollama default is not registered and one
`provider_endpoint_undeclared` log row names the declaration to add.

**Migration:** For each private or loopback endpoint the Host uses, add `<class>=<scheme>://<host>:<port>` to
`outbound_private` in the Host file, or join the elements with `,` in `MAOS_OUTBOUND_PRIVATE`, for example
`outbound_private = ["provider=http://127.0.0.1:11434", "mcp=https://mcp.corp.example:8443"]` (classes: `provider`,
`registry`, `mcp`, `kms`, `push`, `otlp`, `a2a`, `oidc`; the port is mandatory, `http` only to a literal loopback
address, `localhost` is a name). Replace an explicit `MAOS_OLLAMA_URL=http://localhost:11434` with
`http://127.0.0.1:11434` and recompute any `provider_endpoint_pin` with
`printf %s 'http://127.0.0.1:11434' | sha256sum`. `maos preflight --config <host.toml> --upgrade` lists each undeclared endpoint, and the pin over the old default.

## 2026-11-26 — `[consent]` requires manifest schema 9 (Story 22-9, `22-9-manifest-schema-9`, ships in `v1.1.0`)

**What changed.** `MANIFEST_SCHEMA_VERSION` is now 9 (the supported window is `1..=9`; schemas 1 to 8 still load). A
manifest that declares a `[consent]` table (`[consent.recall]`) with `[class].manifest_schema_version` below 9 is
**refused at admission**. `v1.0.0` admitted a `[consent]` table at every manifest schema (it was documented as
"additive at every manifest schema", `RELEASE-HOLDS.md`, `v1.0.0` scope row 14), so a manifest that `v1.0.0` admitted
can be refused by `v1.1.0`. The release is numbered `v1.1.0`, not `v2.0.0`, by operator ruling 2026-11-26 (semver
option A); `STABILITY.md`'s deprecation promise (2 minor releases of warning) was **not** met for this change, and
this entry and the `ACTION REQUIRED` note in [`docs/release/v1.1.0.md`](docs/release/v1.1.0.md) are the notice.
The same release also refuses a `[consent.recall]` recipient id that the Host does not know (not an installed
package, not a member of the host file's cast or of the topology, not a loaded Spirit) with `consent_recipient_unknown`,
at admission and at a hot swap; `v1.0.0` format-checked the id only.

**Who is affected.** Operators and Spirit authors with a manifest that declares `[consent]` or `[consent.recall]` and
`manifest_schema_version` 1 to 8, or whose recipient ids name something the Host does not know. Manifests that declare
no `[consent]` table are unaffected at every schema from 1 to 9. `ABI_VERSION` (`1`), the guest wire (`wit/`) and the
ABI baseline are unchanged.

**Detection.** Admission refuses the manifest with the stable code `manifest_section_invalid` (`AdmissionRefusal::SectionParse`);
the refusal text is `[<section>] section: <detail>`, and for this case the section is `consent`:

```text
[consent] section: TOML deserialization failed: validation failed for consent: requires manifest_schema_version >= 9, got 8
```

(`got N` names the declared schema.) An unknown recipient is reported as `consent_recipient_unknown`. Source:
`ConsentSection::from_toml_str_at` (`crates/maos-manifest/src/manifest.rs`), `CONSENT_SINCE_SCHEMA = 9`, and the
admission mapping in `crates/maos-bin/src/admission.rs`; the witness is `crates/maos-bin/tests/consent_declaration_21_7.rs`.
Before upgrading, parse each manifest as TOML. If the top-level `consent` key is present, check
`class.manifest_schema_version`; this catches inline tables as well as `[consent]` and `[consent.recall]` headers.

**Why.** Story 22-9 (decision D-22-9-04 A) makes a `[consent]` table below schema 9 a refusal that is "never degraded
away": a declaration of who may recall a frame is not silently ignored or dropped under an older schema. The roster
check makes a typo or a removed recipient a load-time refusal instead of a restriction that names nobody.
The contract is ratified in `xtask/abi-ratifications.toml` as `22-9-manifest-schema-9` (operator, 2026-11-26); see the
[schema 9 page](docs-site/docs/manifest/v9.md).

**Migration:**

- Set `manifest_schema_version = 9` (or higher) in `[class]` for every Spirit that declares `[consent]`, then reload
  or reinstall it. Raising the number changes nothing else for a manifest that has no schema-9-only declaration; schemas
  1 to 8 keep loading when no `[consent]` table is declared.
- Make every `[consent.recall]` recipient id an installed package, a member of the host file's cast or of the topology,
  or a Spirit the Host loads (load and install order do not matter; the check also runs at a swap). Remove ids that name
  nothing.
- Read the schema 9 contract before upgrading production: `docs-site/docs/manifest/v9.md` (and the `22-9.b` row of
  `RELEASE-HOLDS.md`). Nothing re-validates a recipient that is uninstalled later.

## 2026-10-14 — T3 retained container lifecycle and terminal facts (Story 17-7)

The sandbox inspect report replaces `pid: u32` with `payload_pid: {"historical": N}`
and adds `container_id` (64 lowercase hexadecimal characters). The PID is a
historical startup observation and does not claim liveness. T3 `cli.subprocess.exit`
rows gain a fifth outer key, `container`, an object with six nested keys; native
rows retain their existing four-key shape. T3 classification now reports external
SIGKILL as `fault.signaled`, OOM as `fault.oom_killed`, and unavailable terminal
facts as `fault.truncated`.

**Migration:**

- Update sandbox-inspect readers to consume tagged historical
  `payload_pid` and `container_id`; never treat the historical PID as live or as a
  kill target.
- Update T3 exit-row readers to accept the exact fifth `container`
  object and its six nested keys. Keep native rows at four keys.
- Handle `fault.signaled`, `fault.oom_killed`, and
  `fault.truncated` as distinct T3 outcomes; do not infer SIGKILL from runtime
  code 137 when payload evidence is unavailable.
- Low-level `T3Launch` and `T3SpawnContext` constructors now carry
  optional `launch_custody`. Root-managed Workers register `ContainerLaunchCustody`
  before creation and retain it through initialization and teardown; standalone
  low-level callers without a root coordinator pass `None`.
- `Invocation::Exited` includes `stdout_complete` and
  `stderr_complete`. Preserve those flags when consuming bounded runtime output;
  incomplete inspect output cannot establish terminal facts, and incomplete
  removal diagnostics cannot certify volume cleanup.

Review repairs preserve the wire schema above. Cleanup now fails closed when
removal diagnostics are incomplete, keeps failed CID-kill reporting independent
of eventual removal, and shares launch cancellation and teardown deadlines across
the binding and bridge. Temporary state fallback parents are effective-UID-scoped.
The `i9_exempt` attribute now preserves generic parameters and where clauses,
including the borrowed launch-custody context.

## 2026-10-12 — Worker resource-ceiling admission and scheduler API cutover (Story 17-2)

Worker manifests now use schema 5 for the optional `resources.pids_max` positive
`u32`; omission remains `None`. Existing schema-4 and schema-5 manifests that omit
the field remain accepted, while pre-17-2 strict readers reject `pids_max` as an
unknown field. Worker CPU percentage, PID/tasks count, and FD count are independent
ceilings: `fd_max` is never a PID alias. CPU, memory MiB, PID/tasks, and FD limits
are each resolved independently to the strictest manifest/operator authority. T3
CPU percentages map to container `--cpus` (10 → 0.10, 100 → 1.00), with independent
PID default 64, memory default 256 MiB, and CPU default 1 when omitted. T3 FD caps
use explicit soft/hard `--ulimit=nofile`; a request above the inherited hard ceiling
is refused, not clamped. Native T2 uses pre-exec placement in a delegated cgroup-v2
domain with a daemon process leaf and owned per-spawn leaf; explicit CPU or PID caps
refuse when writable delegation is unavailable. A memory-only missing-cgroup fallback
retains RLIMIT_AS and optional RLIMIT_NOFILE and records one
`ResourceCeilingDowngraded=20` informational lifecycle row per successful fallback
launch. This event is not an SCB state transition and is produced only after live
worker ownership/observer registration. Journal append failure still panics; sync
errors remain ignored, so this adds no power-loss durability guarantee.

The public `scheduler::resource_ceiling::{apply_resource_ceiling,
ResourceCeilingHandle, IoError}` API is retired; this is a cutover, not a
compatibility-shim promise.

**Migration:** Stop calling the retired scheduler helper and do not replace it with
a compatibility shim. Submit the requested limits through the admitted `SandboxSpec`
and use the actual spawn path's owned guard/lifecycle; derive the spec from the
manifest and the same live operator authority used for admission. Preserve omitted
`pids_max` as `None`; update strict pre-17-2 readers before sending schema-5
manifests with that field. Keep CPU percentage, PID/tasks, and FD semantics
independent; in particular, migrate any caller that used `fd_max` as a process
count to explicit `pids_max`. Native T2 callers must arrange delegated writable
cgroup-v2 placement for explicit CPU/PID caps; T3 uses the supported Linux
rootless-container route. Do not treat a memory-only downgrade event as a state
transition or a durability guarantee.

## 2026-05-31 — v0.x → v1.0 ABI stability commitments activated (Story 7.5a)

Story 7.5a turns the v1.0 **ABI Stability Triple** `(kernel_version, abi_version,
manifest_schema_version)` from a published promise into mechanically-enforced
substrate. This entry documents a **policy activation**, not a source-level break
— all surface changes are strictly **additive**:

- The kernel now ENFORCES `min_substrate_version` at load: a Spirit whose
  declared minimum exceeds the running kernel is refused with a typed
  `SecurityError::ESubstrateTooOld` (FR8). Previously the field was parsed but
  never compared, so an incompatible Spirit admitted silently.
- The `manifest_schema_version` window is now fail-closed in BOTH directions at
  admission: below `MIN_SUPPORTED` → typed `SecurityError::EAbiTooOld` (N-2 hard
  refusal); above `MAX_SUPPORTED` → typed `SecurityError::EAbiTooNew` (a future
  Spirit is told a newer kernel is required — no silent warn-and-ignore window).
- `STABILITY.md` is published and generated from workspace state;
  `BREAKING.md` (this file) is published and CI-grep-enforced.

These are additive `SecurityError` variants on a kernel-internal enum; no
existing variant changed, `ABI_VERSION` stays `1`, `MANIFEST_SCHEMA_VERSION`
stays `2`, and `compliance.rs` is untouched. A manifest authored at
`manifest_schema_version = 1` (N-1) still loads — now with WARN-level
degradation notes for the newer sections it omits.

**Migration:** No action is required for any Spirit whose `[class]` section
declares a truthful `min_substrate_version` at or below the running kernel and a
`manifest_schema_version` within `MIN_SUPPORTED..=MAX_SUPPORTED`. A Spirit that
previously relied on a too-high `min_substrate_version` or an out-of-window
`manifest_schema_version` admitting silently must correct that field to match the
kernel it targets; the typed error names the exact mismatch (declared vs running
/ declared vs supported window).
