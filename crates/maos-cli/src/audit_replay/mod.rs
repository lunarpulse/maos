// maos-control: replay_verification

//! Story 36.6 — `maosctl audit replay` says which rows were verified (contract `replay`, C-7,
//! AD-32).
//!
//! On a current-format evidence bundle replay checks the index signature, the inventory digests,
//! the note and the head root recomputed from the shipped rows first ([`gate`], [`rows`]), then
//! each entry against its row, and replays an entry only after that entry verified
//! ([`binding`]). A failed entry stops replay before it with a typed code and exit 1. Entries past
//! the head are `unverified_tail` and refused (exit 4) unless `--accept-tail` (exit 6). A schema
//! v1 bundle is refused as legacy (exit 3) unless `--accept-legacy` (exit 5). A current-format
//! bundle that lacks evidence for an entry is rejected before any entry, whatever the flags
//! (exit 1): missing evidence is never a tail.
//!
//! The trace shape (`maos.trace-shape.v1`, ADR-028) is the one `maos_audit::replay` always built,
//! and for entries that verify it is byte-identical to what the command printed before this story.
//! The labels go on stderr, one line per entry with its row index.
//!
//! Replay shares the tree, leaf and signature code with the Host and is not the audit: only the
//! standalone verifier (`tools/verify-evidence/verify.py`) is independent.

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use maos_audit::AuditEntry;

mod binding;
mod container;
mod gate;
mod input;
mod limits;
mod receipts;
mod rows;
#[cfg(test)]
mod tests;

use binding::{bind, locate, Place};
use container::Container;
use input::{Input, Loaded};
pub use limits::Limits;
use receipts::Receipts;
pub use rows::{PayloadState, RowReport, RowVerdict};

/// The typed codes of a stopped replay (`replay.missing_evidence`, `replay.failed_check`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    /// A signature does not verify, a digest differs from the signed inventory, the head does not
    /// meet the signature policy, or a scrub of a row is not signed.
    EvidenceSignatureFailed,
    /// A row does not check against the signed head, or the shipped rows do not rebuild its root.
    EvidenceRootMismatch,
    /// The entry differs from its row in a bound column.
    EvidenceEntryMismatch,
    /// An entry has no row in the bundle.
    EvidenceRowMissing,
    /// `checkpoint.note` is absent or unreadable.
    EvidenceCheckpointMissing,
    /// The index or its signature is absent or unreadable, or a member the index promises is.
    EvidenceIndexUnreadable,
    /// The entry list names a row twice.
    EvidenceEntryDuplicate,
    /// The entry list is not in row order.
    EvidenceEntryOrder,
}

impl Code {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EvidenceSignatureFailed => "evidence_signature_failed",
            Self::EvidenceRootMismatch => "evidence_root_mismatch",
            Self::EvidenceEntryMismatch => "evidence_entry_mismatch",
            Self::EvidenceRowMissing => "evidence_row_missing",
            Self::EvidenceCheckpointMissing => "evidence_checkpoint_missing",
            Self::EvidenceIndexUnreadable => "evidence_index_unreadable",
            Self::EvidenceEntryDuplicate => "evidence_entry_duplicate",
            Self::EvidenceEntryOrder => "evidence_entry_order",
        }
    }
}

/// A typed failure of replay: exit 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub code: Code,
    pub detail: String,
}

impl Failure {
    pub(crate) fn new(code: Code, detail: String) -> Self {
        Self { code, detail }
    }
}

/// Why replay ended before its end: the exit status and the message without the command's
/// prefix. A typed failure (exit 1) carries its code in the message; an input that cannot be read
/// or run (exit 2) does not.
#[derive(Debug)]
pub(crate) struct Early {
    pub exit: u8,
    pub message: String,
}

impl Early {
    pub(crate) fn new(exit: u8, message: impl Into<String>) -> Self {
        Self {
            exit,
            message: message.into(),
        }
    }

    pub(crate) fn coded(code: Code, detail: String) -> Self {
        Self::new(1, format!("{}: {detail}", code.as_str()))
    }
}

