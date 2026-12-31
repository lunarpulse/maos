#!/usr/bin/env bash
# Story 43.12 (R13): provision and prove the operator-policy toolchain.
#
#   fetch-cvc5 DIR [PLATFORM]
#                    The ONLY step that uses the network. Downloads the pinned cvc5 release zip
#                    for PLATFORM, default this one (URL and digests from crates/maos-policy-check/pins.json),
#                    checks the zip digest, extracts the executable, checks ITS digest, and
#                    installs it as DIR/cvc5. Any mismatch deletes what it fetched and exits 1.
#   bundle-sources OUT CACHE
#                    Also uses the network. Writes OUT, one tar with the source of cvc5 and of each library
#                    linked into it (`cvc5.sources` in pins.json, each digest checked), the licence texts and
#                    the relink instructions: what the LGPL asks of whoever ships the executable. Archives
#                    already in CACHE are reused if they are the pinned ones. Equal inputs give equal bytes.
#   verify-cvc5 FILE Check FILE against the pinned executable digest. No network.
#   offline-proof    Run `policy-check` with the network namespace emptied (`unshare -rn`, or the
#                    command in UNSHARE_CMD: hosted Ubuntu 24.04 forbids unprivileged user
#                    namespaces, so CI sets `UNSHARE_CMD="sudo -E unshare -n"`) over a planted
#                    forbidden permit and require the counterexample (exit 10) and no secret in
#                    the output. Needs POLICY_CHECK_CVC5 and a built tool (POLICY_CHECK
#                    names it; default target/debug/maos-policy-check).
#
# Planted red for the offline claim: make the tool resolve a name or open a socket; under
# `unshare -rn` the run then fails instead of returning exit 10.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PINS="$ROOT/crates/maos-policy-check/pins.json"

platform_key() {
  local os arch
  os="$(uname -s | tr '[:upper:]' '[:lower:]')"
  arch="$(uname -m)"
  case "${os}-${arch}" in
    darwin-arm64) echo "macos-aarch64" ;;
    *) echo "${os}-${arch}" ;;
  esac
}

PLATFORM=""

pin() { # pin <field> -> value for $PLATFORM, default this platform
  python3 - "$PINS" "${PLATFORM:-$(platform_key)}" "$1" <<'PY'
import json, sys
pins = json.load(open(sys.argv[1]))
platform = pins["cvc5"]["platforms"].get(sys.argv[2])
if platform is None:
    sys.exit("no cvc5 executable is pinned for " + sys.argv[2])
print(platform[sys.argv[3]])
PY
}

sha256_of() { sha256sum "$1" | cut -d' ' -f1; }

case "${1:-}" in
  fetch-cvc5)
    dir="${2:?usage: fetch-cvc5 DIR [PLATFORM]}"
    PLATFORM="${3:-}"
    mkdir -p "$dir"
    # A cached copy is reused only if it is the pinned executable; otherwise it is fetched again.
    if [ -f "$dir/cvc5" ] && [ "$(sha256_of "$dir/cvc5")" = "$(pin executable_sha256)" ]; then
      echo "reusing $dir/cvc5 (pinned digest)"
      exit 0
    fi
    work="$(mktemp -d)"
    trap 'rm -rf "$work"' EXIT
    url="$(pin url)"
    curl --fail --silent --show-error --location --retry 5 --retry-all-errors --output "$work/cvc5.zip" "$url"
    if [ "$(sha256_of "$work/cvc5.zip")" != "$(pin archive_sha256)" ]; then
      echo "the downloaded archive is not the pinned one ($url)" >&2
      exit 1
    fi
    unzip -q -o "$work/cvc5.zip" "$(pin executable)" -d "$work/x"
    if [ "$(sha256_of "$work/x/$(pin executable)")" != "$(pin executable_sha256)" ]; then
      echo "the executable inside the archive is not the pinned one" >&2
      exit 1
    fi
    install -m 0755 "$work/x/$(pin executable)" "$dir/cvc5"
    echo "installed $dir/cvc5 sha256 $(sha256_of "$dir/cvc5")"
    ;;
  bundle-sources)
    out="${2:?usage: bundle-sources OUT CACHE}"
    cache="${3:?usage: bundle-sources OUT CACHE}"
    mkdir -p "$cache"
    work="$(mktemp -d)"
    trap 'rm -rf "$work"' EXIT
    top="$work/maos-cvc5-sources"
    mkdir -p "$top/sources" "$top/licenses"
    python3 -c '
