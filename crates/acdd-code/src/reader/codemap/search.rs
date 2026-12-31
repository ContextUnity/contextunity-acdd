use crate::models::details::NodeDetailKey;
use crate::models::tags::{CoverageStatus, EdgeKind, EntrypointCategory, NodeKind};
use crate::reader::diagnostics::is_query_budget_exhaustion;
use crate::spectrum::traversal::cycles;
use crate::store::commitments::{read_metadata, read_metadata_optional, MetadataKey};
use crate::store::paging;
use crate::store::reader::sql::{rows, NON_GENERATED_COVERAGE_OWNER_SQL};
use crate::store::reader::types::{OverviewAspect, OverviewOptions};
use acdd_core::contracts::facts::UnresolvedReason;
use acdd_core::response::QueryOptions;
use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize)]
struct OverviewPayload {
    #[serde(skip_serializing_if = "Option::is_none")]
    topology: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    entrypoints: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    components: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    counts: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    skipped_files: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    directory_coverage: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    languages: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    coverage_by_workspace: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    compiled_profiles: Option<BTreeSet<&'static str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cycles: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    metadata: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lint_zones: Option<BTreeMap<String, Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    active_rules: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    canonical_owners: Option<Vec<crate::reader::governance::CanonicalOwnerCard>>,
    generation: String,
}

/// Read a bounded overview of selected workspace sections.
pub fn overview_with_options(conn: &Connection, request: &OverviewOptions<'_>) -> Result<Value> {
    let (options, lint) = (request.page, request.lint);
    let generation = paging::generation(conn, options)?;
    let selected: BTreeSet<OverviewAspect> = match request.aspects {
        Some(list) if !list.is_empty() => list
            .iter()
            .map(|raw| raw.parse::<OverviewAspect>())
            .collect::<Result<_>>()?,
        _ => OverviewAspect::ALL
            .iter()
            .copied()
            .filter(OverviewAspect::is_default_selected)
            .collect(),
    };
    let has_aspect = |aspect: OverviewAspect| selected.contains(&aspect);

    let topology = has_aspect(OverviewAspect::Topology)
        .then(|| module_topology(conn, options))
        .transpose()?;
    let entrypoints =
        (has_aspect(OverviewAspect::Entrypoints) || has_aspect(OverviewAspect::EntrypointsWithTests))
            .then(|| {
                paging::query(
                    conn,
                    &format!(
                        "SELECT json_extract(n.details,'$.{entrypoint}') category,n.id,n.kind,n.name,n.qualname,p.path,n.line AS start_line,json_extract(n.details,'$.{signature}') signature,(SELECT count(*) FROM edges e WHERE e.src_hash=n.node_hash AND e.kind='{calls}') outgoing_calls FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE json_extract(n.details,'$.{entrypoint}') IS NOT NULL AND (?1 OR json_extract(n.details,'$.{entrypoint}') <> 'test') ORDER BY category,outgoing_calls DESC,n.id ASC",
                        entrypoint = NodeDetailKey::ENTRYPOINT, signature = NodeDetailKey::SIGNATURE, calls = EdgeKind::Calls.as_str(),
                    ),
                    &[&has_aspect(OverviewAspect::EntrypointsWithTests)],
                    options,
                )
            })
            .transpose()?;
    let components = has_aspect(OverviewAspect::Components)
        .then(|| {
            paging::query(
                conn,
                &format!("SELECT n.id,n.name,p.path FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.kind='{}' ORDER BY p.path,n.id", NodeKind::Component.as_str()),
                &[],
                options,
            )
        })
        .transpose()?;
    let counts = has_aspect(OverviewAspect::Counts)
        .then(|| workspace_indexed_counts(conn))
        .transpose()?;
    let skipped_files = has_aspect(OverviewAspect::Counts)
        .then(|| workspace_skipped_summary(conn, None))
        .transpose()?
        .flatten();
    let directory_coverage = has_aspect(OverviewAspect::Counts)
        .then(|| workspace_directory_coverage(conn))
        .transpose()?
        .flatten();
    let languages = if has_aspect(OverviewAspect::Languages) {
        let (island, resolved, ambiguous, unresolved, external) = (
            NodeKind::IslandScope.as_str(),
            CoverageStatus::Resolved.as_str(),
            CoverageStatus::Ambiguous.as_str(),
            CoverageStatus::Unresolved.as_str(),
            CoverageStatus::External.as_str(),
        );
        let best_effort_json =
            crate::languages::profile::language_profile::GrammarFidelity::best_effort_json()?;
        let lang_sql = format!(
            "SELECT l.language,coalesce(fc.files,0) files,coalesce(r.resolved,0) resolved,coalesce(r.ambiguous,0) ambiguous,coalesce(r.unresolved,0) unresolved,coalesce(r.external_imports,0) external_imports,coalesce(e.parse_errors,0) parse_errors,coalesce(e.parse_gaps,0) parse_gaps FROM (SELECT language FROM files WHERE status='indexed' UNION SELECT language FROM nodes WHERE kind='{island}' UNION SELECT language FROM coverage_owner_language) l LEFT JOIN (SELECT language,count(*) files FROM files WHERE status='indexed' GROUP BY language) fc ON fc.language=l.language LEFT JOIN (SELECT language,sum(CASE WHEN status='{resolved}' THEN records ELSE 0 END) resolved,sum(CASE WHEN status='{ambiguous}' THEN records ELSE 0 END) ambiguous,sum(CASE WHEN status='{unresolved}' THEN records ELSE 0 END) unresolved,sum(CASE WHEN status='{external}' THEN records ELSE 0 END) external_imports FROM coverage_language_counts c WHERE {NON_GENERATED_COVERAGE_OWNER_SQL} GROUP BY language) r ON r.language=l.language LEFT JOIN (SELECT f.language,sum(CASE WHEN COALESCE(f.language,'') IN (SELECT value FROM json_each(?1)) THEN 0 ELSE 1 END) parse_errors,sum(CASE WHEN COALESCE(f.language,'') IN (SELECT value FROM json_each(?1)) THEN 1 ELSE 0 END) parse_gaps FROM errors er JOIN files f ON f.path=er.path AND f.status='indexed' GROUP BY f.language) e ON e.language=l.language ORDER BY l.language"
        );
        let language_total = paging::count(conn, &format!("SELECT count(*) FROM (SELECT language FROM files WHERE status='indexed' UNION SELECT language FROM nodes WHERE kind='{island}' UNION SELECT language FROM coverage_owner_language)"), &[])?;
        let (limit, offset) = (options.limit, options.offset);
        let languages = rows(
            conn,
            &format!("{lang_sql} LIMIT ?2 OFFSET ?3"),
            &[&best_effort_json, &limit, &offset],
            options.limit,
        )?;
        Some(paging::value(
            languages,
            language_total,
            options,
            &generation,
        ))
    } else {
        None
    };
    let coverage_by_workspace = has_aspect(OverviewAspect::CoverageByWorkspace)
        .then(|| workspace_coverage(conn, options, &generation))
        .transpose()?;
    let compiled_profiles = has_aspect(OverviewAspect::CompiledProfiles)
        .then(|| crate::languages::profiles().map(|p| p.id()).collect());
    let cycles = has_aspect(OverviewAspect::Cycles)
        .then(|| cycles::summary(conn, None))
        .transpose()?;
    let metadata = has_aspect(OverviewAspect::Metadata)
        .then(|| {
            rows(
                conn,
                "SELECT key,value FROM metadata WHERE key IN(?1,?2) ORDER BY key",
                &[
                    &MetadataKey::SchemaVersion.as_str(),
                    &MetadataKey::WorkspaceRoot.as_str(),
                ],
                2,
            )
        })
        .transpose()?;
    let (lint_zones, active_rules, canonical_owners) = if has_aspect(OverviewAspect::Topology)
        || has_aspect(OverviewAspect::Metadata)
    {
        let validated = crate::spectrum::lint::load_validated_architecture_and_rules(conn, lint)?;
        let owners = crate::reader::governance::canonical_owners(conn, &validated, &[])?;
        let zones = (!validated.arch.zones.is_empty()).then_some(validated.arch.zones);
        let rule_ids: Vec<String> = validated.rules.into_iter().map(|r| r.id).collect();
        let owners = (!owners.is_empty()).then_some(owners);
        (zones, (!rule_ids.is_empty()).then_some(rule_ids), owners)
    } else {
        (None, None, None)
    };
    Ok(serde_json::to_value(OverviewPayload {
        topology,
        entrypoints,
        components,
        counts,
        skipped_files,
        directory_coverage,
        languages,
        coverage_by_workspace,
        compiled_profiles,
        cycles,
        metadata,
        lint_zones,
        active_rules,
        canonical_owners,
        generation,
    })?)
}

