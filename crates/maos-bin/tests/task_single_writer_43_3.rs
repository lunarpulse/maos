//! Story 43.3 — the task store is the single writer of door key records and peer message-id maps.
//!
//! A source check, not a behavioural one: it fails when a Host source file writes a `task.key.*` row,
//! names the legacy `operator.ask.replay:` key hash outside the one legacy reader, or holds an
//! in-memory key map in the registry. The behavioural proof is `task_intake_43_3.rs`; this guards the
//! shape so a second writer cannot be added without a red.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

/// The one file that reads the legacy key rows (the boot import scan); it never writes them.
const LEGACY_READER: &str = "directed_task.rs";

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir)
        .expect("read the source directory")
        .flatten()
    {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// One finding per offending line: `(line number, rule)`. Comment lines are not code.
fn violations(file_name: &str, text: &str) -> Vec<(usize, &'static str)> {
    let mut found = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let code = line.trim_start();
        if code.starts_with("//") {
            continue;
        }
        if code.contains("\"task.key.{") {
            found.push((index + 1, "a `task.key.*` row is written"));
        }
        if file_name != LEGACY_READER && code.contains("operator.ask.replay:") {
            found.push((
                index + 1,
                "the legacy key hash is named outside the legacy reader",
            ));
        }
        if file_name == LEGACY_READER && code.replace(' ', "").starts_with("keys:HashMap<") {
            found.push((index + 1, "the registry holds an in-memory key map"));
        }
    }
    found
}

#[test]
fn no_second_writer_of_key_records_outside_the_store() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    assert!(!files.is_empty());
    let mut report = Vec::new();
    for path in files {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        let text = std::fs::read_to_string(&path).expect("read a source file");
        for (line, rule) in violations(&name, &text) {
            report.push(format!("{}:{line}: {rule}", path.display()));
        }
    }
    assert!(
        report.is_empty(),
        "a second writer of key records:\n{}",
        report.join("\n")
    );
}

/// The check itself: each planted second writer is named by file and line.
#[test]
fn the_check_names_a_planted_second_writer() {
    let writer =
        "fn plant() {\n    let intent = format!(\"task.key.{operation_id}:accepted\");\n}\n";
    assert_eq!(
        violations("operator_door.rs", writer),
        vec![(2, "a `task.key.*` row is written")]
    );
    let hash = "let key = \"operator.ask.replay:\";\n";
    assert_eq!(violations("a2a_authority.rs", hash).len(), 1);
    assert!(
        violations("directed_task.rs", hash).is_empty(),
        "the legacy reader may name the hash"
    );
    let map = "struct Inner {\n    keys: HashMap<String, String>,\n}\n";
    assert_eq!(
        violations("directed_task.rs", map),
        vec![(2, "the registry holds an in-memory key map")]
    );
    assert!(violations("operator_door.rs", "// \"task.key.{x}\" in a comment\n").is_empty());
}
