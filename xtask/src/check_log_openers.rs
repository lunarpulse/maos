#![forbid(unsafe_code)]

//! `check-log-openers` — every place production code opens a SQLite database, held to a list
//! (E36 C-10, AD-35; story 36.2-A).
//!
//! `xtask/log-openers.toml` (schema `maos.log-openers.v1`, strict) lists every production site that
//! opens a database by file, enclosing function and API, with a purpose and the reason it is allowed.
//! A site is the one opener (`opener`) or a database that holds no log or segment (`not_log`, with the
//! reason). There is no third status: a log or segment connection that does not come from the opener
//! has no place in the list and fails the check.
//! The check parses `crates/*/src`, `spirits/*/src` and each member's build script with `syn`,
//! resolves `use` and `type` aliases per file, and fails when the tree and the list disagree.
//!
//! A site is:
//! - a path ending `Connection::open*` or `Connection::from_handle*` (any import, alias, qualified or
//!   function-value form), or a path whose last segment starts with `sqlite3_open`;
//! - a string literal that is an `ATTACH` statement, in code or inside a macro call's tokens;
//! - a `pub use` or `pub type` that hands out `Connection` (or a public glob of the `rusqlite` root),
//!   because a rename in another file is not followed.
//!
//! The scan skips items that only compile under `cfg(test)` (`cfg(test)`, `cfg(all(test, ..))`,
//! `cfg(any(test, ..))` whose every branch needs `test`, and `#[test]`), including out-of-line
//! `#[cfg(test)] mod x;` files, and items gated by the dev-only feature `test-kit`; `tests/`, `benches/` and `examples/` are outside `src`.
//!
//! It fails when:
//! - the list is unreadable, unparsable, has an unknown key or another schema, or an entry has no
//!   purpose or no reason, or twice names one `(file, function, api)`;
//! - a site is not listed (a moved site is an unlisted site plus a stale entry; the message says
//!   where it seems to have gone), or an entry matches no site, or the count of an entry is wrong;
//! - the entry marked `opener` is not the one in `crates/maos-tlog/src/log_connection.rs`, or that file
//!   holds a site that is not marked `opener`, or no `opener` entry exists, or the opener's body has no
//!   `PRAGMA secure_delete = ON` string literal.
//!
//! **Claim boundary.** Every log and segment connection in production code is built by the opener or
//! the tree fails (E36-REQ-155, E36-REQ-156), and the opener sets `secure_delete`. The gate cannot tell
//! a log from another database: a `not_log` entry is a claim the reviewer of the register accepts, and
//! the behaviour tests (delete a value, scan the file) show what the opener's connections do. Not followed: a macro defined in one file and invoked in another (the site is the
//! definition), an `include_str!` of SQL, an `ATTACH` assembled from pieces, a connection obtained
//! through a macro-generated alias, and databases opened by code outside `crates/` and `spirits/` (`xtask` is tooling).

use crate::check_failure_modes::item_attrs;
use crate::check_outbound_sites::{members, rel};
use crate::fs_walk;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use syn::visit::Visit;

const REGISTER: &str = "xtask/log-openers.toml";
const SCHEMA: &str = "maos.log-openers.v1";
/// The one file that may hold an `opener` site: the log-connection opener module.
const OPENER_FILE: &str = "crates/maos-tlog/src/log_connection.rs";
/// The function in [`OPENER_FILE`] that opens the connection and must switch `secure_delete` on.
const OPENER_FN: &str = "open_log_connection_with_busy_timeout";
const CLAIM: &str =
    "holds every place production code opens a database to the one opener or to a `not_log` entry \
    with a reason, and checks that the opener sets secure_delete (E36-REQ-155, E36-REQ-156); it \
    cannot tell a log from another database, so a `not_log` entry is a reviewed claim";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Register {
    schema: String,
    #[serde(default)]
    site: Vec<Site>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Site {
    path: String,
    function: String,
    api: String,
    /// How many times the API occurs in the function; a different count is a finding (default 1).
    #[serde(default = "one")]
    count: usize,
    status: Status,
    purpose: String,
    why: String,
}

fn one() -> usize {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    /// The one connection opener (`open_log_connection`).
    Opener,
    /// A database that is neither a log nor a segment (a memory tier store, a workflow store, an
    /// in-memory scratch database, a benchmark's throw-away file), with the reason in `why`.
    NotLog,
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

/// `(path, enclosing function, api)`.
type Key = (String, String, String);
/// How many times each key occurs.
type Hits = BTreeMap<Key, usize>;

fn site_at(path: &str, function: &str) -> String {
    format!("{path} :: {function}")
}

/// The rest of `text` after a bound parameter (`?`, `?1`, `:name`, `@name`, `$name`) or a quoted file
/// name at its start.
fn skip_operand(text: &str) -> Option<&str> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut chars = text.chars();
    match chars.next()? {
        '?' => Some(text[1..].trim_start_matches(|c: char| c.is_ascii_digit())),
        ':' | '@' | '$' => {
            let rest = &text[1..];
            let name = rest.len() - rest.trim_start_matches(word).len();
            (name > 0).then(|| &rest[name..])
        }
        quote @ ('\'' | '"') => text[1..].find(quote).map(|end| &text[end + 2..]),
        _ => None,
    }
}

/// Whether a string is an `ATTACH` statement: `ATTACH DATABASE ..` in any case, or
/// `ATTACH <parameter or quoted file> AS ..`. Prose such as "attach the file" is not.
fn is_attach(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut from = 0;
    while let Some(offset) = lower[from..].find("attach") {
        let start = from + offset;
        let end = start + "attach".len();
        from = end;
        if start > 0 && word(lower.as_bytes()[start - 1]) {
            continue;
        }
        let rest = lower[end..].trim_start();
        if rest.len() == lower[end..].len() {
            continue;
        }
        if rest
            .strip_prefix("database")
            .is_some_and(|after| after.starts_with(char::is_whitespace))
        {
            return true;
        }
        if let Some(after) = skip_operand(rest) {
            let after = after.trim_start();
            if after.len() < rest.len()
                && after
                    .strip_prefix("as")
                    .is_some_and(|tail| !tail.as_bytes().first().is_some_and(|b| word(*b)))
            {
                return true;
            }
        }
    }
    false
}

/// The API a resolved path names, if it opens a database. `aliases` are the names any file of the
/// scan gives to `Connection` (a private `type` or `use .. as`), which a sibling file reaches
/// through a crate path such as `crate::Db::open`.
fn classify(segs: &[String], aliases: &BTreeSet<String>) -> Option<String> {
    let last = segs.last()?.as_str();
    if last.starts_with("sqlite3_open") {
        return Some(last.to_string());
    }
    let n = segs.len();
    if n >= 2
        && (segs[n - 2] == "Connection" || aliases.contains(&segs[n - 2]))
        && (last.starts_with("open") || last.starts_with("from_handle"))
    {
        return Some(format!("Connection::{last}"));
    }
    None
}

/// Whether a `cfg` predicate holds only when `test` does.
fn meta_requires_test(meta: &syn::Meta) -> bool {
    match meta {
        syn::Meta::Path(path) => path.is_ident("test"),
        syn::Meta::List(list) => {
            let Ok(inner) = list.parse_args_with(
                syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
            ) else {
                return false;
            };
            if list.path.is_ident("all") {
                inner.iter().any(meta_requires_test)
            } else if list.path.is_ident("any") {
                !inner.is_empty() && inner.iter().all(meta_requires_test)
            } else {
                false
            }
        }
        // `test-kit` is the dev-only feature of test-support modules (`maos-tlog`'s `testkit`): by
        // convention it is enabled from `[dev-dependencies]` only, so it never reaches a release graph.
        syn::Meta::NameValue(pair) => {
            pair.path.is_ident("feature")
                && matches!(&pair.value, syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(name), .. }) if name.value() == "test-kit")
        }
    }
}

