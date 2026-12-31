//! `code.claims` domain check and freshness evaluator inside `acdd-code`.

use super::super::codec::{
    observe_snapshot_identity_readonly, open_snapshot_if_present, storage_err,
};
use super::helpers::{format_salt, reader_generation};
use acdd_code::pipeline::effective_file_role_classifier;
use acdd_code::reader::codemap::SymbolDefiningPathMap;
use acdd_code::store::{source::LiveSource, LiveSourceOverlay};
use acdd_core::config::Adapter;
use acdd_core::errors::AcddError;
use acdd_core::ports::code_client::{SymbolClaimEntryWire, SymbolClaimWire};
use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq, FreshnessObservation};
use std::collections::HashMap;
use std::path::Path;

pub(super) fn observe_claims_freshness(
    _root: &Path,
    db: &Path,
    req: &DomainCheckReq,
) -> Result<FreshnessObservation, AcddError> {
    let (index_gen, overlay_salt) = observe_snapshot_identity_readonly(db, &req.worktree)?;
    let salt = format_salt(&index_gen, "", overlay_salt.as_ref());
    Ok(FreshnessObservation::Passed {
        index_generation: Some(index_gen),
        execution_digest_salt: Some(salt),
    })
}

pub(super) fn run_claims_check(
    _root: &Path,
    db: &Path,
    adapter: &Adapter,
    claims: &[SymbolClaimEntryWire],
    req: &DomainCheckReq,
) -> Result<DomainCheckOutcome, AcddError> {
    if claims.is_empty() {
        return Ok(DomainCheckOutcome::Passed {
            summary: "code.claims verified 0 symbol citation(s)".to_owned(),
            diagnostics: Vec::new(),
            execution_digest_salt: None,
        });
    }
    let snap = open_snapshot_if_present(db, &req.worktree)?;
    let Some(reader) = snap.reader else {
        let diagnostics: Vec<String> = claims
            .iter()
            .enumerate()
            .map(|(idx, entry)| match entry {
                SymbolClaimEntryWire::Malformed { reason } => {
                    format!("[CLAIM_HELD] [claim:{idx}] malformed symbol ({reason})")
                }
                SymbolClaimEntryWire::Valid(c) => {
                    format!(
                        "[CLAIM_HELD] [claim:{idx}] unresolved symbol '{}' (no index)",
                        c.raw
                    )
                }
            })
            .collect();
        return Ok(DomainCheckOutcome::Failed {
            summary: format!(
                "CLAIM_HELD: code-map.sqlite unavailable for {} symbol(s)",
                claims.len()
            ),
            diagnostics,
        });
    };
    let overlay = LiveSourceOverlay::with_roles(
        &req.worktree,
        adapter,
        effective_file_role_classifier(&req.worktree, adapter),
    );
    let mut explicit_paths: Vec<&str> = claims
        .iter()
        .filter_map(|e| match e {
            SymbolClaimEntryWire::Valid(c) => c.path.as_deref(),
            SymbolClaimEntryWire::Malformed { .. } => None,
        })
        .collect();
    explicit_paths.sort_unstable();
    explicit_paths.dedup();
    let mut indexed_digests = reader.file_digests(&explicit_paths).map_err(storage_err)?;
    let mut file_fresh: HashMap<String, bool> = HashMap::new();
    record_file_freshness(&mut file_fresh, &overlay, &indexed_digests, &explicit_paths);
    let queries: Vec<(Option<&str>, &str)> = claims
        .iter()
        .filter_map(|e| match e {
            SymbolClaimEntryWire::Malformed { .. } => None,
            SymbolClaimEntryWire::Valid(c) => {
                if c.path
                    .as_deref()
                    .is_some_and(|rel| !file_fresh.get(rel).copied().unwrap_or(false))
                {
                    return None;
                }
                Some((c.path.as_deref(), c.symbol.as_str()))
            }
        })
        .collect();
    let inspect_cache: SymbolDefiningPathMap<'_> =
        reader.resolve_symbol_defining_paths_batch(&queries);
    let mut def_paths: Vec<&str> = inspect_cache
        .values()
        .filter_map(|res| res.as_ref().ok()?.as_deref())
        .filter(|rel| !file_fresh.contains_key(*rel))
        .collect();
    def_paths.sort_unstable();
    def_paths.dedup();
    if !def_paths.is_empty() {
        indexed_digests.extend(reader.file_digests(&def_paths).map_err(storage_err)?);
        record_file_freshness(&mut file_fresh, &overlay, &indexed_digests, &def_paths);
    }
    let mut diagnostics = Vec::new();
    for (idx, entry) in claims.iter().enumerate() {
        match entry {
            SymbolClaimEntryWire::Malformed { reason } => {
                diagnostics.push(format!(
                    "[CLAIM_HELD] [claim:{idx}] malformed symbol ({reason})"
                ));
            }
            SymbolClaimEntryWire::Valid(claim) => {
                if let Some(diag) = check_single_claim(&file_fresh, &inspect_cache, idx, claim) {
                    diagnostics.push(diag);
                }
            }
        }
    }
    if diagnostics.is_empty() {
        let index_gen = reader_generation(Some(&reader));
        let salt = format_salt(&index_gen, "", snap.overlay_salt.as_ref());
        Ok(DomainCheckOutcome::Passed {
            summary: format!("code.claims verified {} symbol citation(s)", claims.len()),
            diagnostics: Vec::new(),
            execution_digest_salt: Some(salt),
        })
    } else {
        Ok(DomainCheckOutcome::Failed {
            summary: format!(
                "CLAIM_HELD: {} unverified symbol citation(s)",
                diagnostics.len()
            ),
            diagnostics,
        })
    }
}

