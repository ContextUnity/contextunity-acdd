use crate::lint_contract::{BuiltinRuleId, LintSeverity};
use crate::spectrum::lint::types::LintScope;
use crate::store::commitments::MetadataKey;
use crate::store::lattice::LintLattice;
use crate::store::source;
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub(crate) struct SymbolClaimRef {
    pub(crate) doc_path: String,
    pub(crate) line: usize,
    pub(crate) name: String,
    pub(crate) target_path: String,
    pub(crate) start_line: Option<usize>,
    pub(crate) end_line: Option<usize>,
}

impl SymbolClaimRef {
    /// The claimed `(start, end, out_of_bounds)` line range when it lies past the source end
    /// (`check_oob`) or misses every `matched` declaration.
    pub(crate) fn line_range_mismatch(
        &self,
        matched: &[&TargetCandidateNode],
        source_lines: Option<usize>,
        check_oob: bool,
    ) -> Option<(usize, usize, bool)> {
        let (Some(start), Some(end)) = (self.start_line, self.end_line) else {
            return None;
        };
        if start == 0 || end < start {
            return None;
        }
        let out_of_bounds = check_oob && source_lines.is_some_and(|lines| end > lines);
        let disjoint_all = matched.iter().all(|t| end < t.line || start > t.end_line);
        (out_of_bounds || disjoint_all).then_some((start, end, out_of_bounds))
    }
}

#[derive(Debug, Clone)]
pub(super) struct DeclaredInvariantRef {
    pub(super) id: String,
    pub(super) doc_path: String,
    pub(super) line: usize,
    pub(super) node_id: crate::models::SymbolNodeId,
}

#[derive(Debug, Clone)]
pub(crate) struct TargetCandidateNode {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) qualname: String,
    pub(crate) line: usize,
    pub(crate) end_line: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct DocIntegrityFinding {
    pub(super) kind: &'static str,
    pub(super) rule_id: BuiltinRuleId,
    pub(super) default_severity: LintSeverity,
    pub(super) path: String,
    pub(super) line: usize,
    pub(super) message: String,
    pub(super) invariant: Option<String>,
    pub(super) symbol: Option<String>,
    pub(super) target: Option<String>,
    pub(super) raw_diagnostic: Option<Value>,
}

impl DocIntegrityFinding {
    pub(super) fn new(
        kind: &'static str,
        rule_id: BuiltinRuleId,
        default_severity: LintSeverity,
        path: String,
        line: usize,
        message: String,
    ) -> Self {
        Self {
            kind,
            rule_id,
            default_severity,
            path,
            line,
            message,
            invariant: None,
            symbol: None,
            target: None,
            raw_diagnostic: None,
        }
    }
}

pub(crate) fn is_document_link_target(target: &str) -> bool {
    if target.starts_with('#') {
        return true;
    }
    if target.contains("://") || target.starts_with("mailto:") {
        return false;
    }
    let linked_path = target.split('#').next().unwrap_or_default();
    match Path::new(linked_path)
        .extension()
        .and_then(|extension| extension.to_str())
    {
        Some(extension) => matches!(extension.to_ascii_lowercase().as_str(), "md" | "mdx"),
        None => true,
    }
}

pub(crate) fn match_symbol_claim<'a>(
    candidates: &'a [TargetCandidateNode],
    name: &str,
) -> (
    Vec<&'a TargetCandidateNode>,
    Option<&'a TargetCandidateNode>,
) {
    let normalized = name.replace("::", ".");
    let suffix_dot = format!(".{normalized}");
    let mut best_priority = u8::MAX;
    let mut matched = Vec::new();
    for cand in candidates {
        let priority = if cand.qualname == normalized {
            0
        } else if cand.name == name {
            1
        } else if cand.qualname.ends_with(&suffix_dot) {
            2
        } else {
            continue;
        };
        if priority < best_priority {
            best_priority = priority;
            matched.clear();
            matched.push(cand);
        } else if priority == best_priority {
            matched.push(cand);
        }
    }
    let suggestion = candidates
        .iter()
        .filter(|c| c.name.starts_with(name))
        .min_by(|a, b| a.name.cmp(&b.name).then_with(|| a.line.cmp(&b.line)));
    (matched, suggestion)
}

