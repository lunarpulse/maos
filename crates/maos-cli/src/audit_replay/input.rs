//! What `maosctl audit replay` was given (`replay.input_kinds`): a schema v1 audit bundle file
//! (legacy), any other JSON bundle with `entries` (a trajectory, replayed as it always was), or an
//! evidence bundle: a directory, a tar or a tar.gz.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use maos_audit::AuditEntry;
use serde_json::Value;

use super::container::Container;
use super::limits::Limits;
use super::Stop;

/// `AuditBundle::schema_version` of a legacy bundle.
pub(super) const LEGACY_SCHEMA: &str = "maos.audit-bundle.v1";
/// Maximum recursion depth when canonicalizing an untrusted bundle.
const SORT_VALUE_MAX_DEPTH: usize = 128;

/// An early end: the exit status and the message, without the command's prefix.
#[derive(Debug)]
pub(super) struct Early {
    pub exit: u8,
    pub message: String,
}

impl Early {
    pub(super) fn new(exit: u8, message: impl Into<String>) -> Self {
        Self {
            exit,
            message: message.into(),
        }
    }
}

/// A stop of the evidence path as the exit it ends in: a typed failure is exit 1, a bundle that
/// cannot be read exit 2.
impl From<Stop> for Early {
    fn from(stop: Stop) -> Self {
        match stop {
            Stop::Failed(failure) => {
                Self::new(1, format!("{}: {}", failure.code.as_str(), failure.detail))
            }
            Stop::Unusable(why) => Self::new(2, why),
        }
    }
}

/// The entries of a bundle and the canonical bytes `source_bundle_hash` is taken over.
#[derive(Debug)]
pub(super) struct Loaded {
    pub entries: Vec<AuditEntry>,
    pub canonical: Vec<u8>,
}

#[derive(Debug)]
pub(super) enum Input {
    /// `maos.audit-bundle.v1` with no `evidence.json`: refused as legacy without the flag.
    Legacy(Loaded),
    /// Any other JSON bundle with entries (`maos.trajectory.v1`): replays as before.
    Plain(Loaded),
    Evidence(Container),
}

/// Recursively sort JSON object keys with a depth limit, delegating to
/// `maos_audit::sealed_export::sort_value` but guarding against adversarial deeply nested input.
fn sort_with_depth_limit(value: Value, max_depth: usize) -> Result<Value, String> {
    fn recurse(v: Value, depth: usize, max: usize) -> Result<Value, String> {
        if depth > max {
            return Err("bundle nesting exceeds safe depth limit".to_owned());
        }
        match v {
            Value::Object(map) => {
                let mut sorted = serde_json::Map::new();
                for (k, v) in map {
                    sorted.insert(k, recurse(v, depth + 1, max)?);
                }
                Ok(Value::Object(sorted))
            }
            Value::Array(items) => Ok(Value::Array(
                items
                    .into_iter()
                    .map(|v| recurse(v, depth + 1, max))
                    .collect::<Result<_, _>>()?,
            )),
            other => Ok(other),
        }
    }
    Ok(maos_audit::sealed_export::sort_value(recurse(
        value, 0, max_depth,
    )?))
}

/// The entries of the JSON bundle `value`, and the canonical bytes of the bundle without its
/// `signature_block` (what the trace shape's `source_bundle_hash` is taken over).
pub(super) fn load(value: Value) -> Result<Loaded, Early> {
    let entries_value = value
        .get("entries")
        .ok_or_else(|| Early::new(1, "bundle has no 'entries' field"))?;
    let entries: Vec<AuditEntry> = serde_json::from_value(entries_value.clone())
        .map_err(|e| Early::new(1, format!("cannot parse entries: {e}")))?;
    let mut for_hash = value;
    if let Some(object) = for_hash.as_object_mut() {
        object.remove("signature_block");
    }
    let sorted =
        sort_with_depth_limit(for_hash, SORT_VALUE_MAX_DEPTH).map_err(|e| Early::new(2, e))?;
    let canonical = serde_json::to_string(&sorted)
        .map_err(|e| Early::new(2, format!("canonical serialize failed: {e}")))?
        .into_bytes();
    Ok(Loaded { entries, canonical })
}

/// Parse `bytes` as the JSON of a bundle file.
pub(super) fn parse(bytes: &[u8], limits: &Limits) -> Result<Value, Early> {
    limits.check_json(bytes, "the bundle file")?;
    serde_json::from_slice(bytes).map_err(|e| Early::new(2, format!("invalid JSON: {e}")))
}

/// Tell the input kinds apart.
pub(super) fn detect(path: &Path, limits: Limits) -> Result<Input, Early> {
    if path.is_dir() {
        return Ok(Input::Evidence(Container::open(path, limits)?));
    }
    let cannot = |e: std::io::Error| Early::new(2, format!("cannot read bundle: {e}"));
    let mut head = Vec::with_capacity(512);
    File::open(path)
        .and_then(|file| file.take(512).read_to_end(&mut head))
        .map_err(cannot)?;
    if Container::is_archive(&head) {
        return Ok(Input::Evidence(Container::open(path, limits)?));
    }
    let bytes = std::fs::read(path).map_err(cannot)?;
    let value = parse(&bytes, &limits)?;
    if value.get("schema").and_then(Value::as_str) == Some(maos_tlog::bundle::INDEX_SCHEMA) {
        return Err(Early::new(
            2,
            format!(
                "{} is the index of an evidence bundle: name the bundle directory, tar or tar.gz",
                path.display()
            ),
        ));
    }
    let legacy = value.get("schema_version").and_then(Value::as_str) == Some(LEGACY_SCHEMA);
    let loaded = load(value)?;
    Ok(if legacy {
        Input::Legacy(loaded)
    } else {
        Input::Plain(loaded)
    })
}
