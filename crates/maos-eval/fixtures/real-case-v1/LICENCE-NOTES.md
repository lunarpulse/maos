# Licence notes

- `docker/docker-agent` is Apache-2.0. The licence text of tag `v1.174.0` is `image/LICENSE` (sha256 `58d1e17ffe5109a7ae296caafcadfdbe6a7d176f0bc4ab01e12a689b0499d8bd`).
- Section 4(a) requires a copy of the licence with the binary: the image ships it as `/LICENSE`. The tag has no `NOTICE` file, so section 4(d) adds nothing.
- `pkg/fuzzy/LICENSE.fzf` in the upstream tree is MIT (Junegunn Choi; sha256 `a296f423c0d30ce3581435e78e7e36c5fe73984a882d8720c72e713b4593588b`).
- Apache-2.0 allows redistribution and CI staging. MAOS does not redistribute the image: it is built and staged on each machine and never pushed. The binary is not committed to this repository.
- Telemetry is on by default upstream and is off only when `TELEMETRY_ENABLED` is exactly `false`. The corpus requires that value (`agent.lock`), and the run has no network.
