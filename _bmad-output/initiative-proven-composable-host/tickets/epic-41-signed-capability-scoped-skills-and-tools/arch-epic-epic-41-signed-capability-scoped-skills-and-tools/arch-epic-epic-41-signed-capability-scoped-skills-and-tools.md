---
title: "Epic 41 Signed, capability-scoped skills and tools — technical design"
template: arch-epic
version: 1.1.0
status: proposed
created: "2026-12-25"
revised: "2026-12-25"
companions: [contract.yaml]
sources:
  - ../epic-41-signed-capability-scoped-skills-and-tools.md
  - ../../../initiative-proven-composable-host.md
  - ../../../prd-proven-composable-host/prd-proven-composable-host.md
  - ../../../arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - ../../epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml
  - ../../epic-37-anchor-algorithms-and-evidence-tail/arch-epic-epic-37-anchor-algorithms-and-evidence-tail/contract.yaml
  - ../../epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml
---


# Signed, capability-scoped skills and tools: technical design

Winston's design for [the epic](../epic-41-signed-capability-scoped-skills-and-tools.md), cut into slices with Sofia's discipline. [contract.yaml](contract.yaml) holds the shapes; the slices are in [tickets.toml](../tickets/tickets.toml). The binding parents are spine AD-14 (own signed manifest, narrowing at mint), AD-2 (one signature object), AD-1 (the kernel ledger) and AD-15 (absent means closed), with AD-6, AD-11 and AD-12. **Nothing is built.** Nine operator decisions (OD-1 to OD-9, section 3) were **Decided by the operator, 2026-12-25**, each as I recommended (OD-1 C, OD-2 D, OD-3 A, OD-4 A, OD-5 D, OD-6 C, OD-7 A, OD-8 B, OD-9 A); the register keeps the options, the evidence, my recommendation and the independent reviewer's; everything else is an engineering decision inside the spine with its reason (section 2).

**v1.1.0** answers the independent review `FableSkills` (twelve findings; section 18 says what each changed and where I disagree). Findings 1 and 2 changed the design and I verified both in the source first (sections 7 and 8). Findings 4 and 5 are fixed outside the epic by agent `SkillGateFix` on the branch `pch/skill-gate` (worktree `/mnt/build/wt/skill-gate`, HEAD 984fbc5d, last commit marked wip and not compiled): the swap gate at `crates/maos-bin/src/spawned_lifecycle.rs:1206` (with `check_staged_skills`, `admission.rs:1563-1580`, called at `main.rs:3843-3857`) and the session hole at `crates/maos-bin/src/spirit_session.rs:1344-1346`. The shell-mint hold (`shell_host.rs:375`) is not in that branch's diff. E41 treats the two fixes as landed and keeps their red cases. Slice ids are bare `41.N` in prose, as `37.N` and `38.N` are; the integer ids of `tickets.toml` are `N`.

Code was read in the main tree `/home/lunarpulse/dev_ws` (HEAD 0ebb5961) and, for the signature object, in the read-only worktree `/mnt/build/wt/36.6` (HEAD 5af52a76), on 2026-12-25; paths with no prefix are the main tree, `36.6:` is the worktree. The task-store worktree `/mnt/build/wt/e43` was not needed. Every outside fact carries its link and the date it was read. Section 16 lists what could not be confirmed. No build, test, benchmark or exchange with an MCP server was run.

**How this design answers the review that shaped E37.** `FableAnchor` found five kinds of fault in a first design: a state that reads good when it is not, a claim resting on unsigned numbers, a control that is off by default, a hung peer that is not bounded, and too many slices. Section 17 walks each one against this design before a reviewer has to.

## 1. What the code does today

