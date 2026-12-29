---
id: 1
type: story
title: "Land the single manifest, wrapper and WIT bump"
parent: epic-38-host-foreign-agents
covers: [R1]
okrs: [OKR-3]
invariants: [INV-8, INV-10]
context: [crates/maos-manifest/src/manifest.rs, crates/maos-spirit-abi/src/lib.rs, wit/spirit.wit, crates/maos-wasm-host/src/compile.rs, crates/maos-bin/src/spirit_session.rs, xtask/frozen-fixtures.toml, xtask/src/check_fixture_frozen.rs, STABILITY.md]
after: []
refined: false
hitl: true
risk: high
---

# Land the single manifest, wrapper and WIT bump

## Description

Schema 10, `[cli_wrapper]` 3 and `maos:spirit@2.5.0` land once, additively, exactly as the contract states: the `container` class form with its `[container]` table, `protocol = "acp"` with `[cli_wrapper.acp]`, the `capabilities.inference` and `capabilities.tool_call` tables, the `inference` and `tool-call` interfaces and the new `spirit-agent` world. The Host registers both interface versions behind one implementation, schema 9, wrapper 2 and 2.4.0 guests need nothing new, `ABI_VERSION` stays 1, and `STABILITY.md`, the ABI baseline and the version-history table are regenerated. The component compile check learns the two new interface ids and still refuses an unsupported major. A package for the real agent (an ACP Worker whose `argv_prefix` is `serve acp /agent.yaml`, whose env holds `TELEMETRY_ENABLED=false`, `DOCKER_AGENT_HIDE_TELEMETRY_BANNER=1` and `DOCKER_AGENT_NO_TOUR=1`, and whose fs names are plain names) is one of the valid declarations the parser must accept. It runs after the corpus freeze (epic entry condition) and nothing else in E38 edits these files afterwards.

## Requirements

