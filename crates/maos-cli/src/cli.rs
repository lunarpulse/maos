//! Top-level command tree for `maosctl`.
//!
//! Per Story 1a.4 epic AC1: six v0.1 verbs (`install`, `start`, `stop`,
//! `unload`, `run`, `audit`) declared as subcommands. Every subcommand
//! body at v0.1-α emits a deterministic "not-yet-implemented" diagnostic
//! and exits with code 2 — the real bodies land at the cited stories.

use clap::Parser;

#[derive(Parser, Debug)]
#[command(
    name = "maosctl",
    version,
    about = "MAOS operator control plane CLI (v0.1-α scaffold)",
    long_about = None,
)]
pub struct Cli {
    /// Suppress all ANSI color sequences (per NFR-Ops-5).
    /// Also honored via NO_COLOR and TERM=dumb environment variables.
    #[arg(long, global = true)]
    pub plain: bool,

    /// Telemetry opt-in flag (per FR7). Default: `off` at v0.1-α
    /// (FR7 declares opt-in default; the actual telemetry surface
    /// lands at v0.5).
    #[arg(long, value_enum, default_value_t = TelemetryMode::Off, global = true)]
    pub telemetry: TelemetryMode,

    #[command(subcommand)]
    pub command: Subcommand,
}

#[derive(clap::ValueEnum, Clone, Debug, PartialEq, Eq)]
pub enum TelemetryMode {
    On,
    Off,
}

#[derive(clap::Subcommand, Debug)]
pub enum Subcommand {
    /// Install a Spirit or verify a release artifact (Story 1b.5b, Story 9.4).
    /// Supports legacy spirit install, local release verification (`--from-local`),
    /// and remote fetch stub (source = release tag like "v0.5.0").
    Install(InstallArgs),
    /// Load a Spirit into the running daemon from a manifest (Story 16-6,
    /// FR9 `load`). Admits it through the same gates `maos run` applies and
    /// leaves it in `Loaded` — `maosctl start <id>` runs it, `maosctl unload
    /// <id>` removes it.
    Load(LoadArgs),
    /// Start a Spirit — writes one `LifecycleEvent::Start` Lifecycle Journal
    /// entry and exits (v0.1-β, Story 1b.5c). Supervised lifecycle with
    /// process spawn + mailbox lands at Epic 5 (Story 5.1).
    Start(StartArgs),
    /// Stop a Spirit — writes one `LifecycleEvent::Halt` Lifecycle Journal
    /// entry and exits (v0.1-β, Story 1b.5c). The supervisor that consumes
    /// the journal to actually signal a running Spirit ships at Epic 5
    /// (Story 5.1).
    Stop(StopArgs),
    /// Unload a Spirit — writes one `LifecycleEvent::Unload` Lifecycle
    /// Journal entry and exits (v0.1-β, Story 1b.5c). Graceful shutdown
    /// with mailbox drain lands at Epic 5 (Story 5.1).
    Unload(UnloadArgs),
    /// Uninstall a Spirit: erase its principal data and intent-lineage bodies,
    /// remove an installed package only on an Erased terminal, and emit a
    /// signed, per-store proof naming retained state and pending-kernel gaps.
    /// If boot refused the package, stop the root first to run offline.
    Uninstall(UninstallArgs),
    /// Run a one-shot Spirit invocation (Story 1b.5a / 1b.5b).
    Run(RunArgs),
    /// Audit-trail subcommands. `query` is the FR4 mechanical-verification surface
    /// (Story 1b.5b); FR42–44 sealed-export lands at v1.0 (Story 9.1).
    Audit(AuditArgs),
    /// Shift the runtime posture of a Spirit (Story 3.2).
    Posture(PostureArgs),
    /// Inspect or resolve a Spirit halt (Story 3.3).
    ///
    /// At v0.3-β `list` reads the Transparency Log for recent halts;
    /// `resolve` writes the director's resolution to the Approval Decision
    /// Log via `journal_halt_resolution`. The live pending-halt set + halt
    /// receipt lands at Story 4.1's `invoke_halt` mechanism.
    Halt(HaltArgs),
    /// Inspect, enqueue or recall Orchestrator instructions over the
    /// operator door (Stories 3.4, 16-1, 19-2).
    ///
    /// `queue` adds an instruction to the Spirit's in-memory buffer (a daemon
    /// restart loses it). In a `maos run … --epic` run the root consumes ONE
    /// instruction per safe point — after a section's Worker completes and
    /// before the next section's first `task.assign`, appended to that
    /// section's goal; a running Worker is never preempted. Outside `--epic`
    /// runs nothing consumes it. `recall` takes back every pending
    /// instruction; `status` reads the pending count.
    Orchestrator(OrchestratorArgs),
    /// Pause a Spirit (FR51 a). After the control block moves to Paused and
    /// before its `on_pause` hook runs, the capability fence refuses every
    /// further token mint and verify for that Spirit, and the response of an
    /// inference or MCP call still on the wire (`"fenced": true`). A
    /// supervised Worker's container is frozen first (`"frozen": true`); if
    /// it cannot be frozen the pause is refused (409) and nothing changes. A
    /// paused `orchestrator` holds `--epic` dispatch before the next section.
    /// Limits: computation already running inside an in-process hook is not
    /// interrupted, and a remote effect already executed is not undone.
    Pause(PauseArgs),
    /// Resume a paused Spirit: lifts the capability fence, thaws a frozen
    /// Worker from where it stopped, and re-enqueues its Orchestrator buffer
    /// in order (FR51 b/c).
    Resume(ResumeArgs),
    /// Release a quarantined Spirit (FR13): clears its capability, sender and Worker egress fences
    /// and its durable hold. Refused while an applied CRL still matches it (forget the CRL
    /// first). A director pause is not lifted. Door-only; Spirits cannot call it.
    QuarantineRelease(QuarantineReleaseArgs),
    /// Revoke a capability token (FR51 d): its next mint or verify fails, the
    /// response of an inference or MCP call made with it that is still on the
    /// wire is refused, and a Worker spawned under it is stopped
    /// (`"worker_stopped"`). A remote effect already executed stays journaled
    /// and is not undone. Journaled to the Approval Decision Log with director
    /// identity (FR42).
    RevokeToken(RevokeTokenArgs),
    /// Story 24.3 (FR72) — approve a pending capability approval: the Spirit MAY RETRY its
    /// request, once, inside the approval window. It performs nothing on the Spirit's behalf and
    /// mints nothing. Needs a verified human identity (SSO); a shared bearer is refused. The
    /// decider is always the authenticated operator, never a flag.
    Approve(ApprovalDecisionArgs),
    /// Story 24.2 (FR71) — the needs-you inbox: every pending decision you may take, with its
    /// producer selector and decision verb (halt, skill, a2a re-pin, approval, budget). Read-only.
    /// With `--watch`, repeats the same authenticated read one second after each completed
    /// attempt until interrupted or refused. Exit 75: a source was unavailable (rows from the
    /// others are shown).
    Inbox(InboxArgs),
    /// Story 24.6 (FR73) — budgets: raise a Spirit's limit for the window of a pending budget
    /// halt. Needs a verified human identity (SSO); a shared bearer is refused.
    Budget(BudgetArgs),
    /// Story 24.3 (FR72) — deny a pending capability approval; nothing is granted and the
    /// Spirit's retry stays refused until the window ends.
    Deny(ApprovalDecisionArgs),
    /// Spirit lifecycle operations (upgrade, hot-swap precheck, etc.).
    /// Story 5.2 ships `hot-swap-precheck`; Story 5.4 ships `upgrade`.
    Spirit(SpiritArgs),
    /// Revocation management — import signed CRLs, list applied CRLs (Story 5.4).
    Revocations(RevocationsArgs),
    /// Story 7.2 (FR60) — import a signed Spirit bundle from offline media
    /// (air-gapped operator path). Verifies the Ed25519 signing chain and
    /// admits the Spirit through the same Story 5.5d admission code path
    /// network installs use.
    Import(ImportArgs),
    /// Story 7.4 (FR39) — the skill ecosystem operator surface. `list`
    /// discovers `maos.skill.v1` skills on the conventional search path and
    /// shows their admission state; `approve`/`reject` give the pending
    /// operator-admission queue its exit (no skill activates without `approve`).
    Skills(SkillsArgs),
    /// GDPR Article 17 — forget a principal and emit a receipt.
    Forget(ForgetArgs),
    /// Operate the Host-global GDPR legal-hold registry (Story 13.5b).
    LegalHold(LegalHoldArgs),
    /// Story 9.3b — governance operations on the schema-lifecycle registry.
    Governance(GovernanceArgs),
    /// Story 9.4 AC-3 — Transparency Log backup/DR (region-scoped).
    Backup(BackupArgs),
    /// Story 10.4a AC2 (NFR-Ops-10) — migrate a frozen SQLite Transparency Log
    /// to Postgres with triple-oracle verification (Merkle root, payload
    /// oracle, row count). The source MUST be quiesced (no active writers)
    /// before invoking — the migration engine does not take a write lock.
    Migrate(MigrateArgs),
    /// Print the release-verification public key embedded in this binary.
    ReleasePubkey,
    /// `j1-crosshost-2e` AC2 (F1) — cohort-manifest operator surface.
    ///
    /// `sign` is the ONLY thing in the workspace that can produce a signed
    /// cohort manifest. Before it existed, `CohortManifest::signed_with` had
    /// zero non-test callers, so the cohort daemon — which refuses to boot
    /// without a manifest verified against its pinned authority keys — could
    /// never be started by an operator. Host B of a two-host run was
    /// unreachable by construction.
    Cohort(CohortArgs),
    /// Story 19-7 (AC3) — A2A trust operations on this host's daemon door.
    A2a(A2aArgs),
    /// Story 22-1/22-5 — the agents the running Host holds: one tab-separated line per Spirit
    /// (`id pid state form originator task age spend`, `-` when empty; `GET /v1/agents`).
    /// `agents show <id>` prints one Spirit's session.
    Agents(AgentsArgs),
    /// Story 22-2 — one health line for a supervisor or probe: exit 0 when the daemon answers
    /// and its audit store takes a write lock, 74 when it answers and the store does not,
    /// 69 when it is unreachable, 78 when the home is not initialised (`GET /v1/daemon`).
    Status,
    /// Story 22-4 — hand a running installed Spirit a task through the door and print its task
    /// id (`--wait` prints the finished `task show` object instead). `--key` makes a retry
    /// return the same task.
    Ask(AskArgs),
    /// Story 22-4 — read directed tasks (`task show <id>`).
    Task(TaskArgs),
}

