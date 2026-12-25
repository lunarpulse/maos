---
title: "Epic 39 Reachable from other substrates — technical design"
template: arch-epic
version: 1.0.0
status: proposed
created: "2026-12-25"
revised: "2026-12-25"
companions: [contract.yaml]
sources:
  - ../epic-39-reachable-from-other-substrates.md
  - ../../../initiative-proven-composable-host.md
  - ../../../prd-proven-composable-host/prd-proven-composable-host.md
  - ../../../arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - ../../epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml
  - ../../epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml
  - ../../epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail.md
  - ../../epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents.md
  - ../../epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml
---

# Reachable from other substrates: technical design

Winston's design for [the epic](../epic-39-reachable-from-other-substrates.md), with Sofia's slicing discipline; [contract.yaml](contract.yaml) holds the shapes and the slices are in [tickets.toml](../tickets/tickets.toml). The binding parents are spine AD-4, AD-7 and AD-13, with AD-3, AD-9, AD-11, AD-12 and AD-15. **Nothing is built.** Twelve operator decisions (section 3) are open: this document recommends and decides none. Everything else is the architect's engineering decision inside the spine, with its reason (section 2).

**How the code was read.** The main tree at `/home/lunarpulse/dev_ws` (HEAD `0ebb5961`) for the A2A faces, the door, the halt registry and the shared TLS endpoint; the read-only worktree `/mnt/build/wt/e43` (HEAD `f6535cdb`, stories 43.1 to 43.3 built) for the task store, written below as `wt/e43:path:line`. E43's stories 43.4 onward are designed and not built, so every claim about them cites the E43 contract or design, never code. Outside facts carry the link and the date read (2026-12-25). Section 18 lists what could not be confirmed. No build, test, benchmark or outside-client run was made.

**The shape of the problem in one paragraph.** MAOS already has an A2A v1.0 listener that signs its cards and a client that verifies a peer's card. What it does not have is any way to tell an outside caller the truth about a task that stopped: today a halted task is served as `TASK_STATE_FAILED` with the text `halted` (`crates/maos-bin/src/a2a_view.rs:62-72`, `:14`, `:92`), no outside caller can answer it (client task ids are refused, `crates/maos-a2a-http/src/wire.rs:341-349`) and nothing says who may. The card checks are pin-only: no rollback floor, no retirement, no rotation. There is no MCP server at all (`crates/maos-mcp/src/lib.rs:3`: client only). And no agent MAOS did not define can be the target of a directed task. The design below adds one pure vocabulary that both faces read, makes every word computed at read time from what the Host knows, and keeps the operator's authority where it is: behind the door, unreachable from a foreign face by construction.

## 1. What the code does today

