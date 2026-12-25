---
id: 2
type: story
title: "A skill is admitted only when signed, pinned and approved by digest, is read from the Host's copy, and is refused below its floor, at a reused version and after revocation"
parent: epic-41-signed-capability-scoped-skills-and-tools
covers: [E41-REQ-03]
okrs: [OKR-4]
invariants: [INV-2, INV-4, INV-5, INV-6]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml, crates/maos-skill/src/admission.rs, crates/maos-skill/src/store.rs, crates/maos-skill/src/discovery.rs, crates/maos-bin/src/admission.rs, crates/maos-bin/src/operator_door.rs, crates/maos-cli/src/subcommands.rs, crates/maos-domain/src/governance.rs, docs/controls/failure-modes.toml]
after: [1]
refined: false
hitl: false
risk: high
---

# A skill is admitted only when signed, pinned and approved by digest, is read from the Host's copy, and is refused below its floor, at a reused version and after revocation

## Description

Makes admission mean something. Today an approval binds an id and a version (`crates/maos-skill/src/store.rs:81-91`), the check at launch compares capability kinds (`crates/maos-bin/src/admission.rs:1546-1550`) and discovery reads without a bound (`crates/maos-skill/src/discovery.rs:162`, `:207`). This slice adds the ledger, the Host copy, the digest-bound approval, the floor and revocation, and changes the launch check to read from them.

## Requirements

- **E41-REQ-03a — Signed and pinned:** WHEN a skill is shown or approved, the Host shall verify its manifest as slice 1 defines and refuse an unsigned, unanchored, mismatched or expired one with its code, leaving the ledger and the store byte-identical.
- **E41-REQ-03b — Digest-bound approval:** The approval shall name the manifest digest the operator saw; a different digest shall be refused `skill_admission_digest_not_confirmed`.
- **E41-REQ-03c — Host copy:** The Host shall write the skill files from the bytes it hashed to `skill-store/<digest>/` and shall read a skill for use only from there, re-hashing every file and the manifest.
- **E41-REQ-03d — Bounded reads:** The Host shall open, `fstat`, compare with `symlink_metadata`, read at most the bound plus one byte, and refuse a symlink, a special file or an oversized file in bounded time without allocating it.
- **E41-REQ-03e — Floor:** The ledger shall keep the highest admitted version per kind and id, refuse a lower one `skill_admission_downgrade` and the same version with another digest `skill_admission_version_reuse`, and lower the floor only through `approve --allow-downgrade`, which writes a row.
- **E41-REQ-03f — Revocation:** WHEN a skill is revoked by the operator or by an imported signed statement with a higher serial, the Host shall set the ledger state, recompute the effective sets, and call `revoke_all_for_pid` for each pid whose set shrank.
- **E41-REQ-03g — Authored skills:** An authored skill shall stay `Pending` and unusable until the operator signs it with a pinned key at approval and names its capabilities.
- **E41-REQ-03h — Launch check:** `check_declared_skills` shall resolve `uses` from the ledger and the copy, never from the roots, and shall refuse `skill_escalation` when a skill capability is entitled by no declared scope, by selector.
- **E41-REQ-03i — Log first:** Each decision shall write its `SkillAdmission` row before the copy and the ledger entry; a copy without an entry is swept at boot and an entry without a copy refuses use `skill_admission_store_missing`.

## Acceptance from the design

- There is no switch: no key turns the check off, to warn or to observe.
- The queue file `maos.skill-queue.v2` is unchanged. Admitted means queue `Admitted` and a ledger entry whose digest equals the copy's.
- Stated limit, carried to the claim: a restored older ledger erases the floor and revocations; the log row digest of every ledger change is the detection.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-4`, `INV-5`, `INV-6`
- Must not change: `maos-kernel-core`; the FR39 rule that nothing is auto-admitted (`crates/maos-skill/src/lib.rs:23`).
- Must not change: the queue entry id (`seal()`), so existing approvals keep their ids.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E41-REQ-03a | Unsigned, unanchored, wrong key, tampered, extra file, expired | Each refused with its code; ledger and store unchanged | Frozen scenarios |
| E41-REQ-03b | Approve with a digest other than the shown one | `skill_admission_digest_not_confirmed` | Automated test |
| E41-REQ-03c | Edit the root file after approval; edit the copy by one byte | The accessor returns the admitted bytes; `skill_admission_content_changed` | Automated test |
| E41-REQ-03d | A 2 GiB file, a FIFO, a symlink to a device, a swap after the hash | Refused in bounded time; memory flat; the swap not followed | Bounded-time test |
| E41-REQ-03e | A lower version, the same version with another digest, `--allow-downgrade` | `skill_admission_downgrade`; `skill_admission_version_reuse`; a row and a lowered floor | Frozen sequence |
| E41-REQ-03f | Revoke while a token minted before is held | `verify_and_audit` fails the old token | Kernel-facing test through the public port |
| E41-REQ-03g | An authored skill, unsigned and then signed | Pending and unusable; usable only after signing with a pinned key | Automated test |
| E41-REQ-03h | A skill capability broader than the Spirit's declared scope of the same kind | `skill_escalation` | The case the kind-only comparison passes |
| E41-REQ-03i | Crash between the row, the copy and the entry | Boot sweeps or refuses; no admitted entry without a copy | Fault test |
| Planted reds | Admit with no signature file and no pins file; read the root at use; compare versions as strings; record the revocation and skip `revoke_all_for_pid` | Each fails a named test | Planted red |

Verify: Run the admission tests (all pass), apply each of the four planted edits in turn (each fails a named test), revert, then run `cargo xtask check-failure-modes` and the golden runner (pass).

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/epic-41-signed-capability-scoped-skills-and-tools.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools.md#6-seam-s2-skill-admission-use-update-downgrade-revocation
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml (admission_ledger, skill_store, revocation_statement, governance_event, controls)
- spec — https://theupdateframework.github.io/specification/latest/ (rollback and freeze checks, read 2026-12-25)

## Notes

- Code anchors (main tree, HEAD 0ebb5961): the queue writer's rule at `crates/maos-skill/src/store.rs:1-3`, its atomic write at `:279-310`; the serialisation mutex at `crates/maos-bin/src/admission.rs:1518`; the daemon's start-up skill block at `crates/maos-bin/src/main.rs:5711-5765`; `revoke_all_for_pid` at `crates/maos-kernel-core/src/capability/mod.rs:611`; the operator door's skill decision at `crates/maos-bin/src/operator_door.rs:4851-4903`.
- Held by OD-2 (no warning release), OD-5 (authored skills) and OD-6 (revocation sources).
- The plan checkpoint confirms that the operator door can carry the digest and key arguments without a wire change; if not it stops and asks Main. It may split revocation into its own slice if the plan exceeds one agent's work.
- The Host copy is the first Host consumer path for a skill body (`maos_skill::verified::load`); until slice 7 builds the Worker consumer the use-time control protects the accessor only.
