#![forbid(unsafe_code)]

/// Story 23-5 — what an authenticated A2A peer may do: the shared consent entry, then a
/// directed task of origin `a2a` (the only path from a peer's request to a task).
#[cfg(feature = "network")]
pub mod a2a_authority;
#[cfg(feature = "online-adapters")]
pub mod a2a_card;
#[cfg(feature = "online-adapters")]
pub mod a2a_card_issue;
pub mod a2a_cmd; // Story 39.3 — `maos a2a card-floor show|reset`
/// Story 23-5 — the A2A v1.0 listener's composition: TLS, per-issuer bearer and certificate
/// authentication, the card key and the four methods over the authority. Online adapters only.
#[cfg(feature = "online-adapters")]
pub mod a2a_listener;
#[cfg(feature = "online-adapters")]
pub mod a2a_outbound;
/// Story 23-5 — how a directed task reads on the v1.0 wire (states, timestamps, paging).
#[cfg(feature = "online-adapters")]
pub mod a2a_view;
/// Story 16-6 — the ONE `load → admit → start` admission path, shared by
/// `maos run`'s standalone and topology arms and by the operator door's
/// `load` verb. In the library, not `main.rs`, because the door's port lives
/// here and because `crates/maos-bin/tests/` must drive the real gates rather
/// than a re-implementation of them.
#[cfg(feature = "network")]
pub mod admission;
/// Story 24.3 (FR72) — the interactive approval hold behind the kernel's approval gate.
pub mod approval_hold;
/// Story 23-2 (D-23-2-04 A) — the `SupplyAssertion` seam: per-pid turn scope, then the environment.
pub mod assertion_supply;
/// Story 22-6 (ADR-072) — audit-store rotation on the Host: the cut-floor registry, the 60 s
/// policy task and the `audit rotate` door verb.
pub mod audit_rotation;
/// Story 36.5 — the Host's `audit status` door verb.
pub mod audit_status;
/// Story 23-2 — the production bounded `ResolveHost` (one worker, bounded queue, deadline,
/// capped answers) shared by every caller that resolves a name the outbound policy vets.
pub mod bounded_resolver;
/// Story 24.6 — the ledger-reconciling controller and the guarded provider.
pub mod budget_control;
/// Story 24.6 (FR73) — budget policy and the source-composing deny publisher.
pub mod budget_deny;
/// Story 35.4 (AD-19) — the budget start gate and the `budget_refusal` switch.
pub mod budget_gate;
pub mod budget_policy;
/// Story 23-9 — Butler MCP execution: the per-server lanes, the per-call scoped clients, the
/// live Butler MCP port and the Director's write chain (`door_pick`). In the library so
/// `crates/maos-bin/tests/` drives the production types.
#[cfg(feature = "network")]
pub mod butler_lanes;
/// Story 18-1 — the `--once` Butler pass verdict.
#[cfg(feature = "network")]
pub mod butler_root;
/// Story 15-6 — provider-level cassette replay/record adapters shared by every
/// inference consumer.
#[cfg(feature = "network")]
pub mod cassette_replay;
/// Story 14-2a — the production peer-certificate rotation trigger's wiring: the
/// real `T_grace` deadline and the operator read seam. In the library, not
/// `main.rs`, so the runtime gate leg can drive the production types.
#[cfg(feature = "network")]
pub mod cert_rotation;
/// Story 24.5 — the Host-owned producer of a delegated collective digest read.
#[cfg(feature = "network")]
pub mod collective_digest_producer;
/// Story 24.5 — the receiver's delegation check and governed collective issuance.
#[cfg(feature = "network")]
pub mod collective_governance;
/// Story 24.5 — the operator door's seam to the producer (ungated, cohort-free).
pub mod collective_read_port;
/// Digest-only replay of a provider tool turn.
pub mod continuation_replay;
/// The native consumer of a provider tool turn and its registry-backed owner authority.
pub mod continuation_tracer;
/// Story 39.6 — the one consent entry both outside faces call.
#[cfg(feature = "network")]
pub mod reach_authority;
/// Story 43.3 — the crash points of the Host's intake and legacy import; compiled only with the cargo
/// feature `crash-points`, never into a shipped build.
#[cfg(all(feature = "crash-points", not(debug_assertions)))]
compile_error!(
    "crash-points is for the debug builds of the crash harness and MUST NOT ship in release builds"
);

