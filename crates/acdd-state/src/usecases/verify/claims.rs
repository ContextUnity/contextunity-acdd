//! Universal, collection-agnostic `ClaimGrounder` verifying file, line-span, symbol, commit,
//! blackboard, and Spec citations against the candidate tree, `acdd_core::git`, and `code.claims`.

use crate::store::traits::StateBackend;
use crate::usecases::config::StateEngineConfig;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::fs::confined_io::{checked_child, read_confined_utf8};
use acdd_core::fs::workspace_paths::is_normalized_relative;
use acdd_core::git::git_commits_in_head_ancestry;
use acdd_core::ports::{CompositeDomainProvider, DomainCheckOutcome, DomainCheckReq};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

/// One citation that failed deterministic grounding and is quarantined as `held`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HeldClaim {
    pub(crate) source: String,
    pub(crate) citation: String,
    pub(crate) reason: String,
}

/// Shared grounding context for Spec collection items and `custom_evidence` review contours.
pub(crate) struct ClaimGrounder<'a> {
    pub(crate) worktree: &'a Path,
    pub(crate) provider: &'a CompositeDomainProvider,
    pub(crate) check_req: &'a DomainCheckReq,
    pub(crate) known_blackboard_ids: &'a HashSet<i64>,
    pub(crate) specs_by_id: &'a BTreeMap<String, BTreeSet<String>>,
}

/// Whether `trimmed` is syntactically a blackboard or numeric citation (`#<id>`, `blackboard#<id>`).
pub(crate) fn is_blackboard_citation(trimmed: &str) -> bool {
    trimmed.starts_with('#')
        || trimmed.starts_with("blackboard#")
        || trimmed.starts_with('+')
        || trimmed.starts_with('-')
        || (!trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_digit()))
}

