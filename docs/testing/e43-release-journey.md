# Epic 43 release journey (story 43.15)

Run on commit `65de259b` with `packaging/okr-inputs.sh`, on one Linux x86-64 workstation, 2026-12-28. The report
it wrote says every section passed. **Accepted by the operator on 2026-12-30**, with the limits below; OKR-1 reads
Good.

## Crash suite

| Measure | Value |
|---|---|
| Frozen cases graded as one run (`task-crash-v1`) | 51, 0 findings |
| Declared crash points reached | 39 of 39 |
| Committed task ids | 50 |
| Acknowledged / committed but not acknowledged | 44 / 6 |
| Committed ids with exactly one permitted outcome | 50 |
| Duplicate deliveries under OD-2 B | 0 |

Outcomes: 31 completed, 1 halted, 18 failed with a typed reason (7 `interrupted_effect_unknown`, 3
`spirit_unloaded`, 2 `dispatch_refused`, 2 `erased`, 1 each of `accept_audit_unavailable`,
`assertion_not_replayable`, `legacy_interrupted`, `retry_exhausted`).

## Other checks

| Check | Result |
|---|---|
| Ordering model (TLC, offline) | three configurations hold; every committed mutant is caught |
| Trace check | 51 traces accepted, 610 events' edges |
| Policy gate | 44 tests with the pinned cvc5, none ignored |
| Erasure (K24 to K28, K38) and restore (K29 to K31, K37, K39) | passed |
| Shipped Host holds no crash point | passed |
| Control map | `claim.hole1` to `claim.hole7` at PASS (`claims_hold_35`); hole 3 names `budget_refusal` |
| Kernel | 22,938 counted lines of a 24,000 ceiling; Epic 43 changed no kernel file |

## What this reads

- **E43 closed holes 6 and 7** (atomic acceptance at the door, durable A2A message ids), each with its own leg.
- **OKR-7:** Passable and Good are met by the graded run. The conditions of Excellent are met by the run together
  with the model and trace checks: every declared boundary reached, the model checked, the event order of the
  suite checked against it.
- **OKR-1:** all seven holes are closed and their legs pass, which is the Good band. Whether the seven witnesses
  amount to "held by fault injection in CI", the Excellent band, was not ruled; this record does not claim it.

## Limits

- No claim is made that any effect outside the Host happens exactly once.
- The suite runs a `crash-points` build; the shipped Host is a different binary.
- A crash is a killed process on a healthy disk. No power loss or torn write is shown.
- A halt held only in memory is lost across a kill (Epic 42).
- A store and a log restored together from the same earlier moment are not detectable.
- The model is finite and is not the code.
- The hole 3 leg is closed with `budget_refusal = refuse`; the v1.2.0 default `warn` is a recorded boundary.

## Not shown here

The planted reds of the story are held by the tests of their owners (the evaluator's missing-case and
missing-hook tests, the crash-point scanner's self-test, the model's self-test, the report builder's tests), not
rerun as one journey. The released report is verified offline by `release.yml`, which has not run on this tree.