fn test_only(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("test")
            || (attr.path().is_ident("cfg")
                && attr
                    .parse_args::<syn::Meta>()
                    .is_ok_and(|meta| meta_requires_test(&meta)))
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Collect,
    Scan,
}

struct FileScan {
    rel: String,
    phase: Phase,
    aliases: BTreeMap<String, Vec<String>>,
    stack: Vec<String>,
    hits: Hits,
    /// Out-of-line `#[cfg(test)] mod name;` declarations.
    test_mods: Vec<String>,
    /// The directory of this file: `#[path]` and `include!` name files relative to it.
    dir: PathBuf,
    /// Files named by `#[path = ".."] mod x;` and `include!("..")`, found in the collect phase.
    extra_files: Vec<PathBuf>,
    /// Names any file gives to `Connection`.
    global_aliases: BTreeSet<String>,
    /// The type of each enclosing `impl`, so that `Self::open` is `Connection::open` in an impl for
    /// `Connection` (or for an alias of it).
    self_types: Vec<Vec<String>>,
}

impl FileScan {
    fn new(rel: &str, dir: PathBuf) -> Self {
        Self {
            dir,
            extra_files: Vec::new(),
            global_aliases: BTreeSet::new(),
            self_types: Vec::new(),
            rel: rel.to_string(),
            phase: Phase::Collect,
            aliases: BTreeMap::new(),
            stack: Vec::new(),
            hits: Hits::new(),
            test_mods: Vec::new(),
        }
    }

    fn function(&self) -> String {
        if self.stack.is_empty() {
            "<module>".to_string()
        } else {
            self.stack.join("::")
        }
    }

    fn resolve(&self, mut segs: Vec<String>) -> Vec<String> {
        if segs.first().is_some_and(|first| first == "Self") {
            if let Some(ty) = self.self_types.last().filter(|ty| !ty.is_empty()) {
                let mut next = ty.clone();
                next.extend(segs.drain(1..));
                segs = next;
            }
        }
        for _ in 0..4 {
            let Some(first) = segs.first() else { break };
            match self.aliases.get(first) {
                Some(target) if target.first() != Some(first) => {
                    let mut next = target.clone();
                    next.extend(segs.drain(1..));
                    segs = next;
                }
                _ => break,
            }
        }
        segs
    }

    fn record(&mut self, api: String) {
        if self.phase == Phase::Scan {
            let key = (self.rel.to_string(), self.function(), api);
            *self.hits.entry(key).or_insert(0) += 1;
        }
    }

    fn hit_path(&mut self, segs: Vec<String>) {
        if self.phase != Phase::Scan || segs.is_empty() {
            return;
        }
        if let Some(api) = classify(&self.resolve(segs), &self.global_aliases) {
            self.record(api);
        }
    }

    fn literal(&mut self, text: &str) {
        if self.phase == Phase::Scan && is_attach(text) {
            self.record("ATTACH".to_string());
        }
    }

    fn walk_tokens(&mut self, tokens: proc_macro2::TokenStream) {
        use proc_macro2::TokenTree;
        let toks: Vec<TokenTree> = tokens.into_iter().collect();
        let colon =
            |t: Option<&TokenTree>| matches!(t, Some(TokenTree::Punct(p)) if p.as_char() == ':');
        let mut i = 0;
        while i < toks.len() {
            match &toks[i] {
                TokenTree::Group(group) => self.walk_tokens(group.stream()),
                TokenTree::Literal(literal) => {
                    let text = literal.to_string();
                    let value = syn::parse_str::<syn::LitStr>(&text)
                        .map(|string| string.value())
                        .unwrap_or(text);
                    self.literal(&value);
                }
                TokenTree::Ident(ident) => {
                    let mut segs = vec![ident.to_string()];
                    let mut j = i + 1;
                    while colon(toks.get(j)) && colon(toks.get(j + 1)) {
                        let Some(TokenTree::Ident(next)) = toks.get(j + 2) else {
                            break;
                        };
                        segs.push(next.to_string());
                        j += 3;
                    }
                    self.hit_path(segs);
                    i = j;
                    continue;
                }
                TokenTree::Punct(_) => {}
            }
            i += 1;
        }
    }

    /// A public name that hands `Connection` to other files: its renames there are not followed.
    fn public_connection(&mut self, resolved: &[String], via: &str) {
        let hands_out = resolved.last().is_some_and(|last| last == "Connection");
        if hands_out {
            self.record(format!("{via} Connection"));
        }
    }
}