/// What to replay and how strictly.
#[derive(Debug, Clone)]
pub struct Options {
    /// A schema v1 audit bundle file, a trajectory file, or an evidence bundle (directory, tar,
    /// tar.gz).
    pub bundle: PathBuf,
    /// The auditor's `maos.verifier-trust.v1` file; required for an evidence bundle.
    pub trust: Option<PathBuf>,
    /// Replay entries beyond the head (`unverified_tail`); the exit is 6.
    pub accept_tail: bool,
    /// Replay the entries of a schema v1 bundle; the exit is 5.
    pub accept_legacy: bool,
    /// The input limits; a bundle over one is not read (`input_limit`, exit 2).
    pub limits: Limits,
}

/// How a replay ended.
#[derive(Debug, Default)]
pub struct Outcome {
    /// 0 all entries verified and replayed; 1 a typed failure; 2 cannot read or run; 3 legacy
    /// refused; 4 tail refused; 5 legacy accepted; 6 tail accepted.
    pub exit: u8,
    /// The trace-shape document as pretty JSON, present when the replay ran to its end (exit 0,
    /// 5 or 6).
    pub trace: Option<Vec<u8>>,
    /// Frames in the trace shape and the length of the canonical bytes of the shape.
    pub frames: usize,
    pub canonical_len: usize,
    /// The stderr lines, in order.
    pub labels: Vec<String>,
    /// How many entries were replayed (each after it verified).
    pub replayed: usize,
}

const PREFIX: &str = "maosctl: audit replay";

impl Outcome {
    fn line(&mut self, text: impl std::fmt::Display) {
        self.labels.push(format!("{PREFIX} — {text}"));
    }
}

fn entry_line(number: usize, index: Option<u64>, frame: &str, text: &str) -> String {
    match index {
        Some(index) => format!("entry {number} (row {index}, frame {frame}): {text}"),
        None => format!("entry {number} (frame {frame}): {text}"),
    }
}

/// Replay `options.bundle`. `on_replay` is called for each entry at the moment it is replayed,
/// with the words that say how it verified, and never for an entry that did not verify.
pub fn replay(options: &Options, on_replay: &mut dyn FnMut(&AuditEntry, &str)) -> Outcome {
    let mut out = Outcome::default();
    match run(options, on_replay, &mut out) {
        Ok(exit) => out.exit = exit,
        Err(early) => {
            out.line(&early.message);
            out.exit = early.exit;
            out.trace = None;
        }
    }
    out
}

fn run(
    options: &Options,
    on_replay: &mut dyn FnMut(&AuditEntry, &str),
    out: &mut Outcome,
) -> Result<u8, Early> {
    let input = input::detect(&options.bundle, options.limits)?;
    if !matches!(input, Input::Evidence(_)) && (options.trust.is_some() || options.accept_tail) {
        return Err(Early::new(
            2,
            "--trust and --accept-tail apply to an evidence bundle (a directory, tar or tar.gz) \
             only: a JSON file has no signed head to check or to be beyond",
        ));
    }
    match input {
        Input::Plain(loaded) => {
            let entries = loaded.entries;
            out.line(
                "trajectory bundle: nothing in it is verified; its entries are replayed as they \
                 always were",
            );
            for entry in &entries {
                on_replay(entry, "trajectory bundle: replayed, not verified");
            }
            out.replayed = entries.len();
            trace(out, &entries, &loaded.canonical)?;
            Ok(0)
        }
        Input::Legacy(loaded) => legacy(options, loaded, on_replay, out),
        Input::Evidence(container) => evidence(options, &container, on_replay, out),
    }
}

/// E36-REQ-82, -132: a schema v1 bundle has no checkpoint marker, so every entry is legacy.
fn legacy(
    options: &Options,
    loaded: Loaded,
    on_replay: &mut dyn FnMut(&AuditEntry, &str),
    out: &mut Outcome,
) -> Result<u8, Early> {
    let Loaded { entries, canonical } = loaded;
    for (n, entry) in entries.iter().enumerate() {
        let frame = entry.frame_id_hex.as_str();
        if options.accept_legacy {
            let words = "legacy (a JSON bundle has no checkpoint marker; replayed under \
                         --accept-legacy)";
            out.line(entry_line(n + 1, None, frame, words));
            on_replay(entry, words);
        } else {
            out.line(entry_line(
                n + 1,
                None,
                frame,
                "legacy (a JSON bundle has no checkpoint marker, so nothing in it is \
                 verified; refused, pass --accept-legacy to replay it)",
            ));
        }
    }
    if !options.accept_legacy {
        return Ok(3);
    }
    out.replayed = entries.len();
    trace(out, &entries, &canonical)?;
    Ok(5)
}

