//! Story 36.3 — the byte forms of an evidence bundle (`evidence_bundle`, `encodings`).
//!
//! Pure functions, no SQL and no file: the exporter in `maos-iac` reads the store and writes the
//! members; every line it writes is built here, in the producer form of `encodings.json_lines`
//! (UTF-8, no white space outside strings, keys in the contract's order, one LF per line).
//!
//! * records of `rows.jsonl`: [`salt_record`], [`pc_record`], [`gap_record`], [`range_record`];
//! * `unreceipted.jsonl`: [`unreceipted_line`];
//! * the signed index `evidence.json` and its signature file: [`render_index`],
//!   [`index_signed_message`], [`render_index_signature`];
//! * the tar form the export writes (`hostile_input.tar_written_by_the_export`): [`ustar_header`].
//!
//! Nothing here decides what a bundle holds. The verifier is `tools/verify-evidence/verify.py`; the
//! tests of this crate run it on what this module writes.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use sha2::{Digest, Sha256};

use crate::leaf::{ClearColumns, CommittedColumns, Gap, Salt};
use crate::receipt::hex;
use crate::tree::Hash;
use crate::value::Value;

/// `evidence_bundle.schema`.
pub const INDEX_SCHEMA: &str = "maos.evidence-bundle.v1";
/// The text the index lists for a note no witness cosigned (E36-REQ-91).
pub const NOT_WITNESSED: &str = "not externally witnessed";
/// The domain prefix of the index signature (`evidence_subkey.domain_prefixes.index`, with LF).
pub const INDEX_PREFIX: &[u8; 23] = b"maos.evidence-index.v1\n";
/// A ustar size field has 11 octal digits: a tar or tar.gz member holds at most this many bytes
/// (`hostile_input.tar_member_size`, 8 GiB - 1).
pub const MAX_ARCHIVE_MEMBER_BYTES: u64 = 0o77_777_777_777;

