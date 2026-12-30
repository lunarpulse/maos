# Third-party components of `policy-check` (Story 43.12)

Read on 2026-12-25. The cvc5 digests live in `pins.json`; crate checksums live in `Cargo.lock`
(every gate builds with `--locked`). Sources: `https://crates.io/crates/<name>/<version>` for
`cedar-policy`, `cedar-policy-core`, `cedar-policy-formatter` (4.16.0) and `cedar-policy-symcc`
(0.10.0, manifest
`https://raw.githubusercontent.com/cedar-policy/cedar/cedar-policy-symcc-v0.10.0/cedar-policy-symcc/Cargo.toml`);
cvc5 from `https://github.com/cvc5/cvc5/releases/tag/cvc5-1.3.1`. This file records the licences and
the direct closure of the tool; `cargo tree -p maos-policy-check` prints the full one.

## Licences

| Component | Version | Licence | Where it was read |
|---|---|---|---|
| `cedar-policy`, `cedar-policy-core`, `cedar-policy-formatter` | 4.16.0 | Apache-2.0 | `license` field of each crates.io version record |
| `cedar-policy-symcc` | 0.10.0 | Apache-2.0 | `license = "Apache-2.0"` in the packaged `Cargo.toml` |
| cvc5 | 1.3.1 (`git ea1b484`, GCC 11.4.0, built 2025-09-24) | modified BSD (BSD-3-Clause) | `COPYING` in the release zip (sha256 `80db70e4356d36d724054e06c1926846bbf8902f7ef7d0809dbc733cb3e123e2`) |

The cvc5 executable is **not** linked into any MAOS binary: `maos-policy-check` runs it as a child process
after checking its digest. MAOS **does** redistribute it, unmodified: each release carries `maos-cvc5-<target>`
and the deb, rpm, AUR and Homebrew packages install it. Decided by the operator on 2026-12-30: every release
therefore also carries `maos-cvc5-sources.tar` (the sources of cvc5 and the libraries below, the licence texts
and relink instructions, `packaging/licenses/cvc5-RELINK.md`), and every package installs all the licence texts.
Whether this meets each licence for a given use is a question for a lawyer; this file records what is shipped.

The pinned build is the static **non-GPL** zip
(`--show-config`: `glpk: no`, `cryptominisat: no`, `kissat: no`, `gmp: yes`, `poly: yes`,
`editline: yes`; run on the x86_64 executable only, the arm64 one was digested, not run). Its
`COPYING` and `licenses/` directory name these third-party terms:

| Library inside the executable | Licence |
|---|---|
| GMP 6.3.0, LibPoly 0.2.0 | LGPL-3.0 (`licenses/lgpl-3.0.txt`, sha256 `e3a994d8…f23118`) |
| glibc 2.35-0ubuntu3.10, Linux only | LGPL-2.1 or later. cvc5's `COPYING` does not name it; the Linux executables are fully static, so it is inside them. The version was read from their code bytes (`sources_note` in `pins.json`) |
| CaDiCaL, SymFPU | MIT; BSD |
| libedit, libbsd, libtinfo, Linux only | BSD; BSD; MIT-style. macOS links its system libedit dynamically |
| MiniSat code | MIT-style (`licenses/minisat-LICENSE`) |
| libgcc, libstdc++ | GPL-3.0 with the GCC Runtime Library Exception (`licenses/gpl-3.0.txt`, `licenses/GCC-exception-3.1.txt`) |

The GPL zips (`*-static-gpl.zip`, `*-shared-gpl.zip`) link GPL-3.0 libraries (GLPK, CryptoMiniSat)
and are **not** pinned. Using one needs a licence decision first.

## Closure of the tool

`maos-policy-check` depends on, and only it brings in (nothing in the Host binary does):

- `cedar-policy-symcc` 0.10.0 → `async-recursion`, `itertools 0.15`, `miette`, `nonempty`,
  `num-bigint 0.5`, `num-traits`, `ref-cast`, `smol_str`, `thiserror 2`, `tokio 1.52+`
  (features `io-util`, `process`, `sync`, `time`, `rt`), and exactly `cedar-policy`,
  `cedar-policy-core` 4.16.0 (crates.io dependency records, read 2026-12-25).
- `cedar-policy` 4.16.0 (shared with `maos-pdp`), `maos-pdp`, `maos-domain`, `serde`,
  `serde_json`, `sha2 0.10`, `hex`.
- dev only: `tempfile`, `maos-control`.

`cargo tree -p maos-policy-check --edges normal --prefix none | sort -u` prints the exact list for
the lock in force; `cargo xtask check-dependency-closure` proves `cedar-policy-symcc`, `cvc5`
and `maos-policy-check` are absent from the closure of `maos-bin`, `maos-kernel-core` and
`maos-domain`.
