#![forbid(unsafe_code)]

//! `check-ticket-tree` — the structural half of the BMad v7 ticket tree (Epics 23–28).
//!
//! It reads every committed `_bmad-output/initiative-*/` tree (an initiative's `archive-v6/` is frozen
//! provenance and is never entered) and refuses a tree BMad's own reader would mis-read. It never writes,
//! and it judges structure only: no prose, no ticket state.
//!
//! The rules mirror `_bmad/method/scripts/tickets.py` (BMad v7.0.1) function by function:
//! - `load_breakdown` / `load_folder` (`tickets-toml`, `entry-id-duplicate`, `entry-type`, `leaf-status`,
//!   `leaf-id-duplicate`, `frontmatter-parse`) and `load_container` (`envelope-frontmatter`);
//! - `load_tree` (`epic-id-duplicate`, `epic-slug-duplicate`, `epic-folder-missing`, `epic-envelope-missing`);
//! - `join_plans` (`plan-orphan` for a plan whose `ticket` joins no entry or leaf, `plan-duplicate` for two
//!   plans of one ticket, `plan-status` outside the allowed set);
//! - `_resolve` (`after-unresolved`: a sibling id, an `<epic>.<entry>` cross reference, an epic slug) and
//!   `_check_cycles` (`after-cycle`);
//! - `declared_after` (`epic-after-unlisted`), `unpinned_after` (`unpinned-after`) and `cross_epic_after`
//!   (`undeclared-after`: an entry waits on an epic its epic does not declare; `order-conflict`: an epic
//!   waits on an epic later in the initiative's build order).

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

use serde::Serialize;

const OUTPUT_ROOT: &str = "_bmad-output";
const STATUSES: [&str; 8] = [
    "draft",
    "ready-for-dev",
    "in-progress",
    "in-review",
    "built",
    "done",
    "blocked",
    "dropped",
];
const CONTAINER_STATUSES: [&str; 3] = ["in-progress", "done", "dropped"];
const LEAF_TYPES: [&str; 3] = ["story", "spike", "bug"];

#[derive(Debug, Serialize)]
struct Finding {
    rule: &'static str,
    at: String,
    detail: String,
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

/// An entry or epic id as the tree compares it: a number, or letters and digits (digits alone are the number).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Id {
    Num(i64),
    Name(String),
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Id::Num(n) => write!(f, "{n}"),
            Id::Name(s) => f.write_str(s),
        }
    }
}

fn is_alnum(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn id_of_str(text: &str) -> Option<Id> {
    if !is_alnum(text) || text == "true" || text == "false" {
        return None;
    }
    if text.bytes().all(|b| b.is_ascii_digit()) {
        return text.parse().ok().map(Id::Num);
    }
    Some(Id::Name(text.to_owned()))
}

fn id_of_toml(value: &toml::Value) -> Option<Id> {
    match value {
        toml::Value::Integer(n) => Some(Id::Num(*n)),
        toml::Value::String(s) => id_of_str(s),
        _ => None,
    }
}

fn id_of_yaml(value: &serde_yaml::Value) -> Option<Id> {
    match value {
        serde_yaml::Value::Number(n) => n.as_i64().map(Id::Num),
        serde_yaml::Value::String(s) => id_of_str(s),
        _ => None,
    }
}

/// One `after` item as written: a bare number, or text.
#[derive(Clone, Debug)]
enum Ref {
    Num(i64),
    Text(String),
}

impl fmt::Display for Ref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ref::Num(n) => write!(f, "{n}"),
            Ref::Text(s) => f.write_str(s),
        }
    }
}

fn refs_of_toml(value: Option<&toml::Value>) -> Result<Vec<Ref>, String> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let toml::Value::Array(items) = value else {
        return Err("`after` must be a list".into());
    };
    items
        .iter()
        .map(|item| match item {
            toml::Value::Integer(n) => Ok(Ref::Num(*n)),
            toml::Value::String(s) => Ok(Ref::Text(s.clone())),
            other => Err(format!(
                "`after` item {other} is not an id; write a sibling's id as a number and a dotted or named id in quotes"
            )),
        })
        .collect()
}