/// Read a bounded overview scoped to one workspace-relative directory or file prefix.
pub fn overview_for_path(
    conn: &Connection,
    raw_path: &str,
    options: &QueryOptions,
    lint: Option<&crate::lint_contract::ArchitectureConfig>,
) -> Result<Value> {
    let norm = crate::store::reader::selectors::normalize_scope_path(Some(raw_path), raw_path)?;
    anyhow::ensure!(
        !norm.is_empty(),
        "invalid overview path '{raw_path}'; expected a workspace-relative path"
    );
    let generation = paging::generation(conn, options)?;
    let (start, end) = crate::store::reader::selectors::path_bounds(&norm);
    let cond = "p.path=?1 OR (p.path>=?2 AND p.path<?3)";
    let best_effort_json =
        crate::languages::profile::language_profile::GrammarFidelity::best_effort_json()?;
    let fcond = "path=?1 OR (path>=?2 AND path<?3)";
    let efcond = "e.path=?1 OR (e.path>=?2 AND e.path<?3)";
    let counts = rows(
        conn,
        &format!(
            "SELECT (SELECT count(*) FROM files WHERE status='indexed' AND ({fcond})) files,(SELECT count(*) FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE {cond}) nodes,(SELECT count(*) FROM edges e JOIN path_dictionary p ON p.path_id=e.path_id WHERE {cond}) edges,(SELECT count(*) FROM doc_sections WHERE {fcond}) doc_sections,(SELECT count(*) FROM errors e LEFT JOIN files f ON f.path=e.path WHERE ({efcond}) AND COALESCE(f.language,'') NOT IN (SELECT value FROM json_each(?4))) parse_errors,(SELECT count(*) FROM errors e JOIN files f ON f.path=e.path WHERE ({efcond}) AND f.language IN (SELECT value FROM json_each(?4))) parse_gaps,(SELECT count(*) FROM resolution_coverage rc JOIN path_dictionary p ON p.path_id=rc.path_id WHERE ({cond}) AND rc.status IN('{}','{}')) unresolved,(SELECT coalesce(sum(c.records),0) FROM coverage_language_counts c JOIN path_dictionary p ON p.path_id=c.path_id WHERE ({cond}) AND c.status='{}') external_imports",
            CoverageStatus::Unresolved.as_str(), CoverageStatus::Ambiguous.as_str(), CoverageStatus::External.as_str(),
        ),
        &[&norm, &start, &end, &best_effort_json],
        1,
    )?.remove(0);
    let languages = paging::query(conn, "SELECT language,count(*) files FROM files WHERE status='indexed' AND (path=?1 OR (path>=?2 AND path<?3)) GROUP BY language ORDER BY files DESC,language", &[&norm, &start, &end], options)?;
    let files = paging::query(conn, "SELECT f.path,f.language,(SELECT count(*) FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE p.path=f.path) symbols FROM files f WHERE f.status='indexed' AND (f.path=?1 OR (f.path>=?2 AND f.path<?3)) ORDER BY f.path", &[&norm, &start, &end], options)?;
    let validated = crate::reader::governance::load_governance(conn, lint)?;
    let (lint_zones, active_rules) =
        crate::reader::governance::zones_and_rules_for_scope(conn, &validated, &norm)?;
    let skipped_files = workspace_skipped_summary(conn, Some((&norm, &start, &end)))?;
    let mut response = json!({"path": norm, "counts": counts, "languages": languages, "files": files, "lint_zones": lint_zones, "active_rules": active_rules, "generation": generation});
    if let Some(skipped) = skipped_files {
        response["skipped_files"] = skipped;
    }
    Ok(response)
}

