mod navigation;
mod projection;
mod query;

#[cfg(feature = "lint")]
use crate::db::lint::ValidatedArchitectureRules;
use crate::db::reader::docs::search_docs_with_literal_path;
#[cfg(feature = "lint")]
use crate::db::reader::governance::load_governance;
use crate::db::reader::types::DocSearchOptions;
use crate::db::symbols::types::{FederatedSearch, SearchOptions, SearchScope};
use crate::models::details::NodeDetailKey;
use acdd_core::response::QueryOptions;
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::Path;

pub use navigation::search_results_with_navigation;
pub use projection::SearchSignatureHit;

/// Search indexed symbols using one bounded options contract.
pub fn search_with_options(
    conn: &Connection,
    pattern: &str,
    options: &SearchOptions<'_>,
) -> Result<Value> {
    let (pattern, page) = query::search_typed(conn, pattern, options)?;
    let caller_counts = if !options.exact {
        let ids: Vec<&str> = page.items.iter().map(|hit| hit.id.as_str()).collect();
        Some(projection::batched_inbound_caller_counts(conn, &ids)?)
    } else {
        None
    };
    let items: Vec<Value> = page
        .items
        .iter()
        .map(|hit| {
            let count = caller_counts
                .as_ref()
                .map(|counts| counts.get(&hit.id).copied().unwrap_or(0));
            hit.to_wire_json(count)
        })
        .collect::<Result<_>>()?;
    Ok(json!({"pattern": pattern, "nodes": page.into_page_json(items)}))
}

/// Federated categorized search across code symbols, indexed docs, rules (`ARCH-*`/`INV-*`), and config.
pub fn search_federated(
    conn: &Connection,
    root: &Path,
    pattern: &str,
    options: &SearchOptions<'_>,
    federated: &FederatedSearch<'_>,
) -> Result<Value> {
    let FederatedSearch {
        scope,
        include_preview,
        include_pulse,
        lint,
    } = *federated;
    let generation = crate::db::paging::generation(conn, options.page)?;
    let needle = pattern.trim().to_ascii_lowercase();
    let path_filter_owned = query::normalize_search_path(options.path)?;
    let path_filter = path_filter_owned.as_deref();
    let normalized_opts = SearchOptions {
        path: path_filter,
        ..*options
    };
    let mut out = serde_json::Map::new();
    out.insert("pattern".into(), json!(pattern));
    out.insert("scope".into(), json!(scope.as_str()));
    if matches!(scope, SearchScope::Code | SearchScope::All) {
        let code = navigation::search_code_with_navigation(
            conn,
            root,
            pattern,
            &normalized_opts,
            include_preview,
            include_pulse,
        )?;
        if scope == SearchScope::Code {
            return Ok(code);
        }
        if let Some(nodes) = code.get("nodes") {
            out.insert("nodes".into(), nodes.clone());
        }
    }
    if matches!(scope, SearchScope::Docs | SearchScope::All) {
        let doc_opts = DocSearchOptions {
            doc_type: None,
            component: path_filter,
            include_excerpt: false,
            page: options.page,
        };
        let docs = search_docs_with_literal_path(conn, pattern, &doc_opts)?;
        let sections = docs
            .get("sections")
            .cloned()
            .unwrap_or_else(|| paginate_bucket(Vec::new(), options.page, &generation));
        out.insert("docs".into(), sections);
    }
    #[cfg(feature = "lint")]
    let validated = matches!(
        scope,
        SearchScope::Rules | SearchScope::Config | SearchScope::All
    )
    .then(|| load_governance(conn, lint))
    .transpose()?;
    #[cfg(feature = "lint")]
    let scoped = match (&validated, path_filter) {
        (Some(v), Some(prefix)) => {
            let (z, r) = crate::db::reader::governance::zones_and_rules_for_scope(conn, v, prefix)?;
            Some((
                z.into_iter().collect::<std::collections::BTreeSet<_>>(),
                r.into_iter().collect::<std::collections::BTreeSet<_>>(),
            ))
        }
        _ => None,
    };
    #[cfg(not(feature = "lint"))]
    let scoped = {
        let _ = lint;
        None::<(
            std::collections::BTreeSet<String>,
            std::collections::BTreeSet<String>,
        )>
    };
    if matches!(scope, SearchScope::Rules | SearchScope::All) {
        #[cfg(feature = "lint")]
        let validated = validated.as_ref().expect("loaded for rules");
        out.insert(
            "rules".into(),
            search_rules_bucket(
                conn,
                #[cfg(feature = "lint")]
                validated,
                &needle,
                path_filter,
                scoped.as_ref().map(|(_, r)| r),
                options.page,
                &generation,
            )?,
        );
    }
    if matches!(scope, SearchScope::Config | SearchScope::All) {
        #[cfg(feature = "lint")]
        let validated = validated.as_ref().expect("loaded for config");
        out.insert(
            "config".into(),
            search_config_bucket(
                conn,
                #[cfg(feature = "lint")]
                validated,
                &needle,
                path_filter,
                scoped.as_ref().map(|(z, _)| z),
                options.page,
                &generation,
            )?,
        );
    }
    Ok(Value::Object(out))
}