fn flatten(
    prefix: &mut Vec<String>,
    tree: &syn::UseTree,
    out: &mut Vec<(String, Vec<String>)>,
    globs: &mut Vec<Vec<String>>,
) {
    match tree {
        syn::UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            flatten(prefix, &p.tree, out, globs);
            prefix.pop();
        }
        syn::UseTree::Name(n) => {
            if n.ident == "self" {
                if let Some(last) = prefix.last() {
                    out.push((last.clone(), prefix.clone()));
                }
            } else {
                let mut path = prefix.clone();
                path.push(n.ident.to_string());
                out.push((n.ident.to_string(), path));
            }
        }
        syn::UseTree::Rename(r) => {
            let mut path = prefix.clone();
            if r.ident != "self" {
                path.push(r.ident.to_string());
            }
            out.push((r.rename.to_string(), path));
        }
        syn::UseTree::Glob(_) => globs.push(prefix.clone()),
        syn::UseTree::Group(g) => {
            for item in &g.items {
                flatten(prefix, item, out, globs);
            }
        }
    }
}

fn self_type_name(ty: &syn::Type) -> String {
    match ty {
        syn::Type::Path(p) => p
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_else(|| "_".to_string()),
        syn::Type::Reference(r) => self_type_name(&r.elem),
        _ => "_".to_string(),
    }
}

fn path_idents(path: &syn::Path) -> Vec<String> {
    path.segments.iter().map(|s| s.ident.to_string()).collect()
}

impl<'ast> Visit<'ast> for FileScan {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        if test_only(item_attrs(item)) {
            if let syn::Item::Mod(module) = item {
                if module.content.is_none() {
                    self.test_mods.push(module.ident.to_string());
                }
            }
            return;
        }
        syn::visit::visit_item(self, item);
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        self.stack.push(item.sig.ident.to_string());
        syn::visit::visit_item_fn(self, item);
        self.stack.pop();
    }

    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if self.phase == Phase::Collect && item.content.is_none() {
            for attr in &item.attrs {
                if let syn::Meta::NameValue(pair) = &attr.meta {
                    if let (
                        true,
                        syn::Expr::Lit(syn::ExprLit {
                            lit: syn::Lit::Str(path),
                            ..
                        }),
                    ) = (pair.path.is_ident("path"), &pair.value)
                    {
                        self.extra_files.push(self.dir.join(path.value()));
                    }
                }
            }
        }
        self.stack.push(item.ident.to_string());
        syn::visit::visit_item_mod(self, item);
        self.stack.pop();
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        self.stack.push(self_type_name(&item.self_ty));
        self.self_types.push(match &*item.self_ty {
            syn::Type::Path(p) if p.qself.is_none() => path_idents(&p.path),
            _ => Vec::new(),
        });
        syn::visit::visit_item_impl(self, item);
        self.self_types.pop();
        self.stack.pop();
    }

    fn visit_item_trait(&mut self, item: &'ast syn::ItemTrait) {
        self.stack.push(item.ident.to_string());
        syn::visit::visit_item_trait(self, item);
        self.stack.pop();
    }

    fn visit_item_const(&mut self, item: &'ast syn::ItemConst) {
        self.stack.push(format!("const {}", item.ident));
        syn::visit::visit_item_const(self, item);
        self.stack.pop();
    }

    fn visit_item_static(&mut self, item: &'ast syn::ItemStatic) {
        self.stack.push(format!("static {}", item.ident));
        syn::visit::visit_item_static(self, item);
        self.stack.pop();
    }

    fn visit_item_macro(&mut self, item: &'ast syn::ItemMacro) {
        match &item.ident {
            Some(name) => {
                self.stack.push(format!("macro_rules!{name}"));
                syn::visit::visit_item_macro(self, item);
                self.stack.pop();
            }
            None => syn::visit::visit_item_macro(self, item),
        }
    }

    fn visit_impl_item(&mut self, item: &'ast syn::ImplItem) {
        if let syn::ImplItem::Fn(function) = item {
            if test_only(&function.attrs) {
                return;
            }
        }
        syn::visit::visit_impl_item(self, item);
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        self.stack.push(item.sig.ident.to_string());
        syn::visit::visit_impl_item_fn(self, item);
        self.stack.pop();
    }

    fn visit_trait_item(&mut self, item: &'ast syn::TraitItem) {
        if let syn::TraitItem::Fn(function) = item {
            if test_only(&function.attrs) {
                return;
            }
        }
        syn::visit::visit_trait_item(self, item);
    }

    fn visit_trait_item_fn(&mut self, item: &'ast syn::TraitItemFn) {
        self.stack.push(item.sig.ident.to_string());
        syn::visit::visit_trait_item_fn(self, item);
        self.stack.pop();
    }

    fn visit_item_type(&mut self, item: &'ast syn::ItemType) {
        if let syn::Type::Path(p) = &*item.ty {
            if p.qself.is_none() {
                match self.phase {
                    Phase::Collect => {
                        self.aliases
                            .insert(item.ident.to_string(), path_idents(&p.path));
                    }
                    Phase::Scan => {
                        if !matches!(item.vis, syn::Visibility::Inherited) {
                            let resolved = self.resolve(path_idents(&p.path));
                            self.public_connection(&resolved, "pub type");
                        }
                    }
                }
            }
        }
        syn::visit::visit_item_type(self, item);
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        let mut flat = Vec::new();
        let mut globs = Vec::new();
        flatten(&mut Vec::new(), &item.tree, &mut flat, &mut globs);
        if self.phase == Phase::Collect {
            for (local, path) in flat {
                if local != "_" {
                    self.aliases.insert(local, path);
                }
            }
            return;
        }
        if matches!(item.vis, syn::Visibility::Inherited) {
            return;
        }
        for (_, path) in flat {
            let resolved = self.resolve(path);
            self.public_connection(&resolved, "pub use");
        }
        for glob in globs {
            let resolved = self.resolve(glob);
            if resolved.first().is_some_and(|first| first == "rusqlite") {
                self.record(format!("pub use {}::*", resolved.join("::")));
            }
        }
    }

    fn visit_expr_path(&mut self, expr: &'ast syn::ExprPath) {
        if self.phase == Phase::Scan {
            let mut segs = Vec::new();
            if let Some(q) = &expr.qself {
                if let syn::Type::Path(ty) = &*q.ty {
                    segs.extend(path_idents(&ty.path));
                }
                if let Some(last) = expr.path.segments.last() {
                    segs.push(last.ident.to_string());
                }
            } else {
                segs = path_idents(&expr.path);
            }
            self.hit_path(segs);
        }
        syn::visit::visit_expr_path(self, expr);
    }

    fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
        self.literal(&lit.value());
    }

    fn visit_attribute(&mut self, _: &'ast syn::Attribute) {}

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if self.phase == Phase::Collect && mac.path.is_ident("include") {
            if let Ok(path) = mac.parse_body::<syn::LitStr>() {
                self.extra_files.push(self.dir.join(path.value()));
            }
        }
        self.walk_tokens(mac.tokens.clone());
    }
}

