#[cfg(feature = "lint")]
use super::super::lint::{selector_matches_file, ValidatedArchitectureRules};
use super::super::paging;
use super::sql::{capped_groups, rows};
use crate::lint_config::LintConfig;
use crate::models::details::NodeDetailKey;
use crate::models::tags::EdgeKind;
#[cfg(feature = "lint")]
use acdd_core::path_policy::glob_matches;
use acdd_core::path_policy::WorkspacePathPolicy;

use anyhow::Result;
use rusqlite::{Connection, ToSql};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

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
    limit: Option<usize>,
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
    capped_groups(&mut stmt, [param], limit.unwrap_or(usize::MAX), |r| {
        Ok((
            r.get::<_, String>(0)?,
            DirectInvariantRow {
                id: r.get(1)?,
                rule: r.get(2)?,
                source_path: r.get(3)?,
                source_line: r.get(4)?,
            },
        ))
    })
}

fn governing_invariants_for_cte(
    conn: &Connection,
    scope_nodes_cte: &str,
    param: &dyn ToSql,
    exclude_direct_from_transitive: bool,
    direct_limit: Option<usize>,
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
        direct_limit,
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
        .map(|item| {
            let mut entry = json!({
                "id": item["id"],
                "source": {"path": item["path"], "line": item["line"]},
            });
            if let Some(rule) = item
                .get("rule")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                entry["rule"] = json!(rule);
            }
            entry
        })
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
        Some(DIRECT_INVARIANT_LIMIT),
    )
}

/// Returns all direct and bounded transitive governing rules for every indexed symbol in a task scope.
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
    governing_invariants_for_cte(conn, scope_nodes, &scope_json, true, None)
}

/// Compact invariant summary attached to file governance lookups.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GovernanceInvariant {
    pub id: String,
    pub rule: Option<String>,
}

/// Current usage against a configured structural lint limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Headroom {
    pub used: usize,
    pub limit: usize,
}

/// Persisted full-workspace lint findings of one file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct LintCounts {
    pub errors: usize,
    pub warnings: usize,
}

impl LintCounts {
    /// Count one finding as an error or a warning.
    pub(crate) fn record(&mut self, is_error: bool) {
        if is_error {
            self.errors += 1;
        } else {
            self.warnings += 1;
        }
    }
}

/// Compact pre-edit governance summary for a workspace-relative file path.
///
/// `arch_rules` lists only rules whose source side (`from:`, `owner_paths`, `zones`) governs the file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileGovernanceSummary {
    pub zones: Vec<String>,
    pub arch_rules: Vec<String>,
    pub invariants: Vec<GovernanceInvariant>,
    pub protected: bool,
    pub covering_tests: Vec<String>,
    /// Production lines against `syntax.file_prod_lines_exceeded` `max_file_prod_lines`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prod_lines: Option<Headroom>,
    /// Parent-directory source entries against `arch.design_depth.wide_directory` `max_entries`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dir_entries: Option<Headroom>,
    /// Counts from the persisted default lint report; `None` when no matching report exists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lint: Option<LintCounts>,
}

/// A canonical owner declared by an active `single_owner` rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CanonicalOwnerCard {
    pub rule: String,
    pub owners: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub concern: Option<String>,
}

