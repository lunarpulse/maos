//! Story `17-5` — proven-red vectors for `check-model-currency`.
//!
//! **Every red here is planted in a COPY of the real tree and read back through
//! the SAME `audit()` the CI job runs.** A vector that exercised a parallel copy
//! of the scanner would prove nothing about the gate that actually runs, and a
//! hand-written fixture can be satisfied by the fixture's own shape (E15-A6: does
//! the test read the tree, or only what it set itself?). So the control is the
//! unmodified copy — GREEN — and each vector is one substitution on a real
//! surface, asserted to have CHANGED that surface (RT-10: show the plant, or the
//! fault was not planted) and to red naming that surface's exact `file:line`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use xtask::check_model_currency::{audit, parse_data, Report};

fn real_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives under the workspace root")
        .to_path_buf()
}

/// A copy of exactly the files the gate reads, so a plant never touches the repo.
struct Tree {
    dir: tempfile::TempDir,
}

impl Tree {
    fn real() -> Self {
        let tree = Tree {
            dir: tempfile::tempdir().expect("tempdir"),
        };
        let mut rels = vec![
            "xtask/model-currency.toml".to_string(),
            "xtask/provider-pricing.toml".to_string(),
            "xtask/model-profiles.toml".to_string(),
            "tests/judge-config.toml".to_string(),
        ];
        for top in ["spirits", "templates", "examples"] {
            for entry in fs::read_dir(real_root().join(top)).expect("surface dir") {
                let rel = format!(
                    "{top}/{}/manifest.toml",
                    entry.unwrap().file_name().to_string_lossy()
                );
                if real_root().join(&rel).is_file() {
                    rels.push(rel);
                }
            }
        }
        for rel in &rels {
            tree.write(
                rel,
                &fs::read_to_string(real_root().join(rel)).expect("real surface"),
            );
        }
        tree
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn text(&self, rel: &str) -> String {
        fs::read_to_string(self.root().join(rel)).expect("read")
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.root().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Replace the single occurrence of `from` in `rel`; return its 1-based line.
    fn plant(&self, rel: &str, from: &str, to: &str) -> usize {
        let text = self.text(rel);
        assert_eq!(
            text.matches(from).count(),
            1,
            "`{from}` must occur exactly once in {rel}"
        );
        let line = text[..text.find(from).unwrap()].matches('\n').count() + 1;
        self.write(rel, &text.replacen(from, to, 1));
        assert_ne!(self.text(rel), text, "the plant must change {rel}");
        line
    }

    fn judge(&self) -> Report {
        audit(self.root()).expect("the planted tree must still be readable")
    }
}

#[test]
fn the_swept_tree_is_green_and_governs_its_pins() {
    // Both the real tree and the copy: if only the copy were checked, a harness
    // that copied the wrong files could stay green forever. The real root also
    // holds the inert `#[cfg(test)]` fixtures and fuzz seeds that pin retired ids
    // (AC7) — they are outside the scanned set by construction, so it stays green.
    for report in [
        audit(&real_root()).expect("real tree"),
        Tree::real().judge(),
    ] {
        assert!(report.findings.is_empty(), "{:?}", report.findings);
        // 5 manifest pins + 3 price-book rows + 5 profile defaults + 1 judge pin. `>=`, so
        // a new spirit does not red this, but a scanner that finds nothing does.
        assert!(
            report.pins >= 11,
            "the gate must see the known pins: {}",
            report.pins
        );
    }
}

#[test]
fn each_retired_or_unknown_pin_reds_naming_its_file_and_line() {
    const RETIRED: &str = "RETIRED model id";
    // (surface, current text, planted text, expected detail fragment)
    let vectors: &[(&str, &str, &str, &str)] = &[
        ("spirits/butler/manifest.toml", "anthropic.claude-haiku-5-5", "anthropic.claude-3-haiku-20240307",
         "RETIRED model id `anthropic.claude-3-haiku-20240307` — replacement (display-only guidance): `claude-haiku-4-5-20251001`"),
        ("spirits/researcher/manifest.toml", "anthropic.claude-sonnet-5-5", "anthropic.claude-3-5-sonnet-20241022",
         "replacement (display-only guidance): `claude-sonnet-5-5`"),
        ("spirits/hello-spirit/manifest.toml", "anthropic.claude-haiku-5-5", "anthropic.claude-sonnet-4-5-20250929", RETIRED),
        ("templates/spirit-rust/manifest.toml", "anthropic.claude-haiku-4-5-20251001", "anthropic.claude-3-haiku-20240307", RETIRED),
        ("examples/example-spirit/manifest.toml", "anthropic.claude-haiku-4-5-20251001", "anthropic.claude-3-haiku-20240307", RETIRED),
        ("xtask/provider-pricing.toml", "model = \"gpt-4o-mini\"", "model = \"gpt-4\"",
         "replacement (display-only guidance): `gpt-5.6-sol`"),
        ("xtask/provider-pricing.toml", "model = \"claude-sonnet-5-5\"", "model = \"claude-3-5-sonnet\"",
         "UNKNOWN model id `anthropic.claude-3-5-sonnet`"),
        ("tests/judge-config.toml", "anthropic:claude-sonnet-5-5@", "anthropic:claude-3-5-sonnet-20241022@",
         "replacement (display-only guidance): `claude-sonnet-5-5`"),
        ("tests/judge-config.toml", "anthropic:claude-sonnet-5-5@", "acme:claude-sonnet-5-5@", "UNKNOWN provider for `acme."),
        ("spirits/butler/manifest.toml", "\"anthropic.claude-haiku", "\"acme.claude-haiku", "UNKNOWN provider for `acme."),
    ];
    for (surface, from, to, expect) in vectors {
        let tree = Tree::real();
        let line = tree.plant(surface, from, to);
        let report = tree.judge();
        assert_eq!(report.findings.len(), 1, "{surface}: {:?}", report.findings);
        let found = &report.findings[0];
        assert_eq!(
            (found.file.as_str(), found.line),
            (*surface, line),
            "{surface}"
        );
        assert!(found.detail.contains(expect), "{surface}: {}", found.detail);
    }
}

#[test]
fn a_provider_table_reds_on_the_entry_line_through_comments_literals_and_duplicates() {
    let tree = Tree::real();
    tree.write(
        "spirits/zz-fixture/manifest.toml",
        "# was \"anthropic.claude-3-haiku-20240307\" — migrate\n\
         [capabilities.required.provider]\n\
         complete = [\n\
         \x20   \"anthropic.claude-sonnet-5-5\", # was \"anthropic.claude-3-haiku-20240307\"\n\
         \x20   'anthropic.claude-3-haiku-20240307',\n\
         \x20   \"anthropic.claude-3-haiku-20240307\",\n\
         \x20   \"anthropic\",\n\
         ]\n",
    );
    let report = tree.judge();
    let lines: Vec<usize> = report.findings.iter().map(|f| f.line).collect();
    assert_eq!(
        lines,
        [5, 6],
        "the literal-string and the duplicate, each on its own line; the dotless \
         provider-wide entry pins no model; no comment counts: {:?}",
        report.findings
    );
    assert!(report
        .findings
        .iter()
        .all(|f| f.file == "spirits/zz-fixture/manifest.toml"));
}

#[test]
fn two_price_rows_sharing_a_model_each_name_their_own_line() {
    let tree = Tree::real();
    let row = |provider: &str| {
        format!("[[entries]]\nprovider = \"{provider}\"\nmodel = \"gpt-4o-mini\"\ninput_price_micro_per_1k = 1\noutput_price_micro_per_1k = 1\n\n")
    };
    tree.write(
        "xtask/provider-pricing.toml",
        &format!("{}{}", row("openai"), row("acme")),
    );
    let report = tree.judge();
    assert_eq!(report.findings.len(), 1, "{:?}", report.findings);
    assert_eq!(
        report.findings[0].line, 9,
        "the acme row, not the first row"
    );
    assert!(report.findings[0]
        .detail
        .contains("UNKNOWN provider for `acme.gpt-4o-mini`"));
}

#[test]
fn a_manifest_that_hides_its_pins_from_the_scan_reds() {
    for hidden in [
        // A string where an array belongs, and a misspelled key.
        "[capabilities.required]\nprovider.complete = \"anthropic.claude-3-haiku-20240307\"\n",
        "[capabilities.required]\nprovider.compelte = [\"anthropic.claude-3-haiku-20240307\"]\n",
    ] {
        let tree = Tree::real();
        tree.write("spirits/zz-hidden/manifest.toml", hidden);
        let report = tree.judge();
        assert_eq!(report.findings.len(), 1, "{hidden}: {:?}", report.findings);
        assert!(report.findings[0].detail.contains("no `complete` array"));
    }
}

#[test]
fn an_unparseable_manifest_reds_instead_of_passing_unread() {
    let tree = Tree::real();
    tree.write(
        "templates/zz-broken/manifest.toml",
        "[capabilities.required\nprovider.complete = [",
    );
    let report = tree.judge();
    assert_eq!(report.findings.len(), 1, "{:?}", report.findings);
    assert!(report.findings[0].detail.contains("unparseable TOML"));
}

/// Why the gate refused this tree: an `Err`, or findings. Never green.
fn refusal(tree: &Tree) -> String {
    match audit(tree.root()) {
        Err(e) => e,
        Ok(r) if !r.findings.is_empty() => r
            .findings
            .iter()
            .map(|f| format!("{}:{} {}", f.file, f.line, f.detail))
            .collect::<Vec<_>>()
            .join("\n"),
        Ok(r) => panic!("a tree the gate cannot govern passed ({} pins)", r.pins),
    }
}

#[test]
fn a_gate_that_could_scan_nothing_is_a_refusal_not_a_pass() {
    // A missing data file.
    let tree = Tree::real();
    fs::remove_file(tree.root().join("xtask/model-currency.toml")).unwrap();
    assert!(refusal(&tree).contains("cannot read xtask/model-currency.toml"));

    // Zero manifests.
    let tree = Tree::real();
    for top in ["spirits", "templates", "examples"] {
        for entry in fs::read_dir(tree.root().join(top)).unwrap() {
            let _ = fs::remove_file(entry.unwrap().path().join("manifest.toml"));
        }
    }
    assert!(refusal(&tree).contains("no manifest found"));

    // A price book with no rows.
    let tree = Tree::real();
    tree.write("xtask/provider-pricing.toml", "# empty\n");
    assert!(refusal(&tree).contains("xtask/provider-pricing.toml:1 no `[[entries]]`"));
}

#[test]
fn the_data_file_is_refused_when_it_would_make_the_guidance_lie() {
    let ok = "[providers.p]\nallowed = [\"a\", \"b\"]\n[[providers.p.retired]]\nid = \"old\"\nreplacement = \"a\"\n";
    assert!(parse_data(ok).is_ok(), "the control data must parse");
    let cases = [
        // (broken data, expected error fragment)
        (ok.replace("replacement = \"a\"\n", ""), "replacement"),
        (
            ok.replace("replacement = \"a\"", "replacement = \"nowhere\""),
            "in `p`'s `allowed`",
        ),
        (
            ok.replace("id = \"old\"", "id = \"b\""),
            "both allowed and retired",
        ),
        (
            ok.replace("allowed = [\"a\", \"b\"]", "allowed = []"),
            "non-empty `allowed`",
        ),
        (ok.replace("allowed", "alowed"), "alowed"),
        ("# nothing\n".to_string(), "providers"),
    ];
    for (broken, fragment) in cases {
        let err = parse_data(&broken)
            .err()
            .unwrap_or_else(|| panic!("accepted: {broken}"));
        assert!(err.contains(fragment), "`{fragment}` not in: {err}");
    }
}

#[test]
fn the_shipped_data_names_a_replacement_for_every_retired_id() {
    // `parse_data` already enforces replacement ∈ allowed; this pins the real file
    // to it so a hand edit that breaks the guidance cannot reach CI green.
    let data = fs::read_to_string(real_root().join("xtask/model-currency.toml")).unwrap();
    parse_data(&data).expect("xtask/model-currency.toml must satisfy its own invariants");
}

#[test]
fn the_cli_subcommand_is_wired_green_at_head_and_red_on_a_plant() {
    let xtask = env!("CARGO_BIN_EXE_xtask");
    let green = Command::new(xtask)
        .args(["check-model-currency", "--json"])
        .current_dir(real_root())
        .output()
        .unwrap();
    assert!(
        green.status.success(),
        "{}",
        String::from_utf8_lossy(&green.stderr)
    );
    assert!(String::from_utf8_lossy(&green.stdout).contains("\"passed\":true"));

    let tree = Tree::real();
    let line = tree.plant(
        "spirits/butler/manifest.toml",
        "anthropic.claude-haiku-5-5",
        "anthropic.claude-3-haiku-20240307",
    );
    let red = Command::new(xtask)
        .arg("check-model-currency")
        .current_dir(tree.root())
        .output()
        .unwrap();
    assert!(!red.status.success(), "a retired pin must fail the process");
    let stderr = String::from_utf8_lossy(&red.stderr);
    assert!(
        stderr.contains(&format!("spirits/butler/manifest.toml:{line} — RETIRED")),
        "{stderr}"
    );
}

#[test]
fn an_empty_entries_array_is_an_empty_price_book() {
    let tree = Tree::real();
    tree.write("xtask/provider-pricing.toml", "entries = []\n");
    assert!(refusal(&tree).contains("xtask/provider-pricing.toml:1 no `[[entries]]`"));
}

#[test]
fn a_duplicate_on_one_line_names_that_line_not_line_one() {
    let tree = Tree::real();
    tree.write(
        "spirits/zz-dup/manifest.toml",
        "[capabilities.required]\nprovider.complete = [\"anthropic.claude-3-haiku-20240307\", \"anthropic.claude-3-haiku-20240307\"]\n",
    );
    let lines: Vec<usize> = tree.judge().findings.iter().map(|f| f.line).collect();
    assert_eq!(lines, [2, 2]);
}

#[test]
fn a_providers_section_model_id_is_a_pin() {
    // Story 5.5b's `[providers]` schema pins a model by `model_id`; pre-patch it
    // escaped the scan green.
    let tree = Tree::real();
    tree.write(
        "examples/zz-providers/manifest.toml",
        "[providers.primary]\nid = \"openai\"\nmodel_id = \"gpt-4o-mini\"\n\n\
         [[providers.fallback]]\nid = \"anthropic\"\nmodel_id = \"claude-3-haiku-20240307\"\n",
    );
    let report = tree.judge();
    assert_eq!(report.findings.len(), 1, "{:?}", report.findings);
    let found = &report.findings[0];
    assert_eq!(
        (found.file.as_str(), found.line),
        ("examples/zz-providers/manifest.toml", 7)
    );
    assert!(found
        .detail
        .contains("RETIRED model id `anthropic.claude-3-haiku-20240307`"));
}

#[test]
fn a_dangling_manifest_link_is_a_refusal_not_a_skip() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as symlink;
    let tree = Tree::real();
    fs::create_dir_all(tree.root().join("spirits/zz-dangling")).unwrap();
    symlink(
        tree.root().join("nowhere.toml"),
        tree.root().join("spirits/zz-dangling/manifest.toml"),
    )
    .unwrap();
    assert!(refusal(&tree).contains("cannot read spirits/zz-dangling/manifest.toml"));
}

#[test]
fn the_data_file_refuses_an_empty_provider_map_and_blank_or_repeated_retired_ids() {
    let ok = "[providers.p]\nallowed = [\"a\"]\n[[providers.p.retired]]\nid = \"old\"\nreplacement = \"a\"\n";
    assert!(parse_data(ok).is_ok());
    let twice = format!("{ok}[[providers.p.retired]]\nid = \"old\"\nreplacement = \"a\"\n");
    for (broken, fragment) in [
        ("providers = {}\n".to_string(), "no providers"),
        (ok.replace("id = \"old\"", "id = \" \""), "retired twice"),
        (twice, "retired twice"),
    ] {
        let err = parse_data(&broken)
            .err()
            .unwrap_or_else(|| panic!("accepted: {broken}"));
        assert!(err.contains(fragment), "`{fragment}` not in: {err}");
    }
}

/// Plant a new quoted `default_model` for `provider` in the profile copy; returns
/// the 1-based line of that key.
fn plant_default(tree: &Tree, provider: &str, model: &str) -> usize {
    let rel = "xtask/model-profiles.toml";
    let text = tree.text(rel);
    let header = format!("[providers.{provider}]");
    let (mut inside, mut hit) = (false, None);
    let lines: Vec<String> = text
        .lines()
        .enumerate()
        .map(|(i, l)| {
            let code = l.trim();
            if code.starts_with('[') {
                inside = code == header;
            } else if inside && hit.is_none() && code.starts_with("default_model") {
                hit = Some(i + 1);
                return format!("default_model = \"{model}\"");
            }
            l.to_string()
        })
        .collect();
    let line = hit.unwrap_or_else(|| panic!("no default_model under {header}"));
    tree.write(rel, &format!("{}\n", lines.join("\n")));
    assert_ne!(tree.text(rel), text, "the plant must change {rel}");
    line
}

#[test]
fn a_bad_profile_default_reds_on_its_own_line_for_every_supported_provider() {
    const FILE: &str = "xtask/model-profiles.toml";
    for (provider, retired) in [
        ("anthropic", Some("claude-3-haiku-20240307")),
        ("openai", Some("gpt-4")),
        ("ollama", None),
        ("gemini", None),
        ("kimi", Some("kimi-k2.6")),
    ] {
        for (planted, expect) in std::iter::once(("zz-unlisted-model", "UNKNOWN model id `"))
            .chain(retired.map(|id| (id, "RETIRED model id `")))
        {
            let tree = Tree::real();
            let line = plant_default(&tree, provider, planted);
            let report = tree.judge();
            let hit = report
                .findings
                .iter()
                .find(|f| f.detail.contains(expect) && f.detail.contains(planted))
                .unwrap_or_else(|| panic!("{provider}/{planted}: {:?}", report.findings));
            assert_eq!((hit.file.as_str(), hit.line), (FILE, line), "{provider}");
        }
    }
}

#[test]
fn an_allowed_but_unresolvable_default_reds_as_unresolvable() {
    // Policy would allow it, the profile resolver cannot serve it.
    let tree = Tree::real();
    tree.plant(
        "xtask/model-currency.toml",
        "[providers.kimi]\nallowed = [\"kimi-k3.1-pro\"",
        "[providers.kimi]\nallowed = [\"kimi-k3.1-pro\", \"zz-no-grammar\"",
    );
    let report = tree.judge();
    let found = report
        .findings
        .iter()
        .find(|f| f.detail.contains("`kimi.zz-no-grammar` does not resolve"))
        .unwrap_or_else(|| panic!("{:?}", report.findings));
    assert_eq!(found.file, "xtask/model-currency.toml");
    let text = tree.text("xtask/model-currency.toml");
    let line = text
        .lines()
        .position(|l| l.contains("zz-no-grammar"))
        .unwrap()
        + 1;
    assert_eq!(found.line, line);
}

#[test]
fn a_supported_provider_without_a_default_reds_the_profile_file() {
    let tree = Tree::real();
    let rel = "xtask/model-profiles.toml";
    let text = tree.text(rel);
    let header = "[providers.kimi]";
    let (mut inside, mut dropped) = (false, false);
    let kept: Vec<&str> = text
        .lines()
        .filter(|l| {
            let code = l.trim();
            if code.starts_with('[') {
                inside = code == header;
            }
            let drop = inside && code.starts_with("default_model");
            dropped |= drop;
            !drop
        })
        .collect();
    assert!(dropped, "the plant must remove kimi's default");
    tree.write(rel, &format!("{}\n", kept.join("\n")));
    assert!(refusal(&tree).contains(&format!("{rel}:")));
    assert!(refusal(&tree).contains("`kimi` has no `default_model`"));
}

#[test]
fn a_missing_or_malformed_profile_file_or_judge_config_is_a_refusal_not_a_pass() {
    let tree = Tree::real();
    fs::remove_file(tree.root().join("xtask/model-profiles.toml")).unwrap();
    assert!(refusal(&tree).contains("cannot read xtask/model-profiles.toml"));

    let tree = Tree::real();
    tree.write("xtask/model-profiles.toml", "schema = [\n");
    assert!(refusal(&tree).contains("xtask/model-profiles.toml:1 model profiles do not load"));

    let tree = Tree::real();
    fs::remove_file(tree.root().join("tests/judge-config.toml")).unwrap();
    assert!(refusal(&tree).contains("cannot read tests/judge-config.toml"));

    let row = |m: &str| format!("[judge.x]\nmodel = \"{m}\"\n");
    for broken in [
        "[judge\n".to_string(),
        "# no table\n".to_string(),
        "[judge.x]\nmodel = 5\n".to_string(),
        row("no-colon"),
        row("anthropic:claude-sonnet-5-5"),
        row("anthropic:claude-sonnet-5-5@"),
        row("anthropic:@2026-10-25"),
        row(":claude-sonnet-5-5@2026-10-25"),
        row("anthropic:claude-sonnet-5-5@a@b"),
    ] {
        let tree = Tree::real();
        tree.write("tests/judge-config.toml", &broken);
        assert!(
            refusal(&tree).contains("tests/judge-config.toml:1 "),
            "{broken}"
        );
    }
    // A valid shape keeps its colon-bearing model and is judged at its row line.
    let tree = Tree::real();
    tree.write(
        "tests/judge-config.toml",
        "[judge]\n\n[judge.x]\nmodel = \"ollama:llama3.1:8b@v1\"\n\n[judge.y]\nmodel = \"ollama:llama\\u0033:8b@v1\"\n",
    );
    let report = tree.judge();
    assert_eq!(report.findings.len(), 1, "{:?}", report.findings);
    assert_eq!(
        (report.findings[0].file.as_str(), report.findings[0].line),
        ("tests/judge-config.toml", 7)
    );
    assert!(report.findings[0]
        .detail
        .contains("UNKNOWN model id `ollama.llama3:8b`"));
}

#[test]
fn a_quoted_header_and_escaped_default_spelling_keep_their_exact_line() {
    const FILE: &str = "xtask/model-profiles.toml";
    // A bad default under a quoted header, behind a comment decoy, written with a
    // `\u` escape: neither a header string match nor a text search can place it.
    let tree = Tree::real();
    let header = tree.plant(
        FILE,
        "[providers.kimi]\ndefault_model = \"kimi-k3.1-pro\"\n",
        "[providers.\"kimi\"]\n# default_model = \"decoy\"\ndefault_model = \"zz-\\u0075nlisted\"\n",
    );
    let report = tree.judge();
    let hit = report
        .findings
        .iter()
        .find(|f| f.detail.contains("UNKNOWN model id `kimi.zz-unlisted`"))
        .unwrap_or_else(|| panic!("{:?}", report.findings));
    assert_eq!((hit.file.as_str(), hit.line), (FILE, header + 2));

    // A supported provider whose default is dropped is located at its own
    // (quoted) header.
    let tree = Tree::real();
    let header = tree.plant(
        FILE,
        "[providers.kimi]\ndefault_model = \"kimi-k3.1-pro\"\n",
        "[providers.\"kimi\"]\n",
    );
    let report = tree.judge();
    let hit = report
        .findings
        .iter()
        .find(|f| f.detail.contains("`kimi` has no `default_model`"))
        .unwrap_or_else(|| panic!("{:?}", report.findings));
    assert_eq!((hit.file.as_str(), hit.line), (FILE, header));
}

#[test]
fn an_unresolvable_allowed_id_is_reported_at_each_occurrence() {
    let tree = Tree::real();
    let header = tree.plant(
        "xtask/model-currency.toml",
        "[providers.kimi]\nallowed = [\"kimi-k3.1-pro\"]",
        "[providers.\"kimi\"]\nallowed = [\n  \"kimi-k3.1-pro\",\n  \"zz-no-grammar\",\n  \"zz-no-gramm\\u0061r\",\n]",
    );
    let report = tree.judge();
    let lines: Vec<_> = report
        .findings
        .iter()
        .map(|f| (f.file.as_str(), f.line))
        .collect();
    assert_eq!(
        lines,
        [
            ("xtask/model-currency.toml", header + 3),
            ("xtask/model-currency.toml", header + 4),
        ]
    );
}