/// Story 10.4a — `maosctl migrate sqlite-to-postgres`.
#[derive(clap::Args, Debug)]
pub struct MigrateArgs {
    #[command(subcommand)]
    pub op: MigrateOp,
}

#[derive(clap::Subcommand, Debug)]
pub enum MigrateOp {
    /// Migrate a frozen SQLite Transparency Log to Postgres.
    SqliteToPostgres {
        /// Path to the source SQLite TL database (must be quiesced — no active writers).
        #[arg(long)]
        from: String,
        /// Target Postgres connection string (libpq format):
        /// `postgresql://user:pass@host:5432/dbname`
        #[arg(long)]
        to: String,
        /// Optional: rollback on verification failure (default: true).
        /// When true, if any of the three oracles fail, the Postgres target
        /// table is dropped and the command exits non-zero.
        #[arg(long, default_value_t = true)]
        rollback_on_failure: bool,
    },
}

/// `j1-crosshost-2e` AC2 — `maosctl cohort sign`.
#[derive(clap::Args, Debug)]
pub struct CohortArgs {
    #[command(subcommand)]
    pub op: CohortOp,
}

#[derive(clap::Subcommand, Debug)]
pub enum CohortOp {
    /// Sign a cohort manifest with an authority key so a cohort daemon will boot.
    ///
    /// The manifest body is canonicalized by `CohortManifest::to_canonical_bytes`
    /// — a per-schema domain tag, big-endian scalars, length-prefixed fields,
    /// lowercased-and-sorted authority keys, declaration-order members, sorted
    /// teams and cross-team grants, plus an additive V4 tail. That canonical form
    /// has exactly ONE implementation and this subcommand uses it, deliberately:
    /// a second (e.g. out-of-process) signer would have to stay byte-symmetric
    /// with it across four schema versions, which is the defect class that made
    /// `tools/verify-audit-bundle/verify.py` reject every non-ASCII bundle for
    /// months over one missing keyword argument.
    Sign {
        /// Path to the unsigned (or re-signed) cohort manifest TOML.
        #[arg(long)]
        manifest: std::path::PathBuf,

        /// Path to the 32-byte Ed25519 authority seed.
        ///
        /// REQUIRED, with no environment fallback and no default. A cohort
        /// authority root is NOT an audit root: silently reaching for
        /// `MAOS_AUDIT_KEY` here would weld the two trust roots together, which
        /// is precisely the collapse `reconcile_two_host_bundles` refuses when it
        /// sees one key attesting both halves of a two-host run.
        #[arg(long)]
        authority_key: std::path::PathBuf,

        /// Write the signed manifest here. Omitted ⇒ TOML on stdout.
        #[arg(long)]
        output: Option<std::path::PathBuf>,
    },
}

/// Story 19-7 (D-19-7-01 A) — `maosctl a2a <op>`.
#[derive(clap::Args, Debug)]
pub struct A2aArgs {
    #[command(subcommand)]
    pub op: A2aOp,
}

#[derive(clap::Subcommand, Debug)]
pub enum A2aOp {
    /// Consent to (or refuse) re-pinning a peer whose restart this host's
    /// receiver detected (NFR-Rel-6). Served only by the cohort A2A daemon's
    /// door (`MAOS_ONE_SHOT=cohort-a2a-daemon`), which holds the pin store.
    Repin(RepinArgs),
}

#[derive(clap::Args, Debug)]
pub struct RepinArgs {
    #[command(subcommand)]
    pub op: RepinOp,
}

#[derive(clap::Subcommand, Debug)]
pub enum RepinOp {
    /// List the pending restart detections (`GET /v1/a2a/repins`).
    List,
    /// Re-pin the peer at its observed boot nonce (`POST /v1/a2a/repins/<peer>`).
    Approve(RepinDecisionArgs),
    /// Refuse the re-pin; the peer's pin stays invalidated.
    Reject(RepinDecisionArgs),
}

/// D-19-7-02/03 A — the bearer holder decides; the nonce is an echo that
/// must equal the pending observed nonce or the door answers 409.
#[derive(clap::Args, Debug)]
pub struct RepinDecisionArgs {
    /// Peer id whose restart was detected (e.g. `founder-loop-host`).
    pub peer: String,
    /// The peer's new boot nonce, decimal, as the sender published it.
    #[arg(long, value_name = "DECIMAL")]
    pub boot_nonce: u64,
    /// Operator identity recorded in the Approval Decision Log.
    /// Defaults to `$USER`, then `operator`.
    #[arg(long, value_name = "ACTOR")]
    pub actor: Option<String>,
}

/// Story 9.4 — `maosctl backup <create|verify|restore>`.
#[derive(clap::Args, Debug)]
pub struct BackupArgs {
    #[command(subcommand)]
    pub op: BackupOp,
}

#[derive(clap::Subcommand, Debug)]
pub enum BackupOp {
    /// Create a WAL-checkpoint-consistent backup of the Transparency Log.
    Create {
        /// Destination path for the backup file.
        #[arg(long)]
        dest: String,
    },
    /// Verify backup integrity via Merkle root cross-check.
    Verify {
        /// Path to the backup file.
        #[arg(long)]
        backup: String,
    },
    /// Restore from backup to a target path.
    Restore {
        /// Path to the backup file.
        #[arg(long)]
        backup: String,
        /// Target path for the restored TL.
        #[arg(long)]
        target: String,
    },
}
#[derive(clap::Args, Debug)]
pub struct GovernanceArgs {
    #[command(subcommand)]
    pub op: GovernanceOp,
}

