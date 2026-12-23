---
type: epic
title: "Claims that hold"
parent: initiative-proven-composable-host
covers: [R1]
sources:
  - _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/solution-design-next-initiative-effort/solution-design-next-initiative-effort.md
companions:
  - _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md
  - _bmad-output/initiative-proven-composable-host/solution-design-next-initiative-effort/solution-design-next-initiative-effort.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/contract.yaml
refined: true
risk: high
status: done
---

# Claims that hold

## Description

An operator can defend what the Host claims: every outbound path is policy-checked, the door authenticates a named operator, and no Spirit runs unmetered. This is E35 in the PRD's epic map. It closes five of OKR-1's seven named claim holes: outbound (1), off-host operator (2), metering (3), publisher pin (4) and validation guarantees launch (5). E43 closes the other two, atomic accept and key rows (6) and the durable A2A `messageId` map (7).

## Outcome

An operator can defend what the Host claims: every outbound path is policy-checked, the door authenticates a named operator, and no Spirit runs unmetered.

## Requirements

- R1 (parent R1; hole 1; spine AD-3): Every outbound connection the Host makes, including to provider, registry and configured MCP endpoints, passes outbound policy, and a local or private endpoint is reachable only when the operator declares it. Shown by each path refusing a non-vetted address and the outbound gate failing a planted unrouted connect; closes hold rows 23-0.b and 23-0b.a.
- R2 (parent R1; hole 2; spine AD-4): An operator on another machine directs the Host only as a named operator authenticated on every request over TLS, and the door stays loopback-only unless SSO is configured. Shown by a bearer-only off-host request being refused and the door refusing to bind off-host without SSO; closes 23-2.a, B1 and B2.
- R3 (parent R1; hole 3; spine AD-5; SQ-4 and SQ-5 decisions): No Spirit runs unmetered: starting a Spirit needs an explicit budget entry, a zero budget refuses every paid attempt, and a CLI Worker's provider calls are held to its budget at the egress proxy; in v1.2.0 a Spirit with no entry starts with a warning and a log row unless the operator switches the refusal on. Shown by tests that a Spirit with no entry does not start with the refusal on and starts with a warning row with it off, that a zero-budget Spirit's paid attempt is refused, and that a Worker's over-budget provider call is refused at the proxy; opens a new hold row.
- R4 (parent R1; hole 4; spine publisher-pin contract): A writer of the registry root cannot make the Host run a Spirit by rewriting both a package and its publisher pin, and the pin contract is the one E38 and E41 admission consume. Shown by boot refusing the Spirit after both are rewritten; closes rows 17 and 22-9.f.
- R5 (parent R1; hole 5; amended 2026-12-22, story 35.7 AC16, AC17, AC21 and D-35.7-02 A): `maos-spirit validate --host <host.toml> --package <signed package>` relays the Host's shared installed-launch gate verdict, including provider-pin, recorded yank and runner-compile checks; parity is shown by a corpus over those checks. Plain `validate` does not guarantee launch. The verdict does not guarantee later launch when Host state changes or boot-only live-runtime steps fail; K5 closes only for the shared `--host` gate verdict.
- R6 (parent C5; spine AD-11, AD-15): Every control has a declared failure mode in one machine-checked table and operator settings share one host-configuration shape, both in place before E36 and E43 start. Shown by the check failing a planted control with no row or no named test, and a row for each control this epic adds.
- R7 (parent R1, OKR-1 measurement): The offline control map and `RELEASE-HOLDS.md` show each hole this epic closes with its re-derived witness and each limit it leaves as a claim boundary. Shown by `maos verify --offline` listing holes 1 to 5 closed and the hold row recording v1.2.0's default-off budget refusal.
- R8 (operator decision 2026-12-18, design E35-Q1; spine AD-15; parent C8; amended 2026-12-22, retrospective R11 and operator ruling R9): Before switching to v1.2.0 an operator can list the cast's installed and manifest members, configured endpoints and Worker price-row findings with their codes and fixes; installed Spirits outside the cast are not reported. The undeclared Ollama default is a warning unless a cast member names Ollama, `MAOS_DEFAULT_PROVIDER` selects it, or live inference has no other provider, when it is a failure. Boot remains authoritative; the release carries the outbound and pin refusals with this report. Shown by the report naming planted cases and their fixes and a clean report followed by boot accepting the same cast.

## Constraints

