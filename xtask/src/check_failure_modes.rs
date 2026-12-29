#![forbid(unsafe_code)]

//! `check-failure-modes` — the failure-mode table held to the code (E35 C-1, AD-16).
//!
//! `docs/controls/failure-modes.toml` (schema `maos.failure-modes.v1`, strict) lists every control, how it
//! fails, the seven claim holes and the refusal-code families. The check reads the table and the production
//! sources and fails when they drift. It never runs a test and never writes.
//!
//! It fails when:
//! - the table is unreadable, unparsable or has an unknown key;
//! - a `// maos-control: <id>` marker names no row, or a row has no marker;
//! - a row has no test, or a named `path::fn` file lacks `fn <name>` or names a function that is not a test
//!   (`#[test]`, `#[tokio::test]`);
//! - a ruling the mode requires is missing, or `unwitnessed_continue` is on an id other than `witness`;
//! - an `open_hole` control names a missing or closed hole, a hole's `controls` do not resolve, or a closed
//!   hole is named by an `open_hole` control;
//! - a closed hole has no witness function, or its `verify_leg` is not an `id` of `SPECS` in
//!   `verify_exercises.rs` or names another hole;
//! - a production string literal that starts with a family prefix and is shaped like a code is in no row's
//!   `codes` and not in the family's `ignore` list, or is in a file lacking the marker of the row listing it;
//! - a row's `external_sites` file is unreadable, lies inside the scan, or holds none of the row's `codes`.
//!
//! The scan covers `crates/*/src` and `spirits/*/src` except `maos-kernel-core`, which carries no markers
//! (a marker there would move the kernel's pinned physical-line count). A code site in that crate is
//! accounted by the owning row's `external_sites` (story 35.10, D-35.10-08 A): the check reads each named
//! file for one of the row's codes and needs no marker. `#[cfg(test)]` items (including out-of-line
//! `#[cfg(test)] mod x;` files) and attributes are not production code.

use crate::fs_walk;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use syn::visit::Visit;

const TABLE: &str = "docs/controls/failure-modes.toml";
const SPECS_FILE: &str = "crates/maos-bin/src/verify_exercises.rs";
const SCHEMA: &str = "maos.failure-modes.v1";
const MARKER: &str = "// maos-control:";
const WITNESS_ID: &str = "witness";
const FROZEN_CRATE: &str = "maos-kernel-core";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    schema: String,
    #[serde(default)]
    control: Vec<Control>,
    #[serde(default)]
    hole: Vec<Hole>,
    #[serde(default)]
    family: Vec<Family>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)] // `holds` is table data for readers, not a check input
struct Control {
    id: String,
    title: String,
    guards: String,
    failure_mode: FailureMode,
    open_hole: Option<u32>,
    undecidable: String,
    ruling: Option<String>,
    switch: Option<Switch>,
    #[serde(default)]
    codes: Vec<String>,
    /// Code sites outside the scan (the kernel crate), each a repo path whose file must hold one of
    /// `codes` as a string literal.
    #[serde(default)]
    external_sites: Vec<String>,
    #[serde(default)]
    tests: Vec<String>,
    #[serde(default)]
    fault_injection: Vec<String>,
    #[serde(default)]
    holds: Vec<String>,
    owner: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum FailureMode {
    Closed,
    UnwitnessedContinue,
    OpenHole,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Switch {
    key: String,
    absent: String,
    ruling: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)] // `holds` is table data for readers, not a check input
struct Hole {
    id: u32,
    name: String,
    #[serde(default)]
    controls: Vec<String>,
    status: HoleStatus,
    witness: Option<String>,
    verify_leg: Option<String>,
    #[serde(default)]
    holds: Vec<String>,
    owner: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum HoleStatus {
    Open,
    Closed,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Family {
    prefix: String,
    #[serde(default)]
    ignore: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Finding {
    pub rule: &'static str,
    pub at: String,
    pub detail: String,
}

fn find(
    out: &mut Vec<Finding>,
    rule: &'static str,
    at: impl Into<String>,
    detail: impl Into<String>,
) {
    out.push(Finding {
        rule,
        at: at.into(),
        detail: detail.into(),
    });
}

fn snake(text: &str, allow_trailing_underscore: bool) -> bool {
    let body = if allow_trailing_underscore {
        text.strip_suffix('_').unwrap_or(text)
    } else {
        text
    };
    let mut chars = body.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && body
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// `^[a-z]+(_[a-z]+)*_$`: lowercase words joined and ended by single underscores.
fn family_prefix(text: &str) -> bool {
    text.strip_suffix('_').is_some_and(|body| {
        body.split('_')
            .all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase()))
    })
}

/// A literal shaped like a refusal code: lower snake case, nothing else.
fn code_shaped(text: &str) -> bool {
    snake(text, false)
}

/// What a named witness resolves to in a source file.
#[derive(Debug, PartialEq, Eq)]
enum Witness {
    /// A module-level function of that name that a test run executes.
    Test,
    /// Functions of that name exist and none is a test: a helper, which no test run executes.
    NotATest,
    /// The test is `#[ignore]`d: a default run never executes it.
    Ignored,
    /// The `#[test]` function is declared inside another function's body: the harness never sees it.
    Nested,
    Missing,
    /// The file does not parse as Rust.
    Unparsable,
}

/// The attributes' meaning for one function: whether it is a test (an attribute whose path ends in
/// `test`, also as a `cfg_attr(<predicate>, test)` branch) and whether it is ignored (`ignore`,
/// also under `cfg_attr`).
fn test_and_ignore(attrs: &[syn::Attribute]) -> (bool, bool) {
    fn ends_with(path: &syn::Path, word: &str) -> bool {
        path.segments
            .last()
            .is_some_and(|segment| segment.ident == word)
    }
    let (mut test, mut ignore) = (false, false);
    for attr in attrs {
        if ends_with(attr.path(), "test") {
            test = true;
        } else if ends_with(attr.path(), "ignore") {
            ignore = true;
        } else if attr.path().is_ident("cfg_attr") {
            let Ok(metas) = attr.parse_args_with(
                syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
            ) else {
                continue;
            };
            // The first element is the predicate; the rest are the attributes it applies.
            for meta in metas.iter().skip(1) {
                test |= ends_with(meta.path(), "test");
                ignore |= ends_with(meta.path(), "ignore");
            }
        }
    }
    (test, ignore)
}

/// Every `fn <name>` of the file (modules, impls, bodies) and how a test run treats each.
struct FnNamed<'a> {
    name: &'a str,
    /// How many function bodies enclose the node being visited.
    depth: usize,
    seen: bool,
    runnable: bool,
    ignored: bool,
    nested: bool,
}

impl<'ast> Visit<'ast> for FnNamed<'_> {
    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if item.sig.ident == self.name {
            self.seen = true;
            let (test, ignore) = test_and_ignore(&item.attrs);
            if test && self.depth > 0 {
                self.nested = true;
            } else if test && ignore {
                self.ignored = true;
            } else if test {
                self.runnable = true;
            }
        }
        self.depth += 1;
        syn::visit::visit_item_fn(self, item);
        self.depth -= 1;
    }
}

