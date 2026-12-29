//! Grace-TTL + active-lease GC engine and emergency `shred`.

use crate::blob::{BlobEntry, BlobStore};
use crate::digest::CasDigest;
use crate::error::CasError;
use crate::lease::LeaseReaper;
use crate::pin::PinRegistry;
use crate::receipt::ReceiptStore;
use acdd_core::platform::clock::Clock;
use std::collections::BTreeSet;
use std::sync::Arc;

/// Controls whether emergency `shred` refuses pinned targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShredPolicy {
    /// Reject shredding directly or transitively pinned blobs.
    RespectPins,
    /// Physically unlink even pinned blobs and prune any direct pin entry.
    Force,
}

/// Quota, grace-TTL, and in-memory protection parameters for [`GcEngine::collect_garbage`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GcPolicy {
    /// Target maximum aggregate compressed blob size in bytes.
    pub max_size_bytes: u64,
    /// Minimum age since last `put`/refresh mtime before a blob is eligible for eviction.
    pub grace_ttl_ms: u64,
    /// Additional in-memory protected digests (for example in-flight transfer leases).
    pub extra_protected: BTreeSet<CasDigest>,
}

/// Telemetry returned by [`GcEngine::collect_garbage`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GcReport {
    pub scanned: usize,
    pub bytes_before: u64,
    pub bytes_after: u64,
    pub evicted: Vec<CasDigest>,
    pub protected_pinned: usize,
    pub protected_leased: usize,
    pub protected_extra: usize,
    pub protected_grace: usize,
}

/// Clock-driven deterministic garbage collector and emergency physical blob shredder.
///
/// Crate lock order: `pins/.lock` -> `leases/.lifecycle.lock` -> `<root>/.cas.lock`.
#[derive(Clone)]
pub struct GcEngine {
    blobs: BlobStore,
    receipts: ReceiptStore,
    leases: LeaseReaper,
    pins: PinRegistry,
    clock: Arc<dyn Clock>,
}

impl GcEngine {
    /// Constructs a [`GcEngine`] over the canonical store, receipt, lease, and pin owners.
    pub fn new(
        blobs: BlobStore,
        receipts: ReceiptStore,
        leases: LeaseReaper,
        pins: PinRegistry,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            blobs,
            receipts,
            leases,
            pins,
            clock,
        }
    }

    /// Evicts oldest unpinned, unleased blobs outside grace-TTL until `bytes_after <= max_size_bytes`.
    pub fn collect_garbage(&self, policy: &GcPolicy) -> Result<GcReport, CasError> {
        self.pins
            .with_reachable_digests_locked(&self.receipts, |pinned| {
                self.leases
                    .with_lifecycle_lock(|| self.collect_garbage_locked(pinned, policy))
            })
    }

    fn collect_garbage_locked(
        &self,
        pinned: &BTreeSet<CasDigest>,
        policy: &GcPolicy,
    ) -> Result<GcReport, CasError> {
        let now = self.clock.unix_epoch_ms();
        let leased = self.leases.active_lease_digests()?;
        let entries = self.blobs.list_blobs()?;
        let cutoff = now.checked_sub(u128::from(policy.grace_ttl_ms));

        let mut report = GcReport {
            scanned: entries.len(),
            ..GcReport::default()
        };
        let mut candidates: Vec<BlobEntry> = Vec::new();
        for entry in entries {
            report.bytes_before = report.bytes_before.saturating_add(entry.compressed_len);
            if pinned.contains(&entry.digest) {
                report.protected_pinned += 1;
            } else if leased.contains(&entry.digest) {
                report.protected_leased += 1;
            } else if policy.extra_protected.contains(&entry.digest) {
                report.protected_extra += 1;
            } else if cutoff.is_none_or(|c| entry.mtime_unix_ms > c) {
                report.protected_grace += 1;
            } else {
                candidates.push(entry);
            }
        }
        report.bytes_after = report.bytes_before;
        if report.bytes_after <= policy.max_size_bytes {
            return Ok(report);
        }
        let Some(cutoff_ms) = cutoff else {
            return Ok(report);
        };

        candidates.sort_by(|a, b| {
            a.mtime_unix_ms
                .cmp(&b.mtime_unix_ms)
                .then_with(|| a.digest.cmp(&b.digest))
        });
        for candidate in candidates {
            if report.bytes_after <= policy.max_size_bytes {
                break;
            }
            if self
                .blobs
                .remove_blob_if_older_than(&candidate.digest, cutoff_ms)?
            {
                report.bytes_after = report.bytes_after.saturating_sub(candidate.compressed_len);
                report.evicted.push(candidate.digest);
            } else if self.blobs.blob_metadata(&candidate.digest)?.is_some() {
                report.protected_grace += 1;
            } else {
                report.bytes_after = report.bytes_after.saturating_sub(candidate.compressed_len);
            }
        }
        Ok(report)
    }

    /// Physically removes `digest` via [`BlobStore::remove_blob`], respecting pins unless forced.
    /// Returns `true` if a blob was unlinked or `false` if it was already absent.
    pub fn shred(&self, digest: &CasDigest, policy: ShredPolicy) -> Result<bool, CasError> {
        if policy == ShredPolicy::RespectPins {
            return self
                .pins
                .with_reachable_digests_locked(&self.receipts, |pinned| {
                    if pinned.contains(digest) {
                        return Err(CasError::InvalidInput(format!("blob is pinned: {digest}")));
                    }
                    self.blobs.remove_blob(digest)
                });
        }
        let removed = self.blobs.remove_blob(digest)?;
        self.pins.unpin(digest)?;
        Ok(removed)
    }
}
