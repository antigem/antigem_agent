//! JSON for effectful arguments must not silently overwrite duplicate keys.
use antigem_contract::{Error, Result};
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::Value;

struct Unique(Value);
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Reader;
        impl<'de> Visitor<'de> for Reader {
            type Value = Unique;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("unique JSON keys")
            }
            fn visit_bool<E>(self, b: bool) -> std::result::Result<Unique, E> {
                Ok(Unique(b.into()))
            }
            fn visit_i64<E>(self, n: i64) -> std::result::Result<Unique, E> {
                Ok(Unique(n.into()))
            }
            fn visit_u64<E>(self, n: u64) -> std::result::Result<Unique, E> {
                Ok(Unique(n.into()))
            }
            fn visit_f64<E>(self, n: f64) -> std::result::Result<Unique, E> {
                Ok(Unique(n.into()))
            }
            fn visit_str<E>(self, s: &str) -> std::result::Result<Unique, E> {
                Ok(Unique(s.into()))
            }
            fn visit_unit<E>(self) -> std::result::Result<Unique, E> {
                Ok(Unique(Value::Null))
            }
            fn visit_map<M: MapAccess<'de>>(
                self,
                mut entries: M,
            ) -> std::result::Result<Unique, M::Error> {
                let mut map = serde_json::Map::new();
                while let Some((k, Unique(v))) = entries.next_entry::<String, Unique>()? {
                    if map.insert(k, v).is_some() {
                        return Err(de::Error::custom("duplicate key"));
                    }
                }
                Ok(Unique(Value::Object(map)))
            }
            fn visit_seq<S: SeqAccess<'de>>(
                self,
                mut seq: S,
            ) -> std::result::Result<Unique, S::Error> {
                let mut items = vec![];
                while let Some(Unique(v)) = seq.next_element()? {
                    items.push(v)
                }
                Ok(Unique(Value::Array(items)))
            }
        }
        d.deserialize_any(Reader)
    }
}
pub fn parse(data: &[u8]) -> Result<Value> {
    // Bound structural expansion as well as input bytes. Account for tiny
    // array elements and object keys before allocating the serde tree.
    let mut quoted = false;
    let mut escaped = false;
    let mut nodes = 0;
    for &b in data {
        if escaped {
            escaped = false;
            continue;
        }
        if quoted && b == b'\\' {
            escaped = true;
            continue;
        }
        if b == b'"' {
            quoted = !quoted;
            continue;
        }
        if !quoted && matches!(b, b'[' | b'{' | b',' | b':') {
            nodes += 1;
            if nodes > 16384 {
                return Err(Error::TooLarge);
            }
        }
    }
    serde_json::from_slice::<Unique>(data)
        .map(|v| v.0)
        .map_err(|_| Error::Protocol)
}
