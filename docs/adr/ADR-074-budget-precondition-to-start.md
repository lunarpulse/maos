---
id: ADR-074
title: A Spirit starts only with a budget, or with a logged warning in v1.2.0
status: Accepted
date: 2026-12-21
---

# ADR-074 — A Spirit starts only with a budget, or with a logged warning in v1.2.0

## Decision

**An explicit budget is a precondition to starting a Spirit** (spine AD-5, epic 35 story 4). Every start path asks one side-effect-free function, `BudgetGate::standing(subject)` (`crates/maos-bin/src/budget_gate.rs`), whether the budget policy names the subject. It returns `Budgeted`, `Unbudgeted` or `Refused`; the callers write the rows and lines.

- **Subject.** A Spirit's id; for a schema-2 CLI Worker, the manifest's `[cli_wrapper] class_name`, read before `supervision.bind` (never the launch ordinal). A schema-1 Worker has no stable identity and is the fixed subject `cli_wrapper.schema1`: unbudgeted. The manifest `[budget]` section (context window and time caps) is never read as a money budget. One namespace: a policy entry budgets whichever Spirit id or Worker class name carries it, and a collision shares one budget.
- **The switch.** The Host key `budget_refusal` (`MAOS_BUDGET_REFUSAL`, `warn` or `refuse`, ADR-071) is resolved once per boot, together with the policy, and read by both the start gates and the router guard. An invalid or empty value refuses the boot; `refuse` with no policy file refuses the boot (`host_config_setting`, exit 78, under `maos serve`; the run is refused under `maos run`), because without a policy no controller exists to guard a path outside the start gates.
- **`refuse`.** A subject with no entry is refused `budget_absent` before a pid exists (Spirits: after model provenance and before the manifest declaration and the load, so the pre-launch order matches the launch preflight's) or before `supervision.bind` (Workers). A Spirit leaves the existing rejection row; a Worker leaves a vetter-key rejection row keyed by class name and version, and a `budget_absent` failure reason. An installed cast member refused this way makes the Host's boot refusal name `budget_absent`. The router guard refuses an attempt of a running Spirit with no entry `budget_absent` before anything is reserved.
- **`warn` (the v1.2.0 default; the one `warn` absent class, SQ-4).** The subject starts. One telemetry row `budget.<subject>:unbudgeted` (ids only) and one stderr line naming the subject and the switch are written per start. The router guard forwards the attempt unmetered, as before. With no policy file no budget controller exists and every provider call is forwarded as today. The release after v1.2.0 makes the absent class `closed` and changes the pinned-default unit test deliberately. The default is a recorded claim boundary (`RELEASE-HOLDS.md` row 35-4.a); hole 3 stays open until the Worker spend is held at the egress proxy (story 5).
- **Zero is a budget.** The policy accepts `limit_micro_usd = 0` (upper bound unchanged). A subject whose configured limit is zero is refused `budget_zero` on every router attempt, checked on the configured figure before any ledger access: no `budget_limit` window row, no reservation, no tick, no halt episode. A limit edit takes effect at the next boot; a window already seeded keeps its recorded limit and spend, so positive, then zero, then another positive resumes under the first recorded limit (the ledger's `INSERT OR IGNORE` rule is unchanged).
- **Start paths.** Topology and standalone `maos run` Spirits, the operator door `load` and spawned loads, installed boot and the workflow runner pass `admit_inner`, which takes the gate as a required `AdmissionDeps` field. CLI Workers pass `run_cli_wrapper_manifest`, which takes it as a required argument. `maos shell`'s `hello-spirit` loads outside `admit_inner` and calls the same function. The harness-only `MAOS_ONE_SHOT` arm and the daemon control identity's policy bootstrap start no Spirit and are not gated; under `refuse` the guard still refuses their unbudgeted router attempts.

## Boundaries

Worker egress metering, the proxy, `WorkerMeter` and the Worker zero-budget refusal are story 5's; this ADR is amended there. The policy file's protection, its `version` (1) and `MAOS_BUDGET_POLICY_FILE` are unchanged.