#[cfg(feature = "crash-points")]
pub mod crash_points;
#[cfg(feature = "network")]
pub mod cross_team_consent;
#[cfg(feature = "network")]
pub mod cross_team_crossing;
#[cfg(feature = "network")]
pub mod cross_wall_log_read;
pub mod crypto_provider;
/// j1-crosshost-1a — frame-borne `developer-remote` delegation (loopback A2A).
/// `pub` so integration tests can drive the real production leg rather than a
/// re-implementation of it.
#[cfg(feature = "network")]
pub mod delegation;
/// Story 22-4 — directed task ingress: the door's per-Spirit bounded task queues, their pumps,
/// the task records and the Transparency-Log read-back behind `GET /v1/tasks/{id}`. In the
/// library so `crates/maos-bin/tests/` drives the real registry in-process.
pub mod directed_task;
/// E35 A0 — the effective Host settings (env over Host file), shared by `maos serve` and `maos verify`.
pub mod effective_settings;
#[cfg(all(feature = "network", unix))]
pub mod egress;
/// Story 35.5 — the pure request-body judge of a budgeted CLI Worker's provider POST.
#[cfg(all(feature = "network", unix))]
pub mod egress_budget;
#[cfg(all(feature = "network", unix))]
pub mod egress_usage;
#[cfg(feature = "network")]
pub mod enterprise_identity;
/// Story 11.4a — the enterprise PDP (Cedar) reconciler. Under the library, not
/// `main.rs`, because [`worker_spawn::issue_enterprise_governed_capability`]
/// takes `&EnterprisePdpRuntime` and moved (j1-crosshost-2b AC1.1). The FILE
/// stays at `src/enterprise_pdp_runtime.rs` — `cohort_daemon_smoke_13_5c.rs:886`
/// reads it by `include_str!`.
#[cfg(feature = "network")]
pub mod enterprise_pdp_runtime;
/// Read-only sandbox-anomaly consumer, shared with actual process-boundary proofs.
pub mod escape_detector_consumer;
pub mod evidence_cycle;
/// Story 26.1 — `--parallel` slot and readiness bookkeeping for the `--epic` fan-out.
#[cfg(feature = "network")]
pub mod fleet;
#[cfg(feature = "network")]
pub mod provider_kind;
// Story 38.2 — hosting foreign agents (the `container` form and the ACP Worker).
#[cfg(feature = "network")]
pub mod foreign;
/// Story 13.5a / 23-2 — the governed decorator over the daemon's collective-serve seam; its
/// governance chain runs in the cohort admission guard and never waits on key discovery.
#[cfg(feature = "network")]
pub mod governed_digest_read;
/// Story 38.8 — the Host side of the WASM `inference` and `tool-call` imports.
#[cfg(all(feature = "network", feature = "wasm-host"))]
pub mod guest_imports;
/// Story 22-8 — an unresolved halt survives a restart of the standing cast: the boot-time
/// carry-over scan, the `halt.carried` row and the re-admission.
pub mod halt_carry;
/// Story 17-4 — the telemetry hook pump, the consolidation watchdog and the
/// Observer activity writer: the first production callers of
/// `fire_on_telemetry_event` and `fire_on_consolidate`. In the library beside
/// `admission`, so `crates/maos-bin/tests/` drives the real pump.
pub mod hook_pump;
/// Story 23-5 — the `[host.a2a]` table: typed, fail-closed opt-in to the A2A v1.0 listener.
#[cfg(feature = "network")]
pub mod host_a2a;
/// Story 22-1 — the Host configuration file and the standing cast (`maos serve`).
#[cfg(feature = "network")]
pub mod host_config;
/// Story 39.5 — the `[host.mcp]` table and the MCP face it opens. Online adapters only.
#[cfg(feature = "online-adapters")]
pub mod host_mcp;
pub mod host_paths; // Story 35.7 — paths the root and `maos preflight` resolve alike
/// Story 35.9 — the `[host.remote_door]` table: the operator door served off-host over TLS.
#[cfg(feature = "online-adapters")]
pub mod host_remote_door;
/// Story 43.3 — the `[host.tasks]` table: replay window, result retention and the task store's size cap.
#[cfg(feature = "network")]
pub mod host_tasks;
/// Story 15-6 — the one authoritative live/record/replay selector. Public so
/// integration tests execute the production lattice; an in-`src` test module
/// would be budget-charged and CI-invisible.
pub mod inference_mode;
/// The request's plan as the journal and the journey cassette write it: intent and applied shapes
/// and the plan digest, defined once.
pub mod inference_plan;
#[cfg(feature = "network")]
pub mod installed_spirits;
/// Story 20-9 — one pump dispatch as its spawned session's link sees it (started or dropped).
pub mod invocation;
#[cfg(all(feature = "network", feature = "wasm-host"))]
pub mod launch_compile; // Story 35.7 — the compile gate as a sandboxed runner child (D-35.7-10 B)
#[cfg(feature = "network")]
pub mod launch_preflight; // Story 35.7 — the launch gate list installed boot and `maos preflight` share (AD-23)
/// Story 22-8 — the in-process A2A cast: the Host's router over the declared
/// `[[topology.a2a_peers]]`, Mira's advisory route and Nash's intake consumer.
#[cfg(feature = "network")]
pub mod loopback_cast;
#[cfg(feature = "online-adapters")]
pub mod mcp_listener;
/// Story 18-8 CR-5, Story 35.2 — one `--live` MCP server's policed client (Butler and Researcher).
#[cfg(feature = "network")]
pub mod mcp_live;
/// Story 23-1 — the composition-root wiring of MCP OAuth (client-credentials) for one server.
#[cfg(feature = "network")]
pub mod mcp_oauth;
/// Story 31.3 — the reviewed provider profile file: one cached parse, one model precedence.
#[cfg(feature = "network")]
pub mod model_profiles;
/// Story 22-8 — the native directed leg: Mira's door-task runner, her pid-bound diagnosis
/// memory and the minted Inference Port of a native Spirit.
pub mod native_task;
/// Story 16-1 (D-16-1-N) — the operator door's port implementation over the
/// daemon's real kernel objects, plus the store lock set (D-16-1-D). In the
/// library, not `main.rs`, so `tests/operator_door_16_1.rs` drives the REAL
/// port — a binary-crate `mod` would force its proofs inline, which kloc
/// charges and CI cannot run.
pub mod operator_door;
/// Story 24.1 (D-24-1-06 A, AC4) — operator admission for the two direct one-shots: installed trust,
/// caller credentials, policy, durable decision row, all before the first effect.
pub mod operator_oneshot;
/// Story 24.1 (D-24-1-06 A) — the installer-owned trust record for the direct one-shots, resolved
/// against the ACTUAL opened store; no environment or CLI fallback.
#[cfg(unix)]
pub mod operator_trust;
/// Story 24.1 (S3b) — the daemon's operator admission: credential check, provisioned Cedar
/// policy, boot-unique correlation prefix and the actor-scoped replay index, composed once and
/// installed on the door.
pub mod operator_wiring;
/// Story 19-1 — the Orchestrator's one construction, the `--epic` load, the
/// pending-halt check and the per-section distillate at the Worker's pid.
#[cfg(feature = "network")]
pub mod orchestrator_root;
pub mod outbound_io; // Story 35.2 — the Host's outbound endpoint declarations and, next, its one HTTP factory (AD-18)
pub mod policy_cmd; // Story 43.13 — `maos policy approve`: the local offline analysis-and-approval command (R14)
/// Story 24.4 — policy-driven containment: rules, trusted observation intake, reconciler.
pub mod policy_containment;
pub mod policy_gate; // Story 43.13 — the approved operator-policy snapshot and the analysis gate before activation (R14)
#[cfg(feature = "network")]
pub mod preflight_cmd; // Story 35.7 — `maos preflight`: the launch gate list over a Host file's cast (AD-23)
#[cfg(feature = "network")]
pub mod provider_catalog; // Story 35.7 — the provider catalog and drivers, built once for serve and preflight (AD-23)
pub mod publisher_trust; // Story 35.6 — the anchored publisher pins file (AD-22)
/// Story 16-4 — authoritative MAOS footprint and offline purge implementation.
pub mod purge;
/// FR13 — the durable quarantine hold store and the fences it applies (not isolation).
pub mod quarantine;
#[cfg(feature = "network")]
pub mod recall_mediation;
/// Story 19-7 — the re-pin consent door (the set-once control the operator
/// door holds, the decision handler, the detection journal). UNGATED because
/// the door is: `maos-a2a-core` is a non-optional edge. In the library so
/// `crates/maos-bin/tests/` drives the real handler against a real pin store.
pub mod repin_door;
/// Story 19-6 (D-19-6-05 A) — the production FR50 replica resolver the root
/// shares with the `CrashDetector`, the scheduler and the Worker supervisor.
/// In the library so `crates/maos-bin/tests/` arms the real resolver.
pub mod replica_resolver;
/// Story 18-3 — the Researcher's Inference Port seam and `--once` verdict.
#[cfg(feature = "network")]
pub mod researcher_root;
pub mod shell_host;
#[cfg(feature = "network")]
pub mod skill_authoring;
/// Story 20-9 — spawned-form lifecycle triggers and the state-preserving swap.
#[cfg(all(feature = "network", feature = "wasm-host"))]
pub mod spawned_lifecycle;
#[cfg(all(feature = "network", feature = "wasm-host"))]
pub mod spirit_session;
/// Story 16-3 — Worker supervision (the Worker's SCB, its exit observer, its
/// progress stamp and its task record) and root shutdown (`unload_all_loaded`,
/// the one unload function every `maos run` root leaves through).
///
/// UNGATED, like `shell_host`, because the root-shutdown half must reach every
/// root including the no-default-features build; the Worker half inside is
/// `#[cfg(feature = "network")]` exactly like `worker_spawn`. In the library,
/// not `main.rs`, for the same reason as every module above: the corpora and
/// `tests/worker_supervision_16_3.rs` must NAME `WorkerSupervisor`,
/// `BindingPhase` and the port, and drive the real supervisor rather than a
/// re-implementation of it.
pub mod supervision;
/// Story 43.5 — attempt context, input classes and the pure re-run gate.
pub mod task_attempt;
/// Story 43.3 — the one boot point that opens the task store, picks its key custody and imports the legacy
/// tasks, before any door, installed manifest or native runner is considered.
#[cfg(feature = "network")]
pub mod task_boot;
#[cfg(feature = "network")]
pub mod tenant_map;
/// Story 35.9 (AD-21) — the one TLS endpoint: server configuration, certificates, connection
/// permits, handshake deadline, audience registry and the sync driver the remote door runs on.
#[cfg(feature = "online-adapters")]
pub mod tls_listener;
/// A TOML parse failure as a fixed reason and a position: never the parser's quoted source line.
pub mod toml_reason;
#[cfg(feature = "network")]
pub mod upgrade_report; // Story 35.8 — `maos preflight --upgrade`: every refusal v1.2.0 will give, with its fix (AD-23)
/// Story 25.1 — `maos verify`: the signed account of what this installation checked.
pub mod verify;
/// Story 25.1 — the installed escape-corpus and I9-record assets behind `maos verify`.
pub mod verify_corpus;
/// Story 25.1 — the I1–I14 observation producers behind `maos verify`.
pub mod verify_exercises;
pub mod verify_hole2;
/// Story 43.9 — the hole 6 and hole 7 claim legs.
pub mod verify_intake;
/// The Worker-CLI **adapter** seam (J1 Tier-2 bridge). In the library, not
/// `main.rs`, so `crates/maos-bin/tests/` can execute it — an in-`src` test
/// module is budget-charged and CI-invisible. j1-crosshost-2a AC1.1 relocated
/// this module and its tests for exactly that reason: the completion oracle's
/// proven-red vector needs to name `ClaudeCli`/`CodexCli`/`parse_completion`
/// from an integration test.
#[cfg(feature = "network")]
pub mod worker_cli;
/// The `maos run` **worker-spawn surface** — `[cli_wrapper]` admission, the
/// host-managed grant allowlist, the enterprise-governed capability mint and the
/// real subprocess bridge. Relocated out of `main.rs` by j1-crosshost-2b AC1.1
/// on the same doctrine as `worker_cli` above: a private item of the BINARY crate
/// cannot be named from `crates/maos-bin/tests/`, so typed `WorkerCompletion`
/// assertions and port injection were impossible — subprocess-only coverage
/// (`worker_completion_2a.rs:871`) was the ceiling, and the host-B drain needs to
/// call this surface directly. The `cohort-a2a-daemon` region did NOT move
/// (Trap 9: two suites assert its literal text via `include_str!`).
#[cfg(feature = "network")]
pub mod worker_spawn;

/// Story 37.4 — outside witnesses: the Host keys, the boot refusals and one worker thread each.
pub mod witness_host;

/// Story 19-3 (AC2.2) — the per-Worker T3 workspace: created under the MAOS
/// home, bind-mounted at `/workspace`, snapshotted before the spawn and diffed
/// after the exit.
pub mod worker_workspace;
#[cfg(feature = "network")]
pub mod yank_policy;

/// `[topology]` manifest parsing. In the library, not `main.rs`, so
/// `crates/maos-bin/tests/` can execute it — an in-`src` test module is
/// budget-charged and CI-invisible.
pub mod topology;
#[cfg(feature = "network")]
pub mod workflow;
