//! Projects the reviewed model-profile TOML into inert Anthropic wire
//! data (`OUT_DIR/anthropic_wire.json`). Full validation stays on the
//! build host and in the offline audit; serving uses only the projection.

#![allow(dead_code)]

#[path = "src/model_identity.rs"]
mod model_identity;
#[path = "src/model_profiles.rs"]
mod model_profiles;

use std::{env, fs, path::PathBuf, process};

use model_profiles::{ModelProfiles, ProfileDocument, PROFILE_TOML};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/model_identity.rs");
    println!("cargo:rerun-if-changed=src/model_profiles.rs");
    println!("cargo:rerun-if-changed=src/model_profiles");
    println!("cargo:rerun-if-changed=../../xtask/model-profiles.toml");

    let rendered = toml::from_str::<ProfileDocument>(PROFILE_TOML)
        .map_err(|e| e.to_string())
        .and_then(|doc| ModelProfiles::validate(doc).map_err(|e| e.to_string()))
        .and_then(|profiles| profiles.render_anthropic_wire().map_err(|e| e.to_string()))
        .unwrap_or_else(|e| {
            eprintln!("error: xtask/model-profiles.toml: {e}");
            process::exit(1);
        });

    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    fs::write(out.join("anthropic_wire.json"), rendered).expect("write anthropic_wire.json");
}
