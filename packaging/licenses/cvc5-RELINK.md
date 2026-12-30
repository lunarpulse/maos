# Sources and relinking of the cvc5 executable

MAOS ships the cvc5 1.3.1 executable unmodified, as its authors published it. This archive holds the source of
every library whose licence asks for it, the source of cvc5 itself, and the licence texts (`licenses/`).
`pins.json` names the origin and SHA-256 of each file in `sources/`.

| Library inside the executable | Licence | Platforms |
|---|---|---|
| GMP 6.3.0, LibPoly 0.2.0 | LGPL-3.0 | all |
| glibc 2.35-0ubuntu3.10 | LGPL-2.1 or later | Linux (fully static executables) |
| CaDiCaL, SymFPU | MIT, BSD | all |
| libedit, libbsd, libtinfo | BSD, MIT-style | Linux |

You may change these libraries and link cvc5 with your version. MAOS sets no term against that, or against
reverse engineering to debug such a change.

## Relink with a changed GMP or LibPoly

You need CMake, a C++17 compiler, `make`, `m4` and Python 3 with `tomli` and `pyparsing`. The executables were
built on Ubuntu 22.04 with GCC 11.4.0. No network is needed: cvc5's build uses the archives you put in its
download directory.

```sh
tar xzf sources/cvc5-1.3.1.tar.gz && cd cvc5-cvc5-1.3.1
mkdir -p build-static/deps/src
cp ../sources/gmp-6.3.0.tar.bz2 ../sources/v0.2.0.tar.gz ../sources/rel-2.1.3-elevate.tar.gz \
   ../sources/e6ac3af9c2c574498ea171c957425b407625448b.tar.gz build-static/deps/src/
./configure.sh production --static --name=build-static --auto-download --no-pyvenv --editline -DBUILD_GMP=1
make -C build-static -j"$(nproc)" cvc5-bin
```

The result is `build-static/bin/cvc5`. To use a changed library, repack its archive under the same name and put
its SHA-256 in `cmake/FindGMP.cmake` or `cmake/FindPoly.cmake` before `configure.sh`. `--no-pyvenv` keeps the
build from fetching Python modules. `--editline` needs the static libedit, libbsd and libtinfo of your system;
leave it out to build without line editing.

## Relink with a changed glibc

Unpack `glibc_2.35.orig.tar.xz`, unpack `glibc_2.35-0ubuntu3.10.debian.tar.xz` inside it, apply the patches
listed in `debian/patches/series`, change it, and build and install it to a directory. Then build cvc5 as above
with `LDFLAGS` naming that directory (`-B<dir>/lib -L<dir>/lib`).

## Use your cvc5 with MAOS

`maos` and `maos-policy-check` accept only the executable whose digest is in
`crates/maos-policy-check/pins.json`. To use yours, change `executable_sha256` for your platform and rebuild both
programs from the MAOS source (Apache-2.0 OR MIT).
