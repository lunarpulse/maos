//! Story 19-1 (AC1.4, D-19-1-03 A) — the deterministic `--epic` split.
//!
//! Decision E kept for dispatch: the epic file gives the section COUNT and
//! each section's text; no model and no cassette decides either. The split is
//! strict:
//!
//! * everything before the first level-3 heading is preamble (the epic's own
//!   `#` / `##` title and prose) and is never dispatched;
//! * from the first level-3 heading on, every heading of level 1–3 opens a
//!   section, and every such heading must be a `### Story` heading — a section
//!   headed otherwise is refused typed, never folded into its neighbour or
//!   dropped (the AC1 proven-red);
//! * `####`-and-deeper headings and fenced code blocks belong to the section
//!   they sit in;
//! * section k binds to the k-th host-bearing topology entry, so a section
//!   count that differs from the entry count is refused before any emit;
//! * Story 26.1 (D-26-1-01 A) — independence is declared, never inferred. A
//!   section whose heading line is followed IMMEDIATELY by the one line
//!   [`INDEPENDENT_MARKER`] is an independent root: it waits for no
//!   predecessor and receives no prior distillate. Every other section keeps
//!   the previous ordinal as its predecessor, whatever its host, principal or
//!   prompt. The marker is recognised only on that declaration line, outside
//!   fenced code, never from prose elsewhere in a section; it stays in the
//!   section text, so the Worker goal is still the section verbatim.
//!
//! ```text
//! ### Story 1: write the schema          (root: section 1 has no predecessor)
//! ### Story 2: write the parser          (waits for Story 1)
//! <!-- maos: independent -->
//! ### Story 3: write the docs            (root: runs beside Story 1)
//! ```
//! The marker line belongs UNDER its heading:
//!
//! ```text
//! ### Story 3: write the docs
//! <!-- maos: independent -->
//! Body of the section.
//! ```
//!
//! Heading recognition follows CommonMark ATX: a leading U+FEFF on the first
//! line is dropped (never part of any section's text), and a heading may be
//! indented 0–3 spaces — four or more (or a tab) is indented code, i.e. body
//! text. Story 26.1 round 2: headings and declarations come ONLY from top-level
//! blocks. An indented heading under an open list item or block quote, and every
//! line inside a fence, HTML block or comment that a container might own, is body
//! text; the declaration is recognised only at zero indent under a zero-indent
//! heading. Whatever is ambiguous fails closed: unmarked means sequential. Setext headings (a line underlined with `===` / `---`) are NOT
//! recognised: their text line is section body, so an epic must head every
//! section with an ATX `### Story` line.

/// The heading that opens one dispatchable section.
pub const STORY_HEADING: &str = "### Story";

/// Story 26.1 (D-26-1-01 A) — the one literal line, directly under a section's
/// heading, that declares the section an independent root.
pub const INDEPENDENT_MARKER: &str = "<!-- maos: independent -->";

/// One `### Story` section of an epic, in file order. Section k (`ordinal`)
/// is dispatched to the k-th host-bearing topology entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpicSection {
    /// 1-based position in file order.
    pub ordinal: usize,
    /// 1-based line number of the section's `### Story` heading.
    pub line: usize,
    /// The heading text after the `### ` marker, trimmed (e.g. `Story 1: …`).
    pub heading: String,
    /// Declared an independent root by [`INDEPENDENT_MARKER`] directly under
    /// its heading. Never inferred.
    pub independent: bool,
    /// The section verbatim — its heading line through the line before the
    /// next section (or end of file), trailing whitespace trimmed. This is the
    /// Worker goal, byte for byte.
    pub text: String,
}

/// A typed refusal of an epic file. Every variant is raised before any
/// `task.assign` is built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EpicSplitError {
    /// The file has no level-3 heading at all: nothing to dispatch.
    NoStorySections,
    /// Section `section` (1-based, at `line`) is headed `heading`, which is
    /// not a `### Story` heading. `story_sections` counts the `### Story`
    /// headings the file does carry; `entries` is the host-bearing entry count.
    NotAStoryHeading {
        section: usize,
        line: usize,
        heading: String,
        story_sections: usize,
        entries: usize,
    },
    /// D-19-1-03 A — strict 1:1 in file order: the section count must equal
    /// the host-bearing entry count.
    CountMismatch { sections: usize, entries: usize },
}

impl EpicSection {
    /// The 1-based ordinal whose committed distillate this section needs: the
    /// previous ordinal unless it is section 1 or a declared independent root.
    #[must_use]
    pub fn predecessor(&self) -> Option<usize> {
        (!self.independent && self.ordinal > 1).then(|| self.ordinal - 1)
    }
}

impl std::fmt::Display for EpicSplitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoStorySections => {
                write!(
                    f,
                    "the epic has no `{STORY_HEADING}` section: nothing to dispatch"
                )
            }
            Self::NotAStoryHeading {
                section,
                line,
                heading,
                story_sections,
                entries,
            } => write!(
                f,
                "epic section {section} (line {line}) is headed `{heading}`, not \
                 `{STORY_HEADING}`: the epic splits into {story_sections} `{STORY_HEADING}` \
                 sections vs {entries} host-bearing entries"
            ),
            Self::CountMismatch { sections, entries } => write!(
                f,
                "the epic splits into {sections} `{STORY_HEADING}` sections vs {entries} \
                 host-bearing entries (one section per entry, in file order)"
            ),
        }
    }
}

