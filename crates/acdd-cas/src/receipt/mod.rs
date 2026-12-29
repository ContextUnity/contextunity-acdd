//! `acdd.gate_receipt.v1` manifest codec, CAS store, and selective tail-chunk readers.

use crate::blob::BlobStore;
use crate::digest::{CasContentClass, CasDigest, ScrubberVersion};
use crate::error::CasError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Canonical schema version tag for `acdd.gate_receipt.v1` manifests.
pub const GATE_RECEIPT_V1_SCHEMA: &str = "acdd.gate_receipt.v1";

/// Maximum accepted serialized manifest size in bytes before JSON parsing.
const MAX_RECEIPT_BYTES: u64 = 1024 * 1024;

/// Ordered chunk digest lists separating raw operator logs from compact projections.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TranscriptStreams {
    #[serde(default)]
    pub raw: Vec<CasDigest>,
    #[serde(default)]
    pub compact: Vec<CasDigest>,
}

/// Closed selector for reading a single transcript track without cross-contamination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranscriptTrack {
    Raw,
    Compact,
}

/// Strict typed manifest for a completed gate receipt (`acdd.gate_receipt.v1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GateReceiptV1 {
    pub schema_version: String,
    pub scrubber_version: ScrubberVersion,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_diff: Option<CasDigest>,
    #[serde(default)]
    pub verify_output: Vec<CasDigest>,
    #[serde(default)]
    pub session_transcript_chunks: TranscriptStreams,
    #[serde(default)]
    pub sandbox_egress_audit: Vec<CasDigest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_epoch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at_utc: Option<String>,
}

impl GateReceiptV1 {
    /// Validates manifest schema invariants before persistence or consumption.
    pub fn validate(&self) -> Result<(), CasError> {
        if self.schema_version != GATE_RECEIPT_V1_SCHEMA {
            return Err(CasError::InvalidInput(format!(
                "unsupported schema_version '{}'; expected '{GATE_RECEIPT_V1_SCHEMA}'",
                self.schema_version
            )));
        }
        Ok(())
    }

    /// Validates and serializes this manifest as bounded JSON bytes.
    pub fn to_json_bytes(&self) -> Result<Vec<u8>, CasError> {
        self.validate()?;
        let bytes = serde_json::to_vec(self)
            .map_err(|e| CasError::InvalidInput(format!("corrupt receipt payload: {e}")))?;
        check_manifest_size(bytes.len())?;
        Ok(bytes)
    }

    /// Decodes and validates a manifest from size-bounded JSON bytes.
    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self, CasError> {
        check_manifest_size(bytes.len())?;
        let receipt: Self = serde_json::from_slice(bytes)
            .map_err(|e| CasError::InvalidInput(format!("corrupt receipt payload: {e}")))?;
        receipt.validate()?;
        Ok(receipt)
    }

    /// Returns all unique referenced chunk and artifact digests in deterministic order.
    pub fn referenced_digests(&self) -> Vec<CasDigest> {
        let mut unique = BTreeSet::new();
        unique.extend(self.task_diff.iter().cloned());
        unique.extend(self.verify_output.iter().cloned());
        unique.extend(self.session_transcript_chunks.raw.iter().cloned());
        unique.extend(self.session_transcript_chunks.compact.iter().cloned());
        unique.extend(self.sandbox_egress_audit.iter().cloned());
        unique.into_iter().collect()
    }
}

/// CAS-backed manifest persistence and selective O(tail) chunk reader.
#[derive(Clone)]
pub struct ReceiptStore {
    blobs: BlobStore,
}

impl ReceiptStore {
    /// Wraps a [`BlobStore`] to store, load, and selectively tail `GateReceiptV1` manifests.
    pub fn new(blobs: BlobStore) -> Self {
        Self { blobs }
    }

    /// Validates, encodes, and stores a manifest as an opaque blob in CAS.
    pub fn store_receipt(&self, receipt: &GateReceiptV1) -> Result<CasDigest, CasError> {
        let bytes = receipt.to_json_bytes()?;
        let (digest, _) = self.blobs.put(CasContentClass::Opaque, &bytes)?;
        Ok(digest)
    }

    /// Loads, size-bounds, decodes, and validates a manifest from CAS.
    pub fn load_receipt(&self, digest: &CasDigest) -> Result<GateReceiptV1, CasError> {
        let bytes = self.blobs.cat(digest)?;
        GateReceiptV1::from_json_bytes(&bytes)
    }

