//! Story 25-2 (AC2, NFR-Comp-6): every row of `docs/compliance/control-map.md` pairs an invariant or
//! gate with an evidence command that belongs to it.
//!
//! The test reads the checked-in Markdown, isolates the `## Controls` table and checks structure and
//! approved (gate, command) pairs. It never executes document-provided text and does not judge the
//! truth of any legal interpretation.

const HEADER: [&str; 6] = [
    "Subject",
    "Framework and locator",
    "Mechanism and bounded claim",
    "Invariant or gate",
    "Evidence command",
    "Operator-owned action",
];

const SUBJECTS: [&str; 5] = [
    "EU record-keeping",
    "EU human oversight",
    "ISO/IEC 42001",
    "NIST AI RMF",
    "AIUC-1",
];

const SEAL_CMD: &str = "cargo test -p maos-bin --features network --test airgap_posture_23_6 -- the_local_key_seal_round_trips_and_the_siem_file_receives_a_record --exact";
const AUTHZ_CMD: &str = "cargo test -p maos-bin --test operator_plane_24 -- ac2_only_the_permitted_triple_reaches_submit_and_a_denial_leaves_one_row_and_no_effect --exact";

/// Reviewed delivered witnesses: (gate, exact command).
const PAIRS: [(&str, &str); 2] = [("23.6-seal-siem", SEAL_CMD), ("24.1-door-authz", AUTHZ_CMD)];

const LABEL: &str = "mapped; primary text not verified locally";

fn cells(line: &str) -> Vec<String> {
    let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
    inner.split('|').map(|c| c.trim().to_string()).collect()
}

fn unquote(cell: &str) -> &str {
    cell.strip_prefix('`')
        .and_then(|c| c.strip_suffix('`'))
        .unwrap_or(cell)
}

fn check(doc: &str) -> Result<(), String> {
    let mut lines = doc.lines().skip_while(|l| l.trim() != "## Controls");
    lines.next().ok_or("missing `## Controls` section")?;
    let table: Vec<&str> = lines
        .skip_while(|l| !l.starts_with('|'))
        .take_while(|l| l.starts_with('|'))
        .collect();
    let [header, rule, rows @ ..] = table.as_slice() else {
        return Err("controls table has no header and rule".into());
    };
    if cells(header) != HEADER {
        return Err(format!("header mismatch: {:?}", cells(header)));
    }
    if cells(rule).len() != HEADER.len() || !cells(rule).iter().all(|c| c.starts_with("---")) {
        return Err("separator row malformed".into());
    }
    let mut seen: Vec<String> = Vec::new();
    for row in rows {
        let c = cells(row);
        let key = c.first().cloned().unwrap_or_default();
        if c.len() != HEADER.len() {
            return Err(format!(
                "row `{key}`: width {} != {}",
                c.len(),
                HEADER.len()
            ));
        }
        if let Some((i, _)) = c.iter().enumerate().find(|(_, f)| f.is_empty()) {
            return Err(format!("row `{key}`: blank field `{}`", HEADER[i]));
        }
        if seen.contains(&key) {
            return Err(format!("row `{key}`: duplicate"));
        }
        if !c[1].contains(LABEL) {
            return Err(format!("row `{key}`: locator lacks the `{LABEL}` label"));
        }
        let (gate, cmd) = (unquote(&c[3]), unquote(&c[4]));
        if !PAIRS.contains(&(gate, cmd)) {
            return Err(format!("row `{key}`: unapproved pair ({gate}, {cmd})"));
        }
        seen.push(key);
    }
    for s in SUBJECTS {
        if !seen.iter().any(|k| k == s) {
            return Err(format!("missing subject `{s}`"));
        }
    }
    if let Some(extra) = seen.iter().find(|k| !SUBJECTS.contains(&k.as_str())) {
        return Err(format!("row `{extra}`: unknown subject"));
    }
    Ok(())
}

#[test]
fn every_control_has_evidence() {
    let path = format!(
        "{}/../../docs/compliance/control-map.md",
        env!("CARGO_MANIFEST_DIR")
    );
    let doc = std::fs::read_to_string(&path).expect("read control map");
    check(&doc).expect("checked-in control map");

    let reject = |doc: String, needle: &str| {
        let err = check(&doc).expect_err(needle);
        assert!(err.contains(needle), "wanted `{needle}` in `{err}`");
    };
    let row = |l: &str| doc.lines().find(|x| x.starts_with(l)).unwrap().to_string();
    let oversight = row("| EU human oversight");
    let record = row("| EU record-keeping");

    // Unknown pair: a real gate with the other row's valid command.
    reject(
        doc.replace(&oversight, &oversight.replace(AUTHZ_CMD, SEAL_CMD)),
        "row `EU human oversight`: unapproved pair",
    );
    // Both strings nonempty but unknown.
    reject(
        doc.replace(&record, &record.replace("23.6-seal-siem", "made-up-gate")),
        "unapproved pair",
    );
    // Blank owner.
    let blank = oversight.replace(
        "Configure identity and policy, designate and train overseers, act on the evidence and check outcomes.",
        " ",
    );
    reject(
        doc.replace(&oversight, &blank),
        "blank field `Operator-owned action`",
    );
    // Duplicate row, missing subject, narrowed width, missing label, header only.
    reject(
        doc.replace(&oversight, &format!("{record}\n{oversight}")),
        "duplicate",
    );
    reject(
        doc.replace(&format!("{oversight}\n"), ""),
        "missing subject `EU human oversight`",
    );
    reject(
        doc.replace(&oversight, &oversight.replace("| `24.1-door-authz` ", "")),
        "width",
    );
    reject(
        doc.replace(&record, &record.replace(LABEL, "verified")),
        "label",
    );
    let header_only: String = doc
        .lines()
        .filter(|l| !l.starts_with("| ") || l.starts_with("| Subject"))
        .fold(String::new(), |a, l| a + l + "\n");
    reject(header_only, "missing subject");
}
