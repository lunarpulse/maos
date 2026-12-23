---
Status: ACCEPTED — ratified 2026-09-08 under Story 15-5, decision F8
Gate: `cargo test -p xtask --test decision_adrs_and_provisioning`
Decided: 2026-09-08
Accepted-in-PR: pending — Story 15-5
Revisits: `crates/maos-control/src/lib.rs:66-77`; read-only route tests at lines 607-611, 786-790, and 927-931; Story 16-1
Supersedes: nothing — this supersedes a rustdoc decision, not an ADR
---

# ADR-062 — One mutating operator surface

## Context

`maos-control` currently exposes a read-only loopback HTTP surface. Its
`handle_connection` authenticates the bearer before dispatch at
`crates/maos-control/src/lib.rs:286-297`, then serves four GET routes:
rotation windows, peer manifest versions, self identity, and per-Spirit
sandbox reports. The final route is parsed from the `/v1/spirits/` prefix.

The server reads only through the end of the HTTP headers
(`lib.rs:273-283`). It has no request-body parser. Its catch-all responds 404,
and `respond` maps 200, 401, 404, 503, and a catch-all 500; there is no 405 Method Not
Allowed phrase today.

The rustdoc decision at `lib.rs:66-77` describes the surface as READ-ONLY and
warns against a second trust path. Three tests preserve that posture. Two are
certificate-identity guards, not generic objections to operator mutation:
cohort manifest and rotation state may change only through signed manifest
reissue. Story 21-3 still depends on those guards.

`maos-cli` already has a loopback HTTP client at
`crates/maos-cli/src/subcommands.rs:1930-1975`. It performs authenticated GET
using `MAOS_OPERATOR_HTTP_ENDPOINT` and `MAOS_OPERATOR_BEARER_TOKEN`. The
required client delta is POST, request bodies, and typed errors—not acquiring
an HTTP client.

The existing `crates/maos-cli/tests/dep_kernel_core_free_test.rs` enforces that
`maos-cli MUST NOT depend on maos-kernel-core`. Linking `maos-control` would
cross that boundary because `maos-control` depends on kernel-core. Discovery
therefore remains a data contract rather than an in-process library call.

`maos init` has two execution arms (`crates/maos-bin/src/main.rs:1352` and
`:1699`). Both currently delegate to `maos_shell::run_init`, which writes
`MAOS_HOME/config.toml`. `control.json` does not exist in production source.

## Decision

The `maos run` and `maos shell` daemon process owns one loopback HTTP control
door. The door requires the existing bearer and accepts route-scoped POST
requests for state-changing operator verbs.

`maos init` mints the endpoint and bearer and writes both to
`MAOS_HOME/control.json`. Both init arms use the same writer. `maosctl`
discovers the endpoint and bearer from that file; the environment variables
remain explicit overrides. This preserves one trust path.

Story `16-1-daemon-post-surface-and-verb-retarget` implements POST parsing,
bounded request-body parsing, typed transport/application errors, and command
routing. `maos-cli` must not link `maos-control` or `maos-kernel-core`.

The general read-only posture is superseded. The certificate-identity
write-path exclusion is not. Cohort membership, peer identity, certificate
rotation, and serving-leaf replacement remain driven by signed manifest
reissue and never gain an operator POST mutation route.

The three existing read routes answer 405 to an authenticated unsupported
method. The two certificate-identity tests remain guards against mutation;
they are not inverted into acceptance tests. The generic read-only assertion
is narrowed to the preserved routes.

Authentication continues before route or method dispatch. An anonymous caller
therefore receives 401 without learning whether a path supports POST.

Every 405 body is a fixed byte literal. It must not echo or interpolate the
request line, path, headers, or body. `respond` accepts `&[u8]` literals today;
that property remains the response boundary so an operator log cannot become
an injection surface.

The stale `main.rs:9844-9853` pointer in the superseded rustdoc comment is not
carried forward. It no longer identifies the claimed warning.

## Consumers

- `16-1-daemon-post-surface-and-verb-retarget` builds the POST door,
  `control.json`, discovery, 405 handling, and verb retargeting.