fn refs_of_yaml(value: Option<&serde_yaml::Value>) -> Result<Vec<Ref>, String> {
    use serde_yaml::Value;
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(s)) if s.is_empty() => Ok(Vec::new()),
        Some(Value::Sequence(items)) => items
            .iter()
            .map(|item| match item {
                Value::Number(n) => n.as_i64().map(Ref::Num).ok_or_else(|| {
                    format!(
                        "`after` item {n} is not a whole number; quote a dotted id like \"27.2\""
                    )
                }),
                Value::String(s) => Ok(Ref::Text(s.clone())),
                other => Err(format!("`after` item {other:?} is not an id")),
            })
            .collect(),
        Some(_) => Err("`after` must be a list".into()),
    }
}

/// The frontmatter mapping of a markdown file; `None` when the file has none.
fn frontmatter(text: &str) -> Result<Option<serde_yaml::Mapping>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let fence = |line: &str| {
        line.trim_end_matches(['\r', '\n'])
            .trim_end_matches([' ', '\t'])
            == "---"
    };
    let mut lines = text.split_inclusive('\n');
    if !lines.next().is_some_and(fence) {
        return Ok(None);
    }
    let mut block = String::new();
    let mut closed = false;
    for line in lines {
        if fence(line) {
            closed = true;
            break;
        }
        block.push_str(line);
    }
    if !closed {
        return Err("frontmatter is not terminated".into());
    }
    match serde_yaml::from_str::<serde_yaml::Value>(&block) {
        Ok(serde_yaml::Value::Mapping(map)) => Ok(Some(map)),
        Ok(serde_yaml::Value::Null) => Ok(Some(serde_yaml::Mapping::new())),
        Ok(_) => Err("frontmatter is not `key: value` lines".into()),
        Err(error) => Err(format!("frontmatter is not valid YAML: {error}")),
    }
}

fn text_of<'a>(map: &'a serde_yaml::Mapping, key: &str) -> Option<&'a str> {
    map.get(key).and_then(serde_yaml::Value::as_str)
}

/// `Some(bad)` when the field is present, non-empty and not one of `allowed`.
fn bad_choice(map: &serde_yaml::Mapping, key: &str, allowed: &[&str]) -> Option<String> {
    match map.get(key)? {
        serde_yaml::Value::Null => None,
        serde_yaml::Value::String(s) if s.is_empty() || allowed.contains(&s.as_str()) => None,
        other => Some(format!("{other:?}")),
    }
}

struct Row {
    epic: usize,
    id: Option<Id>,
    file: Option<String>,
    key: String,
    at: String,
    after: Vec<Ref>,
    /// The entry's own `after`, when a leaf file overrides it.
    entry_after: Option<Vec<Ref>>,
    plan: Option<String>,
}

struct Epic {
    slug: String,
    id: Id,
    /// Declared `after` edges of the initiative `tickets.toml`: (epic id or slug, needs).
    declared: Vec<(String, String)>,
    /// The envelope's `after`, when the envelope loaded.
    gates: Option<Vec<Ref>>,
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))
}

fn load_toml(path: &Path) -> Result<Option<toml::Table>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    let table: toml::Table = read(path)?
        .parse()
        .map_err(|error: toml::de::Error| error.to_string())?;
    Ok(Some(table))
}

fn tables<'a>(table: &'a toml::Table, key: &str) -> Result<Vec<&'a toml::Table>, String> {
    match table.get(key) {
        None => Ok(Vec::new()),
        Some(toml::Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_table()
                    .ok_or_else(|| format!("write `[[{key}]]` tables"))
            })
            .collect(),
        Some(_) => Err(format!("write `[[{key}]]` tables, one per {key}")),
    }
}

