#!/usr/bin/env bash
# Story 28.3 (operator ruling R1) - record a Researcher batch LOCALLY and write its `local-record` receipts.
#
#   MAOS_BIN=<built maos> [XTASK_BIN=<built xtask>] scripts/e28_local_record_researcher.sh OUT [K]
#   MAOS_BIN=<built maos>  XTASK_BIN=<built xtask>  scripts/e28_local_record_researcher.sh --judge-only OUT [K]
#
# Run from the repository root. OUT is a NEW directory below the root (relative path, no `..`; for example
# `target/e28-local/run1`, which git ignores). K defaults to 5 (1..10). The caller exports the provider
# credentials; this script sources nothing and never prints the environment.
#
# Full mode runs K sequential survey recordings (`maos eval distill --class researcher`,
# MAOS_INFERENCE_MODE=record), keeps each stdout line as one measurement (exit 0/1 with exactly one result line;
# exit > 1, or exit 1 without a line, stops the batch), and writes one `maos.eval.dispatch/v1` receipt per
# invocation to researcher.dispatch.jsonl with event `local-record`: run id, ordinal, k, the git HEAD and a
# clean-worktree flag, argv, UTC start/end, the sha256 of the maos binary, `uname -srm`, and the sha256 of the
# recording, the result line and the retained stdout/stderr. Nothing is retried. With XTASK_BIN it then checks
# the whole set with `eval-report --structure-only --provenance local-record` and, only if all K repeats are
# structurally valid, runs the judge-only leg (`--cassette <repeat 1> --judge-repeat K`) and writes its receipt.
# Without XTASK_BIN it stops after recording and prints the next command (`--judge-only`, which does the same
# structure check first).
#
# The receipts are operator-run local evidence. They are never GitHub-authenticated and never claim to be.
set -euo pipefail

die() { echo "e28_local_record_researcher: $*" >&2; exit 2; }

sha256_of() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}
sha256_text() {
  if command -v sha256sum >/dev/null 2>&1; then printf '%s' "$1" | sha256sum | cut -d' ' -f1; else printf '%s' "$1" | shasum -a 256 | cut -d' ' -f1; fi
}
now() { date -u +%Y-%m-%dT%H:%M:%SZ; }

mode=full
if [ "${1:-}" = "--judge-only" ]; then mode=judge; shift; fi
[ "$#" -ge 1 ] && [ "$#" -le 2 ] || die "usage: [--judge-only] OUT [K] (see the header)"
out="$1"
K="${2:-5}"

