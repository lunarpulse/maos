---
title: 'The model-profile steward procedure'
type: feature
ticket: '6'
created: '2026-12-17'
status: done
baseline_revision: '135ff99b23df3f6b13276bba0365edee4088ddd4'
route: full
route_source: auto
risk: low
review: quick
review_source: pinned
lenses_ran: [quick]
review_loop_iteration: 0
followup_review_recommended: false
context:
  - '{project-root}/_bmad-output/initiative-maos/tickets/epic-31-model-identity-and-profiles/tickets/story-the-model-profile-steward-procedure.md'
  - '{project-root}/docs/testing/proof-contract.md'
warnings: []
deferred: []
---

<intent-contract>

## Intent

**Problem:** Model facts are reviewed data and 31.5 fails on any undeclared resolved-facts change, but nothing says who collects evidence, how a reviewed change is regenerated into the golden, or which changes need a named human.

**Approach:** A runbook plus a library module `xtask/src/model_profile_steward.rs` (no subcommand, gate or CI wiring) that validates dated evidence files offline, classifies every difference from a checked-in steward baseline and the 31.5 golden, requires recorded human approval for `escalate` items, and regenerates golden and baseline all-or-nothing through an `#[ignore]`d test helper.

## Boundaries & Constraints

**Always:** Offline and clockless; classification is a pure function of the files; the decision file is only read; regeneration writes nothing unless every finding is clear; the story's criteria 1-11 govern.

**Never:** Edit `main.rs`, the gate registry, `.github/`, any `Cargo.toml`, profile/currency/pricing/probe data, kernel or runtime crates; add a CLI gate, dependency, feature, scheduled job, network use or spend; auto-approve an escalation. Later epic tickets (31.x) are not touched.

</intent-contract>

## Code Map

- `xtask/src/model_profile_diff.rs` -- 31.5 surface; only `read`, `table`, `strings`, `read_golden` made `pub`; behavior unchanged.
- `xtask/src/model_profile_steward.rs` -- new: `valid_date`, `classify`, `audit`, `regenerate`, `baseline_text`.
- `xtask/src/lib.rs` -- one `pub mod` line.
- `xtask/tests/model_profile_steward_s9.rs` -- new target (copy-tree pattern of `model_profile_diff_s3c`) and the ignored helper `steward_regenerate_real_tree`.
- New data: `xtask/model-profile-steward-{baseline.json,changes.toml,decisions.toml}`; `docs/runbooks/model-profile-steward.md`.
- `xtask/model-profile-expected-changes.toml` -- comment only, documents the `evidence` field.

## Tasks & Acceptance

**Execution:**
- [x] `xtask/src/model_profile_steward.rs` + `lib.rs` -- evidence validation, classification, approval, all-or-nothing regeneration
- [x] `xtask/model-profile-steward-*` -- baseline generated once from the unmodified profile, empty change and decision files
- [x] `xtask/tests/model_profile_steward_s9.rs` -- planted reds per refusal and gate, steady-state, ignored helper
- [x] `docs/runbooks/model-profile-steward.md` -- ordered manual procedure

**Acceptance Criteria:**
- The story's acceptance criteria 1-11 hold as written.

## Implementation Notes