fn load_epics(initiative: &Path, name: &str, out: &mut Vec<Finding>) -> Option<Vec<Epic>> {
    let path = initiative.join("tickets/tickets.toml");
    let at = format!("{name}/tickets/tickets.toml");
    let table = match load_toml(&path) {
        Ok(Some(table)) => table,
        Ok(None) => {
            find(
                out,
                "tickets-toml",
                &at,
                "the initiative has no tickets.toml",
            );
            return None;
        }
        Err(error) => {
            find(out, "tickets-toml", &at, error);
            return None;
        }
    };
    let rows = match tables(&table, "epic") {
        Ok(rows) => rows,
        Err(error) => {
            find(out, "tickets-toml", &at, error);
            return None;
        }
    };
    let mut epics: Vec<Epic> = Vec::new();
    for row in rows {
        let Some(id) = row.get("id").and_then(id_of_toml) else {
            find(
                out,
                "tickets-toml",
                &at,
                "every epic needs an `id`: a number, or letters and digits",
            );
            continue;
        };
        let Some(slug) = row
            .get("slug")
            .and_then(toml::Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            find(
                out,
                "tickets-toml",
                &at,
                format!("epic {id} needs a `slug`"),
            );
            continue;
        };
        if epics.iter().any(|e| e.id == id) {
            find(
                out,
                "epic-id-duplicate",
                &at,
                format!("two epics with id {id}"),
            );
            continue;
        }
        if epics.iter().any(|e| e.slug == slug) {
            find(
                out,
                "epic-slug-duplicate",
                &at,
                format!("two epics with slug {slug}"),
            );
            continue;
        }
        let mut declared = Vec::new();
        match row.get("after") {
            None => {}
            Some(toml::Value::Array(items)) => {
                for item in items {
                    let target =
                        item.as_table()
                            .and_then(|t| t.get("epic"))
                            .and_then(|v| match v {
                                toml::Value::Integer(n) => Some(n.to_string()),
                                toml::Value::String(s) => Some(s.clone()),
                                _ => None,
                            });
                    match target {
                        Some(target) => {
                            let needs = item
                                .as_table()
                                .and_then(|t| t.get("needs"))
                                .and_then(toml::Value::as_str)
                                .unwrap_or_default();
                            declared.push((target, needs.to_owned()));
                        }
                        None => find(
                            out,
                            "tickets-toml",
                            &at,
                            format!("epic {id}: `after` takes tables: [{{ epic = <id or slug>, needs = \"...\" }}]"),
                        ),
                    }
                }
            }
            Some(_) => find(
                out,
                "tickets-toml",
                &at,
                format!("epic {id}: `after` must be a list"),
            ),
        }
        epics.push(Epic {
            slug: slug.to_owned(),
            id,
            declared,
            gates: None,
        });
    }
    Some(epics)
}

/// The envelope `<slug>/<slug>.md`: present, a parseable epic container. Returns its `after`.
fn load_envelope(
    folder: &Path,
    slug: &str,
    name: &str,
    out: &mut Vec<Finding>,
) -> Option<Vec<Ref>> {
    let path = folder.join(format!("{slug}.md"));
    let at = format!("{name}/tickets/{slug}/{slug}.md");
    if !path.is_file() {
        find(out, "epic-envelope-missing", &at, format!("no {slug}.md"));
        return None;
    }
    let map = match read(&path).and_then(|text| frontmatter(&text)) {
        Ok(Some(map)) => map,
        Ok(None) => {
            find(
                out,
                "envelope-frontmatter",
                &at,
                "the envelope has no frontmatter",
            );
            return None;
        }
        Err(error) => {
            find(out, "frontmatter-parse", &at, error);
            return None;
        }
    };
    if text_of(&map, "type") != Some("epic") {
        find(out, "envelope-frontmatter", &at, "type must be `epic`");
    }
    if let Some(bad) = bad_choice(&map, "status", &CONTAINER_STATUSES) {
        find(
            out,
            "envelope-frontmatter",
            &at,
            format!(
                "status {bad} is not one of {}",
                CONTAINER_STATUSES.join(", ")
            ),
        );
    }
    match refs_of_yaml(map.get("after")) {
        Ok(refs) => Some(refs),
        Err(error) => {
            find(out, "envelope-frontmatter", &at, error);
            None
        }
    }
}

