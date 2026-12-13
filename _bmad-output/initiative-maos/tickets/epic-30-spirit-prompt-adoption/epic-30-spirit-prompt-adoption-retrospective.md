---
epic: epic-30-spirit-prompt-adoption
date: 2026-12-13
verdict: accepted
criteria: declared
---

# Spirit prompt adoption retrospective

## Summary and evidence

Story 30.1 adopted Mira `signal-v2` and Nash `phrasing-v2` as the production prompts while preserving historical v1 replay. Their production constants are the single source of v2 bytes; template and packet digests, parsers, manifest pins, memory keys and response shapes remain unchanged. The [story plan](tickets/story-mira-signal-v2-and-nash-phrasing-v2-become-the-production-prompts-plan.md#closure-evidence-2026-12-13) records the supplied review and local verification.

Adoption rests on the 2026-12-12 operator-run local live measurements, one draw per cell with agent-family independent labels and adjudication; they are not hosted or billing evidence. The orchestrator reported clean workspace all-targets checking, passing named package and target tests, seven passing xtask gates and unchanged kernel tokei of 22,919. Hosted CI and post-adoption live smoke were not run; the latter was optional and unauthorized. No new paid spend.

## Findings

- Independent GPT-family review returned ACCEPT-WITH-FIXES; both P2s were fixed: Nash replay controls use the row's own revision with a witness test, and the duplicate Mira baseline-test include was removed. Revision-bound replay controls matter when production selectors change.
- Story 28.3 introduced a hermeticity regression: the promoted-name refusal test depended on a git-ignored local archive via the committed floors record. The Epic 28 candidate without this fix is red on a clean checkout for that test. Story 30.1 fixed it using a scratch workspace root, preserving refusals and adding a positive control. **Lesson: run new tests in a fresh worktree.**
- The frozen-packet hygiene ledger still does not enroll `orchestrator-v3.json`, `mira-v2.json` and `nash-v4.json`. Local replay and the prior measurements do not replace a hosted run or an authorized post-adoption live smoke.

## Action items

1. **Test owners:** run new tests in a fresh worktree to expose dependencies on ignored local artifacts.
2. **Corpus owners:** enroll the three newer packets in the 29.2 hygiene ledger as a separately approved hygiene change.
3. **Operator and evaluation owners:** decide separately whether to authorize a post-adoption live smoke; no additional spend is authorized here.
4. **Release and verification owners:** obtain hosted evidence on an eligible landing revision; preserve the separate release and exact-landing review decisions. The [deferred-work register](../../../implementation-artifacts/deferred-work.md#deferred-from-epic-30-closure-2026-12-13) carries these residuals.

## Acceptance decision

**Accepted with residuals.** Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred.