pub(super) fn collect_broken_doc_links(
    lattice: &dyn crate::store::lattice::LintLattice,
    single_doc_path: &str,
) -> Result<Vec<Value>> {
    let mut diagnostics = Vec::new();
    for (path, line, target) in lattice.lint_broken_doc_links(single_doc_path)? {
        let Some(target) = target else {
            continue;
        };
        if !is_document_link_target(&target) {
            continue;
        }
        diagnostics
            .push(json!({"kind": "broken_doc_link", "path": path, "line": line, "target": target}));
    }
    Ok(diagnostics)
}

pub(crate) fn collect_claim_refs_from_details(
    path: &str,
    section_line: i64,
    details: &Value,
    symbol_claims: &mut Vec<SymbolClaimRef>,
) {
    let Some(claims) = details.get("symbol_claims").and_then(Value::as_array) else {
        return;
    };
    for claim in claims {
        if claim
            .get("label_count")
            .and_then(Value::as_u64)
            .is_some_and(|c| c != 1)
        {
            continue;
        }
        if !claim
            .get("explicit_path")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            continue;
        }
        let (Some(name), Some(target_path)) = (
            claim.get("name").and_then(Value::as_str),
            claim.get("target_path").and_then(Value::as_str),
        ) else {
            continue;
        };
        if target_path.split('/').any(|part| part == "..") {
            continue;
        }
        // Plain document links (`[`AGENTS.md`](AGENTS.md)`) and filename links
        // (`[`fs.rs`](.../fs.rs)`) are file navigation links, not symbol claims.
        if is_document_link_target(target_path)
            || Path::new(target_path)
                .file_name()
                .and_then(|file| file.to_str())
                == Some(name)
        {
            continue;
        }
        let line = claim.get("line").and_then(Value::as_u64).map_or(
            crate::models::sql_usize(section_line, 1),
            crate::models::json_usize,
        );
        symbol_claims.push(SymbolClaimRef {
            doc_path: path.to_owned(),
            line,
            name: name.to_owned(),
            target_path: target_path.to_owned(),
            start_line: claim
                .get("start_line")
                .and_then(Value::as_u64)
                .map(crate::models::json_usize),
            end_line: claim
                .get("end_line")
                .and_then(Value::as_u64)
                .map(crate::models::json_usize),
        });
    }
}

fn collect_declared_invariants_from_details(
    path: &str,
    section_line: i64,
    details: &Value,
    declared_invariants: &mut Vec<DeclaredInvariantRef>,
    non_contract_by_id: &mut BTreeMap<String, Vec<DeclaredInvariantRef>>,
) {
    let Some(invs) = details.get("declared_invariants").and_then(Value::as_array) else {
        return;
    };
    for inv in invs {
        let Some(id) = inv.get("id").and_then(Value::as_str) else {
            continue;
        };
        let inv_line = inv.get("line").and_then(Value::as_u64).map_or(
            crate::models::sql_usize(section_line, 1),
            crate::models::json_usize,
        );
        let item = DeclaredInvariantRef {
            id: id.to_owned(),
            doc_path: path.to_owned(),
            line: inv_line,
            node_id: crate::models::SymbolNodeId::new(
                crate::models::NodeId::new("invariant", path, inv_line, id).to_string(),
            ),
        };
        non_contract_by_id
            .entry(id.to_owned())
            .or_default()
            .push(item.clone());
        declared_invariants.push(item);
    }
}

pub(super) struct ScannedDocClaims {
    pub(super) symbol_claims: Vec<SymbolClaimRef>,
    pub(super) declared_invariants: Vec<DeclaredInvariantRef>,
    pub(super) non_contract_by_id: BTreeMap<String, Vec<DeclaredInvariantRef>>,
}

