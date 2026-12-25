---
title: "Epic 41 Signed, capability-scoped skills and tools — technical design"
template: arch-epic
version: 1.0.0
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

Winston's design for [the epic](../epic-41-signed-capability-scoped-skills-and-tools.md), cut into slices with Sofia's discipline. [contract.yaml](contract.yaml) holds the shapes; the slices are in [tickets.toml](../tickets/tickets.toml). The binding parents are spine AD-14 (own signed manifest, narrowing at the mint seam), AD-2 (one signature object), AD-1 (the kernel ledger) and AD-15 (absent means closed), with AD-6, AD-11 and AD-12. **Nothing is built and the operator has decided nothing yet**: section 3 lists nine decisions with the options, the evidence and my recommendation; everything else is an engineering decision inside the spine with its reason (section 2).

Code was read in the main tree `/home/lunarpulse/dev_ws` (HEAD 0ebb5961) and, for the signature object, in the read-only worktree `/mnt/build/wt/36.6` (HEAD 5af52a76), on 2026-12-25; paths with no prefix are the main tree, `36.6:` is the worktree. The task-store worktree `/mnt/build/wt/e43` was not needed. Every outside fact carries its link and the date it was read. Section 16 lists what could not be confirmed. No build, test, benchmark or exchange with an MCP server was run.

**How this design answers the review that shaped E37.** `FableAnchor` found five kinds of fault in a first design: a state that reads good when it is not, a claim resting on unsigned numbers, a control that is off by default, a hung peer that is not bounded, and too many slices. Section 17 walks each one against this design before a reviewer has to.

## 1. What the code does today

