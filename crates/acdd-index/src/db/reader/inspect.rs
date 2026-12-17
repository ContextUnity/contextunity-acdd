#[cfg(feature = "lint")]
use super::super::lint::selector_matches_file;
#[cfg(feature = "lint")]
pub(crate) use super::super::lint::ValidatedArchitectureRules;
use super::super::paging;
use super::selectors::select_detail_with_path;
use super::sql::rows;
use super::types::{ExplainDirection, ExplainOptions};
use crate::lint_config::LintConfig;
use crate::models::details::NodeDetailKey;
use crate::models::tags::EdgeKind;
#[cfg(feature = "lint")]
use acdd_core::path_policy::glob_matches;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::response::{Detail, QueryOptions};
use anyhow::{Context, Result};
use rusqlite::{Connection, ToSql};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, Serialize)]
struct DirectedEdgeDto<'a> {
    #[serde(skip_deserializing)]
    direction: &'a str,
    #[serde(flatten)]
    fields: BTreeMap<String, Value>,
}

/// Inspects symbols matching path or symbol selector with paging options.
pub fn inspect_paged_with_path(
    conn: &Connection,
    selector: &str,
    path: Option<&str>,
    show_doc: bool,
    options: &QueryOptions,
) -> Result<Value> {
    let generation = paging::generation(conn, options)?;
    let node = select_detail_with_path(conn, selector, path, options.detail)?;
    let id = node["id"].as_str().context("invalid node id")?;
    let mut documents = if show_doc {
        paging::query(
            conn,
            &format!(
                "SELECT {} FROM doc_sections d JOIN nodes dn ON dn.id=d.doc_id JOIN edges e ON e.dst_hash=dn.node_hash WHERE e.src_hash=?1 AND e.kind='{}' ORDER BY d.is_invariant DESC,d.path,d.doc_id",
                paging::docs("d", options.detail),
                EdgeKind::ReferencesDoc.as_str(),
            ),
            &[&crate::models::stable_hash64(id)],
            options,
        )?
    } else {
        paging::value(Vec::new(), 0, options, &generation)
    };
    if documents["total"] == 0 {
        documents = json!({"total": 0});
    }
    let path = node["path"].as_str().context("invalid node path")?;
    let line = node["line"].as_i64().context("invalid start line")?;
    let end_line = node["end_line"].as_i64().context("invalid end line")?;
    let scope: &[&dyn ToSql] = &[&path, &line, &end_line];
    let mut coverage = paging::query(
        conn,
        &format!(
            "SELECT {} FROM resolution_coverage c WHERE c.path_id=(SELECT path_id FROM path_dictionary WHERE path=?1) AND c.line BETWEEN ?2 AND ?3 ORDER BY c.line,c.expression_id,c.status,c.evidence_id",
            paging::coverage("c", options.detail)
        ),
        scope,
        options,
    )?;
    coverage["statuses"] = json!(rows(
        conn,
        "SELECT status,count(*) total FROM resolution_coverage WHERE path_id=(SELECT path_id FROM path_dictionary WHERE path=?1) AND line BETWEEN ?2 AND ?3 GROUP BY status ORDER BY status",
        scope,
        20
    )?);
    if options.detail == Detail::Compact {
        coverage["detail_hint"] = json!("detail='full' includes per-reference evidence; statuses count the entire selected scope.");
    }
    Ok(json!({"node":node, "documents":documents, "coverage":coverage, "generation":generation}))
}

/// Explains symbol relationships with path filtering and paging options.
pub fn explain_with_path_options(
    conn: &Connection,
    selector: &str,
    path: Option<&str>,
    request: &ExplainOptions<'_>,
) -> Result<Value> {
    let show_doc = request.show_doc;
    let options = request.page;
    let result = inspect_paged_with_path(conn, selector, path, show_doc, options)?;
    let id = result["node"]["id"]
        .as_str()
        .context("invalid node id")?
        .to_owned();
    let node_hash = crate::models::stable_hash64(&id);
    let mut result = result;
    populate_edge_relations(conn, &mut result, node_hash, request.direction, options)?;
    Ok(result)
}

pub(crate) fn annotate_edge_direction(page: &mut Value, direction: &str) {
    if let Some(items) = page["items"].as_array_mut() {
        for item in items {
            let Ok(edge) = serde_json::from_value::<DirectedEdgeDto<'_>>(item.clone()) else {
                continue;
            };
            let directed = DirectedEdgeDto {
                direction,
                fields: edge.fields,
            };
            if let Ok(encoded) = serde_json::to_value(directed) {
                *item = encoded;
            }
        }
    }
}

