---
title: "MAOS next initiative: architecture and effort for seven capabilities"
template: solution-design
version: 1.0.0
category: decisions
description: "Human-facing technical RFC and proposal for ARB, partner team, or client sign-off."
not_for: "Terse coding-agent build substrate (`arch-spine`); recording a single settled choice (`decision-record`); comparing outside vendors (`tech-evaluation`)."
agents: [bmad-agent-architect]
status: final
created: "2026-12-18"
updated: "2026-12-18"
reviewed: "Standard depth: one combined inline pass (rubric, fresh reader, calibration arithmetic); no subagent reviewers (internal stakes)"
mode: freeform
headless: true
code_revision: 4ab2e1df
sources:
  - _bmad-output/initiative-maos/initiative-maos.md
  - _bmad-output/initiative-maos/research-agent-substrate-landscape-and-maos-next/research-agent-substrate-landscape-and-maos-next.md
  - _bmad-output/initiative-maos/research-agent-substrate-landscape-and-maos-next/digests/part-a-capability-inventory.md
  - _bmad-output/initiative-maos/research-agent-substrate-landscape-and-maos-next/digests/part-a-goal-audit.md
  - _bmad-output/initiative-maos/research-agent-substrate-landscape-and-maos-next/digests/part-a-deepen-journal.md
  - _bmad-output/initiative-maos/research-agent-substrate-landscape-and-maos-next/digests/part-a-deepen-tasks.md
  - _bmad-output/initiative-maos/research-agent-substrate-landscape-and-maos-next/digests/part-a-deepen-log.md
  - _bmad-output/initiative-maos/tickets/tickets.toml
  - _bmad-output/initiative-maos/tickets/epic-23-standards-interop-w8/epic-23-standards-interop-w8-retrospective.md
  - _bmad-output/initiative-maos/tickets/epic-24-multi-operator-control-plane-w9/epic-24-multi-operator-control-plane-w9-retrospective.md
  - _bmad-output/initiative-maos/tickets/epic-29-residual-closure/epic-29-residual-closure-retrospective.md
  - _bmad-output/initiative-maos/tickets/epic-31-model-identity-and-profiles/epic-31-model-identity-and-profiles.md
  - _bmad-output/planning-artifacts/architecture-maos-minimal-opus/index.md
  - docs/adr/ADR-069-kernel-core-envelope-through-v1.md
  - docs/testing/proof-contract.md
  - RELEASE-HOLDS.md
  - STABILITY.md
  - xtask/kloc.toml
  - docs/invariants/I1.md
  - docs/invariants/I2.md
  - docs/invariants/I4.md
---

# MAOS next initiative: architecture and effort for seven capabilities

## Table of Contents