#[derive(clap::Subcommand, Debug)]
pub enum GovernanceOp {
    /// Admit a schema version into the lifecycle registry.
    ///
    /// Emits a `FrameKind::GovernanceEvent` frame with a `SchemaLifecyclePayload`
    /// and appends the ratified entry to the `schema_lifecycle_registry` table.
    Admit {
        /// Stable schema lineage id, e.g. `compliance.claim.gdpr-erasure`.
        #[arg(long)]
        schema_id: String,
        /// Schema version number.
        #[arg(long)]
        version: u32,
        /// SHA-256 hex of the canonical schema bytes.
        #[arg(long)]
        content_hash: String,
        /// Optional prior version content hash for the chain.
        #[arg(long)]
        supersedes: Option<String>,
        /// ADR reference that ratified this schema version.
        #[arg(long)]
        ratified_by: String,
        /// When the schema takes effect (nanoseconds since Unix epoch).
        #[arg(long)]
        effective_at_ns: u64,
    },
    /// Journal an ABI-extension proposal or a status change (FR62(b), ADR-045
    /// §4) as a `GovernanceEvent` frame; offline, through the one-shot child.
    AbiExtension {
        /// Unique proposal id, e.g. `9.3b-FR62-FR64-kernel-repin`.
        #[arg(long)]
        proposal_id: String,
        /// What ABI surface the proposal covers.
        #[arg(long)]
        summary: String,
        /// Governing ADR reference, e.g. `ADR-045`.
        #[arg(long)]
        adr_ref: String,
        /// `proposed`, `ratified` or `rejected`.
        #[arg(long)]
        status: String,
        /// An abi-diff substring this proposal covers (repeatable).
        #[arg(long)]
        covered_change: Vec<String>,
        /// When the decision takes effect (nanoseconds since Unix epoch).
        #[arg(long)]
        effective_at_ns: u64,
    },
}

/// Story 9.2 — `maosctl forget --principal <id> [--reason <legal-hold>]`.
#[derive(clap::Args, Debug)]
pub struct ForgetArgs {
    /// Principal identifier to erase (e.g. `alice@example.org`).
    #[arg(long, value_name = "PRINCIPAL")]
    pub principal: String,
    /// Optional legal-hold reason, e.g. `legal-hold` or `legal-hold:<case-ref>`.
    #[arg(long, value_name = "REASON")]
    pub reason: Option<String>,
}

#[derive(clap::Args, Debug)]
pub struct LegalHoldArgs {
    #[command(subcommand)]
    pub op: LegalHoldOp,
}

#[derive(clap::Subcommand, Debug)]
pub enum LegalHoldOp {
    /// List every Host-global principal legal hold.
    List,
    /// Release one principal legal hold. Release never auto-erases data.
    Release {
        #[arg(long, value_name = "PRINCIPAL")]
        principal: String,
    },
}

/// Discover, inspect and decide durable skill admission entries.
#[derive(clap::Args, Debug)]
pub struct SkillsArgs {
    #[command(subcommand)]
    pub op: SkillsOp,
}

#[derive(clap::Subcommand, Debug)]
pub enum SkillsOp {
    /// Discover skills on the conventional `[skills.search_path]` roots and
    /// render each with its admission state (all freshly-discovered skills are
    /// `Pending` — discovery never auto-admits).
    List {
        /// Override the search roots (repeatable). Defaults to the three
        /// conventional paths (`~/.maos/skills/`, `_bmad/skills/`,
        /// `/usr/share/maos/skills/`).
        #[arg(long)]
        root: Vec<String>,
    },
    /// Show the complete durable payload by entry id (or an unambiguous skill id).
    Show { skill_id: String },
    /// Operator-admit a pending skill by id (FR39 admission exit).
    Approve {
        /// Entry id, or a skill id when it names exactly one entry.
        skill_id: String,
        /// Operator identity recorded in the audit journal (AC-3 `actor`).
        /// Defaults to `$USER`, then `operator`.
        #[arg(long, value_name = "ACTOR")]
        actor: Option<String>,
    },
    /// Operator-reject a pending skill by id (FR39 admission exit).
    Reject {
        /// Entry id, or a skill id when it names exactly one entry.
        skill_id: String,
        /// Operator identity recorded in the audit journal (AC-3 `actor`).
        /// Defaults to `$USER`, then `operator`.
        #[arg(long, value_name = "ACTOR")]
        actor: Option<String>,
    },
}

#[derive(clap::Args, Debug)]
pub struct InstallArgs {
    /// Spirit registry URI, local path, or release tag (e.g., "v0.5.0").
    /// At v0.5 only the legacy spirit install path uses this argument.
    pub source: Option<String>,

    /// GitHub Releases URL override (default: repo from Cargo.toml metadata).
    /// Remote fetch is deferred to a v1.0/AC-2 follow-up.
    #[arg(long)]
    pub release_url: Option<String>,

    /// Hex-encoded Ed25519 public key for signature verification.
    /// Default: bundled release public key.
    #[arg(long)]
    pub release_pubkey: Option<String>,

    /// Verify an already-downloaded artifact without installing.
    #[arg(long)]
    pub verify_only: bool,

    /// Path to a locally-staged release artifact directory.
    /// Must contain SHA256SUMS, SHA256SUMS.sig, and the binary.
    #[arg(long)]
    pub from_local: Option<String>,

    /// Installation prefix directory. Default: parent of the current executable.
    #[arg(long)]
    pub prefix: Option<std::path::PathBuf>,
}

/// Story 16-6 — `maosctl load <manifest>`.
///
/// A `String`, not a `PathBuf`: `canonical_manifest` takes `&str`, and the
/// path is canonicalised HERE before it crosses the door, because the daemon
/// resolves relative paths in ITS working directory, not the operator's
/// (D-16-1-X).
#[derive(clap::Args, Debug)]
pub struct LoadArgs {
    /// Path to the Spirit manifest TOML.
    pub manifest: String,
}

#[derive(clap::Args, Debug)]
pub struct StartArgs {
    pub spirit: Option<String>,
}

#[derive(clap::Args, Debug)]
pub struct StopArgs {
    pub spirit: Option<String>,
}

#[derive(clap::Args, Debug)]
pub struct UnloadArgs {
    pub spirit: Option<String>,
}

#[derive(clap::Args, Debug)]
pub struct UninstallArgs {
    pub spirit: Option<String>,
}

#[derive(clap::Args, Debug)]
pub struct RunArgs {
    pub spirit: Option<String>,
    pub args: Vec<String>,
}

#[derive(clap::Args, Debug)]
pub struct AuditArgs {
    #[command(subcommand)]
    pub query: Option<AuditQuery>,
}