import json, sys
for source in json.load(open(sys.argv[1]))["cvc5"]["sources"]:
    print(source["sha256"], source["file"], source["url"], sep="\t")
' "$PINS" > "$work/list"
    test -s "$work/list"
    while IFS=$'\t' read -r digest file url; do
      if [ ! -f "$cache/$file" ] || [ "$(sha256_of "$cache/$file")" != "$digest" ]; then
        curl --fail --silent --show-error --location --retry 5 --retry-all-errors --output "$work/fetched" "$url"
        if [ "$(sha256_of "$work/fetched")" != "$digest" ]; then
          echo "the downloaded source is not the pinned one ($url)" >&2
          exit 1
        fi
        mv "$work/fetched" "$cache/$file"
      fi
      cp "$cache/$file" "$top/sources/$file"
    done < "$work/list"
    cp "$ROOT"/packaging/licenses/* "$top/licenses/"
    mv "$top/licenses/cvc5-RELINK.md" "$top/README.md"
    cp "$PINS" "$top/pins.json"
    chmod -R u=rwX,go=rX "$top"
    tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner --format=ustar -C "$work" -cf "$out" maos-cvc5-sources
    echo "bundled $(wc -l < "$work/list") sources in $out sha256 $(sha256_of "$out")"
    ;;
  verify-cvc5)
    file="${2:?usage: verify-cvc5 FILE}"
    if [ "$(sha256_of "$file")" != "$(pin executable_sha256)" ]; then
      echo "$file is not the pinned cvc5 executable" >&2
      exit 1
    fi
    echo "$file matches the pinned digest"
    ;;
  offline-proof)
    : "${POLICY_CHECK_CVC5:?set POLICY_CHECK_CVC5 to the pinned cvc5}"
    tool="${POLICY_CHECK:-$ROOT/target/debug/maos-policy-check}"
    work="$(mktemp -d)"
    trap 'rm -rf "$work"' EXIT
    cat > "$work/policy.cedar" <<'CEDAR'
permit(principal == Operator::Actor::"operator:single-bearer",
       action == Operator::Action::"spirit.pause", resource);
permit(principal == Operator::Actor::"operator:single-bearer",
       action == Operator::Action::"approval.approve", resource);
CEDAR
    cat > "$work/matrix.cedar" <<'CEDAR'
@matrix("forbidden")
permit(principal, action == Operator::Action::"approval.approve", resource)
  when { context.actor_kind == "single_bearer" };

@matrix("approved")
permit(principal == Operator::Actor::"operator:single-bearer",
       action == Operator::Action::"spirit.pause", resource);
CEDAR
    # No interface but a down loopback: any connect or name lookup fails.
    set +e
    # shellcheck disable=SC2086  # UNSHARE_CMD is a command line on purpose
    MAOS_SENTINEL_SECRET="offline-proof-sentinel-do-not-print" \
      ${UNSHARE_CMD:-unshare -rn} "$tool" analyse \
        --policy "$work/policy.cedar" \
        --matrix "$work/matrix.cedar" \
        --matrix-sha256 "$(sha256_of "$work/matrix.cedar")" \
        > "$work/out.json" 2> "$work/err.txt"
    code=$?
    set -e
    if [ "$code" -ne 10 ]; then
      echo "expected the counterexample (exit 10) without a network, got exit $code" >&2
      cat "$work/out.json" "$work/err.txt" >&2
      exit 1
    fi
    if grep -q "offline-proof-sentinel" "$work/out.json" "$work/err.txt"; then
      echo "the secret reached the output" >&2
      exit 1
    fi
    echo "offline proof ok: $(cat "$work/out.json")"
    ;;
  *)
    echo "usage: $0 fetch-cvc5 DIR [PLATFORM] | bundle-sources OUT CACHE | verify-cvc5 FILE | offline-proof" >&2
    exit 2
    ;;
esac
