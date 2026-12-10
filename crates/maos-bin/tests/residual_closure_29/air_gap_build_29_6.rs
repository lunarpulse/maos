//! Story 29.6 (R6) — the `air-gap` build shape, checked statically (no Cargo run, no network, no
//! compile).
//!
//! `cargo check -p maos-bin --bin maos --no-default-features --features air-gap` is the executable
//! control; this module is the cheap standing guard that explains and pins what that control needs:
//!
//! * every use of an OPTIONAL dependency of `Cargo.toml` (one that only a feature enables) in
//!   `src/` sits behind a `cfg(feature = ...)` whose feature actually turns that dependency on,
//!   either on the item/block that uses it or on a parent item or module declaration;
//! * every use of a library module that `lib.rs` declares behind a feature sits behind a gate of a
//!   feature that implies that one;
//! * the `air-gap` feature enables nothing;
//! * the offline safeguards ruled in D-29.6-01..03 (installed trust files, Worker workspace and
//!   purge safeguards, local budget policy) are NOT gated on `network`.
//!
//! Source is read as text, so a gate is recognised by the `#[cfg(...)]`/`#![cfg(...)]` attribute
//! lines above an item (doc comments and other attributes may sit between), nested to any depth by
//! indentation. `#[cfg(test)]` code is not part of any shipped build and is skipped.
//!
//! Plants (NOT applied here; one at a time from green, restore by hash):
//! * **P1** `budget_control.rs`: delete the `#[cfg(feature = "network")]` above
//!   `use maos_providers::{Provider, ProviderError};`. Red:
//!   `every_network_only_item_use_is_behind_a_gate_that_enables_it`.
//! * **P2** `lib.rs`: put `#[cfg(feature = "network")]` back above `pub mod worker_workspace;`.
//!   Red: `offline_safeguards_are_not_network_gated`.
//! * **P3** `main.rs`: narrow the `acquire_source_launch` gate back to `wasm-host` alone. Red: both
//!   gate witnesses.
//! * **P4** `worker_workspace.rs`, `lock_slot`: skip the `flock`. Red:
//!   `the_workspace_slot_lock_reports_busy_and_refuses_a_foreign_device_or_a_symlink`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn src_dir() -> PathBuf {
    manifest_dir().join("src")
}

// ---------------------------------------------------------------------------------------------
// Cargo.toml: features and optional dependencies
// ---------------------------------------------------------------------------------------------

struct Manifest {
    /// Feature name to the entries of its list.
    features: BTreeMap<String, Vec<String>>,
    /// Dependency name to whether EVERY declaration of it is `optional = true`.
    optional_only: BTreeMap<String, bool>,
}

