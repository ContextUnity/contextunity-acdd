//! Validated digest, content-class, and scrubber-version value types for `acdd-cas`.

use crate::error::CasError;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

const CAS_URI_PREFIX: &str = "cas://b3:";

/// Validated 64-character lowercase hexadecimal BLAKE3 digest of uncompressed plaintext.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CasDigest(String);

impl CasDigest {
    /// Computes the BLAKE3 digest of `bytes`.
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(blake3::hash(bytes).to_hex().to_string())
    }

    /// Parses a 64-character lowercase hexadecimal BLAKE3 digest.
    pub fn parse_hex(hex: &str) -> Result<Self, CasError> {
        let ok = hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !ok {
            return Err(CasError::InvalidDigest(
                "expected 64 lowercase hex digits".into(),
            ));
        }
        Ok(Self(hex.to_string()))
    }

    /// Parses a `cas://b3:<64-lowercase-hex>` URI.
    pub fn parse_uri(uri: &str) -> Result<Self, CasError> {
        let hex = uri.strip_prefix(CAS_URI_PREFIX).ok_or_else(|| {
            CasError::InvalidDigest(format!("expected '{CAS_URI_PREFIX}' prefix"))
        })?;
        Self::parse_hex(hex)
    }

    /// Formats this digest as a canonical `cas://b3:<hex>` URI.
    pub fn to_uri(&self) -> String {
        format!("{CAS_URI_PREFIX}{}", self.0)
    }

    /// Returns the validated 64-character lowercase hex representation.
    pub fn as_hex(&self) -> &str {
        &self.0
    }

    /// Returns the two-character fan-out shard directory prefix (`blobs/b3/<ab>/`).
    pub fn shard_prefix(&self) -> &str {
        &self.0[..2]
    }
}

impl fmt::Display for CasDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_uri())
    }
}

impl Serialize for CasDigest {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_uri())
    }
}

impl<'de> Deserialize<'de> for CasDigest {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::parse_uri(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

/// Content classification governing pre-hash scrubbing versus raw binary storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CasContentClass {
    /// Textual logs and transcripts scrubbed prior to BLAKE3 hashing.
    Stream,
    /// Binary overlays and bundles stored bit-identically without byte-level scrubbing.
    Opaque,
}

/// Validated non-empty scrubber rule-set version shared between `scrub/` and `receipt/`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScrubberVersion(String);

impl ScrubberVersion {
    /// Validates and constructs a non-empty, trimmed scrubber rule-set version.
    pub fn new(raw: &str) -> Result<Self, CasError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(CasError::InvalidInput(
                "scrubber version must not be empty".into(),
            ));
        }
        Ok(Self(trimmed.to_string()))
    }

    /// Returns the validated scrubber version string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ScrubberVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for ScrubberVersion {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ScrubberVersion {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::new(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}
