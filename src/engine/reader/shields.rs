//! Mode-aware `acdd_read` pre-edit shields (`<= 250 B` UTF-8-safe), search annotations, and `Delta` pulse.

use acdd_core::model::ReadMode;
use acdd_index::db::reader::{
    batch_enclosing_for_paths, find_enclosing_range, EnclosingSymbol, PreloadedGovernance,
};
use acdd_index::scanner::Adapter;
use anyhow::Context as _;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

use super::search::{
    is_directory_or_glob_search, walk_search_scope_files, ScopedSearchFile, SearchHit,
};

const PRE_EDIT_SHIELD_MAX_BYTES: usize = 250;

pub(super) fn graph_signals(
    conn: &Connection,
    path: &str,
    node: Option<&Value>,
    adapter: &Adapter,
    preloaded: Option<&PreloadedReadData>,
) -> anyhow::Result<Value> {
    let preloaded_gov = preloaded.and_then(|p| p.gov.as_ref());
    let id = node.and_then(|n| n["id"].as_str()).unwrap_or("");
    let ((edges, callers, implementations, invariants), tests) = if let Some(pre) = preloaded {
        let stats = if !id.is_empty() {
            pre.id_edge_stats.get(id).copied()
        } else {
            pre.edge_stats.get(path).copied()
        }
        .unwrap_or((0, 0, 0, 0));
        let tests = preloaded_gov
            .and_then(|g| g.cached_summary(path))
            .map(|s| s.covering_tests.len() as u64)
            .unwrap_or(0);
        (stats, tests)
    } else {
        let stats: (u64, u64, u64, u64) = conn.query_row(
            "WITH selected(hash) AS (SELECT n.node_hash FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE (?1!='' AND n.id=?1) OR (?1='' AND p.path=?2)) SELECT count(*),count(DISTINCT CASE WHEN e.kind='calls' AND e.dst_hash IN (SELECT hash FROM selected) THEN e.src_hash END),coalesce(sum(e.kind IN ('implements','inherits') AND e.dst_hash IN (SELECT hash FROM selected)),0),coalesce(sum(e.kind='governs' AND e.dst_hash IN (SELECT hash FROM selected)),0) FROM edges e WHERE e.src_hash IN (SELECT hash FROM selected) OR e.dst_hash IN (SELECT hash FROM selected)",
            rusqlite::params![id, path],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        let page = super::QueryOptions::resolve(&adapter.response, Some(1), 0, None, None)?;
        let tests = acdd_index::db::symbols::tests_paged_with_path(
            conn,
            if id.is_empty() { path } else { id },
            None,
            "inbound",
            &page,
        )
        .ok()
        .filter(|v| v["discovery_method"] == "graph")
        .and_then(|v| v["nodes"]["total"].as_u64())
        .unwrap_or(0);
        (stats, tests)
    };
    let mut pulse = serde_json::Map::new();
    for (key, val) in [
        ("edges", edges),
        ("callers", callers),
        ("covering_tests", tests),
        ("implementations", implementations),
        ("invariants", invariants),
    ] {
        if val > 0 {
            pulse.insert(key.into(), json!(val));
        }
    }
    if !id.is_empty() && implementations > 0 {
        let sibs: Vec<String> = if let Some(pre) = preloaded {
            pre.id_siblings.get(id).cloned().unwrap_or_default()
        } else if let Ok(mut stmt) = conn.prepare_cached(
            "SELECT DISTINCT src.name FROM edges e \
             JOIN nodes dst ON dst.node_hash = e.dst_hash \
             JOIN nodes src ON src.node_hash = e.src_hash \
             WHERE dst.id = ?1 AND e.kind IN ('implements','inherits') \
             ORDER BY src.name ASC LIMIT 3",
        ) {
            stmt.query_map([id], |r| r.get::<_, String>(0))
                .ok()
                .map(|rows| rows.flatten().collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        if !sibs.is_empty() {
            pulse.insert("trait_siblings".into(), json!(sibs));
        }
    }
    if let Some(gov) = preloaded_gov {
        let lang = node.and_then(|n| n["language"].as_str());
        let (zones, arch_rules) =
            gov.zones_and_rules_for_file(path, lang.filter(|l| !l.is_empty()));
        if !zones.is_empty() {
            pulse.insert("zones".into(), json!(zones));
        }
        if !arch_rules.is_empty() {
            pulse.insert("arch_rules".into(), json!(arch_rules));
        }
    }
    Ok(Value::Object(pulse))
}

pub(super) fn resolve_delta_revision(
    baseline: Option<&str>,
    ctx_revs: Option<(bool, Option<&str>, Option<&str>)>,
) -> String {
    if let Some(rev) = baseline {
        return rev.to_owned();
    }
    if let Some((is_in_place, claim_tree, baseline_commit)) = ctx_revs {
        let rev = if is_in_place {
            claim_tree.or(baseline_commit)
        } else {
            baseline_commit.or(claim_tree)
        };
        if let Some(rev) = rev {
            return rev.to_owned();
        }
    }
    "HEAD".to_owned()
}

pub(super) fn truncate_utf8_bytes(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    if max_bytes <= 3 {
        let mut end = max_bytes;
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        return text[..end].to_owned();
    }
    let mut end = max_bytes - 3;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &text[..end])
}

pub(super) fn attach_delta_edit_pulse(
    root: &Path,
    adapter: &Adapter,
    conn: Option<&Connection>,
    path: &str,
    revision: &str,
    value: &mut Value,
) {
    if path.is_empty() {
        return;
    }
    let paths = [path.to_owned()];
    let policy = acdd_core::path_policy::WorkspacePathPolicy::default();
    let req = acdd_index::db::lint::EditPulseRequest {
        workspace_root: root,
        paths: &paths,
        conn,
        architecture: Some(&adapter.architecture),
        policy: &policy,
        git_baseline: Some(revision),
        adapter: Some(adapter),
        link_fn: None,
    };
    if let Ok(report) = acdd_index::db::lint::evaluate_edit_pulse(&req) {
        if !report.lines.is_empty() {
            value["edit_pulse"] = json!({
                "lines": report.lines,
                "findings": report.findings.len(),
            });
        }
    }
}

pub(super) fn serialized_pretty_json_len(value: &Value, envelope_bytes: usize) -> usize {
    let mut trimmed = value.clone();
    if let Some(obj) = trimmed.as_object_mut() {
        obj.remove("_sections");
        obj.remove("_file_digest");
    }
    serde_json::to_string_pretty(&trimmed)
        .and_then(|pretty| serde_json::to_string(&pretty).map(|wire| wire.len() + envelope_bytes))
        .unwrap_or(usize::MAX)
}

pub(super) struct PreloadedTargets {
    pub(super) gov_paths: Vec<String>,
    pub(super) snippet_ids: Vec<String>,
    pub(super) search_files: BTreeMap<String, Vec<ScopedSearchFile>>,
    pub(super) snippets: BTreeMap<String, std::result::Result<Value, String>>,
}

pub(super) fn resolve_snippet_entry(
    root: &Path,
    adapter: &Adapter,
    conn: &Connection,
    selector: &str,
    path_filter: Option<&str>,
    page: &super::QueryOptions,
    source: &super::SourceOptions,
) -> anyhow::Result<Value> {
    let inspection =
        acdd_index::db::reader::inspect_paged_with_path(conn, selector, path_filter, false, page)?;
    let path = inspection["node"]["path"]
        .as_str()
        .context("selected symbol has no path")?;
    super::admitted_file(root, adapter, path)?;
    let mut value = acdd_index::db::symbols::snippet_paged_with_response_budget(
        conn,
        root,
        selector,
        path_filter,
        source,
        page,
        adapter.response.max_output_bytes,
    )?;
    if let (Some(start), Some(end)) = (
        value["source_preview"]["start_line"].as_u64(),
        value["source_preview"]["end_line"].as_u64(),
    ) {
        value["header"] = json!(format!(
            "{} {} in {path}:{start}-{end}",
            value["node"]["kind"].as_str().unwrap_or("symbol"),
            value["node"]["qualname"]
                .as_str()
                .or(value["node"]["name"].as_str())
                .unwrap_or(selector)
        ));
    }
    Ok(value)
}

pub(super) fn resolve_preload_targets(
    root: &Path,
    adapter: &Adapter,
    conn: Option<&Connection>,
    request: &super::ReadRequest,
    page: &super::QueryOptions,
    source: &super::SourceOptions,
    gov_paths: Vec<String>,
) -> anyhow::Result<PreloadedTargets> {
    let mode = request.resolved_mode();
    if mode == ReadMode::Snippet {
        let mut paths = gov_paths;
        let mut snippet_ids = Vec::new();
        let mut snippets = BTreeMap::new();
        if let Some(c) = conn {
            let is_batch = request.paths.as_ref().is_some_and(|p| !p.is_empty());
            let batch_paths = paths.clone();
            let items: Vec<(String, &str, Option<&str>)> = if is_batch {
                batch_paths
                    .iter()
                    .map(|p| {
                        let sel = request.selector.as_deref().unwrap_or(p.as_str());
                        (
                            p.clone(),
                            sel,
                            request.selector.as_deref().map(|_| p.as_str()),
                        )
                    })
                    .collect()
            } else if let Some(sel) = request.selector.as_deref().or(request.path.as_deref()) {
                let pf = request
                    .path
                    .as_deref()
                    .filter(|_| request.selector.is_some());
                vec![(String::new(), sel, pf)]
            } else {
                Vec::new()
            };
            for (key, sel, pf) in items {
                match resolve_snippet_entry(root, adapter, c, sel, pf, page, source) {
                    Ok(val) => {
                        if let Some(id) = val["node"]["id"].as_str() {
                            if !snippet_ids.iter().any(|s| s == id) {
                                snippet_ids.push(id.to_owned());
                            }
                        }
                        if let Some(sp) = val["node"]["path"].as_str() {
                            if !paths.iter().any(|existing| existing == sp) {
                                paths.push(sp.to_owned());
                            }
                        }
                        snippets.insert(key, Ok(val));
                    }
                    Err(e) if is_batch => {
                        snippets.insert(key, Err(e.to_string()));
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        return Ok(PreloadedTargets {
            gov_paths: paths,
            snippet_ids,
            search_files: BTreeMap::new(),
            snippets,
        });
    }
    if mode != ReadMode::Search {
        return Ok(PreloadedTargets {
            gov_paths,
            snippet_ids: Vec::new(),
            search_files: BTreeMap::new(),
            snippets: BTreeMap::new(),
        });
    }
    let scope_inputs = if gov_paths.is_empty() {
        vec![String::from(".")]
    } else {
        gov_paths
    };
    let mut out = Vec::new();
    let mut search_files = BTreeMap::new();
    for raw in &scope_inputs {
        if !is_directory_or_glob_search(root, adapter, raw).unwrap_or(false) {
            if !out.contains(raw) {
                out.push(raw.clone());
            }
            continue;
        }
        let Ok(files) = walk_search_scope_files(root, adapter, raw) else {
            continue;
        };
        for file in &files {
            if !out.contains(&file.display_path) {
                out.push(file.display_path.clone());
            }
        }
        search_files.insert(raw.clone(), files);
    }
    Ok(PreloadedTargets {
        gov_paths: out,
        snippet_ids: Vec::new(),
        search_files,
        snippets: BTreeMap::new(),
    })
}

pub(super) struct HashingReader<R> {
    inner: R,
    hasher: sha2::Sha256,
}

impl<R: std::io::Read> HashingReader<R> {
    pub(super) fn new(inner: R) -> Self {
        Self {
            inner,
            hasher: <sha2::Sha256 as sha2::Digest>::new(),
        }
    }

    pub(super) fn finish_hex(mut self) -> std::io::Result<String> {
        std::io::copy(&mut self, &mut std::io::sink())?;
        Ok(format!("{:x}", sha2::Digest::finalize(self.hasher)))
    }
}

impl<R: std::io::Read> std::io::Read for HashingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        sha2::Digest::update(&mut self.hasher, &buf[..n]);
        Ok(n)
    }
}

pub(super) struct PreloadedReadData {
    pub(super) gov: Option<PreloadedGovernance>,
    pub(super) edge_stats: BTreeMap<String, (u64, u64, u64, u64)>,
    pub(super) id_edge_stats: BTreeMap<String, (u64, u64, u64, u64)>,
    pub(super) id_siblings: BTreeMap<String, Vec<String>>,
    pub(super) doc_hints: BTreeMap<String, Option<(String, String)>>,
    pub(super) id_doc_hints: BTreeMap<String, Option<(String, String)>>,
    pub(super) enclosing_symbols: BTreeMap<String, Vec<EnclosingSymbol>>,
}

fn load_doc_hint_map(
    conn: &Connection,
    sql: &str,
    keys: &[String],
) -> BTreeMap<String, Option<(String, String)>> {
    let mut map: BTreeMap<String, Option<(String, String)>> =
        keys.iter().map(|k| (k.clone(), None)).collect();
    let Ok(keys_json) = serde_json::to_string(keys) else {
        return map;
    };
    if let Ok(mut stmt) = conn.prepare_cached(sql) {
        if let Ok(rows) = stmt.query_map([&keys_json], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        }) {
            for (k, dp, sec) in rows.flatten() {
                let slot = map.entry(k).or_insert(None);
                if slot.is_none() {
                    *slot = Some((dp, sec));
                }
            }
        }
    }
    map
}

impl PreloadedReadData {
    pub(super) fn load(
        conn: &Connection,
        paths: &[String],
        snippet_ids: &[String],
        protected: &[String],
        mode: ReadMode,
        codemap_enabled: bool,
        include_docs_hints: bool,
    ) -> Self {
        let gov = codemap_enabled
            .then(|| {
                acdd_index::db::reader::preload_governance(
                    conn,
                    paths,
                    protected,
                    mode == ReadMode::Outline,
                )
                .ok()
            })
            .flatten();
        let mut edge_stats = BTreeMap::new();
        let mut id_edge_stats = BTreeMap::new();
        let mut id_siblings: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut doc_hints = BTreeMap::new();
        let mut id_doc_hints = BTreeMap::new();
        let mut enclosing_symbols = BTreeMap::new();
        if codemap_enabled && !snippet_ids.is_empty() {
            if let Ok(ids_json) = serde_json::to_string(snippet_ids) {
                if let Ok(mut stmt) = conn.prepare_cached(
                    "WITH target_ids(id) AS (SELECT value FROM json_each(?1)), \
                     selected(id, hash) AS (SELECT n.id, n.node_hash FROM nodes n JOIN target_ids ti ON ti.id = n.id) \
                     SELECT s.id, count(e.src_hash), \
                       count(DISTINCT CASE WHEN e.kind='calls' AND e.dst_hash=s.hash THEN e.src_hash END), \
                       coalesce(sum(CASE WHEN e.kind IN ('implements','inherits') AND e.dst_hash=s.hash THEN 1 ELSE 0 END), 0), \
                       coalesce(sum(CASE WHEN e.kind='governs' AND e.dst_hash=s.hash THEN 1 ELSE 0 END), 0) \
                     FROM selected s LEFT JOIN edges e ON e.src_hash = s.hash OR e.dst_hash = s.hash GROUP BY s.id",
                ) {
                    if let Ok(rows) = stmt.query_map([&ids_json], |r| {
                        Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
                    }) {
                        for (id, st) in rows.flatten() {
                            id_edge_stats.insert(id, st);
                        }
                    }
                }
                if let Ok(mut stmt) = conn.prepare_cached(
                    "WITH target_ids(id) AS (SELECT value FROM json_each(?1)) \
                     SELECT DISTINCT dst.id, src.name FROM target_ids ti \
                     JOIN nodes dst ON dst.id = ti.id \
                     JOIN edges e ON e.dst_hash = dst.node_hash AND e.kind IN ('implements','inherits') \
                     JOIN nodes src ON src.node_hash = e.src_hash ORDER BY dst.id, src.name ASC",
                ) {
                    if let Ok(rows) = stmt.query_map([&ids_json], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                    }) {
                        for (id, name) in rows.flatten() {
                            let entry = id_siblings.entry(id).or_default();
                            if entry.len() < 3 {
                                entry.push(name);
                            }
                        }
                    }
                }
            }
        }
        if include_docs_hints && !snippet_ids.is_empty() {
            id_doc_hints = load_doc_hint_map(
                conn,
                "WITH target_ids(id) AS (SELECT value FROM json_each(?1)) \
                 SELECT target.id, d.path, d.section_title FROM target_ids ti \
                 JOIN nodes target ON target.id = ti.id \
                 JOIN edges e ON e.dst_hash = target.node_hash AND e.kind IN ('documents','governs') \
                 JOIN nodes dn ON dn.node_hash = e.src_hash \
                 JOIN doc_sections d ON d.doc_id = dn.id ORDER BY 1, 2, 3",
                snippet_ids,
            );
        }
        if paths.is_empty() {
            return Self {
                gov,
                edge_stats,
                id_edge_stats,
                id_siblings,
                doc_hints,
                id_doc_hints,
                enclosing_symbols,
            };
        }
        let Ok(paths_json) = serde_json::to_string(paths) else {
            return Self {
                gov,
                edge_stats,
                id_edge_stats,
                id_siblings,
                doc_hints,
                id_doc_hints,
                enclosing_symbols,
            };
        };
        if codemap_enabled {
            if let Ok(mut stmt) = conn.prepare_cached(
                "WITH target_paths(path) AS (SELECT value FROM json_each(?1)), \
                 selected(path, hash) AS ( \
                   SELECT p.path, n.node_hash FROM nodes n \
                   JOIN path_dictionary p ON p.path_id = n.path_id \
                   JOIN target_paths tp ON tp.path = p.path \
                 ) \
                 SELECT s.path, \
                   count(DISTINCT e.rowid), \
                   count(DISTINCT CASE WHEN e.kind='calls' AND e.dst_hash=s.hash THEN e.src_hash END), \
                   coalesce(sum(CASE WHEN e.kind IN ('implements','inherits') AND e.dst_hash=s.hash THEN 1 ELSE 0 END), 0), \
                   coalesce(sum(CASE WHEN e.kind='governs' AND e.dst_hash=s.hash THEN 1 ELSE 0 END), 0) \
                 FROM selected s \
                 LEFT JOIN edges e ON e.src_hash = s.hash OR e.dst_hash = s.hash \
                 GROUP BY s.path",
            ) {
                if let Ok(rows) = stmt.query_map([&paths_json], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        (
                            r.get::<_, u64>(1)?,
                            r.get::<_, u64>(2)?,
                            r.get::<_, u64>(3)?,
                            r.get::<_, u64>(4)?,
                        ),
                    ))
                }) {
                    for row in rows.flatten() {
                        edge_stats.insert(row.0, row.1);
                    }
                }
            }
            if matches!(mode, ReadMode::Lines | ReadMode::Search) {
                let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
                enclosing_symbols = batch_enclosing_for_paths(conn, &refs).unwrap_or_default();
            }
        }
        if include_docs_hints {
            doc_hints = load_doc_hint_map(
                conn,
                "WITH target_paths(path) AS (SELECT value FROM json_each(?1)) \
                 SELECT tp.path, d.path, d.section_title \
                 FROM target_paths tp \
                 JOIN doc_sections d ON d.path = tp.path \
                 UNION ALL \
                 SELECT p.path, d.path, d.section_title \
                 FROM target_paths tp \
                 JOIN path_dictionary p ON p.path = tp.path \
                 JOIN nodes target ON target.path_id = p.path_id \
                 JOIN edges e ON e.dst_hash = target.node_hash AND e.kind IN ('documents','governs') \
                 JOIN nodes dn ON dn.node_hash = e.src_hash \
                 JOIN doc_sections d ON d.doc_id = dn.id \
                 ORDER BY 1, 2, 3",
                paths,
            );
        }
        Self {
            gov,
            edge_stats,
            id_edge_stats,
            id_siblings,
            doc_hints,
            id_doc_hints,
            enclosing_symbols,
        }
    }

    pub(super) fn enclosing_for_lines(
        &self,
        path: &str,
        start: u64,
        end: u64,
    ) -> Option<(String, String)> {
        let syms = self.enclosing_symbols.get(path)?;
        let sym = find_enclosing_range(syms, start, end)?;
        Some((sym.kind.clone(), sym.selector.clone()))
    }
}

