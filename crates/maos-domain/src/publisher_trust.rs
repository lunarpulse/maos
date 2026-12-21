//! Story 35.6 (AD-22, C-6) — the publisher-pin port.
//!
//! An operator-authored pins file anchors which publisher keys may run an installed package.
//! This is the port admission code depends on; `maos-bin` implements it from the file. The port
//! journals nothing: the caller decides what a refusal costs.

/// What a pin entry names. E38 and E41 add kinds additively.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PinKind {
    Spirit,
}

impl PinKind {
    /// The kind as the pins file spells it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Spirit => "spirit",
        }
    }
}

/// One anchored key: the AD-2 algorithm name and the raw public key.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PublisherKey {
    pub algorithm: String,
    pub public_key: Vec<u8>,
}

/// Why the anchors refuse a publisher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinRefusal {
    /// No entry anchors this `(kind, name)`.
    Unanchored,
    /// The entry exists and does not hold the key.
    Mismatch,
}

/// The anchored publisher keys, read from operator-protected configuration.
pub trait PublisherTrustPort: Send + Sync {
    /// The keys anchored for `(kind, name)`, in file order.
    ///
    /// # Errors
    /// [`PinRefusal::Unanchored`] when no entry names `(kind, name)`.
    fn keys(&self, kind: PinKind, name: &str) -> Result<&[PublisherKey], PinRefusal>;

    /// `Ok` when `key` is one of the keys anchored for `(kind, name)`.
    ///
    /// # Errors
    /// [`PinRefusal::Unanchored`] with no entry; [`PinRefusal::Mismatch`] for a key not in it.
    fn check(&self, kind: PinKind, name: &str, key: &PublisherKey) -> Result<(), PinRefusal> {
        if self.keys(kind, name)?.contains(key) {
            Ok(())
        } else {
            Err(PinRefusal::Mismatch)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct One(Vec<PublisherKey>);
    impl PublisherTrustPort for One {
        fn keys(&self, kind: PinKind, name: &str) -> Result<&[PublisherKey], PinRefusal> {
            match (kind, name) {
                (PinKind::Spirit, "anchored") => Ok(&self.0),
                _ => Err(PinRefusal::Unanchored),
            }
        }
    }

    fn key(byte: u8) -> PublisherKey {
        PublisherKey {
            algorithm: "ed25519".into(),
            public_key: vec![byte; 32],
        }
    }

    /// A crate holding only `maos-domain` can read the keys in order and gets all three verdicts.
    #[test]
    fn keys_keep_file_order_and_check_separates_the_three_verdicts() {
        let port = One(vec![key(2), key(1)]);
        assert_eq!(
            port.keys(PinKind::Spirit, "anchored").unwrap(),
            &[key(2), key(1)]
        );
        assert_eq!(port.check(PinKind::Spirit, "anchored", &key(1)), Ok(()));
        assert_eq!(
            port.check(PinKind::Spirit, "anchored", &key(3)),
            Err(PinRefusal::Mismatch)
        );
        assert_eq!(
            port.keys(PinKind::Spirit, "absent").unwrap_err(),
            PinRefusal::Unanchored
        );
        assert_eq!(
            port.check(PinKind::Spirit, "absent", &key(1)),
            Err(PinRefusal::Unanchored)
        );
    }
}
