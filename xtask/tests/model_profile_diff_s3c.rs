//! Story `31.5` — the resolved-facts diff, driven through the REAL
//! `xtask model-profile-diff` binary over copies of the real reviewed data.
//!
//! Every vector is one substitution on the real `model-profiles.toml` /
//! `model-currency.toml`, asserted to have CHANGED the text (the plant is
//! shown), then judged by the CLI's exit status and stdout, never by a parallel
//! reimplementation of the diff.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn real(rel: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    fs::read_to_string(root.join(rel)).expect("real data file")
}

/// Replace the single occurrence of `from`; asserts the plant changed the text.
fn plant(text: &str, from: &str, to: &str) -> String {
    assert_eq!(
        text.matches(from).count(),
        1,
        "`{from}` must occur exactly once"
    );
    let out = text.replacen(from, to, 1);
    assert_ne!(out, text, "the plant must change the text");
    out
}

struct Run {
    dir: tempfile::TempDir,
}

impl Run {
    fn new() -> Self {
        Run {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn go(&self, profiles: (&str, &str), policies: (&str, &str), expected: &str) -> Output {
        let arg = |name: &str, text: &str| self.file(name, text);
        Command::new(env!("CARGO_BIN_EXE_xtask"))
            .arg("model-profile-diff")
            .arg("--before")
            .arg(arg("before-profiles.toml", profiles.0))
            .arg("--after")
            .arg(arg("after-profiles.toml", profiles.1))
            .arg("--before-policy")
            .arg(arg("before-policy.toml", policies.0))
            .arg("--after-policy")
            .arg(arg("after-policy.toml", policies.1))
            .arg("--expected-changes")
            .arg(arg("expected.toml", expected))
            .output()
            .expect("spawn xtask")
    }
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// The diff document on stdout; it is printed even when the run fails.
fn doc(out: &Output) -> Value {
    let stdout = String::from_utf8_lossy(&out.stdout);
    serde_json::Deserializer::from_str(&stdout)
        .into_iter::<Value>()
        .next()
        .unwrap_or_else(|| panic!("no JSON on stdout: {}", text(out)))
        .unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {}", text(out)))
}

fn names(doc: &Value, key: &str) -> Vec<String> {
    doc[key]
        .as_array()
        .unwrap_or_else(|| panic!("`{key}` missing: {doc}"))
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

fn declare(ids: &[(&str, &str)]) -> String {
    let rows: Vec<String> = ids
        .iter()
        .map(|(p, i)| format!("{{ provider = \"{p}\", id = \"{i}\" }}"))
        .collect();
    format!("expected_changes = [{}]\n", rows.join(", "))
}

const NONE: &str = "expected_changes = []\n";
const HAIKU: (&str, &str) = ("anthropic", "claude-haiku-4-5");

fn profiles() -> String {
    real("xtask/model-profiles.toml")
}
fn policy() -> String {
    real("xtask/model-currency.toml")
}

#[test]
fn identical_inputs_with_no_declarations_pass_and_print_a_complete_document() {
    let run = Run::new();
    let (p, c) = (profiles(), policy());
    let out = run.go((&p, &p), (&c, &c), NONE);
    assert!(out.status.success(), "{}", text(&out));
    let d = doc(&out);
    assert!(names(&d, "unexpected").is_empty() && names(&d, "missing").is_empty());
    let rows = d["rows"].as_array().unwrap();
    assert!(
        rows.len() >= 11,
        "the diff must cover the allowed ids: {}",
        rows.len()
    );
    assert!(rows.iter().all(|r| r["before"] == r["after"]));
}

#[test]
fn a_policy_add_or_remove_is_a_change_until_declared() {
    let run = Run::new();
    let (p, with) = (profiles(), policy());
    let without = plant(&with, "    \"claude-haiku-4-5\",\n]", "]");
    // Remove: after is null. Add: before is null.
    for (before, after, null_side) in [(&with, &without, "after"), (&without, &with, "before")] {
        let out = run.go((&p, &p), (before, after), NONE);
        assert!(!out.status.success(), "undeclared policy change must fail");
        assert!(
            text(&out).contains("anthropic:claude-haiku-4-5"),
            "{}",
            text(&out)
        );
        let d = doc(&out);
        assert_eq!(names(&d, "unexpected"), ["anthropic:claude-haiku-4-5"]);
        let row = d["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == HAIKU.1)
            .expect("row");
        assert!(row[null_side].is_null(), "{row}");

        let ok = run.go((&p, &p), (before, after), &declare(&[HAIKU]));
        assert!(ok.status.success(), "{}", text(&ok));
        assert!(names(&doc(&ok), "unexpected").is_empty());
    }
}

#[test]
fn a_provenance_only_change_is_caught_and_names_the_full_identity() {
    // Dropping the explicit declaration leaves the same facts, inherited.
    let run = Run::new();
    let (before, c) = (profiles(), policy());
    let after = plant(
        &before,
        "declares = [\"claude-haiku-4-5\", \"claude-haiku-4-5-20251001\"]",
        "declares = [\"claude-haiku-4-5-20251001\"]",
    );
    let out = run.go((&before, &after), (&c, &c), NONE);
    assert!(!out.status.success(), "{}", text(&out));
    assert_eq!(
        names(&doc(&out), "unexpected"),
        ["anthropic:claude-haiku-4-5"]
    );
    assert!(text(&out).contains("anthropic:claude-haiku-4-5"));

    let ok = run.go((&before, &after), (&c, &c), &declare(&[HAIKU]));
    assert!(ok.status.success(), "{}", text(&ok));
}

#[test]
fn a_family_fact_change_names_every_resolved_row_it_moves_and_no_other() {
    let run = Run::new();
    let (before, c) = (profiles(), policy());
    let after = plant(
        &before,
        "declares = [\"claude-opus-4-6\"]\nmax_output_tokens = 128000",
        "declares = [\"claude-opus-4-6\"]\nmax_output_tokens = 100000",
    );

    // Independent baseline: the audited Opus ids and their facts, written out
    // here rather than derived from the diff's own output.
    const MOVING: [&str; 5] = [
        "claude-opus-4-6",
        "claude-opus-4-7",
        "claude-opus-4-8",
        "claude-opus-5",
        "claude-opus-5-5",
    ];
    const UNMOVED: &str = "claude-opus-4-5-20251101";
    let out = run.go((&before, &after), (&c, &c), NONE);
    assert!(!out.status.success());
    let d = doc(&out);
    let tokens = |id: &str, side: &str| -> Value {
        let row = d["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .unwrap_or_else(|| panic!("no row for {id}"));
        row[side]["facts"]["max_output_tokens"].clone()
    };
    for id in MOVING {
        assert_eq!(tokens(id, "before"), 128000, "{id} before");
        assert_eq!(tokens(id, "after"), 100000, "{id} after");
    }
    assert_eq!(tokens(UNMOVED, "before"), 64000);
    assert_eq!(tokens(UNMOVED, "after"), 64000);

    let expected: Vec<String> = MOVING.iter().map(|i| format!("anthropic:{i}")).collect();
    let mut moved = names(&d, "unexpected");
    moved.sort();
    let mut want = expected.clone();
    want.sort();
    assert_eq!(moved, want, "exactly the five audited opus ids move");

    // Declaring exactly those audited ids makes it pass.
    let all: Vec<(&str, &str)> = MOVING.iter().map(|i| ("anthropic", *i)).collect();
    let ok = run.go((&before, &after), (&c, &c), &declare(&all));
    assert!(ok.status.success(), "{}", text(&ok));

    // Declaring all but one still names the omitted full identity.
    let (last, rest) = all.split_last().unwrap();
    let partial = run.go((&before, &after), (&c, &c), &declare(rest));
    assert!(!partial.status.success());
    assert_eq!(
        names(&doc(&partial), "unexpected"),
        [format!("{}:{}", last.0, last.1)]
    );
}

#[test]
fn stdout_is_byte_identical_under_input_and_declaration_order() {
    let run = Run::new();
    let p = profiles();
    let c = policy();
    let reordered = plant(
        &c,
        "    \"claude-haiku-5-5\",\n    \"claude-haiku-4-5-20251001\",",
        "    \"claude-haiku-4-5-20251001\",\n    \"claude-haiku-5-5\",",
    );
    let after = plant(
        &p,
        "declares = [\"claude-haiku-4-5\", \"claude-haiku-4-5-20251001\"]",
        "declares = [\"claude-haiku-4-5-20251001\", \"claude-haiku-4-5\"]",
    );
    let a = run.go((&p, &p), (&c, &c), NONE);
    let b = run.go((&p, &after), (&c, &reordered), NONE);
    assert!(
        a.status.success() && b.status.success(),
        "{}{}",
        text(&a),
        text(&b)
    );
    assert_eq!(a.stdout, b.stdout, "order of inputs must not reach stdout");

    // Declaration order is likewise invisible. Remove two NON-default rows
    // (haiku-5-5 is the anthropic default and must stay allowed).
    let without = plant(&c, "    \"claude-haiku-4-5\",\n]", "]");
    let without2 = plant(&without, "    \"claude-sonnet-4-6\",\n", "");
    let two = [HAIKU, ("anthropic", "claude-sonnet-4-6")];
    let fwd = run.go((&p, &p), (&c, &without2), &declare(&two));
    let rev = run.go((&p, &p), (&c, &without2), &declare(&[two[1], two[0]]));
    assert!(fwd.status.success(), "{}", text(&fwd));
    assert!(rev.status.success(), "{}", text(&rev));
    assert_eq!(fwd.stdout, rev.stdout);
}

#[test]
fn stale_duplicate_and_malformed_declarations_are_refused() {
    let run = Run::new();
    let (p, c) = (profiles(), policy());

    // Stale: the row exists but did not change.
    let stale = run.go(
        (&p, &p),
        (&c, &c),
        &declare(&[("anthropic", "claude-sonnet-5-5")]),
    );
    assert!(!stale.status.success());
    assert!(text(&stale).contains("stale"), "{}", text(&stale));
    assert_eq!(
        names(&doc(&stale), "missing"),
        ["anthropic:claude-sonnet-5-5"]
    );

    // Stale: an id neither policy allows can never have changed.
    let ghost = run.go(
        (&p, &p),
        (&c, &c),
        &declare(&[("anthropic", "claude-ghost-9")]),
    );
    assert!(!ghost.status.success());
    assert!(
        text(&ghost).contains("anthropic:claude-ghost-9"),
        "{}",
        text(&ghost)
    );

    let dup = run.go((&p, &p), (&c, &c), &declare(&[HAIKU, HAIKU]));
    assert!(!dup.status.success());
    assert!(
        text(&dup).contains("duplicate expected change"),
        "{}",
        text(&dup)
    );

    for bad in [
        "expected_changes = [{ provider = \"anthropic\" }]\n",
        "expected_changes = [{ provider = \"anthropic\", id = \"x\", kind = \"added\" }]\n",
        "changes = []\n",
        "expected_changes = [\n",
        "",
    ] {
        let out = run.go((&p, &p), (&c, &c), bad);
        assert!(
            !out.status.success(),
            "`{bad}` must be refused: {}",
            text(&out)
        );
    }
}

#[test]
fn malformed_profiles_and_policies_are_refused_naming_the_side() {
    let run = Run::new();
    let (p, c) = (profiles(), policy());
    let bad_schema = plant(
        &p,
        "schema = \"maos.model-profiles/v2\"",
        "schema = \"maos.model-profiles/v1\"",
    );
    let truncated = p[..p.len() / 2].to_owned();
    for broken in [&bad_schema, &truncated] {
        let after = run.go((&p, broken), (&c, &c), NONE);
        assert!(!after.status.success());
        assert!(text(&after).contains("after profiles"), "{}", text(&after));
        let before = run.go((broken, &p), (&c, &c), NONE);
        assert!(!before.status.success());
        assert!(
            text(&before).contains("before profiles"),
            "{}",
            text(&before)
        );
    }
    for invalid in [
        r#"[""]"#,
        r#"["claude-mythos-5", "claude-mythos-5"]"#,
        r#"["claude-mythos-5-20251101"]"#,
    ] {
        let broken = plant(
            &p,
            "[providers.anthropic]",
            &format!("legacy_anthropic_sampling_omissions = {invalid}\n\n[providers.anthropic]"),
        );
        let before = run.go((&broken, &p), (&c, &c), NONE);
        assert!(!before.status.success());
        assert!(text(&before).contains("legacy_anthropic_sampling_omissions"));
    }
    let broken_policy = "[providers.anthropic\nallowed = [".to_owned();
    let after = run.go((&p, &p), (&c, &broken_policy), NONE);
    assert!(!after.status.success());
    assert!(text(&after).contains("after policy"), "{}", text(&after));
    let before = run.go((&p, &p), (&broken_policy, &c), NONE);
    assert!(!before.status.success());
    assert!(text(&before).contains("before policy"), "{}", text(&before));
}

#[test]
fn a_missing_input_file_names_the_missing_path_for_every_flag() {
    let (p, c) = (profiles(), policy());
    let run = Run::new();
    let present = [
        run.file("p.toml", &p),
        run.file("p2.toml", &p),
        run.file("c.toml", &c),
        run.file("c2.toml", &c),
        run.file("e.toml", NONE),
    ];
    let flags = [
        "--before",
        "--after",
        "--before-policy",
        "--after-policy",
        "--expected-changes",
    ];
    for (i, flag) in flags.iter().enumerate() {
        let missing = run.dir.path().join(format!("absent-{i}.toml"));
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_xtask"));
        cmd.arg("model-profile-diff");
        for (j, f) in flags.iter().enumerate() {
            cmd.arg(f).arg(if i == j { &missing } else { &present[j] });
        }
        let out = cmd.output().expect("spawn xtask");
        assert!(!out.status.success(), "{flag}: {}", text(&out));
        let msg = text(&out);
        assert!(
            msg.contains(&missing.display().to_string()),
            "{flag}: the read error must name the missing file: {msg}"
        );
        assert!(msg.contains("No such file"), "{flag}: {msg}");
    }
}

#[test]
fn a_missing_default_model_on_either_side_is_refused_naming_the_side() {
    let run = Run::new();
    let (p, c) = (profiles(), policy());
    let no_default = plant(&p, "default_model = \"gemini-3.5-flash-lite\"\n", "");
    let before = run.go((&no_default, &p), (&c, &c), NONE);
    assert!(!before.status.success(), "{}", text(&before));
    assert!(text(&before).contains("before"), "{}", text(&before));
    assert!(text(&before).contains("gemini"), "{}", text(&before));
    let after = run.go((&p, &no_default), (&c, &c), NONE);
    assert!(!after.status.success(), "{}", text(&after));
    assert!(text(&after).contains("after"), "{}", text(&after));
    assert!(text(&after).contains("gemini"), "{}", text(&after));
}

#[test]
fn declared_identities_with_quotes_and_control_characters_never_reach_output_raw() {
    let run = Run::new();
    let (p, c) = (profiles(), policy());
    // TOML escapes: the parsed id holds a real ESC, a quote, a backslash and a BEL.
    let hostile = "expected_changes = [{ provider = \"anthropic\", id = \"x\\u001b[31m\\\"q\\\\\\u0007\" }]\n";
    let out = run.go((&p, &p), (&c, &c), hostile);
    assert!(!out.status.success(), "{}", text(&out));
    for stream in [&out.stdout, &out.stderr] {
        assert!(
            stream.iter().all(|b| *b >= 0x20 || *b == b'\n'),
            "raw control byte leaked: {:?}",
            String::from_utf8_lossy(stream)
        );
    }
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("\\u{1b}"),
        "diagnostic must show the escaped identity: {}",
        text(&out)
    );

    // The duplicate-declaration diagnostic is escaped the same way.
    let row = "{ provider = \"anthropic\", id = \"x\\u001b[31m\\\"q\\\\\\u0007\" }";
    let twice = format!("expected_changes = [{row}, {row}]\n");
    let out = run.go((&p, &p), (&c, &c), &twice);
    assert!(!out.status.success());
    assert!(
        text(&out).contains("duplicate expected change"),
        "{}",
        text(&out)
    );
    assert!(
        out.stdout
            .iter()
            .chain(&out.stderr)
            .all(|b| *b >= 0x20 || *b == b'\n'),
        "{:?}",
        text(&out)
    );
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn a_policy_parser_error_interpolating_decoded_control_characters_never_reaches_output_raw() {
    let run = Run::new();
    let (p, c) = (profiles(), policy());
    // The decoded retired id ends in a real CR; its replacement is not allowed,
    // so the policy parser interpolates the id into its refusal.
    let hostile = format!(
        "{c}\n[[providers.anthropic.retired]]\nid = \"claude-cr\\r\"\nreplacement = \"claude-not-allowed\"\n"
    );
    for (before, after, side) in [
        (&hostile, &c, "before policy"),
        (&c, &hostile, "after policy"),
    ] {
        let out = run.go((&p, &p), (before, after), NONE);
        assert!(!out.status.success(), "{}", text(&out));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(side), "{stderr}");
        assert!(stderr.contains("claude-cr"), "{stderr}");
        for stream in [&out.stdout, &out.stderr] {
            assert!(
                !stream.contains(&b'\r'),
                "raw CR leaked: {:?}",
                String::from_utf8_lossy(stream)
            );
        }
    }
}

#[test]
fn a_stale_declaration_with_bidi_and_supplementary_characters_is_escaped_but_keeps_its_identity() {
    let run = Run::new();
    let (p, c) = (profiles(), policy());
    // U+202E (RIGHT-TO-LEFT OVERRIDE) and U+1F980 (supplementary plane), written
    // as literal characters in a valid declaration.
    let id = "claude-\u{202e}ghost-\u{1f980}";
    let out = run.go((&p, &p), (&c, &c), &declare(&[("anthropic", id)]));
    assert!(!out.status.success(), "{}", text(&out));
    for raw in ["\u{202e}", "\u{1f980}"] {
        for stream in [&out.stdout, &out.stderr] {
            assert!(
                !contains_bytes(stream, raw.as_bytes()),
                "raw {raw:?} bytes leaked: {:?}",
                String::from_utf8_lossy(stream)
            );
        }
    }
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("stale declarations"),
        "{}",
        text(&out)
    );
    // The parsed document still carries the original, unescaped identity.
    assert_eq!(names(&doc(&out), "missing"), [format!("anthropic:{id}")]);
}
