#!/usr/bin/env bash
# Story 43.2 — a release build carries no crash point.
#
#   check-release-no-crash-points.sh [ARTIFACT...]   fail if any ARTIFACT holds a crash-point string
#   check-release-no-crash-points.sh --build         build the release artifacts, then check them
#   check-release-no-crash-points.sh --self-test     prove the check fails on a planted hook and passes on a clean file
#
# A crash point exists only under the cargo feature `crash-points`. Its announce string is `crash-point <name>`
# and its names are the points of crash-boundary-manifest.json; a shipped artifact must contain none of them.
# `--build` builds `maos-task-store` and the Host binary with release settings and default features and checks
# the Host binary. A library `.rlib` is not scanned: it carries rustc metadata, which holds doc comments that
# name the points, so a clean build would still match.
set -euo pipefail

POINTS=(
  "task_store.accept.before_commit"
  "task_store.commit.sync_fault"
  "accept.after_store_commit"
  "accept.after_response"
  "migrate.mid_import"
  "audit.append_once.before_commit"
  "audit.append_once.after_commit"
  "audit.append_once.fault"
  "accept.after_marker"
  "rotation.mid_seal_and_after_expiry"
  "claims.retirement_step"
  "attempt.after_begin_commit"
  "attempt.second_begin_commit"
  "dispatch.after_marker"
  "dispatch.after_marker_then_expiry"
  "attempt.second_dispatch_marker_commit"
  "runner.mid_turn"
  "dispatch.assignment_row_fault"
)
ANNOUNCE="crash-point "

scan() {
  local file="$1" found=0 needle
  for needle in "$ANNOUNCE" "${POINTS[@]}"; do
    if grep -a -q -F -- "$needle" "$file"; then
      echo "check-release-no-crash-points: $file contains \"$needle\"" >&2
      found=1
    fi
  done
  return "$found"
}

check_all() {
  local failed=0 file
  for file in "$@"; do
    [ -f "$file" ] || { echo "check-release-no-crash-points: no such artifact: $file" >&2; failed=1; continue; }
    scan "$file" || failed=1
  done
  return "$failed"
}

self_test() {
  local dir; dir="$(mktemp -d)"
  trap 'rm -rf "$dir"' RETURN
  printf 'a clean artifact\n' >"$dir/clean"
  printf 'x\0crash-point task_store.accept.before_commit\0y' >"$dir/planted"
  check_all "$dir/clean"
  if check_all "$dir/planted" 2>/dev/null; then
    echo "check-release-no-crash-points: self-test failed: a planted hook was not found" >&2
    return 1
  fi
  echo "check-release-no-crash-points: self-test passed"
}

case "${1:-}" in
  --self-test) self_test ;;
  --build)
    cargo build --release -p maos-task-store -p maos-bin
    target="${CARGO_TARGET_DIR:-target}/release"
    check_all "$target/maos"
    echo "check-release-no-crash-points: release artifacts carry no crash point"
    ;;
  "") echo "usage: $0 [--build | --self-test | ARTIFACT...]" >&2; exit 2 ;;
  *) check_all "$@"; echo "check-release-no-crash-points: no crash point in $*" ;;
esac