/// Preloaded architecture rules and optional per-path governance cache for zero-N+1 lookups.
#[derive(Clone, Debug)]
pub struct PreloadedGovernance {
    #[cfg(feature = "lint")]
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
    #[cfg(feature = "lint")]
    let arch_rules = load_governance(conn, lint)?;
    #[cfg(not(feature = "lint"))]
    let _ = lint;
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
            "SELECT f.path, f.language FROM files f JOIN json_each(?1) j ON f.path = j.value WHERE f.status = 'indexed'",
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
                Some(DIRECT_INVARIANT_LIMIT),
            )?;
            let mut tests_by_path =
                crate::db::symbols::batch_verified_covering_tests_for_paths(conn, &norm_paths, 5)?;
            #[cfg(feature = "lint")]
            let mut headroom = structural_headroom(conn, &arch_rules, &norm_paths)?;
            let policy = WorkspacePathPolicy::default();
            for p in &norm_paths {
                let (zones, arch_rules_for_file) = zones_and_rules_for_file_inner(
                    #[cfg(feature = "lint")]
                    &arch_rules,
                    p,
                    file_langs.get(p).map(String::as_str),
                    RuleSide::Source,
                );
                #[cfg(feature = "lint")]
                let (prod_lines, dir_entries) = headroom.remove(p).unwrap_or_default();
                #[cfg(not(feature = "lint"))]
                let (prod_lines, dir_entries) = (None, None);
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
                        prod_lines,
                        dir_entries,
                        lint: None,
                    },
                );
            }
        }
    }
    Ok(PreloadedGovernance {
        #[cfg(feature = "lint")]
        arch_rules,
        file_langs,
        summaries,
    })
}

impl PreloadedGovernance {
    /// Resolves matching lint zone names and the source-scoped `ARCH-*` rule IDs governing one real file path.
    pub fn zones_and_rules_for_file(
        &self,
        rel_path: &str,
        file_lang: Option<&str>,
    ) -> (Vec<String>, Vec<String>) {
        let Some(norm) = acdd_core::path_policy::normalize_rel_path(rel_path) else {
            return (Vec::new(), Vec::new());
        };
        let lang = file_lang.or_else(|| self.file_langs.get(&norm).map(String::as_str));
        zones_and_rules_for_file_inner(
            #[cfg(feature = "lint")]
            &self.arch_rules,
            &norm,
            lang,
            RuleSide::Source,
        )
    }

    /// Attaches persisted lint counts to the precomputed summaries (paths without counts keep `None`).
    pub(crate) fn attach_lint_counts(&mut self, mut counts: BTreeMap<String, LintCounts>) {
        for (path, summary) in &mut self.summaries {
            summary.lint = counts.remove(path);
        }
    }

    /// Returns a preloaded governance summary if precomputed for `rel_path`.
    pub fn cached_summary(&self, rel_path: &str) -> Option<&FileGovernanceSummary> {
        let norm = acdd_core::path_policy::normalize_rel_path(rel_path)?;
        self.summaries.get(&norm)
    }
}

/// Validated zones and rules a read evaluates.
#[cfg(feature = "lint")]
pub(crate) fn load_governance(
    conn: &Connection,
    lint: Option<&LintConfig>,
) -> Result<ValidatedArchitectureRules> {
    super::super::lint::load_validated_architecture_and_rules(conn, lint)
}

/// Which rule sides make a rule apply to a file: pre-edit surfaces keep only rules whose source side governs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RuleSide {
    /// `from:`, `owner_paths`, or `zones` membership.
    Source,
    /// Source side or a `to:` target match (scope rule lists).
    Any,
}

/// Binaries without the `lint` feature have no zones or rules.
#[cfg(not(feature = "lint"))]
pub(crate) fn zones_and_rules_for_file_inner(
    _: &str,
    _: Option<&str>,
    _: RuleSide,
) -> (Vec<String>, Vec<String>) {
    (Vec::new(), Vec::new())
}

#[cfg(feature = "lint")]
pub(crate) fn zones_and_rules_for_file_inner(
    validated: &ValidatedArchitectureRules,
    rel_path: &str,
    file_lang: Option<&str>,
    side: RuleSide,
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
    let matches = |s: &Option<acdd_lint::ZoneSelector>| {
        s.as_ref()
            .is_some_and(|s| selector_matches_file(s, norm, &arch.zones, file_lang))
    };
    let rules: BTreeSet<String> = validated
        .rules
        .iter()
        .filter(|rule| {
            matches(&rule.from)
                || (side == RuleSide::Any && matches(&rule.to))
                || rule.owner_paths.iter().any(|p| glob_matches(p, norm))
                || rule.zones.iter().any(|z| zones.contains(z))
        })
        .map(|r| r.id.clone())
        .collect();
    (zones.into_iter().collect(), rules.into_iter().collect())
}

