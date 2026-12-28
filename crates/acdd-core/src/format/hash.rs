//! Deterministic SHA-256 and FNV hashing primitives.

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io;

/// Computes the deterministic FNV-1a 64-bit hash used for indexed identifiers.
#[inline]
pub fn stable_hash64(value: &str) -> i64 {
    value
        .as_bytes()
        .iter()
        .fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        })
        .cast_signed()
}

/// Computes the raw 32-byte SHA-256 digest of `data`.
#[inline]
pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

/// Computes the lowercase hexadecimal SHA-256 digest of `data`.
#[inline]
pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(sha256_bytes(data))
}

/// Streams `reader` into a SHA-256 digest without buffering the entire input in memory.
pub(crate) fn sha256_reader<R: io::Read>(reader: &mut R) -> io::Result<[u8; 32]> {
    let mut hasher = Sha256::new();
    io::copy(reader, &mut hasher)?;
    Ok(hasher.finalize().into())
}

/// Streams `val` directly as compact JSON into a lowercase hexadecimal SHA-256 digest.
pub fn sha256_serde_json_hex<T: Serialize + ?Sized>(val: &T) -> serde_json::Result<String> {
    let mut hasher = Sha256::new();
    serde_json::to_writer(&mut hasher, val)?;
    Ok(hex::encode(hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hash_primitives_matrix() {
        for (input, expected) in [
            ("", 0xcbf29ce484222325_u64),
            ("a", 0xaf63dc4c8601ec8c),
            ("hello", 0xa430d84680aabd0b),
        ] {
            assert_eq!(stable_hash64(input).cast_unsigned(), expected, "{input:?}");
        }
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(hex::encode(sha256_bytes(b"abc")), sha256_hex(b"abc"));
        let sample = json!({"b": [2, 1], "a": {"y": true, "x": "ok"}});
        let expected_vec = serde_json::to_vec(&sample).unwrap();
        assert_eq!(
            sha256_serde_json_hex(&sample).unwrap(),
            sha256_hex(&expected_vec)
        );
    }
}
