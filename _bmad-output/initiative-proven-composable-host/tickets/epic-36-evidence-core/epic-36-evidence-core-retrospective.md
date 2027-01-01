---
epic: epic-36-evidence-core
date: 2026-12-26
verdict: accepted-with-open-items
criteria: declared
headless: true
---

# Epic 36 retrospective: evidence core

The verdict is `accepted-with-open-items`. See [Acceptance verdict](#acceptance-verdict).

## Epic summary

- Tickets, all `done`: 36.0, 36.1, 36.2A, 36.2B, 36.2B2, 36.2C, 36.2D, 36.3, 36.4, 36.5, 36.6, 36.6B, 36.7. `pending_tickets` is empty.
- Merged in PR #79 (`fd03d58a`), PR #80 (`a23cc8ad`) and PR #81 (`53b10f88`).
- Size against `611b6aa1`, over `crates`, `tools`, `xtask`, `packaging` and `.github`: 1,319 files, 85,770 insertions, 942 deletions (fixtures and recorded data included).
- Evidence read: the epic file, the story plans, commits, CI runs, `docs/testing/e36-audit-baseline.md`.
- Missing evidence: session logs of the build agents were not read. `tickets.py trace` coverage was not computed.
- Narrowed scope: no whole-epic diff review (`bmad-review`) ran. Every story had its own independent review; nothing looked across all tickets at once.

## Findings

### Process

| # | Finding | Source | Disposition |
|---|---|---|---|
| F1 | Independent review found defects that the stories' own tests passed: a scrub and an expiry did not exclude each other; `new-origin` exited 1 after its irreversible step; editing one string made `audit replay` exit 0 with nothing verified; a forgotten person's id left the Host in every bundle. | `5b2c02e8`, `ac6051f8`, plan files of 36.2-B2, 36.2-D, 36.6, 36.3 | fix done; keep the review step |
| F2 | Code written while no compiler could run (the machine was measuring) had real defects at first build: borrow errors, a one-shot forget that left an unreceipted scrub, and a replay that was not byte-identical. | `6aa5dfb3` | accept; prevent by not stacking uncompiled stories |
| F3 | The last fixes have no second review: the `uninstall_runs` scoping and the per-load cost bound. | `117d3843` | open, A2 |

### Cost and behaviour

| # | Finding | Source | Disposition |
|---|---|---|---|
| F4 | Signing during the one-time backfill raised append P99 by 15% to 28% in all five pairs. The operator ruled a bound of its own (+30% P99, -15% throughput). | `e36-audit-baseline.md` sections 9 and 9.1 | accepted by the operator |
| F5 | The steady load passes with ten pairs (P99 +1.9% paired). In the three pairs whose baseline ran fast, the signing run's P99 was 55% to 95% higher. The measurement does not resolve this. | section 9.2 | defer, A3 |
| F6 | One append took 213.7 s in a run with signing on. Reading and probing found no path in the code that can do it. It did not recur in 20 later runs. Cause unknown. | section 9 | defer, A3 |
| F7 | Bytes per row grew 4.0% live and 4.4% after rotation (salts and tree). | `e36-paired-run-steady-10.json` | accept |

### Aggregate views

| # | Finding | Source | Disposition |
|---|---|---|---|
| F8 | `transparency_log.rs` grew from 4,402 to 5,029 lines, `operator_door.rs` from 5,276 to 5,504. | line counts against `611b6aa1` | defer, A5 |
| F9 | Two readers of an operator-supplied path remain: `read_audit_bundle` and `read_earlier_note`. They share only the file open. | `export.rs:990`, `export_since.rs:54` | defer, A4 |
| F10 | The `maos-iac` test binary went from 18.6 s to 42.8 s of summed test time on a hosted runner; its limit is 60 s. | junit of runs 51742597570 and 51898399460 | watch, A1 |
| F11 | Hosted runners have two speeds, and two suites sit at 94% to 102% of their budget on the slow one. PR #81 needed four attempts; each failed attempt named a different suite. | runs 51898399460, 51861023889, 51742597570 | open, A1 |
| F12 | The kernel ledger is net negative for the epic: 29,349 to 29,343 lines. The per-story delta was not re-derived. | `xtask/kernel-core-baseline.toml` | accept |

## Behaviour verification

- `evidence_core_36` on `a8c1aef6`: passed (8.8 s). It boots a real `maos serve`, runs a real `maos shell` with `hello-spirit` between two serve boots, rotates, scrubs, expires, exports and verifies.
- CI run 51898399460 on `a8c1aef6`: all 125 `discipline` jobs succeeded, none skipped, on attempt 4. The clean-room job `evidence-clean-room` is one of them.
- Limit of the journey: principal rows are planted by a raw `INSERT`, not written by a Spirit.

## Previous-retro follow-through

Epic 35's retrospective.

| Item | Landed | Source |
|---|---|---|
| A1 to A4 (test leg, uninstall, redirect class, epic-caused failures) | yes | `6b52bf4f` |
| A5, A6 (upgrade report) | yes | `2c21c60d` |
| A7 to A10 (texts, CI gaps, reconciliation) | yes | `b90a6bff`, `56b03553` |
| P1 (attribute a red by running it, not by its name) | applied: the standing failures on this machine are attributed to a missing cgroup mode and to no delegated cgroup | test output of this epic |
| P2 (run every test target of each touched crate) | applied before each merge | builder reports, CI |
| P3 (parity claims need one parser and one check list) | not checked | none |

## Action items

Proposed, not applied.

| # | Action | Findings | Owner |
|---|---|---|---|
| A1 | Make `spirit_eval_protocol_28_1` and `request_plan_parity_31_4` cheaper, or raise their budgets by the file's own rule (worst observed plus about 45%) | F10, F11 | operator, dev |
| A2 | Independent review of the `uninstall_runs` scoping and of the per-load bound in `compare.rs` | F3 | dev |
| A3 | On the next paired run keep the stall log, and measure the steady load on a quiet fast-disk host. Fold into E37's cost story (37.9) | F5, F6 | dev |
| A4 | One capped reader for operator-supplied paths, used by export and `--since` | F9 | dev |
| A5 | Split `transparency_log.rs` when E37 next changes it | F8 | dev |

## Decision records

None proposed. The two hard-to-reverse choices of this epic are already recorded: the backfill cost bound (contract `OD-15_amendment`) and the retention floor (ADR-072, amended).

## Acceptance verdict

Declared criteria: the epic's `Done when`.

| Criterion | State |
|---|---|
| OKR-2 Passable: an off-Host verifier accounts and verifies 100% of a real run; the clean room shows it on every run; each release bundle records it | met: the release record step succeeded in rehearsal 51922829455, `verified_share` 100.0000 |
| Latency, throughput, disk inside the baseline bounds | steady met; backfill met under the operator's amended bound; see F5 and F6 |
| Checkpoint encoding frozen with its verifier | met (`check-fixture-frozen`) |
| Every job of a full `discipline` run passes on the reviewed revision | met: run 51898399460 |
| Failure-mode rows, claim boundaries, kernel delta, feature shapes | met for the epic as a whole; per-story kernel delta not re-derived |
| Release dry run generates and verifies SBOM and provenance, publishes nothing | met: those steps succeeded in rehearsal 51922829455; no release was created |

**Accepted with open items** (machine verdict). Every declared criterion has evidence, and no ticket is unfinished. F3, F5, F6 and F11 stay open (A1 to A3).

The rehearsal as a whole ended `failure` on one guard, `discipline aggregate and ledgers`: `discipline` on `main` for `53b10f88` (run 51922129720) was still queued. A release tag needs that run to succeed first. The tree of `53b10f88` is identical to the tree of `a8c1aef6`, which run 51898399460 passed.

## Open questions

- Raise the two test budgets, or make the suites cheaper (A1)?

## Assumptions

- The epic was taken from the orchestrator's build order.
- No team discussion (headless).
- The release rehearsal was dispatched as `release.yml` with `dry_run=true` on `main` (`53b10f88`). It cannot publish.

## Follow-up, 2027-01-01

Actions after the verdict, on `origin/main` `6c84279b`.

- **A1: partly done.** `spirit_eval_protocol_28_1` was made cheaper (PR #88); `request_plan_parity_31_4` was not changed.
- **A2: done, and the review failed.** Two independent reviewers read `117d3843` as it stands on that commit; nothing was run.
  - U1 (P1): an uninstall commits its `uninstall_open` rows, releases the adapter lock and only then registers its Spirit as running, so another running uninstall's forget of the same principal can delete those rows. Fixed in the closing change by the operator's decision (2027-01-01): the Spirit is registered while the adapter lock is still held. No test reproduces the interleaving.
  - U2, B1, B2, B3: moved to backlog entry 5.
  - B4: the backfill cost row of `RELEASE-HOLDS.md` is renumbered `36-3.u`; it shared `36-3.k` with the downgrade row.
- **A3: moved to the backlog** with story 37.9 (backlog entry 2).
- **A4: done** (PR #104).
- **A5: moved to backlog entry 4** by the operator.