#[derive(clap::Subcommand, Debug)]
pub enum AuditQuery {
    /// Tail the local Transparency Log (Story 1b.5b).
    ///
    /// Per AC1, `--spirit <name>` filters to one Spirit and projects each row
    /// to the FR4 NDJSON schema (call_id, capability_token, spirit_pid,
    /// boot_nonce, call_type, timestamp_ns). `--format plain` produces
    /// human-readable tabular text. Both formats emit zero ANSI bytes
    /// when `NO_COLOR`, `TERM=dumb`, or `--plain` is set (NFR-Ops-5).
    Query {
        /// Filter by Spirit name. Resolved via TL-scan of lifecycle frames
        /// (Story 9.1, Decision E).
        #[arg(long)]
        spirit: Option<String>,

        /// Output format. `ndjson` (default) emits the FR4 schema, one JSON
        /// object per line. `plain` emits a human-readable tabular form.
        #[arg(long, value_enum, default_value_t = AuditFormat::Ndjson)]
        format: AuditFormat,

        /// FR41 — time range filter. Supports relative ("30d", "7d", "24h", "1h")
        /// from now or absolute nanosecond timestamp.
        #[arg(long)]
        range: Option<String>,

        /// FR41 — filter by frame kind (e.g. "capability.invocation").
        #[arg(long)]
        frame_kind: Option<String>,

        /// FR41 — substring match on intent column (param-bound, SQLi-safe).
        #[arg(long, alias = "intent")]
        intent_contains: Option<String>,

        /// FR41 — hex-encoded capability token for exact-match filter.
        #[arg(long)]
        capability: Option<String>,

        /// FR41 — specific boot_nonce to scope the query.
        #[arg(long)]
        boot: Option<u64>,

        /// FR41 — union all boot incarnations for the resolved spirit.
        #[arg(long)]
        all_boots: bool,

        /// RESERVED — errors with pointer to --intent-contains.
        #[arg(long)]
        tag: Option<String>,
    },
    /// FR44 — sealed export bundle.
    SealedExport {
        /// Filter by Spirit name.
        #[arg(long)]
        spirit: Option<String>,
        /// Time range filter (e.g. "30d", "7d", "1h").
        #[arg(long)]
        range: Option<String>,
        /// Output file path for the signed bundle JSON.
        #[arg(long)]
        output: Option<std::path::PathBuf>,
        /// Explicit path to audit signing key file.
        #[arg(long)]
        audit_key: Option<std::path::PathBuf>,
        /// `j1-crosshost-2c` AC2.1 — stamp this host's discriminator into the
        /// bundle. Additive and covered by the signature. Required to reconcile a
        /// two-host run: without it the two halves are indistinguishable and one
        /// host could produce both.
        #[arg(long)]
        host: Option<String>,
    },
    /// Generate an Ed25519 audit signing key.
    Keygen {
        /// Output file path for the signing key.
        #[arg(long)]
        output: Option<std::path::PathBuf>,
    },
    /// J1 Tier-2 — journal a signed-run **capture doc** as an audit entry so a
    /// subsequent `sealed-export` signature covers it.
    ///
    /// `sealed-export` signs the covered-window audit ROWS (not an arbitrary
    /// file set), so a human-readable capture is only under the signature if it
    /// is first written to the Transparency Log. This records the capture as a
    /// `run.capture` row (kind 31, `HumanAuthored` origin) after validating the
    /// required non-secret fields and refusing any capture that carries a
    /// secret-shaped value. Run this BEFORE `sealed-export --spirit <same>`.
    RecordCapture {
        /// Path to the capture-doc JSON file (non-secret run metadata).
        #[arg(long)]
        capture: std::path::PathBuf,
        /// Spirit the capture attests. Its `(boot_nonce, pid)` stamp the row so
        /// `sealed-export --spirit <same>` includes it. Omit to stamp a
        /// host-level attestation (pid/boot = 0), covered by `--range` export.
        #[arg(long)]
        spirit: Option<String>,
        /// Disambiguate when the spirit name resolves to multiple boots.
        #[arg(long)]
        boot: Option<u64>,
    },
    /// Verify a sealed-export bundle.
    ///
    /// One key source is required: `--pubkey`, `--seed`, or `--trust` alone (the trust file's
    /// eligible manifest pins, each tried). `--pubkey` must already BE the key
    /// that signed: for a region-pinned bundle that is the region-derived key,
    /// not the operator's base audit key. `--seed` takes the base seed and
    /// DERIVES the expected key from the bundle's *claimed* region, which is the
    /// rule a third-party verifier should follow — never trust the
    /// `attester_pubkey` the artifact carries (R-RG1).
    #[command(group(
        clap::ArgGroup::new("verify_key").required(true).multiple(true).args(["pubkey", "seed", "trust"])
    ))]
    VerifyBundle {
        /// Path to bundle JSON file.
        bundle: std::path::PathBuf,
        /// Hex-encoded Ed25519 public key, or path to a .hex file. For a
        /// region-pinned bundle this MUST be the region-derived key.
        #[arg(long, conflicts_with = "seed")]
        pubkey: Option<String>,
        /// Path to the base audit signing key/seed. The verify key is derived
        /// from it and the bundle's claimed region.
        #[arg(long)]
        seed: Option<std::path::PathBuf>,
        /// A `maos.verifier-trust.v1` file, kept outside the bundle's directory. Its
        /// `accept_algorithms` is the list of signature algorithms the verifier accepts; without
        /// it only Ed25519 is accepted. A signature block naming any other algorithm is refused. The key from `--seed`/`--pubkey` must also be pinned in it for use `manifest` and not retired.
        #[arg(long)]
        trust: Option<std::path::PathBuf>,
    },
    /// Story 22-6 — seal the oldest prefix of the Transparency Log into a signed segment now.
    ///
    /// Asks the running Host over the operator door; with no Host running it rotates the
    /// log offline. Seals only rows below every floor (the newest row, open forgets,
    /// outstanding redistills and each tail's cursor), deletes nothing that is not sealed and
    /// verified, and needs the operator audit key. Exit 0 sealed or nothing to seal, 1 refused.
    Rotate,
    /// Story 36.5 — the audit store's size, its oldest retained row, the retention floor and
    /// setting, the latest checkpoint and the retention state with its causes.
    ///
    /// Asks the running Host over the operator door; with no Host it reads the files, read-only.
    /// Prints JSON on standard
    /// output and the causes in words on standard error. `bounded` appears only when nothing
    /// is degraded and everything could be read. Exit 0 `bounded` or `unbounded_unset`, 1 any
    /// degraded state, 2 the log cannot be opened.
    ///
    /// With no Host answering the policy (`audit_keep_days`, the rotation limits) is read from
    /// the Host file given with `--config`, under a set `MAOS_AUDIT_*` variable; without one the
    /// policy is not known and the status says so (`degraded_unreadable`), never `bounded`.
    /// It does not remove anything.
    Status {
        /// The Host file the Host runs with, for the policy when no Host answers.
        #[arg(long)]
        config: Option<std::path::PathBuf>,
    },
    /// Story 36.2-D — sign a checkpoint head over everything leafed, now.
    ///
    /// Runs offline: it takes the cycle lock itself, so with a Host running it answers
    /// `checkpoint_cycle_busy` (a running Host signs on its own interval). The evidence store
    /// must be active (`maos serve` activates it). Prints the size and root of the head. Exit 0
    /// signed or nothing new, 1 refused, 2 input error.
    Checkpoint,
    /// Story 36.3 — export an evidence bundle that a machine that is not this Host can verify.
    ///
    /// A door verb: a running Host forces a checkpoint over every row committed at the start of
    /// the export, writes `<OUT>.partial` (mode 0600), signs the index and publishes by rename
    /// under the erasure lock `tlog.erasure.lock`. With no Host answering, the command takes
    /// `tlog.cycle.lock` itself and does the same offline (it needs the audit key and an active
    /// evidence store). `--out` names a directory, or a file ending in `.tar` or `.tar.gz`; it
    /// must not exist. A tar member holds at most 8 GiB - 1 bytes: a larger bundle is written as a
    /// directory. The bundle holds payloads, salts and the five committed columns of unscrubbed
    /// rows: keep it private. Prints the head size and root and the path. Exit 0 written, 1
    /// refused with a code (`checkpoint_key_unavailable`, `checkpoint_backfill_incomplete`,
    /// `evidence_export_no_head`, `checkpoint_store_unreadable`, `evidence_store_diverged`,
    /// `evidence_export_erasure_open`, `evidence_export_raced_erasure`,
    /// `evidence_export_archive_member_too_large`, `evidence_since_unavailable`), 2 input error.
    ///
    /// `--since <note>` names a signed head an auditor holds from an earlier export. The bundle
    /// then carries `earlier.note` and `consistency.json`, the proof that this bundle's head
    /// extends that head, built from the tree store and the nodes and tiles kept at expiry; the
    /// Host checks the proof against its own roots before it ships it. A note of another origin
    /// or one the Host cannot verify, a head a `resume` abandoned (`abandoned`) and a size no
    /// retained checkpoint holds (`unknown_or_pruned`: pruned by retention, never signed, or above
    /// this bundle's head) are refused with `evidence_since_unavailable` and no bundle. The
    /// auditor checks extension with `verify.py --consistent-with <note>`; a note that only
    /// travels in the bundle counts for nothing. Extension shows that a later head contains an
    /// earlier one and says nothing about the present.
    ExportEvidence {
        /// Where to write the bundle: a new directory, or a new `.tar` / `.tar.gz` file.
        #[arg(long)]
        out: std::path::PathBuf,
        /// An `audit-bundle.v1.json` (from `sealed-export`) to ship as the optional member.
        #[arg(long)]
        audit_bundle: Option<std::path::PathBuf>,
        /// A signed head note the auditor holds from an earlier export (story 36.4).
        #[arg(long)]
        since: Option<std::path::PathBuf>,
    },
    /// Story 36.2-D — resume the signer at a head the database reproduces.
    ///
    /// `--head` is a signed checkpoint note. Its signature must verify under the keys of this Host
    /// (the policy is read from this process's environment: `MAOS_AUDIT_ACCEPT_ALGORITHMS`,
    /// `MAOS_AUDIT_REQUIRED_SIGNATURES`) and the database's tree at its size must have its root.
    /// The signer state is rewritten from that head, the tree store rewinds to it, a signed
    /// resume receipt is stored and every later checkpoint moves to the abandoned set; no proof is
    /// ever issued from an abandoned head (`export-evidence --since` answers `evidence_since_unavailable`,
    /// reason `abandoned`; the signed resume receipt in every later bundle names it). Below the latest signed size the
    /// command refuses with `checkpoint_resume_would_abandon` unless `--abandon-later-heads`
    /// is given. Needs the Host stopped (`checkpoint_cycle_busy` otherwise).
    Resume {
        /// The signed checkpoint note to resume at.
        #[arg(long)]
        head: std::path::PathBuf,
        /// Abandon every checkpoint above the resumed size.
        #[arg(long)]
        abandon_later_heads: bool,
        /// Abandon also a head an outside witness cosigned. That witness never cosigns this origin
        /// again; `new-origin` is the way to be witnessed afterwards.
        #[arg(long)]
        abandon_witnessed: bool,
    },
    /// Story 36.2-D — start a new origin: the only way to a new `log_id`.
    ///
    /// Keeps the old signer state as a marked copy, mints a new `log_id`, rebuilds the tree store
    /// and runs the backfill with a new backfill receipt. Continuity with every earlier head ends:
    /// an auditor holding an earlier head cannot check this log against it. Needs the Host
    /// stopped (`checkpoint_cycle_busy` otherwise).
    NewOrigin,
    /// Story 37.8 — export one logged row as a `.tlog-proof` another tool reads.
    ///
    /// The file holds the row record, its audit path and the newest signed head that covers it, preferring one
    /// a witness cosigned. `verify.py --inclusion-proof` checks it. It is an inclusion proof, not a receipt and
    /// not a claim that the action was authorised. It holds the row's content: keep it private. Exit 0 written,
    /// 1 refused (`evidence_inclusion_unavailable`: unknown row, gap, expired, not covered yet), 2 input error.
    #[command(group(clap::ArgGroup::new("row").required(true).args(["frame_id", "insertion_id"])))]
    InclusionProof {
        /// The frame id, 32 hex characters.
        #[arg(long)]
        frame_id: Option<String>,
        /// Or the insertion id (the row's id in the log).
        #[arg(long)]
        insertion_id: Option<i64>,
        /// Write the proof here instead of standard output. The file must not exist.
        #[arg(long)]
        out: Option<std::path::PathBuf>,
    },
    /// Story 37.5 — outside witnesses by hand, for a Host that cannot reach one: write the request to a file,
    /// post it from another machine, import the answer. Opens no socket.
    Witness {
        #[command(subcommand)]
        op: AuditWitnessOp,
    },
    /// Story 22-6 — verify the segment chain of an audit segment directory.
    ///
    /// Reports a missing, reordered or forked segment, a digest that does not match its file
    /// and, when a key is given, a signature that does not verify. A gap is explained only by
    /// an `audit.segment.expired` row in the Transparency Log (`--log`, default the
    /// `transparency.sqlite` beside the directory). Exit 0 intact with every signature
    /// verified, 1 broken or a signature refused, 2 input error. With no key (`--seed` or
    /// `--pubkey`) the structure is still checked, but the command exits 2 and states that
    /// signatures were not checked: no key, no pass.
    VerifySegments {
        /// The `segments` directory (manifests and segment files).
        dir: std::path::PathBuf,
        /// Transparency Log whose `audit.segment.expired` rows explain expired segments.
        #[arg(long)]
        log: Option<std::path::PathBuf>,
        /// Hex-encoded Ed25519 public key, or path to a .hex file (the signing key).
        #[arg(long, conflicts_with = "seed")]
        pubkey: Option<String>,
        /// Path to the base audit signing key; each manifest's key is derived from its region.
        #[arg(long)]
        seed: Option<std::path::PathBuf>,
        /// A `maos.verifier-trust.v1` file, kept outside the segment directory. Its
        /// `accept_algorithms` is the list of signature algorithms the verifier accepts; without
        /// it only Ed25519 is accepted. The key from `--seed`/`--pubkey` must also be pinned in it for
        /// use `manifest` and not retired.
        #[arg(long)]
        trust: Option<std::path::PathBuf>,
    },
    /// Story 36.2-C — write the verifier trust file (`maos.verifier-trust.v1`) of this Host.
    ///
    /// Pins the evidence key (use `checkpoint` and `receipt`: it signs notes, receipts and the
    /// bundle index) and the base audit key (use `manifest`: it signs segment manifests), under the
    /// origin `maos/tlog/v1/<log id>`. The policy is Ed25519 and one valid signature unless
    /// `--accept-algorithms` / `--required-signatures` or the Host's
    /// `MAOS_AUDIT_ACCEPT_ALGORITHMS` / `MAOS_AUDIT_REQUIRED_SIGNATURES` set another. The key
    /// pair comes from the audit seed (`--seed`, `MAOS_AUDIT_KEY` or the default location), with
    /// the region derivation when the Host has a region (`--region`, else `MAOS_REGION_HOME`).
    /// Prints the path and key id of every pinned key. Exit 0 written, 2 input or key error.
    TrustFile {
        /// The log id: 32 lowercase hex characters.
        #[arg(long)]
        log_id: String,
        /// Path to the audit signing key/seed (default: `MAOS_AUDIT_KEY`, then the default location).
        #[arg(long)]
        seed: Option<std::path::PathBuf>,
        /// The Host's home region tag; the keys are region-derived when it is set.
        #[arg(long)]
        region: Option<String>,
        /// Comma-separated accepted signature algorithms (default Ed25519).
        #[arg(long)]
        accept_algorithms: Option<String>,
        /// Valid signatures a head needs, 1 to 16 (default 1).
        #[arg(long)]
        required_signatures: Option<String>,
        /// Where to write the file (default: standard output).
        #[arg(long)]
        output: Option<std::path::PathBuf>,
    },
    /// `j1-crosshost-2c` AC2.2 — reconcile two independently-signed halves of one
    /// cross-host run and, optionally, emit a signed two-host receipt.
    ///
    /// The halves join on `frame_id`: both Transparency Logs carry the same
    /// sixteen bytes. Each half is verified against the key supplied for THAT
    /// half — never the `attester_pubkey` the artifact carries (R-RG1). Two
    /// halves attested by one root are refused: one seed holder signing both is
    /// exactly the forgery the host field exists to stop.
    ReconcileHosts {
        /// Host A's signed bundle JSON.
        #[arg(long)]
        bundle_a: std::path::PathBuf,
        /// Host A's published key (already region-derived if region-pinned).
        #[arg(long, group = "key_a")]
        pubkey_a: Option<String>,
        /// Host A's base seed; the verify key is derived from A's claimed region.
        #[arg(long, group = "key_a")]
        seed_a: Option<std::path::PathBuf>,
        /// Host B's signed bundle JSON.
        #[arg(long)]
        bundle_b: std::path::PathBuf,
        /// Host B's published key (already region-derived if region-pinned).
        #[arg(long, group = "key_b")]
        pubkey_b: Option<String>,
        /// Host B's base seed; the verify key is derived from B's claimed region.
        #[arg(long, group = "key_b")]
        seed_b: Option<std::path::PathBuf>,
        /// Write the signed two-host receipt here.
        #[arg(long)]
        receipt_out: Option<std::path::PathBuf>,
        /// Operator key that signs the receipt (default: MAOS_AUDIT_KEY precedence).
        #[arg(long)]
        receipt_key: Option<std::path::PathBuf>,
    },
    /// `j1-crosshost-2c` AC4.1 — scan what was **stored**, not what was sent.
    ///
    /// Every redaction call site is pre-write, so a redaction escape could only
    /// ever be caught in the instant it happened. This walks Transparency-Log rows
    /// that are already on disk and reports credential shapes in them.
    ///
    /// Both classes are reported, distinctly: provider prefixes (what
    /// `detect_credential` reports) and long hex runs (what the write-path filter
    /// scrubs *silently*). A correctly-redacted row carries neither, so a hit on
    /// either is an escape. Exit 1 when anything is found.
    ScanCredentials {
        /// Filter by Spirit name.
        #[arg(long)]
        spirit: Option<String>,
        /// Disambiguate when the spirit name resolves to multiple boots
        /// (§A6 review 2026-08-18: the multi-pair refusal named a remedy this
        /// verb could not fulfill).
        #[arg(long)]
        boot: Option<u64>,
        /// Time range filter (e.g. "30d", "7d", "1h").
        #[arg(long)]
        range: Option<String>,
    },
    /// FR42 — subject-access query: retrieve all principal_index rows for a
    /// given principal, enriched with provenance and spirit-name resolution.
    SubjectAccess {
        /// Principal ID to look up (e.g. "user:alice").
        #[arg(long)]
        principal: String,

        /// Output format.
        #[arg(long, value_enum, default_value_t = AuditFormat::Ndjson)]
        format: AuditFormat,
    },
    /// FR43 — posture-delta report: classify composed log entries into
    /// capability changes, sandbox tier changes, and consent ruptures.
    ///
    /// **v0.5 limitation**: the consent dimension surfaces `ConsentRupture`
    /// events only (FrameKind 22). Allowlist configuration changes to
    /// `ConsentAllowlists` are not journaled in the Transparency Log at
    /// v0.5 and are therefore not tracked in this report. This will be
    /// addressed in a future release when consent-policy mutation events
    /// are persisted.
    PostureDelta {
        /// Time range for the report (required). Supports relative notation
        /// like "30d", "7d", "24h", "1h".
        #[arg(long)]
        range: String,

        /// Filter to a specific Spirit.
        #[arg(long)]
        spirit: Option<String>,

        /// Output format.
        #[arg(long, value_enum, default_value_t = AuditFormat::Ndjson)]
        format: AuditFormat,
    },
    /// FR46 — trajectory export: signed trajectory bundle with redaction.
    ///
    /// v1.0 HARD byte-identity over the signed/shape surface.
    /// v1.5 extends to cross-platform/cross-toolchain/cross-schema-revision envelope.
    Export {
        /// Filter by Spirit name.
        #[arg(long)]
        spirit: Option<String>,
        /// Time range filter (e.g. "30d", "7d", "1h").
        #[arg(long)]
        range: Option<String>,
        /// Output file path for the signed trajectory JSON.
        #[arg(long)]
        output: Option<std::path::PathBuf>,
        /// Explicit path to audit signing key file.
        #[arg(long)]
        audit_key: Option<std::path::PathBuf>,
        /// Redaction policy name. Default: "none" (no redaction).
        #[arg(long, default_value = "none")]
        redaction_policy: String,
    },
    /// ADR-028 — replay a sealed-export or trajectory bundle as a
    /// deterministic trace-shape document.
    ///
    /// v1.0 HARD byte-identity: two replays of the same bundle produce
    /// byte-identical output.  v1.5 extends to cross-platform /
    /// cross-toolchain-version / cross-schema-revision envelope.
    ///
    /// Story 36.6 — on an evidence bundle (a directory, `.tar` or `.tar.gz` that holds
    /// `evidence.json` and `evidence.json.sig`) replay first checks the index signature, the
    /// inventory, the checkpoint note and the head root recomputed from the shipped rows, then
    /// checks each entry against its row and the head, and replays an entry only after it
    /// verified. A failed entry stops replay before it. The entries come from the bundle's
    /// `audit-bundle.v1.json`. The per-entry labels (`unverified_tail`, `held_at_backfill`,
    /// `payload_unverifiable`) and the typed codes (`evidence_signature_failed`,
    /// `evidence_root_mismatch`, `evidence_entry_mismatch`, `evidence_row_missing`,
    /// `evidence_checkpoint_missing`, `evidence_index_unreadable`, `evidence_entry_duplicate`,
    /// `evidence_entry_order`) go on stderr, one line per entry with its row index; the trace
    /// shape on stdout or `--output` is unchanged (ADR-028). Missing evidence in an evidence
    /// bundle is never a tail: no flag lets it through. Replay shares the tree and signature code
    /// with the Host and is not the audit: only `tools/verify-evidence/verify.py` is independent.
    ///
    /// Exit: 0 every entry of an evidence bundle verified and replayed (a trajectory bundle also
    /// exits 0, replayed as before with nothing verified, and says so on stderr); 1 a typed failure; 2 cannot read or run
    /// (including an evidence bundle with no `--trust`: signatures were not checked); 3 a JSON
    /// audit bundle (any schema but a trajectory's) refused as legacy; 4 entries beyond the head refused; 5 legacy entries replayed
    /// under `--accept-legacy`; 6 tail entries replayed under `--accept-tail`. Replay's exit 3
    /// means legacy refused: it is not the standalone verifier's exit 3 (a pass on the backfill
    /// attestation).
    Replay {
        /// Path to the bundle: an evidence bundle (directory, .tar, .tar.gz) or a bundle JSON file
        /// (audit-bundle.v1 or trajectory.v1).
        bundle: std::path::PathBuf,
        /// Output file path for the trace-shape JSON.
        #[arg(long)]
        output: Option<std::path::PathBuf>,
        /// The auditor's `maos.verifier-trust.v1` file, delivered outside the bundle (the way
        /// `verify-bundle` takes one). Required for an evidence bundle.
        #[arg(long)]
        trust: Option<std::path::PathBuf>,
        /// Replay entries beyond the signed head (`unverified_tail`); the exit is 6.
        #[arg(long)]
        accept_tail: bool,
        /// Replay the entries of a schema v1 bundle, which has no checkpoint marker; the exit is 5.
        #[arg(long)]
        accept_legacy: bool,
    },
    /// FR64 — cost-reconcile observability report.
    ///
    /// Groups cost-attribution frames by (month × principal × spirit × provider × model)
    /// and computes cost read-time in integer micro-USD. Only `Resolved(single)`
    /// rows are attributed to a principal; `Ambiguous` + `Unattributed` → `host-unallocated`.
    CostReconcile {
        /// Month to reconcile (YYYY-MM format).
        #[arg(long)]
        month: String,

        /// Output format.
        #[arg(long, value_enum, default_value_t = AuditFormat::Ndjson)]
        format: AuditFormat,

        /// Path to the pricing config TOML file.
        #[arg(long, default_value = "xtask/provider-pricing.toml")]
        pricing: String,
    },
}