/// Compute a module once for each path and aggregate graph statistics in SQLite.
fn topology_ctes() -> String {
    let adapters = [
        EntrypointCategory::McpTool,
        EntrypointCategory::CliCommand,
        EntrypointCategory::HttpRoute,
    ]
    .map(|category| format!("'{category}'"))
    .join(",");
    let (component, table) = (NodeKind::Component, NodeKind::Table);
    let (queries, mutates) = (EdgeKind::QueriesTable, EdgeKind::MutatesTable);
    format!(
        r#"
WITH RECURSIVE
parts(path_id,component,rest,module,depth) AS (
 SELECT DISTINCT n.path_id,n.kind='{component}',p.path,'',0
 FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id
 UNION ALL
 SELECT path_id,component,
   CASE WHEN instr(rest,'/')=0 THEN '' ELSE substr(rest,instr(rest,'/')+1) END,
   CASE WHEN substr(rest,1,CASE WHEN instr(rest,'/')=0 THEN length(rest) ELSE instr(rest,'/')-1 END)=''
              OR (component=0 AND instr(rest,'/')=0) THEN module
        ELSE module || CASE WHEN module='' THEN '' ELSE '/' END ||
             substr(rest,1,CASE WHEN instr(rest,'/')=0 THEN length(rest) ELSE instr(rest,'/')-1 END) END,
   depth + CASE WHEN substr(rest,1,CASE WHEN instr(rest,'/')=0 THEN length(rest) ELSE instr(rest,'/')-1 END)<>''
                   AND (component=1 OR instr(rest,'/')>0) THEN 1 ELSE 0 END
 FROM parts WHERE rest<>'' AND (depth<2 OR (module='src/engine' AND depth<3))
),
path_modules AS MATERIALIZED (
 SELECT path_id,component,module FROM parts
 WHERE rest='' OR (depth>=2 AND (module<>'src/engine' OR depth>=3))
),
mapped AS MATERIALIZED (
 SELECT n.node_hash,n.kind,json_extract(n.details,'$.entrypoint') AS entrypoint,pm.module
 FROM nodes n JOIN path_modules pm ON pm.path_id=n.path_id AND pm.component=(n.kind='{component}')
),
edge_kinds AS MATERIALIZED (
 SELECT s.module AS source,t.module AS target,e.kind,count(*) AS count
 FROM edges e JOIN mapped s ON s.node_hash=e.src_hash JOIN mapped t ON t.node_hash=e.dst_hash
 GROUP BY s.module,t.module,e.kind
),
node_stats AS (
 SELECT module,count(*) AS symbols,sum(kind='{table}') AS tables,count(entrypoint) AS entrypoints,
 sum(CASE WHEN entrypoint IN ({adapters}) THEN 1 ELSE 0 END) AS adapters
 FROM mapped GROUP BY module
),
source_stats AS (
 SELECT source AS module,sum(CASE WHEN source=target THEN count ELSE 0 END) AS internal,
 sum(CASE WHEN source<>target THEN count ELSE 0 END) AS outbound,
 sum(CASE WHEN kind IN ('{queries}','{mutates}') THEN count ELSE 0 END) AS table_queries
 FROM edge_kinds GROUP BY source
),
target_stats AS (SELECT target AS module,sum(count) AS inbound FROM edge_kinds WHERE source<>target GROUP BY target),
neighbor_pairs AS (
 SELECT source AS module,target AS neighbor FROM edge_kinds WHERE source<>target
 UNION SELECT target,source FROM edge_kinds WHERE source<>target
),
neighbors AS (SELECT module,count(*) AS total FROM neighbor_pairs GROUP BY module),
stats AS (
 SELECT n.*,coalesce(s.internal,0) AS internal,coalesce(s.outbound,0) AS outbound,
 coalesce(s.table_queries,0) AS table_queries,coalesce(t.inbound,0) AS inbound,
 coalesce(neighbors.total,0) AS neighbor_count
 FROM node_stats n LEFT JOIN source_stats s ON s.module=n.module
 LEFT JOIN target_stats t ON t.module=n.module LEFT JOIN neighbors ON neighbors.module=n.module
)
"#
    )
}

