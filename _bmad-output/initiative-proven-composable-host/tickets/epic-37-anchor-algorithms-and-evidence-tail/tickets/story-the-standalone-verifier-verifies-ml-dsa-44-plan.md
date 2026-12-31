---
title: "The auditor verifies a witness cosignature offline with a freshness bound of their own, and a cut tail is detected"
ticket: 6
status: done
---
# 37.7 — build record

## Built

`verify.py`: FIPS 204 ML-DSA-44 verification in the standard library (`ml_dsa_44_verify`), type 0x06 lines for the
Host and witnesses, trust file v2 with `required_algorithms` and `policy_downgrade`, `maos.audit-segment.v2`
manifests. Same independent authorship as 37.6.

## Differs from the story

- The verification time was measured on the build machine only (2.8 ms per signature, limit 2 s); Python 3.9 was
  checked for syntax here and runs the cases in the clean-room job.
- The 79 captured torchwood signatures store a message digest only, so they are not re-verified here; the 7
  captured note lines and the 15 ACVP `sigVer` tests are.

## Checks

The `algorithms` cases within `run_anchor.py --all`; ACVP 15/15; a flipped signature bit refused; planted: a missing
required algorithm counted as present fails `trust_v2_required_algorithm_missing_policy_downgrade`,
`trust_v2_stripped_pq_line` and `ml_dsa_wrong_length`.
