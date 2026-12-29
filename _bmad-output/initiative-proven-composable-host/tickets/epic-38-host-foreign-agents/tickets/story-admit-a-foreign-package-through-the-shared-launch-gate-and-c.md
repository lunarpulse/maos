---
id: 2
type: story
title: "Admit a foreign package through the shared launch gate and carry one verified artifact to launch"
parent: epic-38-host-foreign-agents
covers: [R2]
okrs: [OKR-3, OKR-1]
invariants: [INV-3, INV-5]
context: [crates/maos-bin/src/launch_preflight.rs, crates/maos-bin/src/host_config.rs, crates/maos-bin/src/budget_gate.rs, crates/maos-bin/src/publisher_trust.rs, crates/maos-kernel-core/src/security/sandbox/t3/image_lock.rs, crates/maos-kernel-core/src/security/sandbox/t3/image_verify.rs, docs/controls/failure-modes.toml]
after: [1, '35.5', '35.6', '35.7']
refined: false
hitl: false
risk: high
---

# Admit a foreign package through the shared launch gate and carry one verified artifact to launch

## Description

Extend the launch gate list (E35.7) for the `container` and ACP forms: publisher pin (E35.6), signature, manifest, the new `foreign_agents` switch, the verified lock selected by `image_pin` through `resolve_pin` (never the default entry), executable shape, declared scopes (a loopback scope needs the existing `outbound_private` declaration), fs-root names mapped by the new `foreign_fs_roots` key and refused when they overlap a protected root, tool names that the new `foreign_tools` catalogue classifies `cost = free`, an image configuration with no declared volume and no health check (judged by `image inspect` on the pinned digest), and the AD-5 budget policy (E35.5) as a gate verdict in both switch positions. The gate builds one `ForeignLaunchArtifact`; the artifact gate dispatches on form so no foreign form needs a WASM engine or a held component. `validate --host` and boot evaluate the same gate. Starting a run and refusing a paid attempt are witnessed in 38.3, 38.5 and 38.8, where launch and dispatch exist. Adds the failure-mode row `foreign_admission`. With the ruled agent the image is `FROM scratch` with the agent binary, `LICENSE` and `agent.yaml`: the volume and health-check refusal is witnessed on the real image's configuration and on fixture images that declare each, and the lock entry is signed by a CI test key (OD-3).

## Requirements

