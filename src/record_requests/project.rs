//! A Remediation read where it is parsed, keeping only the fields the ledger reads: the list's
//! items for `ListReader::read` (and `sweep_by_age`), and the created object for
//! `Create::commit`. Everything else of the object is skipped without being built, so what one
//! item holds is bounded by the bytes of those fields, never by the shape of the rest.
//!
//! The projection gives the ledger what the whole object would. The ledger reads each of these
//! fields with one rule (`text` in `src/remediation/ledger.rs`): the string at that path, or
//! nothing when a step is missing, is not an object, or the value is not a string. The projection
//! keeps a field only when it is a string at that path, and applies JSON's rule for a key given
//! twice as `serde_json` does when it builds a value: the last one wins, for a field and for an
//! object on the path. The test `the_projection_gives_the_ledger_what_the_object_gives` checks it
//! against the ledger itself.

use std::fmt;

use serde::de::{self, DeserializeSeed, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

/// The fields the ledger reads, by their path: what `entry` reads of a listed item, and what
/// `Create::commit` reads of a created one.
const PATHS: [&[&str]; 7] = [
    &["metadata", "namespace"],
    &["metadata", "name"],
    &["metadata", "creationTimestamp"],
    &["metadata", "uid"],
    &["metadata", "resourceVersion"],
    &["spec", "action"],
    &["spec", "incident", "fingerprint"],
];

/// The deepest object on a path: `spec.incident`.
const MAX_DEPTH: usize = 2;

/// The fields of one object, each a string or absent, in the order of [`PATHS`].
#[derive(Default, Debug, PartialEq)]
pub(super) struct Fields([Option<String>; PATHS.len()]);

impl Fields {
    /// Parses one object from `bytes`, which must hold that object and nothing else.
    pub(super) fn parse(bytes: &[u8]) -> Option<Fields> {
        let mut deserializer = serde_json::Deserializer::from_slice(bytes);
        let fields = Object.deserialize(&mut deserializer).ok()?;
        deserializer.end().ok()?;
        Some(fields)
    }

    /// `metadata.namespace`, when it is a string.
    pub(super) fn namespace(&self) -> Option<&str> {
        self.0[0].as_deref()
    }

    /// The fields as a JSON object with only those paths.
    pub(super) fn into_value(self) -> Value {
        let mut root = Map::new();
        for (path, field) in PATHS.iter().zip(self.0) {
            let Some(text) = field else { continue };
            let (last, parents) = path.split_last().expect("no path is empty");
            let mut node = &mut root;
            for key in parents {
                node = match node
                    .entry(*key)
                    .or_insert_with(|| Value::Object(Map::new()))
                {
                    Value::Object(map) => map,
                    _ => unreachable!("only objects are inserted on a path"),
                };
            }
            node.insert((*last).to_owned(), Value::String(text));
        }
        Value::Object(root)
    }
}

/// One object at the root, an item of a list or a created object; anything else is not one.
pub(super) struct Object;

impl<'de> DeserializeSeed<'de> for Object {
    type Value = Fields;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Fields, D::Error> {
        let mut fields = Fields::default();
        deserializer.deserialize_map(Walk {
            prefix: [""; MAX_DEPTH],
            depth: 0,
            fields: &mut fields,
        })?;
        Ok(fields)
    }
}

/// An object on the paths, `depth` keys under the root, whose keys so far are `prefix`.
struct Walk<'f> {
    prefix: [&'static str; MAX_DEPTH],
    depth: usize,
    fields: &'f mut Fields,
}

impl Walk<'_> {
    /// The paths that go through this object.
    fn under(&self) -> impl Iterator<Item = (usize, &'static [&'static str])> + '_ {
        PATHS.iter().copied().enumerate().filter(|(_, path)| {
            path.len() > self.depth && path[..self.depth] == self.prefix[..self.depth]
        })
    }
}

impl<'de> Visitor<'de> for Walk<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key_seed(Key {
            names: self.under().map(|(_, path)| path[self.depth]),
        })? {
            let Some(key) = key else {
                map.next_value::<IgnoredAny>()?;
                continue;
            };
            let leaf = self
                .under()
                .find(|(_, path)| path.len() == self.depth + 1 && path[self.depth] == key)
                .map(|(i, _)| i);
            if let Some(i) = leaf {
                self.fields.0[i] = map.next_value_seed(Text)?;
                continue;
            }
            // An object on a path, given again or for the first time: what an earlier one gave
            // is replaced, as the last key wins, and stays empty when this one is not an object.
            let depth = self.depth + 1;
            let mut prefix = self.prefix;
            prefix[self.depth] = key;
            let inner: Vec<usize> = self
                .under()
                .filter(|(_, path)| path[self.depth] == key)
                .map(|(i, _)| i)
                .collect();
            for i in inner {
                self.fields.0[i] = None;
            }
            map.next_value_seed(Inner(Walk {
                prefix,
                depth,
                fields: &mut *self.fields,
            }))?;
        }
        Ok(())
    }
}

/// An object below the root: anything that is not an object gives nothing and is skipped.
struct Inner<'f>(Walk<'f>);

impl<'de> DeserializeSeed<'de> for Inner<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Inner<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any value")
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<(), A::Error> {
        self.0.visit_map(map)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(())
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
        Ok(())
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
        Ok(())
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> {
        Ok(())
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<(), E> {
        Ok(())
    }

    fn visit_str<E: de::Error>(self, _: &str) -> Result<(), E> {
        Ok(())
    }

    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        Ok(())
    }
}

/// A key compared with the names a path takes here, without copying it: the name, or `None`.
struct Key<I> {
    names: I,
}

impl<'de, I: Iterator<Item = &'static str>> DeserializeSeed<'de> for Key<I> {
    type Value = Option<&'static str>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_str(self)
    }
}

impl<'de, I: Iterator<Item = &'static str>> Visitor<'de> for Key<I> {
    type Value = Option<&'static str>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a key")
    }

    fn visit_str<E: de::Error>(mut self, key: &str) -> Result<Self::Value, E> {
        Ok(self.names.find(|name| *name == key))
    }
}

/// A field: its text when it is a string, nothing when it is anything else (skipped).
struct Text;

impl<'de> DeserializeSeed<'de> for Text {
    type Value = Option<String>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Text {
    type Value = Option<String>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any value")
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<Self::Value, E> {
        Ok(Some(text.to_owned()))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(None)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(None)
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Self::Value, E> {
        Ok(None)
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(None)
    }
}