pub(crate) fn populate_edge_relations(
    conn: &Connection,
    result: &mut Value,
    node_hash: i64,
    direction: ExplainDirection,
    options: &QueryOptions,
) -> Result<()> {
    for (include, key, filter_col, order_col, dir_label) in [
        (
            direction.includes_incoming(),
            "incoming",
            "dst_hash",
            "src_hash",
            "inbound",
        ),
        (
            direction.includes_outgoing(),
            "outgoing",
            "src_hash",
            "dst_hash",
            "outbound",
        ),
    ] {
        if include {
            let mut page = paging::query(
                conn,
                &format!(
                    "SELECT {} FROM edges e WHERE e.{filter_col}=?1 ORDER BY e.kind,e.{order_col},e.path_id,e.line",
                    paging::edges("e", options.detail)
                ),
                &[&node_hash],
                options,
            )?;
            annotate_edge_direction(&mut page, dir_label);
            result[key] = page;
        } else {
            let total = paging::count(
                conn,
                &format!("SELECT count(*) FROM edges WHERE {filter_col}=?1"),
                &[&node_hash],
            )?;
            result[key] = json!({
                "total": total,
                "omitted": true,
                "hint": format!("Pass direction='{key}' to page {key} edges.")
            });
        }
    }
    for (key, id_alias, join_col, filter_col) in [
        ("implementors", "src_public_id", "src_hash", "dst_hash"),
        ("implements", "dst_public_id", "dst_hash", "src_hash"),
    ] {
        let items = rows(
            conn,
            &format!(
                "SELECT n.id AS {id_alias},e.kind,p.path,e.line,v.evidence,n.name,n.kind AS node_kind \
                 FROM edges e JOIN nodes n ON n.node_hash=e.{join_col} \
                 JOIN path_dictionary p ON p.path_id=e.path_id \
                 JOIN coverage_evidence v ON v.evidence_id=e.evidence_id \
                 WHERE e.{filter_col}=?1 AND e.kind IN('{implements}','{overrides}','{extends}') \
                 ORDER BY p.path,e.line",
                implements = EdgeKind::Implements.as_str(),
                overrides = EdgeKind::Overrides.as_str(),
                extends = EdgeKind::Extends.as_str(),
            ),
            &[&node_hash],
            50,
        )?;
        if !items.is_empty() {
            result[key] = json!(items);
        }
    }
    result["direction"] = json!(direction.as_str());
    Ok(())
}

const DIRECT_INVARIANT_LIMIT: usize = 5;

struct DirectInvariantRow {
    id: String,
    rule: Option<String>,
    source_path: String,
    source_line: u64,
}

fn direct_invariants_for_groups(
    conn: &Connection,
    groups_cte: &str,
    param: &dyn ToSql,
) -> Result<BTreeMap<String, Vec<DirectInvariantRow>>> {
    let governs = EdgeKind::Governs.as_str();
    let mut stmt = conn.prepare(&format!(
        "{groups_cte} \
         SELECT DISTINCT g.group_key, n.name, json_extract(n.details,'$.{rule}'), ip.path, n.line \
         FROM groups g \
         JOIN edges e ON e.dst_hash = g.hash AND e.kind = '{governs}' \
         JOIN nodes n ON n.node_hash = e.src_hash \
         JOIN path_dictionary ip ON ip.path_id = n.path_id \
         ORDER BY g.group_key, n.name, ip.path, n.line",
        rule = NodeDetailKey::RULE,
    ))?;
    let mut grouped: BTreeMap<String, Vec<DirectInvariantRow>> = BTreeMap::new();
    for row in stmt.query_map([param], |r| {
        Ok((
            r.get::<_, String>(0)?,
            DirectInvariantRow {
                id: r.get(1)?,
                rule: r.get(2)?,
                source_path: r.get(3)?,
                source_line: r.get(4)?,
            },
        ))
    })? {
        let (group_key, item) = row?;
        let list = grouped.entry(group_key).or_default();
        if list.len() < DIRECT_INVARIANT_LIMIT {
            list.push(item);
        }
    }
    Ok(grouped)
}

