//! Filesystem skill discovery.
//!
//! Scans the conventional `[skills.search_path]` roots (architecture §5:69-70 —
//! `~/.maos/skills/`, `_bmad/skills/`, `/usr/share/maos/skills/`) for `*.md`
//! skill files, parses each, and returns the discovered skills + their initial
//! `Pending` admission state. A malformed skill file is SKIPPED (discovery does
//! NOT abort on one bad file) with a `tracing::warn!` AND recorded in the
//! observable `skipped` companion.

use std::path::{Path, PathBuf};

use crate::admission::SkillAdmissionState;
use crate::errors::ESkillSchema;
use crate::schema::{parse_skill, Skill};

/// A skill discovered on the filesystem, with its source path and initial
/// admission state (always `Pending` — discovery never auto-admits).
#[derive(Debug, Clone)]
pub struct DiscoveredSkill {
    /// The parsed, validated skill.
    pub skill: Skill,
    /// The `*.md` file it was parsed from.
    pub source_path: PathBuf,
    /// Initial admission state — always `Pending` (FR39).
    pub state: SkillAdmissionState,
}

/// The full outcome of a discovery pass: the discovered skills + the observable
/// list of files skipped (with the `ESkillSchema` reason they were skipped).
#[derive(Debug, Default)]
pub struct DiscoveryOutcome {
    /// Successfully parsed + validated skills.
    pub discovered: Vec<DiscoveredSkill>,
    /// Files skipped because they failed to parse/validate, with the reason.
    pub skipped: Vec<(PathBuf, ESkillSchema)>,
}

/// The conventional skill search-path roots (architecture §5:69-70). The kernel
/// passes these from config defaults; `~` is expanded to `$HOME`.
pub fn default_search_path() -> Vec<PathBuf> {
    [
        "~/.maos/skills/",
        "_bmad/skills/",
        "/usr/share/maos/skills/",
    ]
    .iter()
    .map(|r| expand_tilde(r))
    .collect()
}

/// Expand a leading `~` to `$HOME` (no-op if `$HOME` is unset or no leading `~`).
pub fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return Path::new(&home).join(rest);
        }
    } else if path == "~" {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home);
        }
    }
    PathBuf::from(path)
}

/// Discover skills under `roots`, returning only the successfully-parsed skills.
/// Malformed files are skipped with a `tracing::warn!` (use
/// [`discover_skills_detailed`] to also collect the skip reasons).
pub fn discover_skills(roots: &[PathBuf]) -> Vec<DiscoveredSkill> {
    discover_skills_detailed(roots).discovered
}

/// Discover skills under `roots`, returning both the discovered skills AND the
/// observable list of skipped files with their `ESkillSchema` reasons.
///
/// **Directory-aware scan (v1.5):** if a top-level entry is a directory
/// containing a `SKILL.md` file, the directory is treated as a skill bundle
/// and the `SKILL.md` is parsed. This supports the Anthropic Skills format
/// (`dir/SKILL.md` with YAML frontmatter) via the `anthropic_adapter`.
/// Flat `*.md` files continue to be parsed as `maos.skill.v1` (TOML frontmatter).
pub fn discover_skills_detailed(roots: &[PathBuf]) -> DiscoveryOutcome {
    scan(roots, true).0
}

/// A read failure during discovery (as opposed to a malformed file, which is skipped by design).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoveryFault {
    /// A search root exists but could not be listed (an ABSENT root is not a fault).
    UnreadableRoot,
    /// A directory entry could not be read.
    UnreadableEntry,
    /// A skill file could not be read.
    UnreadableFile,
}

/// The quiet projection of one discovery pass: no logging (a path or a parser excerpt never
/// leaves this function), malformed files only COUNTED, read failures reported as codes.
#[derive(Debug, Default)]
pub struct QuietDiscovery {
    pub discovered: Vec<DiscoveredSkill>,
    /// Files skipped because they were malformed (never a failure of the pass).
    pub malformed: usize,
    /// Every read failure; non-empty means the pass is NOT a faithful listing.
    pub faults: Vec<DiscoveryFault>,
}