pub(super) fn render_search_hits(
    hits: &[SearchHit],
    default_path: &str,
    conn: Option<&Connection>,
    preloaded: Option<&PreloadedReadData>,
) -> String {
    if hits.is_empty() {
        return String::new();
    }
    let extra = if preloaded.is_some() {
        BTreeMap::new()
    } else {
        let mut missing: Vec<&str> = Vec::new();
        if conn.is_some() {
            for h in hits {
                let p = h.path.as_deref().unwrap_or(default_path);
                if !p.is_empty() && !missing.contains(&p) {
                    missing.push(p);
                }
            }
        }
        conn.filter(|_| !missing.is_empty())
            .and_then(|c| batch_enclosing_for_paths(c, &missing).ok())
            .unwrap_or_default()
    };
    let mut out = String::new();
    let mut last_header: Option<&str> = None;
    for h in hits {
        if let Some(p) = h.path.as_deref() {
            if last_header != Some(p) {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&format!("## {p}\n"));
                last_header = Some(p);
            }
        }
        let file_path = h.path.as_deref().unwrap_or(default_path);
        let syms = preloaded
            .and_then(|pre| pre.enclosing_symbols.get(file_path))
            .or_else(|| extra.get(file_path));
        let line_u64 = h.line as u64;
        let sym = syms.and_then(|list| find_enclosing_range(list, line_u64, line_u64));
        if let Some(s) = sym {
            let text = h.text.trim_end_matches(['\r', '\n']);
            let tag = if s.is_test { "[test]" } else { "[prod]" };
            out.push_str(&format!("{}: {}  // {} {}\n", h.line, text, tag, s.name));
        } else {
            out.push_str(&format!("{}: {}", h.line, h.text));
            if !out.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    out
}

fn pulse_str_list<'a>(pulse: Option<&'a Value>, key: &str) -> Vec<&'a str> {
    pulse
        .and_then(|p| p.get(key))
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

