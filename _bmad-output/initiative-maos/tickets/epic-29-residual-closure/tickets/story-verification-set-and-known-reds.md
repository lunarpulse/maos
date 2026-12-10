---
id: 4
type: story
title: "Verification set and known reds"
parent: epic-29-residual-closure
covers: ["R4"]
after: []
refined: true
hitl: false
risk: medium
---

# Verification set and known reds

## Description

Restore four inherited checks and document exactly what a local verification run covers. This work can start without the collector, packet or metering stories.

## Acceptance criteria

1. **Standing set** (R4)
   **Given** the standing testing contract, **when** a maintainer selects the E24–E28 local verification commands, **then** the list includes maos-journey-test, operator_plane_24, E25 offline verification with verify_25_1 and its no-skip host caveat, journey_fleet, both E27 filed exits and the filed E28 protocol, Butler, Researcher and four Spirit hermetic targets. The shared exit detects a missing required target without invoking Cargo recursively.

2. **Denial and audit disposition** (R4)
   **Given** a refused intake and the native task writer site, **when** the maos-a2a-core manifest_refusal_wire_23_7 and maos-audit fr4_classifier_16_2 targets run, **then** denial_releases_the_shared_gate_before_the_slow_rejected_journal_append observes no held ticket during append; every_writer_site_demanding_a_disposition_has_one matches the measured native_task.rs site in WRITER_SHAPES without exempting it from the scan.

3. **Rotation and chart** (R4)
   **Given** the derived rotation test inventory and the chart in its default and A2A-enabled configurations, **when** xtask lib check_cert_rotation_trigger::tests::every_derived_rotation_test_is_named_by_a_leg and xtask --test container_packaging_22_3::statefulset_template_pins_probe_security_pvc_and_no_door_exposure are exercised in their respective targets, **then** a real existing leg names each derived rotation test, and the chart still forbids operator-door and host-port exposure while allowing only the existing opt-in A2A peer port. Probe, security and PVC checks remain effective.

4. **Limits of local green** (R4)
   **Given** spawned_scope_17_3c and wasm_skill_authoring_20_8, **when** the local result is reported, **then** the testing docs give the environment prerequisites, observed failures and rerun triggers; neither is fixed, masked, or counted as a pass.

## Boundaries

No new xtask gate, hosted jobs, blanket skip, time-based retry or removal of the original behavioral guards. A declared port is not by itself the operator door. Do not claim a provisioned no-skip verification or live Spirit result.

## References

- parent — `_bmad-output/initiative-maos/tickets/epic-29-residual-closure/epic-29-residual-closure.md`, R4 and Constraints.
- evidence contract — `docs/testing/proof-contract.md`.
- evidence contract — `_bmad-output/initiative-maos/tickets/epic-24-multi-operator-control-plane-w9/epic-24-multi-operator-control-plane-w9-retrospective.md`.
- evidence contract — `_bmad-output/initiative-maos/tickets/epic-27-reasoning-model-adapter/epic-27-reasoning-model-adapter.md`.
- evidence contract — `_bmad-output/initiative-maos/tickets/epic-28-spirit-prompts-and-evaluation/epic-28-spirit-prompts-and-evaluation.md`.

## Notes

- Decision: the four witness locations at `b428daae` are `crates/maos-a2a-core/tests/manifest_refusal_wire_23_7.rs:499`, `crates/maos-audit/tests/fr4_classifier_16_2.rs:1042`, `xtask/src/tests/check_cert_rotation_trigger_tests.rs:105` and `xtask/tests/container_packaging_22_3.rs:199-221`. Compare the last one with `packaging/helm/maos/templates/statefulset.yaml:51-55`, not a blanket text ban. Register local commands in `docs/testing/proof-contract.md` or its existing verification-set list.