/// `maosctl audit witness <op>`. The witnesses are the Host's `audit_witnesses`, read from
/// `MAOS_AUDIT_WITNESSES` or the Host file given with `--config`.
#[derive(clap::Subcommand, Debug)]
pub enum AuditWitnessOp {
    /// Write the `add-checkpoint` request body for the newest head, proof included and checked. Post it to
    /// `<submission url>/add-checkpoint` with any HTTP client and keep the answer. Exit 0 written, 1 refused,
    /// 2 input error.
    ExportRequest {
        /// The witness name, as configured.
        #[arg(long)]
        witness: String,
        /// The size the witness holds, when it is not the one it last cosigned (a 409 says it).
        #[arg(long)]
        old: Option<u64>,
        /// Write the request here instead of standard output. The file must not exist.
        #[arg(long)]
        out: Option<std::path::PathBuf>,
        /// The Host file, when `MAOS_AUDIT_WITNESSES` is not set.
        #[arg(long)]
        config: Option<std::path::PathBuf>,
    },
    /// Import the body of a witness's 200 or 409 answer. The line is stored only if it verifies under a
    /// configured key over the stored checkpoint; a refused answer changes nothing. Exit 0 imported, 1 refused
    /// with a `witness_import_*` code, 2 input error.
    #[command(group(clap::ArgGroup::new("answers").required(true).args(["request", "size"])))]
    Import {
        #[arg(long)]
        witness: String,
        /// The body of the answer.
        #[arg(long)]
        response: std::path::PathBuf,
        /// The request file the answer is for.
        #[arg(long)]
        request: Option<std::path::PathBuf>,
        /// Or the size of the checkpoint it is for.
        #[arg(long)]
        size: Option<u64>,
        #[arg(long)]
        config: Option<std::path::PathBuf>,
    },
    /// Each witness's state: `none_configured` for a Host with no witness.
    Status {
        #[arg(long)]
        config: Option<std::path::PathBuf>,
    },
}