fn module_topology(conn: &Connection, options: &QueryOptions) -> Result<Value> {
    let topology_ctes = topology_ctes();
    let modules_sql = format!(
        "{topology_ctes}
      SELECT module,
        CASE WHEN adapters>0 OR (inbound=0 AND outbound>0) THEN 'adapter_or_entrypoint'
             WHEN outbound=0 AND inbound>0 THEN 'foundation'
             WHEN (tables>0 AND tables*10>=symbols) OR table_queries>=3 THEN 'data_access'
             WHEN inbound>=3 AND outbound>=3 AND neighbor_count>=3 THEN 'orchestrator'
             ELSE 'domain' END AS role,
        symbols AS symbol_count,tables AS table_count,internal AS internal_edges,
        inbound AS inbound_external_edges,outbound AS outbound_external_edges,
        entrypoints AS entrypoint_count,table_queries AS table_query_count,
        CASE WHEN internal+inbound+outbound=0 THEN 0.0
             ELSE CAST(internal AS REAL)/(internal+inbound+outbound) END AS cohesion_ratio
      FROM stats ORDER BY module"
    );
    let edges_sql = format!(
        "{topology_ctes},
      ranked AS (
        SELECT source,target,kind,count,sum(count) OVER (PARTITION BY source,target) AS total,
        row_number() OVER (PARTITION BY source,target ORDER BY count DESC,kind) AS rank
        FROM edge_kinds WHERE source<>target
      )
      SELECT source AS source_module,target AS target_module,total AS edge_count,
             kind AS dominant_kind FROM ranked WHERE rank=1
      ORDER BY edge_count DESC,source_module,target_module"
    );
    Ok(json!({
        "modules": paging::query(conn, &modules_sql, &[], options)?,
        "module_edges": paging::query(conn, &edges_sql, &[], options)?
    }))
}

/// Pages one indexed entry point per Markdown document for workspace discovery.
///
/// These rows come only from the existing document index; this read path does not
/// scan the filesystem or promote unresolved documentation candidates.
pub fn documentation_hubs(conn: &Connection, options: &QueryOptions) -> Result<Value> {
    paging::query(
        conn,
        &format!("SELECT d.doc_id,d.path,d.section_title,d.doc_type,n.line FROM doc_sections d LEFT JOIN nodes n ON n.id=d.doc_id WHERE {} AND d.rowid IN (SELECT min(rowid) FROM doc_sections GROUP BY path) ORDER BY d.path,d.doc_id", crate::store::schema::not_archived_sql("d.path")),
        &[],
        options,
    )
}

/// Path predicate (on alias `p.path`, bound to linked-workspace JSON `?1`) selecting linked-workspace paths.
const LINKED_PATH_SQL: &str = "EXISTS(SELECT 1 FROM json_each(?1) linked WHERE substr(p.path,1,length('['||json_extract(linked.value,'$.name')||']/'))='['||json_extract(linked.value,'$.name')||']/')";

/// Indexed totals; with linked workspaces configured, also separate `primary` and `linked` partitions.
fn workspace_indexed_counts(conn: &Connection) -> Result<Value> {
    let mut total = indexed_counts(conn, None)?;
    let linked_json = read_metadata_optional(conn, MetadataKey::AdapterLinkedWorkspaces)?
        .unwrap_or_else(|| "[]".into());
    let has_linked = serde_json::from_str::<Value>(&linked_json)?
        .as_array()
        .is_some_and(|workspaces| !workspaces.is_empty());
    if has_linked {
        let primary = format!("NOT {LINKED_PATH_SQL}");
        total["primary"] = indexed_counts(conn, Some((&primary, &linked_json)))?;
        total["linked"] = indexed_counts(conn, Some((LINKED_PATH_SQL, &linked_json)))?;
    }
    Ok(total)
}