/// One row per entry, joined to its leaf file; leaf files the breakdown does not list; then plans joined.
fn load_rows(
    folder: &Path,
    epic: usize,
    slug: &str,
    name: &str,
    out: &mut Vec<Finding>,
) -> Vec<Row> {
    let dir = folder.join("tickets");
    let at = format!("{name}/tickets/{slug}/tickets");
    let mut rows: Vec<Row> = Vec::new();
    let breakdown = format!("{at}/tickets.toml");
    match load_toml(&dir.join("tickets.toml")).and_then(|table| match table {
        None => Ok(Vec::new()),
        Some(table) => tables(&table, "entry").map(|rows| rows.into_iter().cloned().collect()),
    }) {
        Err(error) => find(out, "tickets-toml", &breakdown, error),
        Ok(entries) => {
            let entries: Vec<toml::Table> = entries;
            for entry in &entries {
                let Some(id) = entry.get("id").and_then(id_of_toml) else {
                    find(
                        out,
                        "tickets-toml",
                        &breakdown,
                        "every entry needs an `id`: a number, or letters and digits",
                    );
                    continue;
                };
                match entry.get("type").and_then(toml::Value::as_str) {
                    Some(kind) if LEAF_TYPES.contains(&kind) => {}
                    other => {
                        find(
                            out,
                            "entry-type",
                            &breakdown,
                            format!(
                                "entry {id} type {other:?} is not one of {}",
                                LEAF_TYPES.join(", ")
                            ),
                        );
                        continue;
                    }
                }
                if rows.iter().any(|r| r.id.as_ref() == Some(&id)) {
                    find(
                        out,
                        "entry-id-duplicate",
                        &breakdown,
                        format!("two entries with id {id}"),
                    );
                    continue;
                }
                let after = refs_of_toml(entry.get("after")).unwrap_or_else(|error| {
                    find(
                        out,
                        "tickets-toml",
                        &breakdown,
                        format!("entry {id}: {error}"),
                    );
                    Vec::new()
                });
                rows.push(Row {
                    epic,
                    key: format!("{slug}/{id}"),
                    at: format!("{breakdown} entry {id}"),
                    id: Some(id),
                    file: None,
                    after,
                    entry_after: None,
                    plan: None,
                });
            }
        }
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|it| {
            it.filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "md"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    let mut plans: Vec<(String, serde_yaml::Mapping)> = Vec::new();
    let mut seen: HashMap<Id, String> = HashMap::new();
    for path in files {
        let file = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let here = format!("{at}/{file}");
        let map = match read(&path).and_then(|text| frontmatter(&text)) {
            Ok(Some(map)) => map,
            Ok(None) => continue,
            Err(error) => {
                find(out, "frontmatter-parse", &here, error);
                continue;
            }
        };
        if !text_of(&map, "type").is_some_and(|t| LEAF_TYPES.contains(&t)) {
            if map.contains_key("ticket") {
                plans.push((file, map));
            }
            continue;
        }
        if let Some(bad) = bad_choice(&map, "status", &STATUSES) {
            find(
                out,
                "leaf-status",
                &here,
                format!("status {bad} is not one of {}", STATUSES.join(", ")),
            );
        }
        let id = map.get("id").and_then(id_of_yaml);
        if let Some(id) = &id {
            if let Some(first) = seen.insert(id.clone(), file.clone()) {
                find(
                    out,
                    "leaf-id-duplicate",
                    &here,
                    format!("{first} and {file} share the id {id}"),
                );
                continue;
            }
        }
        let after = refs_of_yaml(map.get("after")).unwrap_or_else(|error| {
            find(out, "frontmatter-parse", &here, error);
            Vec::new()
        });
        let hit = id
            .as_ref()
            .and_then(|id| rows.iter().position(|r| r.id.as_ref() == Some(id)));
        if let Some(hit) = hit {
            let row = &mut rows[hit];
            row.file = Some(file);
            row.entry_after = Some(std::mem::replace(&mut row.after, after));
        } else {
            let tail = id
                .as_ref()
                .map_or_else(|| file.clone(), ToString::to_string);
            rows.push(Row {
                epic,
                key: format!("{slug}/{tail}"),
                at: here,
                id,
                file: Some(file),
                after,
                entry_after: None,
                plan: None,
            });
        }
    }
    for (name_of_plan, map) in plans {
        let here = format!("{at}/{name_of_plan}");
        let ticket = map.get("ticket");
        let by_id = ticket.and_then(id_of_yaml);
        let hit = by_id
            .as_ref()
            .and_then(|id| rows.iter().position(|r| r.id.as_ref() == Some(id)))
            .or_else(|| {
                let stem = ticket
                    .and_then(serde_yaml::Value::as_str)
                    .filter(|s| !s.is_empty())?;
                rows.iter()
                    .position(|r| r.file.as_deref() == Some(format!("{stem}.md").as_str()))
            });
        let Some(hit) = hit else {
            find(
                out,
                "plan-orphan",
                &here,
                format!("ticket {ticket:?} names no entry or leaf file in {slug}"),
            );
            continue;
        };
        if let Some(first) = &rows[hit].plan {
            find(
                out,
                "plan-duplicate",
                &here,
                format!(
                    "{first} and {name_of_plan} are both plans for ticket {}",
                    rows[hit].key
                ),
            );
            continue;
        }
        rows[hit].plan = Some(name_of_plan);
        if let Some(bad) = bad_choice(&map, "status", &STATUSES) {
            find(
                out,
                "plan-status",
                &here,
                format!("status {bad} is not one of {}", STATUSES.join(", ")),
            );
        }
    }
    rows
}

struct Resolver<'a> {
    rows: &'a [Row],
    epics: &'a [Epic],
    /// Epic slugs whose folder and envelope loaded.
    loaded: HashSet<&'a str>,
}

impl Resolver<'_> {
    fn slug_of(&self, id: &Id) -> Option<&str> {
        self.epics
            .iter()
            .find(|e| &e.id == id)
            .map(|e| e.slug.as_str())
    }

    fn has_key(&self, key: &str) -> bool {
        self.rows.iter().any(|r| r.key == key)
    }

    /// `from` is the waiting row's epic, or `None` for an epic envelope (no siblings).
    fn resolve(&self, from: Option<usize>, raw: &Ref) -> Result<String, String> {
        let text = match raw {
            Ref::Num(n) => {
                if let Some(epic) = from {
                    return self
                        .rows
                        .iter()
                        .find(|r| r.epic == epic && r.id == Some(Id::Num(*n)))
                        .map(|r| r.key.clone())
                        .ok_or_else(|| {
                            format!("after {n} names no entry in {}", self.epics[epic].slug)
                        });
                }
                return self
                    .slug_of(&Id::Num(*n))
                    .filter(|slug| self.loaded.contains(slug))
                    .map(str::to_owned)
                    .ok_or_else(|| format!("after {n} names no epic in this initiative"));
            }
            Ref::Text(text) => text.as_str(),
        };
        if let Some(epic) = from {
            let own = |r: &&Row| r.epic == epic;
            let named = |r: &&Row| {
                r.id == Some(Id::Name(text.to_owned()))
                    || r.file
                        .as_deref()
                        .is_some_and(|f| f == text || f.strip_suffix(".md") == Some(text))
            };
            if let Some(row) = self.rows.iter().filter(own).find(named) {
                return Ok(row.key.clone());
            }
        }
        if let Some((epic_part, entry_part)) = text.split_once('.') {
            if let (Some(epic_id), Some(entry_id)) = (id_of_str(epic_part), id_of_str(entry_part)) {
                let slug = self.slug_of(&epic_id).ok_or_else(|| {
                    format!("after {text:?} names no epic id in this initiative's tickets.toml")
                })?;
                let key = format!("{slug}/{entry_id}");
                return if self.has_key(&key) {
                    Ok(key)
                } else {
                    Err(format!("after {text:?} names no entry in {slug}"))
                };
            }
        }
        if text.starts_with("epic-") {
            return if self.loaded.contains(text) {
                Ok(text.to_owned())
            } else {
                Err(format!(
                    "after {text:?} names no epic with a folder and envelope in this initiative"
                ))
            };
        }
        if from.is_none() {
            if let Some(slug) = id_of_str(text)
                .and_then(|id| self.slug_of(&id))
                .filter(|s| self.loaded.contains(s))
            {
                return Ok(slug.to_owned());
            }
        }
        Err(format!("after {text:?} matches no ticket"))
    }
}

