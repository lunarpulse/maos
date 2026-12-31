use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use std::process;

mod abi_diff;
mod bypass_scan;
mod calibrate;
mod cassette_age_gate;
mod dsa_score;
mod eval_report;
use xtask::clippy_ratchet;
mod check_a2a_sender_completeness;
mod check_abi_ratification;
mod check_air_gap;
mod gate_common;
// Story 13.6e — the evidence ledger (judge machinery for the four
// journey-relevant gates). Depends on gate_common's projection.
mod evidence_ledger;
// Story 10.4a — dependency-closure gate (kernel-core artifact hygiene)
mod check_dependency_closure;
// Story 11.1a — maos-host public-API baseline gate (ADR-031 Spirit Host Port).
mod check_host_surface;
mod check_rto_gate;
// Story 10.4a — RTO drill (performs cold-restore + timing, writes evidence for check-rto-gate).
mod check_rto;
// Story 10.4a — SQLite→Postgres migration triple-oracle ship gate (NFR-Ops-10).
mod check_breaking_md;
mod check_composition_root_completeness;
mod check_corpus;
mod check_coverage_matrix_completeness;
// Story 14-2a (AC6) — the production peer-certificate rotation trigger's gate.
// Its CONTROL is a runtime leg (a live daemon rotating on a signed reissue); the
// method-aware AST probe is the cheap second opinion, never the proof.
mod check_cert_rotation_trigger;
// Story 11.2a — cross-region convergent replication gate (ADR-049).
mod check_cross_region_consensus;
// Story 11.2b — multi-region SLO gate (3-region pilot + cross-region round-trip
// SLO + halt-presence + fail-closed read path). Per-leg independence (ADR-049 ops).
mod check_multi_region_slo;
// Story 11.3 (AC5, D8) — scale-envelope 25/30-host churn gate (per-leg
// independence). MUST NOT append legs to check-rotation-real-timing or
// check-multi-region-slo (F7).
mod check_rotation_real_timing;
mod check_scale_churn;
// Story 12.1 — signed cohort manifest and full-pairwise mesh gate.
mod check_cohort_mesh;
// Story 13.1 — physical multi-tenant Loom wall (ADR-055).
mod check_multi_tenant_loom;
// Story 13.5d — Reza's mediated production collective route.
mod check_reza_production_path;
// Story 13.6c — three-team/three-region CI substrate drift controls (AC5).
mod check_loom_substrate_drift;
// Story 11.4a — enterprise PDP integration gate (per-leg independence, ADR-050).
mod check_enterprise_pdp;
// Story 11.4c — enterprise identity + at-rest + SIEM gate (per-leg independence, ADR-051).
mod check_enterprise_identity;
// Story 11.5 — Frozen-Kernel Conformance Suite infrastructure gate (ADR-052).
mod check_fkcs;
// Story 11.7 — v2.0 third-party trial attestation producer gate (ADR-053).
mod check_trial_attestation;
// Story 11.4b — ADR-024 sandbox-escape structural detector gate (per-leg independence).
mod check_escape_detector;
// Story 11.1b — authoritative tiered-oracle equivalence-binding gate (ADR-031).
mod check_wasm_form_equiv;
// Story 11.1b (review finding #21) — WASM fixture provenance / drift guard.
use xtask::check_empty_kernel;
mod check_env_contract;
mod check_equiv_fixture_provenance;
mod check_failure_modes;
mod check_fixture_frozen;
mod check_log_openers;
mod check_outbound_sites;
mod check_trace;
mod check_verifier_independence;
use xtask::check_error_catalog;
mod check_fr47;
mod check_judge_config;
mod check_kernel_baseline;
mod check_loom;
mod check_manifest_schema_version;
mod check_migration_merkle;
pub mod check_mock_not_in_release;
mod check_model_currency;
// Story 20-12 — test-cost budget: the gates, the budget register and the
// fixture builder that lets no test compile the tree.
mod build_test_fixtures;
mod check_multi_provider_drift;
mod check_pentest_gate;
mod check_pub_field_constructors;
mod check_rc_readiness;
mod check_red_team_gate;
mod check_release_precondition;
mod check_security_md;
mod check_ship_gate_completeness;
mod check_test_budget;
mod check_test_cost;
mod check_third_party_trial;
mod check_ticket_tree;
// Story 10.3 — v1.0 compliance ship-gates (export-control, fuzz-targets).
// `check_cna_registration` was RETIRED 2026-09-07 by Story 15-3 per ADR-065:
// its two live `SECURITY.md` controls are re-homed into `check_security_md`.
mod check_export_control;
mod check_fuzz_floor;
mod check_fuzz_targets;
// Story 10.4c AC5 (D8) — FF-J6 guard: J6 latency harness revival trigger.
mod check_ff_j6;
mod check_serde_error_handling;
use xtask::check_service_boundary;
use xtask::{check_perf_counts, check_perf_runner_policy, check_perf_verdict, perf_ledger};
mod check_skill_schema;
// Story 10.5 AC1 (NFR-Test-10) — skill-format conformance gate.
mod check_skill_conformance;
mod check_unsafe;
mod check_vetting_attestation;
mod check_workspace_count;
mod corpus_staleness;
mod corpus_types;
mod coverage_matrix;
mod coverage_matrix_nfr_test_3;
// j1-crosshost-1a AC4 — the J1 loopback delegation gate. Blocking skeleton with
// one proven-red leg + one recorded boundary; `j1-crosshost-1b` adds the consent
// refusal legs to a gate that already blocks.
mod check_j1_loopback_delegation;
// j1-crosshost-2c AC5.1 — the two-host signed-run judge. ONE always-`Blocking`
// hermetic gate: the paid run's evidence is a validated CAPTURE, not a substrate,
// because a job needing an operator + two hosts + a funded key could never fire.
mod bless;
mod check_j1_two_host_signed_run;
// Story j1-demo-one-command-scene — the one-command J1 founder-loop scene.
// Orchestration only: it runs the founder loop in an isolated state home, calls
// the delegation gate as the judge, and narrates the beat ledger (including the
// beats no story has delivered yet).
mod demo_j1;
// Story 13.6 closure follow-on — the one-command Reza scene. Orchestration
// only: it runs the journey test and the four gates, and narrates them.
mod demo_reza;
mod fs_walk;
mod gen_abi_docs;
mod gen_isolation_corpus;
mod gen_termination_corpus;
use xtask::invariant_lock;
mod kloc_check;
mod nfr_onb_1_gate;
mod prepush;
mod rebaseline_check;
mod release_dry_run;
mod release_verify;
mod render_packages;
mod stability_matrix;
mod templates_regen;

