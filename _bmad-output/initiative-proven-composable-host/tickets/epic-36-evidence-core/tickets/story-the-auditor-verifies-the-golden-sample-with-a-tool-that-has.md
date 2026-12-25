---
id: 1
type: story
title: "The auditor verifies the golden sample with a tool that has no MAOS code"
parent: epic-36-evidence-core
covers: [E36-REQ-09, E36-REQ-18, E36-REQ-20, E36-REQ-21, E36-REQ-22, E36-REQ-23, E36-REQ-25, E36-REQ-26, E36-REQ-27, E36-REQ-28, E36-REQ-35, E36-REQ-61, E36-REQ-64, E36-REQ-65, E36-REQ-68, E36-REQ-72, E36-REQ-73, E36-REQ-74, E36-REQ-84, E36-REQ-95, E36-REQ-99, E36-REQ-100, E36-REQ-101, E36-REQ-102, E36-REQ-103, E36-REQ-104, E36-REQ-106, E36-REQ-107, E36-REQ-108, E36-REQ-109, E36-REQ-110, E36-REQ-112, E36-REQ-113, E36-REQ-114, E36-REQ-135, E36-REQ-136, E36-REQ-138, E36-REQ-158, E36-REQ-159, E36-REQ-160, E36-REQ-161, E36-REQ-170, E36-REQ-185, E36-REQ-214, E36-REQ-215]
invariants: [INV-4, INV-5, INV-6, INV-8, INV-10, E36-INV-1, E36-INV-2]
context: [_bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md, _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md, tools/verify-audit-bundle/verify.py, tools/verify-audit-bundle/README.md]
after: [0, '35.1']
refined: true
hitl: false
risk: high
---

# The auditor verifies the golden sample with a tool that has no MAOS code

## Description

Builds the standalone verifier against the committed fixture and runs every fixture case in a no-network container with no MAOS. The auditor gets per-row verdicts, totals, the two shares and a distinct failure class and exit status for each way a bundle can be wrong.

## Requirements