- **R2.01 — foreign forms:** WHEN a `container` or ACP package is submitted, the shared launch gate list shall evaluate it.
- **R2.02 — same disposition:** WHILE state is unchanged, `maos preflight`, `validate --host`, and the boot gate shall return the same disposition.
- **R2.03 — same gate list:** WHILE state is unchanged, `maos preflight`, `validate --host`, and the boot gate shall return the same ordered gate list.
- **R2.04 — no engine:** WHEN evaluating a foreign package, each of the three entry points shall report `wasm_engine` as false.
- **R2.05 — form dispatch:** WHEN evaluating an artifact, the artifact gate shall dispatch on package form.
- **R2.06 — no component:** WHEN admitting a foreign form, the artifact gate shall complete admission without holding a WASM component.
- **R2.07 — publisher pin:** IF an unpinned key signed the package, THEN the gate shall refuse the package.
- **R2.08 — trust first:** IF the publisher or signature check fails, THEN the gate shall evaluate no later gate.
- **R2.09 — paired rewrite:** IF the package and its pin file are edited together, THEN the gate shall refuse on the signature.
- **R2.10 — manifest:** WHEN admitting a foreign package, the gate shall check its manifest.
- **R2.11 — foreign switch:** IF the `foreign_agents` key is absent, THEN the gate shall refuse both foreign forms.
- **R2.12 — pin selection:** WHEN a package names an `image_pin`, the gate shall select that verified lock entry through `resolve_pin`.
- **R2.13 — non-default pin:** WHEN a package names a signed non-default pin, the gate shall return that entry's digest.
- **R2.14 — omitted pin:** IF a package omits its pin name, THEN the gate shall refuse rather than select the default entry.
- **R2.15 — unlisted pin:** IF a package names an unlisted pin, THEN the gate shall refuse the package.
- **R2.16 — unsigned pin:** IF the named lock entry is unsigned, THEN the gate shall refuse the package.
- **R2.17 — staging:** IF the pinned image is unstaged, THEN the gate shall refuse the package.
- **R2.18 — executable shape:** WHEN admitting a foreign package, the gate shall check the executable shape.
- **R2.19 — declared scopes:** WHEN admitting a foreign package, the gate shall check its declared scopes.
- **R2.20 — loopback refusal:** IF a loopback egress scope lacks an `outbound_private` declaration, THEN the gate shall refuse before a process exists.
- **R2.21 — loopback accepted:** WHEN that same package declares `outbound_private`, the gate shall accept it.
- **R2.22 — root mapping:** WHEN a package names fs roots, the gate shall map each name through `foreign_fs_roots`.
- **R2.23 — unknown root:** IF an fs-root name is unknown, THEN the gate shall refuse the package.
- **R2.24 — protected overlap:** IF a mapped root equals, contains, or lies inside a protected root, THEN the gate shall refuse the package.
- **R2.25 — unlisted tool:** IF a tool is absent from `foreign_tools`, THEN the gate shall refuse the package as unpriced.
- **R2.26 — free tools:** IF `foreign_tools` does not classify a named tool `cost = free`, THEN the gate shall refuse the package.
- **R2.27 — image inspection:** WHEN judging image configuration, the gate shall read it through `image inspect --format '{{json .Config}}'` on the pinned digest.
- **R2.28 — admission volume:** IF the image declares a volume at admission, THEN the gate shall refuse the package.
- **R2.29 — admission health check:** IF the image declares a health check at admission, THEN the gate shall refuse the package.
- **R2.30 — pre-create volume:** IF the image declares a volume just before create, THEN the pre-create check shall refuse the launch.
- **R2.31 — pre-create health check:** IF the image declares a health check just before create, THEN the pre-create check shall refuse the launch.
- **R2.32 — clean image:** WHEN the real image configuration lacks both `Volumes` and `Healthcheck` keys, the gate shall accept it.
- **R2.33 — budget refusal:** IF `budget_refusal = refuse` and the subject lacks a budget entry, THEN the gate shall refuse `budget_absent`.
- **R2.34 — default budget verdict:** WHEN `budget_refusal` is absent for a subject lacking a budget entry, the gate shall return accepted.
- **R2.35 — unbudgeted warning:** WHEN `budget_refusal` is absent for a subject lacking a budget entry, the gate shall emit the `unbudgeted` warning.
- **R2.36 — zero budget:** WHEN a budget is explicitly zero, the gate shall accept it in both switch positions.
- **R2.37 — one artifact:** WHEN the gate accepts a foreign package, the gate shall build one `ForeignLaunchArtifact`.
- **R2.38 — artifact identity:** WHEN building the artifact, the gate shall record pin name, image digest, executable, argv, env.
- **R2.39 — artifact authority:** WHEN building the artifact, the gate shall record egress scopes, fs roots with mode, tool names.
- **R2.40 — artifact standing:** WHEN building the artifact, the gate shall record shim sha256, budget standing.
- **R2.41 — no re-read:** WHEN launching, the launch path shall re-read no artifact value from disk.
- **R2.42 — typed refusal:** IF the gate refuses a package, THEN the gate shall return the refusal's typed code.
- **R2.43 — no container:** IF a foreign package is refused, THEN the launch path shall make zero runtime `create` calls.
- **R2.44 — failure mode:** WHEN this story is delivered, the failure-mode table shall include the `foreign_admission` row.

## Invariants & Boundaries

