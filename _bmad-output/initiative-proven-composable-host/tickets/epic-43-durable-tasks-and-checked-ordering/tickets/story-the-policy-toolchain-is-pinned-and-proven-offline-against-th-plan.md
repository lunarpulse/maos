---
title: 'pch/43.12 The policy toolchain is pinned and proven offline against the real request environment'
type: feature
ticket: 12
created: '2026-12-25'
status: in-review
baseline_revision: '8d612b19'
route: full
route_source: auto
risk: high
review: quick
review_source: pinned
context:
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/tickets/story-the-policy-toolchain-is-pinned-and-proven-offline-against-th.md
  - _bmad-output/initiative-proven-composable-host/tickets/epic-43-durable-tasks-and-checked-ordering/arch-epic-epic-43-durable-tasks-and-checked-ordering/contract.yaml
  - crates/maos-pdp/src/operator_policy.rs
  - docs/adr/ADR-050-enterprise-pdp-integration.md
  - deny.toml
---

<frozen-after-approval reason="human-owned intent — do not modify unless human renegotiates">

## Intent

**Traces:** R13 (epic); INV-5 (fail closed); OD-5 A (operator, 2026-12-24); contract `policy` (`one_semantics`, `process_boundary`, `runtime_environment`, `schema`, `refusal`)

**Problem:** The operator policy gate (43.13) needs a symbolic analyser (`cedar-policy-symcc`, which drives cvc5), and symcc 0.10.0 requires `cedar-policy` and `cedar-policy-core` exactly `=4.16.0` while the workspace holds 4.11.2. Nothing proves that moving Cedar leaves `OperatorPolicy` decisions alone, nothing keeps the solver out of the Host, and nothing ties the symbolic environment to the request the runtime builds.