/// `path` without `.` and `..` components, so a file reached twice is one file.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Every site in the production sources, with its count. Files named by `#[path]` or `include!`
/// are scanned wherever they stand, outside `src` included.
fn scan_sources(root: &Path, out: &mut Vec<Finding>) -> Hits {
    let mut queue = Vec::new();
    for member in members(root) {
        fs_walk::collect_rs_files(&member.join("src"), &mut queue);
        // A build script runs on the build host and can open a database like any source (an
        // explicit `[package] build = "path"` included).
        let script = std::fs::read_to_string(member.join("Cargo.toml"))
            .ok()
            .and_then(|text| toml::from_str::<toml::Value>(&text).ok())
            .and_then(|m| {
                m.get("package")
                    .and_then(|p| p.get("build"))
                    .and_then(|b| b.as_str().map(str::to_string))
            })
            .unwrap_or_else(|| "build.rs".to_string());
        let script = member.join(script);
        if script.is_file() {
            queue.push(script);
        }
    }
    let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
    let mut scans: Vec<(PathBuf, String, syn::File)> = Vec::new();
    // Collect phase for every file, following `#[path]` and `include!` until nothing new appears.
    let mut collected: Vec<FileScan> = Vec::new();
    queue.sort();
    while let Some(path) = queue.pop() {
        let path = normalize(&path);
        if !seen.insert(path.clone()) {
            continue;
        }
        let at = rel(root, &path);
        let Ok(text) = std::fs::read_to_string(&path) else {
            find(out, "source-unreadable", at, "cannot read the file");
            continue;
        };
        let file = match syn::parse_file(&text) {
            Ok(file) => file,
            Err(error) => {
                find(out, "source-unparsable", at, error.to_string());
                continue;
            }
        };
        let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let mut scan = FileScan::new(&at, dir);
        scan.visit_file(&file);
        queue.extend(std::mem::take(&mut scan.extra_files));
        collected.push(scan);
        scans.push((path, at, file));
    }
    let global: BTreeSet<String> = collected
        .iter()
        .flat_map(|scan| {
            scan.aliases
                .iter()
                .filter(|(name, target)| {
                    name.as_str() != "Connection"
                        && scan
                            .resolve((*target).clone())
                            .last()
                            .is_some_and(|l| l == "Connection")
                })
                .map(|(name, _)| name.clone())
        })
        .collect();
    let mut parsed: Vec<(PathBuf, Hits)> = Vec::new();
    let mut skipped: Vec<PathBuf> = Vec::new();
    for (mut scan, (path, _, file)) in collected.into_iter().zip(scans) {
        scan.global_aliases = global.clone();
        scan.phase = Phase::Scan;
        scan.stack.clear();
        scan.test_mods.clear();
        scan.visit_file(&file);
        let dir = path.parent().unwrap_or(Path::new("."));
        let own = match path.file_name().and_then(|n| n.to_str()) {
            Some("mod.rs" | "lib.rs" | "main.rs") => dir.to_path_buf(),
            _ => dir.join(path.file_stem().unwrap_or_default()),
        };
        for name in &scan.test_mods {
            skipped.push(own.join(format!("{name}.rs")));
            skipped.push(own.join(name));
        }
        parsed.push((path, scan.hits));
    }
    let mut hits = Hits::new();
    for (path, found) in parsed {
        if skipped.iter().any(|skip| path.starts_with(skip)) {
            continue;
        }
        hits.extend(found);
    }
    hits
}

fn load_register(root: &Path, out: &mut Vec<Finding>) -> Option<Register> {
    let text = match std::fs::read_to_string(root.join(REGISTER)) {
        Ok(text) => text,
        Err(error) => {
            find(out, "register-unreadable", REGISTER, error.to_string());
            return None;
        }
    };
    let register: Register = match toml::from_str(&text) {
        Ok(register) => register,
        Err(error) => {
            find(out, "register-unparsable", REGISTER, error.to_string());
            return None;
        }
    };
    if register.schema != SCHEMA {
        find(
            out,
            "register-unparsable",
            REGISTER,
            format!(
                "schema is {:?}, expected {SCHEMA:?}",
                register.schema.as_str()
            ),
        );
        return None;
    }
    Some(register)
}

/// Collects the string literals of one function body.
struct Literals(Vec<String>);

impl<'ast> Visit<'ast> for Literals {
    fn visit_lit_str(&mut self, lit: &'ast syn::LitStr) {
        self.0.push(lit.value());
    }
}

/// Whether a statement string turns `secure_delete` on (`PRAGMA secure_delete = ON`, `= 1`, `= TRUE`).
fn sets_secure_delete(statement: &str) -> bool {
    let squeezed: String = statement
        .to_ascii_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    ["on", "1", "true", "yes"]
        .iter()
        .any(|value| squeezed.contains(&format!("pragmasecure_delete={value}")))
}

/// The opener must set `secure_delete` itself: the claim of the gate rests on it.
fn check_opener_sets_secure_delete(root: &Path, out: &mut Vec<Finding>) {
    let missing = |out: &mut Vec<Finding>, detail: String| {
        find(
            out,
            "opener-no-secure-delete",
            site_at(OPENER_FILE, OPENER_FN),
            detail,
        );
    };
    let Ok(text) = std::fs::read_to_string(root.join(OPENER_FILE)) else {
        return missing(out, format!("{OPENER_FILE} is unreadable"));
    };
    let Ok(file) = syn::parse_file(&text) else {
        return missing(out, format!("{OPENER_FILE} does not parse"));
    };
    struct Body(Option<Vec<String>>);
    impl<'ast> Visit<'ast> for Body {
        fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
            if item.sig.ident == OPENER_FN {
                let mut literals = Literals(Vec::new());
                literals.visit_block(&item.block);
                self.0 = Some(literals.0);
            }
            syn::visit::visit_item_fn(self, item);
        }
    }
    let mut body = Body(None);
    body.visit_file(&file);
    match body.0 {
        None => missing(out, format!("{OPENER_FILE} has no function {OPENER_FN}")),
        Some(literals) if !literals.iter().any(|l| sets_secure_delete(l)) => missing(
            out,
            format!("{OPENER_FN} has no `PRAGMA secure_delete = ON` statement"),
        ),
        Some(_) => {}
    }
}