fn governing_invariants_for_cte(
    conn: &Connection,
    scope_nodes_cte: &str,
    param: &dyn ToSql,
    exclude_direct_from_transitive: bool,
) -> Result<Value> {
    const TRANSITIVE_LIMIT: usize = 5;
    let governs = EdgeKind::Governs.as_str();
    let calls = EdgeKind::Calls.as_str();
    let possible_calls = EdgeKind::PossibleCalls.as_str();
    let direct_cte = format!(
        "direct AS (SELECT DISTINCT e.src_hash FROM edges e JOIN scope_nodes s ON s.hash=e.dst_hash WHERE e.kind='{governs}')"
    );
    let neighbors_cte = format!(
        "neighbors(hash) AS (SELECT e.src_hash FROM edges e JOIN scope_nodes s ON s.hash=e.dst_hash WHERE e.kind IN('{calls}','{possible_calls}') UNION SELECT e.dst_hash FROM edges e JOIN scope_nodes s ON s.hash=e.src_hash WHERE e.kind IN('{calls}','{possible_calls}'))"
    );
    let direct_exclusion = if exclude_direct_from_transitive {
        " AND NOT EXISTS(SELECT 1 FROM direct d WHERE d.src_hash=e.src_hash)"
    } else {
        ""
    };
    let direct_total = paging::count(
        conn,
        &format!("{scope_nodes_cte}, {direct_cte} SELECT count(*) FROM direct"),
        &[param],
    )?;
    let direct_rows = direct_invariants_for_groups(
        conn,
        &format!(
            "{scope_nodes_cte}, groups(group_key, hash) AS (SELECT '', hash FROM scope_nodes)"
        ),
        param,
    )?
    .remove("")
    .unwrap_or_default();
    let direct = direct_rows
        .iter()
        .map(|item| {
            json!({
                "id": item.id,
                "rule": item.rule,
                "source": {"path": item.source_path, "line": item.source_line},
            })
        })
        .collect::<Vec<_>>();
    let transitive_total = paging::count(
        conn,
        &format!(
            "{scope_nodes_cte}, {neighbors_cte}, {direct_cte}, \
             transitive AS (SELECT DISTINCT e.src_hash FROM edges e JOIN neighbors g ON g.hash=e.dst_hash WHERE e.kind='{governs}'{direct_exclusion}) \
             SELECT count(*) FROM transitive"
        ),
        &[param],
    )?;
    let transitive_rows = rows(
        conn,
        &format!(
            "{scope_nodes_cte}, {neighbors_cte}, {direct_cte} \
             SELECT DISTINCT n.name AS id,json_extract(n.details,'$.{rule}') AS rule,p.path,n.line \
             FROM edges e JOIN neighbors g ON g.hash=e.dst_hash JOIN nodes n ON n.node_hash=e.src_hash \
             JOIN path_dictionary p ON p.path_id=n.path_id WHERE e.kind='{governs}'{direct_exclusion} \
             ORDER BY n.name,p.path,n.line LIMIT ?2",
            rule = NodeDetailKey::RULE,
        ),
        &[param, &TRANSITIVE_LIMIT],
        TRANSITIVE_LIMIT,
    )?;
    let transitive_ids = transitive_rows
        .iter()
        .map(|item| item["id"].clone())
        .collect::<Vec<_>>();
    let omitted_sources = transitive_rows
        .iter()
        .map(|item| json!({"id": item["id"], "source": {"path": item["path"], "line": item["line"]}}))
        .collect::<Vec<_>>();
    Ok(json!({
        "direct": direct,
        "omitted_direct": direct_total.saturating_sub(direct.len()),
        "transitive_ids": transitive_ids,
        "omitted_transitive": transitive_total.saturating_sub(transitive_rows.len()),
        "omitted_sources": omitted_sources,
    }))
}

/// Returns governing documentation invariants for a node.
pub fn governing_invariants(conn: &Connection, node_id: &str) -> Result<Value> {
    let node_hash = crate::models::stable_hash64(node_id);
    governing_invariants_for_cte(
        conn,
        "WITH scope_nodes(hash) AS (SELECT ?1)",
        &node_hash,
        false,
    )
}

/// Returns bounded governing rules for every indexed symbol in a task scope.
pub fn governing_invariants_for_scope(conn: &Connection, scope: &[String]) -> Result<Value> {
    if scope.is_empty() {
        return Ok(json!({
            "direct": [],
            "omitted_direct": 0,
            "transitive_ids": [],
            "omitted_transitive": 0,
            "omitted_sources": [],
        }));
    }
    let scope_json = serde_json::to_string(scope)?;
    let scope_nodes = "WITH scope_nodes(hash) AS (SELECT DISTINCT n.node_hash FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE EXISTS(SELECT 1 FROM json_each(?1) s WHERE p.path=trim(s.value,'/') OR substr(p.path,1,length(trim(s.value,'/'))+1)=trim(s.value,'/')||'/'))";
    governing_invariants_for_cte(conn, scope_nodes, &scope_json, true)
}

