#!/usr/bin/env bash
# Runner of the ordering model (story 43.1). Needs no network: TLC and the JRE come from FORMAL_TOOLS,
# fetched once by fetch-tools.sh, and are checked against tools.lock on every run.
#
#   run.sh verify-tools   digests of the jar and of the unpacked JRE against tools.lock
#   run.sh check          the correct model: every invariant holds under both configurations
#   run.sh mutants        each row of mutants.tsv: TLC must report the expected invariant violated
#   run.sh reach          delivery done with the checkpoint behind is reachable (AD-10)
#   run.sh map            transition-map.md and the model's actions are one set; no event name twice
#   run.sh selftest       planted controls: the runner must refuse each one
#   run.sh all            all of the above
#
# Environment: FORMAL_TOOLS (default ~/.cache/maos-formal-tools), FORMAL_REPORTS (default $TMPDIR/maos-formal-reports),
# FORMAL_WORKERS (default 4, never above 4).
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=tools.lock
. "$here/tools.lock"
tools="${FORMAL_TOOLS:-$HOME/.cache/maos-formal-tools}"
reports="${FORMAL_REPORTS:-${TMPDIR:-/tmp}/maos-formal-reports}"
workers="${FORMAL_WORKERS:-4}"
if [ "$workers" -gt 4 ]; then workers=4; fi
spec="$here/TaskOrdering.tla"
mutants_table="${FORMAL_MUTANTS:-$here/mutants.tsv}"
map_file="${FORMAL_MAP:-$here/transition-map.md}"
scratch="$(mktemp -d "${TMPDIR:-/tmp}/maos-formal.XXXXXX")"
trap 'rm -rf "$scratch"' EXIT
mkdir -p "$reports"
fail=0
red() { echo "FAIL: $*" >&2; fail=1; }

sha() { sha256sum "$1" | cut -d' ' -f1; }

# The tools are what tools.lock says, every run. A mismatch stops the run before any model is checked.
verify_tools() {
  local jar="$tools/tla2tools.jar" java="$tools/$JRE_DIR/bin/java"
  [ -f "$jar" ] || { echo "verify-tools: $jar missing; run fetch-tools.sh" >&2; return 1; }
  [ -x "$java" ] || { echo "verify-tools: $java missing; run fetch-tools.sh" >&2; return 1; }
  [ "$(sha "$jar")" = "$TLA_SHA256" ] \
    || { echo "verify-tools: tla2tools.jar digest $(sha "$jar") is not the pinned $TLA_SHA256" >&2; return 1; }
  [ "$(sha "$java")" = "$JAVA_BIN_SHA256" ] \
    || { echo "verify-tools: the JRE's bin/java digest is not the pinned $JAVA_BIN_SHA256" >&2; return 1; }
  echo "verify-tools: tla2tools.jar and JRE $JRE_DIR match tools.lock"
}

# tlc <name> <cfg> : runs TLC on a scratch copy of the spec, keeps the log in $reports, sets
#   out (log path), rc, states, distinct, depth, secs, violated (first violated invariant or empty), steps.
tlc() {
  local name="$1" cfg="$2" dir="$scratch/run-$1" t0 t1
  rm -rf "$dir"; mkdir -p "$dir"
  cp "$spec" "$dir/TaskOrdering.tla"; cp "$cfg" "$dir/run.cfg"
  out="$reports/$name.log"
  t0=$(date +%s)
  set +e
  ( cd "$dir" && nice -n 19 "$tools/$JRE_DIR/bin/java" -XX:+UseParallelGC -cp "$tools/tla2tools.jar" \
      tlc2.TLC -workers "$workers" -metadir "$dir/m" -config run.cfg TaskOrdering.tla ) > "$out" 2>&1
  rc=$?
  set -e
  t1=$(date +%s); secs=$((t1 - t0))
  states=$(grep -E 'states generated' "$out" | tail -1 | sed -E 's/^([0-9,]+) states generated.*/\1/' | tr -d ',') || true
  distinct=$(grep -E 'distinct states found' "$out" | tail -1 | sed -E 's/.*, ([0-9,]+) distinct states found.*/\1/' | tr -d ',') || true
  depth=$(grep -E 'depth of the complete state graph' "$out" | sed -E 's/.* is ([0-9]+).*/\1/' | tail -1) || true
  violated=$(grep -E '^Error: Invariant .* is violated' "$out" | head -1 | sed -E 's/^Error: Invariant (.*) is violated.*/\1/') || true
  steps=$(grep -cE '^State [0-9]+:' "$out" || true)
  rm -rf "$dir"
}