/// The head first, then each entry against its row, then its replay.
fn evidence(
    options: &Options,
    container: &Container,
    on_replay: &mut dyn FnMut(&AuditEntry, &str),
    out: &mut Outcome,
) -> Result<u8, Early> {
    let Some(trust_path) = options.trust.as_deref() else {
        return Err(Early::new(
            2,
            "an evidence bundle's signatures are checked under a pinned trust file: pass \
             --trust <trust.json>. No signature was checked and no entry was replayed",
        ));
    };
    let prepared = prepare(container, &options.bundle, trust_path, &options.limits)?;
    let bytes = container.read("audit-bundle.v1.json")?.ok_or_else(|| {
        Early::new(
            2,
            "the bundle carries no audit-bundle.v1.json: there is nothing to replay",
        )
    })?;
    let loaded = input::load(input::parse(&bytes, &options.limits)?)?;
    let wanted: HashSet<&str> = loaded
        .entries
        .iter()
        .map(|entry| entry.frame_id_hex.as_str())
        .collect();
    let (checked, scan) = scan_checked(
        container,
        &prepared,
        &|frame| wanted.contains(frame),
        &mut |_| {},
    )?;
    let (located, omitted) = locate(&loaded.entries, &scan)
        .map_err(|f| Early::new(1, format!("{}: {}", f.code.as_str(), f.detail)))?;
    for note in omitted {
        out.line(note);
    }

    let mut replayed: Vec<AuditEntry> = Vec::with_capacity(located.len());
    let mut tail_accepted = false;
    for (n, item) in located.iter().enumerate() {
        let number = n + 1;
        let frame = item.entry.frame_id_hex.as_str();
        let words = match item.place {
            Place::Tail => {
                let what = format!(
                    "unverified_tail (row {} is at or beyond the head size {}, under no signature)",
                    item.index, checked.head_size
                );
                if !options.accept_tail {
                    out.line(entry_line(
                        number,
                        Some(item.index),
                        frame,
                        &format!("{what}; refused, pass --accept-tail to replay it"),
                    ));
                    out.line(format!(
                        "replay stopped before entry {number}; {} entries were replayed",
                        replayed.len()
                    ));
                    return Ok(4);
                }
                tail_accepted = true;
                format!("{what}; replayed under --accept-tail")
            }
            Place::Row(fact) => match bind(item.entry, fact) {
                Ok(label) => label.text(),
                Err(failure) => {
                    out.line(entry_line(
                        number,
                        Some(item.index),
                        frame,
                        &format!("{}: {}", failure.code.as_str(), failure.detail),
                    ));
                    out.line(format!(
                        "replay stopped before entry {number}; {} entries were replayed",
                        replayed.len()
                    ));
                    return Ok(1);
                }
            },
        };
        out.line(entry_line(number, Some(item.index), frame, &words));
        on_replay(item.entry, &words);
        replayed.push(item.entry.clone());
        out.replayed = replayed.len();
    }
    trace(out, &replayed, &loaded.canonical)?;
    Ok(if tail_accepted { 6 } else { 0 })
}

/// The trust file is read by the shared loader; its JSON is bounded here first.
fn check_trust_limits(path: &Path, limits: &Limits) -> Result<(), Early> {
    if let Ok(bytes) = std::fs::read(path) {
        limits.check_json(&bytes, "the trust file")?;
    }
    Ok(())
}

/// Build the trace shape of the replayed entries (ADR-028, unchanged).
fn trace(out: &mut Outcome, entries: &[AuditEntry], canonical: &[u8]) -> Result<(), Early> {
    let shape =
        maos_audit::replay::replay(entries, canonical).map_err(|e| Early::new(1, e.to_string()))?;
    let canonical_bytes = maos_audit::replay::runner::replay_to_canonical_bytes(&shape)
        .map_err(|e| Early::new(1, e.to_string()))?;
    let pretty = serde_json::to_string_pretty(&shape)
        .map_err(|e| Early::new(1, format!("serialization error: {e}")))?;
    out.frames = shape.frame_count;
    out.canonical_len = canonical_bytes.len();
    out.trace = Some(pretty.into_bytes());
    Ok(())
}