/// [`discover_skills_detailed`] for a status read: same candidates and parsing, but silent and
/// with read failures surfaced instead of discarded.
pub fn discover_skills_quiet(roots: &[PathBuf]) -> QuietDiscovery {
    let (outcome, faults) = scan(roots, false);
    QuietDiscovery {
        discovered: outcome.discovered,
        malformed: outcome.skipped.len()
            - faults
                .iter()
                .filter(|f| **f == DiscoveryFault::UnreadableFile)
                .count(),
        faults,
    }
}

fn scan(roots: &[PathBuf], log: bool) -> (DiscoveryOutcome, Vec<DiscoveryFault>) {
    let mut outcome = DiscoveryOutcome::default();
    let mut faults: Vec<DiscoveryFault> = Vec::new();

    // Collect candidate `*.md` paths deterministically (sorted) across all roots.
    let mut dir_bundles: Vec<PathBuf> = Vec::new();
    let mut candidates: Vec<PathBuf> = Vec::new();
    for root in roots {
        let entries = match std::fs::read_dir(root) {
            Ok(entries) => entries,
            Err(e) => {
                // Missing root is not an error — operators need not create all three.
                if e.kind() != std::io::ErrorKind::NotFound {
                    faults.push(DiscoveryFault::UnreadableRoot);
                }
                continue;
            }
        };
        for entry in entries {
            let Ok(entry) = entry else {
                faults.push(DiscoveryFault::UnreadableEntry);
                continue;
            };
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("md") && path.is_file() {
                candidates.push(path);
            } else if path.is_dir() {
                // v1.5: directory-aware discovery — look for SKILL.md inside.
                let skill_md = path.join("SKILL.md");
                if skill_md.is_file() {
                    dir_bundles.push(skill_md);
                }
            }
        }
    }
    candidates.sort();
    dir_bundles.sort();

    // Process directory bundles — try Anthropic adapter (YAML) first, then
    // fall back to maos.skill.v1 (TOML).
    for path in dir_bundles {
        let src = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                faults.push(DiscoveryFault::UnreadableFile);
                if log {
                    tracing::warn!(path = %path.display(), error = %e, "skill discovery: unreadable bundle SKILL.md skipped");
                }
                outcome
                    .skipped
                    .push((path, ESkillSchema::TomlParse(format!("io: {e}"))));
                continue;
            }
        };
        // Try Anthropic adapter (YAML frontmatter) first.
        match crate::anthropic_adapter::parse_anthropic_skill(&src) {
            Ok(skill) => {
                if log {
                    tracing::info!(path = %path.display(), id = %skill.manifest.id, "skill discovery: Anthropic-format bundle discovered");
                }
                outcome.discovered.push(DiscoveredSkill {
                    skill,
                    source_path: path,
                    state: SkillAdmissionState::Pending,
                });
            }
            Err(_yaml_err) => {
                // Fall back to maos.skill.v1 (TOML frontmatter).
                match parse_skill(&src) {
                    Ok(skill) => outcome.discovered.push(DiscoveredSkill {
                        skill,
                        source_path: path,
                        state: SkillAdmissionState::Pending,
                    }),
                    Err(reason) => {
                        if log {
                            tracing::warn!(path = %path.display(), reason = %reason, "skill discovery: malformed bundle SKILL.md skipped");
                        }
                        outcome.skipped.push((path, reason));
                    }
                }
            }
        }
    }

    for path in candidates {
        let src = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                faults.push(DiscoveryFault::UnreadableFile);
                if log {
                    tracing::warn!(path = %path.display(), error = %e, "skill discovery: unreadable file skipped");
                }
                outcome
                    .skipped
                    .push((path, ESkillSchema::TomlParse(format!("io: {e}"))));
                continue;
            }
        };
        match parse_skill(&src) {
            Ok(skill) => outcome.discovered.push(DiscoveredSkill {
                skill,
                source_path: path,
                state: SkillAdmissionState::Pending,
            }),
            Err(reason) => {
                if log {
                    tracing::warn!(path = %path.display(), reason = %reason, "skill discovery: malformed skill skipped");
                }
                outcome.skipped.push((path, reason));
            }
        }
    }

    (outcome, faults)
}
