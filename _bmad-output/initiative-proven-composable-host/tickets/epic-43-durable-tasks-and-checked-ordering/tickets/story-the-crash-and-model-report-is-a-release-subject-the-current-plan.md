---
title: 'pch/43.14 The crash report, the policy tool and the pinned solver are release subjects'
type: feature
ticket: 14
created: '2026-12-28'
status: done
---

# 43.14 — build record

## Built

- `task-crash-suite` job: every frozen case on real Hosts, `check-trace` over the traces, results kept.
- `maos preflight` and `--upgrade`: `policy_check_unavailable`, `policy_check_platform_unsupported`,
  `policy_check_digest_mismatch`.
- Releases carry `maos-policy-check-<target>` and `maos-cvc5-<target>`; the deb, rpm, PKGBUILD and formula install
  them with cvc5's licence and the upstream archive digests. The crate's binary is renamed from `policy-check`.
- `maos-okr-report.json`: `packaging/okr-inputs.sh` runs every input on the tree, `packaging/okr-report.py` builds
  it, `release.yml` job `okr-report` (read-only, no secret) produces it and `sign-and-publish` signs it.

## Where this differs from the story or the contract

| Text | Built | Why |
|---|---|---|
| `packaging/cvc5-pin.json` | `crates/maos-policy-check/pins.json` (43.12), now with a macOS arm64 pin | One pin file |
| Architect's proposal: the release job consumes `discipline` artifacts | The inputs are run again on the tagged commit, in their own job | No trust in another run; a rehearsal works on a commit that has no such run |
| `policy_check_digest_mismatch` for cvc5 **or policy-check** | cvc5 only; the tool is checked for presence | `maos` and the tool are built together, so `maos` cannot hold the tool's digest |
| "deliveries per attempt", "kernel delta" | From the per-case results; delta against the previous release tag's kernel pin | The evaluator reports per task; the baseline at this revision always equals the source |
| `release-dry-run --evidence` | Takes `--okr-report FILE`; CI passes a labelled stand-in | Building the report needs the crash suite, TLC and Linux x86-64 |

The deb `control` file is unchanged: the licence ships as `debian/copyright`.

## To be agreed by E36's owner

E36's release evidence now counts six programs and the solver per target (21 binary-class subjects, not 15), the
inventory takes a `vendored` field, and there is one more recipe subject.

## Decided by the operator before a tag: cvc5's LGPL libraries (2026-12-30)

Option A: ship the licence texts and the sources. The pinned cvc5 links GMP and LibPoly (LGPL-3.0), and its Linux
executables are fully static, so they also contain glibc (LGPL-2.1 or later), which the first record missed.

- Every release carries `maos-cvc5-sources.tar`: the source of cvc5 and of each linked library, the licence texts and
  relink instructions. `scripts/policy-toolchain.sh bundle-sources` builds it from the digests in `pins.json`; assembly
  refuses a release without it.
- Every package installs all the licence texts and the address of that file, not cvc5's `COPYING` alone.
- Followed once from the bundle, with no network and a changed GMP: cvc5 linked with the changed library and solved a
  problem (x86-64, without line editing). The glibc instructions were not run.

This is not legal advice. Whether it meets each licence for a commercial distribution is for a lawyer.

## Review

One fresh-context review of the diff. Fixed: the offline-proof job still built the old binary name; the signing job
ran the test suite; unknown or missing mutant rows passed; one `ok` line passed the policy section; assembly signed a
report that did not pass; the recipes lacked the upstream digests. Not changed: a case graded twice keeps one copy
(both tests assert it); preflight prints only its JSON document.

## Verification

Local: `xtask` 1572/1572, the six `packaging/test_*.py`, gates, `okr-inputs.sh` end to end (every section passed).
The package builds and the macOS build of the tool are proven only by CI and the release rehearsal.
