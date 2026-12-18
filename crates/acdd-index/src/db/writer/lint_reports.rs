//! Persisted lint reports: derived JSON sidecars of the index database, keyed by the lint report cache key, that
//! later `acdd lint` and `code_map_lint` processes reuse (index build output under ADR 0006).

use super::super::cache::suffix;
use anyhow::Result;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::Read;
use std::path::Path;

/// Reports rotate through this many sidecar slots, chosen by key.
const SLOTS: u8 = 4;
const MAX_BYTES: u64 = 64 << 20;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sidecar<T> {
    version: u32,
    key: String,
    report: T,
}

/// The report persisted beside `db` under `key` unless `refresh`; otherwise `evaluate`s and persists it.
///
/// A sidecar that is absent, not a regular file, oversized, corrupt, or another key's is a miss. Persisting is best
/// effort: an unwritable index directory only loses reuse by later processes.
pub(crate) fn load_or_store<T: Serialize + DeserializeOwned>(
    db: &Path,
    key: &str,
    refresh: bool,
    evaluate: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let slot = key.bytes().next().unwrap_or(0) % SLOTS;
    let path = suffix(db, &format!(".lint-report-{slot}.json"));
    if let Some(report) = (!refresh).then(|| load(&path, key)).flatten() {
        return Ok(report);
    }
    let report = evaluate()?;
    let sidecar = Sidecar {
        version: 1,
        key: key.to_owned(),
        report: &report,
    };
    if let Ok(bytes) = serde_json::to_vec(&sidecar) {
        acdd_core::fs::atomic::atomic_write(&path, &bytes, false).ok();
    }
    Ok(report)
}

fn load<T: DeserializeOwned>(path: &Path, key: &str) -> Option<T> {
    let (parent, name) = (path.parent()?, path.file_name()?);
    let file = acdd_core::fs::confined_io::open_confined_regular_readonly(parent, Path::new(name));
    let mut bytes = Vec::new();
    file.ok()?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    let within = u64::try_from(bytes.len()).is_ok_and(|len| len <= MAX_BYTES);
    let sidecar: Sidecar<T> = serde_json::from_slice(&bytes).ok().filter(|_| within)?;
    (sidecar.version == 1 && sidecar.key == key).then_some(sidecar.report)
}