| Concern | What the code does | Consequence for the design |
|---|---|---|
| The A2A listener | `[host.a2a]` becomes a supervised TLS listener over `A2aAuthority` and `DirectedTasks`; bearer or client-certificate peers, per-alias consent (`crates/maos-bin/src/a2a_listener.rs:1-33`, `crates/maos-bin/src/a2a_authority.rs:1-17`). Absent table: no listener (`a2a_listener.rs:6`). | The A2A face exists; E39 changes what it says and what it checks, not whether it exists. |
| Four methods and no door verb | The backend trait has the methods of `SendMessage`, `GetTask`, `ListTasks`, `CancelTask` (`crates/maos-a2a-http/src/dispatch.rs:30`, `a2a_listener.rs:768-884`); `A2aAuthority` has `authorize`, `send_message`, `sent_task`, `get_task`, `list_tasks`, `cancel_task` and nothing else (`a2a_authority.rs:107-233`). Cancel answers `TaskNotCancelable` for an owned task (`a2a_authority.rs:233`, `a2a_listener.rs:868`). | Halt resolution is not reachable from A2A by construction today. The design keeps that a structural fact and makes it a test. |
| Peer tasks never carry the operator's authority | `accept_peer` mints origin `a2a`, actor = the peer name, no assertion, own quotas (`crates/maos-bin/src/directed_task.rs:705-722`); reads are scoped to the submitting peer (`a2a_authority.rs:189-232`). Recovery will fail a door task that needs an assertion and never gives a peer task one (`wt/e43` contract `requires_assertion`, line 35). | The authority ladder (section 6) is the existing one, extended to a second face. |
| The word for a halt is wrong | `wire_state` maps `Halted`, `Failed`, `Orphaned` and `Interrupted` all to `FAILED` (`a2a_view.rs:62-72`); a halted task carries the status text `halted` (`:14`, `:92`). | The PRD's "needs-input, not a timeout" is not met on the one face that exists. E43 removes `Interrupted` from this function (E43 contract `peer_view`, line 145) and leaves `halted` to E39. |
| No peer can answer a task | `contextId` and `taskId` in a `SendMessage` message are refused as `UnsupportedOperation` (`wire.rs:341-349`); `referenceTaskIds` and `extensions` likewise (`:350-358`, an empty array passes). | The A2A spec says a client continues an input-required task with a message naming the task (A2A section 3.4.3, https://a2a-protocol.org/latest/specification/, 2026-12-25). Refusing is the safe answer to a halt, but the card and the status must say so, or a conformant SDK retries into an error. |
| Blocking send | A `SendMessage` without `returnImmediately` waits up to `blocking_wait_secs` (60, `crates/maos-bin/src/host_a2a.rs:146`) for a terminal state and answers the current state at the bound (`a2a_listener.rs:769-840`; wake on `peer_completed`, `:798-807`). `is_terminal` is "not queued, not running" (`a2a_view.rs:74`). | A2A section 3.3.3 says a blocking call returns at a terminal **or interrupted** state; an input-required word has to end the wait. The wake is on task completion only: a halt resolution wakes nobody. |
| The halt, in the kernel | Three resolutions, `ProvidedContext`, `AcceptedHalt`, `AuthorizedOverride` (`crates/maos-domain/src/halt.rs:52-65`); states `PendingResolution`, `Resumed`, `Terminated`, `Overridden` (`:333-344`). The door verb `ResolveHalt` (`crates/maos-bin/src/operator_door.rs:1377`) runs `resolve_halt_command` (`:2619`). The registry is in memory (`crates/maos-kernel-core/src/halt/mod.rs:101-110`); `lookup_state` reads one halt (`:440`). | The resolver is the operator. Which of the three an operator picks decides what the task becomes. |
| A halt survives a restart for the standing cast only | `carry_over` re-admits a halt no `halt.resolve` ever closed as `PendingResolution` under the same id for a cast member (`crates/maos-bin/src/halt_carry.rs:1-12`, call at `main.rs:7416`); the listener starts later (`main.rs:11515`). | A halt on any other Spirit is gone after a restart. The word for it must then not be needs-input. |
| What the task finish does with a halt | `finish` lets a halt recorded while the task ran win over any answer and stores state `Halted` with `{halt_id, state}` (`directed_task.rs:1138-1143`, `halt_for_task` `:1267-1283`). E43 makes `halted` a terminal stored state (`wt/e43:crates/maos-task-store/src/model.rs:7-14`, `is_terminal` `:44`; PRD diagram `halted --> [*]`). | **The stored halt is terminal and its `halt_state` column is a snapshot taken at the terminal commit** (`wt/e43:schema.rs:36-37`): after the operator resolves the halt the column still says what it said. A word read from it would be stale the moment it is true. |
| The store | States `accepted`, `running`, `completed`, `failed`, `halted`, `orphaned`; `interrupted` is never stored (`wt/e43:model.rs:5-14`); 21 failure reasons (`:161`); scopes `Door` and `A2a` (`keys.rs:11-15`); `task()` reads a view (`view.rs:119`). The replay window starts at the terminal commit (E43 design decisions, line 50). | The word table is over these six states and 21 reasons. A new scope `Mcp` is an E43-file change (section 17, needs). |
| The card, as the Host issues it | Built once at boot per exposed alias and signed once with one ES256 key (`a2a_listener.rs:326-352`); the key is `<data root>/a2a/card-signing-key.p8`, created on first enable, `0600` (`:429-458`). The card has no issue time, no epoch and no second signature; its `version` is the manifest's `[class]` version (`a2a_listener.rs:73-84`); capabilities declare no streaming, no push, no extended card and no extension (`crates/maos-a2a-http/src/card.rs:149-153`). | A verifier cannot tell today's card from last year's. A key replaced on disk silently re-signs every card; nothing is journaled. |
| The card, as the Host verifies a peer's | One pinned JWK per peer from configuration; the card is fetched from the configured URL on every operation, verified by `verify_card_json`, its interface must have the configured origin, one verdict row is journaled (`crates/maos-bin/src/a2a_outbound.rs:331-390`, the verify call `:357`, origin check `:384`). `verify_card` trusts only the caller's keys, refuses `jku`, `jwk`, `x5u`, `x5c`, `crit` and any unprotected header, accepts at most four signatures (`crates/maos-a2a-http/src/jws.rs:24`, `:233-`). | The pin is real. Nothing orders cards in time (rollback), nothing retires a key, and a peer cannot rotate without the operator editing the one `key` and restarting. The HTTP cache headers the spec invites (A2A section 8.6) are unsigned and must never decide trust. |
| MCP | `maos-mcp` is a client (`crates/maos-mcp/src/lib.rs:3`); it speaks 2026-07-28 (`transport/streamable_http.rs:29`) with an OAuth client (`oauth/`). A search of `crates` for `server/discover`, `tasks/get`, `input_required` and `inputRequests` finds no match; `tools/list` appears only in the client's test stubs. | The MCP face is a new server: a new crate, not a mode of the client. |
| The shared TLS endpoint | One endpoint, one `Face` enum with `Mounted(&'static str)` "E39's MCP face" (`crates/maos-bin/src/tls_listener.rs:139-148`), an async driver with an absolute request deadline (`:953-`, module header `:15-20`), and an audience registry that refuses two faces with one audience (`:167-215`). | The MCP face mounts here; the audience rule is the token-confusion defence. |
| No agent MAOS did not define is directable | `is_directable` is "has a pump" (`directed_task.rs:547`); a pump needs a `TaskRunner` registered per Spirit (`:213`, `register` `:518`). E38's design runs a foreign agent as an ACP Worker or container Spirit and proves it against a scripted backend; it defines no directed-task runner (E38 design, "Evidence at the receiving end", D12; no match for "directed" in its design or contract). | The call from outside reaches nothing real until a runner exists. This is E39's, because E38 says "E39 owns outside calling" (E38 contract `okr`, line 243). |
| The real-case corpus | `crates/maos-eval/fixtures/` holds no `real-case-v1` today; E38 starts only after it is frozen (E38 contract `entry_condition`, line 12-22). E38's OD-1 (which agent) was open on 2026-12-24 (E38 epic note); the task for this design says the operator chose Docker Agent v1.174.0 on 2026-12-25. Release v1.174.0 exists, 2026-12-23, Apache-2.0 (GitHub API `docker/docker-agent`, 2026-12-25). | E39's golden set adds a version after E38's, as AD-12 says. |

## 2. Decisions made here

The architect's decisions inside the spine; none is an operator ruling and each can change without touching a frozen E36, E43 or E38 byte.

| Decision | Reason |
|---|---|
| **One pure crate, `maos-reach`, owns the word table, the reason table, the card rules and the authority constants.** It has no `maos-*` dependency and no I/O. The A2A face and the MCP face adapt its output to their wires. | The spine says E39 owns one mapping table (AD-13). `maos-a2a-http` has no `maos-*` dependency by design (its `Cargo.toml` comment) and the MCP face must not depend on it; a third place that both read is the only way the two faces cannot drift. |
| **Every outside state word is computed at read time from three things: the stored view, the live halt registry, and whether the terminal row is logged. It is never stored.** | The stored halt snapshot goes stale at the first resolution (section 1). A stored word would be a second record of a fact another component owns, with no owner for its update. |
| **A pending halt reads as needs-input with resolver `operator`; nothing a caller sends releases it** (OD-2). | The kernel's three resolutions are door-only today. A needs-input word invites an answer; the only answer that is safe is none. Section 5. |
| **A resolved halt reads as a terminal word; there is no outside "resumed".** `Terminated` reads as `REJECTED`; `Resumed` and `Overridden` read as `FAILED` with the reason `halt_released_task_ended` (OD-3). | E43's `halted` is terminal and "recovery never produces completed or halted" (E43 design, line 45). Telling a caller to keep waiting for a task the store has already ended would be the timeout this epic exists to remove, one step later. |
| **A halt the registry does not know reads as `FAILED` with `halt_state_unknown`, never as needs-input.** | After a restart a halt on a Spirit outside the standing cast is gone (section 1). Needs-input for a halt nobody can resolve is the lie the epic names. |
| **A terminal word is served only after the task's terminal row is logged** (OD-5); until then the word is `WORKING`, bounded by one wake. | The OKR-3 bundle must hold a row for every task a caller saw end. E43 publishes after the store commit and writes the row after it (E43 design lines 110-114); the gap is milliseconds, and a caller who saw `COMPLETED` for a task the bundle cannot show is the failure of the case. |
| **Every distinct word served to a caller is logged first, once per (task, face, word):** row `task.<id>:served` with codes only. No row, no word (the call errors). | The caller's transcript is the caller's claim. The Host's own row, covered by the signed head, is what makes "the caller was told it needs input" checkable (the lesson of E37's review: a number nobody signed proves nothing). Bounded: at most five rows per task per face. |
| **No outside read before recovery has given every acknowledged task an outcome.** The listener binds after the store's recovery completes. | A `running` row read before recovery is a task recovery will fail or re-run; serving it as `WORKING` promises more than the store knows (E43 design, section 8: recovery is a boot step). |
| **A2A keeps refusing client task ids and follow-up messages and keeps refusing cancel** (OD-2, OD-9), with refusals that name the operator as the resolver. | The three paths by which an outside client could answer in the operator's place are closed, and the closing is stated on the wire instead of discovered. |
| **MAOS is an OAuth resource server only.** The authorization server is the adopter's IdP, found through RFC 9728 protected-resource metadata; MAOS issues no tokens. | A token issuer is a second thing to defend; the door already validates OIDC (`maos-sso`), and the spine defers "OAuth server shape" to this design (spine, deferred decisions). |
| **The MCP face is stateless, answers JSON only, and exposes one tool, `maos.run_task`, plus the Tasks extension.** No `tasks/list`, no resources, no prompts, no sampling, no roots. | The 2026-07-28 revision removed protocol sessions (https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http.md, 2026-12-25): no session table to leak (the class of the `rmcp` advisory GHSA-9pj6-vhgr-3mwh, section 15). The Tasks extension has no list on purpose (ext-tasks v0.2.3, Security Considerations). A smaller surface is a surface that can be listed in a golden file. |
| **The MCP `idempotencyKey` is a required argument.** An unkeyed `maos.run_task` is refused `idempotency_key_required` (OD-8). | The Tasks extension and `tools/call` define no retry key (searched, section 18). A dropped connection between task creation and its answer would otherwise start a second run of a foreign agent. A control left optional is a control that is off. |
| **Effective rights are the configured grant intersected with the token's scopes, never the union.** | A user-delegated token can narrow, never widen. |
| **A foreign face refuses a request that carries door credentials** (`X-Maos-Operator-Assertion`, or the door bearer) as `door_credential_on_reach_face`, before authentication, as a counter and no row. | The door refuses `Authorization` off-host (spine AD-4); the symmetric rule keeps a token for one face from ever being tried at another. |
| **Card trust is a pin set plus an order, not a pin.** Keys are a list of at most three, each with an optional `retire_after`; the card must carry an epoch or a version that does not go down; a same-epoch or same-version card with different bytes is refused. HTTP cache headers, `ETag`, `Last-Modified` and `Age` are never inputs. | Section 7. |
| **The Host's own card is dual-signed during a rotation and carries a signed epoch.** `stage`, `promote` and `abandon` are operator commands; every card build journals the key ids and the epoch. | Section 8. |
| **The A2A extension URI is a URN, `urn:maos:a2a:ext:needs-operator:v1`, `required: false`.** | The A2A extension rules say a URI "is an identifier, HTTP access is not expected", must carry a version, and the `a2a-protocol.org` prefix belongs to the project (https://a2a-protocol.org/latest/topics/extensions/, 2026-12-25). A URN claims no host. |
| **No new Rust dependency and no new runtime Python dependency.** The independent card verifier is standard-library Python. | OD-10 and OD-11 record the options and why they lose. |
| **The caller's transcript is a witness, not the proof.** The proof is the bundle's rows; a joiner reads both. | Section 13. |

## 3. Operator decisions

Twelve rows, **all open**. The architect recommends and decides none. "Holds" names the stories that cannot start their affected part before the ruling; stories 39.0 and 39.1 build the cases for the recommended answer and re-select them if the ruling differs, as E37's 37.0 did for its rulings.

| ID | Question | Options and consequence | Evidence | Recommendation | Holds |
|---|---|---|---|---|---|
| **OD-1** (PRD OQ-4, seam table) | Which protocol versions does E39 pin, and how does it treat a pre-1.0 extension? | **A.** A2A `1.0` (interfaces say `protocolVersion: "1.0"`; the text read is the v1.0.1 release) and MCP core `2026-07-28` with the Tasks extension at tag `v0.2.3`; every Tasks word behind one profile constant in `maos-reach`, so a change to the extension changes one table and its golden cases. **B.** A2A 1.0 and MCP core only, no Tasks extension: a call that waits for an operator would have to be the core `input_required` result of `tools/call`, which the client answers by retrying the call, so the wait lives in the caller's retry loop, not in a handle. **C.** Wait for a 1.0 of the extension. | A2A: the specification page says "Latest Released Version 1.0.0" (https://a2a-protocol.org/latest/specification/, 2026-12-25); GitHub has a patch release v1.0.1, 2026-05-28, three bug fixes, one of them "TaskStatus values in the specification" (https://github.com/a2aproject/A2A/releases/tag/v1.0.1); section 3.6 of the specification says patch numbers "do not affect protocol compatibility" and are not carried in cards. MCP: the versioning page names 2026-07-28 the current revision (https://modelcontextprotocol.io/specification/versioning.md, 2026-12-25); Tasks is an optional extension `io.modelcontextprotocol/tasks` (https://modelcontextprotocol.io/extensions/tasks/overview.md); its repository's latest tag is `v0.2.3`, 2026-11-04, a 0.x version (GitHub API `modelcontextprotocol/ext-tasks`, 2026-12-25); the spec file read is `specification/2026-07-28/tasks.md` at that tag. The Python MCP SDK 2.4.1 states it supports 2026-07-28 (README at tag v2.4.1). | **A.** The only form in which a task is a durable handle with an `input_required` status; the pre-1.0 risk is contained by the single profile. | 39.5, 39.6 |
| **OD-2** | What may an outside caller do about a pending halt? | **A.** Nothing: the task reads needs-input with resolver `operator`; a reply is refused (A2A) or acknowledged and ignored with a log row (MCP). **B.** A caller may submit context that the Host holds as a proposal until the operator approves it at the door. **C.** A caller's context resolves the halt as `ProvidedContext` when the host configuration says so. | The three kernel resolutions are door verbs only (`operator_door.rs:1377`, `:2619`); `AuthorizedOverride` continues a Spirit past a halt (`halt.rs:61-65`). A2A section 7.6.4: a state that asks for authorization "MUST NOT" be treated as authorization (https://a2a-protocol.org/latest/specification/, 2026-12-25). Tasks extension: `inputRequests` are "subject to the same trust model" as elicitation and "a task is not a higher-trust channel" (ext-tasks v0.2.3, Security Considerations). `tasks/update` "SHOULD" ignore keys that are not outstanding (same file). | **A.** B and C make an outside party a second operator or a proposer the operator must audit; neither is needed to show the state. | 39.1, 39.2, 39.6 |
| **OD-3** | What does a halted task read as once the operator has resolved the halt? | **A.** A terminal word: `Terminated` is `REJECTED`, `Resumed` and `Overridden` are `FAILED` with reason `halt_released_task_ended` and `retry: unknown`; the caller sends a new task. **B.** Make the stored halt non-terminal so the same task continues after `ProvidedContext`: a new E43 state, an E42 halt-durability change, and a change to the PRD's task diagram. | PRD diagram `halted --> [*]`; E43 design: recovery "never produces `completed` or `halted`" (line 45); a halt held only in memory is lost across a kill and the task reads failed (E43 ticket 6, notes); the stored `halt_state` is a commit-time snapshot (`wt/e43:schema.rs:36-37`). | **A.** B is a later initiative's, after E42 makes halts durable. | 39.1 |
| **OD-4** | Does a task held for an operator's approval (not a halt) also read as needs-input? | **A.** Yes, same table, `kind: approval`, resolver `operator`. **B.** No: it reads `WORKING` until the hold expires, and RELEASE-HOLDS says so. | E38 D9 and 38.4: a held operation waits for approval or a native halt and is refused at expiry; the hold is bound to run, session, turn and request (E38 design). Whether a hold can be read by task id is not known (section 18). B leaves the outside caller waiting on an operator with no word for it: the timeout this epic removes, for a different cause. | **A** if 38.4 exposes a read keyed like `halt_for_task`; otherwise **B** with the boundary written. | 39.2 and 39.7 (approval rows only) |
| **OD-5** | When may a terminal word be served? | **A.** Only after the task's terminal row is logged (decided in section 2). **B.** At the store commit, as E43's design allows. | E43 publishes after the commit and writes the row after it, and recovery repeats a missing row (E43 design lines 110-114, K-matrix). Under A the caller sees `WORKING` for the gap; under B a caller can see `COMPLETED` for a task whose row a crash then delays. | **A.** The OKR-3 bundle must hold the row for every task a caller saw end. | 39.1, 39.2 |
| **OD-6** | How is a peer card's order checked when the peer sends no MAOS epoch? | **A.** The `version` must be `MAJOR.MINOR.PATCH` of decimal integers and may not go down; an equal version with different card bytes is refused. **B.** The configuration names the exact `card_version`; any other is refused until the operator edits it. **C.** No order check (state the limit). | A2A section 8.4.3: "Expired or revoked keys MUST NOT be used"; section 8.6: caches are HTTP's and unsigned; the card's `version` is a free string (section 4.4.1). The Host's own cards will carry a signed epoch (section 8). | **A**, with **B** as the form for a peer whose version is not three integers; **C** is the E39 limit for first sight. | 39.3 |
| **OD-7** | May CI use outside implementations as the callers of the case? | **A.** Python `a2a-sdk` 1.4.1 (Apache-2.0, released 2026-12-08; OSV lists no advisory for the PyPI name, 2026-12-25) and `mcp` 2.4.1 (MIT, released 2026-12-23; OSV lists six, among them GHSA-hvrp-rf83-w775, experimental task handlers let any client read and cancel another client's tasks, a defect in the SDK's server half, which the test does not run; fixed versions not checked) as test clients only, pinned by hash, never shipped; Python 3.11 or newer. **B.** Only clients written in this repository (they share our reading of both specifications; the lesson of E37's OD-1 D). **C.** One manual run by a person with a client of their choice, outside CI. | PyPI JSON for both names, 2026-12-25; OSV queries (`api.osv.dev`, 2026-12-25); the `a2a-sdk` README says it implements specification 1.0 over JSON-RPC (tag v1.4.1). Not in `Cargo.lock` (they are Python). Whether `a2a-sdk` verifies card signatures is not confirmed (section 18). | **A**, plus the standard-library card verifier of section 7 for the signature leg. | 39.8 |
| **OD-8** | Is the MCP `idempotencyKey` argument required? | **A.** Required: an unkeyed call is refused. **B.** Optional: an unkeyed call is a fresh task each time. **C.** Derived from the principal and a hash of the arguments: two intended identical tasks collapse silently. | Neither `tools/call` nor the Tasks extension defines a retry key (the 2026-07-28 tools page and the extension file were searched for "idempot", no match, 2026-12-25). E43's store dedupes by a scoped key with a request fingerprint (`wt/e43:keys.rs:8-60`, `model.rs:51-60`). | **A.** | 39.5 |
| **OD-9** | May an outside caller cancel its own task? | **A.** No: A2A answers `TaskNotCancelable` as today; MCP answers a typed error, not the empty acknowledgement. **B.** Yes, as a stop request through E42's sequence once it exists. | The stop sequence is called by operator revocation, budget denial and registry quarantine (AD-13), not by a task's caller. The Tasks extension allows an acknowledgement with no effect ("cooperative", ext-tasks v0.2.3), which would tell a caller their cancel worked. | **A** for this epic; **B** is an E42 follow-up. | 39.2, 39.6 |
| **OD-10** | Build the MCP server on the locked HTTP stack, or import a Rust SDK? | **A.** Import `rmcp` 3.17.0 (Apache-2.0; not in `Cargo.lock`: `grep -c 'name = "rmcp"' Cargo.lock` is 0). **B.** Hand-build four methods on `hyper` 1.10.1, `hyper-util`, `http-body-util` and `tokio-rustls`, all in `Cargo.lock` (`:1925`, `:1945`, `:1891`, `:5235`), as `maos-a2a-http` does. | OSV lists five advisories for `rmcp` on surfaces this face would use: GHSA-33f5-2c5q-wgwj (protected-resource metadata resource field not validated), GHSA-89vp-x53w-74fx (DNS rebinding in the Streamable HTTP server), GHSA-9pj6-vhgr-3mwh (unauthenticated session-table leak in the Streamable HTTP server), GHSA-9g45-5xwm-f3wc, GHSA-c9xm-49cp-xcr9 (client side); fixed versions, 2026-07-28 and Tasks-extension support and the dependency closure were not checked (crates.io API and OSV, 2026-12-25). `a2a-rs` 0.12.2 (MIT) was seen and is not needed: `maos-a2a-http` exists. | **B.** New dependencies: none. | 39.5 |
| **OD-11** (PRD OQ-4) | How is OKR-3 sharpened for this epic? | **A.** Passable: one case, a foreign agent called from outside over A2A or MCP, whose bundle verifies and whose every served state has a row. Good: three cases across both protocols (A2A complete, MCP complete, one halt-to-needs-input with a restart and a retry). E39 builds and runs all three; E40 grades. **B.** Passable only; the other two are E40's. | PRD OKR-3 row (bands "1 case" and "3 cases across 2 protocols"); epic Done-when "candidate real case"; the grade is read at E40's exit (epic file). | **A.** | 39.0, 39.8 |
| **OD-12** | How is an MCP caller enrolled? | **A.** A configuration table maps `(issuer, subject)` to a caller name with intents and aliases, default deny: the shape of `[[host.a2a.peer]]`. **B.** Map an identity-provider group claim to a role. | `AuthenticatedPrincipal` holds `subject`, `issuer`, `audience` and an `attributes` map (`crates/maos-domain/src/ports/identity_assertion.rs:15-26`); whether a group or scope claim reaches `attributes` is not confirmed (section 18). The A2A face enrols by name (`a2a_listener.rs:595-660`). | **A**; B is additive later. | 39.5 |

## 4. Seam V1: the words

### 4.1 Versions pinned and why

A2A **1.0**, text of v1.0.1; MCP core **2026-07-28**; MCP Tasks extension **v0.2.3**, `io.modelcontextprotocol/tasks` (OD-1). Both protocols were read at their latest released version on 2026-12-25: A2A because it is the only released 1.x line and its patch releases do not change compatibility; MCP because the versioning page names 2026-07-28 the current revision and the repository already speaks it as a client (`transport/streamable_http.rs:29`). The extension is the one pre-1.0 piece; it is isolated in one profile so its change costs one table, and the design does not use any of its optional parts (notifications, `subscriptions/listen`).

### 4.2 The function

`outside_word(view, halt, row_logged) -> Word`, pure, in `maos-reach`:

* `view` is the stored view of one task: state, reason, halt id, `has_result`, replay window, times (`wt/e43:model.rs:122-150`).
* `halt` is one of `None`, `Pending`, `Terminated`, `Resumed`, `Overridden`, `Unknown`, read from the live registry by halt id (`halt/mod.rs:440`) when the stored state is `halted`, and by Spirit (`halt_metadata_for_spirit`, `:417`, then `lookup_state`) when the stored state is `running`; `Unknown` is "the id is not in the registry".
* `row_logged` is the stored `terminal_logged` flag (`wt/e43:view.rs:11`, column list).

### 4.3 The table over the six stored states

| Stored state | Condition | A2A word | MCP status | The honest meaning |
|---|---|---|---|---|
| `accepted` | none | `SUBMITTED` | `working` | accepted and durably recorded, not started. MCP has no submitted status: the first status after creation is `working`. |
| `running` | the Spirit has no pending halt and no pending hold | `WORKING` | `working` | an attempt is active (E43: `running` holds exactly while an attempt is active, design line 110). |
| `running` | the Spirit has a **pending** halt (or, OD-4, a pending approval hold) | **`INPUT_REQUIRED`** | **`input_required`** | a held foreign run: E38's hold keeps the turn open and decides again after the operator resolves (E38 D9), so the task is not ended and can return to `WORKING` or end by the table's other rows. A halted Spirit runs nothing, so a pending halt on the Spirit blocks its one running task whichever task raised it. |
| `completed` | terminal row logged | `COMPLETED` | `completed` | answered; the artifact is the redacted result only. |
| `completed` | terminal row not yet logged | `WORKING` | `working` | OD-5: not served as ended until the row exists; bounded by one wake. |
| `failed` | reason r | per section 4.4 | `failed` | ended with a reason from the closed set. |
| `orphaned` | none | `FAILED` | `failed` | the Spirit that held it ended; reason `orphaned`, retry `unknown`. |
| `halted` | halt `Pending` | **`INPUT_REQUIRED`** | **`input_required`** | the Host holds it for the operator's decision (section 5). |
| `halted` | halt `Terminated` | `REJECTED` | `failed` | the operator accepted the halt as final; reason `halt_accepted`, retry `no`. |
| `halted` | halt `Resumed` or `Overridden` | `FAILED` | `failed` | the operator released the Spirit; this task ended at the halt; reason `halt_released_task_ended`, retry `unknown` (OD-3). |
| `halted` | halt `Unknown`, or no halt id | `FAILED` | `failed` | nobody can resolve this halt; reason `halt_state_unknown`, retry `unknown`. Never needs-input. |
| any other value | | `FAILED` | `failed` | reason `unmapped_state`; a store state added without a row here fails closed and the parity test fails the build. |

`interrupted` is never an input: it is an in-memory recovery observation (`wt/e43:model.rs:5`), and a task recovery is still sorting out is not readable at all (section 2, "no outside read before recovery").

### 4.4 The table over the 21 reasons

`FAILURE_REASONS` (`wt/e43:model.rs:161-190`) has 21 entries; `maos-reach` has exactly 21 rows plus one fallback, and a test in `maos-bin` (which sees both crates) fails when the sets differ. Words and the `retry` field (`safe`, `unknown`, `no`):

* **`REJECTED`, `retry: safe`** (the refusal happened before any dispatch, by E43's own text): `accept_audit_unavailable`, `assertion_not_replayable` ("before ANY dispatch", E43 contract line 35), `dispatch_refused`, `peer_origin_unsupported`.
* **`REJECTED`, `retry: unknown`**: `spirit_unloaded`, `spirit_quarantined` (E43 writes them from `fail_unstarted`, which is `WHERE state = accepted`, design line 110; the table says `unknown` until 43.6 confirms no other writer, then a golden version may upgrade them), `invalid_task` (a Spirit's typed refusal raised inside a turn).
* **`FAILED`, `retry: no`**: `erased`.
* **`FAILED`, `retry: unknown`**: the other thirteen, among them `interrupted_effect_unknown`, `retry_exhausted`, `dispatch_evidence_unavailable`, `legacy_interrupted`, `session_ended`, `session_changed`, `deadline_exceeded`, `no_answer`, `reply_unavailable`, `inference_refused`, `memory_refused`, `halt_refused`, `extraction_abstained`.
* A reason not in the table: `FAILED`, reason `unmapped_reason`, retry `unknown`.

`retry` says what the Host knows about repeating the task, not what the caller should do: `safe` is claimed only where the reason itself proves no dispatch happened. A caller who retries after `interrupted_effect_unknown` with a new message id starts a second run of something whose first effect the Host cannot rule out; the word says so, and E43's replay identity is what makes a retry with the **same** key return the original (section 11).

### 4.5 What the wire carries and what it never carries

**A2A.** `status.state` is the word; `status.message.parts[0].text` is a fixed phrase from the table, never text a Spirit or agent wrote (the same rule as `STATUS_HALTED`, `a2a_view.rs:14`); `Task.metadata` gains one key named by the extension URI beside E43's `replayUntil` (`wt/e43:a2a_view.rs:19`, `:99-101`; `types.rs:72-74`): `{reason, retry, kind, resolver, callerInput, heldSince}`, each present only when it has a value. No halt id, Spirit id, reason from outside the closed set, or internal row name crosses the wire (`a2a_view.rs:1-6`).

**MCP.** `status` is the word; `statusMessage` is the same fixed phrase; a `failed` task carries a JSON-RPC `error` whose `code` is one of three server codes (`-32010` failed, `-32011` rejected, `-32012` the halt ended the task; the MCP-reserved range the client code assumes is `-32099..-32020`, `streamable_http.rs:31`, so these are outside it) and whose `data` holds the same object. A `completed` task carries the redacted result and nothing else.

## 5. Seam V2: needs-input, and who answers

**What a caller sees.** Two shapes, one word. A first-party Spirit (Mira) raises a halt while a task runs and the task ends at the halt (`directed_task.rs:1138-1143`, stored `halted`). A held foreign run keeps its turn open while the Host holds its operation, and the task stays `running` (section 4.3, second row). In both the next read says `INPUT_REQUIRED` with `kind: halt`, `resolver: operator`, `callerInput: not_accepted`, `heldSince` (the halt's recorded time, signed in the log). A blocking `SendMessage` returns at that word instead of waiting out its 60 seconds: A2A section 3.3.3 requires a blocking call to return at "a terminal state or an interrupted state" (https://a2a-protocol.org/latest/specification/, line 1029 of the read, 2026-12-25), and the loop in `a2a_listener.rs:796-836` stops only at `is_terminal`. The loop also has to wake when a halt is resolved: the registry has no notification, so the wait re-reads on a short interval (contract `blocking_recheck_ms`) as well as on `peer_completed`. Over MCP, `tasks/get` returns `input_required` with one entry in `inputRequests` (section 10).

**Who may answer, by path.**

| Path an outside caller could try | What happens | Why it holds |
|---|---|---|
| A2A `SendMessage` naming the task | `UnsupportedOperation` with the fixed text "this task is held for the Host's operator; a reply cannot release it" | `taskId` is refused today (`wire.rs:341-349`); the test pins it and the text. |
| A2A `CancelTask` | `TaskNotCancelable` (OD-9) | `a2a_authority.rs:233`. |
| MCP `tasks/update` with `inputResponses` | acknowledged with the empty result; one row `task.<id>:caller_input_ignored` (once per task); the halt and the task are untouched | The extension tells a server to ignore what is not outstanding and to acknowledge; ignoring an outstanding key is the same code path with a row. A caller who "answers" learns nothing changed because the next `tasks/get` says so. |
| MCP `tasks/cancel` | typed error `cancel_unsupported` (OD-9) | The extension allows an empty acknowledgement; giving one would say the cancel worked. |
| Any tool that resolves, overrides or accepts a halt | does not exist: the tool list is closed to `maos.run_task` | A golden file lists the list; a planted tool named `resolve_halt` fails the golden check and the structural test (no door-verb type is reachable from the MCP crate's dependency graph). |
| A caller presenting the operator's assertion or the door bearer | refused before authentication, counted, no row | `door_credential_on_reach_face`; and the audience registry makes the token unusable anyway (`tls_listener.rs:167-215`). |
| A caller who **is** the operator, on the door | resolves at the door, as today | The door is not E39's; the operator's resolution changes the next read to a terminal word. |

**What the word costs the caller if nobody answers.** A held halt stays `INPUT_REQUIRED` until an operator decides or the Host restarts without carrying it. The Host does not time it out on the operator's behalf: that would be a decision. `heldSince` is the caller's own timeout input, signed in the log, and the quota effect depends on the shape: a first-party task ended at the halt is terminal in the store and takes no active-task slot (`Limits` count non-terminal rows, `wt/e43:model.rs:62-70`), while a held foreign run stays `running`, keeps its slot and its Spirit until the operator resolves or stops it, and the caller's own active-task quota bounds what one caller can pin that way. That is the answer to "not a timeout": the caller is told, at once and truthfully, that the wait is for a person.

## 6. Seam V3: who may call, and with what authority

**The ladder.** A foreign caller's authority is, in this order, the intersection of: the face's boot configuration (the alias is exposed on this face), the caller's configured grant (the intents named for that caller and alias, default deny), and, over MCP, the scopes in the token. Nothing widens it. The authority the *task* runs under is the Spirit's own, never the caller's and never the operator's: a peer task carries origin `a2a` (or `mcp`), actor = the caller's configured name, no assertion (`directed_task.rs:705-722`).

| Rule | How it is enforced | Witness |
|---|---|---|
| Door verbs are unreachable from a reach face | The `A2aBackend` trait has four methods; the MCP crate has one tool. Neither crate depends on `operator_door`, `maos-control` or the halt resolver; an `xtask`-style test lists each crate's dependencies (39.5). | Planted: add `maos-control` to `maos-mcp-server`'s manifest, or a tool `resolve_halt`; the check fails by name. |
| A credential made for one face does not work at another | Audience registry: the door's audience, the A2A audiences and the MCP face's own audience (`Face::Mounted("MCP face")`) are claimed before any bind and may not be equal (`tls_listener.rs:167-215`). The MCP token's `aud` must equal the canonical MCP server URI (RFC 8707, MCP authorization, sections "Resource Parameter Implementation" and "Token Handling", https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization.md, lines 223-260 and 309-325 of the read). | Planted: configure the MCP audience equal to the door's; boot refuses. A token minted for the door is presented at the MCP face: 401. |
| The face refuses door credentials outright | `X-Maos-Operator-Assertion` or the door bearer on a reach face is `door_credential_on_reach_face`, before authentication | Planted: send the header with a valid peer token; the call is refused, not ignored. |
| One caller cannot read another's task, across faces | Reads filter by origin **and** actor; a task id that is not the caller's is `TaskNotFound`, the same answer as an absent one. An A2A peer named `x` and an MCP client named `x` are different callers. | Planted: same name on both faces; the MCP read of the A2A task is `TaskNotFound`. |
| A scope narrows, never widens | effective intents = configured intents ∩ token scopes; a token with no matching scope sees `403`-class refusal even if the table grants it | Planted: a token with `maos.task.read` only calls `maos.run_task`. |
| Task text is data | It enters the Spirit as a directed task's text under the existing rules; the face adds no instruction channel, and no Spirit text returns as a state word | Planted: a Spirit result containing `INPUT_REQUIRED`; the word is unaffected. |
| Every caller is bounded | Existing per-peer rate, connection, blocking and active-task limits (`host_a2a.rs:114-147`) and the shared endpoint's permits and absolute request deadline (`tls_listener.rs:15-20`) apply to the MCP face by the same config shape | Planted: a slow-drip client holds a connection past the deadline; it is closed. |

**User-delegated OAuth.** A user's token from the adopter's identity provider reaches the MCP face as a bearer. MAOS validates signature, algorithm, issuer, audience and time with the existing verifier (`IdentityAssertionPort`, `maos-sso`), maps `(issuer, subject)` to a configured caller name (OD-12), and intersects scopes. It never decides that a human is the operator: the door's own admission (SSO operator assertion plus per-verb Cedar, spine AD-4) is a different path with a different audience.

## 7. Seam C1: signed Agent Card verification, enforced

"Enforced" means four things the code does not yet do. The pin check exists (`a2a_outbound.rs:357`, `jws.rs:233-`) and stays.

**7.1 The order of the checks.** One pure function in `maos-reach`, `admit_card`, takes the fetched bytes' verification result, the peer's pin set, the Host clock, the stored floor and the peer's configuration, and answers one verdict code. The adapter in `a2a_outbound.rs` calls it between "verified by a pinned key" and "pick the interface". Order, each step refusing with its own code and journaling exactly one verdict row before anything is sent (the existing rule, `:331-345`):

1. fetch through the policed `a2a` class, 64 KiB cap, strict JSON (unchanged);
2. drop every pinned key whose `retire_after` is not after the Host's clock; if none remain, `card_key_retired` (distinct from `card_unpinned`, so an operator sees why);
3. verify under the remaining keys by the spec's procedure (7.2); the existing refusals stay (`jku`, `jwk`, `x5u`, `x5c`, `crit`, unprotected header, `alg` other than ES256, more than four signatures);
4. the interface origin must equal the configured origin (unchanged, `:384`);
5. the order check against the stored floor (7.3);
6. raise the floor if the card is higher, durably, **before** the verdict row says `verified`; a floor that cannot be read or written is `card_floor_unreadable` or `card_floor_unwritable`, and nothing is sent.

**7.2 The verification procedure follows the specification, which today's code does not.** A2A section 8.4.3 step 3 says the verifier removes properties with default values from the *received* card before canonicalizing, with the field-presence rules of section 8.4.1 (optional fields explicitly set stay; empty non-required repeated fields and unset optionals go; REQUIRED fields stay) (https://a2a-protocol.org/latest/specification/, 2026-12-25). `signing_payload` removes `signatures` and canonicalizes what is left (`jws.rs:216-222`). A conformant peer that signs the stripped card but serves a card with an empty `extensions` array would be refused by MAOS; a MAOS card with one would be refused by theirs. Both directions are availability failures, not trust failures, and the second one is the "conformance" half of the PRD's "A2A conformance with enforced signed-card verification". The design adds a closed field table for `AgentCard`, `AgentCapabilities`, `AgentInterface`, `AgentSkill`, `AgentProvider` and the security objects (REQUIRED, optional, repeated), applied by both the signer and the verifier, and a test that the card builder never emits a field the rule would strip. A member the table does not know is kept as received, so an unknown member can never be dropped from under a signature.

**7.3 The order of cards in time.** The signature binds content, not time: a card the peer retired a year ago still verifies under the pinned key. The check:

* **A card with the MAOS epoch extension** (every card this Host issues, section 8): `epoch` is a decimal integer up to 2^53 − 1. It may not be lower than the floor's. An equal epoch with different canonical bytes is `card_changed_without_epoch`. A higher epoch raises the floor.
* **A card without it** (a peer that is not MAOS), OD-6 A: `version` must be exactly `MAJOR.MINOR.PATCH` of decimal integers (no pre-release or build part: their ordering is the trap `semver` documents, and a refusal is the safe answer). A lower version is `card_rolled_back`; an equal version with different bytes is `card_changed_without_version`; a version of another shape needs the configured exact `card_version` (OD-6 B) or is `card_version_unpinned`.
* **Floor state.** One small JSON file per peer, `<data root>/a2a/card-floor/<peer>.json`, mode `0600`, written the `maos-persistence` way (same-directory temp, `sync_all`, rename, parent sync; `crates/maos-persistence/src/lib.rs:1-26`), holding `{schema, peer, kid, epoch|version, card_sha256, first_seen_unix, last_seen_unix}`. The floor survives a key rotation: a new key does not reset it. First sight sets it (the stated limit: a first card that is already stale is accepted). A restore of the data root takes it back with the restore (stated). An operator verb, `maos a2a card-floor show|accept|reset <peer>`, writes a row; `accept <peer> --sha256 <digest>` takes a changed same-version card, `reset` clears a floor poisoned by an earlier accepted card.
* **Unsigned metadata never decides.** `ETag`, `Last-Modified`, `Age` and `Cache-Control` are ignored. The Host fetches the card on every operation today and keeps doing so (no cache, so no stale-cache window); the cost is one extra bounded GET per operation, at most four operations in flight Host-wide (`a2a_outbound.rs:53`).

**7.4 Key rotation on the verifying side.** The peer entry takes a list, `keys` (one to three public JWKs, each with an optional `retire_after`), or the existing single `key`; both forms together are a boot refusal. A card passes when any unretired key verifies a signature. The peer's rotation is the operator's two steps: add the new key while the card is dual-signed, remove the old (or let `retire_after` pass). A key learned from the network is never added: `jku` stays refused (`jws.rs:7-13`), because a key fetched from the card's own origin is a key nobody pinned.

**7.5 An independent verifier.** `tools/verify-agent-card/verify_card.py`, Python standard library only (ES256 over P-256 by big-integer arithmetic; verification only, the cards involved are small), applies 7.2 and 7.3's signature part and prints the same verdict codes. It is the second implementation of the golden set's card cases (the author is not the author of 39.3 and 39.4), the verifier an auditor or a peer can run on a card file with a pin file, and the leg that tells us whether a card this Host signs verifies under an implementation that did not share our code. Whether `a2a-sdk` verifies signatures is not confirmed; the CI leg with the SDK (OD-7) reads our card and our task JSON and verifies with the standard-library script, and states which of the two did the verifying.

## 8. Seam C2: the Host's own card

**What changes in what the Host signs.**

* `capabilities.extensions` gains two entries, both `required: false` (so a client that does not know them is not refused, A2A section 3.3.4): `urn:maos:a2a:ext:needs-operator:v1`, whose `params` say `{"states": ["TASK_STATE_INPUT_REQUIRED"], "resolver": "operator", "replyToHeldTask": "unsupported", "metadataKey": "<the URI itself>"}`, and `urn:maos:a2a:ext:card-epoch:v1`, whose `params` hold `{"epoch": <int>, "issuedAt": "<ISO 8601 UTC>"}`. Both are inside the signed bytes. The card still declares `streaming`, `pushNotifications` and `extendedAgentCard` false (`card.rs:149-153`): a held task is seen by polling and by a blocking call, and the card says no stream exists, so no client waits on one.
* The epoch is a counter in `<data root>/a2a/card-epoch.json` (same durable-file pattern, `0600`), holding `{epoch, card_set_sha256}`. At boot the Host builds every card with the stored epoch, hashes the canonical card set with the epoch removed, and increments and stores the epoch before serving only when the hash differs from the stored one. A store that cannot be written refuses the listener's start (`host_config_a2a`, the existing refusal class). `issuedAt` is the time of that increment; it is for people: no check reads it, because an auditor has no clock the Host cannot lie to.

**Rotation by overlap, as an operator procedure.**

| Step | Command | Effect | Observable |
|---|---|---|---|
| 1 | `maos a2a card-key stage` | writes `card-signing-key.next.p8` (`0600`, same create-by-link rule as the current key, `a2a_listener.rs:429-458`) and its public JWK; prints the new `kid` | nothing is served differently until the next boot |
| 2 | restart | every card carries two signatures, current and next; the epoch is incremented; one row `a2a.card_key` records the aliases, the epoch, the card hash and both `kid`s | a verifier holding either pin passes |
| 3 | operators of every peer add the new key (their step; the Host cannot do it for them) | | the dual-signed card verifies under both |
| 4 | `maos a2a card-key promote` | `next` becomes current, the old key file is renamed `.retired`; prints the new `kid` | after the next boot the card carries one signature |
| any time | `maos a2a card-key abandon` | removes `next` | |

`verify_card` accepts at most four signatures (`jws.rs:24`), so the overlap fits. A staged key that is unreadable, of the wrong mode or not a P-256 PKCS#8 key refuses the listener's start rather than silently serving one signature. A peer's card cache may hold the single-signed card for its `max-age`; the procedure's step 3 waits at least that long (the served `Cache-Control` is `public, max-age=…`, `server.rs:531`). The boot row replaces today's silence: an auditor can see which key signed which card hash at which epoch, and a key file replaced out from under the Host shows as a new `kid` with no `stage` before it.

**What it does not do.** The card key is a file the Host's own account can read. A thief of that file can sign any card; the answer is a peer's removal of the pin, not anything the Host can do (section 15, not covered). No revocation list exists.

## 9. Seam M1: the MCP face

**Where it lives.** A new crate `crates/maos-mcp-server`, depending on `hyper`, `hyper-util`, `http-body-util`, `tokio`, `tokio-rustls`, `serde_json` (all locked, OD-10) and on `maos-reach` for the table and nothing else of the project, as `maos-a2a-http` depends on none (its `Cargo.toml` comment). `maos-bin` composes it: a host configuration table `[host.mcp]` (absent means no listener, AD-15), mounted on the shared endpoint's async driver as `Face::Mounted("MCP face")` (`tls_listener.rs:139-148`, `:953-`), so the permit, handshake and absolute request deadline are the endpoint's, not new.

**Transport rules, from the 2026-07-28 revision** (https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http.md, 2026-12-25): one endpoint path; every message a new POST with `Accept` listing both `application/json` and `text/event-stream`; a mismatching `MCP-Protocol-Version` header and body `_meta` is `400 HeaderMismatch`; `Mcp-Method` (and `Mcp-Name` for `tools/call`) are required; an unimplemented method is `404` with `-32601`; **`Origin` is validated on every connection, an invalid one is `403`** (lines 63-66 of the read). MAOS answers `application/json` only (the server may choose, line 93-96), so no stream is ever held open. `Origin`: the configured allow-list is empty by default, which admits only requests with no `Origin` header (a browser always sends one); a non-empty list is explicit.

**Methods.** `server/discover` (mandatory; versions `["2026-07-28"]`; capabilities `tools` and the `io.modelcontextprotocol/tasks` extension; server info from the build); `tools/list` (one tool, filtered by the caller's grants); `tools/call` for `maos.run_task`; and the three task methods (section 10). Everything else is `404 -32601`.

**The one tool.** `maos.run_task` takes `{agent: <exposed alias>, text: <string, at most the A2A text limit>, idempotencyKey: <1 to 128 characters of [A-Za-z0-9._~:-]>}`; all three required (OD-8). If the client did not declare `io.modelcontextprotocol/tasks` in its per-request capabilities, the call is the MCP-reserved `MissingRequiredClientCapability` error, never a blocking call: there is one path to a result, the handle (ext-tasks: "Never return a task to a client that did not declare support", and the converse here: a task is the only shape this tool returns). The call commits the task in the store (scope `mcp`: caller name, Spirit, key; the same transaction rule as the door and A2A) and answers `CreateTaskResult` only after that commit, which is the extension's own rule ("durably created before the response is sent") and AD-9's.

**Authorization (MCP section "Authorization", https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization.md, 2026-12-25).** Protected-resource metadata at the RFC 9728 well-known path, naming the configured issuers as `authorization_servers` and the canonical resource URI; a missing or invalid token is `401` with `WWW-Authenticate: Bearer resource_metadata="…"` (lines 80, 128, 317 of the read); the token's audience must be this server (lines 311-325), enforced by the same audience registry that keeps the door and A2A apart. A token is checked by the existing verifier for its issuer with the algorithm list the A2A face uses (`a2a_listener.rs:59`); `iss` selects a verifier and is believed only after it verifies (`unverified_issuer`, `:582-594`). The caller is then looked up by `(issuer, subject)` in the table (OD-12), and the call goes through the same shared consent entry the A2A face uses (`A2ARouterCore::admit_external`, `a2a_authority.rs:107-150`), with intents named for the MCP face. A denial writes the same rupture row before it returns. The shared part is lifted out of `A2aAuthority` into one `ReachAuthority` in 39.5 so there is one consent path, not two.

## 10. Seam M2: MCP tasks

`tasks/get {taskId}` returns the word of section 4 as a `Task` of the extension (`status`, `statusMessage`, `createdAt`, `lastUpdatedAt`, `ttlMs`, `pollIntervalMs`), with `result` for `completed`, `error` for `failed`, and `inputRequests` for `input_required`. `ttlMs` is the store's result retention (30 days by E43's design, line 50) once terminal and `null` until then; `pollIntervalMs` is 1000 and a golden case holds it.

**The one input request.** For a held task, `inputRequests` is `{"halt-1": {"method": "elicitation/create", "params": {"mode": "form", "message": "<fixed text: this task is held for a decision by the Host's operator; replying does not release it>", "requestedSchema": {"type": "object", "properties": {}}}}}`. The key is unique over the task's life as the extension requires (one halt per held period; a second hold gets `halt-2`). **A response to it is acknowledged with the empty result and changes nothing.** One row, `task.<id>:caller_input_ignored`, is written the first time. This is the only honest use of a state whose name asks for input from a party whose input is not wanted, and it is the design's reading of the extension's "SHOULD ignore" rule, not a claim that the extension defines it. Whether every client renders an elicitation with no fields is not confirmed (section 18).

**What is not offered.** No `tasks/list` (the extension has none, on purpose), no `notifications/tasks` and no `subscriptions/listen` (polling only; `pollIntervalMs` says how fast), no `requestState` (the core input-required result of `tools/call` is never produced, so there is no client-held state to forge).

**Owner binding.** `tasks/get`, `tasks/update` and `tasks/cancel` look the task up by `(origin = mcp, actor = caller name)`; any other task id is the error the extension gives for an unknown one, indistinguishable from an absent id. The Python SDK's advisory GHSA-hvrp-rf83-w775 (any client reads and cancels another client's tasks) is exactly this missing check, and a golden case plants it.

## 11. Seam R1: an outside retry across a restart

| Case | What the store and the face do | Witness |
|---|---|---|
| A2A `SendMessage` retried with the same `messageId` after a kill | The store scope `a2a` (peer, Spirit, message id) returns the original task with its current state and no second dispatch; a changed body under a known id is `InvalidParams` (E43 contract `a2a`, line 100; store `accept`, `view.rs:69-118`). | E43 43.9 witnesses it with in-repo clients at the door and A2A; E39's 39.8 repeats it with an independent client. |
| MCP `maos.run_task` retried with the same `idempotencyKey` after a kill | New store scope `mcp`; same rule; the key never reaches a log row (the store keeps a keyed digest, `wt/e43:keys.rs:1-8`). | 39.6 in-repo; 39.8 with the SDK client. |
| The original task ended while the Host was down | The retry returns the terminal word the store holds: the same words as before the kill, or a `failed` with `interrupted_effect_unknown` and `retry: unknown`. It is never `completed` for a task recovery did not see complete (E43 design line 45). | Golden cases `restart_*`. |
| A retry after the replay window | A new task, as published: A2A `metadata.replayUntil` (`wt/e43:a2a_view.rs:19,99-101`) and the same key in the MCP result `_meta`. | Golden case `retry_after_window`. |
| A retry with a **new** key after `interrupted_effect_unknown` | A new task. The word said `retry: unknown`; the Host does not stop a caller from doing it. | Stated as not covered (section 15). |
| A task read before recovery finished | Refused (`reach_recovery_gate`): the listener binds after recovery, so no `running` row recovery is about to fail is ever served. | 39.2 plants a read during recovery. |

## 12. Seam F1: a foreign agent as a directed-task target

E38 proves its agent at the receiving end against a scripted backend; no directed task reaches it. E39's 39.7 adds the missing adapter.

**What E39 needs from E38** (contract `needs_from_e38`; if 38.6 does not offer it, 39.7 stops and asks Main): a turn call, `run_turn(spirit, prompt_text, deadline) -> TurnEnd`, over the ACP client of 38.6, where `TurnEnd` carries the ACP stop reason (`end_turn`, `max_tokens`, `max_turn_requests`, `refusal`, `cancelled`, https://agentclientprotocol.com/protocol/v1/prompt-turn, read by E38 on 2026-12-24) and the final text, and a read of the pending holds of a run (38.4).

**The adapter** is a `TaskRunner` (`directed_task.rs:213`) registered through `DirectedTasks::register` (`:518`), so `is_directable` becomes true (`:547`) and the A2A face's boot check ("its Spirit is not directable", `a2a_listener.rs:311-316`) passes. One task is one fresh ACP session (E38 D7: `session/new` with `cwd = /tmp`, no MCP servers), so no state crosses callers.

| ACP stop reason or event | Task outcome (existing reason words only; the store writes no others, `wt/e43:model.rs:155-160`) |
|---|---|
| `end_turn` with text | `completed`; the text goes through the redaction every result goes through before it is stored |
| `refusal` | `failed`, `inference_refused` |
| `max_tokens`, `max_turn_requests` | `failed`, `no_answer` |
| `cancelled`, the shim or agent exits, the run is stopped by the Host | `failed`, `session_ended` |
| the turn deadline passes | `failed`, `deadline_exceeded` (the existing turn budget, `port.turn_budget()` at `installed_spirits.rs:517`; whether it suits a foreign agent is not confirmed, section 18) |
| a pending hold or halt while the turn is open | the task stays `running`; the word is `INPUT_REQUIRED` by the table (section 4.3) |
| a hold that expires or a halt `Terminated` | the turn is cancelled by E38's hold code and the task ends by the rows above |

The agent's own text never reaches a state word. The agent is a foreign source of strings: it may name a state in its answer, and the answer is only the artifact.

## 13. The OKR-3 case and its evidence

**The case** is `real-case-v2`, a new version of E38's corpus (AD-12: E39 adds cases only as versions), committed and frozen in 39.0 before any code. It runs Docker Agent v1.174.0 as E38 hosts it, against E38's deterministic local backend (no paid call, so no spend in this epic), under three outside callers that are independent implementations (OD-7 A):

| Case | Caller | What it must show |
|---|---|---|
| **C1** | A2A, `a2a-sdk` | The caller fetches the card, verifies it under a pin held out of band, sends a task, reads `WORKING` then `COMPLETED`; the artifact equals the corpus's expected answer. |
| **C2** | MCP, `mcp` SDK with the Tasks extension | The caller creates a task; the harness raises a halt on the foreign run; the caller reads `input_required`, sends a `tasks/update` (ignored, row written), cannot release it; the operator resolves `provided_context` at the door; the caller reads `working`, then `completed`. |
| **C3** | A2A, a second run | The Host is killed between acceptance and answer; restarted; the caller retries with the same `messageId` and reads the one task, one outcome; the backend's received-effects sequence holds each expected effect once. |

Two protocols, three outcomes, one agent. C1 and C3 are Passable's single case on A2A; C2 adds MCP and the needs-input word; E40 grades.

**The evidence.** After the runs the harness exports an E36 bundle and runs, in this order, E36's standalone verifier (`tools/verify-evidence/verify.py`), then `tools/verify-reach/verify_reach.py` (standard library only), the **join**, which reads the bundle's `rows.jsonl` (rows carry `correlation_id`, `intent` and a `payload` whose text is hex, E36 contract `evidence_bundle.rows_jsonl`) and the callers' transcript files. The join fails by name when:

1. a (task, face, word) in a transcript has no `task.<id>:served` row with the same codes (the caller was told something the Host never logged);
2. a served `COMPLETED` has no accepted row and no terminal row for that task id;
3. a served `INPUT_REQUIRED` precedes its halt row, or follows the resolution row without a `WORKING` row between;
4. the card key row's `kid` is not the `kid` the caller's verification printed;
5. a task has more than one dispatch row where the case expects one (C3's no-duplicate witness);
6. any row holds task text, an answer, a token, an idempotency key or a marker the corpus planted (INV-11, the marker test E38 uses).

**What the bundle proves and what it does not.** The signed head covers the rows; the `served` rows are the Host's own statement of what it said; the caller's transcript is a second witness and carries the caller's clock. Latency figures come from row timestamps (the Host's clock), never from the caller's. The bundle does not prove the caller understood the word, that the SDK showed it to a person, or that the Host said nothing it did not log (a Host that omits a row is outside E36's guarantee, which covers rows written). The join is an auditor's check of consistency, not a proof of honesty.

## 14. Cost

| Concern | Cost | Bound |
|---|---|---|
| Log rows | One `served` row per distinct word per task per face, one `caller_input_ignored` per task, one card-key row per boot, one verdict row per outbound card fetch (existing). | At most five served rows per task per face (a held task: `WORKING`, `INPUT_REQUIRED`, `WORKING`, terminal); a poll storm adds none. 39.8 measures rows against polls. |
| Poll cost | One store read and, for `halted` or `running` tasks, one registry read lock. | Per-peer rate 10 per second (`host_a2a.rs:144`). |
| Blocking calls | A re-read every `blocking_recheck_ms` (250 ms) for a call that waits. | Two blocking slots per peer (`host_a2a.rs:147`), a 60 s bound. |
| Card checks | One bounded GET per outbound operation (existing) and one small file read; a write only when the floor rises. | Four operations in flight Host-wide. |
| Disk | Floor file per peer (about 300 bytes), one epoch file, rows at about 200 bytes. | Rows are inside E36's retention and byte accounting. |
| Kernel | Forecast 0 for every story: the halt registry is read through its existing public methods (`halt/mod.rs:417,440`). | AD-1 ledger: any story that finds it needs a kernel line stops, states forecast and offset. |

The log-write-latency counter-metric is untouched on the append path: the `served` rows are written by the face's blocking pool, as `a2a.send.blocking_bound` is today (`a2a_listener.rs:815-833`), and never inside a Spirit's append.

## 15. Threats covered and not covered

Adversaries: **C1** an authenticated outside caller (a configured peer or a user-delegated token holder) acting beyond its grant; **C2** an unauthenticated party on the network; **C3** a network attacker between the Host and a peer's card endpoint; **C4** the holder of a peer's old or stolen card key; **C5** a foreign agent (E38's untrusted default); **C6** the Host's own crash or restart; **O** an operator who mis-pins or mis-configures (named so the limits are visible). E36's A1 to A3 keep their meaning for the bundle.

| Threat | Covered? | By what |
|---|---|---|
| C1 reaches an operator verb (resolve, override, accept a halt, revoke, budget) | **Yes** | no door type is reachable from either face's crate; one closed tool; planted tool and planted dependency (section 6) |
| C1 answers a halt in the operator's place: A2A follow-up, MCP `tasks/update`, cancel | **Yes** | follow-up refused with text, update ignored with a row, cancel refused (section 5); nothing a reply carries reaches the resolver |
| C1 presents the operator's assertion or the door bearer at a reach face, or a reach token at the door | **Yes** | `door_credential_on_reach_face`; audience registry; the door's existing refusal of `Authorization` off-host (AD-4) |
| C1 widens its grant with a token scope or a name collision across faces | **Yes** | intersection rule; reads filtered by origin and actor |
| C1 reads another caller's task or learns it exists | **Yes** | owner-bound lookups, one answer for foreign and absent; no `tasks/list`; ULID task ids have 80 random bits, and are not the access control (the binding is) |
| C1 or C2 floods the face | **Partly** | per-peer rate, connection, blocking-slot and active-task limits; the endpoint's permit and absolute request deadline; refusals before authentication are counters, never rows. A distributed flood below the connection cap that is authenticated is bounded by quotas, not eliminated |
| C2 uses DNS rebinding against the MCP face | **Yes** | `Origin` validated, empty allow-list by default, `403` (streamable-HTTP section "Security Warning" rules, lines 63-66); the `rmcp` advisory GHSA-89vp-x53w-74fx is this class |
| C2 or C1 exhausts a session table | **Yes by construction** | the revision has no sessions; the face keeps no per-client state |
| A state word says more than the Host knows: stale halt snapshot, halt nobody can resolve, `completed` before its row, `running` read before recovery, an interrupted task shown as failed | **Yes** | read-time computation from store, registry and row flag; `Unknown` is `FAILED`; OD-5; recovery gate; no `interrupted` word (section 4) |
| A word is served that the Host never logged | **Yes** | `served` row before the word; a log failure is an error, not a word |
| A Spirit or agent writes a state word or an instruction into the status text | **Yes** | status text is a fixed phrase from the table; the answer is only an artifact |
| The answer itself is hostile to the caller | **No** | the artifact is untrusted data for the caller, as any model output; stated in the card description and RELEASE-HOLDS |
| C3 replays an old valid card or serves a rolled-back one | **Yes, after first sight** | epoch or version floor, same-epoch-different-bytes refusal, cache headers ignored |
| The first card seen is already old; the floor file is lost or restored from backup | **No** | stated: first sight sets the floor; a restore resets it (`maos a2a card-floor show` makes the state visible) |
| A card verifies under a key nobody pinned | **Yes** | pins only; `jku`, `jwk`, `x5u`, `x5c` refused; an empty pin set is refused (`UnknownKey`); a retired key is dropped before verification |
| O pins the wrong key | **No** | the pin is the operator's trust decision; the verdict row records which `kid` verified |
| C4 uses a retired or stolen peer key | **Partly** | `retire_after` and removal of the pin; **no** revocation list and no channel that tells the Host a key was stolen: until the operator removes it the key verifies |
| C4 poisons the floor with a very high epoch while the key was still pinned | **Partly** | `card-floor reset` with a row; detected as a refused genuine card afterwards |
| The Host's own card key is stolen | **No** | the thief signs any card; the answer is the peers' removal of the pin; no KMS holds this key (stated) |
| A key file replaced under the Host | **Yes, as evidence** | the boot row names every `kid` and epoch; an unexplained `kid` shows in the bundle |
| A conformant peer's card is refused because of default-value handling, or ours is | **Yes** | field table applied by signer and verifier; the builder test; the independent verifier (section 7.2) |
| An outside retry across a restart starts a second run | **Yes within the window** | store scopes `a2a` and `mcp` with a request fingerprint; MCP key mandatory |
| A retry after the replay window, or with a fresh key after `interrupted_effect_unknown` | **No** | a new task, as published; `retry: unknown` says so |
| C5 reports success it did not achieve | **No** | `end_turn` is the agent's word; the artifact is its answer; E38's gate and the backend's received-sequence witness bound what it *did*, not what it *says* |
| C5 or a hold never ends | **Partly** | an approval hold expires (E38 D9); the turn budget and the blocking bound apply. A pending **halt** does not expire: a first-party task ended at it takes no slot, a held foreign run keeps its slot and Spirit until the operator resolves or stops it, and the caller's active-task quota bounds what one caller can pin. Only the operator releases it |
| A pending halt reads as an indefinite wait | **Stated** | `heldSince` gives the caller its own bound; the Host does not decide for the operator |
| C6 loses a pending halt at a restart | **Partly** | carried for the standing cast (`halt_carry.rs`); for others the word becomes `FAILED halt_state_unknown`, never needs-input |
| The caller's transcript is forged or wrong | **No** | the bundle's rows are the proof; the transcript is a witness and the join checks consistency |
| A Host omits a `served` row | **No** | outside E36's guarantee, which covers rows written; stated |
| Token confusion across faces | **Yes** | audience registry, RFC 8707 audience check |
| MCP `requestState` tampering | **Not applicable** | never emitted |
| Compromise of the shared TLS endpoint or the identity provider | **No** | outside this epic; E35's endpoint, the adopter's IdP |

## 16. Controls and failure modes

Each control adds its row to `docs/controls/failure-modes.toml` in its own story, with a fault test and a planted red (contract `controls`). All are `closed`; E39 asks for no exception (the witness remains the one).

| Id | Story | Planted red (the mutation the test must catch) |
|---|---|---|
| `reach_word_table` | 39.1 | add a store reason or state with no row; or map `halted` to needs-input whatever the registry says |
| `reach_halt_join` | 39.2 | read the stored `halt_state` instead of the registry; or serve needs-input for `Unknown` |
| `reach_caller_input` | 39.2, 39.6 | let a follow-up message or a `tasks/update` reach the resolver; let `tasks/cancel` acknowledge |
| `reach_served_row` | 39.2 | serve a word when the row append failed |
| `reach_recovery_gate` | 39.2 | bind the face before recovery completes |
| `reach_authority` | 39.5 | add a door type to the MCP crate's closure, a second tool, or accept the operator assertion header |
| `reach_idempotency` | 39.5 | accept an unkeyed `maos.run_task` |
| `reach_origin` | 39.5 | accept a request with a foreign `Origin` |
| `a2a_card_admit` | 39.3 | accept a retired key; skip the order check; let an `ETag` decide; write the verdict row before the floor |
| `a2a_card_floor` | 39.3 | treat an unreadable floor as first sight |
| `a2a_card_issue` | 39.4 | serve a card with an empty non-required repeated field; serve one signature while a staged key is unreadable; serve without journaling the epoch |
| `reach_foreign_runner` | 39.7 | treat an unknown stop reason as `end_turn`; let agent text into a state word |
| `reach_case_join` | 39.8 | a transcript word with no row; a `completed` with no terminal row; a text marker in a row |

## 17. Stories and lanes

**Requirements.** The epic file carries none, so they are written here, one owner each (EARS); stories cite them as `covers`.

* **E39-REQ-01 (39.0; INV-8, AD-12):** Before any E39 code exists, the golden set `reach-v1`, the case version `real-case-v2`, their expected words, the pin of E38's `real-case-v1` and the independent generator shall be committed together and frozen; a changed digest without a new version shall fail the freeze gate.
* **E39-REQ-02 (39.1; AD-13):** For every stored state, every one of the 21 reasons, every halt resolution and every terminal-row condition, `maos-reach` shall return exactly the word, status, reason and retry of the table; a row missing for a store value shall fail the build, and an unknown value shall read `FAILED`, never `WORKING`.
* **E39-REQ-03 (39.2; AD-13):** When a task is held for the operator, the A2A face shall serve `TASK_STATE_INPUT_REQUIRED` with the extension metadata, shall end a blocking call at it, shall refuse every reply and cancel, shall log each served word first, and shall serve nothing before recovery has finished.
* **E39-REQ-04 (39.3; AD-3, AD-11):** When the Host fetches a peer's card, it shall verify the signature by the spec's procedure under pinned, unretired keys only, refuse a card that is older than the floor or that changes without a higher epoch or version, and send nothing unless one verdict row says `verified`.
* **E39-REQ-05 (39.4; AD-2):** The Host shall issue each card with a signed epoch and the extension declarations, dual-signed during a staged rotation, shall journal every card key and epoch at boot, and a standard-library verifier shall accept exactly the cards the Host signs.
* **E39-REQ-06 (39.5; AD-4):** An MCP caller shall reach `maos.run_task` only over TLS with a token for this server's audience, only under a configured grant intersected with the token's scopes, only with an idempotency key, and shall never reach an operator verb.
* **E39-REQ-07 (39.6; AD-13):** The MCP face shall serve the table's words as Tasks-extension statuses, shall serve `input_required` for a held task and ignore every answer to it, and shall bind every task method to its owner.
* **E39-REQ-08 (39.7; AD-7):** A task directed at a foreign agent shall run as one ACP session, end by the table of section 12 with existing reason words, and read as needs-input while the Host holds the run.
* **E39-REQ-09 (39.8; OKR-3):** The three cases of `real-case-v2` shall run against Docker Agent v1.174.0 with independent callers, leave one bundle that the E36 verifier accepts, and pass the join of section 13.

**Slices.** Table order is build order.

| Slice | What | After | Why it is its own slice |
|---|---|---|---|
| 39.0 | Golden set `reach-v1`, case version `real-case-v2`, independent generator, freeze gate rule | 35.1 (E38's corpus freeze is an entry condition, section 17) | AD-12 and the review lesson: golden before code |
| 39.1 | `maos-reach`: words, reasons, authority constants, card order rules; parity with the store | 39.0, 43.3 | A pure crate with no I/O, so it is the cheapest to get exactly right and both faces depend on it |
| 39.2 | A2A face carries the table; extension in the card; blocking at interrupted; follow-up and cancel text; served rows; recovery gate | 39.1, 43.6, 43.8 | Touches the listener, the view and the blocking loop; one trust boundary (what an outside caller is told) |
| 39.3 | Card verification enforced: field table, order, floor, retirement, key list, independent verifier | 39.0 | Touches the outbound client and `jws.rs`; a different boundary (what the Host believes of a peer) and a different file set from 39.2, so it can run beside 39.2 |
| 39.4 | The Host's own card: epoch, extensions, dual-signed rotation, boot row, card-key commands | 39.2, 39.3 | Shares `a2a_listener.rs` with 39.2 and the verifier with 39.3, so it follows both |
| 39.5 | The MCP face: crate, transport, `server/discover`, one tool, OAuth resource server, shared authority, `Scope::Mcp` use | 39.0, 39.1, 35.10, 43.3 | A new listener: the epic's biggest trust boundary and its own review. **The largest slice**; its plan checkpoint splits it at the authorization half if one agent cannot hold both |
| 39.6 | MCP tasks: get, update, cancel, inputRequests, owner binding, retry witness | 39.5, 43.6 | The table on the second wire; kept apart from 39.5 so each can be reviewed and reverted alone |
| 39.7 | A foreign agent as a directed-task target | 39.1, 38.4, 38.6 | Not in the PRD's seven; without it no call from outside reaches a real agent |
| 39.8 | The real case, the join, the card-and-key witness, RELEASE-HOLDS rows | 39.2, 39.4, 39.6, 39.7, 36.3, 38.10, 43.9 | The exit: nothing else proves the epic's outcome |

**Nine slices against the PRD's seven.** The two beyond: 39.7 (the PRD does not list the foreign runner and E38 does not build it) and the split of the card work in two (39.3 and 39.4) or, equally, the split of the MCP work in two (39.5 and 39.6). Merging either pair would put a new listener and the table's second wire, or the consume side and the issue side of cards, under one review and one planted-red set; both pairs share nothing but vocabulary. 39.0 is mandatory by AD-12 and is counted in the seven's place. The count is at most ten.

**Order rules.** 39.0 commits first, with its gate, before any code slice; the gate is part of every later verify line. Three lanes can run beside each other after 39.1: the A2A lane (39.2 then 39.4), the card lane (39.3, which needs only 39.0), the MCP lane (39.5 then 39.6); 39.7 needs E38. `a2a_listener.rs` takes dispatch from 39.2 then 39.4 in that order; `a2a_view.rs` is edited by E43's 43.6 first (it removes `Interrupted`) and then by 39.2; `maos-task-store` `keys.rs` and `model.rs` take one additive edit from 39.5 after 43.3.

**Epic dependencies and what is asked of them** (each is an ask to the owner at that epic's inception; none is an edit made here):

| Epic | Needs | Why |
|---|---|---|
| E35 | 35.1 (failure-mode table), 35.2 (policed HTTP factory, class `a2a` for the card fetch), 35.10 (the async TLS driver and `Face::Mounted`) | control rows; the card fetch; the MCP mount. The AD-3 allow-list (`xtask/outbound-sites.toml`) gains the MCP listener's bind site in 39.5. |
| E36 | 36.3 (a real Host run verified off the Host: the export, the bundle and `verify.py`; row access through `rows.jsonl`) | the evidence of 39.8 |
| E38 | the frozen `real-case-v1` and Docker Agent's lock before 39.0; 38.4 (holds readable by Spirit); 38.6 (turn call); 38.10 (the receiving-end case) | 39.7 and 39.8 |
| E42 | nothing for E39 to land; OD-9 B and halt durability are E42's | outside cancel and resumable halts |
| E43 | 43.3 (door and A2A accept through the store); 43.6 (read path, terminal rule); 43.8 (recovery gives every task an outcome, and a way to know it finished); 43.9 (the retry witness); plus an additive `Scope::Mcp` and peer-generic limits in `maos-task-store` (`keys.rs:11-15`, `model.rs:62-70`), landed by 39.5 under E43's review | the table; the recovery gate; the MCP key |
| E40 | grading of `real-case-v2` at its exit | OKR-3 |

**Parent and neighbour changes this design needs.** The spine's contract index row "Halt mapping table and A2A extension URI" moves from "To design" to "Designed (E39 C-1)", and "Task state read API" gains "read by E39 as `TaskStore::task` plus the registry join". The PRD's E39 row says 7 stories; this plan has 9 and the PRD sentence about "ACP `requires_action` once v2 freezes" stays deferred (AD-13). No file outside this epic's folder is changed here.

## 18. Not verified and unconfirmed

* Whether `a2a-sdk` 1.4.1 verifies Agent Card signatures, and how it canonicalizes (default-value removal); 39.4 and 39.8 learn it by running it; this design uses the standard-library script for the signature leg either way.
* Whether the Python `mcp` SDK 2.4.1 implements the Tasks extension v0.2.3 on the client side, and how it renders an elicitation with no fields (39.8, first run).
* The advisories' fixed versions for `rmcp`, `mcp` and `a2a-sdk`: OSV was queried by name only, and the patched versions are unchecked. None of the three is a dependency of the Host.
* Whether `AuthenticatedPrincipal.attributes` carries the `scope` or `scp` claim (OD-12; 39.5 reads the verifier).
* Whether a hold (E38 38.4) can be read by Spirit and time the way `halt_for_task` reads halts; the shape of 38.6's turn call (section 12). If either is missing, 39.7 stops and asks.
* Whether a foreign Spirit is part of the standing cast for halt carry-over (`halt_carry.rs:38-60` takes `(spirit id, pid)` pairs), which decides C2's behaviour at a restart.
* E43 stories 43.4 to 43.15 are designed and not built: the `terminal_logged` write order, the recovery-complete signal 39.2 gates on, the sole writers of `spirit_unloaded` and `spirit_quarantined` (section 4.4), and the exact `Limits` shape.
* The exact code range MCP reserves (`-32099..-32020` is the client code's assumption, `streamable_http.rs:31`); the `_meta` key rules for `replayUntil` on MCP results; the full `server/discover` response schema (only the example was read).
* The A2A v1.0.1 diff: only its three release-note lines were read, one of which ("TaskStatus values in the specification") may touch section 4.1.3.
* RFC 9728's path rules for a resource with a path component; the MCP page was read for the MUST lines only.
* The speed of standard-library P-256 verification (an inference: a few milliseconds per signature) and that the CI image has Python 3.11 (the SDK floor, OD-7).
* Whether the turn budget at `installed_spirits.rs:517` suits a foreign agent, and Docker Agent v1.174.0's ACP behaviour, image staging and licence terms for CI (E38's corpus provenance).
* That the local OIDC test issuer used by existing journeys (`crates/maos-journey-test/tests/mcp_oauth_23_1.rs`, not read) can serve the case's tokens.
* No build, test, benchmark or outside-client run was made for this design.
