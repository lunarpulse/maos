#![forbid(unsafe_code)]

//! `check-outbound-sites` — every place the Host can open a network connection, held to a list (E35 C-3, AD-18).
//!
//! `xtask/outbound-sites.toml` (schema `maos.outbound-sites.v1`, strict) lists every production site that
//! connects, listens, resolves a name, builds an inner HTTP adapter or re-exports one, by file, enclosing
//! function and API, with a contract kind and a reason, and lists the crates allowed to depend on a network
//! client crate. The check parses `crates/*/src` and `spirits/*/src` with `syn`, resolves `use` aliases and
//! type aliases per file, and fails when the tree and the list disagree.
//!
//! It fails when:
//! - the list is unreadable, unparsable, has an unknown key or another schema, or an entry has no reason;
//! - a site is not listed (a moved site is an unlisted site plus a stale entry), or an entry matches no site;
//! - an inner adapter (`IoSubsystemAdapter`, `TimedHttp`, `RegistryHttp`) is constructed outside
//!   `crates/maos-bin/src/outbound_io.rs` and not listed;
//! - the test-support helper `maos_domain::outbound::fixture` is named in production code (never listable);
//! - a crate depends on a network client crate (`[dependencies]`, `[build-dependencies]`, target tables) and is
//!   not listed for it, or a listed dependent no longer does;
//! - an entry's kind does not fit its place (`adapter_factory` outside `outbound_io.rs`, `vetted_connector`
//!   outside `maos-domain`'s `outbound.rs`), or a `vetted_client` entry sits in a file that calls neither
//!   `VettedAddrs::connect_std` nor `connect_begun` nor `connect_tokio` (a client session or pool is listed only beside the
//!   vetted connect that feeds it). A `.connect_std(..)`/`.connect_begun(..)`/`.connect_tokio(..)` counts only when its
//!   receiver is knowably a `VettedAddrs`: it names the type or a `vet*` call, or it is a name bound in the
//!   same function from a parameter typed `VettedAddrs` or a `let` typed or built from one; a call in a
//!   macro body, on a field, or on a value of unknown type does not count.
//!
//! The scan skips `#[cfg(test)]` and `#[test]` items (including out-of-line `#[cfg(test)] mod x;` files);
//! `tests/`, `benches/` and `examples/` are outside `src`. Items under any other `cfg` are scanned.
//!
//! Claim boundary: paths are resolved per file. A glob import of a network crate root is itself a finding; a
//! rename that crosses files without a `pub use` (the `pub use` is a finding) is not followed; a connect hidden
//! behind a trait object or a function pointer built elsewhere is the listed site that built it.

use crate::check_failure_modes::{cfg_test, item_attrs};
use crate::fs_walk;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use syn::visit::Visit;

const ALLOW_LIST: &str = "xtask/outbound-sites.toml";
const SCHEMA: &str = "maos.outbound-sites.v1";
const FACTORY_FILE: &str = "crates/maos-bin/src/outbound_io.rs";
const VETTED_FILE: &str = "crates/maos-domain/src/outbound.rs";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AllowList {
    schema: String,
    network: Network,
    #[serde(default)]
    dependent: Vec<Dependent>,
    #[serde(default)]
    site: Vec<Site>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Network {
    crates: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Dependent {
    #[serde(rename = "crate")]
    krate: String,
    dep: String,
    reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Site {
    path: String,
    function: String,
    api: String,
    kind: Kind,
    reason: String,
    /// How many times the API occurs in the function; a different count is a finding (default 1).
    #[serde(default = "one")]
    count: usize,
}

fn one() -> usize {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Adapter,
    AdapterFactory,
    VettedConnector,
    /// A client session or pool built over a stream `VettedAddrs` opened (rustls `ClientConnection`,
    /// the Postgres pool); accepted only in a file that also calls `VettedAddrs::connect_*`.
    VettedClient,
    Listener,
    OperatorTool,
    Fixture,
    Resolver,
    BuildGenerated,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    /// A connect, listen, resolve or client-construction site: listed by kind.
    Site,
    /// An inner HTTP adapter construction: belongs in the factory.
    AdapterCtor,
    /// The `maos_domain::outbound::fixture` helper: never listable in production code.
    Fixture,
    /// A `.connect_std(..)`, `.connect_begun(..)` or `.connect_tokio(..)` call: the vetted connect, never listed.
    VettedUse,
}

/// `(path, enclosing function, api)`.
type Key = (String, String, String);
/// Class, the first resolved path that named the site, and how many times the key occurs.
type Hits = BTreeMap<Key, (Class, String, usize)>;

/// Adapter types a `Default::default()` can construct without naming them at the call.
const ADAPTER_TYPES: &[&str] = &["TimedHttp", "IoSubsystemAdapter", "RegistryHttp"];

/// Names whose `pub use` re-export hands the capability to other files.
const WATCHED: &[&str] = &[
    "TcpStream",
    "TcpSocket",
    "TcpListener",
    "UdpSocket",
    "TimedHttp",
    "IoSubsystemAdapter",
    "RegistryHttp",
];
/// Crate roots (as identifiers) of the network client crates the scan resolves.
const CLIENT_ROOTS: &[&str] = &[
    "ureq",
    "reqwest",
    "hyper_util",
    "socket2",
    "tokio_postgres",
    "deadpool_postgres",
];
const METHOD_APIS: &[&str] = &["to_socket_addrs", "create_pool"];
/// The only two ways a `VettedAddrs` connects; a call marks its file as a vetted-connector user.
const VETTED_METHODS: &[&str] = &["connect_std", "connect_begun", "connect_tokio"];

/// Whether a syntax tree names `VettedAddrs` or calls a `vet*` function or method.
struct VettedMention(bool);

impl<'ast> Visit<'ast> for VettedMention {
    fn visit_path_segment(&mut self, seg: &'ast syn::PathSegment) {
        if seg.ident == "VettedAddrs" {
            self.0 = true;
        }
        syn::visit::visit_path_segment(self, seg);
    }
    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if call.method.to_string().starts_with("vet") {
            self.0 = true;
        }
        syn::visit::visit_expr_method_call(self, call);
    }
    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let syn::Expr::Path(p) = &*call.func {
            if p.path
                .segments
                .last()
                .is_some_and(|s| s.ident.to_string().starts_with("vet"))
            {
                self.0 = true;
            }
        }
        syn::visit::visit_expr_call(self, call);
    }
}

fn mentions_vetted_type(ty: &syn::Type) -> bool {
    let mut mention = VettedMention(false);
    mention.visit_type(ty);
    mention.0
}

/// Every identifier a pattern binds.
fn pat_idents(pat: &syn::Pat, out: &mut BTreeSet<String>) {
    struct Idents<'a>(&'a mut BTreeSet<String>);
    impl<'ast> Visit<'ast> for Idents<'_> {
        fn visit_pat_ident(&mut self, ident: &'ast syn::PatIdent) {
            self.0.insert(ident.ident.to_string());
            syn::visit::visit_pat_ident(self, ident);
        }
    }
    Idents(out).visit_pat(pat);
}