pub fn audit(root: &Path) -> Vec<Finding> {
    let mut out = Vec::new();
    let Some(register) = load_register(root, &mut out) else {
        return out;
    };
    let hits = scan_sources(root, &mut out);

    let mut listed: BTreeMap<Key, &Site> = BTreeMap::new();
    for site in &register.site {
        let at = site_at(&site.path, &site.function);
        if site.purpose.trim().is_empty() || site.why.trim().is_empty() || site.count == 0 {
            find(
                &mut out,
                "register-incomplete",
                &at,
                format!(
                    "the entry for {} needs a purpose, a reason it is allowed and a count of at least 1",
                    site.api
                ),
            );
        }
        let key = (site.path.clone(), site.function.clone(), site.api.clone());
        if listed.insert(key, site).is_some() {
            find(
                &mut out,
                "register-duplicate",
                &at,
                format!("{} is listed twice", site.api),
            );
        }
        let in_opener_file = site.path == OPENER_FILE;
        match (site.status, in_opener_file) {
            (Status::Opener, false) => find(
                &mut out,
                "opener-misplaced",
                &at,
                format!("an `opener` entry must be in {OPENER_FILE}"),
            ),
            (Status::NotLog, true) => find(
                &mut out,
                "opener-misplaced",
                &at,
                format!("{OPENER_FILE} is the opener; its sites are not `not_log`"),
            ),
            _ => {}
        }
    }
    if !register
        .site
        .iter()
        .any(|site| site.status == Status::Opener)
    {
        find(
            &mut out,
            "opener-missing",
            REGISTER,
            format!("no entry is marked `opener`; the opener lives in {OPENER_FILE}"),
        );
    }

    check_opener_sets_secure_delete(root, &mut out);

    let unlisted: Vec<&Key> = hits
        .keys()
        .filter(|key| !listed.contains_key(*key))
        .collect();
    for key in &unlisted {
        let (path, function, api) = key;
        find(
            &mut out,
            "unlisted-open",
            site_at(path, function),
            format!(
                "{api} (x{}) opens or hands out a database and is not in {REGISTER}; open it through \
                 `open_log_connection`, or list it as `not_log` with the reason it holds no log or segment",
                hits[*key]
            ),
        );
    }
    for (key, site) in &listed {
        let (path, function, api) = key;
        match hits.get(key) {
            None => {
                let moved = unlisted
                    .iter()
                    .find(|other| other.2 == *api && (other.1 == *function || other.0 == *path))
                    .map(|other| {
                        format!(
                            "; it seems to have moved to {}",
                            site_at(&other.0, &other.1)
                        )
                    })
                    .unwrap_or_default();
                find(
                    &mut out,
                    "stale-entry",
                    site_at(path, function),
                    format!("{api} is listed but no longer occurs there{moved}"),
                );
            }
            Some(&seen) if seen != site.count => find(
                &mut out,
                "count-changed",
                site_at(path, function),
                format!(
                    "{api} occurs {seen} time(s) but the list says {}",
                    site.count
                ),
            ),
            Some(_) => {}
        }
    }
    out
}

