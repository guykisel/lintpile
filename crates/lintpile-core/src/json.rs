//! Compare decoded, case-sensitive keys in one JSON object. Use [`Object`]
//! to keep other fields when a key repeats, or [`unique_map`] to reject the map.
use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::Value;
use std::{collections::BTreeMap, fmt};

/// Decode a typed map directly from the input, before a `Value` could discard
/// repeated keys. Call from `deserialize_with` with the field's expected shape
/// and duplicate-key error. Nested values follow their own `Deserialize` rules.
pub fn unique_map<'de, D: Deserializer<'de>, V: Deserialize<'de>>(
    deserializer: D,
    expected: &'static str,
    duplicate: &'static str,
) -> Result<BTreeMap<String, V>, D::Error> {
    struct Unique<V> {
        expected: &'static str,
        duplicate: &'static str,
        value: std::marker::PhantomData<V>,
    }

    impl<'de, V: Deserialize<'de>> Visitor<'de> for Unique<V> {
        type Value = BTreeMap<String, V>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(self.expected)
        }

        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let mut entries = BTreeMap::new();
            while let Some((key, value)) = map.next_entry()? {
                if entries.insert(key, value).is_some() {
                    return Err(serde::de::Error::custom(self.duplicate));
                }
            }
            Ok(entries)
        }
    }

    deserializer.deserialize_map(Unique {
        expected,
        duplicate,
        value: std::marker::PhantomData,
    })
}

#[derive(Debug, PartialEq)]
pub enum Member {
    Absent,
    One(Value),
    /// Including equal values and equivalent escape spellings.
    Repeated,
}

impl Member {
    /// Only for predicates requiring positive evidence. Match the enum
    /// instead when absence permits a default.
    pub fn unique(&self) -> Option<&Value> {
        match self {
            Self::One(value) => Some(value),
            Self::Absent | Self::Repeated => None,
        }
    }
}

/// Only immediate members retain repetitions. Child objects use ordinary JSON values.
#[derive(Debug)]
pub struct Object(BTreeMap<String, Member>);

impl Object {
    /// Validate the entire input once, including unrelated values. The
    /// caller owns the input budget and any prior encoding conversion.
    pub fn parse(text: &str) -> serde_json::Result<Self> {
        let mut parser = serde_json::Deserializer::from_str(text);
        let object = parser.deserialize_map(Members)?;
        parser.end()?;
        Ok(object)
    }

    pub fn member(&self, key: &str) -> &Member {
        self.0.get(key).unwrap_or(&Member::Absent)
    }
}

struct Members;

impl<'de> Visitor<'de> for Members {
    type Value = Object;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON object")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Object, M::Error> {
        let mut members = BTreeMap::new();
        while let Some((key, value)) = map.next_entry::<String, Value>()? {
            members
                .entry(key)
                .and_modify(|m| *m = Member::Repeated)
                .or_insert(Member::One(value));
        }
        Ok(Object(members))
    }
}

#[cfg(test)]
mod tests {
    use super::{Member, Object};
    #[test]
    fn decoded_keys_are_local_to_the_object() {
        let obj =
            Object::parse(r#"{"n":null,"nested":{"k":1,"k":2},"k":3,"x":1,"\u0078":1,"x":2}"#)
                .unwrap();
        assert_eq!(obj.member("N"), &Member::Absent);
        assert_eq!(obj.member("n"), &Member::One(serde_json::Value::Null));
        assert_eq!(obj.member("x"), &Member::Repeated);
        assert_eq!(obj.member("k"), &Member::One(3.into()));
        for bad in [
            "[]",
            "42",
            "{} {}",
            r#"{"k":1,"unused":}"#,
            r#"{"k":1,"k":"\uD800"}"#,
        ] {
            assert!(Object::parse(bad).is_err(), "{bad}");
        }
    }
}