    /// Reads at most the last `max_chunks` chunks from `verify_output`.
    pub fn tail_verify_output(
        &self,
        receipt: &GateReceiptV1,
        max_chunks: usize,
    ) -> Result<Vec<u8>, CasError> {
        read_tail_chunks(&self.blobs, &receipt.verify_output, max_chunks)
    }

    /// Reads at most the last `max_chunks` chunks from the selected transcript track.
    pub fn tail_transcript(
        &self,
        receipt: &GateReceiptV1,
        track: TranscriptTrack,
        max_chunks: usize,
    ) -> Result<Vec<u8>, CasError> {
        let chunks = match track {
            TranscriptTrack::Raw => &receipt.session_transcript_chunks.raw,
            TranscriptTrack::Compact => &receipt.session_transcript_chunks.compact,
        };
        read_tail_chunks(&self.blobs, chunks, max_chunks)
    }
}

fn check_manifest_size(len: usize) -> Result<(), CasError> {
    let actual = len as u64;
    if actual > MAX_RECEIPT_BYTES {
        return Err(CasError::SizeLimitExceeded {
            actual,
            max: MAX_RECEIPT_BYTES,
        });
    }
    Ok(())
}

fn read_tail_chunks(
    blobs: &BlobStore,
    chunks: &[CasDigest],
    max_chunks: usize,
) -> Result<Vec<u8>, CasError> {
    if max_chunks == 0 || chunks.is_empty() {
        return Ok(Vec::new());
    }
    let start = chunks.len().saturating_sub(max_chunks);
    let mut out = Vec::new();
    for digest in &chunks[start..] {
        out.extend_from_slice(&blobs.cat(digest)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal() -> GateReceiptV1 {
        GateReceiptV1 {
            schema_version: GATE_RECEIPT_V1_SCHEMA.into(),
            scrubber_version: ScrubberVersion::new("v1").unwrap(),
            task_diff: None,
            verify_output: Vec::new(),
            session_transcript_chunks: TranscriptStreams::default(),
            sandbox_egress_audit: Vec::new(),
            config_epoch: None,
            created_at_utc: None,
        }
    }

    #[test]
    fn schema_validation_and_dedup_matrix() {
        let empty = minimal();
        let encoded = empty.to_json_bytes().unwrap();
        assert_eq!(GateReceiptV1::from_json_bytes(&encoded).unwrap(), empty);
        assert!(empty.referenced_digests().is_empty());

        let text = String::from_utf8(encoded).unwrap();
        assert!(!text.contains("config_epoch") && !text.contains("task_diff"));

        let d1 = CasDigest::from_bytes(b"diff");
        let d2 = CasDigest::from_bytes(b"verify");
        let d3 = CasDigest::from_bytes(b"raw");
        let d4 = CasDigest::from_bytes(b"compact");
        let d5 = CasDigest::from_bytes(b"audit");
        let full = GateReceiptV1 {
            task_diff: Some(d1.clone()),
            verify_output: vec![d2.clone(), d2.clone()],
            session_transcript_chunks: TranscriptStreams {
                raw: vec![d3.clone()],
                compact: vec![d4.clone()],
            },
            sandbox_egress_audit: vec![d5.clone(), d2.clone()],
            config_epoch: Some("epoch-7".into()),
            ..minimal()
        };
        let mut expected = vec![d1, d2, d3, d4, d5];
        expected.sort();
        assert_eq!(full.referenced_digests(), expected);

        let v2 = r#"{"schema_version":"acdd.gate_receipt.v2","scrubber_version":"v1"}"#;
        let bad_ver = r#"{"schema_version":"","scrubber_version":"v1"}"#;
        let extra =
            r#"{"schema_version":"acdd.gate_receipt.v1","scrubber_version":"v1","bogus":1}"#;
        let nested_extra = r#"{"schema_version":"acdd.gate_receipt.v1","scrubber_version":"v1","session_transcript_chunks":{"bogus":1}}"#;
        let bad_scrub = r#"{"schema_version":"acdd.gate_receipt.v1","scrubber_version":"  "}"#;
        let bad_dig = r#"{"schema_version":"acdd.gate_receipt.v1","scrubber_version":"v1","verify_output":["sha256:bad"]}"#;
        for payload in [v2, bad_ver, extra, nested_extra, bad_scrub, bad_dig] {
            assert!(matches!(
                GateReceiptV1::from_json_bytes(payload.as_bytes()),
                Err(CasError::InvalidInput(_))
            ));
        }

        let oversized = vec![b' '; usize::try_from(MAX_RECEIPT_BYTES).unwrap() + 1];
        assert!(matches!(
            GateReceiptV1::from_json_bytes(&oversized),
            Err(CasError::SizeLimitExceeded { .. })
        ));
    }
}