/// Compact invariant summary attached to file governance lookups.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GovernanceInvariant {
    pub id: String,
    pub rule: Option<String>,
}

/// Compact pre-edit governance summary for a workspace-relative file path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileGovernanceSummary {
    pub zones: Vec<String>,
    pub arch_rules: Vec<String>,
    pub invariants: Vec<GovernanceInvariant>,
    pub protected: bool,
    pub covering_tests: Vec<String>,
}

/// Innermost indexed symbol enclosing a requested source line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EnclosingSymbol {
    pub id: String,
    pub name: String,
    pub qualname: String,
    pub kind: String,
    pub selector: String,
    pub line: u64,
    pub end_line: u64,
    pub is_test: bool,
}

/// Preloaded architecture rules and optional per-path governance cache for zero-N+1 lookups.
#[derive(Clone, Debug)]
pub struct PreloadedGovernance {
    pub(crate) arch_rules: ValidatedArchitectureRules,
    file_langs: BTreeMap<String, String>,
    summaries: BTreeMap<String, FileGovernanceSummary>,
}

/// Loads validated architecture rules and precomputes governance summaries for `paths` once.
pub fn preload_governance(
    conn: &Connection,
    lint: Option<&LintConfig>,
    paths: &[String],
    protected_paths: &[String],
    include_summaries: bool,
) -> Result<PreloadedGovernance> {
    let arch_rules = load_governance(conn, lint)?;
    let norm_paths: Vec<String> = paths
        .iter()
        .filter_map(|p| acdd_core::path_policy::normalize_rel_path(p))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut file_langs = BTreeMap::new();
    let paths_json = (!norm_paths.is_empty())
        .then(|| serde_json::to_string(&norm_paths))
        .transpose()?;
    if let Some(ref json_arg) = paths_json {
        let mut stmt = conn.prepare(
            "SELECT f.path, f.language FROM files f JOIN json_each(?1) j ON f.path = j.value",
        )?;
        for row in stmt.query_map([json_arg], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })? {
            let (p, l) = row?;
            if !l.is_empty() {
                file_langs.insert(p, l);
            }
        }
    }
    let mut summaries = BTreeMap::new();
    if include_summaries {
        if let Some(ref json_arg) = paths_json {
            let mut invariants_by_path = direct_invariants_for_groups(
                conn,
                "WITH groups(group_key, hash) AS ( \
                    SELECT pd.path, t.node_hash FROM json_each(?1) j \
                    JOIN path_dictionary pd ON pd.path = j.value \
                    JOIN nodes t ON t.path_id = pd.path_id \
                 )",
                json_arg,
            )?;
            let mut tests_by_path =
                crate::db::symbols::batch_verified_covering_tests_for_paths(conn, &norm_paths, 5)?;
            let policy = WorkspacePathPolicy::default();
            for p in &norm_paths {
                let (zones, arch_rules_for_file) = zones_and_rules_for_file_inner(
                    &arch_rules,
                    p,
                    file_langs.get(p).map(String::as_str),
                );
                let protected = policy.is_protected_path(p, protected_paths);
                let invariants = invariants_by_path
                    .remove(p)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|row| GovernanceInvariant {
                        id: row.id,
                        rule: row.rule,
                    })
                    .collect();
                summaries.insert(
                    p.clone(),
                    FileGovernanceSummary {
                        zones,
                        arch_rules: arch_rules_for_file,
                        invariants,
                        protected,
                        covering_tests: tests_by_path.remove(p).unwrap_or_default(),
                    },
                );
            }
        }
    }
    Ok(PreloadedGovernance {
        arch_rules,
        file_langs,
        summaries,
    })
}

impl PreloadedGovernance {
    /// Resolves matching lint zone names and applicable `ARCH-*` rule IDs for one real file path.
    pub fn zones_and_rules_for_file(
        &self,
        rel_path: &str,
        file_lang: Option<&str>,
    ) -> (Vec<String>, Vec<String>) {
        let Some(norm) = acdd_core::path_policy::normalize_rel_path(rel_path) else {
            return (Vec::new(), Vec::new());
        };
        let lang = file_lang.or_else(|| self.file_langs.get(&norm).map(String::as_str));
        zones_and_rules_for_file_inner(&self.arch_rules, &norm, lang)
    }