/// Indexed counts restricted to paths matching `scope` (predicate, linked JSON), or all paths.
fn indexed_counts(conn: &Connection, scope: Option<(&str, &str)>) -> Result<Value> {
    let best_effort_json =
        crate::languages::profile::language_profile::GrammarFidelity::best_effort_json()?;
    let (file_where, by_path, err_and, by_id, and_id, gap_param) = scope.map_or_else(
        || {
            (
                " WHERE p.status='indexed'".to_owned(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                "?1",
            )
        },
        |(predicate, _)| {
            let ids =
                format!("path_id IN(SELECT path_id FROM path_dictionary p WHERE {predicate})");
            (
                format!(" WHERE p.status='indexed' AND ({predicate})"),
                format!(" WHERE {predicate}"),
                format!(" AND ({predicate})"),
                format!(" WHERE {ids}"),
                format!(" AND {ids}"),
                "?2",
            )
        },
    );
    let sql = format!(
        "SELECT (SELECT count(*) FROM files p{file_where}) files,(SELECT count(*) FROM nodes{by_id}) nodes,(SELECT count(*) FROM edges{by_id}) edges,(SELECT count(*) FROM doc_sections p{by_path}) doc_sections,(SELECT count(*) FROM errors p LEFT JOIN files ef ON ef.path=p.path WHERE COALESCE(ef.language,'') NOT IN (SELECT value FROM json_each({gap_param})){err_and}) parse_errors,(SELECT count(*) FROM errors p JOIN files ef ON ef.path=p.path WHERE ef.language IN (SELECT value FROM json_each({gap_param})){err_and}) parse_gaps,(SELECT count(*) FROM resolution_coverage WHERE status IN('{unresolved}','{ambiguous}'){and_id}) unresolved,(SELECT coalesce(sum(records),0) FROM coverage_language_counts WHERE status='{external}'{and_id}) external_imports",
        unresolved = CoverageStatus::Unresolved.as_str(), ambiguous = CoverageStatus::Ambiguous.as_str(), external = CoverageStatus::External.as_str(),
    );
    let mut params: Vec<&dyn rusqlite::ToSql> = scope
        .iter()
        .map(|(_, linked)| linked as &dyn rusqlite::ToSql)
        .collect();
    params.push(&best_effort_json);
    Ok(rows(conn, &sql, &params, 1)?.remove(0))
}

fn workspace_skipped_summary(
    conn: &Connection,
    scope: Option<(&str, &str, &str)>,
) -> Result<Option<Value>> {
    use acdd_core::contracts::facts::FileStatus;
    let (where_sql, params_vec): (&str, Vec<&dyn rusqlite::ToSql>) = match scope.as_ref() {
        Some((norm, start, end)) => (
            "status != 'indexed' AND (path = ?1 OR (path >= ?2 AND path < ?3))",
            vec![norm, start, end],
        ),
        None => ("status != 'indexed'", Vec::new()),
    };
    let mut by_reason = BTreeMap::<&'static str, usize>::new();
    let mut total = 0usize;
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT status, count(*) FROM files WHERE {where_sql} GROUP BY status"
    ))?;
    for row in stmt.query_map(params_vec.as_slice(), |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, usize>(1)?))
    })? {
        let (status, count) = row?;
        total += count;
        if let Some(reason) = FileStatus::parse(&status).and_then(FileStatus::skip_reason) {
            *by_reason.entry(reason.as_str()).or_default() += count;
        }
    }
    if total == 0 {
        return Ok(None);
    }
    let mut largest_stmt = conn.prepare_cached(&format!(
        "SELECT path, status, size, COALESCE(language, '') FROM files
         WHERE {where_sql} ORDER BY size DESC, path ASC LIMIT 10"
    ))?;
    let largest: Vec<Value> = largest_stmt
        .query_map(params_vec.as_slice(), |r| {
            let path: String = r.get(0)?;
            let status: String = r.get(1)?;
            let bytes: i64 = r.get(2)?;
            let language: String = r.get(3)?;
            let reason = FileStatus::parse(&status)
                .and_then(FileStatus::skip_reason)
                .map_or("", |reason| reason.as_str());
            Ok(json!({"path": path, "status": status, "reason": reason, "bytes": bytes, "language": language}))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Some(json!({
        "total": total,
        "by_reason": by_reason,
        "largest": largest,
    })))
}

fn workspace_directory_coverage(conn: &Connection) -> Result<Option<Value>> {
    let Some(root_str) = read_metadata_optional(conn, MetadataKey::WorkspaceRoot)? else {
        return Ok(None);
    };
    let root = std::path::Path::new(&root_str);
    let Ok(output) = acdd_core::git::run_git_raw(root, &["ls-files", "-z"], None, &[], None) else {
        return Ok(None);
    };
    if !output.status.success() {
        return Ok(None);
    }
    let top_dir = |rel: &str| rel.split_once('/').map_or(".", |(dir, _)| dir).to_owned();
    let mut tracked_paths: BTreeSet<String> = BTreeSet::new();
    let mut tracked_by_dir: BTreeMap<String, usize> = BTreeMap::new();
    for raw in output.stdout.split(|b| *b == 0) {
        if raw.is_empty() {
            continue;
        }
        if let Ok(path) = std::str::from_utf8(raw) {
            if tracked_paths.insert(path.to_owned()) {
                *tracked_by_dir.entry(top_dir(path)).or_default() += 1;
            }
        }
    }
    if tracked_by_dir.is_empty() {
        return Ok(None);
    }
    let mut indexed_by_dir: BTreeMap<String, usize> = BTreeMap::new();
    let mut stmt = conn.prepare_cached("SELECT path FROM files WHERE status = 'indexed'")?;
    for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
        let path = row?;
        if tracked_paths.contains(&path) {
            *indexed_by_dir.entry(top_dir(&path)).or_default() += 1;
        }
    }
    let mut dirs: Vec<Value> = tracked_by_dir
        .into_iter()
        .map(|(dir, tracked)| {
            let indexed = indexed_by_dir.get(&dir).copied().unwrap_or(0);
            let share = if tracked == 0 {
                0.0
            } else {
                (indexed as f64) / (tracked as f64)
            };
            json!({"directory": dir, "indexed": indexed, "tracked": tracked, "share": share})
        })
        .collect();
    dirs.sort_by(|a, b| {
        b["tracked"]
            .as_u64()
            .cmp(&a["tracked"].as_u64())
            .then_with(|| a["directory"].as_str().cmp(&b["directory"].as_str()))
    });
    Ok(Some(json!(dirs)))
}