pub(crate) struct SymbolClaimTargets {
    pub(crate) candidates_by_path: HashMap<String, Vec<TargetCandidateNode>>,
    pub(crate) indexed_code_paths: HashSet<String>,
}

fn scan_doc_metadata_claims(
    conn: &dyn LintLattice,
    single_doc_path: Option<&str>,
) -> Result<ScannedDocClaims> {
    let mut symbol_claims = Vec::new();
    let mut declared_invariants = Vec::new();
    let mut non_contract_by_id: BTreeMap<String, Vec<DeclaredInvariantRef>> = BTreeMap::new();
    let path_filter = single_doc_path.unwrap_or("");
    for (path, section_line, details_raw) in
        crate::store::lattice::LintLattice::lint_doc_metadata_nodes(conn, path_filter)?
    {
        let Ok(details) = serde_json::from_str::<Value>(&details_raw) else {
            continue;
        };
        let is_spec_doc = details
            .get("is_spec_doc")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        if single_doc_path.is_some() || !is_spec_doc {
            collect_claim_refs_from_details(&path, section_line, &details, &mut symbol_claims);
        }
        if single_doc_path.is_none() && !is_spec_doc {
            collect_declared_invariants_from_details(
                &path,
                section_line,
                &details,
                &mut declared_invariants,
                &mut non_contract_by_id,
            );
        }
    }
    Ok(ScannedDocClaims {
        symbol_claims,
        declared_invariants,
        non_contract_by_id,
    })
}

fn collect_stored_doc_errors(
    lattice: &dyn crate::store::lattice::LintLattice,
    scope: Option<&LintScope>,
    findings: &mut Vec<DocIntegrityFinding>,
) -> Result<()> {
    for (path, line, language, message) in lattice.lint_stored_doc_errors()? {
        if scope.is_some_and(|s| !s.in_scope(&path))
            || crate::languages::profile::language_profile::GrammarFidelity::for_language(&language)
                .is_best_effort()
        {
            continue;
        }
        findings.push(DocIntegrityFinding::new(
            "stored_doc_error",
            BuiltinRuleId::DocsStoredError,
            LintSeverity::Error,
            path,
            crate::models::sql_usize(line, 1),
            message,
        ));
    }
    Ok(())
}

pub(crate) fn load_symbol_claim_targets_for_paths(
    conn: &dyn LintLattice,
    target_paths: &BTreeSet<&str>,
) -> Result<SymbolClaimTargets> {
    let mut candidates_by_path: HashMap<String, Vec<TargetCandidateNode>> = HashMap::new();
    let mut indexed_code_paths: HashSet<String> = HashSet::new();
    if target_paths.is_empty() {
        return Ok(SymbolClaimTargets {
            candidates_by_path,
            indexed_code_paths,
        });
    }
    let paths_json = serde_json::to_string(&target_paths)?;
    indexed_code_paths.extend(crate::store::lattice::LintLattice::lint_indexed_code_paths(
        conn,
        &paths_json,
    )?);
    for (p, id, name, qualname, line, end_line) in
        crate::store::lattice::LintLattice::lint_doc_claim_targets(conn, &paths_json)?
    {
        candidates_by_path
            .entry(p)
            .or_default()
            .push(TargetCandidateNode {
                id,
                name,
                qualname,
                line: crate::models::sql_usize(line, 1),
                end_line: crate::models::sql_usize(end_line, 1),
            });
    }
    Ok(SymbolClaimTargets {
        candidates_by_path,
        indexed_code_paths,
    })
}

fn symbol_claim_json(c: &SymbolClaimRef) -> Value {
    json!({"name": c.name, "target_path": c.target_path, "start_line": c.start_line, "end_line": c.end_line})
}

