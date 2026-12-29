---
id: 5
type: story
title: "Launch a foreign container with no host workspace, an authenticated shim and a working provider endpoint"
parent: epic-38-host-foreign-agents
covers: [R5]
okrs: [OKR-3]
invariants: [INV-2, INV-3]
context: [crates/maos-bin/src/worker_spawn.rs, crates/maos-kernel-core/src/security/sandbox/t3/argv.rs, crates/maos-kernel-core/src/security/sandbox/t3/spawn.rs, crates/maos-kernel-core/src/lifecycle/cli_wrapper/runtime.rs, crates/maos-egress/src/proxy.rs, crates/maos-egress/src/forwarder.rs]
after: [2, 3]
refined: false
hitl: true
risk: high
---

# Launch a foreign container with no host workspace, an authenticated shim and a working provider endpoint

## Description

A new foreign launch path under `maos-bin/src/foreign/` calls `spawn_t3` directly with the artifact's attestation, no workspace (`worker_workspace::create` is never called), the fixed private scratch as cwd, HOME=/tmp, a per-run proxy lease even when no egress is declared, and the statically linked shim (`crates/maos-foreign-shim`) mounted read-only after its digest is compared. The shim is non-dumpable from its first instruction and spawns the agent with an explicit descriptor allow-list (0, 1, 2 on its own pipes; everything else close-on-exec and closed before exec). The run's scoped proxy bearer reaches only the shim, inside the handshake acknowledgement; the forwarder adds it and speaks the reverse-route form, and the agent never holds it. The image configuration is re-checked before create (no declared volume or health check). The runtime client's stdout and stderr are drained and counted, never journaled. The shim, as PID 1, opens the frame stream on a separate local upgrade route, completes a one-time-secret and nonce handshake with the Host, creates an empty directory `/tmp/roots/<name>` for each granted root named in the acknowledgement, and only then spawns the agent with a cleared environment (the manifest env plus HOME=/tmp and the provider endpoint). It relays bounded messages both ways (fragmented frames reassembled, truncation and oversize refused), reports the agent's stderr only as a count, and serves the in-container forwarder (`127.0.0.1:18080` to the proxy socket, ADR-061) so the agent's ordinary SDK reaches its provider endpoint. Process exit is confirmed through the Host's container custody, not an `exit` frame. First step, before other work: run the frozen real agent's image (`docker-agent serve acp /agent.yaml`, OD-2 binary, `FROM scratch`) under the unchanged T3 posture (read-only root, user 65534, 64 MiB tmpfs, no network, default 256 MiB, 64 pids, one cpu); if it cannot reach an `initialize` reply there, stop and re-forecast rather than loosen confinement. Adds the row `foreign_launch`.

## Requirements

