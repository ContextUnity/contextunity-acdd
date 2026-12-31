use crate::models::details::NodeDetailKey;
use crate::models::tags::EdgeKind;
use crate::spectrum::lint::{selector_matches_file, ValidatedArchitectureRules};
use crate::store::reader::sql::capped_groups;
use acdd_core::path_policy::CompiledGlobSet;
use acdd_core::path_policy::WorkspacePathPolicy;

use acdd_core::ports::code_client::common::GoverningInvariantsView;
use anyhow::Result;
use rusqlite::{Connection, ToSql};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

const DIRECT_INVARIANT_LIMIT: usize = 5;

struct DirectInvariantRow {
    id: String,
    rule: Option<String>,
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
            },
        ))
    })
}

/// Returns all direct and bounded transitive governing rules for every indexed symbol in a task scope.
pub fn governing_invariants_for_scope(
    conn: &Connection,
    scope: &[String],
) -> Result<GoverningInvariantsView> {
    crate::store::lattice::governing_invariants_on(
        conn,
        crate::store::lattice::GoverningInvariantTarget::ScopePaths(scope),
        None,
        true,
    )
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
    matchers: std::sync::Arc<PreparedGovernanceMatchers>,
    file_langs: BTreeMap<String, String>,
    summaries: BTreeMap<String, FileGovernanceSummary>,
}

/// Loads validated architecture rules and precomputes governance summaries for `paths` once.
pub fn preload_governance(
    conn: &Connection,
    lint: Option<&crate::lint_contract::ArchitectureConfig>,
    paths: &[String],
    protected_paths: &[String],
    include_summaries: bool,
) -> Result<PreloadedGovernance> {
    let arch_rules = load_governance(conn, lint)?;
    let matchers = std::sync::Arc::new(PreparedGovernanceMatchers::new(&arch_rules));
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
                crate::spectrum::traversal::batch_verified_covering_tests_for_paths(
                    conn,
                    &norm_paths,
                    5,
                )?;
            let mut headroom = structural_headroom(conn, &arch_rules, &norm_paths)?;
            let policy = WorkspacePathPolicy::default();
            for p in &norm_paths {
                let (zones, arch_rules_for_file) = matchers.zones_and_rules_for_file(
                    p,
                    file_langs.get(p).map(String::as_str),
                    RuleSide::Source,
                );
                let (prod_lines, dir_entries) = headroom.remove(p).unwrap_or_default();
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
        matchers,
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
        self.matchers
            .zones_and_rules_for_file(&norm, lang, RuleSide::Source)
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
pub(crate) fn load_governance(
    conn: &Connection,
    lint: Option<&crate::lint_contract::ArchitectureConfig>,
) -> Result<ValidatedArchitectureRules> {
    crate::spectrum::lint::load_validated_architecture_and_rules(conn, lint)
}

/// Which rule sides make a rule apply to a file: pre-edit surfaces keep only rules whose source side governs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RuleSide {
    /// `from:`, `owner_paths`, or `zones` membership.
    Source,
    /// Source side or a `to:` target match (scope rule lists).
    Any,
}

struct PreparedSelector {
    exclude_paths: CompiledGlobSet,
    paths: CompiledGlobSet,
    zones: Vec<String>,
    languages: Vec<String>,
    has_path_scope: bool,
}

impl PreparedSelector {
    fn new(selector: &crate::lint_contract::ZoneSelector) -> Self {
        Self {
            exclude_paths: CompiledGlobSet::new(&selector.exclude_paths),
            paths: CompiledGlobSet::new(&selector.paths),
            zones: selector.zones.clone(),
            languages: selector.languages.clone(),
            has_path_scope: selector.has_path_scope(),
        }
    }

    fn matches(
        &self,
        norm: &str,
        matched_zones: &BTreeSet<String>,
        file_lang: Option<&str>,
    ) -> bool {
        if self.exclude_paths.matches(norm) {
            return false;
        }
        if !self.languages.is_empty()
            && !file_lang.is_some_and(|lang| {
                self.languages
                    .iter()
                    .any(|allowed| allowed.eq_ignore_ascii_case(lang))
            })
        {
            return false;
        }
        !self.has_path_scope
            || self.paths.matches(norm)
            || self.zones.iter().any(|z| matched_zones.contains(z))
    }
}

struct PreparedRuleMatcher {
    id: String,
    from: Option<PreparedSelector>,
    to: Option<PreparedSelector>,
    owner_paths: CompiledGlobSet,
    zones: Vec<String>,
}

/// Precompiled zone and rule glob matchers reused across multi-file governance scans (AUD-001-12).
pub(crate) struct PreparedGovernanceMatchers {
    zones: Vec<(String, CompiledGlobSet)>,
    rules: Vec<PreparedRuleMatcher>,
}

impl std::fmt::Debug for PreparedGovernanceMatchers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedGovernanceMatchers")
            .field("zones", &self.zones.len())
            .field("rules", &self.rules.len())
            .finish()
    }
}

impl PreparedGovernanceMatchers {
    pub(crate) fn new(validated: &ValidatedArchitectureRules) -> Self {
        let zones = validated
            .arch
            .zones
            .iter()
            .map(|(name, globs)| (name.clone(), CompiledGlobSet::new(globs.as_slice())))
            .collect();
        let rules = validated
            .rules
            .iter()
            .map(|rule| PreparedRuleMatcher {
                id: rule.id.clone(),
                from: rule.from.as_ref().map(PreparedSelector::new),
                to: rule.to.as_ref().map(PreparedSelector::new),
                owner_paths: CompiledGlobSet::new(&rule.owner_paths),
                zones: rule.zones.clone(),
            })
            .collect();
        Self { zones, rules }
    }