fn witness_fn(source: &str, name: &str) -> Witness {
    let Ok(file) = syn::parse_file(source) else {
        return Witness::Unparsable;
    };
    let mut found = FnNamed {
        name,
        depth: 0,
        seen: false,
        runnable: false,
        ignored: false,
        nested: false,
    };
    found.visit_file(&file);
    if found.runnable {
        Witness::Test
    } else if found.ignored {
        Witness::Ignored
    } else if found.nested {
        Witness::Nested
    } else if found.seen {
        Witness::NotATest
    } else {
        Witness::Missing
    }
}

fn is_test_attr(attr: &syn::Attribute) -> bool {
    if attr.path().is_ident("test") {
        return true;
    }
    if !attr.path().is_ident("cfg") {
        return false;
    }
    let mut test = false;
    let _ = attr.parse_nested_meta(|meta| {
        if meta.path.is_ident("test") {
            test = true;
        }
        Ok(())
    });
    test
}

pub(crate) fn cfg_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(is_test_attr)
}

pub(crate) fn item_attrs(item: &syn::Item) -> &[syn::Attribute] {
    use syn::Item::*;
    match item {
        Const(i) => &i.attrs,
        Enum(i) => &i.attrs,
        ExternCrate(i) => &i.attrs,
        Fn(i) => &i.attrs,
        ForeignMod(i) => &i.attrs,
        Impl(i) => &i.attrs,
        Macro(i) => &i.attrs,
        Mod(i) => &i.attrs,
        Static(i) => &i.attrs,
        Struct(i) => &i.attrs,
        Trait(i) => &i.attrs,
        TraitAlias(i) => &i.attrs,
        Type(i) => &i.attrs,
        Union(i) => &i.attrs,
        Use(i) => &i.attrs,
        _ => &[],
    }
}

#[derive(Default)]
struct Literals {
    found: Vec<String>,
    /// Out-of-line `#[cfg(test)] mod name;` declarations.
    test_mods: Vec<String>,
}

fn token_strings(tokens: proc_macro2::TokenStream, out: &mut Vec<String>) {
    for tree in tokens {
        match tree {
            proc_macro2::TokenTree::Group(group) => token_strings(group.stream(), out),
            proc_macro2::TokenTree::Literal(literal) => {
                if let Ok(value) = syn::parse_str::<syn::LitStr>(&literal.to_string()) {
                    out.push(value.value());
                }
            }
            _ => {}
        }
    }
}

impl<'ast> Visit<'ast> for Literals {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        if cfg_test(item_attrs(item)) {
            if let syn::Item::Mod(module) = item {
                if module.content.is_none() {
                    self.test_mods.push(module.ident.to_string());
                }
            }
            return;
        }
        syn::visit::visit_item(self, item);
    }

    fn visit_impl_item(&mut self, item: &'ast syn::ImplItem) {
        if let syn::ImplItem::Fn(function) = item {
            if cfg_test(&function.attrs) {
                return;
            }
        }
        syn::visit::visit_impl_item(self, item);
    }

    fn visit_trait_item(&mut self, item: &'ast syn::TraitItem) {
        if let syn::TraitItem::Fn(function) = item {
            if cfg_test(&function.attrs) {
                return;
            }
        }
        syn::visit::visit_trait_item(self, item);
    }

    fn visit_stmt(&mut self, stmt: &'ast syn::Stmt) {
        if let syn::Stmt::Item(item) = stmt {
            if cfg_test(item_attrs(item)) {
                return;
            }
        }
        syn::visit::visit_stmt(self, stmt);
    }

    // Attributes (`#[serde(rename = "x")]`, doc text) are not code literals.
    fn visit_attribute(&mut self, _: &'ast syn::Attribute) {}

    fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
        self.found.push(lit.value());
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        token_strings(mac.tokens.clone(), &mut self.found);
    }
}

