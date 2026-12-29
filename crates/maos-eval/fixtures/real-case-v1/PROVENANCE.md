# Provenance of real-case-v1

## The agent

- Upstream: `docker/docker-agent`, tag `v1.174.0`, commit `314c86f5063c06e5a1c87ca4949d363be9baf5a8`.
- Asset: `docker-agent-linux-amd64`, 171707896 bytes, sha256 `8cdfd58a2cbebddeb702204c17cf0185740d4c51d06e65dc6cbc5a75180ea1eb`.
- The digest is the one GitHub computed for the release asset (`https://api.github.com/repos/docker/docker-agent/releases/tags/v1.174.0`, read 2026-12-25), re-checked against a download on 2026-12-29, and re-checked by `image/build.sh` on every build. The publisher ships no checksum file, signature or attestation: the claim is "the published binary with this digest", not "signed by Docker".
- Operator rulings, 2026-12-25: OD-1 A (this agent), OD-2 A (this asset), OD-3 A (built from this recipe on each machine, never pushed), OD-4 B (one paid recording, on the operator's go).

## The turns and the expectations

- Every turn in `backend/turns/` is hand-written. No paid call and no recording is part of this version.
- The `body_sha256` values in `expected/effects.json` are what the real agent itself sent, under no network, a read-only root, user 65534, 256 MiB and 64 pids, against `backend/server.py`, driven over ACP by `tools/real-case-probe/`. They were identical across repeated runs on GitHub-hosted runners.
- A refused file operation is answered with JSON-RPC error -32602 whose message is the typed refusal code. The agent puts that message into its next request, so a Host that words it differently does not match this corpus.
- Request 6 of the probe (the prompt the budget refuses) has no expected body: under MAOS it never arrives.
