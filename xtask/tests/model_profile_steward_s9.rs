//! Story `31.6` — the model-profile steward check, driven through the REAL
//! `xtask model-profile-steward` binary over copies of the real reviewed
//! profiles, currency policy and price book.
//!
//! Every vector is one substitution on a real data file, asserted to have
//! CHANGED the text (the plant is shown), then judged by the CLI's exit status,
//! stdout JSON and diagnostics, never by a parallel reimplementation.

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

/// One side of the comparison: profiles, currency policy, price book.
#[derive(Clone)]
struct Data {
    profiles: String,
    policy: String,
    pricing: String,
}

fn data() -> Data {
    Data {
        profiles: real("xtask/model-profiles.toml"),
        policy: real("xtask/model-currency.toml"),
        pricing: real("xtask/provider-pricing.toml"),
    }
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

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn go_with(
        &self,
        evidence: &str,
        before: &Data,
        after: &Data,
        report: Option<&Path>,
    ) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_xtask"));
        cmd.arg("model-profile-steward")
            .arg("--evidence")
            .arg(self.file("evidence.toml", evidence))
            .arg("--before")
            .arg(self.file("before-profiles.toml", &before.profiles))
            .arg("--after")
            .arg(self.file("after-profiles.toml", &after.profiles))
            .arg("--before-policy")
            .arg(self.file("before-policy.toml", &before.policy))
            .arg("--after-policy")
            .arg(self.file("after-policy.toml", &after.policy))
            .arg("--before-pricing")
            .arg(self.file("before-pricing.toml", &before.pricing))
            .arg("--after-pricing")
            .arg(self.file("after-pricing.toml", &after.pricing));
        if let Some(report) = report {
            cmd.arg("--report").arg(report);
        }
        cmd.output().expect("spawn xtask")
    }

    fn go(&self, evidence: &str, before: &Data, after: &Data) -> Output {
        self.go_with(evidence, before, after, None)
    }
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// The report on stdout of a run that must have succeeded.
fn report(out: &Output) -> Value {
    assert!(out.status.success(), "{}", text(out));
    serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {}", text(out)))
}

fn refused(out: &Output) -> String {
    assert_eq!(
        out.status.code(),
        Some(1),
        "must be refused with exit 1: {}",
        text(out)
    );
    text(out)
}

const URL: &str = "https://vendor.example/docs/models";

/// One `[[evidence]]` table; `extra` is appended verbatim for variations.
fn entry(provider: &str, ids: &[&str], boundary: &str, extra: &str) -> String {
    let ids: Vec<String> = ids.iter().map(|i| format!("\"{i}\"")).collect();
    format!(
        "[[evidence]]\nprovider = \"{provider}\"\nids = [{}]\nurl = \"{URL}\"\naccessed = \"2026-12-16\"\nquote = \"The vendor page states the new value.\"\nboundary = \"{boundary}\"\n{extra}\n",
        ids.join(", ")
    )
}

fn note(entries: &[String]) -> String {
    format!(
        "schema = \"maos.model-profile-evidence/v1\"\ncollected = \"2026-12-16\"\n\n{}",
        entries.join("\n")
    )
}

fn exact(provider: &str, id: &str) -> String {
    note(&[entry(provider, &[id], "exact", "")])
}

/// The `(provider:id, kind)` escalation pairs, sorted.
fn escalations(doc: &Value) -> Vec<String> {
    let mut out: Vec<String> = doc["escalations"]
        .as_array()
        .unwrap_or_else(|| panic!("`escalations` missing: {doc}"))
        .iter()
        .map(|e| {
            format!(
                "{}:{}={}",
                e["provider"].as_str().unwrap(),
                e["id"].as_str().unwrap(),
                e["kind"].as_str().unwrap()
            )
        })
        .collect();
    out.sort();
    out
}