impl std::error::Error for EpicSplitError {}

/// The closing markers of the HTML block `text` opens (CommonMark types 1-5), an empty slice for
/// a block that ends at a blank line (types 6-7), or `None` when `text` opens no HTML block.
fn html_block_start(text: &str) -> Option<&'static [&'static str]> {
    const RAW: &[&str] = &["</pre>", "</script>", "</style>", "</textarea>"];
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("<!--") {
        return Some(&["-->"]);
    }
    if lower.starts_with("<?") {
        return Some(&["?>"]);
    }
    if lower.starts_with("<![cdata[") {
        return Some(&["]]>"]);
    }
    let rest = lower.strip_prefix('<')?;
    if rest.starts_with('!') && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
        return Some(&[">"]);
    }
    if !rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
        return None;
    }
    for name in ["pre", "script", "style", "textarea"] {
        if let Some(after) = rest.strip_prefix(name) {
            if after.is_empty() || after.starts_with([' ', '\t', '>']) {
                return Some(RAW);
            }
        }
    }
    Some(&[])
}

fn html_block_ends(ends: &[&str], line: &str, blank: bool) -> bool {
    if ends.is_empty() {
        return blank;
    }
    let lower = line.to_ascii_lowercase();
    ends.iter().any(|end| lower.contains(end))
}

/// Split `markdown` into its ordered `### Story` sections and bind them 1:1
/// to `host_entries` host-bearing topology entries (D-19-1-03 A). Pure and
/// deterministic: the same bytes always yield the same sections or the same
/// refusal.
pub fn split_epic(markdown: &str, host_entries: usize) -> Result<Vec<EpicSection>, EpicSplitError> {
    let markdown = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);
    // (byte offset, 1-based line, unindented heading line) of every
    // section-opening heading from the first level-3 heading on.
    let mut openers: Vec<(usize, usize, &str, bool)> = Vec::new();
    // Story 26.1 round 2 — a heading or declaration is recognised only from a top-level Markdown
    // block. Anything a container (list item, block quote) or a raw block (fence, HTML block or
    // comment) could own is example text, and an ambiguous container reading fails closed:
    // a fence the line could belong to a container is opaque until its closing fence (never
    // reopened by inferred indentation), an indented heading under an open list/quote is body
    // text, and only a ZERO-indent line directly under a ZERO-indent heading declares.
    //
    // Open fence: marker, run length and whether it is a plain zero-indent top-level fence.
    let mut fence: Option<(u8, usize, bool)> = None;
    // Open HTML block: the closing markers that end it (CommonMark types 1-5), or an empty slice
    // for a block that ends at a blank line (types 6-7).
    let mut html: Option<&'static [&'static str]> = None;
    // A list item or block quote may still own the following indented lines.
    let mut container = false;
    let mut prev_blank = false;
    // The 1-based line a declaration must sit on (directly under a zero-indent heading).
    let mut declarable: Option<usize> = None;
    let mut offset = 0;
    for (index, raw) in markdown.split_inclusive('\n').enumerate() {
        let start = offset;
        offset += raw.len();
        let line = raw.trim_end_matches(['\n', '\r']);
        let indent = line.len() - line.trim_start_matches(' ').len();
        let blank = line.trim().is_empty();
        if let Some((open, len, top)) = fence {
            let inner = if top {
                line
            } else {
                line.trim_start_matches([' ', '>'])
            };
            if let Some((marker, run)) = fence_run(inner) {
                if open == marker && run >= len && is_closing(inner, run) {
                    fence = None;
                }
            }
            continue;
        }
        if let Some(ends) = html {
            if html_block_ends(ends, line, blank) {
                html = None;
            }
            continue;
        }
        if blank {
            prev_blank = true;
            continue;
        }
        let was_blank = std::mem::replace(&mut prev_blank, false);
        let zero = indent == 0;
        let unindented = unindent(line);
        let quote = unindented.is_some_and(|l| l.starts_with('>'));
        let item = list_item_width(line).is_some();
        let heading = unindented.and_then(atx_level);
        let top_fence = zero && fence_run(line).is_some();
        if zero && (heading.is_some() || top_fence || (!quote && !item && was_blank)) {
            container = false;
        }
        if quote || item {
            container = true;
        }
        if let Some((marker, run)) = fence_run(line) {
            fence = Some((marker, run, zero));
            continue;
        }
        if quote || item {
            if let Some((marker, run)) = container_fence(line) {
                fence = Some((marker, run, false));
            }
            continue;
        }
        let Some(text) = unindented else { continue };
        let recognised = zero || !container;
        match heading {
            Some(3) if recognised => openers.push((start, index + 1, text, false)),
            Some(1 | 2) if recognised && !openers.is_empty() => {
                openers.push((start, index + 1, text, false));
            }
            _ => {
                if declarable == Some(index + 1) && zero && line.trim_end() == INDEPENDENT_MARKER {
                    if let Some(opener) = openers.last_mut() {
                        opener.3 = true;
                    }
                    declarable = None;
                    continue;
                }
                if heading.is_none() {
                    if let Some(ends) = html_block_start(text) {
                        if ends.is_empty() || !html_block_ends(ends, text, false) {
                            html = Some(ends);
                        }
                    }
                }
                continue;
            }
        }
        declarable = zero.then_some(index + 2);
    }
    if openers.is_empty() {
        return Err(EpicSplitError::NoStorySections);
    }
    let story_sections = openers
        .iter()
        .filter(|(_, _, line, _)| is_story_heading(line))
        .count();
    if let Some((section, (_, line, heading, _))) = openers
        .iter()
        .enumerate()
        .find(|(_, (_, _, line, _))| !is_story_heading(line))
    {
        return Err(EpicSplitError::NotAStoryHeading {
            section: section + 1,
            line: *line,
            heading: heading.trim_end().to_string(),
            story_sections,
            entries: host_entries,
        });
    }
    if openers.len() != host_entries {
        return Err(EpicSplitError::CountMismatch {
            sections: openers.len(),
            entries: host_entries,
        });
    }
    let ends = openers
        .iter()
        .skip(1)
        .map(|(start, ..)| *start)
        .chain(std::iter::once(markdown.len()));
    Ok(openers
        .iter()
        .zip(ends)
        .enumerate()
        .map(
            |(index, ((start, line, heading, independent), end))| EpicSection {
                ordinal: index + 1,
                line: *line,
                heading: heading[4..].trim().to_string(),
                independent: *independent,
                text: markdown[*start..end].trim_end().to_string(),
            },
        )
        .collect())
}