/// Output format for `maosctl audit query`.
///
/// Both formats are accessibility-clean: zero ANSI escape bytes when the
/// NFR-Ops-5 cascade (`--plain` / `NO_COLOR=1` / `TERM=dumb`) is engaged.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditFormat {
    /// FR4 NDJSON: one JSON object per line; AC1 mandatory-field schema.
    Ndjson,
    /// Human-readable tabular text; never emits ANSI escapes.
    Plain,
}

#[derive(clap::Args, Debug)]
pub struct PostureArgs {
    /// Spirit ID to shift.
    pub spirit: String,
    /// New runtime posture: cautious | assistive | autonomous-with-halt
    #[arg(long, value_enum)]
    pub shift: PostureChoice,
}

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostureChoice {
    Cautious,
    Assistive,
    #[clap(name = "autonomous-with-halt")]
    AutonomousWithHalt,
}

/// Story 3.3 — halt inspection / resolution.
#[derive(clap::Args, Debug)]
pub struct HaltArgs {
    #[command(subcommand)]
    pub op: HaltOp,
}

#[derive(clap::Subcommand, Debug)]
pub enum HaltOp {
    /// List recent halts from the Transparency Log.
    List {
        /// Filter to halts emitted by a specific Spirit.
        #[arg(long)]
        spirit: Option<String>,
        /// Maximum number of halts to show (default: 20).
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// Resolve a halt by ID with one of three documented kinds.
    Resolve {
        /// Halt id of the halt to resolve, as printed by the `halt_id`
        /// field of `maosctl halt list` (rows whose `record` is
        /// `termination_marker`/`termination_no_pending` carry no raisable
        /// id — resolving them answers `halt_not_pending`).
        halt_id: String,
        /// Spirit owning the halt (required — Story 4.1 will derive
        /// from halt_id, but at 3.3 the operator supplies it).
        #[arg(long)]
        spirit: String,
        /// Resolution kind.
        #[arg(long, value_enum)]
        kind: ResolutionKindChoice,
        /// Required when `--kind provided_context`: the missing context
        /// to append to Spirit working memory.
        #[arg(long, required_if_eq("kind", "provided-context"))]
        text: Option<String>,
        /// Required when `--kind authorized_override`: operator-policy
        /// reference authorizing the override.
        #[arg(long, required_if_eq("kind", "authorized-override"))]
        operator_policy: Option<String>,
    },
}

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolutionKindChoice {
    #[clap(name = "provided-context")]
    ProvidedContext,
    #[clap(name = "accepted-halt")]
    AcceptedHalt,
    #[clap(name = "authorized-override")]
    AuthorizedOverride,
}

/// Story 3.4 — Orchestrator instruction buffer subcommand.
#[derive(clap::Args, Debug)]
pub struct OrchestratorArgs {
    #[command(subcommand)]
    pub op: OrchestratorOp,
}

#[derive(clap::Subcommand, Debug)]
pub enum OrchestratorOp {
    /// Enqueue an instruction onto the per-Spirit Orchestrator buffer
    /// (in memory; consumed one per safe point in `--epic` runs only).
    Queue {
        /// Spirit ID whose buffer to enqueue on (a loaded Spirit; the
        /// `--epic` loop consumes `orchestrator`'s).
        #[arg(long)]
        spirit: String,
        /// Natural-language instruction (free-form at v0.3-β; typed
        /// structuring lands at Story 8.4).
        instruction: String,
    },
    /// Show pending instruction count for a Spirit (read-only).
    Status {
        #[arg(long)]
        spirit: String,
    },
    /// Take back EVERY pending instruction for a Spirit (FR51 c); prints
    /// the recalled set. Nothing recalled reaches a Worker.
    Recall {
        #[arg(long)]
        spirit: String,
    },
}

/// Story 3.4 — pause a Spirit.
#[derive(clap::Args, Debug)]
pub struct PauseArgs {
    /// Spirit ID to pause (any loaded Spirit, a Worker included).
    pub spirit: String,
}

/// Story 22-4 — hand a running installed Spirit a task.
#[derive(clap::Args, Debug)]
pub struct AskArgs {
    /// Spirit ID to direct (an installed component under the daemon's door).
    pub spirit: String,
    /// The task text. Reaches the Spirit raw; the audit trail keeps a redacted copy.
    pub text: String,
    /// Wait for the task to end and print its `task show` object (default 120 s). Exit 0 only
    /// for a completed task, 1 for any other end with the reason, 75 when the wait runs out.
    #[arg(
        long,
        value_name = "SECS",
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "120"
    )]
    pub wait: Option<u64>,
    /// Idempotency key (`[A-Za-z0-9._-]{1,128}`): a retry with the same key returns the same
    /// task instead of a new one.
    #[arg(long, value_name = "KEY")]
    pub key: Option<String>,
    /// Story 23-2 (D-23-2-09 A) — read the asking principal's OIDC assertion (a compact JWT) from
    /// this file and send it in the request body. The value never appears in argv. The Host
    /// verifies it at accept and uses it for the capability mints of this task's turn; without
    /// it the task uses the Host's environment assertion. The file must be a regular file of at
    /// most 16 KiB.
    #[arg(long, value_name = "PATH")]
    pub assertion_file: Option<std::path::PathBuf>,
}