pub(super) fn build_pre_edit_shield(
    mode: ReadMode,
    path: &str,
    value: &Value,
    preloaded_gov: Option<&PreloadedGovernance>,
    footer_hint: Option<&str>,
) -> Option<String> {
    let gov = preloaded_gov.and_then(|g| g.cached_summary(path));
    let pulse = value.get("graph_pulse");
    let zones: Vec<&str> = gov
        .map(|g| g.zones.iter().map(String::as_str).collect())
        .filter(|v: &Vec<&str>| !v.is_empty())
        .unwrap_or_else(|| pulse_str_list(pulse, "zones"));
    let arch_rules: Vec<&str> = gov
        .map(|g| g.arch_rules.iter().map(String::as_str).collect())
        .filter(|v: &Vec<&str>| !v.is_empty())
        .unwrap_or_else(|| pulse_str_list(pulse, "arch_rules"));
    let callers = pulse.and_then(|p| p["callers"].as_u64()).unwrap_or(0);
    let impls = pulse
        .and_then(|p| p["implementations"].as_u64())
        .unwrap_or(0);
    let is_protected = gov.is_some_and(|g| g.protected);
    let is_archive = path.contains("/archive/") || path.starts_with("archive/");
    let is_doc = path.ends_with(".md") || path.ends_with(".markdown") || path.starts_with("docs/");
    let mut parts: Vec<String> = Vec::new();
    match mode {
        ReadMode::Outline => {
            if is_protected {
                parts.push("protected".into());
            }
            if is_archive {
                parts.push("archive".into());
            }
            if !zones.is_empty() {
                parts.push(format!("zones={}", zones.join(",")));
            }
            if !arch_rules.is_empty() {
                parts.push(format!("rules={}", arch_rules.join(",")));
            }
            let inv_ids: Vec<&str> = gov
                .map(|g| g.invariants.iter().map(|i| i.id.as_str()).take(3).collect())
                .unwrap_or_default();
            if !inv_ids.is_empty() {
                parts.push(format!("inv={}", inv_ids.join(",")));
            }
            if callers > 0 {
                parts.push(format!("callers={callers}"));
            }
        }
        ReadMode::Snippet => {
            if callers > 0 {
                parts.push(format!("callers={callers}"));
            }
            if impls > 0 {
                let sibs: Vec<&str> = pulse_str_list(pulse, "trait_siblings")
                    .into_iter()
                    .take(3)
                    .collect();
                parts.push(if sibs.is_empty() {
                    format!("impls={impls}")
                } else {
                    format!("impls={impls} ({})", sibs.join(","))
                });
            }
            if let Some(g) = gov {
                let tests: Vec<&str> = g
                    .covering_tests
                    .iter()
                    .map(String::as_str)
                    .take(2)
                    .collect();
                if !tests.is_empty() {
                    parts.push(format!("tests={}", tests.join(",")));
                }
                let inv_items: Vec<String> = g
                    .invariants
                    .iter()
                    .take(2)
                    .map(|i| match i.rule.as_deref().filter(|r| !r.is_empty()) {
                        Some(r) => format!("{}: {}", i.id, r.chars().take(60).collect::<String>()),
                        None => i.id.clone(),
                    })
                    .collect();
                if !inv_items.is_empty() {
                    parts.push(format!("inv={}", inv_items.join("; ")));
                }
            }
            if !arch_rules.is_empty() {
                parts.push(format!("rules={}", arch_rules.join(",")));
            }
        }
        ReadMode::Lines => {
            if is_protected {
                parts.push("protected".into());
            }
            if is_archive {
                parts.push("archive".into());
            }
            if is_doc {
                parts.push("docs".into());
            }
            if let Some(footer) = footer_hint {
                parts.push(footer.to_owned());
            }
            if !arch_rules.is_empty() {
                parts.push(format!("rules={}", arch_rules.join(",")));
            }
        }
        ReadMode::Search => {
            if !zones.is_empty() {
                parts.push(format!("zones={}", zones.join(",")));
            }
            if !arch_rules.is_empty() {
                parts.push(format!("rules={}", arch_rules.join(",")));
            }
        }
        ReadMode::Delta => {
            if let Some(n) = value
                .pointer("/edit_pulse/findings")
                .and_then(Value::as_u64)
            {
                parts.push(format!("edit_pulse={n} findings"));
            }
        }
        ReadMode::Auto | ReadMode::Raw => {}
    }
    (!parts.is_empty()).then(|| truncate_utf8_bytes(&parts.join(" | "), PRE_EDIT_SHIELD_MAX_BYTES))
}