/// The verdict on every row record of an evidence bundle, in file order, as the replay check
/// judges them (no entries are involved). The golden-fixture test compares these with
/// `verify.py --rows`.
///
/// # Errors
/// The text of the failure that stops replay before any row: the trust file, the head, the rows.
pub fn row_verdicts(bundle: &Path, trust: &Path, limits: Limits) -> Result<Vec<RowReport>, String> {
    let describe = |early: Early| early.message;
    let container = Container::open(bundle, limits).map_err(describe)?;
    let prepared = prepare(&container, bundle, trust, &limits).map_err(describe)?;
    let mut reports = Vec::new();
    scan_checked(&container, &prepared, &|_| false, &mut |report| {
        reports.push(*report);
    })
    .map_err(describe)?;
    Ok(reports)
}

/// The trust file, the head and the receipts of a bundle: everything checked before a row is read.
struct Prepared {
    trust: maos_audit::trust_file::TrustFile,
    checked: gate::Checked,
    receipts: Receipts,
}

fn prepare(
    container: &Container,
    bundle: &Path,
    trust_path: &Path,
    limits: &Limits,
) -> Result<Prepared, Early> {
    check_trust_limits(trust_path, limits)?;
    let trust = crate::subcommands::load_trust(
        Some(&trust_path.to_path_buf()),
        bundle.is_dir().then_some(bundle),
    )
    .map_err(|why| Early::new(2, why))?
    .ok_or_else(|| Early::new(2, "the trust file was not loaded"))?;
    let checked = gate::check(container, &trust)?;
    let receipts = Receipts::load(
        container,
        &checked.log_id,
        &trust.keys,
        &trust.accept_algorithms,
        &receipts::HeadRef {
            size: checked.head_size,
            root: checked.head_root,
            boundary: checked.boundary,
        },
    )?;
    Ok(Prepared {
        trust,
        checked,
        receipts,
    })
}

/// Scan the rows and refuse a bundle whose root does not reproduce or that the verifier would
/// reject for anything beyond a single row.
fn scan_checked<'a>(
    container: &Container,
    prepared: &'a Prepared,
    retain: &dyn Fn(&str) -> bool,
    observe: &mut dyn FnMut(&RowReport),
) -> Result<(&'a gate::Checked, rows::Scan), Early> {
    let checked = &prepared.checked;
    let ctx = rows::Context {
        head_size: checked.head_size,
        head_root: checked.head_root,
        boundary: checked.boundary,
        receipts: &prepared.receipts,
        trust: &prepared.trust,
    };
    let scan = rows::scan(container, &ctx, retain, observe)?;
    if !scan.root_ok {
        return Err(Early::coded(
            Code::EvidenceRootMismatch,
            "the rows the bundle ships do not rebuild the head root the signature covers".into(),
        ));
    }
    if let Some((code, why)) = scan.rejected.first() {
        return Err(Early::coded(*code, why.clone()));
    }
    Ok((checked, scan))
}

/// The command: replay, print the labels on stderr, write the trace shape to `output` or stdout.
pub fn command(options: &Options, output: Option<&Path>) -> ExitCode {
    let outcome = replay(options, &mut |_, _| {});
    for line in &outcome.labels {
        eprintln!("{line}");
    }
    let Some(trace) = &outcome.trace else {
        return ExitCode::from(outcome.exit);
    };
    match output {
        Some(path) => {
            if let Some(parent) = path.parent() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    eprintln!("{PREFIX} — cannot create output dir: {e}");
                    return ExitCode::from(2);
                }
            }
            if let Err(e) = std::fs::write(path, trace) {
                eprintln!("{PREFIX} — write error: {e}");
                return ExitCode::from(2);
            }
            eprintln!(
                "maosctl: trace-shape written to {} ({} frames, {} canonical bytes)",
                path.display(),
                outcome.frames,
                outcome.canonical_len,
            );
        }
        None => {
            if let Err(e) = std::io::stdout().lock().write_all(trace) {
                eprintln!("{PREFIX} — write error: {e}");
                return ExitCode::from(2);
            }
        }
    }
    ExitCode::from(outcome.exit)
}
