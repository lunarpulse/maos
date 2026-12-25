# Ask for Epic 43 (from Epic 38, story 38.11): a task class for a foreign Spirit

Written 2026-12-25. This is a request, not an edit: E38 changes nothing in E43's files.

## What E38 needs

38.11 registers a `TaskRunner` for a foreign Spirit (Docker Agent over ACP). Every task has a class id that the store persists at accept (E43 contract `identities`, `class_id`) and that `may_rerun` reads (`crates/maos-bin/src/task_attempt.rs`, E43 tree: `/mnt/build/wt/e43`).

1. `is_known_class` (`task_attempt.rs:74-82`) accepts Mira's three native classes and `installed.<spirit>` only. Please make it accept `foreign.<spirit>` with a non-empty spirit part, the same shape as the installed prefix. Suggested constant beside `CLASS_INSTALLED_PREFIX` (`:24`): `CLASS_FOREIGN_PREFIX = "foreign."`.
2. A foreign class is always effect `unknown` (`ClassDecl::unknown`, `:58`): a foreign agent has external effects the Host cannot key, so `may_rerun` must refuse it for every operator list and every count. Please add the test that a class `foreign.x` listed in `replay_safe_classes` is still refused (the list may name only classes a runner declares `side_effect_free` or `effect_keyed`, and a foreign runner declares neither).
3. Nothing else: no new failure reason. E43 already names 22 (`failure_reasons` in the E43 contract); every word 38.11 writes (`completed` aside, which is a state) is in that list: `inference_refused`, `no_answer`, `session_ended`, `deadline_exceeded`.

## What E38 does not ask

- No change to `TaskRunner::run`'s signature: E38 reads the attempt context from E43's `AttemptContext` (`task_attempt.rs:85-97`) as 43.5 defines it.
- No change to the store, the log adapter or recovery.

## Evidence

- `task_attempt.rs:74-82` (`is_known_class`), `:18-24` (class constants), `:58` (`ClassDecl::unknown`), `:119-130` (`RerunInput`).
- E38 contract `foreign_runner`, story 38.11 in `tickets/tickets.toml`.

## Until answered

38.11's acceptance AC9 (a foreign task is never re-run) cannot pass without item 1; the story lists E43's answer in its `needs`.