struct Source {
    rel: String,
    text: String,
    literals: Vec<String>,
}

fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Production sources under `crates/*/src` and `spirits/*/src`, parsed once.
fn production_sources(root: &Path, out: &mut Vec<Finding>) -> Vec<Source> {
    let mut files = Vec::new();
    for group in ["crates", "spirits"] {
        let Ok(members) = std::fs::read_dir(root.join(group)) else {
            continue;
        };
        let mut members: Vec<PathBuf> = members.flatten().map(|m| m.path()).collect();
        members.sort();
        for member in members {
            if member.file_name().is_some_and(|n| n == FROZEN_CRATE) {
                continue;
            }
            fs_walk::collect_rs_files(&member.join("src"), &mut files);
        }
    }
    files.sort();
    let mut parsed = Vec::new();
    let mut skipped: Vec<PathBuf> = Vec::new();
    for path in files {
        let Ok(text) = std::fs::read_to_string(&path) else {
            find(
                out,
                "source-unreadable",
                rel(root, &path),
                "cannot read the file",
            );
            continue;
        };
        let file = match syn::parse_file(&text) {
            Ok(file) => file,
            Err(error) => {
                find(
                    out,
                    "source-unparsable",
                    rel(root, &path),
                    error.to_string(),
                );
                continue;
            }
        };
        let mut visitor = Literals::default();
        visitor.visit_file(&file);
        let dir = path.parent().unwrap_or(Path::new("."));
        let own = match path.file_name().and_then(|n| n.to_str()) {
            Some("mod.rs" | "lib.rs" | "main.rs") => dir.to_path_buf(),
            _ => dir.join(path.file_stem().unwrap_or_default()),
        };
        for name in &visitor.test_mods {
            skipped.push(own.join(format!("{name}.rs")));
            skipped.push(own.join(name));
        }
        parsed.push((path, text, visitor.found));
    }
    parsed
        .into_iter()
        .filter(|(path, _, _)| !skipped.iter().any(|skip| path.starts_with(skip)))
        .map(|(path, text, literals)| Source {
            rel: rel(root, &path),
            text,
            literals,
        })
        .collect()
}

fn markers_of(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter_map(|line| line.trim_start().strip_prefix(MARKER))
        .map(|id| id.trim().to_string())
        .collect()
}

fn test_ref(root: &Path, reference: &str, row: &str, rule: &'static str, out: &mut Vec<Finding>) {
    let Some((path, name)) = reference.split_once("::") else {
        find(
            out,
            rule,
            row,
            format!("{reference:?} is not <repo path>::<fn name>"),
        );
        return;
    };
    match std::fs::read_to_string(root.join(path)) {
        Ok(text) => match witness_fn(&text, name) {
            Witness::Test => {}
            Witness::NotATest => find(
                out,
                rule,
                row,
                format!("fn {name} in {path} is not a test function (no #[test] or #[tokio::test]): no test run executes it"),
            ),
            Witness::Ignored => find(
                out,
                rule,
                row,
                format!("fn {name} in {path} is #[ignore]d: a default test run never executes it"),
            ),
            Witness::Nested => find(
                out,
                rule,
                row,
                format!("fn {name} in {path} is declared inside another function: the test harness never runs it"),
            ),
            Witness::Missing => find(out, rule, row, format!("{path} has no fn {name}")),
            Witness::Unparsable => find(out, rule, row, format!("{path} does not parse as Rust")),
        },
        Err(_) => find(out, rule, row, format!("{path} is unreadable")),
    }
}

fn spec_ids(root: &Path) -> Result<BTreeSet<String>, String> {
    let text =
        std::fs::read_to_string(root.join(SPECS_FILE)).map_err(|e| format!("{SPECS_FILE}: {e}"))?;
    Ok(text
        .lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix("id: \"")?;
            Some(rest[..rest.find('"')?].to_string())
        })
        .collect())
}

/// Every finding for the tree under `root`.
pub fn audit(root: &Path) -> Vec<Finding> {
    let mut out = Vec::new();
    let text = match std::fs::read_to_string(root.join(TABLE)) {
        Ok(text) => text,
        Err(error) => {
            find(&mut out, "table-unreadable", TABLE, error.to_string());
            return out;
        }
    };
    let table: Table = match toml::from_str(&text) {
        Ok(table) => table,
        Err(error) => {
            find(&mut out, "table-unparsable", TABLE, error.to_string());
            return out;
        }
    };
    if table.schema != SCHEMA {
        find(
            &mut out,
            "table-schema",
            TABLE,
            format!("schema must be {SCHEMA}"),
        );
    }
    controls(root, &table, &mut out);
    holes(root, &table, &mut out);
    code_scan(root, &table, &mut out);
    out
}