- **E36-REQ-09 — Witness marker:** The standalone verifier shall report `not externally witnessed` for each checkpoint that carries no witness cosignature.
- **E36-REQ-18 — Older bundles verify:** WHEN the standalone verifier reads a schema v1 bundle with no checkpoint, the standalone verifier shall report a status that is not the pass status.
- **E36-REQ-20 — Clean-room run:** The standalone verifier shall complete a verification on a machine that is not the Host, as defined in Context.
- **E36-REQ-21 — Independence gate:** IF the standalone verifier imports outside the standard-library allow-list, loads code dynamically or names a producer path, THEN the `discipline` workflow shall fail.
- **E36-REQ-22 — Pinned trust only:** The standalone verifier shall accept a signing key only from the auditor's pinned key list, never from the bundle.
- **E36-REQ-23 — Per-row verdicts:** WHEN the standalone verifier checks a bundle whose head it authenticated and whose root it reproduced, the standalone verifier shall report a verdict for every row: in the default report verified rows as runs of consecutive leaf indexes and every other row on its own, and with `--rows` one line per row; otherwise it shall report no row verdict.
- **E36-REQ-25 — Distinct failure classes:** IF a signature, key, tree root, row, chain link or file format fails, THEN the standalone verifier shall exit non-zero and name the class.
- **E36-REQ-26 — Algorithm policy:** IF no verified signature line is from a pinned key with an accepted algorithm, THEN the standalone verifier shall refuse the checkpoint.
- **E36-REQ-27 — Tail counted apart:** WHEN the standalone verifier reports totals and rows lie beyond the head's tree size, it shall report their count as unverified and exclude them from the verified share.
- **E36-REQ-28 — Freshness stated:** The standalone verifier shall print the head's tree size, signing time, the marker `not externally witnessed`, and that freshness is not established.
- **E36-REQ-35 — Unreceipted scrub fails:** IF a row's payload differs from its commitment and no valid signed receipt chain names it, THEN the standalone verifier shall fail the row.
- **E36-REQ-61 — Schema v1 block as a list:** WHEN the standalone verifier reads a schema v1 signature block, the standalone verifier shall treat it as a one-element list under the algorithm policy.
- **E36-REQ-64 — Totals:** WHEN the standalone verifier finishes a bundle whose head it authenticated and whose root it reproduced, the standalone verifier shall report the totals of verified, scrubbed and failed rows; otherwise it shall report no totals.
- **E36-REQ-65 — Verifier meets the fixture:** WHEN CI runs, the standalone verifier shall return the expected verdict for every fixture case.
- **E36-REQ-68 — Signature threshold:** IF a checkpoint carries fewer valid signatures from pinned keys than the required count, THEN the standalone verifier shall refuse the checkpoint.
- **E36-REQ-72 — Every position accounted:** The standalone verifier shall account for each position up to the head's tree size as a verified row, covered scrub or signed expiry range.
- **E36-REQ-73 — Coverage gap fails:** IF a position is unaccounted or a gap is unexplained, THEN the standalone verifier shall exit 1 and name `gap_unexplained`.
- **E36-REQ-74 — Two shares:** WHEN the standalone verifier reports totals, it shall report the share of head size and the share of the accounted denominator, and list every excluded range.
- **E36-REQ-84 — Marker is enforced:** IF a bundle carries that indication and lacks checkpoint evidence, THEN the standalone verifier shall exit non-zero.
- **E36-REQ-95 — Failure names:** The standalone verifier shall name `scrub_unrecorded` for a missing scrub receipt and `scrub_unreceipted` for an unsigned one.
- **E36-REQ-99 — Ranges need receipts:** The standalone verifier shall accept an excluded range only with a valid expiry receipt and the segment's signed manifest.
- **E36-REQ-100 — Backfill gaps need receipts:** The standalone verifier shall require exactly one backfill receipt listing every pre-tree gap below `leaf_count_at_backfill`, else report `evidence_required_missing`.
- **E36-REQ-101 — Empty head fails:** IF the head's tree size is 0, THEN the standalone verifier shall exit 1.
- **E36-REQ-102 — Principal printed:** Once the head is authenticated, the standalone verifier shall print that the head is signed by the Host's own key and that origin and log id are Host-chosen. A run that ends before the head is authenticated (a refused input or a failed gate) prints neither and says the head was not authenticated.
- **E36-REQ-103 — Backfill boundary printed:** Once the head is authenticated, the standalone verifier shall print the index below which rows were first attested at backfill. A run that ends before the head is authenticated prints no boundary and says the head was not authenticated.
- **E36-REQ-104 — Unchecked consistency printed:** WHEN `--consistent-with` is absent, the standalone verifier shall print that consistency with an auditor-held head was not checked.
- **E36-REQ-106 — Trust outside the bundle:** IF the `--trust` path lies inside the bundle directory, THEN the standalone verifier shall refuse it.
- **E36-REQ-107 — No verifier default:** The standalone verifier shall read the accepted algorithms and required signature count from the trust file and apply no default.
- **E36-REQ-108 — Keys pinned per use:** The standalone verifier shall pin keys per use (checkpoint, receipt, manifest), with an optional `valid_through_size` or `retired`.
- **E36-REQ-109 — Bad keys rejected:** IF a key is small-order, non-canonical, duplicate or does not match its id, THEN the standalone verifier shall reject the trust file.
- **E36-REQ-110 — Distinct keys counted:** The standalone verifier shall count distinct public keys toward the required signature count.
- **E36-REQ-112 — Input limits:** The standalone verifier shall enforce 4096 members, 64 GiB per member (8 GiB - 1 in a tar or tar.gz, the most a ustar size field holds; a larger bundle is read as a directory), 128 GiB in total, 16 MiB per line, depth 16 and 20 digits, the last also for the numbers of a receipt body.
- **E36-REQ-113 — Strict parsing:** The standalone verifier shall require strict JSON (no duplicate key, NaN, bare float or boolean where an integer is expected; any valid JSON white space and escape is read, because the signed digest covers the bytes), canonical base64 and safe tar paths and members.
- **E36-REQ-114 — No exception passes:** The standalone verifier shall map every exception to a failure class and exit 2 with `internal_error`, never to a pass.
- **E36-REQ-135 — Verifier exit codes:** The standalone verifier shall exit 0 only when `leaf_count_at_backfill` is 0 and no resume receipt is present.
- **E36-REQ-136 — No verified rows:** IF the head size is above zero and no row is verified or scrubbed, THEN the standalone verifier shall report `no_verified_rows` as a non-pass.
- **E36-REQ-138 — Held at backfill:** The standalone verifier shall verify a row leafed at backfill with a salt and no receipt as `held_at_backfill`, not as original.
- **E36-REQ-158 — Limits shown:** The standalone verifier shall print each limit in force and accept an override.
- **E36-REQ-159 — Strict trust file:** IF the trust file holds an empty value, an unknown value or an unknown field, THEN the standalone verifier shall reject it.
- **E36-REQ-160 — Receipt signatures:** The standalone verifier shall accept a receipt or the index only with one valid signature from a receipt-use key.
- **E36-REQ-161 — Key validity range:** The standalone verifier shall treat `valid_through_size` as a leaf count: a leaf index below it is valid.
- **E36-REQ-170 — Bare floats refused:** The standalone verifier shall refuse a bare JSON number with a fraction or exponent.
- **E36-REQ-185 — Where the bound is checked:** The standalone verifier shall check a receipt's key bound at its leaf index, the range's last leaf index, or `signed_at_size`, never an insertion id.
- **E36-REQ-214 — Resume shown:** WHEN a bundle carries a resume receipt, the standalone verifier shall print that continuity was resumed and which heads were abandoned.
- **E36-REQ-215 — Other exit codes:** The standalone verifier shall exit 3 for any other pass, 1 on failure and 2 if it cannot run.

