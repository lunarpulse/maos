//! Typed values of `leaf_and_tree.typed_value`.
//!
//! SQLite does not enforce declared storage classes, so every column is encoded in the class the
//! database holds for that row: NULL `0x00`; INTEGER `0x01 || i64be`; REAL `0x02 ||` the 8-byte
//! IEEE-754 big-endian bit pattern; TEXT `0x03 || u64be len || bytes`; BLOB `0x04 || u64be len ||
//! bytes`. Lengths count bytes.

/// One column value in the storage class the database holds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value<'a> {
    Null,
    Integer(i64),
    Real(f64),
    /// Raw stored bytes: SQLite does not promise valid UTF-8 and the leaf does not care.
    Text(&'a [u8]),
    Blob(&'a [u8]),
}

impl Value<'_> {
    /// Append the typed encoding of this value to `out`.
    pub fn write_typed(&self, out: &mut Vec<u8>) {
        match *self {
            Self::Null => out.push(0x00),
            Self::Integer(n) => {
                out.push(0x01);
                out.extend_from_slice(&n.to_be_bytes());
            }
            Self::Real(f) => {
                // The bit pattern, never a decimal rendering: lossless for every f64.
                out.push(0x02);
                out.extend_from_slice(&f.to_bits().to_be_bytes());
            }
            Self::Text(bytes) => length_prefixed(out, 0x03, bytes),
            Self::Blob(bytes) => length_prefixed(out, 0x04, bytes),
        }
    }
}

fn length_prefixed(out: &mut Vec<u8>, tag: u8, bytes: &[u8]) {
    out.push(tag);
    out.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
    out.extend_from_slice(bytes);
}

#[cfg(feature = "store")]
impl<'a> From<rusqlite::types::ValueRef<'a>> for Value<'a> {
    fn from(value: rusqlite::types::ValueRef<'a>) -> Self {
        match value {
            rusqlite::types::ValueRef::Null => Self::Null,
            rusqlite::types::ValueRef::Integer(n) => Self::Integer(n),
            rusqlite::types::ValueRef::Real(f) => Self::Real(f),
            rusqlite::types::ValueRef::Text(t) => Self::Text(t),
            rusqlite::types::ValueRef::Blob(b) => Self::Blob(b),
        }
    }
}
