use super::pipeline_session::PipelineDbSession;
use crate::models::{
    tags::{LanguageId, NodeKind},
    Node,
};
use anyhow::Result;
use rusqlite::{params, OptionalExtension};
use std::collections::{BTreeMap, BTreeSet};

pub fn load_component_owners_map(session: &PipelineDbSession) -> Result<BTreeMap<String, String>> {
    let mut st = session.connection.prepare(
        "SELECT path.path,owner.path FROM nodes n JOIN path_dictionary path ON path.path_id=n.path_id JOIN path_dictionary owner ON owner.path_id=n.owner_path_id WHERE n.kind='component'",
    )?;
    let rows = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
    Ok(rows)
}

pub fn load_unmodified_module_owners(
    session: &PipelineDbSession,
    modified: &BTreeSet<String>,
) -> Result<Vec<String>> {
    session
        .populate_temp_text_frontier("delta_modified_paths", modified.iter().map(String::as_str))?;
    let mut st = session.connection.prepare(
        "SELECT owner.path FROM nodes n JOIN path_dictionary owner ON owner.path_id=n.owner_path_id WHERE n.kind='module' AND owner.path NOT IN(SELECT key FROM temp.delta_modified_paths)",
    )?;
    let rows = st
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn load_python_module_paths(session: &PipelineDbSession) -> Result<Vec<(String, String)>> {
    let mut statement = session.connection.prepare(
        "SELECT owner.path,n.qualname FROM nodes n JOIN path_dictionary owner ON owner.path_id=n.owner_path_id WHERE n.kind='module' AND n.language='python'",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn load_route_include_details(session: &PipelineDbSession) -> Result<Vec<(String, String)>> {
    let mut statement = session.connection.prepare(
        "SELECT owner.path,n.details FROM nodes n JOIN path_dictionary owner ON owner.path_id=n.owner_path_id WHERE n.kind='route' AND json_extract(n.details,'$.include_module') IS NOT NULL",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn load_old_semantic_keys(
    session: &PipelineDbSession,
    seeds: &BTreeSet<String>,
) -> Result<Vec<String>> {
    session.populate_temp_text_frontier("delta_frontier_text", seeds.iter().map(String::as_str))?;
    let mut old = session.connection.prepare(
        "SELECT k.key FROM shared_owners s JOIN shared_keys k ON k.key_hash=s.key_hash JOIN path_dictionary p ON p.path_id=s.owner_id WHERE s.kind_id=1 AND p.path IN(SELECT key FROM temp.delta_frontier_text) AND typeof(k.key)='text' AND k.key LIKE 'semantic:%'",
    )?;
    let rows = old
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn load_shared_owners_for_text_keys(
    session: &PipelineDbSession,
    keys: &BTreeSet<String>,
) -> Result<Vec<String>> {
    session.populate_temp_text_frontier("delta_frontier_text", keys.iter().map(String::as_str))?;
    let mut owners = session.connection.prepare(
        "SELECT DISTINCT p.path FROM shared_owners s JOIN shared_keys k ON k.key_hash=s.key_hash JOIN path_dictionary p ON p.path_id=s.owner_id WHERE s.kind_id=1 AND k.key IN(SELECT key FROM temp.delta_frontier_text)",
    )?;
    let rows = owners
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn query_named_domain_owners(
    session: &PipelineDbSession,
    selectors: &[(String, String, String, bool)],
    mut on_match: impl FnMut(String, String, String, bool),
) -> Result<()> {
    let mut query = session.connection.prepare(
        "SELECT DISTINCT p.path FROM shared_owners domain JOIN shared_keys dk ON dk.key_hash=domain.key_hash JOIN path_dictionary p ON p.path_id=domain.owner_id WHERE domain.kind_id=1 AND domain.key_hash=?1 AND dk.key=?2 AND (?3='' OR EXISTS(SELECT 1 FROM shared_owners key_owner JOIN shared_keys kk ON kk.key_hash=key_owner.key_hash WHERE key_owner.owner_id=domain.owner_id AND key_owner.kind_id=1 AND key_owner.key_hash IN(?4,?5) AND kk.key IN(?3,'')))",
    )?;
    for (owner, domain, key, definition) in selectors {
        for row in query.query_map(
            params![
                crate::models::stable_hash64(domain),
                domain,
                key,
                crate::models::stable_hash64(key),
                crate::models::stable_hash64("")
            ],
            |row| row.get::<_, String>(0),
        )? {
            on_match(row?, owner.clone(), domain.clone(), *definition);
        }
    }
    Ok(())
}

fn query_frontier_text_set(
    session: &PipelineDbSession,
    keys: &BTreeSet<String>,
    sql: &str,
) -> Result<BTreeSet<String>> {
    if keys.is_empty() {
        return Ok(BTreeSet::new());
    }
    session.populate_temp_text_frontier("delta_frontier_text", keys.iter().map(String::as_str))?;
    let mut owners = BTreeSet::new();
    let mut statement = session.connection.prepare(sql)?;
    for row in statement.query_map([], |row| row.get::<_, String>(0))? {
        owners.insert(row?);
    }
    Ok(owners)
}

fn query_frontier_text_pairs(
    session: &PipelineDbSession,
    keys: &BTreeSet<String>,
    sql: &str,
) -> Result<Vec<(String, String)>> {
    session.populate_temp_text_frontier("delta_frontier_text", keys.iter().map(String::as_str))?;
    let mut stmt = session.connection.prepare_cached(sql)?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn load_persisted_possible_call_owners(
    session: &PipelineDbSession,
    changed_rust_paths: &BTreeSet<String>,
) -> Result<BTreeSet<String>> {
    query_frontier_text_set(
        session,
        changed_rust_paths,
        "SELECT DISTINCT owner.path FROM edge_occurrences candidate JOIN nodes target ON target.node_hash=candidate.dst_hash JOIN path_dictionary target_path ON target_path.path_id=target.path_id JOIN path_dictionary owner ON owner.path_id=candidate.owner_id WHERE candidate.kind='possible_calls' AND target_path.path IN(SELECT key FROM temp.delta_frontier_text)",
    )
}

pub fn load_unchanged_trait_dispatch_owners(
    session: &PipelineDbSession,
    implementation_methods: &BTreeSet<String>,
) -> Result<BTreeSet<String>> {
    query_frontier_text_set(
        session,
        implementation_methods,
        "SELECT DISTINCT owner.path FROM edge_occurrences call JOIN nodes declaration ON declaration.node_hash=call.dst_hash JOIN path_dictionary owner ON owner.path_id=call.owner_id WHERE call.kind='calls' AND declaration.kind='method' AND declaration.name IN(SELECT key FROM temp.delta_frontier_text) AND EXISTS(SELECT 1 FROM resolution_coverage coverage JOIN coverage_expressions expression ON expression.expression_id=coverage.expression_id WHERE coverage.path_id=call.owner_id AND coverage.line=call.line AND expression.expression='trait_object_dispatch')",
    )
}

pub fn load_import_edges_for_owner_pair(
    session: &PipelineDbSession,
    owner: &str,
    upstream: &str,
) -> Result<Vec<(usize, String, String)>> {
    let mut statement = session.connection.prepare(
        "SELECT DISTINCT edge.line,evidence.evidence,target.kind FROM edge_occurrences edge JOIN nodes target ON target.node_hash=edge.dst_hash JOIN path_dictionary owner ON owner.path_id=edge.owner_id JOIN path_dictionary target_path ON target_path.path_id=target.path_id JOIN coverage_evidence evidence ON evidence.evidence_id=edge.evidence_id WHERE owner.path=?1 AND target_path.path=?2 AND edge.kind='imports'",
    )?;
    let rows = statement
        .query_map([owner, upstream], |row| {
            Ok((
                row.get::<_, usize>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn load_frontier_local_facts_only_blobs(
    session: &PipelineDbSession,
    paths: &[&str],
) -> Result<Vec<Vec<u8>>> {
    session.populate_temp_text_frontier("delta_frontier_text", paths.iter().copied())?;
    let mut st = session.connection.prepare(
        "SELECT facts_blob FROM local_facts WHERE path IN(SELECT key FROM temp.delta_frontier_text)",
    )?;
    let rows = st
        .query_map([], |row| row.get::<_, Vec<u8>>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn load_module_exports_names(
    session: &PipelineDbSession,
    providers: &BTreeSet<String>,
) -> Result<Vec<String>> {
    session
        .populate_temp_text_frontier("delta_frontier_text", providers.iter().map(String::as_str))?;
    let mut st = session.connection.prepare(
        "SELECT json_extract(binding.value,'$.name'),json_extract(binding.value,'$.local') FROM path_dictionary p JOIN nodes n INDEXED BY idx_nodes_path ON n.path_id=p.path_id JOIN json_each(n.details,'$.exports') binding WHERE p.path IN(SELECT key FROM temp.delta_frontier_text) AND n.kind='module'",
    )?;
    let mut names = Vec::new();
    for row in st.query_map([], |row| {
        Ok((
            row.get::<_, Option<String>>(0)?,
            row.get::<_, Option<String>>(1)?,
        ))
    })? {
        let (public, local) = row?;
        names.extend(public.into_iter().chain(local));
    }
    Ok(names)
}

pub fn load_changed_resolution_symbols(
    session: &PipelineDbSession,
    changed_resolution: &BTreeSet<String>,
) -> Result<Vec<(String, String, String, String)>> {
    session.populate_temp_text_frontier(
        "delta_changed_resolution",
        changed_resolution.iter().map(String::as_str),
    )?;
    if changed_resolution.is_empty() {
        return Ok(Vec::new());
    }
    let mut st = session.connection.prepare(
        "SELECT owner.path,n.name,n.qualname,n.kind FROM nodes n JOIN path_dictionary owner ON owner.path_id=n.owner_path_id WHERE owner.path IN(SELECT key FROM temp.delta_changed_resolution)",
    )?;
    let rows = st
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn load_previous_module_identity(
    session: &PipelineDbSession,
    path: &str,
) -> Result<Option<(String, String, String)>> {
    let mut st = session.connection.prepare_cached(
        "SELECT n.id,n.qualname,n.language FROM nodes n JOIN path_dictionary owner ON owner.path_id=n.owner_path_id WHERE owner.path=?1 AND n.kind='module'",
    )?;
    Ok(st
        .query_row([path], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?)
}

pub fn load_dependency_owners_for_changed_resolution(
    session: &PipelineDbSession,
) -> Result<Vec<String>> {
    let mut st = session.connection.prepare(
        "SELECT p.path FROM dependencies d JOIN path_dictionary p ON p.path_id=d.owner_id WHERE d.target_hash IN(SELECT path_hash FROM files WHERE path IN(SELECT key FROM temp.delta_changed_resolution))",
    )?;
    let rows = st
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn load_html_render_owners(
    session: &PipelineDbSession,
    target_hashes: impl IntoIterator<Item = i64>,
) -> Result<Vec<(String, String, i64)>> {
    session.populate_temp_int_frontier("delta_frontier_int", target_hashes)?;
    let mut st = session.connection.prepare(
        "SELECT p.path,d.symbol,d.target_hash FROM dependencies d JOIN path_dictionary p ON p.path_id=d.owner_id WHERE d.kind='renders' AND d.target_hash IN(SELECT key FROM temp.delta_frontier_int)",
    )?;
    let rows = st
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn load_shared_owners_for_names(
    session: &PipelineDbSession,
    names: &BTreeSet<String>,
) -> Result<Vec<String>> {
    session.populate_temp_int_frontier(
        "delta_frontier_int",
        names.iter().map(|name| crate::models::stable_hash64(name)),
    )?;
    session.populate_temp_text_frontier("delta_frontier_text", names.iter().map(String::as_str))?;
    let mut st = session.connection.prepare(
        "SELECT p.path FROM shared_owners s JOIN shared_keys k ON k.key_hash=s.key_hash LEFT JOIN nodes key_node ON typeof(k.key)='integer' AND key_node.node_id=k.key JOIN path_dictionary p ON p.path_id=s.owner_id WHERE s.kind_id=1 AND s.key_hash IN(SELECT key FROM temp.delta_frontier_int) AND (CASE WHEN typeof(k.key)='integer' THEN key_node.qualname ELSE k.key END) IN(SELECT key FROM temp.delta_frontier_text)",
    )?;
    let rows = st
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn load_importing_owners(
    session: &PipelineDbSession,
    frontier: &BTreeSet<String>,
) -> Result<Vec<(String, String)>> {
    query_frontier_text_pairs(
        session,
        frontier,
        "SELECT DISTINCT owner.path,target.path FROM dependencies d JOIN path_dictionary owner ON owner.path_id=d.owner_id JOIN files target ON target.path_hash=d.target_hash WHERE d.kind='imports' AND target.path IN(SELECT key FROM temp.delta_frontier_text)",
    )
}

pub fn load_rendered_targets(
    session: &PipelineDbSession,
    providers: &[&str],
) -> Result<Vec<String>> {
    session.populate_temp_text_frontier("delta_frontier_text", providers.iter().copied())?;
    let mut old_targets = session.connection.prepare(
        "SELECT DISTINCT f.path FROM dependencies d JOIN path_dictionary owner ON owner.path_id=d.owner_id JOIN files f ON f.path_hash=d.target_hash WHERE d.kind='renders' AND owner.path IN(SELECT key FROM temp.delta_frontier_text)",
    )?;
    let rows = old_targets
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn load_html_include_targets(
    session: &PipelineDbSession,
    frontier: &BTreeSet<String>,
) -> Result<Vec<(String, String)>> {
    query_frontier_text_pairs(
        session,
        frontier,
        "SELECT owner.path,f.path FROM dependencies d JOIN path_dictionary owner ON owner.path_id=d.owner_id JOIN files f ON f.path_hash=d.target_hash WHERE d.kind='includes' AND owner.path IN(SELECT key FROM temp.delta_frontier_text)",
    )
}

pub fn load_html_include_dependents(
    session: &PipelineDbSession,
    target_hashes: impl IntoIterator<Item = i64>,
) -> Result<Vec<(i64, String)>> {
    session.populate_temp_int_frontier("delta_frontier_int", target_hashes)?;
    let mut incoming = session.connection.prepare_cached(
        "SELECT DISTINCT d.target_hash, owner.path FROM dependencies d JOIN path_dictionary owner ON owner.path_id=d.owner_id WHERE d.kind='includes' AND d.target_hash IN(SELECT key FROM temp.delta_frontier_int)",
    )?;
    let rows = incoming
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn load_modified_template_loader_roots(
    session: &PipelineDbSession,
) -> Result<Vec<(String, String)>> {
    let mut st = session.connection.prepare(
        "SELECT p.path,n.name FROM path_dictionary p JOIN nodes n ON n.path_id=p.path_id WHERE p.path IN(SELECT key FROM temp.delta_modified_paths) AND n.kind='template_loader_root'",
    )?;
    let rows = st
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn load_template_loader_providers_by_roots(
    session: &PipelineDbSession,
    roots: &BTreeSet<String>,
) -> Result<Vec<String>> {
    session.populate_temp_text_frontier("delta_frontier_text", roots.iter().map(String::as_str))?;
    let mut st = session.connection.prepare(
        "SELECT DISTINCT p.path FROM nodes n INDEXED BY idx_nodes_name JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.name IN(SELECT key FROM temp.delta_frontier_text) AND n.kind='template_loader_root'",
    )?;
    let rows = st
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn load_route_catalog(session: &PipelineDbSession) -> Result<Vec<Node>> {
    let mut routes = session.connection.prepare(
        "SELECT n.id,n.name,n.qualname,p.path,n.line,n.end_line,n.is_test,n.language,n.generated,n.details FROM nodes n INDEXED BY idx_nodes_kind JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.kind='route'",
    )?;
    let selected = routes
        .query_map([], |row| {
            let details: String = row.get(9)?;
            Ok(Node {
                native_semantic: None,
                id: row.get(0)?,
                kind: NodeKind::Route,
                name: row.get(1)?,
                qualname: row.get(2)?,
                path: row.get(3)?,
                line: row.get(4)?,
                end_line: row.get(5)?,
                is_test: row.get(6)?,
                language: LanguageId::parse(&row.get::<_, String>(7)?)
                    .ok_or(rusqlite::Error::InvalidQuery)?,
                generated: row.get(8)?,
                details: serde_json::from_str(&details).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        9,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(selected)
}

pub fn load_node_search_matches(
    session: &PipelineDbSession,
    terms: &[String],
) -> Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    let mut st = session.connection.prepare(
        "SELECT n.id,n.qualname FROM node_search s JOIN nodes n ON n.node_hash=s.rowid WHERE node_search MATCH ?1",
    )?;
    for chunk in terms.chunks(32) {
        let query = chunk
            .iter()
            .map(|term| format!("\"{term}\""))
            .collect::<Vec<_>>()
            .join(" OR ");
        for row in st.query_map([query], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })? {
            out.push(row?);
        }
    }
    Ok(out)
}

pub fn load_dotted_qualnames(session: &PipelineDbSession) -> Result<Vec<(String, String)>> {
    let mut st = session
        .connection
        .prepare("SELECT id,qualname FROM nodes WHERE instr(qualname,'.')>0")?;
    let rows = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn load_hydration_candidate_nodes(
    session: &PipelineDbSession,
    tokens: &BTreeSet<String>,
    suffix_ids: &BTreeSet<String>,
) -> Result<Vec<(Node, bool)>> {
    session
        .populate_temp_text_frontier("delta_frontier_text", tokens.iter().map(String::as_str))?;
    session.populate_temp_text_frontier(
        "delta_frontier_text_2",
        suffix_ids.iter().map(String::as_str),
    )?;
    let sql = "SELECT n.id,n.kind,n.name,n.qualname,p.path,n.line,n.end_line,n.is_test,n.language,n.generated,n.details,EXISTS(SELECT 1 FROM shared_owners s JOIN shared_keys k ON k.key_hash=s.key_hash WHERE s.kind_id=2 AND s.key_hash=n.node_hash AND k.key=n.id) FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.id IN(SELECT id FROM nodes WHERE kind='module' UNION SELECT id FROM nodes WHERE name IN(SELECT key FROM temp.delta_frontier_text) UNION SELECT id FROM nodes WHERE qualname IN(SELECT key FROM temp.delta_frontier_text) UNION SELECT n2.id FROM shared_owners s JOIN shared_keys k ON k.key_hash=s.key_hash JOIN nodes n2 ON n2.node_hash=s.key_hash AND n2.id=k.key WHERE s.kind_id=2 UNION SELECT key FROM temp.delta_frontier_text_2)";
    let mut st = session.connection.prepare(sql)?;
    let rows = st
        .query_map([], |r| {
            let node = Node {
                native_semantic: None,
                id: r.get(0)?,
                kind: NodeKind::parse(&r.get::<_, String>(1)?)
                    .ok_or(rusqlite::Error::InvalidQuery)?,
                name: r.get(2)?,
                qualname: r.get(3)?,
                path: r.get(4)?,
                line: r.get(5)?,
                end_line: r.get(6)?,
                is_test: r.get(7)?,
                language: LanguageId::parse(&r.get::<_, String>(8)?)
                    .ok_or(rusqlite::Error::InvalidQuery)?,
                generated: r.get(9)?,
                details: serde_json::from_str(&r.get::<_, String>(10)?).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        10,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?,
            };
            let is_shared_owner: bool = r.get(11)?;
            Ok((node, is_shared_owner))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}