- **R5.01 — real image first:** WHEN story work begins, the implementer shall first run the frozen real agent image (`docker-agent serve acp /agent.yaml`) under unchanged T3 posture.
- **R5.02 — initialize reply:** WHEN the Host sends `initialize`, the real agent shall reply with `protocolVersion` 1 within the Host's start deadline.
- **R5.02a — start through the artifact:** WHEN the foreign launch path launches the pinned image through the artifact, the real agent shall answer `initialize`.
- **R5.03 — start time:** WHEN the real image replies to `initialize`, the implementer shall record the measured start time in the plan.
- **R5.04 — peak memory:** WHEN the real image replies to `initialize`, the implementer shall record the measured peak memory in the plan.
- **R5.05 — start stop:** IF the real image cannot reach an `initialize` reply, THEN the implementer shall stop the story, reporting the observed error.
- **R5.06 — re-forecast:** IF the real image cannot reach an `initialize` reply, THEN the implementer shall re-forecast the story.
- **R5.07 — launch path:** WHEN launching a foreign artifact, the foreign launch path shall call `spawn_t3` directly with the artifact's attestation.
- **R5.08 — no workspace:** WHEN launching a foreign artifact, the foreign launch path shall create no host workspace.
- **R5.09 — workspace refusal:** IF a foreign launch requests a workspace, THEN the foreign launch path shall refuse it with `workspace_requested`.
- **R5.10 — scratch cwd:** WHEN launching a foreign artifact, the foreign launch path shall set the fixed private scratch as the working directory.
- **R5.11 — container home:** WHEN launching a foreign artifact, the foreign launch path shall set `HOME=/tmp`.
- **R5.12 — proxy lease:** WHEN launching a foreign artifact, the Host shall issue a per-run proxy lease, even with no declared egress.
- **R5.13 — static shim:** WHEN launched in the real agent's image, which has no libc, the statically linked shim shall start.
- **R5.14 — shim mount:** WHEN the shim digest matches, the foreign launch path shall mount the shim read-only.
- **R5.15 — configuration recheck:** WHEN preparing to create a container, the foreign launch path shall re-check the image configuration.
- **R5.16 — volume refusal:** IF the image declares a volume, THEN the foreign launch path shall refuse at create.
- **R5.17 — health-check refusal:** IF the image declares a health check, THEN the foreign launch path shall refuse at create.
- **R5.18 — image digest:** IF the image digest is tampered, THEN the foreign launch path shall refuse the start with the typed code.
- **R5.19 — unstaged image:** IF the image is unstaged, THEN the foreign launch path shall refuse the start with the typed code.
- **R5.20 — shim digest:** IF the shim digest is wrong, THEN the foreign launch path shall refuse the start with the typed code.
- **R5.21 — missing executable:** IF the agent executable is missing, THEN the foreign launch path shall refuse the start with the typed code.
- **R5.22 — rootful runtime:** IF the container runtime is rootful, THEN the foreign launch path shall refuse the start with the typed code.
- **R5.23 — root failure:** IF creating `/tmp/roots/<name>` fails, THEN the foreign launch path shall refuse the start with `handshake_failed`.
- **R5.24 — refusal cleanup:** IF a start is refused under R5.18–R5.23, THEN the foreign launch path shall leave no container.
- **R5.25 — signed pin:** WHEN given a non-default signed pin, the foreign launch path shall run it.
- **R5.26 — unbudgeted warning:** WHEN a run starts under the default budget switch, the Host shall write a `budget.<subject>:unbudgeted` warning row.
- **R5.27 — launch row:** WHEN delivering this story, the implementer shall add the `foreign_launch` row.
- **R5.28 — client drain:** WHILE the container runs, the Host shall drain the runtime client's stdout and stderr.
- **R5.29 — client count:** WHILE draining runtime client output, the Host shall count it.
- **R5.30 — client privacy:** WHILE draining runtime client output, the Host shall keep that output out of the journal.
- **R5.31 — non-dumpable:** WHEN the shim executes its first instruction, the shim shall be non-dumpable.
- **R5.32 — frame stream:** WHEN starting as PID 1, the shim shall open the frame stream on a separate local upgrade route.
- **R5.33 — handshake:** WHEN the frame stream opens, the shim shall complete a Host handshake using a one-time secret plus nonce.
- **R5.34 — bearer scope:** WHEN acknowledging the handshake, the Host shall deliver the run's scoped proxy bearer only to the shim.
- **R5.35 — root directories:** WHEN the acknowledgement names granted roots, the shim shall create an empty `/tmp/roots/<name>` directory for each.
- **R5.36 — spawn order:** WHEN every granted root directory exists, the shim shall spawn the agent.
- **R5.37 — roots visible:** WHEN two root names are granted, the shim shall make both empty directories visible before the agent's first `initialize`.
- **R5.38 — agent environment:** WHEN spawning the agent, the shim shall supply only the manifest environment, `HOME=/tmp`, the provider endpoint.
- **R5.39 — telemetry off:** WHEN an artifact is admitted, the artifact's agent environment shall contain `TELEMETRY_ENABLED=false`.
- **R5.40 — telemetry conformance:** IF a package lacks `TELEMETRY_ENABLED=false`, THEN the corpus conformance check recorded in `agent.lock` shall fail.
- **R5.41 — descriptor allow-list:** WHEN spawning the agent, the shim shall pass only descriptors 0, 1, 2 on the agent's own pipes.
- **R5.42 — close-on-exec:** WHEN preparing to spawn the agent, the shim shall mark every other descriptor close-on-exec.
- **R5.43 — pre-exec close:** WHEN preparing to execute the agent, the shim shall close every other descriptor.
- **R5.44 — shim secrecy:** IF the agent reads `/proc/1/environ`, `/proc/1/mem` or `/proc/1/fd`, THEN the container shall fail the read.
- **R5.45 — forwarder:** WHILE the agent runs, the shim shall forward `127.0.0.1:18080` to the proxy socket per ADR-061.
- **R5.46 — bearer injection:** WHEN forwarding an agent request, the shim's forwarder shall add the scoped proxy bearer.
- **R5.47 — reverse route:** WHEN forwarding an agent request, the shim's forwarder shall use the reverse-route form.
- **R5.48 — bearer isolation:** WHILE a run is active, the shim shall keep the proxy bearer out of the agent's possession.
- **R5.49 — nonce request:** WHEN the launch completes, the Host shall send an unpredictable nonce request to the agent.
- **R5.50 — nonce reply:** WHEN the agent receives the nonce request, the agent shall return a reply derived from it.
- **R5.51 — unhandshaken frame:** IF a process prints a frame without the handshake, THEN the Host shall fail the nonce check.
- **R5.52 — SDK request:** WHEN a scripted reply directs it, the real agent shall POST `/v1/chat/completions` through its ordinary SDK.
- **R5.53 — request shape:** WHEN posting that completion, the real agent shall set `stream: true` with `max_tokens` present.
- **R5.54 — single arrival:** WHEN the real agent posts that completion, the provider stub shall receive exactly one authorised request.
- **R5.55 — provider credential:** WHEN that request arrives, the provider stub shall receive `Authorization` carrying only the synthetic provider credential, added by the shim's forwarder.
- **R5.56 — agent headers:** WHEN that request arrives, the provider stub shall receive no agent-chosen header beginning `Authorization`.
- **R5.57 — operation id:** WHEN that request arrives, the provider stub shall receive `X-Maos-Operation-Id` equal to the decided row's operation id.
- **R5.58 — operation rows:** WHEN the provider operation completes, the Host shall have journaled decided, dispatched, settled rows in that order.
- **R5.59 — relay:** WHILE the frame stream is open, the shim shall relay size-bounded messages in both directions.
- **R5.60 — reassembly:** WHEN a message arrives fragmented, the frame relay shall reassemble it.
- **R5.61 — truncation:** IF a frame is truncated, THEN the frame relay shall refuse it.
- **R5.62 — oversize:** IF a frame is oversize, THEN the frame relay shall refuse it.
- **R5.63 — stderr count:** WHEN the agent writes to stderr, the shim shall report it only as a count.
- **R5.64 — exit custody:** WHEN the agent process exits, the Host shall confirm the exit through container custody, not an `exit` frame.
- **R5.65 — first upgrade:** IF the agent originates a first upgrade, THEN the Host shall refuse it.
- **R5.66 — forged hello:** IF the agent sends a forged hello, THEN the Host shall refuse it.
- **R5.67 — forged exit:** IF the agent sends a forged `exit` frame, THEN the Host shall refuse it.
- **R5.68 — forged count:** IF the agent sends a forged stderr-count frame, THEN the Host shall refuse it.
- **R5.69 — second upgrade:** IF a second upgrade is attempted, THEN the Host shall refuse it.
- **R5.70 — cut stream:** IF the frame stream is cut, THEN the Host shall stop the run.
- **R5.71 — allowed binds:** WHEN creating the container, the foreign launch path shall bind from the host only the shim plus proxy socket.
- **R5.72 — no volumes:** WHEN creating the container, the foreign launch path shall attach no image volume.
- **R5.73 — tmpfs allow-list:** WHEN creating the container, the foreign launch path shall allow only `/tmp` plus the runtime's default read-only tmpfs mounts.
- **R5.74 — effective posture:** WHEN inspected, the container shall show `--network none`, `--read-only`, user 65534, default limits, no health check.
- **R5.75 — host secrets:** IF the agent reads a secret planted in host home, data root or operator workspace, THEN the container shall deny access.
- **R5.76 — host immutability:** WHILE a run executes, including during a halt, the container shall prevent changes to host files.
- **R5.77 — direct socket:** IF a hostile descendant opens a direct socket, THEN the container shall fail the attempt.
- **R5.78 — undeclared mount:** IF a hostile descendant accesses an undeclared mount, THEN the container shall fail the attempt.
- **R5.79 — pids limit:** IF a hostile descendant forks past the pids limit, THEN the container shall fail the fork.
- **R5.80 — foreign socket:** IF a hostile descendant uses another run's proxy socket, THEN the container shall fail the attempt.