fn controls(root: &Path, table: &Table, out: &mut Vec<Finding>) {
    let mut seen = BTreeSet::new();
    for c in &table.control {
        let at = format!("control {}", c.id);
        if !snake(&c.id, false) {
            find(out, "control-id", &at, "id must match ^[a-z][a-z0-9_]*$");
        }
        if !seen.insert(c.id.as_str()) {
            find(out, "control-duplicate", &at, "id is listed twice");
        }
        for (what, value) in [
            ("title", &c.title),
            ("guards", &c.guards),
            ("undecidable", &c.undecidable),
            ("owner", &c.owner),
        ] {
            if value.trim().is_empty() {
                find(out, "control-field-empty", &at, format!("{what} is empty"));
            }
        }
        let ruled = c.ruling.as_deref().is_some_and(|r| !r.trim().is_empty());
        match c.failure_mode {
            FailureMode::UnwitnessedContinue => {
                if c.id != WITNESS_ID {
                    find(
                        out,
                        "unwitnessed-continue-id",
                        &at,
                        format!(
                            "unwitnessed_continue is allowed only on the control `{WITNESS_ID}`"
                        ),
                    );
                }
                if !ruled {
                    find(
                        out,
                        "ruling-missing",
                        &at,
                        "unwitnessed_continue needs a ruling",
                    );
                }
            }
            FailureMode::OpenHole => match c.open_hole {
                None => find(
                    out,
                    "open-hole-missing",
                    &at,
                    "open_hole needs an open_hole id",
                ),
                Some(id) => match table.hole.iter().find(|h| h.id == id) {
                    None => find(
                        out,
                        "open-hole-unknown",
                        &at,
                        format!("hole {id} is not in the table"),
                    ),
                    Some(h) if h.status == HoleStatus::Closed => find(
                        out,
                        "open-hole-closed",
                        &at,
                        format!("hole {id} is closed; the control cannot stay open_hole"),
                    ),
                    Some(_) => {}
                },
            },
            FailureMode::Closed => {}
        }
        if c.failure_mode != FailureMode::OpenHole && c.open_hole.is_some() {
            find(
                out,
                "open-hole-stray",
                &at,
                "open_hole is set on a control that is not open_hole",
            );
        }
        if let Some(switch) = &c.switch {
            if switch.key.trim().is_empty() || switch.ruling.trim().is_empty() {
                find(
                    out,
                    "switch-incomplete",
                    &at,
                    "a switch needs a key and a ruling",
                );
            }
            if switch.absent.trim() != "closed" && !ruled {
                find(
                    out,
                    "ruling-missing",
                    &at,
                    format!(
                        "switch {} opens the control when absent ({}); the control needs a ruling",
                        switch.key, switch.absent
                    ),
                );
            }
        }
        if c.tests.is_empty() {
            find(
                out,
                "tests-missing",
                &at,
                "a control needs at least one test",
            );
        }
        for reference in &c.tests {
            test_ref(root, reference, &at, "test-missing", out);
        }
        for reference in &c.fault_injection {
            test_ref(root, reference, &at, "fault-injection-missing", out);
        }
        for site in &c.external_sites {
            external_site(root, c, site, &at, out);
        }
    }
}

/// One `external_sites` entry: a file outside the scan that holds one of the row's codes.
fn external_site(root: &Path, c: &Control, site: &str, at: &str, out: &mut Vec<Finding>) {
    if scanned(site) {
        find(
            out,
            "external-site-scanned",
            at,
            format!(
                "{site} is inside the scan: give it a `{MARKER} {}` marker instead",
                c.id
            ),
        );
        return;
    }
    let Ok(text) = std::fs::read_to_string(root.join(site)) else {
        find(
            out,
            "external-site-unreadable",
            at,
            format!("{site} is unreadable"),
        );
        return;
    };
    let holds_a_code = syn::parse_file(&text).is_ok_and(|file| {
        let mut visitor = Literals::default();
        visitor.visit_file(&file);
        c.codes.iter().any(|code| visitor.found.contains(code))
    });
    if !holds_a_code {
        find(
            out,
            "external-site-code-missing",
            at,
            format!("{site} holds none of the row's codes as a production literal"),
        );
    }
}

/// Whether `site` (a repo path) is a source the code scan reads.
fn scanned(site: &str) -> bool {
    let parts: Vec<&str> = site.split('/').collect();
    matches!(
        parts.as_slice(),
        [group @ ("crates" | "spirits"), member, "src", ..] if !(*group == "crates" && *member == FROZEN_CRATE)
    )
}