    /// Returns a preloaded governance summary if precomputed for `rel_path`.
    pub fn cached_summary(&self, rel_path: &str) -> Option<&FileGovernanceSummary> {
        let norm = acdd_core::path_policy::normalize_rel_path(rel_path)?;
        self.summaries.get(&norm)
    }
}

/// Governance of a binary built without the `lint` feature: no zones and no rules.
#[cfg(not(feature = "lint"))]
#[derive(Clone, Debug)]
pub(crate) struct ValidatedArchitectureRules;

/// Validated zones and rules a read evaluates; governance-free when the `lint` feature is not compiled.
#[cfg_attr(
    not(feature = "lint"),
    expect(clippy::unnecessary_wraps, reason = "lint builds load fallibly")
)]
pub(crate) fn load_governance(
    conn: &Connection,
    lint: Option<&LintConfig>,
) -> Result<ValidatedArchitectureRules> {
    #[cfg(feature = "lint")]
    let governance = super::super::lint::load_validated_architecture_and_rules(conn, lint)?;
    #[cfg(not(feature = "lint"))]
    let governance = {
        let _ = (conn, lint);
        ValidatedArchitectureRules
    };
    Ok(governance)
}

#[cfg(not(feature = "lint"))]
pub(crate) fn zones_and_rules_for_file_inner(
    _: &ValidatedArchitectureRules,
    _: &str,
    _: Option<&str>,
) -> (Vec<String>, Vec<String>) {
    (Vec::new(), Vec::new())
}

#[cfg(feature = "lint")]
pub(crate) fn zones_and_rules_for_file_inner(
    validated: &ValidatedArchitectureRules,
    rel_path: &str,
    file_lang: Option<&str>,
) -> (Vec<String>, Vec<String>) {
    let norm = rel_path.trim().trim_matches('/');
    if norm.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let arch = &validated.arch;
    let zones: BTreeSet<String> = arch
        .zones
        .iter()
        .filter(|(_, globs)| globs.iter().any(|pat| glob_matches(pat, norm)))
        .map(|(name, _)| name.clone())
        .collect();
    let rules: BTreeSet<String> = validated
        .rules
        .iter()
        .filter(|rule| {
            rule.from
                .as_ref()
                .is_some_and(|s| selector_matches_file(s, norm, &arch.zones, file_lang))
                || rule
                    .to
                    .as_ref()
                    .is_some_and(|s| selector_matches_file(s, norm, &arch.zones, file_lang))
                || rule.owner_paths.iter().any(|p| glob_matches(p, norm))
                || rule.zones.iter().any(|z| zones.contains(z))
        })
        .map(|r| r.id.clone())
        .collect();
    (zones.into_iter().collect(), rules.into_iter().collect())
}