fn quoted(text: &str) -> Vec<String> {
    text.split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

fn parse_manifest() -> Manifest {
    let text = fs::read_to_string(manifest_dir().join("Cargo.toml")).expect("Cargo.toml");
    let mut features = BTreeMap::new();
    let mut optional_only: BTreeMap<String, bool> = BTreeMap::new();
    let mut section = String::new();
    // A multi-line feature list being collected.
    let mut open: Option<(String, String)> = None;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if let Some((name, mut body)) = open.take() {
            body.push_str(line);
            if line.contains(']') {
                features.insert(name, quoted(&body));
            } else {
                open = Some((name, body));
            }
            continue;
        }
        if line.starts_with('[') {
            section = line.to_owned();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        if section == "[features]" {
            if value.contains(']') {
                features.insert(key.to_owned(), quoted(value));
            } else {
                open = Some((key.to_owned(), value.to_owned()));
            }
        } else if section.contains("dependencies") && !section.contains("dev-") {
            let optional = value.contains("optional = true");
            let all = optional_only.entry(key.replace('-', "_")).or_insert(true);
            *all &= optional;
        }
    }
    Manifest {
        features,
        optional_only,
    }
}

impl Manifest {
    /// Every feature `feature` turns on (itself, plus transitively the features it lists).
    fn implied(&self, feature: &str) -> BTreeSet<String> {
        let mut seen = BTreeSet::new();
        let mut todo = vec![feature.to_owned()];
        while let Some(next) = todo.pop() {
            if !seen.insert(next.clone()) {
                continue;
            }
            for entry in self.features.get(&next).into_iter().flatten() {
                if !entry.starts_with("dep:") && !entry.contains('/') {
                    todo.push(entry.clone());
                }
            }
        }
        seen
    }

    /// Whether `feature` turns the dependency `dep` (an identifier, `_` for `-`) on.
    fn enables_dep(&self, feature: &str, dep: &str) -> bool {
        self.implied(feature).iter().any(|name| {
            self.features.get(name).into_iter().flatten().any(|entry| {
                entry
                    .strip_prefix("dep:")
                    .is_some_and(|d| d.replace('-', "_") == dep)
            })
        })
    }

    /// The dependencies no unconditional declaration provides: absent unless a feature enables them.
    fn network_only_deps(&self) -> Vec<String> {
        self.optional_only
            .iter()
            .filter(|(_, optional)| **optional)
            .map(|(name, _)| name.clone())
            .collect()
    }
}

// ---------------------------------------------------------------------------------------------
// Source gating
// ---------------------------------------------------------------------------------------------

struct Source {
    path: PathBuf,
    /// The file as written (attribute text is read from here).
    lines: Vec<String>,
    /// The same lines with comments and the CONTENT of string/char literals blanked, so a mention
    /// inside a doc comment, a `format!` text or a multi-line raw string is not a use and does not
    /// confuse the indentation walk. Attribute lines are kept verbatim.
    code: Vec<String>,
}

/// Blank comments and literal contents, keeping line structure and every attribute line.
fn blank_non_code(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                out.push(' ');
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            let mut depth = 0;
            while i < chars.len() {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    out.push_str("  ");
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    out.push_str("  ");
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    out.push(blank(chars[i]));
                    i += 1;
                }
            }
        } else if c == 'r' && matches!(next, Some('"' | '#')) && {
            // A raw string: `r"`, `r#"`, `r##"` ... (not an identifier ending in `r`).
            let ident_char = |k: usize| chars[k].is_alphanumeric() || chars[k] == '_';
            // `br"..."` is a raw byte string: one leading `b` is part of the literal prefix.
            let prefix_at = if i > 0 && chars[i - 1] == 'b' {
                i - 1
            } else {
                i
            };
            let before_ident = prefix_at > 0 && ident_char(prefix_at - 1);
            let mut j = i + 1;
            while chars.get(j) == Some(&'#') {
                j += 1;
            }
            !before_ident && chars.get(j) == Some(&'"')
        } {
            let mut hashes = 0;
            let mut j = i + 1;
            while chars.get(j) == Some(&'#') {
                hashes += 1;
                j += 1;
            }
            out.extend(std::iter::repeat_n(' ', j + 1 - i));
            i = j + 1;
            while i < chars.len() {
                if chars[i] == '"' && (0..hashes).all(|k| chars.get(i + 1 + k) == Some(&'#')) {
                    out.extend(std::iter::repeat_n(' ', 1 + hashes));
                    i += 1 + hashes;
                    break;
                }
                out.push(blank(chars[i]));
                i += 1;
            }
        } else if c == '"' {
            out.push('"');
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' {
                    out.push(' ');
                    out.push(blank(chars.get(i + 1).copied().unwrap_or(' ')));
                    i += 2;
                } else if chars[i] == '"' {
                    out.push('"');
                    i += 1;
                    break;
                } else {
                    out.push(blank(chars[i]));
                    i += 1;
                }
            }
        } else if c == '\'' {
            // A char literal (`'x'`, `'\n'`) versus a lifetime (`'a`).
            let close = if next == Some('\\') { i + 3 } else { i + 2 };
            if chars.get(close) == Some(&'\'') && next != Some('\'') {
                out.extend(std::iter::repeat_n(' ', close + 1 - i));
                i = close + 1;
            } else {
                out.push(c);
                i += 1;
            }
        } else {
            out.push(c);
            i += 1;
        }
    }
    let original: Vec<&str> = text.lines().collect();
    out.lines()
        .enumerate()
        .map(|(n, line)| {
            let kept = original.get(n).copied().unwrap_or("");
            let t = kept.trim_start();
            if t.starts_with("#[") || t.starts_with("#![") {
                kept.to_owned()
            } else {
                line.to_owned()
            }
        })
        .collect()
}

