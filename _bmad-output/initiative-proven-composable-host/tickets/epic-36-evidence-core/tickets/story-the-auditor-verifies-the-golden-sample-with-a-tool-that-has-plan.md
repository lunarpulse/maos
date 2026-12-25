---
title: 'The auditor verifies the golden sample with a tool that has no MAOS code'
type: feature
ticket: 1
created: '2026-12-25'
status: built
route: full
route_source: pinned
risk: high
review: thorough
review_source: pinned
lenses_ran: [verifier-forgery, gate-and-ci, contract-conformance]
review_loop_iteration: 3
followup_review_recommended: false
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/contract.yaml
  - _bmad-output/initiative-proven-composable-host/tickets/epic-36-evidence-core/arch-epic-epic-36-evidence-core/arch-epic-epic-36-evidence-core.md
  - docs/testing/proof-contract.md
warnings: [ci-only-evidence]
deferred: []
---

<intent-contract>

## Intent

**Traces:** E36-REQ-20, E36-REQ-21, E36-REQ-65 (this plan covers the CI half: the independence gate and the clean-room job; the verifier itself is `tools/verify-evidence/`), E36-INV-1, E36-INV-2, INV-4, INV-5, INV-8

**Problem:** A verifier that shares code with the Host or with the fixture generator can agree with both and still be wrong, and a claim that it runs "with no MAOS" is only true if CI proves it on a machine that has none.

**Approach:** `cargo xtask check-verifier-independence` parses the verifier and fails on any import outside the contract allow-list, any dynamic load, any producer path and any shared source with the generator; the `evidence-clean-room` job runs every fixture case, one container per case with no network, under Python 3.9 and 3.12 and compares the complete verdict files byte for byte.

## Boundaries & Constraints

**Always:** the import allow-list is an allow-list; the gate fails closed (missing, empty or unparsable verifier, missing `python3`, a crashed analysis); a skipped clean-room job is a red.

**Never:** the gate does not run the verifier; the clean-room job does not give a verifier process the runner, the expected answers, another case or `generate.py`; the shared-source thresholds (8 lines, 40 syntax nodes) are not loosened to pass.

</intent-contract>

## What was built

- `xtask/src/check_verifier_independence.rs` and `.py`: the gate. `python3 -I -B` parses `verify.py` with `ast` (Python 3.9 grammar, then `compile()` without running). One capability policy resolves `import a.b as c`, `from a import b` and attribute chains to a dotted path. Producer strings are matched after the exact frozen protocol identifiers (contract v1.4.2) are removed. Directory rules: only `verify.py`, `README.md`, `tests/`; no symlink, also not the directory itself; every entry error is a finding; each `evidence-core-v*` needs its own `generate.py`.
- `xtask/tests/check_verifier_independence.rs`: 19 tests, one table of about 50 planted forms, a test per finding of the reviews, and one run on the real tree.
- Registration: `main.rs`, `gate-registry.toml`, `release-ready-required.toml` (step and job), `prepush.rs`, `verification_set_29_4.rs`, `docs/testing/proof-contract.md`, `discipline.yml` (`xtask-gates` step, output, summary row, required-step list).
- `discipline.yml` job `evidence-clean-room`: images `python:3.9-slim` and `python:3.12-slim` by index digest; a step that checks each image's Python version and that a `--network=none` container cannot connect; a step that runs the unit suites (hostile input, forgery) in both images; a step that runs `tests/run_fixture.py --container <image> --jobs 4 --out FILE` per version and fixture, requires `cases_run == passed == len(manifest.cases)`, and `cmp`s the two complete verdict files. The job is in `aggregate.needs`, `release-ready.needs` and `release-ready-required.toml`, so a skip is red.
- `xtask/frozen-fixtures.toml`: `tests/run_fixture.py --fixture ...` added as a second `dual_read` reader of the frozen row (adding one is allowed).

## Review Triage Log

Counts are of findings in the final report of each review, as read on 2026-12-25. Dispositions for `verify.py` items are AmeliaVerifier's and Main's; I re-ran the suites that cover them, not each item.

| Review | Findings | Disposition |
|---|---|---|
| agent://ReviewVerifierGate (the gate and the job) | 9: P1 x6, P2 x3 | all 9 fixed in this story: protocol identifiers as exact literals (2 findings folded into 1 fix), `run_fixture.py` moved to `tests/` and the exemption dropped, per-case containers with the runner and answers on the host, complete verdicts compared, one capability policy, directory symlink and listing errors, one generator per fixture version, `compile()` of the parsed tree. A test per finding. |
| agent://ReviewVerifier (verifier, first round) | 10: P1 x4, P2 x5, P3 x1 (no per-row verdicts, unbounded reads of trust file and directory, tar extension headers parsed before refusal, untrusted names in the text report, missing audit statements in JSON, runner blind to absent keys) | verify.py and runner, fixed by AmeliaVerifier before the second round, which confirmed each as closed |
| agent://ReviewVerifier (verifier, second round) | 5: P1 x3, P2 x2 (document limit on cached members, `--rows` published on exit 2, row output file aliasing an input, publication errors, huge limit) | verify.py, fixed by AmeliaVerifier; the later unit suites (91 tests) and 180 of 180 cases pass. Not re-checked one by one here. |
| agent://FableVerifier (forgery campaign) | 12 items: P2 x5, P3 x7 (some with sub-items); no forgery reached exit 0 or 3 in 3,264 mutated bundles and 567 mutated inputs; verdict merge | verify.py and contract v1.5.0/v1.5.1, by Main and AmeliaVerifier; the contract section now at 1.5.1. Not re-checked one by one here. |