/// Story 22-4 — `maosctl task <op>`.
#[derive(clap::Args, Debug)]
pub struct TaskArgs {
    #[command(subcommand)]
    pub op: TaskOp,
}

#[derive(clap::Subcommand, Debug)]
pub enum TaskOp {
    /// Print one directed task: `{task_id, spirit_id, origin, state, result?, halt?, reason?,
    /// accepted_ns, ended_ns?}`. Reads the daemon's registry, then the audit trail.
    Show {
        /// The task id `maosctl ask` printed.
        id: String,
    },
}

/// Story 22-5 — `maosctl agents [show <id> ...]`.
#[derive(clap::Args, Debug)]
pub struct AgentsArgs {
    #[command(subcommand)]
    pub op: Option<AgentsOp>,
}

#[derive(clap::Subcommand, Debug)]
pub enum AgentsOp {
    /// One Spirit's session for the current boot, oldest first, header fields only (never
    /// payload bytes or halt context). `GET /v1/spirits/{id}/session`.
    Show {
        /// The Spirit id.
        id: String,
        /// Rows to print (newest `N`), 1..=500.
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u16).range(1..=500))]
        limit: u16,
        /// Keep polling for new rows. Exits 0 when the id stops resolving or its boot or pid
        /// changes, 69 when the daemon becomes unreachable.
        #[arg(long)]
        follow: bool,
        /// Poll interval in milliseconds (floor 100).
        #[arg(long, value_name = "MS", default_value_t = 1000)]
        interval: u64,
    },
}

/// Story 3.4 — resume a Spirit.
#[derive(clap::Args, Debug)]
pub struct ResumeArgs {
    /// Spirit ID to resume.
    pub spirit: String,
}

/// FR13 — release a quarantined Spirit.
#[derive(clap::Args, Debug)]
pub struct QuarantineReleaseArgs {
    /// Spirit ID to release.
    pub spirit: String,
}

/// Story 24.2 — `maosctl inbox`.
#[derive(clap::Args, Debug)]
pub struct InboxArgs {
    /// Keep polling: a fresh authenticated snapshot one second after each completed attempt.
    #[arg(long)]
    pub watch: bool,
}

/// Story 24.6 — budget subcommands.
#[derive(clap::Args, Debug)]
pub struct BudgetArgs {
    #[command(subcommand)]
    pub op: BudgetOp,
}