- [Executive summary](#executive-summary)
- [Problem and constraints](#problem-and-constraints)
- [Options considered](#options-considered)
- [Proposed solution](#proposed-solution)
  - [Shared contracts the seven must not diverge on](#shared-contracts-the-seven-must-not-diverge-on)
  - [Per-capability architecture](#per-capability-architecture)
  - [Version and schema bumps](#version-and-schema-bumps)
- [Integration and data flows](#integration-and-data-flows)
- [Operational and security posture](#operational-and-security-posture)
- [Rollout and risks](#rollout-and-risks)
- [Cost and effort](#cost-and-effort)
  - [Calibration from delivered work](#calibration-from-delivered-work)
  - [Effort by capability](#effort-by-capability)
  - [Kernel crate budget](#kernel-crate-budget)
  - [Cheap first slices and long tails](#cheap-first-slices-and-long-tails)
  - [Dependencies, order and parallel lanes](#dependencies-order-and-parallel-lanes)
  - [What would move the estimate](#what-would-move-the-estimate)
- [Open questions](#open-questions)
- [Assumptions](#assumptions)

## Executive summary

> **Decision requested.** Approve the seven capabilities (research items C2-1, 2, 3, 5, 6, 7, 9) as one initiative of **about 78 stories, roughly 13 epic-equivalents** (range 57 to 106 stories, 9.5 to 17.7), built in three waves across four lanes, under a **zero-growth stance for `maos-kernel-core`**. Rule on the kernel stance (DEC-1) before any story starts.

**What the numbers say.** Epics 23 to 30 delivered 37 stories. Taken together, this initiative is about two to three times that. Capability 3 (Composable Host, 19 stories) and capability 2 (complete evidence, 17 stories) are each larger than Epic 23 (11 stories), the biggest epic MAOS has finished, and carry the least certain scope. They should be split into three epics each, not filed as one. Capability 9 (checked ordering invariants) is the smallest (6 stories). Capability 1 (close the holes) is the cheapest per unit of credibility and gates the rest.

**The most important correction to the research report.** The report puts the kernel crate 857 lines from its alarm (22,143 recorded in `README.md:170`). That figure is the one at the 2026-11-24 ruling. Epic 23 spent +725 of it (the forecast was +226 to +427 for the kernel, and the measured result was +656 for story 23.9), and Epics 24 and 25 added 51 more. The retrospectives record **22,919**; my own `tokei` run over the same crate measured 22,948 (not the gate's exact invocation). **Headroom to the alarm is about 52 to 81 lines, and to the 24,000 ceiling about 1,052 to 1,081.** Only one of the seven capabilities (C2-6, the in-flight stop) has a plausible hard need for kernel code, and two more (C2-3 container form, C2-5 token narrowing) have a tail risk. Everything else sits in `maos-bin`, `maos-iac`, `maos-audit`, `maos-registry` and new crates. Any kernel edit, even line-neutral, moves the exact pin in `xtask/kernel-core-baseline.toml` and forces a re-pin and an I9 scan record.

**Recommended order.** Wave 1: capability 1 (outbound, metering, pin, validation), capability 7 (durable tasks, which also absorbs the two idempotency gaps from capability 1), capability 2's first half (checkpoints, replay verification, retention, SBOM/SLSA) and the Cedar half of capability 9, in four parallel lanes. Wave 2: anchoring and the algorithm set (capability 2, needs outbound policy), the inward half of capability 3 (container form, ACP client, WASM imports), capability 5, and measured stop (capability 6). Wave 3: the outward half of capability 3 (MCP server face, OAuth, A2A conformance, halt carry, export, cloud registry), the halt benchmark, and the witness-gap tail.

**Confidence.** Medium overall. High on capabilities 1, 7 and 9 (every seam already exists in code I read), medium on 2 and 6, low to medium on 3 and 5. Three calls carry most of the risk: the size of capability 3, whether capability 6 needs the kernel, and whether the WASM model import can be added without a ruling on a WIT revision. See [What would move the estimate](#what-would-move-the-estimate).

**What this document is not.** It is an effort and boundary assessment for ordering and sizing. It does not replace the initiative PRD (being drafted in parallel by John) or the per-epic technical designs. Requirement ids for the new work do not exist yet; this document names capabilities `C2-n` after the research report's list and decisions `DEC-n`.

## Problem and constraints

**Driver.** The operator chose seven capabilities from the research report's recommended list and asked for an effort assessment grounded in live code, good enough to order and size the work. The report did not estimate effort and said so (open question 7).

**Who is affected.** Operators running a MAOS Host (the claims in `RELEASE-HOLDS.md` are theirs to rely on); third-party Spirit and tool authors (extensibility axis); and downstream verifiers of MAOS evidence.

**Out of scope on purpose.** First-outside-user work (C2-4), workload identity and delegation chains (C2-8), and the spikes list (C2-10). Enterprise breadth (SAML, SCIM, HA), a MAOS marketplace or builder, a MAOS-only receipt format and per-row post-quantum signatures stay deferred or dropped, as the report's C3 says. The external penetration test stays a claim boundary.

**Binding constraints** (existing records, not redefined here):

| Handle | Constraint | Source |
|---|---|---|
| **KRN-1 — Kernel envelope** | `maos-kernel-core` production code at most 24,000 tokei lines, alarm at 23,000; beyond is an operator decision, not a grant. Exact pin of per-file hashes besides. | `xtask/kloc.toml:6`; `docs/adr/ADR-069-kernel-core-envelope-through-v1.md`; `xtask/kernel-core-baseline.toml` |
| **KRN-2 — Kernel growth is under-forecast** | Epic 23 forecast +226 to +427 kernel lines and spent +656; the operator accepted it once with "no implied waiver for future growth". | Epic 23 retrospective, finding 5 |
| **INV-I1/I2/I4 — Ledger invariants** | I1 no bypass of the Capability Registry, I2 log before deliver, I4 approvals capture intent. All 14 invariants read `asserted`; changing a claim goes through the `invariant-lock` gate, which runs the PR's own `xtask`. | `docs/invariants/I1.md`, `I2.md`, `I4.md`; `RELEASE-HOLDS.md:131` |
| **STB-1 — Compatibility triple** | ABI 1, manifest schema 9 (window 1 to 9), `[cli_wrapper]` schema 2, WIT `maos:spirit@2.4.0`; fail closed in both directions. One-year LTS from `v1.0.0`. | `STABILITY.md`; `crates/maos-spirit-abi/src/lib.rs:134`; `wit/spirit.wit:36` |
| **PRF-1 — Proof contract** | Re-derived acceptance evidence, independent review (other model family, two correction rounds) for trust-boundary paths, hosted or local proof, planted failures per acceptance criterion. | `docs/testing/proof-contract.md` |
| **APR-1 — Separate approvals** | Hosted CI dispatch, paid evaluation and release actions are operator approvals outside epic status. | `initiative-maos.md` Constraints |
| **DEP-1 — New dependencies need a ruling** | The last epic that tried said it outright; `xtask` also gates dependency closure, air-gap shape and export control. | Epic 31 Constraints; `xtask/src/check_dependency_closure.rs`, `check_export_control.rs` |

**Non-goals of this design.** No new wire formats beyond what the capabilities need; no re-architecture of the kernel; no claim that any capability differentiates MAOS (the report's red team found three such claims did not survive).

## Options considered

| Option | Strengths | Costs and risks | Fit with KRN-1, INV and PRF-1 |
|---|---|---|---|
| **A. Do nothing; leave the holes as recorded claim boundaries** | Zero cost. `RELEASE-HOLDS.md` already states each limit honestly. | Every later claim of completeness (C2-2) depends on outbound policy covering every path; an unmetered Spirit and an unauthenticated off-host door stay open. The report ranks this item first for that reason. A reader who finds the holes in the record sees an inconsistency, not honesty. | Passes everything by not changing it. Fails the operator's intent. |
| **B. One initiative, seven capabilities, waves and lanes (recommended)** | Shared contracts (signature envelope, outbound rule, single schema bump) are decided once. Lanes run in parallel on disjoint crates. | About 78 stories; capability 3 and 2 are each over-size for one epic. Integration contention on three shared files. | Zero kernel growth is a planning rule; two items carry tail risk. |
| **C. Hardening-only initiative now (C2-1, C2-7, C2-9; about 25 stories), composability and evidence later** | About a third of the cost; no schema or WIT bump; every item has a seam in code today; no new dependency. | Delays the field-facing capabilities (3, 5) the report calls the widest gap; evidence stays unanchored; a reader waiting for ACP or MCP gets nothing. | Cleanest on kernel and compatibility. |
| **D. B, with a kernel relief story first** (re-home about 1,000 lines out of `maos-kernel-core`, as story 21-5 did for 1,041) | Buys real headroom for C2-6 and any tail; removes the standing "stop at the alarm" friction. | 2 to 3 stories and a re-pin; `xtask/kloc.toml` still lists phase 3 and 4 decomposition as pending, so there is design work first. Freed lines are not growth capacity (ADR-069: the row is lowered to the measured figure). | Best fit if C2-6 turns out to need the kernel. Premature otherwise. |

**Why B, with D held in reserve.** B delivers what the operator named. C is the right answer if the operator wants cheaper first and accepts a later bump of the same size. D should be triggered by a measured need, not scheduled: the first C2-6 design story states whether a kernel line is required, and only then is the relief story filed. A supporter of C loses the shared-contract benefit but not much else, since the hardening wave of B is C.

## Proposed solution

The recommendation is a single initiative of three waves, four lanes and one set of cross-capability rules. The rules matter more than the lanes because they are the only places two independent builders can diverge.

### Shared contracts the seven must not diverge on

| Handle | Rule | Binds | Prevents |
|---|---|---|---|
| **DEC-1 — Zero kernel growth** | No capability grows `maos-kernel-core` unless the story carries an operator ruling first and a forecast doubled for historical overrun. A relief story (option D) is filed only when a design story proves a need. | C2-6 stop path, C2-3 container form, C2-5 token narrowing, C2-2 I1 witness | Spending the last 52 to 81 lines before the alarm without a decision; repeating Epic 23 |
| **DEC-2 — One signature envelope** | A signature is an object `{algorithm, key_id, signature}` and a signed thing carries a list of them. Defined once, in `maos-audit`, and reused by segment manifests, audit and trajectory bundles, checkpoints, skill and MCP-server manifests and registry publish. Ed25519 is the day-one member; ML-DSA-44 is the second; verifiers accept any one valid signature unless policy requires a named algorithm. | C2-2, C2-5, C2-3 (card and image attestations when they reuse it) | Three formats that each say `Ed25519` and each need their own migration |
| **DEC-3 — One outbound rule** | No network client is constructed outside the single `IoSubsystemAdapter` that `main.rs` composes behind `PolicedIo`. A static `xtask` gate flags new `TcpStream::connect`, `ureq` or `tokio` connect sites outside an allow-list. Local providers (Ollama) and operator-named private endpoints are declared in host configuration, not exempted in code. | C2-1 first; then every later outbound path (witness submission, ACP agents, cloud registry, OAuth, MCP servers) | The next capability adding its own HTTP client and recreating the hole |
| **DEC-4 — One schema bump per surface** | Manifest schema 9 to 10, `[cli_wrapper]` 2 to 3 and WIT 2.4.0 to 2.5.0 each happen once in this initiative, in one story that all declarations (container form, model and tool imports, skill capability manifest, MCP server admission) land through. | C2-3, C2-5 | Schema 10 and 11 in the same release, a double migration of every shipped manifest |
| **DEC-5 — The task store owns accept** | After C2-7's first story, nothing else writes `task.<id>:accepted` or idempotency-key rows. The A2A `messageId` map and the door key map are tables in the same store and one transaction with the accept row. | C2-7, C2-1 (idempotency holes), C2-3 (halt carry reads task state), C2-9 (model of idempotent acceptance) | A cheap fix for the idempotency gaps in capability 1 that capability 7 then has to rip out |
| **DEC-6 — Every control declares its failure mode** | One machine-readable table lists each control, its failure mode (closed, open, or degrade-to-X) and the fault-injection test that proves it. New controls from C2-1 to C2-5 add a row in the story that adds the control. | C2-6 (builds the table), all others | A capability shipping a control that fails open without saying so |
| **DEC-7 — Evidence is checkpoint-signed, not row-signed** | Checkpoints are signed over a Merkle tree head; rows are never individually signed; payloads stay redacted out of the signed log. | C2-2, C2-7 (store joins by task id, does not enter the log) | Per-row post-quantum signatures (3,309 bytes each for ML-DSA-65) and erasure conflicts |

### Per-capability architecture

For each capability: the live seams I read, what is new, which crates change, and kernel impact. Citations are at `4ab2e1df`.

**C2-1 Close the holes (all non-kernel).**

| Item | Seam that exists | New | Crates and modules |
|---|---|---|---|
| Outbound policy on every path | `PolicedIo` (`crates/maos-domain/src/outbound.rs:357`) is already wrapped around the A2A, OIDC, OAuth, OTel and Butler paths. Providers, registry and MCP all take an `IoSubsystemPort`. `main.rs:2509` builds one raw `IoSubsystemAdapter` for them. | Wrap that adapter; endpoint classes (provider, registry, MCP) with operator allow-list entries for loopback and private endpoints; the registry's own `TcpStream::connect_timeout` (`crates/maos-registry/src/http.rs:295`) bound to vetted addresses; the DEC-3 gate | `maos-bin` (`main.rs`, `host_config.rs`), `maos-domain` (`outbound.rs`), `maos-registry` (`http.rs`), `maos-mcp` (transport), `xtask` |
| Authenticated named operator at an off-host door | Operator principal and per-verb Cedar decision built in 24.1; the SSO assertion header `X-Maos-Operator-Assertion` (`crates/maos-control/src/lib.rs:328`). The door refuses any non-loopback bind (`lib.rs:1122-1125`). | A TLS listener (pattern: `a2a_listener.rs`, `cert_rotation.rs`), an off-host policy that refuses a bearer without an assertion, ADR-062 amendment | `maos-control`, `maos-bin` (`operator_door.rs`, `host_config.rs`), `docs/adr` |
| Every Spirit metered, budgets fail closed | `guard_providers` wraps every registered driver (`crates/maos-bin/src/budget_control.rs:526`), but a Spirit without a configured budget passes unmetered | A default budget or an explicit operator "unmetered" declaration; refusal otherwise; Worker egress is already priced (26.3, 29.3) | `maos-bin` (`budget_control.rs`, `budget_deny.rs`), host config |
| Publisher pin that resists a registry-root writer | `default_installed_publisher` check at boot (`crates/maos-bin/src/installed_spirits.rs:318`) reads a pin file that sits in the same root a writer can rewrite (`RELEASE-HOLDS.md:203`) | Move the pin out of that root and sign it with the operator trust key (`operator_trust.rs`), or anchor it to the operator's file ownership; pattern from `FilePinStore` | `maos-bin`, `maos-registry` (`storage.rs`), `maos-persistence` |
| Validation guarantees launch | `maos-spirit validate` mirrors the boot gate by a parity test (`RELEASE-HOLDS.md:179` K5) but cannot check provider pins, model-provenance policy, yank status or the runner's own compile | A shared launch preflight the Host exposes and `validate` calls (`--host` mode), and a runner compile check | `maos-spirit-cli`, `maos-registry` (`validate.rs`), `maos-bin`, `maos-wasm-host` |
| Atomic accept and key rows; durable `messageId` map | Accept row and key row are two writes (`crates/maos-bin/src/directed_task.rs:917-935`); `messageId` map memory-only (`:745-760`) | **Absorbed into C2-7's first story** (DEC-5). Standalone only if C2-7 is deferred: one transaction over the existing log, one story. | `maos-bin` |

**C2-2 Complete evidence (non-kernel; I1 witness has a small tail).**

| Item | Seam that exists | New | Crates |
|---|---|---|---|
| Signed checkpoints between rotations | Ed25519 manifest signed at rotation via `DaemonSealer` (`crates/maos-audit/src/segment.rs:274-328`; `maos-cli/src/audit_rotation.rs`); rows unsigned, rows have no tree | An append-only Merkle tree (RFC 6962 style) over log rows with a compact frontier, a table in the Transparency Log, checkpoint signing in the daemon | `maos-iac` (`adapter/transparency_log*`), `maos-audit`, `maos-bin` |
| External anchor, C2SP checkpoint and witness cosignature, offline mode | No tree, no client | Checkpoint text (signed-note), witness client, an offline path that writes checkpoints for later cosigning and imports cosigned ones; outbound through DEC-3 | new module in `maos-audit` (or crate `maos-tlog`) [ASSUMPTION: a new crate keeps `maos-audit` read-side], `maos-cli` (`maosctl audit checkpoint`) |
| Algorithm set | One literal `Ed25519` in `SEGMENT_SCHEMA = "maos.audit-segment.v1"` (`segment.rs:27`), bundle schema const (`schemas/audit-bundle.schema.json:100`), trajectory schema, two Python verifiers in `tools/` | DEC-2 envelope; schema v2 with a dual-read window; ML-DSA-44 sign and verify; verifiers updated | `maos-audit`, `schemas/`, `tools/verify-*`, `STABILITY.md` export notes |
| Verify on replay | `audit_replay` strips the signature block and does not verify (`crates/maos-cli/src/subcommands.rs:5258`, function `audit_replay`; the digest's finding re-checked by name, not line by line) | Call the existing verifier first | `maos-cli`, `maos-audit` |
| Receipt export | None | Map to the Agent Receipts protocol or the IETF individual draft; no MAOS-only format | `maos-audit` |
| Retention floor, bounded disk | ADR-072 rotation; expiry opt-in; disk unbounded by default | A floor of six months or more, a disk bound that refuses to expire below the floor | `maos-iac` (`rotation.rs`), host config, ADR-072 amendment |
| SBOM and SLSA provenance | Signed `SHA256SUMS`, keyless cosign on the image (`.github/workflows/release.yml`, `container.yml`) | CycloneDX or SPDX and a provenance attestation on every release | `.github/workflows`, `xtask` |
| Witness gaps I1, I2, I4 | Property tests named in each invariant file | I1: Worker launch not token-mediated (`worker_spawn` continues after a mediation refusal); I2: receiver-handoff correlation and ACK/NACK; I4: durable state after errors, grant to decision-row correlation | `maos-bin`, `maos-iac`, `maos-cli`, `docs/invariants` (claim flips pass `invariant-lock`) |

**C2-3 Composable Host (largest; non-kernel by plan, tail risk in T3).**

| Item | Seam that exists | New | Crates |
|---|---|---|---|
| Container Spirit form under capability-mediated egress | T3 container with a signed image lock, digest-pinned reference, `--network=none`, an egress socket mount and workspace (`crates/maos-kernel-core/src/security/sandbox/t3/argv.rs:55-112`); Worker egress proxy (`maos-egress`, ADR-061) | A manifest form and launch plan for a third-party OCI image, image attestation by the existing lock, a shim for its protocol | `maos-manifest`, `maos-spirit-abi` (schema 10), `maos-host` (37 lines today), `maos-bin` (new launch path beside `worker_spawn.rs`), `maos-egress` |
| ACP client to run ACP agents as Workers | `maos-acp` is an NDJSON stdio server only (713 lines); the Worker form wraps Codex and Claude CLIs (`worker_cli.rs`, `[cli_wrapper]` schema 2) | An ACP client, a `protocol = "acp"` wrapper kind, permission requests mapped to approvals | `maos-acp`, `maos-bin` (`worker_cli.rs`), `maos-manifest` (`[cli_wrapper]` 3) |
| Model and tool imports for the WASM form | Guests import `recall`, `context`, `skills` only (`wit/spirit.wit:423-430`); the provider router and MCP mediation exist host-side | WIT imports for `inference` and `tool-call`, mediated by the capability registry and metered by C2-1, a manifest declaration | `wit/spirit.wit`, `maos-wasm-host` (`frame_bridge.rs`, `host_state.rs`), `maos-spirit-sdk`, templates |
| MCP server face; MCP 2026-07-28 conformance | MCP client already speaks the modern revision (`crates/maos-mcp/src/transport/streamable_http.rs:29`); the registry runs a Streamable HTTP server (`maos-registry`) | A server that exposes Spirits as tools through the same consent chain A2A uses, protected-resource metadata and token validation, a conformance run | `maos-mcp` or new `maos-mcp-server`, `maos-bin` (`a2a_listener.rs` pattern), `maos-sso` |
| User-delegated OAuth | Client-credentials only (`RELEASE-HOLDS.md` 23-1.a) | Authorization code with PKCE and device grant, token storage in `maos-secrets` | `maos-mcp` (`oauth/`), `maos-secrets` |
| A2A conformance, enforced card verification | A2A v1 HTTP wire, ES256 card signing, pinned-key outbound verification (`maos-a2a-http`, `a2a_outbound.rs`) | A conformance harness run, no manual verification mode | `maos-a2a-http`, `maos-bin` |
| Carry a halt to remote callers | `TASK_STATE_INPUT_REQUIRED` already modeled (`crates/maos-a2a-http/src/types.rs:13`); `halt_for_task` correlates (`directed_task.rs:1267`) | Mapping table plus extension metadata on A2A, MCP `input_required`, ACP `requires_action` after v2 freezes | `maos-bin`, `maos-a2a-http`, `maos-mcp`, `maos-acp` |
| Export a Spirit as a container image with an A2A card | Container image workflow for the Host; Compose and Helm packaging | A single-Spirit serve profile baked into an image, card generated at export | `maos-spirit-cli`, `packaging/`, `.github/workflows/container.yml` |
| Register in a cloud registry, enforce locally | Containment verbs and deny publisher (E24.4, `budget_deny.rs`, `policy_containment.rs`) | A registry client per platform, quarantine poll that publishes a local deny | new adapter crate, `maos-bin` |

**C2-5 Signed, capability-scoped skills and tools.** Seams: `maos-skill` admission queue (2,733 lines, `admission.rs`, `schema.rs`), registry signing and trust tiers, the capability-token successor-scope check used for hot swap (`crates/maos-kernel-core/src/capability/mod.rs:479`), per-Spirit PDP subjects (24.5). New: a `SKILL.sig` sidecar and a capability manifest (DEC-2 envelope), the same for configured MCP servers, a mint-site narrowing step. Crates: `maos-skill`, `maos-mcp`, `maos-registry`, `maos-bin`, `maos-manifest`. Kernel: none planned; the narrowing runs at the mint seam in `maos-bin`.

**C2-6 Measured oversight.** Seams: `maos-eval` and `maos-bench` halt replay harness, the epistemic halt in `crates/maos-kernel-core/src/halt/mod.rs` (902 lines), `revoke_all_for_pid` and use-time `verify_entitled` (`capability/mod.rs:417`), the containment verbs. New: a benchmark adapter and measurement protocol, a stop-latency harness, cancellation of in-flight provider, MCP and Worker calls, a control table (DEC-6) and fault injectors. Crates: `maos-eval`, `maos-bench`, `maos-bin`, `maos-providers`, `maos-mcp`, `docs/`. Kernel: plausible tail; see [Kernel crate budget](#kernel-crate-budget).

**C2-7 Durable tasks.** Seams: `TaskLog` (`directed_task.rs:1286`), `write_accepted`/`read_back` over the Transparency Log, `synchronous=FULL` SQLite precedent (`crates/maos-iac/src/adapter/transparency_log/egress_attempt.rs:62`), at-rest sealing precedent in loom-lite and the encrypted-file secret store, atomic file writes in `maos-persistence`. New: a sealed SQLite task store (task text, state, key and `messageId` maps, one transaction per accept, fsync before acknowledging), boot recovery, a re-run or fail policy, erasure and purge integration. Crates: new `maos-task-store` (or a module in `maos-persistence`), `maos-bin` (`directed_task.rs`, `main.rs`, `purge.rs`, `delegation.rs` interplay), `maos-control` (read paths). Kernel: none. The `fsync on accept` the report names is the store's own; the kernel lifecycle journal's missing fsync-wait (`journal/mod.rs:177-195`) is a separate kernel change and is not required.

**C2-9 Checked ordering invariants.** Seams: the log-before-deliver path (`crates/maos-iac/src/adapter.rs:1177-1238`), the Cedar PDP and operator policy (`maos-pdp/src/operator_policy.rs`, `cedar-policy = "4"`). New: two models (log-before-deliver; idempotent accept across a crash) with a stated mapping to code, a Cedar symbolic analysis step for operator policy changes, a proof-boundary ADR. Crates: `docs/formal/` (new), `maos-pdp`, `xtask`, CI. Kernel: none.

### Version and schema bumps

| Surface | Today | After | Triggered by | Gate |
|---|---|---|---|---|
| Manifest schema | 9 (window 1 to 9) | **10** (once, DEC-4) | container form, model and tool import declaration, skill and MCP capability manifest | `STABILITY.md` regenerated (`stability-matrix --check`), `check_manifest_schema_version`, `maos-spirit-abi/src/lib.rs` history table |
| `[cli_wrapper]` schema | 2 (window 1 to 2) | **3** | `protocol = "acp"` | same |
| WIT package | `maos:spirit@2.4.0` | **2.5.0** (additive imports; guests unchanged) | `inference` and `tool-call` imports | `wit/spirit.wit:36`; runner and host adapters; SDK templates |
| `ABI_VERSION` | 1 | 1 [ASSUMPTION: additive only] | WASM imports and any new frame intents | `abi-diff` against `abi-baseline/` (new `v1-pre-bump` snapshot) |
| Audit segment schema | `maos.audit-segment.v1` | **v2**, dual-read | DEC-2 envelope | `segment.rs:27`; `tools/verify-audit-bundle`; ADR-072 |
| Audit and trajectory bundles | `maos.audit-bundle.v1`, `algorithm: const Ed25519` | **v2**, `signatures[]`; v1 still verifies | DEC-2 | `schemas/*.json`, verifiers |
| New schemas | none | checkpoint, task-store schema v1, control table, halt-accuracy result | C2-2, C2-7, C2-6 | `schemas/` |
| Host configuration (ADR-071) | current | additive keys | outbound classes, budget default, off-host door, retention | `host_config.rs` |
| External protocols | MCP 2026-07-28 client; A2A v1.0; ACP v1 server | MCP server on 2026-07-28; A2A halt extension (new URI); ACP client v1; v2 deferred until frozen | C2-3 | conformance runs |
| ADRs | ADR-001 to 073 | about 6 to 8 new (outbound scope, off-host door, signature envelope, task store, container form and ACP client, MCP server face, formal-methods boundary) | all | `docs/adr/` index |

## Integration and data flows

```mermaid
flowchart LR
  subgraph untrusted["Outside the Host"]
    OP["Operator (off-host)"]
    PEER["A2A / MCP / ACP callers"]
    WIT["Log witness / anchor"]
    CLOUD["Cloud agent registry"]
    IMG["Third-party OCI image / ACP agent"]
  end
  subgraph host["maos-bin composition root (not gated)"]
    DOOR["Operator door\n(maos-control, TLS + assertion)"]
    FACE["A2A / MCP faces"]
    TASKS["Task store (C2-7)\nsealed, fsync on accept"]
    IO["Single IoSubsystem\nbehind PolicedIo (DEC-3)"]
    BUD["BudgetControl\nfail closed (C2-1)"]
    CKPT["Checkpoint signer (C2-2)"]
  end
  subgraph kernel["maos-kernel-core (gated, 24,000 / alarm 23,000)"]
    CAP["Capability registry\nverify_entitled"]
    HALT["Epistemic halt"]
    T3["T3 container launch"]
  end
  TL[("Transparency Log\nSQLite WAL + Merkle tree")]
  OP -->|"TLS, assertion"| DOOR
  PEER --> FACE
  DOOR --> TASKS
  FACE --> TASKS
  TASKS -->|"task id join"| TL
  TASKS --> CAP
  CAP --> BUD
  BUD --> IO
  CKPT --> TL
  CKPT -->|"checkpoint (online)"| IO
  IO --> WIT
  IO --> CLOUD
  T3 --> IMG
  HALT -->|"halt row"| TL
  FACE -.->|"input-required / requires_action"| PEER
```

*Diagram: where each capability attaches. The only kernel components that any of the seven touches are the Capability registry (C2-6, C2-5) and T3 launch (C2-3), both tail risks.*

**Durable accept and recovery (C2-7, the flow most likely to be built two ways).**

```mermaid
sequenceDiagram
  participant C as Caller (door or A2A peer)
  participant D as directed_task (maos-bin)
  participant S as Task store
  participant L as Transparency Log
  participant P as Spirit pump
  C->>D: ask(text, key or messageId)
  D->>S: begin txn: lookup key / messageId
  alt key already maps to a task
    S-->>D: existing task id
    D-->>C: original task (idempotent)
  else first time
    D->>S: insert task (text sealed) + key row + state=accepted
    S->>S: commit, fsync (synchronous=FULL)
    D->>L: task.<id>:accepted (no text, id + actor)
    Note over D,L: log row after store commit; join by task id
    D->>P: enqueue
    D-->>C: task id
  end
  Note over S,P: crash here: boot scan finds accepted-without-terminal rows
  P->>S: state=running (txn)
  P->>L: TaskAssign (redacted)
  P->>S: terminal state + reply ref
  Note over S: boot: per-task policy: re-run (idempotent flag) or fail with typed reason
```

*Diagram: one transaction covers accept, key and `messageId`; the log row names the task id and carries no text. The crash windows in `directed_task.rs:917-935` and the memory-only map close together.*

**Order between the store and the log.** Today the log is first (I2: log before deliver). For a task, the store commits first and the log row follows, before anything reaches the Spirit. This does not weaken I2, which governs delivery, but it is exactly the sort of ordering that C2-9's second model should check before C2-7's design settles (see [Dependencies](#dependencies-order-and-parallel-lanes)). [ASSUMPTION: store-first is the right order; the alternative, log-first with the store joined by id, repeats today's gap.]

**Checkpoint anchoring (C2-2).** The daemon signs a checkpoint over the Merkle tree head at a configurable interval and at rotation. Online: the checkpoint is sent to one or more witnesses through the policy-checked IO and the cosignatures are stored beside it. Offline: the checkpoint is written to a file; an operator carries it to a witness and imports the cosigned note. Verifiers check the note, the consistency between two checkpoints, and any required cosignature count.

**Halt carry (C2-3, with C2-6).** A kernel halt recorded for a directed task (`halt_for_task`) maps to A2A `TASK_STATE_INPUT_REQUIRED` with extension metadata naming the halt resolution options, MCP `input_required` with structured input requests, and ACP `requires_action` once v2 freezes. None of the three has a lack-of-evidence state; the mapping says so.

## Operational and security posture

| Concern | Posture |
|---|---|
| **Auth and authz** | The off-host door requires TLS and an operator assertion per request; a bearer alone is refused off-host. The MCP server face validates user tokens against an authorization server (OIDC via `maos-sso`) and goes through the same consent chain as A2A intake; external origin is never door authority. |
| **New attack surface** | An off-host operator door, an MCP server face, an ACP agent runner, third-party container images and a witness client. Each is a new inbound or outbound surface and each lands behind DEC-3 or an authenticated listener. The MCP face is the one most exposed to prompt-injection through tool arguments: argument text is data, never policy. |
| **Telemetry for proof** | Stop latency, halt accuracy, budget refusals, outbound refusals and checkpoint age become measurable. Only one OpenTelemetry span is live in production (`RELEASE-HOLDS.md` 23-3.b), so proof comes from log rows and test harnesses, not OTel. [ASSUMPTION: that stays true.] |
| **Failure isolation** | DEC-6: every control states closed, open or degrade. Defaults chosen here: outbound refusal closed; budget refusal closed; door authentication closed; checkpoint signing failure degrades to a loud alarm and keeps logging (rotation already refuses to seal without a key while the live log keeps growing); witness unreachable degrades to local-only with a visible staleness; task store write failure refuses accept (closed). |
| **Deterministic and probabilistic boundary** | The kernel halt predicate is deterministic given the scalars; the scalars are the Spirit's, and so probabilistic. C2-6 measures the end-to-end behavior, not the predicate. Today only Mira can end a task `halted` (`RELEASE-HOLDS.md` B4, from the digest); published accuracy per reference Spirit is therefore one Spirit unless a halt producer is added, which is a kernel and ABI question (DEC-1). |
| **Non-AI fallback** | A halt that is not measured is still enforced; the measurement is an evidence product, not a gate on enforcement. A benchmark that cannot be run (paid approval, availability) leaves enforcement unchanged. |
| **Eval and regression gates** | Halt accuracy runs through `maos-eval` with the existing disjoint-corpora, bound-replay and independent-review rules from Epic 28; spend is bounded by the operator's approval and by the budgets (fail closed). |
| **Compliance and key custody** | ML-DSA adds an enumerated primitive to the export notes in `STABILITY.md` (no ECCN determination exists, and `check_export_control.rs` gates the list). Retention floor of six months or more is not a claim of AI Act compliance; the logging articles do not require tamper evidence. Payloads stay redacted out of the signed log so erasure holds. The task store holds task text and is therefore personal-data bearing: sealed at rest, in the erasure cascade, and in `maos purge`. |
| **Support burden** | Witnesses are operated by others; offline mode must work without them. Cloud-registry adapters track vendor APIs that this run could not verify. |

## Rollout and risks

**Rollout.** Waves, not a big bang. Each wave ends at a hermetic exit journey, as E23 to E26 did. Schema and WIT bumps ship once (DEC-4), in wave 2, with a dual-read window; every new feature is off by default and refuses to start when configured but unsupported (the A2A listener's rule). Rollback: configuration off; the task store and checkpoint tables are additive, and the pre-store accept path stays selectable for one release. [ASSUMPTION: one release of overlap is acceptable under the LTS policy.]

| Wave | Content | Exit (proposed) |
|---|---|---|
| 1 | C2-1 (all but the off-host door), C2-7, C2-2 first half, C2-9 Cedar half | `outbound_all_paths`, `task_durable`, `checkpoint_verify` journeys |
| 2 | C2-2 anchor and algorithm set, C2-3 inward half, C2-5, C2-6 stop path, C2-1 off-host door, C2-9 models | `anchor_offline_online`, `container_and_acp_session`, `stop_bounded` journeys |
| 3 | C2-3 outward half, C2-6 benchmark, C2-2 witness gaps and receipt export | `three_protocol_session_with_halt`, published halt report |

| Risk | Likelihood and impact | Mitigation |
|---|---|---|
| **RSK-1 Kernel envelope.** Headroom 52 to 81 lines; forecasts have overrun about 2x. | High likelihood that something wants a kernel line; high impact (pin, I9 scan, ruling). | DEC-1; first design story of C2-6 and C2-3 states kernel need; option D in reserve. |
| **RSK-2 Spec drift.** C2SP witness and checkpoint specs are editor's copies; ML-DSA cosignature unverified by independent source; the IETF receipt draft is individual; ACP v2 is unfrozen; MCP Tasks extension is opt-in. | Medium; medium. | Implement against pinned revisions; keep verifiers dual-read; defer ACP v2 and receipt export to the tail; track in the open questions. |
| **RSK-3 Closure tax.** Four of seven retrospectives (E24, E25, E26, E28) recorded `rejected` for evidence and review gaps, and E29 spent six stories closing residuals. | High; medium. | Budget a residual-closure epic (about 8 stories) after wave 2; plan independent review on every trust-boundary path from the first story. |
| **RSK-4 External approvals.** Hosted CI, paid evaluation, release, cloud registry accounts and a witness to test against are all outside epic status. | High for C2-6 benchmark, C2-3 registry, C2-2 anchor and SBOM; medium impact. | Hermetic fixtures for exits; live evidence as operator-approved exceptions, as E23 did. |
| **RSK-5 Integration contention.** `main.rs` is 20,517 lines, `operator_door.rs` 5,264, `directed_task.rs` 1,670; C2-1, C2-3 and C2-7 all edit them. E24 found integration to be its own evidence boundary. | High; medium. | Lanes own files (see order below); shared-file additive integration; one integration candidate per wave. |
| **RSK-6 New dependencies.** ML-DSA implementation, Merkle tree or C2SP library, OCI tooling, an SMT solver for Cedar's compiler, an ACP SDK. | Medium; medium (DEP-1, `check_dependency_closure`, air-gap build, export control). | One ruling per dependency, filed with the first story that needs it; prefer implementing the small pieces (note format, tree) over importing. |
| **RSK-7 Behavior change for tasks.** Re-running an interrupted task changes today's at-most-once guarantee (`RELEASE-HOLDS.md` B5). | Medium; high for operators. | Re-run only for tasks flagged idempotent; default is explicit typed failure. Document in the hold row. |
| **RSK-8 Scope honesty on halt.** One reference Spirit can halt; a public benchmark's task format may not match. | High; medium. | Scope C2-6's first story to define "reference Spirit" and the benchmark mapping before any spend. |
| **RSK-9 Model versus code.** A checked model can diverge from the implementation. | Medium; low to medium. | Name the mapping and a conformance test per model; state the boundary as seL4 does. |

**Sign-off.**

| Approver | Area | Status |
|---|---|---|
| Operator | Scope, kernel stance (DEC-1), new dependencies (DEP-1), spend and approvals (APR-1) | Pending |
| Product manager (John) | Requirement ids and PRD alignment for the seven capabilities | Pending (PRD in progress) |
| Security reviewer | Off-host door, MCP server face, container form, signature envelope | Pending |
| Kernel owner | DEC-1 and any ruling under it | Pending |

## Cost and effort

### Calibration from delivered work

Sources: `tickets.toml` and story files per epic (a story is one `story-*.md` with a plan), the retrospectives, and `git log` since 2026-11-24 (235 commits). Line counts are a commit-subject match per epic, counting `crates/` code and tests; they are approximate, because several commits touch more than one epic and E27's real work is under-matched. Documentation and ticket files are excluded.

| Epic | Shape | Stories | src lines (approx.) | test lines (approx.) | Verdict and notes |
|---|---|---|---|---|---|
| E23 Standards interop | seven adapters (MCP OAuth, OIDC, OTel, SIEM, A2A, KMS, outbound policy) | 11 | 37k | 46k | Kernel +656 over a +226 to +427 forecast (KRN-2). Closest analog to C2-3. |
| E24 Operator plane | door authz, approvals, containment, PDP subjects, budgets | 6 | 19k | 26k | `rejected` (evidence); every story had at least one REJECT review (24.1 two); 24.3 and 24.5 reached the two-round correction cap. Closest analog to C2-1 and C2-6. |
| E25 Proof you can run | offline verify, control map | 3 | 5k | 2k | `rejected`. Analog to C2-2's verify half. |
| E26 Worker fleet | fan-out, crash reconciliation, metering | 4 | 9k | 6k | `rejected`. Analog to C2-7 recovery. |
| E27 Model adapter | model pin, usage | 2 | under-matched | under-matched | `accepted-with-open-items` |
| E28 Prompts and evaluation | corpora, measured floors | 4 | 13k | 23k | `rejected`. Analog to C2-6's benchmark (corpora heavy). |
| E29 Residual closure | closure of E24 to E28 residuals | 6 | 2k | 5k | `accepted`; shows the closure tax: 6 stories after four rejected epics. |
| E30 Prompt adoption | two prompts | 1 | 0.1k | 0.2k | `accepted` |
| E31 Model identity (partial) | provider refusals, profile file | 3 landed (31.1 to 31.3) | 2.8k | 2.3k | 31.3 sized L; one dependency needed a ruling. |
| **Total E23 to E30** | | **37** | **about 86k** | **about 108k** | 19 days, 2 to 3 lanes |

**Derived unit rates.**

- **A story** averages about 2.3k src and 2.9k test lines (range 1.8k to 3.4k src per story across E23 to E26). Stories that bump a wire or WIT surface cost more: story 20-9 (WIT 2.4.0 plus the lifecycle export) took ten commits over two days with five correction rounds and added about 4.6k src and 4.8k test lines. [Counted from `git log --grep '^20-9'`.]
- **An epic-equivalent (EE)** is 6 stories, E24's size and close to the median of the four full-size epics (11, 6, 3, 4). E23 is 1.8 EE.
- **Review rounds are inside the unit.** E24's per-story REJECT reviews, E29's 22-finding fix round and the plant counts are already in these line totals. What is not inside is the residual epic that follows: E29 added 6 stories on top of 31. I add 8 stories (10%) as an explicit closure line.
- **Kernel forecasts** have overrun. Use KRN-2: double any forecast.
- **Throughput** for reference only: 37 stories landed 2026-11-24 to 2026-12-12 by two to three parallel agent lanes. [INFERENCE: at that rate 78 stories is about 40 days of the same capacity. Lane count and approval waits are the operator's, so I give stories and EE, not a date.]

### Effort by capability

Size is in stories (central, with the range I would defend) and EE. The ranges per row are mine; the summed ranges are wider than a real 80 percent interval because the rows are not all high or all low together [ASSUMPTION].

| Capability | Stories | EE | src lines (order of magnitude) | Kernel Δ (planned; tail) | Confidence |
|---|---|---|---|---|---|
| **C2-1** Close the holes | **10** (8 to 13) | 1.7 | 20k | 0; none | **High** |
| **C2-2** Complete evidence | **17** (13 to 22) | 2.8 | 40k | 0; +0 to 80 (I1 witness) | **Medium** |
| **C2-3** Composable Host | **19** (14 to 26) | 3.2 | 45k | 0; +100 to 400 (T3 for third-party images) | **Low to medium** |
| **C2-5** Signed, scoped skills and tools | **7** (5 to 10) | 1.2 | 15k | 0; +0 to 100 (narrowing at mint) | **Low to medium** |
| **C2-6** Measured oversight | **10** (7 to 14) | 1.7 | 20k | 0; +0 to 250 (in-flight stop, halt producers) | **Low to medium** |
| **C2-7** Durable tasks | **9** (6 to 12) | 1.5 | 18k | 0; +0 to 30 only if the lifecycle journal must fsync-wait | **High on scope, medium on re-run** |
| **C2-9** Checked ordering invariants | **6** (4 to 9) | 1.0 | 10k plus models | 0; none | **Medium** |
| **Subtotal** | **78** (57 to 106) | **13.0** (9.5 to 17.7) | about 170k | planned 0; tail about 700 | |
| Residual closure (E29-style) | +8 | +1.3 | 2k | 0 | Medium |
| **With closure** | **86** | **14.3** | | | |

**Where the stories go.**

| Cap. | Breakdown |
|---|---|
| C2-1 (10) | Outbound on every path 2; off-host door 3; metering fail closed 2; publisher pin 2; validation-guarantees-launch 1 (parity test extended; 2 if a runner compile check is required). Idempotency gaps move to C2-7. |
| C2-2 (17) | Merkle tree and signed checkpoints 3 to 4; witness client plus offline mode 2 to 3; algorithm set (envelope, schema v2, ML-DSA, verifiers) 3; verify on replay 1; receipt export 1 to 2; retention floor 1 to 2; SBOM and SLSA 1 to 2; witness gaps I1, I2, I4 about 3. |
| C2-3 (19) | ACP client Worker 2; container form 3; WASM inference and tool imports (WIT 2.5.0) 3; MCP server face and conformance 3; user-delegated OAuth 2; A2A conformance and enforced card verification 1; halt carry 1; export image with card 2; cloud registry and quarantine-as-stop 2 (unverified vendor APIs). |
| C2-5 (7) | Skill signature and capability manifest 2; MCP server admission 2; token narrowing at mint 2 to 3; upstream proposal text, not code 0.5. |
| C2-6 (10) | Control table and fault injection for about a dozen controls 3 to 4; stop-latency harness and in-flight cancellation 3 to 4; halt benchmark adapter, protocol and published report 3 (plus a spend approval). |
| C2-7 (9) | Sealed store, accept transaction and idempotency maps 2 to 3; read paths and join by task id 1; boot recovery and re-run or fail policy 2 to 3; erasure, purge and data-root layout 1 to 2; hold-row and ADR updates 1. |
| C2-9 (6) | Model of log-before-deliver with code mapping 2; model of idempotent accept with code mapping 1 to 2; Cedar symbolic analysis of operator policy changes 2; proof-boundary ADR 1. |

**Why each confidence rating.**

- *C2-1 high.* Every item has a seam I read: `PolicedIo`, one raw adapter at `main.rs:2509`, `guard_providers`, the pin check at `installed_spirits.rs:318`, the loopback refusal at `maos-control/src/lib.rs:1122`. Epic 24 is the same kind of work and took 6 stories.
- *C2-2 medium.* The tree, checkpoint and schema work is known; the witness protocol and the ML-DSA cosignature rest on editor's copies and one dependency. The witness-gap stories (I1, I2, I4) are of unknown depth: the I1 gap says Worker launch is not token-mediated, which may be a bin-only or a kernel fix.
- *C2-3 low to medium.* Nine separable features, three of which (container form, WASM imports, cloud registry) have unresolved design questions, and one depends on an unfrozen spec.
- *C2-5 low to medium.* The semantic question "while the skill runs" has no clean answer for skills inside a CLI Worker, which MAOS cannot see (`maos-skill` does not interpret skill content). Narrowing is clear for MAOS-mediated tool calls and for WASM guests.
- *C2-6 low to medium.* The stop path may or may not need the kernel; "per reference Spirit" is at most one Spirit today; the benchmark's availability and licence are unverified in the report.
- *C2-7 high on scope.* The report's D5 findings were re-verified: at HEAD the accept and key writes are still two writes (`directed_task.rs:917-935`) and the `messageId` map is memory-only (`:745-760`). The re-run policy is a product choice with a documented default.
- *C2-9 medium.* The tools are new to the repository (a model checker and an SMT solver), and the symbolic compiler's compatibility with `cedar-policy = "4"` is unverified (the report says medium confidence on its release year).

### Kernel crate budget

| Quantity | Value | Source |
|---|---|---|
| Ceiling / alarm | 24,000 / 23,000 | `xtask/kloc.toml:6` |
| README figure | 22,143 | `README.md:170` (stale: it is the 2026-11-24 ruling figure) |
| Recorded after E23 / E24 / E25 | 22,868 / 22,918 / 22,919 | retrospectives |
| My measurement at `4ab2e1df` | 22,948 (tokei 14.0.0, `tests`, `benches`, `examples`, `fuzz` excluded; not the gate's exact run) | `tokei crates/maos-kernel-core -t Rust ...` |
| Headroom to alarm / ceiling | about 52 to 81 / about 1,052 to 1,081 | derived |

Per capability, the kernel is not touched in the plan. Four tail cases:

| Case | Why it could need the kernel | Size if it does | Cheaper non-kernel alternative |
|---|---|---|---|
| C2-6 in-flight stop | Use-time check `verify_entitled` runs before a slow external call (`capability/mod.rs:417`, `:448`), not during it. Cancelling a running provider, MCP or Worker call may need a kernel cancellation signal. | 100 to 250 | Cancel from the host side (drop the call, kill the Worker through supervision) and measure; state the bound as token TTL plus cancel latency |
| C2-6 component halt producers | `EpistemicHalt` is kernel-reserved for components (RELEASE-HOLDS B4, from the digest) | 100 or more, plus an ABI revision | Publish accuracy for Mira only and say so |
| C2-3 container Spirits | T3 argv and image lock are kernel-pinned (`t3/argv.rs:55-112`); a third-party image may need different mounts or entrypoint | 100 to 400 | Reuse the Worker path unchanged: the image runs the host-mounted shim as entrypoint |
| C2-5 token narrowing | `check_successor_scopes` exists for hot swap (`capability/mod.rs:479`) | 0 to 100 | Narrow at the mint seam in `maos-bin`, as E24.5 did for per-Spirit subjects |

A kernel story owes, in addition to its lines: a forecast doubled for overrun (KRN-2), a re-pin by `xtask bless`, an I9 scan record, a trust-boundary independent review, and an operator ruling once the alarm is crossed (the row already carries `ENVELOPE ALARM`). The planned total is zero; the sum of tails is about 700, which would take the crate to roughly 23,650 to 23,700, above the alarm and below the ceiling, and would exhaust it for later work. That is why DEC-1 asks for a ruling up front.

### Cheap first slices and long tails

| Capability | Cheap first slice (stories) | What it earns | Long tail |
|---|---|---|---|
| C2-1 | Outbound on every path, metering fail closed, validation parity (about 5) | The claim "every outbound path is policy-checked" and "every Spirit is metered", with no schema change | Off-host door (TLS, operator trust model), publisher pin anchor (5) |
| C2-2 | Tree and signed checkpoints, verify on replay, retention floor, SBOM and SLSA (about 7) | Completeness of the log up to a signed head, independently verifiable; no external party needed | Witness protocol and offline mode, algorithm set and ML-DSA, receipt export, witness gaps (10) |
| C2-3 | ACP client Worker; A2A conformance and enforced card verification; halt carry on A2A (about 4) | Run ACP agents; stop trusting cards by hand; a visible halt over the one protocol that is frozen | Container form, WASM imports, MCP face and OAuth, export, cloud registry (15) |
| C2-5 | MCP server admission with a signed manifest and declared capabilities (about 2) | The incident class the report cites, for the tools MAOS mediates today | Skill signature extension, narrowing semantics (5) |
| C2-6 | Control table and fault injection; stop-latency harness with host-side cancel (about 5) | A measured stop bound and a declared failure mode per control, no spend | Remaining fault-injection coverage, in-flight cancellation, benchmark publication (5) |
| C2-7 | Store, atomic accept, idempotency maps, fsync (about 4) | Closes both idempotency gaps and the interrupted-task loss | Recovery policy, erasure integration (5) |
| C2-9 | Cedar symbolic analysis of operator policy changes (about 2) | Assurance on the one place where policy changes are accepted from outside | Two ordering models with code mapping, boundary ADR (4) |

### Dependencies, order and parallel lanes

```mermaid
flowchart TD
  C1a["C2-1 outbound on every path"]
  C1c["C2-1 metering fail closed"]
  C1r["C2-1 pin, validation, off-host door"]
  C7["C2-7 durable tasks (absorbs idempotency fixes)"]
  C9m["C2-9 ordering models"]
  C9c["C2-9 Cedar symbolic analysis"]
  C2a["C2-2 tree, checkpoints, replay verify, retention, SBOM"]
  C2b["C2-2 anchor, algorithm set"]
  C2t["C2-2 receipt export, witness gaps"]
  ENV["DEC-2 signature envelope"]
  C3i["C2-3 inward: container, ACP client, WASM imports"]
  C3o["C2-3 outward: MCP face, OAuth, A2A, export, registry"]
  C5["C2-5 signed skills and tools"]
  C6s["C2-6 control table, stop bound"]
  C6b["C2-6 halt benchmark"]
  C1a --> C2b
  C1a --> C3i
  C1a --> C3o
  C1c --> C3i
  C2a --> ENV --> C2b
  ENV --> C5
  C7 --> C3o
  C9m -.->|"design check"| C7
  C7 --> C6s
  C1r --> C6s
  C2b --> C2t
  C9m --> C2t
  C3i --> C5
  C6s --> C6b
  C3o --> C6b
```

*Diagram: hard dependencies (solid) and one design-time dependency (dotted). C2-9's ordering model is cheap to run before C2-7 settles its store-first order and costs a rewrite if run after.*

| Dependency | Why |
|---|---|
| C2-1 outbound before C2-2 anchor, C2-3 (inward and outward), C2-6 benchmark | Every one of them adds an outbound path; the report's own argument is that completeness claims fail while any path bypasses policy |
| C2-1 metering before C2-3 WASM imports | A WASM Spirit with a model import is a new billable path |
| C2-7 before C2-3 halt carry and C2-6 stop | Remote callers poll durable task states; a stop bound over a task needs a task that survives |
| DEC-2 (inside C2-2's algorithm-set slice) before C2-5 | The skill signature uses the shared envelope; building C2-5 first creates the second `Ed25519` format |
| C2-9 ordering model before C2-7 store design is final | The report's own precedent: the bug class is "advanced the cursor before the message was accepted" |
| C2-3 inward before C2-5 token narrowing | Narrowing needs to know what a container or ACP agent declares |

**Recommended order and lanes.**

| Wave | Lane A (hardening) | Lane B (tasks and models) | Lane C (evidence) | Lane D (reach) |
|---|---|---|---|---|
| **1** | C2-1: outbound, metering, validation, pin | C2-9 idempotent-accept model, then C2-7 store, accept, recovery | C2-2: tree, checkpoints, replay verify, retention, SBOM and SLSA | C2-9 Cedar symbolic analysis (independent, small) |
| **2** | C2-1: off-host door; then C2-6 control table and stop bound | C2-9 log-before-deliver model; C2-7 erasure and purge | C2-2: algorithm set, anchor and offline mode | C2-3 inward: ACP client, container form, WASM imports; C2-5 |
| **3** | C2-6 benchmark (needs approval) | C2-3 halt carry | C2-2: witness gaps, receipt export | C2-3 outward: MCP face, OAuth, A2A conformance, export, cloud registry |

Parallel pairs with no shared files: C2-1 and C2-2; C2-7 and C2-2; C2-9 Cedar and anything. Serial pairs that look parallel but are not: C2-1 and C2-7 (both edit `directed_task.rs`; resolved by moving the idempotency fixes into C2-7), C2-3 and C2-5 (both bump schema 10; resolved by DEC-4), C2-1 off-host door and C2-3 MCP face (both new listeners; build the TLS listener once, in C2-1).

**Epic filing proposal** (for John and Sofia, not binding): C2-1 as one epic; C2-7 plus C2-9 as one epic; C2-2 as two epics (evidence core; anchor and algorithms plus tail); C2-3 as three epics (inward, outward, export and registry); C2-5 and C2-6 one each. That is 9 epics of 6 to 11 stories, the size the process has handled.

### What would move the estimate

| Factor | Direction and size |
|---|---|
| A ruling that allows kernel growth up to the ceiling (about +1,000) | Removes the C2-6 and C2-3 tails; saves about 3 to 5 stories of non-kernel workarounds; costs the remaining headroom |
| Operator drops the off-host door, or accepts bearer plus network allow-list | C2-1 minus 3 stories |
| C2-3 is cut to the cheap slice (ACP client, A2A conformance, halt on A2A) | C2-3 about 4 stories; minus 15 |
| C2-2 stops at signed checkpoints and does not anchor externally | C2-2 about 7 stories; minus 10; the report's "external anchor" claim then stays unmade |
| ML-DSA dropped for now (algorithm set with Ed25519 only, envelope in place) | minus 2 stories and no new primitive; DEC-2 still pays off |
| The C2SP witness specs change before wave 2 | plus 2 to 3 stories |
| The Cedar symbolic compiler needs a different Cedar version than `maos-pdp` uses | plus 1 to 2 stories |
| The public halt benchmark is unavailable, unlicensed or needs conversion | C2-6 benchmark plus 1 to 2 stories or dropped |
| No paid evaluation approval | C2-6 benchmark stays unpublished; minus 3 stories |
| Independent review rejects at the E24 rate (every story) | already inside the per-story unit; a worse rate adds 10 to 20 percent |
| Hosted CI or cloud accounts unavailable | The wave-3 exits become operator-approved local evidence; no story count change, a longer hold |
| WIT 2.5.0 needs an ABI 2 | C2-3 plus 4 to 6 stories and an `abi-baseline` snapshot; a major version under the LTS clock |

## Open questions

| # | Question | Owner | Needed by |
|---|---|---|---|
| OQ-1 | Kernel stance (DEC-1): zero growth with a relief story on demand, or a pre-granted draw (say up to 300 lines)? | Operator | Before wave 1 starts |
| OQ-2 | Is a bearer plus assertion over TLS enough for the off-host door, or is mutual TLS with operator certificates required? | Operator, security reviewer | Before the C2-1 off-host story is planned |
| OQ-3 | What does an unmetered Spirit become: refused, or given a default cap? Does any shipped Spirit rely on being unmetered? | Operator | Before C2-1 metering story |
| OQ-4 | Re-run semantics for interrupted tasks: which tasks may be flagged idempotent, and who flags them? | Operator, product manager | Before C2-7 recovery story |
| OQ-5 | Which witness will MAOS test against, and is ML-DSA-44 required day one or optional? | Operator | Before wave 2 |
| OQ-6 | Which public benchmark, and what is a "reference Spirit" given only Mira can raise a halt? | Operator | Before C2-6 benchmark story; no spend before |
| OQ-7 | Does the report's "token narrowing while the skill runs" apply to skills inside CLI Workers, which MAOS cannot observe, or only to MAOS-mediated tools? | Architect | Before C2-5 plan |
| OQ-8 | Is the one-release overlap for the old task accept path compatible with the LTS commitment? | Operator | Before C2-7 rollout |
| OQ-9 | Requirement ids for these capabilities: do they extend R1 to R9 or open a new initiative ticket? | Product manager | When the PRD settles |
| OQ-10 | Is `maos-spirit-abi` public API affected by the WASM imports (ABI stays 1) or not? | Architect | C2-3 WASM import design story |

## Assumptions

- [ASSUMPTION: The effort unit is a story as the ticket tree counts it (one `story-*.md` with a plan). The line-count calibration is by commit-subject match and is approximate.]
- [ASSUMPTION: Stories in this initiative cost the E23 to E26 average, adjusted up for wire, WIT or schema stories.]
- [ASSUMPTION: Kernel growth forecasts overrun by about 2x, from one data point (Epic 23).]
- [ASSUMPTION: My 22,948 measurement differs from the retrospective figure (22,919) because of exclusion rules; I did not run `xtask kloc-check` (no builds were allowed).]
- [ASSUMPTION: Container Spirits can reuse the T3 image lock and the host-mounted entrypoint, so they need no kernel change; if the image lock cannot carry third-party images, the C2-3 tail applies.]
- [ASSUMPTION: Token narrowing at mint is possible in `maos-bin` the way per-Spirit PDP subjects were.]
- [ASSUMPTION: The lifecycle journal's missing fsync-wait (`journal/mod.rs:177-195`) is out of scope, since the task store has its own fsync.]
- [ASSUMPTION: Digest line numbers in `part-a-deepen-tasks.md` were measured at `acabbc49` on another tree; I re-read the affected code at `4ab2e1df` and cite those lines (for example `accept_as` is at `directed_task.rs:728`, not 882).]
- [ASSUMPTION: ABI_VERSION stays 1 under additive WIT and SDK changes.]
- [ASSUMPTION: Cedar's symbolic compiler is usable with `cedar-policy = "4"`; not verified.]
- [ASSUMPTION: Vendor API details for cloud registries, the C2SP witness and ML-DSA cosignature formats, the IETF receipt draft and the public halt benchmarks are as the research report states them; I did not re-fetch any web source.]
- [ASSUMPTION: A crate for the Merkle tree and checkpoint code is preferable to growing `maos-audit`.]
- [ASSUMPTION: The store-first order for task accept is correct; the second ordering model is meant to check it.]
- [ASSUMPTION: The four-lane plan assumes the throughput of Epics 23 to 30 (two to three lanes); four lanes will raise integration cost.]
- [ASSUMPTION: Reviewers were not run: stakes are internal and the operator asked for an assessment, so I self-checked the document against the rubric rather than spawning review agents.]