The first gate review (before this triage's table) also found the verifier's own protocol strings and `getattr` uses tripping the gate; the strings were resolved by contract v1.4.2 (exact identifiers), the `getattr` uses by rewriting verify.py, with the gate's reflection rule unchanged.

## Planted reds

1. `import socket` added at `verify.py:15` of the real tree: `check-verifier-independence` exit 1, `import-outside-allow-list tools/verify-evidence/verify.py:15: import socket is outside the allow-list`; restored byte for byte, PASSED.
2. A copy of `verify.py` with only `backfill_boundary` changed (`run.boundary + 1`, line 2098), run with `--verifier`: the runner still printed all cases passed on the five compared fields (166 of 166 at the time), and `cmp` of the complete result files reported a difference at char 565. This is the check the clean-room job's `cmp` makes. It was run in host mode, not in containers.

## Commands and counts (2026-12-25, `env -u CI -u GITHUB_ACTIONS cargo --locked`, target `/mnt/build/wt-target/36.1`)

- `cargo fmt --all -- --check`: rc 0. `clippy -p xtask --all-targets`: rc 0, no finding in the new files.
- `test -p xtask --test check_verifier_independence`: 19 passed. `release_ready_fan_in_w4` 10, `workflow_honesty_20_3a` 11, `ci_shape_18_0` 26, `ship_gate_binding_20_3a` 21: all passed.
- `test -p maos-bin --test residual_closure_29 verification_set_29_4`: 6 passed.
- `xtask`: `check-verifier-independence` PASSED (no shared-source match against `generate.py`), `check-ship-gate-completeness` PASSED (41 gates), `check-coverage-matrix-completeness` PASS (55 entries), `check-ticket-tree` PASSED, `check-fixture-frozen` PASSED (freeze commit `c9d5afd4`, the new reader ran).
- `python3 -m unittest discover -s tools/verify-evidence/tests`: 91 tests OK. `tests/run_fixture.py --fixture ...evidence-core-v1`: 180 of 180 cases, 99 of 99 Ed25519 vectors; `--jobs 1` and `--jobs 4` write byte-identical files.

## Measured speed

- Verifier: 12.3 to 12.7 microseconds per row, 80,000 rows in 1.0 s and 1,000,000 rows in 12.3 s, 27 to 28 MiB resident (Python 3.13, one machine; `tools/verify-evidence/README.md`, "Speed and memory", measured with `tests/bench_scale.py`). The contract's estimate was 15 to 25 microseconds; the measurement is better, from one machine only.
- Fixture run, host mode, Python 3.13.5, 32 logical CPUs: 180 cases in 15.9 s with `--jobs 1` (about 88 ms per case, process start included) and 4.2 s with `--jobs 4`.
- Container mode and Python 3.9 and 3.12 were not timed.

## What only CI can show

No container runtime works on this workstation (`docker` absent; `podman` fails with `cannot clone: Operation not permitted`, user namespaces denied). Not run here, therefore first proven by CI: the image pulls by digest; the Python version and no-network probes; the per-case containers (`--network=none`, read-only, uid 65532, `--cap-drop=ALL`, mounts of exactly the case's files); the unit suites inside the images; both fixture runs under Python 3.9 and 3.12 and the `cmp` of their complete verdict files; the artifact upload. The workflow steps passed `bash -n`; the job's `needs` edges are covered by the workflow and registry tests above. A first CI failure on 3.9 (syntax or library use newer than the floor) is a plausible outcome of this gap; `ast.parse(feature_version=(3, 9))` in the gate narrows it but does not prove it.

## Notes

- Contract v1.5.1 `verifier` section checked against the job: one container per case seeing only `verify.py` and the case's inputs, both images by digest, network none, both result files byte-identical, green only if ran, the runner at `tests/run_fixture.py`. They agree.
- Docker Hub digests were read on 2026-12-24 (3.9-slim index `2d97f691...`, 3.12-slim index `df5f432e...`); they are not refreshed by this story.
- The gate cannot see a path assembled at run time from non-constant parts; the contract's rule names constants and `+`/`join` only.

## Auto Run Result

Status: built

- Summary: the independence gate and its tests pass and the real tree is clean under it; the clean-room job is written, registered in both fan-ins and checked statically, but has not run in containers, which only CI can show.
