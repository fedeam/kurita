//! Identifiers and bounded numbers: the only values in the core that are not enums or booleans.
//!
//! Names are validated against their Kubernetes grammar (0006 §2) and are carried to the outcome
//! only: no decision reads their content. UIDs are compared for equality, never for anything else.

use std::fmt;

/// The largest value the record's integers may hold: 2^53, so that every reader of the JSON
/// record sees the exact number: `fromBytes`'s bound in the `Remediation` spec (0008 point 2),
/// which kurita also applies to revisions.
pub const MAX_RECORD_INTEGER: u64 = 1 << 53;

/// A Kubernetes object UID, kept as its 16 bytes. Compared only for equality.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Uid([u8; 16]);

impl Uid {
    /// Parses the canonical form the API server writes: 8-4-4-4-12 lowercase hexadecimal digits.
    pub fn parse(text: &str) -> Option<Uid> {
        let bytes = text.as_bytes();
        if bytes.len() != 36 {
            return None;
        }
        let mut out = [0u8; 16];
        let mut nibbles = 0usize;
        for (i, &b) in bytes.iter().enumerate() {
            if matches!(i, 8 | 13 | 18 | 23) {
                if b != b'-' {
                    return None;
                }
                continue;
            }
            let value = match b {
                b'0'..=b'9' => b - b'0',
                b'a'..=b'f' => b - b'a' + 10,
                _ => return None,
            };
            out[nibbles / 2] |= if nibbles.is_multiple_of(2) {
                value << 4
            } else {
                value
            };
            nibbles += 1;
        }
        Some(Uid(out))
    }

    /// A UID from its 16 bytes.
    pub const fn from_bytes(bytes: [u8; 16]) -> Uid {
        Uid(bytes)
    }
}

impl fmt::Display for Uid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, byte) in self.0.iter().enumerate() {
            if matches!(i, 4 | 6 | 8 | 10) {
                f.write_str("-")?;
            }
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

/// The characters of an RFC 1123 label: lowercase alphanumerics or `-`, at least one, starting
/// and ending with an alphanumeric.
fn is_label_chars(text: &str) -> bool {
    let bytes = text.as_bytes();
    !bytes.is_empty()
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
        && bytes[0] != b'-'
        && bytes[bytes.len() - 1] != b'-'
}

/// An RFC 1123 label, Kubernetes' `IsDNS1123Label`: at most 63 characters.
fn is_dns_label(text: &str) -> bool {
    text.len() <= 63 && is_label_chars(text)
}

/// An RFC 1123 subdomain, Kubernetes' `IsDNS1123Subdomain`: at most 253 characters in all, labels
/// separated by `.`. Only the total is capped: a label in a subdomain may be longer than 63.
fn is_dns_subdomain(text: &str) -> bool {
    text.len() <= 253 && text.split('.').all(is_label_chars)
}

macro_rules! name_type {
    ($(#[$doc:meta])* $name:ident, $check:ident) => {
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq, Hash, Debug)]
        pub struct $name(String);

        impl $name {
            /// Accepts the text only if it matches the grammar.
            pub fn new(text: &str) -> Option<$name> {
                $check(text).then(|| $name(text.to_owned()))
            }

            /// The validated text, for whoever serializes the outcome.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

name_type!(
    /// A namespace name: an RFC 1123 label, at most 63 characters.
    Namespace,
    is_dns_label
);
name_type!(
    /// The name of a Pod, a Deployment, a ReplicaSet, a Job, a claim or an autoscaler: an RFC 1123
    /// subdomain, at most 253 characters in all.
    ObjectName,
    is_dns_subdomain
);
name_type!(
    /// A container name: an RFC 1123 label, at most 63 characters.
    ContainerName,
    is_dns_label
);

/// A Deployment revision, the `deployment.kubernetes.io/revision` annotation parsed as an
/// integer: 1 to 2^53.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Revision(u64);

impl Revision {
    /// Accepts 1 to 2^53.
    pub fn new(value: u64) -> Option<Revision> {
        (1..=MAX_RECORD_INTEGER)
            .contains(&value)
            .then_some(Revision(value))
    }

    /// The number.
    pub fn get(self) -> u64 {
        self.0
    }
}

/// A memory limit in bytes: 1 to 2^53 (`raiseMemoryLimit.fromBytes`, 0008 point 2).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Bytes(u64);

impl Bytes {
    /// Accepts 1 to 2^53.
    pub fn new(value: u64) -> Option<Bytes> {
        (1..=MAX_RECORD_INTEGER)
            .contains(&value)
            .then_some(Bytes(value))
    }

    /// The number.
    pub fn get(self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_uid_parses_only_in_its_canonical_form_and_prints_back() {
        let text = "0123abcd-4567-89ef-0a1b-2c3d4e5f6789";
        let uid = Uid::parse(text).expect("a canonical UID parses");
        assert_eq!(uid.to_string(), text);
        for bad in [
            "",
            "0123ABCD-4567-89ef-0a1b-2c3d4e5f6789",
            "0123abcd-4567-89ef-0a1b-2c3d4e5f678",
            "0123abcd-4567-89ef-0a1b-2c3d4e5f67890",
            "0123abcd+4567-89ef-0a1b-2c3d4e5f6789",
            "0123abcg-4567-89ef-0a1b-2c3d4e5f6789",
        ] {
            assert_eq!(Uid::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn names_follow_their_kubernetes_grammar() {
        assert!(Namespace::new("shop").is_some());
        assert!(Namespace::new("a.b").is_none());
        assert!(Namespace::new(&"a".repeat(64)).is_none());
        assert!(ObjectName::new("web-5d4f8.x").is_some());
        assert!(
            ObjectName::new(&"a".repeat(64)).is_some(),
            "one label of 64"
        );
        let longest = format!("{}.{}", "a".repeat(126), "b".repeat(126));
        assert_eq!(longest.len(), 253);
        assert!(ObjectName::new(&longest).is_some(), "253 characters");
        assert!(
            ObjectName::new(&"a".repeat(253)).is_some(),
            "one label of 253"
        );
        assert!(
            ObjectName::new(&format!("{longest}c")).is_none(),
            "254 characters"
        );
        assert!(ObjectName::new(&"a".repeat(254)).is_none());
        assert!(ObjectName::new("Web").is_none());
        assert!(ObjectName::new("-web").is_none());
        assert!(ObjectName::new("web-").is_none());
        assert!(ObjectName::new("web..x").is_none());
        assert!(ObjectName::new("").is_none());
        assert!(ContainerName::new("app").is_some());
        assert!(ContainerName::new("app_1").is_none());
        assert!(ContainerName::new(&"a".repeat(63)).is_some());
        assert!(ContainerName::new(&"a".repeat(64)).is_none());
        assert!(Namespace::new(&"a".repeat(63)).is_some());
        assert_eq!(
            ContainerName::new("app").map(|c| c.to_string()).as_deref(),
            Some("app")
        );
    }

    #[test]
    fn revisions_and_bytes_stay_within_the_record_bounds() {
        assert_eq!(Revision::new(0), None);
        assert_eq!(Revision::new(1).map(Revision::get), Some(1));
        assert!(Revision::new(MAX_RECORD_INTEGER).is_some());
        assert_eq!(Revision::new(MAX_RECORD_INTEGER + 1), None);
        assert_eq!(Bytes::new(0), None);
        assert_eq!(Bytes::new(1 << 20).map(Bytes::get), Some(1 << 20));
        assert_eq!(Bytes::new(MAX_RECORD_INTEGER + 1), None);
    }
}