fn load(path: &Path) -> Source {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    Source {
        path: path.to_owned(),
        lines: text.lines().map(str::to_owned).collect(),
        code: blank_non_code(&text),
    }
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .expect("read_dir")
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The feature names a cfg attribute mentions POSITIVELY (not under `not(`), or `None` for a
/// `cfg(test)` attribute (not a shipped build).
fn positive_features(attr: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = attr;
    while let Some(at) = rest.find("feature = \"") {
        let before = &rest[..at];
        let tail = &rest[at + "feature = \"".len()..];
        let name = tail.split('"').next().unwrap_or("");
        let negated = before.trim_end().ends_with("not(");
        if !negated {
            out.insert(name.to_owned());
        }
        rest = &tail[name.len()..];
    }
    out
}

/// The `#[cfg(...)]` / `#![cfg(...)]` attribute texts contiguous above line `at` (skipping doc
/// comments, comments and other attributes).
fn attrs_above(source: &Source, at: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = at;
    while i > 0 {
        i -= 1;
        let line = source.lines[i].trim();
        if line.starts_with("///") || line.starts_with("//") || line.is_empty() {
            if line.is_empty() {
                break;
            }
            continue;
        }
        if line.starts_with("#[") {
            if line.contains("cfg(") {
                out.push(line.to_owned());
            }
            continue;
        }
        // A multi-line attribute continues above its closing line; its text is not needed beyond
        // the lines already seen, so stop at any non-attribute line.
        break;
    }
    out
}

/// The attribute texts on a line itself (`#[cfg(x)] use ...;`).
fn inline_attr(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    if trimmed.starts_with("#[cfg(") {
        Some(trimmed.to_owned())
    } else {
        None
    }
}

fn is_test_gate(attr: &str) -> bool {
    attr.contains("cfg(test)") || attr.contains("cfg(all(test")
}

struct Tree {
    manifest: Manifest,
    lib: Source,
    main: Source,
    /// Module name to its declaration cfg features in `lib.rs`.
    lib_gates: BTreeMap<String, BTreeSet<String>>,
}

/// What a use of something needs from its gate.
#[derive(Clone)]
enum Need<'a> {
    /// A feature that turns the optional dependency on.
    Dep(&'a str),
    /// A feature that implies at least one of these features.
    AnyOf(&'a BTreeSet<String>),
}

impl Tree {
    fn satisfied(&self, features: &BTreeSet<String>, need: &Need<'_>) -> bool {
        features.iter().any(|gate| match need {
            Need::Dep(dep) => self.manifest.enables_dep(gate, dep),
            Need::AnyOf(wanted) => {
                let implied = self.manifest.implied(gate);
                wanted.iter().any(|w| implied.contains(w))
            }
        })
    }

    /// Whether the attribute list satisfies `need` (or is a test gate, which no shipped build compiles).
    fn attrs_cover(&self, attrs: &[String], need: &Need<'_>) -> bool {
        attrs
            .iter()
            .any(|a| is_test_gate(a) || self.satisfied(&positive_features(a), need))
    }

    /// Whether line `at` of `source` is behind a gate satisfying `need`: on its own line, on a
    /// containing item (by indentation), or on the module declarations that lead to the file.
    fn line_covered(&self, source: &Source, at: usize, need: &Need<'_>) -> bool {
        let mut indent = indent_of(&source.code[at]);
        let mut cursor = at;
        // The line itself (a gated `use`, or a gated one-line item).
        let mut attrs = attrs_above(source, cursor);
        attrs.extend(inline_attr(&source.code[cursor]));
        if self.attrs_cover(&attrs, need) {
            return true;
        }
        // A closing line (`) -> T {`, `}`) belongs to the opener at its own indentation.
        let mut same_level = source.code[at]
            .trim_start()
            .starts_with([')', ']', '}', '>']);
        while cursor > 0 {
            cursor -= 1;
            let line = &source.code[cursor];
            let trimmed = line.trim_start();
            let level = indent_of(line);
            if trimmed.starts_with('{') && level <= indent {
                // A block opener on its own line: gated by its own attributes only.
                let mut attrs = attrs_above(source, cursor);
                attrs.extend(inline_attr(line));
                if self.attrs_cover(&attrs, need) {
                    return true;
                }
                continue;
            }
            if trimmed.is_empty()
                || trimmed.starts_with("//")
                || trimmed.starts_with('#')
                || trimmed.starts_with([')', ']', '}', '>', '.', ',', '|', '&', '?', ':', ';'])
                || level > indent
                || (level == indent && !same_level)
            {
                continue;
            }
            // A shallower (or, for a closer, equally indented) line: the opener of an enclosing
            // block or signature.
            indent = level;
            same_level = false;
            let mut attrs = attrs_above(source, cursor);
            attrs.extend(inline_attr(line));
            if self.attrs_cover(&attrs, need) {
                return true;
            }
            if indent == 0 {
                break;
            }
        }
        self.file_covered(source, need)
    }

    /// File-level `#![cfg(...)]`, or every `mod` declaration of the file is itself covered.
    fn file_covered(&self, source: &Source, need: &Need<'_>) -> bool {
        let inner = source
            .lines
            .iter()
            .take_while(|l| {
                let t = l.trim();
                t.is_empty() || t.starts_with("//") || t.starts_with("#![")
            })
            .filter(|l| l.trim().starts_with("#![cfg("))
            .cloned()
            .collect::<Vec<_>>();
        if self.attrs_cover(&inner, need) {
            return true;
        }
        let Some(name) = source.path.file_stem().and_then(|s| s.to_str()) else {
            return false;
        };
        if source.path == self.lib.path || source.path == self.main.path {
            return false;
        }
        let parent_dir = source.path.parent().expect("parent");
        let parents: Vec<Source> = if parent_dir == src_dir() {
            vec![load(&self.lib.path), load(&self.main.path)]
        } else {
            let dir_name = parent_dir
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            let grand = parent_dir.parent().expect("grand");
            let mut v = Vec::new();
            for candidate in [
                grand.join(format!("{dir_name}.rs")),
                parent_dir.join("mod.rs"),
            ] {
                if candidate.exists() {
                    v.push(load(&candidate));
                }
            }
            v
        };
        let mut sites = 0;
        for parent in &parents {
            for (i, line) in parent.lines.iter().enumerate() {
                let t = line.trim_start();
                let t = t.strip_prefix("pub ").unwrap_or(t);
                let declared = t
                    .strip_prefix("mod ")
                    .and_then(|r| r.strip_suffix(';'))
                    .is_some_and(|m| m.trim() == name);
                if !declared {
                    continue;
                }
                sites += 1;
                if !self.line_covered(parent, i, need) {
                    return false;
                }
            }
        }
        sites > 0
    }
}

/// Whether `code` contains `form` where the character after it (if `form` is a bare identifier
/// form such as `use name`) does not continue an identifier.
fn mentions(code: &str, form: &str) -> bool {
    let mut from = 0;
    while let Some(at) = code[from..].find(form) {
        let end = from + at + form.len();
        let continues = !form.ends_with("::")
            && code[end..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
        if !continues {
            return true;
        }
        from = end;
    }
    false
}

/// Lines of code in `source` that mention `ident` through one of `forms`.
fn uses_of(source: &Source, ident: &str, forms: &[String]) -> Vec<usize> {
    source
        .code
        .iter()
        .enumerate()
        .filter(|(_, code)| {
            code.contains(ident) && forms.iter().any(|form| mentions(code, form.as_str()))
        })
        .map(|(i, _)| i)
        .collect()
}

fn tree() -> Tree {
    let lib = load(&src_dir().join("lib.rs"));
    let main = load(&src_dir().join("main.rs"));
    let mut lib_gates = BTreeMap::new();
    for (i, line) in lib.lines.iter().enumerate() {
        let t = line.trim_start();
        let Some(name) = t
            .strip_prefix("pub mod ")
            .or_else(|| t.strip_prefix("mod "))
            .and_then(|r| r.strip_suffix(';'))
        else {
            continue;
        };
        let mut features = BTreeSet::new();
        for attr in attrs_above(&lib, i) {
            features.extend(positive_features(&attr));
        }
        lib_gates.insert(name.trim().to_owned(), features);
    }
    Tree {
        manifest: parse_manifest(),
        lib,
        main,
        lib_gates,
    }
}

fn shipped_sources(tree: &Tree) -> Vec<Source> {
    let mut paths = Vec::new();
    rust_files(&src_dir(), &mut paths);
    paths
        .iter()
        .map(|p| {
            if *p == tree.lib.path {
                load(&tree.lib.path)
            } else {
                load(p)
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Witnesses
// ---------------------------------------------------------------------------------------------

#[test]
fn the_air_gap_feature_enables_nothing() {
    let tree = tree();
    assert_eq!(
        tree.manifest.features.get("air-gap"),
        Some(&Vec::new()),
        "`air-gap` is a compile-shape control: it must not enable a feature or dependency"
    );
    assert_eq!(tree.manifest.implied("air-gap").len(), 1);
}

#[test]
fn every_network_only_item_use_is_behind_a_gate_that_enables_it() {
    let tree = tree();
    let deps = tree.manifest.network_only_deps();
    assert!(
        deps.iter().any(|d| d == "maos_providers"),
        "the manifest scan lost the provider dependency: {deps:?}"
    );
    let mut flagged = Vec::new();
    let mut checked = 0usize;
    for source in shipped_sources(&tree) {
        for dep in &deps {
            let forms = vec![
                format!("{dep}::"),
                format!("use {dep}"),
                format!("extern crate {dep}"),
            ];
            for at in uses_of(&source, dep, &forms) {
                checked += 1;
                if !tree.line_covered(&source, at, &Need::Dep(dep)) {
                    flagged.push(format!(
                        "{}:{}: `{}` is used without a cfg gate that enables it",
                        source.path.strip_prefix(manifest_dir()).unwrap().display(),
                        at + 1,
                        source.lines[at].trim()
                    ));
                }
            }
        }
    }
    assert!(checked > 100, "scan looked at only {checked} uses");
    assert!(
        flagged.is_empty(),
        "ungated network-only uses:\n{}",
        flagged.join("\n")
    );
}

#[test]
fn every_gated_library_module_is_used_only_behind_a_gate_of_its_feature() {
    let tree = tree();
    let gated: Vec<(&String, &BTreeSet<String>)> = tree
        .lib_gates
        .iter()
        .filter(|(_, features)| !features.is_empty())
        .collect();
    assert!(
        gated.len() > 20,
        "lib.rs gates only {} modules",
        gated.len()
    );
    let mut flagged = Vec::new();
    for source in shipped_sources(&tree) {
        let own = source
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_owned();
        for (module, features) in &gated {
            if own == **module {
                continue;
            }
            let forms = vec![
                format!("crate::{module}::"),
                format!("maos_bin::{module}::"),
            ];
            // The binary names the library as `maos_bin`; the library names itself `crate`.
            let forms: Vec<String> = if source.path == tree.main.path {
                vec![forms[1].clone()]
            } else {
                vec![forms[0].clone()]
            };
            for at in uses_of(&source, module, &forms) {
                if !tree.line_covered(&source, at, &Need::AnyOf(features)) {
                    flagged.push(format!(
                        "{}:{}: `{module}` is gated on {features:?} but used without a gate",
                        source.path.strip_prefix(manifest_dir()).unwrap().display(),
                        at + 1,
                    ));
                }
            }
        }
    }
    assert!(
        flagged.is_empty(),
        "ungated uses of gated modules:\n{}",
        flagged.join("\n")
    );
}

#[test]
fn offline_safeguards_are_not_network_gated() {
    let tree = tree();
    // D-29.6-01..03: installed trust files, the Worker workspace and purge safeguards and the local
    // budget and policy handling stay available without `network`. Only provider dispatch is gated.
    for module in [
        "worker_workspace",
        "purge",
        "approval_hold",
        "budget_control",
        "budget_policy",
        "budget_deny",
        "policy_containment",
        "operator_wiring",
        "operator_oneshot",
    ] {
        let gate = tree
            .lib_gates
            .get(module)
            .unwrap_or_else(|| panic!("lib.rs no longer declares `{module}`"));
        assert!(
            gate.is_empty(),
            "`{module}` must not be feature-gated: {gate:?}"
        );
    }
    // Installed trust is a Unix capability, not a network one.
    let trust = tree
        .lib_gates
        .get("operator_trust")
        .expect("operator_trust");
    assert!(
        trust.is_empty(),
        "`operator_trust` must not depend on a feature: {trust:?}"
    );
    let at = tree
        .lib
        .lines
        .iter()
        .position(|l| l.trim() == "pub mod operator_trust;")
        .expect("operator_trust declaration");
    assert_eq!(
        attrs_above(&tree.lib, at),
        vec!["#[cfg(unix)]".to_owned()],
        "`operator_trust` is declared for Unix only"
    );

    // The provider dispatch pieces of the budget controller are the gated part.
    let budget = load(&src_dir().join("budget_control.rs"));
    for needle in [
        "use maos_providers::{Provider, ProviderError};",
        "pub struct GuardedProvider",
        "pub fn guard_providers(",
        "pub fn admit(",
    ] {
        let at = budget
            .lines
            .iter()
            .position(|l| l.trim_start().starts_with(needle))
            .unwrap_or_else(|| panic!("budget_control.rs lost `{needle}`"));
        assert!(
            tree.line_covered(&budget, at, &Need::Dep("maos_providers")),
            "`{needle}` must sit behind a gate that enables maos-providers"
        );
    }
}

/// The offline half of D-29.6-02: the slot-lock helper the purge and the Worker launch share is
/// compiled in every build and still refuses a busy, foreign-device or symlinked slot. (The purge
/// callers that act on the answer need a root-owned inventory and are covered by
/// `purge_residue_20_10` when run as root.)
#[cfg(target_os = "linux")]
#[test]
fn the_workspace_slot_lock_reports_busy_and_refuses_a_foreign_device_or_a_symlink() {
    use maos_bin::worker_workspace::lock_slot;
    use std::os::unix::fs::MetadataExt;

    let root = tempfile::tempdir().expect("scratch");
    let slot = root.path().join("slot-a");
    fs::create_dir(&slot).expect("slot");
    let device = fs::metadata(&slot).expect("metadata").dev();

    let first = lock_slot(&slot, device).expect("a free slot locks");
    assert!(first.is_some(), "a free slot is lockable");
    assert!(
        lock_slot(&slot, device).expect("probe").is_none(),
        "a slot held by another lock is busy, never reported free"
    );
    drop(first);
    assert!(
        lock_slot(&slot, device).expect("relock").is_some(),
        "dropping the lock frees the slot"
    );
    assert!(
        lock_slot(&slot, device.wrapping_add(1)).is_err(),
        "a slot not on the workspaces root's device is refused"
    );
    let link = root.path().join("slot-link");
    std::os::unix::fs::symlink(&slot, &link).expect("symlink");
    assert!(
        lock_slot(&link, device).is_err(),
        "a symlinked slot is never followed"
    );
}