/// Append `text` as a JSON string in the producer form: only the quotation mark, the backslash
/// and the control characters below 0x20 are escaped.
pub fn write_json_string(out: &mut Vec<u8>, text: &str) {
    out.push(b'"');
    for byte in text.bytes() {
        match byte {
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            0x08 => out.extend_from_slice(b"\\b"),
            0x0c => out.extend_from_slice(b"\\f"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            0x00..=0x1f => out.extend_from_slice(format!("\\u{byte:04x}").as_bytes()),
            other => out.push(other),
        }
    }
    out.push(b'"');
}

fn key(out: &mut Vec<u8>, first: bool, name: &str) {
    if !first {
        out.push(b',');
    }
    write_json_string(out, name);
    out.push(b':');
}

fn hex_object(out: &mut Vec<u8>, name: &str, bytes: &[u8]) {
    out.push(b'{');
    write_json_string(out, name);
    out.push(b':');
    write_json_string(out, &hex(bytes));
    out.push(b'}');
}

/// `encodings.typed_json`: NULL, INTEGER, `{real_bits}`, a TEXT string (or `{text_hex}` when the
/// stored bytes are not valid UTF-8) and a BLOB as `{hex}`.
pub fn typed_json(out: &mut Vec<u8>, value: &Value<'_>) {
    match *value {
        Value::Null => out.extend_from_slice(b"null"),
        Value::Integer(n) => out.extend_from_slice(n.to_string().as_bytes()),
        Value::Real(f) => hex_object(out, "real_bits", &f.to_bits().to_be_bytes()),
        Value::Text(bytes) => match std::str::from_utf8(bytes) {
            Ok(text) => write_json_string(out, text),
            Err(_) => hex_object(out, "text_hex", bytes),
        },
        Value::Blob(bytes) => hex_object(out, "hex", bytes),
    }
}

/// The `payload` field: a BLOB is the standard padded base64 string, a TEXT value is always
/// `{text_hex}` (`evidence_bundle.rows_jsonl.row.payload`), every other class as [`typed_json`].
pub fn payload_json(out: &mut Vec<u8>, value: &Value<'_>) {
    match *value {
        Value::Blob(bytes) => write_json_string(out, &STANDARD.encode(bytes)),
        Value::Text(bytes) => hex_object(out, "text_hex", bytes),
        other => typed_json(out, &other),
    }
}

/// The nine fields every row record starts with, in contract order, up to and including `origin`.
fn row_head(out: &mut Vec<u8>, index: u64, id: i64, clear: &ClearColumns<'_>) {
    out.extend_from_slice(b"{\"t\":\"row\"");
    key(out, false, "index");
    out.extend_from_slice(index.to_string().as_bytes());
    key(out, false, "id");
    out.extend_from_slice(id.to_string().as_bytes());
    for (name, value) in [
        ("frame_id", &clear.frame_id),
        ("timestamp_ns", &clear.timestamp_ns),
        ("spirit_pid", &clear.spirit_pid),
        ("boot_nonce", &clear.boot_nonce),
        ("kind", &clear.kind),
        ("origin", &clear.origin),
    ] {
        key(out, false, name);
        typed_json(out, value);
    }
}

/// One `rows.jsonl` line (LF included) for a row whose commitment can still be opened: the five
/// committed columns, the payload, the leaf and the salt.
pub fn salt_record(
    out: &mut Vec<u8>,
    index: u64,
    id: i64,
    clear: &ClearColumns<'_>,
    committed: &CommittedColumns<'_>,
    leaf: &Hash,
    salt: &Salt,
) {
    row_head(out, index, id, clear);
    for (name, value) in [
        ("from_spirit_id", &committed.from_spirit_id),
        ("to_spirit_id", &committed.to_spirit_id),
        ("capability_token", &committed.capability_token),
        ("intent", &committed.intent),
        ("correlation_id", &committed.correlation_id),
    ] {
        key(out, false, name);
        typed_json(out, value);
    }
    key(out, false, "payload");
    payload_json(out, &committed.payload_redacted);
    key(out, false, "leaf");
    write_json_string(out, &hex(leaf));
    key(out, false, "salt");
    write_json_string(out, &hex(salt));
    out.extend_from_slice(b"}\n");
}

/// One `rows.jsonl` line for an erased row: the clear columns, the replacement body, the leaf and
/// the commitment. It carries none of the five committed columns and no salt.
pub fn pc_record(
    out: &mut Vec<u8>,
    index: u64,
    id: i64,
    clear: &ClearColumns<'_>,
    payload: &Value<'_>,
    leaf: &Hash,
    pc: &Hash,
) {
    row_head(out, index, id, clear);
    key(out, false, "payload");
    payload_json(out, payload);
    key(out, false, "leaf");
    write_json_string(out, &hex(leaf));
    key(out, false, "pc");
    write_json_string(out, &hex(pc));
    out.extend_from_slice(b"}\n");
}

/// One `rows.jsonl` line for a gap leaf.
pub fn gap_record(out: &mut Vec<u8>, index: u64, gap: &Gap) {
    out.extend_from_slice(b"{\"t\":\"gap\"");
    key(out, false, "index");
    out.extend_from_slice(index.to_string().as_bytes());
    key(out, false, "after_id");
    out.extend_from_slice(gap.after_id.to_string().as_bytes());
    key(out, false, "last_id");
    out.extend_from_slice(gap.last_id.to_string().as_bytes());
    key(out, false, "reason");
    out.extend_from_slice((gap.reason as u8).to_string().as_bytes());
    key(out, false, "evidence");
    write_json_string(out, &hex(&gap.evidence));
    out.extend_from_slice(b"}\n");
}

/// One `rows.jsonl` line for an expired range: its canonical aligned nodes as `(size, hash)`.
pub fn range_record(
    out: &mut Vec<u8>,
    index: u64,
    count: u64,
    first_id: i64,
    last_id: i64,
    nodes: &[(u64, Hash)],
) {
    out.extend_from_slice(b"{\"t\":\"range\"");
    key(out, false, "index");
    out.extend_from_slice(index.to_string().as_bytes());
    key(out, false, "count");
    out.extend_from_slice(count.to_string().as_bytes());
    key(out, false, "first_id");
    out.extend_from_slice(first_id.to_string().as_bytes());
    key(out, false, "last_id");
    out.extend_from_slice(last_id.to_string().as_bytes());
    key(out, false, "nodes");
    out.push(b'[');
    for (i, (size, hash)) in nodes.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(b"{\"size\":");
        out.extend_from_slice(size.to_string().as_bytes());
        key(out, false, "hash");
        write_json_string(out, &hex(hash));
        out.push(b'}');
    }
    out.extend_from_slice(b"]}\n");
}