pub fn run(root: &Path, json: bool) -> Result<(), String> {
    let findings = audit(root);
    let passed = findings.is_empty();
    if json {
        println!(
            "{}",
            serde_json::json!({
                "gate": "check-log-openers",
                "passed": passed,
                "findings": findings,
                "claim": CLAIM,
            })
        );
    } else if passed {
        println!("check-log-openers: PASSED");
        println!("check-log-openers: this gate {CLAIM}");
    } else {
        for f in &findings {
            eprintln!("check-log-openers: {} {}: {}", f.rule, f.at, f.detail);
        }
        eprintln!("check-log-openers: this gate {CLAIM}");
    }
    if passed {
        Ok(())
    } else {
        Err(format!(
            "check-log-openers: FAILED ({} finding(s))",
            findings.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const AUDIT_FILE: &str = "crates/audit/src/lib.rs";
    const AUDIT_SRC: &str = "pub fn read(p: &std::path::Path) {\n    \
        let _ = rusqlite::Connection::open_with_flags(p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY);\n}\n";
    const OPENER_SRC: &str =
        "pub fn open_log_connection_with_busy_timeout(p: &std::path::Path) {\n    \
        let _ = rusqlite::Connection::open_with_flags(p, rusqlite::OpenFlags::default());\n    \
        let _ = \"PRAGMA secure_delete = ON;\";\n}\n";

    fn register(extra: &str) -> String {
        format!(
            r#"schema = "maos.log-openers.v1"

[[site]]
path = "{AUDIT_FILE}"
function = "read"
api = "Connection::open_with_flags"
status = "not_log"
purpose = "read-only audit query"
why = "reads a database that holds no log"

[[site]]
path = "{OPENER_FILE}"
function = "open_log_connection_with_busy_timeout"
api = "Connection::open_with_flags"
status = "opener"
purpose = "the one connection opener"
why = "it is the opener"
{extra}"#
        )
    }

    struct Tree {
        dir: tempfile::TempDir,
    }

    impl Tree {
        fn new() -> Self {
            let tree = Self {
                dir: tempfile::tempdir().unwrap(),
            };
            tree.put(REGISTER, &register(""));
            tree.put(AUDIT_FILE, AUDIT_SRC);
            tree.put(OPENER_FILE, OPENER_SRC);
            tree
        }

        fn put(&self, path: &str, text: &str) {
            let full = self.dir.path().join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, text).unwrap();
        }

        fn findings(&self) -> Vec<Finding> {
            audit(self.dir.path())
        }

        fn rules(&self) -> Vec<&'static str> {
            self.findings().into_iter().map(|f| f.rule).collect()
        }

        /// The `at` of every finding of one rule.
        fn at(&self, rule: &str) -> Vec<String> {
            self.findings()
                .into_iter()
                .filter(|f| f.rule == rule)
                .map(|f| f.at)
                .collect()
        }
    }

    #[test]
    fn a_consistent_tree_passes() {
        assert_eq!(Tree::new().rules(), Vec::<&str>::new());
    }

    /// Each planted form is a database open the register does not list; the gate must name the file
    /// and the function it sits in.
    #[test]
    fn every_planted_form_of_an_unlisted_open_is_named_with_its_file_and_function() {
        let cases: &[(&str, &str, &str)] = &[
            (
                "plain open",
                "pub fn fresh(p: &std::path::Path) { let _ = rusqlite::Connection::open_with_flags(p, rusqlite::OpenFlags::default()); }",
                "fresh",
            ),
            (
                "aliased import",
                "use rusqlite::Connection as Db;\npub fn via_alias(p: &std::path::Path) { let _ = Db::open(p); }",
                "via_alias",
            ),
            (
                "renamed crate",
                "use rusqlite as sql;\npub fn via_crate(p: &std::path::Path) { let _ = sql::Connection::open_with_flags(p, sql::OpenFlags::default()); }",
                "via_crate",
            ),
            (
                "grouped import with self rename",
                "use rusqlite::{self as sql, Connection};\npub fn grouped(p: &std::path::Path) { let _ = sql::Connection::open(p); let _ = Connection::open(p); }",
                "grouped",
            ),
            (
                "type alias",
                "type Db = rusqlite::Connection;\npub fn via_type(p: &std::path::Path) { let _ = Db::open(p); }",
                "via_type",
            ),
            (
                "function value",
                "use rusqlite::Connection;\npub fn as_value() { let open = Connection::open; let _ = open(\"x\"); }",
                "as_value",
            ),
            (
                "qualified path",
                "pub fn qualified(p: &std::path::Path) { let _ = <rusqlite::Connection>::open(p); }",
                "qualified",
            ),
            (
                "glob import",
                "use rusqlite::*;\npub fn globbed() { let _ = Connection::open(\":memory:\"); }",
                "globbed",
            ),
            (
                "in a macro call",
                "pub fn in_macro(p: &std::path::Path) { println!(\"{:?}\", rusqlite::Connection::open(p).is_ok()); }",
                "in_macro",
            ),
            (
                "aliased inside a nested macro call",
                "use rusqlite::Connection as Db;\npub fn in_nested_macro() { let _ = vec![Some(Db::open(\"x\"))]; }",
                "in_nested_macro",
            ),
            (
                "in a macro_rules body",
                "macro_rules! dial { ($p:expr) => { rusqlite::Connection::open($p) }; }",
                "macro_rules!dial",
            ),
            (
                "method of a type",
                "pub struct Store;\nimpl Store { pub fn go(&self) { let _ = rusqlite::Connection::open(\"x\"); } }",
                "Store::go",
            ),
            (
                "inline module",
                "mod inner { pub fn deep() { let _ = rusqlite::Connection::open(\"x\"); } }",
                "inner::deep",
            ),
            (
                "raw handle",
                "pub fn raw() { unsafe { rusqlite::ffi::sqlite3_open_v2(a, b, c, d) }; }",
                "raw",
            ),
            (
                "adopted handle",
                "pub fn adopt() { let _ = unsafe { rusqlite::Connection::from_handle(h) }; }",
                "adopt",
            ),
            (
                "ATTACH statement",
                "pub fn attach(c: &rusqlite::Connection) { let _ = c.execute(\"ATTACH DATABASE ?1 AS other\", []); }",
                "attach",
            ),
            (
                "ATTACH with a bound file, lower case",
                "pub fn attach_lower(c: &C) { let _ = c.execute_batch(\"attach ?1 as seg\"); }",
                "attach_lower",
            ),
            (
                "ATTACH built in a macro",
                "pub fn attach_fmt(p: &str) -> String { format!(\"ATTACH '{p}' AS x\") }",
                "attach_fmt",
            ),
            (
                "ATTACH in a raw string",
                "pub fn attach_raw() -> &'static str { r#\"ATTACH \"x.db\" AS y\"# }",
                "attach_raw",
            ),
            (
                "public re-export of Connection",
                "pub use rusqlite::Connection as Db;",
                "<module>",
            ),
            (
                "public type alias of Connection",
                "pub type Db = rusqlite::Connection;",
                "<module>",
            ),
            (
                "item gated only by any(test, feature)",
                "#[cfg(any(test, feature = \"x\"))]\npub fn gated() { let _ = rusqlite::Connection::open(\"x\"); }",
                "gated",
            ),
            (
                "item gated by not(test)",
                "#[cfg(not(test))]\npub fn prod_only() { let _ = rusqlite::Connection::open(\"x\"); }",
                "prod_only",
            ),
        ];
        for (label, source, function) in cases {
            let tree = Tree::new();
            tree.put("crates/audit/src/planted.rs", source);
            let at = format!("crates/audit/src/planted.rs :: {function}");
            assert!(
                tree.at("unlisted-open").contains(&at),
                "{label}: expected an unlisted-open at {at}, got {:?}",
                tree.findings()
            );
        }
    }

    #[test]
    fn code_behind_the_dev_only_test_kit_feature_is_not_scanned_but_another_feature_is() {
        let tree = Tree::new();
        tree.put(
            "crates/audit/src/kit.rs",
            "#[cfg(any(test, feature = \"test-kit\"))]\npub fn kit() { let _ = rusqlite::Connection::open(\"x\"); }\n\
             #[cfg(feature = \"other\")]\npub fn other() { let _ = rusqlite::Connection::open(\"x\"); }\n",
        );
        assert_eq!(
            tree.at("unlisted-open"),
            vec!["crates/audit/src/kit.rs :: other".to_string()]
        );
    }

    #[test]
    fn self_open_in_an_impl_for_connection_is_a_site() {
        let tree = Tree::new();
        tree.put(
            "crates/audit/src/ext.rs",
            "use rusqlite::Connection;\npub trait Ext { fn mk(p: &std::path::Path) -> Self; }\n\
             impl Ext for Connection { fn mk(p: &std::path::Path) -> Self { Self::open(p).unwrap() } }\n",
        );
        assert!(
            tree.at("unlisted-open")
                .contains(&"crates/audit/src/ext.rs :: Connection::mk".to_string()),
            "{:?}",
            tree.findings()
        );
    }

    #[test]
    fn a_private_alias_reached_through_a_crate_path_from_another_file_is_a_site() {
        let tree = Tree::new();
        tree.put(
            "crates/audit/src/lib.rs",
            "type Db = rusqlite::Connection;\nmod child;\n",
        );
        tree.put(
            "crates/audit/src/child.rs",
            "pub fn go(p: &std::path::Path) { let _ = crate::Db::open(p); }\n",
        );
        assert!(
            tree.at("unlisted-open")
                .contains(&"crates/audit/src/child.rs :: go".to_string()),
            "{:?}",
            tree.findings()
        );
    }

    #[test]
    fn files_named_by_path_attributes_and_include_are_scanned_wherever_they_stand() {
        let tree = Tree::new();
        tree.put(
            "crates/audit/src/hop.rs",
            "#[path = \"../shared/x.rs\"]\nmod x;\ninclude!(\"../shared/y.rs\");\n",
        );
        tree.put(
            "crates/audit/shared/x.rs",
            "pub fn via_path(p: &std::path::Path) { let _ = rusqlite::Connection::open_with_flags(p, rusqlite::OpenFlags::default()); }\n",
        );
        tree.put(
            "crates/audit/shared/y.rs",
            "pub fn via_include(p: &std::path::Path) { let _ = rusqlite::Connection::open_with_flags(p, rusqlite::OpenFlags::default()); }\n",
        );
        let at = tree.at("unlisted-open");
        assert!(
            at.contains(&"crates/audit/shared/x.rs :: via_path".to_string()),
            "{at:?}"
        );
        assert!(
            at.contains(&"crates/audit/shared/y.rs :: via_include".to_string()),
            "{at:?}"
        );
    }

    #[test]
    fn a_helper_is_named_and_its_caller_is_not() {
        let tree = Tree::new();
        tree.put(
            "crates/audit/src/helper.rs",
            "use rusqlite::Connection;\n\
             fn helper(p: &std::path::Path) -> rusqlite::Result<Connection> { Connection::open(p) }\n\
             pub fn caller(p: &std::path::Path) { let _ = helper(p); }\n",
        );
        assert_eq!(
            tree.at("unlisted-open"),
            vec!["crates/audit/src/helper.rs :: helper".to_string()]
        );
    }

    #[test]
    fn a_new_crate_a_spirit_and_a_build_script_are_scanned() {
        for path in [
            "crates/brand-new/src/lib.rs",
            "crates/brand-new/src/bin/tool.rs",
            "spirits/newcomer/src/lib.rs",
            "crates/audit/build.rs",
        ] {
            let tree = Tree::new();
            tree.put(
                path,
                "pub fn fresh() { let _ = rusqlite::Connection::open(\"x\"); }",
            );
            assert_eq!(
                tree.at("unlisted-open"),
                vec![format!("{path} :: fresh")],
                "{path}"
            );
        }
    }

    #[test]
    fn a_second_open_in_a_listed_function_changes_the_count() {
        let tree = Tree::new();
        tree.put(
            AUDIT_FILE,
            "pub fn read(p: &std::path::Path) {\n\
             let _ = rusqlite::Connection::open_with_flags(p, F);\n\
             let _ = rusqlite::Connection::open_with_flags(p, F);\n}\n",
        );
        assert_eq!(tree.rules(), vec!["count-changed"]);
    }

    #[test]
    fn a_different_api_in_a_listed_function_is_unlisted() {
        let tree = Tree::new();
        tree.put(
            AUDIT_FILE,
            "pub fn read(p: &std::path::Path) {\n\
             let _ = rusqlite::Connection::open_with_flags(p, F);\n\
             let _ = rusqlite::Connection::open(p);\n}\n",
        );
        assert_eq!(
            tree.at("unlisted-open"),
            vec![format!("{AUDIT_FILE} :: read")]
        );
    }

    #[test]
    fn a_moved_open_is_an_unlisted_site_and_a_stale_entry_that_says_where_it_went() {
        let tree = Tree::new();
        tree.put(AUDIT_FILE, &AUDIT_SRC.replace("fn read", "fn read_renamed"));
        assert_eq!(
            tree.at("unlisted-open"),
            vec![format!("{AUDIT_FILE} :: read_renamed")]
        );
        let stale = tree.findings();
        let stale = stale.iter().find(|f| f.rule == "stale-entry").unwrap();
        assert_eq!(stale.at, format!("{AUDIT_FILE} :: read"));
        assert!(stale.detail.contains("read_renamed"), "{}", stale.detail);
    }

    #[test]
    fn a_vanished_open_leaves_a_stale_entry() {
        let tree = Tree::new();
        tree.put(AUDIT_FILE, "pub fn read() {}\n");
        assert_eq!(tree.rules(), vec!["stale-entry"]);
        assert_eq!(
            tree.at("stale-entry"),
            vec![format!("{AUDIT_FILE} :: read")]
        );
    }

    #[test]
    fn test_only_code_is_not_scanned() {
        let tree = Tree::new();
        tree.put(
            "crates/audit/src/tests_only.rs",
            "#[cfg(test)]\nmod tests { fn a() { let _ = rusqlite::Connection::open(\"x\"); } }\n\
             #[cfg(all(test, feature = \"x\"))]\nfn b() { let _ = rusqlite::Connection::open(\"x\"); }\n\
             #[test]\nfn c() { let _ = rusqlite::Connection::open(\"x\"); }\n\
             pub struct S;\nimpl S {\n    #[cfg(test)]\n    fn d(&self) { let _ = rusqlite::Connection::open(\"x\"); }\n}\n\
             #[cfg(test)]\nmod out_of_line;\n",
        );
        tree.put(
            "crates/audit/src/tests_only/out_of_line.rs",
            "fn e() { let _ = rusqlite::Connection::open(\"x\"); }\n",
        );
        assert_eq!(tree.rules(), Vec::<&str>::new());
    }

    #[test]
    fn prose_about_attaching_is_not_an_attach_statement() {
        for prose in [
            "attach the file",
            "--attach",
            "reattach as needed",
            "detach database",
            "attach",
            "attach it as a pet",
        ] {
            assert!(!is_attach(prose), "{prose}");
        }
        for statement in [
            "ATTACH DATABASE ?1 AS rot_seg",
            "attach database x as y",
            "ATTACH ?1 AS seg",
            "ATTACH :file AS seg",
            "ATTACH '/tmp/a.db' AS seg",
            "BEGIN; ATTACH \"a.db\" AS seg;",
        ] {
            assert!(is_attach(statement), "{statement}");
        }
    }

    #[test]
    fn an_unreadable_or_malformed_register_fails_closed() {
        let tree = Tree::new();
        fs::remove_file(tree.dir.path().join(REGISTER)).unwrap();
        assert_eq!(tree.rules(), vec!["register-unreadable"]);
        tree.put(REGISTER, &register("unknown_key = 1\n"));
        assert_eq!(tree.rules(), vec!["register-unparsable"]);
        tree.put(
            REGISTER,
            &register("").replace("maos.log-openers.v1", "maos.log-openers.v0"),
        );
        assert_eq!(tree.rules(), vec!["register-unparsable"]);
        tree.put(
            REGISTER,
            "schema = \"maos.log-openers.v1\"\n[[site]]\npath = 1\n",
        );
        assert_eq!(tree.rules(), vec!["register-unparsable"]);
    }

    #[test]
    fn an_entry_needs_a_purpose_a_reason_and_a_unique_key() {
        let tree = Tree::new();
        tree.put(
            REGISTER,
            &register("").replace("read-only audit query", " "),
        );
        assert_eq!(tree.rules(), vec!["register-incomplete"]);
        tree.put(
            REGISTER,
            &register("").replace("reads a database that holds no log", ""),
        );
        assert_eq!(tree.rules(), vec!["register-incomplete"]);
        let twice = register(&format!(
            "\n[[site]]\npath = \"{AUDIT_FILE}\"\nfunction = \"read\"\napi = \"Connection::open_with_flags\"\n\
             status = \"not_log\"\npurpose = \"p\"\nwhy = \"w\"\n"
        ));
        tree.put(REGISTER, &twice);
        assert_eq!(tree.rules(), vec!["register-duplicate"]);
    }

    #[test]
    fn the_opener_entry_must_be_the_one_in_the_opener_file() {
        let tree = Tree::new();
        // Marked `opener` outside the opener file, and the opener file's site marked `not_log`.
        tree.put(
            REGISTER,
            &register("").replace("status = \"not_log\"", "status = \"opener\""),
        );
        assert_eq!(tree.rules(), vec!["opener-misplaced"]);
        tree.put(
            REGISTER,
            &register("").replace("status = \"opener\"", "status = \"not_log\""),
        );
        let mut rules = tree.rules();
        rules.sort_unstable();
        assert_eq!(rules, vec!["opener-misplaced", "opener-missing"]);
    }

    #[test]
    fn an_unlisted_open_in_each_of_the_four_named_crates_is_named_with_file_and_function() {
        // E36-REQ-156: a plain `Connection::open` of a log path in maos-iac, maos-audit, maos-cli or
        // maos-bin fails the check and the finding names the file and the function.
        let tree = Tree::new();
        let planted = [
            "crates/maos-iac/src/adapter/transparency_log/planted.rs",
            "crates/maos-audit/src/planted.rs",
            "crates/maos-cli/src/planted.rs",
            "crates/maos-bin/src/planted.rs",
        ];
        for file in planted {
            tree.put(
                file,
                "pub fn planted(p: &std::path::Path) { let _ = rusqlite::Connection::open(p); }\n",
            );
        }
        let mut named = tree.at("unlisted-open");
        named.sort();
        let mut expected: Vec<String> = planted
            .iter()
            .map(|file| format!("{file} :: planted"))
            .collect();
        expected.sort();
        assert_eq!(named, expected);
    }

    #[test]
    fn a_legacy_exemption_is_refused() {
        // Story 36.2-B removed the status: re-adding an exemption for a log or segment site fails.
        let tree = Tree::new();
        tree.put(
            REGISTER,
            &register("").replace("status = \"not_log\"", "status = \"legacy\""),
        );
        let findings = tree.findings();
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].rule, "register-unparsable");
        assert!(
            findings[0].detail.contains("legacy"),
            "{}",
            findings[0].detail
        );
    }

    #[test]
    fn an_opener_that_does_not_set_secure_delete_is_refused() {
        let tree = Tree::new();
        for body in [
            // No statement at all, a comment that names it, and the pragma turned off.
            "let _ = rusqlite::Connection::open_with_flags(p, rusqlite::OpenFlags::default());",
            "let _ = rusqlite::Connection::open_with_flags(p, rusqlite::OpenFlags::default());\n // PRAGMA secure_delete = ON;\n",
            "let _ = rusqlite::Connection::open_with_flags(p, rusqlite::OpenFlags::default()); let _ = \"PRAGMA secure_delete = OFF;\";",
        ] {
            tree.put(
                OPENER_FILE,
                &format!("pub fn {OPENER_FN}(p: &std::path::Path) {{ {body} }}\n"),
            );
            assert_eq!(tree.rules(), vec!["opener-no-secure-delete"], "{body}");
        }
    }

    #[test]
    fn an_unlisted_open_in_the_opener_file_is_still_refused() {
        let tree = Tree::new();
        tree.put(
            OPENER_FILE,
            &format!(
                "{OPENER_SRC}pub fn second(p: &std::path::Path) {{ let _ = rusqlite::Connection::open_with_flags(p, rusqlite::OpenFlags::default()); }}\n"
            ),
        );
        assert_eq!(
            tree.at("unlisted-open"),
            vec![format!("{OPENER_FILE} :: second")]
        );
    }

    #[test]
    fn the_output_claims_the_requirements_it_checks_and_the_limit_of_not_log() {
        assert!(CLAIM.contains("E36-REQ-155, E36-REQ-156"));
        assert!(CLAIM.contains("cannot tell a log from another database"));
    }

    /// The register in the repository describes the repository: no new, moved or vanished open.
    #[test]
    fn the_real_tree_passes_with_the_committed_register() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("xtask sits one level below the workspace root");
        assert_eq!(audit(root), Vec::<Finding>::new());
    }
}
