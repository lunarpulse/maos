---
title: "MAOS: Proven and Composable Host — architecture spine"
template: arch-spine
label: "Architecture Spine"
version: 1.0.0
category: delivery
description: "Initiative architecture spine: stack, service seams, AD-n invariants and contract index."
not_for: "Multi-initiative enterprise topology (`arch-enterprise`); one epic's concrete schema and API payloads (`arch-epic`); a single trade-off (`decision-record`)."
agents: [bmad-agent-architect]
guidance: /home/lunarpulse/dev_ws/.claude/skills/bmod-method/doc-templates/guidance-method.md
rubric: /home/lunarpulse/dev_ws/.claude/skills/bmod-method/doc-templates/rubric-architecture.md
status: final
created: "2026-12-18"
updated: "2026-12-18"
view: offer
mode: freeform
code_revision: 4ab2e1df
amended: "2026-12-18: AD-1, AD-5, AD-15, SQ-4 to SQ-6, the E35 capability and slice rows and four Contract index rows (plus one new) from the operator's decisions in the E35 epic Notes and the E35 epic design (code read at 35a799a9). 2026-12-18, E35 design review: AD-3 and AD-4 wording (E35-Q2) and AD-5's Worker output-cap rule, by operator ruling."
reviewed: "Standard depth: one independent rubric and fresh-reader pass by a separate reviewer, twelve findings: twelve fixed in the spine, none dropped, none deferred whole; two residual operator items recorded as SQ-5 and SQ-6, one OKR-4 Excellent deferral to E41. Author did a first inline pass; no further reviewers."
sources:
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/solution-design-next-initiative-effort/solution-design-next-initiative-effort.md
  - _bmad-output/initiative-maos/research-agent-substrate-landscape-and-maos-next/research-agent-substrate-landscape-and-maos-next.md
  - _bmad-output/initiative-maos/initiative-maos.md
  - docs/adr/ADR-069-kernel-core-envelope-through-v1.md
  - docs/adr/ADR-072-audit-store-rotation.md
  - docs/testing/proof-contract.md
  - RELEASE-HOLDS.md
  - STABILITY.md
  - deny.toml
  - xtask/kloc.toml
  - https://github.com/tursodatabase/turso (README, COMPAT.md, LICENSE.md; fetched 2026-12-18)
---

# MAOS: Proven and Composable Host — architecture spine

## Table of Contents

