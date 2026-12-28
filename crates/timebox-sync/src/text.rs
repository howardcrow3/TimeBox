//! Bytes as text: base64url for machines, groups of easy letters for people.
use base64::prelude::{Engine, BASE64_URL_SAFE_NO_PAD};

use crate::{Error, Result};

/// No I, L, O or U, which are easy to misread.
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

pub fn encode(bytes: &[u8]) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(bytes)
}

pub fn decode(s: &str) -> Result<Vec<u8>> {
    BASE64_URL_SAFE_NO_PAD
        .decode(s)
        .map_err(|_| Error::Malformed)
}

/// Groups of four. Takes a multiple of five bytes.
pub fn groups(bytes: &[u8]) -> String {
    debug_assert!(bytes.len().is_multiple_of(5));
    let mut out = String::new();
    for five in bytes.chunks(5) {
        let n = five.iter().fold(0u64, |n, b| n << 8 | u64::from(*b));
        for i in (0..8).rev() {
            if out.len() % 5 == 4 {
                out.push('-');
            }
            out.push(char::from(LETTERS[(n >> (i * 5) & 31) as usize]));
        }
    }
    out
}

/// A code as a person types it: any case, spaces or dashes anywhere, and the usual mix-ups.
pub fn tidy(typed: &str) -> Result<String> {
    let mut out = String::new();
    for c in typed.chars().filter(|c| !c.is_whitespace() && *c != '-') {
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if !c.is_ascii() || !LETTERS.contains(&(c as u8)) {
            return Err(Error::Malformed);
        }
        if out.len() % 5 == 4 {
            out.push('-');
        }
        out.push(c);
    }
    Ok(out)
}

pub fn ungroup(typed: &str) -> Result<Vec<u8>> {
    let tidy = tidy(typed)?;
    let letters: Vec<u64> = tidy
        .bytes()
        .filter_map(|c| LETTERS.iter().position(|l| *l == c))
        .map(|n| n as u64)
        .collect();
    if !letters.len().is_multiple_of(8) {
        return Err(Error::Malformed);
    }
    let five = |c: &[u64]| c.iter().fold(0, |n, l| n << 5 | l).to_be_bytes();
    Ok(letters
        .chunks(8)
        .flat_map(|c| five(c)[3..].to_vec())
        .collect())
}

/// For serde: bytes of any length.
pub mod bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(b: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&super::encode(b))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        super::decode(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

pub mod key {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(b: &[u8; 32], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&super::encode(b))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 32], D::Error> {
        let bytes = super::decode(&String::deserialize(d)?).map_err(serde::de::Error::custom)?;
        bytes
            .try_into()
            .map_err(|_| serde::de::Error::custom("not 32 bytes"))
    }
}

pub(crate) mod keys {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    struct One(#[serde(with = "super::key")] [u8; 32]);

    pub fn serialize<S: Serializer>(k: &[[u8; 32]], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(k.iter().map(|k| One(*k)))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<[u8; 32]>, D::Error> {
        Ok(Vec::<One>::deserialize(d)?
            .into_iter()
            .map(|k| k.0)
            .collect())
    }
}