impl ClaimGrounder<'_> {
    /// Ground every `(source_label, raw_citation)` pair, returning all held claims with reasons.
    pub(crate) fn ground_all(&self, claims: &[(String, String)]) -> Vec<HeldClaim> {
        let mut held = Vec::new();
        let mut symbol_batch: Vec<(usize, Option<String>, String)> = Vec::new();
        let mut symbol_sources: Vec<(String, String)> = Vec::new();
        let mut commit_batch: Vec<(&str, &str, &str)> = Vec::new();

        for (source, raw) in claims {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                held.push(held_claim(source, raw, "empty citation"));
            } else if is_blackboard_citation(trimmed) {
                if !self.check_blackboard(trimmed) {
                    held.push(held_claim(source, raw, "blackboard entry not found in run"));
                }
            } else if let Some(oid) = trimmed
                .strip_prefix("commit:")
                .or_else(|| trimmed.strip_prefix("git:"))
            {
                let oid = oid.trim();
                if !(4..=40).contains(&oid.len()) || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
                    held.push(held_claim(
                        source,
                        raw,
                        &format!("invalid commit OID '{oid}'"),
                    ));
                } else {
                    commit_batch.push((source, raw, oid));
                }
            } else if let Some((path, symbol)) = parse_symbol_citation(trimmed) {
                let idx = symbol_sources.len();
                symbol_sources.push((source.clone(), raw.clone()));
                symbol_batch.push((idx, path, symbol));
            } else if let Some(reason) = self.check_spec_or_file_span(trimmed) {
                held.push(held_claim(source, raw, &reason));
            }
        }

        if !commit_batch.is_empty() {
            self.ground_commit_batch(&commit_batch, &mut held);
        }
        if !symbol_batch.is_empty() {
            self.ground_symbol_batch(&symbol_batch, &symbol_sources, &mut held);
        }
        held
    }

    fn ground_commit_batch(&self, commit_batch: &[(&str, &str, &str)], held: &mut Vec<HeldClaim>) {
        let oids: Vec<&str> = commit_batch.iter().map(|(_, _, oid)| *oid).collect();
        let ancestors = match git_commits_in_head_ancestry(self.worktree, &oids) {
            Ok(set) => set,
            Err(err) => {
                for &(source, raw, oid) in commit_batch {
                    held.push(held_claim(
                        source,
                        raw,
                        &format!("failed to verify commit '{oid}': {err}"),
                    ));
                }
                return;
            }
        };
        for &(source, raw, oid) in commit_batch {
            if !ancestors.contains(oid) {
                held.push(held_claim(
                    source,
                    raw,
                    &format!("commit '{oid}' is not in candidate ancestry"),
                ));
            }
        }
    }

    fn check_blackboard(&self, trimmed: &str) -> bool {
        let digits = trimmed
            .strip_prefix("blackboard#")
            .or_else(|| trimmed.strip_prefix('#'))
            .unwrap_or(trimmed);
        (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
            .then(|| digits.parse::<i64>().ok())
            .flatten()
            .is_some_and(|id| id > 0 && self.known_blackboard_ids.contains(&id))
    }

    fn check_spec_or_file_span(&self, trimmed: &str) -> Option<String> {
        let file_part = match trimmed.split_once('#') {
            Some((spec_id, item_ref)) => {
                if spec_id.is_empty() || item_ref.is_empty() {
                    return Some("malformed spec or file citation".to_owned());
                }
                if self
                    .specs_by_id
                    .get(spec_id)
                    .is_some_and(|items| items.contains(item_ref))
                {
                    return None;
                }
                spec_id
            }
            None => {
                if self.specs_by_id.contains_key(trimmed) {
                    return None;
                }
                trimmed
            }
        };

        let (rel, span) = parse_file_span(file_part);
        if rel.contains('\\') || !is_normalized_relative(Path::new(rel)) {
            return Some(format!("file path '{rel}' escapes workspace confinement"));
        }
        let Ok(abs) = checked_child(self.worktree, Path::new(rel)) else {
            return Some(format!("file path '{rel}' escapes workspace confinement"));
        };
        if !std::fs::symlink_metadata(&abs).is_ok_and(|m| m.file_type().is_file()) {
            return Some(format!("file '{rel}' not found in candidate tree"));
        }
        if let Some((start, end)) = span {
            let Ok(text) = read_confined_utf8(self.worktree, Path::new(rel)) else {
                return Some(format!("file '{rel}' could not be read for line span"));
            };
            let total_lines = text.lines().count();
            if start == 0 || end < start || end > total_lines {
                return Some(format!(
                    "line span {start}-{end} out of bounds for '{rel}' ({total_lines} lines)"
                ));
            }
        }
        None
    }

    fn ground_symbol_batch(
        &self,
        batch: &[(usize, Option<String>, String)],
        sources: &[(String, String)],
        held: &mut Vec<HeldClaim>,
    ) {
        let payload = serde_json::to_value(CodeClaimsPayload {
            symbols: batch
                .iter()
                .map(|(_, path, sym)| match path {
                    Some(p) => SymbolClaimArg::Scoped {
                        path: p,
                        symbol: sym,
                    },
                    None => SymbolClaimArg::Bare(sym),
                })
                .collect(),
        })
        .unwrap_or(Value::Null);
        match self
            .provider
            .run_check("code.claims", &payload, self.check_req)
        {
            Ok(DomainCheckOutcome::Passed { .. }) => {}
            Ok(DomainCheckOutcome::Failed {
                summary,
                diagnostics,
            }) => {
                let mut by_idx: BTreeMap<usize, &str> = BTreeMap::new();
                let mut unmatched = false;
                for diag in &diagnostics {
                    match parse_claim_diag_index(diag).filter(|&i| i < batch.len()) {
                        Some(i) => {
                            by_idx.insert(i, diag.as_str());
                        }
                        None => unmatched = true,
                    }
                }
                let hold_all = unmatched || by_idx.is_empty();
                for (pos, (idx, _, _)) in batch.iter().enumerate() {
                    if let Some(reason) = by_idx
                        .get(&pos)
                        .copied()
                        .or(hold_all.then_some(summary.as_str()))
                    {
                        let (source, raw) = &sources[*idx];
                        held.push(held_claim(source, raw, reason));
                    }
                }
            }
            Err(err) => {
                let reason = format!("code.claims check errored: {err}");
                for (idx, _, _) in batch {
                    let (source, raw) = &sources[*idx];
                    held.push(held_claim(source, raw, &reason));
                }
            }
        }
    }
}