- **R1.01 — freeze pass:** WHEN `cargo xtask check-fixture-frozen` runs with the real-case row frozen and unchanged, the check shall exit 0.
- **R1.02 — tamper refusal:** IF one byte of the frozen `crates/maos-eval/fixtures/real-case-v1/` tree changes, THEN `check-fixture-frozen` shall exit non-zero.
- **R1.03 — tamper naming:** IF one byte of the frozen `real-case-v1` tree changes, THEN `check-fixture-frozen` shall name the changed file.
- **R1.04 — order rule exit:** IF the shared path `crates/maos-bin/src/main.rs` is added to the order rule's implementation paths, THEN `check-fixture-frozen` shall exit non-zero.
- **R1.05 — order finding:** IF a shared path is listed before the freeze, THEN `check-fixture-frozen` shall report `epic-order-weakened` or that path's order finding.
- **R1.06 — pre-freeze commits:** IF pre-freeze commits touch a listed shared path, THEN `check-fixture-frozen` shall fail those commits.
- **R1.07 — schema bump:** The manifest parser shall accept schema 10 as an additive version.
- **R1.08 — wrapper bump:** The manifest parser shall accept `[cli_wrapper]` 3 as an additive version.
- **R1.09 — inference interface:** The `maos:spirit@2.5.0` package shall define the `inference` interface.
- **R1.10 — tool-call interface:** The `maos:spirit@2.5.0` package shall define the `tool-call` interface.
- **R1.11 — agent world:** The `maos:spirit@2.5.0` package shall define the `spirit-agent` world.
- **R1.12 — dual registration:** The Host shall register interface versions 2.4.0 and 2.5.0 behind one implementation.
- **R1.13 — compile check ids:** WHEN a component imports a new interface id, the component compile check shall recognise it.
- **R1.14 — unsupported major:** IF a component imports a `maos:spirit` major other than 2, THEN the component compile check shall refuse it.
- **R1.15 — old inputs:** WHEN the Host loads a schema 9 manifest, wrapper 2 manifest or 2.4.0 guest, the Host shall require no new declaration.
- **R1.16 — verdict parity:** WHEN the Host loads any existing-corpus manifest or built 2.4.0 guest, the Host shall return the pre-change baseline admission verdict.
- **R1.17 — trace parity:** WHEN the Host runs any existing-corpus manifest or built 2.4.0 guest, the Host shall emit the pre-change baseline frame trace.
- **R1.18 — legacy world:** WHEN the Host instantiates a 2.4.0 guest, the Host shall assign it world `spirit`.
- **R1.19 — container form:** WHEN a manifest declares the `container` class form with a valid `[container]` table, the parser shall accept it.
- **R1.20 — ACP worker:** WHEN a manifest declares `protocol = "acp"` with a valid `[cli_wrapper.acp]` table, the parser shall accept it.
- **R1.21 — inference table:** WHEN a schema 10 manifest declares a valid `capabilities.inference` table, the parser shall accept it.
- **R1.22 — tool table:** WHEN a schema 10 manifest declares a valid `capabilities.tool_call` table, the parser shall accept it.
- **R1.23 — real-agent argv:** WHEN an ACP Worker declares `argv_prefix` as `serve acp /agent.yaml` with plain fs names, the parser shall accept it.
- **R1.24 — real-agent env:** WHEN that Worker sets `TELEMETRY_ENABLED=false`, `DOCKER_AGENT_HIDE_TELEMETRY_BANNER=1`, `DOCKER_AGENT_NO_TOUR=1`, the parser shall accept the env.
- **R1.25 — round trip:** WHEN the parser re-serialises a parsed valid new declaration, the parser shall produce the same declaration.
- **R1.26 — absolute executable:** IF a container executable is an absolute path, THEN the parser shall refuse it with a typed error naming the field.
- **R1.27 — parent traversal:** IF a container executable contains `..`, THEN the parser shall refuse it with a typed error naming the field.
- **R1.28 — NUL executable:** IF a container executable contains NUL, THEN the parser shall refuse it with a typed error naming the field.
- **R1.29 — missing pin:** IF a container declaration omits `image_pin`, THEN the parser shall refuse it with a typed error naming the field.
- **R1.30 — default-only pin:** IF a container `image_pin` is default-only, THEN the parser shall refuse it with a typed error naming the field.
- **R1.31 — missing ACP table:** IF `protocol = "acp"` lacks `[cli_wrapper.acp]`, THEN the parser shall refuse it with a typed error naming the field.
- **R1.32 — schema 9 model:** IF a schema 9 manifest carries a model table, THEN the parser shall refuse it with a typed error naming the field.
- **R1.33 — schema 9 container:** IF a schema 9 manifest carries `[container]`, THEN the parser shall refuse it with a typed error naming the field.
- **R1.34 — foreign enum:** IF a native manifest carries a foreign enum value, THEN the parser shall refuse it with a typed error naming the field.
- **R1.35 — unknown key:** IF a declaration carries an unknown key, THEN the parser shall refuse it with a typed error naming the field.
- **R1.36 — reserved env:** IF an env name starts with `MAOS_`, THEN the parser shall refuse it with a typed error naming the field.
- **R1.37 — env limit:** IF a declaration carries 17 env entries, THEN the parser shall refuse it with a typed error naming the field.
- **R1.38 — no silent drop:** IF a declaration is malformed, THEN the parser shall not accept it by dropping the offending field.
- **R1.39 — distinct errors:** The parser shall return each malformed case's own typed error.
- **R1.40 — inference gate:** IF a `spirit-agent` component imports `inference` without its manifest table, THEN the Host shall fail instantiation with `incompatible_world`.
- **R1.41 — tool-call gate:** IF a `spirit-agent` component imports `tool-call` without its manifest table, THEN the Host shall fail instantiation with `incompatible_world`.
- **R1.42 — gate timing:** IF a `spirit-agent` component has an undeclared import, THEN the Host shall refuse it before any call.
- **R1.43 — ABI version:** The ABI shall keep `ABI_VERSION` at 1.
- **R1.44 — stability document:** WHEN the bump lands, the change author shall regenerate `STABILITY.md`.
- **R1.45 — ABI baseline:** WHEN the bump lands, the change author shall regenerate the ABI baseline snapshot.
- **R1.46 — version history:** WHEN the bump lands, the change author shall regenerate the version-history row.
- **R1.47 — matrix check:** WHEN `cargo xtask stability-matrix --check` runs after regeneration, the check shall exit 0.

## Invariants & Boundaries