- `16-2-shell-halt-registry-and-j0-scene` uses the door for halt operations.
- `19-2-fr20-enqueue-door-and-safe-point` uses it for queue mutation:
  `POST /v1/orchestrator/{id}` (queue, consumed at the `--epic` safe point),
  `POST /v1/orchestrator/{id}/recall` (recall all pending, intent row before
  the drain), and `POST /v1/spirits/{id}/pick` (a director's option pick on
  the running Butler, recorded in the boot-bound principal's namespace; 409
  `principal_unbound` when none). Both new routes authenticate before
  routing and are serialized per Spirit like every `{id}` verb.
- `21-3-durable-tofu-and-self-leaf-rotation` relies on the preserved signed
  manifest identity path rather than an operator mutation route.

## Rationale

A running daemon must own runtime state, so mutating one-shot CLI processes
cannot be authoritative. A single authenticated loopback door makes that
ownership observable without creating another in-process dependency edge.

Preserving the signed identity path separates operator control from peer trust.
The decision changes the general surface posture without deleting the exact
guards the certificate-rotation work still needs.

405 after authentication is precise for an unsupported method and does not
expose route existence to anonymous scanners. A static response body keeps the
new precision from introducing request reflection.

## Consequences

- `MAOS_HOME/control.json` becomes the discovery contract for local operator
  clients and must be written atomically with restrictive permissions.
- Existing GET reads remain authenticated and keep their current payloads.
- Runtime mutations reach daemon-held state rather than fresh-process state.
- Certificate and cohort identity state remain writable only by signed reissue.
- `MAOS_OPERATOR_HTTP_ENDPOINT` remains an override and must be registered when
  Story 21-4 widens environment-contract scanning to every crate.

## Amendment — Story 16-1

Amended in the same commit as the code it governs: measurement against the
built binaries disproved premises inside the Context and Decision above. Each
point below is a decision with its measured reason; sections above are not
rewritten except where a point says it supersedes them.

- **Door roots.** The daemon binds the door in exactly three roots — `maos run`,
  `maos shell` (a bare `maos` included) and `MAOS_ONE_SHOT=cohort-a2a-daemon` —
  gated by root, never by env presence. Measured: the bind preceded the one-shot
  dispatch and `maosctl` spawns do not `env_clear`, so every one-shot child bound
  the door and exited 1 `Address already in use`. The root set is static and
  reviewable; env presence is not a gate, it is data.
- **The three read-route POST tests are all guards.** The Decision asked that
  "the generic read-only assertion" be narrowed; measurement says none of the
  three is generic. All three HEAD `POST → 404` tests become post-auth 405
  guards — the third guards `self-identity`, which *is* "this host's signed and
  serving certificate identity", preserved above as a read. Nothing is narrowed;
  all three keep guarding.
- **The 405 phrase now exists.** The Context statement that there is "no 405
  Method Not Allowed phrase today" (`:21-23`) is SUPERSEDED:
  `crates/maos-control/src/lib.rs` answers 405 with the fixed body
  `{"error":"method_not_allowed"}` and the wire phrase `405 Method Not Allowed`.
  The governance-gate clause that asserted `require_absent("Method Not
  Allowed")` is flipped to `require_contains` in the same commit, so the gate
  now REDS if the phrase disappears again.
- **`control.json` keeps one writer: `maos init`.** Liveness is NOT recorded in
  the file — a file-stamped heartbeat is stale-state by construction. Liveness
  is the store lock set: `flock` on the home directory's own handle and on every
  durable store's directory handle. No lock file is ever created — a `.lock`
  file inside a store directory would change the file counts
  `erasure_uninstall_13_5b` asserts. Roots hold the set shared.
- **The durable offline arm.** The four durable verbs (`forget`, `uninstall`,
  `legal-hold-release`, `governance-admit`) run offline only when the offline
  child acquires the whole set EXCLUSIVELY; any lock held ⇒ typed `StoreInUse`.
  Connected-but-unresponsive is `DoorUnresponsive` and NEVER falls back to
  offline: a live daemon that cannot answer may still hold unflushed state, and
  writing around it is exactly the split-brain the set exists to prevent.
- **The 8787 fallback is retired.** The token-only `127.0.0.1:8787` fallback
  port is gone: configuration is the env overrides (both-or-neither) else
  `control.json`, and a silent port guess has no third place in that order.