- Binding invariants: `INV-3` (handle not stated in entry), `INV-5` (handle not stated in entry).
- Must not change: `validate --host` and boot evaluate the same gate.
- Must not change: a loopback scope relies on the existing `outbound_private` declaration.
- Must not change: the image pin's trust root is the digest in the signed lock entry (OD-2, OD-3), not a release publisher signature.
- Must not change: run start and paid-attempt refusal are witnessed in stories 38.3, 38.5 and 38.8, not here.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Gate parity (R2.01–R2.06, R2.10, R2.18, R2.19) | Signed non-WASM container package (fixture ADR-032 image) and ACP package, unchanged state | Same disposition and ordered gate list at all three entry points; `wasm_engine` false; no component held | Compare `maos preflight`, `validate --host` and boot results |
| Launch artifact (R2.37–R2.41) | Accepted foreign package | One artifact with every listed value; launch re-reads none from disk | Test reads back each value |
| Non-default pin (R2.12, R2.13) | Lock with two entries signed by the CI test key; package names the non-default one | Accepted with that entry's digest | Admission test |
| Negative: publisher and signature (R2.07, R2.08) | Package re-signed by an unpinned key | Typed refusal before any later gate; zero `create` calls | Inspect ordered gate list and runtime stub |
| Negative: pin selection (R2.14–R2.16) | Pin omitted, unlisted pin, or unsigned entry | Each refused with a typed code; zero `create` calls | Admission tests with runtime stub |
| Negative: package and pin rewrite (R2.09) | Package and pin file edited together | Refused on the signature; zero `create` calls | Admission test with runtime stub |
| Negative: staging (R2.17) | Unstaged image | Typed refusal; zero `create` calls | Runtime stub |
| Negative: `foreign_agents` switch (R2.11) | Key absent, container and ACP forms | Both refused; zero `create` calls | Admission test per form |
| Negative: fs roots (R2.22–R2.24) | Unknown name; root equal to, containing, or inside a protected root | Four typed refusals; zero `create` calls | One test per case |
| Negative: tools (R2.25, R2.26) | Tool absent from `foreign_tools`, or not classified `cost = free` | Refused; an absent tool is refused as unpriced; zero `create` calls | Admission test with runtime stub |
| Negative: image configuration (R2.27–R2.31) | Fixture image with `VOLUME /data`; fixture image with `HEALTHCHECK` | Each refused at admission and at pre-create; zero `create` calls | Test both checkpoints for each fixture |
| Real image (R2.32) | Staged real image (`FROM scratch`: agent binary, `LICENSE`, `agent.yaml`) | No `Volumes` or `Healthcheck` keys; accepted | Read configuration through `image inspect --format '{{json .Config}}'` |
| Negative: egress (R2.20) | Loopback scope, no `outbound_private` declaration | Refused before a process exists; zero `create` calls | Admission test with runtime stub |
| Egress declared (R2.21) | Same package with `outbound_private` declared | Accepted | Admission test |
| Negative: budget (R2.33) | `budget_refusal = refuse`, no budget entry | Refused `budget_absent`; zero `create` calls | Admission test with runtime stub |
| Budget accepted (R2.34–R2.36) | Key absent with no entry; explicit zero in both positions | Missing entry accepted with `unbudgeted` warning; zero accepted | Test both switch positions |
| Refusal contract (R2.42, R2.43) | Each refusal in the verify line | Its typed code; zero `create` calls | Runtime stub |
| Failure-mode row (R2.44) | Delivered failure-mode table | `foreign_admission` row present | Review the table |

Verify: A signed non-WASM container package and an ACP package pass `maos preflight` and `validate --host` with the same verdict as the boot gate for unchanged state, with no WASM engine and no component held, and yield one artifact whose pin, executable, argv, env, shim digest and budget standing the test reads back; a non-default signed pin is selected by name, and an unsigned, unlisted or default-only pin is refused; rewriting package and pin file, an unstaged image, the `foreign_agents` key absent, an unknown fs-root name, a root equal to, containing or inside a protected root, a tool absent from the catalogue, an image declaring a volume, an image declaring a health check, a loopback egress scope with no `outbound_private` declaration and a missing budget under `refuse` each refuse with no container created; under the default switch the verdict is accepted with the `unbudgeted` warning; an explicit zero is accepted; the real image's configuration (from the staged image, OD-3) shows no volume and no health check and is accepted.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/epic-38-host-foreign-agents.md
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml (admission, host_configuration, durable_operations.protected_roots, real_agent)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents.md (D2, D3, D10)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-5, AD-7, AD-15)

## Notes

- Facts that changed the story: the release ships no checksum or signature, so the pin's trust root is the digest in the signed lock entry (OD-2, OD-3), not a publisher signature; the real image is `FROM scratch`, so the volume and health-check refusal has a real positive case.
- The container form has no real-agent witness (the agent speaks ACP only); its admission uses a fixture ADR-032 image.