- C1 (parent C2, INV-2; spine AD-3 as amended 2026-12-18): One outbound policy point; no connection opens except as policed HTTP from the one factory or a vetted raw stream, with listeners and out-of-process operator tools allow-listed by name; a local or private endpoint is declared in host configuration, never exempted in code.
- C2 (parent C5, INV-5; spine AD-11): A control this epic adds refuses what it guards when it cannot decide, and its failure-mode row changes in the story that adds or changes the control.
- C3 (parent C6, INV-6): No story closes on a stub or an unwitnessed claim; a story that closes or opens a claim edits its `RELEASE-HOLDS.md` row in the same story.
- C4 (parent C7, INV-7): Every story names the OKR-1 hole or invariant it moves.
- C5 (parent C9, INV-9; spine AD-1; OQ-6 decision): A story that grows `maos-kernel-core` brings its own net tokei delta to zero or below in the same story by re-homing or removing kernel production code, and lands only after the ruling is in ADR-069; a kernel-touching story also owes the re-pin, the I9 scan record and a trust-boundary review.
- C6 (parent C1, C10; INV-1, INV-10): I1 to I14 hold, `ABI_VERSION` stays 1, the LTS commitments hold and issued evidence stays verifiable.
- C7 (spine AD-15; SQ-4 decision): New operator settings are additive host-configuration keys and an absent key means closed; the one exception is v1.2.0's budget-refusal switch, whose absence means warn.
- C8 (spine AD-4, operational envelope): Off-host stays off without SSO; hardening adds no manual setup step (OKR-8 counter-metric); the door owes one other-family review as a trust-boundary path.

## Done when

- OKR-1 for this epic reads Passable or better, with Good the target: Passable is holes 1 to 3 closed and Good is holes 1 to 5 closed, each with its re-derived witness. OKR-1 Good for the initiative reads once E43 closes holes 6 and 7.
- `maos verify --offline` and `RELEASE-HOLDS.md` show each closed hole; hole 3 counts closed with the refusal witnessed switched on, and v1.2.0's default-off refusal is a recorded claim boundary.
- The failure-mode table and its check exist, with a row and a named test for every control this epic adds, and the outbound gate fails a planted unrouted connect in CI.
- The epic exits through a hermetic journey, and the feature shapes, air-gap included, still compile.
- `maos preflight --upgrade` ships in the release that carries the outbound and publisher-pin refusals.
- This epic's kernel ledger nets to zero or below, and so does each story's own delta (spine AD-1, OQ-6 decision).

## Boundaries

- Holes 6 and 7, the two task-acceptance idempotency fixes, belong to E43.
- The MCP server face that reuses this epic's TLS listener belongs to E39; the listener is built once, here.
- Assisted setup's default budget belongs to E44; this epic fixes the configuration shape it writes (spine AD-5, AD-15).
- Fault-injection coverage across every control belongs to E42; this epic lands the table and its minimum check.
- Signed skill and tool admission that consumes the publisher pin belongs to E38 and E41.
- Out: mutual TLS at the door, a later additive layer (spine AD-4).
- Touch point: `docs/adr/ADR-069-kernel-core-envelope-through-v1.md` — receives the 2026-12-18 ruling as a dated amendment with a decisions record; owner: operator.
- Touch point: the release after v1.2.0 — switches the budget refusal on by default; owner: the operator's release process.
- Must not change: the door's loopback-only behaviour without SSO; the log is written before delivery; payloads stay redacted out of the signed log.

## References

- parent — _bmad-output/initiative-proven-composable-host/initiative-proven-composable-host.md, sections Requirements (R1), Constraints, Notes
- prd — _bmad-output/initiative-proven-composable-host/prd-proven-composable-host/prd-proven-composable-host.md, sections OKRs (OKR-1), Invariants, Epic map (E35)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-1, AD-3, AD-4, AD-5, AD-9, AD-11, AD-15), sections Contract index (publisher-pin contract, control table, operator door, host configuration keys), Capability map (E35 claim slices), Open questions (SQ-4, SQ-5, SQ-6)
- architecture — _bmad-output/initiative-proven-composable-host/solution-design-next-initiative-effort/solution-design-next-initiative-effort.md, sections Per-capability architecture (C2-1), Effort by capability, Dependencies, order and parallel lanes
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold/arch-epic-epic-35-claims-that-hold.md (AD-16 to AD-24), sections Story seam contracts (C-1 to C-9), Data schema and migrations, Code contention and lanes, Kernel forecast; machine-readable shapes in contract.yaml beside it

## Notes