- **`control.json` schema.** `{"version":1,"endpoint":"tcp://127.0.0.1:<port>",
  "token":"<64 hex>"}`, file mode `0600`, home `0700`. Every reader refuses an
  unknown `version` or a non-`tcp://` scheme: the version field is what lets a
  future transport (a Unix socket dissolves half this threat model) change the
  shape without old readers guessing.
- **Residual threat, stated plainly — closed by Story 17-1.** Before 17-1, a
  Worker inherited the daemon's environment and ran as the operator uid, so a
  bare, prompt-injectable agent CLI could read the `0600` `control.json` and use
  any exported `MAOS_OPERATOR_BEARER_TOKEN`. Since 17-1 every Worker runs in a
  verified T3 rootless container with no host home mounted and only the named
  `--env` entries MAOS passes, so neither is reachable; this surface itself is
  unchanged.
- **The `operation_id` contract.** A `503 handler_still_running` carries the
  id the PORT minted (the port, never the server — the server cannot know what
  it did not submit); the command runs to completion and writes exactly one
  Transparency-Log row whose `intent` contains that id, found by
  `maosctl audit query --intent-contains <id>`. A `503 spirit_busy` carries NO
  id because the command was withdrawn before it started — there is nothing to
  look up.
- **Upgrade over the door is hot-swap only, forward only, faithful
  successor.** `cold-swap` is refused typed: the kernel's cold-swap arm starts
  the successor under a new pid without `admit_spirit`, a door success there
  would report an unadmitted process. A non-increasing successor version is
  refused typed (measured: 0.3.0 → 0.2.0 reported `completed`). CRL import
  carries the CRL's own bytes, never a path — the daemon's working directory is
  not the operator's.

## Amendment — Story 19-7

Amended 2026-10-28 by Story `19-7-repin-consent-operator-surface` (decision
D-19-7-04, ruled A on 2026-10-28), in the same change as the code it governs.
The certificate-identity exclusion in the Decision above STANDS unchanged:
cohort membership, peer identity, certificate rotation and serving-leaf
replacement still have no operator POST mutation route. This amendment records
why one new POST route on the door does not cross that line.

- **The route.** `GET /v1/a2a/repins` lists pending re-pin requests;
  `POST /v1/a2a/repins/<peer>` with body
  `{"approve":bool,"boot_nonce":"<decimal>","actor":"<who>"}` records an
  operator decision; `maosctl a2a repin list|approve|reject` drives both. The
  control is installed only in the `cohort-a2a-daemon` root, the root that owns
  the receiving transport's pin store; a root without it answers 404, never an
  empty list. Same bearer, authentication before route, same `control.json`
  trust path as every other door mutation.
- **Nonce-only consent keeps the pinned fingerprint.** The route takes no
  fingerprint. An approval re-pins the peer's CURRENT pinned fingerprint — the
  certificate TLS already verified against that pin — with the peer's new boot
  nonce, and stamps the approval id into the pin. Re-arming NFR-Rel-6 restart
  detection for an unchanged identity is not an identity mutation: the POST
  never changes which certificate a peer is. Accepting a new fingerprint stays
  signed-manifest reissue only (the 14-2 rotation window), and durable TOFU
  stays `21-3-durable-tofu-and-self-leaf-rotation`.
- **What the consent binds.** Only a restart the receiver itself detected can be
  approved: no pending request ⇒ 404 `repin_not_pending` (nothing is
  pre-armed). `boot_nonce` must echo the pending observed nonce, else 409
  `repin_nonce_mismatch`. A request expires 300 s after detection ⇒ 409
  `repin_request_expired`. A reject consumes the request and leaves the pin
  invalidated. Every refusal leaves the pin invalidated.
- **Log before act; in memory only.** The I4 Approval Decision Log row
  (capability `a2a.repin`) is written before the pin changes; if it cannot be
  written the pin does not change (500 `audit_unavailable`). The door's
  completion row is `operator.a2a-repin.<operation_id>:<outcome>`. The re-pin
  lives only in the daemon's process-local store: a restart rebuilds pins from
  `[tcp] peer_pins`, and the daemon never writes operator config. Nothing
  consents automatically.
