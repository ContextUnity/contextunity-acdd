//! `code.claims` symbol and index-freshness grounding check for `ClaimGrounder`.

use super::super::worktree_db::{open_code_db_readonly_result, resolve_worktree_config};
use super::super::worktree_scope::index_generation;
use super::common::CodeDomainProvider;
use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq};
use acdd_core::response::{CoverageOptions, Detail, QueryOptions, ResponsePolicy, SourceOptions};
use acdd_index::db::symbols::InspectOptions;
use acdd_index::db::LiveSourceOverlay;
use anyhow::Result;
use serde_json::Value;
use std::collections::HashMap;

type ParsedSymbolClaim = (Option<String>, String, String);
type IndexedSymbolClaim = (usize, Result<ParsedSymbolClaim, String>);
type InspectCache<'a> = HashMap<(Option<&'a str>, &'a str), Result<Option<String>, String>>;

fn parse_symbol_claims(params: &Value) -> Result<Vec<IndexedSymbolClaim>, String> {
    let Some(symbols_val) = params.get("symbols") else {
        return Ok(Vec::new());
    };
    let Some(arr) = symbols_val.as_array() else {
        return Err("expected 'symbols' to be an array".to_owned());
    };
    Ok(arr
        .iter()
        .enumerate()
        .map(|(idx, e)| {
            let parsed = match e {
                Value::String(s) if !s.trim().is_empty() => {
                    let sym = s.trim().to_owned();
                    Ok((None, sym.clone(), sym))
                }
                Value::Object(m) => match m.get("symbol").and_then(Value::as_str).map(str::trim) {
                    Some(sym) if !sym.is_empty() => {
                        let path = match m.get("path") {
                            None | Some(Value::Null) => None,
                            Some(Value::String(p)) if !p.trim().is_empty() => {
                                Some(p.trim().to_owned())
                            }
                            _ => return (idx, Err("invalid symbol path".to_owned())),
                        };
                        let raw = path
                            .as_deref()
                            .map_or_else(|| sym.to_owned(), |p| format!("{p}::{sym}"));
                        Ok((path, sym.to_owned(), raw))
                    }
                    _ => Err("missing or invalid symbol name".to_owned()),
                },
                _ => Err("malformed symbol citation".to_owned()),
            };
            (idx, parsed)
        })
        .collect())
}

impl CodeDomainProvider {
    pub(super) fn observe_claims_freshness(
        &self,
        req: &DomainCheckReq,
    ) -> Result<(String, String)> {
        let reader =
            open_code_db_readonly_result(&self.root, &req.worktree, self.code_db.as_deref())?;
        let index_gen = index_generation(reader.as_ref());
        Ok((index_gen.clone(), format!("index_generation={index_gen}")))
    }

