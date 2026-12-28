#!/usr/bin/env bash
# Fetch the pinned TLC jar and Temurin JRE into a directory outside the repository and verify their digests
# (tools.lock). This is the only step that uses the network; run.sh needs none.
#   usage: fetch-tools.sh [tools-dir]      default: $FORMAL_TOOLS or ~/.cache/maos-formal-tools
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=tools.lock
. "$here/tools.lock"
dest="${1:-${FORMAL_TOOLS:-$HOME/.cache/maos-formal-tools}}"
mkdir -p "$dest"
fetch() { # url sha256 file
  if [ -f "$3" ] && [ "$(sha256sum "$3" | cut -d' ' -f1)" = "$2" ]; then return 0; fi
  rm -f "$3.part"
  curl --fail --silent --show-error --location --retry 3 --output "$3.part" "$1"
  got="$(sha256sum "$3.part" | cut -d' ' -f1)"
  if [ "$got" != "$2" ]; then
    rm -f "$3.part"; echo "fetch-tools: digest mismatch for $1: got $got, pinned $2" >&2; exit 1
  fi
  mv "$3.part" "$3"
}
fetch "$TLA_URL" "$TLA_SHA256" "$dest/tla2tools.jar"
archive="$dest/$(basename "$JRE_URL" | sed 's/%2B/+/g')"
fetch "$JRE_URL" "$JRE_SHA256" "$archive"
if [ ! -x "$dest/$JRE_DIR/bin/java" ]; then
  rm -rf "$dest/$JRE_DIR"; mkdir -p "$dest/$JRE_DIR"
  tar -xzf "$archive" -C "$dest/$JRE_DIR" --strip-components=1
fi
FORMAL_TOOLS="$dest" "$here/run.sh" verify-tools
echo "fetch-tools: tools ready in $dest"