# cfg_for <base> <mutant> <overrides|-> <only|-> <drop|-> <outfile>
cfg_for() {
  local base="$here/TaskOrdering-$1.cfg" mut="$2" ov="$3" only="$4" drop="$5" dst="$6" kv
  sed "s/^    Mutant = \"none\"/    Mutant = \"$mut\"/" "$base" > "$dst"
  if [ "$ov" != "-" ]; then
    IFS=',' read -ra pairs <<< "$ov"
    for kv in "${pairs[@]}"; do
      sed -i -E "s/^    ${kv%%=*} = .*/    ${kv%%=*} = ${kv#*=}/" "$dst"
    done
  fi
  if [ "$only" != "-" ]; then
    sed -i '/^INVARIANTS/,$d' "$dst"
    { echo "INVARIANTS"; echo "    $only"; } >> "$dst"
  fi
  if [ "$drop" != "-" ]; then sed -i "/^    $drop\$/d" "$dst"; fi
}

summary() { printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$@" >> "$reports/summary.tsv"; }

check_model() {
  local c
  for c in intake recovery erase; do
    tlc "model-$c" "$here/TaskOrdering-$c.cfg"
    if [ "$rc" -eq 0 ] && grep -q 'No error has been found' "$out"; then
      echo "check $c: all invariants hold; $states states generated, $distinct distinct, depth $depth, ${secs}s"
      summary "model-$c" pass "$states" "$distinct" "$depth" "${secs}s"
    else
      red "check $c: TLC rc=$rc violated='${violated:-}' (see $out)"
      summary "model-$c" fail "${states:-}" "${distinct:-}" "${depth:-}" "${secs}s"
    fi
  done
}

# mutant_row <mutant> <config> <overrides> <expected> <only> <drop> : returns 0 when TLC names <expected>.
mutant_row() {
  local mut="$1" conf="$2" ov="$3" want="$4" only="$5" drop="${6:--}" cfg="$scratch/m.cfg" tag
  tag="mutant-$mut"; [ "$only" = "-" ] || tag="$tag-only-$only"; [ "$drop" = "-" ] || tag="$tag-without-$drop"
  cfg_for "$conf" "$mut" "$ov" "$only" "$drop" "$cfg"
  tlc "$tag" "$cfg"
  if [ -z "$violated" ]; then
    echo "mutant $mut ($conf): NO COUNTEREXAMPLE ($states states): the model is too weak for this fault" >&2
    summary "$tag" no-counterexample "${states:-}" "${distinct:-}" "${depth:-}" "${secs}s"
    return 1
  fi
  if [ "$violated" != "$want" ]; then
    echo "mutant $mut ($conf): violates $violated, expected $want" >&2
    summary "$tag" wrong-invariant:"$violated" "${states:-}" "${distinct:-}" "${depth:-}" "${secs}s"
    return 1
  fi
  echo "mutant $mut ($conf): $violated violated, trace length $steps, $states states generated, ${secs}s"
  summary "$tag" "$violated" "$states" "$distinct" "$steps" "${secs}s"
  return 0
}

table_rows() { grep -v -e '^#' -e '^[[:space:]]*$' "$mutants_table"; }

check_mutants() {
  local mut conf ov want only seen=0 names=""
  while IFS=$'\t' read -r mut conf ov want only; do
    mutant_row "$mut" "$conf" "$ov" "$want" "$only" || red "mutant $mut not caught as expected"
    case "$mut" in plant_*) ;; *) case " $names " in *" $mut "*) ;; *) names="$names $mut"; seen=$((seen + 1));; esac;; esac
  done < <(table_rows)
  # the contract's fifteen, by name, taken from the specification
  local spec_names expected
  spec_names=$(sed -n -e '/^FifteenMutants == {/,/}$/p' -e '/^ReviewMutants == {/,/}$/p' "$spec" | grep -oE '"[a-z_]+"' | tr -d '"' | sort | tr '\n' ' ')
  expected=$(printf '%s\n' $names | sort | tr '\n' ' ')
  if [ "$seen" -ne 18 ] || [ "$spec_names" != "$expected" ]; then
    red "mutants.tsv covers $seen distinct mutants; the specification names eighteen (the contract's fifteen and three added after review) and they must match: spec=[$spec_names] table=[$expected]"
  fi
}

check_reach() {
  local cfg="$scratch/reach.cfg" mut="${1:-none}"
  sed "s/^    Mutant = \"none\"/    Mutant = \"$mut\"/" "$here/TaskOrdering-reach.cfg" > "$cfg"
  tlc "reach-$mut" "$cfg"
  if [ "$violated" = "delivery_never_with_checkpoint_behind" ]; then
    echo "reach: delivery done with the checkpoint behind is reachable in $steps steps ($states states generated, ${secs}s)"
    summary "reach-$mut" reachable "$states" "$distinct" "$steps" "${secs}s"
    return 0
  fi
  echo "reach ($mut): the state 'delivery done, checkpoint behind' is NOT reachable" >&2
  summary "reach-$mut" unreachable "${states:-}" "${distinct:-}" "${depth:-}" "${secs}s"
  return 1
}

