//! Builds the shim of a foreign agent's container (Story 38.5) and leaves it where `maos-bin` embeds it from.
//!
//! The shim runs in an image that need not have a libc, so it is linked statically. It depends on the standard
//! library alone, so `rustc` builds it without a second `cargo`. Where it cannot be built (no static libc, a target
//! other than Linux) the embedded file is empty, and the Host refuses a foreign package with `foreign_shim_absent`.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    let source = PathBuf::from(env("CARGO_MANIFEST_DIR")).join("../maos-foreign-shim/src");
    println!("cargo:rerun-if-changed={}", source.display());
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RUSTC_LINKER");
    let out = PathBuf::from(env("OUT_DIR")).join("maos-foreign-shim");
    if env("CARGO_CFG_TARGET_OS") == "linux" {
        let mut rustc = Command::new(env("RUSTC"));
        rustc
            .args([
                "--edition=2021",
                "--crate-name=maos_foreign_shim",
                "--crate-type=bin",
            ])
            .args([
                "-Copt-level=z",
                "-Cpanic=abort",
                "-Cstrip=symbols",
                "-Ccodegen-units=1",
            ])
            .arg("-Ctarget-feature=+crt-static")
            .arg(format!(
                "--remap-path-prefix={}=maos-foreign-shim",
                source.display()
            ))
            .arg("--target")
            .arg(env("TARGET"))
            .arg("-o")
            .arg(&out);
        if let Some(linker) = std::env::var_os("RUSTC_LINKER") {
            let mut argument = std::ffi::OsString::from("-Clinker=");
            argument.push(linker);
            rustc.arg(argument);
        }
        let built = rustc.arg(source.join("main.rs")).output();
        match built {
            Ok(output) if output.status.success() => return,
            Ok(output) => {
                let said = String::from_utf8_lossy(&output.stderr);
                let line = said
                    .lines()
                    .find(|line| line.starts_with("error"))
                    .unwrap_or("");
                println!("cargo:warning=the foreign shim cannot be linked statically: {line}");
            }
            Err(error) => println!("cargo:warning=the foreign shim cannot be built: {error}"),
        }
    }
    std::fs::write(&out, []).expect("write the empty shim");
}

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("cargo sets {name}"))
}