/// Production-line and parent-directory headroom of one file.
#[cfg(feature = "lint")]
type FileHeadroom = (Option<Headroom>, Option<Headroom>);

/// Production-line and parent-directory headroom of `paths`, measured by the lint rules' own metric owners; a file
/// without production lines (tests, docs, declarations only) has neither.
#[cfg(feature = "lint")]
fn structural_headroom(
    conn: &Connection,
    validated: &ValidatedArchitectureRules,
    paths: &[String],
) -> Result<BTreeMap<String, FileHeadroom>> {
    use acdd_lint::{BuiltinRuleId, RuleOption};
    let rule = |id| validated.arch.settings.rule(id);
    let (lines, dirs) = (
        rule(BuiltinRuleId::SyntaxFileProdLinesExceeded),
        rule(BuiltinRuleId::DesignDepthWideDirectory),
    );
    let line_limit = lines
        .enabled()
        .then(|| lines.count(RuleOption::MaxFileProdLines));
    let dir_limit = dirs.enabled().then(|| dirs.limit(RuleOption::MaxEntries));
    let prod = crate::db::test_scope::prod_max_end_by_path(
        conn,
        &paths.iter().map(String::as_str).collect::<Vec<_>>(),
    )?;
    let parent = |path: &str| path.rsplit_once('/').map_or("", |(dir, _)| dir).to_owned();
    let parents: Vec<String> = prod.keys().map(|path| parent(path)).collect();
    let entries = match dir_limit {
        Some(_) => crate::db::lint::directory_entry_counts(
            conn,
            &parents.iter().map(String::as_str).collect::<Vec<_>>(),
        )?,
        None => BTreeMap::new(),
    };
    let at = |limit: Option<usize>, used: Option<usize>| {
        Some(Headroom {
            used: used?,
            limit: limit?,
        })
    };
    Ok((prod.iter())
        .map(|(path, &used)| {
            let dir = entries.get(&parent(path)).copied();
            (
                path.clone(),
                (at(line_limit.flatten(), Some(used)), at(dir_limit, dir)),
            )
        })
        .collect())
}

/// Cards for every active `single_owner` rule; with a non-empty `scope`, a rule with a `from:` selector is kept only
/// when that selector governs an indexed file (with its indexed language) that the scope admits.
#[cfg(feature = "lint")]
pub(crate) fn canonical_owners(
    conn: &Connection,
    validated: &ValidatedArchitectureRules,
    scope: &[String],
) -> Result<Vec<CanonicalOwnerCard>> {
    const CONCERN_CHARS: usize = 96;
    let policy = WorkspacePathPolicy::default();
    let mut files: Vec<(String, String)> = Vec::new();
    if !scope.is_empty() {
        let mut stmt = conn.prepare("SELECT path, language FROM files WHERE status = 'indexed'")?;
        files = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        files.retain(|(path, _)| policy.is_scope_admitted(path, scope));
    }
    let governs = |sel: &acdd_lint::ZoneSelector| {
        (files.iter()).any(|(p, l)| {
            let lang = (!l.is_empty()).then_some(l.as_str());
            selector_matches_file(sel, p, &validated.arch.zones, lang)
        })
    };
    Ok(validated
        .rules
        .iter()
        .filter(|rule| rule.kind == acdd_lint::ArchRuleKind::SingleOwner && rule.enabled())
        .filter(|rule| scope.is_empty() || rule.from.as_ref().is_none_or(governs))
        .map(|rule| CanonicalOwnerCard {
            rule: rule.id.clone(),
            owners: rule.owner_paths.clone(),
            concern: rule
                .message
                .as_deref()
                .map(|m| m.chars().take(CONCERN_CHARS).collect()),
        })
        .collect())
}

