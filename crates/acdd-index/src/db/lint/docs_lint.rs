use super::catalog::rules::{selector_matches_file, selector_matches_node, LoadedRule};
use super::types::{LintIndexData, LintScope, LintViolation};
use crate::db::commitments::{read_metadata_optional, MetadataKey};
use crate::db::schema::not_archived_sql;
use crate::db::{paging, reader::sql as reader, source};
use crate::models::{
    stable_hash64,
    tags::{EdgeKind, NodeKind},
};
use acdd_core::contracts::facts::FileRole;
use acdd_core::response::QueryOptions;
use acdd_lint::{BuiltinRuleId, LintCategory, LintSeverity};
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub(super) struct SymbolClaimRef {
    pub(super) doc_path: String,
    pub(super) line: usize,
    pub(super) name: String,
    pub(super) target_path: String,
    pub(super) start_line: Option<usize>,
    pub(super) end_line: Option<usize>,
}

impl SymbolClaimRef {
    /// The claimed `(start, end, out_of_bounds)` line range when it lies past the source end
    /// (`check_oob`) or misses every `matched` declaration.
    pub(super) fn line_range_mismatch(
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
struct DeclaredInvariantRef {
    id: String,
    doc_path: String,
    line: usize,
    node_id: crate::models::SymbolNodeId,
}

#[derive(Debug, Clone)]
pub(super) struct TargetCandidateNode {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) qualname: String,
    pub(super) line: usize,
    pub(super) end_line: usize,
}

#[derive(Debug, Clone)]
pub(super) struct DocIntegrityFinding {
    kind: &'static str,
    rule_id: BuiltinRuleId,
    default_severity: LintSeverity,
    path: String,
    line: usize,
    message: String,
    invariant: Option<String>,
    symbol: Option<String>,
    target: Option<String>,
    raw_diagnostic: Option<Value>,
}

impl DocIntegrityFinding {
    fn new(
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

pub(super) fn is_document_link_target(target: &str) -> bool {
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

pub(super) fn match_symbol_claim<'a>(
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

fn collect_broken_doc_links(conn: &Connection, single_doc_path: &str) -> Result<Vec<Value>> {
    let doc_kind = NodeKind::Document.as_str();
    let cites = EdgeKind::CitesDoc.as_str();
    let not_archived_p = not_archived_sql("p.path");
    let mut stmt = conn.prepare(&format!(
        "SELECT p.path,
                CAST(json_extract(c.value,'$.line') AS INTEGER) AS line,
                json_extract(c.value,'$.target') AS target
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         JOIN json_each(n.details,'$.citations') c
         WHERE n.kind = '{doc_kind}'
           AND p.path = ?1
           AND {not_archived_p}
           AND NOT EXISTS (
               SELECT 1 FROM edges e
               JOIN coverage_evidence v ON v.evidence_id = e.evidence_id
               WHERE e.kind = '{cites}'
                 AND e.src_hash = n.node_hash
                 AND e.line = CAST(json_extract(c.value,'$.line') AS INTEGER)
                 AND v.evidence = json_extract(c.value,'$.target')
           )
         ORDER BY p.path, line, target",
    ))?;
    let mut diagnostics = Vec::new();
    let mut rows = stmt.query([single_doc_path])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        let line: i64 = row.get(1)?;
        let Some(target) = row.get::<_, Option<String>>(2)? else {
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

pub(super) fn collect_claim_refs_from_details(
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

struct ScannedDocClaims {
    symbol_claims: Vec<SymbolClaimRef>,
    declared_invariants: Vec<DeclaredInvariantRef>,
    non_contract_by_id: BTreeMap<String, Vec<DeclaredInvariantRef>>,
}

pub(super) struct SymbolClaimTargets {
    pub(super) candidates_by_path: HashMap<String, Vec<TargetCandidateNode>>,
    pub(super) indexed_code_paths: HashSet<String>,
}

fn scan_doc_metadata_claims(
    conn: &Connection,
    single_doc_path: Option<&str>,
) -> Result<ScannedDocClaims> {
    let doc_kind = NodeKind::Document.as_str();
    let mut symbol_claims = Vec::new();
    let mut declared_invariants = Vec::new();
    let mut non_contract_by_id: BTreeMap<String, Vec<DeclaredInvariantRef>> = BTreeMap::new();
    let path_filter = single_doc_path.unwrap_or("");
    let not_archived_p = not_archived_sql("p.path");
    let mut stmt = conn.prepare(&format!(
        "SELECT p.path, n.line, n.details
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE n.kind = '{doc_kind}'
           AND (?1 = '' OR p.path = ?1)
           AND {not_archived_p}
         ORDER BY p.path, n.line, n.id",
    ))?;
    let mut rows = stmt.query([path_filter])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        let section_line: i64 = row.get(1)?;
        let details_raw: String = row.get(2)?;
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
    conn: &Connection,
    scope: Option<&LintScope>,
    findings: &mut Vec<DocIntegrityFinding>,
) -> Result<()> {
    let mut stmt = conn.prepare(&format!(
        "SELECT e.path, e.line, e.message
         FROM errors e
         JOIN files f ON f.path = e.path
         WHERE f.file_role = '{}'
         ORDER BY e.path, e.line, e.message",
        FileRole::Documentation
    ))?;
    let mut rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    while let Some((path, line, message)) = rows.next().transpose()? {
        if scope.is_some_and(|s| !s.in_scope(&path)) {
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

pub(super) fn load_symbol_claim_targets_for_paths(
    conn: &Connection,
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
    {
        let mut stmt = conn.prepare(
            "SELECT path FROM files
             WHERE path IN (SELECT value FROM json_each(?1))
               AND COALESCE(language, '') != 'markdown'",
        )?;
        let mut rows = stmt.query([&paths_json])?;
        while let Some(row) = rows.next()? {
            indexed_code_paths.insert(row.get(0)?);
        }
    }
    let doc_kind = NodeKind::Document.as_str();
    let inv_kind = NodeKind::Invariant.as_str();
    let mod_kind = NodeKind::Module.as_str();
    let mut stmt = conn.prepare(&format!(
        "SELECT p.path, n.id, n.name, n.qualname, n.line, n.end_line
         FROM nodes n
         JOIN path_dictionary p ON p.path_id = n.path_id
         WHERE p.path IN (SELECT value FROM json_each(?1))
           AND n.kind NOT IN ('{doc_kind}','{inv_kind}','{mod_kind}','file','impl')
         ORDER BY p.path, n.line, n.id"
    ))?;
    let mut rows = stmt.query([&paths_json])?;
    while let Some(row) = rows.next()? {
        let p: String = row.get(0)?;
        candidates_by_path
            .entry(p)
            .or_default()
            .push(TargetCandidateNode {
                id: row.get(1)?,
                name: row.get(2)?,
                qualname: row.get(3)?,
                line: crate::models::sql_usize(row.get::<_, i64>(4)?, 1),
                end_line: crate::models::sql_usize(row.get::<_, i64>(5)?, 1),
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
    conn: &'a Connection,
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
    conn: &Connection,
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
        read_metadata_optional(conn, MetadataKey::WorkspaceRoot) // allow-discard: optional metadata fallback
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

fn check_duplicate_and_orphan_invariants(
    conn: &Connection,
    index: &LintIndexData,
    enforced_invariants: &BTreeSet<String>,
    declared_invariants: &[DeclaredInvariantRef],
    non_contract_by_id: &BTreeMap<String, Vec<DeclaredInvariantRef>>,
    workspace_root: Option<&Path>,
    findings: &mut Vec<DocIntegrityFinding>,
) -> Result<()> {
    let scope = Some(&index.scope);
    for (inv_id, refs) in non_contract_by_id {
        if refs.len() <= 1 {
            continue;
        }
        let first = &refs[0];
        for dup in refs {
            if scope.is_some_and(|s| !s.in_scope(&dup.doc_path)) {
                continue;
            }
            let mut f = DocIntegrityFinding::new(
                "duplicate_invariant",
                BuiltinRuleId::DocsDuplicateInvariant,
                LintSeverity::Error,
                dup.doc_path.clone(),
                dup.line,
                format!(
                    "duplicate non-contract invariant '{inv_id}' (declared {} times; first at {}:{})",
                    refs.len(),
                    first.doc_path,
                    first.line
                ),
            );
            f.invariant = Some(inv_id.clone());
            findings.push(f);
        }
    }

    if declared_invariants.is_empty() {
        return Ok(());
    }
    let mut governed_targets: HashMap<i64, Vec<i64>> = HashMap::new();
    let governs = EdgeKind::Governs.as_str();
    let inv_kind = NodeKind::Invariant.as_str();
    let mut stmt = conn.prepare(&format!(
        "SELECT e.src_hash, e.dst_hash
         FROM edges e
         JOIN nodes n ON n.node_hash = e.src_hash
         WHERE e.kind = '{governs}' AND n.kind = '{inv_kind}'"
    ))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        governed_targets
            .entry(row.get::<_, i64>(0)?)
            .or_default()
            .push(row.get::<_, i64>(1)?);
    }
    let mut test_reachable: Option<HashSet<i64>> = None;
    for inv in declared_invariants {
        if scope.is_some_and(|s| !s.in_scope(&inv.doc_path)) {
            continue;
        }
        let node_hash = stable_hash64(inv.node_id.as_str());
        let Some(targets) = governed_targets.get(&node_hash) else {
            if !enforced_invariants.contains(&inv.id) {
                let mut f = DocIntegrityFinding::new(
                    "orphan_invariant",
                    BuiltinRuleId::DocsOrphanInvariant,
                    LintSeverity::Warn,
                    inv.doc_path.clone(),
                    inv.line,
                    format!(
                        "orphan invariant '{}' has no verified governs symbol link or acdd-rule",
                        inv.id
                    ),
                );
                f.invariant = Some(inv.id.clone());
                findings.push(f);
            }
            continue;
        };
        if let Some(f) = check_invariant_test_reach(
            conn,
            index,
            workspace_root,
            inv,
            targets,
            &mut test_reachable,
        )? {
            findings.push(f);
        }
    }
    Ok(())
}

fn check_invariant_test_reach(
    conn: &Connection,
    index: &LintIndexData,
    workspace_root: Option<&Path>,
    inv: &DeclaredInvariantRef,
    targets: &[i64],
    cache: &mut Option<HashSet<i64>>,
) -> Result<Option<DocIntegrityFinding>> {
    let reachable = match cache {
        Some(set) => set,
        None => cache.insert(
            index
                .liveness(conn, workspace_root)?
                .test_reachable_hashes(),
        ),
    };
    if targets.iter().any(|h| reachable.contains(h)) {
        return Ok(None);
    }
    let mut f = DocIntegrityFinding::new(
        "invariant_without_test_reach",
        BuiltinRuleId::DocsInvariantWithoutTestReach,
        LintSeverity::Warn,
        inv.doc_path.clone(),
        inv.line,
        format!(
            "invariant '{}' governs symbol(s) unreachable from any test",
            inv.id
        ),
    );
    f.invariant = Some(inv.id.clone());
    Ok(Some(f))
}

fn collect_doc_findings(
    conn: &Connection,
    single_doc_path: Option<&str>,
    index: Option<&LintIndexData>,
    enforced_invariants: &BTreeSet<String>,
    workspace_root: Option<&Path>,
    generation: Option<&str>,
) -> Result<Vec<DocIntegrityFinding>> {
    let scope = index.map(|i| &i.scope);
    let budget = reader::QueryBudget::inherit_or(
        conn,
        acdd_core::contracts::limits::QueryBudgetClass::Interactive,
    );
    budget.check()?;
    let mut findings = Vec::new();
    let is_lint_mode = single_doc_path.is_none();

    let ScannedDocClaims {
        symbol_claims,
        declared_invariants,
        non_contract_by_id,
    } = scan_doc_metadata_claims(conn, single_doc_path)?;

    if is_lint_mode {
        collect_stored_doc_errors(conn, scope, &mut findings)?;
    }

    check_symbol_claims(
        conn,
        scope,
        &symbol_claims,
        workspace_root,
        is_lint_mode,
        generation,
        &mut findings,
    )?;

    if is_lint_mode {
        if let Some(index) = index {
            check_duplicate_and_orphan_invariants(
                conn,
                index,
                enforced_invariants,
                &declared_invariants,
                &non_contract_by_id,
                workspace_root,
                &mut findings,
            )?;
        }
    }

    Ok(findings)
}

pub(super) fn collect_scoped_doc_findings(
    conn: &Connection,
    index: &LintIndexData,
    enforced_invariants: &BTreeSet<String>,
    workspace_root: Option<&Path>,
) -> Result<Vec<DocIntegrityFinding>> {
    collect_doc_findings(
        conn,
        None,
        Some(index),
        enforced_invariants,
        workspace_root,
        None,
    )
}

fn push_finding_violation(
    violations: &mut Vec<LintViolation>,
    f: &DocIntegrityFinding,
    category: LintCategory,
    rule_id: acdd_core::contracts::ids::RuleId,
    severity: LintSeverity,
    rule: Option<&LoadedRule>,
) {
    let message = match rule.and_then(|r| r.spec.message.as_deref()) {
        Some(prefix) if !prefix.trim().is_empty() => format!("{prefix}: {}", f.message),
        _ => f.message.clone(),
    };
    violations.push(LintViolation {
        category,
        rule_id,
        severity,
        path: f.path.clone(),
        line: Some(f.line),
        column: None,
        message,
        invariant: f
            .invariant
            .clone()
            .or_else(|| rule.and_then(|r| r.spec.invariant().map(str::to_owned))),
        rule_source: rule.and_then(|r| r.source.clone()),
        symbol: f.symbol.clone(),
        target: f.target.clone(),
        suggestion: None,
        fix: rule.and_then(|r| r.spec.fix.clone()),
        escalated: false,
        ..Default::default()
    });
}

pub(super) fn evaluate_doc_integrity_rule(
    index: &LintIndexData,
    rule: &LoadedRule,
    zones: &BTreeMap<String, Vec<String>>,
    findings: &[DocIntegrityFinding],
    violations: &mut Vec<LintViolation>,
    covered: &mut HashSet<(String, usize, String)>,
) {
    for f in findings {
        if f.kind == "invariant_without_test_reach" {
            continue;
        }
        if let Some(from_sel) = &rule.spec.from {
            let lang = index.file_language(&f.path);
            let matched = if from_sel.has_node_scope() {
                index.any_file_node(&f.path, |n| selector_matches_node(from_sel, n, zones, lang))
            } else {
                selector_matches_file(from_sel, &f.path, zones, lang)
            };
            if !matched {
                continue;
            }
        }
        let severity = match f.kind {
            "orphan_invariant" | "stale_doc_sections" => rule.spec.severity(),
            _ => f.default_severity.max(rule.spec.severity()),
        };
        covered.insert((f.path.clone(), f.line, f.kind.to_owned()));
        push_finding_violation(
            violations,
            f,
            LintCategory::Arch,
            rule.rule_id.clone(),
            severity,
            Some(rule),
        );
    }
}

pub(super) fn evaluate_docs_lint(
    findings: &[DocIntegrityFinding],
    doc_integrity_covered: &HashSet<(String, usize, String)>,
    violations: &mut Vec<LintViolation>,
) {
    for f in findings {
        if !doc_integrity_covered.contains(&(f.path.clone(), f.line, f.kind.to_owned())) {
            push_finding_violation(
                violations,
                f,
                LintCategory::Docs,
                LintViolation::static_rule_id(f.rule_id.as_str()),
                f.default_severity,
                None,
            );
        }
    }
}

/// Canonical `doc_diagnostics` projection shared with `db::reader::diagnostics::analyze_summary_paged`.
pub(crate) fn document_diagnostics_paged(
    conn: &Connection,
    path: &str,
    options: &QueryOptions,
    generation: &str,
) -> Result<Value> {
    const MAX_DOCUMENT_DIAGNOSTICS: usize = 2000;
    let empty_enforced = BTreeSet::new();
    let findings = collect_doc_findings(
        conn,
        Some(path),
        None,
        &empty_enforced,
        None,
        Some(generation),
    )?;
    let mut diagnostics: Vec<Value> = collect_broken_doc_links(conn, path)?;
    diagnostics.extend(findings.into_iter().filter_map(|f| f.raw_diagnostic));
    diagnostics.sort_by(|left, right| {
        left["line"]
            .as_u64()
            .cmp(&right["line"].as_u64())
            .then_with(|| left["kind"].as_str().cmp(&right["kind"].as_str()))
            .then_with(|| left.to_string().cmp(&right.to_string()))
    });
    diagnostics.truncate(MAX_DOCUMENT_DIAGNOSTICS);
    let total = diagnostics.len();
    let items = diagnostics
        .into_iter()
        .skip(options.offset)
        .take(options.limit)
        .collect();
    Ok(paging::value(items, total, options, generation))
}
