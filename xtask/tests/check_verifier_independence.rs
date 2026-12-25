//! E36 story 36.1 — `cargo xtask check-verifier-independence` (E36-REQ-21, E36-INV-1).
//!
//! Every test builds a small tree in a temp directory and runs the real binary there with `--json`, so the
//! gate sees exactly what CI shows it. Only `the_real_tree_passes` reads `tools/verify-evidence/verify.py`
//! of this repository; every other test plants its own verifier. Needs `python3` (3.9 or later), as the gate does.
//!
//! # Plant
//! Add `import socket` to `tools/verify-evidence/verify.py`: `the_real_tree_passes` and the gate itself fail
//! naming `import-outside-allow-list` and the line. Remove the plant by restoring the file.

use std::fs;
use std::path::Path;
use std::process::Command;

const VERIFIER: &str = "tools/verify-evidence/verify.py";
const GENERATOR: &str = "crates/maos-eval/fixtures/evidence-core-v1/generate.py";

/// A verifier that uses every allowed module and nothing else; names a `maos.` schema id, which is allowed.
const CLEAN: &str = r#""""A clean verifier."""
import argparse, base64, hashlib, io, json, os, re, struct, sys, tarfile
from typing import Dict, List
from dataclasses import dataclass
from collections import abc, OrderedDict
import itertools

SCHEMA = "maos.evidence-verdict.v1"
HEX = re.compile(r"^[0-9a-f]{64}$")


@dataclass
class Verdict:
    exit: int


def main(argv=None):
    parser = argparse.ArgumentParser()
    args = parser.parse_args(argv)
    print(os.path.join("a", "b"), sys.argv, __name__, args)


if __name__ == "__main__":
    main()
"#;

/// A stand-in for the fixture generator: independent of `CLEAN`, with one long function.
const GENERATOR_SOURCE: &str = r#"import hashlib


def typed_value(value):
    parts = []
    for item in value:
        if item is None:
            parts.append(b"\x00")
        elif isinstance(item, int):
            parts.append(b"\x01" + item.to_bytes(8, "big", signed=True))
        elif isinstance(item, bytes):
            parts.append(b"\x03" + len(item).to_bytes(8, "big") + item)
        else:
            raise ValueError(item)
    digest = hashlib.sha256(b"\x00" + b"".join(parts)).digest()
    return digest, len(parts), parts[:1]


def second(values):
    total = 0
    for index, value in enumerate(values):
        total += index * value
        if total > 1000:
            total -= 1000
    return total
"#;

struct Tree {
    dir: tempfile::TempDir,
}

struct Verdict {
    passed: bool,
    findings: Vec<(String, String, String)>,
}

impl Verdict {
    fn rules(&self) -> Vec<&str> {
        self.findings.iter().map(|f| f.0.as_str()).collect()
    }

    /// Does one finding carry `rule` and name `needle` in its location or detail?
    fn names(&self, rule: &str, needle: &str) -> bool {
        self.findings
            .iter()
            .any(|f| f.0 == rule && (f.1.contains(needle) || f.2.contains(needle)))
    }