fn type_fn(prev: &str, last: &str) -> Option<Class> {
    match prev {
        "TcpStream" if last.starts_with("connect") => Some(Class::Site),
        "TcpSocket" => Some(Class::Site),
        "UdpSocket" if matches!(last, "bind" | "connect") => Some(Class::Site),
        "TcpListener" if last == "bind" => Some(Class::Site),
        "ClientConnection" if last == "new" => Some(Class::Site),
        "PolicedIo" if last == "new" => Some(Class::Site),
        "IoSubsystemAdapter" | "RegistryHttp" if last == "new" => Some(Class::AdapterCtor),
        "TimedHttp" if matches!(last, "new" | "default" | "for_oauth" | "scoped") => {
            Some(Class::AdapterCtor)
        }
        _ => None,
    }
}

/// The API a resolved path names, if it is one the gate watches.
fn classify(segs: &[String]) -> Option<(String, Class)> {
    if let Some(at) = segs
        .windows(2)
        .position(|w| w[0] == "outbound" && w[1] == "fixture")
    {
        return Some((segs[at..].join("::"), Class::Fixture));
    }
    let last = segs.last()?.as_str();
    if last == "lookup_host" {
        return Some(("lookup_host".to_string(), Class::Site));
    }
    let n = segs.len();
    if n >= 2 {
        if let Some(class) = type_fn(&segs[n - 2], last) {
            return Some((format!("{}::{last}", segs[n - 2]), class));
        }
        let rooted = match segs[0].as_str() {
            "ureq" => matches!(
                last,
                "agent"
                    | "get"
                    | "post"
                    | "put"
                    | "delete"
                    | "head"
                    | "patch"
                    | "options"
                    | "request"
                    | "request_url"
                    | "new"
                    | "builder"
                    | "build"
                    | "new_with_config"
                    | "new_with_defaults"
                    | "with_config"
            ),
            "reqwest" => matches!(
                last,
                "get" | "post" | "put" | "delete" | "head" | "patch" | "new" | "builder" | "build"
            ),
            "socket2" => matches!(last, "new" | "connect" | "connect_timeout"),
            "deadpool_postgres" => {
                matches!(last, "new" | "builder" | "from_config" | "create_pool")
            }
            "hyper_util" => segs.iter().any(|s| s == "client"),
            "tokio_postgres" => last == "connect",
            _ => false,
        };
        if rooted {
            return Some((segs.join("::"), Class::Site));
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Collect,
    Scan,
}

struct FileScan<'a> {
    rel: &'a str,
    phase: Phase,
    aliases: BTreeMap<String, Vec<String>>,
    stack: Vec<String>,
    hits: Hits,
    /// Out-of-line `#[cfg(test)] mod name;` declarations.
    test_mods: Vec<String>,
    /// In-file struct name to its named fields whose type names an adapter, with that adapter.
    adapter_fields: BTreeMap<String, Vec<(String, String)>>,
    /// The adapter named by the return type of each enclosing function.
    returns: Vec<Option<String>>,
    /// Per enclosing function, the names known to hold a `VettedAddrs` (a parameter typed so, or a
    /// `let` typed or built from `VettedAddrs` or a `vet*` call).
    vetted: Vec<BTreeSet<String>>,
}

impl<'a> FileScan<'a> {
    /// The adapter type a declared type names anywhere in it (through the file's aliases).
    fn adapter_in(&self, ty: &syn::Type) -> Option<String> {
        struct Names(Vec<String>);
        impl<'ast> Visit<'ast> for Names {
            fn visit_path_segment(&mut self, seg: &'ast syn::PathSegment) {
                self.0.push(seg.ident.to_string());
                syn::visit::visit_path_segment(self, seg);
            }
        }
        let mut names = Names(Vec::new());
        names.visit_type(ty);
        for name in names.0 {
            let resolved = self.resolve(vec![name.clone()]);
            let last = resolved.last().cloned().unwrap_or(name);
            if ADAPTER_TYPES.contains(&last.as_str()) {
                return Some(last);
            }
        }
        None
    }

    /// `Default::default()` or `Default::default` (a function value), possibly parenthesised.
    fn is_default(expr: &syn::Expr) -> bool {
        let tail_is_default = |path: &syn::Path| {
            let ids = path_idents(path);
            ids.len() >= 2 && ids[ids.len() - 2] == "Default" && ids[ids.len() - 1] == "default"
        };
        match expr {
            syn::Expr::Call(call) => match &*call.func {
                syn::Expr::Path(p) => tail_is_default(&p.path),
                _ => false,
            },
            syn::Expr::Path(p) => tail_is_default(&p.path),
            syn::Expr::Paren(p) => Self::is_default(&p.expr),
            syn::Expr::Group(g) => Self::is_default(&g.expr),
            _ => false,
        }
    }

    /// Pushes the adapter a function returns, and flags a tail `Default::default()` of that type.
    fn enter_fn(&mut self, sig: &syn::Signature, block: &syn::Block) {
        let adapter = match &sig.output {
            syn::ReturnType::Type(_, ty) => self.adapter_in(ty),
            syn::ReturnType::Default => None,
        };
        if self.phase == Phase::Scan {
            if let (Some(adapter), Some(syn::Stmt::Expr(tail, None))) =
                (adapter.clone(), block.stmts.last())
            {
                if Self::is_default(tail) {
                    self.default_of(adapter);
                }
            }
        }
        self.returns.push(adapter);
        let mut known = BTreeSet::new();
        for input in &sig.inputs {
            if let syn::FnArg::Typed(typed) = input {
                if mentions_vetted_type(&typed.ty) {
                    pat_idents(&typed.pat, &mut known);
                }
            }
        }
        self.vetted.push(known);
    }

    /// Whether a `connect_*` receiver is knowably a `VettedAddrs`: it names the type or a `vet*`
    /// call (`policy.vet(..)?.connect_std(..)`), or it is a name bound to one in this function.
    fn receiver_is_vetted(&self, receiver: &syn::Expr) -> bool {
        let mut mention = VettedMention(false);
        mention.visit_expr(receiver);
        if mention.0 {
            return true;
        }
        let mut inner = receiver;
        loop {
            match inner {
                syn::Expr::Paren(p) => inner = &p.expr,
                syn::Expr::Group(g) => inner = &g.expr,
                syn::Expr::Reference(r) => inner = &r.expr,
                _ => break,
            }
        }
        match inner {
            syn::Expr::Path(p) if p.path.segments.len() == 1 => self
                .vetted
                .last()
                .is_some_and(|known| known.contains(&p.path.segments[0].ident.to_string())),
            _ => false,
        }
    }

    fn default_of(&mut self, adapter: String) {
        self.record(
            format!("{adapter}::default"),
            Class::AdapterCtor,
            format!("Default::default() typed as {adapter}"),
        );
    }
    fn new(rel: &'a str) -> Self {
        Self {
            rel,
            phase: Phase::Collect,
            aliases: BTreeMap::new(),
            stack: Vec::new(),
            hits: Hits::new(),
            test_mods: Vec::new(),
            adapter_fields: BTreeMap::new(),
            returns: Vec::new(),
            vetted: Vec::new(),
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

    fn record(&mut self, api: String, class: Class, via: String) {
        if self.phase == Phase::Scan {
            let key = (self.rel.to_string(), self.function(), api);
            self.hits.entry(key).or_insert((class, via, 0)).2 += 1;
        }
    }

    fn hit_path(&mut self, segs: Vec<String>) {
        if self.phase != Phase::Scan || segs.is_empty() {
            return;
        }
        let resolved = self.resolve(segs);
        if let Some((api, class)) = classify(&resolved) {
            self.record(api, class, resolved.join("::"));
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
                    let after_dot =
                        i > 0 && matches!(&toks[i - 1], TokenTree::Punct(p) if p.as_char() == '.');
                    if segs.len() == 1 && after_dot && METHOD_APIS.contains(&segs[0].as_str()) {
                        let name = segs[0].clone();
                        self.record(format!(".{name}"), Class::Site, name);
                    } else {
                        self.hit_path(segs);
                    }
                    i = j;
                    continue;
                }
                _ => {}
            }
            i += 1;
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

impl<'ast, 'a> Visit<'ast> for FileScan<'a> {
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

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        self.stack.push(item.sig.ident.to_string());
        self.enter_fn(&item.sig, &item.block);
        syn::visit::visit_item_fn(self, item);
        self.returns.pop();
        self.vetted.pop();
        self.stack.pop();
    }

    fn visit_item_struct(&mut self, item: &'ast syn::ItemStruct) {
        if self.phase == Phase::Collect {
            if let syn::Fields::Named(fields) = &item.fields {
                let mut found = Vec::new();
                for field in &fields.named {
                    if let (Some(name), Some(adapter)) = (&field.ident, self.adapter_in(&field.ty))
                    {
                        found.push((name.to_string(), adapter));
                    }
                }
                if !found.is_empty() {
                    self.adapter_fields.insert(item.ident.to_string(), found);
                }
            }
        }
        syn::visit::visit_item_struct(self, item);
    }

    fn visit_local(&mut self, local: &'ast syn::Local) {
        let typed_vetted = matches!(&local.pat, syn::Pat::Type(t) if mentions_vetted_type(&t.ty));
        let built_vetted = local.init.as_ref().is_some_and(|init| {
            let mut mention = VettedMention(false);
            mention.visit_expr(&init.expr);
            mention.0
        });
        if typed_vetted || built_vetted {
            if let Some(known) = self.vetted.last_mut() {
                pat_idents(&local.pat, known);
            }
        }
        if self.phase == Phase::Scan {
            if let (syn::Pat::Type(typed), Some(init)) = (&local.pat, &local.init) {
                if Self::is_default(&init.expr) {
                    if let Some(adapter) = self.adapter_in(&typed.ty) {
                        self.default_of(adapter);
                    }
                }
            }
        }
        syn::visit::visit_local(self, local);
    }

    fn visit_expr_return(&mut self, ret: &'ast syn::ExprReturn) {
        if self.phase == Phase::Scan {
            if let (Some(expr), Some(Some(adapter))) = (&ret.expr, self.returns.last()) {
                if Self::is_default(expr) {
                    let adapter = adapter.clone();
                    self.default_of(adapter);
                }
            }
        }
        syn::visit::visit_expr_return(self, ret);
    }

    fn visit_expr_struct(&mut self, expr: &'ast syn::ExprStruct) {
        if self.phase == Phase::Scan {
            if let Some(name) = expr.path.segments.last().map(|s| s.ident.to_string()) {
                if let Some(fields) = self.adapter_fields.get(&name).cloned() {
                    for (field, adapter) in &fields {
                        let named_default = expr.fields.iter().any(|f| {
                            matches!(&f.member, syn::Member::Named(m) if m == field)
                                && Self::is_default(&f.expr)
                        });
                        let rest_default = expr.rest.as_deref().is_some_and(Self::is_default);
                        let explicit = expr
                            .fields
                            .iter()
                            .any(|f| matches!(&f.member, syn::Member::Named(m) if m == field));
                        if named_default || (rest_default && !explicit) {
                            self.default_of(adapter.clone());
                        }
                    }
                }
            }
        }
        syn::visit::visit_expr_struct(self, expr);
    }

    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        self.stack.push(item.ident.to_string());
        syn::visit::visit_item_mod(self, item);
        self.stack.pop();
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        self.stack.push(self_type_name(&item.self_ty));
        syn::visit::visit_item_impl(self, item);
        self.stack.pop();
    }

    fn visit_item_trait(&mut self, item: &'ast syn::ItemTrait) {
        self.stack.push(item.ident.to_string());
        syn::visit::visit_item_trait(self, item);
        self.stack.pop();
    }

    fn visit_item_const(&mut self, item: &'ast syn::ItemConst) {
        self.stack.push(format!("const {}", item.ident));
        if self.phase == Phase::Scan && Self::is_default(&item.expr) {
            if let Some(adapter) = self.adapter_in(&item.ty) {
                self.default_of(adapter);
            }
        }
        syn::visit::visit_item_const(self, item);
        self.stack.pop();
    }

    fn visit_item_static(&mut self, item: &'ast syn::ItemStatic) {
        self.stack.push(format!("static {}", item.ident));
        if self.phase == Phase::Scan && Self::is_default(&item.expr) {
            if let Some(adapter) = self.adapter_in(&item.ty) {
                self.default_of(adapter);
            }
        }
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
            if cfg_test(&function.attrs) {
                return;
            }
        }
        syn::visit::visit_impl_item(self, item);
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        self.stack.push(item.sig.ident.to_string());
        self.enter_fn(&item.sig, &item.block);
        syn::visit::visit_impl_item_fn(self, item);
        self.returns.pop();
        self.vetted.pop();
        self.stack.pop();
    }

    fn visit_trait_item(&mut self, item: &'ast syn::TraitItem) {
        if let syn::TraitItem::Fn(function) = item {
            if cfg_test(&function.attrs) {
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
        if self.phase == Phase::Collect {
            if let syn::Type::Path(p) = &*item.ty {
                if p.qself.is_none() {
                    self.aliases
                        .insert(item.ident.to_string(), path_idents(&p.path));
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
        let public = !matches!(item.vis, syn::Visibility::Inherited);
        for (_, path) in flat {
            let resolved = self.resolve(path.clone());
            if let Some(at) = resolved
                .windows(2)
                .position(|w| w[0] == "outbound" && w[1] == "fixture")
            {
                self.record(
                    resolved[at..].join("::"),
                    Class::Fixture,
                    resolved.join("::"),
                );
            }
            let reaches_client = resolved
                .first()
                .is_some_and(|f| CLIENT_ROOTS.contains(&f.as_str()));
            let watched = resolved
                .last()
                .is_some_and(|l| WATCHED.contains(&l.as_str()));
            if public && (watched || reaches_client) {
                self.record(
                    format!("pub use {}", resolved.join("::")),
                    Class::Site,
                    resolved.join("::"),
                );
            }
        }
        for glob in globs {
            let resolved = self.resolve(glob);
            if resolved
                .first()
                .is_some_and(|f| CLIENT_ROOTS.contains(&f.as_str()))
            {
                self.record(
                    format!("use {}::*", resolved.join("::")),
                    Class::Site,
                    resolved.join("::"),
                );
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

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let name = call.method.to_string();
        if METHOD_APIS.contains(&name.as_str()) {
            self.record(format!(".{name}"), Class::Site, name);
        } else if VETTED_METHODS.contains(&name.as_str()) && self.receiver_is_vetted(&call.receiver)
        {
            self.record(format!(".{name}"), Class::VettedUse, name);
        }
        syn::visit::visit_expr_method_call(self, call);
    }

    fn visit_attribute(&mut self, _: &'ast syn::Attribute) {}

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        // `include!(concat!(env!("OUT_DIR"), ..))` pulls generated code the scan cannot read.
        if self.phase == Phase::Scan
            && mac.path.is_ident("include")
            && mac.tokens.to_string().contains("OUT_DIR")
        {
            self.record(
                "include!(OUT_DIR)".to_string(),
                Class::Site,
                "include!(.. OUT_DIR ..)".to_string(),
            );
        }
        self.walk_tokens(mac.tokens.clone());
    }
}

pub(crate) fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

pub(crate) fn members(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for group in ["crates", "spirits"] {
        let Ok(entries) = std::fs::read_dir(root.join(group)) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        out.extend(dirs);
    }
    out
}

/// Every watched site in the production sources, with the first resolved path that named it.
fn scan_sources(root: &Path, out: &mut Vec<Finding>) -> Hits {
    let mut files = Vec::new();
    for member in members(root) {
        fs_walk::collect_rs_files(&member.join("src"), &mut files);
        // The build script runs on the build host with the network: scanned like a source (an explicit
        // `[package] build = "path"` included).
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
            files.push(script);
        }
    }
    files.sort();
    files.dedup();
    let mut parsed: Vec<(PathBuf, Hits)> = Vec::new();
    let mut skipped: Vec<PathBuf> = Vec::new();
    for path in files {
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
        let mut scan = FileScan::new(&at);
        scan.visit_file(&file);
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

fn norm(name: &str) -> String {
    name.replace('-', "_")
}

/// `(package, network crate)` for every normal, build and target dependency table.
fn dependents(
    root: &Path,
    network: &BTreeSet<String>,
    out: &mut Vec<Finding>,
) -> BTreeSet<(String, String)> {
    fn tables(manifest: &toml::Value) -> Vec<&toml::value::Table> {
        let mut found = Vec::new();
        for key in ["dependencies", "build-dependencies"] {
            if let Some(table) = manifest.get(key).and_then(|v| v.as_table()) {
                found.push(table);
            }
        }
        if let Some(targets) = manifest.get("target").and_then(|v| v.as_table()) {
            for target in targets.values() {
                for key in ["dependencies", "build-dependencies"] {
                    if let Some(table) = target.get(key).and_then(|v| v.as_table()) {
                        found.push(table);
                    }
                }
            }
        }
        found
    }
    let mut found = BTreeSet::new();
    let workspace_deps: toml::value::Table = std::fs::read_to_string(root.join("Cargo.toml"))
        .ok()
        .and_then(|text| toml::from_str::<toml::Value>(&text).ok())
        .and_then(|m| {
            m.get("workspace")
                .and_then(|w| w.get("dependencies"))
                .and_then(|d| d.as_table().cloned())
        })
        .unwrap_or_default();
    for member in members(root) {
        let manifest_path = member.join("Cargo.toml");
        let at = rel(root, &manifest_path);
        let Ok(text) = std::fs::read_to_string(&manifest_path) else {
            continue;
        };
        let manifest: toml::Value = match toml::from_str(&text) {
            Ok(m) => m,
            Err(error) => {
                find(out, "manifest-unparsable", at, error.to_string());
                continue;
            }
        };
        let Some(package) = manifest
            .get("package")
            .and_then(|p| p.get("name"))
            .and_then(|n| n.as_str())
        else {
            continue;
        };
        for table in tables(&manifest) {
            for (key, spec) in table {
                // A dependency inherited with `workspace = true` is whatever the workspace table names
                // (its `package = ".."` rename included); the local spec may rename it again.
                let inherited = spec.get("workspace").and_then(|w| w.as_bool()) == Some(true);
                let from_workspace = if inherited {
                    workspace_deps.get(key.as_str())
                } else {
                    None
                };
                let real = spec
                    .get("package")
                    .and_then(|p| p.as_str())
                    .or_else(|| {
                        from_workspace
                            .and_then(|w| w.get("package"))
                            .and_then(|p| p.as_str())
                    })
                    .unwrap_or(key.as_str());
                if network.contains(&norm(real)) {
                    found.insert((package.to_string(), real.to_string()));
                }
            }
        }
    }
    found
}

fn site_at(path: &str, function: &str, api: &str) -> String {
    format!("{path}::{function} [{api}]")
}

/// Every finding for the tree under `root`.
pub fn audit(root: &Path) -> Vec<Finding> {
    let mut out = Vec::new();
    let text = match std::fs::read_to_string(root.join(ALLOW_LIST)) {
        Ok(text) => text,
        Err(error) => {
            find(&mut out, "list-unreadable", ALLOW_LIST, error.to_string());
            return out;
        }
    };
    let list: AllowList = match toml::from_str(&text) {
        Ok(list) => list,
        Err(error) => {
            find(&mut out, "list-unparsable", ALLOW_LIST, error.to_string());
            return out;
        }
    };
    if list.schema != SCHEMA {
        find(
            &mut out,
            "list-schema",
            ALLOW_LIST,
            format!("schema must be {SCHEMA}"),
        );
    }

    // Entries: shape, then match against the tree.
    let mut listed: BTreeMap<Key, (Kind, usize)> = BTreeMap::new();
    for site in &list.site {
        let key = (site.path.clone(), site.function.clone(), site.api.clone());
        let at = site_at(&site.path, &site.function, &site.api);
        if site.reason.trim().is_empty() {
            find(
                &mut out,
                "entry-reason-missing",
                &at,
                "an entry needs a reason",
            );
        }
        if site.kind == Kind::AdapterFactory && site.path != FACTORY_FILE {
            find(
                &mut out,
                "factory-kind-elsewhere",
                &at,
                format!("`adapter_factory` belongs only in {FACTORY_FILE}"),
            );
        }
        if site.kind == Kind::VettedConnector && site.path != VETTED_FILE {
            find(
                &mut out,
                "vetted-kind-elsewhere",
                &at,
                format!(
                    "`vetted_connector` belongs only in {VETTED_FILE} (`VettedAddrs::connect_*`)"
                ),
            );
        }
        if site.count == 0 {
            find(&mut out, "entry-count-zero", &at, "`count` is at least 1");
        }
        if listed.insert(key, (site.kind, site.count)).is_some() {
            find(
                &mut out,
                "duplicate-entry",
                &at,
                "the entry is listed twice",
            );
        }
    }

    let hits = scan_sources(root, &mut out);
    for ((path, function, api), (class, via, found)) in &hits {
        let at = site_at(path, function, api);
        match class {
            Class::Fixture => find(
                &mut out,
                "fixture-outside-test",
                &at,
                format!("`{via}` is the test-support helper; production code must not name it"),
            ),
            Class::AdapterCtor if path != FACTORY_FILE => {
                if !listed.contains_key(&(path.clone(), function.clone(), api.clone())) {
                    find(
                        &mut out,
                        "adapter-outside-factory",
                        &at,
                        format!("`{via}` builds an inner adapter outside {FACTORY_FILE}; build it through `outbound_io` or list it with a reason"),
                    );
                }
            }
            Class::VettedUse => {}
            _ => match listed.get(&(path.clone(), function.clone(), api.clone())) {
                None => find(
                    &mut out,
                    "unlisted-site",
                    &at,
                    format!("`{via}` is not in {ALLOW_LIST}; route it through `outbound_io` or list it with a kind and a reason (a moved site is a new site)"),
                ),
                Some((_, count)) if count != found => find(
                    &mut out,
                    "site-count-mismatch",
                    &at,
                    format!("the sources have {found} occurrence(s) of `{via}` here and the entry says {count}; a second connect in a listed function is a new site"),
                ),
                Some(_) => {}
            },
        }
        if *class == Class::AdapterCtor && path != FACTORY_FILE {
            if let Some((_, count)) = listed.get(&(path.clone(), function.clone(), api.clone())) {
                if count != found {
                    find(
                        &mut out,
                        "site-count-mismatch",
                        &at,
                        format!("the sources have {found} occurrence(s) of `{via}` here and the entry says {count}"),
                    );
                }
            }
        }
    }
    // A client session or pool is listed only beside the vetted connect that feeds it.
    let vetted_files: BTreeSet<&str> = hits
        .iter()
        .filter(|(_, (class, _, _))| *class == Class::VettedUse)
        .map(|((path, _, _), _)| path.as_str())
        .collect();
    for (key, (kind, _)) in &listed {
        if *kind == Kind::VettedClient && !vetted_files.contains(key.0.as_str()) {
            find(
                &mut out,
                "vetted-client-without-connector",
                site_at(&key.0, &key.1, &key.2),
                "`vetted_client` belongs only in a file that calls `VettedAddrs::connect_std`, `connect_begun` or `connect_tokio`",
            );
        }
    }
    for key in listed.keys() {
        if !hits
            .get(key)
            .is_some_and(|(class, _, _)| *class != Class::Fixture && *class != Class::VettedUse)
        {
            find(
                &mut out,
                "stale-entry",
                site_at(&key.0, &key.1, &key.2),
                "no such site in the production sources; remove the entry or fix its function",
            );
        }
    }

    // Network client crates.
    let network: BTreeSet<String> = list.network.crates.iter().map(|c| norm(c)).collect();
    let present = dependents(root, &network, &mut out);
    let mut allowed = BTreeSet::new();
    for dep in &list.dependent {
        let at = format!("{} -> {}", dep.krate, dep.dep);
        if dep.reason.trim().is_empty() {
            find(
                &mut out,
                "dependent-reason-missing",
                &at,
                "a dependent needs a reason",
            );
        }
        if !network.contains(&norm(&dep.dep)) {
            find(
                &mut out,
                "dependent-not-network",
                &at,
                "the crate is not in `network.crates`",
            );
        }
        allowed.insert((dep.krate.clone(), dep.dep.clone()));
    }
    for (krate, dep) in present.difference(&allowed) {
        find(
            &mut out,
            "new-network-dependent",
            format!("{krate} -> {dep}"),
            format!("`{krate}` depends on the network client crate `{dep}`; the HTTP path is `outbound_io` over `PolicedPort`. List it in {ALLOW_LIST} with a reason only if it is a connector the gate should know"),
        );
    }
    for (krate, dep) in allowed.difference(&present) {
        find(
            &mut out,
            "stale-dependent",
            format!("{krate} -> {dep}"),
            "the crate no longer depends on it; remove the entry",
        );
    }

    out.sort_by(|a, b| (a.rule, &a.at).cmp(&(b.rule, &b.at)));
    out
}

pub fn run(root: &Path, json: bool) -> Result<(), String> {
    let findings = audit(root);
    let passed = findings.is_empty();
    if json {
        println!(
            "{}",
            serde_json::json!({"gate": "check-outbound-sites", "passed": passed, "findings": findings})
        );
    } else if passed {
        println!("check-outbound-sites: PASSED");
    } else {
        for f in &findings {
            eprintln!("check-outbound-sites: {} {}: {}", f.rule, f.at, f.detail);
        }
    }
    if passed {
        Ok(())
    } else {
        Err(format!(
            "check-outbound-sites: FAILED ({} finding(s))",
            findings.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const LIST: &str = r#"schema = "maos.outbound-sites.v1"

[network]
crates = ["ureq", "hyper-util"]

[[dependent]]
crate = "kernel"
dep = "ureq"
reason = "the frozen adapter"

[[site]]
path = "crates/net/src/lib.rs"
function = "dial"
api = "TcpStream::connect"
kind = "operator_tool"
reason = "story 3"
"#;

    const NET_SRC: &str =
        "pub fn dial() { let _ = std::net::TcpStream::connect(\"127.0.0.1:9\"); }\n";

    struct Tree {
        dir: tempfile::TempDir,
    }

    impl Tree {
        fn new() -> Self {
            let tree = Self {
                dir: tempfile::tempdir().unwrap(),
            };
            tree.put(ALLOW_LIST, LIST);
            tree.put("crates/net/src/lib.rs", NET_SRC);
            tree.put(
                "crates/net/Cargo.toml",
                "[package]\nname = \"net\"\n\n[dependencies]\nserde = \"1\"\n\n[dev-dependencies]\nureq = \"2\"\n",
            );
            tree.put(
                "crates/kernel/Cargo.toml",
                "[package]\nname = \"kernel\"\n\n[dependencies]\nureq = { version = \"2\", optional = true }\n",
            );
            tree.put("crates/kernel/src/lib.rs", "pub fn nothing() {}\n");
            tree
        }

        fn put(&self, path: &str, text: &str) {
            let full = self.dir.path().join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, text).unwrap();
        }

        fn list(&self, edit: impl Fn(&str) -> String) {
            self.put(ALLOW_LIST, &edit(LIST));
        }

        fn rules(&self) -> Vec<&'static str> {
            audit(self.dir.path()).into_iter().map(|f| f.rule).collect()
        }

        fn finds(&self, rule: &str) -> Vec<Finding> {
            audit(self.dir.path())
                .into_iter()
                .filter(|f| f.rule == rule)
                .collect()
        }
    }

    #[test]
    fn a_consistent_tree_passes() {
        assert_eq!(Tree::new().rules(), Vec::<&str>::new());
    }

    #[test]
    fn an_unreadable_or_unknown_key_list_fails() {
        let tree = Tree::new();
        tree.list(|t| t.replace("schema = \"maos.outbound-sites.v1\"", "schema = \"other\""));
        assert_eq!(tree.rules(), vec!["list-schema"]);
        tree.list(|t| format!("{t}\n[[site]]\nsurprise = 1\n"));
        assert_eq!(tree.rules(), vec!["list-unparsable"]);
        fs::remove_file(tree.dir.path().join(ALLOW_LIST)).unwrap();
        assert_eq!(tree.rules(), vec!["list-unreadable"]);
    }

    #[test]
    fn an_unlisted_raw_connect_fails() {
        let tree = Tree::new();
        tree.put(
            "crates/net/src/extra.rs",
            "pub fn sneak() { let _ = std::net::TcpStream::connect(\"10.0.0.1:80\"); }\n",
        );
        let found = tree.finds("unlisted-site");
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            found[0].at,
            "crates/net/src/extra.rs::sneak [TcpStream::connect]"
        );
    }

    #[test]
    fn an_aliased_import_is_resolved_to_the_same_site() {
        let tree = Tree::new();
        tree.put(
            "crates/net/src/lib.rs",
            "use std::net::TcpStream as T;\npub fn dial() { let _ = T::connect(\"127.0.0.1:9\"); }\n",
        );
        // The listed site is still the site: the alias does not hide it nor rename it.
        assert_eq!(tree.rules(), Vec::<&str>::new());
        tree.put(
            "crates/net/src/other.rs",
            "use std::net as n;\nuse std::net::TcpStream as Conn;\ntype Alias = n::TcpStream;\npub fn a() { let _ = Conn::connect(\"h:1\"); }\npub fn b() { let _ = n::TcpStream::connect_timeout; }\npub fn c() { let _ = Alias::connect(\"h:1\"); }\n",
        );
        let apis: Vec<String> = tree
            .finds("unlisted-site")
            .into_iter()
            .map(|f| f.at)
            .collect();
        assert_eq!(
            apis,
            vec![
                "crates/net/src/other.rs::a [TcpStream::connect]",
                "crates/net/src/other.rs::b [TcpStream::connect_timeout]",
                "crates/net/src/other.rs::c [TcpStream::connect]",
            ]
        );
    }

    #[test]
    fn a_connect_inside_a_macro_fails() {
        let tree = Tree::new();
        tree.put(
            "crates/net/src/m.rs",
            "macro_rules! dial { () => { std::net::TcpStream::connect(\"h:1\") }; }\npub fn f() { let _ = format!(\"{:?}\", std::net::TcpStream::connect(\"h:2\")); }\n",
        );
        let at: Vec<String> = tree
            .finds("unlisted-site")
            .into_iter()
            .map(|f| f.at)
            .collect();
        assert_eq!(
            at,
            vec![
                "crates/net/src/m.rs::f [TcpStream::connect]",
                "crates/net/src/m.rs::macro_rules!dial [TcpStream::connect]",
            ]
        );
    }

    #[test]
    fn cfg_gated_items_are_scanned_and_only_test_items_are_skipped() {
        let tree = Tree::new();
        tree.put(
            "crates/net/src/c.rs",
            "#[cfg(feature = \"x\")]\npub fn gated() { let _ = std::net::TcpStream::connect(\"h:1\"); }\n#[cfg(not(test))]\npub fn not_test() { let _ = std::net::TcpStream::connect(\"h:2\"); }\n#[cfg(test)]\nmod tests { fn t() { let _ = std::net::TcpStream::connect(\"h:3\"); } }\n#[cfg(test)]\nmod split;\n#[test]\nfn bare_test() { let _ = std::net::TcpStream::connect(\"h:4\"); }\n",
        );
        tree.put(
            "crates/net/src/c/split.rs",
            "pub fn t() { let _ = std::net::TcpStream::connect(\"h:5\"); }\n",
        );
        let at: Vec<String> = tree
            .finds("unlisted-site")
            .into_iter()
            .map(|f| f.at)
            .collect();
        assert_eq!(
            at,
            vec![
                "crates/net/src/c.rs::gated [TcpStream::connect]",
                "crates/net/src/c.rs::not_test [TcpStream::connect]",
            ]
        );
    }

    #[test]
    fn a_public_re_export_of_a_watched_type_fails() {
        let tree = Tree::new();
        tree.put(
            "crates/net/src/r.rs",
            "pub use std::net::TcpStream as Conn;\npub(crate) use ureq::Agent;\nuse std::net::TcpStream;\n",
        );
        let at: Vec<String> = tree
            .finds("unlisted-site")
            .into_iter()
            .map(|f| f.at)
            .collect();
        assert_eq!(
            at,
            vec![
                "crates/net/src/r.rs::<module> [pub use std::net::TcpStream]",
                "crates/net/src/r.rs::<module> [pub use ureq::Agent]",
            ]
        );
        tree.put("crates/net/src/r.rs", "pub use ureq::*;\n");
        assert_eq!(
            tree.finds("unlisted-site")[0].at,
            "crates/net/src/r.rs::<module> [use ureq::*]"
        );
    }

    #[test]
    fn name_resolution_and_client_sites_fail() {
        let tree = Tree::new();
        tree.put(
            "crates/net/src/d.rs",
            "use std::net::ToSocketAddrs;\npub fn resolve() { let _ = \"h:1\".to_socket_addrs(); }\npub fn pool(c: C) { let _ = c.create_pool(); }\npub fn agent() { let _ = ureq::AgentBuilder::new(); }\npub fn bind() { let _ = std::net::TcpListener::bind(\"h:1\"); }\npub fn tls() { let _ = rustls::ClientConnection::new(a, b); }\n",
        );
        let at: Vec<String> = tree
            .finds("unlisted-site")
            .into_iter()
            .map(|f| f.at)
            .collect();
        assert_eq!(
            at,
            vec![
                "crates/net/src/d.rs::agent [ureq::AgentBuilder::new]",
                "crates/net/src/d.rs::bind [TcpListener::bind]",
                "crates/net/src/d.rs::pool [.create_pool]",
                "crates/net/src/d.rs::resolve [.to_socket_addrs]",
                "crates/net/src/d.rs::tls [ClientConnection::new]",
            ]
        );
    }

    #[test]
    fn a_listed_site_moved_into_another_function_fails_twice() {
        let tree = Tree::new();
        tree.put(
            "crates/net/src/lib.rs",
            "pub fn dial() {}\npub fn elsewhere() { let _ = std::net::TcpStream::connect(\"127.0.0.1:9\"); }\n",
        );
        assert_eq!(tree.rules(), vec!["stale-entry", "unlisted-site"]);
        // Inside an impl and a nested module the function is the full path.
        tree.put(
            "crates/net/src/lib.rs",
            "pub mod inner { pub struct C; impl C { pub fn dial(&self) { let _ = std::net::TcpStream::connect(\"h:1\"); } } }\n",
        );
        assert_eq!(
            tree.finds("unlisted-site")[0].at,
            "crates/net/src/lib.rs::inner::C::dial [TcpStream::connect]"
        );
    }

    #[test]
    fn a_stale_entry_fails() {
        let tree = Tree::new();
        tree.put("crates/net/src/lib.rs", "pub fn dial() {}\n");
        assert_eq!(tree.rules(), vec!["stale-entry"]);
    }

    #[test]
    fn a_new_network_client_dependent_fails_and_a_stale_one_too() {
        let tree = Tree::new();
        tree.put(
            "crates/fresh/Cargo.toml",
            "[package]\nname = \"fresh\"\n\n[dependencies]\nureq = \"2\"\n",
        );
        tree.put(
            "crates/renamed/Cargo.toml",
            "[package]\nname = \"renamed\"\n\n[target.'cfg(unix)'.dependencies]\nclient = { package = \"hyper-util\", version = \"0.1\" }\n",
        );
        let at: Vec<String> = tree
            .finds("new-network-dependent")
            .into_iter()
            .map(|f| f.at)
            .collect();
        assert_eq!(at, vec!["fresh -> ureq", "renamed -> hyper-util"]);
        // `[dev-dependencies]` (the `net` crate in the base tree) never counts.
        assert!(!at.iter().any(|a| a.starts_with("net ")));
        let tree = Tree::new();
        tree.put(
            "crates/kernel/Cargo.toml",
            "[package]\nname = \"kernel\"\n\n[dependencies]\nserde = \"1\"\n",
        );
        assert_eq!(tree.rules(), vec!["stale-dependent"]);
    }

    #[test]
    fn an_inner_adapter_outside_the_factory_fails_by_name() {
        let tree = Tree::new();
        tree.put(
            "crates/net/src/a.rs",
            "pub fn oauth() { let _ = TimedHttp::for_oauth(t); }\npub fn raw() { let _ = IoSubsystemAdapter::new(); }\npub fn def() { let _ = <TimedHttp as Default>::default(); }\npub fn reg() { let _ = RegistryHttp::new(u, s); }\n",
        );
        let at: Vec<String> = tree
            .finds("adapter-outside-factory")
            .into_iter()
            .map(|f| f.at)
            .collect();
        assert_eq!(
            at,
            vec![
                "crates/net/src/a.rs::def [TimedHttp::default]",
                "crates/net/src/a.rs::oauth [TimedHttp::for_oauth]",
                "crates/net/src/a.rs::raw [IoSubsystemAdapter::new]",
                "crates/net/src/a.rs::reg [RegistryHttp::new]",
            ]
        );
        // In the factory file the same call is an ordinary listed site.
        let tree = Tree::new();
        tree.put(
            FACTORY_FILE,
            "pub fn for_class() { let _ = TimedHttp::for_oauth(t); }\n",
        );
        assert_eq!(tree.rules(), vec!["unlisted-site"]);
        tree.list(|t| {
            format!(
                "{t}\n[[site]]\npath = \"{FACTORY_FILE}\"\nfunction = \"for_class\"\napi = \"TimedHttp::for_oauth\"\nkind = \"adapter_factory\"\nreason = \"the factory\"\n"
            )
        });
        assert_eq!(tree.rules(), Vec::<&str>::new());
    }

    #[test]
    fn the_fixture_helper_is_never_production_code() {
        let tree = Tree::new();
        tree.put(
            "crates/net/src/f.rs",
            "use maos_domain::outbound::fixture;\npub fn a() { let _ = fixture::policed(m); }\npub fn b() { let _ = maos_domain::outbound::fixture::policed_with(m, r); }\n#[cfg(test)]\nmod tests { use maos_domain::outbound::fixture; fn t() { let _ = fixture::policed(m); } }\n",
        );
        let at: Vec<String> = tree
            .finds("fixture-outside-test")
            .into_iter()
            .map(|f| f.at)
            .collect();
        assert_eq!(
            at,
            vec![
                "crates/net/src/f.rs::<module> [outbound::fixture]",
                "crates/net/src/f.rs::a [outbound::fixture::policed]",
                "crates/net/src/f.rs::b [outbound::fixture::policed_with]",
            ]
        );
    }

    #[test]
    fn the_pending_connector_kind_is_gone() {
        let tree = Tree::new();
        tree.list(|t| t.replace("operator_tool", "pending_connector"));
        assert_eq!(tree.rules(), vec!["list-unparsable"]);
    }

    #[test]
    fn a_raw_connect_beside_a_vetted_use_is_still_unlisted() {
        let tree = Tree::new();
        tree.put(
            "crates/net/src/sink.rs",
            "pub fn send(v: &Vetted) { let _ = v.connect_std(d); let _ = std::net::TcpStream::connect(\"127.0.0.1:9\"); }\n",
        );
        let found = tree.finds("unlisted-site");
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            found[0].at,
            "crates/net/src/sink.rs::send [TcpStream::connect]"
        );
        // The vetted call itself is not a site and needs no entry.
        assert!(!found.iter().any(|f| f.at.contains("connect_std")));
    }

    #[test]
    fn a_tokio_connect_through_an_alias_is_unlisted() {
        let tree = Tree::new();
        tree.put(
            "crates/net/src/async_dial.rs",
            "use tokio::net as n;\nuse n::TcpStream as Sock;\npub async fn dial() { let _ = Sock::connect(\"h:1\").await; }\n",
        );
        let found = tree.finds("unlisted-site");
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            found[0].at,
            "crates/net/src/async_dial.rs::dial [TcpStream::connect]"
        );
    }

    #[test]
    fn only_a_receiver_knowably_vetted_counts_as_a_vetted_connect() {
        let tree = Tree::new();
        let session = "[[site]]\npath = \"crates/net/src/tls.rs\"\nfunction = \"open\"\napi = \"ClientConnection::new\"\nkind = \"vetted_client\"\nreason = \"x\"\n";
        tree.list(|t| format!("{t}\n{session}"));
        // An unrelated type's `connect_std`, a field, and a macro body do not satisfy the entry.
        for body in [
            "pub fn open(p: &Pool) { let _ = p.connect_std(d); let _ = rustfmt::ClientConnection::new(c, n); }",
            "pub fn open(&self) { let _ = self.vetted.connect_tokio(d); let _ = rustls::ClientConnection::new(c, n); }",
            "pub fn open() { let p = Pool::new(); let _ = p.connect_std(d); let _ = rustls::ClientConnection::new(c, n); }",
            "pub fn open(p: &Pool) { let _ = format!(\"{:?}\", p.connect_std(d)); let _ = rustls::ClientConnection::new(c, n); }",
        ] {
            tree.put("crates/net/src/tls.rs", &format!("{body}\n"));
            assert!(
                tree.rules().contains(&"vetted-client-without-connector"),
                "{body}: {:?}",
                tree.rules()
            );
        }
        // A parameter typed so, a binding typed or built from one, and a chained vet call do.
        for body in [
            "pub fn open(v: &VettedAddrs) { let _ = v.connect_std(d); let _ = rustls::ClientConnection::new(c, n); }",
            "pub fn open(p: &Policy) { let v = p.vet(a, b, c)?; let _ = v.connect_tokio(d); let _ = rustls::ClientConnection::new(c, n); }",
            "pub fn open(p: &Policy) { let v: VettedAddrs = make(); let _ = v.connect_std(d); let _ = rustls::ClientConnection::new(c, n); }",
            "pub fn open(p: &Policy) { let _ = p.vet(a, b, c)?.connect_std(d); let _ = rustls::ClientConnection::new(c, n); }",
        ] {
            tree.put("crates/net/src/tls.rs", &format!("{body}\n"));
            assert_eq!(tree.rules(), Vec::<&str>::new(), "{body}");
        }
        // A name typed `VettedAddrs` in another function is not known in this one.
        tree.put(
            "crates/net/src/tls.rs",
            "pub fn a(v: &VettedAddrs) { let _ = v.len(); }\npub fn open(v: &Other) { let _ = v.connect_std(d); let _ = rustls::ClientConnection::new(c, n); }\n",
        );
        assert_eq!(tree.rules(), vec!["vetted-client-without-connector"]);
    }

    #[test]
    fn a_vetted_client_needs_a_vetted_connect_in_its_file() {
        let tree = Tree::new();
        let session = "[[site]]\npath = \"crates/net/src/tls.rs\"\nfunction = \"open\"\napi = \"ClientConnection::new\"\nkind = \"vetted_client\"\nreason = \"x\"\n";
        tree.list(|t| format!("{t}\n{session}"));
        tree.put(
            "crates/net/src/tls.rs",
            "pub fn open() { let _ = rustls::ClientConnection::new(c, n); }\n",
        );
        assert_eq!(tree.rules(), vec!["vetted-client-without-connector"]);
        tree.put(
            "crates/net/src/tls.rs",
            "pub fn open(v: &VettedAddrs) { let _ = v.connect_tokio(d); let _ = rustls::ClientConnection::new(c, n); }\n",
        );
        assert_eq!(tree.rules(), Vec::<&str>::new());
    }

    #[test]
    fn kinds_must_fit_their_place_and_entries_need_a_reason() {
        let tree = Tree::new();
        tree.list(|t| {
            t.replace("operator_tool", "adapter_factory")
                .replace("reason = \"story 3\"", "reason = \" \"")
        });
        assert_eq!(
            tree.rules(),
            vec!["entry-reason-missing", "factory-kind-elsewhere"]
        );
        tree.list(|t| t.replace("operator_tool", "vetted_connector"));
        assert_eq!(tree.rules(), vec!["vetted-kind-elsewhere"]);
        tree.list(|t| format!("{t}\n[[site]]\npath = \"crates/net/src/lib.rs\"\nfunction = \"dial\"\napi = \"TcpStream::connect\"\nkind = \"listener\"\nreason = \"x\"\n"));
        assert_eq!(tree.rules(), vec!["duplicate-entry"]);
    }
    #[test]
    fn a_second_occurrence_in_a_listed_function_is_a_finding() {
        let tree = Tree::new();
        tree.put(
            "crates/net/src/lib.rs",
            "pub fn dial() { let _ = std::net::TcpStream::connect(\"a:1\"); let _ = std::net::TcpStream::connect(\"b:2\"); }\n",
        );
        let found = tree.finds("site-count-mismatch");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].detail.contains("2 occurrence"), "{:?}", found[0]);
        tree.list(|t| t.replace("reason = \"story 3\"", "reason = \"story 3\"\ncount = 2"));
        assert_eq!(tree.rules(), Vec::<&str>::new());
        // The entry may not claim more than the sources hold.
        tree.put("crates/net/src/lib.rs", NET_SRC);
        assert_eq!(tree.rules(), vec!["site-count-mismatch"]);
        tree.list(|t| t.replace("reason = \"story 3\"", "reason = \"story 3\"\ncount = 0"));
        assert!(tree.rules().contains(&"entry-count-zero"));
    }

    #[test]
    fn a_build_script_and_generated_code_are_scanned() {
        let tree = Tree::new();
        tree.put(
            "crates/net/build.rs",
            "fn main() { let _ = std::net::TcpStream::connect(\"h:1\"); }\n",
        );
        assert_eq!(
            tree.finds("unlisted-site")[0].at,
            "crates/net/build.rs::main [TcpStream::connect]"
        );
        let tree = Tree::new();
        tree.put(
            "crates/net/Cargo.toml",
            "[package]\nname = \"net\"\nbuild = \"scripts/gen.rs\"\n",
        );
        tree.put(
            "crates/net/scripts/gen.rs",
            "fn main() { let _ = ureq::get(\"u\"); }\n",
        );
        assert_eq!(
            tree.finds("unlisted-site")[0].at,
            "crates/net/scripts/gen.rs::main [ureq::get]"
        );
        let tree = Tree::new();
        tree.put(
            "crates/net/src/g.rs",
            "include!(concat!(env!(\"OUT_DIR\"), \"/gen.rs\"));\n",
        );
        assert_eq!(
            tree.finds("unlisted-site")[0].at,
            "crates/net/src/g.rs::<module> [include!(OUT_DIR)]"
        );
    }

    #[test]
    fn an_inherited_workspace_dependency_resolves_to_its_real_package() {
        let tree = Tree::new();
        tree.put(
            "Cargo.toml",
            "[workspace.dependencies]\nclient = { package = \"ureq\", version = \"2\" }\nhyper-util = \"0.1\"\nserde = \"1\"\n",
        );
        tree.put(
            "crates/inh/Cargo.toml",
            "[package]\nname = \"inh\"\n\n[dependencies]\nclient = { workspace = true }\nserde.workspace = true\n\n[build-dependencies]\nhyper-util = { workspace = true }\n",
        );
        let at: Vec<String> = tree
            .finds("new-network-dependent")
            .into_iter()
            .map(|f| f.at)
            .collect();
        assert_eq!(at, vec!["inh -> hyper-util", "inh -> ureq"]);
    }

    #[test]
    fn a_default_constructed_adapter_is_an_adapter_construction() {
        let tree = Tree::new();
        tree.put(
            "crates/net/src/d.rs",
            "use maos_secrets::http_kms::TimedHttp as Timed;\n\
             pub struct Holder { http: Timed, n: u8 }\n\
             pub fn typed_let() { let _p: TimedHttp = Default::default(); }\n\
             pub fn aliased_let() { let _p: Timed = Default::default(); }\n\
             pub fn qualified() { let _p = <TimedHttp as Default>::default(); }\n\
             pub fn function_value() { let _f = TimedHttp::default; }\n\
             pub fn default_as_value() { let _f: fn() -> IoSubsystemAdapter = Default::default; }\n\
             pub fn returned() -> TimedHttp { Default::default() }\n\
             pub fn returned_early() -> RegistryHttp { return Default::default(); }\n\
             pub fn field() -> Holder { Holder { http: Default::default(), n: 1 } }\n\
             pub fn rest() -> Holder { Holder { n: 2, ..Default::default() } }\n\
             pub static GLOBAL: TimedHttp = Default::default();\n\
             pub fn unrelated() { let _p: u8 = Default::default(); let _h = Holder { http: build(), n: Default::default() }; }\n",
        );
        let at: Vec<String> = tree
            .finds("adapter-outside-factory")
            .into_iter()
            .map(|f| f.at)
            .collect();
        assert_eq!(
            at,
            vec![
                "crates/net/src/d.rs::aliased_let [TimedHttp::default]",
                "crates/net/src/d.rs::default_as_value [IoSubsystemAdapter::default]",
                "crates/net/src/d.rs::field [TimedHttp::default]",
                "crates/net/src/d.rs::function_value [TimedHttp::default]",
                "crates/net/src/d.rs::qualified [TimedHttp::default]",
                "crates/net/src/d.rs::rest [TimedHttp::default]",
                "crates/net/src/d.rs::returned [TimedHttp::default]",
                "crates/net/src/d.rs::returned_early [RegistryHttp::default]",
                "crates/net/src/d.rs::static GLOBAL [TimedHttp::default]",
                "crates/net/src/d.rs::typed_let [TimedHttp::default]",
            ]
        );
    }
}