- **The read-route 405 guards stay.** `rotation-windows`, `peer-versions` and
  `self-identity` keep answering an authenticated POST with 405; the re-pin
  route is a separate path, not a widening of any certificate-identity read.

## Amendment — Story 22-4

Amended 2026-11-23 by Story `22-4-directed-task-ingress` (decisions D-22-4-02 to D-22-4-09, recommended
answers), in the same change as the code it governs. The certificate-identity exclusion in the Decision above
STANDS unchanged: cohort membership, peer identity, certificate rotation and serving-leaf replacement still have
no operator POST mutation route. Directing a task is not an identity mutation.

- **The two routes.** `POST /v1/spirits/<id>/ask` with body `{"text":"...","idempotency_key":"..."?}` becomes
  `OperatorCommand::Ask`; it completes once the task is accepted into the Spirit's bounded queue with
  `{task_id, spirit_id, state, replayed}`, and writes one completion row `operator.ask.<operation_id>:<outcome>`
  whose receipt carries the `task_id`. `GET /v1/tasks/<task_id>` is a read route (405 to every other method,
  fixed body) served by `task_status`; it writes no row and answers 404 `task_not_found` for an id the Host does
  not hold. `maosctl ask` and `maosctl task show` drive them. Same bearer, authentication before route.
- **The trust boundary (D-22-4-02 A).** The holder of the door bearer, the operator, may direct any running
  directable cast member; there is no per-Spirit opt-in, because the bearer holder can already load, upgrade,
  pause, unload and uninstall any Spirit through the same door. The task frame is **host-minted**:
  `HumanAuthored`, `Standard`, from the host pseudo-address `@maos-shell`, so the local consent gate treats it as
  operator authority, like a shell turn. **No other caller may mint it.** Spirits cannot reach the route (they
  have no door client and Workers cannot read `control.json`); A2A peers cannot reach it (the door is
  loopback-only and nothing in the A2A intake calls it). The Spirit's reply is the Spirit's own send, so the
  consent gate and the reply route's validation apply to it. The task record carries `origin = "door"` and
  `actor = "director"`; 24-1 replaces `actor` with the principal.
- **`serve` is a door root.** The door binds when the root is a shell, a run or the cohort daemon. `maos serve`
  is a run root (its Host file supplies the run arguments), so it binds the door and serves these routes; the
  "Door roots" list of Amendment 16-1 predates it.
- **Directable forms (D-22-4-03 A; Story 22-8 D-22-8-02/03 A).** Installed WASM-component cast members, and
  Mira. Mira is a native class: no mailbox turn answers a task frame, so a native `TaskRunner` hands the text
  to her own task handler in-process (`spirits/mira`: prompt adapter, deterministic diagnosis, per-subject
  memory, advisory) and journals the answer as the `TaskComplete` reply row (`maos.task-reply/<hex>`) before
  `completed`. The registry is the same one: bounds, accept row, idempotency key, halt correlation and
  restart read-back apply unchanged, and the runner acts with operator authority, as any directed task. Nash
  and every other native class, a `cli_wrapper` Worker and a single-session `maos run` component are refused
  with a typed 409 `spirit_not_directable`. A directed task to Mira ends `halted` through her own
  diagnostic-confidence scalar, which fires the `[epistemic_policy]` halt on her pid while the task runs.
- **A carried halt is resolvable only by the operator (Story 22-8, D-22-8-05 A).** Every Spirit termination
  still writes its halt receipt (NFR-Rel-11), and the pending-halt registry is in memory. Once per boot, after
  the Host file's (or topology's) manifest cast is admitted, `halt_carry` scans the Transparency Log, sealed
  segments included, for halts the cast member's admitted identity raised and no `halt.resolve` decision
  closed, journals one `halt.carried` row (kind 3, at the new pid, naming the old boot and pid) and re-admits
  it as `PendingResolution` under the same halt id. The old incarnation's receipt stays: the incarnation
  ended, the decision did not. A halt a `maosctl halt resolve` closed is never carried; a Spirit outside the
  cast (`maosctl load`, an installed component) carries nothing. The carried halt resolves through the same
  door route as any pending halt, once (`halt_already_resolved` after), so nothing but the bearer holder can
  resolve it. A `--once` run carries nothing.