- Closed 2026-12-23, accepted with open items (retrospective verdict re-judged by the operator 2026-12-22; closing ordered 2026-12-23). PR #78 merged to `main` as `611b6aa1` after `discipline` run 51334479728 passed all 124 jobs, `macos-check` included. The open items stay in the [retrospective](epic-35-claims-that-hold-retrospective.md): deferred findings R10, R12, R13, R15, R16, M3, V4, V5, duplication and growth, and the plants and reviews not evidenced in A10.
- Decision (operator 2026-12-18, carried from the initiative): the first control story creates the failure-mode table and the host-configuration shape and stays early and identifiable, because E36 and E43 wait only on it; outbound, metering, publisher pin and validation are wave 1 and the off-host door is wave 2.
- Decision (operator 2026-12-18, spine SQ-4): one release of warning. In v1.2.0 a Spirit with no budget entry starts with a warning and a log row and the refusal is off by default; the release after v1.2.0 refuses by default.
- Decision (operator 2026-12-18, spine SQ-5): CLI Workers' provider spend is held to a budget at the egress proxy, not only observed; the budget precondition holds unchanged for the first-party cast and for Spirits started by `maos run`.
- Decision (operator 2026-12-18, PRD OQ-6, spine SQ-6): the kernel ruling is recorded as a dated amendment to ADR-069 with a decisions record in `_bmad-output/planning-artifacts/`. Size-optimisation work lands in the same story, so each story's own kernel delta is zero or below. Re-homing and removal of kernel production code count; rewriting code more compactly in place does not. Measured as the gate measures (tokei).
- Decision (operator 2026-12-18, PRD OQ-4): the seven OKR-1 holes are the spine's five E35 slices plus AD-9's two idempotency gaps. For this epic Passable is holes 1 to 3 and Good is holes 1 to 5. Hole 3 counts closed at this epic's exit when the refusal is built and witnessed switched on, with v1.2.0's default-off recorded as a claim boundary.
- Source conflict: spine AD-5 and its assumption say a Spirit with no paid calls carries a zero budget; `crates/maos-bin/src/budget_policy.rs:156` refuses a zero limit. R3 follows the spine; the epic design changes the check.
- Source conflict: the SQ-4, SQ-5 and OQ-6 decisions differ from the spine as written. AD-5's rule refuses at admission and AD-15 says an absent key means closed (now one warning release). AD-5's Why reads CLI Workers as priced at the proxy, but `crates/maos-bin/src/egress_usage.rs:11-12` meters without a budget (now enforced there). AD-1 allows pairing within the epic (now the same story). The decisions win; the spine needs amending.
- Decision (E35 design C-4, AD-19, 2026-12-18): the budget policy accepts a zero limit and the guard refuses every paid attempt under it before any reservation; resolves the zero-budget source conflict above.
- Decision (spine amended 2026-12-18): AD-5, AD-15 and AD-1 now match the SQ-4, SQ-5 and OQ-6 decisions; resolves the spine source conflict above.
- Decision (E35 design C-2, AD-17, 2026-12-18): the `MAOS_BUDGET_POLICY_FILE` budget file stays a separate root-protected file, referenced by the host key `budget_policy_file`, not inlined.
- Decision (operator 2026-12-18, design E35-Q1): the other closings at upgrade (installed Spirits without an anchored pin, undeclared private or loopback endpoints, Worker requests with no output cap and no price-row ceiling) take no warning release; `maos preflight --upgrade` reports each with its fix before the binary switch (R8).
- Decision (operator 2026-12-18, design E35-Q3): a budgeted CLI Worker request with no output cap is reserved at its price row's `max_output_tokens` and settles on observed usage; it is refused only when the row has none.
- Decision (operator 2026-12-18, design E35-Q2): spine AD-3 and AD-4 wording amended (one outbound policy point; the off-host face never accepts the door bearer); C1 restated.
- Decision (operator 2026-12-18, design review): outbound work is two lanes, HTTP first, then raw streams; hole 1 closes with the raw-stream lane.
- Decision (operator 2026-12-18, story plan): ten stories in build order. Parallel lanes 2-3, 4 and 6 after story 1 integrate shared files (`main.rs`, `host_config.rs`, ADR-071, `admission.rs`, `verify_exercises.rs`, `failure-modes.toml`, `RELEASE-HOLDS.md`) additively, one lane at a time, each in its own functions, keys or rows (effort assessment RSK-5); serializing all of wave 1 was declined.
- Decision (operator 2026-12-18, story plan): story 5 waits on story 3 because both change the egress proxy's connection handler.
- Decision (operator 2026-12-18, story plan): the async TLS driver stays its own story 10 after the door story 9, and story 10 reruns the exit journey, feature shapes and kernel ledger on the final tree; merging it into story 9 was declined.
- Decision (operator 2026-12-18, story plan): `plan_checkpoint` on the high-risk stories 2, 5, 7 and 9; only story 1 is detailed at inception, the others are refined at pickup.
- Assumption: this epic's kernel forecast is zero in every area (effort assessment C2-1; E35 design kernel forecast); the spine's "AD-1 (small)" for E35 is its tail.