# A bare name is resolved through PATH once, then every check, digest and execution uses the same absolute,
# symlink-resolved path.
resolve_exec() {
  local p="$1" r
  [ -n "$p" ] || die "$2 is not set"
  case "$p" in */*) ;; *) p=$(command -v -- "$p") || die "$2 does not name an executable" ;; esac
  case "$p" in */*) ;; *) die "$2 does not resolve to a file path" ;; esac
  r=$(readlink -f -- "$p") || die "$2 cannot be resolved"
  case "$r" in /?*/*) ;; *) die "$2 does not resolve to an absolute file path" ;; esac
  [[ "$r" =~ ^[A-Za-z0-9._/+-]+$ ]] || die "$2 must resolve to a plain path (letters, digits, . _ / + -)"
  [ -f "$r" ] && [ -x "$r" ] || die "$2 is not an executable regular file"
  printf '%s' "$r"
}
MAOS_BIN=$(resolve_exec "${MAOS_BIN:-}" MAOS_BIN)
[[ "$out" =~ ^[A-Za-z0-9._/-]+$ ]] || die "OUT must be a plain relative path"
case "/$out/" in /../*|*/../*|/./*|*/./*|//*) die "OUT must be relative, without '.' or '..' components" ;; esac
[[ "$out" != /* ]] || die "OUT must be relative to the repository root"
[[ "$K" =~ ^[0-9]+$ ]] && [ "$K" -ge 1 ] && [ "$K" -le 10 ] || die "K must be an integer in 1..10"
if [ -n "${XTASK_BIN:-}" ]; then XTASK_BIN=$(resolve_exec "$XTASK_BIN" XTASK_BIN); fi

# The worktree state, fail closed: git's own exit status decides, never an empty output. Only the batch's output
# directory is excluded.
tree_state() {
  local status
  status=$(git status --porcelain -- . ":(exclude)$out") || die "git status failed"
  if [ -z "$status" ]; then echo true; else echo false; fi
}
current_head() {
  local h
  h=$(git rev-parse HEAD) || die "git rev-parse HEAD failed"
  [[ "$h" =~ ^[0-9a-f]{40}$ ]] || die "git HEAD is not a 40-hex commit id"
  printf '%s' "$h"
}

host=$(uname -srm)
maos_sha=$(sha256_of "$MAOS_BIN")
results="$out/researcher.results.jsonl"
dispatch="$out/researcher.dispatch.jsonl"
survey1="$out/researcher-live.1.json"
batch="$out/researcher.batch.env"

# The batch facts are written once, before anything is recorded, and the judge-only leg reuses them.
if [ "$mode" = full ]; then
  [ ! -e "$out" ] || die "OUT already exists: a batch is never appended to or overwritten"
  head=$(current_head)
  clean=$(tree_state)
  run_id="local-$(date -u +%Y%m%dT%H%M%SZ)"
  mkdir -p "$out"
  printf 'run_id=%s\nhead=%s\nclean=%s\nmaos_sha256=%s\nhost=%s\nrepeats=%s\n' \
    "$run_id" "$head" "$clean" "$maos_sha" "$host" "$K" > "$batch"
else
  [ -f "$batch" ] || die "no $batch: --judge-only continues a batch this script recorded"
  [ -n "${XTASK_BIN:-}" ] || die "--judge-only needs XTASK_BIN (the structure check gates the paid judge leg)"
  batch_value() { sed -n "s/^$1=//p" "$batch" | head -n 1; }
  run_id=$(batch_value run_id); head=$(batch_value head)
  [ "$(batch_value maos_sha256)" = "$maos_sha" ] || die "MAOS_BIN is not the binary that recorded this batch"
  [ "$(batch_value host)" = "$host" ] || die "this is not the host that recorded this batch"
  [ "$(batch_value repeats)" = "$K" ] || die "K is not the batch's repeat count"
  [ "$(current_head)" = "$head" ] || die "git HEAD moved since this batch was recorded"
  [ ! -e "$out/researcher.judge-only.claim" ] && [ ! -L "$out/researcher.judge-only.claim" ] \
    || die "a paid judge-only attempt was already claimed for this batch (never rerun)"
  [ ! -e "$out/researcher.judge-only.dispatch.json" ] || die "this batch already has a judge-only leg"
fi

record_surveys() {
  : > "$results"
  : > "$dispatch"
  local i rc before after cassette stdout stderr line started ended inv_clean
  for i in $(seq 1 "$K"); do
    rc=0
    cassette="researcher-live.$i.json"
    stdout="researcher.invocation.$i.stdout.json"
    stderr="researcher.invocation.$i.stderr.log"
    before=$(( $(wc -l < "$results") ))
    [ "$(current_head)" = "$head" ] || die "git HEAD moved during the batch"
    inv_clean=$(tree_state)
    started=$(now)
    MAOS_INFERENCE_MODE=record MAOS_REPLAY_CASSETTE="$out/$cassette" \
      "$MAOS_BIN" eval distill --class researcher > "$out/$stdout" 2> "$out/$stderr" || rc=$?
    ended=$(now)
    cat "$out/$stderr" >&2
    cat "$out/$stdout" >> "$results"
    after=$(( $(wc -l < "$results") ))
    if [ "$rc" -gt 1 ]; then
      echo "e28_local_record_researcher: repeat $i exited $rc" >&2
      exit "$rc"
    fi
    if [ "$rc" -eq 1 ] && [ "$after" -le "$before" ]; then
      echo "e28_local_record_researcher: repeat $i exited 1 without a result line (a refusal, not a floor miss)" >&2
      exit 1
    fi
    if [ "$((after - before))" -ne 1 ]; then
      echo "e28_local_record_researcher: repeat $i emitted $((after - before)) result lines, expected exactly 1" >&2
      exit 1
    fi
    if [ ! -s "$out/$cassette" ]; then
      echo "e28_local_record_researcher: repeat $i left no survey recording at $out/$cassette" >&2
      exit 1
    fi
    line=$(tail -n 1 "$out/$stdout")
    # Every value is a number, a hex digest, a UTC stamp or a plain path (validated above): printed, not templated.
    printf '{"schema":"maos.eval.dispatch/v1","class":"researcher","run_id":"%s","run_attempt":1,"ordinal":%s,"repeats":%s,"event":"local-record","sha":"%s","clean_worktree":%s,"exit_code":%s,"argv":["%s","eval","distill","--class","researcher"],"started_utc":"%s","ended_utc":"%s","maos_sha256":"%s","host":"%s","cassette":"%s","cassette_sha256":"%s","result_line_index":%s,"result_line_sha256":"%s","evidence":{"stdout":"%s","stdout_sha256":"%s","stderr":"%s","stderr_sha256":"%s"}}\n' \
      "$run_id" "$i" "$K" "$head" "$inv_clean" "$rc" "$MAOS_BIN" "$started" "$ended" "$maos_sha" "$host" \
      "$out/$cassette" "$(sha256_of "$out/$cassette")" \
      "$after" "$(sha256_text "$line")" \
      "$stdout" "$(sha256_of "$out/$stdout")" \
      "$stderr" "$(sha256_of "$out/$stderr")" \
      >> "$dispatch"
  done
}

structure_args=(eval-report --structure-only --provenance local-record --root . --cassettes "$out"
  --results "$results" --dispatch "$dispatch" --repeats "$K" --run-id "$run_id" --run-attempt 1)

judge_leg() {
  local rc=0 started ended inv_clean
  local jout="$out/researcher.judge-only.json" jerr="$out/researcher.judge-only.stderr.log"
  local jcas="$out/researcher-judge.json" jrec="$out/researcher.judge-only.dispatch.json"
  local claim="$out/researcher.judge-only.claim" p
  [ ! -e "$claim" ] && [ ! -L "$claim" ] || die "a paid judge-only attempt was already claimed for this batch (never rerun)"
  # Every destination is created by this run: a pre-existing file or symlink is refused, never followed.
  for p in "$jout" "$jerr" "$jcas" "$jrec"; do
    if [ -e "$p" ] || [ -L "$p" ]; then die "refusing the pre-existing judge destination $p"; fi
  done
  [ "$(current_head)" = "$head" ] || die "git HEAD moved since this batch was recorded"
  inv_clean=$(tree_state)
  # Atomic claim BEFORE the paid call; it stays on failure, so a paid judge is never run twice.
  mkdir "$claim" 2>/dev/null || die "a paid judge-only attempt was already claimed for this batch (never rerun)"
  ( set -o noclobber; : > "$jout"; : > "$jerr" ) || die "cannot create the judge destinations exclusively"
  started=$(now)
  MAOS_INFERENCE_MODE=record MAOS_REPLAY_CASSETTE="$jcas" \
    "$MAOS_BIN" eval distill --class researcher --cassette "$survey1" --judge-repeat "$K" \
    > "$jout" 2> "$jerr" || rc=$?
  ended=$(now)
  cat "$jerr" >&2
  if [ "$rc" -gt 1 ]; then exit "$rc"; fi
  if [ ! -s "$jout" ]; then
    echo "e28_local_record_researcher: the judge-only evaluation produced no result (exit $rc)" >&2
    exit 2
  fi
  ( set -o noclobber
    printf '{"schema":"maos.eval.dispatch/v1","class":"researcher-judge-only","run_id":"%s","run_attempt":1,"repeats":%s,"event":"local-record","sha":"%s","clean_worktree":%s,"exit_code":%s,"argv":["%s","eval","distill","--class","researcher","--cassette","%s","--judge-repeat","%s"],"started_utc":"%s","ended_utc":"%s","maos_sha256":"%s","host":"%s","survey_cassette":"researcher-live.1.json","survey_sha256":"%s","judge_cassette":"researcher-judge.json","judge_sha256":"%s","result":"researcher.judge-only.json","result_sha256":"%s","stderr":"researcher.judge-only.stderr.log","stderr_sha256":"%s"}\n' \
      "$run_id" "$K" "$head" "$inv_clean" "$rc" "$MAOS_BIN" "$survey1" "$K" "$started" "$ended" "$maos_sha" "$host" \
      "$(sha256_of "$survey1")" "$(sha256_of "$jcas")" "$(sha256_of "$jout")" "$(sha256_of "$jerr")" \
      > "$jrec" )
}

if [ "$mode" = full ]; then
  record_surveys
  if [ -z "${XTASK_BIN:-}" ]; then
    echo "recorded $K repeats under $out (run id $run_id). Next, with a built xtask:" >&2
    echo "  MAOS_BIN=$MAOS_BIN XTASK_BIN=<xtask> $0 --judge-only $out $K" >&2
    exit 0
  fi
fi

# Exactly K structurally valid, digest-checked runs, whatever the metrics say; any failure stops before the judge leg.
"$XTASK_BIN" "${structure_args[@]}"
judge_leg
echo "judge-only leg recorded. Report: $XTASK_BIN eval-report --provenance local-record --root . --cassettes $out --results $results --dispatch $dispatch --repeats $K --run-id $run_id --run-attempt 1 --out $out/researcher.report.json" >&2