- [Context and inherited invariants](#context-and-inherited-invariants)
- [Coupling radar](#coupling-radar)
- [Design paradigm and boundaries](#design-paradigm-and-boundaries)
- [AI and probabilistic boundaries](#ai-and-probabilistic-boundaries)
- [Invariants and decisions](#invariants-and-decisions)
- [Consistency conventions](#consistency-conventions)
- [Stack](#stack)
- [Structural seed and operations](#structural-seed-and-operations)
- [Contract index](#contract-index)
- [Capability map](#capability-map)
- [Explicitly deferred decisions](#explicitly-deferred-decisions)
- [Open questions](#open-questions)
- [Assumptions](#assumptions)

## Context and inherited invariants

Governing inputs: the [initiative PRD](../prd-proven-composable-host/prd-proven-composable-host.md) (final), the [current initiative ticket](../../initiative-maos/initiative-maos.md) (R1 to R9; no ticket yet exists for E35 to E44, Sofia writes it after this spine), [Winston's effort assessment](../solution-design-next-initiative-effort/solution-design-next-initiative-effort.md) and the [research report](../../initiative-maos/research-agent-substrate-landscape-and-maos-next/research-agent-substrate-landscape-and-maos-next.md). Code read at `4ab2e1df`. Operator rulings of 2026-12-18 (kernel envelope, witness unreachable, five architecture answers) are cited as such.

**Key results this spine must clear** (full bands in the PRD; "Today" omitted):

| Handle | Passable | Good |
|---|---|---|
| **OKR-1** Claims without holes | outbound, operator, metering closed | all 7 closed |
| **OKR-2** Third-party-verifiable evidence | 100% verify offline to latest checkpoint | plus external cosignature; truncated tail detected in test |
| **OKR-3** Real cases | 1 case | 3 cases, 2 protocols |
| **OKR-4** Signed and scoped skills and tools | 100% for MAOS-mediated tools, unsigned refused | plus token narrowed while the tool runs |
| **OKR-5** Halt accuracy | published for 1 Spirit | precision at least 0.80 |
| **OKR-6** Stop bound (P99) | measured, bound declared | at most 1 s |
| **OKR-7** Tasks survive a crash | 100% explicit outcome, 0 duplicates in suite | plus re-run per declared policy |
| **OKR-8** Ready environment | by an agent following the setup skill, defaults | 30 minutes or less |

**Invariants inherited, cited not restated:** INV-1 kernel invariants I1 to I14; INV-2 mediated or refused; INV-3 same governance for foreign agents; INV-4 verifiable offline; INV-5 fail closed (witness unreachable: keep working, mark not witnessed); INV-6 no gaps; INV-7 no drift; INV-8 golden sets first; INV-9 kernel envelope; INV-10 compatibility; INV-11 payloads out of the signed log.

**Shared nouns** are the PRD's (Host, Spirit, Worker, foreign agent, exported Spirit, Transparency Log, checkpoint, evidence bundle, directed task, capability token, skill or tool manifest, halt, stop, claim boundary, golden set). No parent `arch-enterprise` exists. Existing ADRs bind as inherited decisions: ADR-062 (mutating operator surface), ADR-067 (data-root layout), ADR-069 (kernel envelope), ADR-071 (host configuration file), ADR-072 (audit rotation), ADR-073 (A2A v1 HTTP listener).

**Live conventions ratified from code** (re-read at `4ab2e1df`):

| Convention | Evidence |
|---|---|
| One composition root, `maos-bin`; ports in `maos-domain`; adapters in crates; kernel holds mediation only | `crates/maos-bin/src/main.rs`; `crates/maos-host/src/lib.rs:30-37` (zero-kernel-delta crates) |
| Outbound policy is `PolicedIo` over an `IoSubsystemPort`; a host name is vetted once and bound to the vetted addresses | `crates/maos-domain/src/outbound.rs:357` |
| Refusals are typed snake_case codes, catalogued | `crates/maos-domain/src/outbound.rs:114`; `docs/errors/error-catalog.json`; `xtask/src/check_error_catalog.rs` |
| Small durable JSON files: mode 0600, same-directory temp, `sync_all`, rename, parent sync, one flock writer; a failed pin invalidation write or directory sync fences the next boot (this is a narrow fence; AD-8 states the broader rule for stores) | `crates/maos-persistence/src/lib.rs:1-26` |
| Durable SQLite rows that gate a side effect use `synchronous=FULL` and verify it | `crates/maos-iac/src/adapter/transparency_log/egress_attempt.rs:62-70` |
| Log rows are named `<noun>.<id>:<state>`; payloads are redacted before insert; log before deliver | `crates/maos-iac/src/adapter.rs:1177-1238`; `crates/maos-bin/src/directed_task.rs` (`task.<id>:accepted`) |
| Versioned artifacts carry a string id (`maos.audit-segment.v1`, `maos.audit-bundle.v1`) and a strict parser | `crates/maos-audit/src/segment.rs:27`; `schemas/audit-bundle.schema.json:11` |
| Compatibility is a triple with an N-1 window, fail closed both ways | `STABILITY.md`; `crates/maos-spirit-abi/src/lib.rs:134` |
| Evaluation corpora live as versioned fixture directories checked by `xtask check-corpus` | `crates/maos-eval/fixtures/*-corpus-v0` |
| Gates are `xtask` subcommands run in `discipline.yml` | `xtask/src/` (`check_dependency_closure`, `check_export_control`, `check_composition_root_completeness`, `check_manifest_schema_version`, `check_kernel_baseline`) |

**Measured, not recorded:** the kernel crate is **22,919** tokei lines per the retrospectives (22,918 in the PRD; my run at `4ab2e1df` gave 22,948, exclusion rules not the gate's). The README's 22,143 is the 2026-11-24 ruling figure and is stale (`README.md:170`).

## Coupling radar

Swept every "Saved for this epic" note in the PRD (E35 to E44). Cross-cutting signals only; each is settled by the `AD-n` named, or deferred.

| Signal | Epics | Settled by |
|---|---|---|
| Every outbound call crosses one policy point (providers, registry, MCP, witness, ACP agents, registry adapter, OAuth) | E35, E37, E38, E39, E40, E44 | AD-3 |
| A new listener (off-host door, MCP face, A2A) shares one TLS and authentication shape | E35, E39, E42, E44 | AD-4 |
| One signature object for audit, checkpoints, skill manifests, image attestations | E36, E37, E38, E40, E41 | AD-2 |
| The publisher trust decision (who may publish and run a Spirit) is shared by E35's protected pin and E41's signed admission | E35, E41, E38 | E35 owns the publisher-pin contract; admission in E38 and E41 consumes it (Contract index) |
| Task state is read by remote callers, halt carry and stop; written once, at accept | E39, E42, E43, E35 | AD-9 |
| Halt and stop vocabulary is carried over three protocols and one registry signal | E39, E40, E42 | AD-13 |
| A foreign agent is one more Spirit on the frame path | E38, E39, E41, E42 | AD-7 |
| One schema, WIT and release carrier | E37, E38, E41 | AD-6 |
| Admitted skills and tools have their own signed manifest | E38, E41, E39 | AD-14 |
| Kernel growth is a ledger, not a surprise | E35, E38, E41, E42 | AD-1 |
| Durable stores share one engine decision and one open helper | E36, E43 | AD-8 |
| Controls declare failure modes in one table | all | AD-11 |
| Golden sets precede the epic that grades against them | E39, E42, E44 | AD-12 |
| Operator-facing configuration is one file with additive keys; E44 writes it | E35, E36, E37, E44 | AD-15 |
| Offline modes (witness, air-gap, verifier) | E36, E37, E44 | AD-10, INV-4 |
| E44's quoted notes ("ready to use environent", "chicken and egg", "skill for other agents") | E44 | Deferred (one epic) |

## Design paradigm and boundaries

**Paradigm.** The existing one, ratified: hexagonal for static structure (ADR-010), actor model on the hot path (ADR-011), a small kernel that mediates and logs, with everything else in adapters composed in `maos-bin`. This initiative adds adapters and new leaf crates; it adds no new layer. The design rule for every epic is **outside the kernel unless a story carries an AD-1 ledger entry**.

```mermaid
flowchart TD
  subgraph edge["Edge adapters (maos-bin composition root)"]
    DOOR["Operator door\nTLS + assertion (AD-4)"]
    A2A["A2A / MCP faces (E39)"]
    ACP["ACP client Worker (E38)"]
    CONT["Container Spirit shim (E38)"]
    SETUP["Setup skill + check (E44)"]
  end
  subgraph services["Service crates (outside the kernel)"]
    TASKS["Task store (E43)"]
    TLOG["Checkpoints (new crate, E36 / E37)"]
    SKILL["Skill and tool admission (E41)"]
    BUD["BudgetControl (E35)"]
    EXP["Export and registry (E40)"]
  end
  IO["One outbound policy point: PolicedIo and VettedAddrs (AD-3)"]
  subgraph core["maos-kernel-core (gated)"]
    CAP["Capability registry, halt, T3"]
  end
  TL[("Transparency Log (SQLite)")]
  DOOR --> TASKS
  A2A --> TASKS
  ACP --> CAP
  CONT --> CAP
  TASKS --> CAP
  SKILL --> CAP
  CAP --> BUD --> IO
  TLOG --> TL
  TLOG --> IO
  EXP --> IO
  TASKS -. "task id join" .-> TL
  CAP --> TL
  SETUP --> DOOR
```

*Dependency direction: edges depend on services, services on ports and the kernel's mediation, nothing depends on an edge. The kernel depends on no new crate.*

**Module ownership.**

| Concern | Lives in | Notes |
|---|---|---|
| Composition, listeners, door, directed-task glue, budget, installed Spirits | `maos-bin` | Existing; contention hotspot (`main.rs` 20,517 lines) |
| Outbound policy, ports, typed refusals | `maos-domain` | `outbound.rs` |
| Signature envelope, bundles, segments, replay, verifiers | `maos-audit` | Envelope type defined once here (AD-2) |
| Merkle tree, checkpoint notes, witness client | new crate `maos-tlog` (see Assumptions) | E36, E37 |
| Task store | new crate `maos-task-store` (see Assumptions) | E43 |
| Spirit manifest, forms, `[cli_wrapper]` | `maos-manifest`, `maos-spirit-abi`, `maos-host` | Schema 10 (AD-6) |
| Skill and tool manifests, admission | `maos-skill`, `maos-registry`, `maos-mcp` | E41 |
| Protocol faces | `maos-a2a-http`, `maos-mcp` (or `maos-mcp-server`), `maos-acp` | E38, E39 |
| Capability tokens, halt, revocation, T3 | `maos-kernel-core` | AD-1 ledger |

**Core entity ownership and audit backbone.** The Transparency Log owns what happened; the task store owns what was asked and its state; they join by task id and never share a payload (INV-11). The registry owns skill and tool manifests and publisher pins. The kernel owns tokens and halts.

**Telemetry hooks proving the OKRs.** Every measurement comes from log rows or a harness, not OpenTelemetry (one live span in production, `RELEASE-HOLDS.md` 23-3.b): OKR-1 from the control map and fault-injection results (AD-11); OKR-2 from `maos verify --offline` over an evidence bundle; OKR-4 from the admission log; OKR-5, OKR-6, OKR-7 from harness runs committed with their golden sets (AD-12); OKR-8 from a timed run recorded by the setup check.

## AI and probabilistic boundaries

Probabilistic components in this initiative: Spirit-computed halt scalars, foreign agents, LLM judges (INV-8) and the E44 setup agent.

| Boundary | Rule |
|---|---|
| **Deterministic owns** | Authentication, authorization, accounting, state commits, revocation, stop, checkpoint signing, the setup environment check. A model never decides any of these. |
| **Halt** | The kernel predicate over Spirit scalars is deterministic; the scalars are the Spirit's. OKR-5 measures end to end. A halt that is not measured is still enforced (the measurement is evidence, not a gate). A Spirit that does not implement halt has no producer (today only Mira can raise one, `RELEASE-HOLDS.md` B4); that is recorded as `halt: not implemented` and is not an indeterminate result. A Spirit that supplies a malformed, out-of-range or unverifiable scalar or result is indeterminate: the guarded action is refused and the refusal is logged (INV-5). |
| **Foreign agents** | Untrusted by default. Tool arguments and model output are data, never policy. Every effect passes the frame path (AD-7); a refusal ends the call, not the agent. |
| **LLM judges** | Grade only against a golden set committed before the epic's first story (AD-12). A judge disagreement with the golden label is a defect in the judge or the set, recorded, never averaged away. Judges run under the operator's spend approval (APR-1 in the effort design: paid evaluation is a separate approval). |
| **Setup agent (E44)** | The pass or fail of the environment is a deterministic check, not the agent's report. The setup output carries an explicit default budget (AD-5) and the hardened settings (AD-3, AD-4, AD-15). Mechanism, the agent's authority, loop and spend caps and artifacts are E44's inception decisions (PRD OQ-1 to OQ-3). |
| **Eval gates** | Passable and Good thresholds are the PRD's (OKR-3 case scores, OKR-5 precision). Anything between epics sharpens at inception (PRD OQ-4). |
| **Spend circuit breakers** | Provider calls: budgets that fail closed (AD-5). Paid evaluation: operator approval before any spend (PRD OQ-5). |
| **Injection** | MCP face and ACP client are new injection surfaces; a call from outside maps to a `SpiritAuto`-style external origin that never carries door authority (ratified from 23.5). Tool-call side effects needing approval keep the existing approval hold (E24.3). |

## Invariants and decisions

Operator decisions are marked **[OPERATOR 2026-12-18]**; AD-8 (option D) was proposed by the architect and confirmed by the operator the same day. Each decision is checked against the PRD's Passable and Good bands and INV-1 to INV-11 where one constrains it; the check is stated in the `Why`.

### AD-1 — Kernel growth is a per-epic ledger [OPERATOR 2026-12-18]
- **Binds:** E35, E38, E41, E42 (any epic that touches `maos-kernel-core`); all epics for the reporting rule.
- **Prevents:** Silent growth of the gated crate; an epic spending headroom another epic needed; forecasts that are not corrected for history.
- **Rule:** The alarm (23,000) may be crossed; the ceiling (24,000) holds unless a further operator ruling raises it. Each epic ticket carries a kernel ledger: forecast, measured tokei delta per story, and size-optimisation work landed. **Each positive-delta story brings its own net tokei delta to zero or below in the same story** by re-homing kernel production code out of the crate or removing it; rewriting code more compactly in place does not count; the delta is measured as the gate measures (tokei, `xtask kloc-check`). Each epic's net is therefore at most zero at its exit. The ruling (PRD OQ-6) is recorded as a dated 2026-12-18 amendment to `docs/adr/ADR-069-kernel-core-envelope-through-v1.md` with a decisions record in `_bmad-output/planning-artifacts/` (operator's touch point), before the first positive-delta story lands (SQ-6, closed). *Amended 2026-12-18: same-story offset replaces pairing within the epic.* The first two kernel forecasts in the initiative are doubled before they are entered. A story that touches the kernel also owes the re-pin (`xtask bless`), the I9 scan record and a trust-boundary review (`docs/testing/proof-contract.md`). A story with a nonzero kernel forecast states the non-kernel alternative it rejected.
- **Why:** INV-9. Recorded 22,919; any kernel edit, even line-neutral, changes `xtask/kernel-core-baseline.toml`. Epic 23 overran its forecast about 2x (+656 vs +226 to +427). OKR-1 and OKR-6 are the counter-metric holders.

### AD-2 — One signature object, a named-algorithm policy [OPERATOR 2026-12-18]
- **Binds:** E36, E37, E38, E40, E41.
- **Prevents:** Three artifact families each saying `Ed25519` and needing their own migration; a verifier accepting any algorithm.
- **Rule:** A signed artifact carries a list of `{algorithm, key_id, signature}`; the type is defined once in `maos-audit` and reused by segment manifests, audit and trajectory bundles, checkpoints, skill and tool manifests, and registry publish. **What is signed:** the canonical bytes of the artifact with its signature list removed (as segment manifests do today, `crates/maos-audit/src/segment.rs:266-271`); for a checkpoint, the C2SP note body, and the note's signature lines are its signature list (AD-10). **E36 delivers the type, Ed25519 signing and verification and the policy enforcement**, because E36 issues the first offline-verifiable checkpoint. Day one signs Ed25519 only. Verifiers enforce an operator-set policy naming the accepted algorithms and how many valid signatures are required; an artifact naming no accepted algorithm is refused. E37 adds ML-DSA-44 verification and the audit schema v2 reading; ML-DSA signing is opt-in by configuration. Old v1 artifacts stay verifiable (read as a one-element list). Signing happens over checkpoints and manifests, never over individual rows.
- **Why:** INV-4 (names its algorithm), INV-10 (issued bundles stay verifiable). OKR-2 Passable needs only Ed25519; Good's external cosignature rides the same object. No new primitive before E37, so no `check_export_control` change before then.

### AD-3 — One outbound path, enforced by a gate [amended 2026-12-18, E35 design]
- **Binds:** E35 (builds), E37, E38, E39, E40, E41, E44 (obey).
- **Prevents:** A new capability adding its own HTTP client and recreating the hole OKR-1 closes.
- **Rule:** No network connection is opened except through `maos_domain::outbound`: HTTP through `PolicedIo` from one factory, raw streams through `VettedAddrs`; operator tools outside the Host process are allow-listed by name (E35 design AD-18; today the raw adapter is built at `crates/maos-bin/src/main.rs:2509`). Provider, registry, MCP, witness, OAuth, ACP-agent and cloud-registry traffic all use it. Local or private endpoints (a local model server, an enterprise registry) are declared in host configuration as named endpoint classes; they are never exempted in code. An `xtask` gate flags a new connect site (`TcpStream::connect`, `ureq`, a tokio connect) outside a short allow-list that names the factory, the vetted connectors, the listeners and the operator tools.
- **Why:** INV-2; OKR-1 Passable (outbound hole closed) is only true while no path bypasses. The registry's own `TcpStream::connect_timeout` (`crates/maos-registry/src/http.rs:295`) is the known second site and must move behind the bound port.

### AD-4 — Off-host door: TLS plus a per-request operator assertion [OPERATOR 2026-12-18, amended 2026-12-18]
- **Binds:** E35 (builds the listener), E39 (reuses it), E42 (stop goes through it), E44 (default is off).
- **Prevents:** A bearer alone authorizing an off-host call; a second TLS listener design.
- **Rule:** An off-host door request requires TLS and a valid OIDC operator assertion on every request (header `X-Maos-Operator-Assertion`, `crates/maos-control/src/lib.rs:328`); the assertion is the only credential off-host, and the off-host face never accepts the door bearer: a request carrying an `Authorization` header is refused, so the shared door secret never travels off-host (E35 design AD-21). The door binds off-host only when SSO is configured; otherwise it refuses to bind (today it refuses every non-loopback bind, `lib.rs:1122-1125`). Per-verb Cedar decisions keep keying on the asserted principal (24.1). Mutual TLS is a later additive layer, not a precondition. One listener implementation (pattern of `a2a_listener.rs` and `cert_rotation.rs`) serves the door and, by composition, the MCP face.
- **Why:** OKR-1 Passable names the operator hole; INV-5 (cannot decide, refuse). Off-host disabled without SSO keeps OKR-8's default environment loopback-only.

### AD-5 — An unmetered Spirit is refused, after one warning release; setup writes a default cap [OPERATOR 2026-12-18, amended 2026-12-18]
- **Binds:** E35 (builds), E38 (foreign agents and WASM model import), E40, E44 (setup output).
- **Prevents:** A Spirit running with no budget; a billable path outside a budget; a silent default that hides which Spirits were never budgeted.
- **Rule:** **An explicit budget is a precondition to running a Spirit**, on every start path (first-party cast, topology, installed, `maos run`, CLI Workers): with the refusal switched on, admission refuses to start a Spirit with no budget entry, with a typed code and a log row. **v1.2.0 is one release of warning (SQ-4):** the refusal switch (host key `budget_refusal`) is off by default, so a Spirit with no entry starts with a warning and a log row; the release after v1.2.0 refuses by default. A Spirit that makes no paid calls carries an explicit budget of zero, which is a budget: the policy accepts a zero limit (today `crates/maos-bin/src/budget_policy.rs:156` refuses it; E35 changes the check) and the guard refuses every paid attempt under a zero limit before any reservation. The provider guard stays the spend enforcement for router attempts: `guard_providers` (`crates/maos-bin/src/budget_control.rs:526`) wraps every registered driver. **CLI Workers' provider spend is held to the same budget at the egress proxy (SQ-5)**, not only recorded: the Worker meter reserves before the first upstream byte and settles on observed usage; a Worker request that carries no output cap is reserved at its price row's `max_output_tokens` and refused when the row has none (operator, 2026-12-18); and each attempt has exactly one debit owner (the guarded driver for router attempts, the Worker meter for egress attempts). There is no silent default cap in the Host. The setup output (E44) writes an explicit default budget for the Spirits it installs, so a ready environment starts on first use. A foreign agent and a WASM guest with a model import use the same precondition and guard. Mechanism: E35 design AD-19 and AD-20.
- **Why:** OKR-1 Passable (metering hole; it counts closed when the refusal is built and witnessed switched on, with v1.2.0's default-off recorded as a claim boundary, PRD OQ-4), INV-5 (fail closed; the warning release is the one operator-ruled exception, AD-15), INV-3 (no exempt path). SQ-4 and SQ-5 were decided by the operator on 2026-12-18 (E35 epic Notes). The setup default keeps OKR-8's counter-metric (setup time) from regressing.

### AD-6 — One minor release carries the bumps; Spirit manifest schema 10 is E38's alone [OPERATOR 2026-12-18]
- **Binds:** E37 (audit v2), E38 (manifest, `[cli_wrapper]`, WIT), E41, E40.
- **Prevents:** Schema 10 and 11 in the same release; a second migration of every shipped manifest; E41 forcing a bump after E38 shipped.
- **Rule:** The initiative ships in one minor release (v1.2.0). Additive fields only; the N-1 window stays readable (schema 9 manifests, WIT 2.4.0 guests, audit v1). The bump lands as the first story of E38: Spirit manifest schema 9 to 10, `[cli_wrapper]` 2 to 3, WIT `maos:spirit` 2.4.0 to 2.5.0, `ABI_VERSION` stays 1, with `STABILITY.md` regenerated and a new `abi-baseline` snapshot. Audit segment and bundle schemas go to v2 in E37, dual-read. **Skill and tool manifests are not part of the Spirit manifest** (AD-14), so E41 needs no further Spirit-manifest bump. E38's first story defines schema 10's fields for E38's own needs only (container form, model and tool import declarations); a field E41 later needs in the Spirit manifest is a spine amendment, not an E41 decision.
- **Why:** INV-10; PRD OQ-12 closed by the operator. The ordering conflict (E41 after E38) is resolved by moving E41's declarations out of the Spirit manifest.

### AD-7 — A foreign agent is a Spirit on the frame path
- **Binds:** E38 (builds), E39, E41, E42, E40.
- **Prevents:** A container or ACP agent reaching the world through its own channel, exempt from tokens, log and halt.
- **Rule:** A container Spirit and an ACP Worker run behind a host-supplied shim that speaks the Spirit frame protocol to the Host; every effect becomes a capability-mediated frame, logged before delivery. The container uses the existing T3 path: a digest-pinned image from the signed image lock, `--network=none`, the Worker egress proxy socket for permitted outbound, host-mounted entrypoint (`crates/maos-kernel-core/src/security/sandbox/t3/argv.rs:55-112`). A container image is admitted only through the signed lock; an unlisted image is refused. An exported Spirit (E40) leaves this Host's governance by design and the exported artifact says so.
- **Why:** INV-3 and INV-2; OKR-3 Passable needs one foreign agent under policy and metering. If T3 argv or the lock cannot carry a third-party image, the story forecasts a kernel line under AD-1 before building.

### AD-8 — Durable store engine: SQLite behind one open helper; Turso is a spike [OPERATOR 2026-12-18, option D]
- **Binds:** E43 (builds the helper), E36 (uses the existing log connection), later epics adding a standalone store.
- **Prevents:** Two storage engines entering the closure unmeasured; each new standalone store reinventing pragmas, permissions and crash handling; E36 waiting on E43.
- **Rule:** All durable SQLite in this initiative uses rusqlite (version in Stack). **Scope split:** E36's checkpoint tables live in the existing Transparency Log database and are opened by the existing log adapter (`crates/maos-iac/src/adapter/transparency_log.rs`); E36 does not use the new helper. Every **new standalone store** (E43's task store first) is opened only through one helper, built in E43's first store story and published in that story's design before any other epic needs it. **Contract of the helper:** WAL, `synchronous=FULL` verified after set (as `egress_attempt.rs:62-70`), mode 0600, one writer per file. **What fences the store** (the next open refuses until an operator clears it): a failed commit or fsync after the caller was told to expect durability, a failed directory sync on create or rename, and a failed `synchronous` verification. Ordinary busy, constraint or read errors do not fence. The helper exposes crash-injection points for OKR-7's suite. It is the only place naming the engine, so a later swap is local. Turso stays a spike with a trigger (Explicitly deferred decisions).
- **Why:** option D below, confirmed by the operator. OKR-7 Excellent (kill at every write boundary) needs a store whose durability is already proven here; INV-4 needs the standalone verifiers to keep reading plain SQLite and JSON.

**Options for AD-8 (operator's "turso if cheap, else sqlite")**

| Option | Cost | Rules out | Fit |
|---|---|---|---|
| **A. SQLite everywhere, status quo** | None now. `RUSTSEC-2026-0459` (bundled C SQLite below 3.54.0) stays an accepted exception until a rusqlite bump of 7+ crates (`deny.toml:18-30`) | Concurrent writers (not needed) | Meets every OKR as is |
| **B. Turso for the new task store only** | A second engine in the closure; async API unlike rusqlite's, so two code and test patterns; backup API is stubbed (`COMPAT.md`, Backup API), so the store needs its own backup; multi-process WAL coordination is experimental (`.tshm`); not 1.0 | Mixed Turso and SQLite on one file in several processes ("not supported"); resting INV-11 and OKR-7 evidence on a pre-1.0 engine | Possible later; file format is SQLite's, so reversible |
| **C. Turso everywhere** | 812 `rusqlite::` or `Connection::open` lines in 11 crates including 8 files in the gated kernel crate (a re-pin, an I9 scan, and AD-1 ledger entries); the audit and CLI backup paths use the missing backup API (`maos-audit`, `maos-cli` enable rusqlite `backup`); CLI-plus-daemon multi-process access to the live log | Doing it inside this initiative's size | Not recommended |
| **D. A, behind one helper, Turso as measured spike (the lean)** | One small helper (about one story, folded into E43's first store story) | Nothing; keeps B reachable | Matches "use SQLite if already well used and the switch is too much" |

**Facts behind the options.**
- *Measured in this repo at `4ab2e1df`:* rusqlite 0.31 (locked 0.31.0, libsqlite3-sys 0.28.0, bundled) is a dependency of 11 crates plus `xtask` (`maos-audit`, `maos-bench`, `maos-bin`, `maos-cli`, `maos-cohort`, `maos-escape-detector`, `maos-iac`, `maos-journey-test`, `maos-kernel-core`, `maos-loom-lite`, `maos-siem`); 812 call lines; WAL and `synchronous=FULL` are relied on by the log and the egress-attempt journal; the `backup` feature is used by `maos-audit` and `maos-cli`; `deny.toml` carries the bundled-SQLite advisory exception.
- *Verified from the Turso project, fetched 2026-12-18:* MIT licence; "compatible with SQLite at the SQL dialect, file format, and C API levels, and existing SQLite database files work as-is"; tracks SQLite 3.50.4; "we have not yet reached 1.0 ... keep independent backups"; `PRAGMA synchronous` supports OFF, NORMAL and FULL (not EXTRA); the SQLite backup API is not implemented (stubs); same-connection second write statement returns `SQLITE_BUSY`; "we don't support mixed SQLite and Turso in multi-process scenarios"; multi-process WAL coordination listed as experimental; Rust crate `turso` with an async builder API.
- *From a secondary source, not the project:* latest stable v0.8.4 on 2026-11-20 with 0.9 pre-releases; Supabase announced it was acquiring Turso on 2026-10-02 with MIT retained.
- *Not verified (no builds allowed):* the dependency closure and weight of the `turso` crate, whether `cargo-deny` and the air-gap build accept it, crash-safety evidence for `synchronous=FULL` under power loss, whether a synchronous Rust API exists.

### AD-9 — The task store owns accept; store first, then log, then deliver
- **Binds:** E43 (builds), E35 (idempotency fixes absorbed here), E39, E42 (read state), E40.
- **Prevents:** A cheap fix to the accept and key rows that E43 then tears out; two writers of `task.*` rows; a crash window between accept and key.
- **Rule:** After E43's first store story, only the task store writes task, idempotency-key and A2A `messageId` records, in **one transaction with fsync before the caller is answered**. The log row `task.<id>:accepted` (task id and actor, no text, INV-11) follows the store commit and precedes anything reaching the Spirit (I2 governs delivery and is unchanged). Task text is sealed at rest and is included in erasure and `maos purge`. **Recovery reconciles the acceptance row:** a crash after the store commit and before `task.<id>:accepted` leaves a durable task with no row; at boot, before resuming any task, recovery writes the missing row idempotently by task id (a second attempt is a no-op), and only then re-runs or fails the task. That crash boundary is in the ordering model and the crash-injection suite. Interrupted tasks leave `interrupted` only by an explicit outcome: re-run (only for tasks a declared policy allows) or failed with a typed reason. The two idempotency gaps (`crates/maos-bin/src/directed_task.rs:917-935`, `:745-760`) close here, not in E35.
- **Why:** OKR-7 Passable (100% explicit outcome, 0 duplicates in the suite) needs the single transaction. The meaning of "duplicate" is PRD OQ-17, decided at E43 inception; this rule fixes the mechanism, not that definition. E43's ordering model checks store-first and the acceptance-row crash boundary before the design settles.

### AD-10 — Checkpoints are tree heads computed off the hot path; witness failure is visible
- **Binds:** E36, E37, E43 (model), E35 (outbound for the witness client).
- **Prevents:** Per-row signatures; signing work on the log-before-deliver path; a claim of witnessing that did not happen.
- **Rule:** A checkpoint is a signed head over a Merkle tree computed at checkpoint time from committed rows, never inside the append transaction. The text format is the C2SP checkpoint note; the signed bytes are the note body, and the note's signature lines are the AD-2 signature list. Rows are not signed. **E36 owns the day-one checkpoint encoding and an offline verifier fixture** (a checkpoint with Ed25519 signature lines and its expected verdicts). **E37 adds witness cosignature lines and ML-DSA-44 and must verify E36's fixture unchanged.** An unwitnessed checkpoint is marked `not externally witnessed` in the artifact and in the bundle and is never reported as witnessed (INV-5). Offline mode writes a checkpoint file for later cosigning and imports a cosigned note; the verifier needs no network (INV-4). Retention (six months or more, bounded disk) refuses to expire below the floor.
- **Why:** OKR-2 Passable (verify to the latest checkpoint) and Good (cosignature, truncated tail detected in test); the log write latency counter-metric stays untouched because the delivery path is unchanged. Checkpoint interval and the compact tree representation are E36's to set.

### AD-11 — Every control declares its failure mode in one machine-checked table
- **Binds:** all epics; table and minimum check built in E35's first control story, coverage completed in E42.
- **Prevents:** A control that fails open without saying so; a fault-injection claim with no list to check it against.
- **Rule:** One file lists each control (outbound, budget, door authentication, PDP, approval hold, halt, stop, log write, checkpoint, task store write, pin store, KMS, consent, skill admission, witness), its failure mode and the test that injects the fault. The failure mode is **closed**: a control that cannot decide refuses the action it guards (INV-5). The one recorded exception is the witness: unreachable, the Host keeps working and logging, marks those checkpoints not externally witnessed and never claims witnessing. Any other mode needs an operator ruling. A story that adds or changes a control edits its row in the same story. **E35's first control story creates the canonical table, fixes its path and lands the minimum `xtask` check** (a control with no row or no named test fails). E42 completes fault-injection coverage across all rows.
- **Why:** INV-5; OKR-1 Excellent (all held by a fault-injection test in CI).

### AD-12 — Golden sets and evaluators are committed first and frozen
- **Binds:** E38, E39, E40 (the shared real-case set); E42 (halt set); E44 (setup check); rule for all epics.
- **Prevents:** Grading a key result with an evaluator whose expected outcomes were chosen after seeing results.
- **Rule:** A golden set is a versioned fixture directory with a manifest, under `crates/maos-eval/fixtures/` (the existing corpus convention, `xtask check-corpus`). Its commit precedes the first story of the first epic that moves the key result; an `xtask` check compares the commit order and refuses a modified frozen set without a new version. **The shared real-case set for OKR-3 is declared before E38's first story**, because E38 is the first epic that moves OKR-3; E39 and E40 add cases only as new versions. An LLM judge scores against the set and the operator and a user score the same cases; the three scores are recorded at E40's exit.
- **Why:** INV-8; OKR-3, OKR-5, OKR-8 are graded this way. The user judge is an operator-named human, not an outside user (Assumptions).

### AD-13 — Halt carry and stop share one vocabulary and one mechanism
- **Binds:** E39 (carry), E42 (measure, build the stop path), E40 (registry quarantine), E35 (door).
- **Prevents:** Three protocol faces each inventing a halt state; a stop that waits on a poll tick; a registry quarantine that takes a different path from an operator revocation.
- **Rule:** One mapping table, owned by E39, maps a recorded halt for a task to A2A `TASK_STATE_INPUT_REQUIRED` with extension metadata, MCP `input_required`, and ACP `requires_action` once v2 freezes; none of these names a lack-of-evidence state and the table says so. A **stop** is one host-side sequence: revoke tokens (use-time verify already refuses), cancel the in-flight provider, MCP or Worker call, and kill the Worker if bound. Operator revocation, a budget deny and a registry quarantine all call it. Each step declares a worst-case time; their sum is the **declared bound**, a design number. The CI stop-latency harness separately measures the **end-to-end P99** from revocation to no further effect, including a call already in flight. E42 publishes both, and OKR-6 is judged on the measured P99 against its bands (1 s Good, 100 ms Excellent), never on the declared sum.
- **Why:** OKR-6 Passable (measured, declared), Good (P99 at most 1 s), Excellent (100 ms) cannot be met by a stop that waits on a polling interval larger than the target; the use-time check (`crates/maos-kernel-core/src/capability/mod.rs:417`) runs before an external call, not during it, so cancellation is host-side. If cancellation needs a kernel signal, AD-1 applies.

### AD-14 — Skill and tool manifests are separate signed documents; narrowing happens at mint
- **Binds:** E41 (builds), E38 (MCP and container tool admission), E39.
- **Prevents:** A second Spirit-manifest bump (AD-6); a skill gaining reach by being admitted unsigned; narrowing implemented in the kernel by default.
- **Rule:** A skill or MCP server is admitted only with a manifest document (own schema id, `maos.skill-manifest.v1` or similar) signed with the AD-2 signature list and declaring capabilities; unsigned is refused and logged. **For the duration of a mediated tool invocation, the invocation holds only authority within the manifest**: it is given a narrowed token at the mint seam in `maos-bin` (the pattern of per-Spirit PDP subjects, 24.5) and the Spirit's broader token is not usable by that invocation. The runtime test the PRD names applies to a mediated tool and to a WASM guest: a call outside the manifest is refused. Skills inside a CLI Worker, which MAOS cannot observe, are outside this decision (deferred to E41, below).
- **Why:** OKR-4 Passable (100% for mediated tools) and Good (narrowing for mediated tools and WASM). The admission log alone cannot show the broader token is unusable, so the runtime refusal test is the evidence, not the log. Excellent (CLI Workers) is E41's inception decision.

### AD-15 — One configuration file, additive keys, absent means closed
- **Binds:** E35, E36, E37, E38, E44.
- **Prevents:** Per-epic environment variables and ad hoc files; E44 assembling an environment from a dozen formats.
- **Rule:** New operator-facing settings (outbound endpoint classes, default budget, off-host door, retention floor, witness list, signature policy, image lock) are additive keys in the host configuration file (ADR-071). An absent key means the closed behaviour; a configured but unsupported key fails boot (the A2A listener's rule). **One recorded exception (SQ-4, operator 2026-12-18):** in v1.2.0 an absent `budget_refusal` key means warn, not refuse; the release after v1.2.0 makes its absence closed. No other key may default open; E35's design checks this in code (its AD-17). The operator confirmed on 2026-12-18 (E35 design E35-Q1) that the other closings E35 brings at upgrade (installed Spirits without an anchored pin, undeclared private or loopback endpoints, Worker requests with no output cap and no price-row ceiling) get no warning release; `maos preflight --upgrade` reports each, with its fix, before the operator switches binaries. The setup output (E44) is expressed in these keys; how it is produced is E44's decision.
- **Why:** INV-5; OKR-8 (setup time depends on there being one place to configure).

## Consistency conventions

| Concern | Convention |
|---|---|
| Naming | Crates `maos-<noun>`; log rows `<noun>.<id>:<state>`; typed refusals snake_case, registered in `docs/errors/error-catalog.json`; schema ids `maos.<thing>.v<N>` |
| IDs | Task ids ULIDs; keys are SHA-256 over principal, Spirit and key; key ids in signatures name the key, never the holder |
| Times | UTC; log timestamps are host wall clock nanoseconds (as today); no timezone in artifacts |
| Versions | Additive within a version; N-1 readable; a breaking change is a new id with a dual-read window (AD-6) |
| Errors | Typed code plus one-line cause; no payload text in an error crossing a trust boundary |
| Durable files | AD-8 helper for SQLite; the `maos-persistence` pattern for small JSON state |
| Logging | Payloads redacted before insert; task text and prompts never in the signed log (INV-11) |
| Config | AD-15 |
| Auth | Operator: AD-4. Callers from other substrates: external origin, consent chain, never door authority |
| Mutation | A state change that can be retried carries an idempotency key; the store owns it (AD-9) |
| Tests | One planted failure per acceptance criterion (proof contract); a story names the key result or invariant it moves (INV-7) |
| Docs | A story that closes or opens a claim edits the `RELEASE-HOLDS.md` row in the same story (INV-6) |
| Gates | A new cross-epic rule ships with an `xtask` check in the story that introduces it |
| ADRs | One ADR per AD, numbered from ADR-074; the spine cites, never copies |

## Stack

Versions below are the live project's, read at `4ab2e1df` (Cargo.lock, `rust-toolchain.toml`, `deny.toml`), unless marked.

| Name | Version | Source |
|---|---|---|
| Rust toolchain | 1.100.0 | `rust-toolchain.toml` |
| tokio | 1.53.3 | `Cargo.lock` |
| rustls (ring) | 0.23.46 / ring 0.17.14 | `Cargo.lock` |
| ed25519-dalek | 3.0.0 | `Cargo.lock` |
| cedar-policy | 4.11.2 | `Cargo.lock` |
| wasmtime | 48.0.11 | `Cargo.lock` |
| rusqlite / libsqlite3-sys | 0.31.0 / 0.28.0 (bundled; advisory exception `RUSTSEC-2026-0459`) | `Cargo.lock`, `deny.toml:18-30` |
| tokei | 14.0.0 (gate) | `xtask/src/kloc_check.rs` |
| Spirit ABI / manifest schema / WIT | 1 / 9 / `maos:spirit@2.4.0` | `crates/maos-spirit-abi/src/lib.rs:134`, `wit/spirit.wit:36` |
| MCP | 2026-07-28 (client implemented) | `crates/maos-mcp/src/transport/streamable_http.rs:29` |
| A2A | 1.0.x | report [241], verified [296] |
| ACP | v1 (v2 preview of 2026-11-20 not frozen) | report [234], [235] |
| C2SP checkpoint and witness formats; ML-DSA-44 cosignature | editor's copies; not re-fetched this run | report [288], [290], [291] |
| Turso (spike only, AD-8) | `turso` crate, stable v0.8.4 per a secondary source; project not 1.0 | project README and COMPAT, fetched 2026-12-18 |

Protocol versions other than the repository's own are as the research report verified them (Assumptions). New dependencies (a Merkle or note library, an ML-DSA implementation, an OCI tool, an SMT solver for Cedar's compiler, an ACP SDK) each need an operator ruling before the story that adds them (DEP-1, `check_dependency_closure`, `check_export_control`, air-gap shape); the spine prefers implementing the small pieces (note format, tree) over importing.

## Structural seed and operations

**Deployment and environments.** Unchanged shapes: one-process host, systemd, Compose, one-replica Helm. Feature shapes stay `network`, `online-adapters`, `air-gap`; the air-gap build must still compile after every epic (E29.6 found an integration blind spot; a compile of the five feature shapes is part of each epic exit).

**Operational envelope.**

| Concern | Envelope |
|---|---|
| Kernel size | AD-1 ledger; alarm 23,000 may be crossed, ceiling 24,000 |
| Log write latency and disk | Counter-metric to OKR-2: checkpoint work off the append path; retention floor with a bound; a retention story states the disk bound |
| Setup time | Counter-metric to OKR-1, OKR-2: hardening may not add a manual setup step (OKR-8) |
| Spend | Budgets fail closed (AD-5); paid evaluation needs operator approval, with a spend cap named before the run |
| Pre-ship verification | Each epic exits through a hermetic journey, as E23 to E26 did; hosted CI, release and cloud-account evidence are operator approvals separate from epic status |
| Backups | The task store and checkpoint tables are covered by the existing backup and purge paths or state why not (AD-8 notes the Turso backup gap) |
| Review | Trust-boundary paths owe one other-family review (proof contract): door, MCP face, container form, signature envelope, task store |

**Minimal scaffold.** New crates beside existing ones: `crates/maos-tlog`, `crates/maos-task-store`; new fixtures under `crates/maos-eval/fixtures/`; new ADRs under `docs/adr/`; a control table under `docs/` (path fixed by E35's first control story); schemas under `schemas/`; verifiers under `tools/`. Names are provisional until each epic's design (Assumptions).

**Core entities (names and relationships only).**

```mermaid
erDiagram
  HOST ||--o{ SPIRIT : runs
  SPIRIT ||--o{ DIRECTED_TASK : receives
  DIRECTED_TASK ||--|| TASK_RECORD : "state and text, store"
  DIRECTED_TASK ||--o{ LOG_ROW : "joined by task id"
  LOG_ROW }o--|| CHECKPOINT : "covered by"
  CHECKPOINT ||--o{ COSIGNATURE : "witnessed by"
  CHECKPOINT ||--o{ EVIDENCE_BUNDLE : "included in"
  SPIRIT }o--o| FOREIGN_AGENT : "may be"
  SPIRIT ||--o{ SKILL_OR_TOOL : admits
  SKILL_OR_TOOL ||--|| MANIFEST : "signed by publisher"
  SPIRIT ||--o| BUDGET : "metered by"
```

## Contract index

Contracts are owned inside the named epic's own technical design; the spine fixes ownership and status only.

| Contract | Status | Owning epic | Canonical path |
|---|---|---|---|
| Signature object, Ed25519 signing and verification, algorithm policy | Fixed here (AD-2); type delivered day one | E36 | `crates/maos-audit/` |
| ML-DSA-44 verification and signing option | To design | E37 | `crates/maos-audit/` |
| Audit segment and bundle schema v2 | To design | E37 | `schemas/audit-bundle.schema.json`, `crates/maos-audit/src/segment.rs` |
| Checkpoint note encoding and offline verifier fixture | Fixed here (AD-10); to design | E36 | `crates/maos-tlog/` (new), `tools/` |
| Witness cosignature lines and exchange (must verify E36's fixture unchanged) | To design | E37 | `crates/maos-tlog/` (new) |
| Publisher-pin contract (who may publish and run a Spirit; pin location and signing), consumed at admission | Designed (E35 C-6, AD-22) | E35 (owner); E38 and E41 consume | Operator pins file named by `publisher_pins_file`; `crates/maos-bin/src/publisher_trust.rs`; [E35 contract.yaml](../tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml) `publisher_trust` |
| Store opening helper (AD-8 contract) | Fixed here; to design | E43 | `crates/maos-persistence/` or `crates/maos-task-store/` |
| Task store schema and state machine | To design | E43 | `crates/maos-task-store/` (new) |
| Task state read API (halt carry, stop) | To design | E43, read by E39, E42 | `crates/maos-bin/src/directed_task.rs` (today) |
| Spirit manifest schema 10, `[cli_wrapper]` 3, WIT 2.5.0 | To design | E38 (first story) | `crates/maos-spirit-abi/`, `crates/maos-manifest/`, `wit/spirit.wit` |
| Container Spirit launch plan and shim protocol | To design | E38 | `crates/maos-host/`, `crates/maos-bin/` |
| Skill and tool manifest | To design | E41 | `crates/maos-skill/` |
| Halt mapping table and A2A extension URI | To design | E39 | `crates/maos-a2a-http/` |
| Stop sequence and declared bound | To design | E42 | `crates/maos-bin/` |
| Control table and its minimum check | Designed (E35 C-1, AD-16) | E35 (first control story); E42 completes coverage | `docs/controls/failure-modes.toml`; `cargo xtask check-failure-modes`; [E35 contract.yaml](../tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml) `failure_mode_table` |
| Operator door off-host API | Existing contract, amended; designed (E35 C-5, AD-21) | E35 | `docs/adr/ADR-062-mutating-operator-surface.md`; E35 contract.yaml `operator_door_remote` |
| Shared TLS listener and `TlsFace` (off-host faces) | Designed (E35 C-5, AD-21) | E35 (builds); E39 consumes | `crates/maos-bin/src/tls_listener.rs`; E35 contract.yaml `tls_listener` |
| Host configuration keys | Existing file, additive; shape designed (E35 C-2, AD-17) | each epic | `docs/adr/ADR-071-host-configuration-file.md`, `crates/maos-bin/src/host_config.rs`; E35 contract.yaml `host_configuration` |
| Shared real-case golden set (OKR-3) | To declare before E38's first story | E38 (E39, E40 add versions) | `crates/maos-eval/fixtures/` |
| Halt golden set (OKR-5), setup-check set (OKR-8) | To declare before the first story of E42, E44 | E42, E44 | `crates/maos-eval/fixtures/` |
| Exported Spirit image and A2A card | To design | E40 | `packaging/`, `crates/maos-spirit-cli/` |

## Capability map

| Epic | Location | Governing decisions |
|---|---|---|
| E35 Claims that hold | `maos-bin` (`main.rs`, `budget_control.rs`, `installed_spirits.rs`, `operator_door.rs`), `maos-control`, `maos-domain` (`outbound.rs`), `maos-registry`, `maos-spirit-cli` | AD-1 (forecast 0 per the E35 design), AD-3, AD-4, AD-5, AD-11 (creates the table), AD-15; slice evidence below |
| E36 Evidence core | `maos-tlog` (new), `maos-iac` (log tables, rotation), `maos-audit`, `maos-cli`, `.github/workflows` | AD-2, AD-8 (existing log connection), AD-10, AD-15 |
| E37 Anchor, algorithms, tail | `maos-tlog`, `maos-audit`, `schemas/`, `tools/verify-*`, `docs/invariants` | AD-2, AD-3, AD-6 (audit v2), AD-10, AD-15 |
| E38 Host foreign agents | `maos-manifest`, `maos-spirit-abi`, `wit/`, `maos-wasm-host`, `maos-acp`, `maos-host`, `maos-bin`, `maos-egress` | AD-1, AD-3, AD-5, AD-6, AD-7, AD-14 |
| E39 Reachable from other substrates | `maos-mcp` (or `maos-mcp-server`), `maos-a2a-http`, `maos-bin`, `maos-sso`, `maos-secrets` | AD-3, AD-4, AD-9 (state read), AD-12, AD-13 |
| E40 Export and registry | `maos-spirit-cli`, `packaging/`, `.github/workflows/container.yml`, a registry adapter | AD-2, AD-3, AD-7 (exported artifact says it leaves governance), AD-13 (quarantine is a stop) |
| E41 Signed, scoped skills and tools | `maos-skill`, `maos-registry`, `maos-mcp`, `maos-bin` | AD-1 (tail), AD-2, AD-14 |
| E42 Measured oversight | `maos-eval`, `maos-bench`, `maos-bin`, `maos-providers`, `maos-mcp`, docs | AD-1 (tail), AD-11, AD-12, AD-13 |
| E43 Durable tasks and checked ordering | `maos-task-store` (new), `maos-bin` (`directed_task.rs`, `purge.rs`, `delegation.rs`), `maos-pdp`, `docs/formal/` (new) | AD-8 (builds the helper), AD-9, AD-10 (model), AD-11 row |
| E44 Assisted setup | Mechanism and artifacts are E44's inception decisions (PRD OQ-1 to OQ-3) | Output must satisfy AD-4 (default off), AD-5 (explicit default budget), AD-15 (host configuration keys), AD-12 (golden set); bootstrap deferred |

**E35 claim slices, release-hold evidence and witness** (each slice cites the row it closes or opens and the re-derived witness it owes, INV-6; the idempotency claims stay with E43):

| E35 slice | Hold row it moves | Re-derived witness |
|---|---|---|
| Outbound on every path | `RELEASE-HOLDS.md` 23-0.b, 23-0b.a (`:217-220`) | A test that each provider, registry and MCP path refuses a non-vetted address, plus the AD-3 gate failing a planted unrouted connect |
| Authenticated operator at an off-host door | 23-2.a (`:241`), B1 and B2 (`:143-144`) | A test that an off-host request with a bearer and no assertion is refused, and that the door refuses to bind off-host without SSO |
| Every Spirit metered | New row to open (the unbudgeted case is not a hold row today); it records v1.2.0's default-off refusal as a claim boundary | A test that a Spirit with no budget entry does not start with the refusal on and starts with a warning row with it off, that a zero-budget Spirit refuses a paid attempt, and that a CLI Worker's over-budget provider call is refused at the egress proxy |
| Publisher pin resists a registry-root writer | Row 17 and 22-9.f (`:127`, `:203`) | A test that rewriting both package and pin file in the registry root is refused at boot |
| Validation guarantees launch | K5 (`:179`) | A parity test that a package `validate` accepts launches on the same Host, including the provider-pin, yank and runner-compile checks |

## Explicitly deferred decisions

| Decision | Owning epic | Trigger to revisit |
|---|---|---|
| E44 bootstrap: how an agent helps before a Host exists (candidate: a skill other agents follow, interactively, with defaults); what "connection red tapes" means (PRD OQ-1, OQ-2, OQ-3) | E44 | E44 inception; Winston settles, E44 sized then |
| Turso for any store (AD-8) | E43 first, then a later initiative | Turso reaches 1.0, implements the backup API, and offers a synchronous Rust API; then a measured spike on the task store behind the AD-8 helper |
| rusqlite 0.39 bump closing `RUSTSEC-2026-0459` | Unowned today (`deny.toml`) | Operator files it; independent of this initiative |
| Meaning of a duplicate after a crash (PRD OQ-17); re-run policy flags (OQ-9) | E43 | E43 inception |
| Checkpoint interval, tree representation, witness protocol details | E36, E37 | Each epic's design |
| ML-DSA-44 library and its ruling; export notes | E37 | Before E37's algorithm story |
| Which witness to test against (PRD OQ-10) | E37 | Before E37 |
| Container image attestation form (use the signed image lock or add cosign checks) | E38 | E38 design; AD-1 if it needs a kernel line |
| ACP v2 support (PRD OQ-13) | E38 or later | v2 freezes |
| MCP server tool surface and OAuth server shape | E39 | E39 design |
| Cloud registry to implement first (OQ-13) | E40 | Before E40 |
| Skill signature extension proposal to the Agent Skills project | E41 | After the manifest schema settles |
| Narrowing for skills inside CLI Workers (OQ-11) | E41 | E41 design |
| Halt benchmark and "reference Spirit" (OQ-5) | E42 | Before E42; no spend before |
| Stop bound figures and per-step worst cases | E42 | E42 design |
| Per-epic story counts and the E40 and E43 splits (OQ-16) | E40, E43 | Their inceptions |
| OKR-4 Excellent: skills inside CLI Workers (observation mechanism, or refuse them, or accept Good as the ceiling) | E41 | E41 inception (operator, 2026-12-18) |
| Size-optimisation work items for AD-1 | The epic that grows the kernel | Its first kernel forecast |
| Hosted CI, release and cloud accounts | Operator | Each epic exit |

## Open questions

| # | Question | Who | Needed by |
|---|---|---|---|
| SQ-1 | OKR-6 Excellent (P99 at most 100 ms) is unverified as reachable: it depends on cancelling an in-flight provider call; measure in E42's first story before committing | Winston, operator | E42 inception |
| SQ-2 | `README.md:170` reports the kernel at 22,143; correct it (documentation fix outside any epic) | Operator | Before the first kernel ledger entry |
| SQ-3 | AD-6 puts the audit v2 schemas in E37 and the Spirit manifest bump in E38's first story, both inside v1.2.0. Confirm the release carries both | Operator | Before E37 |
| SQ-4 | **Closed.** Decision (operator 2026-12-18, E35 epic Notes, "spine SQ-4"): one release of warning. In v1.2.0 a Spirit with no budget entry starts with a warning and a log row and the refusal is off by default; the release after v1.2.0 refuses by default. AD-5 and AD-15 amended | Operator | Closed 2026-12-18 |
| SQ-5 | **Closed.** Decision (operator 2026-12-18, E35 epic Notes, "spine SQ-5"): CLI Workers' provider spend is held to a budget at the egress proxy, not only observed; the budget precondition holds unchanged for the first-party cast and for Spirits started by `maos run`. AD-5 amended; mechanism in the E35 design (AD-19, AD-20) | Operator | Closed 2026-12-18 |
| SQ-6 | **Closed.** Decision (operator 2026-12-18, E35 epic Notes, "PRD OQ-6, spine SQ-6"): the kernel ruling is recorded as a dated amendment to ADR-069 with a decisions record in `_bmad-output/planning-artifacts/`; each story that grows the kernel brings its own delta to zero or below in the same story; re-homing and removal of kernel production code count, compaction in place does not; measured as the gate measures (tokei). AD-1 amended. Writing the ADR-069 amendment stays the operator's touch point, owed before the first positive-delta story | Operator | Closed 2026-12-18 |

## Assumptions

- [ASSUMPTION: New crates `maos-tlog` and `maos-task-store` are preferable to growing `maos-audit` and `maos-persistence`; E36 and E43 may choose differently with a note.]
- [ASSUMPTION: Turso's dependency closure, synchronous Rust API and crash-safety under power loss were not measured; the Turso version and acquisition facts come from a secondary source (AD-8 options).]
- [ASSUMPTION: The kernel measurement used for AD-1 is the retrospectives' 22,919; the gate's own run (`xtask kloc-check`) was not run.]
- [ASSUMPTION: The "user" judge in OKR-3 is an operator-named human, not an outside user (PRD OQ-14).]
- [ASSUMPTION: A container image can be admitted through the existing T3 image lock without a kernel change; if not, AD-1 applies at E38.]
- [ASSUMPTION: The stop sequence (AD-13) can be built host-side; a kernel cancellation signal is not required.]
- [ASSUMPTION: Protocol versions other than the repository's own are as the research report states them.]
- [ASSUMPTION: The independent review (one separate reviewer, twelve findings) was the only review run; no further reviewers.]
- Resolved 2026-12-18 (E35 design, AD-19): a Spirit with no paid calls carries an explicit zero budget; the policy accepts a zero limit and the guard refuses every paid attempt under it before any reservation.