## Acceptance from the design

- The verifier shall return every fixture verdict, exit status and failure class named in `contract.yaml`, section `verifier`, with the fixture unchanged.
- The verifier shall run every hostile-input case (`json_duplicate_keys` to `lone_surrogate`) to a failure class or exit 2, never a pass.
- The verifier shall pass the Ed25519 vector file that story 36.0 committed, and the Rust dalek test shall agree on the same file.
- `cargo xtask check-verifier-independence` shall be green, and the `evidence-clean-room` job shall be green only if it ran.
- The verifier shall ship `tools/verify-evidence/README.md`, the onboarding page for a person with no MAOS install, listing the verdict vocabulary and stating the freshness limit.

## Invariants & Boundaries

- Binding invariants: `INV-4` (verifiable offline), `INV-5` (fail closed), `INV-6` (no gaps in implementation), `INV-8` (golden sets first), `INV-10` (compatibility), `E36-INV-1` (verifier independence), `E36-INV-2` (no pass by absence)
- Must not change: Standard library only: the verifier imports only the modules in the contract's allow-list and shares no source with the Host's checkpoint producer or with `generate.py` (shared source as the gate measures it, not shared standard-library imports; contract `independence_gate`).
- Must not change: The fixture: this story reads it and never edits it; a different expected verdict needs a new version id under story 36.0's gate.
- Must not change: The Host: this story adds no Host code.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
| --- | --- | --- | --- |
| E36-REQ-20, E36-REQ-21, E36-INV-1 | Run each case in its own `--network=none` container that sees only that case's inputs and `verify.py`, under Python 3.9 and 3.12; plant an import outside the allow-list, a dynamic load and a producer path | Verification completes with no network; the independence gate fails each planted case | `evidence-clean-room` job; `cargo xtask check-verifier-independence` |
| E36-REQ-22, E36-REQ-106 to E36-REQ-110, E36-REQ-159 to E36-REQ-161, E36-REQ-185 | Trust file inside the bundle; bad, duplicate and small-order keys; empty or unknown values; retired key; key bound at leaf index, last leaf index and `signed_at_size` | Keys come only from the pinned list; each bad file is rejected; distinct keys are counted; bounds are leaf counts | Fixture trust and key cases |
| E36-REQ-23, E36-REQ-64, E36-REQ-72 to E36-REQ-74, E36-REQ-27, E36-REQ-99, E36-REQ-100, E36-REQ-101, E36-REQ-135, E36-REQ-136, E36-REQ-138, E36-REQ-170 | Accounting and range cases: retained-expired-retained, unexplained segment, empty log, missing or duplicated backfill receipt, zero verified rows, rows past the head, a bare float | A verdict per row, totals, both shares with excluded ranges, the tail counted apart; `gap_unexplained`, `evidence_required_missing`, `empty_head` and `no_verified_rows` exit 1; exit 0 or 3 only as the contract says | Fixture accounting cases |
| E36-REQ-25, E36-REQ-26, E36-REQ-68, E36-REQ-35, E36-REQ-95, E36-REQ-61, E36-REQ-18, E36-REQ-84 | Flipped signature, wrong and unknown key, algorithm not accepted, threshold two with one key, unreceipted scrub, a valid and an invalid schema v1 block, a v1 bundle, `checkpoint_required` with the checkpoint removed | Each invalid signature, policy, scrub or missing-checkpoint case fails with its applicable class; a v1 signature block is evaluated as a one-element list and passes when valid under policy; a v1 bundle with no checkpoint reports a non-pass status | Fixture signature, scrub and index cases |
| E36-REQ-112 to E36-REQ-114, E36-REQ-158, E36-REQ-215 | Hostile JSON, base64, tar and limit cases with lowered limit flags; any exception | Class `format`, `input_limit` or `input_unreadable`, exit 2 with `internal_error` for an exception, limits printed at start, exit codes 3, 1 and 2 as frozen | Fixture hostile cases |
| E36-REQ-09, E36-REQ-28, E36-REQ-102, E36-REQ-103, E36-REQ-104, E36-REQ-214, E36-REQ-65 | Run a passing case and the resume cases | Once the head is authenticated, output names `not externally witnessed`, freshness not established, Host-chosen origin and log id, the backfill boundary and, with no `--consistent-with`, that consistency was not checked; a resume prints the abandoned heads | Fixture pass and resume cases |

