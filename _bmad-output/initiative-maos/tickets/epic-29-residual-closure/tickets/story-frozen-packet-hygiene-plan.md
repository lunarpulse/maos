---
title: "Frozen packet hygiene"
type: feature
ticket: 2
created: '2026-12-10'
status: done
baseline_revision: 'b428daae2ba455a52313321c0aae750f4a68cc71'
risk: medium
review: light
review_source: pinned
---

# 29.2 — Frozen packet hygiene

Closure (2026-12-10): done by operator standing delegation after a lenient subagent risk check (29.1 DONE-OK, 29.2 DONE-OK, 29.3 DONE-WITH-RISK, 29.4 DONE-WITH-RISK, 29.5 DONE-WITH-RISK, 29.6 DONE-WITH-RISK; no must-fix), at the level of local candidate implementation and recorded local evidence; residuals in the retrospective register are accepted for carry-forward.

Done under 2026-12-06 local-evidence ruling (extending the 2026-11-21 ruling), not new hosted or paid evidence; candidate unmerged; v1.1.0 tag, release approval, hosted/macOS legs and exact-landing-revision review deferred. [Integrated verification](../epic-29-residual-closure.md#residual-closure).

Implement [the four acceptance criteria](story-frozen-packet-hygiene.md) for Epic 29 R2. Local, offline, no credentials or provider execution. A different packet digest is not a different evaluation result. Leave 28.4 blocked. No new dependencies, features, gates, kernel changes or WIT. No release, recalibration or label/exposure clearance.

## Ruled choices

| Decision | Options | Operator ruling, 2026-12-10 | Evidence |
|---|---|---|---|
| D29-02, provenance | Deliberate byte-level re-freeze / retain session references | Re-freeze only affected basis references; preserve other bytes. | Five affected files of six; strict loaders bind raw bytes. |
| D29-02a, custody | Reference immutable pre-change commit and paths / duplicate dirty originals into the current tree | Use the existing Git objects as the historical material. Keep them reachable and hash-verifiable, with **no active caller or dual-hash acceptance**. | 28.4 plan, “Approved local refreeze” (line 124); copies would republish the locators. |
| D29-02b, floor records | Use basenames plus existing three digests / replace with archive-relative directory layout | Use basenames, retain the outside-Git qualification and all three distinct role/hash pairs; no private directory is needed to validate the floor. | Butler reader validates evidence text, not the archive location. |

## Exact packet ledger and binding inventory (AC1–2)

Base is the full commit in frontmatter; original directory tree object `008582d6ac4e632358ae1d17b1d15422eaf9c24c`. Prior-art search: `git branch -a`, `git worktree list`, and `git log --all --not HEAD -- tests/fixtures/spirit-eval-28-4 spirits/butler/eval/floors.toml` (no exclusive commits on those paths). The E28 integration branch already has the v2/v3 refreeze; do not rebuild that work.

The hashes below were computed on raw bytes in memory, not from a proposed commit. In the affected `basis` strings replace **only** the oracle note URI (two spellings) with `private synthetic oracle proposal`, the freeze-checkpoint URI **including its line selector** with `private operator freeze checkpoint`, and the Nash revision draft URI with `private Nash revision draft`. Preserve all surrounding text, punctuation, spaces, ordering and final newlines; do not pretty-print JSON. The strings describe private sources, not evidence of independent labeling. Directory: `tests/fixtures/spirit-eval-28-4/`.

| File | Original raw SHA-256 | Portable raw SHA-256 | Use after landing |
|---|---|---|---|
| hello.json | `b52a3558e67dc097a7119d4fa6c16c664685409c3006141a7a3ed4e3ba9c3298` | `96a55aa9161559175a17c5919a9b66bc52f5e54800230375edec5c48d12f9e10` | Portable derivative of superseded source; never score. |
| hello-v2.json | `23cef61047a5792298a489f8f71557958913ceacd9a25dfb73c6392de82f7064` | `23cef61047a5792298a489f8f71557958913ceacd9a25dfb73c6392de82f7064` | Active, byte-identical. |
| mira.json | `c7978fcf8a223222afd5b9577a61d777b61e68b686d32437c991fce91ebd0ce4` | `67520620ec30783e00d0274cd9d555bf98700d9c272047b83aefbdced30ee1ab` | Active. |
| nash.json | `ccfa074b1ea7bf8e70552a4229ce7e4e4ebee82de7cdcbe6a73f69001129d87a` | `37d96bfc36fa6fb374f1900655287d119ea67eeaaa770051529f34f7e364d20c` | Portable derivative of superseded PS-ops/1; comparison only. |
| nash-v3.json | `d2122f15e81220b753235c0ee93841c8f47f266cb701280f3322a2156e7858e2` | `715c25e0d3c13ba832c109a74f6d2824251754ebebb215f06fb2b98d50d4c4fd` | Active PS-ops/2. |
| orchestrator.json | `0a26eb2215a94eee3b2098021b742ac13ec8bdba74615dc58b30764f00833e08` | `9efca0f2c6d91dfef84f1d3e0c224f8f87322cb802a76ed82163126cdf1acad2` | Active; not the packet measured by r2/r3. |

Full hash, eight-character prefix and fixture-path search at base found the following (line numbers at that commit). Keep historical citations historical; append a dated custody addendum to the 28.4 plan, not a global search-and-replace.

- `crates/maos-bench/src/spirit_replay.rs:49–51` Orchestrator bytes/pin; `spirit_replay/mira.rs:30–31` Mira; `spirit_replay/admission.rs:9–13` and `spirit_replay/hello_nash.rs:28–37` Hello v2 and Nash v3 in **both** loaders. Bench replay tests live inside the lib modules. Leave template hashes alone; collection compares admitted corpus SHA at `spirit_replay/collection.rs:419`, archive verification at `spirit_replay/archive.rs:480`; they inherit current pins, not an alternate admissible digest. Preserve logical schema/label versions; raw corpus SHA distinguishes byte revisions.
- `crates/maos-bin/tests/eval_spirit_replay_28_4.rs:568,590`: embedded fixture and synthetic admission SHA; change the latter. `spirits/nash/tests/phrasing_baseline_28_4.rs:40–49,388,652`: current PS-ops/2 and comparison PS-ops/1 pins. Rebind comparison to its **portable derivative**, say so in its name/message; custody of the actual historical PS-ops/1 is checked independently at the base revision. `spirits/orchestrator/tests/ambiguity_baseline_28_4.rs:52–54,91–92` reads fixture but hashes **template**; `spirits/mira/tests/signal_baseline_28_4.rs:38` reads fixture without a raw pin; `crates/maos-spirit-hello/tests/intro_baseline_28_4.rs:192` includes unchanged Hello v2. Exercise them; do not invent pins in these readers.
- `story-other-spirits-prompts-and-evals-plan.md` in the 28.4 ticket directory: line 80 (four original hashes), 134–135 (Hello v2/Nash v3), 32,124,137 (active vs superseded custody), 148 (historical plant), 197–243 (live evidence), 266 (residual). Date/scope the new current-packet table separately; unchanged text describing byte-identical older snapshots, including prose embedded in Hello v2/Nash v3, refers to those files **at the old freeze**, not the portable derivatives. Neither archived v6 story copy pins these hashes. No 28.4 packet path/hash in `tests/corpora/MANIFEST.toml` or xtask: its Mira/Nash safety corpus, Butler class corpus and Orchestrator halt corpus at 70,136,155 are different datasets. Do not change them, add entries, or re-pin cassettes.

**Correction to the evidence citation:** `ace7efc9…` is the **v1-template r2 private admission**, not the v2 run or corpus. Both runs used the original `0a26eb22…` packet. Record the base commit, relative filename and full original hash alongside both historical rows. In a full local clone `git show <base>:tests/fixtures/spirit-eval-28-4/orchestrator.json | sha256sum` must reproduce that hash; same command for all six old files. Use the historical revision for historical offline replay, never a permissive current-reader fallback. Fail custody verification if the base object cannot be read. No need to access or publish private archives.

| Existing measured run | Private admission SHA-256 | Retained archive SHA-256 | Disposition |
|---|---|---|---|
| r2, template v1 | `ace7efc923a21b477124503ea7fd49414b3d73904c4be8f2c174152be89a5025` | `6c9968e26673de9a8e24f19acacd40ff1a152fa3a4d2e24c1f461f236d917d32` | Both pins missed floors. |
| r3, template v2 | `f5f2a9a027aa58271dfaf708934cb5cc0a55c3d54141edb637258250b02082e3` | `9703e749d8b719f88156badbb561770592a4f20bd98acb6054968990f78011f5` | Same 24 rows × 2 pins; verified floor miss, not a fresh holdout. |

## Butler floor parser (AC3)

`xtask/src/eval_report.rs:2569,684–698` compares the run's named floors with `maos_bench::halt_eval::resolved_floors`; `crates/maos-bench/src/halt_eval.rs:344–349,549–561` reads the class TOML, deserializes `FloorRecord` and applies it (absent record falls back to spec minima: **not** a successful test of this change). `crates/maos-eval/src/halt_replay.rs:197–224` requires nonblank evidence fields including `result_file`, positive k and lowercase 64-hex prompt SHA. `spirits/butler/tests/halt_live_baseline_28_2.rs:158–176` additionally requires `sha256:` in the string. Neither Butler path opens the private result file. The Researcher judge's relative-path and file verification is a different reader.

In `spirits/butler/eval/floors.toml:10,32,47,62` correct the explanatory comment and remove only the path prefix before `butler.report.json`. Preserve the line's three labeled artifacts and digests: report `39ed4fc3606548c65355831ec7e8cab55173a16029d743c5031af35b05d0f3a2`, results `dc2468ee95fa0aae6415dd92966ec3d43dfbcd7017651c81490e97a715aa2651`, job log `b7d946cb298b8243699fe5c2eb24273453ef4d50b794934fcf42d94ed451a681`. Preserve floors 0.90/0.90/0.85 in file order and every other parsed value.

## Tracked-file sweep (AC4)

[Complete per-file hit list, matching-line counts and disposition](frozen-packet-hygiene-sweep.tsv): **2,644 tracked text files, 210,154 matching lines** at the base commit, no ignored workspace/session contents. Reproduce exact locations locally from root (print only names/line numbers, never matching text):

```sh
rx='/ho''me/|\.omp''-sessions|dev''_ws|lo''cal://|ag''ent://'
git grep -InE "$rx" b428daae -- | cut -d: -f2,3
```

Use the same search on the landing index (`--cached` in place of the revision); reconcile by **location and class**, not just total count. A new real machine/session reference in changed material fails, even if another one disappears. No bulk edits to historical evidence. Owner, reason and follow-through for each TSV code:

| Code | Files | Owner and disposition |
|---|---:|---|
| F | 6 | 29.2 builder: remove from five affected JSONs and Butler TOML; expect zero matches there. |
| P | 1 | 29.2 builder: replace the residual's literal scheme example with neutral prose in 28.4 plan; preserve dated evidence, classify historical notes there, and add the custody ledger. |
| H | 2,617 | Originating evidence/document owners: inherited `_bmad-output` records and spike logs, including migration copies and old planning prose. Keep as dated evidence; provenance redaction requires separate owner review before republication. Not an exemption for new text. |
| W | 8 | Dev-environment owners (five container files), DSA example owner (one handoff), WASM spike owner (two ladder scripts): retain parameterized container conventions; concrete workspace examples and historical launcher defaults require owner portability cleanup before reuse. Do not change unrelated runtime configuration here. |
| T | 12 | Owning crate/test, packaging, workflow or example maintainers: retain synthetic home/endpoint fixtures, scratch-root composition and standard Linuxbrew prefix. Not a pointer to the operator's private evidence. |

## Landing tasks and negative controls

1. **AC1 — byte custody.** From the base, independently `sha256sum` each original and each candidate. Compare parsed JSON after excluding `basis`, and verify the exact raw byte transform above; compare Hello v2 unmodified. Plant a one-character oracle or tuning change even with a freshly computed candidate hash: semantic comparison must fail. Restore and obtain six ledger matches. Retain old objects, not a second copy of locators in the new tree.
2. **AC2 — admission.** Move current pins together, append historical provenance, then exercise actual strict loaders with new bytes. For each changed active corpus plant old pin/new bytes and one-byte-modified bytes/new pin; require specific digest refusal **before** archive reading/scoring. Also present old admission against the current plan; reject corpus mismatch without collecting. A digest match alone is not permission to score blocked stages. Run `cargo test --locked --offline -p maos-bench --lib spirit_replay` and `cargo test --locked --offline -p maos-bin --test eval_spirit_replay_28_4`. Run the four targeted Spirit baselines with `cargo test --locked --offline -p PACKAGE --test TARGET`: `orchestrator/ambiguity_baseline_28_4`, `maos-spirit-hello/intro_baseline_28_4`, `mira/signal_baseline_28_4`, `nash/phrasing_baseline_28_4`. Confirm old historical SHA independently for all six.
3. **AC3 — evidence content.** Compare each parsed TOML row to base after removing only the original prefix; assert all three basename/hash pairs, not just one `sha256:` substring. Plant a swapped results/log hash (must fail new custody assertion) and blank `result_file` (must fail reader); restore. Run `cargo test --locked --offline -p butler --test halt_live_baseline_28_2` without a mounted private archive. No legacy parser weakening.
4. **AC4 — hygiene and shared exit.** Plant a session URI in a disposable candidate document and ensure the landing scan flags the new location even with unchanged file count. Restore; record classified diff from inventory. Add **one** case to `crates/maos-bin/tests/residual_closure_29.rs`: use/factor the 28.4 CLI fixture-admission witness, pass the current synthetic Orchestrator binding, then change one byte and retain the trusted pin; distinguish digest refusal from missing credentials or ordinary floor failure. No nested Cargo, alternate parser, network, or genuine score. Run `cargo test --locked --offline -p maos-bin --test residual_closure_29`. Log commands, revision, plant failures and restored results separately from historical results.

## Forecast and review

Light independent review: fixture metadata, existing bindings and local test witnesses only. CODEOWNERS' special cassette rule does not cover these paths. Existing 28.4 admission requirements remain unchanged; this is **not** re-admission of holdout evidence. Stop on a proposed label, template, admission-rule or floor change; none is authorized. No live checks. Forecast from reading the loaders, pin sites, parsers and CLI witnesses: **+0 kernel LOC (+0.000 kLOC)**, 22,919 tokei, 81 below 23,000 alarm; **+0.020–0.090 test/harness kLOC**, near-zero production net (literal replacements), aggregate about 289.064–289.134 kLOC versus measured 289.044. TSV/Markdown/JSON are not Rust growth. Prebuilt `check-kernel-baseline` passed (29,326 pinned physical lines; distinct from tokei); `kloc-check` passed. At landing run both prebuilt gates with `--json`, compare actuals. No pin/HISTORY churn for unchanged kernel. No prototype, cargo run, hosted CI or provider call as planning evidence.

## Implementation Notes

- **What/where.** Five `tests/fixtures/spirit-eval-28-4/*.json` `basis` strings re-frozen by the exact authorized transform (Hello v2 byte-identical); all six ledger digests reproduce at the base revision and in the tree. Pins moved together in `crates/maos-bench/src/spirit_replay.rs` (Orchestrator), `spirit_replay/mira.rs`, `spirit_replay/admission.rs` and `spirit_replay/hello_nash.rs` (Nash v3), `spirits/nash/tests/phrasing_baseline_28_4.rs` (current plus the PS-ops/1 comparison, renamed as a portable derivative), and the synthetic admission digest in `crates/maos-bin/tests/eval_spirit_replay_28_4.rs`. No old pin is accepted anywhere. `spirits/butler/eval/floors.toml` `result_file` now starts at the basename with all three digests intact; the explanatory comment was corrected. The 28.4 plan has a dated custody addendum and a neutral residual sentence.
- **Tests added.** Bench-lib: old pin plus one-byte tamper refused on digest (Orchestrator, Mira) and superseded Nash digest not admissible. New module `crates/maos-bin/tests/residual_closure_29/frozen_packet_hygiene_29_2.rs` (five tests: ledger and transform against `git show` at base, semantic-edit control, Butler floor pairs, changed-file scan, current admission via `admit_collection` with old pin, one-byte tamper and tampered admission). The module is not registered here; the orchestrator adds its `#[path]` line to the root.
- **Evidence (observed, offline).** `-p maos-bench --lib spirit_replay` 81 passed; `-p maos-bin --test eval_spirit_replay_28_4` 15; ambiguity 3, intro 14, signal 15, phrasing 15, `-p butler --test halt_live_baseline_28_2` 8, all passed. Module run through a temporary root (removed): 5 passed.
- **Plants (single batch, hash-restored).** one-character Mira content edit -> ledger test fails; swapped results/log hash -> floor test fails; blank `result_file` -> two halt_live_baseline tests fail; Orchestrator and Mira pins reverted/changed -> bench tests fail; session URI added to a fixture -> scan and ledger tests fail. All restored; green rebuild after.
- **Residuals.** Sweep TSV dispositions unchanged (H/W/T retained, owner-routed); no CLI record-mode case was added (the library admission witness is used instead, per the no-record-mode rule). 28.4 stays blocked; no measurement, label or floor change.
- **Review.** Round 0; light review pending.

### Round 1 (review correction)

- The module no longer embeds the removed session references: the transform finds them in the base object at test time. The hygiene scan now covers this module and the other changed test and source files as well as the fixtures and floors.
- The module is registered in the exit root; `cargo test --locked --offline -p maos-bin --test residual_closure_29` passed 9/9.
- Plants (hash-restored): swapped Butler results hash, swapped artifact name and a session reference in a test source each failed the exit.

### Change log

- 2026-12-10: round 1 correction (derived references, wider scan, exit registration).