#[derive(Serialize)]
struct CodeClaimsPayload<'a> {
    symbols: Vec<SymbolClaimArg<'a>>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum SymbolClaimArg<'a> {
    Scoped { path: &'a str, symbol: &'a str },
    Bare(&'a str),
}

fn parse_claim_diag_index(diag: &str) -> Option<usize> {
    let rest = diag
        .strip_prefix("[CLAIM_HELD] [claim:")
        .or_else(|| diag.strip_prefix("[claim:"))?;
    let (digits, _) = rest.split_once(']')?;
    digits.parse::<usize>().ok()
}

pub(crate) fn held_claim(source: &str, citation: &str, reason: &str) -> HeldClaim {
    HeldClaim {
        source: source.to_owned(),
        citation: citation.to_owned(),
        reason: reason.to_owned(),
    }
}

fn parse_symbol_citation(trimmed: &str) -> Option<(Option<String>, String)> {
    if let Some(sym) = trimmed
        .strip_prefix("sym:")
        .or_else(|| trimmed.strip_prefix("symbol:"))
    {
        let s = sym.trim();
        return (!s.is_empty()).then(|| match s.split_once("::") {
            Some((left, right)) if looks_like_file_path(left) && !right.is_empty() => {
                (Some(left.to_owned()), right.to_owned())
            }
            _ => (None, s.to_owned()),
        });
    }
    if let Some((left, right)) = trimmed.split_once("::") {
        if looks_like_file_path(left) && !right.is_empty() {
            return Some((Some(left.to_owned()), right.to_owned()));
        }
    }
    None
}

fn looks_like_file_path(s: &str) -> bool {
    s.contains('/') || s.contains('.')
}

fn parse_file_span(file_part: &str) -> (&str, Option<(usize, usize)>) {
    let Some((path, suffix)) = file_part.rsplit_once(':') else {
        return (file_part, None);
    };
    let clean = suffix.strip_prefix('L').unwrap_or(suffix);
    let parsed = match clean.split_once('-') {
        Some((s, e)) => {
            let start = s.parse::<usize>().ok();
            let end = e.strip_prefix('L').unwrap_or(e).parse::<usize>().ok();
            start.zip(end)
        }
        None => clean.parse::<usize>().ok().map(|line| (line, line)),
    };
    match parsed {
        Some(span) if !path.is_empty() => (path, Some(span)),
        _ => (file_part, None),
    }
}

/// Ground cited symbols, files, spans, commits, blackboard IDs, and spec refs in `custom_evidence`.
pub(crate) fn ground_custom_evidence(
    config: &StateEngineConfig,
    backend: &dyn StateBackend,
    provider: &CompositeDomainProvider,
    check_req: &DomainCheckReq,
    evidence: &Value,
) -> Result<(), AcddError> {
    let mut claims = Vec::new();
    let mut held = Vec::new();
    collect_custom_evidence_claims(evidence, "", &mut claims, &mut held);
    if !claims.is_empty() {
        let (known_ids, specs_by_id) =
            super::memory_evidence::preload_citation_sources(config, backend, check_req, &claims)?;
        let grounder = ClaimGrounder {
            worktree: &check_req.worktree,
            provider,
            check_req,
            known_blackboard_ids: &known_ids,
            specs_by_id: &specs_by_id,
        };
        held.extend(grounder.ground_all(&claims));
    }
    if held.is_empty() {
        return Ok(());
    }
    let detail = held
        .iter()
        .map(|h| format!("{} cites '{}': {}", h.source, h.citation, h.reason))
        .collect::<Vec<_>>()
        .join("; ");
    Err(AcddError::new(
        ErrorCode::ClaimHeld,
        format!(
            "CLAIM_HELD: {} unverified citation(s) in custom_evidence ({detail})",
            held.len()
        ),
    ))
}

#[derive(Clone, Copy)]
enum CitationKeyKind {
    Generic,
    Symbol,
    Commit,
    File,
}

fn push_claim_strings(
    val: &Value,
    path: &str,
    kind: CitationKeyKind,
    claims: &mut Vec<(String, String)>,
    held: &mut Vec<HeldClaim>,
) {
    let Some(arr) = val.as_array() else {
        held.push(held_claim(
            path,
            &val.to_string(),
            "expected array of citation strings",
        ));
        return;
    };
    for entry in arr {
        let Some(s) = entry.as_str() else {
            held.push(held_claim(
                path,
                &entry.to_string(),
                "expected string citation entry",
            ));
            continue;
        };
        let t = s.trim();
        let normalized = match kind {
            CitationKeyKind::Generic => s.to_owned(),
            CitationKeyKind::Symbol => {
                if t.starts_with("sym:") || t.starts_with("symbol:") {
                    s.to_owned()
                } else {
                    format!("sym:{s}")
                }
            }
            CitationKeyKind::Commit => {
                if t.starts_with("commit:") || t.starts_with("git:") {
                    s.to_owned()
                } else {
                    format!("commit:{s}")
                }
            }
            CitationKeyKind::File => {
                if t.starts_with("sym:")
                    || t.starts_with("symbol:")
                    || t.starts_with("commit:")
                    || t.starts_with("git:")
                    || is_blackboard_citation(t)
                {
                    held.push(held_claim(path, s, "expected file or line-span citation"));
                    continue;
                }
                s.to_owned()
            }
        };
        claims.push((path.to_owned(), normalized));
    }
}

fn collect_custom_evidence_claims(
    val: &Value,
    prefix: &str,
    claims: &mut Vec<(String, String)>,
    held: &mut Vec<HeldClaim>,
) {
    let Value::Object(map) = val else {
        return;
    };
    for (k, v) in map {
        let path = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        let kind = match k.as_str() {
            "cited_symbols" => Some(CitationKeyKind::Symbol),
            "commits" => Some(CitationKeyKind::Commit),
            "cited_files" | "file_spans" => Some(CitationKeyKind::File),
            "citations" => Some(CitationKeyKind::Generic),
            _ => None,
        };
        if let Some(kind) = kind {
            push_claim_strings(v, &path, kind, claims, held);
        } else if v.is_object() {
            collect_custom_evidence_claims(v, &path, claims, held);
        }
    }
}