    pub(crate) fn zones_and_rules_for_file(
        &self,
        rel_path: &str,
        file_lang: Option<&str>,
        side: RuleSide,
    ) -> (Vec<String>, Vec<String>) {
        let norm = rel_path.trim().trim_matches('/');
        if norm.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let zones: BTreeSet<String> = self
            .zones
            .iter()
            .filter(|(_, globs)| globs.matches(norm))
            .map(|(name, _)| name.clone())
            .collect();
        let matches = |s: &Option<PreparedSelector>| {
            s.as_ref()
                .is_some_and(|sel| sel.matches(norm, &zones, file_lang))
        };
        let rules: BTreeSet<String> = self
            .rules
            .iter()
            .filter(|rule| {
                matches(&rule.from)
                    || (side == RuleSide::Any && matches(&rule.to))
                    || rule.owner_paths.matches(norm)
                    || rule.zones.iter().any(|z| zones.contains(z))
            })
            .map(|r| r.id.clone())
            .collect();
        (zones.into_iter().collect(), rules.into_iter().collect())
    }
}

/// Production-line and parent-directory headroom of one file.
type FileHeadroom = (Option<Headroom>, Option<Headroom>);

/// Production-line and parent-directory headroom of `paths`, measured by the lint rules' own metric owners; a file
/// without production lines (tests, docs, declarations only) has neither.
fn structural_headroom(
    conn: &Connection,
    validated: &ValidatedArchitectureRules,
    paths: &[String],
) -> Result<BTreeMap<String, FileHeadroom>> {
    use crate::lint_contract::{BuiltinRuleId, RuleOption};
    let rule = |id| validated.arch.settings.rule(id);
    let (lines, dirs) = (
        rule(BuiltinRuleId::SyntaxFileProdLinesExceeded),
        rule(BuiltinRuleId::DesignDepthWideDirectory),
    );
    let line_limit = lines
        .enabled()
        .then(|| lines.count(RuleOption::MaxFileProdLines));
    let dir_limit = dirs.enabled().then(|| dirs.limit(RuleOption::MaxEntries));
    let prod = crate::store::test_scope::prod_max_end_by_path(
        conn,
        &paths.iter().map(String::as_str).collect::<Vec<_>>(),
    )?;
    let parent = |path: &str| path.rsplit_once('/').map_or("", |(dir, _)| dir).to_owned();
    let parents: Vec<String> = prod.keys().map(|path| parent(path)).collect();
    let entries = match dir_limit {
        Some(_) => crate::spectrum::lint::directory_entry_counts(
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
    let governs = |sel: &crate::lint_contract::ZoneSelector| {
        (files.iter()).any(|(p, l)| {
            let lang = (!l.is_empty()).then_some(l.as_str());
            selector_matches_file(sel, p, &validated.arch.zones, lang)
        })
    };
    Ok(validated
        .rules
        .iter()
        .filter(|rule| {
            rule.kind == crate::lint_contract::ArchRuleKind::SingleOwner && rule.enabled()
        })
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
    validated: &ValidatedArchitectureRules,
    norm_scope: &str,
) -> Result<(Vec<String>, Vec<String>)> {
    let (start, end) = crate::store::reader::selectors::path_bounds(norm_scope);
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
    let matchers = PreparedGovernanceMatchers::new(validated);
    let (mut zones, mut rules) = (BTreeSet::new(), BTreeSet::new());
    for (path, lang) in files {
        let (fz, fr) = matchers.zones_and_rules_for_file(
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
    use super::{governing_invariants_for_scope, DIRECT_INVARIANT_LIMIT};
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

        let d_hash = stable_hash64("INV-DUAL");
        conn.execute("INSERT INTO nodes (node_hash, name, path_id, line, details) VALUES (?1, 'INV-DUAL', 2, 10, ?2)", rusqlite::params![d_hash, json!({ NodeDetailKey::RULE: "Dual rule" }).to_string()]).unwrap();
        conn.execute(
            "INSERT INTO edges (src_hash, dst_hash, kind) VALUES (?1, ?2, ?3), (?1, ?4, ?3)",
            rusqlite::params![d_hash, sym_hash, EdgeKind::Governs.as_str(), callee_hash],
        )
        .unwrap();
        let scoped = governing_invariants_for_scope(&conn, &["src/lib.rs".to_owned()]).unwrap();
        assert_eq!(scoped.direct.len(), 8);
        assert_eq!(scoped.omitted_direct, 0);
        assert_eq!(scoped.omitted_sources.len(), 1);
        assert_eq!(
            scoped.omitted_sources[0].rule.as_deref(),
            Some("Transitive rule 0")
        );
        assert!(!scoped.transitive_ids.iter().any(|v| v == "INV-DUAL"));

        let per_symbol = crate::store::lattice::governing_invariants_on(
            &conn,
            crate::store::lattice::GoverningInvariantTarget::NodeId(sym_id),
            Some(DIRECT_INVARIANT_LIMIT),
            false,
        )
        .unwrap();
        assert_eq!(per_symbol.direct.len(), 5);
        assert_eq!(per_symbol.omitted_direct, 3);
        assert!(per_symbol.transitive_ids.iter().any(|v| v == "INV-DUAL"));
    }
}