fn visit(
    node: &str,
    graph: &HashMap<String, Vec<String>>,
    state: &mut HashMap<String, bool>,
    path: &mut Vec<String>,
    out: &mut Vec<Finding>,
    at: &str,
) {
    match state.get(node) {
        Some(true) => return,
        Some(false) => {
            let mut cycle = path.clone();
            cycle.push(node.to_owned());
            find(
                out,
                "after-cycle",
                at,
                format!("cycle through {}", cycle.join(" -> ")),
            );
            return;
        }
        None => {}
    }
    state.insert(node.to_owned(), false);
    path.push(node.to_owned());
    for next in graph.get(node).into_iter().flatten() {
        visit(next, graph, state, path, out, at);
    }
    path.pop();
    state.insert(node.to_owned(), true);
}

fn audit_initiative(initiative: &Path, out: &mut Vec<Finding>) {
    let name = initiative
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tickets_at = format!("{name}/tickets/tickets.toml");
    let Some(mut epics) = load_epics(initiative, &name, out) else {
        return;
    };
    let mut rows: Vec<Row> = Vec::new();
    let mut loaded: HashSet<String> = HashSet::new();
    for index in 0..epics.len() {
        let slug = epics[index].slug.clone();
        let folder = initiative.join("tickets").join(&slug);
        if !folder.is_dir() {
            find(
                out,
                "epic-folder-missing",
                &tickets_at,
                format!("epic {slug} is listed but tickets/{slug}/ does not exist"),
            );
            continue;
        }
        let gates = load_envelope(&folder, &slug, &name, out);
        if gates.is_some() {
            loaded.insert(slug.clone());
        }
        epics[index].gates = gates;
        rows.extend(load_rows(&folder, index, &slug, &name, out));
    }
    let resolver = Resolver {
        rows: &rows,
        epics: &epics,
        loaded: loaded.iter().map(String::as_str).collect(),
    };
    // Declared edges, by slug (`declared_after`).
    let mut declared: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for epic in &epics {
        let mut edges = Vec::new();
        for (target, needs) in &epic.declared {
            let needed = id_of_str(target)
                .and_then(|id| resolver.slug_of(&id))
                .or_else(|| {
                    epics
                        .iter()
                        .find(|e| &e.slug == target)
                        .map(|e| e.slug.as_str())
                });
            match needed {
                Some(slug) => edges.push((slug.to_owned(), needs.clone())),
                None => find(
                    out,
                    "epic-after-unlisted",
                    &tickets_at,
                    format!("{} is after {target:?}, which is no epic listed", epic.slug),
                ),
            }
        }
        declared.push((epic.slug.clone(), edges));
    }
    let order: Vec<&str> = declared.iter().map(|(slug, _)| slug.as_str()).collect();
    // Resolve every `after` (`_resolve`): the effective list, the entry's own when a leaf overrides it, the gates.
    let mut graph: HashMap<String, Vec<String>> = HashMap::new();
    let mut gate_keys: HashMap<&str, Vec<String>> = HashMap::new();
    for epic in &epics {
        let mut keys = Vec::new();
        for raw in epic.gates.iter().flatten() {
            match resolver.resolve(None, raw) {
                Ok(key) => keys.push(key),
                Err(error) => find(
                    out,
                    "after-unresolved",
                    format!("{name}/tickets/{0}/{0}.md", epic.slug),
                    error,
                ),
            }
        }
        graph.insert(epic.slug.clone(), keys.clone());
        gate_keys.insert(epic.slug.as_str(), keys);
    }
    let mut resolved: Vec<Vec<String>> = Vec::with_capacity(rows.len());
    for row in &rows {
        let mut keys = Vec::new();
        for raw in &row.after {
            match resolver.resolve(Some(row.epic), raw) {
                Ok(key) if !keys.contains(&key) => keys.push(key),
                Ok(_) => {}
                Err(error) => find(out, "after-unresolved", &row.at, error),
            }
        }
        for raw in row.entry_after.iter().flatten() {
            if let Err(error) = resolver.resolve(Some(row.epic), raw) {
                find(
                    out,
                    "after-unresolved",
                    &row.at,
                    format!("breakdown entry: {error}"),
                );
            }
        }
        let mut edges = keys.clone();
        edges.extend(
            gate_keys
                .get(epics[row.epic].slug.as_str())
                .cloned()
                .unwrap_or_default(),
        );
        graph.insert(row.key.clone(), edges);
        resolved.push(keys);
    }
    // `_check_cycles`.
    let mut state = HashMap::new();
    let mut nodes: Vec<&String> = graph.keys().collect();
    nodes.sort();
    for node in nodes {
        visit(node, &graph, &mut state, &mut Vec::new(), out, &tickets_at);
    }
    // `unpinned_after`.
    for (slug, edges) in &declared {
        let mine: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, r)| &epics[r.epic].slug == slug)
            .map(|(i, _)| i)
            .collect();
        for (needed, needs) in edges {
            let prefix = format!("{needed}/");
            let pinned = mine.iter().any(|&i| {
                resolved[i]
                    .iter()
                    .chain(&graph[&rows[i].key][resolved[i].len()..])
                    .any(|b| b == needed || b.starts_with(&prefix))
            });
            if !mine.is_empty() && !pinned {
                find(out, "unpinned-after", &tickets_at, format!("{slug} declares after {needed} ({needs}) but none of its tickets waits on it"));
            }
        }
    }
    // `cross_epic_after`: `undeclared_after` and `order_conflict`.
    let position = |slug: &str| order.iter().position(|s| *s == slug);
    let mut conflicts: Vec<(String, String)> = Vec::new();
    let mut conflict = |epic: &str, needed: &str, out: &mut Vec<Finding>| {
        let (Some(a), Some(b)) = (position(epic), position(needed)) else {
            return;
        };
        let pair = (epic.to_owned(), needed.to_owned());
        if b > a && !conflicts.contains(&pair) {
            find(
                out,
                "order-conflict",
                &tickets_at,
                format!("{epic} waits on {needed}, which is later in the build order"),
            );
            conflicts.push(pair);
        }
    };
    for (slug, edges) in &declared {
        for (needed, _) in edges {
            conflict(slug, needed, out);
        }
    }
    for epic in &epics {
        for key in &gate_keys[epic.slug.as_str()] {
            conflict(&epic.slug, key.split('/').next().unwrap_or(key), out);
        }
    }
    for (row, keys) in rows.iter().zip(&resolved) {
        let slug = epics[row.epic].slug.as_str();
        let Some((_, edges)) = declared.iter().find(|(s, _)| s == slug) else {
            continue;
        };
        for key in keys {
            let needed = key.split('/').next().unwrap_or(key);
            if needed == slug || position(needed).is_none() {
                continue;
            }
            conflict(slug, needed, out);
            if !edges.iter().any(|(e, _)| e == needed) {
                find(
                    out,
                    "undeclared-after",
                    &row.at,
                    format!("{slug} does not declare an after on {needed}, yet waits on {key}"),
                );
            }
        }
    }
}

