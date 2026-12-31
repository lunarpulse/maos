//! Story 38.1 — every manifest the repository held before schema 10 and wrapper 3 gets the verdict it got then. The
//! list and the verdicts were recorded before the parser changed (`support/manifest-verdicts-pre-38.1.tsv`).

use std::path::Path;

use maos_bin::admission::gate_manifest;
use maos_manifest::CliWrapperConfig;

/// `gate=<verdict>` and, for a Worker manifest, `wrapper=<verdict>`: tab-free, one line.
fn verdict(text: &str) -> String {
    let line = |text: String| text.replace(['\n', '\t'], " ");
    let gate = match gate_manifest(text, &|_| true) {
        Ok(_) => "admitted".to_owned(),
        Err(refusal) => line(refusal.to_string()),
    };
    let wrapper = toml::from_str::<toml::Value>(text)
        .ok()
        .and_then(|root| root.get("cli_wrapper").map(toml::to_string))
        .and_then(Result::ok)
        .map(|body| match CliWrapperConfig::from_toml_str(&body) {
            Ok(_) => "parsed".to_owned(),
            Err(error) => line(error.to_string()),
        });
    match wrapper {
        Some(wrapper) => format!("gate={gate} | wrapper={wrapper}"),
        None => format!("gate={gate}"),
    }
}

#[test]
fn every_manifest_keeps_the_verdict_it_had_before_the_bump() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let recorded = include_str!("support/manifest-verdicts-pre-38.1.tsv");
    let mut wrong = Vec::new();
    let mut read = 0;
    for entry in recorded.lines() {
        let (path, expected) = entry.split_once('\t').expect("path, tab, verdict");
        let text = std::fs::read_to_string(root.join(path))
            .unwrap_or_else(|error| panic!("{path}: {error}"));
        read += 1;
        let got = verdict(&text);
        if got != expected {
            wrong.push(format!("{path}\n  was {expected}\n  now {got}"));
        }
    }
    assert!(read >= 60, "the recorded corpus shrank: {read}");
    assert!(
        wrong.is_empty(),
        "{} of {read} changed:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Run by hand, on the parser before a change, to record a new baseline.
#[test]
#[ignore = "writes the baseline"]
fn record_the_verdicts() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let list = std::env::var_os("BASELINE_LIST").expect("BASELINE_LIST: one manifest path a line");
    let out =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/manifest-verdicts-pre-38.1.tsv");
    let lines: String = std::fs::read_to_string(list)
        .unwrap()
        .lines()
        .map(|path| {
            let text = std::fs::read_to_string(root.join(path)).unwrap();
            format!("{path}\t{}\n", verdict(&text))
        })
        .collect();
    std::fs::write(out, lines).unwrap();
}
