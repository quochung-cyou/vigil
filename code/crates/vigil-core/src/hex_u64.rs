//! A u64 on the wire as 16 lower-case hex digits (`#[serde(with = "vigil_core::hex_u64")]`):
//! JSON readers cannot hold every u64 (JavaScript numbers stop at 2^53,
//! Postgres `bigint` at 2^63), and a random value needs every bit.

use serde::{de::Error, Deserialize, Deserializer, Serializer};

pub fn serialize<S: Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&format!("{v:016x}"))
}

pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    let s = String::deserialize(d)?;
    if s.len() != 16 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(D::Error::custom(format!("{s:?}: not 16 hex digits")));
    }
    u64::from_str_radix(&s, 16).map_err(D::Error::custom)
}

#[cfg(test)]
mod tests {
    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct N(#[serde(with = "super")] u64);

    #[test]
    fn every_u64_round_trips_as_16_hex_digits() {
        for v in [0, 1, u64::MAX, 0x8000_0000_0000_0000, 9_007_199_254_740_993] {
            let json = serde_json::to_string(&N(v)).unwrap();
            assert_eq!(json.len(), 18, "{json}");
            assert_eq!(serde_json::from_str::<N>(&json).unwrap(), N(v));
        }
        assert!(serde_json::from_str::<N>("\"12\"").is_err());
        assert!(serde_json::from_str::<N>("\"zzzzzzzzzzzzzzzz\"").is_err());
    }
}