# The map lists every action of the specification once, and no event name twice.
check_map() {
  local file="${1:-$map_file}" actions mapped events dups ok=0
  actions=$(grep -oE 'ACTION [a-z_]+' "$spec" | sed 's/ACTION //' | sort -u)
  mapped=$(grep -E '^\| `' "$file" | awk -F'|' '{gsub(/[ `]/,"",$2); print $2}' | sort)
  events=$(grep -E '^\| `' "$file" | awk -F'|' '{gsub(/[ `]/,"",$5); print $5}' | sort)
  if [ "$actions" != "$mapped" ]; then
    echo "map: actions of the specification and rows of the map differ:" >&2
    diff <(echo "$actions") <(echo "$mapped") >&2 || true
    ok=1
  fi
  dups=$(echo "$events" | uniq -d)
  if [ -n "$dups" ]; then echo "map: event name used twice: $dups" >&2; ok=1; fi
  if grep -E '^\| `' "$file" | awk -F'|' '{gsub(/ /,"",$4); gsub(/ /,"",$5); if ($4=="" || $5=="") bad=1} END{exit bad}'; then :; else
    echo "map: a row has no code site or no event" >&2; ok=1
  fi
  [ "$ok" -eq 0 ] && echo "map: $(echo "$actions" | wc -l) actions, each with a code site and a distinct event"
  return "$ok"
}

# Planted controls: each must be REFUSED by the runner. A control that passes is a failure.
selftest() {
  local t="$scratch/selftest"; mkdir -p "$t"
  # 1. a mutant that changes nothing passes TLC; the row check must refuse it
  if mutant_row plant_changes_nothing recovery - any - - 2>/dev/null; then red "selftest: a mutant that changes nothing was accepted"; else echo "selftest: a mutant that changes nothing is refused"; fi
  # 2. weakening an invariant: the mutant that depended on it is no longer caught as expected
  if mutant_row stale_attempt_terminalizes recovery - only_current_attempt_terminalizes - only_current_attempt_terminalizes 2>/dev/null; then
    red "selftest: dropping only_current_attempt_terminalizes still caught its mutant"
  else echo "selftest: dropping an invariant makes its mutant row fail"; fi
  if mutant_row plant_deliver_ignores_terminal recovery - no_delivery_after_terminal - no_delivery_after_terminal 2>/dev/null; then
    red "selftest: dropping no_delivery_after_terminal still caught its plant"
  else echo "selftest: dropping no_delivery_after_terminal makes its row fail"; fi
  # 3. a delivery guard on the checkpoint makes the reachable state unreachable
  if check_reach plant_delivery_waits_for_checkpoint 2>/dev/null; then red "selftest: delivery waiting for the checkpoint was still reachable"; else echo "selftest: a checkpoint guard on delivery fails the independence run"; fi
  # 4. a jar of another digest is refused
  local wrong="$t/tools"; mkdir -p "$wrong"
  ln -s "$tools/$JRE_DIR" "$wrong/$JRE_DIR"
  { cat "$tools/tla2tools.jar"; printf 'x'; } > "$wrong/tla2tools.jar"
  if FORMAL_TOOLS="$wrong" "$here/run.sh" verify-tools >/dev/null 2>&1; then red "selftest: a jar of another digest was accepted"; else echo "selftest: a jar of another digest is refused"; fi
  # 5. a deleted map row is found
  grep -v '^| `crash`' "$map_file" > "$t/map.md"
  if check_map "$t/map.md" 2>/dev/null; then red "selftest: a map without the crash row was accepted"; else echo "selftest: a deleted map row is refused"; fi
  # 6. an event name used twice is found
  sed 's/^\(| `checkpoint` .*\)`checkpoint` | \(E36\)/\1`crash` | \2/' "$map_file" > "$t/map2.md"
  if check_map "$t/map2.md" 2>/dev/null; then red "selftest: a duplicate event name was accepted"; else echo "selftest: a duplicate event name is refused"; fi
}

cmd="${1:-all}"
case "$cmd" in
  verify-tools) verify_tools ;;
  check)   verify_tools; check_model ;;
  mutants) verify_tools; check_mutants ;;
  reach)   verify_tools; check_reach || red "independence check" ;;
  map)     check_map || red "map" ;;
  selftest) verify_tools; selftest ;;
  all)
    verify_tools
    : > "$reports/summary.tsv"
    check_map || red "map"
    check_model
    check_mutants
    check_reach || red "independence check"
    selftest
    ;;
  *) echo "usage: run.sh {verify-tools|check|mutants|reach|map|selftest|all}" >&2; exit 2 ;;
esac
if [ "$fail" -ne 0 ]; then echo "run.sh $cmd: FAILED" >&2; exit 1; fi
echo "run.sh $cmd: OK"