- **Log before deliver; bounded; at most once.** The accept row precedes the 200 and the delivery; delivery
  happens only from the Spirit's own pump, one task at a time, so the door handler never waits on the mailbox
  channel. One running plus 32 queued per Spirit and 512 host-wide; a full queue is a typed refusal that mints
  no id. A stop leaves queued and running tasks `interrupted`, never re-run.
- **The 23-5 hand-off.** A remote request enters the same task registry only after `handle_intake`'s consent
  chain (TOFU pin, boot-nonce restart, consent granter and expiry, the accept allowlist and the cohort verdict),
  with its own origin, and never mints a `HumanAuthored` frame. 23-5 writes that part; 24-1 puts a Cedar
  decision before `submit`.

## Amendment — Story 22-5

Amended 2026-11-23 by Story `22-5-agents-list-and-session-view` (decisions D-22-5-02 to D-22-5-10,
recommended answers), in the same change as the code it governs. Two read routes join the door, behind the same
shared bearer, loopback-only and GET-only (405 with the fixed body to every other method), both before the
POST-only `{verb}` arm: `GET /v1/agents` (one object per Spirit: id, pid, state, form, originator, task,
`more_tasks`, `age_secs`, `spend {in,out}`) and `GET /v1/spirits/<id>/session` (an optional bounded JSON body
`{after_rowid?, after_decision?, limit?}`, `limit` 1..=500). Neither submits an `OperatorCommand`, takes an
operation id or writes a row; polling them never grows the log (D-22-5-10 A). The session route opens its own
`READ_ONLY | NOFOLLOW` connection to the daemon's audit store and never uses the Transparency Log adapter. Its
rows are **header only**: frame id, time, kind, intent, from/to, origin and a typed one-line summary built from
parsed fields. Payload bytes, a halt's Spirit-supplied `derived_from` and the operator's typed halt context are
never returned; an Approval Decision Log row is reduced to actor, capability, the decision and the resolution
**kind** (`provided_context`, `accepted_halt` or `authorized_override`). The scope is the current boot
(D-22-5-07 A). `maosctl audit query` remains the forensic path to full rows.

## Amendment — Story 23-5

The existing door bearer protects `POST /v1/a2a/send` with `{peer,text}` and
`GET /v1/a2a/send/<peer>/<task_id>`. The operator must configure the named peer
and its pinned public card key. The door does not accept arbitrary destination
URLs. It verifies the card before sending or polling; the two operations do
not confer local operator authority on the remote peer. See ADR-073.
A send reports the peer's task (`peer`, `task_id`, `state`, `kid`), or, when the peer
answers with a message instead of a task, that sanitized reply text with `peer` and `kid`.
A poll reports the task and its sanitized result text once the task has one. Both read the
wire shapes of A2A v1.0 exactly: `SendMessage` answers a task or a message, `GetTask` the
bare task.

The door verbs need only `[[host.a2a.outbound]]` entries: an outbound-only `[host.a2a]` table
runs them with no listener (ADR-071). A `bearer_file` for an outbound peer is a regular file, not
a symlink, without group or other mode bits, at most 4,096 bytes. A configured listener
`audience` must differ from the door's SSO audience.

## Amendment — Story 24.1

Status: **proposed with the 24.1 implementation**. Decisions D-24-1-01 through
D-24-1-07 were ruled A on 2026-12-07; this amendment records their intended
effect, not a claim that the implementation has landed. The certificate-identity
exclusion above remains unchanged.

- **Credentials (D-24-1-01 A).** Keep the loopback door and its constant-time
  bearer check. With SSO enabled, every verb and GET also carries one bounded
  assertion header, populated from a protected CLI assertion file and verified
  at admission; retain the existing per-mint rechecks. Refuse duplicate or
  conflicting credential headers, malformed assertions and body/header
  substitution; bound header and file sizes and reject CR/LF. A request body
  cannot supply its actor. For ask, derive the carried assertion from the same
  input and refuse ambiguity. Explicitly disabled SSO permits a valid bearer
  without an assertion; reject an unexpected assertion. Configured but
  unavailable SSO never falls back to bearer-only mode.
