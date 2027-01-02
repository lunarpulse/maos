pub struct EnvVar {
    pub name: &'static str,
    pub purpose: &'static str,
    pub stability: EnvStability,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvStability {
    HarnessOnly,
    UserFacing,
}

pub const MAOS_ENV_REGISTRY: &[EnvVar] = &[
    EnvVar {
        name: "MAOS_YANK_POLICY",
        purpose: "Registry yank policy: warn (default), quarantine (a durable (spirit_id, version) hold plus a capability/sender/egress fence on every live Spirit of that identity, re-applied at every admission until `maosctl quarantine-release`; fences memory and scalar writes, native IAC sends, distillate writes, Worker egress and event-driven hooks; memory reads and the Spirit's process or container keep running — not isolation), auto-revoke",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_ONE_SHOT",
        purpose: "Legacy one-shot smoke-arm dispatch key",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_JOURNEY_EVIDENCE_OUT",
        purpose: "Read by the `evidence_core_36` journey test only (story 36.3): a directory the test writes the evidence bundle of its real Host run, the trust file and the expected verdict to, so the `evidence-clean-room` CI job can verify them in a `--network=none` container; unset, the test writes nothing outside its temporary directory",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        // `j1-crosshost-2e` AC4 (F7). The delegated goal was a hardcoded constant
        // ("founder-loop: execute the delegated assignment from <host>") with no
        // override, and codex's completion oracle requires EFFECT evidence — an
        // applied `file_change`. A worker told to "execute the delegated
        // assignment" with no assignment writes nothing, so the oracle returned
        // NoEffectEvidence and the run errored AFTER the agent was billed.
        //
        // Read ONLY by the composition root: its presence before any topology
        // entry loads (the loopback refusal), its value at frame construction.
        // It is NEVER read at the spawn site: `j1-crosshost-1a` deleted
        // MAOS_WORKER_TASK because a remote worker cannot inherit local env,
        // so the task must be frame-borne, and check-j1-loopback-delegation
        // reds any such read as a "decorative-frame shortcut".
        //
        // Story 19-1 (D-19-1-02 A): cross-host ONLY. On the loopback arm the
        // goal is `--epic <file>` (one `### Story` section per host-bearing
        // Worker) or, without it, the rehearsal string; a set value there is
        // refused typed, naming `--epic`, rather than silently dropped (F7).
        name: "MAOS_DELEGATED_GOAL",
        purpose: "Operator-supplied goal for the delegated worker task (frame-borne; \
                  REQUIRED on the cross-host arm; on loopback the goal is each `--epic \
                  <file>` section, else the founder-loop rehearsal string, and a set value \
                  is refused naming `--epic`)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        // `j1-crosshost-2e` AC5 (F4). `--once` binds, dials and exits with no
        // pause, and a refused connect returns `Io` immediately, so there is no
        // window in which an operator can transcribe host A's boot nonce into
        // host B's peer pins. Setting this makes host A publish its nonce and
        // then WAIT for this file before dialling. Unset ⇒ no hold at all, so
        // the loopback rehearsal and `demo-j1` are unaffected.
        name: "MAOS_CROSSHOST_PAIRING_READY_FILE",
        purpose: "Path host A waits for before dialling, so an operator can pair \
                  boot nonces; unset disables the hold entirely",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        // Bounded, and it FAILS CLOSED: on timeout host A refuses to dial rather
        // than spending its single non-retryable connect attempt on a host B
        // that is not listening. Story 19-7 (D-19-7-09 A): set ⇒ it also arms the
        // sender's re-pin hold (re-send the same frame on a restart refusal until
        // ACK); unset ⇒ no re-pin hold, the refusal exits at once.
        name: "MAOS_CROSSHOST_PAIRING_TIMEOUT_SECS",
        purpose: "Bound on the cross-host pairing hold in seconds (default 300); \
                  expiry fails the run closed rather than dialling blind. When set, \
                  also bounds the sender's re-pin hold after a restart refusal",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_NOTIFY_DISABLE",
        purpose: "Disable mobile-push notification dispatch",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_REGISTRY_URI",
        purpose: "Spirit registry server URI (stub/http(s)://…)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_OLLAMA_URL",
        purpose: "Ollama inference provider base URL",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_ANTHROPIC_API_KEY",
        purpose: "Anthropic credential; a present non-empty value marks the live provider eligible (15-6 §A6 review)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_OPENAI_API_KEY",
        purpose: "OpenAI credential; a present non-empty value marks the live provider eligible (15-6 §A6 review)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_GEMINI_API_KEY",
        purpose: "Gemini credential; a non-empty value marks the live provider eligible",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_KIMI_API_KEY",
        purpose: "Kimi credential; a non-empty value marks the live provider eligible",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_DEFAULT_PROVIDER",
        purpose: "Router default provider id; empty is unset; an unregistered id refuses boot",
        stability: EnvStability::UserFacing,
    },
    // Story 18-8 AC2 — MCP bearers, read only through the captured env
    // `SecretStore` (`SecretKey::McpBearer`); sent as `Authorization: Bearer`.
    EnvVar {
        name: "MAOS_MCP_CALENDAR_BEARER",
        purpose: "Bearer for the MCP calendar server (secret store; env backend/fallback)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_SLACK_BEARER",
        purpose: "Bearer for the MCP Slack server (secret store; env backend/fallback)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_LINEAR_BEARER",
        purpose: "Bearer for the MCP Linear server (secret store; env backend/fallback)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_FIGMA_BEARER",
        purpose: "Bearer for the MCP Figma server (secret store; env backend/fallback)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_WEB_BEARER",
        purpose: "Bearer for the MCP web-search server (secret store; env backend/fallback)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_ARXIV_BEARER",
        purpose: "Bearer for the MCP arXiv server (secret store; env backend/fallback)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_GITHUB_BEARER",
        purpose: "Bearer for the MCP GitHub server (secret store; env backend/fallback)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_CITATION_GRAPH_BEARER",
        purpose: "Bearer for the MCP citation-graph server (secret store; env backend/fallback)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_CALENDAR_URI",
        purpose: "Butler MCP calendar server URI",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_SLACK_URI",
        purpose: "Butler MCP Slack server URI",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_LINEAR_URI",
        purpose: "Butler MCP Linear server URI",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_FIGMA_URI",
        purpose: "Butler MCP Figma server URI",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_WEB_URI",
        purpose: "Researcher MCP web-search server URI",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_ARXIV_URI",
        purpose: "Researcher MCP arXiv server URI",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_GITHUB_URI",
        purpose: "Researcher MCP GitHub server URI",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_CITATION_GRAPH_URI",
        purpose: "Researcher MCP citation-graph server URI",
        stability: EnvStability::UserFacing,
    },
    // Story 23-1 (D-23-1-10 B) — MCP OAuth client-credentials, four names per server. The
    // issuer's presence switches OAuth on; the secret is read only through the `SecretStore`
    // (`SecretKey::McpClientSecret`); the scope comes from the challenge or the PRM.
    EnvVar {
        name: "MAOS_MCP_CALENDAR_OAUTH_ISSUER",
        purpose: "OAuth issuer pinned for the MCP calendar server; its presence switches OAuth (client-credentials) on for that server",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_CALENDAR_OAUTH_CLIENT_ID",
        purpose: "OAuth client id registered for the MCP calendar server (with its _OAUTH_ISSUER)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_CALENDAR_OAUTH_CLIENT_SECRET",
        purpose: "OAuth client secret for the MCP calendar server (secret store; env backend/fallback)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_CALENDAR_OAUTH_ALLOW_PRIVATE",
        purpose: "true/1 lets the MCP calendar server OAuth endpoints resolve to private or loopback addresses (default: refused)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_CALENDAR_ALLOW_PRIVATE",
        purpose: "true/1 lets the static (non-OAuth) MCP calendar server resolve to private ranges; loopback http literals stay allowed, other plain http, link-local and reserved ranges are always refused (default: refused)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_SLACK_OAUTH_ISSUER",
        purpose: "OAuth issuer pinned for the MCP Slack server; its presence switches OAuth (client-credentials) on for that server",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_SLACK_OAUTH_CLIENT_ID",
        purpose: "OAuth client id registered for the MCP Slack server (with its _OAUTH_ISSUER)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_SLACK_OAUTH_CLIENT_SECRET",
        purpose: "OAuth client secret for the MCP Slack server (secret store; env backend/fallback)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_SLACK_OAUTH_ALLOW_PRIVATE",
        purpose: "true/1 lets the MCP Slack server OAuth endpoints resolve to private or loopback addresses (default: refused)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_SLACK_ALLOW_PRIVATE",
        purpose: "true/1 lets the static (non-OAuth) MCP Slack server resolve to private ranges; loopback http literals stay allowed, other plain http, link-local and reserved ranges are always refused (default: refused)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_LINEAR_OAUTH_ISSUER",
        purpose: "OAuth issuer pinned for the MCP Linear server; its presence switches OAuth (client-credentials) on for that server",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_LINEAR_OAUTH_CLIENT_ID",
        purpose: "OAuth client id registered for the MCP Linear server (with its _OAUTH_ISSUER)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_LINEAR_OAUTH_CLIENT_SECRET",
        purpose: "OAuth client secret for the MCP Linear server (secret store; env backend/fallback)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_LINEAR_OAUTH_ALLOW_PRIVATE",
        purpose: "true/1 lets the MCP Linear server OAuth endpoints resolve to private or loopback addresses (default: refused)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_LINEAR_ALLOW_PRIVATE",
        purpose: "true/1 lets the static (non-OAuth) MCP Linear server resolve to private ranges; loopback http literals stay allowed, other plain http, link-local and reserved ranges are always refused (default: refused)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_FIGMA_OAUTH_ISSUER",
        purpose: "OAuth issuer pinned for the MCP Figma server; its presence switches OAuth (client-credentials) on for that server",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_FIGMA_OAUTH_CLIENT_ID",
        purpose: "OAuth client id registered for the MCP Figma server (with its _OAUTH_ISSUER)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_FIGMA_OAUTH_CLIENT_SECRET",
        purpose: "OAuth client secret for the MCP Figma server (secret store; env backend/fallback)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_FIGMA_OAUTH_ALLOW_PRIVATE",
        purpose: "true/1 lets the MCP Figma server OAuth endpoints resolve to private or loopback addresses (default: refused)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_FIGMA_ALLOW_PRIVATE",
        purpose: "true/1 lets the static (non-OAuth) MCP Figma server resolve to private ranges; loopback http literals stay allowed, other plain http, link-local and reserved ranges are always refused (default: refused)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_WEB_OAUTH_ISSUER",
        purpose: "OAuth issuer pinned for the MCP web-search server; its presence switches OAuth (client-credentials) on for that server",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_WEB_OAUTH_CLIENT_ID",
        purpose: "OAuth client id registered for the MCP web-search server (with its _OAUTH_ISSUER)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_WEB_OAUTH_CLIENT_SECRET",
        purpose: "OAuth client secret for the MCP web-search server (secret store; env backend/fallback)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_WEB_OAUTH_ALLOW_PRIVATE",
        purpose: "true/1 lets the MCP web-search server OAuth endpoints resolve to private or loopback addresses (default: refused)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_ARXIV_OAUTH_ISSUER",
        purpose: "OAuth issuer pinned for the MCP arXiv server; its presence switches OAuth (client-credentials) on for that server",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_ARXIV_OAUTH_CLIENT_ID",
        purpose: "OAuth client id registered for the MCP arXiv server (with its _OAUTH_ISSUER)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_ARXIV_OAUTH_CLIENT_SECRET",
        purpose: "OAuth client secret for the MCP arXiv server (secret store; env backend/fallback)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_ARXIV_OAUTH_ALLOW_PRIVATE",
        purpose: "true/1 lets the MCP arXiv server OAuth endpoints resolve to private or loopback addresses (default: refused)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_GITHUB_OAUTH_ISSUER",
        purpose: "OAuth issuer pinned for the MCP GitHub server; its presence switches OAuth (client-credentials) on for that server",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_GITHUB_OAUTH_CLIENT_ID",
        purpose: "OAuth client id registered for the MCP GitHub server (with its _OAUTH_ISSUER)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_GITHUB_OAUTH_CLIENT_SECRET",
        purpose: "OAuth client secret for the MCP GitHub server (secret store; env backend/fallback)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_GITHUB_OAUTH_ALLOW_PRIVATE",
        purpose: "true/1 lets the MCP GitHub server OAuth endpoints resolve to private or loopback addresses (default: refused)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_CITATION_GRAPH_OAUTH_ISSUER",
        purpose: "OAuth issuer pinned for the MCP citation-graph server; its presence switches OAuth (client-credentials) on for that server",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_CITATION_GRAPH_OAUTH_CLIENT_ID",
        purpose: "OAuth client id registered for the MCP citation-graph server (with its _OAUTH_ISSUER)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_CITATION_GRAPH_OAUTH_CLIENT_SECRET",
        purpose: "OAuth client secret for the MCP citation-graph server (secret store; env backend/fallback)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MCP_CITATION_GRAPH_OAUTH_ALLOW_PRIVATE",
        purpose: "true/1 lets the MCP citation-graph server OAuth endpoints resolve to private or loopback addresses (default: refused)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_TEST_ONLY_STRIP_SCALAR_PORT",
        purpose: "Test-only: strip EpistemicScalarPort to prove boot-loud (never in production)",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_TEST_BOOT_NONCE",
        purpose: "Debug-build-only deterministic process boot nonce for real multi-daemon integration tests",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_TEST_J1_CUT_AFTER_WRITTEN",
        purpose: "Debug-build-only: when exactly `1`, host B prints `j1_test_after_written` with the assignment `frame_id` after the inbound J1 assignment is durably written and before any Worker launch, then parks for a bounded 120 s (a timeout refuses the assignment rather than starting the Worker) so a test can crash the daemon at that point; release builds never read it",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_ARCHIVE_DIR",
        purpose: "Test-only: the FR11 spirit-archive root (default `$XDG_DATA_HOME/maos/spirit-archives`); read by maos-audit's default_archive_dir, so a vector keeps the operator's archive untouched",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_IDLE_FAST",
        purpose: "Test-only idle fast mode: presence (any value, even empty or \"0\") sets a 40 ms consolidation poll and divides idle windows by 100 (hook_pump ConsolidationCadence; the kernel IdleWatchdog reads the same name)",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_SCENE_HOLD_FILE",
        purpose: "Test-only: a Butler scene waits before each day after its first while this file exists, so a process witness can drive the operator door mid-scene (Story 18-4 review ruling D-18-4-R3)",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_TEST_ONLY_HALT_BEFORE_SECTION",
        purpose: "Debug-build-only: before the named 1-based `--epic` section, raise a real pending halt for the Orchestrator's pid so the pre-assign halt check is proven red (Story 19-1 AC4.3(b)); release builds never read it",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_TEST_ONLY_CRASH_SECTION_ONCE",
        purpose: "Debug-build-only: on the first attempt of the named 1-based `--epic` section, the root kills that delegated Worker after launch and exit-observer registration (no planned stop), never at pre-start CID publication, so the kernel handles a real crash and the re-dispatch is proven (Story 19-6 AC3.2); release builds never read it",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_TEST_ONLY_HOLD_SECTION",
        purpose: "Debug-build-only: once the named 1-based `--epic` section's `task.assign` is delivered (in flight), the root prints `dispatch_held_test_only` and waits, bounded at 30 s, for `$MAOS_HOME/release-section-<k>` so a test queues or recalls mid-delegation (Story 19-2 D-19-2-04 A); release builds never read it",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_TEST_ONLY_UPGRADE_PRECHECKED",
        purpose: "Debug-build-only: writes this marker after door upgrade prechecks, and the same path with extension `hop` after plan verification; each waits at most two seconds for removal, allowing deterministic successor/candidate-path replacement; release builds never read it",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_CRASH_POINT",
        purpose: "Build-with-`crash-points`-only (Epic 43): the exact name of the one crash point the task harness arms; the Host prints `crash-point <name>` there and stops (kill points) or injects an I/O error (fault points). A build without the cargo feature never reads it",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_BUTLER_PRINCIPAL",
        purpose: "The director's principal id a serving root binds its Butler's acceptance record to at boot, so `maosctl spirit pick` records into that principal's namespace; unset or blank ⇒ none bound and picks answer 409 `principal_unbound`; a set value must be non-empty with no `:` and no control character (the scene header's principal rule) — a non-UTF-8 or malformed value, or a `--scene` with a different principal, refuses the boot (Story 19-2 D-19-2-08 A)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SESSION_PRINCIPAL",
        purpose: "The session principal a root binds to every Inference Port task it opens this boot, journaled on each cost-attribution frame as `attribution_source: session_principal` (FR64); operator-asserted at boot, not an authenticated end user; unset or blank ⇒ none bound and the write-target proxy attributes; a set value must have no `:`, control, invisible or bidirectional-format character and at most 128 bytes — a non-UTF-8 or malformed value refuses the boot (Story 20-14 D-20-14-04 A)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SPIRIT_ID",
        purpose: "Spirit identifier for one-shot lifecycle verbs",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_POSTURE",
        purpose: "Target posture for posture-shift verb",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_FORGET_PRINCIPAL",
        purpose: "Principal identifier for forget verb",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_FORGET_REASON",
        purpose: "Optional human-readable reason for forget verb",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_HALT_LIMIT",
        purpose: "Max number of halt events to display",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_HALT_SPIRIT",
        purpose: "Spirit filter for halt-list/halt-resolve",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_HALT_ID",
        purpose: "Halt event ID for halt-resolve verb",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_HALT_KIND",
        purpose: "Resolution kind for halt-resolve (continue/abort/delegate)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_HALT_TEXT",
        purpose: "Human text for halt-resolve resolution",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_HALT_OPERATOR_POLICY",
        purpose: "Operator halt-policy TOML path",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_HOTSWAP_TO_MANIFEST",
        purpose: "Target manifest path for hot-swap upgrade",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_HOTSWAP_FROM_VERSION",
        purpose: "Source version for hot-swap upgrade",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_UPGRADE_TO_MANIFEST",
        purpose: "Target manifest path for cold upgrade",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_UPGRADE_POLICY",
        purpose: "Upgrade policy (hot-swap | cold)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_UPGRADE_PLAN",
        purpose: "When set, --plan resolves+hashes+persists the migration chain instead of executing",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_UPGRADE_FROM_VERSION",
        purpose: "Source version for a --plan migration chain resolution",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_UPGRADE_CANDIDATES",
        purpose: "JSON array of candidate manifest paths for a --plan migration chain",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_REVOKE_TOKEN_ID",
        purpose: "Token ID for revocation verb",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_REVOKE_REASON",
        purpose: "Human reason for token revocation",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_ORCHESTRATOR_SPIRIT",
        purpose: "Spirit name receiving orchestrator instruction",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_ORCHESTRATOR_INSTRUCTION",
        purpose: "Instruction text for orchestrator verb",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_BENCH_INVOCATIONS",
        purpose: "Number of invocations for benchmark runner",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_SMOKE_SLOW",
        purpose: "Enable slow-path smoke-arm variants",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_CRL_PATH",
        purpose: "Certificate Revocation List directory",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_CRL_TRUST_ANCHOR_PUB_HEX",
        purpose: "CRL trust-anchor public key (hex-encoded)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_CRL_FORCE_REAPPLY",
        purpose: "Force CRL reapplication on startup",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_INFERENCE_MODE",
        purpose: "Authoritative inference mode: live, record, or replay",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_REPLAY_CASSETTE",
        purpose: "Cassette path for authoritative inference record or replay",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_REPLAY_STRICT",
        purpose: "When set to '1', cassette prompt-hash drift is a hard error",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_WORKFLOW_MAX_INFERENCE_CALLS",
        purpose: "Mandatory positive integer bounding the model calls of a live `maos workflow compare` (cases x repeat x 2 x inference steps must not exceed it); unset or malformed is a refusal before any call",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_EPIC_HALT_HOLD_SECS",
        purpose: "Story 19-4 (D-19-4-05 A) — whole seconds an `--epic` run holds a section whose Orchestrator halt is pending, polling every 100 ms for its resolution over the operator door (`maosctl halt resolve`): provided-context resumes the section with the clarification appended to its goal, authorized-override resumes it unchanged, accepted-halt, the bound or shutdown stop dispatch. Unset or 0 ⇒ the 19-1 stop (no hold); malformed ⇒ typed refusal before any entry loads",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_UTC_OFFSET",
        purpose: "Story 18-4 (D-18-4-06 A) — the director's fixed local offset `±HH:MM` (within ±18:00) the root's clock reads once at boot; Butler's morning digest rolls over on that local day. Unset ⇒ UTC; malformed ⇒ typed boot refusal. DST is not modelled",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_EVAL_PRODUCER_SEED",
        purpose: "Story 18-2 — 64-hex Ed25519 seed signing `maos eval halt`'s benchmark sidecar (a secret, never logged); unset ⇒ the documented dev seed, labelled `signer: dev-seed`",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_EVAL_PRODUCER_PUBKEY",
        purpose: "Story 18-2 — 64-hex pubkey `maosctl spirit benchmark` verifies the sidecar against; unset ⇒ the dev seed's pubkey",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_HOME",
        purpose: "MAOS home directory (init'd home, overrides XDG)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_REGISTRY_YANK_POLL_INTERVAL_S",
        purpose: "Yank/local-vetting cadence in seconds (default 300, clamped 30..300; 0 refused)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_DEPLOYMENT_OPERATOR_ID",
        purpose: "Deployment operator identity for region-pinned tenancy reservation (Story 9.4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_REQUIRE_MODEL_PROVENANCE",
        purpose: "When set, refuse inference without a valid model provenance attestation (Story 9.4b)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_MODEL_PROVENANCE_MAX_AGE_SECS",
        purpose: "Max age in seconds for a model provenance attestation before it is considered stale (Story 9.4b)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_GOVERNANCE_SCHEMA_ID",
        purpose: "Governance artifact schema identifier for ratification envelope (Story 9.3/9.3b)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_GOVERNANCE_VERSION",
        purpose: "Governance artifact monotonically-increasing version number (Story 9.3/9.3b)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_GOVERNANCE_CONTENT_HASH",
        purpose: "SHA-256 content hash of the governance artifact being ratified (Story 9.3/9.3b)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_GOVERNANCE_RATIFIED_BY",
        purpose: "Identity that ratified the governance artifact (Story 9.3/9.3b)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_GOVERNANCE_EFFECTIVE_AT_NS",
        purpose: "Effective-at timestamp in nanoseconds for the governance artifact (Story 9.3/9.3b)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_GOVERNANCE_SUPERSEDES",
        purpose: "Content hash of the governance artifact this one supersedes (Story 9.3/9.3b)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_GOVERNANCE_ABI_PROPOSAL",
        purpose: "JSON AbiExtensionProposal that `maosctl governance abi-extension` hands the governance-admit one-shot to journal as a GovernanceEvent (Story 20-3c, FR62(b))",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_LOOM_POSTGRES",
        purpose: "Collective-tier (Loom-lite) Postgres connection string; absent disables the collective tier (Story 10.4a)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_LOOM_HOME_TEAM",
        purpose: "Canonical tenant team id for the Loom-lite store; requires a refreshable verified schema-v2-or-newer cohort source, and in cohort-a2a-daemon mode MUST equal the signed CohortMember.team for this host or the boot fails (Stories 13.1/13.3/13.6b AC4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_VETTER_KEYRING",
        purpose: "Path to the CBOR vetter-key lifecycle keyring required to verify a public-vetted target against the operator audit root (Story 13.4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_LEGAL_HOLD_PRINCIPAL",
        purpose: "Principal identifier whose legal hold the operator one-shot control lists or releases; empty values are refused (Story 13.5b)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_COLLECTIVE_ERASE_PID",
        purpose: "Spirit PID whose collective-tier row is erased by the operator one-shot control; must be a u32 (Story 13.5b)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_COLLECTIVE_ERASE_NAMESPACE",
        purpose: "Collective namespace for the operator one-shot erase: default, coordination, or forgotten (Story 13.5b)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_COLLECTIVE_ERASE_KEY",
        purpose: "Collective row key required by the operator one-shot erase control (Story 13.5b)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_CROSS_TEAM_BASE_SEED",
        purpose: "Hex-encoded 32-byte root for cross-team key derivation. Story 13.3 read it only to derive PUBLIC row-verification keys; Story 13.6b widened it to the SIGN side for the crossing emitter, so a host holding it can produce a validly-signed bundle under ANY team's key — the applier's envelope/payload weld, not this seed, is what binds a crossing to its team (Stories 13.3/13.6b D-7)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_CROSS_TEAM_SHARE_PEER",
        purpose: "Destination cohort host_id for a boot-time cross-team share emitted by the cohort-a2a-daemon; presence is the emit trigger, absence leaves the daemon byte-for-byte unchanged (Story 13.6b AC1)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_CROSS_TEAM_SHARE_TO_TEAM",
        purpose: "Canonical destination team id requested for a boot-time cross-team share; the applier rejects any request that does not name its own home team (Story 13.6b AC1)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_CROSS_TEAM_SHARE_PID",
        purpose: "Spirit pid attributed to a boot-time cross-team share row and its Transparency Log event (Story 13.6b AC1)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_CROSS_TEAM_SHARE_NAMESPACE",
        purpose: "Collective namespace for a boot-time cross-team share (default|coordination|forgotten); principal is refused at both ends (Story 13.6b AC1)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_CROSS_TEAM_SHARE_KEY",
        purpose: "Collective key for a boot-time cross-team share (Story 13.6b AC1)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_CROSS_TEAM_SHARE_VALUE",
        purpose: "Text value for a boot-time cross-team share (Story 13.6b AC1)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SIEM_FILE",
        purpose: "UTF-8 path to the local SIEM file sink; the redacted log is appended using the legacy process-local timestamp watermark (restart replays the retained tail; late rows can be missed); a non-UTF-8 path leaves SIEM configured-down; setting it together with MAOS_SIEM_ENDPOINT refuses the boot (Stories 11.4c, 23-4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SIEM_ENDPOINT",
        purpose: "host:port (IPv6 in brackets, port default 6514) of an operator-run syslog-over-TLS collector (RFC 5425); the redacted Transparency Log is streamed to it in insertion order and the durable cursor moves only after the collector answers our close_notify; needs MAOS_SIEM_CA_FILE and the online-adapters build; setting it together with MAOS_SIEM_FILE refuses the boot (Story 23-4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SIEM_CA_FILE",
        purpose: "UTF-8 path to the PEM CA bundle the collector's certificate must chain to (the only trust anchors: no system roots); required with MAOS_SIEM_ENDPOINT (Story 23-4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SIEM_CLIENT_CERT_FILE",
        purpose: "UTF-8 path to the PEM certificate chain MAOS presents to the collector (mutual TLS); needs the private key in MAOS_SIEM_CLIENT_KEY (Story 23-4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SIEM_CLIENT_KEY",
        purpose: "PEM private key of MAOS_SIEM_CLIENT_CERT_FILE; read through the credential store (the environment under MAOS_SECRETS_BACKEND=encrypted-file); never logged (Story 23-4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SIEM_ALLOW_PRIVATE",
        purpose: "1 or true admits private (RFC 1918 / fc00::/7) and loopback addresses for MAOS_SIEM_ENDPOINT; link-local and reserved stay refused (Story 23-4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_KMS_MASTER_KEY",
        purpose: "Hex-encoded 32-byte org master key for the LocalMasterKeyKms at-rest AEAD envelope; absent keeps byte-identical Option-A plaintext (Story 11.4c)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_KMS_ENDPOINT",
        purpose: "Base URL of an operator-run maos.kms.v1 sidecar that wraps and unwraps at-rest data keys; https, or http only to a literal loopback address; setting it together with MAOS_KMS_MASTER_KEY refuses the boot; absent keeps byte-identical Option-A plaintext; needs the online-adapters build (Story 23-8)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_KMS_BEARER",
        purpose: "Optional bearer token sent to MAOS_KMS_ENDPOINT on wrap and unwrap; read through the credential store (the environment under MAOS_SECRETS_BACKEND=encrypted-file); never logged (Story 23-8)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_KMS_ALLOW_PRIVATE",
        purpose: "1 or true admits private (RFC 1918 / fc00::/7) and loopback addresses for MAOS_KMS_ENDPOINT, including a host name that resolves to them (the connection resolves the name again); link-local and reserved stay refused (Story 23-8)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_OTLP_ENDPOINT",
        purpose: "Operator-configured OTLP/HTTP trace receiver base URL; unset disables export; plain HTTP requires a literal loopback address and the adapter requires online-adapters (Story 23.3)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_OTLP_BEARER",
        purpose: "Optional OTLP collector bearer, read through the credential store and never logged (Story 23.3)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_OTLP_ALLOW_PRIVATE",
        purpose: "1 admits private-address HTTPS OTLP collectors; link-local and reserved addresses remain refused (Story 23.3)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SSO_JWKS",
        purpose: "Static JWKS document for the OIDC assertion verifier (Story 11.4c)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SSO_ISSUERS",
        purpose: "Comma-separated allowlist of accepted OIDC issuers (Story 11.4c)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SSO_AUDIENCE",
        purpose: "Required OIDC audience claim for SSO assertion verification (Story 11.4c)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SSO_ALGS",
        purpose: "Optional comma-separated allowed JWS algorithms (default RS256,ES256) (Story 11.4c)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SSO_ASSERTION",
        purpose: "OIDC assertion (JWT) presented at enterprise-governed capability issuance when SSO is configured (Story 11.4c)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SSO_DISCOVERY_ISSUER",
        purpose: "OIDC issuer URL (https, no userinfo/query/fragment) whose discovery document and rotating keys the verifier follows instead of MAOS_SSO_JWKS; MAOS_SSO_ISSUERS must hold exactly this one issuer; setting it together with MAOS_SSO_JWKS leaves SSO configured-down; needs the online-adapters build (Story 23-2)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SSO_JWKS_TTL_SECS",
        purpose: "Seconds a discovered key set is trusted (default 3600, 1..=604800); past it assertions fail closed; a key is dropped only by a successful refresh whose set omits it, never verifies past the TTL from the last fetch whose set held it; only with MAOS_SSO_DISCOVERY_ISSUER (Story 23-2)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SSO_JWKS_MIN_REFRESH_SECS",
        purpose: "Minimum seconds between two discovery refresh attempts (default 30, at most the TTL); an unknown-kid refresh nudge that arrives inside the interval is dropped, not queued, so the read is refused again; an already-running refresh may publish the key earlier, and a retry after publication succeeds; a reused kid on a fresh cache does not itself nudge (recovery is on the next successful publication); only with MAOS_SSO_DISCOVERY_ISSUER (Story 23-2)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_PDP_POLICY_FILE",
        purpose: "Explicit path to a Cedar (.cedar) PDP policy file (Story 11.4a)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_PDP_POLICY_INLINE",
        purpose: "Explicit inline Cedar PDP policy text (Story 11.4a)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_PDP_POLICY",
        purpose: "Legacy PDP policy source: inline Cedar text or file path via file:/inline: prefix (Story 11.4a)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_PDP_REFRESH_INTERVAL_MS",
        purpose: "PDP policy refresh interval (ms) for the enterprise PDP runtime reconciler (Story 11.4a; read via duration_ms_from_env at enterprise_pdp_runtime.rs:86)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_PDP_STALENESS_TTL_MS",
        purpose: "PDP staleness TTL (ms); after expiry PDP-granted caps revert to deny (Story 11.4a; enterprise_pdp_runtime.rs:90)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_COHORT_DAEMON_CONFIG",
        purpose: "Path to the cohort A2A daemon TOML config (manifest path + digest summary) (Story 12.1)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_LIVE_AGENT",
        purpose: "Opt in to spawning a REAL agent-CLI Worker subprocess (codex/claude) instead of the hermetic fixture; local-only, never CI. Distinct from --live (which selects the real reasoning provider for class Spirits) (j1-tier2-live-agent-signed-bridge)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_HOST_GRANTS",
        purpose: "Path to an operator TOML file of host-managed CliWrapper grants ([[grant]] attested_image/signing_key_id/permitted_tier/permitted_egress_destinations); replaces the v0.9 self-grant. Absent → built-in fixture grant only, real agent CLIs fail closed (j1-tier2-live-agent-signed-bridge)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_WORKER_WORKSPACES_ROOT",
        purpose: "Absolute path of the host-provisioned quota root of T3 Worker workspaces; unset or empty ⇒ <MAOS home>/workspaces; relative ⇒ refused; must be a non-symlink 0700 directory of the daemon user on an XFS mount with enforced prjquota holding a root-owned read-only quota-inventory and slots/<slot>/ directories (preset project ID + PROJINHERIT); each run's retained /workspace is <root>/slots/<slot>/<container_name>/; maos purge empties slots (via podman unshare when needed) but keeps inventory and slot directories (Story 19-3; Story 26.4 D-26.4-01 A)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_WORKER_WORKSPACE_LIMIT_BYTES",
        purpose: "Required positive decimal byte limit of each T3 Worker workspace; must equal the hard byte limit of a free quota slot in the workspaces root's inventory; absent, empty, zero or invalid ⇒ the Worker spawn is refused before launch, there is no uncapped fallback (Story 26.4, D-26.4-01 A)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_EGRESS_BEARER",
        purpose: "Guest-only daemon-minted scoped bearer for worker-probe-fixture; never a raw vendor credential, ambient daemon input, argv value or journal value (Story 17-1)",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_EGRESS_BASE_URL",
        purpose: "Guest-only loopback endpoint for the probe fixture's in-container forwarder (Story 17-1)",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_PROBE_HOST_CONTROL_PATH",
        purpose: "Guest-only non-secret actual daemon control.json path derived at launch, used to measure filesystem refusal without inheriting MAOS_HOME (Story 17-1)",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_OPERATOR_BEARER_TOKEN",
        purpose: "Bearer token for the loopback operator HTTP surface; with MAOS_OPERATOR_HTTP_BIND it OVERRIDES <MAOS_HOME|HOME/.maos>/control.json for one boot — both-or-neither, half-set is a typed refusal (Story 16-1 AC2)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_OPERATOR_HTTP_BIND",
        purpose: "Bind address for the loopback operator HTTP surface; with MAOS_OPERATOR_BEARER_TOKEN it OVERRIDES control.json for one boot — no fallback port, no door without either source (Story 16-1 AC2)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_OPERATOR_POLICY_FILE",
        purpose: "Cedar policy file the operator door authorizes every command against (separate Operator namespace, never the Spirit PDP policy). With no approved snapshot (maos policy approve, Story 43.13): unset leaves the door refusing every command with 503 operator_unavailable, set but unreadable or invalid refuses the boot, and a valid file is served with a policy_unapproved warning unless an analysis refused it. With an approved snapshot the Host serves the snapshot and treats this file only as a candidate; unsetting it does not disable commands (Story 24.1, 43.13)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_CONTAINMENT_POLICY_FILE",
        purpose: "Operator-controlled TOML file of policy-driven containment rules (Observer source, kind, subject, minimum confidence and one pause, unload, posture or revoke action) plus the drift watches the compiled-in Observer installs; unset disables containment and installs no watches, set but unreadable or invalid refuses the boot (Story 24.4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_REGISTRY_YANK_CURSOR_PATH",
        purpose: "Override the durable registry yank-cursor file; maos purge enumerates the same path so the cursor is not orphaned (Story 16-4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_QUARANTINE_STORE_PATH",
        purpose: "Override the durable FR13 quarantine-hold file (default <MAOS_HOME|HOME/.maos>/quarantine/holds.json; with no home resolved holds are in-memory only and boot prints one line); maos purge enumerates the same path (later-registry-quarantine-closure)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_IMPORT_SCRATCH_ROOT",
        purpose: "Override the registry import-bundle scratch directory that maos purge enumerates (default $HOME/.cache/maos/import) (Story 16-4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_AUDIT_DB",
        purpose: "Relocated audit database; when it sits outside every aggregated purge root, the database and its MAOS-written sidecars are enumerated so no Transparency Log copy is left unnamed (Story 16-4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SECRETS_BACKEND",
        purpose: "Credential source selected at the composition root: keyring (default, with bounded env fallback), env (CI), or encrypted-file (requires a configured KMS: MAOS_KMS_MASTER_KEY or MAOS_KMS_ENDPOINT; the KMS bearer is then read from the environment) (Story 16-4, Story 23-8)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_REGION_HOME",
        purpose: "Operator home region tag (ascii-v1) stamped on every memory write. Integrity-relevant: a cohort host's tag must equal the signed manifest's TeamEntry.region of its team, and a disagreement refuses the boot (Story 22-1); empty disables pinning",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_CRYPTO_PROVIDER",
        purpose: "Crypto provider the Host file's crypto_provider key names; read by the serve verb only and must equal the provider recorded in <home>/config.toml (default ring), else the boot is refused (Story 22-1)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_OPERATOR_HTTP_ENDPOINT",
        purpose: "maosctl endpoint override for the operator door; a loopback endpoint is valid only together with MAOS_OPERATOR_BEARER_TOKEN (Story 16-1); an https://<host>:<port> endpoint is valid alone, needs MAOS_OPERATOR_CA_FILE and an assertion, and refuses a set MAOS_OPERATOR_BEARER_TOKEN (Story 35.9)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_OPERATOR_CA_FILE",
        purpose: "maosctl: PEM file of the certificate authority that must sign the https operator door's server certificate; required with an https MAOS_OPERATOR_HTTP_ENDPOINT, otherwise unused; no bearer is ever sent to an https endpoint (Story 35.9)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_BUDGET_POLICY_FILE",
        purpose: "daemon: JSON file declaring per-Spirit monthly inference budgets, the pinned price book and the admission bound (Story 24.6); unset means no budgets, invalid refuses the boot",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_BUDGET_REFUSAL",
        purpose: "daemon and maos run: warn or refuse; what a Spirit or Worker with no budget policy entry meets at start and at a router attempt (refuse: budget_absent; unset means warn in v1.2.0: it starts with a logged warning); refuse needs MAOS_BUDGET_POLICY_FILE, an invalid or empty value refuses the boot (Story 35.4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_FOREIGN_AGENTS",
        purpose: "daemon: true admits foreign agents (the container form and the ACP Worker); absent, both are refused at admission; any other value refuses the boot (Story 38.2)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_FOREIGN_ACP_PERMISSION",
        purpose: "daemon: how a foreign ACP agent's permission requests are answered: reject, allow_once or ask (a native approval); unset means reject. It grants nothing outside the agent's sandbox (Story 38.6)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_FOREIGN_OPERATION_ID_HEADER",
        purpose: "daemon: true sends the Host's operation id in X-Maos-Operation-Id with a foreign agent's requests to the declared loopback endpoints it may reach, for a witness to match with the log; absent, nobody is told; any other value refuses the boot (Story 38.3)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_FOREIGN_APPROVAL_HOLD_MS",
        purpose: "daemon: the longest a foreign agent's request is held for an approval or an active halt, 1 to 300000 ms; unset means 30000 (Story 38.4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_PUBLISHER_PINS_FILE",
        purpose: "daemon: JSON file (version 1) anchoring, per installed Spirit name, the publisher keys allowed to run it; read once at boot through the protected installer-file reader (root-owned, no symlink, not group- or world-writable, at most 256 KiB). Unset means no Spirit is anchored, so every installed Spirit is refused installed_publisher_unanchored; a file that is unprotected, unreadable or invalid refuses the boot (publisher_pins_unprotected, publisher_pins_invalid) (Story 35.6)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_OUTBOUND_PRIVATE",
        purpose: "daemon and maos run: comma-separated `<class>=<scheme>://<host>:<port>` endpoints that may answer a private or loopback address, each for exactly that scheme, host and port in that class (classes: provider, registry, mcp, kms, push, otlp, a2a, oidc, worker_egress, witness, in http or https, and the raw-stream classes siem and cohort in tls and postgres in tcp; an explicit port; no path, query, userinfo or fragment; http only to a literal loopback address, localhost excluded); link-local and reserved answers stay refused; unset declares nothing, an empty or invalid value refuses the boot (Host key `outbound_private`; Stories 35.2, 35.3)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_OPERATOR_ASSERTION_FILE",
        purpose: "maosctl: protected file holding the operator's identity assertion (a compact JWT), read for every door request and sent as the X-Maos-Operator-Assertion header; never argv (Story 24.1)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_TEST_ONLY_OPERATOR_TRUST_DIR",
        purpose: "Debug/test builds only: trust directory the governed one-shot children read instead of /etc/maos/trust; the item does not exist in a release build (Story 24.1)",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_MEMORY_ROOT",
        purpose: "Override the private memory root (default MAOS_HOME, then XDG_DATA_HOME/maos/memory, then the legacy HOME/.local/share/maos/memory)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_JOURNAL_PATH",
        purpose: "Override the lifecycle journal file when MAOS_HOME is unset; an empty value is refused",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_ERASURE_PROOFS_DIR",
        purpose: "Override the erasure-proofs directory (default under the memory data root)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_AUDIT_KEY",
        purpose: "Path of the audit signing key, below an explicit argument and above the default location",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_VERIFY_ASSETS",
        purpose: "Story 25.1 — directory of the installed `maos verify` assets (pinned escape corpus, I9 scan record, confined probe); default <exe dir>/../share/maos/verify; a missing directory SKIPs the legs that need it",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_VERIFY_AUDIT_BUNDLE",
        purpose: "Story 25.1 — the local audit export `maos verify` checks against the local exporter identity; default <MAOS_HOME>/audit-export/audit-bundle.json; a missing export SKIPs the leg",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_AUDIT_ROTATE_BYTES",
        purpose: "Live Transparency Log size in bytes at which the Host seals its oldest rows into a signed segment (default 268435456; the Host file's audit_rotate_bytes key; Story 22-6)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_AUDIT_ROTATE_DAYS",
        purpose: "Age in days at which live Transparency Log rows are sealed into a signed segment (default 30; the Host file's audit_rotate_days key; Story 22-6)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_AUDIT_KEEP_DAYS",
        purpose: "Opt-in expiry: sealed audit segments older than this many days (at least 184, the retention floor; a lower value refuses the boot with host_config_setting) are deleted, never one holding a legal-held or open-erasure principal; unset keeps every segment and the status reads unbounded_unset (the Host file's audit_keep_days key; Story 22-6, Story 36.5)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_AUDIT_ACCEPT_ALGORITHMS",
        purpose: "Comma-separated signature algorithms the Host accepts when it verifies a checkpoint head; only Ed25519 is implemented and an unknown name refuses the boot; unset means Ed25519 (the Host file's audit_accept_algorithms key; Story 36.2-C)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_AUDIT_SCRUB_TRUNCATE_WAIT_SECS",
        purpose: "Seconds, 1 to 3600, that scrub completion waits for the Transparency Log's WAL truncate before the erasure completes as scrub_wal_pending; unset means 30 (the Host file's audit_scrub_truncate_wait_secs key; Story 36.2-B)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_AUDIT_CHECKPOINT_INTERVAL_SECS",
        purpose: "Seconds, 10 to 86400, between the signed checkpoint heads `maos serve` writes over the Transparency Log, or `none` to run no checkpoint cycle and activate no evidence store; unset means 60 (the Host file's audit_checkpoint_interval_secs key; Story 36.2-D)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_AUDIT_WITNESSES",
        purpose: "Comma-separated outside witnesses, each `<name> <vkey> [<vkey>...] <submission url>`, that cosign the Host's checkpoint heads; unset means none: no worker and no network (the Host file's audit_witnesses key; Story 37.4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_AUDIT_WITNESS_INTERVAL_SECS",
        purpose: "Seconds, 10 to 86400, between the requests to one witness; unset means 300 (the Host file's audit_witness_interval_secs key; Story 37.4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_AUDIT_WITNESS_TIMEOUT_SECS",
        purpose: "Seconds, 1 to 120, one request to a witness may take; unset means 15 (the Host file's audit_witness_timeout_secs key; Story 37.4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_AUDIT_WITNESS_EXPORT_WAIT_SECS",
        purpose: "Seconds, 0 to 120, an evidence export waits for the witnesses to cosign its head; 0 does not wait, unset means 20 (the Host file's audit_witness_export_wait_secs key; Story 37.4)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_AUDIT_REQUIRED_SIGNATURES",
        purpose: "Valid signatures, 1 to 16, a checkpoint head needs from distinct pinned keys when the Host verifies it; unset means 1 (the Host file's audit_required_signatures key; Story 36.2-C)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_REGISTRY_TIER_FLOOR",
        purpose: "Override the registry trust-tier floor of operator.toml for one boot",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_REGISTRY_T3_FOR_PUBLIC_UNTRUSTED",
        purpose: "Override whether public-untrusted registry content must run at T3, over operator.toml",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_REGISTRY_ALLOW_UNSIGNED_LOCAL",
        purpose: "Override whether unsigned local registry content is allowed, over operator.toml",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_REGISTRY_ORG_SIGNING_PUBKEY",
        purpose: "Override the organisation registry signing public key, over operator.toml",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_REGISTRY_REQUIRE_SERVER_TIER_SIGNATURE",
        purpose: "Override whether a registry server tier signature is required, over operator.toml",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_REGISTRY_ALLOW_FORCE_TIER_AT_IMPORT",
        purpose: "Override whether an import may force its tier, over operator.toml",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_POSTURE_CEILING",
        purpose: "Override the operator posture ceiling of operator.toml for one boot",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_T3_RUNTIME",
        purpose: "T3 sandbox container runtime selection (auto by default)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_T3_IMAGE_LOCK_PATH",
        purpose: "Override the T3 image lock file path",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_T3_IMAGE_TRUST_ANCHOR_PUB_HEX",
        purpose: "Hex public key of the T3 image trust anchor",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_SIEM_HOSTNAME",
        purpose: "Hostname stamped on SIEM records (default localhost)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_TRIAL_PRODUCER_SEED",
        purpose: "Trial attestation producer signing seed (hex) for production CI; unset uses the dev seed",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_TRIAL_PRODUCER_PUBKEY",
        purpose: "Trial attestation producer public key (hex) matching the production CI seed",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_BENCH_SPIRIT_BINARY",
        purpose: "Spirit binary the section 13.1 benchmark runner launches",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_ACCESSIBILITY_SMOKE",
        purpose: "maosctl verbs short-circuit to a smoke line so the accessibility cascade test runs fast",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_INSTALL_DRY_RUN",
        purpose: "maosctl install stops after the compile step, for the accessibility smoke",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_BIN_PATH",
        purpose: "The maos binary maosctl launches (ahead of the sibling executable, then PATH) and maos-spirit validate --host relays maos preflight through (ahead of the sibling executable; never PATH)",
        stability: EnvStability::UserFacing,
    },
    EnvVar {
        name: "MAOS_REPO_ROOT",
        purpose: "Repository root whose _bmad/skills the shell stages into a fresh home",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_AUTO_REVERT_FAST",
        purpose: "Shorten the post-swap monitor window to 300 ms for tests",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_REVOCATION_FAST",
        purpose: "Shorten the revocation poller cadence for tests",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_SUPERVISION_FAST",
        purpose: "Shorten the supervision watchdog cadence for tests",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_SCHEDULE_FAST",
        purpose: "Shorten the schedule watchdog cadence for tests",
        stability: EnvStability::HarnessOnly,
    },
    EnvVar {
        name: "MAOS_FIXTURE_SHAPE_VERSION",
        purpose: "Output shape version the worker CLI fixture reports",
        stability: EnvStability::HarnessOnly,
    },
];

pub fn lookup(name: &str) -> Option<&'static EnvVar> {
    MAOS_ENV_REGISTRY.iter().find(|e| e.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_names_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for e in MAOS_ENV_REGISTRY {
            assert!(
                seen.insert(e.name),
                "duplicate env-contract entry: {}",
                e.name
            );
        }
    }

    #[test]
    fn all_entries_start_with_maos_prefix() {
        for e in MAOS_ENV_REGISTRY {
            assert!(
                e.name.starts_with("MAOS_"),
                "env-contract entry '{}' must start with MAOS_",
                e.name
            );
        }
    }

    #[test]
    fn lookup_finds_known_var() {
        assert!(lookup("MAOS_HOME").is_some());
        assert!(lookup("MAOS_NONEXISTENT").is_none());
    }
}