fn workspace_coverage(
    conn: &Connection,
    options: &QueryOptions,
    generation: &str,
) -> Result<Value> {
    let root = read_metadata(conn, MetadataKey::WorkspaceRoot)?;
    let linked_json = read_metadata_optional(conn, MetadataKey::AdapterLinkedWorkspaces)?
        .unwrap_or_else(|| "[]".into());
    let linked: Value = serde_json::from_str(&linked_json)?;
    let mut scopes = vec![json!({"name":"primary","root":root,"path_prefix":""})];
    if let Some(workspaces) = linked.as_array() {
        for workspace in workspaces {
            let (Some(name), Some(path)) = (
                workspace.get("name").and_then(Value::as_str),
                workspace.get("path").and_then(Value::as_str),
            ) else {
                continue;
            };
            scopes.push(json!({
                "name": name,
                "root": path,
                "path_prefix": format!("[{name}]/")
            }));
        }
    }
    scopes.sort_by(|left, right| left["name"].as_str().cmp(&right["name"].as_str()));
    let total = scopes.len();
    let linked_json = serde_json::to_string(&linked)?;
    let mut items = Vec::with_capacity(options.limit.min(total.saturating_sub(options.offset)));
    for scope in scopes.into_iter().skip(options.offset).take(options.limit) {
        let prefix = scope["path_prefix"].as_str().unwrap_or_default();
        let (overall, prod, tests) = workspace_coverage_totals(conn, prefix, &linked_json)?;
        let mut item = scope.as_object().cloned().unwrap_or_default();
        item.insert(
            CoverageStatus::Resolved.as_str().into(),
            json!(overall.resolved),
        );
        item.insert(
            CoverageStatus::Ambiguous.as_str().into(),
            json!(overall.ambiguous),
        );
        item.insert(
            CoverageStatus::Unresolved.as_str().into(),
            json!(overall.unresolved),
        );
        item.insert("external_imports".into(), json!(overall.external_imports));
        let mut health = overall.health();
        if let Some(map) = health.as_object_mut() {
            map.insert("prod".into(), prod.context_health());
            map.insert("tests".into(), tests.context_health());
        }
        item.insert("resolution_health".into(), health);
        let reasons = match workspace_diagnostic_reason_counts(conn, prefix, &linked_json) {
            Ok(counts) => json!({"availability":"available","counts":counts}),
            Err(error) if is_query_budget_exhaustion(&error) => json!({
                "availability":"unavailable",
                "cause":"canonical reason aggregation exceeded an existing SQLite query budget"
            }),
            Err(error) => return Err(error),
        };
        item.insert("diagnostic_reasons".into(), reasons);
        items.push(Value::Object(item));
    }
    Ok(paging::value(items, total, options, generation))
}

#[derive(Default)]
struct CoverageTotals {
    resolved: u64,
    ambiguous: u64,
    unresolved: u64,
    external_imports: u64,
    overflow: bool,
}

impl CoverageTotals {
    fn add(&mut self, status: &str, records: i64) {
        let Ok(records) = u64::try_from(records) else {
            self.overflow = true;
            return;
        };
        let slot = match status {
            s if s == CoverageStatus::Resolved.as_str() => &mut self.resolved,
            s if s == CoverageStatus::Ambiguous.as_str() => &mut self.ambiguous,
            s if s == CoverageStatus::Unresolved.as_str() => &mut self.unresolved,
            s if s == CoverageStatus::External.as_str() => &mut self.external_imports,
            _ => return,
        };
        match slot.checked_add(records) {
            Some(sum) => *slot = sum,
            None => self.overflow = true,
        }
    }

    fn health(&self) -> Value {
        if self.overflow {
            return json!({"availability":"unavailable","cause":"resolution status counts are outside the supported integer range"});
        }
        let Some(denominator) = self
            .resolved
            .checked_add(self.unresolved)
            .and_then(|total| total.checked_add(self.ambiguous))
        else {
            return json!({"availability":"unavailable","cause":"resolution status counts exceed the supported integer range"});
        };
        if denominator == 0 {
            return json!({"availability":"unavailable","cause":"no in-scope resolution references"});
        }
        json!({
            "availability":"available",
            "resolved":self.resolved,
            "denominator":denominator,
            "percent":self.resolved as f64 * 100.0 / denominator as f64
        })
    }

    fn context_health(&self) -> Value {
        let mut health = self.health();
        if let Some(map) = health.as_object_mut() {
            map.entry("resolved")
                .or_insert_with(|| json!(self.resolved));
            map.insert("unresolved".into(), json!(self.unresolved));
            map.insert("ambiguous".into(), json!(self.ambiguous));
            map.insert("external_imports".into(), json!(self.external_imports));
        }
        health
    }
}

