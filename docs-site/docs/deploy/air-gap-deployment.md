---
title: Air-Gap Deployment
sidebar_position: 2
description: Deploy the shipped MAOS build in a network namespace with no route out, and the enterprise controls that work there.
---

# Air-Gap Deployment

An **air-gap deployment** runs the **shipped default build** of the MAOS Host inside a host-enforced network namespace with no external interface. The namespace, not a feature flag, is the security boundary. The default build still contains networking code (HTTP clients, TCP listeners, DNS resolvers); there is no claim of "zero networking code".

> Canonical runbook: `docs/runbooks/ag-1-air-gap-deployment.md`

`--no-default-features --features air-gap` is a **compile-shape control only**. It is not a release artifact and not a bootable offline runtime: its `run` refuses with `BuildShapeUnsupported` (exit 2).

## Prerequisites

| Item | Detail |
|------|--------|
| Binary | The signed release `maos`, transferred from a connected staging host and verified before installation |
| Host | Linux with a network namespace that has no external interface |
| Inference | `MAOS_INFERENCE_MODE=replay` or an in-enclave Ollama; a remote provider cannot work offline |
| Time | An in-enclave time source (identity assertions are checked with zero leeway) |

## Deployment procedure

```bash
# Run the daemon inside a network namespace with no interfaces
sudo unshare --net -- setpriv --reuid="$(id -u)" --regid="$(id -g)" --clear-groups ./maos init
```

Use firewall rules (iptables / nftables) or SELinux / AppArmor as additional layers, never as a replacement for the namespace.

## Behavioral witness

The blocking discipline job `air-gap-netns-witness` runs `tests/air-gap-netns-corroborate.sh` against the signed default binary. It traces a `maos shell` replay session and a `MAOS_ONE_SHOT=hello-spirit` run with the enterprise posture set from local material, and counts `AF_INET`/`AF_INET6` connection attempts (loopback included) inside the namespace. The count must be zero and a TCP canary must be seen.

## Enterprise posture in the enclave

Static-key SSO, the local-key at-rest seal and the SIEM file sink need no outbound connection:

| Control | Enclave form |
|---------|--------------|
| SSO | `MAOS_SSO_JWKS` (static key set), `MAOS_SSO_ISSUERS`, `MAOS_SSO_AUDIENCE`, `MAOS_SSO_ASSERTION` |
| At-rest seal | `MAOS_KMS_MASTER_KEY` (a local key) |
| SIEM | `MAOS_SIEM_FILE` |

Online forms (`MAOS_SSO_DISCOVERY_ISSUER`, `MAOS_KMS_ENDPOINT`) need a route, and the `https` forms a public CA. A host name in an enterprise endpoint variable (`MAOS_KMS_ENDPOINT`, `MAOS_SSO_DISCOVERY_ISSUER`) makes the Host attempt DNS. Private-CA `https` is not supported. Rotate a static key by publishing the old and the new key in one `MAOS_SSO_JWKS`, restarting the Host, and retiring the old key later.

Every boot that reaches the composition root prints `maos: online adapters compiled: <list|none>; configured: <list|none>`, and `maos --version` prints a `features:` line. An operator may build the profile without `online-adapters` (`cargo build --locked --release -p maos-bin --no-default-features --features network,wasm-host`); it is tested in CI, not a release artifact, and not namespace-witnessed. In that profile `MAOS_KMS_ENDPOINT` refuses the boot (exit 78, `kms_endpoint_unsupported_build`) and `MAOS_SSO_DISCOVERY_ISSUER` configures SSO down (`sso_discovery_needs_online_adapters`).

See the runbook section "Enterprise posture in the enclave" for the full table of controls.

## Spirit import (offline)

Air-gapped environments cannot pull Spirits from a registry. Use the offline import flow:

```bash
# On a networked machine: export a signed Spirit bundle
maosctl export --spirit hello-spirit --output hello-spirit.tar.gz

# Transfer to air-gapped host via removable media

# On the air-gapped host: import and verify
maosctl install --source ./hello-spirit.tar.gz
```

The import verifies:

- Ed25519 signature over the SHA-256 manifest
- Bundle integrity (all listed files present, hashes match)
- Trust-tier floor (operator policy enforced)

## Capability-token guidance

The default build does not stop issuing networking scopes merely because the host is isolated. The real scopes are `NetHttps`, `ProviderInfer`, `FsRead`, `FsWrite`, `MemRead`, `MemWrite` and `McpCall`; there are no `NetworkOutbound` or `RegistryPoll` scopes. Declare only the capabilities a Spirit needs, and omit `net.https` and remote MCP transports for offline Spirits. A token is authorization, not a promise that the network exists.

## Transparency Log

The Transparency Log (SQLite) records session, lifecycle and governance entries in `$MAOS_HOME/audit/transparency.sqlite`. The log can be extracted via `maos audit query` for external review.

## Limitations

> **Honest-risk disclosure:** Namespace isolation blocks external communication, not filesystem or IPC abuse. Keep capability checks and sandbox policy in force. The witness covers two workloads, not every configuration, and says nothing about `maos serve`, the operator door or a loopback sidecar.

1. **No live registry sync** — Spirits must be imported offline
2. **No remote inference** — LLM providers are unreachable
3. **No MCP servers outside the enclave** — use stdio transport or in-enclave servers
4. **No A2A to hosts outside the enclave** — cohort mTLS reaches in-enclave peers only
5. **No mobile push** — Halt notifications cannot reach mobile devices

## CI verification

`xtask check-air-gap` (R-AG1) is advisory: it scans the compile-shape binary's symbols and validates that a dirty fixture is rejected. The behavioral boundary is the namespace witness above.
