#!/usr/bin/env bash
# Build the real-case image, then run the real agent against the scripted backend in a pod with no network, and print
# the ACP exchange and every request the backend received. CI only needs podman and python3.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
corpus="$root/crates/maos-eval/fixtures/real-case-v1"
work="$(mktemp -d)"
trap 'podman pod rm -f real-case >/dev/null 2>&1 || true' EXIT
mkdir -p "$work/log" "$work/roots/work"
chmod 0777 "$work/log" "$work/roots/work"
bash "$corpus/image/build.sh" >/dev/null
podman pod create --name real-case --network=none >/dev/null
podman run -d --pod real-case --name backend -v "$corpus/backend:/backend:ro" -v "$work/log:/log" \
  docker.io/library/python:3.12-slim \
  python3 /backend/server.py --script /backend/turns/script.json --log /log/requests.jsonl --port 18080 --capture >/dev/null
sleep 2
# Two runs, each a fresh agent process: the main task with its refused prompt, and the prompt that is stopped.
for run in main stop; do
  echo "=== run $run"
  python3 "$root/tools/real-case-probe/drive.py" "$corpus/task" "$run" -- \
    podman run -i --rm --pod real-case --read-only --tmpfs /tmp:rw,size=64m --user 65534 --memory 256m --pids-limit 64 \
    -v "$work/roots/work:/tmp/roots/work:ro" -w /tmp \
    -e HOME=/tmp -e TELEMETRY_ENABLED=false -e DOCKER_AGENT_HIDE_TELEMETRY_BANNER=1 -e DOCKER_AGENT_NO_TOUR=1 \
    localhost/maos-real-case:v1 serve acp /agent.yaml
done
echo "=== backend received"
cat "$work/log/requests.jsonl"
podman logs backend 2>&1 | tail -5
