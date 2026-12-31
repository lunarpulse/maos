---
title: "Admit a foreign package through the shared launch gate and carry one verified artifact to launch"
ticket: 2
status: built
---

## Decisions

- A foreign package takes its own branch of the launch gate list after the publisher pin, under the existing gate
  names: `gate_manifest` for its declaration, `launch_artifact` for every foreign check, then budget and yank.
- An ACP package's identity is `[cli_wrapper] class_name` and `class_version`; `publish` and the install identity
  check read them.
- The shim digest is taken from `maos-foreign-shim` beside `maos`, and admission refuses without it. 38.5 ships the
  shim and adds the comparison with the digest compiled into the Host before mount.
- Installed boot accepts an admitted foreign member and does not start it (`foreign_launch_unavailable`) until 38.5.
- A foreign manifest may carry only the sections the Host honours.

## Left to later stories

- R2.30 and R2.31: `check_image_config` is the pre-create check; 38.5 calls it just before `create`.
- R2.32 (the staged real image) needs a real podman and the pinned image; it has been run only against a stub.
- The health-check refusal reads the whole inspect document because podman reports `HEALTHCHECK` outside `.Config`;
  unverified against a real podman.

## Review

One independent model review of the source diff. Fixed: held foreign member panicked installed boot; health check
missed on podman; the program directory and image lock unprotected; a moved or nested writable root; `0.0.0.0`,
IPv4-mapped and `localhost` names; silently ignored manifest sections; `[class]` beside `[cli_wrapper]`.