- **Actor and human decisions (D-24-1-02 A).** The immutable request actor is
  tagged: verified SSO issuer and subject, the shared local identity
  `single-bearer`, or an internal `policy:<rule>` actor constructed by the
  trusted rule loader, never by a request. Tags prevent a subject from
  impersonating a policy actor. SSO validity comes from verified claims, with
  the matched audience and checked time bounds, not body claims or policy
  attributes. Carry actor, action, target, intent and correlation through
  admission and completion; audit projections exclude credentials and full
  claim bags, and historical rows remain unattributed rather than acquiring
  invented identities. `single-bearer` identifies one shared credential, not
  a person. Even an explicit Cedar permit cannot authorize `SingleBearer` for
  Story 24.3 approve or Story 24.6 budget raise/override: journal the typed
  denial and make no approval grant or budget change. Other local verbs remain
  eligible under their own policies.
- **Provisioning (D-24-1-03 A).** Cedar uses a separate, explicitly provisioned
  operator action/resource namespace; do not broaden the Spirit policy or
  bypass the operator check. No matching permit means deny; missing or invalid
  policy configuration means unavailable. An unprovisioned installation cannot
  mutate until configured.
- **Target and precedence (D-24-1-04 and D-24-1-07 A).** Map every command
  exhaustively to its canonical action and typed resource, with normalized,
  delimiter-safe component encoding; never authorize a raw route prefix or a
  generic Spirit key in place of the actual target. Distinguish, for example,
  `halt:(spirit,id)`, `hold:principal`, `collective:(tenant,pid,namespace,key)`,
  host audit and peer re-pin. Derive the target without a state-bearing lookup,
  authorize it, then submit; an unauthorized pick must not reveal Butler or
  lane state. Direct shell submission uses the same admission boundary as the
  door. Actor-scoped task idempotency re-authorizes retries: a same-actor
  replay refers to the original result, without cross-actor receipts or a
  second effect. Operator allow is necessary but not sufficient: existing
  placement and team guards still apply, as does the Butler's separate
  boot-bound authority.
- **Audit and responses (D-24-1-05 A).** Make the admission decision durable
  before submission or effect, including a denial before returning 403
  `operator_forbidden`. A required audit write failure is a typed 500, not a
  success or a supposedly journaled denial. If a required completion receipt
  fails after an effect, report incomplete evidence/outcome with correlation;
  do not claim rollback or automatically retry. Unauthenticated requests
  return 401; an unavailable verifier or policy returns 503. Once authorized,
  preserve existing 404 `butler_not_found`, 409 `principal_unbound` and the
  existing `pick_*` codes and their pre- versus post-consumption meanings.
- **Offline one-shots (D-24-1-06 A).** `legal-hold-release` and
  `collective-erase` enforce the same operator admission and downstream guards
  before effects, including when launched directly. Resolve the actual opened
  store against a protected installer-owned registry and bind it to an
  installer-provisioned trust record: expected bearer verifier, SSO mode,
  issuer/audience, keys or discovery, algorithm policy and Cedar policy.
  Registry, policy and key sources must not be writable or replaceable by the
  bearer holder. Reject missing, mismatched or caller-overridden trust before
  effects; credentials come from the caller, but expected trust never falls
  back to environment or CLI settings. If this separation cannot be
  established, refuse offline operation.

  The offline audit open decides whether the two names designate one artifact
  from their held file identities, then checks newly observed regular-file
  descriptors against the held file and directory identities before its
  initialization writes. An unrelated regular-file descriptor observed during
  the check causes a retryable trust refusal. SQLite recovery at open or attach
  can still write the file found at the name before that check; a directory
  writer can plant a hot journal, replace SQLite sidecars, rename an impostor
  under a recognized sidecar name,
  or coordinate directory renames between the open and parent-identity read.
  The check detects a directory swap only while it is visible. In-process
  descriptor manipulation is outside this boundary.
