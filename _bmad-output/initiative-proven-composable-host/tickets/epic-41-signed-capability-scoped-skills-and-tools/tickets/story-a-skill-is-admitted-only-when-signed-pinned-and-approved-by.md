---
id: 2
type: story
title: "A skill is admitted only when signed, pinned and approved by full digest, is read from the Host's copy, is refused below its floor, at a reused version and after revocation, and the ledger is checked against the log"
parent: epic-41-signed-capability-scoped-skills-and-tools
covers: [E41-REQ-03]
okrs: [OKR-4]
invariants: [INV-2, INV-4, INV-5, INV-6]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml, crates/maos-skill/src/admission.rs, crates/maos-skill/src/store.rs, crates/maos-skill/src/discovery.rs, crates/maos-bin/src/admission.rs, crates/maos-bin/src/operator_door.rs, crates/maos-bin/src/operator_trust.rs, crates/maos-bin/src/spawned_lifecycle.rs, crates/maos-cli/src/subcommands.rs, crates/maos-domain/src/governance.rs, docs/controls/failure-modes.toml]
after: [1]
refined: false
hitl: false
risk: high
---

# A skill is admitted only when signed, pinned and approved by full digest, is read from the Host's copy, is refused below its floor, at a reused version and after revocation, and the ledger is checked against the log

## Description

Makes admission mean something. Today an approval binds an id and a version (`crates/maos-skill/src/store.rs:81-91`), the check at launch compares capability kinds and can only refuse (`crates/maos-bin/src/admission.rs:1566-1572`) and discovery reads without a bound (`crates/maos-skill/src/discovery.rs:162`, `:207`). One Host path reads a skill document today: the Researcher puts its own admitted authored skill into a revision prompt, on queue state alone (`spirits/researcher/src/skill_author.rs:73-125`). No `[skills] uses` body has a reader; the binding is built before the first one (41.7) exists. This slice adds the ledger, the Host copy, the full-digest approval, the floor, revocation and the ledger's check against the log, and changes the launch check to read from them.

## Requirements

