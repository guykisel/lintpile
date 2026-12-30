//! Evidence for immediate members of a bounded JSON object. Serde decodes
//! keys before comparison. Nested values have ordinary JSON value semantics;
//! do not use them to establish uniqueness inside a child object.
use serde::de::{Deserializer, MapAccess, Visitor};
use serde_json::Value;
use std::{collections::BTreeMap, fmt};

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