fn path_matches_prefix(path: &str, prefix: &str) -> bool {
    path == prefix
        || path
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn paginate_bucket(all_hits: Vec<Value>, page: &QueryOptions, generation: &str) -> Value {
    let total = all_hits.len();
    let offset = page.offset;
    let limit = page.limit;
    let items: Vec<Value> = all_hits.into_iter().skip(offset).take(limit).collect();
    let has_more = offset.saturating_add(items.len()) < total;
    let next_offset = has_more.then_some(offset.saturating_add(items.len()));
    json!({
        "total": total,
        "offset": offset,
        "limit": limit,
        "has_more": has_more,
        "next_offset": next_offset,
        "generation": generation,
        "items": items,
    })
}

fn search_rules_bucket(
    conn: &Connection,
    #[cfg(feature = "lint")] validated: &ValidatedArchitectureRules,
    needle: &str,
    path_filter: Option<&str>,
    scoped_rules: Option<&std::collections::BTreeSet<String>>,
    page: &QueryOptions,
    generation: &str,
) -> Result<Value> {
    let mut hits = Vec::new();
    #[cfg(not(feature = "lint"))]
    let _ = scoped_rules;
    #[cfg(feature = "lint")]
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
            hits.push(json!({"id": rule.id, "kind": "arch_rule", "message": rule.message, "invariant": rule.common.invariant}));
        }
    }
    let like = format!("%{needle}%");
    let mut stmt = conn.prepare(&format!(
        "SELECT n.name, json_extract(n.details,'$.{rule}'), p.path, n.line \
         FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id \
         WHERE (n.kind='invariant' OR n.name LIKE 'INV-%') \
         AND (lower(n.name) LIKE ?1 OR lower(coalesce(json_extract(n.details,'$.{rule}'),'')) LIKE ?1) \
         ORDER BY n.name, p.path, n.line",
        rule = NodeDetailKey::RULE
    ))?;
    let mut rows = stmt.query(rusqlite::params![like])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(2)?;
        if path_filter.is_some_and(|prefix| !path_matches_prefix(&path, prefix)) {
            continue;
        }
        hits.push(json!({
            "id": row.get::<_, String>(0)?,
            "kind": "invariant",
            "rule": row.get::<_, Option<String>>(1)?,
            "path": path,
            "line": row.get::<_, u64>(3)?,
        }));
    }
    Ok(paginate_bucket(hits, page, generation))
}

fn search_config_bucket(
    conn: &Connection,
    #[cfg(feature = "lint")] validated: &ValidatedArchitectureRules,
    needle: &str,
    path_filter: Option<&str>,
    scoped_zones: Option<&std::collections::BTreeSet<String>>,
    page: &QueryOptions,
    generation: &str,
) -> Result<Value> {
    let mut hits = Vec::new();
    #[cfg(not(feature = "lint"))]
    let _ = scoped_zones;
    #[cfg(feature = "lint")]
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
            hits.push(json!({"kind": "lint_zone", "name": zone, "globs": globs}));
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
        hits.push(
            json!({"kind": "config_file", "path": path, "language": row.get::<_, String>(1)?}),
        );
    }
    Ok(paginate_bucket(hits, page, generation))
}

/// Runs the canonical RRF/FTS5 search ranking and projects hits with bounded indexed signatures.
pub fn search_signature_hits(
    conn: &Connection,
    pattern: &str,
    options: &SearchOptions<'_>,
    signature_char_limit: usize,
) -> Result<Vec<SearchSignatureHit>> {
    let (_, page) = query::search_typed(conn, pattern, options)?;
    if page.items.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<&str> = page.items.iter().map(|hit| hit.id.as_str()).collect();
    let metadata = projection::indexed_node_metadata(conn, &ids)?;
    // Distinct `calls` callers per hit in one batched query, so reuse candidates rank by inbound usage.
    let mut stmt = conn.prepare(&format!(
        "SELECT n.id, (SELECT count(DISTINCT e.src_hash) FROM edges e WHERE e.dst_hash = n.node_hash AND e.kind = '{}') \
         FROM nodes n JOIN json_each(?1) j ON j.value = n.id",
        crate::models::tags::EdgeKind::Calls.as_str()
    ))?;
    let callers = stmt
        .query_map([serde_json::to_string(&ids)?], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, u64>(1)?))
        })?
        .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?;
    Ok(page
        .items
        .into_iter()
        .filter(|hit| !hit.qualname.is_empty())
        .map(|hit| {
            let signature = metadata
                .get(&hit.id)
                .and_then(|meta| meta.signature.as_deref())
                .map(|sig| projection::bounded_signature(sig, signature_char_limit))
                .unwrap_or_default();
            SearchSignatureHit {
                callers: callers.get(&hit.id).copied().unwrap_or(0),
                qualname: hit.qualname,
                path: hit.path,
                line: hit.line,
                end_line: hit.end_line,
                signature,
            }
        })
        .collect())
}