- Route is full by size; the harness has no subagent tool, so the implementation was done in the main session and the single quick review lens was run by the same session, sequentially.
- Declarations of golden-visible differences stay in `model-profile-expected-changes.toml`; the steward reads their `evidence` field itself (31.5's reader ignores it).

## Plan Change Log

## Review Triage Log

### 2026-12-17 -- Review pass
- verdicts: 1 findings -- high 0, medium 0, low 1, false 0, maybe-false 0
- findings:
  - `[low]` `[patch]` a doc comment in the steward module cited the 31.5 ticket number, against the repo rule on source comments -- reworded to describe the diff module; no other finding. Inspection by the same session (no subagent tool): no write path to the decision file (`DECISIONS` is only passed to `diff::read`), the baseline was generated from the unmodified profile and the real-tree helper is a byte no-op, and the diff touches none of the criterion-10 surfaces.

## Verification

**Commands:**
- `env -u CI -u GITHUB_ACTIONS cargo test --locked --offline -p xtask --test model_profile_steward_s9` -- expected: nonzero passed
- `env -u CI -u GITHUB_ACTIONS cargo test --locked --offline -p xtask --test model_profile_diff_s3c` -- expected: nonzero passed
- `env -u CI -u GITHUB_ACTIONS cargo test --locked --offline -p xtask --test model_currency_gate` -- expected: nonzero passed
- `env -u CI -u GITHUB_ACTIONS cargo test --locked --offline -p xtask --test model_profile_steward_s9 -- --ignored steward_regenerate_real_tree` -- expected: passes, tree byte no-op
- `cargo fmt --all --check`; `cargo clippy -p xtask --all-targets --locked --offline` -- expected: no new warnings on added lines

## Auto Run Result

Status: built

- Summary: library module `xtask/src/model_profile_steward.rs` (offline evidence validation, classification into `escalate`/`routine` from a checked-in steward baseline and the 31.5 golden, named-human approval from a read-only decision file, all-or-nothing regeneration of golden and baseline), the ignored helper `steward_regenerate_real_tree`, the runbook, and the baseline/changes/decisions data files. No evidence file is shipped (the directory appears with the first real evidence); no subcommand, gate, CI, `Cargo.toml` or data edit.
- Files changed: `xtask/src/model_profile_steward.rs` (new), `xtask/src/lib.rs` (one `pub mod`), `xtask/src/model_profile_diff.rs` (`read`, `table`, `strings`, `read_golden` made `pub`), `xtask/tests/model_profile_steward_s9.rs` (new), `xtask/model-profile-steward-{baseline.json,changes.toml,decisions.toml}` (new), `xtask/model-profile-expected-changes.toml` (header comment for the `evidence` field), `docs/runbooks/model-profile-steward.md` (new).
- Review: quick, run sequentially in the main session (no subagent tool). Patches applied: 1 low; deferred: none; rejected: none. Follow-up review recommended: false.
- Verification (env -u CI -u GITHUB_ACTIONS, --locked --offline): `model_profile_steward_s9` 9 passed, 1 ignored; `model_profile_diff_s3c` 7 passed; `model_currency_gate` 21 passed; ignored helper `steward_regenerate_real_tree` passed and left the tree byte-identical; `-p xtask --lib` 81 passed; `cargo fmt --all --check` clean; `cargo clippy -p xtask --all-targets` no warning on added lines (one `type_complexity` in the new test fixed).
- Planted reds (in place in `xtask/src/model_profile_steward.rs`, restored with `git checkout --`, each 3-4 s wall-clock incremental): (1) `bot` removed from the non-person labels -> `every_escalation_is_refused_without_a_matching_named_decision_then_accepted` red at the "regeneration must refuse" expectation; (2) price escalation downgraded to routine -> `the_escalation_scenarios_are_each_one_class` and the escalation test red; (3) regeneration ignores audit findings -> 5 refusal tests red (undeclared change, did-not-occur, escalation, bad evidence, verified move). A first attempt at (1) failed to compile (array length) and is not counted.
- Residual risks: the reviewer, not the tool, confirms each decision approver is a real person; `to` texts for `thinking` items are compact JSON and must be copied from the refusal message.

## Review fix round

Applied without compiling or running anything; the orchestrator verifies.

1. Ignored helper: `steward_regenerate_real_tree` now succeeds after a successful regeneration and prints each file it rewrote (names only); it fails only on a refusal. The byte-no-op assertion moved to `the_real_tree_is_in_steady_state`, which audits the real tree and compares the new public `outputs()` (a dry preparation, nothing written) with the checked-in files, reporting differing names only. `the_write_helper_succeeds_and_names_the_files_a_declared_change_rewrote` covers the success path in a temp copy.
2. Price keys: provider/model must be non-empty and free of surrounding whitespace, and a repeated row is refused, each with fixed text naming the entry index; tests for a trailing-space key and a duplicate row.
3. Test isolation: planted default, price, sampling, thinking, retirement, refusal, routine and `verified` mutations are derived from the copied files' current data; the fixture copies the evidence directory (created if absent) and the snapshots it names; the steady-state tests alone read the real values.
4. Inputs: the nine input files and the evidence directory are read before the audit and again just before installing; any difference refuses the run. (Audit and output generation still read through the repo root; the guard detects a change between the two reads rather than passing one struct through them.)
5. Install: `regenerate` holds an exclusive `create_new` lock file (`xtask/.model-profile-steward.lock`, removed on drop); the new `install()` stages into a private per-run directory (process id plus counter, std only), backs up every existing file first and restores the replaced ones if any replacement fails. Test: the third output is a non-empty directory; all files byte-identical and no staging left. Also a held-lock refusal test.
6. Declaration reset: `emptied` keeps the leading comment/blank lines (byte spans from `split_inclusive('\n')`, CRLF normalised) and drops everything after, so indented, CRLF and inline declarations are removed; test covers indented and CRLF in both files.
7. Approval replay: decisions require `from`, matched against the change's starting value; the refusal says so. Approvers containing `bot`, `agent`, `ai`, `claude`, `gpt`, `assistant` as whole words and the text `Full Name` are refused. Decisions file comment and runbook updated; the runbook states human identity remains a reviewer check. Tests: A to B does not approve C to B, plus the new approver variants.
8. Containment: the evidence directory must resolve inside the repo (only `NotFound` is empty), entries must be regular files (symlinks refused), at most 256 KiB, UTF-8 text with a UTF-8 file name; each failure is a per-entry finding. Snapshots must be regular files that resolve inside the repo. Tests: symlinked file, symlinked directory, symlinked snapshot, non-UTF-8 name (unix), oversize, non-UTF-8 content.
9. URL host: `https://` needs a host of alphanumerics, `.` and `-` with an optional numeric port; golden declarations' `reviewed` gets the same calendar validation. Tests: `https://?`, `https://:443/docs`, `2026-99-99`.
10. Diagnostics: TOML and baseline JSON errors report a fixed text with line and column only (test checks the file text is not echoed). Read-only audit: new non-ignored `steward_audit_real_tree` prints findings and items first; runbook step 4 documents its invocation and step 5 the explicit write helper. Negative decision-variant tests now assert the finding names the item and the specific reason.

## Operator exception (2026-12-18)

The operator (Myoungki Jung) explicitly excepts this ticket from the landing-exit gate of the epic's Done-when for the final review fix: the fix was applied without compiling at landing, and the re-verification of every 31.1–31.6 `verify` command at revision `84a099e2` (`../evidence/landing-exits-2026-12-18.md`; steward tests 18 passed, 1 ignored, plus `model_profile_diff_s3c` 7 and `model_currency_gate` 21) stands in for a landing run. Hosted CI, hosted image size and `xtask prepush` remain unrun, as recorded.