fn holes(root: &Path, table: &Table, out: &mut Vec<Finding>) {
    let specs = match spec_ids(root) {
        Ok(ids) => ids,
        Err(error) => {
            find(out, "specs-unreadable", SPECS_FILE, error);
            BTreeSet::new()
        }
    };
    let ids: BTreeSet<&str> = table.control.iter().map(|c| c.id.as_str()).collect();
    let mut seen = BTreeSet::new();
    for id in 1..=7 {
        if !table.hole.iter().any(|h| h.id == id) {
            find(
                out,
                "hole-missing",
                format!("hole {id}"),
                "holes 1 to 7 must all have a row",
            );
        }
    }
    for h in &table.hole {
        let at = format!("hole {}", h.id);
        if !(1..=7).contains(&h.id) {
            find(out, "hole-id", &at, "id must be 1 to 7");
        }
        if !seen.insert(h.id) {
            find(out, "hole-duplicate", &at, "id is listed twice");
        }
        if h.name.trim().is_empty() || h.owner.trim().is_empty() {
            find(out, "hole-field-empty", &at, "name and owner are required");
        }
        for control in &h.controls {
            if !ids.contains(control.as_str()) {
                find(
                    out,
                    "hole-control-unresolved",
                    &at,
                    format!("control {control} has no row"),
                );
            }
        }
        let named_open = table
            .control
            .iter()
            .filter(|c| c.failure_mode == FailureMode::OpenHole && c.open_hole == Some(h.id))
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>();
        if h.status == HoleStatus::Closed {
            if !named_open.is_empty() {
                find(
                    out,
                    "hole-closed-while-open-control",
                    &at,
                    format!("closed, but open_hole control(s) {named_open:?} name it"),
                );
            }
            match h.witness.as_deref() {
                None => find(out, "witness-missing", &at, "a closed hole needs a witness"),
                Some(witness) => test_ref(root, witness, &at, "witness-missing", out),
            }
            match h.verify_leg.as_deref() {
                None => find(
                    out,
                    "verify-leg-missing",
                    &at,
                    "a closed hole needs a verify_leg",
                ),
                Some(leg) => {
                    let own = format!("claim.hole{}.", h.id);
                    let tail = leg.strip_prefix(&own).unwrap_or("");
                    if tail.is_empty()
                        || !tail
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                    {
                        find(
                            out,
                            "verify-leg-foreign",
                            &at,
                            format!("{leg} must match claim.hole{}.<name>", h.id),
                        );
                    } else if !specs.contains(leg) {
                        find(
                            out,
                            "verify-leg-undefined",
                            &at,
                            format!("{leg} is not an id in SPECS of {SPECS_FILE}"),
                        );
                    }
                }
            }
        }
    }
}

fn code_scan(root: &Path, table: &Table, out: &mut Vec<Finding>) {
    let mut listed: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for c in &table.control {
        for code in &c.codes {
            listed.entry(code.as_str()).or_default().push(c.id.as_str());
        }
    }
    for f in &table.family {
        if !family_prefix(&f.prefix) {
            find(
                out,
                "family-prefix",
                &f.prefix,
                "prefix must match ^[a-z]+(_[a-z]+)*_$",
            );
        }
    }
    let sources = production_sources(root, out);
    let ids: BTreeSet<&str> = table.control.iter().map(|c| c.id.as_str()).collect();
    let mut with_marker: BTreeSet<&str> = BTreeSet::new();
    let markers: Vec<BTreeSet<String>> = sources.iter().map(|s| markers_of(&s.text)).collect();
    for (source, found) in sources.iter().zip(&markers) {
        for id in found {
            if ids.contains(id.as_str()) {
                with_marker.insert(id.as_str());
            } else {
                find(
                    out,
                    "marker-without-row",
                    &source.rel,
                    format!("marker names {id}, which has no row"),
                );
            }
        }
    }
    for c in &table.control {
        if !with_marker.contains(c.id.as_str()) {
            find(
                out,
                "row-without-marker",
                format!("control {}", c.id),
                "no `// maos-control: <id>` marker in production source",
            );
        }
    }
    for (source, found) in sources.iter().zip(&markers) {
        let mut reported = BTreeSet::new();
        for literal in &source.literals {
            if !code_shaped(literal) || !reported.insert(literal.as_str()) {
                continue;
            }
            let Some(family) = table
                .family
                .iter()
                .find(|f| literal.len() > f.prefix.len() && literal.starts_with(&f.prefix))
            else {
                continue;
            };
            if family.ignore.iter().any(|i| i == literal) {
                continue;
            }
            match listed.get(literal.as_str()) {
                None => find(
                    out,
                    "code-unlisted",
                    &source.rel,
                    format!("\"{literal}\" matches family {} and is in no row's codes", family.prefix),
                ),
                Some(owners) if !owners.iter().any(|id| found.contains(*id)) => find(
                    out,
                    "code-site-unmarked",
                    &source.rel,
                    format!("\"{literal}\" is listed by {owners:?}; this file carries none of their markers"),
                ),
                Some(_) => {}
            }
        }
    }
}