fn changed_row<'a>(doc: &'a Value, provider: &str, id: &str) -> &'a Value {
    doc["changed"]
        .as_array()
        .unwrap_or_else(|| panic!("`changed` missing: {doc}"))
        .iter()
        .find(|r| r["provider"] == provider && r["id"] == id)
        .unwrap_or_else(|| panic!("no changed row for {provider}:{id}: {doc}"))
}

fn kinds(row: &Value) -> Vec<String> {
    row["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k.as_str().unwrap().to_owned())
        .collect()
}

const HAIKU45: &str = "claude-haiku-4-5";
const HAIKU55: &str = "claude-haiku-5-5";
const GEMINI: &str = "gemini-3.5-flash-lite";

/// Provenance-only change: drop an explicit declaration, the facts stay the
/// same and are inherited (the 31.5 vector for a provenance-only move).
fn provenance_after() -> Data {
    let before = data();
    let mut after = before.clone();
    after.profiles = plant(
        &before.profiles,
        "declares = [\"claude-haiku-4-5\", \"claude-haiku-4-5-20251001\"]",
        "declares = [\"claude-haiku-4-5-20251001\"]",
    );
    after
}

/// Behavior change on exactly one id: Gemini's max output tokens.
fn behavior_after() -> Data {
    let before = data();
    let mut after = before.clone();
    after.profiles = plant(
        &before.profiles,
        "max_output_tokens = 65536",
        "max_output_tokens = 32768",
    );
    after
}

/// Family fact change moving five audited Opus ids.
fn opus_after() -> Data {
    let before = data();
    let mut after = before.clone();
    after.profiles = plant(
        &before.profiles,
        "declares = [\"claude-opus-4-6\"]\nmax_output_tokens = 128000",
        "declares = [\"claude-opus-4-6\"]\nmax_output_tokens = 100000",
    );
    after
}

const OPUS: [&str; 5] = [
    "claude-opus-4-6",
    "claude-opus-4-7",
    "claude-opus-4-8",
    "claude-opus-5",
    "claude-opus-5-5",
];

#[test]
fn a_documented_exact_change_passes_with_its_url_and_approval_required() {
    let run = Run::new();
    let (before, after) = (data(), provenance_after());
    let out = run.go(&exact("anthropic", HAIKU45), &before, &after);
    let d = report(&out);
    assert_eq!(d["schema"], "maos.model-profile-steward/v1");
    assert_eq!(d["collected"], "2026-12-16");
    assert_eq!(d["approval"], "required");
    assert_eq!(d["changed"].as_array().unwrap().len(), 1, "{d}");
    let row = changed_row(&d, "anthropic", HAIKU45);
    assert_eq!(kinds(row), ["provenance"]);
    assert_eq!(row["boundary"], "exact");
    assert_eq!(row["evidence"], serde_json::json!([URL]));
    assert!(
        escalations(&d).is_empty(),
        "provenance alone does not escalate: {d}"
    );
}

#[test]
fn a_family_claim_with_one_id_is_refused_and_with_two_ids_passes() {
    let run = Run::new();
    let (before, after) = (data(), opus_after());

    // One snapshot supports an exact boundary only.
    let one = note(&[
        entry("anthropic", &[OPUS[0]], "family", ""),
        entry("anthropic", &OPUS[1..], "exact", ""),
    ]);
    let msg = refused(&run.go(&one, &before, &after));
    assert!(msg.contains("evidence[0]"), "{msg}");

    // The same single-id claim fails even when it is the only changed row.
    let (b, a) = (data(), provenance_after());
    let alone = note(&[entry("anthropic", &[HAIKU45], "family", "")]);
    let msg = refused(&run.go(&alone, &b, &a));
    assert!(msg.contains("evidence[0]"), "{msg}");

    // The same id twice is one snapshot, not a family.
    let dup = note(&[
        entry("anthropic", &[OPUS[0], OPUS[0]], "family", ""),
        entry("anthropic", &OPUS[1..], "exact", ""),
    ]);
    let msg = refused(&run.go(&dup, &before, &after));
    assert!(msg.contains("evidence[0]"), "{msg}");

    // Exactly two distinct ids may claim a family; the rest are exact.
    let two = note(&[
        entry("anthropic", &OPUS[..2], "family", ""),
        entry("anthropic", &OPUS[2..], "exact", ""),
    ]);
    let d = report(&run.go(&two, &before, &after));
    for (i, id) in OPUS.iter().enumerate() {
        let want = if i < 2 { "family" } else { "exact" };
        assert_eq!(changed_row(&d, "anthropic", id)["boundary"], want, "{id}");
    }

    // Five distinct ids: all behavior, all escalated.
    let family = note(&[entry("anthropic", &OPUS, "family", "")]);
    let d = report(&run.go(&family, &before, &after));
    for id in OPUS {
        let row = changed_row(&d, "anthropic", id);
        assert_eq!(row["boundary"], "family", "{id}");
        assert_eq!(kinds(row), ["behavior"], "{id}");
    }
    assert_eq!(d["changed"].as_array().unwrap().len(), OPUS.len());
    let mut want: Vec<String> = OPUS
        .iter()
        .map(|id| format!("anthropic:{id}=behavior"))
        .collect();
    want.sort();
    assert_eq!(escalations(&d), want);
    assert_eq!(d["approval"], "required");
}

#[test]
fn a_default_change_is_named_as_a_default_escalation() {
    let run = Run::new();
    let before = data();
    let mut after = before.clone();
    after.profiles = plant(
        &before.profiles,
        "default_model = \"claude-haiku-5-5\"",
        "default_model = \"claude-haiku-4-5\"",
    );
    let ev = note(&[entry("anthropic", &[HAIKU45, HAIKU55], "exact", "")]);
    let d = report(&run.go(&ev, &before, &after));
    for id in [HAIKU45, HAIKU55] {
        assert_eq!(kinds(changed_row(&d, "anthropic", id)), ["default"], "{id}");
    }
    assert_eq!(
        escalations(&d),
        [
            format!("anthropic:{HAIKU45}=default"),
            format!("anthropic:{HAIKU55}=default")
        ]
    );
    assert_eq!(d["approval"], "required");
}

#[test]
fn a_price_change_with_no_resolved_row_change_is_still_reported_and_escalated() {
    let run = Run::new();
    let before = data();
    let mut after = before.clone();
    after.pricing = plant(
        &before.pricing,
        "model = \"claude-haiku-5-5\"\ninput_price_micro_per_1k = 100",
        "model = \"claude-haiku-5-5\"\ninput_price_micro_per_1k = 200",
    );

    // Needs evidence like any change: evidence for another id does not cover it.
    let other = note(&[entry("openai", &["gpt-4o-mini"], "exact", "")]);
    refused(&run.go(&other, &before, &after));

    // Isolated: a fully evidenced behavior change beside the same price
    // change; only the price lacks evidence, so only it is named uncovered.
    let mut both = behavior_after();
    both.pricing = after.pricing.clone();
    let msg = refused(&run.go(&exact("gemini", GEMINI), &before, &both));
    assert!(msg.contains("anthropic:claude-haiku-5-5"), "{msg}");
    assert!(!msg.contains("stale"), "{msg}");

    let d = report(&run.go(&exact("anthropic", HAIKU55), &before, &after));
    assert_eq!(kinds(changed_row(&d, "anthropic", HAIKU55)), ["price"]);
    assert_eq!(escalations(&d), [format!("anthropic:{HAIKU55}=price")]);
    assert_eq!(d["approval"], "required");
}

#[test]
fn a_retirement_is_named_as_a_retirement_escalation() {
    let run = Run::new();
    let before = data();
    let mut after = before.clone();
    let removed = plant(&before.policy, "    \"claude-haiku-4-5\",\n]", "]");
    after.policy = plant(
        &removed,
        "[[providers.anthropic.retired]]\nid = \"claude-3-haiku-20240307\"",
        "[[providers.anthropic.retired]]\nid = \"claude-haiku-4-5\"\nreplacement = \"claude-haiku-5-5\"\n\n[[providers.anthropic.retired]]\nid = \"claude-3-haiku-20240307\"",
    );
    let d = report(&run.go(&exact("anthropic", HAIKU45), &before, &after));
    let row = changed_row(&d, "anthropic", HAIKU45);
    assert!(kinds(row).contains(&"retirement".to_owned()), "{d}");
    assert!(escalations(&d).contains(&format!("anthropic:{HAIKU45}=retirement")));
    assert_eq!(d["approval"], "required");
}

#[test]
fn a_behavior_change_is_named_as_a_behavior_escalation() {
    let run = Run::new();
    let (before, after) = (data(), behavior_after());
    let d = report(&run.go(&exact("gemini", GEMINI), &before, &after));
    assert_eq!(kinds(changed_row(&d, "gemini", GEMINI)), ["behavior"]);
    assert_eq!(escalations(&d), [format!("gemini:{GEMINI}=behavior")]);
    assert_eq!(d["changed"].as_array().unwrap().len(), 1, "{d}");
}

#[test]
fn an_unrelated_changed_row_without_evidence_is_refused_naming_provider_and_id() {
    let run = Run::new();
    let (before, after) = (data(), behavior_after());
    // Evidence exists, but for another id, so Gemini's change is unexplained.
    let ev = exact("anthropic", HAIKU45);
    let msg = refused(&run.go(&ev, &before, &after));
    assert!(msg.contains(&format!("gemini:{GEMINI}")), "{msg}");

    // A partly covered multi-row change still names the uncovered row.
    let (b, a) = (data(), opus_after());
    let partial = note(&[entry("anthropic", &OPUS[..4], "exact", "")]);
    let msg = refused(&run.go(&partial, &b, &a));
    assert!(msg.contains(&format!("anthropic:{}", OPUS[4])), "{msg}");
}

#[test]
fn evidence_for_an_id_that_did_not_change_is_refused_as_stale() {
    let run = Run::new();
    let (before, after) = (data(), behavior_after());
    let ev = note(&[
        entry("gemini", &[GEMINI], "exact", ""),
        entry("anthropic", &[HAIKU45], "exact", ""),
    ]);
    let msg = refused(&run.go(&ev, &before, &after));
    assert!(msg.contains("stale evidence"), "{msg}");
    assert!(msg.contains(&format!("anthropic:{HAIKU45}")), "{msg}");
}

#[test]
fn identical_inputs_have_no_changed_rows_so_any_evidence_is_stale() {
    let run = Run::new();
    let (before, after) = (data(), data());
    let msg = refused(&run.go(&exact("anthropic", HAIKU45), &before, &after));
    assert!(msg.contains("stale evidence"), "{msg}");
}

#[test]
fn a_credential_looking_quote_is_refused_and_the_secret_is_never_echoed() {
    let run = Run::new();
    let (before, after) = (data(), provenance_after());
    let secret = "sk-ZXCVBNM98765secret";
    let ev = note(&[entry("anthropic", &[HAIKU45], "exact", "").replace(
        "The vendor page states the new value.",
        &format!("The page shows key {secret} verbatim."),
    )]);
    let out = run.go(&ev, &before, &after);
    let msg = refused(&out);
    assert!(msg.contains("evidence[0]"), "{msg}");
    assert!(!msg.contains("ZXCVBNM98765"), "secret echoed: {msg}");

    // The endpoint excerpt is scanned too, case-insensitively.
    let secret = "Zq9TopSecretToken42";
    let ev = note(&[entry(
        "anthropic",
        &[HAIKU45],
        "exact",
        &format!("endpoint_excerpt = \"AUTHORIZATION: BEARER {secret}\""),
    )]);
    let msg = refused(&run.go(&ev, &before, &after));
    assert!(msg.contains("evidence[0]"), "{msg}");
    assert!(!msg.contains(secret), "secret echoed: {msg}");
}

#[test]
fn a_non_https_url_is_refused_naming_the_entry() {
    let run = Run::new();
    let (before, after) = (data(), provenance_after());
    let good = entry("anthropic", &[HAIKU45], "exact", "");
    let bad = entry("anthropic", &[HAIKU45], "exact", "")
        .replace(URL, "http://vendor.example/docs/models");
    let msg = refused(&run.go(&note(&[good.clone(), bad]), &before, &after));
    assert!(msg.contains("evidence[1]"), "{msg}");
    // A schemeless or hostless URL is no better.
    let bad = good.replace(URL, "https://");
    let msg = refused(&run.go(&note(&[bad]), &before, &after));
    assert!(msg.contains("evidence[0]"), "{msg}");
}

#[test]
fn a_malformed_access_date_is_refused_naming_the_entry() {
    let run = Run::new();
    let (before, after) = (data(), provenance_after());
    let good = entry("anthropic", &[HAIKU45], "exact", "");
    for bad_date in ["2026-13-40", "16/12/2026", "2026-12-1"] {
        let bad = good.replace(
            "accessed = \"2026-12-16\"",
            &format!("accessed = \"{bad_date}\""),
        );
        assert_ne!(bad, good);
        let msg = refused(&run.go(&note(&[bad]), &before, &after));
        assert!(msg.contains("evidence[0]"), "{bad_date}: {msg}");
    }
}

#[test]
fn an_empty_or_blank_quote_is_refused_naming_the_entry() {
    let run = Run::new();
    let (before, after) = (data(), provenance_after());
    let good = entry("anthropic", &[HAIKU45], "exact", "");
    for quote in ["", "   "] {
        let bad = good.replace(
            "quote = \"The vendor page states the new value.\"",
            &format!("quote = \"{quote}\""),
        );
        assert_ne!(bad, good);
        let msg = refused(&run.go(&note(&[bad]), &before, &after));
        assert!(msg.contains("evidence[0]"), "{quote:?}: {msg}");
    }
}

#[test]
fn an_unknown_evidence_field_is_refused() {
    let run = Run::new();
    let (before, after) = (data(), provenance_after());
    let ev = note(&[entry(
        "anthropic",
        &[HAIKU45],
        "exact",
        "confidence = \"high\"",
    )]);
    let msg = refused(&run.go(&ev, &before, &after));
    assert!(msg.contains("confidence"), "{msg}");
}

#[test]
fn an_existing_report_path_is_refused_and_left_untouched() {
    let run = Run::new();
    let (before, after) = (data(), provenance_after());
    let existing = run.file("existing-report.json", "keep me\n");
    let out = run.go_with(
        &exact("anthropic", HAIKU45),
        &before,
        &after,
        Some(&existing),
    );
    refused(&out);
    assert_eq!(fs::read_to_string(&existing).unwrap(), "keep me\n");
}

#[test]
fn a_new_report_path_is_written_equal_to_stdout() {
    let run = Run::new();
    let (before, after) = (data(), provenance_after());
    let path = run.path("fresh-report.json");
    assert!(!path.exists());
    let out = run.go_with(&exact("anthropic", HAIKU45), &before, &after, Some(&path));
    let d = report(&out);
    let written: Value = serde_json::from_str(&fs::read_to_string(&path).expect("report file"))
        .expect("report file is JSON");
    assert_eq!(written, d);
    assert_eq!(written["approval"], "required");
}

#[test]
fn the_report_is_reproducible_across_runs() {
    let run = Run::new();
    let (before, after) = (data(), opus_after());
    let ev = note(&[entry("anthropic", &OPUS, "family", "")]);
    let first = run.go(&ev, &before, &after);
    let second = run.go(&ev, &before, &after);
    assert!(first.status.success(), "{}", text(&first));
    assert_eq!(first.stdout, second.stdout);
}

#[test]
fn an_id_with_both_a_price_and_a_behavior_change_reports_both_kinds_and_escalations() {
    let run = Run::new();
    let before = data();
    let mut after = behavior_after();
    after.pricing = plant(
        &before.pricing,
        "model = \"gemini-3.5-flash-lite\"\ninput_price_micro_per_1k = 300",
        "model = \"gemini-3.5-flash-lite\"\ninput_price_micro_per_1k = 400",
    );
    let d = report(&run.go(&exact("gemini", GEMINI), &before, &after));
    assert_eq!(d["changed"].as_array().unwrap().len(), 1, "{d}");
    assert_eq!(
        kinds(changed_row(&d, "gemini", GEMINI)),
        ["behavior", "price"]
    );
    assert_eq!(
        escalations(&d),
        [
            format!("gemini:{GEMINI}=behavior"),
            format!("gemini:{GEMINI}=price")
        ]
    );
}

#[test]
fn a_clean_endpoint_excerpt_is_accepted_and_a_credential_excerpt_is_refused_as_such() {
    let run = Run::new();
    let (before, after) = (data(), provenance_after());
    let clean = note(&[entry(
        "anthropic",
        &[HAIKU45],
        "exact",
        "endpoint_excerpt = \"GET /v1/models/claude-haiku-4-5 -> 200 {\\\"max_tokens\\\": 64000}\"",
    )]);
    report(&run.go(&clean, &before, &after));

    let secret = "Zq9TopSecretToken42";
    let bad = note(&[entry(
        "anthropic",
        &[HAIKU45],
        "exact",
        &format!("endpoint_excerpt = \"x-api-key: {secret}\""),
    )]);
    let msg = refused(&run.go(&bad, &before, &after));
    assert!(msg.contains("evidence[0]"), "{msg}");
    assert!(msg.to_lowercase().contains("credential"), "{msg}");
    assert!(!msg.contains(secret), "secret echoed: {msg}");
}

#[test]
fn a_url_that_can_carry_a_secret_or_is_malformed_is_refused_without_echo() {
    let run = Run::new();
    let (before, after) = (data(), provenance_after());
    let good = entry("anthropic", &[HAIKU45], "exact", "");
    let cases = [
        (
            "https://vendor.example/docs?access_token=opaque-secret",
            Some("opaque-secret"),
        ),
        (
            "https://user:pw-secret@vendor.example/docs",
            Some("pw-secret"),
        ),
        ("https://vendor.example:not-a-port/docs", None),
        ("https://[/docs", None),
    ];
    for (url, secret) in cases {
        let bad = good.replace(URL, url);
        assert_ne!(bad, good);
        let msg = refused(&run.go(&note(&[bad]), &before, &after));
        assert!(
            msg.contains("evidence[") || msg.contains("line"),
            "{url}: {msg}"
        );
        if let Some(secret) = secret {
            assert!(!msg.contains(secret), "{url}: secret echoed: {msg}");
        }
    }
    let ported = good.replace(URL, "https://vendor.example:8443/docs");
    let d = report(&run.go(&note(&[ported]), &before, &after));
    assert_eq!(
        changed_row(&d, "anthropic", HAIKU45)["evidence"],
        serde_json::json!(["https://vendor.example:8443/docs"])
    );
}

#[test]
fn a_credential_in_a_toml_comment_is_refused_and_not_echoed() {
    let run = Run::new();
    let (before, after) = (data(), provenance_after());
    let secret = "abcSecret77";
    let ev = format!(
        "# Authorization: Bearer {secret}\n{}",
        exact("anthropic", HAIKU45)
    );
    let msg = refused(&run.go(&ev, &before, &after));
    assert!(!msg.contains(secret), "secret echoed: {msg}");
}

#[test]
fn a_credential_in_a_price_book_value_is_refused_and_not_echoed() {
    let run = Run::new();
    let before = data();
    let mut after = before.clone();
    after.pricing = plant(
        &before.pricing,
        "model = \"claude-haiku-5-5\"\ninput_price_micro_per_1k = 100",
        "model = \"claude-haiku-5-5\"\ninput_price_micro_per_1k = \"sk-example-secret\"",
    );
    let msg = refused(&run.go(&exact("anthropic", HAIKU55), &before, &after));
    assert!(!msg.contains("sk-example-secret"), "secret echoed: {msg}");
}

/// Add a retired entry for an id that is in neither allowed list, alongside
/// the Gemini behavior change that the evidence always covers.
fn unknown_retirement_after(id: &str) -> Data {
    let mut after = behavior_after();
    after.policy = plant(
        &after.policy,
        "[[providers.anthropic.retired]]\nid = \"claude-3-haiku-20240307\"",
        &format!(
            "[[providers.anthropic.retired]]\nid = \"{id}\"\nreplacement = \"claude-haiku-5-5\"\n\n[[providers.anthropic.retired]]\nid = \"claude-3-haiku-20240307\""
        ),
    );
    after
}

#[test]
fn retiring_an_id_absent_from_both_allowed_lists_needs_evidence_and_escalates() {
    let run = Run::new();
    let before = data();
    let id = "claude-haiku-4-0-20240101";
    assert!(!before.policy.contains(id));
    let after = unknown_retirement_after(id);

    let msg = refused(&run.go(&exact("gemini", GEMINI), &before, &after));
    assert!(msg.contains(&format!("anthropic:{id}")), "{msg}");

    let ev = note(&[
        entry("gemini", &[GEMINI], "exact", ""),
        entry("anthropic", &[id], "exact", ""),
    ]);
    let d = report(&run.go(&ev, &before, &after));
    assert!(
        escalations(&d).contains(&format!("anthropic:{id}=retirement")),
        "{d}"
    );
}

#[test]
fn a_declared_to_inherited_provenance_change_with_a_price_change_reports_both_kinds() {
    let run = Run::new();
    let before = data();
    let mut after = before.clone();
    after.profiles = plant(
        &before.profiles,
        "declares = [\"claude-haiku-4-5\", \"claude-haiku-4-5-20251001\"]",
        "declares = [\"claude-haiku-4-5\"]",
    );
    after.pricing = plant(
        &before.pricing,
        "model = \"claude-haiku-4-5-20251001\"\ninput_price_micro_per_1k = 1000",
        "model = \"claude-haiku-4-5-20251001\"\ninput_price_micro_per_1k = 1100",
    );
    let id = "claude-haiku-4-5-20251001";
    let d = report(&run.go(&exact("anthropic", id), &before, &after));
    assert_eq!(
        kinds(changed_row(&d, "anthropic", id)),
        ["price", "provenance"]
    );
    assert_eq!(escalations(&d), [format!("anthropic:{id}=price")]);
}

#[test]
fn an_encoded_credential_in_a_url_path_or_an_invalid_host_or_escape_is_refused() {
    let run = Run::new();
    let (before, after) = (data(), provenance_after());
    let good = entry("anthropic", &[HAIKU45], "exact", "");
    let cases = [
        "https://vendor.example/docs/sk%2Dexample-secret",
        "https://999.999.999.999/docs",
        "https://vendor.example/docs/%ZZ",
    ];
    for url in cases {
        let bad = good.replace(URL, url);
        assert_ne!(bad, good);
        let msg = refused(&run.go(&note(&[bad]), &before, &after));
        assert!(msg.contains("evidence["), "{url}: {msg}");
        for form in ["sk-example-secret", "sk%2Dexample-secret"] {
            assert!(!msg.contains(form), "{url}: `{form}` echoed: {msg}");
        }
    }
}

#[test]
fn an_access_date_after_the_collection_date_is_refused_and_an_equal_one_accepted() {
    let run = Run::new();
    let (before, after) = (data(), provenance_after());
    let good = entry("anthropic", &[HAIKU45], "exact", "");
    let later = good.replace("accessed = \"2026-12-16\"", "accessed = \"2026-12-17\"");
    assert_ne!(later, good);
    let msg = refused(&run.go(&note(&[later]), &before, &after));
    assert!(msg.contains("evidence[0]"), "{msg}");

    // `collected` is 2026-12-16 in `note`, so this is the equal boundary.
    report(&run.go(&note(&[good]), &before, &after));
}