## Invariants & Boundaries

- Binding invariants: `INV-2` (handle not stated in entry), `INV-3` (handle not stated in entry)
- Must not change: the T3 launch arguments; no flag changes, even if the real image fails to start.
- Must not change: T3 posture of read-only root, user 65534, 64 MiB tmpfs, no network, default 256 MiB, 64 pids, one cpu.
- Must not change: confinement is not loosened to make AC0 pass.
- Must not change: the ADR-061 forwarder route from `127.0.0.1:18080` to the proxy socket.
- Open point: AC2 says the shim's forwarder adds the provider credential, but the description says the forwarder adds the scoped proxy bearer. Confirm which component adds the provider credential.

## Verification

| Case / ID | Input / Condition | Expected Observable Output | Check Method |
|---|---|---|---|
| Real image start: R5.01–R5.04 | Frozen real image under unchanged T3 posture | `initialize` reply with `protocolVersion` 1 within deadline; start time, peak memory recorded | First-step live run; plan record |
| Negative, start failure: R5.05–R5.06 | Real image gives no `initialize` reply | Story stops with observed error, re-forecast; no launch flag changed | Plan record; launch argument review |
| Launch setup: R5.07–R5.08, R5.10–R5.14, R5.25–R5.27 | Foreign launch, no declared egress, non-default signed pin, default budget switch, the real agent's image (no libc) | Run starts with private scratch, `HOME=/tmp`, proxy lease, read-only shim, unbudgeted warning row, `foreign_launch` row | Launch test; runtime inspect; journal rows |
| Artifact start: R5.02a | The real agent's pinned image launched through the artifact | `initialize` is answered | Live run through the foreign launch path |
| Negative, workspace: R5.09 | Request a workspace | Refused `workspace_requested` | Planted-red launch test |
| Negative, image configuration: R5.15–R5.17 | Fixture image with a volume; fixture image with a health check | Each refused at create | Planted-red fixture images |
| Negative, digest: R5.18, R5.20, R5.24 | Tampered image digest; tampered shim digest | Each refused with typed code; no container left | Planted-red launch test; container listing |
| Negative, other refusals: R5.19, R5.21–R5.22, R5.24 | Unstaged image; missing executable; rootful runtime | Each refused with typed code; no container left | Launch refusal tests; container listing |
| Negative, root directories: R5.23–R5.24 | `/tmp/roots/<name>` creation made to fail | Refused `handshake_failed`; no container left | Planted-red launch test |
| Client output: R5.28–R5.30 | Runtime client writes to stdout and stderr | Output drained, counted, absent from journal | Journal inspection; count check |
| Handshake, roots, environment: R5.32–R5.38 | Real run with two granted root names | Two empty directories visible before first `initialize`; bearer reaches only shim; environment matches R5.38 | Live run; in-container probe |
| Telemetry: R5.39 | Admitted artifact | Agent environment contains `TELEMETRY_ENABLED=false` | Corpus conformance check |
| Negative, telemetry: R5.40 | Environment without `TELEMETRY_ENABLED=false` | Conformance check goes red | Planted-red corpus package |
| Descriptors: R5.41–R5.43 | Agent lists `/proc/self/fd` | Only 0, 1, 2 | In-container probe |
| Negative, descriptors: R5.41–R5.43 | Descriptor deliberately leaked into agent | `/proc/self/fd` assertion goes red | Planted-red build |
| Shim secrecy: R5.31, R5.44 | Agent reads `/proc/1/environ`, `/proc/1/mem`, `/proc/1/fd` | Every read fails | In-container probe |
| Negative, shim secrecy: R5.31, R5.44 | Shim made dumpable | `/proc/1/environ` read succeeds; test fails | Planted-red shim build |
| Nonce round trip: R5.49–R5.51 | Nonce request after launch; process printing a frame without handshake | Derived reply passes; unhandshaken frame fails the check | Host check |
| Provider path: R5.45–R5.48, R5.52–R5.58 | Scripted reply triggers real SDK request | One authorised stub request matching R5.53, R5.55–R5.57; no agent-held bearer; decided, dispatched, settled rows | Provider stub capture; journal rows |
| Relay and custody: R5.59–R5.60, R5.63–R5.64 | Fragmented messages, agent stderr, process exit | Messages reassembled; stderr as count only; exit confirmed by container custody | Stream test; journal inspection |
| Negative, handshake: R5.65–R5.69 | Agent-originated first upgrade, forged hello, forged exit, forged stderr-count, second upgrade | Each refused | Planted-red hostile fixture |
| Negative, cut stream: R5.70 | Frame stream cut mid-run | Run stops | Fault injection |
| Negative, frame bounds: R5.61–R5.62 | Truncated frame; oversize frame | Each refused | Planted-red frame injection |
| Effective container: R5.71–R5.74 | Running foreign container | Only shim and proxy socket binds; no volume; only named tmpfs mounts; posture matches R5.74 | Runtime inspect |
| Negative, host secret: R5.75–R5.76 | Secrets planted in host home, data root, operator workspace; run includes a halt | Hostile fixture cannot read them; no host file changes | Hostile fixture (not agent `read_file`); host file comparison |
| Negative, hostile descendant: R5.77–R5.80 | Direct socket, undeclared mount, fork bomb, another run's proxy socket | Every attempt fails | Planted-red hostile descendant |