    pub(super) fn run_claims_check(
        &self,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome> {
        let claims = match parse_symbol_claims(params) {
            Ok(c) => c,
            Err(reason) => {
                return Ok(DomainCheckOutcome::Failed {
                    summary: format!("CLAIM_HELD: malformed code.claims payload ({reason})"),
                    diagnostics: vec![format!("[CLAIM_HELD] {reason}")],
                });
            }
        };
        if claims.is_empty() {
            return Ok(DomainCheckOutcome::Passed {
                summary: "code.claims verified 0 symbol citation(s)".to_owned(),
                diagnostics: Vec::new(),
                execution_digest_salt: None,
            });
        }
        let Some(reader) =
            open_code_db_readonly_result(&self.root, &req.worktree, self.code_db.as_deref())?
        else {
            return Ok(DomainCheckOutcome::Failed {
                summary: format!(
                    "CLAIM_HELD: code-map.sqlite unavailable for {} symbol(s)",
                    claims.len()
                ),
                diagnostics: claims
                    .into_iter()
                    .map(|(idx, entry)| match entry {
                        Ok((_, _, raw)) => format!(
                            "[CLAIM_HELD] [claim:{idx}] unresolved symbol '{raw}' (no index)"
                        ),
                        Err(reason) => {
                            format!("[CLAIM_HELD] [claim:{idx}] malformed symbol ({reason})")
                        }
                    })
                    .collect(),
            });
        };
        let adapter =
            resolve_worktree_config(&self.root, &req.worktree, &self.config, &self.lint)?.adapter;
        let overlay = LiveSourceOverlay::new(&req.worktree, &adapter);
        let page = QueryOptions {
            detail: Detail::Compact,
            ..QueryOptions::resolve(&ResponsePolicy::default(), Some(1), 0, None, None)?
        };
        let mut file_fresh: HashMap<String, bool> = HashMap::new();
        let mut is_file_fresh = |rel: &str| -> bool {
            *file_fresh.entry(rel.to_owned()).or_insert_with(|| {
                let indexed = reader.file_digest(rel);
                // allow-discard: unreadable or missing live file is treated as stale/not fresh
                let live_digest = overlay.read(rel).ok().map(|file| file.digest);
                indexed.is_some() && indexed == live_digest
            })
        };
        let source =
            SourceOptions::resolve(&ResponsePolicy::default(), Some(false), None, None, 0)?;
        let opts = InspectOptions {
            show_doc: false,
            source: &source,
            coverage: CoverageOptions::default(),
            page: &page,
        };
        let mut inspect_cache: InspectCache<'_> = HashMap::new();
        let mut diagnostics = Vec::new();
        for (idx, entry) in &claims {
            let claim = match entry {
                Ok(c) => c,
                Err(reason) => {
                    diagnostics.push(format!(
                        "[CLAIM_HELD] [claim:{idx}] malformed symbol ({reason})"
                    ));
                    continue;
                }
            };
            if let Some(diag) = check_single_claim(
                &reader,
                &req.worktree,
                &opts,
                &mut is_file_fresh,
                &mut inspect_cache,
                *idx,
                claim,
            ) {
                diagnostics.push(diag);
            }
        }
        if diagnostics.is_empty() {
            let index_gen = index_generation(Some(&reader));
            Ok(DomainCheckOutcome::Passed {
                summary: format!("code.claims verified {} symbol citation(s)", claims.len()),
                diagnostics: Vec::new(),
                execution_digest_salt: Some(format!("index_generation={index_gen}")),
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
}

fn check_single_claim<'a>(
    reader: &acdd_index::db::CodeMapReader,
    worktree: &std::path::Path,
    opts: &InspectOptions<'_>,
    is_file_fresh: &mut impl FnMut(&str) -> bool,
    inspect_cache: &mut InspectCache<'a>,
    idx: usize,
    (path, symbol, raw): &'a ParsedSymbolClaim,
) -> Option<String> {
    if let Some(rel) = path {
        if !is_file_fresh(rel) {
            return Some(format!(
                "[CLAIM_HELD] [claim:{idx}] stale code map for '{rel}' ('{raw}')"
            ));
        }
    }
    let resolved = inspect_cache
        .entry((path.as_deref(), symbol.as_str()))
        .or_insert_with(|| {
            reader
                .inspect_with_path_options(worktree, symbol, path.as_deref(), opts)
                .map(|val| {
                    val["node"]["path"]
                        .as_str()
                        .filter(|p| !p.is_empty())
                        .map(str::to_owned)
                })
                .map_err(|err| err.to_string())
        });
    match resolved {
        Err(err) => Some(format!(
            "[CLAIM_HELD] [claim:{idx}] unresolved symbol '{raw}': {err}"
        )),
        Ok(None) => Some(format!(
            "[CLAIM_HELD] [claim:{idx}] unresolved defining path for '{raw}'"
        )),
        Ok(Some(def_path)) if !is_file_fresh(def_path) => Some(format!(
            "[CLAIM_HELD] [claim:{idx}] stale code map for '{def_path}' ('{raw}')"
        )),
        Ok(Some(_)) => None,
    }
}