/// Resolves applicable lint zones and active `ARCH-*` rules across all indexed files in a directory or file scope.
pub(crate) fn zones_and_rules_for_scope(
    conn: &Connection,
    validated: &ValidatedArchitectureRules,
    norm_scope: &str,
) -> Result<(Vec<String>, Vec<String>)> {
    let (start, end) = super::selectors::path_bounds(norm_scope);
    let mut stmt = conn.prepare(
        "SELECT path, language FROM files WHERE path=?1 OR (path>=?2 AND path<?3) ORDER BY path",
    )?;
    let files: Vec<(String, String)> = stmt
        .query_map(rusqlite::params![norm_scope, start, end], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if files.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let (mut zones, mut rules) = (BTreeSet::new(), BTreeSet::new());
    for (path, lang) in files {
        let (fz, fr) =
            zones_and_rules_for_file_inner(validated, &path, (!lang.is_empty()).then_some(&lang));
        zones.extend(fz);
        rules.extend(fr);
    }
    Ok((zones.into_iter().collect(), rules.into_iter().collect()))
}

/// Selects the innermost enclosing symbol covering `(start, end_raw)`, falling back to `start`.
pub fn find_enclosing_range(
    symbols: &[EnclosingSymbol],
    start: u64,
    end_raw: u64,
) -> Option<&EnclosingSymbol> {
    let end = end_raw.max(start);
    symbols
        .iter()
        .find(|s| s.line <= start && s.end_line >= end)
        .or_else(|| {
            symbols
                .iter()
                .find(|s| s.line <= start && start <= s.end_line)
        })
}

/// Resolves all enclosing symbol spans for multiple paths in one SQLite query,
/// preserving canonical path normalization, unique-suffix-only resolution, and empty entries.
pub fn batch_enclosing_for_paths(
    conn: &Connection,
    paths: &[&str],
) -> Result<BTreeMap<String, Vec<EnclosingSymbol>>> {
    let mut out: BTreeMap<String, Vec<EnclosingSymbol>> = BTreeMap::new();
    let mut norm_to_raw: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for &raw in paths {
        out.entry(raw.to_owned()).or_default();
        if let Some(norm) = acdd_core::path_policy::normalize_rel_path(raw) {
            norm_to_raw.entry(norm).or_default().push(raw.to_owned());
        }
    }
    if norm_to_raw.is_empty() {
        return Ok(out);
    }
    let norms: Vec<&str> = norm_to_raw.keys().map(String::as_str).collect();
    let paths_json = serde_json::to_string(&norms)?;
    let mut stmt = conn.prepare_cached(
        "WITH target_paths(req_path) AS (SELECT value FROM json_each(?1)), \
         suffix_matches(req_path, path_id) AS ( \
           SELECT tp.req_path, p.path_id FROM target_paths tp \
           JOIN path_dictionary p ON substr(p.path, -length(tp.req_path) - 1) = '/' || tp.req_path \
           WHERE NOT EXISTS (SELECT 1 FROM path_dictionary e WHERE e.path = tp.req_path) \
         ), \
         matched_paths(req_path, path_id) AS ( \
           SELECT tp.req_path, p.path_id FROM target_paths tp \
           JOIN path_dictionary p ON p.path = tp.req_path \
           UNION ALL \
           SELECT req_path, min(path_id) FROM suffix_matches GROUP BY req_path HAVING count(*) = 1 \
         ) \
         SELECT mp.req_path, n.id, n.name, n.qualname, n.kind, n.line, n.end_line, n.is_test, \
           CASE WHEN (SELECT count(*) FROM nodes d WHERE d.path_id=n.path_id AND d.name=n.name) > 1 \
             THEN CASE WHEN (SELECT count(*) FROM nodes q WHERE q.path_id=n.path_id AND q.qualname=n.qualname) = 1 \
               THEN n.qualname ELSE n.id END \
             ELSE n.name END AS selector \
         FROM matched_paths mp \
         JOIN nodes n ON n.path_id = mp.path_id \
         WHERE n.kind IN('function','method','struct','class','trait','interface','enum') \
         ORDER BY mp.req_path ASC, (n.end_line - n.line) ASC, n.line DESC, n.id ASC",
    )?;
    let rows = stmt.query_map([&paths_json], |row| {
        Ok((
            row.get::<_, String>(0)?,
            EnclosingSymbol {
                id: row.get(1)?,
                name: row.get(2)?,
                qualname: row.get(3)?,
                kind: row.get(4)?,
                line: row.get(5)?,
                end_line: row.get(6)?,
                is_test: row.get::<_, i64>(7)? != 0,
                selector: row.get(8)?,
            },
        ))
    })?;
    for row in rows {
        let (norm, sym) = row?;
        if let Some(raws) = norm_to_raw.get(&norm) {
            for raw in raws {
                out.entry(raw.clone()).or_default().push(sym.clone());
            }
        }
    }
    Ok(out)
}

/// Resolves the innermost enclosing symbol for each `(start_line, end_line)` range in one SQLite query,
/// preferring a symbol covering the full range and falling back to `start_line`.
pub fn batch_enclosing_ranges(
    conn: &Connection,
    rel_path: &str,
    ranges: &[(u64, u64)],
) -> Result<BTreeMap<(u64, u64), EnclosingSymbol>> {
    if ranges.is_empty() {
        return Ok(BTreeMap::new());
    }
    let all = batch_enclosing_for_paths(conn, &[rel_path])?;
    let symbols = all.get(rel_path).map(Vec::as_slice).unwrap_or(&[]);
    let mut out = BTreeMap::new();
    for &(start, end_raw) in ranges {
        if let std::collections::btree_map::Entry::Vacant(slot) = out.entry((start, end_raw)) {
            if let Some(sym) = find_enclosing_range(symbols, start, end_raw) {
                slot.insert(sym.clone());
            }
        }
    }
    Ok(out)
}