fn for_each_workspace_row(
    conn: &Connection,
    select_from: &str,
    suffix: &str,
    prefix: &str,
    linked_json: &str,
    on_row: &mut dyn FnMut(&rusqlite::Row<'_>) -> Result<()>,
) -> Result<()> {
    let (filter, parameter) = if prefix.is_empty() {
        (format!("NOT {LINKED_PATH_SQL}"), linked_json)
    } else {
        ("substr(p.path,1,length(?1))=?1".to_owned(), prefix)
    };
    let sql = if suffix.is_empty() {
        format!("{select_from} WHERE {filter}")
    } else {
        format!("{select_from} WHERE {filter} {suffix}")
    };
    let budget = crate::store::reader::sql::QueryBudget::inherit_or(
        conn,
        acdd_core::contracts::limits::QueryBudgetClass::Interactive,
    );
    let mut statement = conn
        .prepare(&sql)
        .map_err(|e| budget.classify_err(e.into()))?;
    if !statement.readonly() {
        anyhow::bail!("query must be read-only");
    }
    let mut query = statement
        .query([parameter])
        .map_err(|e| budget.classify_err(e.into()))?;
    while let Some(row) = query.next().map_err(|e| budget.classify_err(e.into()))? {
        budget.check()?;
        on_row(row)?;
    }
    budget.check()?;
    Ok(())
}

fn workspace_coverage_totals(
    conn: &Connection,
    prefix: &str,
    linked_json: &str,
) -> Result<(CoverageTotals, CoverageTotals, CoverageTotals)> {
    let mut overall = CoverageTotals::default();
    let mut prod = CoverageTotals::default();
    let mut tests = CoverageTotals::default();
    for_each_workspace_row(
        conn,
        "SELECT p.path,c.status,sum(c.records),COALESCE(f.is_test,0) FROM coverage_language_counts c JOIN path_dictionary p ON p.path_id=c.path_id LEFT JOIN files f ON f.path=p.path",
        "AND COALESCE(f.generated,0)=0 GROUP BY p.path,c.status",
        prefix,
        linked_json,
        &mut |row| {
            let status = row.get_ref(1)?.as_str()?;
            let records = row.get::<_, i64>(2)?;
            overall.add(status, records);
            if row.get::<_, i64>(3)? != 0 {
                tests.add(status, records);
            } else {
                prod.add(status, records);
            }
            Ok(())
        },
    )?;
    Ok((overall, prod, tests))
}

fn workspace_diagnostic_reason_counts(
    conn: &Connection,
    prefix: &str,
    linked_json: &str,
) -> Result<Value> {
    let select_from = "SELECT c.status,c.reason_id FROM resolution_coverage c JOIN path_dictionary p ON p.path_id=c.path_id";
    let mut counts: BTreeMap<&'static str, BTreeMap<String, u64>> = UnresolvedReason::ALL
        .iter()
        .map(|reason| {
            (
                reason.as_str(),
                CoverageStatus::ALL
                    .iter()
                    .map(|status| (status.as_str().to_owned(), 0))
                    .collect(),
            )
        })
        .collect();

    for_each_workspace_row(conn, select_from, "", prefix, linked_json, &mut |row| {
        let status = row.get_ref(0)?.as_str()?;
        let reason = UnresolvedReason::from_id(row.get_ref(1)?.as_i64()?);
        if reason != UnresolvedReason::Unclassified || status != CoverageStatus::Resolved.as_str() {
            let count = counts
                .entry(reason.as_str())
                .or_default()
                .entry(status.to_owned())
                .or_default();
            *count = count.checked_add(1).ok_or_else(|| {
                anyhow::anyhow!(
                    "diagnostic reason reference count exceeds the supported integer range"
                )
            })?;
        }
        Ok(())
    })?;
    Ok(json!(counts))
}

/// Typed federated search output across code symbols, indexed docs, rules (`ARCH-*`/`INV-*`), and config.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FederatedSearchResult {
    pub pattern: String,
    pub scope: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<acdd_core::ports::code_client::SearchBucketPageView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs: Option<acdd_core::ports::code_client::SearchBucketPageView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<acdd_core::ports::code_client::SearchBucketPageView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<acdd_core::ports::code_client::SearchBucketPageView>,
}

/// Federated categorized search across code symbols, indexed docs, rules (`ARCH-*`/`INV-*`), and config.
pub fn search_federated(
    conn: &Connection,
    root: &std::path::Path,
    pattern: &str,
    options: &crate::store::symbols::SearchOptions<'_>,
    federated: &crate::store::symbols::FederatedSearch<'_>,
) -> Result<FederatedSearchResult> {
    use crate::store::symbols::{SearchOptions, SearchScope};
    let crate::store::symbols::FederatedSearch {
        scope,
        include_preview,
        include_pulse,
        lint,
    } = *federated;
    let generation = crate::store::paging::generation(conn, options.page)?;
    let needle = pattern.trim().to_ascii_lowercase();
    let path_filter_owned = crate::store::symbols::normalize_search_path(options.path)?;
    let path_filter = path_filter_owned.as_deref();
    let normalized_opts = SearchOptions {
        path: path_filter,
        ..*options
    };
    let mut out = FederatedSearchResult {
        pattern: pattern.to_owned(),
        scope: scope.as_str().to_owned(),
        nodes: None,
        docs: None,
        rules: None,
        config: None,
    };
    if matches!(scope, SearchScope::Code | SearchScope::All) {
        let covering_tests = |c: &Connection, id: &str, page: &QueryOptions| {
            crate::spectrum::traversal::test_discovery::tests_paged_with_path(
                c, id, None, "inbound", page,
            )
        };
        let code = crate::store::symbols::search_code_with_navigation(
            conn,
            root,
            pattern,
            &normalized_opts,
            include_preview,
            include_pulse,
            Some(&covering_tests),
        )?;
        out.nodes = Some(code.nodes);
        if scope == SearchScope::Code {
            return Ok(out);
        }
    }
    if matches!(scope, SearchScope::Docs | SearchScope::All) {
        let doc_opts = crate::store::reader::types::DocSearchOptions {
            doc_type: None,
            component: path_filter,
            include_excerpt: false,
            page: options.page,
        };
        let docs =
            crate::store::reader::docs::search_docs_with_literal_path(conn, pattern, &doc_opts)?;
        out.docs = Some(docs.sections);
    }
    let validated = matches!(
        scope,
        SearchScope::Rules | SearchScope::Config | SearchScope::All
    )
    .then(|| crate::reader::governance::load_governance(conn, lint))
    .transpose()?;
    let scoped = match (&validated, path_filter) {
        (Some(v), Some(prefix)) => {
            let (z, r) = crate::reader::governance::zones_and_rules_for_scope(conn, v, prefix)?;
            Some((
                z.into_iter().collect::<std::collections::BTreeSet<_>>(),
                r.into_iter().collect::<std::collections::BTreeSet<_>>(),
            ))
        }
        _ => None,
    };
    if matches!(scope, SearchScope::Rules | SearchScope::All) {
        let validated = validated.as_ref().expect("loaded for rules");
        out.rules = Some(search_rules_bucket(
            conn,
            validated,
            &needle,
            path_filter,
            scoped.as_ref().map(|(_, r)| r),
            options.page,
            &generation,
        )?);
    }
    if matches!(scope, SearchScope::Config | SearchScope::All) {
        let validated = validated.as_ref().expect("loaded for config");
        out.config = Some(search_config_bucket(
            conn,
            validated,
            &needle,
            path_filter,
            scoped.as_ref().map(|(z, _)| z),
            options.page,
            &generation,
        )?);
    }
    Ok(out)
}