fn push_symbol_claim_finding(
    findings: &mut Vec<DocIntegrityFinding>,
    kind: &'static str,
    rule_id: BuiltinRuleId,
    sev: LintSeverity,
    claim: &SymbolClaimRef,
    msg: String,
    raw: Value,
) {
    let mut f =
        DocIntegrityFinding::new(kind, rule_id, sev, claim.doc_path.clone(), claim.line, msg);
    f.symbol = Some(claim.name.clone());
    f.target = Some(claim.target_path.clone());
    f.raw_diagnostic = Some(raw);
    findings.push(f);
}

fn record_missing_symbol_claim(
    claim: &SymbolClaimRef,
    suggestion: Option<&TargetCandidateNode>,
    indexed_code_paths: &HashSet<String>,
    resolved_root: Option<&Path>,
    findings: &mut Vec<DocIntegrityFinding>,
) {
    // Existing files outside indexed `roots` (e.g. `tests/`, scripts, YAML) have no symbol
    // nodes in `code-map.sqlite`; skip them while still failing closed on missing targets.
    if !indexed_code_paths.contains(&claim.target_path)
        && !claim.target_path.starts_with('[')
        && resolved_root.is_some_and(|root| {
            acdd_core::fs::confined_io::checked_child(root, Path::new(&claim.target_path))
                .is_ok_and(|path| path.is_file())
        })
    {
        return;
    }
    let mut raw = json!({
        "kind": "dead_doc_symbol",
        "path": claim.doc_path,
        "line": claim.line,
        "claim": symbol_claim_json(claim),
    });
    if let Some(sug) = suggestion {
        raw["suggested_symbol"] =
            json!({"name": sug.name, "path": claim.target_path, "line": sug.line});
    }
    let msg = format!(
        "broken symbol claim '{}' against '{}'",
        claim.name, claim.target_path
    );
    push_symbol_claim_finding(
        findings,
        "dead_doc_symbol",
        BuiltinRuleId::DocsBrokenSymbolClaim,
        LintSeverity::Error,
        claim,
        msg,
        raw,
    );
}

struct SymbolRangeCheckCtx<'a> {
    conn: &'a dyn LintLattice,
    resolved_root: Option<&'a Path>,
    is_lint_mode: bool,
    generation: Option<&'a str>,
    source_loader: source::VerifiedSourceCache,
    line_count_cache: HashMap<String, Option<usize>>,
}

fn check_matched_symbol_claim_range(
    ctx: &mut SymbolRangeCheckCtx<'_>,
    claim: &SymbolClaimRef,
    matched: &[&TargetCandidateNode],
    findings: &mut Vec<DocIntegrityFinding>,
) {
    if (!ctx.is_lint_mode && matched.len() > 1)
        || claim.start_line.is_none()
        || claim.end_line.is_none()
    {
        return;
    }
    let source_lines = ctx.resolved_root.and_then(|root| {
        *ctx.line_count_cache
            .entry(claim.target_path.clone())
            .or_insert_with(|| {
                ctx.source_loader // allow-discard: unreadable source skips range check
                    .read(ctx.conn, root, &claim.target_path)
                    .ok()
                    .map(|src| src.lines().count().max(1))
            })
    });
    if !ctx.is_lint_mode {
        let Some(source_lines) = source_lines else {
            return;
        };
        if claim.end_line.is_some_and(|end| end > source_lines) {
            return;
        }
    }
    let Some((start, end, out_of_bounds)) =
        claim.line_range_mismatch(matched, source_lines, ctx.is_lint_mode)
    else {
        return;
    };
    let target = matched[0];
    let raw = json!({
        "kind": "stale_doc_sections",
        "reason": "documented_symbol_range_mismatch",
        "path": claim.doc_path,
        "line": claim.line,
        "claim": symbol_claim_json(claim),
        "target": {"id": target.id, "path": claim.target_path, "line": target.line, "end_line": target.end_line},
        "generation": ctx.generation.unwrap_or(""),
    });
    let msg = if let Some(lines) = source_lines.filter(|_| out_of_bounds) {
        format!(
            "out-of-bounds symbol line range #L{start}-L{end} for '{}' in '{}' (file has {lines} lines; indexed at L{}-L{})",
            claim.name, claim.target_path, target.line, target.end_line
        )
    } else if matched.len() > 1 {
        format!(
            "stale symbol line range #L{start}-L{end} for '{}' in '{}' (disjoint from all {} matching declarations)",
            claim.name, claim.target_path, matched.len()
        )
    } else {
        format!(
            "stale symbol line range #L{start}-L{end} for '{}' in '{}' (indexed at L{}-L{})",
            claim.name, claim.target_path, target.line, target.end_line
        )
    };
    push_symbol_claim_finding(
        findings,
        "stale_doc_sections",
        BuiltinRuleId::DocsStaleSymbolRange,
        LintSeverity::Warn,
        claim,
        msg,
        raw,
    );
}