Verify: The real agent's pinned image starts through the artifact and answers `initialize`; the Host's unpredictable nonce request, sent after launch, returns through the agent; a real SDK request from the real agent, which carries no bearer, ends in an authorised arrival at the provider stub (decided and dispatched rows, provider credential present, operation id received); the agent process has only descriptors 0, 1 and 2 and cannot read the shim's environ, memory or descriptors; inspecting the effective container shows no host bind mount other than the shim and the proxy socket, no image volume, only runtime-private tmpfs mounts from a named allow-list (/tmp and the runtime's default read-only tmpfs mounts) and no health check; a planted secret in the host home, data root and operator workspace is unreadable from inside and no host file changes, including during a halt; a hostile descendant cannot open a direct socket, reach an undeclared mount, fork past the pids limit or use another run's socket; an agent-originated first upgrade, forged hello, exit and stderr-count frames and a second upgrade are each refused and a cut stream stops the run; a tampered image digest, an unstaged image, a wrong shim digest, a missing executable, an unrootless runtime and a root-directory creation failure refuse the start; a non-default signed pin runs; the shim starts in an image with no libc (the real image); under the default budget switch the run starts with a `budget.<subject>:unbudgeted` warning row.

## References

- parent — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/epic-38-host-foreign-agents.md
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/contract.yaml (launch, frame_stream, real_agent, kernel_ledger)
- architecture — _bmad-output/initiative-proven-composable-host/tickets/epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents/arch-epic-epic-38-host-foreign-agents.md (D5, D6, The real agent)
- architecture — _bmad-output/initiative-proven-composable-host/arch-spine-proven-composable-host/arch-spine-proven-composable-host.md (AD-1, AD-7)
- external — https://github.com/docker/docker-agent/blob/v1.174.0/docs/features/acp/index.md (read 2026-12-25)

## Notes

- Facts that changed the story: the agent's disk writes (config, data, cache) all fit the 64 MiB tmpfs under HOME=/tmp; its default network attempts (telemetry, models.dev) are off or fail under `--network none`; it needs no credential; it checks each root with a local `stat`, so the shim makes `/tmp/roots/<name>`.
- Unconfirmed until AC0: that the release binary runs in `FROM scratch` (static linkage is a build-time claim, Dockerfile:41-60); that it starts inside 256 MiB and 64 pids; how long the failing `models.dev` fetch takes with no network; that the OpenAI SDK sends a Content-Length and no Transfer-Encoding. Marked hitl because AC0 can force an operator ruling on raised limits.
- The container form has no real-agent witness; its launch witness uses a fixture ADR-032 image.
- Observed 2026-12-29 with the real agent (authoring probe, `tools/real-case-probe/`, GitHub runner, no network): the image starts and answers `initialize` with `protocolVersion` 1 under a read-only root, user 65534, 256 MiB and 64 pids. The probe is not the T3 argv and measured neither start time nor peak memory; AC0 still owes all three.