/// One `unreceipted.jsonl` line: `{"id": <insertion id>}`.
pub fn unreceipted_line(out: &mut Vec<u8>, id: i64) {
    out.extend_from_slice(format!("{{\"id\":{id}}}\n").as_bytes());
}

/// `consistency.json` (story 36.4, `verifier.consistency.file`): `{"earlier_size":…,"head_size":…,
/// "proof":[…]}` and one LF, `proof` the RFC 9162 section 2.1.4.1 nodes as 64 lowercase hex.
pub fn consistency_json(earlier_size: u64, head_size: u64, proof: &[Hash]) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 + proof.len() * 67);
    out.push(b'{');
    key(&mut out, true, "earlier_size");
    out.extend_from_slice(earlier_size.to_string().as_bytes());
    key(&mut out, false, "head_size");
    out.extend_from_slice(head_size.to_string().as_bytes());
    key(&mut out, false, "proof");
    out.push(b'[');
    for (i, node) in proof.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        write_json_string(&mut out, &hex(node));
    }
    out.extend_from_slice(b"]}\n");
    out
}

/// SHA-256 and byte count of everything `reader` yields, read in 64 KiB pieces: what a reader of a
/// bundle compares with the signed inventory (story 36.6, `maosctl audit replay`).
///
/// # Errors
/// The reader's own error.
pub fn digest_stream(reader: &mut dyn std::io::Read) -> std::io::Result<(Hash, u64)> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        total += n as u64;
    }
    Ok((hasher.finalize().into(), total))
}

/// The bytes of standard padded base64 `text`, only when `text` is the one canonical form of
/// them (`encodings.base64_canonical`: no other alphabet, no missing padding, no stray low bits).
pub fn decode_base64_canonical(text: &str) -> Option<Vec<u8>> {
    let bytes = STANDARD.decode(text).ok()?;
    (STANDARD.encode(&bytes) == text).then_some(bytes)
}

/// One file of the inventory: its path, SHA-256 and byte count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexMember {
    pub path: String,
    pub sha256: Hash,
    pub bytes: u64,
}

/// What `evidence.json` states.
#[derive(Debug, Clone)]
pub struct Index<'a> {
    pub origin: &'a str,
    pub head_size: u64,
    pub head_root: &'a Hash,
    pub head_signed_at_ns: i64,
    /// Every member except `evidence.json` and `evidence.json.sig`; written sorted by path.
    pub files: Vec<IndexMember>,
    /// The notes of the bundle in order, `checkpoint.note` first: each is listed as not
    /// externally witnessed.
    pub notes: &'a [&'a str],
    pub leaf_count_at_backfill: u64,
    /// RFC 3339 UTC to the second with a literal `Z` ([`created_at`]).
    pub created_at: &'a str,
    pub producer_version: &'a str,
}

/// `evidence.json`: one canonical JSON object followed by one LF, keys in the contract's order,
/// `checkpoint_required` always `true` (E36-REQ-83).
pub fn render_index(index: &Index<'_>) -> Vec<u8> {
    let mut out = Vec::with_capacity(512 + index.files.len() * 160);
    out.push(b'{');
    key(&mut out, true, "schema");
    write_json_string(&mut out, INDEX_SCHEMA);
    key(&mut out, false, "origin");
    write_json_string(&mut out, index.origin);
    key(&mut out, false, "head_size");
    out.extend_from_slice(index.head_size.to_string().as_bytes());
    key(&mut out, false, "head_root");
    write_json_string(&mut out, &hex(index.head_root));
    key(&mut out, false, "head_signed_at_ns");
    out.extend_from_slice(index.head_signed_at_ns.to_string().as_bytes());
    key(&mut out, false, "files");
    out.push(b'[');
    let mut files: Vec<&IndexMember> = index.files.iter().collect();
    files.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
    for (i, member) in files.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.push(b'{');
        key(&mut out, true, "path");
        write_json_string(&mut out, &member.path);
        key(&mut out, false, "sha256");
        write_json_string(&mut out, &hex(&member.sha256));
        key(&mut out, false, "bytes");
        out.extend_from_slice(member.bytes.to_string().as_bytes());
        out.push(b'}');
    }
    out.push(b']');
    key(&mut out, false, "checkpoint_required");
    out.extend_from_slice(b"true");
    key(&mut out, false, "witness");
    out.push(b'[');
    for (i, note) in index.notes.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.push(b'{');
        key(&mut out, true, "note");
        write_json_string(&mut out, note);
        key(&mut out, false, "status");
        write_json_string(&mut out, NOT_WITNESSED);
        out.push(b'}');
    }
    out.push(b']');
    key(&mut out, false, "backfill");
    out.extend_from_slice(
        format!(
            "{{\"leaf_count_at_backfill\":{}}}",
            index.leaf_count_at_backfill
        )
        .as_bytes(),
    );
    key(&mut out, false, "created_at");
    write_json_string(&mut out, index.created_at);
    key(&mut out, false, "producer_version");
    write_json_string(&mut out, index.producer_version);
    out.extend_from_slice(b"}\n");
    out
}

