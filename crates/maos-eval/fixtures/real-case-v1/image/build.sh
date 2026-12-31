#!/usr/bin/env bash
# Build the real-case image from the pinned release asset. Never pushes. The digest it prints is the one T3 compares
# (the manifest digest of `RepoDigests`); the same inputs must give the same digest on every machine.
#
#   build.sh [<asset file already downloaded>]
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
url=https://github.com/docker/docker-agent/releases/download/v1.174.0/docker-agent-linux-amd64
sha256=8cdfd58a2cbebddeb702204c17cf0185740d4c51d06e65dc6cbc5a75180ea1eb
size=171707896
image=localhost/maos-real-case:v1

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
if [ "$#" -ge 1 ]; then
  cp "$1" "$work/docker-agent"
else
  curl -fsSL --retry 3 -o "$work/docker-agent" "$url"
fi
echo "$sha256  $work/docker-agent" | sha256sum -c - >/dev/null
[ "$(stat -c %s "$work/docker-agent")" = "$size" ] || { echo "the asset is not $size bytes" >&2; exit 1; }

cp "$here/Containerfile" "$here/agent.yaml" "$here/LICENSE" "$work/"
# Modes are part of the layer: set them, whatever the umask of the checkout.
chmod 0755 "$work/docker-agent"
chmod 0644 "$work/agent.yaml" "$work/LICENSE" "$work/Containerfile"

# A fixed timestamp, no cache, the OCI format and a fixed platform. History is omitted and the `created` annotation is
# set here because podman versions word the one differently and add the other by default or not: both changed the digest.
podman build --no-cache --pull=never --format=oci --platform=linux/amd64 --timestamp 0 \
  --identity-label=false --omit-history --annotation org.opencontainers.image.created=1970-01-01T00:00:00Z \
  -t "$image" -f "$work/Containerfile" "$work" >&2

echo "image $image"
echo "manifest $(podman image inspect --format '{{.Digest}}' "$image")"
echo "repo_digests $(podman image inspect --format '{{json .RepoDigests}}' "$image")"
echo "diff_ids $(podman image inspect --format '{{json .RootFS.Layers}}' "$image")"