- **Provisioning and upgrade runbook.** How to provision `MAOS_OPERATOR_POLICY_FILE` (a
  least-privilege Cedar example over `Operator::Actor`, `Operator::Action` and
  `Operator::Resource`), what an unprovisioned daemon does (every command is 503
  `operator_unavailable`), the single-issuer restriction for a static JWKS, the offline trust
  registry (`/etc/maos/trust/registry.json`: root ownership, modes, device and inode pins, bearer
  hash, policy and key files, and the backend identity pin for erase), the client assertion
  header and `MAOS_OPERATOR_ASSERTION_FILE`, and the ordered upgrade from an installed 23.x are in
  [ENT-2](../runbooks/ent-2-operator-authorization-provisioning.md). The debug-only trust-directory
  seam is a test device, not an operator feature, and the runbook says so.

## Amendment — Story 24.5

- **A governed collective digest read is a door command.** `POST /v1/collective/digest-read`
  with exactly `{target, spirit}` is `OperatorAction::CollectiveDigestRead`
  (`collective.digest_read`, target `peer:<host>`). It is human-only like the approval verbs: a
  shared bearer or policy rule is refused under an explicit permit. After 24.1 admission and a
  durable decision row, the door requires the named Spirit to be live, Running and not
  quarantined, then hands the verified `OperatorPrincipal` and the Spirit to the Host-owned
  producer. A host without the producer answers `collective_digest_unconfigured`; the verb is
  never a fixture path.
- **The sending Host attests (D-24-5-01 A).** The producer, never the caller, builds the
  delegation (issuer Host, boot/admission incarnation and Spirit, the operator's issuer, subject
  and policy-visible attributes, audience Host, `cohort:digest-read`, scope, request id,
  `issued_at`, and an exclusive deadline at most 60 s later and never past the operator
  assertion's `expires_at`) and ships it inside the request frame. No assertion or bearer is
  transmitted.
- **The receiving Host verifies before anything irreversible.** Under the cohort admission guard
  and at its own clock it refuses a missing, misaddressed, stale, future or over-long
  delegation before the policy evaluator and the mint; a replay of an admitted request id that
  changes the delegation is refused and never rides the first grant. A request without a
  delegation is refused under the governed posture (no fallback to the control principal).
- **Subject and context (D-24-5-02/03 A).** Cedar evaluates a namespaced `Spirit` entity built
  from typed components and `context.origin` / `context.operator`; the kernel mint stays with
  the local control Spirit. Local callers keep the PID entity and an empty context.

## Amendment — Epic 35, off-host operator face (story 35.9)

Amended 2026-12-22 by `pch/35.9` (E35 C-5, AD-21, AD-4 as amended; [ADR-077](ADR-077-one-tls-endpoint-and-the-off-host-operator-door.md)),
in the same change as the code it governs.

- **A second face of the same door.** A Host that sets `[host.remote_door]` (ADR-071) serves the operator door over TLS
  off-host. It is the same handler (`DoorHandler`) with the same routes, bounds and per-verb Cedar decision; only the admission
  mode differs.
- **The bearer never travels off-host.** The remote face refuses any `Authorization` header with 400 `operator_bearer_offhost`
  before a credential is read, and takes the `X-Maos-Operator-Assertion` header as the only credential (401
  `operator_assertion_required` when absent, 401 `{"error":"unauthorized"}` when it does not verify, 503 `operator_unavailable`
  when the verifier cannot be consulted). `OperatorCommandPort::authenticate_remote` takes no `BearerAdmission` and yields only
  a verified SSO principal; a remote request can never be `single-bearer` or a `policy:<rule>` actor.
- **Admission and Cedar are unchanged** (Amendment 24.1): the decision is keyed on the asserted principal and journaled before
  submit; no face context is added to the query, so a policy cannot keep a verb local-only.
- **The loopback door is unchanged**: bind rule (loopback only), constant-time bearer check, 401 body, assertion rules and
  routes. With SSO off its principal is still the shared `single-bearer`; the off-host door cannot be opened without SSO.
- **`maosctl`** reaches the face with `MAOS_OPERATOR_HTTP_ENDPOINT=https://<host>:<port>`, `MAOS_OPERATOR_CA_FILE` and an
  assertion, and sends no bearer. Release limits: `RELEASE-HOLDS.md` row 35-9.a; rows B1 and B2 are lifted by this story and
  story 24.1, and row 23-2.a is rewritten to the loopback door.

