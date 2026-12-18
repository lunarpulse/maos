# Digest: machine-checked properties — deepen round 2

## Findings

### OpenShell

- [openshell] (LB) OpenShell's released v0.1.13 documentation says its SMT policy prover automatically checks each agent-proposed network rule for risky new access relative to the current policy, including cloud metadata and new destinations for provider credentials; a separate, manually invoked boundary check asks whether a candidate policy exceeds a specified maximum. | source: https://docs.nvidia.com/openshell/latest/how-it-works/policies/prover.md | publisher: NVIDIA | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [openshell] (LB) The boundary check covers filesystem access, process identity, Landlock settings, network connections and REST requests; unsupported features such as GraphQL or MCP return unsupported, and a passing result does not prove the running sandbox enforces the policy. | source: https://docs.nvidia.com/openshell/latest/how-it-works/policies/prover.md | publisher: NVIDIA | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [openshell] Boundary comparisons have important limits: different filesystem paths may be unsupported because of symlinks, hostnames are not resolved, and timeouts or resource limits return inconclusive rather than a proof. | source: https://docs.nvidia.com/openshell/latest/how-it-works/policies/prover.md | publisher: NVIDIA | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [openshell] (LB) The v0.1.13 release README labels the feature “Formally verified policy changes” and says risky new access is flagged for human review; the repository says development moved from NVIDIA/OpenShell to ai-openshell/openshell. | source: https://raw.githubusercontent.com/ai-openshell/openshell/v0.1.13/README.md | publisher: OpenShell maintainers | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [openshell] GitHub marks OpenShell v0.1.13 as the latest release and displays its release date as 16 December; the year 2026 is inferred from the access date because the rendered listing omits the year. | source: https://github.com/ai-openshell/openshell/releases | publisher: OpenShell maintainers | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: medium | class: version

### Cedar

- [cedar] (LB) Cedar's Lean formalization proves authorization denies when a forbid matches, permits only when a permit matches, defaults to deny, and is insensitive to evaluation order and duplicate policies. | source: https://github.com/cedar-policy/cedar-spec/blob/main/cedar-lean/README.md | publisher: Cedar maintainers | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [cedar] The Lean typechecking soundness theorem says a well-typed expression evaluates to a value of its type or one of three explicitly allowed errors: missing entity, extension error, or arithmetic-bounds error. | source: https://github.com/cedar-policy/cedar-spec/blob/main/cedar-lean/README.md | publisher: Cedar maintainers | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [cedar] (LB) Cedar's Lean model states soundness and completeness of symbolic compilation and of compiler-based equivalence and implication checks, and proves compilation succeeds and produces a well-typed SMT term for well-typed expressions. | source: https://github.com/cedar-policy/cedar-spec/blob/main/cedar-lean/README.md | publisher: Cedar maintainers | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [cedar] (LB) The Cedar specification repository uses differential randomized testing between its Lean formalization and Rust production implementation; this is a testing connection rather than a proof that the Rust implementation refines the model. | source: https://github.com/cedar-policy/cedar-spec | publisher: Cedar maintainers | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [cedar] GitHub marks Cedar v4.16.0 as latest and also lists the independently versioned symbolic compiler crate cedar-policy-symcc v0.10.0, both released on 16 December; the year 2026 is inferred from access date because the displayed page omits it. | source: https://github.com/cedar-policy/cedar/releases | publisher: Cedar maintainers | pub: 2026-12-16 | accessed: 2026-12-18 | confidence: medium | class: version

### Rust verification

- [rust-tools] Kani describes itself as a bit-precise Rust model checker that checks safety properties, panics, arithmetic overflow, assertions and experimental function contracts using proof harnesses and nondeterministic inputs. | source: https://github.com/model-checking/kani | publisher: Kani maintainers | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [rust-tools] (LB) The tool-agnostic verify-rust-std project lists resolved challenges with Kani or VeriFast proofs, but still marks raw-pointer intrinsics, atomics, strings, slices, vectors and other challenges open; it is a verification fork, not an alternative official Rust distribution. | source: https://github.com/model-checking/verify-rust-std | publisher: verify-rust-std maintainers | pub: undated | accessed: 2026-12-18 | confidence: high | class: trajectory

### Protocol checking