/// Every `_bmad-output/initiative-*/` folder under `root`, sorted.
fn initiatives(root: &Path) -> Vec<PathBuf> {
    let Ok(read_dir) = std::fs::read_dir(root.join(OUTPUT_ROOT)) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = read_dir
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("initiative-"))
        })
        .collect();
    found.sort();
    found
}

fn audit(root: &Path) -> (Vec<String>, Vec<Finding>) {
    let mut out = Vec::new();
    let dirs = initiatives(root);
    if dirs.is_empty() {
        find(
            &mut out,
            "no-initiative",
            OUTPUT_ROOT,
            "no `initiative-*` folder holds a v7 ticket tree",
        );
    }
    let names = dirs
        .iter()
        .map(|d| {
            d.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .collect();
    for dir in &dirs {
        audit_initiative(dir, &mut out);
    }
    (names, out)
}

pub fn run(root: &Path, json: bool) -> Result<(), String> {
    let (initiatives, findings) = audit(root);
    let passed = findings.is_empty();
    if json {
        println!(
            "{}",
            serde_json::json!({
                "gate": "check-ticket-tree",
                "passed": passed,
                "initiatives": initiatives,
                "findings": findings,
            })
        );
    } else if passed {
        println!("check-ticket-tree: PASSED ({})", initiatives.join(", "));
    } else {
        for f in &findings {
            eprintln!("check-ticket-tree: {} {}: {}", f.rule, f.at, f.detail);
        }
    }
    if passed {
        Ok(())
    } else {
        Err(format!(
            "check-ticket-tree: FAILED ({} finding(s))",
            findings.len()
        ))
    }
}