- **E41-REQ-03a — Signed and pinned:** WHEN a skill is shown or approved, the Host shall verify its manifest as 41.1 defines and refuse an unsigned, unanchored, mismatched or expired one with its code, leaving the ledger and the store byte-identical.
- **E41-REQ-03b — Full-digest approval:** The approval shall name the full 64-hex manifest digest the operator saw, on every route: `maosctl skills approve`, the operator door's skill decision and the inbox `approve` verb. A different digest, a prefix or no digest shall be refused `skill_admission_digest_not_confirmed`.
- **E41-REQ-03c — Host copy:** The Host shall write the skill files from the bytes it hashed to `skill-store/<digest>/` and shall read a skill for use only from there, re-hashing every file and the manifest.
- **E41-REQ-03d — Bounded reads:** The Host shall open, `fstat`, compare with `symlink_metadata`, read at most the bound plus one byte, and refuse a symlink, a special file or an oversized file in bounded time without allocating it.
- **E41-REQ-03e — Floor:** The ledger shall keep the highest admitted version per kind and id, refuse a lower one `skill_admission_downgrade` and the same version with another digest `skill_admission_version_reuse`, and lower the floor only through `approve --allow-downgrade`, which writes a row.
- **E41-REQ-03f — Revocation:** WHEN the operator revokes a skill (`maosctl skills revoke`) or its key leaves the pins file at boot, the Host shall set the ledger state and refuse the skill at the accessor and at the launch check. The policy recompute that makes older tokens fail is wired by 41.4.
- **E41-REQ-03g — Authored skills:** An authored skill shall stay `Pending` and be delivered to nobody until it has been adopted, signed with a pinned key and approved like any other skill; there is no `--sign-with` and no second admission route.
- **E41-REQ-03h — Launch check:** `check_declared_skills` shall resolve `uses` from the ledger and the copy, never from the roots, and shall refuse `skill_escalation` when a skill capability is entitled by no declared scope, by selector.
- **E41-REQ-03i — Log first:** Each decision shall write its `SkillAdmission` row (with the ledger digests before and after) before the copy and the ledger entry; a copy without an entry is swept at boot and an entry without a copy refuses use `skill_admission_store_missing`.
- **E41-REQ-03j — Ledger integrity:** The ledger shall be read with the pins file's protection check (a wrong mode or a symlink is `skill_admission_ledger_unprotected`), and its digest shall equal the after-digest of the newest `SkillAdmission` row (or the before-digest after an interrupted write) at boot and before each load; otherwise all skill use is refused `skill_admission_ledger_mismatch` and the report names it.
- **E41-REQ-03k — Swap:** A hot-swap successor that lists an unadmitted, unsigned or revoked skill shall be refused, at both forms of swap. The gate is on main (PR #82); this slice keeps and extends its red cases.
- **E41-REQ-03l — Authored document:** The Researcher shall take a revision base only from an entry the ledger agrees is admitted, and its document from `maos_skill::verified::load`.
- **E41-REQ-03m — Anchor kept:** WHEN the newest `SkillAdmission` row is older than 92 days and the ledger has passed its check, the Host shall write it again (outcome `anchored`) at boot and once a day, so that audit retention does not remove the row the ledger is checked against.

## Acceptance from the design

- There is no switch: no key turns the check off, to warn or to observe.
- The queue file `maos.skill-queue.v2` is unchanged. Admitted means queue `Admitted` and a ledger entry whose digest equals the copy's.
- A Host that is not running for longer than the rest of the retention window can still lose the row and then refuses `skill_admission_ledger_mismatch`.
- Stated limits, carried to the claim: a restored older ledger beside an older binary erases the floor and revocations; undoing exactly the newest change, or rewriting the log too, is not detected.

## Invariants & Boundaries

- Binding invariants: `INV-2`, `INV-4`, `INV-5`, `INV-6`
- Must not change: `maos-kernel-core`; the FR39 rule that nothing is auto-admitted (`crates/maos-skill/src/lib.rs:23`).
- Must not change: the queue entry id (`seal()`), so existing approvals keep their ids.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E41-REQ-03a | Unsigned, unanchored, wrong key, tampered, extra file, expired | Each refused with its code; ledger and store unchanged | Frozen scenarios |
| E41-REQ-03b | Approve with another digest, and with a prefix of the shown one | `skill_admission_digest_not_confirmed` | Automated test |
| E41-REQ-03c | Edit the root file after approval; edit the copy by one byte | The accessor returns the admitted bytes; `skill_admission_content_changed` | Automated test |
| E41-REQ-03d | A 2 GiB file, a FIFO, a symlink to a device, a swap after the hash | Refused in bounded time; memory flat; the swap not followed | Bounded-time test |
| E41-REQ-03e | A lower version, the same version with another digest, `--allow-downgrade` | `skill_admission_downgrade`; `skill_admission_version_reuse`; a row and a lowered floor | Frozen sequence |
| E41-REQ-03f | Revoke; remove the key from the pins file and boot | The accessor and the launch check refuse | Automated test |
| E41-REQ-03g | An authored skill before and after adopt, sign, approve | `Pending` and delivered to nobody; usable only after approval | Automated test |
| E41-REQ-03h | A skill capability broader than the Spirit's declared scope of the same kind | `skill_escalation` | The case the kind-only comparison passes |
| E41-REQ-03i | Crash between the row, the copy and the entry | Boot sweeps or refuses; no admitted entry without a copy | Fault test |
| E41-REQ-03j | Flip `revoked` to `admitted`; lower a floor; chmod 0666 | `skill_admission_ledger_mismatch`; `skill_admission_ledger_unprotected` | Tamper test |
| E41-REQ-03k | A successor listing an unadmitted or revoked skill | Refused at both forms of swap | Red cases on main |
| E41-REQ-03l | A queue entry marked `Admitted` with no ledger entry; an edited queue payload | No revision base; the prompt holds the admitted bytes | Automated test |
| E41-REQ-03m | `audit_keep_days` set, a ledger untouched past the window | A new row; the ledger stays usable after the old segment is gone | Rotation test with a set clock |
| Planted reds | Admit with no signature file and no pins file; read the root at use; compare versions as strings; record the revocation and still serve the skill; flip `revoked` and read without the digest check | Each fails a named test | Planted red |

Verify: Run the admission tests (all pass), apply each of the five planted edits in turn (each fails a named test), revert, then run `cargo xtask check-failure-modes` and the golden runner (pass).

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/epic-41-signed-capability-scoped-skills-and-tools.md, section Done when
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools.md#6-seam-s2-skill-admission-use-update-downgrade-revocation
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-41-signed-capability-scoped-skills-and-tools/arch-epic-epic-41-signed-capability-scoped-skills-and-tools/contract.yaml (admission_ledger, skill_store, governance_event, controls)
- spec — https://theupdateframework.github.io/specification/latest/ (rollback and freeze checks, read 2026-12-25)

## Notes

- Code anchors (main `6c84279b`): the queue writer's rule at `crates/maos-skill/src/store.rs:1-3`, its atomic write at `:279-310`; the serialisation mutex at `crates/maos-bin/src/admission.rs:1538`; the daemon's start-up skill block at `crates/maos-bin/src/main.rs:5920-5974`; the operator door's skill decision at `crates/maos-bin/src/operator_door.rs:5025-5088` and the inbox's verbs at `crates/maos-bin/src/inbox_door.rs:150-176`, with the client's closed schema at `crates/maos-cli/src/inbox.rs:38-57`; `maosctl skills list/show/approve/reject` exist and are extended; the pins file's protected reader `crates/maos-bin/src/operator_trust.rs` (`read_installer_file`, used at `publisher_trust.rs:126`); the hot-swap successor at `crates/maos-bin/src/spawned_lifecycle.rs:1152-1248`.
- Decided by the operator, 2026-12-25, and shaping this story: OD-2 (no warning release), OD-5 D (no special authored path) and OD-6 C (pins removal and the operator command; no imported statement).
- The door's skill decision carries no digest today, so the plan adds the field and says how the inbox's closed schema takes the argument and what an older `maosctl` prints. It says how to select the newest row at boot without reading every sealed segment, and how the operator recovers from a ledger mismatch. It may split revocation into its own slice if the plan exceeds one agent's work.
- The Host copy is the first Host consumer path for a skill body (`maos_skill::verified::load`); until 41.7 builds the Worker consumer the use-time control protects the accessor only.