pub fn run(root: &Path, json: bool) -> Result<(), String> {
    let findings = audit(root);
    let passed = findings.is_empty();
    if json {
        println!(
            "{}",
            serde_json::json!({"gate": "check-failure-modes", "passed": passed, "findings": findings})
        );
    } else if passed {
        println!("check-failure-modes: PASSED");
    } else {
        for f in &findings {
            eprintln!("check-failure-modes: {} {}: {}", f.rule, f.at, f.detail);
        }
    }
    if passed {
        Ok(())
    } else {
        Err(format!(
            "check-failure-modes: FAILED ({} finding(s))",
            findings.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const TABLE_TEXT: &str = r#"schema = "maos.failure-modes.v1"

[[control]]
id = "gate_a"
title = "A"
guards = "a thing"
failure_mode = "closed"
undecidable = "refuses"
codes = ["budget_refused"]
tests = ["crates/c/tests/t.rs::a_test"]
owner = "E35"

[[control]]
id = "gate_b"
title = "B"
guards = "b thing"
failure_mode = "open_hole"
open_hole = 3
undecidable = "continues, recorded"
tests = ["crates/c/tests/t.rs::a_test"]
owner = "E35"

[[hole]]
id = 3
name = "metering"
controls = ["gate_b"]
status = "open"
owner = "E35"

[[hole]]
id = 1
name = "one"
status = "open"
owner = "E35"

[[hole]]
id = 2
name = "two"
status = "open"
owner = "E35"

[[hole]]
id = 4
name = "four"
status = "open"
owner = "E35"

[[hole]]
id = 5
name = "five"
status = "open"
owner = "E35"

[[hole]]
id = 6
name = "six"
status = "open"
owner = "E35"

[[hole]]
id = 7
name = "seven"
status = "open"
owner = "E35"

[[family]]
prefix = "budget_"
ignore = ["budget_ms"]
"#;

    struct Tree {
        dir: tempfile::TempDir,
    }

    impl Tree {
        fn new() -> Self {
            let tree = Self {
                dir: tempfile::tempdir().unwrap(),
            };
            tree.put(TABLE, TABLE_TEXT);
            tree.put("crates/c/tests/t.rs", "#[test]\nfn a_test() {}\n");
            tree.put(
                "crates/c/src/lib.rs",
                "// maos-control: gate_a\n// maos-control: gate_b\nfn f() -> &'static str { \"budget_refused\" }\n",
            );
            tree.put(SPECS_FILE, "pub const SPECS: [Spec; 1] = [\n    Spec {\n        id: \"claim.hole3.metering\",\n    },\n];\n");
            tree
        }

        fn put(&self, path: &str, text: &str) {
            let full = self.dir.path().join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, text).unwrap();
        }

        fn table(&self, edit: impl Fn(&str) -> String) {
            self.put(TABLE, &edit(TABLE_TEXT));
        }

        fn rules(&self) -> Vec<&'static str> {
            audit(self.dir.path()).into_iter().map(|f| f.rule).collect()
        }
    }

    #[test]
    fn a_consistent_tree_passes() {
        assert_eq!(Tree::new().rules(), Vec::<&str>::new());
    }

    #[test]
    fn an_unreadable_or_unknown_key_table_fails() {
        let tree = Tree::new();
        fs::remove_file(tree.dir.path().join(TABLE)).unwrap();
        assert_eq!(tree.rules(), ["table-unreadable"]);
        tree.table(|t| {
            t.replace(
                "owner = \"E35\"\n\n[[control]]",
                "owner = \"E35\"\nstray = 1\n\n[[control]]",
            )
        });
        assert_eq!(tree.rules(), ["table-unparsable"]);
    }

    #[test]
    fn a_marker_with_no_row_fails() {
        let tree = Tree::new();
        tree.put("crates/c/src/other.rs", "// maos-control: ghost\n");
        assert_eq!(tree.rules(), ["marker-without-row"]);
    }

    #[test]
    fn a_row_with_no_marker_fails() {
        let tree = Tree::new();
        tree.put(
            "crates/c/src/lib.rs",
            "// maos-control: gate_a\nfn f() -> &'static str { \"budget_refused\" }\n",
        );
        assert_eq!(tree.rules(), ["row-without-marker"]);
    }

    #[test]
    fn a_witness_that_is_not_a_test_function_fails() {
        // A helper of the right name, a commented-out attribute and a test attribute on another
        // function all leave `a_test` unexecuted.
        for source in [
            "fn a_test() {}\n",
            "// #[test]\nfn a_test() {}\n",
            "#[test]\nfn other() {}\nfn a_test() {}\n",
            "#[allow(dead_code)]\nfn a_test() {}\n",
            "#[cfg(test)]\nmod t { pub fn a_test() {} }\n",
        ] {
            let tree = Tree::new();
            tree.put("crates/c/tests/t.rs", source);
            assert_eq!(tree.rules(), ["test-missing", "test-missing"], "{source:?}");
        }
        // The message names the missing test attribute, not a missing function.
        let tree = Tree::new();
        tree.put("crates/c/tests/t.rs", "fn a_test() {}\n");
        let findings = audit(tree.dir.path());
        assert!(
            findings
                .iter()
                .all(|f| f.detail.contains("not a test function")),
            "{findings:?}"
        );
    }

    #[test]
    fn a_closed_hole_whose_witness_is_a_planted_helper_fails() {
        let tree = Tree::new();
        let good = "crates/c/tests/t.rs::a_test";
        assert_eq!(
            closed(&tree, good, "claim.hole3.metering"),
            Vec::<&str>::new()
        );
        tree.put(
            "crates/c/tests/t.rs",
            "#[test]\nfn a_test() {}\nfn planted() {}\n",
        );
        assert_eq!(
            closed(
                &tree,
                "crates/c/tests/t.rs::planted",
                "claim.hole3.metering"
            ),
            ["witness-missing"]
        );
    }

    #[test]
    fn every_test_attribute_form_the_witnesses_use_is_a_test() {
        for source in [
            "#[test]\nfn a_test() {}\n",
            "#[tokio::test]\nasync fn a_test() {}\n",
            "#[tokio::test(flavor = \"multi_thread\", worker_threads = 2)]\nasync fn a_test() {}\n",
            "#[cfg(feature = \"online-adapters\")]\n#[test]\nfn a_test() {}\n",
            "#[cfg(test)]\nmod t {\n    #[test]\n    fn a_test() {}\n}\n",
        ] {
            let tree = Tree::new();
            tree.put("crates/c/tests/t.rs", source);
            assert!(tree.rules().is_empty(), "{source:?}: {:?}", tree.rules());
        }
    }

    #[test]
    fn an_ignored_or_nested_test_is_not_a_witness_and_cfg_attr_test_is() {
        for source in [
            "#[test]\n#[ignore]\nfn a_test() {}\n",
            "#[test]\n#[ignore = \"slow\"]\nfn a_test() {}\n",
            "#[cfg_attr(unix, ignore)]\n#[test]\nfn a_test() {}\n",
            "fn outer() {\n    #[test]\n    fn a_test() {}\n}\n",
        ] {
            let tree = Tree::new();
            tree.put("crates/c/tests/t.rs", source);
            assert_eq!(tree.rules(), ["test-missing", "test-missing"], "{source:?}");
        }
        for source in [
            "#[cfg_attr(unix, test)]\nfn a_test() {}\n",
            "#[cfg_attr(feature = \"x\", test, allow(dead_code))]\nfn a_test() {}\n",
            "#[cfg_attr(unix, tokio::test)]\nasync fn a_test() {}\n",
        ] {
            let tree = Tree::new();
            tree.put("crates/c/tests/t.rs", source);
            assert!(tree.rules().is_empty(), "{source:?}: {:?}", tree.rules());
        }
        // One runnable function of the name is enough, wherever its twin is.
        let tree = Tree::new();
        tree.put(
            "crates/c/tests/t.rs",
            "#[cfg(unix)]\n#[test]\nfn a_test() {}\n#[cfg(not(unix))]\n#[test]\n#[ignore]\nfn a_test() {}\n",
        );
        assert!(tree.rules().is_empty());
    }

    #[test]
    fn a_witness_in_a_file_that_does_not_parse_fails() {
        let tree = Tree::new();
        tree.put("crates/c/tests/t.rs", "#[test]\nfn a_test( {\n");
        assert_eq!(tree.rules(), ["test-missing", "test-missing"]);
    }

    #[test]
    fn a_missing_test_function_fails() {
        let tree = Tree::new();
        tree.put("crates/c/tests/t.rs", "fn another() {}\n");
        assert_eq!(tree.rules(), ["test-missing", "test-missing"]);
    }

    #[test]
    fn a_new_family_literal_with_no_row_fails() {
        let tree = Tree::new();
        tree.put(
            "crates/c/src/lib.rs",
            "// maos-control: gate_a\n// maos-control: gate_b\nfn f() -> &'static str { \"budget_refused\" }\nfn g() { refuse(\"budget_planted\"); }\n",
        );
        let found = audit(tree.dir.path());
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].rule, "code-unlisted");
        assert!(found[0].detail.contains("budget_planted"));
    }

    #[test]
    fn test_only_and_ignored_literals_are_not_codes() {
        let tree = Tree::new();
        tree.put(
            "crates/c/src/lib.rs",
            "// maos-control: gate_a\n// maos-control: gate_b\nfn f() -> &'static str { \"budget_refused\" }\nfn g() { let _ = \"budget_ms\"; }\n#[cfg(test)]\nmod tests { fn t() { let _ = \"budget_planted\"; } }\n#[cfg(test)]\nmod split;\n",
        );
        tree.put(
            "crates/c/src/split.rs",
            "fn t() { let _ = \"budget_planted\"; }\n",
        );
        assert_eq!(tree.rules(), Vec::<&str>::new());
    }

    #[test]
    fn a_second_site_without_the_marker_fails() {
        let tree = Tree::new();
        tree.put(
            "crates/c/src/second.rs",
            "fn g() -> &'static str { \"budget_refused\" }\n",
        );
        assert_eq!(tree.rules(), ["code-site-unmarked"]);
    }

    fn with_external_site(tree: &Tree, site: &str) {
        tree.table(|t| {
            t.replacen(
                "codes = [\"budget_refused\"]",
                &format!("codes = [\"budget_refused\"]\nexternal_sites = [\"{site}\"]"),
                1,
            )
        });
    }

    #[test]
    fn a_code_site_outside_the_scan_is_accounted_by_its_row_and_needs_no_marker() {
        let tree = Tree::new();
        tree.put(
            "crates/maos-kernel-core/src/io.rs",
            "fn refuse() -> &'static str { \"budget_refused\" }\n",
        );
        with_external_site(&tree, "crates/maos-kernel-core/src/io.rs");
        assert_eq!(tree.rules(), Vec::<&str>::new());
    }

    #[test]
    fn an_external_site_that_is_gone_or_holds_no_code_of_the_row_fails() {
        let tree = Tree::new();
        with_external_site(&tree, "crates/maos-kernel-core/src/io.rs");
        assert_eq!(tree.rules(), ["external-site-unreadable"]);
        tree.put(
            "crates/maos-kernel-core/src/io.rs",
            "fn refuse() -> &'static str { \"something_else\" }\n// \"budget_refused\"\n",
        );
        assert_eq!(tree.rules(), ["external-site-code-missing"]);
        tree.put(
            "crates/maos-kernel-core/src/io.rs",
            "#[cfg(test)]\nmod t { fn x() { let _ = \"budget_refused\"; } }\n",
        );
        assert_eq!(tree.rules(), ["external-site-code-missing"]);
    }

    #[test]
    fn an_external_site_inside_the_scan_is_refused_so_the_marker_rule_stays_the_only_way_in() {
        let tree = Tree::new();
        with_external_site(&tree, "crates/c/src/lib.rs");
        assert_eq!(tree.rules(), ["external-site-scanned"]);
    }

    #[test]
    fn unwitnessed_continue_is_for_the_witness_only_and_needs_a_ruling() {
        let tree = Tree::new();
        tree.table(|t| {
            t.replacen(
                "failure_mode = \"closed\"",
                "failure_mode = \"unwitnessed_continue\"",
                1,
            )
        });
        assert_eq!(tree.rules(), ["unwitnessed-continue-id", "ruling-missing"]);
        tree.table(|t| {
            t.replacen("id = \"gate_a\"", "id = \"witness\"", 1)
                .replacen(
                    "failure_mode = \"closed\"",
                    "failure_mode = \"unwitnessed_continue\"\nruling = \"ruled\"",
                    1,
                )
        });
        let rules = tree.rules();
        assert!(
            !rules.contains(&"unwitnessed-continue-id") && !rules.contains(&"ruling-missing"),
            "{rules:?}"
        );
    }

    #[test]
    fn a_switch_that_opens_the_control_needs_a_ruling() {
        let tree = Tree::new();
        tree.table(|t| {
            t.replacen(
                "undecidable = \"refuses\"",
                "undecidable = \"refuses\"\nswitch = { key = \"k\", absent = \"warn\", ruling = \"r\" }",
                1,
            )
        });
        assert_eq!(tree.rules(), ["ruling-missing"]);
        tree.table(|t| {
            t.replacen(
                "undecidable = \"refuses\"",
                "undecidable = \"refuses\"\nruling = \"ruled\"\nswitch = { key = \"k\", absent = \"warn\", ruling = \"r\" }",
                1,
            )
        });
        assert_eq!(tree.rules(), Vec::<&str>::new());
    }

    #[test]
    fn an_open_hole_control_must_name_an_open_hole() {
        let tree = Tree::new();
        tree.table(|t| t.replace("open_hole = 3", "open_hole = 8"));
        assert_eq!(tree.rules(), ["open-hole-unknown"]);
        tree.table(|t| t.replacen("status = \"open\"", "status = \"closed\"\nwitness = \"crates/c/tests/t.rs::a_test\"\nverify_leg = \"claim.hole3.metering\"", 1));
        assert_eq!(
            tree.rules(),
            ["open-hole-closed", "hole-closed-while-open-control"]
        );
    }

    #[test]
    fn a_hole_control_that_does_not_resolve_fails() {
        let tree = Tree::new();
        tree.table(|t| {
            t.replace(
                "controls = [\"gate_b\"]",
                "controls = [\"gate_b\", \"gate_x\"]",
            )
        });
        assert_eq!(tree.rules(), ["hole-control-unresolved"]);
    }

    #[test]
    fn a_deleted_hole_a_malformed_family_prefix_and_a_malformed_leg_fail() {
        let tree = Tree::new();
        let rules = tree.rules();
        assert_eq!(rules, Vec::<&str>::new());
        tree.put(TABLE, &TABLE_TEXT.replace("id = 3\nname", "id = 9\nname"));
        assert!(tree.rules().contains(&"hole-missing"), "{:?}", tree.rules());
        tree.table(|t| t.replace("prefix = \"budget_\"", "prefix = \"budget2_\""));
        assert!(tree.rules().contains(&"family-prefix"));
        tree.table(|t| t.replace("prefix = \"budget_\"", "prefix = \"budget__\""));
        assert!(tree.rules().contains(&"family-prefix"));
        let tree = Tree::new();
        assert_eq!(
            closed(&tree, "crates/c/tests/t.rs::a_test", "claim.hole3.out-2"),
            ["verify-leg-foreign"]
        );
    }

    fn closed(tree: &Tree, witness: &str, leg: &str) -> Vec<&'static str> {
        tree.table(|t| {
            t.replace(
                "failure_mode = \"open_hole\"\nopen_hole = 3",
                "failure_mode = \"closed\"",
            )
            .replacen(
                "status = \"open\"",
                &format!("status = \"closed\"\nwitness = \"{witness}\"\nverify_leg = \"{leg}\""),
                1,
            )
        });
        tree.rules()
    }

    #[test]
    fn a_closed_hole_needs_a_real_witness_and_its_own_defined_leg() {
        let tree = Tree::new();
        let good = "crates/c/tests/t.rs::a_test";
        assert_eq!(
            closed(&tree, good, "claim.hole3.metering"),
            Vec::<&str>::new()
        );
        assert_eq!(
            closed(&tree, "crates/c/tests/t.rs::nope", "claim.hole3.metering"),
            ["witness-missing"]
        );
        assert_eq!(
            closed(&tree, good, "claim.hole3.other"),
            ["verify-leg-undefined"]
        );
        assert_eq!(
            closed(&tree, good, "claim.hole4.metering"),
            ["verify-leg-foreign"]
        );
    }
}