#[derive(clap::Subcommand, Debug)]
pub enum BudgetOp {
    /// Raise the absolute monthly limit for the window of a pending budget halt (no carryover).
    /// The decider is your authenticated identity; the new limit takes effect only after the
    /// approval row is durable.
    Override {
        /// The Spirit under the budget halt.
        spirit: String,
        /// The budget halt id (`bh-…`), as `GET /v1/budgets` lists it.
        #[arg(long, value_name = "ID")]
        halt: String,
        /// The new limit in whole micro-USD; must exceed the current limit.
        #[arg(long, value_name = "MICRO_USD")]
        limit: u64,
        /// The limit version you read; a stale version is refused.
        #[arg(long, value_name = "N")]
        expected_version: u64,
        /// Why (1..=256 printable bytes), recorded with the decision.
        #[arg(long, value_name = "WHY")]
        intent: String,
    },
}

/// Story 24.3 — one decision on a pending approval.
#[derive(clap::Args, Debug)]
pub struct ApprovalDecisionArgs {
    /// The pending approval's opaque id, as `GET /v1/approvals` lists it.
    pub id: String,
    /// Why (1..=256 printable bytes). Recorded with the decision; it is your rationale, not a
    /// statement about what the Spirit meant.
    #[arg(long, value_name = "WHY")]
    pub intent: String,
}

/// Story 3.4 — revoke a capability token.
#[derive(clap::Args, Debug)]
pub struct RevokeTokenArgs {
    /// TokenId as 32-char lowercase hex (the wire format `CapabilityToken::token_id`
    /// renders to via `format!("{:032x}", ...)` — same shape as
    /// `cap_tokens/body.rs` golden tests).
    pub token_id: String,
    // No `--reason`: the door route `POST /v1/tokens/{id}/revoke` carries no
    // body (Story 16-1), and a flag that changed nothing would be a lie.
}

/// Story 5.2 — Spirit lifecycle operations.
#[derive(clap::Args, Debug)]
pub struct SpiritArgs {
    #[command(subcommand)]
    pub op: SpiritOp,
}

/// Spirit subcommands.
#[derive(clap::Subcommand, Debug)]
pub enum SpiritOp {
    /// Install a signature-verified Spirit without a running daemon.
    Install {
        /// Registry name and exact version: <name>@<version>.
        spec: String,
        #[arg(long)]
        registry_uri: String,
        #[arg(long, requires = "vetter_keyring")]
        vetting_attestation: Option<std::path::PathBuf>,
        #[arg(long, requires = "vetting_attestation")]
        vetter_keyring: Option<std::path::PathBuf>,
    },
    /// Run a hot-swap precondition check (ADR-036, REPORTING-ONLY at v0.3-β).
    /// Prints JSON verdict to stdout. Exit 0 = safe; exit 2 = violation.
    HotSwapPrecheck {
        /// Spirit ID to check (e.g. "butler").
        spirit: String,
        /// Predecessor version. Over the Story 16-1 door this is DEAD
        /// WEIGHT: the daemon prechecks the LOADED control block, so the
        /// loaded version is its own fact, not an operator claim. Accepted
        /// for CLI compatibility and refused by the door arm when present.
        #[arg(long)]
        from: Option<String>,
        /// Path to the successor's manifest TOML file.
        #[arg(long)]
        to: String,
        /// Story 13.4 (FR37/ADR-056) — optional path to the target version's
        /// vetting attestation (CBOR). Required for a public-vetted target to
        /// pass the precondition; absent ⇒ the exact-hash flap refuses.
        #[arg(long)]
        attestation: Option<String>,
        /// Story 13.4 — optional path to the operator vetter keyring (CBOR)
        /// used to walk the attestation → enrollment → operator-root chain.
        #[arg(long)]
        keyring: Option<String>,
    },
    /// Upgrade a Spirit to a successor version with a declared policy (Story 5.4, FR49).
    Upgrade {
        /// Spirit ID to upgrade (e.g. "butler").
        spirit: String,
        /// Path to the successor manifest TOML.
        #[arg(long)]
        to: String,
        /// Predecessor version for a persisted multi-hop migration plan.
        #[arg(long)]
        from: Option<String>,
        /// Comma-delimited candidate Spirit manifest paths. Required with
        /// `--plan`; the resolver validates this operator-declared set.
        #[arg(long, value_delimiter = ',')]
        candidates: Vec<String>,
        /// Resolve, validate, hash, and persist a multi-hop migration plan
        /// without starting a swap.
        #[arg(long)]
        plan: bool,
        /// Target version's vetting attestation (CBOR).
        #[arg(long, requires = "keyring")]
        attestation: Option<String>,
        /// Operator vetter-key journal (CBOR).
        #[arg(long, requires = "attestation")]
        keyring: Option<String>,
        /// Upgrade policy. Default: hot-swap.
        #[arg(long, value_enum, default_value_t = UpgradePolicyArg::HotSwap)]
        policy: UpgradePolicyArg,
    },
    /// Inspect a Spirit's sandbox report (Story 5.5a, AC5).
    Inspect {
        /// Spirit ID to inspect (e.g. "butler").
        spirit: String,
        /// Print sandbox isolation details.
        #[arg(long)]
        sandbox: bool,
    },
    /// Story 19-2 (AC4) — answer a running Butler's notification: pick option
    /// `<pick>` (1-based) under `--work-mode`. The daemon records the decision
    /// in the principal it was booted with (`MAOS_BUTLER_PRINCIPAL`; none ⇒
    /// `principal_unbound`, nothing recorded) and runs the option's action.
    Pick {
        /// Spirit ID of the running Butler (e.g. "butler").
        spirit: String,
        /// The option number, 1-based, as the notification lists it.
        #[arg(value_parser = clap::value_parser!(u64).range(1..))]
        pick: u64,
        /// The director's current work mode (non-blank).
        #[arg(long)]
        work_mode: String,
    },
    /// Story 18-2 (D-18-2-04 A) — print a class's signed halt benchmark
    /// sidecar (`maos eval halt`) after verifying its Ed25519 signature
    /// against `MAOS_EVAL_PRODUCER_PUBKEY` (else the dev pubkey). Exit 5 when
    /// no sidecar exists, 1 when it does not verify.
    Benchmark {
        /// Class / Spirit id (e.g. "butler").
        class: String,
        /// Manifest version; defaults to the highest version with a sidecar.
        #[arg(long)]
        version: Option<String>,
    },
}

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpgradePolicyArg {
    HotSwap,
    ColdSwap,
    Migrator,
}

/// Story 7.2 (FR60) — `maosctl import --offline` subcommand args.
#[derive(clap::Args, Debug)]
pub struct ImportArgs {
    /// Path to the `.tar` offline bundle produced by `maos-spirit publish
    /// --offline-bundle` (uncompressed tar; gzip/zstd is v0.7+).
    #[arg(long)]
    pub offline: std::path::PathBuf,

    /// Override the default registry URI. The admission decision targets
    /// local storage regardless; this only customizes where the import is
    /// recorded for downstream tooling.
    #[arg(long)]
    pub registry_uri: Option<String>,

    /// Force the effective trust tier. Requires
    /// `[registry].allow_force_tier_at_import = true` in operator.toml
    /// (default false).
    #[arg(long)]
    pub force_tier: Option<String>,

    /// Public-vetted promotion artifact (canonical CBOR).
    #[arg(long, requires = "vetter_keyring")]
    pub vetting_attestation: Option<std::path::PathBuf>,

    /// Operator vetter-key journal (canonical CBOR).
    #[arg(long, requires = "vetting_attestation")]
    pub vetter_keyring: Option<std::path::PathBuf>,

    /// Verify-only mode: print the would-be admission decision and exit.
    #[arg(long, default_value_t = false)]
    pub dry_run: bool,
}

/// Revocations subcommands.
#[derive(clap::Args, Debug)]
pub struct RevocationsArgs {
    #[command(subcommand)]
    pub op: RevocationsOp,
}

#[derive(clap::Subcommand, Debug)]
pub enum RevocationsOp {
    /// Import a signed CRL from offline media (FR60). Over the Story 16-1
    /// door the CRL's own BYTES travel as the body (D-16-1-X); the daemon
    /// owns re-apply policy, so the old `--force` is gone with the one-shot.
    Import {
        /// Path to the signed CRL JSON file.
        file: std::path::PathBuf,
    },
    /// List already-applied CRLs by id + apply timestamp.
    List,
}
