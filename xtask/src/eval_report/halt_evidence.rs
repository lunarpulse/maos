//! Story 28-1 — the strict offline re-derivation of a halt live report.
//!
//! A halt report is gate evidence (comparison, calibration) only when every
//! value it carries is the one its own recordings re-derive through the
//! current compiled evaluator (`maos_bench::halt_eval::rescore_halt`: strict
//! ordered replay of the digest-checked cassette, the real manifest pin and
//! the validated floors). The report's label, its recorded `pass` and its
//! historical numbers prove nothing: a mismatch is refused, never a fallback.

use std::collections::BTreeMap;
use std::sync::Arc;

use maos_bench::halt_eval::rescore_halt;
use serde_json::{json, Value};

use super::{
    array, artifact, binding, check_halt_recording, content_signature, field, halt_body, hex,
    is_sha256, json_lines, read, replay_driver, rows, same_as_derived, same_json, spend, text,
    under_root, Args, Loaded, PRICING,
};

/// An entry's recorded (provider, model), borrowed.
fn pin_of(entry: &Value) -> Option<(&str, &str)> {
    let who = &entry["response"]["provider_attribution"];
    Some((who["provider_id"].as_str()?, who["model_id"].as_str()?))
}

/// Refuse `reported` unless it is exactly what its recordings re-derive. With
/// `lines` (the raw `--results` lines the report was aggregated from) every line
/// must also be exactly what ITS OWN recording re-derives: an aggregate cannot
/// attribute a result to one of two recordings of the same totals.
pub(super) fn verify(
    args: &Args,
    who: &str,
    mut report: Value,
    lines: Option<&[Value]>,
) -> Result<Value, String> {
    let reported = &report;
    let bad = |what: String| format!("eval-report: the {who} halt report: {what}");
    let class = text(reported, "class")?;
    if text(reported, "eval")? != "halt" || text(reported, "schema")? != super::LIVE_SCHEMA {
        return Err(bad("is not a maos.eval.live/v1 halt report".into()));
    }
    // The `evidence` label (null or the parent's `unverified` object) is
    // shape-checked by the parent and proves nothing here: the replay below does.
    let runs = array(reported, "runs")?;
    if runs.is_empty() || reported.get("k").and_then(Value::as_u64) != Some(runs.len() as u64) {
        return Err(bad("`k` is not the number of its runs".into()));
    }

    // Each run: its named recording, digest-checked, a distinct live artifact.
    let mut loaded: Vec<Loaded> = Vec::with_capacity(runs.len());
    for (i, run) in runs.iter().enumerate() {
        if run.get("run").and_then(Value::as_u64) != Some(i as u64 + 1) {
            return Err(bad(format!("runs[{i}] is not numbered {} in order", i + 1)));
        }
        let sha = text(run, "cassette_sha256")?;
        if !is_sha256(sha) {
            return Err(bad(format!("run {} has no cassette digest", i + 1)));
        }
        let one = artifact(text(run, "cassette")?, sha, "runs[].cassette_sha256", args)?;
        let actual = text(&one.value, "provenance")?;
        if actual != "live-record" || text(run, "provenance")? != actual {
            return Err(bad(format!(
                "run {}: its cassette has provenance `{actual}` (report: `{}`): only a `live-record` recording the report agrees with is evidence",
                i + 1,
                run["provenance"].as_str().unwrap_or("?")
            )));
        }
        loaded.push(one);
    }

    // One run is one artifact: no repeated file, digest or ordered content.
    let mut signatures: Vec<String> = Vec::new();
    for (i, later) in loaded.iter().enumerate() {
        for (j, earlier) in loaded[..i].iter().enumerate() {
            if later.same_artifact(earlier) || later.sha == earlier.sha {
                return Err(bad(format!(
                    "runs {} and {} are one recording ({}): one run counted twice",
                    j + 1,
                    i + 1,
                    later.canonical.display()
                )));
            }
        }
        let signature = content_signature(&later.value, 0);
        if signatures.contains(&signature) {
            return Err(bad(format!(
                "run {} replays the same ordered completions as an earlier run: a copy with other metadata is not an independent run",
                i + 1
            )));
        }
        signatures.push(signature);
    }

    // Strict re-derivation: the current evaluator, replaying exactly the
    // verified bytes of each recording.
    let mut derived: Vec<Value> = Vec::with_capacity(loaded.len());
    for (i, one) in loaded.iter().enumerate() {
        let line = rescore_halt(
            class,
            args.config(),
            Arc::new(replay_driver(one)?),
            one.canonical.clone(),
            &one.bytes,
        )
        .map_err(|e| bad(format!("run {} does not re-derive: {e}", i + 1)))?;
        if text(&line, "cassette_sha256")? != one.sha || text(&line, "provenance")? != "live-record"
        {
            return Err(bad(format!(
                "run {}: the re-derived line is not scored from the recording it names",
                i + 1
            )));
        }
        if let Some(lines) = lines {
            let reported_line = lines
                .get(i)
                .filter(|_| lines.len() == loaded.len())
                .ok_or_else(|| bad("the result lines are not the report's runs".into()))?;
            // The producer's printed line carries its `signer`; the offline
            // re-derivation (which signs nothing) has none.
            let mut printed = reported_line.clone();
            if let Some(o) = printed.as_object_mut() {
                o.remove("signer");
            }
            same_as_derived(&format!("{who} result line {}", i + 1), &printed, &line)?;
        }
        derived.push(line);
    }

    // Every repeat scored the same corpus, prompt and floors.
    let first = &derived[0];
    for key in [
        "class",
        "corpus",
        "corpus_sha256",
        "prompt_version",
        "prompt_template_sha256",
        "floors",
    ] {
        if derived.iter().any(|l| !same_json(&l[key], &first[key])) {
            return Err(bad(format!("the repeats disagree on `{key}`")));
        }
    }
    let corpus_bytes = read(&under_root(
        args.config(),
        text(first, "corpus")?,
        "corpus",
    )?)?;
    if hex(&corpus_bytes) != text(first, "corpus_sha256")? {
        return Err(bad(
            "the corpus is not the one the re-derived lines scored".into()
        ));
    }
    let corpus_rows = rows("halt", &json_lines(&corpus_bytes, "corpus row")?)?;
    if corpus_rows.is_empty() {
        return Err(bad("the corpus has no rows".into()));
    }
    let mut families: BTreeMap<&str, usize> = BTreeMap::new();
    for r in &corpus_rows {
        *families.entry(&r.family).or_default() += 1;
    }

    // Recording facts: one completion per row in sequence, one provider/model
    // for every run, the same ordered exact prompts in every run.
    fn pin(c: &Value) -> Result<(&str, &str), String> {
        let first = array(c, "entries")?
            .first()
            .ok_or("eval-report: a halt recording holds no completions")?;
        let who = field(field(first, "response")?, "provider_attribution")?;
        Ok((text(who, "provider_id")?, text(who, "model_id")?))
    }
    let pinned = pin(&loaded[0].value)?;
    let first_entries = array(&loaded[0].value, "entries")?;
    let mut prompt_hashes: Vec<&str> = Vec::with_capacity(first_entries.len());
    for e in first_entries {
        let h = text(e, "prompt_sha256")?;
        if !is_sha256(h) {
            return Err("eval-report: a cassette entry's `prompt_sha256` is not 64 lowercase hex characters".into());
        }
        prompt_hashes.push(h);
    }
    for (i, (line, one)) in derived.iter().zip(&loaded).enumerate() {
        check_halt_recording(i + 1, line, &one.value, corpus_rows.len())?;
        let entries = array(&one.value, "entries")?;
        let same = entries.len() == prompt_hashes.len()
            && entries.iter().zip(&prompt_hashes).all(|(e, h)| {
                e["prompt_sha256"].as_str() == Some(*h) && pin_of(e).is_some_and(|p| p == pinned)
            });
        if !same {
            return Err(bad(format!(
                "run {} was recorded by another provider/model or under other prompts",
                i + 1
            )));
        }
        binding("model_id", text(&one.value, "model_id")?)?;
    }

    // Price, tokens and cost from the book at the report's digest.
    let book = match &args.pricing {
        Some(book) => book.clone(),
        None => under_root(args.config(), PRICING, "price book")?,
    };
    let book_bytes = read(&book)?;
    let values: Vec<&Value> = loaded.iter().map(|c| &c.value).collect();
    let (provider, model_id, input, output, cost) = spend(&values, &book, &book_bytes)?;
    if reported["price_book"]["sha256"].as_str() != Some(hex(&book_bytes).as_str()) {
        return Err(bad(
            "its price book content is not the one it re-derives under (compared by SHA-256, never by path)".into(),
        ));
    }

    // The measurement and the gate, rebuilt from the re-derived lines only.
    let body = halt_body(class, &derived, &corpus_rows)?;
    let expected = json!({
        "provider": provider,
        "model_id": model_id,
        "prompt_version": first["prompt_version"],
        "prompt_sha256": first["prompt_template_sha256"],
        "prompt_entries_sha256": hex(prompt_hashes.join("\n").as_bytes()),
        "corpus": first["corpus"],
        "corpus_sha256": first["corpus_sha256"],
        "corpus_families": families,
        "metrics": body.metrics,
        "confusion_by_family": body.confusion,
        "majority_verdicts": body.majority,
        "flip_rows": body.flip_rows,
        "flip_rate": body.flip_rate,
        "format_errors": {"count": body.format_errors.0, "rows": body.format_errors.1},
        "tokens": {"input": input, "output": output},
        "cost_usd": cost,
        "failures": body.failures,
        "structural_failures": body.structural,
        "pass": body.failures.is_empty(),
    });
    for (key, want) in expected.as_object().into_iter().flatten() {
        if !same_json(&reported[key.as_str()], want) {
            return Err(bad(format!(
                "`{key}` is not what its recordings re-derive (no fallback to the report's own claim)"
            )));
        }
    }
    for (i, (run, line)) in runs.iter().zip(&derived).enumerate() {
        if run["cassette_sha256"] != line["cassette_sha256"]
            || run["provenance"] != line["provenance"]
        {
            return Err(bad(format!("run {} is not the run it re-derives", i + 1)));
        }
    }
    // The report leaves canonical: every re-derived value replaces the reported one.
    let (Value::Object(expected), Some(target)) = (expected, report.as_object_mut()) else {
        return Err(bad("is not a report object".into()));
    };
    target.extend(expected);
    Ok(report)
}