| Concern | What the code does | Consequence for the design |
|---|---|---|
| A skill is a markdown file with TOML frontmatter | `maos.skill.v1`: `id`, `version`, `name`, `description`, `required_capabilities: BTreeSet<CapabilityId>`; the body is opaque (`crates/maos-skill/src/schema.rs:55-79`, `:111-172`, validation `:175-191`). `CapabilityId` is a bare string (`crates/maos-spirit-abi/src/compliance.rs:243`). | A capability today has no selector: it names a kind. |
| Discovery reads three roots, follows symlinks, reads without a bound | `default_search_path` is `~/.maos/skills/`, `_bmad/skills/` (relative to the working directory) and `/usr/share/maos/skills/` (`crates/maos-skill/src/discovery.rs:40-49`); `is_file()` follows a symlink (`:145`, `:150`) and `read_to_string` has no size bound (`:162`, `:207`). A directory bundle contributes `SKILL.md` only (`:147-152`). The Anthropic adapter ignores every other frontmatter field and sets `required_capabilities` empty (`crates/maos-skill/src/anthropic_adapter.rs:20-23`, `:37`, `:106`). | A bundle's scripts and supporting files are neither listed nor hashed today. A symlink to a very large file is read whole at daemon boot (`crates/maos-bin/src/main.rs:5715-5716`). |
| Admission binds an id and a version, not content | A package-shipped entry has no payload: `seal()` hashes `(id, version, entry_path)` (`crates/maos-skill/src/store.rs:81-91`); `enqueue_skill` passes `None` for the payload (`crates/maos-skill/src/admission.rs:346-364`); the journal row records `payload_sha256` of that triple (`:480-483`). Only an authored skill keeps its document (`store.rs:26-37`) and a later author submission must have a higher version (`admission.rs:185-204`). | An operator who approves `reviewer@1.0.0` approves whatever file is at that path when it is next read. **Today this grants nothing**: no Host code reads a body (next rows). It becomes a hole the day the first consumer exists (41.7), so the binding is built before it. |
| `[skills] uses` is checked at Spirit admission, by kind | `check_declared_skills` finds each used id among the discovered files, requires a queue entry with the same id and version in state `Admitted`, then refuses `skill_escalation` when a `required_capabilities` entry matches no declared scope **by `scope_action_key`** (`crates/maos-bin/src/admission.rs:1504-1553`, the comparison `:1546-1550`; the key is a kind string such as `mcp.call`, `crates/maos-domain/src/ports/policy_decision.rs:35-58`). | The check can only refuse; a skill never gains authority from it. By kind it refuses less than it could (a skill naming `mcp.call(web, fetch)` passes for a Spirit holding only `mcp.call(web, search)`). Once a skill's capabilities narrow a Spirit (section 8) a kind-only comparison would be wrong, so it becomes a selector comparison. |
| No consumer reads a skill body | `grep` for `skill.body` and `skill_body` in `maos-bin`, `maos-cli` and the kernel finds none; `skill_bundle` is a placeholder (`crates/maos-manifest/src/manifest.rs:5043`, set to `vec![]` at `crates/maos-kernel-core/src/lifecycle/cli_wrapper/admission.rs:398`). No `manifest.toml` in the repository outside the archives has a `[skills]` table (grep, 2026-12-25). | Today the Host mediates skills only as an admission gate. A skill reaches a Spirit by the Spirit reading the file itself. The use-time control has no caller until E41 adds one (41.2 builds the accessor, 41.7 the first consumer). |
| Authored skills | A WASM guest's `skills.author` and `skills.propose` reach `LiveSkillAuthorPort`, which mints `SkillAuthorSelf` (300 s) through the governed seam (`crates/maos-bin/src/skill_authoring.rs:106-125`) and writes a `Pending` queue entry; approval materialises the file (`crates/maos-skill/src/admission.rs:441-466`). The import list of world `spirit` is `recall`, `context`, `skills` (`wit/spirit.wit:425-427`). | An authored skill can only become usable through the operator (FR39); E41 adds the signature to that act (OD-5). |
| MCP: eight fixed remote servers | `McpServer` is `Calendar, Slack, Linear, Figma, Web, Arxiv, Github, CitationGraph` (`crates/maos-domain/src/ports/secret_store.rs:34-43`). Butler serves four (`crates/maos-bin/src/butler_lanes.rs:563-572`), the Researcher four (`crates/maos-bin/src/main.rs:1558-1580`). Each is a Streamable HTTP client built in one place, `live_mcp_client`, from an environment URI and a bearer; a missing bearer leaves the server unconfigured with a warning, not a crash (`crates/maos-bin/src/mcp_live.rs:47-76`). | The eight are the whole mediated set. A ninth is a code change, and `Judge::mcp_endpoints` lists them from a hand-written array (`crates/maos-bin/src/outbound_io.rs:374-386`) that a ninth variant would not extend. |
| MCP mediation checks a name pair, not a server's identity | The kernel adapter requires the token's scope to be `McpCall{server, tool}` with the same strings (`crates/maos-kernel-core/src/mcp/mod.rs:132-171`); the mint is `issue_governed_mcp_capability` (60 s, `crates/maos-bin/src/worker_spawn.rs:1151-1182`). The Spirit manifest's `[mcp].servers[].allowed_tools` become `McpCall` scopes (`crates/maos-manifest/src/manifest.rs:947-953`). | A tool name in a manifest is a promise by the Spirit's author. Nothing says what the server is, which tools it really has, or what arguments it takes. |
| The Host never reads a server's tool list | `tools/list` appears only as a protocol probe (`crates/maos-mcp/src/transport/streamable_http.rs:701-728`); the client trait has `call` and `prepare_write` (`crates/maos-mcp/src/lib.rs:37-58`). The Butler and Researcher drivers name their tools in code. | A server can rename a tool, add a parameter or change what a tool does and the Host would not see it. |
| A write goes through a second path | `prepare_write` and the adapter's `call_write` carry the Linear note (`crates/maos-kernel-core/src/mcp/mod.rs:318-436`, trait `crates/maos-mcp/src/lib.rs:49-58`). | A guard that wraps `call` only leaves the write lane open. |
| The stdio transport is unconfined and unused | `StdioTransport` runs `Command::new(command).args(args)` with the Host's environment and inherited stderr, in its own process group (`crates/maos-mcp/src/transport/stdio.rs:56-70`); its own doc names `npx` wrappers (`:11-12`). Production wiring has no stdio server: the only stdio use is the fixture smoke (`crates/maos-bin/src/main.rs:10243-10333`). | A signed stdio server binary is a confinement question, not a signature question. E38 took the same position for ACP agents: "no confinement exists for it" (E38 design D1). |
| The kernel already owns the narrowing data, and every mint reads it | `PolicyTable::evaluate` consults `manifest_scopes[pid]` for every mint (`crates/maos-kernel-core/src/capability/cap_policy/mod.rs:147-200`), through `issue_with_mediation` (`crates/maos-kernel-core/src/capability/mod.rs:207-340`). **The schedule watchdog mints inside the kernel** the scopes a manifest lists as `[schedule] side_effect_scopes` for the Spirit's pid (`crates/maos-kernel-core/src/scheduler/schedule_watchdog.rs:462-486`; field at `crates/maos-manifest/src/manifest.rs:2015`), which no `maos-bin` hook sees. `verify_entitled` refuses a token whose stored scope the pid's CURRENT policy no longer entitles (`capability/mod.rs:417-433`, `still_entitles` at `cap_policy/mod.rs:305-325`). `PolicyTable::mutate` is `pub` and the handle is in hand (`security.policy()`, `crates/maos-kernel-core/src/security/mod.rs:249`; `deps.security` in `AdmissionDeps`, `crates/maos-bin/src/admission.rs:1453`). | Narrowing the pid's entry after admission binds every mint path and every older token, with no kernel edit. The first design's table at the governed seam (`worker_spawn.rs:1035-1108`) would have missed the watchdog. |
| Session authority has a hole, fixed outside this epic (`pch/skill-gate`, `spirit_session.rs:1344-1346` in `/mnt/build/wt/skill-gate`) | `Authority` holds the declared scopes and an `enforced` flag; `admitted` is not enforced, `successor` is (`crates/maos-bin/src/spirit_session.rs:1295-1331`). `recall_denial` refuses `Recall` and `Fetch` and returns `None` for every other request, so `SkillAuthor` and `SkillPropose` pass (`:1335-1344`) and reach `LiveSkillAuthorPort`, which mints `SkillAuthorSelf` under the kernel's per-pid policy (`crates/maos-bin/src/skill_authoring.rs:106-125`). | Agent `SkillGateFix` has fixed this and the hot-swap path's missing skills check on `pch/skill-gate` (tree `/mnt/build/wt/skill-gate`: `spawned_lifecycle.rs:1206`, `admission.rs:1563-1580`, `main.rs:3843-3857`); the direct mint of `shell_host.rs:375` is a hold and is not in that diff. E41 treats the two fixes as landed and keeps their red cases (slices 41.2 and 41.4). |
| Signature object | `Algorithm` has one member; `KeyUse` is `Checkpoint, Receipt, Manifest`; `Purpose` has `Note, Receipt, Index, Manifest`, each with a domain prefix except `Manifest`, which is the raw 32 bytes (`36.6:crates/maos-audit/src/signature.rs:41-62`, `:86-111`, `:113-186`). `SignatureList::verify_one` takes the key list and the accepted algorithms from the caller (`:520-565`); the evidence key refuses a manifest purpose (`:423-424`). | E41 adds two purposes with their own prefix and verifies against keys it builds from the pins; it needs no new primitive. |
| The publisher pin | A protected JSON file lists `(kind, name) -> keys`; `kind` is `spirit` only and any other value is refused (`crates/maos-bin/src/publisher_trust.rs:146-198`, kind at `:154-157`); the port has `PinKind::Spirit` only, "E38 and E41 add kinds additively" (`crates/maos-domain/src/publisher_trust.rs:8-21`). The file is read once per boot (`publisher_trust.rs:5-6`). Absent file means every installed Spirit is refused (`docs/controls/failure-modes.toml:153-176` (switch at `:158`), operator ruling E35-Q1: no warning release). | E41 adds `skill` and `tool`. A pin removed from the file takes effect at the next boot. |
| A durable anti-rollback floor exists, with a stated limit | `maos-persistence` keeps a manifest floor and says: "There is no external anti-rollback witness: restoring an older binary together with all local state can erase the floor" (`crates/maos-persistence/src/lib.rs:17-27`). | The version floor of section 6 has the same limit and states it. |
| Installed WASM components are launched from a held, verified file | `HeldWasmComponent` and `bind_registry_launch` (`crates/maos-bin/src/spirit_session.rs:26`, `:831-936`, `:1091`); the signed package covers manifest and artifact bytes (`crates/maos-registry/src/admission.rs:546-575`). | A WASM Spirit package is already signed, pinned and declares its capabilities in its Spirit manifest. E41's WASM work is not a second signature on the same thing (section 8). |
| The upgrade report already enumerates MCP | `maos preflight --upgrade` judges every configured MCP endpoint (`crates/maos-bin/src/upgrade_report.rs:426-440`); `upgrade_report` is a control row with its tests (`docs/controls/failure-modes.toml:224-262`). | E41 adds skill and tool findings there. |
| Claude Code skills (outside) | Skills load from `~/.claude/skills`, the project `.claude/skills`, plugins, the claude.ai account (synced) and MCP servers; the folder is watched and an edit applies in the running session; a skill body can hold `!` command lines that run before Claude sees it; frontmatter `allowed-tools` pre-approves tools; MCP-supplied skills ignore `allowed-tools`, `hooks` and `shell` (https://code.claude.com/docs/en/skills, read 2026-12-25). Agent Skills lists `allowed-tools` as experimental and keeps `version` in free-form `metadata` (https://agentskills.io/specification, read 2026-12-25). | A skill inside a CLI Worker is read and changed by the Worker's own program. Section 9. |
| Worker home | The Worker's environment is cleared and `HOME` is restored from the Host's own; the clean-home control refuses one credential filename (`crates/maos-bin/src/worker_spawn.rs:1460-1500`; the code says it is "a FILENAME control"). Supported Worker CLIs are named in `crates/maos-bin/src/worker_cli.rs:943`. | The Host does not choose what a Worker's home contains today. |
| Hot swap compares the successor's scopes with the current policy | `spawned_successor` builds the successor's scopes from its manifest and checks them against the sandbox's declared scopes (`crates/maos-bin/src/spawned_lifecycle.rs:1228-1240`); the kernel then requires the successor's declared scopes to be held or entitled by the pid's **current policy scopes** and installs them (`crates/maos-kernel-core/src/hot_swap/coordinator.rs:666-690`, `:523`; `capability/cap_policy/mod.rs:328-372`). The operator dry run `precheck` loads the manifest from the file inside the kernel and runs the same comparison (`coordinator.rs:714`, called at `crates/maos-bin/src/operator_door.rs:2500`). | After narrowing, the real swap works only if maos-bin passes the successor's **effective** set as its declared scopes; the dry run compares the manifest's full set and would refuse what the swap accepts. Section 8 and the plan of 41.4. |
| The kernel adapter rewrites client errors | On `call` it keeps `NotDispatched`, `InsufficientScope` and `CredentialReflected` and turns everything else into `Transport(text)` (`crates/maos-kernel-core/src/mcp/mod.rs:455-462`); on the probe path of a write it turns anything else into `ProbeFailed` (`:340-346`). `NotDispatchedReason` has thirteen members (`crates/maos-domain/src/ports/mcp.rs:172-186`) and no kernel `match` on it is exhaustive (`grep` of `maos-kernel-core/src`). | A `tool_admission_*` code survives only as a `NotDispatchedReason` variant in `maos-domain`: no kernel edit. |
| A tenth mediated client exists, host-internal | `McpSpiritRegistryClient::over_port` builds its own `McpClientImpl` for the name `spirit-registry` (`crates/maos-registry/src/client.rs:84-103`), wired at `crates/maos-bin/src/main.rs:3740`, outside `live_mcp_client` and `McpServer`. A Spirit cannot reach it: the Researcher's client answers `UnknownServer` for any name but its four (`main.rs:1565-1572`) and Butler's lanes name four (`butler_lanes.rs:563-572`). | "Every configured MCP server" would be false. The claim is worded "every MCP server a Spirit can call" and the registry is a printed, classified row. |
| Kernel size | 23,026 tokei code lines in `crates/maos-kernel-core/src` (my run, 2026-12-25); the row is 24,000 with alarm 23,000 (`xtask/kloc.toml:6`); the pin is `src_lines = 29349` and a hash per file (`xtask/kernel-core-baseline.toml:3`, `xtask/src/check_kernel_baseline.rs:4-24`). | Headroom 974. Section 10. |


## 2. Decisions made here

The architect's decisions inside the spine; each can change without a spine amendment. None is an operator ruling.

| Decision | Reason |
|---|---|
| **One document schema, `maos.skill-manifest.v1`, with `kind` in `{skill, tool_server}`.** Pin kinds `skill` and `tool`. | AD-14 asks for "own schema id"; two schemas would need two codecs and two golden sets for one grammar. The `kind` sits inside the signed bytes, so a tool manifest cannot be replayed as a skill manifest. v1.0.0 had a third kind, `revocation`; it is dropped with OD-6 C. |
| **The signature is a detached list file over the manifest as shipped**: signed bytes `maos.skill-manifest.v1 LF || SHA-256(file)`. | AD-2 says "canonical bytes with the signature list removed"; E36's own index does the shipped-bytes form (`36.6:signature.rs:169-174`). It needs no canonicalisation crate and no re-serialisation. A new purpose with its own prefix keeps a manifest signature from verifying as a segment manifest, index, note or receipt. |
| **Manifests are accepted under a fixed list `[Ed25519]`**, not under `audit_accept_algorithms`. | An operator who sets the audit policy to ML-DSA only must not lose every skill and server; the pins parser takes `ed25519` alone (`crates/maos-bin/src/publisher_trust.rs:169`). A post-quantum manifest is a later contract change. |
| **`KeyUse::Skill` exists in-process only**; `KeyUse::parse` does not return it. | E36's trust file and `verify.py` stay as they are. |
| **The ledger, not the queue, says "admitted".** A new file `skill-admission.json`; `maos.skill-queue.v2` is unchanged. | The queue's entry id is a hash of `(id, version, path)` for a package skill; changing `seal()` would re-key every approval and make an older binary reject the file. |
| **The ledger is protected and checked against the log.** It is read with the pins file's protection check, and its digest must match the newest `SkillAdmission` log row (before-digest tolerated after an interrupted write). | Flipping `revoked` to `admitted`, or lowering a floor, leaves the copy and the signature valid (review finding 10); the digest is what changes. |
| **The Host reads a skill from its own copy at use, and re-hashes.** The roots are inboxes. | "Content that changes between verification and use" is closed by never using the verified source again. It protects the accessor today; the first consumer is 41.7. |
| **Approval names the full 64-hex digest.** A shorter prefix is refused. | A 12-hex prefix lets a signer prepare two manifests that share it in about 2^24 hashes (review finding 11). |
| **A manifest may declare only four capability kinds**: `mcp.call`, `log.recall`, `log.fetch`, `skill.author.self`. Every other kind is refused `capability_not_enforceable`. | A signed declaration of an authority nothing narrows gives the reading "scoped" with no scope. `iac.send` is kept as declared and needs no entry; `tool.call` has no mapping (E38's tool is a flat name). |
| **Narrowing is the kernel's own policy data, narrowed by `maos-bin` after admission and before start** (`PolicyTable::mutate`), for the four kinds only; every other declared scope stays as declared. | It binds every mint path, the schedule watchdog's included, and refuses older tokens through `verify_entitled`, with no table, no seam hook, no scan and no `revoke_all_for_pid`. Narrowing every kind would remove `provider.infer` from a Spirit that lists a skill. (Review finding 2, verified in the source: section 8.) |
| **Narrowing is fixed per launch**: effective set = declared ∩ (union of the Spirit's skills' capabilities) for the four kinds; recomputed on revocation and at a swap. | The Host never sees a skill "run" for a native or WASM Spirit (section 8); the honest window is the Spirit's life. For an MCP call the call is the window. |
| **Descriptor drift is `Value` equality of the *projected* `inputSchema`**; arguments are validated against the declared schema only; descriptions and annotations are ignored and never forwarded. | A real schema may carry `$schema`, `format`, `default` or `anyOf` (an inference; no server was fetched) and nested `description` text. Comparing the raw value would suspend every such server at its first check (review finding 1). The projection drops what the Host does not use and names what that leaves undetected. |
| **A drifted server is suspended in memory plus a log row**, never written to the ledger from a call path. | The ledger writer holds the admission mutex (`crates/maos-bin/src/admission.rs:1518`); a lane thread must not take it. A restart clears the suspension and the first call checks again. |
| **No JSON Schema crate.** The manifest allows a ten-keyword subset in the declared schema and refuses a manifest that uses any other. | `jsonschema` 0.67.0 is MIT with 20 normal dependencies and no OSV advisory today, and is not in the lock (crates.io and api.osv.dev, 2026-12-25). OD-9. |
| **No off switch.** One key is added, `tool_manifests_dir`, and absent it is closed. | AD-15 allows one exception (`budget_refusal`); the operator ruled E35-Q1 "no warning release" for the same kind of gate. |
| **stdio MCP servers are refused.** | There is no confinement and no production use (`fixture_replay` only). OD-3. |
| **Refusal codes travel as `NotDispatchedReason` variants** in `maos-domain`. | The kernel adapter keeps `NotDispatched` and rewrites other errors (section 1). No kernel edit. |
| **`live_mcp_client` returns an `AdmittedMcpClient`**, a newtype only the admission path can build. | Butler's `ServerEndpoint` and the Researcher's client take that type, so a raw client cannot be left unwrapped (review finding 7). |

## 3. Operator decisions

**Decided by the operator, 2026-12-25: all nine rows, each as I recommended** (the "Mine" column is the ruling). "Reviewer" is `FableSkills`. "What waits" names the slices each row held; none is held now.

| Id | Question | Options | Evidence | Mine | Reviewer | What waits |
|---|---|---|---|---|---|---|
| **OD-1** | Whose signature counts for OKR-4, and how is the figure reported? | **A** third-party publishers only. **B** operator keys count; the report prints the key ids. **C** B, plus a ledger flag "signed on this Host" and two figures. | **Premise corrected:** none of the eight servers publishes a MAOS manifest, so A reads 0% for every one of them. The pins file refuses unknown fields (`publisher_trust.rs:58-78`), so a class in the pins file changes E35's file; the flag lives in the ledger instead, from `keygen` recording the key id on this Host. A self-signed 100% proves integrity between signing and use, rollback protection and operator review, not provenance. | **C** (I recommended B in v1.0.0; the flag and the two figures are cheap and make the difference visible) | **C** | 41.1, 41.6 |
| **OD-2** | When does an unsigned skill in use, or an unadmitted configured MCP server, stop working? | **A** at v1.2.0, no warning release. **B** one warning release (the SQ-4 shape). **C** closed for skills, warning for MCP. **D** A made loud: a boot summary line, a needs-you item per configured-but-unadmitted server, `preflight --upgrade` findings and `tools adopt --from-listing`. | The operator ruled "no warning release" for the publisher pin (E35-Q1; `docs/controls/failure-modes.toml:158`); AD-15 allows the SQ-4 exception for the budget switch only. **After an upgrade without preflight, boot is green and each configured server reads "unconfigured"** (the `mcp_live.rs:62-76` path), which is quiet; `adopt` cannot fill `input_schema` offline without a listing. D is acceptable only once 41.3's projection and 41.6 have landed. | **D** | A only after findings 1 and 9, which is D | 41.2, 41.3, 41.6 |
| **OD-3** | stdio MCP servers | **A** refused until a confined launch exists. **B** admitted only inside E38's container launch, in a later epic. **C** admitted unconfined with an operator acceptance. | **Premise checked:** no stdio server is on the Host's production path (stdio is built only under `fixture_replay`, `main.rs:10225-10333`), so A breaks nobody. The MCP spec's own text on a local server ("binaries that are downloaded and executed on the same machine", with an `npx ... && curl ... id_rsa` example) asks for sandboxing (https://modelcontextprotocol.io/specification/2025-06-18/basic/security_best_practices, read 2026-12-25). A signed `npx` launcher fetches code the signature does not cover. | **A** | **A** | 41.3 |
| **OD-4** | PRD OQ-11 and the Excellent band | **A** no per-skill narrowing inside a Worker is claimed; claim Good; Excellent stays "not claimed" and is not re-worded before the spike reports. **B** claim Excellent on a provisioning control alone. **C** require per-skill narrowing in a Worker. | The Host cannot observe a Worker's skill activation (section 9). The Worker's `HOME` is the Host's own (`worker_spawn.rs:1469-1474`). C is impossible; B claims what nobody has shown for both CLIs. v1.0.0 proposed re-wording Excellent now; the reviewer is right that this pre-empts the spike. | **A**, Excellent "not claimed" and unworded | **A**, same | 41.7 and the band text (PRD OQ-4) |
| **OD-5** | Skills a Spirit authors at runtime | **A** the operator signs at approval (`--sign-with`). **B** an authored skill is never delivered or used. **C** unsigned authored skills with an empty capability list. **D** no special path: adopt, sign and approve like any other skill. | FR39: nothing is auto-admitted (`crates/maos-skill/src/lib.rs:23`). An authored skill's `required_capabilities` are kind strings without selectors, so no manifest can be derived from it; the operator writes one either way. A special `--sign-with` path is a second admission route to test and a second place to get wrong. C creates admitted-unsigned skills inside a claim of 100%. | **D** (I recommended A in v1.0.0) | **D** | 41.2 |
| **OD-6** | Revocation sources | **A** pins removal at boot, the operator revoke command, and an operator-imported publisher-signed statement. **B** A plus the registry yank feed (E40). **C** pins removal and the operator revoke command only. | The registry yank machinery is for Spirit packages and needs a registry (`crates/maos-registry/src/yank.rs:1-40`; I read its head only). **Premise corrected:** under OD-1 C the publisher is usually the operator, so a publisher statement has no second party to come from; a third-party publisher would need it later. Freshness stays the operator's (section 12). | **C** (A in v1.0.0) | **C** | 41.2 |
| **OD-7** | Descriptor check policy | **A** every 300 s per server, the projected schemas compared, an unverifiable server refused, drift suspends in memory and a log row. **B** at connect only. **C** every call. | B leaves a rug-pull window of the whole process life; C doubles every call and holds a peer in the hot path. `list_changed` is a SHOULD (MCP tools page, read 2026-12-25) and cannot be the trigger. A hostile server can list the declared set and do anything: this detects honest drift only. | **A**, 300 s a planning constant, no Host key | **A** with the projection and in-memory suspension | 41.3 |
| **OD-8** | Does relocating inline unit tests out of `maos-kernel-core/src` count as AD-1 deletion? | **A** yes. **B** no, and none is needed. | AD-1 counts "re-homing kernel production code out of the crate or removing it" (spine AD-1). `mcp/mod.rs` holds 288 test tokei lines (section 10). Forecast is 0 and, with review finding 3 taken, the exit test is path-scoped, so no ruling is needed unless a slice finds it needs a kernel line. | **B** | **B** | nothing |
| **OD-9** | New dependency: a JSON Schema validator | **A** adopt none (subset checker, applied to the declared schema only). **B** `jsonschema` 0.67.0. | MIT; 20 normal dependencies; no OSV advisory for the package on 2026-12-25; not in `Cargo.lock`; it would sit in `maos-mcp`, which the air-gap shape does not link. | **A** | **A** | 41.3 |

No other new dependency is planned. Ed25519 comes through `maos-audit` (`ed25519-dalek` 3.0.0, `Cargo.lock:1291`), SHA-256 through `sha2` 0.10.9 (`:4769`, already a `maos-skill` dependency), versions through `semver` 1.0.28 (`:4619`). ML-DSA-44 is E37's decision and does not reach manifests in v1.2.0 (fixed list).


## 4. Which skills and tools the Host mediates, and which it does not

A claim covers only what is enumerated. The enumeration comes from sources outside the new admission code, so that something wired and not admitted shows up as unsigned.

| Item | Mediated today? | In the denominator of OKR-4? | Why |
|---|---|---|---|
| A skill listed in an admitted Spirit's `[skills] uses` | Admission gate only (section 1) | **Yes**, class "skills used" | After E41 it is read from the Host's copy. No manifest in the repository lists a skill today, so this class reads 100% of zero. |
| A skill in the ledger in state `admitted` and used by nobody | Listed, delivered to nobody | **Yes**, class "skills admitted" | It was admitted; it must be signed. |
| A skill file in a root, not approved | Discovered, `Pending` | No; printed under `refused` with its code | Not admitted. |
| The eight MCP servers with a non-empty URI | Yes, through `live_mcp_client` and the kernel adapter | **Yes**, class "MCP servers a Spirit can call" | The mediated set. |
| The `spirit-registry` client | A Host-internal MCP client, no Spirit path | No; printed as a classified row | Protected by the package signature and the publisher pins. |
| A server named in a Spirit's `[mcp]` table with no client behind it | No call path exists | No; printed `declared_unreachable` | A scope with nothing behind it. |
| A name in E38's `foreign_tools` catalogue | After 38.8 | **Yes**, class "foreign tools", **counted unsigned until 41.5** | E38 admits it by catalogue; E41's manifest binds a server and a tool, and no mapping exists yet. |
| Skills, plugins, commands and MCP servers a CLI Worker loads itself | **No** | No; printed `not_mediated` | The CLI reads them from its own home and project (section 9). |
| A foreign ACP agent's own tools | **No**: "the agent runs its own tools; nothing the Host does depends on a `tool_call` update" (E38 contract) | No | Observation only. |
| What a remote MCP server does after a call | **No** | No | The Host sees the wire only. |
| Native first-party drivers (Butler, Researcher code) | Code, not skills | No | Covered by the release signature. |

**Every reading prints the denominator per class**, the two signer figures (third party, this Host), the key ids, the count of Spirits whose effective set is smaller than their declared set, and, per Spirit, the counts of declared and effective scopes of the four kinds (not a boolean: one dropped scope would flip it). A reading that shows 100% of an empty set is visible as an empty set. The eight servers move from a hand-written array to `McpServer::ALL` beside an exhaustive `match`, so a ninth variant does not compile until it is classified; its planted red is a ninth variant.

**What the skill half protects today is a path nothing consumes** (review finding 8). No manifest has `[skills]`; the first reader of a body is the Worker spike (41.7). So Passable's skill share is 100% of zero and Good's narrowed-Spirit count is zero outside fixtures. The design says so in the band text, and states Good as "shown by two runtime tests", not as a count of scoped Spirits.


## 5. Seam S1: the manifest document and its signature

**Document.** One JSON object, at most 64 KiB, unknown fields and duplicate keys refused (contract `manifest`). A skill lists its files with `sha256` and `bytes` and names its entry; a tool server names an endpoint origin and its tools with their input schemas and effects. `capabilities` of a skill is the four-kind grammar of section 8 and at most 32 entries (the existing skills section holds 1 to 32 names, `crates/maos-manifest/src/manifest.rs:4552`).

**Signature.** A sibling `<id>.manifest.sig.json`: `{schema: "maos.manifest-signatures.v1", signatures: [...]}`, the `SignatureList` of AD-2. The signed message is `maos.skill-manifest.v1 LF || SHA-256(manifest bytes)`. Verification builds one `PinnedKey` per key the pins file lists for `(kind, id)`, matches the entry's `key_id` (E35 contract `publisher_trust.ad2_lookup`), applies the **fixed list `[Ed25519]`**, and needs one valid entry. The checks, in order, with the code each refusal returns:

1. size and shape (`manifest_invalid`);
2. the signature file is present and parses with at least one entry (`unsigned`);
3. a pins entry exists for `(kind, id)` (`publisher_unanchored`) and the signing key is in it (`publisher_mismatch`);
4. the algorithm is accepted (`algorithm_not_accepted`) and the signature verifies (`signature_invalid`);
5. `not_after` has not passed by the Host clock (`expired`);
6. for a skill: every file is read once, hashed, equal to the manifest (`content_mismatch`), and the bundle holds nothing else (`file_unlisted`);
7. capabilities pass the grammar (`capability_unbounded`, `capability_not_enforceable`); `requires_tools` are admitted tools (`requires_tool_unadmitted`).

The codes are prefixed `skill_admission_` or `tool_admission_` by kind (contract `codes`). The frontmatter check for `allowed-tools`, `hooks` and `shell` moved to 41.7: it matters only when a Worker consumes a skill.

**Offline commands** (any build, no socket): `maosctl skills keygen` writes a 32-byte seed at mode 0600, records the key id in `skill-local-keys.json` and prints the pins entry; `sign` writes the signature file; `verify` runs the same function as boot against a pins file given on the command line.

**Why a manifest that declares everything does not help an attacker.** The grammar has no wildcard and at most 32 entries; the four kinds are exactly what the narrowed policy enforces; the effective authority is the *intersection* with the Spirit's own declared scopes, so a maximal manifest grants nothing a Spirit did not already declare; and a manifest whose capabilities equal the Spirit's declared set shows equal declared and effective counts in the report, not a scoped Spirit. `skill.author.self` and any write-effect `mcp.call` also need `--accept-broad` at approval, and the show command prints them first.


## 6. Seam S2: skill admission, use, update, downgrade, revocation

**Admit** (operator, through the door when the daemon runs, offline otherwise, under the queue's serialisation mutex). An authored skill takes the same path (OD-5 D): the operator adopts it, writes its manifest, signs it and approves it; there is no `--sign-with`.

1. `maosctl skills show <id>` verifies and prints the manifest digest, the signing key id, whether that key was made on this Host, the capabilities (broad ones first), the files and the state of every check. Nothing is written.
2. `maosctl skills approve <entry> --manifest-digest <64 hex>` repeats the verification from a fresh read, compares the digest the operator saw (the full digest; a prefix is refused `digest_not_confirmed`), writes the log row first (`GovernanceEventKind::SkillAdmission` with the ledger digests before and after, then the existing `ApprovalDecision` row), writes the Host copy under `skill-store/<digest>/` from the very bytes it hashed, and last writes the ledger entry. Log before copy before ledger. At boot a copy without a ledger entry is swept; a ledger entry without a copy refuses use `store_missing` and is reported; a ledger whose digest matches neither digest of the newest row refuses all skill use `ledger_mismatch`.
3. The queue entry moves to `Admitted` as today (FR39 audit). **Admitted means both**: queue `Admitted` and a ledger entry whose digest equals the copy's.

**Use.** `maos_skill::verified::load(id, digest)` checks the ledger against the log, reads the copy, re-hashes every file and the manifest, and returns bytes or `content_changed`. `check_declared_skills` resolves `uses` from the ledger and the copy, never from the roots (`admission.rs:1504-1553` changes its source of truth and compares capabilities by selector). Until a consumer calls the accessor, the use-time control protects the accessor only (section 4).

**Update.** A new version is a new manifest with a higher version, verified, shown and approved by digest; it supersedes the old entry at the next launch of each Spirit (a running Spirit keeps the set it launched with).

**Downgrade and reuse.** The ledger keeps a floor per `(kind, id)`: the highest version ever admitted. A manifest below it is refused `downgrade`; the same id and version with a different digest is refused `version_reuse`; `approve --allow-downgrade` writes a row, lowers the floor to that version and is the only way. This is the rollback defence of TUF's client workflow, which refuses a version below the trusted one (https://theupdateframework.github.io/specification/latest/, "Check for a rollback attack", read 2026-12-25; I read only its rollback and freeze lines), without TUF's timestamp role.

**Ledger integrity (review finding 10).** The ledger file is read with the pins file's protection check, and its digest is compared with the newest `SkillAdmission` row at boot and before each load. A local writer who flips `revoked` to `admitted`, or lowers a floor, leaves the copy and signature valid but changes the digest: all skill use is refused and the report names it. **Limits, stated:** undoing exactly the newest change, or rewriting the log as well, is not detected; and an older ledger restored beside an older binary erases the floor and revocations, the same limit `maos-persistence` states for its own floor (`crates/maos-persistence/src/lib.rs:22-26`).

**Revoke (OD-6 C).** Two sources: removal of the key from the pins file (read at boot, `publisher_trust.rs:5-6`) and `maosctl skills revoke <id>[@version]`, which acts at once. An accepted revocation sets the ledger state (41.2) and recomputes the effective set (the recompute is wired by 41.4, which owns the narrowing function) of each affected pid from the remaining admitted skills and installs it with `PolicyTable::mutate` (section 8). A token minted before the revocation fails `verify_entitled` because the policy no longer entitles its stored scope (`capability/mod.rs:417-433`), so no `revoke_all_for_pid` is needed. A Spirit that needs a revoked skill's authority is refused at its next mint; stopping the Spirit is the operator's, or E42's.

**Swap.** The hot-swap path gains the skills check (landed outside the epic by `SkillGateFix`); 41.2 keeps its red case: a successor listing an unadmitted, unsigned or revoked skill is refused.

**Discovery bounds.** Reads are bounded and typed: open, `fstat`, compare with `symlink_metadata` (same device and inode), read at most `size + 1` bytes, refuse a symlink, a special file or a file over its bound (contract `skill_store.bounds`). This also repairs the unbounded `read_to_string` of `discovery.rs:162` and `:207` for candidates.


## 7. Seam S3: tool server admission and the descriptor check

**What is admitted.** A `tool_server` manifest binds a server name to an HTTPS origin and a list of tools with their input schemas and effects. `live_mcp_client` builds a client only through the admission path and returns an `AdmittedMcpClient`; it refuses to construct one for a configured URI whose origin differs from the manifest's (`tool_admission_endpoint_mismatch`), for a server with no admitted manifest (`unadmitted`), or for a manifest that fails any check of section 5. The refusal is a log row, a boot summary line and an "unconfigured" server (the existing degrade path, `mcp_live.rs:62-76`), not a boot failure. Because that degrade is otherwise quiet, each configured-but-unadmitted server is also a needs-you item in the report (OD-2 D). Admission is offline: it needs no connection to the server.

**What a signature on a remote server attests.** The publisher's declaration of the endpoint, the tools, their schemas and effects. Nothing about the code behind the origin. For a remote server there is no binary to sign. The "signed binary that fetches code at run time" case is therefore a stdio or container server, and it is refused (OD-3 A); if it is ever admitted (OD-3 B) its confinement must make a run-time fetch visible. Until then the claim says exactly this.

**The call gate.** A decorator over `McpClient`, covering `call` **and** `prepare_write`, is inside `AdmittedMcpClient`, so it sits wherever a scoped client is made (`ServerEndpoint::scoped_client`, `butler_lanes.rs:735-750`; the Researcher's client, `main.rs:1558-1580`). Before the wire it refuses a tool not in the manifest, arguments that fail the **declared** schema and a suspended server. A refusal sends no byte; the golden set counts requests at a loopback server and expects zero. The refusal travels as a new `NotDispatchedReason` variant (`tool_admission_tool_not_in_manifest`, `args_refused`, `drift`, `unverified`, `suspended`), because the kernel adapter keeps `NotDispatched` and turns other errors into text (section 1).

**The descriptor check.** A default method `McpClient::list_tools` (a default that refuses, like `prepare_write`) fetches `tools/list` through the call's own scoped I/O, so the outbound policy applies and the call's wall bounds it. Rules (contract `tool_descriptor_check`): at most 8 pages and 1 MiB; deadline the smaller of 10 s and what is left of the call's wall; one check in flight per server, later callers wait inside their own wall; a failed check is cached as failed for 5 s; a good one is good for 300 s. **The comparison is of projections** (review finding 1): each declared tool must be listed, and its listed `inputSchema`, projected onto the ten supported keywords recursively and stripped of everything else (`description`, `title`, `default`, `format`, `$schema`, `anyOf`, `$ref`), must equal the declared `input_schema` as parsed JSON. `tools adopt --from-listing <file>` writes that projected form from a listing the operator supplies. **Undetected by design:** a change to a dropped keyword (a `pattern`, an `anyOf` alternative, a `format`); it loosens nothing the Host sends, because arguments are validated against the declared schema, and it can change what the server does. A declared tool that is missing or whose projection differs suspends the server **in memory** with a log row (`drift`); a check that cannot finish refuses that call (`unverified`) and is never remembered as good. **A hostile server can list exactly the declared set and behave otherwise: the check detects honest drift only.** The window between checks is 300 s.

**Why equality of parsed JSON.** `serde_json::Value` equality ignores key order; no canonical form is needed.

**Naming.** A tool renamed after admission is a declared tool missing and an undeclared tool unreachable: both outcomes are refusals.


## 8. Seam S4: narrowing in the kernel's policy data, and the WASM guest

**What "while the skill runs" can mean here.** For a mediated MCP call the call is the window, and the gate of section 7 is the narrowing: the token minted is `McpCall(server, tool)`, exact, 60 s. For a native or WASM Spirit that lists skills, the Host never sees a skill start or stop (no consumer reads a body). The only window the Host can show is the Spirit's life, so the design narrows **at launch, for the life of the Spirit**, and says so.

**The mechanism, verified in the source before adoption (review finding 2).**

- `PolicyTable::evaluate` reads `manifest_scopes[pid]` for every mint (`cap_policy/mod.rs:147-200`); `issue_with_mediation` calls it first (`capability/mod.rs:207-230`). The schedule watchdog's `issue_narrowed_token` calls `issue_with_mediation` for each `side_effect_scopes` entry with the Spirit's pid (`schedule_watchdog.rs:462-486`): a narrowed entry refuses it, and the watchdog already revokes what it minted and suppresses the fire on a refusal (`:486-500`).
- `verify_entitled` refuses any token whose stored scope the pid's current policy no longer entitles (`capability/mod.rs:417-433`); `recheck` after a call goes the same way. Older tokens therefore stop verifying the moment the entry is narrowed.
- `PolicyTable::mutate` is `pub` and is a retry-safe read-modify-write (`cap_policy/mod.rs:288-300`); the `PolicyTableInner` and `ManifestCapabilityScope` fields are `pub`; `deps.security.policy()` is available in the admission chokepoint, which grants admission and registers the pid before `scheduler.start(pid)` (`crates/maos-bin/src/admission.rs:1905-1936`).

So after admission and before start `maos-bin` replaces the pid's `scopes` with the **effective set**: the declared scopes whose kind is not `mcp.call`, `log.recall`, `log.fetch` or `skill.author.self` (unchanged), plus the declared scopes of those four kinds that some used skill's capability equals or is entitled by. A skill capability that no declared scope entitles refuses the launch `skill_escalation`, by selector. **Only the four kinds are narrowed.** A Spirit that lists a skill keeps `provider.infer`, `fs.*`, `net.https`, `iac.send` and the rest as declared; narrowing every kind would have removed inference from it. A Spirit that lists no skills has no change and is not narrowed: the claim is about Spirits that list skills.

**What this replaces.** v1.0.0 held a process-wide table consulted inside `issue_governed_capability`, a widened scan of direct mints, and `revoke_all_for_pid` on revocation. The table would have missed the watchdog (a kernel mint no `maos-bin` hook sees), needed the scan to stay true, and duplicated what `evaluate` and `verify_entitled` do. All three are dropped. `shell_host.rs:375` (a `ProviderInfer` mint outside the governed seam) is outside the four kinds, so narrowing does not depend on it; its routing is `SkillGateFix`'s.

**What the hot swap then compares.** The kernel requires a successor's declared scopes to be held or entitled by the pid's **current** scopes and installs them as the new effective set (`hot_swap/coordinator.rs:666-690`, `:523`; `cap_policy/mod.rs:328-372`). Three consequences:

- In `spawned_successor`, `maos-bin` computes the successor's scopes (`spawned_lifecycle.rs:1228-1240`); for a successor that lists skills it must pass its **effective** set there. The successor then compares within the predecessor's narrowed policy: an unchanged manifest and skills pass; a successor that lists a broader skill is refused "a swap may only keep or narrow authority" (`coordinator.rs:683-686`); a successor that drops its skills while the predecessor was narrowed is refused for the same reason, which is the right answer.
- Installing the successor's set replaces the narrowing with itself, never with more (the kernel's own preflight guarantees that).
- **The operator dry run is a different path.** `precheck` loads the manifest from the file inside the kernel and compares the manifest's *full* declared scopes with the narrowed policy (`coordinator.rs:714`; called at `operator_door.rs:2500`). For a narrowed Spirit it would refuse a swap the real path accepts. The plan of 41.4 tests the pair and, if they cannot be made to agree without a kernel line, stops and asks (AD-1). This is the one place the design may still touch the kernel, and it is a stop rule, not a forecast.

**The runtime tests (both land in 41.4, so Good no longer waits on 38.8).**

- *Mediated tool*, through the production builders and a loopback server: a Researcher Spirit that declares `mcp.call` for two tools and lists a skill naming one is refused the other (`PolicyDenied` at the mint, no request at the loopback); the same Spirit with no skill is not narrowed; a tool absent from the admitted server manifest is refused with a valid token (section 7). A schedule entry naming `mcp.call(web, fetch)` outside the skill is refused by the watchdog's mint. A token minted before the narrowing or a revocation fails `verify_and_audit`.
- *WASM guest*, with fixture guests (`crates/maos-wasm-host/guests`, a new `skills-probe`): a guest whose Spirit manifest declares `log.recall` and lists a skill without it calls `recall` and is refused `capability-denied` although the pre-narrowing policy would allow it; a guest without `skill.author.self` in its effective set is refused by `author` and `propose` and no queue entry exists; `context.report` and a reply frame still work. No session code is added: the refusal is the kernel's, which also covers the successor-session hole `SkillGateFix` is closing. The test needs no delegated cgroup (`docs/testing/proof-contract.md:303-312`).

**The tool-call import (41.5, after 38.8, droppable).** E38's `tool-call` takes a flat tool name drawn from `foreign_tools` (E38 contract); E41's tool is a server plus a tool name over HTTPS, so no mapping exists. 41.5 defines it in its plan, gates the import on an admitted manifest and its declared schema, and records the choice. Nothing about it is frozen in 41.0, and every `foreign_tools` name is counted unsigned until 41.5 lands.

**Reporting.** Per Spirit, the report prints the counts of declared and effective scopes of the four kinds and the number of Spirits whose set shrank. A skill that declares exactly what the Spirit declared shows equal counts: admitted, signed, and not a scoped Spirit.


## 9. Seam S6: skills inside CLI Workers (PRD OQ-11)

**Decision (Winston, owner of OQ-11): token narrowing does not cover skills inside CLI Workers, and v1.2.0 claims no such thing; Excellent stays "not claimed" and is not re-worded before the spike reports (OD-4 A).** The reasons are code and documentation, not preference:

- A Worker CLI loads a skill from its own home, project, plugin or account sync, reloads it when the file changes, and runs `!` lines in its body before the model sees it (Claude Code skills page, read 2026-12-25). The Host sees none of that, and nothing in `worker_spawn.rs` mentions a skill.
- A skill's `allowed-tools` pre-approves tools inside the CLI (same page); the Host cannot reduce it. 41.7, the first consumer of a skill body, therefore refuses a skill whose entry frontmatter carries `allowed-tools`, `hooks` or `shell`: a skill the Host provisions for a Worker must not carry a pre-approval the Host cannot see. The key list is what I read of the frontmatter reference; 41.7 completes it.
- The Worker's `HOME` is the Host's own (`worker_spawn.rs:1474`), so the Worker also reads whatever else is in it.

**What can be checked instead is provisioning, a weaker and different property:** the Host writes the verified skills from its store into a per-run directory it owns, the Worker is pointed at that directory as its home or skill root, and the other skill sources are absent. The spike (41.7) tries this with the fixture Worker and with the supported CLIs named at `worker_cli.rs:943`, answers whether each CLI can be made to read no ambient skill, plugin or MCP source, and writes the result. If it holds for both, OD-4 B becomes available to the operator as an evidence-based option; if not, Excellent stays unclaimed and the claim boundary says why. **The unconfirmed part is whether `claude` and `codex` honour any setting that disables ambient sources** (`strictPluginOnlyCustomization`, `--setting-sources`, bare mode and `disableSkillShellExecution` exist in Claude Code's documentation; their effect on skills was not tested here). The spike is deferrable without changing Good.


## 10. The kernel ledger (AD-1)

The ledger nets to zero because **no slice edits `maos-kernel-core`**, and with review finding 3 taken the three things that would have forced an edit are removed:

- **Refusal codes** travel as new `NotDispatchedReason` variants in `maos-domain`; the kernel adapter keeps `NotDispatched` (`mcp/mod.rs:455-462`) and no kernel `match` on the enum is exhaustive.
- **No new `Scope` variant.** `scope_to_intent` is exhaustive (`crates/maos-kernel-core/src/capability/mod.rs:59-99`); a `tool.call` scope would need arms there. E41 adds none.
- **Narrowing uses what exists**: `PolicyTable::mutate` (`pub`), `evaluate` and `verify_entitled`.

| Fact | Value | Source |
|---|---|---|
| Measured today | 23,026 tokei code lines | my run of `tokei crates/maos-kernel-core/src -t Rust`, 2026-12-25 (the reviewer ran none and marks it unverified) |
| Alarm, ceiling | 23,000, 24,000 | `xtask/kloc.toml:6`, ADR-069 |
| Pin | `src_lines = 29349`, one hash per file | `xtask/kernel-core-baseline.toml:3` |
| Forecast per slice | 0 | contract `kernel_ledger` |
| **Exit test** | **no E41 commit touches `crates/maos-kernel-core/` or `xtask/kernel-core-baseline.toml`** (a path check over the epic's commits), and `check-kernel-baseline` and `kloc-check` pass on the final tree | slice 41.8 |

The v1.0.0 exit test ("the baseline is byte-identical to its content at E41's first commit, and at most 23,026") is dropped: 41.5 waits on 38.8 and E38 is a kernel epic, so another epic's re-pin would turn it red. The test now asks the question about E41's own commits.

**Lines that could be deleted if a slice finds it needs a kernel line.** Honest candidates, none proposed: the inline test module of `mcp/mod.rs` (288 tokei lines of its 697; 409 are production; split at line 507), which AD-1 as written does not count (OD-8); and the `McpClientAdapter` write lane (`call_write` and helpers, `mcp/mod.rs:197-436`), the largest E41-adjacent production code, which is E42's to re-home if anything is. A plan checkpoint that finds a kernel line necessary stops, names the deletion in the same slice and asks. The one named possibility is the dry-run `precheck` of section 8.

## 11. Upgrade for an operator who uses unsigned skills and unadmitted servers today

What breaks at v1.2.0 (OD-2 D), and what the operator gets before it does:

| Case today | After E41 | What the operator does |
|---|---|---|
| A Spirit lists a skill from `~/.maos/skills` and has it admitted | The Spirit is refused at launch `skill_admission_unsigned` | `maosctl skills adopt <id>` drafts the manifest (files hashed, `required_capabilities` kind strings listed for the operator to turn into selectors), the operator reviews, `keygen` and `sign`, adds the pins entry the command prints, `approve --manifest-digest <64 hex>` |
| A skill with a capability kind outside the four | Refused `capability_not_enforceable` | Remove it; the report names it |
| `MAOS_MCP_LINEAR_URI` set and `maos run --live` | The Linear client is not built; Butler degrades as for a missing bearer, **and boot prints a summary line and the report shows a needs-you item** | `maosctl tools adopt linear --from-listing <file>` writes the manifest with the projected schemas from a `tools/list` answer the operator supplies; sign; set `tool_manifests_dir` |
| No pins file | Every skill and tool refused `publisher_unanchored` | Set `publisher_pins_file` (already needed for installed Spirits) |

`maos preflight --upgrade` (the E35 report, `upgrade_report.rs:282`) gains one finding per case, with the fix, run **before** the binary switch, and exits non-zero while any case would refuse. `adopt` writes nothing outside a directory the operator names and never signs. The operator-signed result is a self-attestation (OD-1 C): the report prints it as "signed on this Host", separately from third-party signatures. No stdio user exists on the Host path, so OD-3 A breaks nobody.


## 12. Threats covered and not covered

Adversaries: **U** an unsigned or unpinned supplier of a skill or server; **W** a local writer to a skill root, the tools directory, the skill store or the ledger, without the operator's key; **P** the holder of a pinned key who publishes something harmful; **K** a compromised pinned key; **N** a network attacker or a malicious remote server operator; **R** a party who offers an old signed manifest; **S** a Spirit or guest acting outside its manifest; **O** an operator who signs everything.

| Threat | Covered? | By what |
|---|---|---|
| U supplies a skill or server with no signature or an unpinned signer | **Yes** | `unsigned`, `publisher_unanchored`; unsigned is refused in the golden set, at boot and in the release journey |
| W edits a skill after approval | **Yes** | the Host copy, hashed at use; a root edit changes nothing the Host reads; a copy edit is `content_changed` |
| W swaps a symlink between check and read | **Yes** | one read of bytes that are then hashed and stored; `fstat` against `symlink_metadata` |
| W adds a script to a bundle directory | **Yes** | closed file set, `file_unlisted` |
| W edits the ledger (flip `revoked`, lower a floor) | **Yes, with a stated limit** | protection check, digest against the newest log row; **not** undoing exactly the newest change, nor rewriting the log too |
| W restores an older ledger with an older binary | **No, detected only if the log is intact** | the floor and revocations are erased; there is no outside witness (the limit of `maos-persistence`) |
| R offers an older signed version | **Yes** | floor and `version_reuse` |
| K: a pinned key is compromised | **Operator action** | pin removal at boot, `revoke` at once; **not covered**: freshness, since nothing tells the operator |
| P publishes a harmful skill under a pinned key | **No** | a signature says who and unchanged, not harmless |
| A manifest declares everything | **Bounded** | grammar, four kinds, intersection with the Spirit's declared scopes, `--accept-broad`; it cannot exceed the Spirit's own scopes |
| A server's tool is renamed or its schema changes after admission | **Honest drift only, within 300 s** | projected equality; drift suspends in memory; a missing tool is a refusal |
| A hostile server lists the declared set and does anything | **No** | stated; the Host sees the wire only |
| A change to a dropped schema keyword | **No** | named in section 7 |
| A remote server fetches code at run time | **Not applicable / disclosed** | the signature covers a declaration, not code; a stdio or container server is refused |
| A server description carries instructions for a model | **Yes** | descriptions are never used or forwarded |
| A listing that never ends or never comes | **Yes** | page, byte and deadline bounds, one check in flight, negative cache, a refused call |
| A call outside the manifest through the write lane | **Yes** | the decorator covers `prepare_write`; planted red |
| S calls an MCP tool outside the manifest | **Yes** | decorator, then the narrowed policy at the mint, then the kernel's exact scope |
| A Spirit using a skill reaches beyond it for the four kinds | **Yes, on every mint path** | the kernel's policy data, so the schedule watchdog's mint is bound too; older tokens refused |
| A Spirit using a skill reaches beyond it for any other kind | **No** | `provider.infer`, `fs`, `net`, `iac.send` and the rest stay as declared |
| A guest authors a skill under a narrowed set | **Yes** | the kernel refuses the `SkillAuthorSelf` mint; `SkillGateFix` closes the successor-session hole |
| A swap to a successor with a broader or unadmitted skill | **Yes** | the skills check (landed outside) and the kernel's "keep or narrow" preflight on the effective set |
| A skill in a CLI Worker | **No** | section 9 |
| O signs everything | **No, disclosed** | two figures and the key ids; the band says "signed by a pinned key" |
| `not_after` and the Host clock | **Partly** | the Host clock is not a trusted time source; setting it back extends validity |
| An old Host reads the new files | **Intended** | ignores the ledger, store and manifests; refuses a pins file with new kinds (`publisher_pins_invalid`) |

## 13. Controls and failure modes

Each control adds its row to `docs/controls/failure-modes.toml` in its own slice, with a marker, a test and a planted red (contract `controls`). All are `closed`. The new refusal families `skill_admission_`, `tool_admission_` are added with their ignore lists (`skill_admission_enforcement` exists as a literal today in `crates/maos-bin/src/main.rs`). The two swap and session fixes are `SkillGateFix`'s; E41 adds their red cases to the tests of 41.2 and 41.4 and reuses a control row if that fix adds one.

| Id | Slice | Planted red |
|---|---|---|
| `skill_admission` | 41.2 | treat a manifest with no signature file as admitted when the pins file is absent |
| `skill_content_binding` | 41.2 | read the discovery root at use, or hash only at admission |
| `manifest_version_floor` | 41.2 | compare versions as strings, or accept the same version with another digest |
| `skill_revocation` | 41.2 | record the revocation and still serve the skill from the accessor and the launch check (the policy recompute is wired by 41.4) |
| `skill_ledger_integrity` | 41.2 | flip `revoked` to `admitted` in the ledger file and read it without the digest check |
| `tool_server_admission` | 41.3 | build the client of a server with no manifest, or return a raw `McpClientImpl` |
| `tool_descriptor_drift` | 41.3 | compare names only, compare unprojected schemas, or accept a call when the listing times out |
| `tool_call_manifest_gate` | 41.3 | wrap `call` and leave `prepare_write` unwrapped |
| `capability_narrowing` | 41.4 | compare capability kinds instead of selectors, narrow every kind so `provider.infer` is lost, or skip the recompute on revocation |
| `wasm_guest_authority` | 41.4 | install the effective set after `scheduler.start`, or leave the watchdog's mint on the wide policy |
| `tool_call_import_gate` | 41.5 | gate the import on the Spirit manifest's table alone |
| `skill_inventory` | 41.6 | build the denominator from the ledger alone |

Golden-set reds in 41.0 and 41.1: a signature made for the segment-manifest purpose presented as a skill manifest; a skill manifest signature presented as an index signature; a tool manifest replayed as a skill manifest; one byte edited in a listed file; a duplicate key; 33 capabilities; a path with `..`.


## 14. Bounds and cost

No work is added to the audit append path. The costs are: SHA-256 over at most 1 MiB per skill at admission and at each use (microseconds to low milliseconds; **not measured here**); one signature verification per admission (and per boot per admitted entry); one `tools/list` per server per 300 s, bounded to 1 MiB; one table lookup per mint. The slices measure the first two on a bundle at its bound and report them; no Host-wide latency claim is made. An MCP call pays at most one descriptor check inside its own wall.


## 15. Slices and lanes

**Requirements.** The epic file carries none; they are written here (EARS), one owner each; slices cite them as `covers`.

- **E41-REQ-01 (41.0; AD-12, INV-8):** Before any E41 code exists, the golden set `skill-admission-v1`, its expected verdicts, the pin of E36's and E37's fixtures and the OKR-4 claim text shall be committed together and frozen, and a changed digest without a new version shall fail.
- **E41-REQ-02 (41.1; AD-2, AD-14):** A skill or tool manifest shall be a strict document with a detached signature whose message cannot verify under any other purpose, verified against keys pinned for its kind and id under a fixed Ed25519 list.
- **E41-REQ-03 (41.2; AD-14, INV-6):** A skill shall be admitted only when signed, pinned, approved by full digest and read from the Host's copy, shall be refused below its floor, at a reused version and after revocation, shall be re-hashed at use, and the ledger shall be checked against the log.
- **E41-REQ-04 (41.3; AD-14, AD-3):** An MCP server a Spirit can call shall have an admitted signed manifest, its listed tools shall be compared with the declared ones within bounds, and a call outside the manifest shall be refused before the wire on both the call and the write path.
- **E41-REQ-05 (41.4; AD-14):** A Spirit that lists skills shall run with the intersection of its declared scopes and its skills' capabilities for the four kinds, held in the kernel's policy data so every mint path and older token is bound, and a mediated tool call and a WASM guest import outside it shall be refused.
- **E41-REQ-06 (41.5; AD-14):** The WASM tool-call import shall accept only a tool of an admitted manifest with arguments that fit its declared schema.
- **E41-REQ-07 (41.6; AD-11, AD-15):** The Host shall report the denominator per class, the signed and refused, two signer figures and the narrowing counts, list each upgrade case with its fix, make a configured-but-unadmitted server visible, and refuse by default.
- **E41-REQ-08 (41.7; PRD OQ-11):** The architect shall learn, with a fixture Worker and the supported CLIs, whether host-provisioned skills in a per-run home are all a Worker can read.
- **E41-REQ-09 (41.8; AD-1, INV-9):** The release journey shall show the unsigned refusal, the two runtime refusals and the inventory on one Host, with no E41 commit in the kernel.

Table order is build order.

| Slice | What | After | Release path |
|---|---|---|---|
| 41.0 | Golden set, pins of the E36 and E37 fixtures, the claim text, frozen before code; no tool-call case | 37.0 | yes |
| 41.1 | Manifest codec, signature purpose, pin kinds, offline `keygen`, `sign`, `verify`; four capability kinds; fixed Ed25519 list | 41.0, 37.2 (merge order) | yes |
| 41.2 | Skill admission, Host copy, full-digest approval, floor, revocation, ledger integrity | 41.1 | yes |
| 41.3 | Tool admission, projected descriptor check, stdio refused, call gate, admitted-client type, `NotDispatched` codes, registry row | 41.1 | yes |
| 41.4 | Narrowing in the kernel's policy data; the mediated-tool and WASM-guest runtime tests | 41.2, 41.3 | yes |
| 41.5 | WASM tool-call import gate | 41.4, 38.8 | no, droppable |
| 41.6 | Inventory, upgrade report, `adopt`, `--from-listing`, needs-you | 41.2, 41.3, 38.2 | yes |
| 41.7 | Spike: Worker home provisioning (OQ-11); the ambient-authority frontmatter check | 41.2 | no, deferrable |
| 41.8 | Release journey, claims, path-scoped kernel exit | 41.4, 41.6 | yes |

The release path is 41.0, 41.1, 41.2, 41.3, 41.4, 41.6, 41.8: **seven slices, the PRD's size**. 41.5 and 41.7 are the two beyond it, with their reasons: 41.5 is the one leg that needs 38.8's import and is droppable without changing Good (the runtime test for a WASM guest lands in 41.4); 41.7 is a spike that answers PRD OQ-11 and can be dropped without changing Good. Both can be dropped; the release does not wait on either. No slice was split for its own sake: 41.2 is the largest and is held whole because admission, copy, floor, revocation and the integrity check share the ledger's one writer; its plan checkpoint may split revocation if the plan exceeds one agent's work.

**Order rules.** 41.0 commits first and its gate (`xtask check-fixture-frozen`) is part of every later slice's verify line. 41.2 and 41.3 proceed beside each other after 41.1 (disjoint crates: `maos-skill` and `maos-mcp`; `maos-bin` takes dispatch only). 41.8 waits on neither 41.5 nor 41.7.

**Epic dependencies.** 37.0 (the fixture 41.0 pins), 37.2 (merge order only: both edit `signature.rs`; E41 uses a fixed list and reads no 37.2 policy), 38.2 (41.6 only: `foreign_tools` feeds the inventory; nothing in 41.3 consumes it) and 38.8 (41.5 only). E35's publisher pin is consumed through the epic's declared edges. **Kernel.** Forecast 0 for every slice.

## 16. Not verified and unconfirmed

* Whether the operator dry run `precheck` can be made to agree with the real swap on a narrowed Spirit without a kernel line (41.4 plan; stop rule).
* Whether the pid's policy entry is present and mutable between admission and start for every admission route (`load_admit_start`, `load_admit_start_unarchived`, fleet and shell routes); I read the main route (41.4 plan).
* The behaviour of the supported Worker CLIs under settings that disable ambient skill, plugin and MCP sources (41.7).
* The mapping of E38's flat tool name to a server plus tool; E38 is not built (41.5 plan).
* The exact API of E37 37.2; E41 needs only merge order with it.
* The stability of the eight servers' real `tools/list` answers once projected. The reviewer's statement that real schemas carry `$schema`, `format`, `default` or `anyOf` is an inference, and so is mine that the projection suffices; no server was contacted. 41.3 tests it against one recorded listing per server that the operator supplies.
* Whether the operator door can carry a full digest argument without a wire change; whether the existing log query API returns the newest `SkillAdmission` row at boot (41.2 plan).
* The rules of `docs/errors/error-catalog.json` for new codes.
* The Python Ed25519 routine in `tools/verify-evidence/verify.py` used as the second implementation of the golden vectors; its name was not read.
* Only part of the Claude Code frontmatter reference was read (the `ambient_authority` list, now 41.7's); the TUF specification was read only on its rollback and freeze checks; `yank.rs` was read at its head only.
* Hash and signature costs (section 14) are an inference, measured by 41.2.
* `wasm_skill_authoring_20_8::signed` needs a delegated cgroup that this machine may not give (`docs/testing/proof-contract.md:303-312`); E41's WASM test does not use it.
* No build, test, benchmark or server exchange was run for this design.

## 17. The five faults of the E37 review, walked against this design

| Fault | Where it could be here | What the design does |
|---|---|---|
| A state that reads good when it is not | A 100% over an empty or partial set; a skill "admitted" whose file changed; a ledger flipped by a local writer; a self-signed figure read as provenance; a skill that declares what the Spirit already has read as scoped; Good read as a count of scoped Spirits | The denominator is per class, comes from outside the admission code and is printed; admitted means queue state, ledger digest and copy agree, and the ledger agrees with the log; two signer figures; declared and effective counts, not a boolean; Good is "shown by two runtime tests" and the narrowed-Spirit count is printed beside it |
| A claim resting on unsigned numbers | A server's `tools/list`, descriptions and annotations; the manifest's own `bytes`, `publisher` and `not_after`; a version from a file name; an approval digest prefix | The listing is projected and compared with the declared, never trusted, and a hostile server is named as not covered; `bytes` is checked against the file read; `publisher` is a label; `not_after` is Host-clock bound; the floor comes from the ledger; the full digest is required |
| A control that is off by default | A switch for warn or observe; absent pins; narrowing only for Spirits that list skills; a quiet degrade after upgrade | No switch exists; absent pins and absent `tool_manifests_dir` refuse; the narrowing claim is scoped to Spirits that list skills and to four kinds, and says so; the degrade is loud (boot line, needs-you); each control has a planted red |
| A hung peer not bounded | `tools/list` on a slow or endless server; a skill root with a huge file, a FIFO or a symlink; a stuck check holding callers; a call-path thread writing the ledger | Page, byte and deadline bounds; one check in flight; negative cache; callers wait inside their own wall; file bounds and typed opens; suspension in memory so no lane thread takes the admission mutex |
| Too many slices | Nine against seven | The release path is seven; the two beyond are droppable and off it, with reasons in section 15 |

## 18. The independent review (FableSkills) and what changed

| # | Finding | Taken | Where |
|---|---|---|---|
| 1 | No real server passes both schema rules | **Yes**, verified by reading the rules: the subset refusal and raw `Value` equality are in v1.0.0 as written. The realism of `$schema`, `format`, `default` and `anyOf` is an inference on both sides. Projection onto the ten keywords minus `description`; arguments validated against the declared schema only; undetected drift named | 2, 7; contract `schema_subset`, `tool_descriptor_check` |
| 2 | The table misses mints; narrow the kernel's policy data | **Yes**, verified: the watchdog mints inside the kernel (`schedule_watchdog.rs:462-486`); `verify_entitled` refuses older tokens (`capability/mod.rs:417-433`); `mutate` is `pub`; `deps.security` is at the chokepoint. What the hot swap then compares: section 8. **One addition of mine:** narrow the four kinds only, or a Spirit that lists a skill loses `provider.infer`; and the dry-run `precheck` disagreement, a stop rule | 2, 8; contract `narrowing` |
| 3 | The ledger nets to zero only if three things are fixed; the exit test has the wrong shape | **Yes**: `NotDispatchedReason` variants, no new `Scope`, a path-scoped exit test | 10; contract `kernel_ledger`, `tool_descriptor_check` |
| 4 | Hot swap skips the skills gate | **Landed outside** (`SkillGateFix`); `swap` is in `recompute_on`; the red case is kept in 41.2 | 6, 8, 13 |
| 5 | The session hole at `spirit_session.rs:1340-1344` | **Landed outside**; the red case is kept in 41.4; the narrowed kernel policy covers the first incarnation anyway | 1, 8 |
| 6 | The kind-only compare and id-and-version approval grant nothing; the array of eight is complete; `shell_host.rs:375` is a hold | **Yes, conceded**: both rows of section 1 now say they grant nothing today and become a hole only with a consumer; the array stays because it is complete and `ALL` is for the ninth; the shell mint is `SkillGateFix`'s | 1, 4 |
| 7 | A ninth MCP server (`spirit-registry`) bypasses the gate | **Partly.** The client exists and is outside `live_mcp_client`, **but a Spirit cannot reach it**: the Researcher answers `UnknownServer` for other names (`main.rs:1565-1572`) and Butler names four. So the gate is not extended; the claim is reworded to "every MCP server a Spirit can call" and the registry is a classified row. The admitted-client type is taken in full | 1, 2, 4, 7 |
| 8 | The skill half protects something nothing consumes | **Yes**: denominators per class, narrowed-Spirit count, Good worded as two runtime tests, declared and effective counts | 4, 8; contract `inventory`, `measurement` |
| 9 | The MCP upgrade break is quiet and the fix is hand work | **Yes**: `tools adopt --from-listing`, needs-you item, boot summary line; OD-3 A breaks nobody | 7, 11; OD-2 D |
| 10 | A local writer can undo a revocation | **Yes**: protection check, digest against the log, control row and red; limits stated | 6, 12, 13 |
| 11 | Drift suspension is server-driven and written from the call path; a 12-hex digest | **Yes**: in-memory suspension and a log row; "honest drift only"; full digest | 2, 6, 7, 12 |
| 12 | Dependencies and ids | **Yes**: 37.2 is merge order and the list is fixed Ed25519; the 38.2 edge moves to 41.6; no `tool.call` case in 41.0 and `foreign_tools` counted unsigned until 41.5; ids are `41.N` | 2, 8, 15 |