Verify: For every fixture case start a container with `--network=none` that holds only that case's inputs, its trust file and `tools/verify-evidence/verify.py`, under Python 3.9 and again under 3.12, and from outside the container compare each printed verdict, class and exit status with `crates/maos-eval/fixtures/evidence-core-v1/expected/`; then add `import socket` to `verify.py` and see `cargo xtask check-verifier-independence` fail.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/epic-36-evidence-core.md, sections Requirements, Constraints, Operator decisions
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-5--the-standalone-verifier-ad-29 (C-5, AD-29)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-3--the-note-the-evidence-subkey-key-ids-the-trust-file-and-the-policy-ad-27 (C-3, AD-27)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#c-4--the-bundle-receipts-and-accounting-ad-28-ad-34 (C-4, AD-28, AD-34)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md#story-acceptance (per-story acceptance table)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml (verifier, verifier_trust_file, fixture)
- prd — _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/prd-epic-epic-36-evidence-core/prd-epic-epic-36-evidence-core.md#chunky-story-slice-map (story map and requirement ownership)

## Notes

- Name in the PRD and the design: story 36.1.
- Decision (Sofia, 2026-12-23): this story must return the expected verdict for every fixture case (E36-REQ-65), including the consistency cases, while E36-REQ-29, E36-REQ-30 and E36-REQ-105 (the `--consistent-with` behaviour) are owned by story 36.4. The verifier code for the consistency cases lands here because the fixture needs it; story 36.4 owns those clauses on a real Host export. Neither story restates the other's clauses (PRD coverage rule). Two sources pull against each other here, and this is the split.
- Check beyond the criteria (high risk): run the verifier under the Python 3.9 floor and under 3.12 and confirm both print identical JSON verdicts for every fixture case.
- The builder must not be the 36.0 fixture author (design story map).
- Decision (operator, 2026-12-23): OD-6 A: Ed25519 and one valid signature; `trust-file` writes this policy and absent Host keys mean it. The standalone verifier still applies no default.
- Decision (Winston, architect, 2026-12-24; design v1.4.2): corrections from the first build, none changing a fixture byte or verdict. The independence gate allows the strings the contract gives the verifier (`maos.<name>` schema ids and domain tags, the origin prefix `maos/tlog/v1/`, the two vector-file schema ids) and checks shared source, not shared imports, with no exemption for a published algorithm. The fixture runner is `tests/run_fixture.py`. One gzip member is checked by the ISIZE rule with its stated limit; `zlib` is not added. The clean room runs one container per case under Python 3.9 and 3.12. The 64 MiB cap becomes the eighth limit `document_bytes` with the flag `--max-document-bytes`. `head_size` stays set on an exit 2 raised after the gate. E36-REQ-23 is met by the row report and `--rows` (contract `verifier.row_report`); the additive verdict keys are in `json_verdict.other_keys`.
