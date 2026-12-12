//! Mode-aware `acdd_read` pre-edit shields (`<= 250 B` UTF-8-safe), search annotations, and `Delta` pulse.

pub(super) use crate::db::facade::read_facade::PreloadedReadData;
use crate::db::facade::read_facade::{
    batch_enclosing_for_paths_for_read, edge_stats_for_path_or_id, evaluate_edit_pulse_for_read,
    inspect_paged_for_read, snippet_paged_for_read, tests_paged_for_read, trait_siblings_for_id,
};
use crate::db::reader::{find_enclosing_range, PreloadedGovernance};
use crate::db::CodeMapReader;
use crate::scanner::Adapter;
use acdd_core::contracts::model::ReadMode;
use anyhow::Context as _;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

use super::search::{
    is_directory_or_glob_search, walk_search_scope_files, ScopedSearchFile, SearchHit,
};

const PRE_EDIT_SHIELD_MAX_BYTES: usize = 250;

pub(super) fn graph_signals(
    db: &CodeMapReader,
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
        let stats = edge_stats_for_path_or_id(db, id, path)?;
        let page = super::QueryOptions::resolve(&adapter.response, Some(1), 0, None, None)?;
        let tests = tests_paged_for_read(
            db,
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
        } else {
            trait_siblings_for_id(db, id)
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
    db: Option<&CodeMapReader>,
    path: &str,
    revision: &str,
    value: &mut Value,
) {
    if path.is_empty() {
        return;
    }
    if let Ok(report) = evaluate_edit_pulse_for_read(db, root, adapter, path, revision) {
        if !report.lines.is_empty() {
            value["edit_pulse"] = json!({
                "lines": report.lines,
                "findings": report.findings.len(),
            });
        }
    }
}

pub(super) fn serialized_pretty_json_len(value: &Value, envelope_bytes: usize) -> usize {
    let pretty = match value.as_object() {
        Some(object) => serde_json::to_string_pretty(
            &object
                .iter()
                .filter(|(key, _)| !matches!(key.as_str(), "_sections" | "_file_digest"))
                .collect::<BTreeMap<_, _>>(),
        ),
        None => serde_json::to_string_pretty(value),
    };
    pretty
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
    db: &CodeMapReader,
    selector: &str,
    path_filter: Option<&str>,
    page: &super::QueryOptions,
    source: &super::SourceOptions,
) -> anyhow::Result<Value> {
    let inspection = inspect_paged_for_read(db, selector, path_filter, false, page)?;
    let path = inspection["node"]["path"]
        .as_str()
        .context("selected symbol has no path")?;
    super::admitted_file(root, adapter, path)?;
    let mut value = snippet_paged_for_read(
        db,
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
    db: Option<&CodeMapReader>,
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
        if let Some(c) = db {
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

pub(super) fn render_search_hits(
    hits: &[SearchHit],
    default_path: &str,
    db: Option<&CodeMapReader>,
    preloaded: Option<&PreloadedReadData>,
) -> String {
    if hits.is_empty() {
        return String::new();
    }
    let extra = if preloaded.is_some() {
        BTreeMap::new()
    } else {
        let mut missing: Vec<&str> = Vec::new();
        if db.is_some() {
            for h in hits {
                let p = h.path.as_deref().unwrap_or(default_path);
                if !p.is_empty() && !missing.contains(&p) {
                    missing.push(p);
                }
            }
        }
        db.filter(|_| !missing.is_empty())
            .and_then(|c| batch_enclosing_for_paths_for_read(c, &missing).ok())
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