**Approach:** Record a decision table at 4.11.2 before the move (the operator plane, `OperatorPolicy::evaluate`, and the enterprise adapter, `CedarPolicyAdapter`, local and collective requests), then pin Cedar `=4.16.0` and replay it: no difference is allowed. The one input class whose treatment changed, `isInRange` with two or more ranges (RFC 99, stable from Cedar 4.15.0), is refused at load by both loaders, so it is recorded as refused at load at every version. The analyser lives only in a new out-of-process crate `maos-policy-check` (binary `policy-check`) that links symcc and spawns a digest-pinned cvc5 with an empty environment. Its schema is the runtime request shape (empty entity store; `attributes` the empty record, because the Host's allowlist is empty); every solver model is realized as a request the runtime can build and replayed through the real `OperatorPolicy` before it is printed.

## Boundaries & Constraints

**Always:** INV-5. One Cedar in `Cargo.lock`. `Entities::empty()` and `build_request` unchanged. Only `safe` exits 0; each of the nine refusals is its own typed result and exit code. A counterexample is printed only after the real evaluator reproduces it; the report holds request values only.

**Never:** Link `cedar-policy-symcc`, a cvc5 binding or `maos-policy-check` into `maos-bin`, `maos-kernel-core` or `maos-domain`. Edit a `maos-bin` source file, `maos-kernel-core`, or a frozen fixture. Accept a decision difference without a committed, reasoned entry.

## I/O & Edge-Case Matrix

| ID | Scenario | Input / State | Expected Output / Behavior | Error Handling |
|----|----------|--------------|---------------------------|----------------|
| T1 (R13) | Table at 4.11.2 | `scripts/operator-decision-table.sh record`, in a scratch checkout at the pre-move lock | operator rows and adapter rows (permit and forbid forms, local and collective), recorded at 4.11.2 only; refuses at any other locked version or over an existing table; its sha256 is in Verification | — |
| T2 (R13) | Replay at 4.16.0 | `cargo test -p maos-pdp` | identical, no exception | any difference: `BLOCKED`, story stops |
| T3 (R13) | Variadic `isInRange` | a policy calling it with two or more ranges, in either loader | refused at load with an error naming the policy and the clause (the walk is over the parsed policy; annotations, strings, comments and attribute names never trigger it). At 4.11.2 the call errored at every evaluation: the operator plane answered `unavailable`, the adapter skipped the policy (an erroring `permit` denied, an erroring `forbid` allowed); at 4.16.0 it would evaluate. `BREAKING.md` 2026-12-25 carries the migration (one range per call joined with `||`); `maos preflight --upgrade` reads neither policy file and cannot name it | — |
| T4 (R13) | One Cedar | `Cargo.lock` | one `cedar-policy`, `-core`, `-formatter` at 4.16.0, checksums equal `pins.json`; no cvc5 crate | second Cedar fails `tests/pins.rs` |
| T5 (R13) | Pins | `pins.json`, THIRD-PARTY.md | crate checksums, cvc5 zip and executable digests per platform, source URLs, licences, read 2026-12-25 | changed byte: `solver_unavailable` |
| T6 (R13) | Out of process | `check-dependency-closure` | `maos-bin`, kernel and domain closures hold neither symcc, cvc5 nor the tool | symcc added to `maos-pdp`: gate fails |
| T7 (R13) | Counterexample | planted permit: the bearer may `approval.approve` | `counterexample`, check `approved_forbidden_authorizations`, request reproduced by the real evaluator; no sentinel secret in stdout or stderr | unreproduced model: `inconclusive`, nothing printed |
| T8 (R13) | Environment | `context.attributes has group`; a principal `in` an undeclared group | safe in the runtime schema; refused (`unsupported_construct`) for the group; not `safe` and nothing printed in a widened schema | — |
| T9 (R13) | Refusals | one input per class | each its own class and exit code | collapsing two fails the distinctness test |
| T10 (R13) | Offline | `policy-check` with an empty network namespace | counterexample, exit 10, no secret | CI only on a host that allows namespaces (see Notes) |

</frozen-after-approval>

## Code Map

Read at HEAD `8d612b19` plus this story's tree.

- `crates/maos-pdp/Cargo.toml` -- `cedar-policy = "=4.16.0"`; `src/operator_policy.rs` and `src/adapter.rs` unchanged. Only these two files import `cedar_policy`; every signature they call is unchanged between 4.11.2 and 4.16.0 (all `pub fn` signatures of `cedar-policy`'s `api.rs` diffed: nothing removed or changed).
- `crates/maos-pdp/tests/operator_decision_table.rs` -- corpus (24_1 cases, the `operator_plane_24*` policy shapes, the permit-all fixture, request-shape edges), record/replay (operator and adapter rows).
- `docs/testing/operator-policy-decision-table.tsv`; `scripts/operator-decision-table.sh` (`record|replay`); `crates/maos-pdp/src/policy_guard.rs` (the load guard) with `tests/policy_guard_43_12.rs`.
- `crates/maos-policy-check/` -- `schema.rs` (33 actions, empty store, `attributes: {}`), `replay.rs` (realize + real `OperatorPolicy`), `analysis.rs` (never_errors, forbidden, widening; deadline; `env_clear`; digest check), `pins.rs`, `report.rs`, `main.rs`; `pins.json`, `THIRD-PARTY.md`; tests `pins`, `analysis` (real cvc5), `refusals` (stand-in solvers), `cli`, `actions` (drift against `maos-control`'s `OperatorAction`).
- `xtask/src/check_dependency_closure.rs` -- Host check for `maos-bin`; symcc and the tool also refused in the kernel trees.
- `deny.toml`; `.github/workflows/discipline.yml` (cvc5 provisioning and offline proof in `workspace-test-suite`); README, STABILITY.md, `4-kernel-design.md` (63 members); `docs/adr/ADR-050-…` amended.

## Tasks & Acceptance

- [x] Recorder, corpus and generator written first; table recorded at 4.11.2 (session 1: baseline tests green, determinism by a second record diffed byte-identical, planted red seen).
- [x] Cedar `=4.16.0`; lock moved by `cargo update -p cedar-policy --precise 4.16.0` (one command sufficed; no fallback needed).
- [x] Re-recorded at 4.11.2 in a scratch checkout (since removed) with the guard and adapter rows: 572 operator and 58 adapter decisions, sha256 `a4db6f6637f46cca101ca254e3af554e02da11c816ceaedd66dbf3016b4aed08`; replayed at 4.16.0 with no difference.
- [x] `policy-check`, pins, licences, closure gate, deny skips, CI steps, docs.
- [ ] Hosted CI: the offline proof (`UNSHARE_CMD="sudo -E unshare -n"`), the nextest budget of the real-solver tests, and the whole workspace gate set.

## Implementation Notes

- symcc decides trivial queries (a policy equal to its baseline) without asking the solver anything, so the refusal tests that must reach the solver use a string-pattern pair (`NONTRIVIAL_*`), and a real-solver test proves one such query and finds one widening.
- symcc cannot constrain entity ids against context strings. The tool therefore realizes each model as a request `build_request` can produce and trusts only the real evaluator's verdict on it; the soundness argument is in `replay.rs`.
- `deny.toml` follows `cargo deny --offline check bans` (before: ok; after the move: one error, `foldhash`; `itertools` and `num-bigint` skips became necessary; `serde_spanned` and `toml` were already unnecessary and are removed). Advisories, licences and sources pass.

## Verification

Session 3 (review fixes). At 4.11.2 in the scratch: the old table's operator rows differ from the guarded run in exactly one row (`edge-variadic-is-in-range` load `ok` -> `invalid_policy`; its decision stays `unavailable`), and are identical to an unguarded run. The adapter rows recorded without the guard show what the guard now refuses: the permit form decided `deny` for a local request (`err:transport` for a collective one), the forbid form `allow` (`err:transport` collective); with the guard every such request is `err:unreachable`. At 4.16.0: `cargo test -p maos-pdp -p maos-policy-check` 79 passed; `operator_plane_24` 127, `operator_door_24_1` 19, `operator_remote_auth_35_9` 3; `check-dependency-closure`, `check-breaking-md`, `check-serde-error-handling`, `check-env-contract` (the solver variable is `POLICY_CHECK_CVC5`: a `MAOS_*` name would need a registry entry in `maos-bin`), `check-workspace-count`, `stability-matrix --check`, `check-outbound-sites`, `check-unsafe`, `check-failure-modes`, `check-pub-field-constructors`, `check-fixture-frozen` pass; `cargo deny --offline check bans licenses sources advisories` ok. Planted red: guard disabled, the table replay fails. Timing (finding 10): the real-solver test binaries run in 0.2 s each; a 40-policy candidate with string-pattern conditions against a pattern matrix takes 0.21 s over all 33 environments, far inside the 300 s deadline and nextest's 120 s kill.


Session 1 (4.11.2): `cargo test -p maos-pdp` (lib, `operator_policy_24_1`, `real_evaluation`, `fail_closed`) green; table recorded; second record byte-identical; flipped row fails the replay. Session 2 (4.16.0): `cargo test -p maos-pdp` green (adapter tests unchanged); `cargo test -p maos-policy-check` green with the pinned cvc5; `check-dependency-closure` passes and fails with symcc added to `maos-pdp`; `check-workspace-count` and `stability-matrix --check` pass; `cargo deny --offline check bans licenses sources advisories` ok.

Planted reds seen: table row flipped; model reported without replay (2 tests fail); digest check removed (solver test fails); schema widened (unit test fails); symcc in `maos-pdp` (closure gate fails).

## Plan Change Log

- 2026-12-25: the story named `OperatorPolicy::decide`; the entry is `evaluate`.
- 2026-12-25 (ruling, Main): the first ruling accepted the variadic `isInRange` difference on the operator-plane premise only. It was withdrawn after review showed the enterprise adapter can flip Deny to Allow: both loaders now refuse the call at load, the accepted-differences file and its code are deleted, and the table was re-recorded at 4.11.2 with the adapter rows and the guard in place.
- 2026-12-25 (review): the solver is run from a private copy of the bytes that were hashed (absolute path only); `verify-solver` and `pins` subcommands, the crate-checksum block of `pins.json`, the lock walk test and the public schema hook are deleted; every report states the assumed empty attribute allowlist.
- Not done: the offline proof was not run here (see below).

## Questions for the approver

- None blocking. `unshare -n` is refused on the build host (`Operation not permitted`; `sudo` is blocked by no-new-privileges), so T10 is shown by CI only.