fn path_matches_prefix(path: &str, prefix: &str) -> bool {
    path == prefix
        || path
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn paginate_bucket(
    all_hits: Vec<acdd_core::ports::code_client::SearchBucketHitView>,
    page: &QueryOptions,
    generation: &str,
) -> acdd_core::ports::code_client::SearchBucketPageView {
    let total = all_hits.len();
    let offset = page.offset;
    let limit = page.limit;
    let items: Vec<_> = all_hits.into_iter().skip(offset).take(limit).collect();
    let has_more = offset.saturating_add(items.len()) < total;
    let next_offset = has_more.then_some(offset.saturating_add(items.len()));
    acdd_core::ports::code_client::SearchBucketPageView {
        total: total as u64,
        offset,
        limit,
        has_more,
        next_offset,
        generation: Some(generation.to_owned()),
        items,
    }
}

fn search_rules_bucket(
    conn: &Connection,
    validated: &crate::spectrum::lint::ValidatedArchitectureRules,
    needle: &str,
    path_filter: Option<&str>,
    scoped_rules: Option<&std::collections::BTreeSet<String>>,
    page: &QueryOptions,
    generation: &str,
) -> Result<acdd_core::ports::code_client::SearchBucketPageView> {
    use acdd_core::ports::code_client::SearchBucketHitView;
    let mut hits = Vec::new();
    for rule in &validated.rules {
        if scoped_rules.is_some_and(|allowed| !allowed.contains(&rule.id)) {
            continue;
        }
        let msg = rule.message.as_deref().unwrap_or("");
        let inv = rule.common.invariant.as_deref().unwrap_or("");
        if needle.is_empty()
            || rule.id.to_ascii_lowercase().contains(needle)
            || msg.to_ascii_lowercase().contains(needle)
            || inv.to_ascii_lowercase().contains(needle)
        {
            hits.push(SearchBucketHitView {
                id: Some(rule.id.clone()),
                kind: Some("arch_rule".to_owned()),
                message: rule.message.clone(),
                ..Default::default()
            });
        }
    }
    let like = format!("%{needle}%");
    let mut stmt = conn.prepare(&format!(
        "SELECT n.name, json_extract(n.details,'$.{rule}'), p.path, n.line \
         FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id \
         WHERE (n.kind='invariant' OR n.name LIKE 'INV-%') \
         AND (lower(n.name) LIKE ?1 OR lower(coalesce(json_extract(n.details,'$.{rule}'),'')) LIKE ?1) \
         ORDER BY n.name, p.path, n.line",
        rule = crate::models::details::NodeDetailKey::RULE
    ))?;
    let mut rows = stmt.query(rusqlite::params![like])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(2)?;
        if path_filter.is_some_and(|prefix| !path_matches_prefix(&path, prefix)) {
            continue;
        }
        hits.push(SearchBucketHitView {
            id: Some(row.get::<_, String>(0)?),
            kind: Some("invariant".to_owned()),
            message: row.get::<_, Option<String>>(1)?,
            path: Some(path),
            line: Some(usize::try_from(row.get::<_, u64>(3)?).unwrap_or(0)),
            ..Default::default()
        });
    }
    Ok(paginate_bucket(hits, page, generation))
}

fn search_config_bucket(
    conn: &Connection,
    validated: &crate::spectrum::lint::ValidatedArchitectureRules,
    needle: &str,
    path_filter: Option<&str>,
    scoped_zones: Option<&std::collections::BTreeSet<String>>,
    page: &QueryOptions,
    generation: &str,
) -> Result<acdd_core::ports::code_client::SearchBucketPageView> {
    use acdd_core::ports::code_client::SearchBucketHitView;
    let mut hits = Vec::new();
    for (zone, globs) in &validated.arch.zones {
        if scoped_zones.is_some_and(|allowed| !allowed.contains(zone)) {
            continue;
        }
        if needle.is_empty()
            || zone.to_ascii_lowercase().contains(needle)
            || globs
                .iter()
                .any(|g| g.to_ascii_lowercase().contains(needle))
        {
            hits.push(SearchBucketHitView {
                kind: Some("lint_zone".to_owned()),
                name: Some(zone.clone()),
                ..Default::default()
            });
        }
    }
    let like = format!("%{needle}%");
    let mut stmt = conn.prepare(
        "SELECT path, language FROM files \
         WHERE status = 'indexed' \
         AND (path LIKE '%.toml' OR path LIKE '%.yaml' OR path LIKE '%.yml' OR path LIKE '%.json') \
         AND lower(path) LIKE ?1 ORDER BY path",
    )?;
    let mut rows = stmt.query(rusqlite::params![like])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        if path_filter.is_some_and(|prefix| !path_matches_prefix(&path, prefix)) {
            continue;
        }
        hits.push(SearchBucketHitView {
            kind: Some("config_file".to_owned()),
            path: Some(path),
            language: Some(row.get::<_, String>(1)?),
            ..Default::default()
        });
    }
    Ok(paginate_bucket(hits, page, generation))
}
