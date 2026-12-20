//! Canonical JSON, byte estimation, and UTF-8 boundary primitives.

use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{self, Write};

/// Zero-allocation [`std::io::Write`] sink that counts serialized bytes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct JsonByteCounter(pub usize);

impl Write for JsonByteCounter {
    #[inline]
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 = self.0.saturating_add(buf.len());
        Ok(buf.len())
    }

    #[inline]
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn write_canonical_json_io<W: Write>(value: &Value, out: &mut W) -> io::Result<()> {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
            serde_json::to_writer(&mut *out, value).map_err(io::Error::other)
        }
        Value::Array(items) => {
            out.write_all(b"[")?;
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.write_all(b",")?;
                }
                write_canonical_json_io(item, out)?;
            }
            out.write_all(b"]")
        }
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by_key(|(a, _)| *a);
            out.write_all(b"{")?;
            for (idx, (key, val)) in entries.into_iter().enumerate() {
                if idx > 0 {
                    out.write_all(b",")?;
                }
                serde_json::to_writer(&mut *out, key).map_err(io::Error::other)?;
                out.write_all(b":")?;
                write_canonical_json_io(val, out)?;
            }
            out.write_all(b"}")
        }
    }
}

/// Serializes `value` as compact canonical JSON with recursively sorted object keys.
pub fn canonical_json_string(value: &Value) -> String {
    let mut buf = Vec::new();
    match write_canonical_json_io(value, &mut buf) {
        Ok(()) => String::from_utf8(buf).unwrap_or_default(),
        Err(_) => String::new(),
    }
}

/// Computes the lowercase hexadecimal SHA-256 digest of `value`'s canonical JSON form without allocating a string.
pub fn canonical_json_sha256(value: &Value) -> String {
    let mut hasher = Sha256::new();
    #[expect(
        clippy::let_underscore_must_use,
        reason = "SHA-256 hashing implements io::Write infallibly"
    )]
    let _ = write_canonical_json_io(value, &mut hasher); // allow-discard: Sha256 io::Write is infallible
    hex::encode(hasher.finalize())
}

/// Counts the compact JSON byte length of `val` without allocating a buffer.
pub fn estimate_json_bytes<T: Serialize + ?Sized>(val: &T) -> usize {
    let mut counter = JsonByteCounter(0);
    if serde_json::to_writer(&mut counter, val).is_ok() {
        counter.0
    } else {
        0
    }
}

/// Returns the largest byte index `<= max_bytes` (and `<= s.len()`) on a valid UTF-8 boundary.
#[inline]
pub fn utf8_floor_boundary(s: &str, max_bytes: usize) -> usize {
    let mut end = s.len().min(max_bytes);
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    end
}

/// Returns the trailing slice of `s` of at most `max_bytes` bytes aligned to a UTF-8 character boundary.
#[inline]
pub fn utf8_tail(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    if max_bytes == 0 {
        return "";
    }
    let mut start = s.len() - max_bytes;
    while start < s.len() && !s.is_char_boundary(start) {
        start += 1;
    }
    &s[start..]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::hash::sha256_hex;
    use serde_json::json;

    #[test]
    fn json_and_utf8_primitives_matrix() {
        let sample = json!({"b": [2, 1], "a": {"y": true, "x": "ok"}});
        assert_eq!(
            estimate_json_bytes(&sample),
            serde_json::to_vec(&sample).unwrap().len()
        );
        let reordered = json!({"a": {"x": "ok", "y": true}, "b": [2, 1]});
        assert_eq!(
            canonical_json_string(&sample),
            r#"{"a":{"x":"ok","y":true},"b":[2,1]}"#
        );
        assert_eq!(
            canonical_json_string(&sample),
            canonical_json_string(&reordered)
        );
        assert_eq!(
            canonical_json_sha256(&sample),
            canonical_json_sha256(&reordered)
        );
        assert_eq!(
            canonical_json_sha256(&sample),
            sha256_hex(canonical_json_string(&sample).as_bytes())
        );
        let utf8 = "a🦀b";
        for (max_bytes, expected_floor, expected_tail) in [
            (0, 0, ""),
            (1, 1, "b"),
            (2, 1, "b"),
            (4, 1, "b"),
            (5, 5, "🦀b"),
            (6, 6, "a🦀b"),
            (16, 6, "a🦀b"),
        ] {
            assert_eq!(
                utf8_floor_boundary(utf8, max_bytes),
                expected_floor,
                "floor {max_bytes}"
            );
            assert_eq!(
                utf8_tail(utf8, max_bytes),
                expected_tail,
                "tail {max_bytes}"
            );
        }
    }
}
