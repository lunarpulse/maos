//! Story 38.5 — the shim the Host embeds is a static program that runs on its own.
#![cfg(all(feature = "network", target_os = "linux"))]

use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use maos_bin::foreign::gate::SHIM;

#[test]
fn the_host_embeds_a_static_shim_that_runs() {
    assert_eq!(&SHIM[..5], b"\x7fELF\x02", "a 64-bit ELF program");
    let number = |at: usize, width: usize| {
        let mut bytes = [0; 8];
        bytes[..width].copy_from_slice(&SHIM[at..at + width]);
        usize::try_from(u64::from_le_bytes(bytes)).expect("fits")
    };
    let (table, size, count) = (number(0x20, 8), number(0x36, 2), number(0x38, 2));
    // PT_INTERP: a program that names a loader cannot start in an image without one.
    assert!(
        (0..count).all(|index| number(table + index * size, 4) != 3),
        "the shim is dynamically linked"
    );

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("shim");
    std::fs::write(&path, SHIM).expect("write");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("mode");
    let run = Command::new(&path).env_clear().output().expect("run");
    assert_eq!(run.status.code(), Some(70));
    assert_eq!(
        String::from_utf8_lossy(&run.stderr),
        "shim: no handshake secret\n"
    );
}