| Concern | What the code does | Consequence for the design |
|---|---|---|
| A skill is a markdown file with TOML frontmatter | `maos.skill.v1`: `id`, `version`, `name`, `description`, `required_capabilities: BTreeSet<CapabilityId>`; the body is opaque (`crates/maos-skill/src/schema.rs:55-79`, `:111-172`, validation `:175-191`). `CapabilityId` is a bare string (`crates/maos-spirit-abi/src/compliance.rs:243`). | A capability today has no selector: it names a kind. |
| Discovery reads three roots, follows symlinks, reads without a bound | `default_search_path` is `~/.maos/skills/`, `_bmad/skills/` (relative to the working directory) and `/usr/share/maos/skills/` (`crates/maos-skill/src/discovery.rs:40-49`); `is_file()` follows a symlink (`:145`, `:150`) and `read_to_string` has no size bound (`:162`, `:207`). A directory bundle contributes `SKILL.md` only (`:147-152`). The Anthropic adapter ignores every other frontmatter field and sets `required_capabilities` empty (`crates/maos-skill/src/anthropic_adapter.rs:20-23`, `:37`, `:106`). | A bundle's scripts and supporting files are neither listed nor hashed today. A symlink to a very large file is read whole at daemon boot (`crates/maos-bin/src/main.rs:5715-5716`). |
| Admission binds an id and a version, not content | A package-shipped entry has no payload: `seal()` hashes `(id, version, entry_path)` (`crates/maos-skill/src/store.rs:81-91`); `enqueue_skill` passes `None` for the payload (`crates/maos-skill/src/admission.rs:346-364`); the journal row records `payload_sha256` of that triple (`:480-483`). Only an authored skill keeps its document (`store.rs:26-37`) and a later author submission must have a higher version (`admission.rs:185-204`). | An operator who approves `reviewer@1.0.0` approves whatever file is at that path when it is next read. **A skill that changes after approval is still admitted.** |
| `[skills] uses` is checked at Spirit admission, by kind | `check_declared_skills` finds each used id among the discovered files, requires a queue entry with the same id and version in state `Admitted`, then refuses `skill_escalation` when a `required_capabilities` entry matches no declared scope **by `scope_action_key`** (`crates/maos-bin/src/admission.rs:1504-1553`, the comparison `:1546-1550`; the key is a kind string such as `mcp.call`, `crates/maos-domain/src/ports/policy_decision.rs:35-58`). | A skill declaring `mcp.call` passes for a Spirit holding `McpCall(linear, delete_issue)`. The check does not compare the selector: a state that reads as bounded when it is not. |
| No consumer reads a skill body | `grep` for `skill.body` and `skill_body` in `maos-bin`, `maos-cli` and the kernel finds none; `skill_bundle` is a placeholder (`crates/maos-manifest/src/manifest.rs:5043`, set to `vec![]` at `crates/maos-kernel-core/src/lifecycle/cli_wrapper/admission.rs:398`). No `manifest.toml` in the repository outside the archives has a `[skills]` table (grep, 2026-12-25). | Today the Host mediates skills only as an admission gate. A skill reaches a Spirit by the Spirit reading the file itself. The use-time control has no caller until E41 adds one (slice 2 builds the accessor, slice 7 the first consumer). |
| Authored skills | A WASM guest's `skills.author` and `skills.propose` reach `LiveSkillAuthorPort`, which mints `SkillAuthorSelf` (300 s) through the governed seam (`crates/maos-bin/src/skill_authoring.rs:106-125`) and writes a `Pending` queue entry; approval materialises the file (`crates/maos-skill/src/admission.rs:441-466`). The import list of world `spirit` is `recall`, `context`, `skills` (`wit/spirit.wit:425-427`). | An authored skill can only become usable through the operator (FR39); E41 adds the signature to that act (OD-5). |
| MCP: eight fixed remote servers | `McpServer` is `Calendar, Slack, Linear, Figma, Web, Arxiv, Github, CitationGraph` (`crates/maos-domain/src/ports/secret_store.rs:34-43`). Butler serves four (`crates/maos-bin/src/butler_lanes.rs:563-572`), the Researcher four (`crates/maos-bin/src/main.rs:1558-1580`). Each is a Streamable HTTP client built in one place, `live_mcp_client`, from an environment URI and a bearer; a missing bearer leaves the server unconfigured with a warning, not a crash (`crates/maos-bin/src/mcp_live.rs:47-76`). | The eight are the whole mediated set. A ninth is a code change, and `Judge::mcp_endpoints` lists them from a hand-written array (`crates/maos-bin/src/outbound_io.rs:374-386`) that a ninth variant would not extend. |
| MCP mediation checks a name pair, not a server's identity | The kernel adapter requires the token's scope to be `McpCall{server, tool}` with the same strings (`crates/maos-kernel-core/src/mcp/mod.rs:132-171`); the mint is `issue_governed_mcp_capability` (60 s, `crates/maos-bin/src/worker_spawn.rs:1151-1182`). The Spirit manifest's `[mcp].servers[].allowed_tools` become `McpCall` scopes (`crates/maos-manifest/src/manifest.rs:947-953`). | A tool name in a manifest is a promise by the Spirit's author. Nothing says what the server is, which tools it really has, or what arguments it takes. |
| The Host never reads a server's tool list | `tools/list` appears only as a protocol probe (`crates/maos-mcp/src/transport/streamable_http.rs:701-728`); the client trait has `call` and `prepare_write` (`crates/maos-mcp/src/lib.rs:37-58`). The Butler and Researcher drivers name their tools in code. | A server can rename a tool, add a parameter or change what a tool does and the Host would not see it. |
| A write goes through a second path | `prepare_write` and the adapter's `call_write` carry the Linear note (`crates/maos-kernel-core/src/mcp/mod.rs:318-436`, trait `crates/maos-mcp/src/lib.rs:49-58`). | A guard that wraps `call` only leaves the write lane open. |
| The stdio transport is unconfined and unused | `StdioTransport` runs `Command::new(command).args(args)` with the Host's environment and inherited stderr, in its own process group (`crates/maos-mcp/src/transport/stdio.rs:56-70`); its own doc names `npx` wrappers (`:11-12`). Production wiring has no stdio server: the only stdio use is the fixture smoke (`crates/maos-bin/src/main.rs:10243-10333`). | A signed stdio server binary is a confinement question, not a signature question. E38 took the same position for ACP agents: "no confinement exists for it" (E38 design D1). |
| The mint seam is the main chokepoint, not the only one | `issue_enterprise_governed_capability` (`crates/maos-bin/src/worker_spawn.rs:947`, body `:1035-1108`) serves MCP, recall, authoring and the session. Two other callers mint directly: `crates/maos-bin/src/shell_host.rs:375` (`ProviderInfer`) and `crates/maos-bin/src/verify_exercises.rs:1062`. The existing gate counts direct calls in the composition-root pair only (`xtask/src/check_enterprise_identity.rs:468-479`). | Narrowing at the seam binds the scopes that pass through it. `provider.infer` does not (section 8). |
| Per-session narrowing already exists, and has a hole | `Authority` holds the declared scopes and an `enforced` flag; `admitted` is not enforced, `successor` is (`crates/maos-bin/src/spirit_session.rs:1295-1331`). `recall_denial` refuses `Recall` and `Fetch` and returns `None` for every other request, so `SkillAuthor`, `SkillPropose` and `Context` pass (`:1335-1344`, called at `:2233`). Task scopes of a frame are checked against it (`:2826-2832`). | The WASM guest is narrowed in the session. The skills imports are not. |
| Signature object | `Algorithm` has one member; `KeyUse` is `Checkpoint, Receipt, Manifest`; `Purpose` has `Note, Receipt, Index, Manifest`, each with a domain prefix except `Manifest`, which is the raw 32 bytes (`36.6:crates/maos-audit/src/signature.rs:41-62`, `:86-111`, `:113-186`). `SignatureList::verify_one` takes the key list and the accepted algorithms from the caller (`:520-565`); the evidence key refuses a manifest purpose (`:423-424`). | E41 adds two purposes with their own prefix and verifies against keys it builds from the pins; it needs no new primitive. |
| The publisher pin | A protected JSON file lists `(kind, name) -> keys`; `kind` is `spirit` only and any other value is refused (`crates/maos-bin/src/publisher_trust.rs:146-198`, kind at `:154-157`); the port has `PinKind::Spirit` only, "E38 and E41 add kinds additively" (`crates/maos-domain/src/publisher_trust.rs:8-21`). The file is read once per boot (`publisher_trust.rs:5-6`). Absent file means every installed Spirit is refused (`docs/controls/failure-modes.toml:153-176` (switch at `:158`), operator ruling E35-Q1: no warning release). | E41 adds `skill` and `tool`. A pin removed from the file takes effect at the next boot. |
| A durable anti-rollback floor exists, with a stated limit | `maos-persistence` keeps a manifest floor and says: "There is no external anti-rollback witness: restoring an older binary together with all local state can erase the floor" (`crates/maos-persistence/src/lib.rs:17-27`). | The version floor of section 6 has the same limit and states it. |
| Installed WASM components are launched from a held, verified file | `HeldWasmComponent` and `bind_registry_launch` (`crates/maos-bin/src/spirit_session.rs:26`, `:831-936`, `:1091`); the signed package covers manifest and artifact bytes (`crates/maos-registry/src/admission.rs:546-575`). | A WASM Spirit package is already signed, pinned and declares its capabilities in its Spirit manifest. E41's WASM work is not a second signature on the same thing (section 8). |
| The upgrade report already enumerates MCP | `maos preflight --upgrade` judges every configured MCP endpoint (`crates/maos-bin/src/upgrade_report.rs:426-440`); `upgrade_report` is a control row with its tests (`docs/controls/failure-modes.toml:224-262`). | E41 adds skill and tool findings there. |
| Claude Code skills (outside) | Skills load from `~/.claude/skills`, the project `.claude/skills`, plugins, the claude.ai account (synced) and MCP servers; the folder is watched and an edit applies in the running session; a skill body can hold `!` command lines that run before Claude sees it; frontmatter `allowed-tools` pre-approves tools; MCP-supplied skills ignore `allowed-tools`, `hooks` and `shell` (https://code.claude.com/docs/en/skills, read 2026-12-25). Agent Skills lists `allowed-tools` as experimental and keeps `version` in free-form `metadata` (https://agentskills.io/specification, read 2026-12-25). | A skill inside a CLI Worker is read and changed by the Worker's own program. Section 9. |
| Worker home | The Worker's environment is cleared and `HOME` is restored from the Host's own; the clean-home control refuses one credential filename (`crates/maos-bin/src/worker_spawn.rs:1460-1500`; the code says it is "a FILENAME control"). Supported Worker CLIs are named in `crates/maos-bin/src/worker_cli.rs:943`. | The Host does not choose what a Worker's home contains today. |
| Kernel size | 23,026 tokei code lines in `crates/maos-kernel-core/src` (my run, 2026-12-25); the row is 24,000 with alarm 23,000 (`xtask/kloc.toml:6`); the pin is `src_lines = 29349` and a hash per file (`xtask/kernel-core-baseline.toml:3`, `xtask/src/check_kernel_baseline.rs:4-24`). | Headroom 974. Section 10. |

## 2. Decisions made here

The architect's decisions inside the spine; each can change without a spine amendment. None is an operator ruling.

| Decision | Reason |
|---|---|
| **One document schema, `maos.skill-manifest.v1`, with `kind` in `{skill, tool_server}`**, and a third kind `revocation` (contract `manifest`, `revocation_statement`). Pin kinds `skill` and `tool`. | AD-14 asks for "own schema id"; two schemas would need two codecs and two golden sets for one grammar. The `kind` sits inside the signed bytes, so a tool manifest cannot be replayed as a skill manifest. |
| **The signature is a detached list file over the manifest as shipped**: signed bytes `maos.skill-manifest.v1 LF || SHA-256(file)`. | AD-2 says "canonical bytes with the signature list removed"; E36's own index does the shipped-bytes form (`36.6:signature.rs:169-174`). It needs no canonicalisation crate (none is in `Cargo.lock`) and no re-serialisation to disagree about. A new purpose with its own prefix keeps a manifest signature from verifying as a segment manifest, index, note or receipt. |
| **`KeyUse::Skill` exists in-process only**; `KeyUse::parse` does not return it. | E36's trust file and `verify.py` stay as they are; the fixture of E36 and E37 is not touched. |
| **The ledger, not the queue, says "admitted".** A new file `skill-admission.json` holds entries, floors and revocations; `maos.skill-queue.v2` is unchanged. | The queue's entry id is a hash of `(id, version, path)` for a package skill; changing `seal()` would re-key every existing approval and make an older binary reject the file. A new file is ignored by an older binary. |
| **The Host reads a skill from its own copy at use, and re-hashes.** The roots are inboxes. | "Content that changes between verification and use" is closed by never using the verified source again, and by re-hashing the copy: the copy's own tamper is caught too. |
| **Approval names the digest.** `approve` requires `--manifest-digest <first 12 hex or more>`; a mismatch refuses `skill_admission_digest_not_confirmed`. | A show-then-approve window is the same TOCTOU as hash-then-use. |
| **A manifest may declare only what the Host enforces.** Six capability kinds (contract `capability_grammar`); every other Scope kind is refused `capability_not_enforceable`. | A signed declaration of an authority nothing enforces gives the reading "scoped" with no scope. `fs.*`, `net.https` and `proc.exec` are enforced by sandbox tier and egress policy, not by a seam a manifest reaches. |
| **Narrowing is fixed at launch**: effective set = (declared scopes) ∩ (union of the Spirit's skills' capabilities) + baseline; recomputed and tokens revoked on revocation. | The Host never sees a skill "run" for a native or WASM Spirit (section 8); the honest window is the Spirit's life. Per-call narrowing is real only for MCP, where the call is the window (server manifest per call). |
| **Descriptor drift is `Value` equality of `inputSchema`**; descriptions and annotations are ignored and never forwarded. | The MCP spec says annotations are untrusted unless they come from trusted servers (https://modelcontextprotocol.io/specification/2025-06-18/server/tools, read 2026-12-25); the Host passes no server text to a model, so equality of the schema is what decides what the Host will send. |
| **No JSON Schema crate.** The manifest allows a ten-keyword subset and refuses a manifest that uses any other. | `jsonschema` 0.67.0 is MIT with 20 normal dependencies and no OSV advisory today, and is not in the lock (crates.io and api.osv.dev, 2026-12-25): a new tree for a check that a subset covers. OD-9. |
| **No off switch.** No Host key turns checking off, to warn, or to observe. One key is added, `tool_manifests_dir`, and absent it is closed. | AD-15 allows one exception (`budget_refusal`); the operator ruled E35-Q1 "no warning release" for the same kind of gate. |
| **stdio MCP servers are refused.** | There is no confinement and no production use (section 1). OD-3. |

## 3. Operator decisions

Nothing below is decided. Each row waits for the operator; "what waits" names the slices.

| Id | Question | Options | Evidence | Recommendation | What waits |
|---|---|---|---|---|---|
| **OD-1** | Is a manifest signed by the operator's own key a signature OKR-4 counts? | **A** third-party publishers only. **B** operator keys count; every reading prints the distinct signer key ids. **C** both, classed by a field in the pins file. | Three of the eight servers are third-party SaaS (Slack, Linear, Figma) that publish no MAOS manifest, so under A the figure is 0% for them forever. The pins file refuses unknown fields (`publisher_trust.rs:58-78`), so C changes E35's file; the Host cannot tell whose key a key is. A self-signed 100% proves integrity between signing and use, rollback protection and operator review, not provenance. | **B.** Say so in the band text: "signed by a pinned key", with the key ids printed. | E41.1 (the key use), E41.6 (the report) |
| **OD-2** | When does an unsigned skill in use, or an unadmitted configured MCP server, stop working? | **A** at v1.2.0, no warning release, with `maos preflight --upgrade` listing each case and `maosctl skills adopt` drafting the manifests. **B** one warning release (the SQ-4 shape). **C** closed for skills, warning for MCP. | The operator ruled "no warning release" for the publisher pin (E35-Q1; `docs/controls/failure-modes.toml:158`). AD-15 allows the SQ-4 exception for the budget switch only. No first-party manifest uses `[skills]`; the MCP failure path already degrades to "unconfigured" with a warning (`mcp_live.rs:62-76`). A warn default is an off default for the release that claims OKR-4 Passable. | **A.** | E41.2, E41.3, E41.6 |
| **OD-3** | stdio MCP servers | **A** refused (`tool_admission_transport_unconfined`) until a confined launch exists. **B** admitted only inside E38's container launch, in a later epic. **C** admitted unconfined with an operator acceptance. | No production wiring (section 1). The MCP spec's own text: a local server is a binary "downloaded and executed on the same machine", with `npx malicious-package && curl ... id_rsa` as the example, and asks for sandboxing (https://modelcontextprotocol.io/specification/2025-06-18/basic/security_best_practices, read 2026-12-25). A signed `npx` launcher fetches code at run time and the signature does not cover it. | **A.** B is the later door. | E41.3 |
| **OD-4** | PRD OQ-11 and the Excellent band | **A** no per-skill narrowing inside a Worker is claimed; claim Good; re-word Excellent as host-provisioned skills in a per-run home, claimed only after E41.7. **B** claim Excellent on a provisioning control alone. **C** require per-skill narrowing in a Worker. | The Host cannot observe a Worker's skill activation: the CLI loads, reloads and runs skills itself (section 1, Claude Code row). C is impossible. B claims a property nobody has shown for both CLIs. | **A.** | E41.7 and the OKR-4 band text (PRD OQ-4) |
| **OD-5** | Skills a Spirit authors at runtime | **A** the operator signs at approval (`approve --sign-with <key>`) and names the capabilities. **B** an authored skill is never delivered or used. **C** unsigned authored skills are allowed with an empty capability list. | FR39: nothing is auto-admitted (`crates/maos-skill/src/lib.rs:23`). `required_capabilities` of an authored skill is kind-only strings with no selectors, so the Host cannot derive a manifest from it. C creates a class of admitted-unsigned skills inside a claim of 100%. | **A.** | E41.2 |
| **OD-6** | Revocation sources | **A** pins removal at boot, an operator revoke command that acts at once, and an operator-imported publisher-signed statement. **B** A plus the registry yank feed (E40). **C** pins removal only. | The registry yank machinery is for Spirit packages and needs a registry (`crates/maos-registry/src/yank.rs:1-40`); a local skill has none. A statement the operator imports is offline-capable. Freshness is then the operator's, which section 12 states. | **A**; B is E40's. | E41.2 |
| **OD-7** | Descriptor check policy | **A** every 300 s per server, an unverifiable server refused, drift suspends the server. **B** at connect only. **C** every call. | B leaves a rug-pull window of the whole process life; C doubles every call and holds a peer in the hot path. `list_changed` is a SHOULD and optional in the protocol (MCP tools page, read 2026-12-25), so it cannot be the trigger. | **A**, 300 s a planning constant with no Host key. | E41.3 |
| **OD-8** | Does relocating inline unit tests from `maos-kernel-core/src` count as AD-1 deletion? | **A** yes. **B** no, and none is needed. | AD-1 counts "re-homing kernel production code out of the crate or removing it", not compaction (spine AD-1). `mcp/mod.rs` alone holds 288 test tokei lines (section 10). Forecast is 0, so no ruling is needed unless a slice finds it needs a kernel line. | **B.** Ask only if a plan checkpoint stops on a kernel line. | nothing |
| **OD-9** | New dependency: a JSON Schema validator | **A** adopt none (subset checker). **B** `jsonschema` 0.67.0. | MIT; 20 normal dependencies; no OSV advisory for the package on 2026-12-25; not in `Cargo.lock`; the plan would add it to `maos-mcp`, which the air-gap shape does not link. | **A.** | E41.3 |

No other new dependency is planned. Ed25519 comes through `maos-audit` (`ed25519-dalek` 3.0.0, `Cargo.lock:1291`), SHA-256 through `sha2` 0.10.9 (`:4769`, already a `maos-skill` dependency, `crates/maos-skill/Cargo.toml`), versions through `semver` 1.0.28 (`:4619`). ML-DSA-44 is E37's dependency decision and arrives only through `accept_algorithms`.

## 4. Which skills and tools the Host mediates, and which it does not

A claim covers only what is enumerated. The enumeration comes from sources outside the new admission code, so that something wired and not admitted shows up as unsigned.

| Item | Mediated today? | In the denominator of OKR-4? | Why |
|---|---|---|---|
| A skill listed in an admitted Spirit's `[skills] uses` | Admission gate only (section 1) | **Yes** | After E41 it is read from the Host's copy. |
| A skill in the ledger in state `admitted` and used by nobody | Listed, delivered to nobody | **Yes** | It was admitted; it must be signed. |
| A skill file in a root, not approved | Discovered, `Pending` | No; printed under `refused` with its code | Not admitted. |
| The eight MCP servers with a non-empty URI | Yes, through `live_mcp_client` and the kernel adapter | **Yes** | The mediated set. |
| A server named in a Spirit's `[mcp]` table with no client behind it | No call path exists | No; printed `declared_unreachable` | A scope with nothing behind it. |
| A tool a WASM guest may call through E38's `tool-call` import (names in `foreign_tools`) | After 38.8 | **Yes**, after 38.8 | E38 admits it by catalogue and manifest; E41 requires a signed tool manifest. |
| Skills, plugins, commands and MCP servers a CLI Worker loads itself | **No** | No; printed `not_mediated` | The CLI reads them from its own home and project (section 9). |
| A foreign ACP agent's own tools | **No**: "the agent runs its own tools; nothing the Host does depends on a `tool_call` update" (E38 contract) | No | Observation only. |
| What a remote MCP server does after a call | **No** | No | The Host sees the wire only. |
| Native first-party drivers (Butler, Researcher code) | Code, not skills | No | Covered by the release signature. |

**The denominator is printed in every reading** (`maosctl skills audit --json`), with the signer key ids and, per Spirit, whether narrowing is effective (section 8). A reading that shows 100% of an empty set is visible as an empty set. The eight servers move from a hand-written array to `McpServer::ALL` beside an exhaustive `match`, so a ninth variant does not compile until it is classified; its planted red is a ninth variant.

## 5. Seam S1: the manifest document and its signature

**Document.** One JSON object, at most 64 KiB, unknown fields and duplicate keys refused (contract `manifest`). A skill lists its files with `sha256` and `bytes` and names its entry; a tool server names an endpoint origin and its tools with their input schemas and effects. `capabilities` of a skill is the enforceable grammar of section 8 and at most 32 entries (the existing manifest section for skills holds 1 to 32 names, `crates/maos-manifest/src/manifest.rs:4552`).

**Signature.** A sibling `<id>.manifest.sig.json`: `{schema: "maos.manifest-signatures.v1", signatures: [...]}`, the `SignatureList` of AD-2. The signed message is `maos.skill-manifest.v1 LF || SHA-256(manifest bytes)`. Verification builds one `PinnedKey` per key the pins file lists for `(kind, id)`, matches the entry's `key_id` (E35 contract `publisher_trust.ad2_lookup`), applies `accept_algorithms`, and needs one valid entry. The checks, in order, with the code each refusal returns:

1. size and shape (`manifest_invalid`);
2. the file is present and parses as a signature list with at least one entry (`unsigned`);
3. a pins entry exists for `(kind, id)` (`publisher_unanchored`) and the signing key is in it (`publisher_mismatch`);
4. the algorithm is accepted (`algorithm_not_accepted`) and the signature verifies (`signature_invalid`);
5. `not_after` has not passed by the Host clock (`expired`);
6. for a skill: every file is read once, hashed, equal to the manifest (`content_mismatch`), and the bundle holds nothing else (`file_unlisted`); the entry frontmatter holds none of `allowed-tools`, `hooks`, `shell` (`ambient_authority`);
7. capabilities pass the grammar (`capability_unbounded`, `capability_not_enforceable`); `requires_tools` are admitted tools (`requires_tool_unadmitted`).

The codes are prefixed `skill_admission_` or `tool_admission_` by kind (contract `codes`).

**Offline commands** (any build, no socket): `maosctl skills keygen` writes a 32-byte seed at mode 0600 and prints the pins entry; `sign` writes the signature file; `verify` runs the same function as boot against a pins file given on the command line.

**Why a manifest that declares everything does not help an attacker.** Four bounds: the grammar has no wildcard and at most 32 entries; the six kinds are exactly what the Host enforces; the effective authority is the *intersection* with the Spirit's own declared scopes, so a maximal manifest grants nothing a Spirit did not already declare; and a manifest whose capabilities equal the Spirit's declared set reads `narrowing_effective: false` in the report, not as scoped. `skill.author.self` and any write-effect `mcp.call` also need the operator's `--accept-broad` at approval, and the show command prints them first.

## 6. Seam S2: skill admission, use, update, downgrade, revocation

**Admit** (operator, through the door when the daemon runs, offline otherwise, under the queue's serialisation mutex):

1. `maosctl skills show <id>` verifies and prints the manifest digest, the signing key id, the capabilities (broad ones first), the files and the state of every check. Nothing is written.
2. `maosctl skills approve <entry> --manifest-digest <hex>` repeats the verification from a fresh read, compares the digest the operator saw, writes the journal row first (`GovernanceEventKind::SkillAdmission`, then the existing `ApprovalDecision` row), writes the Host copy under `skill-store/<digest>/` from the very bytes it hashed, and last writes the ledger entry. Journal before copy before ledger; at boot a copy without a ledger entry is swept, a ledger entry without a copy refuses use `store_missing` and is reported.
3. The queue entry moves to `Admitted` as today (FR39 audit). **Admitted means both**: queue `Admitted` and a ledger entry whose digest equals the copy's.

**Use.** `maos_skill::verified::load(id, digest)` reads the copy, re-hashes every file and the manifest, and returns bytes or `content_changed`. `check_declared_skills` resolves `uses` from the ledger and the copy, never from the roots (`admission.rs:1504-1553` changes its source of truth). Until a consumer calls the accessor, the use-time control protects the accessor only; section 9 builds the first consumer for Workers.

**Update.** A new version is a new manifest with a higher version, verified, shown and approved by digest; it supersedes the old entry at the next launch of each Spirit (a running Spirit keeps the set it launched with: `uses` resolves to a digest at launch).

**Downgrade and reuse.** The ledger keeps a floor per `(kind, id)`: the highest version ever admitted. A manifest below it is refused `downgrade`; the same id and version with a different digest is refused `version_reuse`; `maosctl skills approve --allow-downgrade` writes a row, lowers the floor to that version and is the only way. This is the rollback defence of TUF's client workflow, which refuses a version number below the trusted one (https://theupdateframework.github.io/specification/latest/, "Check for a rollback attack", read 2026-12-25; I read only its rollback and freeze lines) without TUF's timestamp role. **The limit is the one `maos-persistence` states for its own floor**: an older ledger restored beside an older binary erases the floor and the revocations. Detection, not prevention: every ledger change writes a log row with the new ledger digest, so a restored ledger disagrees with the next row.

**Revoke.** Three sources (OD-6): removal of the key from the pins file (read at boot, `publisher_trust.rs:5-6`); `maosctl skills revoke <id>[@version]`, which acts at once; and `revoke --statement f --sig g`, a `kind = revocation` document signed by a pinned key with a serial above every serial accepted before. An accepted revocation sets the ledger state, recomputes the narrowing table and calls `revoke_all_for_pid` (`crates/maos-kernel-core/src/capability/mod.rs:611`) for each pid whose effective set shrank, so a token minted before the revocation stops verifying. A Spirit that needs a revoked skill's authority is refused at its next mint (`narrowing_outside_manifest`); stopping the Spirit is the operator's, or E42's.

**Authored skills (OD-5 A).** `approve --sign-with <keyfile>` creates the manifest from the stored document, names capabilities from `--capability` flags (none by default), signs, and then runs the same path. The key must be in the pins file; the command refuses a key that is not.

**Discovery bounds.** Reads are bounded and typed: open, `fstat`, compare with `symlink_metadata` (same device and inode), read at most `size + 1` bytes, refuse a symlink, a special file or a file over its bound (contract `skill_store.bounds`). This also repairs the unbounded `read_to_string` of `discovery.rs:162` and `:207` for candidates.

## 7. Seam S3: tool server admission and the descriptor check

**What is admitted.** A `tool_server` manifest binds a server name to an HTTPS origin and a list of tools with their input schemas and effects. The build gate in `live_mcp_client` refuses to construct a client for a configured URI whose origin differs from the manifest's (`tool_admission_endpoint_mismatch`), for a server with no admitted manifest (`unadmitted`), or for a manifest that fails any check of section 5. The refusal is a journal row and an "unconfigured" server, the existing degrade path (`mcp_live.rs:62-76`), not a boot failure. Admission is offline: it needs no connection to the server.

**What a signature on a remote server attests.** The publisher's declaration of the endpoint, the tools, their schemas and effects. Nothing about the code behind the origin. For a remote server there is no binary to sign. The "signed binary that fetches code at run time" case is therefore a stdio or container server, and it is refused (OD-3 A); if it is ever admitted (OD-3 B), its confinement must make a run-time fetch visible: its egress limited by the manifest's declared domains through the egress proxy. Until then the claim says exactly this.

**The call gate.** A decorator over `McpClient`, covering `call` **and** `prepare_write`, sits at the three wrap sites (contract `tool_descriptor_check.wrap_sites`). Before the wire it refuses a tool not in the manifest (`tool_not_in_manifest`), arguments that fail the declared schema (`args_refused`) and a suspended server (`suspended`). A refusal sends no byte; the golden set counts requests at a loopback server and expects zero.

**The descriptor check.** A default method `McpClient::list_tools` (a default that refuses, like `prepare_write`, so every existing implementer compiles unchanged) fetches `tools/list` through the call's own scoped I/O, so the outbound policy applies and the call's wall bounds it. Rules (contract `tool_descriptor_check`): at most 8 pages and 1 MiB; deadline the smaller of 10 s and what is left of the call's wall; one check in flight per server, later callers wait inside their own wall; a failed check is cached as failed for 5 s; a good one is good for 300 s. A declared tool that is missing, or whose listed `inputSchema` differs as a parsed JSON value, suspends the server in the ledger (`drift`) until the operator resumes it or admits a new version; a check that cannot finish refuses that call `unverified` and is never remembered as good. The window between two checks is 300 s and a server can change behaviour inside it without changing a descriptor: stated in section 12.

**Why equality and not hashing.** `serde_json::Value` equality ignores key order; no canonical form is needed and no second encoder can disagree.

**Naming.** A tool renamed after admission is a declared tool missing and an undeclared tool unreachable: both outcomes are refusals. A tool whose name stays and whose schema changes is `drift`.

## 8. Seam S4 and S5: narrowing at the mint seam and the WASM guest

**What "while the skill runs" can mean here.** For a mediated MCP call the call is the window, and the gate of section 7 is the narrowing: the token minted is `McpCall(server, tool)`, exact, 60 s, and the tool process receives nothing else. For a native or WASM Spirit that lists skills, the Host never sees a skill start or stop (section 1: no consumer reads a body). The only window the Host can show is the Spirit's life. So the design narrows **at launch, for the life of the Spirit**, and says so.

**The narrowing table.** `crates/maos-bin/src/narrowing.rs` (new) holds, per pid, the effective set: for each capability `c` of each skill the Spirit lists, `c` is in the set when a scope the Spirit declared entitles it (`Scope::entitles`, `crates/maos-domain/src/invariants/i1.rs:158`); a `c` no declared scope entitles refuses the launch `skill_escalation`, now by selector (the repair of `admission.rs:1546-1550`). The baseline is `SelfTelemetryRead` and the Spirit's own `iac.send` scopes: a guest that may not send a frame cannot reply. A Spirit that lists no skills has no entry and is not narrowed; the claim is about Spirits that list skills.

**The seam.** `issue_governed_capability` (`worker_spawn.rs:1035-1108`) asks the table after the enterprise PDP and before `issue_with_mediation`; a scope outside the set is `narrowing_outside_manifest`, with the receipt the MCP path already writes (`record_mcp_refusal`, `worker_spawn.rs:1180`). This covers MCP, recall, authoring and session mints. **It does not cover** `shell_host.rs:375` and `verify_exercises.rs:1062`; the first mints `ProviderInfer`, which is not an enforceable kind, so a manifest cannot declare it. The xtask scan of direct mints is widened to all of `maos-bin/src` with those two sites named (contract `narrowing.scan`), and its planted red is a new direct mint.

**Why not the kernel.** A kernel-side check would make the refusal structural and costs kernel lines (AD-1). The kernel already enforces what a token says; the narrower token is the seam's job, as AD-14 says ("at the mint seam in `maos-bin`"). Forecast stays 0 (section 10).

**The WASM guest.** A guest is a Spirit component; its Spirit manifest is already signed, pinned and declares its scopes (section 1), and a scope outside that manifest is already refused by the kernel's per-pid policy. E41 adds three things. First, `Authority::within(effective_set)`, enforced, built at session start for a Spirit that lists skills. Second, the gap: `recall_denial` also covers `SkillAuthor`, `SkillPropose` (needs `SkillAuthorSelf`) and keeps `Context` free. Third, after 38.8, the `tool-call` import refuses a tool that is not in an admitted tool manifest or whose arguments fail its schema. **The observable that proves narrowing, not mere refusal:** a guest whose Spirit manifest declares `log.recall`, listing a skill whose manifest lacks it, calls `recall`: the kernel's policy would allow it and the session refuses `capability-denied`. The test uses fixture guests (`crates/maos-wasm-host/guests`) and does not need the delegated cgroup that `wasm_skill_authoring_20_8::signed` needs (`docs/testing/proof-contract.md:303-312`).

**Reporting.** For each Spirit the report states whether the effective set is strictly smaller than its declared set (`narrowing_effective`). A skill that declares exactly what the Spirit declared is admitted, signed, and reads `false`: not a scoped Spirit, and not counted as one in the Good band reading.

## 9. Seam S6: skills inside CLI Workers (PRD OQ-11)

**Decision (Winston, owner of OQ-11): token narrowing does not cover skills inside CLI Workers, and v1.2.0 claims no such thing.** The reasons are code and documentation, not preference:

- A Worker CLI loads a skill from its own home, project, plugin or account sync, reloads it when the file changes, and runs `!` lines in its body before the model sees it (Claude Code skills page, read 2026-12-25). The Host sees none of that, and nothing in `worker_spawn.rs` mentions a skill.
- A skill's `allowed-tools` pre-approves tools inside the CLI (same page); the Host cannot reduce it. E41 therefore refuses a manifest whose entry frontmatter carries `allowed-tools`, `hooks` or `shell` (`ambient_authority`): a skill Host-admitted for a Worker must not carry a pre-approval the Host cannot see.
- The Worker's `HOME` is the Host's own (`worker_spawn.rs:1474`), so the Worker also reads whatever else is in it.

**What can be checked instead is provisioning, a weaker and different property:** the Host writes the verified skills from its store into a per-run directory it owns, the Worker is pointed at that directory as its home or skill root, and the other skill sources are absent. The spike (slice 7) tries this with the fixture Worker and with the supported CLIs named at `worker_cli.rs:943`, answers whether each CLI can be made to read no ambient skill, plugin or MCP source, and writes the result. If it holds for both, OD-4 B becomes available to the operator as an evidence-based option; if not, Excellent stays unclaimed and the claim boundary says why. **The unconfirmed part is whether `claude` and `codex` honour any setting that disables ambient sources** (`strictPluginOnlyCustomization`, `--setting-sources`, bare mode and `disableSkillShellExecution` exist in Claude Code's documentation; their effect on skills was not tested here). The spike is deferrable without changing Good.

## 10. The kernel ledger (AD-1)

The ledger nets to zero because **no slice edits `maos-kernel-core`**. The kernel already enforces what a token says (`mcp/mod.rs:132-171`), revokes by pid (`capability/mod.rs:611`) and holds almost nothing about skills (18 lines mention one, counted with `grep -rn -i skill crates/maos-kernel-core/src`: the `SkillAuthorSelf` scope and intent arms, their comments and test, two `skill_bundle: vec![]` initialisers and one default). Every E41 change lives in `maos-skill`, `maos-mcp`, `maos-audit`, `maos-domain`, `maos-manifest`, `maos-cli` and `maos-bin`.

| Fact | Value | Source |
|---|---|---|
| Measured today | 23,026 tokei code lines | `tokei crates/maos-kernel-core/src -t Rust`, 2026-12-25 |
| Alarm, ceiling | 23,000, 24,000 | `xtask/kloc.toml:6`, ADR-069 |
| Pin | `src_lines = 29349`, one hash per file | `xtask/kernel-core-baseline.toml:3` |
| Forecast per slice | 0 | contract `kernel_ledger` |
| Exit test | the baseline file is byte-identical to its content at E41's first commit | slice 8 |

**Lines that could be deleted if a slice finds it needs a kernel line.** Honest candidates, none proposed:

- The inline test module of `mcp/mod.rs`: 288 tokei lines of its 697 (409 production, my split at line 507). AD-1 as written counts production code re-homed or removed; relocating tests is not that (OD-8).
- Production re-homing: the `McpClientAdapter` write lane (`call_write` and its helpers, `mcp/mod.rs:197-436`) is the largest E41-adjacent piece. Moving it to `maos-bin` touches the Butler lanes and the write lane's invariants; it is E42's decision and I do not propose it.

A plan checkpoint that finds a kernel line necessary stops, names the deletion in the same story (AD-1) and asks. The gate is `xtask check-kernel-baseline` plus `xtask kloc-check`; any kernel edit, even line-neutral, changes a file hash (`check_kernel_baseline.rs:4-24`).

## 11. Upgrade for an operator who uses unsigned skills and unadmitted servers today

What breaks at v1.2.0 (OD-2 A), and what the operator gets before it does:

| Case today | After E41 | What the operator does |
|---|---|---|
| A Spirit lists a skill from `~/.maos/skills` and has it admitted | The Spirit is refused at launch `skill_admission_unsigned` | `maosctl skills adopt <id>` drafts the manifest (files hashed, `required_capabilities` kind strings listed for the operator to turn into selectors), the operator reviews, `keygen` and `sign`, adds the pins entry the command prints, `approve --manifest-digest` |
| A skill with a capability kind outside the six | Refused `capability_not_enforceable` | Remove it; the report names it |
| `MAOS_MCP_LINEAR_URI` set and `maos run --live` | The Linear client is not built; Butler degrades as for a missing bearer | `maosctl tools adopt linear` drafts the manifest from the endpoint and the tools the Butler code calls; the operator adds `input_schema` from a listing they trust, signs, sets `tool_manifests_dir` |
| No pins file | Every skill and tool refused `publisher_unanchored` | Set `publisher_pins_file` (already needed for installed Spirits) |

`maos preflight --upgrade` (the E35 report, `upgrade_report.rs:282`) gains one finding per case, with the fix, run **before** the binary switch, and exits non-zero while any case would refuse (E35 contract `launch_preflight.upgrade_mode`). `adopt` writes nothing outside a directory the operator names and never signs. The operator-signed result is a self-attestation (OD-1 B) and the report says so.

## 12. Threats covered and not covered

Adversaries: **U** an unsigned or unpinned supplier of a skill or server; **W** a local writer to a skill root, the tools directory or the skill store, without the operator's key; **P** the holder of a pinned key who publishes something harmful; **K** a compromised pinned key; **N** a network attacker or a malicious remote server operator; **R** a party who offers an old signed manifest; **S** a Spirit or guest acting outside its manifest; **O** an operator who signs everything.

| Threat | Covered? | By what |
|---|---|---|
| U supplies a skill or server with no signature or an unpinned signer | **Yes** | `unsigned`, `publisher_unanchored`; unsigned is refused in the golden set, at boot and in the release journey |
| W edits a skill after approval | **Yes** | the Host copy, hashed at use; a root edit changes nothing the Host reads; a copy edit is `content_changed` |
| W swaps a symlink between check and read | **Yes** | one read of bytes that are then hashed and stored; `fstat` against `symlink_metadata` |
| W adds a script to a bundle directory | **Yes** | closed file set, `file_unlisted` |
| W edits the ledger or the store | **Partly** | the copy and manifest are re-hashed against the ledger digest; a rewritten ledger plus store is detected by the log row digest, not prevented |
| R offers an older signed version | **Yes** | floor and `version_reuse`; limit: a restored ledger erases the floor |
| K: a pinned key is compromised | **Operator action** | pin removal at boot, `revoke` at once, an imported statement; **not covered**: freshness (a statement the operator has not imported is unknown) |
| P publishes a harmful skill under a pinned key | **No** | a signature says who and unchanged, not harmless; approval shows the capabilities and the Spirit intersection bounds authority, not the instructions |
| A manifest declares everything | **Bounded** | grammar, enforceable kinds, intersection, `narrowing_effective false`, `--accept-broad`; it cannot exceed the Spirit's own scopes |
| A server's tool is renamed or its schema changes after admission | **Yes, within 300 s** | descriptor equality; drift suspends; missing tool is a refusal |
| A server changes behaviour without changing a descriptor | **No** | stated; the Host sees the wire only |
| A remote server fetches code at run time | **Not applicable / disclosed** | the signature covers a declaration, not code; a stdio or container server is refused |
| A server description carries instructions for a model | **Yes** | descriptions are never used or forwarded |
| A listing that never ends or never comes | **Yes** | page, byte and deadline bounds, one check in flight, negative cache, a refused call |
| A call outside the manifest through the write lane | **Yes** | the decorator covers `prepare_write`; planted red |
| S calls an MCP tool outside the manifest | **Yes** | decorator, then mint seam, then kernel exact scope |
| A Spirit using a skill reaches beyond it | **Yes for the six kinds** | the narrowing table at the seam; **not for** `provider.infer` minted at `shell_host.rs:375` or any kind outside the grammar |
| A guest authors a skill through a narrowed session | **Yes** | `SkillAuthor` and `SkillPropose` in the enforced authority |
| A skill in a CLI Worker | **No** | section 9 |
| O signs everything | **No, disclosed** | the report prints distinct signer key ids; the band says "pinned key" |
| `not_after` and the Host clock | **Partly** | the Host clock is not a trusted time source; setting it back extends validity |
| The ledger cannot be fully trusted after a restore | **Detected** | log row digest |
| An old Host reads the new files | **Intended** | ignores the ledger, store and manifests; refuses a pins file with new kinds (`publisher_pins_invalid`) |
| A skill revoked while a Spirit runs | **Yes for the six kinds** | recompute, `revoke_all_for_pid`, next mint refused |

## 13. Controls and failure modes

Each control adds its row to `docs/controls/failure-modes.toml` in its own story, with a marker, a test and a planted red (contract `controls`). All are `closed`. The new refusal families `skill_admission_`, `tool_admission_` and `narrowing_` are added with their ignore lists (`skill_admission_enforcement` exists as a literal today, `crates/maos-bin/src/main.rs`).

| Id | Story | Planted red |
|---|---|---|
| `skill_admission` | E41.2 | treat a manifest with no signature file as admitted when the pins file is absent |
| `skill_content_binding` | E41.2 | read the discovery root at use, or hash only at admission |
| `manifest_version_floor` | E41.2 | compare versions as strings, or accept the same version with another digest |
| `skill_revocation` | E41.2 | record the revocation and skip `revoke_all_for_pid` |
| `tool_server_admission` | E41.3 | build the client of a configured server whose manifest is missing |
| `tool_descriptor_drift` | E41.3 | compare names only, or accept a call when the listing times out |
| `tool_call_manifest_gate` | E41.3 | wrap `call` and leave `prepare_write` open |
| `capability_narrowing` | E41.4 | compare capability kinds instead of selectors |
| `wasm_guest_authority` | E41.5 | leave `SkillAuthor` and `SkillPropose` out of the enforced authority |
| `skill_inventory` | E41.6 | build the denominator from the ledger alone |

Golden-set reds in slice 0 and 1: a signature made for the segment-manifest purpose presented as a skill manifest; a skill manifest signature presented as an index signature; a tool manifest replayed as a skill manifest; one byte edited in a listed file; a duplicate key; 33 capabilities; a path with `..`.

## 14. Bounds and cost

No work is added to the audit append path. The costs are: SHA-256 over at most 1 MiB per skill at admission and at each use (microseconds to low milliseconds; **not measured here**); one signature verification per admission (and per boot per admitted entry); one `tools/list` per server per 300 s, bounded to 1 MiB; one table lookup per mint. The slices measure the first two on a bundle at its bound and report them; no Host-wide latency claim is made. An MCP call pays at most one descriptor check inside its own wall.

## 15. Slices and lanes

**Requirements.** The epic file carries none; they are written here (EARS), one owner each; slices cite them as `covers`.

- **E41-REQ-01 (E41.0; AD-12, INV-8):** Before any E41 code exists, the golden set `skill-admission-v1`, its expected verdicts, the pin of E36's and E37's fixtures and the OKR-4 claim text shall be committed together and frozen, and a changed digest without a new version shall fail.
- **E41-REQ-02 (E41.1; AD-2, AD-14):** A skill or tool manifest shall be a strict document with a detached signature whose message cannot verify under any other purpose, verified against keys pinned for its kind and id under the accepted algorithms.
- **E41-REQ-03 (E41.2; AD-14, INV-6):** A skill shall be admitted only when signed, pinned, approved by digest and read from the Host's copy, shall be refused below its floor, at a reused version and after revocation, and shall be re-hashed at use.
- **E41-REQ-04 (E41.3; AD-14, AD-3):** A configured MCP server shall have an admitted signed manifest, its listed tools shall be compared with the declared ones within bounds, and a call outside the manifest shall be refused before the wire on both the call and the write path.
- **E41-REQ-05 (E41.4; AD-14):** A Spirit that lists skills shall run with the intersection of its declared scopes and its skills' capabilities at the mint seam, by selector, and a mediated tool call outside it shall be refused.
- **E41-REQ-06 (E41.5; AD-14):** A WASM guest's host imports shall be refused outside the same set, including the skills imports and, after 38.8, the tool-call import.
- **E41-REQ-07 (E41.6; AD-11, AD-15):** The Host shall report the denominator, the signed, the refused and the not-mediated, list each upgrade case with its fix, and refuse by default.
- **E41-REQ-08 (E41.7; PRD OQ-11):** The architect shall learn, with a fixture Worker and the supported CLIs, whether host-provisioned skills in a per-run home are all a Worker can read.
- **E41-REQ-09 (E41.8; AD-1, INV-9):** The release journey shall show the unsigned refusal, the two runtime refusals and the inventory on one Host, with the kernel pin unchanged.

Table order is build order.

| Slice | What | After | Why this many |
|---|---|---|---|
| E41.0 | Golden set, pins of the E36 and E37 fixtures, the claim text, frozen before code | 37.0 | AD-12; the E37 precedent |
| E41.1 | Manifest codec, signature purposes, pin kinds, offline `keygen`, `sign`, `verify` | E41.0, 37.2 | pure; shares `signature.rs` with 37.2, so it waits for it |
| E41.2 | Skill admission, Host copy, digest-bound approval, floor, revocation | E41.1 | the largest skill slice; one agent |
| E41.3 | Tool admission, descriptor check, stdio refused, call gate | E41.1, 38.2 | needs 38.2 (what a foreign admission declares) |
| E41.4 | Narrowing table at the seam, mediated-tool test | E41.2, E41.3 | |
| E41.5 | WASM guest authority, skills imports, tool-call import, WASM test | E41.4, 38.8 | needs the tool-call import |
| E41.6 | Inventory, upgrade report, `adopt` | E41.2, E41.3 | |
| E41.7 | Spike: Worker home provisioning (OQ-11) | E41.2 | a spike with a decision exit; deferrable |
| E41.8 | Release journey, claims, kernel exit | E41.4, E41.5, E41.6 | |

Nine slices against the PRD's seven (range 5 to 10). **Reasons for the two beyond seven:** E41.0 is the golden-first slice that AD-12 requires and E37 took as 37.0; E41.7 is a spike that answers PRD OQ-11, can be dropped without changing Good, and keeps a documentation-only answer from becoming a build slice. No slice was split for its own sake: E41.2 is the largest and is held whole because admission, copy, floor and revocation share the ledger's one writer; its plan checkpoint may split revocation if the plan exceeds one agent's work.

**Order rules.** E41.0 commits first and its gate (`xtask check-fixture-frozen`) is part of every later story's verify line. E41.2 and E41.3 can proceed beside each other after E41.1 (disjoint crates: `maos-skill` and `maos-mcp`; `maos-bin` takes dispatch only). E41.8 does not wait for E41.7.

**Epic dependencies.** E37's signature object and policy (37.0, 37.2), E38's foreign-admission design (38.2) and the WASM tool-call import (38.8). E35's publisher pin is consumed through the epic's declared edges (E38 waits on 35.6). **Kernel.** Forecast 0 for every slice.

## 16. Not verified and unconfirmed

* The behaviour of the supported Worker CLIs under settings that disable ambient skill, plugin and MCP sources (E41.7).
* The mapping of the E38 `tool-call` import to a kernel scope or to a manifest table only; E38 is not built and I read its design (E41.5 plan).
* The exact API of E37 37.2 (`required_algorithms`, key id v2): I read E37's contract, not code.
* The stability of the eight servers' real `tools/list` answers under `Value` equality. No server was contacted. A schema that embeds changing text would make the check flap; E41.3 tests it against one recorded listing per server that the operator supplies.
* Whether the operator door can carry a digest and a key argument without a wire change (read only to its signature).
* The rules of `docs/errors/error-catalog.json` for new codes.
* The Python Ed25519 routine in `tools/verify-evidence/verify.py` used as the second implementation of the golden vectors; its name was not read.
* Only part of the Claude Code frontmatter reference was read; the `ambient_authority_keys` list may be incomplete.
* The TUF specification was read only on its rollback and freeze checks.
* The hash and signature costs of section 14: an inference, measured by E41.2.
* `wasm_skill_authoring_20_8::signed` needs a delegated cgroup that this machine may not give (`docs/testing/proof-contract.md:303-312`); E41's WASM test does not use it.
* No build, test, benchmark or server exchange was run for this design.

## 17. The five faults of the E37 review, walked against this design

| Fault | Where it could be here | What the design does |
|---|---|---|
| A state that reads good when it is not | A 100% over an empty or partial set; a skill "admitted" whose file changed; a capability check by kind; a self-signed figure read as provenance; a skill that declares what the Spirit already has read as scoped | The denominator comes from outside the admission code and is printed; admitted means queue state and ledger digest and copy agree; the check is by selector; distinct signer key ids are printed; `narrowing_effective` is reported per Spirit |
| A claim resting on unsigned numbers | A server's `tools/list`, `description` and annotations; the manifest's own `bytes`, `publisher` and `not_after`; a version taken from a file name | The listing is compared with the declared, never trusted; `bytes` is checked against the file read; `publisher` is a label; `not_after` is stated as Host-clock bound; the floor comes from the ledger, not from the manifest |
| A control that is off by default | A switch for warn or observe; absent pins; narrowing only for Spirits that list skills | No switch exists; absent pins and absent `tool_manifests_dir` refuse; the narrowing claim is scoped to Spirits that list skills and says so; each control has a planted red |
| A hung peer not bounded | `tools/list` on a slow or endless server; a skill root with a huge file, a FIFO or a symlink; a stuck check holding callers | Page, byte and deadline bounds; one check in flight; negative cache; callers wait inside their own wall; file bounds, typed opens, special files refused |
| Too many slices | Nine against seven | Two reasons given in section 15; no slice split for convenience |
