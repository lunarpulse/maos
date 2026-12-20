#!/usr/bin/env bash
# Read-only measurement script for SCP 2026-11-12 (run from repo root, at HEAD 1acac36e; no git mutation).
set -u
echo "HEAD $(git rev-parse HEAD)"
echo "## evidence files (tracked)"; git ls-files | grep -c -- '-evidence/'
echo "## evidence dirs (distinct *-evidence roots)"; git ls-files | grep -- '-evidence/' | sed -E 's#(.*-evidence)/.*#\1#' | sort -u | wc -l
echo "## by extension"; git ls-files | grep -- '-evidence/' | sed -E 's/.*\.([A-Za-z0-9]+)$/\1/' | sort | uniq -c | sort -rn | head -12
echo "## evidence bytes (tracked blobs, HEAD)"; git ls-files -z | grep -zE -- '-evidence/' | xargs -0 stat -c %s 2>/dev/null | awk '{s+=$1} END{print s}'
echo "## commits since 2026-10-22 (all / non-merge / touching xtask/kloc.toml)"
git log --since=2026-10-22 --oneline | wc -l; git log --since=2026-10-22 --no-merges --oneline | wc -l; git log --since=2026-10-22 --oneline -- xtask/kloc.toml | wc -l
echo "## xtask lines (physical, wc -l)"
echo -n "xtask/src/*.rs root-only: "; cat xtask/src/*.rs | wc -l
echo -n "xtask/src recursive (incl. src/tests/): "; find xtask/src -name '*.rs' -print0 | xargs -0 cat | wc -l
echo -n "xtask/src/tests/kloc_check_tests.rs: "; wc -l < xtask/src/tests/kloc_check_tests.rs
echo -n "xtask/tests/*.rs (integration): "; cat xtask/tests/*.rs | wc -l
echo -n "xtask/tests recursive: "; find xtask/tests -name '*.rs' -print0 | xargs -0 cat | wc -l
echo "## kloc pins"; grep -n -E '^(maos-bin|maos-kernel-core|xtask|_aggregate_hardfail|_aggregate_alarm)\b' xtask/kloc.toml
echo "## check_kernel_baseline::check call sites"; grep -rn 'check_kernel_baseline::check(' xtask/src | grep -v '^xtask/src/check_kernel_baseline.rs'
echo "## other check_kernel_baseline API consumers"; grep -rn 'check_kernel_baseline::' xtask/src | grep -v 'check_kernel_baseline::check(' | grep -v '^xtask/src/check_kernel_baseline.rs'
echo "## kernel_pin_ci_wiring refs"; grep -n 'check-kernel-baseline\|kernel-baseline' xtask/tests/kernel_pin_ci_wiring_20_3a.rs | head -20
echo "## tracker"; wc -lc _bmad-output/implementation-artifacts/sprint-status.yaml
awk '{ if (length($0)>m) {m=length($0); l=NR} } END{print "longest row", m, "line", l}' _bmad-output/implementation-artifacts/sprint-status.yaml
awk 'length($0)>2000' _bmad-output/implementation-artifacts/sprint-status.yaml | wc -l
grep -c 'WAS:' _bmad-output/implementation-artifacts/sprint-status.yaml
echo "## deferred-work"; wc -cl _bmad-output/implementation-artifacts/deferred-work.md; grep -c 'ownerless and open' _bmad-output/implementation-artifacts/deferred-work.md
echo -n "bullets naming ops-stable-perf-runner: "; grep -E '^- ' _bmad-output/implementation-artifacts/deferred-work.md | grep -c 'ops-stable-perf-runner'
echo "## unproven-AC table rows (retro)"; sed -n '329,360p' _bmad-output/implementation-artifacts/epic-20-retro-2026-11-12.md | grep -c '^|'
echo "## cassettes"; ls crates/maos-journey-test/cassettes/*.json crates/maos-journey-test/cassettes/*/*.json 2>/dev/null | wc -l; grep -rho '"provenance": *"[a-z-]*"' crates/maos-journey-test/cassettes | sort | uniq -c
echo "## D-rows / story words (implementation-artifacts)"
cd _bmad-output/implementation-artifacts
ls | grep -E '^(19|20|21)-.*\.md$' | wc -l
echo -n "table rows beginning D (pattern ^\| *\**D): "; cat $(ls | grep -E '^(19|20|21)-.*\.md$') | grep -cE '^\| *\**D'
echo -n "distinct D-(19|20|21)-* ids on table rows: "; cat $(ls | grep -E '^(19|20|21)-.*\.md$') | grep -E '^\|' | grep -oE 'D-(19|20|21)-[A-Za-z0-9.-]+' | sort -u | wc -l
for f in $(ls | grep -E '^20-.*\.md$'); do wc -w < $f; done | sort -n | awk '{a[NR]=$1} END{n=NR; print "epic-20 files",n,"median",(n%2?a[(n+1)/2]:(a[n/2]+a[n/2+1])/2),"min",a[1],"max",a[n]}'
echo -n "retro words: "; wc -w < epic-20-retro-2026-11-12.md
echo -n "ownerless-and-open lines (case-insens): "; grep -ci 'ownerless and open' deferred-work.md
echo -n "words deferred-work: "; wc -w < deferred-work.md
cd ../..
echo "## FR-live binary-derived measurement"; ls scripts/fr_live.py tests/fr-witnesses.toml 2>&1 | head -2
echo -n "test files spawning built binary: "; grep -rlE 'CARGO_BIN_EXE_maos|CARGO_BIN_EXE_maosctl|cargo_bin\(' --include=*.rs crates tests xtask 2>/dev/null | wc -l