#[derive(Parser)]
#[command(name = "xtask")]
#[command(about = "MAOS workspace automation — CI gates, linting, checks")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Record an explicitly priced, opt-in vendor exchange.
    CaptureVendor {
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        price_profile: PathBuf,
        #[arg(long)]
        key_env: String,
        #[arg(long)]
        cap_usd: String,
        #[arg(long)]
        confirm_prices: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        authorize_live_spend: Option<String>,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Verify a capture against an independently retained anchor.
    CheckVendorCapture {
        #[arg(long)]
        fixture: PathBuf,
        #[arg(long)]
        anchor: String,
        #[arg(long)]
        approval_commit: Option<String>,
    },
    /// Promote a verified candidate after independent origin and privacy review.
    PromoteVendorCapture {
        #[arg(long)]
        fixture: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        anchor: String,
        #[arg(long)]
        approval_record: PathBuf,
        #[arg(long)]
        approval_commit: String,
    },
    /// Mirror CI drift checks and tests before pushing: scoped to the changed workspace members and their
    /// direct dependants by default; `--full` runs the whole local mirror.
    Prepush {
        #[arg(long)]
        json: bool,
        /// Run every leg over the whole workspace (workspace nextest, doctests, binary size, test budget,
        /// CI-pin mirror) instead of the diff-scoped set.
        #[arg(long)]
        full: bool,
    },
    /// AC2 — Zero-unsafe gate for the capability-validation path.
    CheckUnsafe {
        #[arg(long, default_value = "crates/maos-kernel-core/capability")]
        path: String,
        #[arg(long)]
        json: bool,
    },
    /// Measure every crate with tokei and print the size table; fails only when
    /// `maos-kernel-core` is above its `xtask/kloc.toml` row (the ADR-069 envelope).
    /// Other crates are measured, never gated (operator decision 11, WP-23).
    KlocCheck {
        #[arg(long, default_value = "xtask/kloc.toml")]
        config: String,
        #[arg(long)]
        json: bool,
    },
    /// AC4 — ABI diff against the previous tagged baseline.
    AbiDiff {
        #[arg(long, default_value = "HEAD~1")]
        base: String,
        #[arg(long)]
        json: bool,
    },
    /// AC6 — I9 structural-state lint for empty-kernel invariant.
    CheckEmptyKernel {
        #[arg(long, default_value = "crates/maos-kernel-core")]
        path: String,
        #[arg(long, default_value = "xtask/i9-whitelist.toml")]
        whitelist: String,
        #[arg(long, default_value = "xtask/i9-denylist.toml")]
        denylist: String,
        #[arg(long, default_value = "docs/invariants/i9-exemptions.md")]
        exemptions: String,
        #[arg(long)]
        json: bool,
    },
    /// AC7 — NFR-Test-9 Loom-not-in-kernel structural grep.
    CheckLoom {
        #[arg(long)]
        path: Option<String>,
        #[arg(long, default_value = "xtask/kernel-crates.toml")]
        crates: String,
        #[arg(long, default_value = "xtask/loom-blocklist.toml")]
        blocklist: String,
        #[arg(long, default_value = "xtask/loom-allowlist.toml")]
        allowlist: String,
        #[arg(long)]
        json: bool,
    },
    /// AC8 — NFR-Test-2 service-boundary P1–P4 + Spirit-ABI reflection.
    CheckServiceBoundary {
        #[arg(long)]
        path: Option<String>,
        #[arg(
            long,
            default_value = "docs/ci-baselines/kernel-surface-v0.1-beta.json"
        )]
        baseline: String,
        #[arg(long, default_value = "xtask/kernel-api-classes.toml")]
        classes: String,
        #[arg(long, default_value = "xtask/p4-external-io-denylist.toml")]
        p4_denylist: String,
        #[arg(long, default_value = "xtask/p4-mediated-io-paths.toml")]
        p4_exemptions: String,
        #[arg(long, default_value = "crates/maos-spirit-abi/src/lifecycle.rs")]
        spirit_abi_lifecycle: String,
        #[arg(long, default_value = "crates/maos-spirit-derive/src/lib.rs")]
        spirit_abi_derive: String,
        #[arg(long)]
        json: bool,
    },
    /// AC2 — FR47 enforcement: vendor LLM SDK dependency scan.
    CheckFr47 {
        #[arg(long)]
        path: Option<String>,
        #[arg(long, default_value = "xtask/fr47-vendor-sdk-denylist.toml")]
        denylist: String,
        #[arg(long, default_value = "xtask/fr47-allowlist.toml")]
        allowlist: String,
        #[arg(long)]
        json: bool,
    },
    /// AC9 — NFR-Ops-4 + FR61 SECURITY.md section gate.
    CheckSecurityMd {
        #[arg(long)]
        json: bool,
    },
    /// AC5 — Invariant lock gate for constitutional amendments.
    ///
    /// `--write-journal` opts the run into persisting a journal entry; without
    /// this flag the gate validates only. `--journal-output` sets the file the
    /// entry is written to (default: `docs/invariants/journal.jsonl`). For
    /// Option (c) journal persistence (DF16), the merge-queue workflow sets
    /// `--journal-output /tmp/journal-entry.jsonl` and uploads the file as a
    /// CI artifact; the in-repo journal is rebuilt offline by the operator.
    /// `--pr-body` points at a file containing the PR body for revert detection;
    /// if the body matches the GitHub revert idiom, a paired "reverted" entry
    /// is appended after the primary entry.
    InvariantLock {
        #[arg(long)]
        changed_files: Option<String>,
        #[arg(long)]
        pr_number: Option<u64>,
        #[arg(long)]
        sha: Option<String>,
        #[arg(long)]
        write_journal: bool,
        #[arg(long, default_value = "docs/invariants/journal.jsonl")]
        journal_output: String,
        #[arg(long)]
        pr_body: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// AC1 — SHA-256-pinned JSONL corpus verification (NFR-Test-1).
    CheckCorpus {
        #[arg(long, default_value = "tests/corpora/MANIFEST.toml")]
        manifest: String,
        #[arg(long, default_value = "tests/corpora")]
        corpora_dir: String,
        #[arg(long)]
        register: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// AC2 — Pinned-judge-LLM structural contract (NFR-Test-1).
    CheckJudgeConfig {
        #[arg(long, default_value = "tests/judge-config.toml")]
        config: String,
        #[arg(long, default_value = "xtask/judge-direct-call-identifiers.toml")]
        identifiers: String,
        #[arg(long)]
        json: bool,
    },
    /// Advisory warning-debt ratchet over a successful cargo-clippy JSON stream.
    ClippyRatchet {
        #[arg(long)]
        input: String,
        #[arg(long, default_value = "xtask/clippy-baseline.toml")]
        baseline: String,
    },
    /// AC4 — Coverage-matrix delivered-phase enforcement (NFR-Meta-3).
    CoverageMatrix {
        #[arg(long, default_value = "tests/coverage-matrix.yaml")]
        config: String,
        #[arg(long, default_value = "tests/phase-config.toml")]
        phase_config: String,
        #[arg(long, default_value = "tests/corpora/MANIFEST.toml")]
        manifest: String,
        #[arg(long, default_value = "xtask/gate-registry.toml")]
        gate_registry: String,
        #[arg(long)]
        json: bool,
        /// Story 7.1 — Measure NFR-Test-3 coverage floor.
        #[arg(long)]
        measure_nfr_test_3: bool,
        /// Filter to a single Spirit name (requires --measure-nfr-test-3).
        #[arg(long)]
        spirit: Option<String>,
        /// Report without writing back to YAML.
        #[arg(long)]
        dry_run: bool,
    },
    /// AC5 — Corpus staleness `valid_until` enforcement (NFR-Meta-2).
    CorpusStaleness {
        #[arg(long, default_value = "tests/coverage-matrix.yaml")]
        config: String,
        #[arg(long, default_value = "tests/corpora/MANIFEST.toml")]
        manifest: String,
        #[arg(long, default_value = "30")]
        warn_window_days: i64,
        #[arg(long)]
        json: bool,
    },
    /// AC6 — Calibration Wilson-CI math (NFR-Aud-8).
    Calibrate {
        #[arg(long)]
        corpus: String,
        #[arg(long)]
        n: u64,
        #[arg(long)]
        p: f64,
        #[arg(long, default_value = "tests/corpora/MANIFEST.toml")]
        manifest: String,
        #[arg(long, default_value = "tests/corpora")]
        corpora_dir: String,
        #[arg(long)]
        synthetic_pass_rate: Option<f64>,
        #[arg(long)]
        json: bool,
    },
    /// AC3 — Quarterly rebaseline check (NFR-Test-1).
    RebaselineCheck {
        #[arg(long, default_value = "tests/corpora/MANIFEST.toml")]
        manifest: String,
        #[arg(long, default_value = "tests/corpora")]
        corpora_dir: String,
        #[arg(long, default_value = "tests/judge-config.toml")]
        judge_config: String,
        #[arg(long, default_value = "0.98")]
        threshold: f64,
        #[arg(long)]
        out: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Story 2.3 — Template-to-example drift detector and regenerator.
    /// DEPRECATED: use `templates-regen` instead.
    ExampleSpiritRegen {
        #[arg(long)]
        check: bool,
        #[arg(long)]
        json: bool,
    },
    /// Story 7.1 — Generalized template-to-example regenerator (Rust + TS).
    TemplatesRegen {
        #[arg(long)]
        lang: Option<String>,
        #[arg(long)]
        check: bool,
        #[arg(long)]
        json: bool,
    },
    /// Story 8.8 AC3 — cross-Host A2A sender-completeness gate: no reference
    /// cross-Host sender builds a frame with an unclassified `consent_envelope`.
    CheckA2aSenderCompleteness {
        #[arg(long, default_value = ".")]
        workspace_root: String,
        #[arg(long)]
        json: bool,
    },
    /// Story 2.5 AC3 — workspace-member-count guard (Cargo.toml vs architecture doc).
    CheckWorkspaceCount {
        #[arg(long, default_value = "Cargo.toml")]
        cargo_toml: String,
        #[arg(
            long,
            default_value = "_bmad-output/planning-artifacts/architecture-maos-minimal-opus/4-kernel-design.md"
        )]
        kernel_design: String,
        #[arg(long)]
        json: bool,
    },
    /// Story 8.16 §A4 + Story 16-0 — kernel-core single source of truth. Compares
    /// `crates/maos-kernel-core/src` against `xtask/kernel-core-baseline.toml` on
    /// THREE axes: the `src_lines` count, the pinned file set, and a per-file
    /// content hash (so a line-neutral kernel edit reds the gate and the failing
    /// file is NAMED). `--emit-pin` prints the paste-ready `[kernel_src]` block.
    #[command(name = "check-kernel-baseline")]
    CheckKernelBaseline {
        #[arg(long)]
        json: bool,
        /// Print the paste-ready `[kernel_src]` block to stdout (read-only). The
        /// pin is rewritten by `bless`, never by the gate.
        #[arg(long)]
        emit_pin: bool,
    },
    /// Lean-gates WP-23 — regenerate every derived artefact from its source, one
    /// direction only: the kernel pin (`xtask/kernel-core-baseline.toml`),
    /// `STABILITY.md`, `docs/errors/error-catalog.json`, the ABI reference pages
    /// (`docs-site/abi/v1`) and the example Spirits from `templates/`. Every
    /// `--check` gate over one of them names this command when it reds.
    #[command(name = "bless")]
    Bless,
    /// Story 17-5 — model-pin currency: every model id pinned in a manifest, the
    /// price book or a `main.rs` provider constructor must be current per
    /// `xtask/model-currency.toml`. Offline; names `file:line` for each violation.
    #[command(name = "check-model-currency")]
    CheckModelCurrency {
        #[arg(long)]
        json: bool,
    },
    /// Story 20-12 AC2 — no test compiles the tree: every cargo/rustc/trybuild
    /// spawn under a workspace member's tests dir carries `// expensive: <reason>`
    /// (tests `#[ignore = "expensive: …"]`, registered in
    /// `xtask/test-budgets.toml [[expensive]]` under a job that runs ignored
    /// tests) or, for cargo tree/metadata/locate-project/pkgid,
    /// `// cargo-query: <reason>`.
    #[command(name = "check-test-cost")]
    CheckTestCost {
        #[arg(long)]
        json: bool,
        /// Print the nextest filterset the `expensive-tests` CI job runs.
        #[arg(long)]
        expensive_filter: bool,
    },
    /// Story 20-12 AC1 — every test binary in a nextest junit report keeps its
    /// Σ per-test time under its `xtask/test-budgets.toml` budget, and the suite
    /// under its total; stale `[[exception]]` rows red. Repeat `--junit` for a
    /// suite that ran in shards: the reports are judged as one.
    #[command(name = "check-test-budget")]
    CheckTestBudget {
        #[arg(long, required = true)]
        junit: Vec<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Story 20-12 AC2 — build every fixture binary/WASM artefact tests resolve
    /// (worker fixtures, maosctl, runners, guests, probes) and write
    /// `<target>/maos-fixtures/manifest.json` (or an absolute `$MAOS_FIXTURE_DIR`)
    /// recording each artefact's `built_at` and source inputs.
    #[command(name = "build-test-fixtures")]
    BuildTestFixtures {
        /// Build the profile-coupled workspace binaries in release.
        #[arg(long)]
        release: bool,
        /// Build only these fixtures (comma-separated names).
        #[arg(long, value_delimiter = ',')]
        only: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// Story 4.1 AC4 — deterministic 1000-scenario termination-corpus generator.
    GenTerminationCorpus {
        #[arg(
            long,
            default_value = "crates/maos-eval/fixtures/termination-corpus-v0"
        )]
        out_dir: String,
    },
    /// Story 4.5 — deterministic 200-scenario cross-spirit isolation-corpus generator.
    GenIsolationCorpus {
        #[arg(long, default_value = "crates/maos-eval/fixtures/isolation-corpus-v0")]
        out_dir: String,
    },
    /// Story 4.1 A2 — check release binary for forbidden test-double symbols.
    CheckMockNotInRelease {
        /// Defaults to `<target dir>/release/maos` (CARGO_TARGET_DIR, else `target`).
        #[arg(long)]
        binary: Option<String>,
        #[arg(long)]
        build_first: bool,
        #[arg(long)]
        json: bool,
    },
    /// BMad v7 ticket tree (`_bmad-output/initiative-*/`): tickets.toml, envelopes, leaf and plan frontmatter, `after` graph.
    #[command(name = "check-ticket-tree")]
    CheckTicketTree {
        #[arg(long)]
        json: bool,
    },
    /// E35 C-1 — the failure-mode table (`docs/controls/failure-modes.toml`) against markers, tests, holes and code families.
    #[command(name = "check-failure-modes")]
    CheckFailureModes {
        #[arg(long)]
        json: bool,
    },
    /// E35 C-3 — every connect, listen, resolve and inner-adapter site in the production sources against `xtask/outbound-sites.toml`.
    #[command(name = "check-outbound-sites")]
    CheckOutboundSites {
        #[arg(long)]
        json: bool,
    },
    /// E36 story 36.0 — a frozen golden fixture is byte-identical to its manifest and register row, never edited, and committed before the code it pins.
    #[command(name = "check-fixture-frozen")]
    CheckFixtureFrozen {
        #[arg(long)]
        json: bool,
        /// Print the tree digest of the registered fixture with this id (for the author at freeze time).
        #[arg(long, value_name = "ID")]
        print_digest: Option<String>,
    },
    /// E36 story 36.2-A — every place production code opens a SQLite database (`Connection::open*`, `ATTACH`, wrappers) against `xtask/log-openers.toml`; freezes today's call sites, does not prove E36-REQ-155 or E36-REQ-156.
    #[command(name = "check-log-openers")]
    CheckLogOpeners {
        #[arg(long)]
        json: bool,
    },
    /// E36 story 36.1 — `tools/verify-evidence/verify.py` imports only the contract allow-list, loads no code dynamically, names no producer path and shares no source with the fixture generator.
    #[command(name = "check-verifier-independence")]
    CheckVerifierIndependence {
        #[arg(long)]
        json: bool,
    },
    /// E43 story 43.1 — the event order of task runs (JSON lines `maos.task-trace.v1`) against the precedence table of the ordering model in `docs/formal/`; validates only the traces it is given.
    #[command(name = "check-trace")]
    CheckTrace {
        #[arg(long)]
        json: bool,
        /// One or more trace files, relative to the workspace root.
        #[arg(required = true, value_name = "TRACE")]
        traces: Vec<String>,
        /// Also run the task store's trace test and check the trace that run writes.
        #[arg(long)]
        with_store_run: bool,
    },
    /// Epic 4 retro §A4 — pub fields with `Construct via ::new` doc-attr MUST have a matching `::new` impl.
    CheckPubFieldConstructors {
        #[arg(long)]
        json: bool,
    },
    /// Epic 4 retro §A5 — every `*Adapter` re-exported from `api.rs` MUST be constructed exactly once in `main.rs`.
    CheckCompositionRootCompleteness {
        #[arg(long, default_value = "crates/maos-kernel-core/src/api.rs")]
        api_rs: String,
        #[arg(long, default_value = "crates/maos-bin/src/main.rs")]
        main_rs: String,
        #[arg(long, default_value = "xtask/composition-root-whitelist.toml")]
        whitelist: String,
        #[arg(long)]
        json: bool,
    },
    /// Story 5.5b — multi-provider drift check across aggregated reports.
    CheckMultiProviderDrift {
        #[arg(long)]
        report: String,
        #[arg(long, default_value = "10")]
        threshold: f64,
        #[arg(long)]
        strict: bool,
        #[arg(long)]
        json: bool,
    },
    /// Epic 5 retro §A3 (closes Epic 4 retro §A6) — flag `.unwrap_or_default()` / `.unwrap()` / `.expect(...)` after serde calls.
    CheckSerdeErrorHandling {
        #[arg(long, default_value = "crates")]
        path: String,
        #[arg(long, default_value = "xtask/serde-error-allowlist.toml")]
        allowlist: String,
        #[arg(long)]
        json: bool,
    },
    /// Epic 6 §A4 (retro 2026-05-28) — keep MANIFEST_SCHEMA_VERSION + MIN/MAX
    /// constants self-consistent and ban hardcoded `manifest_schema_version`
    /// comparisons in `maos-manifest` production code.
    #[command(name = "check-manifest-schema-version")]
    CheckManifestSchemaVersion {
        #[arg(long)]
        json: bool,
    },
    /// Story 7.4 — assert the maos.skill.v1 schema posture: valid round-trip +
    /// deny_unknown_fields (UnknownField, not a silent default) + semver validation.
    #[command(name = "check-skill-schema")]
    CheckSkillSchema {
        #[arg(long)]
        json: bool,
    },
    /// j1-crosshost-1a AC4 — the J1 `developer-remote` delegation must be provably
    /// FRAME-BORNE. Proven-red leg: any "route locally anyway" regression reds this.
    /// Boundary leg: loopback `frame.from.host_id` is unverified until rung 2.
    #[command(name = "check-j1-loopback-delegation")]
    CheckJ1LoopbackDelegation {
        #[arg(long)]
        json: bool,
    },
    /// j1-crosshost-2c AC5.1 — the two-host signed run's judge. Holds the controls
    /// that decide what a signed two-host artifact may assert: the signing-identity
    /// repair, the host discriminator under the signature, a reconciliation that
    /// refuses one root, an enforced bundle schema, typed+bounded faults, nothing
    /// `Duplicate` until durable, pin refusals journaled both sides, and a
    /// stored-row scan. ONE binding class; the paid run is a validated capture.
    #[command(name = "check-j1-two-host-signed-run")]
    CheckJ1TwoHostSignedRun {
        #[arg(long)]
        json: bool,
    },
    /// Story 7.5a — generate (or `--check`) repo-root STABILITY.md from live
    /// workspace state (ABI Stability Triple + LTS + compliance/export STUBs).
    #[command(name = "stability-matrix")]
    StabilityMatrix {
        #[arg(long)]
        check: bool,
        #[arg(long)]
        json: bool,
    },
    /// Story 7.5a — enforce BREAKING.md dated-entry taxonomy (NFR-Maint-7).
    #[command(name = "check-breaking-md")]
    CheckBreakingMd {
        #[arg(long)]
        json: bool,
    },
    /// Story 10.4a — dependency-closure gate (kernel-core artifact excludes Postgres/pgvector).
    #[command(name = "check-dependency-closure")]
    CheckDependencyClosure {
        #[arg(long)]
        json: bool,
    },
    /// Story 11.1a — maos-host public-API baseline gate (ADR-031 Spirit Host
    /// Port); removed items RED, added items reported but GREEN.
    #[command(name = "check-host-surface")]
    CheckHostSurface {
        #[arg(long)]
        json: bool,
    },
    /// Story 10.4a — RTO ≤ 4h gate (drilled, not printed); NFR-Ops-9.
    #[command(name = "check-rto-gate")]
    CheckRtoGate {
        #[arg(long, default_value = "xtask/rto-evidence.toml")]
        evidence: String,
        #[arg(long)]
        json: bool,
    },
    /// Story 10.4a — RTO ≤ 4h drill: performs cold-restore + timing, gates on
    /// threshold, and writes evidence consumed by `check-rto-gate`.
    /// NFR-Ops-2 (RTO) + NFR-Ops-1 (RPO), drilled not printed.
    #[command(name = "rto-drill")]
    RtoDrill {
        /// Path to an existing source TL (omit to create a synthetic one).
        #[arg(long)]
        source: Option<String>,
        /// Path to an existing backup (omit to create one from source).
        #[arg(long)]
        backup: Option<String>,
        /// Number of synthetic frames (default 10000; ignored if --source).
        #[arg(long)]
        frames: Option<usize>,
        /// RTO threshold in seconds (default 14400 = 4h).
        #[arg(long)]
        rto_threshold_secs: Option<u64>,
        /// Write evidence to this TOML file (consumed by check-rto-gate).
        #[arg(long)]
        evidence_output: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Story 7.5b — NFR-Onb-1 30-Minute First Spirit Validation Gate discipline
    /// rail: stratification + cohort evaluator + Butler-corpus seam over the
    /// committed example cohort/outcomes/self-trial; FAILs loudly on drift.
    #[command(name = "nfr-onb-1-gate")]
    NfrOnb1Gate {
        #[arg(long)]
        check: bool,
        #[arg(long)]
        json: bool,
    },
    /// Story 8.15 — cassette age gate: fail if any cassette's recorded_at exceeds 14 days.
    CassetteAgeGate {
        #[arg(long, default_value = "crates/maos-journey-test/cassettes")]
        cassette_dir: String,
        /// Directory containing the Tier-2 success stamp file (default: same as cassette_dir)
        #[arg(long)]
        stamp_dir: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Story 28-1 — Spirit evaluation protocol: aggregate k live `maos eval` result
    /// lines (`maos.eval.live/v1`), compare a candidate with a reference, or
    /// calibrate a floor. Not a gate: exit 1 reports the measured verdict.
    #[command(name = "eval-report")]
    EvalReport(eval_report::Args),
    /// DSA 2.7 — offline scorer for a format-2 invoice-evidence `workflow compare` report:
    /// recovers each extractor artifact from its content-bound receipt, replays it through the
    /// plan engine, and prints aggregate counts only. Not a gate; no thresholds.
    #[command(name = "dsa-score")]
    DsaScore(dsa_score::Args),
    /// Story 8.15 — env-contract gate: every MAOS_* env::var read must be registered.
    CheckEnvContract {
        #[arg(long, default_value = "crates/maos-bin")]
        maos_bin_dir: String,
        #[arg(long)]
        json: bool,
    },
    /// Story 9.3 FR63 — typed error catalog CI gate: bijection check between
    /// `xtask/error-catalog.toml` and AST-discovered E*-prefixed error variants.
    #[command(name = "error-catalog-check")]
    ErrorCatalogCheck {
        #[arg(long, default_value = "xtask/error-catalog.toml")]
        catalog: String,
        #[arg(long)]
        json: bool,
    },
    /// Story 9.3 FR63 — generate deterministic machine-readable error catalog
    /// artifact (per-error retryability + cause-chain + version-stability).
    #[command(name = "error-catalog-generate")]
    ErrorCatalogGenerate {
        #[arg(long, default_value = "xtask/error-catalog.toml")]
        catalog: String,
        #[arg(long, default_value = "docs/errors/error-catalog.json")]
        output: String,
    },
    /// Story 9.3b FR62 — abi-diff ⊆ ratified reconciliation gate (ADR-045 §4 / R1).
    /// Asserts every abi-diff-detected ABI change is covered by a ratified
    /// AbiExtensionProposal in the manifest and backed by a TL-ancestor frame.
    #[command(name = "check-abi-ratification")]
    CheckAbiRatification {
        #[arg(long, default_value = "xtask/abi-ratifications.toml")]
        manifest: String,
        /// ABI baseline to diff against. If the file does not exist,
        /// the base case (no changes) is assumed — born green.
        #[arg(long, default_value = "xtask/abi-baseline/ratification-baseline.txt")]
        baseline: String,
        /// Transparency Log SQLite path. Required when ABI changes are
        /// detected, so the gate can verify each ratification frame is a
        /// strict TL-ancestor of the delta.
        #[arg(long, default_value = "/var/lib/maos/audit/transparency.sqlite")]
        transparency_log: String,
        #[arg(long)]
        json: bool,
    },
    /// Story 9.4b AC-9 — region write/read bypass scanner (R-RG3 runtime companion).
    #[command(name = "bypass-scan")]
    BypassScan {
        #[arg(long)]
        json: bool,
    },
    /// Story 9.4 AC-1 — release artifact signing and verification gate.
    #[command(name = "release-verify")]
    ReleaseVerify {
        /// Sign mode: generate .sig from SHA256SUMS
        #[arg(long)]
        sign: bool,
        /// Verify mode: check .sig + SHA256 integrity
        #[arg(long)]
        verify: bool,
        /// SHA256SUMS file path
        #[arg(long)]
        sha256sums: Option<String>,
        /// Signature file path (for verify)
        #[arg(long)]
        sig: Option<String>,
        /// Output path for generated signature (sign mode)
        #[arg(long)]
        output: Option<String>,
        /// Env var name containing hex-encoded signing key (sign mode)
        #[arg(long)]
        key_env: Option<String>,
        /// File containing signing key (sign mode, alternative to --key-env)
        #[arg(long)]
        key_file: Option<String>,
        /// Directory containing release artifacts (verify mode)
        #[arg(long)]
        artifacts_dir: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Story 15-4 AC1 — build and stage release artifacts without secrets.
    #[command(name = "release-dry-run")]
    ReleaseDryRun {
        /// Generate a manifest over already-staged artifacts without building.
        #[arg(long)]
        manifest_only: bool,
        /// Release staging directory.
        #[arg(long, default_value = "dist")]
        dist_dir: String,
        /// Explicit target triples; repeat the option or separate values with commas.
        #[arg(long, value_delimiter = ',')]
        targets: Vec<String>,
        #[arg(long)]
        json: bool,
        /// Story 36.7 rehearsal: build, then cover all four subject classes (binaries,
        /// deb/rpm packages, both verifier scripts, recipes), sign with a throw-away key
        /// generated for the run, run the shipped `verify-release.py --require-evidence` over
        /// the full release and plant a changed SBOM it must refuse. Fails on an empty
        /// inventory, an unclassified subject or a missing standalone verifier source.
        /// Needs the host's native deb/rpm tooling. Publishes nothing.
        #[arg(long, conflicts_with = "evidence_phase")]
        evidence: bool,
        /// One phase of the tag workflow, which owns the signing key and the package builds:
        /// `binaries` writes and checks the binary companions beside the manifest; `packages`
        /// writes the packages-step companions beside an assembled `SHA256SUMS-packages`.
        #[arg(long, value_parser = ["binaries", "packages"])]
        evidence_phase: Option<String>,
        /// Release name carried in the provenance file names (`<name>.binaries.provenance...`).
        #[arg(long, default_value = "dry-run")]
        release_name: String,
        /// A crash and model report built elsewhere, for the `--evidence` rehearsal. Without it the
        /// rehearsal builds one, which runs the crash suite and the model checker (Story 43.14).
        #[arg(long, requires = "evidence")]
        okr_report: Option<String>,
    },
    /// Story 20-2: render recipes from a verified signed release.
    #[command(name = "render-packages")]
    RenderPackages {
        #[arg(long, default_value = "dist")]
        dist_dir: String,
        #[arg(long, default_value = "dist/recipes")]
        output: String,
        /// Trusted locally built maosctl, never an unverified download.
        #[arg(long)]
        maosctl: String,
        #[arg(long)]
        base_url: Option<String>,
    },
    /// Story 20-5 — tree-state readiness of a `vX.Y.Z-rc.N` candidate (version,
    /// STABILITY.md, Epic 20 closure, provisioning, deny ignores); never tags.
    #[command(name = "check-rc-readiness")]
    CheckRcReadiness {
        /// The tag the operator will cut; must equal `v` + the workspace version, and
        /// requires every `20-*` story (this story's own included) to be `done`.
        #[arg(long)]
        tag: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Story 15-4 AC3 — require the successful discipline check(s) for the tag kind before publication
    /// (rc: `release-ready`; ga: `aggregate` and `release-ready`; alpha: `aggregate`).
    #[command(name = "check-release-precondition")]
    CheckReleasePrecondition {
        /// The tag kind `release.yml` classified: `rc`, `ga` or `alpha`. It picks the check-run
        /// name(s) judged; any other value is refused before anything is read.
        #[arg(long)]
        kind: String,
        /// GitHub check-runs API response(s), one JSON document per required check name (the
        /// `check_name=<name>&filter=latest` queries concatenated); reads stdin when omitted.
        #[arg(long)]
        check_runs: Option<String>,
        /// Story 20-5 AC4 — `fuzz-ledger.json`: also require a complete T3 fuzz chain
        /// for the released SHA.
        #[arg(long)]
        fuzz_ledger: Option<String>,
        /// Operator ruling 2026-11-12 — `check-perf-verdict --json` output for the
        /// released SHA: FAIL / INDETERMINATE are always refused, ABSENT unless
        /// `--perf-absent-ok`.
        #[arg(long)]
        perf_verdicts: Option<String>,
        /// Accept ABSENT perf verdicts (`release.yml` passes it for rc and GA, ruling 2026-11-12 B1).
        #[arg(long, requires = "perf_verdicts")]
        perf_absent_ok: bool,
        #[arg(long)]
        json: bool,
    },
    /// Story 20-7 AC1 — one honest verdict per metric from the perf-ledger
    /// (ADR-068 §5–§6): PASS, FAIL, INDETERMINATE or ABSENT; only PASS is green.
    #[command(name = "check-perf-verdict")]
    CheckPerfVerdict {
        /// The commit whose verdicts to print (required unless `--stale-check`).
        #[arg(long)]
        sha: Option<String>,
        /// Ledger file, or directory holding `ledger.jsonl`; default is the
        /// `origin/perf-ledger` branch (a missing branch is a loud error).
        #[arg(long)]
        ledger: Option<String>,
        /// The scheduled staleness check: newest entry older than the budget
        /// file's `stale_hours` is red.
        #[arg(long)]
        stale_check: bool,
        /// RFC 3339 time standing in for now (fixtures).
        #[arg(long)]
        now: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Story 20-7 AC2 — only `perf.yml` may target the `maos-perf` runner, on
    /// trusted triggers, behind the fork guard, with `contents: read` (ADR-068 §4).
    #[command(name = "check-perf-runner-policy")]
    CheckPerfRunnerPolicy {
        #[arg(long)]
        json: bool,
    },
    /// Story 20-7 AC5 — Tier C instruction/allocation counts against the
    /// committed baselines in `xtask/perf-budgets.toml`.
    #[command(name = "check-perf-counts")]
    CheckPerfCounts {
        /// Directory of `<path>.json` + `<path>.callgrind` the harness wrote.
        #[arg(long)]
        dir: String,
        #[arg(long)]
        json: bool,
    },
    /// Story 20-7 — ADR-068 §5 calibration: a fixed CPU and a fixed fsync
    /// workload, 30 timings each; prints one ledger `calibration` line.
    #[command(name = "perf-calibrate")]
    PerfCalibrate {
        #[arg(long)]
        sha: String,
        #[arg(long)]
        fingerprint: String,
        /// Ledger holding the machine's recorded calibration (drift reference).
        #[arg(long)]
        reference: Option<String>,
    },
    /// Story 20-7 — ADR-068 §6 append (the GitHub-hosted follow-up job): bench
    /// logs + calibration line → ledger lines with their verdicts.
    #[command(name = "perf-ledger-append")]
    PerfLedgerAppend {
        #[arg(long)]
        ledger: String,
        /// Directory of bench logs carrying `MAOS-PERF {..}` lines, one file per run.
        #[arg(long, required_unless_present = "rebaseline")]
        logs: Option<String>,
        /// File holding the `perf-calibrate` line.
        #[arg(long, required_unless_present = "rebaseline")]
        calibration: Option<String>,
        #[arg(long)]
        sha: String,
        #[arg(long, default_value = "main")]
        branch: String,
        #[arg(long)]
        fingerprint: String,
        /// Reviewed rebaseline request JSON: metric, median, mad, reason, review.
        /// Provenance is generated here, never accepted from the request.
        #[arg(long)]
        rebaseline: Option<String>,
    },
    /// Story 9.4 R-AG1 — air-gap no-network-symbols CI gate + dirty-fixture bite.
    #[command(name = "check-air-gap")]
    CheckAirGap {
        /// Path to the air-gap binary to scan; defaults to `<target dir>/debug/maos`.
        #[arg(long)]
        binary: Option<String>,
        /// Path to the dirty-fixture binary (must be rejected by the gate).
        #[arg(long)]
        dirty_fixture: Option<String>,
        /// Build the air-gap binary first (cargo build --no-default-features --features air-gap).
        #[arg(long)]
        build_first: bool,
        #[arg(long)]
        json: bool,
    },
    /// Story 9.5c — generate ABI reference `.md` from maos-spirit-abi rustdoc JSON.
    #[command(name = "gen-abi-docs")]
    GenAbiDocs {
        /// Output directory for generated `.md` files.
        #[arg(long, default_value = "docs-site/abi/v1")]
        out_dir: String,
        /// Check mode: fail if committed docs differ from generated output.
        #[arg(long)]
        check: bool,
    },
    /// Story 10.1a AC4 — assert expected gate job names present in v1.0-ship-gate needs.
    #[command(name = "check-ship-gate-completeness")]
    CheckShipGateCompleteness {
        #[arg(long)]
        json: bool,
    },
    /// Story 10.1b AC1 — pen-test gate: parse summary.toml, assert p0/p1 == 0,
    /// advisory-if-absent (conditional per calibrate-per-commit).
    #[command(name = "check-pentest-gate")]
    CheckPentestGate {
        #[arg(long)]
        json: bool,
    },
    /// Story 10.1b AC3 — coverage-matrix completeness: no v1.0 NFR has empty gates.
    #[command(name = "check-coverage-matrix-completeness")]
    CheckCoverageMatrixCompleteness {
        #[arg(long)]
        json: bool,
    },
    /// Story 10.2 AC1, simplified by Story 22-7 — third-party trial gate: parse
    /// trial-results.toml and judge every participant (integrity and the success
    /// conjunction); no sampling floor, no strata, no Wilson CI (human-author
    /// denominator removed).
    #[command(name = "check-third-party-trial")]
    CheckThirdPartyTrial {
        #[arg(long)]
        json: bool,
        /// Ship phase to evaluate against; defaults to the single shared
        /// `gate_common::CURRENT_PHASE`.
        ///
        /// Story 15-3 AC2(b) retired this gate's ambient env phase source — a
        /// GitHub repository variable could move one gate's phase with no code
        /// change, and `check-env-contract` can never see it. The v2.0 branch
        /// stays reachable for its proven-red vectors through this EXPLICIT
        /// argument, which cannot be set without editing a reviewed file.
        #[arg(long, default_value = crate::gate_common::CURRENT_PHASE)]
        ship_phase: String,
    },
    /// Story 11.7 — v2.0 third-party trial attestation producer gate.
    #[command(name = "check-trial-attestation")]
    CheckTrialAttestation {
        #[arg(long)]
        json: bool,
    },
    /// Story 11.1b AC3 — authoritative tiered behavioral-oracle cross-form
    /// equivalence gate (binding). Reads the live `cargo test` tiered oracle
    /// results and enforces the ADR-031 equivalence-binding disposition.
    #[command(name = "check-wasm-form-equiv")]
    CheckWasmFormEquiv {
        #[arg(long)]
        json: bool,
    },
    /// Story 11.2a — cross-region convergent replication gate.
    #[command(name = "check-cross-region-consensus")]
    CheckCrossRegionConsensus {
        #[arg(long)]
        json: bool,
    },
    /// Story 11.2b — multi-region SLO gate (per-leg independence).
    #[command(name = "check-multi-region-slo")]
    CheckMultiRegionSlo {
        #[arg(long)]
        json: bool,
    },
    /// Story 14-2 — 10-host mTLS rotation real-timing gate (per-leg independence).
    #[command(name = "check-rotation-real-timing")]
    CheckRotationRealTiming {
        #[arg(long)]
        json: bool,
    },
    /// Story 14-2a — the production peer-certificate rotation trigger gate
    /// (runtime control leg + method-aware AST second opinion).
    #[command(name = "check-cert-rotation-trigger")]
    CheckCertRotationTrigger {
        #[arg(long)]
        json: bool,
    },
    /// Story 11.3 — scale-envelope 25/30-host churn gate (per-leg independence).
    #[command(name = "check-scale-churn")]
    CheckScaleChurn {
        #[arg(long)]
        json: bool,
    },
    /// Story 12.1 — signed cohort manifest + N=3/N=8 full-pairwise mesh gate.
    #[command(name = "check-cohort-mesh")]
    CheckCohortMesh {
        #[arg(long)]
        json: bool,
    },
    /// Story 13.1 — physical multi-tenant Loom wall (ADR-055).
    #[command(name = "check-multi-tenant-loom")]
    CheckMultiTenantLoom {
        #[arg(long)]
        json: bool,
    },
    /// Story 13.5d — Reza's mediated production collective route gate.
    #[command(name = "check-reza-production-path")]
    CheckRezaProductionPath {
        #[arg(long)]
        json: bool,
    },
    /// Story 13.6c — three-team/three-region CI substrate drift controls (AC5).
    #[command(name = "check-loom-substrate-drift")]
    CheckLoomSubstrateDrift {
        #[arg(long)]
        json: bool,
    },
    /// Story 11.4a — enterprise PDP integration gate (per-leg independence).
    #[command(name = "check-enterprise-pdp")]
    CheckEnterprisePdp {
        #[arg(long)]
        json: bool,
    },
    /// Story 11.4c — enterprise identity + at-rest + SIEM gate (per-leg independence).
    #[command(name = "check-enterprise-identity")]
    CheckEnterpriseIdentity {
        #[arg(long)]
        json: bool,
    },
    /// Story 13.4 (AC6) — FR37 vetting-attestation gate (7 hermetic blocking legs).
    #[command(name = "check-vetting-attestation")]
    CheckVettingAttestation {
        #[arg(long)]
        json: bool,
    },
    /// Story 11.5 — Frozen-Kernel Conformance Suite infrastructure gate.
    #[command(name = "check-fkcs")]
    CheckFkcs {
        #[arg(long)]
        json: bool,
    },
    /// Story 11.4b — ADR-024 sandbox-escape structural detector gate (per-leg independence).
    #[command(name = "check-escape-detector")]
    CheckEscapeDetector {
        #[arg(long)]
        json: bool,
    },
    /// Story 11.1b (review finding #21) — WASM fixture provenance / drift
    /// guard. Verifies each committed equiv-*.wasm fixture's binary + source
    /// SHA-256 against the sidecar provenance manifest (stale-blob detection).
    #[command(name = "check-equiv-fixture-provenance")]
    CheckEquivFixtureProvenance {
        #[arg(long)]
        json: bool,
    },
    /// Story 10.2 AC3 — adversarial red-team 80-scenario gate (v1.5 phase).
    /// Per-class floor ≥9/10, aggregate ≥72/80, 0 unmitigated categories.
    /// Advisory at v1.0 with "WOULD HAVE BLOCKED SHIP" banner on failure.
    #[command(name = "check-red-team-gate")]
    CheckRedTeamGate {
        #[arg(long)]
        json: bool,
    },
    /// Story 10.3 AC-1 (NFR-Comp-1) — export-control classification gate:
    /// ECCN doc present + STABILITY.md §Export non-stub + crypto enumeration.
    #[command(name = "check-export-control")]
    CheckExportControl {
        #[arg(long)]
        json: bool,
    },
    /// Story 10.3 AC-2/AC-3 (NFR-Sec-5/6) — fuzz-target existence gate (mechanics).
    #[command(name = "check-fuzz-targets")]
    CheckFuzzTargets {
        #[arg(long)]
        json: bool,
    },
    /// Story 10.3 NFR-Sec-5/6 — fuzz CPU-hour floor gate (release-time).
    #[command(name = "check-fuzz-floor")]
    CheckFuzzFloor {
        #[arg(long)]
        json: bool,
    },
    /// Story 10.4a AC2 (NFR-Ops-10) — SQLite→Postgres migration triple-oracle
    /// ship gate: Merkle root + payload oracle + row count consistency across
    /// source/target backends. Advisory at v1.0, blocking at v1.5.
    #[command(name = "check-migration-merkle")]
    CheckMigrationMerkle {
        #[arg(long)]
        json: bool,
    },
    /// Story 10.4c AC5 (D8) — FF-J6 guard: enforces J6 cold-start latency
    /// harness revival trigger. Greps for J6 latency bindings; fails if one
    /// appears with no J6 harness present.
    #[command(name = "check-ff-j6")]
    CheckFfJ6 {
        #[arg(long)]
        json: bool,
    },
    /// Story 10.5 AC1 (NFR-Test-10) — skill-format conformance gate: validates
    /// that ≥1 third-party skill format executes via Spirit-form adapter without
    /// kernel modification. Parses real Anthropic fixture + proven-red invalid.
    #[command(name = "check-skill-conformance")]
    CheckSkillConformance {
        #[arg(long)]
        json: bool,
    },
    /// Run the J1 founder-loop scene: isolated state home, frame-borne
    /// delegation, adapter-parsed completion, and the honest beat ledger —
    /// including the beats that have NOT landed.
    #[command(name = "demo-j1")]
    DemoJ1 {
        /// Take the paid Tier-2 leg: one real agent-CLI run (codex or claude, as
        /// the topology's Worker declares), captured and sealed.
        #[arg(long)]
        live_codex: bool,
        /// The live topology `--live-codex` runs; its Worker manifest selects the
        /// adapter (e.g. `spirits/topologies/j1-founder-loop-claude.toml`).
        #[arg(long, value_name = "PATH")]
        codex_topology: Option<PathBuf>,
        /// Keep the isolated state home at this path instead of a temp dir.
        #[arg(long, value_name = "DIR")]
        keep_home: Option<PathBuf>,
        /// Reuse the existing `target/debug` binaries instead of building.
        #[arg(long)]
        skip_build: bool,
        /// Narrate the scene without running the Blocking delegation gate.
        #[arg(long)]
        skip_gate: bool,
    },
    /// Run the Reza Cortex scene end to end: substrate, journey, gates, verdict.
    #[command(name = "demo-reza")]
    DemoReza {
        /// Create any missing substrate databases before running.
        #[arg(long)]
        provision: bool,
        /// Run the journey but not the four gates.
        #[arg(long)]
        skip_gates: bool,
        /// Run only the journey — no database observation, no gates, no ledger.
        #[arg(long)]
        journey_only: bool,
    },
}

/// `<target dir>/<profile>/maos`: the binary a gate scans when `--binary` is absent.
fn default_binary(profile: &str) -> String {
    let path = gate_common::target_dir().join(profile).join("maos");
    path.to_string_lossy().into_owned()
}

fn main() {
    let cli = Cli::parse();
    let result = match cli.command {
        Commands::CaptureVendor {
            plan,
            price_profile,
            key_env,
            cap_usd,
            confirm_prices,
            dry_run,
            authorize_live_spend,
            output,
        } => xtask::vendor_capture_cli::capture(xtask::vendor_capture_cli::CaptureOptions {
            plan: &plan,
            profile: &price_profile,
            key_env: &key_env,
            cap_usd: &cap_usd,
            confirm_prices,
            dry_run,
            authorize_live_spend: authorize_live_spend.as_deref(),
            output: output.as_deref(),
        })
        .map_err(String::from),
        Commands::CheckVendorCapture {
            fixture,
            anchor,
            approval_commit,
        } => xtask::vendor_capture_cli::check(&fixture, &anchor, approval_commit.as_deref())
            .map(|status| println!("{status}"))
            .map_err(String::from),
        Commands::PromoteVendorCapture {
            fixture,
            output,
            anchor,
            approval_record,
            approval_commit,
        } => xtask::vendor_capture_cli::promote(
            &fixture,
            &output,
            &anchor,
            &approval_record,
            &approval_commit,
        )
        .map_err(String::from),
        Commands::Prepush { json, full } => prepush::run(json, full),
        Commands::CheckUnsafe { path, json } => check_unsafe::run(&path, json),
        Commands::CheckEmptyKernel {
            path,
            whitelist,
            denylist,
            exemptions,
            json,
        } => check_empty_kernel::run(&path, &whitelist, &denylist, &exemptions, json),
        Commands::CheckLoom {
            path,
            crates,
            blocklist,
            allowlist,
            json,
        } => check_loom::run(path.as_deref(), &crates, &blocklist, &allowlist, json),
        Commands::CheckFr47 {
            path,
            denylist,
            allowlist,
            json,
        } => check_fr47::run(path.as_deref(), &denylist, &allowlist, json),
        Commands::CheckServiceBoundary {
            path,
            baseline,
            classes,
            p4_denylist,
            p4_exemptions,
            spirit_abi_lifecycle,
            spirit_abi_derive,
            json,
        } => check_service_boundary::run(
            path.as_deref(),
            &baseline,
            &classes,
            &p4_denylist,
            &p4_exemptions,
            &spirit_abi_lifecycle,
            &spirit_abi_derive,
            json,
        ),
        Commands::CheckSecurityMd { json } => {
            let workspace_root = std::env::current_dir().expect("failed to get current dir");
            let report = check_security_md::check_security_md(&workspace_root);
            if json {
                let payload = serde_json::json!({
                    "passed": report.passed,
                    "present_sections": report.present_sections,
                    "missing_sections": report.missing_sections,
                    "failures": report.failures,
                });
                println!("{}", payload);
            } else if report.passed {
                eprintln!(
                    "check-security-md: PASS ({} sections found)",
                    report.present_sections.len()
                );
            } else {
                eprintln!(
                    "check-security-md: FAIL — missing sections: {:?}, \
                     content violations: {:?}",
                    report.missing_sections, report.failures
                );
            }
            if report.passed {
                Ok(())
            } else {
                Err("SECURITY.md missing required sections or carries \
                     content-control violations"
                    .into())
            }
        }
        Commands::KlocCheck { config, json } => kloc_check::run(&config, json),
        Commands::Bless => bless::run(&std::env::current_dir().expect("failed to get current dir")),
        Commands::AbiDiff { base, json } => abi_diff::run(&base, json),
        Commands::InvariantLock {
            changed_files,
            pr_number,
            sha,
            write_journal,
            journal_output,
            pr_body,
            json,
        } => invariant_lock::run(
            changed_files.as_deref(),
            pr_number,
            sha.as_deref(),
            write_journal,
            &journal_output,
            pr_body.as_deref(),
            json,
        ),
        Commands::CheckCorpus {
            manifest,
            corpora_dir,
            register,
            json,
        } => check_corpus::run(&manifest, &corpora_dir, register.as_deref(), json),
        Commands::CheckJudgeConfig {
            config,
            identifiers,
            json,
        } => check_judge_config::run(&config, &identifiers, json),
        Commands::ClippyRatchet { input, baseline } => clippy_ratchet::run(&input, &baseline),
        Commands::CoverageMatrix {
            config,
            phase_config,
            manifest,
            gate_registry,
            json,
            measure_nfr_test_3,
            spirit,
            dry_run,
        } => {
            if measure_nfr_test_3 {
                coverage_matrix_nfr_test_3::run(&config, spirit.as_deref(), dry_run, json)
            } else {
                coverage_matrix::run(&config, &phase_config, &manifest, &gate_registry, json)
            }
        }
        Commands::CorpusStaleness {
            config,
            manifest,
            warn_window_days,
            json,
        } => corpus_staleness::run(&config, &manifest, warn_window_days, json),
        Commands::Calibrate {
            corpus,
            n,
            p,
            manifest,
            corpora_dir,
            synthetic_pass_rate,
            json,
        } => calibrate::run(
            &corpus,
            n,
            p,
            &manifest,
            &corpora_dir,
            synthetic_pass_rate,
            json,
        ),
        Commands::RebaselineCheck {
            manifest,
            corpora_dir,
            judge_config,
            threshold,
            out,
            json,
        } => rebaseline_check::run(
            &manifest,
            &corpora_dir,
            &judge_config,
            threshold,
            out.as_deref(),
            json,
        ),
        Commands::ExampleSpiritRegen { check, json } => {
            eprintln!(
                "WARN: example-spirit-regen is deprecated; use templates-regen --lang rust instead"
            );
            let workspace_root = std::env::current_dir().expect("failed to get current dir");
            templates_regen::run(
                &workspace_root,
                Some(templates_regen::Language::Rust),
                check,
                json,
            )
        }
        Commands::TemplatesRegen { lang, check, json } => {
            let workspace_root = std::env::current_dir().expect("failed to get current dir");
            let lang = match lang.as_deref().map(|s| s.parse()).transpose() {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("{}", e);
                    std::process::exit(1);
                }
            };
            templates_regen::run(&workspace_root, lang, check, json)
        }
        Commands::CheckA2aSenderCompleteness {
            workspace_root,
            json,
        } => check_a2a_sender_completeness::run(&workspace_root, json),
        Commands::CheckWorkspaceCount {
            cargo_toml,
            kernel_design,
            json,
        } => check_workspace_count::run(&cargo_toml, &kernel_design, json),
        Commands::GenTerminationCorpus { out_dir } => gen_termination_corpus::run(&out_dir),
        Commands::GenIsolationCorpus { out_dir } => gen_isolation_corpus::run(&out_dir),
        Commands::CheckMockNotInRelease {
            binary,
            build_first,
            json,
        } => check_mock_not_in_release::run(
            &binary.unwrap_or_else(|| default_binary("release")),
            build_first,
            json,
        ),
        Commands::CheckTicketTree { json } => {
            let workspace_root = std::env::current_dir().expect("failed to get current dir");
            check_ticket_tree::run(&workspace_root, json)
        }
        Commands::CheckFailureModes { json } => {
            let workspace_root = std::env::current_dir().expect("failed to get current dir");
            check_failure_modes::run(&workspace_root, json)
        }
        Commands::CheckOutboundSites { json } => {
            let workspace_root = std::env::current_dir().expect("failed to get current dir");
            check_outbound_sites::run(&workspace_root, json)
        }
        Commands::CheckFixtureFrozen { json, print_digest } => {
            let workspace_root = std::env::current_dir().expect("failed to get current dir");
            check_fixture_frozen::run(&workspace_root, json, print_digest.as_deref())
        }
        Commands::CheckLogOpeners { json } => {
            let workspace_root = std::env::current_dir().expect("failed to get current dir");
            check_log_openers::run(&workspace_root, json)
        }
        Commands::CheckTrace {
            json,
            traces,
            with_store_run,
        } => {
            let workspace_root = std::env::current_dir().expect("failed to get current dir");
            check_trace::run(&workspace_root, json, &traces, with_store_run)
        }
        Commands::CheckVerifierIndependence { json } => {
            let workspace_root = std::env::current_dir().expect("failed to get current dir");
            check_verifier_independence::run(&workspace_root, json)
        }
        Commands::CheckPubFieldConstructors { json } => check_pub_field_constructors::run(json),
        Commands::CheckCompositionRootCompleteness {
            api_rs,
            main_rs,
            whitelist,
            json,
        } => check_composition_root_completeness::run(&api_rs, &main_rs, &whitelist, json),
        Commands::CheckMultiProviderDrift {
            report,
            threshold,
            strict,
            json,
        } => {
            let exit_code =
                check_multi_provider_drift::run(Path::new(&report), threshold, strict, json);
            if exit_code != 0 {
                process::exit(exit_code);
            }
            Ok(())
        }
        Commands::CheckSerdeErrorHandling {
            path,
            allowlist,
            json,
        } => check_serde_error_handling::run(&path, &allowlist, json),
        Commands::CheckManifestSchemaVersion { json } => check_manifest_schema_version::run(json),
        Commands::CheckSkillSchema { json } => check_skill_schema::run(json),
        Commands::CheckJ1LoopbackDelegation { json } => check_j1_loopback_delegation::run(json),
        Commands::CheckJ1TwoHostSignedRun { json } => check_j1_two_host_signed_run::run(json),
        Commands::CheckKernelBaseline { json, emit_pin } => {
            check_kernel_baseline::run(json, emit_pin)
        }
        Commands::CheckDependencyClosure { json } => check_dependency_closure::run(json),
        Commands::CheckHostSurface { json } => check_host_surface::run(json),
        Commands::CheckRtoGate { evidence, json } => check_rto_gate::run(&evidence, json),
        Commands::RtoDrill {
            source,
            backup,
            frames,
            rto_threshold_secs,
            evidence_output,
            json,
        } => check_rto::run(
            source.as_deref(),
            backup.as_deref(),
            frames,
            rto_threshold_secs,
            evidence_output.as_deref(),
            json,
        ),
        Commands::CheckModelCurrency { json } => check_model_currency::run(json),
        Commands::CheckTestCost {
            json,
            expensive_filter,
        } => check_test_cost::run(json, expensive_filter),
        Commands::CheckTestBudget { junit, json } => check_test_budget::run(&junit, json),
        Commands::BuildTestFixtures {
            release,
            only,
            json,
        } => build_test_fixtures::run(release, &only, json),
        Commands::StabilityMatrix { check, json } => {
            let workspace_root = std::env::current_dir().expect("failed to get current dir");
            stability_matrix::run(&workspace_root, check, json)
        }
        Commands::CheckBreakingMd { json } => check_breaking_md::run(json),
        Commands::NfrOnb1Gate { check, json } => {
            let workspace_root = std::env::current_dir().expect("failed to get current dir");
            nfr_onb_1_gate::run(&workspace_root, check, json)
        }
        Commands::CassetteAgeGate {
            cassette_dir,
            stamp_dir,
            json,
        } => cassette_age_gate::run(&cassette_dir, json, stamp_dir.as_deref()),
        Commands::EvalReport(args) => eval_report::run(args),
        Commands::DsaScore(args) => dsa_score::run(&args),
        Commands::CheckEnvContract { maos_bin_dir, json } => {
            check_env_contract::run(&maos_bin_dir, json)
        }
        Commands::ErrorCatalogCheck { catalog, json } => check_error_catalog::run(&catalog, json),
        Commands::ErrorCatalogGenerate { catalog, output } => {
            check_error_catalog::run_generate(&catalog, &output)
        }
        Commands::CheckAbiRatification {
            manifest,
            baseline,
            transparency_log,
            json,
        } => check_abi_ratification::run(&manifest, &baseline, &transparency_log, json),
        Commands::BypassScan { json } => bypass_scan::run(json),
        Commands::ReleaseVerify {
            sign,
            verify,
            sha256sums,
            sig,
            output,
            key_env,
            key_file,
            artifacts_dir,
            json,
        } => release_verify::run(
            sign,
            verify,
            sha256sums.as_deref(),
            sig.as_deref(),
            output.as_deref(),
            key_env.as_deref(),
            key_file.as_deref(),
            artifacts_dir.as_deref(),
            json,
        ),
        Commands::ReleaseDryRun {
            manifest_only,
            dist_dir,
            targets,
            json,
            evidence,
            evidence_phase,
            release_name,
            okr_report,
        } => {
            let phase = match (evidence, evidence_phase.as_deref()) {
                (true, _) => Some(release_dry_run::EvidencePhase::Rehearsal),
                (false, Some("binaries")) => Some(release_dry_run::EvidencePhase::Binaries),
                (false, Some(_)) => Some(release_dry_run::EvidencePhase::Packages),
                (false, None) => None,
            };
            release_dry_run::run(
                manifest_only,
                &dist_dir,
                &targets,
                json,
                phase.map(|phase| release_dry_run::Evidence {
                    phase,
                    release_name: release_name.as_str(),
                    okr_report: okr_report.as_deref(),
                }),
            )
        }
        Commands::RenderPackages {
            dist_dir,
            output,
            maosctl,
            base_url,
        } => render_packages::run(&dist_dir, &output, &maosctl, base_url.as_deref()),
        Commands::CheckRcReadiness { tag, json } => {
            let workspace_root = std::env::current_dir().expect("failed to get current dir");
            check_rc_readiness::run(&workspace_root, tag.as_deref(), json)
        }
        Commands::CheckReleasePrecondition {
            kind,
            check_runs,
            fuzz_ledger,
            perf_verdicts,
            perf_absent_ok,
            json,
        } => check_release_precondition::run(
            &kind,
            check_runs.as_deref(),
            fuzz_ledger.as_deref(),
            perf_verdicts.as_deref(),
            perf_absent_ok,
            json,
        ),
        Commands::CheckPerfVerdict {
            sha,
            ledger,
            stale_check,
            now,
            json,
        } => check_perf_verdict::run(
            sha.as_deref(),
            ledger.as_deref(),
            stale_check,
            now.as_deref(),
            json,
        ),
        Commands::CheckPerfRunnerPolicy { json } => check_perf_runner_policy::run(json),
        Commands::CheckPerfCounts { dir, json } => check_perf_counts::run(&dir, json),
        Commands::PerfCalibrate {
            sha,
            fingerprint,
            reference,
        } => perf_ledger::calibrate(&sha, &fingerprint, reference.as_deref()),
        Commands::PerfLedgerAppend {
            ledger,
            logs,
            calibration,
            sha,
            branch,
            fingerprint,
            rebaseline,
        } => match (rebaseline, logs, calibration) {
            (Some(request), _, _) => {
                perf_ledger::rebaseline(&ledger, &request, &sha, &branch, &fingerprint)
            }
            (None, Some(logs), Some(calibration)) => {
                perf_ledger::append(&ledger, &logs, &calibration, &sha, &branch, &fingerprint)
            }
            _ => Err("append requires logs and calibration, or a rebaseline request".into()),
        },
        Commands::CheckAirGap {
            binary,
            build_first,
            dirty_fixture,
            json,
        } => check_air_gap::run(
            &binary.unwrap_or_else(|| default_binary("debug")),
            build_first,
            dirty_fixture.as_deref(),
            json,
        ),
        Commands::GenAbiDocs { out_dir, check } => gen_abi_docs::run(Some(&out_dir), check),
        Commands::CheckShipGateCompleteness { json } => check_ship_gate_completeness::run(json),
        Commands::CheckPentestGate { json } => check_pentest_gate::run(json),
        Commands::CheckCoverageMatrixCompleteness { json } => {
            check_coverage_matrix_completeness::run(json)
        }
        Commands::CheckThirdPartyTrial { json, ship_phase } => {
            check_third_party_trial::run(json, &ship_phase)
        }
        Commands::CheckWasmFormEquiv { json } => check_wasm_form_equiv::run(json),
        Commands::CheckEquivFixtureProvenance { json } => check_equiv_fixture_provenance::run(json),
        Commands::CheckRedTeamGate { json } => check_red_team_gate::run(json),
        Commands::CheckExportControl { json } => check_export_control::run(json),
        Commands::CheckFuzzTargets { json } => check_fuzz_targets::run(json),
        Commands::CheckFuzzFloor { json } => check_fuzz_floor::run(json),
        Commands::CheckMigrationMerkle { json } => check_migration_merkle::run(json),
        Commands::CheckFfJ6 { json } => check_ff_j6::run(json),
        Commands::CheckSkillConformance { json } => check_skill_conformance::run(json),
        Commands::CheckCrossRegionConsensus { json } => check_cross_region_consensus::run(json),
        Commands::CheckMultiRegionSlo { json } => check_multi_region_slo::run(json),
        Commands::CheckRotationRealTiming { json } => check_rotation_real_timing::run(json),
        Commands::CheckCertRotationTrigger { json } => check_cert_rotation_trigger::run(json),
        Commands::CheckScaleChurn { json } => check_scale_churn::run(json),
        Commands::CheckCohortMesh { json } => check_cohort_mesh::run(json),
        Commands::CheckMultiTenantLoom { json } => check_multi_tenant_loom::run(json),
        Commands::CheckRezaProductionPath { json } => check_reza_production_path::run(json),
        Commands::CheckLoomSubstrateDrift { json } => check_loom_substrate_drift::run(json),
        Commands::CheckEnterprisePdp { json } => check_enterprise_pdp::run(json),
        Commands::CheckEnterpriseIdentity { json } => check_enterprise_identity::run(json),
        Commands::CheckVettingAttestation { json } => check_vetting_attestation::run(json),
        Commands::CheckFkcs { json } => check_fkcs::run(json),
        Commands::CheckTrialAttestation { json } => check_trial_attestation::run(json),
        Commands::CheckEscapeDetector { json } => check_escape_detector::run(json),
        Commands::DemoJ1 {
            live_codex,
            codex_topology,
            keep_home,
            skip_build,
            skip_gate,
        } => demo_j1::run(live_codex, codex_topology, keep_home, skip_build, skip_gate),
        Commands::DemoReza {
            provision,
            skip_gates,
            journey_only,
        } => demo_reza::run(provision, skip_gates, journey_only),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        process::exit(1);
    }
}