fn check_symbol_claims(
    conn: &dyn LintLattice,
    scope: Option<&LintScope>,
    symbol_claims: &[SymbolClaimRef],
    workspace_root: Option<&Path>,
    is_lint_mode: bool,
    generation: Option<&str>,
    findings: &mut Vec<DocIntegrityFinding>,
) -> Result<()> {
    let target_paths: BTreeSet<&str> = symbol_claims
        .iter()
        .filter(|c| scope.is_none_or(|s| s.in_scope(&c.doc_path)))
        .map(|c| c.target_path.as_str())
        .collect();
    let SymbolClaimTargets {
        candidates_by_path,
        indexed_code_paths,
    } = load_symbol_claim_targets_for_paths(conn, &target_paths)?;
    let resolved_root: Option<PathBuf> = workspace_root.map(Path::to_path_buf).or_else(|| {
        conn.metadata_optional(MetadataKey::WorkspaceRoot) // allow-discard: optional metadata fallback
            .ok()
            .flatten()
            .map(PathBuf::from)
    });
    let mut range_ctx = SymbolRangeCheckCtx {
        conn,
        resolved_root: resolved_root.as_deref(),
        is_lint_mode,
        generation,
        source_loader: source::VerifiedSourceCache::new(),
        line_count_cache: HashMap::new(),
    };

    for claim in symbol_claims {
        if scope.is_some_and(|s| !s.in_scope(&claim.doc_path)) {
            continue;
        }
        let path_cands = candidates_by_path
            .get(&claim.target_path)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let (matched, suggestion) = match_symbol_claim(path_cands, &claim.name);
        if matched.is_empty() {
            record_missing_symbol_claim(
                claim,
                suggestion,
                &indexed_code_paths,
                range_ctx.resolved_root,
                findings,
            );
            continue;
        }
        check_matched_symbol_claim_range(&mut range_ctx, claim, &matched, findings);
    }
    Ok(())
}

pub(super) type CollectedInvariants = (
    Vec<DeclaredInvariantRef>,
    BTreeMap<String, Vec<DeclaredInvariantRef>>,
);

pub(super) fn collect_doc_claims_and_errors(
    conn: &dyn LintLattice,
    single_doc_path: Option<&str>,
    scope: Option<&LintScope>,
    workspace_root: Option<&Path>,
    is_lint_mode: bool,
    generation: Option<&str>,
    findings: &mut Vec<DocIntegrityFinding>,
) -> Result<CollectedInvariants> {
    let ScannedDocClaims {
        symbol_claims,
        declared_invariants,
        non_contract_by_id,
    } = scan_doc_metadata_claims(conn, single_doc_path)?;

    if is_lint_mode {
        collect_stored_doc_errors(conn, scope, findings)?;
    }

    check_symbol_claims(
        conn,
        scope,
        &symbol_claims,
        workspace_root,
        is_lint_mode,
        generation,
        findings,
    )?;

    Ok((declared_invariants, non_contract_by_id))
}