    fn describe(&self) -> String {
        self.findings
            .iter()
            .map(|f| format!("{} {}: {}", f.0, f.1, f.2))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Tree {
    /// A tree with a clean verifier and the stand-in generator.
    fn new() -> Self {
        let tree = Self::bare();
        tree.put(VERIFIER, CLEAN.as_bytes());
        tree.put(GENERATOR, GENERATOR_SOURCE.as_bytes());
        tree
    }

    fn bare() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn put(&self, rel: &str, bytes: &[u8]) {
        let full = self.path().join(rel);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, bytes).unwrap();
    }

    fn run(&self) -> Verdict {
        verdict_in(self.path())
    }

    /// Replace the verifier with `source` and run the gate.
    fn run_with(&self, source: &[u8]) -> Verdict {
        self.put(VERIFIER, source);
        self.run()
    }
}

fn verdict_in(dir: &Path) -> Verdict {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["check-verifier-independence", "--json"])
        .current_dir(dir)
        .output()
        .expect("xtask should run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let body: serde_json::Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("--json printed no JSON ({e}); stdout:\n{stdout}"));
    let findings = body["findings"]
        .as_array()
        .expect("findings is a list")
        .iter()
        .map(|f| {
            let text = |key: &str| f[key].as_str().unwrap_or_default().to_owned();
            (text("rule"), text("at"), text("detail"))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        output.status.success(),
        body["passed"].as_bool().unwrap(),
        "the exit status and `passed` disagree"
    );
    assert_eq!(
        body["passed"].as_bool().unwrap(),
        findings.is_empty(),
        "`passed` must be exactly `no finding`"
    );
    Verdict {
        passed: output.status.success(),
        findings,
    }
}

#[test]
#[rustfmt::skip]
fn a_clean_verifier_passes() {
    let verdict = Tree::new().run();
    assert!(verdict.passed, "{}", verdict.describe());
}

/// Each row plants one forbidden form in an otherwise clean verifier: the gate must fail and name the rule and
/// the planted token. The forms the contract lists (an import outside the allow-list in any spelling, a dynamic
/// load, a producer path) come first.
#[test]
#[rustfmt::skip]
fn every_planted_forbidden_form_is_named() {
    let cases: &[(&str, &str, &str, &str)] = &[
        // (label, source, rule, text the finding must name)
        ("plain import", "import socket\n", "import-outside-allow-list", "socket"),
        ("second name of an import list", "import json, subprocess\n", "import-outside-allow-list", "subprocess"),
        ("from-import", "from urllib import request\n", "import-outside-allow-list", "urllib"),
        ("from-import of a submodule", "from urllib.request import urlopen\n", "import-outside-allow-list", "urllib.request"),
        ("import inside a function", "def f():\n    import ssl\n", "import-outside-allow-list", "ssl"),
        ("import after a semicolon", "x = 1; import ctypes\n", "import-outside-allow-list", "ctypes"),
        ("import in a continued line", "import json, \\\n    http\n", "import-outside-allow-list", "http"),
        ("import in a try block", "try:\n    import yaml\nexcept ImportError:\n    pass\n", "import-outside-allow-list", "yaml"),
        ("dotted import of another package", "import os.path, xml.dom\n", "import-outside-allow-list", "xml.dom"),
        ("a MAOS module", "import maos_audit\n", "import-outside-allow-list", "maos_audit"),
        ("the generator as a module", "import generate\n", "import-outside-allow-list", "generate"),
        ("__future__ is not on the list", "from __future__ import annotations\n", "import-outside-allow-list", "__future__"),
        ("importlib import", "import importlib\n", "import-outside-allow-list", "importlib"),
        ("runpy import", "import runpy\n", "import-outside-allow-list", "runpy"),
        ("relative import", "from . import sibling\n", "relative-import", "."),
        ("star import", "from os import *\n", "star-import", "os"),
        ("__import__", "__import__('socket')\n", "dynamic-load", "__import__"),
        ("importlib name without import", "importlib.import_module('x')\n", "dynamic-load", "importlib"),
        ("exec", "exec('x = 1')\n", "dynamic-load", "exec"),
        ("eval", "eval('1')\n", "dynamic-load", "eval"),
        ("compile", "compile('1', 'f', 'exec')\n", "dynamic-load", "compile"),
        ("getattr on the builtins", "getattr(__builtins__, 'ev' + 'al')\n", "dynamic-load", "getattr"),
        ("__builtins__", "x = __builtins__\n", "dynamic-load", "__builtins__"),
        ("globals", "globals()['x'] = 1\n", "dynamic-load", "globals"),
        ("os.system", "import os\nos.system('ls')\n", "dynamic-load", "system"),
        ("os.popen through an alias", "import os as o\no.popen('ls')\n", "dynamic-load", "popen"),
        ("os.execv", "import os\nos.execv('/bin/sh', ['sh'])\n", "dynamic-load", "execv"),
        ("from os import system", "from os import system\n", "dynamic-load", "system"),
        ("sys.modules", "import sys\nsys.modules['subprocess']\n", "dynamic-load", "sys.modules"),
        ("sys.modules through an alias", "import sys as s\ns.modules\n", "dynamic-load", "sys.modules"),
        ("from sys import modules", "from sys import modules\n", "dynamic-load", "modules"),
        ("a module reached through another", "import os\nos.sys\n", "dynamic-load", "sys"),
        ("import-as of a forbidden member", "import os.path as p\nimport os as o\nrun = o.execv\n", "dynamic-load", "execv"),
        ("from-import renamed", "from os import system as run\n", "dynamic-load", "system"),
        ("from-import of a re-exported module", "from os import sys as s\n", "dynamic-load", "sys"),
        ("attribute through a from-imported module", "from os import path as p\np.sys\n", "dynamic-load", "sys"),
        ("attribute through an import-as module", "import tarfile as t\nt._x\n", "dynamic-load", "_x"),
        ("from-import of a private name", "from typing import _GenericAlias\n", "dynamic-load", "_GenericAlias"),
        ("a dunder walk to the interpreter", "x = ().__class__.__bases__\n", "dynamic-load", "__class__"),
        ("a private name of an allowed module", "import tarfile\ntarfile._x\n", "dynamic-load", "tarfile._x"),
        ("generate.py as a string", "x = 'generate.py'\n", "producer-path", "generate.py"),
        ("generate.py built by +", "x = 'gener' + 'ate.py'\n", "producer-path", "generate.py"),
        ("generate.py built by join", "x = ''.join(['gener', 'ate.py'])\n", "producer-path", "generate.py"),
        ("generate.py as bytes", "x = b'generate.py'\n", "producer-path", "generate.py"),
        ("a Host source path", "x = 'crates/maos-audit/src/segment.rs'\n", "producer-path", "crates"),
        ("an xtask path in an f-string", "x = f'xtask/{1}'\n", "producer-path", "xtask"),
        ("a Rust file name", "x = 'segment.rs'\n", "producer-path", "segment.rs"),
        ("a MAOS crate name", "x = 'maos-audit'\n", "producer-path", "maos-audit"),
        ("an unlisted maos- name next to a listed one", "x = 'maos-ed25519-vectors/v1 maos-audit'\n", "producer-path", "maos-audit"),
        ("a path behind the origin prefix", "x = 'maos/tlog/v1/../../crates/x'\n", "producer-path", "crates"),
        ("a vector schema with another version", "x = 'maos-golden-vectors/v2'\n", "producer-path", "maos-golden-vectors"),
        ("return outside a function", "return 1\n", "verifier-unparsable", "return"),
    ];
    let mut failures = Vec::new();
    for (label, source, rule, needle) in cases {
        let verdict = Tree::new().run_with(source.as_bytes());
        if verdict.passed || !verdict.names(rule, needle) {
            failures.push(format!(
                "{label}: wanted {rule} naming `{needle}`, got passed={} with:\n{}",
                verdict.passed,
                verdict.describe()
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[rustfmt::skip]
fn a_finding_names_the_line_it_stands_on() {
    let source = format!("{CLEAN}\ndef later():\n    import socket\n");
    let line = source.lines().position(|l| l.contains("import socket")).unwrap() + 1;
    let verdict = Tree::new().run_with(source.as_bytes());
    assert!(
        verdict.names("import-outside-allow-list", &format!("{VERIFIER}:{line}")),
        "{}",
        verdict.describe()
    );
}

#[test]
#[rustfmt::skip]
fn a_missing_empty_or_unparsable_verifier_fails_closed() {
    let missing = Tree::bare();
    missing.put(GENERATOR, GENERATOR_SOURCE.as_bytes());
    let verdict = missing.run();
    assert!(!verdict.passed && verdict.names("verifier-missing", VERIFIER), "{}", verdict.describe());

    for (label, source, rule) in [
        ("zero bytes", &b""[..], "verifier-empty"),
        ("only whitespace", &b" \n\n\t\n"[..], "verifier-empty"),
        ("only a docstring", &b"\"\"\"nothing here\"\"\"\n"[..], "verifier-empty"),
        ("a syntax error", &b"def (:\n"[..], "verifier-unparsable"),
        ("a NUL byte", &b"x = 1\x00\n"[..], "verifier-unparsable"),
        ("syntax newer than 3.9", &b"match 1:\n    case 1:\n        pass\n"[..], "verifier-unparsable"),
        ("bytes that are not UTF-8", &b"x = '\xff\xfe'\n"[..], "verifier-unparsable"),
    ] {
        let verdict = Tree::new().run_with(source);
        assert!(
            !verdict.passed && verdict.names(rule, VERIFIER),
            "{label}: wanted {rule}\n{}",
            verdict.describe()
        );
    }
}

#[test]
#[rustfmt::skip]
fn a_verifier_that_is_a_link_or_a_directory_is_refused() {
    let linked = Tree::new();
    fs::write(linked.path().join("real.py"), CLEAN).unwrap();
    fs::remove_file(linked.path().join(VERIFIER)).unwrap();
    std::os::unix::fs::symlink(linked.path().join("real.py"), linked.path().join(VERIFIER)).unwrap();
    let verdict = linked.run();
    assert!(!verdict.passed && verdict.names("verifier-not-regular", VERIFIER), "{}", verdict.describe());
    assert!(verdict.names("symlink", VERIFIER), "{}", verdict.describe());

    let directory = Tree::new();
    fs::remove_file(directory.path().join(VERIFIER)).unwrap();
    fs::create_dir(directory.path().join(VERIFIER)).unwrap();
    let verdict = directory.run();
    assert!(!verdict.passed && verdict.names("verifier-not-regular", VERIFIER), "{}", verdict.describe());
}

#[test]
#[rustfmt::skip]
fn the_verifier_directory_holds_only_allowed_files_and_no_links() {
    let tree = Tree::new();
    tree.put("tools/verify-evidence/README.md", b"onboarding\n");
    tree.put("tools/verify-evidence/tests/run_fixture.py", b"import subprocess\nsubprocess.run(['true'])\n");
    tree.put("tools/verify-evidence/tests/test_verify.py", b"import unittest\nimport json\n");
    tree.put("tools/verify-evidence/tests/__init__.py", b"");
    tree.put("tools/verify-evidence/__pycache__/verify.cpython-39.pyc", b"\x00");
    let verdict = tree.run();
    assert!(verdict.passed, "the allowed files fail:\n{}", verdict.describe());

    tree.put("tools/verify-evidence/helper.py", b"x = 1\n");
    let verdict = tree.run();
    assert!(verdict.names("file-outside-allowed", "helper.py"), "{}", verdict.describe());
    fs::remove_file(tree.path().join("tools/verify-evidence/helper.py")).unwrap();

    tree.put("tools/verify-evidence/extra/data.json", b"{}");
    let verdict = tree.run();
    assert!(verdict.names("file-outside-allowed", "extra"), "{}", verdict.describe());
    fs::remove_dir_all(tree.path().join("tools/verify-evidence/extra")).unwrap();

    std::os::unix::fs::symlink(
        tree.path().join(GENERATOR),
        tree.path().join("tools/verify-evidence/tests/gen_link.py"),
    )
    .unwrap();
    let verdict = tree.run();
    assert!(verdict.names("symlink", "gen_link.py"), "{}", verdict.describe());
}

#[test]
#[rustfmt::skip]
fn other_python_files_in_the_directory_may_not_reach_the_producer_side() {
    for (label, source, rule, needle) in [
        ("the generator imported by the runner", "import generate\n", "producer-import", "generate"),
        ("a MAOS module imported by a test", "from maos_audit import x\n", "producer-import", "maos_audit"),
        ("the generator named by the runner", "path = 'generate.py'\n", "producer-path", "generate.py"),
        ("a Host path named by a test", "p = 'crates/maos-audit'\n", "producer-path", "crates"),
    ] {
        for file in ["tools/verify-evidence/tests/run_fixture.py", "tools/verify-evidence/tests/test_x.py"] {
            let tree = Tree::new();
            tree.put(file, source.as_bytes());
            let verdict = tree.run();
            assert!(
                !verdict.passed && verdict.names(rule, needle) && verdict.names(rule, file),
                "{label} in {file}:\n{}",
                verdict.describe()
            );
        }
    }
}

#[test]
#[rustfmt::skip]
fn the_runner_may_use_subprocess_but_the_verifier_may_not() {
    let tree = Tree::new();
    tree.put(
        "tools/verify-evidence/tests/run_fixture.py",
        b"import subprocess, sys, json, os, tempfile\nsubprocess.run([sys.executable, 'verify.py'])\n",
    );
    assert!(tree.run().passed);
    let verdict = tree.run_with(b"import subprocess\n");
    assert!(verdict.names("import-outside-allow-list", "subprocess"), "{}", verdict.describe());
}

#[test]
#[rustfmt::skip]
fn shared_source_with_the_generator_is_named_even_when_renamed() {
    // The whole generator function, identifiers renamed: no line equals the original, the syntax tree does.
    let renamed = GENERATOR_SOURCE
        .replace("typed_value", "encode")
        .replace("value", "v")
        .replace("parts", "acc")
        .replace("item", "it")
        .replace("digest", "d");
    let source = format!("{CLEAN}\n{}", renamed.replace("import hashlib\n", ""));
    let verdict = Tree::new().run_with(source.as_bytes());
    assert!(!verdict.passed && verdict.names("shared-source", "generate.py"), "{}", verdict.describe());

    // Eight code lines copied as they stand, in a verifier that otherwise differs.
    let copied: String = GENERATOR_SOURCE.lines().skip(4).take(10).collect::<Vec<_>>().join("\n");
    let source = format!("import hashlib\n\ndef pasted(value):\n    parts = []\n{copied}\n");
    let verdict = Tree::new().run_with(source.as_bytes());
    assert!(verdict.names("shared-source", "generate.py"), "{}", verdict.describe());
}

#[test]
#[rustfmt::skip]
fn an_independent_function_with_the_same_job_is_not_shared_source() {
    let source = format!(
        "{CLEAN}\ndef leaf(prefix, body):\n    return hashlib.sha256(b'\\x00' + prefix + body).digest()\n"
    );
    let verdict = Tree::new().run_with(source.as_bytes());
    assert!(verdict.passed, "{}", verdict.describe());
}

#[test]
#[rustfmt::skip]
fn a_missing_generator_fails_closed() {
    let tree = Tree::new();
    fs::remove_file(tree.path().join(GENERATOR)).unwrap();
    let verdict = tree.run();
    assert!(!verdict.passed && verdict.rules().contains(&"generator-missing"), "{}", verdict.describe());
}

#[test]
#[rustfmt::skip]
fn python_missing_from_the_path_fails_closed() {
    let tree = Tree::new();
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["check-verifier-independence", "--json"])
        .current_dir(tree.path())
        .env("PATH", tree.path().join("no-such-bin"))
        .output()
        .expect("xtask should run");
    assert!(!output.status.success(), "a gate that cannot run python3 must not pass");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("python-unavailable"), "stdout:\n{stdout}");
}

/// Every protocol identifier the contract freezes (and the two vector-file schemas) may appear in a string, alone or
/// inside a message; the gate must pass all of them.
#[test]
#[rustfmt::skip]
fn frozen_protocol_identifiers_are_allowed() {
    let source = r#"
IDS = [
    "maos/tlog/v1/", "maos/tlog/v1/00112233445566778899aabbccddeeff", "origin must be maos/tlog/v1/<32 lowercase hex>",
    "maos.evidence.v1", "maos.evidence-index.v1", "maos.evidence-bundle.v1", "maos.evidence-bundle.v2",
    "maos.evidence-verdict.v1", "maos.audit-segment.v1", "maos.audit-bundle.v1", "maos.verifier-trust.v1",
    "maos.tlog.payload.v1", "maos.key-id.v1", "maos.receipt.scrub.v1", "maos.receipt.resume.v1",
    "maos.receipt.expiry.v1", "maos.receipt.backfill.v1", "maos.receipt." + "scrub" + ".v1",
    "maos-ed25519-vectors/v1", "maos-golden-vectors/v1",
]
"#;
    let verdict = Tree::new().run_with(format!("{CLEAN}\n{source}").as_bytes());
    assert!(verdict.passed, "{}", verdict.describe());
}

#[test]
#[rustfmt::skip]
fn a_top_level_runner_is_outside_the_allowed_files() {
    let tree = Tree::new();
    tree.put("tools/verify-evidence/run_fixture.py", b"import subprocess\n");
    let verdict = tree.run();
    assert!(verdict.names("file-outside-allowed", "run_fixture.py"), "{}", verdict.describe());
}

#[test]
#[rustfmt::skip]
fn a_verifier_directory_that_is_a_link_is_refused() {
    let tree = Tree::new();
    fs::rename(tree.path().join("tools/verify-evidence"), tree.path().join("real-dir")).unwrap();
    std::os::unix::fs::symlink(tree.path().join("real-dir"), tree.path().join("tools/verify-evidence")).unwrap();
    let verdict = tree.run();
    assert!(!verdict.passed && verdict.names("symlink", "tools/verify-evidence"), "{}", verdict.describe());
}

#[test]
#[rustfmt::skip]
fn an_unlistable_verifier_directory_or_entry_is_reported() {
    use std::os::unix::fs::PermissionsExt;
    let tree = Tree::new();
    tree.put("tools/verify-evidence/tests/test_x.py", b"x = 1\n");
    let dir = tree.path().join("tools/verify-evidence/tests");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o000)).unwrap();
    let blocked = fs::read_dir(&dir).is_err(); // false when the tests run as root
    let verdict = tree.run();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    if blocked {
        assert!(!verdict.passed && verdict.names("analysis-failed", "tools/verify-evidence/tests"), "{}", verdict.describe());
    }
}

#[test]
#[rustfmt::skip]
fn every_fixture_version_needs_its_own_generator() {
    let tree = Tree::new();
    fs::create_dir_all(tree.path().join("crates/maos-eval/fixtures/evidence-core-v2")).unwrap();
    let verdict = tree.run();
    assert!(
        !verdict.passed && verdict.names("generator-missing", "evidence-core-v2/generate.py"),
        "{}",
        verdict.describe()
    );
    assert!(!verdict.names("generator-missing", "evidence-core-v1"), "{}", verdict.describe());
    tree.put("crates/maos-eval/fixtures/evidence-core-v2/generate.py", GENERATOR_SOURCE.as_bytes());
    assert!(tree.run().passed);
}

#[test]
#[rustfmt::skip]
fn a_verifier_sharing_a_generator_of_the_second_version_is_named() {
    let tree = Tree::new();
    let second = "def other(rows):\n    out = []\n    for row in rows:\n        if row is None:\n            out.append(0)\n        elif row > 9:\n            out.append(row - 9)\n        else:\n            out.append(row + 100)\n        out.append(len(out) * 31 + 7)\n    return out\n";
    tree.put("crates/maos-eval/fixtures/evidence-core-v2/generate.py", format!("import hashlib\n{second}").as_bytes());
    let verdict = tree.run_with(format!("{CLEAN}\n{second}").as_bytes());
    assert!(verdict.names("shared-source", "evidence-core-v2/generate.py"), "{}", verdict.describe());
}

/// The one test that reads this repository's verifier: the shipped file passes its own gate.
#[test]
#[rustfmt::skip]
fn the_real_tree_passes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let verdict = verdict_in(&root);
    assert!(verdict.passed, "{}", verdict.describe());
}