- Binding invariants: `INV-8` (short handle not stated in entry), `INV-10` (short handle not stated in entry)
- Must not change: `ABI_VERSION` stays 1.
- Must not change: schema 9, wrapper 2 and 2.4.0 guest behaviour, including admission verdicts and frame traces.
- Must not change: refusal of unsupported `maos:spirit` majors.
- Must not change: the frozen `real-case-v1` tree.
- Must not change: schema 10, `[cli_wrapper]` 3 and `maos:spirit@2.5.0` land once, additively, after the corpus freeze.
- Must not change: no other E38 work edits the files of this bump after it lands.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Freeze pass: R1.01 | Real-case row frozen, tree unchanged | Exit 0 | `cargo xtask check-fixture-frozen` |
| NEG frozen fixture: R1.02, R1.03 | Flip one byte under `crates/maos-eval/fixtures/real-case-v1/` | Non-zero exit naming the file | Planted edit, then `check-fixture-frozen` |
| NEG order rule: R1.04–R1.06 | Add `crates/maos-bin/src/main.rs` to the order rule's implementation paths | Non-zero exit; pre-freeze commits touching it fail with `epic-order-weakened` or the path's order finding | Planted listing, then `check-fixture-frozen` |
| Version surface: R1.07–R1.13 | Schema 10, wrapper 3, WIT 2.5.0 inputs | New versions, interfaces and world accepted; both interface versions served by one implementation | Parser tests, Host linking tests, component compile check |
| NEG unsupported major: R1.14 | Component imports a `maos:spirit` major other than 2 | Refused | Component compile check test |
| Compatibility: R1.15–R1.18 | Existing schema 9 and wrapper 2 manifests, built 2.4.0 guest | Load and run unchanged; verdicts and frame traces equal baseline; guest gets world `spirit` | Differential run against recorded pre-change baseline |
| Valid declarations: R1.19–R1.25 | Container, ACP worker (including real-agent package), inference table, tool table | Each parses and re-serialises to the same declaration | Parser round-trip tests |
| NEG manifest declarations: R1.26–R1.32, R1.34–R1.39 | Each malformed case in the verify line | Own typed error naming the field; no field dropped. The planted red states 14 cases, but the verify line lists 11; reconcile before sign-off | One separate test per case |
| NEG compatibility: R1.32, R1.33 | Schema 9 manifest carrying `[container]` or a model table | Refused with a typed error naming the field | Parser tests proving the bump is conditional on schema |
| NEG world gate: R1.40–R1.42 | `spirit-agent` guest with undeclared `inference` or `tool-call` import | `incompatible_world` at instantiation, before any call | Host instantiation tests |
| ABI and stability: R1.43–R1.47 | Regenerated stability artefacts | `ABI_VERSION` reads 1; ABI diff shows version unchanged; matrix check exits 0 | ABI diff, artefact review, `cargo xtask stability-matrix --check` |

Verify: `cargo xtask check-fixture-frozen` passes with the real-case row frozen and fails a planted edit to its frozen tree and a planted pre-freeze listing of a shared path; schema 9 manifests, wrapper 2 and a built WIT 2.4.0 guest load and run unchanged on the new Host with the same verdicts as the pre-change baseline; each valid new declaration parses and each malformed one is refused with a typed error naming the field (container with an absolute, `..` or NUL executable, a missing or default-only `image_pin`, `acp` without `[cli_wrapper.acp]`, a model table on schema 9, a foreign enum value in a native manifest, an unknown key, an env name starting `MAOS_`, 17 env entries); a spirit-agent component without its declaration fails instantiation with `incompatible_world`; the ABI diff shows version 1 unchanged and `stability-matrix --check` passes.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/epic-38-host-foreign-agents.md
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml (entry_condition, versions, manifest, wit)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents.md (D1, D11, Entry condition)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-6, AD-12)

## Notes

- Decided by the operator, 2026-12-25: OD-1 A (Docker Agent v1.174.0), OD-2 A, OD-3 A, OD-4 B; this story starts once the corpus froze.
- Fact that changed the story: the real agent is an ACP Worker, so the package-shape check uses the ACP form; the manifest env rule (16 entries, no MAOS_ prefix, non-secret) already fits the three variables the agent needs (docker-agent@v1.174.0: pkg/telemetry/utils.go:31-33, cmd/root/root.go:100).