fn record_file_freshness(
    file_fresh: &mut HashMap<String, bool>,
    overlay: &LiveSourceOverlay,
    digests: &HashMap<String, String>,
    paths: &[&str],
) {
    for &rel in paths {
        file_fresh.entry(rel.to_owned()).or_insert_with(|| {
            let indexed = digests.get(rel);
            let live_digest = overlay
                .read(rel)
                .ok() // allow-discard: unreadable or unindexed live file reports stale
                .map(|file: LiveSource| file.digest);
            indexed.is_some() && indexed == live_digest.as_ref()
        });
    }
}

fn check_single_claim<'a>(
    file_fresh: &HashMap<String, bool>,
    inspect_cache: &SymbolDefiningPathMap<'a>,
    idx: usize,
    claim: &'a SymbolClaimWire,
) -> Option<String> {
    if let Some(rel) = claim.path.as_deref() {
        if !file_fresh.get(rel).copied().unwrap_or(false) {
            return Some(format!(
                "[CLAIM_HELD] [claim:{idx}] stale code map for '{rel}' ('{}')",
                claim.raw
            ));
        }
    }
    match inspect_cache.get(&(claim.path.as_deref(), claim.symbol.as_str())) {
        None => Some(format!(
            "[CLAIM_HELD] [claim:{idx}] unresolved symbol '{}'",
            claim.raw
        )),
        Some(Err(err)) => Some(format!(
            "[CLAIM_HELD] [claim:{idx}] unresolved symbol '{}': {err}",
            claim.raw
        )),
        Some(Ok(None)) => Some(format!(
            "[CLAIM_HELD] [claim:{idx}] unresolved defining path for '{}'",
            claim.raw
        )),
        Some(Ok(Some(def_path)))
            if !file_fresh.get(def_path.as_str()).copied().unwrap_or(false) =>
        {
            Some(format!(
                "[CLAIM_HELD] [claim:{idx}] stale code map for '{def_path}' ('{}')",
                claim.raw
            ))
        }
        Some(Ok(Some(_))) => None,
    }
}
