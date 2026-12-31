---
title: "The signature object verifies ML-DSA-44 beside Ed25519 and the dependency passes the gates"
ticket: 2
status: done
---
# 37.2 — build record

## Built

`Algorithm::MlDsa44` (verification only), ML-DSA-44 keys in `PinnedKey`, type `0x06` head lines, `maos.verifier-trust.v2`
and `maos.audit-segment.v2` reading, `required_algorithms` in the head check and the manifest check,
`cosignature::CosignatureVerifier` for 37.1's trait. `maosctl audit verify-bundle` and `verify-segments` hold a
manifest to a v2 file's required algorithms whatever key is given beside it.

## Lock file and advisories

New: `ml-dsa` 0.1.3, `module-lattice` 0.2.7, `shake` 0.1.0. Moved: `ctutils` 0.4.5 to 0.4.9. `ml-dsa` states
`rust-version = 1.87`; the workspace is 1.88. The design records RUSTSEC-2025-0144 (signing-side timing, fixed
before this version) and two verification advisories fixed before 0.1.3; `cargo deny check` passes on the new lock.
The crate has not been independently audited: the NIST ACVP `sigVer` tests and torchwood's lines are the
compensation.

## Differs from the story

- The head reader reports a wrong-length ML-DSA line as `signature`; the frozen verifier case names it `format`
  plus `policy_downgrade`, which is `verify.py`'s grammar (37.7).
- No Host key `audit_required_algorithms` yet: a Host that signs no ML-DSA could only refuse to boot with it
  (37.11 adds signing).
- A trust file that pins only ML-DSA manifest keys cannot drive `verify-bundle`; nothing writes such a manifest.

## Checks

`maos-audit` and `maos-tlog` 542/542; planted reds (no required-algorithm check, manifest under the empty context,
required entry skipped) each fail a named test; `check-export-control`, `check-dependency-closure`, `cargo deny`,
the air-gap and minimal feature shapes.
