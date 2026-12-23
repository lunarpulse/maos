# Control Map — what MAOS demonstrated, how to reproduce it, what stays yours

Story 25.2 (closes NFR-Comp-6). This is **supporting evidence, not certification, legal advice, a
finding that any operator complies, or a change to any runtime control.** It extends, and does not
broaden, the scope language in [`STABILITY.md`](../../STABILITY.md) ("Substrate-Self Compliance
Scope"): compliance-framework scope remains the operator's responsibility.

## Source labelling (operator ruling 2026-12-09)

No primary standards edition is pinned in this repository. Every standards locator below is
therefore labelled **`mapped; primary text not verified locally`**: the clause was named from
secondary knowledge of the standard and has not been checked against the issuer's text. Nothing in
this map claims clause verification. Candidate source identities, to be pinned by edition and
access date before any clause is relied on: Regulation (EU) 2024/1689; ISO/IEC 42001:2023; NIST
AI RMF 1.0 (NIST AI 100-1); AIUC-1 (no dated revision or snapshot identified; the E015 candidate is unverified).
ISO text is licensed and is not reproduced here.

## Controls

Each row names one delivered mechanism, one invariant or gate (the fully qualified test that witnesses it), one copyable evidence command (run
from a source checkout, with the Cargo features shown) and what the operator still owns. The
command must run at least one test; "0 tests" is not evidence.

| Subject | Framework and locator | Mechanism and bounded claim | Invariant or gate | Evidence command | Operator-owned action |
|---|---|---|---|---|---|
| EU record-keeping | Regulation (EU) 2024/1689, Art. 12; mapped; primary text not verified locally | 23.4 SIEM forward and 23.6 local key seal: a local projected record reaches a file sink and the seal round-trips. Not lossless remote retention, delivery SLA or namespace corroboration; the legacy file sink can miss late rows and replay records. | `airgap_posture_23_6::the_local_key_seal_round_trips_and_the_siem_file_receives_a_record` (feature `network`) | `cargo test -p maos-bin --features network --test airgap_posture_23_6 -- the_local_key_seal_round_trips_and_the_siem_file_receives_a_record --exact` | Select which records to keep, retention duration, sink access, backup and review; SIEM export is not complete statutory record-keeping. |
| EU human oversight | Regulation (EU) 2024/1689, Art. 14; mapped; primary text not verified locally | 24.1 authorizes principal x verb x target before submission and records denied attempts (ADR-062). Permission to act is not a pending approval, approval on every action or an oversight process; shared-bearer mode does not identify a natural person. | `operator_plane_24::ac2_only_the_permitted_triple_reaches_submit_and_a_denial_leaves_one_row_and_no_effect` | `cargo test -p maos-bin --test operator_plane_24 -- ac2_only_the_permitted_triple_reaches_submit_and_a_denial_leaves_one_row_and_no_effect --exact` | Configure identity and policy, designate and train overseers, act on the evidence and check outcomes. |
| ISO/IEC 42001 | ISO/IEC 42001:2023, Annex A.6.2.8 (event logs); mapped; primary text not verified locally | Same local record mechanism as the EU record-keeping row, with the same bounds. | `airgap_posture_23_6::the_local_key_seal_round_trips_and_the_siem_file_receives_a_record` (feature `network`) | `cargo test -p maos-bin --features network --test airgap_posture_23_6 -- the_local_key_seal_round_trips_and_the_siem_file_receives_a_record --exact` | Define the event-log requirements and retention within the AI management system; map the control in the Statement of Applicability. |
| NIST AI RMF | NIST AI RMF 1.0, GOVERN 3.2 (human-AI oversight roles); mapped; primary text not verified locally | Same authorization-and-denial mechanism as the EU human-oversight row, with the same bounds; it evidences who may act, not who is accountable. | `operator_plane_24::ac2_only_the_permitted_triple_reaches_submit_and_a_denial_leaves_one_row_and_no_effect` | `cargo test -p maos-bin --test operator_plane_24 -- ac2_only_the_permitted_triple_reaches_submit_and_a_denial_leaves_one_row_and_no_effect --exact` | Define and assign human-AI oversight roles and responsibilities in the organization. |
| AIUC-1 | AIUC-1, candidate requirement E015 (log model activity), no pinned revision; mapped; primary text not verified locally | Same local record mechanism as the EU record-keeping row, with the same bounds. | `airgap_posture_23_6::the_local_key_seal_round_trips_and_the_siem_file_receives_a_record` (feature `network`) | `cargo test -p maos-bin --features network --test airgap_posture_23_6 -- the_local_key_seal_round_trips_and_the_siem_file_receives_a_record --exact` | Pin an AIUC-1 revision, confirm that E015 (named only as the candidate this witness supports) is the applicable requirement and assess it; MAOS makes no AIUC-1 claim. |

## Installed verification (25.1)

On an installed Host, `maos verify --offline` evaluates the legs `invariant.i1`..`invariant.i14`,
`claim.hole4.publisher_pin`, `claim.hole1.outbound`, `claim.hole3.metering`, `claim.hole5.launch_parity`, `claim.hole2.operator`, `corpus.inventory`, `corpus.enforcement` and `audit.bundle`, prints one verdict per leg
(`PASS`, `FAIL` or `SKIPPED`, where `SKIPPED` is never a pass) and signs the report. It does
**not** execute the SIEM seal test or the operator-authorization test above, so a passing offline
run does not substantiate either row; the rows' commands are source-tree commands and need a
checkout and Cargo. A skipped leg cannot substantiate the control it covers.

## Not claimable at this revision

Not rows, because they are not shown as shipped enforcement for this map: the 24.2 needs-you inbox,
24.3 interactive approval hold, 24.4 policy-driven containment, 24.5 per-Spirit PDP subjects and
24.6 budgets as policy. Their plans are local candidates; promote one only after checking the
delivered story on the target revision, its mechanism and a passing scoped witness. Operator
obligations and roadmap items are never shipped enforcement.
