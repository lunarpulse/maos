---
title: Deployment Topology
sidebar_position: 1
description: Deployment topologies for MAOS — single-host, multi-host A2A, air-gapped, and contained Workers (T3).
---

# Deployment Topology

MAOS supports four deployment topologies. Choose the one that matches your operational requirements.

## Single-host

The simplest topology: one MAOS kernel process running all Spirits on a single machine.

```
┌─────────────────────────────────┐
│          MAOS Kernel            │
│  ┌─────────┐  ┌─────────┐      │
│  │ Spirit A │  │ Spirit B │     │
│  └─────────┘  └─────────┘      │
│  ┌──────────────────────┐      │
│  │  Transparency Log    │      │
│  │  (SQLite)            │      │
│  └──────────────────────┘      │
└─────────────────────────────────┘
```

**When to use:** development, testing, low-throughput production workloads.

**Setup:**

```bash
# Build with default features (includes networking)
cargo build -p maos-bin --release

# Initialize and run
./target/release/maos init
./target/release/maos run spirits/hello-spirit/manifest.toml
```

All Spirits communicate via in-process channels. The Transparency Log is a local SQLite database at `$MAOS_HOME/audit/transparency.sqlite`.

## Multi-host (A2A)

Multiple MAOS kernel instances communicate via the Agent-to-Agent (A2A) protocol over mTLS. Each host runs its own kernel with its own Spirits.

```
┌──────────────────┐    mTLS/A2A    ┌──────────────────┐
│   Host A         │◄──────────────►│   Host B         │
│   MAOS Kernel    │                │   MAOS Kernel    │
│   ┌──────────┐   │                │   ┌──────────┐   │
│   │ Spirit 1 │   │                │   │ Spirit 3 │   │
│   │ Spirit 2 │   │                │   │ Spirit 4 │   │
│   └──────────┘   │                │   └──────────┘   │
└──────────────────┘                └──────────────────┘
```

**When to use:** distributed workloads, cross-team Spirit isolation, geographic distribution.

**Requirements:**

- mTLS certificates for each host (mutual authentication)
- Network connectivity between hosts on the A2A port
- Each host maintains its own Transparency Log

**Configuration:**

```bash
# On each host, configure A2A peer addresses
export MAOS_A2A_PEERS="host-b.example.com:9090,host-c.example.com:9090"
export MAOS_A2A_CERT="/etc/maos/tls/host.crt"
export MAOS_A2A_KEY="/etc/maos/tls/host.key"
export MAOS_A2A_CA="/etc/maos/tls/ca.crt"

./target/release/maos run spirits/hello-spirit/manifest.toml
```

## Air-gapped

A hardened topology where the **shipped default build** of the MAOS Host runs inside a host-enforced network namespace with no external interface. The namespace is the boundary; the binary still contains networking code, and no "zero networking code" claim is made.

```
┌─────────────────────────────────┐
│      Air-Gapped Host            │
│  (network namespace, no route)  │
│                                 │
│   MAOS Host (default build)     │
│   ┌──────────┐                  │
│   │ Spirit A │ (offline import) │
│   └──────────┘                  │
│   ┌──────────────────────┐     │
│   │  Transparency Log    │     │
│   └──────────────────────┘     │
└─────────────────────────────────┘
```

**When to use:** classified environments, regulatory-mandated network isolation, defense-in-depth deployments.

**Key constraints:**

- Spirits must be imported offline via `maosctl install --source ./bundle.tar.gz`
- No remote inference — LLM providers are unreachable
- No A2A to hosts outside the enclave (cohort mTLS reaches in-enclave peers only)
- No MCP servers outside the enclave (stdio transport or in-enclave servers only)
- Capability scopes are the real ones (`NetHttps`, `ProviderInfer`, `FsRead`, …); there are no `NetworkOutbound` or `RegistryPoll` scopes

`--no-default-features --features air-gap` is a compile-shape control, not this topology.

See the full [Air-Gap Deployment](./air-gap-deployment) guide for the deployment procedure, the witness and the enterprise posture that works in the enclave.

## Contained Workers (T3)

One host runs the MAOS daemon, which runs the kernel and first-party `rust-inproc` Spirits in-process (`T0`, capability tokens only). On Linux, WASM-component Spirits run in the `T2` runner process. Each `[cli_wrapper]` Worker runs in its own `T3` rootless container; with `--network=none`, it reaches the network only through the daemon's egress proxy at `/proxy/egress.sock`. The daemon writes to one local SQLite Transparency Log.

```
┌─────────────────────────────────────────────────────┐
│ Host                                                │
│  ┌───────────────────────────────────────────────┐  │
│  │ MAOS daemon                                   │  │
│  │ kernel + rust-inproc Spirits (T0)             │  │
│  │ egress proxy · Transparency Log (SQLite)      │  │
│  └──────┬────────────────────────────────────────┘  │
│         │ /proxy/egress.sock (one per Worker)       │
│  ┌──────▼─────────────────┐  ┌───────────────────┐  │
│  │ T3 rootless container  │  │ T2 runner process │  │
│  │ [cli_wrapper] Worker   │  │ WASM component    │  │
│  │ --network=none         │  │ Spirit (Linux)    │  │
│  └────────────────────────┘  └───────────────────┘  │
└─────────────────────────────────────────────────────┘
```