- [model-checking] Stateright is a Rust actor library with an embedded model checker, state explorer, linearizability and sequential-consistency testers, configurable network semantics, and an actor runtime usable outside the checker. | source: https://github.com/stateright/stateright | publisher: Stateright maintainers | pub: undated | accessed: 2026-12-18 | confidence: high | class: features
- [model-checking] (LB) Stateright's own tutorial gives a concrete counterexample in a pedagogical replicated-register protocol: a delivery sequence with three clients is not linearizable, although a smaller two-client scenario passes; this is a tutorial model, not a reported production incident. | source: https://www.stateright.rs/seeking-consensus.html | publisher: Stateright maintainers | pub: undated | accessed: 2026-12-18 | confidence: high | class: features

### Other agent runtimes

- [others] An IronClaw issue opened 2026-03-15 proposes adding Kani proofs and CI for retry arithmetic, token counters and sanitizer behavior; its open status and unchecked acceptance criteria are evidence of a proposal, not evidence that those properties have been proved. | source: https://github.com/nearai/ironclaw/issues/1226 | publisher: IronClaw project contributor | pub: 2026-03-15 | accessed: 2026-12-18 | confidence: high | class: trajectory

## Contradictions

- OpenShell's README's broad “formally verified policy changes” label must be read alongside the v0.1.13 documentation's model coverage, unsupported cases, and statement that a boundary proof does not establish enforcement by a running sandbox; the automatic proposal-risk check and manually invoked full boundary check are distinct.
- IronClaw's issue states Kani cannot verify async code, but this is a contributor's 2026-03 proposal, not a current statement by Kani maintainers; do not treat it as authoritative on present Kani limitations.
- The OpenShell release notes say v0.1.13 no longer publishes Linux deb/rpm/snap packages, whereas its current prover page says those package types install the prover; the same release notes say packaging is moving to separate repositories. The release attachment and current distribution route need separate checking.
- Undated repository pages and documentation have unknown last-updated dates, so their feature freshness relative to the three-month bar is unverified; the March 2026 IronClaw issue is stale for current feature status.

## Leads

- Inspect the tagged OpenShell prover implementation, proposal advisor and release-specific artifacts for Z3 linkage, gate behavior, and earliest release; the present official docs establish an SMT solver but do not identify Z3.
- Inspect Cedar symbolic-analysis crate documentation and changelog to distinguish released library, policy-set analyses, public API stability and production readiness.
- Investigate official project release pages and limitations for Kani, Creusot, Prusti, Aeneas, Miri, Loom, Shuttle, Quint, TLC and P; seek named production bug reports in log, queue and ordering protocols.
- Inspect public repositories for agentgateway, kagent, Google Agent Substrate, IronClaw and Microsoft Agent Governance Toolkit for actual formal artifacts, as opposed to proposals.

## Looked for, not found

- Searched OpenShell repository claims, Cedar proof and release details, Rust model-checker limitations, Stateright protocol bugs, and agentgateway/kagent/IronClaw formal-verification claims. Within the 12-source limit, did not establish earliest OpenShell prover release, Cedar symcc maturity, Kani current async/concurrency and loop limits, the remaining Rust-tool versions and limits, named production users, Stateright release or maintenance status, Quint/TLC/P examples and release dates, or formal-property claims for the other named agent projects. Search-result snippets are leads only and were not treated as source evidence.

## Sources read

1. https://github.com/NVIDIA/OpenShell — OpenShell maintainers; undated.
2. https://github.com/ai-openshell/openshell/releases — OpenShell maintainers; release listing, 2026-12-16 inferred.
3. https://github.com/cedar-policy/cedar-spec — Cedar maintainers; undated.
4. https://github.com/cedar-policy/cedar-spec/blob/main/cedar-lean/README.md — Cedar maintainers; undated.
5. https://github.com/cedar-policy/cedar/releases — Cedar maintainers; release listing, 2026-12-16 inferred.
6. https://github.com/model-checking/kani — Kani maintainers; undated.
7. https://github.com/model-checking/verify-rust-std — verify-rust-std maintainers; undated.
8. https://github.com/stateright/stateright — Stateright maintainers; undated.
9. https://github.com/nearai/ironclaw/issues/1226 — IronClaw project contributor; 2026-03-15.
10. https://www.stateright.rs/seeking-consensus.html — Stateright maintainers; undated.
11. https://docs.nvidia.com/openshell/latest/how-it-works/policies/prover.md — NVIDIA; undated.
12. https://raw.githubusercontent.com/ai-openshell/openshell/v0.1.13/README.md — OpenShell maintainers; undated.
