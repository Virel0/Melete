//! The API contract names everything once: a name given twice in one object keeps only the last,
//! so a schema added under a name in use would quietly replace, or be replaced by, another.

use std::collections::HashSet;
use std::fmt;

use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};

const CONTRACT: &str = include_str!("../src/api/openapi.json");

/// Reads any JSON, failing at an object that names something twice.
struct NamedOnce;

impl<'de> Deserialize<'de> for NamedOnce {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        from.deserialize_any(Reader)
    }
}

struct Reader;

impl<'de> Visitor<'de> for Reader {
    type Value = NamedOnce;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<NamedOnce, A::Error> {
        let mut seen = HashSet::new();
        while let Some(name) = map.next_key::<String>()? {
            if seen.contains(&name) {
                let twice = format!("{name} is named twice");
                return Err(serde::de::Error::custom(twice));
            }
            seen.insert(name);
            map.next_value::<NamedOnce>()?;
        }
        Ok(NamedOnce)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<NamedOnce, A::Error> {
        while seq.next_element::<NamedOnce>()?.is_some() {}
        Ok(NamedOnce)
    }

    fn visit_bool<E>(self, _: bool) -> Result<NamedOnce, E> {
        Ok(NamedOnce)
    }

    fn visit_i64<E>(self, _: i64) -> Result<NamedOnce, E> {
        Ok(NamedOnce)
    }

    fn visit_u64<E>(self, _: u64) -> Result<NamedOnce, E> {
        Ok(NamedOnce)
    }

    fn visit_f64<E>(self, _: f64) -> Result<NamedOnce, E> {
        Ok(NamedOnce)
    }

    fn visit_str<E>(self, _: &str) -> Result<NamedOnce, E> {
        Ok(NamedOnce)
    }

    fn visit_unit<E>(self) -> Result<NamedOnce, E> {
        Ok(NamedOnce)
    }
}

#[test]
fn the_contract_names_everything_once() {
    if let Err(err) = serde_json::from_str::<NamedOnce>(CONTRACT) {
        panic!("src/api/openapi.json: {err}");
    }
    assert!(serde_json::from_str::<NamedOnce>(r#"{"a": [{"b": 1, "b": 2}]}"#).is_err());
}