**When to use:** running third-party agent CLIs you do not trust with your credentials, home directory, or network.

**Isolation layers:**

- `rust-inproc` Spirits run in the daemon process (`T0`), mediated by capability tokens; there is no process isolation.
- On Linux, WASM-component Spirits run in the `T2` runner process with seccomp allow-list, Landlock, and a delegated cgroup v2 subtree.
- Each Worker runs in a Linux-only `T3` rootless container with `--network=none`, read-only filesystem, no host home mount, and egress only through its daemon proxy socket at `/proxy/egress.sock`.
- Each Worker run gets its own workspace, `<workspaces root>/<container_name>/`, mounted at `/workspace` (`rw,U`) as its working directory; podman chowns it to the container's mapped subuid. The workspaces root is `MAOS_WORKER_WORKSPACES_ROOT` when set (absolute path), otherwise `<MAOS_HOME>/workspaces`. The workspace is the Worker's only persistent writable path; the read-only container root also leaves ephemeral tmpfs mounts writable (`/tmp`, `/run`, `/var/tmp`, `/dev/shm`) that go away with the container. It is kept after the Worker exits (remove it with `podman unshare rm -rf <workspace>`), and MAOS diffs it to decide whether a real `codex` or `claude` Worker produced an effect. See the [CLI-wrapper Spirit cookbook](/cookbook/cli-wrapper-spirit).
- Worker workspaces have no size quota: a runaway Worker can fill the filesystem holding the workspaces root, which by default also holds `MAOS_HOME` and its Transparency Log. Put `MAOS_WORKER_WORKSPACES_ROOT` on a separate filesystem. After each Worker run MAOS prints a stderr warning when that filesystem has less than 1 GiB free; the warning does not stop the run.

WASM log recall adds no descriptor, socket, or syscall to T2. Requests and replies ride the runner's existing ADR-032 stdin/stdout channel; the daemon mints a capability for each admitted call and audits every call and refusal. This introduces no deployment condition or change to the T2 allow-list.

**What stays unisolated by design:**

- `rust-inproc` Spirits run in the daemon process.
- The admission handshake of the Worker fixtures (`worker-cli-fixture`, `worker-probe-fixture`) runs on the host. The binary is resolved by name (next to `maos`, then its parent directory, then `$PATH`) and is not provenance-checked, so whichever executable of that name is found first runs. Real `codex` and `claude` binaries are not executed on the host.
- T3 Worker manifest resource limits are applied independently to CPU percentage, memory MiB, PID/task count, and file descriptors; omitted values retain runtime defaults. Native T2 cgroup/fallback behavior and the local named-unit smoke helper are documented in the [CLI-wrapper Spirit cookbook](/cookbook/cli-wrapper-spirit).
- T3 has no MAOS-specific seccomp or AppArmor profile.
- T3 is Linux-only; elsewhere the launch is refused.

**Setup:** configure the operator-owned host grant and signed image lock, pull the locked image by digest with rootless podman, then run a Worker. The manifest and grant example are in the [CLI-wrapper Spirit cookbook](/cookbook/cli-wrapper-spirit). CI proof uses rootless podman on the Ubuntu 24.04 and 26.04 x64 images (T3 is x64-only); native T2 runtime proof also covers the arm images.

```bash
export MAOS_T3_IMAGE_LOCK_PATH="/path/to/operator-signed-image-lock.toml"
export MAOS_T3_IMAGE_TRUST_ANCHOR_PUB_HEX="ED25519_PUBLIC_KEY_HEX"
export MAOS_HOST_GRANTS="/path/to/host-grants.toml"

# Replace with the image reference and digest from the signed image lock.
podman pull "IMAGE@sha256:DIGEST"
./target/release/maos run worker-manifest.toml --once
```

## Topology comparison

| Feature | Single-host | Multi-host (A2A) | Air-gapped | Contained Workers (T3) |
|---------|-------------|------------------|------------|------------------------|
| Network required | Optional | Yes (mTLS) | No | Optional; Worker egress only through the proxy allowlist |
| Spirit communication | In-process | A2A over mTLS | In-process; cohort mTLS to in-enclave peers | In-process for Spirits; stdio bridge for Workers |
| Remote inference | Yes | Yes | No | Workers reach vendor APIs only through the proxy allowlist |
| Transparency Log | Local SQLite | Per-host SQLite | Local SQLite | Local SQLite, written by the daemon |
| Isolation level | Capability tokens | Capability tokens + network | Capability tokens + network namespace | Capability tokens; T3 containers for Workers (no network, proxy-only egress); T2 runner for WASM Spirits |
| Complexity | Low | Medium | Medium | High |
