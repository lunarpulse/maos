//! Provider and model identity primitives shared by the library and the build
//! script (which compiles this file directly). Pure: no crate-internal
//! dependencies, no allocation.

/// Provider ids understood by the composition root, including keyless replay.
pub const PROVIDER_IDS: [&str; 5] = ["anthropic", "openai", "gemini", "kimi", "ollama"];

/// Longest model id the transport admits, in bytes.
pub(crate) const MAX_MODEL_ID_BYTES: usize = 256;

/// Whether `id` is a bounded, audit-safe model token: 1..=[`MAX_MODEL_ID_BYTES`]
/// bytes of ASCII
/// letters, digits and `._:/-`, not URL-shaped (no `://`). Slashes (namespaces)
/// and colons (Ollama tags) are kept. The length is checked before any scan.
pub(crate) fn audit_safe_model_id(id: &str) -> bool {
    (1..=MAX_MODEL_ID_BYTES).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b))
        && !id.contains("://")
}