/// The 55 bytes the index signature covers: the 23 bytes `maos.evidence-index.v1` LF, then the 32
/// raw bytes of SHA-256 over the index bytes as shipped, final LF included.
pub fn index_signed_message(index_bytes: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(INDEX_PREFIX.len() + 32);
    message.extend_from_slice(INDEX_PREFIX);
    message.extend_from_slice(&Sha256::digest(index_bytes));
    message
}

/// `evidence.json.sig`: `{"key_id":…,"signature":…}` and one LF.
pub fn render_index_signature(key_id: &str, signature: &[u8; 64]) -> Vec<u8> {
    let mut out = Vec::with_capacity(180);
    out.push(b'{');
    key(&mut out, true, "key_id");
    write_json_string(&mut out, key_id);
    key(&mut out, false, "signature");
    write_json_string(&mut out, &hex(signature));
    out.extend_from_slice(b"}\n");
    out
}

/// `created_at`: seconds since the Unix epoch as `YYYY-MM-DDTHH:MM:SSZ` (20 characters). A time
/// before 1970 or after year 9999 is clamped to the nearest representable one.
pub fn created_at(unix_secs: i64) -> String {
    let secs = unix_secs.clamp(0, 253_402_300_799);
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

/// Why a tar member cannot be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UstarError {
    /// The name does not fit the 100 bytes of a ustar name.
    NameTooLong,
    /// The member is above [`MAX_ARCHIVE_MEMBER_BYTES`].
    TooLarge { bytes: u64 },
}

impl std::fmt::Display for UstarError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NameTooLong => f.write_str("the member name is longer than 100 bytes"),
            Self::TooLarge { bytes } => write!(
                f,
                "the member holds {bytes} bytes, more than a ustar size field can state"
            ),
        }
    }
}

impl std::error::Error for UstarError {}

fn octal(field: &mut [u8], value: u64) {
    // `field` is `digits` octal digits and one NUL.
    let digits = field.len() - 1;
    let text = format!("{value:0digits$o}");
    field[..digits].copy_from_slice(text.as_bytes());
    field[digits] = 0;
}

/// A ustar header of a regular file in the form the export writes: mode 0644, uid, gid and mtime
/// 0, empty user and group names, no prefix (`hostile_input.tar_written_by_the_export`).
///
/// # Errors
/// A name of more than 100 bytes, or a size above [`MAX_ARCHIVE_MEMBER_BYTES`].
pub fn ustar_header(name: &str, size: u64) -> Result<[u8; 512], UstarError> {
    if name.len() > 100 {
        return Err(UstarError::NameTooLong);
    }
    if size > MAX_ARCHIVE_MEMBER_BYTES {
        return Err(UstarError::TooLarge { bytes: size });
    }
    let mut header = [0u8; 512];
    header[..name.len()].copy_from_slice(name.as_bytes());
    octal(&mut header[100..108], 0o644);
    octal(&mut header[108..116], 0);
    octal(&mut header[116..124], 0);
    octal(&mut header[124..136], size);
    octal(&mut header[136..148], 0);
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    octal(&mut header[329..337], 0);
    octal(&mut header[337..345], 0);
    // The checksum is taken with its own field read as eight spaces.
    header[148..156].fill(b' ');
    let sum: u64 = header.iter().map(|b| u64::from(*b)).sum();
    let text = format!("{sum:06o}");
    header[148..154].copy_from_slice(text.as_bytes());
    header[154] = 0;
    header[155] = b' ';
    Ok(header)
}

/// The zero bytes that pad a member of `size` bytes to a whole number of 512-byte blocks.
pub fn ustar_padding(size: u64) -> usize {
    // `% 512` is below 512: the cast cannot truncate.
    ((512 - size % 512) % 512) as usize
}