/// Resolves applicable lint zones and active `ARCH-*` rules across all indexed files in a directory or file scope.
pub(crate) fn zones_and_rules_for_scope(
    conn: &Connection,
    #[cfg(feature = "lint")] validated: &ValidatedArchitectureRules,
    norm_scope: &str,
) -> Result<(Vec<String>, Vec<String>)> {
    let (start, end) = super::selectors::path_bounds(norm_scope);
    let mut stmt = conn.prepare(
        "SELECT path, language FROM files WHERE status = 'indexed' AND (path=?1 OR (path>=?2 AND path<?3)) ORDER BY path",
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
        let (fz, fr) = zones_and_rules_for_file_inner(
            #[cfg(feature = "lint")]
            validated,
            &path,
            (!lang.is_empty()).then_some(&lang),
            RuleSide::Any,
        );
        zones.extend(fz);
        rules.extend(fr);
    }
    Ok((zones.into_iter().collect(), rules.into_iter().collect()))
}

#[cfg(test)]
mod tests {
    use super::{governing_invariants, governing_invariants_for_scope};
    use crate::models::details::NodeDetailKey;
    use crate::models::stable_hash64;
    use crate::models::tags::EdgeKind;
    use rusqlite::Connection;
    use serde_json::json;

    #[test]
    fn scope_returns_all_direct_invariants_while_symbol_caps_at_five_and_transitive_keeps_rule() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE path_dictionary (path_id INTEGER PRIMARY KEY, path TEXT UNIQUE NOT NULL);
             CREATE TABLE nodes (node_hash INTEGER PRIMARY KEY, name TEXT, path_id INTEGER, line INTEGER, details TEXT);
             CREATE TABLE edges (src_hash INTEGER, dst_hash INTEGER, kind TEXT);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO path_dictionary (path_id, path) VALUES (1, 'src/lib.rs'), (2, 'docs/invariants.md'), (3, 'src/callee.rs')",
            [],
        )
        .unwrap();
        let sym_id = "src.lib.target";
        let sym_hash = stable_hash64(sym_id);
        let callee_hash = stable_hash64("src.callee.helper");
        conn.execute(
            "INSERT INTO nodes (node_hash, name, path_id, line, details) VALUES (?1, 'target', 1, 1, '{}'), (?2, 'helper', 3, 1, '{}')",
            [sym_hash, callee_hash],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO edges (src_hash, dst_hash, kind) VALUES (?1, ?2, ?3)",
            rusqlite::params![sym_hash, callee_hash, EdgeKind::Calls.as_str()],
        )
        .unwrap();
        for i in 0..7 {
            let name = format!("INV-D{i:02}");
            let h = stable_hash64(&name);
            let details = json!({ NodeDetailKey::RULE: format!("Direct rule {i}") }).to_string();
            conn.execute(
                "INSERT INTO nodes (node_hash, name, path_id, line, details) VALUES (?1, ?2, 2, ?3, ?4)",
                rusqlite::params![h, name, i + 1, details],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO edges (src_hash, dst_hash, kind) VALUES (?1, ?2, ?3)",
                rusqlite::params![h, sym_hash, EdgeKind::Governs.as_str()],
            )
            .unwrap();
        }
        let t_hash = stable_hash64("INV-T00");
        let t_details = json!({ NodeDetailKey::RULE: "Transitive rule 0" }).to_string();
        conn.execute(
            "INSERT INTO nodes (node_hash, name, path_id, line, details) VALUES (?1, 'INV-T00', 2, 20, ?2)",
            rusqlite::params![t_hash, t_details],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO edges (src_hash, dst_hash, kind) VALUES (?1, ?2, ?3)",
            rusqlite::params![t_hash, callee_hash, EdgeKind::Governs.as_str()],
        )
        .unwrap();

        let scoped = governing_invariants_for_scope(&conn, &["src/lib.rs".to_owned()]).unwrap();
        assert_eq!(scoped["direct"].as_array().unwrap().len(), 7);
        assert_eq!(scoped["omitted_direct"], 0);
        let omitted_sources = scoped["omitted_sources"].as_array().unwrap();
        assert_eq!(omitted_sources.len(), 1);
        assert_eq!(omitted_sources[0]["rule"], "Transitive rule 0");

        let per_symbol = governing_invariants(&conn, sym_id).unwrap();
        assert_eq!(per_symbol["direct"].as_array().unwrap().len(), 5);
        assert_eq!(per_symbol["omitted_direct"], 2);
    }
}
