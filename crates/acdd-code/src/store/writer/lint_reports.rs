//! Persisted lint reports: derived JSON sidecars of the index database, keyed by the lint report cache key, that
//! later `acdd lint` and `code_map_lint` processes reuse (index build output under ADR 0006).

use super::super::cache::suffix;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Reports rotate through this many sidecar slots, chosen by key.
const SLOTS: u8 = 4;
const SUPERSET_SLOT: &str = "superset";
const MAX_BYTES: u64 = 64 << 20;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sidecar<T> {
    version: u32,
    key: String,
    report: T,
}

/// Best-effort write of a keyed report payload to an explicit sidecar slot path.
pub(crate) fn store_at<T: Serialize>(path: &Path, key: &str, report: &T) {
    let payload = Sidecar {
        version: 1,
        key: key.to_owned(),
        report,
    };
    if let Ok(bytes) = serde_json::to_vec(&payload) {
        acdd_core::fs::atomic::atomic_write(path, &bytes, false).ok(); // allow-discard: best-effort sidecar cache write; report already computed
    }
}

/// The sidecar slot path of `key` beside `db`, plus its report when `read` and the slot holds `key`'s report
/// (read only: a miss never evaluates or writes).
pub(crate) fn sidecar<T: DeserializeOwned>(
    db: &Path,
    key: &str,
    read: bool,
) -> (PathBuf, Option<T>) {
    let slot = key.bytes().next().unwrap_or(0) % SLOTS;
    sidecar_in_slot(db, key, &slot.to_string(), read)
}

/// The dedicated superset sidecar slot beside `db`, isolated from narrower rotating report slots
/// (`INV-LINT-CACHE-SUPERSET-SLICING`).
pub(crate) fn sidecar_superset<T: DeserializeOwned>(
    db: &Path,
    key: &str,
    read: bool,
) -> (PathBuf, Option<T>) {
    sidecar_in_slot(db, key, SUPERSET_SLOT, read)
}

fn sidecar_in_slot<T: DeserializeOwned>(
    db: &Path,
    key: &str,
    slot_name: &str,
    read: bool,
) -> (PathBuf, Option<T>) {
    let path = suffix(db, &format!(".lint-report-{slot_name}.json"));
    let report = read.then(|| {
        let (parent, name) = (path.parent()?, path.file_name()?);
        let file =
            acdd_core::fs::confined_io::open_confined_regular_readonly(parent, Path::new(name));
        let mut bytes = Vec::new();
        file.ok()?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        let within = u64::try_from(bytes.len()).is_ok_and(|len| len <= MAX_BYTES);
        let sidecar: Sidecar<T> = serde_json::from_slice(&bytes).ok().filter(|_| within)?;
        (sidecar.version == 1 && sidecar.key == key).then_some(sidecar.report)
    });
    (path, report.flatten())
}