/// `line` without its 0–3 spaces of indent; `None` at four or more (indented
/// code, never a heading or a fence).
fn unindent(line: &str) -> Option<&str> {
    let trimmed = line.trim_start_matches(' ');
    (line.len() - trimmed.len() <= 3).then_some(trimmed)
}

/// The ATX heading level (1–6) of an unindented `line`, if it is one.
fn atx_level(line: &str) -> Option<usize> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    let rest = &line[level..];
    ((1..=6).contains(&level) && (rest.is_empty() || rest.starts_with([' ', '\t'])))
        .then_some(level)
}

/// An unindented `### Story`, then end of line, whitespace or `:`
/// (`### Stories` is not one).
fn is_story_heading(line: &str) -> bool {
    line.strip_prefix(STORY_HEADING)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t', ':']))
}

/// A fence line (```` ``` ```` or `~~~`, up to three spaces of indent): its
/// marker byte and run length.
fn fence_run(line: &str) -> Option<(u8, usize)> {
    let trimmed = unindent(line)?;
    let marker = *trimmed.as_bytes().first()?;
    if marker != b'`' && marker != b'~' {
        return None;
    }
    let run = trimmed.bytes().take_while(|b| *b == marker).count();
    (run >= 3).then_some((marker, run))
}

/// The fence a block-quote or list-item line opens in its own content (`> ~~~`, `- ```md`),
/// peeling any nesting of both.
fn container_fence(mut line: &str) -> Option<(u8, usize)> {
    loop {
        let trimmed = line.trim_start_matches(' ');
        if let Some(rest) = trimmed.strip_prefix('>') {
            line = rest;
        } else if let Some(width) = list_item_width(line) {
            line = line.get(width..).unwrap_or("");
        } else {
            return fence_run(line);
        }
    }
}

/// The content offset of a Markdown list item opened by `line` (bullet or
/// ordered marker after 0-3 spaces, then a space), else `None`. A thematic
/// break (`- - -`) is not an item.
fn list_item_width(line: &str) -> Option<usize> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let bytes = rest.as_bytes();
    let marker = match bytes.first()? {
        b'-' | b'*' | b'+' => 1,
        b'0'..=b'9' => {
            let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            if digits > 9 || !matches!(bytes.get(digits), Some(b'.' | b')')) {
                return None;
            }
            digits + 1
        }
        _ => return None,
    };
    let after = &rest[marker..];
    if !after.is_empty() && !after.starts_with([' ', '\t']) {
        return None;
    }
    let stripped: String = rest.chars().filter(|c| !c.is_whitespace()).collect();
    if stripped.len() >= 3
        && stripped
            .chars()
            .all(|c| c == stripped.chars().next().unwrap_or(' '))
        && matches!(&stripped[..1], "-" | "*")
    {
        return None;
    }
    let spaces = after.len() - after.trim_start_matches(' ').len();
    let gap = if after.trim().is_empty() || spaces > 4 {
        1
    } else {
        spaces.max(1)
    };
    Some(indent + marker + gap)
}

/// A closing fence carries nothing after its marker run but whitespace.
fn is_closing(line: &str, run: usize) -> bool {
    line.trim_start_matches(' ')[run..].trim().is_empty()
}
