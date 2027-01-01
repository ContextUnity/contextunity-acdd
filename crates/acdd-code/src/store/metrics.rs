//! Atomic `.acdd/codemap-metrics.json` publication for cold build and delta persistence.

use acdd_core::config::epoch::ConfigEpoch;
use acdd_core::config::versions::{SchemaVersionRegistry, SchemaVersionSkew};
use acdd_core::fs::confined_dir::ConfinedDir;
use anyhow::{Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Relative workspace path of the published codemap metrics snapshot.
pub(crate) const CODEMAP_METRICS_REL_PATH: &str = ".acdd/codemap-metrics.json";
/// Advisory durability policy for regenerable `.acdd/codemap-metrics.json` sidecars.
const METRICS_DURABILITY: acdd_core::fs::atomic::WriteDurability =
    acdd_core::fs::atomic::WriteDurability::AtomicRename;

/// Typed snapshot persisted atomically after cold build or delta publication.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct CodemapMetrics {
    pub(crate) schema_version: u32,
    pub(crate) output_root: String,
    pub(crate) config_epoch: String,
    pub(crate) build_mode: String,
    pub(crate) files: u64,
    pub(crate) elapsed_ms: f64,
}

impl CodemapMetrics {
    /// Builds a typed snapshot from completed build telemetry and current workspace config epoch.
    pub(crate) fn new(
        root: &Path,
        build_mode: &str,
        output_root: String,
        files: u64,
        elapsed_ms: f64,
    ) -> Result<Self> {
        let epoch = ConfigEpoch::compute(root)
            .with_context(|| format!("compute config epoch for {}", root.display()))?;
        Ok(Self {
            schema_version: SchemaVersionRegistry::CODEMAP_METRICS_SCHEMA_VERSION,
            output_root,
            config_epoch: epoch.as_str().to_owned(),
            build_mode: build_mode.to_owned(),
            files,
            elapsed_ms,
        })
    }

    /// Builds a snapshot from a completed build/delta report and current workspace config epoch.
    pub(crate) fn from_report(root: &Path, build_mode: &str, report: &Value) -> Result<Self> {
        let output_root = report["output_root"]
            .as_str()
            .context("missing output_root in build report")?;
        Self::new(
            root,
            build_mode,
            output_root.to_owned(),
            report["files"].as_u64().unwrap_or(0),
            report["elapsed_ms"].as_f64().unwrap_or(0.0),
        )
    }
}

fn validate_metrics_version(version: u32) -> Result<()> {
    if version != SchemaVersionRegistry::CODEMAP_METRICS_SCHEMA_VERSION {
        return Err(SchemaVersionSkew {
            artifact: "codemap_metrics",
            found: version.to_string(),
            expected: "1",
        }
        .into_acdd_error()
        .into());
    }
    Ok(())
}

/// Validates and atomically writes `.acdd/codemap-metrics.json` with `O_NOFOLLOW` confinement.
pub(crate) fn publish_codemap_metrics(root: &Path, metrics: &CodemapMetrics) -> Result<PathBuf> {
    validate_metrics_version(metrics.schema_version)?;
    let dir = ConfinedDir::open(root)?;
    dir.ensure_dir(".acdd")?;
    let bytes = serde_json::to_vec_pretty(metrics)?;
    Ok(dir.atomic_write_with_durability(
        CODEMAP_METRICS_REL_PATH,
        &bytes,
        0o600,
        METRICS_DURABILITY,
    )?)
}

/// Extracts and atomically publishes `.acdd/codemap-metrics.json` from a build/delta report.
pub(crate) fn emit_metrics_from_report(
    root: &Path,
    build_mode: &str,
    report: &Value,
) -> Result<()> {
    let metrics = CodemapMetrics::from_report(root, build_mode, report)?;
    publish_codemap_metrics(root, &metrics).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codemap_metrics_rejects_unknown_fields() {
        let valid = serde_json::json!({
            "schema_version": SchemaVersionRegistry::CODEMAP_METRICS_SCHEMA_VERSION,
            "output_root": "abc123",
            "config_epoch": "deadbeef",
            "build_mode": "Cold",
            "files": 3,
            "elapsed_ms": 12.5,
        });
        let parsed: CodemapMetrics = serde_json::from_value(valid.clone()).expect("valid");
        assert_eq!(parsed.files, 3);
        let mut extra = valid;
        extra["unexpected"] = serde_json::json!(true);
        assert!(serde_json::from_value::<CodemapMetrics>(extra).is_err());
        let mut skewed = parsed;
        skewed.schema_version = 999;
        let err = publish_codemap_metrics(Path::new("/nonexistent-acdd-metrics-test"), &skewed)
            .expect_err("skewed version must fail before opening dir");
        assert!(format!("{err:#}").contains("SCHEMA_VERSION_SKEW"));
        assert_eq!(
            METRICS_DURABILITY,
            acdd_core::fs::atomic::WriteDurability::AtomicRename
        );
    }
}
