//! Mode-aware `acdd_read` pre-edit shields (`<= 1024 B` UTF-8-safe), search annotations, `Delta` pulse, and the
//! batched outline shield seam for pre-tool hooks.

pub(super) use crate::db::facade::read_facade::PreloadedReadData;
use crate::db::reader::governance::FileGovernanceSummary;
use crate::db::reader::{find_enclosing_range, preload_governance, Headroom, PreloadedGovernance};
use crate::db::CodeMapReader;
use crate::lint_config::LintConfig;
use crate::scanner::Adapter;
use acdd_core::contracts::model::ReadMode;
use anyhow::Context as _;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

use super::search::{
    is_directory_or_glob_search, walk_search_scope_files, ScopedSearchFile, SearchHit,
};

const PRE_EDIT_SHIELD_MAX_BYTES: usize = 1024;

fn resolve_graph_counts(
    db: &CodeMapReader,
    path: &str,
    id: &str,
    adapter: &Adapter,
    preloaded: Option<&PreloadedReadData>,
) -> anyhow::Result<((u64, u64, u64, u64), u64)> {
    if let Some(pre) = preloaded {
        let stats = if !id.is_empty() {
            pre.id_edge_stats.get(id).copied()
        } else {
            pre.edge_stats.get(path).copied()
        }
        .unwrap_or((0, 0, 0, 0));
        let tests = pre
            .gov
            .as_ref()
            .and_then(|g| g.cached_summary(path))
            .map(|s| s.covering_tests.len() as u64)
            .unwrap_or(0);
        return Ok((stats, tests));
    }
    let stats = db.edge_stats_for_path_or_id(id, path)?;
    let page = super::QueryOptions::resolve(&adapter.response, Some(1), 0, None, None)?;
    let tests = db // allow-discard: covering test counts are optional pulse enrichment
        .tests_paged_with_path(
            if id.is_empty() { path } else { id },
            None,
            "inbound",
            &page,
        )
        .ok()
        .filter(|v| v["discovery_method"] == "graph")
        .and_then(|v| v["nodes"]["total"].as_u64())
        .unwrap_or(0);
    Ok((stats, tests))
}

pub(super) fn graph_signals(
    db: &CodeMapReader,
    path: &str,
    node: Option<&Value>,
    adapter: &Adapter,
    preloaded: Option<&PreloadedReadData>,
) -> anyhow::Result<Value> {
    let preloaded_gov = preloaded.and_then(|p| p.gov.as_ref());
    let id = node.and_then(|n| n["id"].as_str()).unwrap_or("");
    let ((edges, callers, implementations, invariants), tests) =
        resolve_graph_counts(db, path, id, adapter, preloaded)?;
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
            db.trait_siblings_for_id(id)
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

/// Edit pulse evaluates lint rules, so a binary built without the `lint` feature attaches none.
#[cfg(not(feature = "lint"))]
pub(super) fn attach_delta_edit_pulse(
    _: &Path,
    _: &Adapter,
    _: &LintConfig,
    _: Option<&CodeMapReader>,
    _: &str,
    _: &str,
    _: &mut Value,
) {
}

#[cfg(feature = "lint")]
pub(super) fn attach_delta_edit_pulse(
    root: &Path,
    adapter: &Adapter,
    lint: &LintConfig,
    db: Option<&CodeMapReader>,
    path: &str,
    revision: &str,
    value: &mut Value,
) {
    if path.is_empty() {
        return;
    }
    let paths = [path.to_owned()];
    let policy = acdd_core::path_policy::WorkspacePathPolicy::default();
    let request = crate::db::lint::EditPulseRequest {
        workspace_root: root,
        paths: &paths,
        architecture: Some(lint),
        policy: &policy,
        git_baseline: Some(revision),
        adapter: Some(adapter),
        link_fn: None,
    };
    // allow-discard: delta edit_pulse hints are optional
    if let Ok(report) = crate::db::evaluate_edit_pulse(db, &request) {
        if !report.lines.is_empty() {
            value["edit_pulse"] = json!({
                "lines": report.lines,
                "findings": report.findings.len(),
            });
        }
    }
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
    let inspection = db.inspect_paged_with_path(selector, path_filter, false, page)?;
    let path = inspection["node"]["path"]
        .as_str()
        .context("selected symbol has no path")?;
    super::admitted_file(root, adapter, path)?;
    let mut value = db.snippet_paged_with_response_budget(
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
    let mut targets = PreloadedTargets {
        gov_paths,
        snippet_ids: Vec::new(),
        search_files: BTreeMap::new(),
        snippets: BTreeMap::new(),
    };
    match (request.resolved_mode(), db) {
        (ReadMode::Snippet, Some(db)) => {
            targets.preload_snippets(root, adapter, db, request, page, source)?;
        }
        (ReadMode::Search, _) => targets.preload_search_scope(root, adapter),
        _ => {}
    }
    Ok(targets)
}

impl PreloadedTargets {
    /// Resolves each requested snippet selector up front, recording its node id and file for governance preload.
    fn preload_snippets(
        &mut self,
        root: &Path,
        adapter: &Adapter,
        db: &CodeMapReader,
        request: &super::ReadRequest,
        page: &super::QueryOptions,
        source: &super::SourceOptions,
    ) -> anyhow::Result<()> {
        let is_batch = request.paths.as_ref().is_some_and(|p| !p.is_empty());
        let selector = request.selector.as_deref();
        let batch_paths = self.gov_paths.clone();
        let items: Vec<(String, &str, Option<&str>)> = if is_batch {
            batch_paths
                .iter()
                .map(|p| {
                    (
                        p.clone(),
                        selector.unwrap_or(p),
                        selector.map(|_| p.as_str()),
                    )
                })
                .collect()
        } else if let Some(sel) = selector.or(request.path.as_deref()) {
            let path_filter = request.path.as_deref().filter(|_| selector.is_some());
            vec![(String::new(), sel, path_filter)]
        } else {
            Vec::new()
        };
        for (key, sel, path_filter) in items {
            let val = match resolve_snippet_entry(root, adapter, db, sel, path_filter, page, source)
            {
                Ok(val) => val,
                Err(e) if is_batch => {
                    self.snippets.insert(key, Err(e.to_string()));
                    continue;
                }
                Err(e) => return Err(e),
            };
            let node = &val["node"];
            if let Some(id) = node["id"]
                .as_str()
                .filter(|id| !self.snippet_ids.iter().any(|s| s == id))
            {
                self.snippet_ids.push(id.to_owned());
            }
            if let Some(path) = node["path"]
                .as_str()
                .filter(|p| !self.gov_paths.iter().any(|e| e == p))
            {
                self.gov_paths.push(path.to_owned());
            }
            self.snippets.insert(key, Ok(val));
        }
        Ok(())
    }

    /// Expands directory and glob search scopes into their admitted files, keeping plain file scopes as given.
    fn preload_search_scope(&mut self, root: &Path, adapter: &Adapter) {
        let scope_inputs = if self.gov_paths.is_empty() {
            vec![String::from(".")]
        } else {
            std::mem::take(&mut self.gov_paths)
        };
        for raw in scope_inputs {
            if !is_directory_or_glob_search(root, adapter, &raw) {
                if !self.gov_paths.contains(&raw) {
                    self.gov_paths.push(raw);
                }
                continue;
            }
            let Ok(files) = walk_search_scope_files(root, adapter, &raw) else {
                continue;
            };
            for file in &files {
                if !self.gov_paths.contains(&file.display_path) {
                    self.gov_paths.push(file.display_path.clone());
                }
            }
            self.search_files.insert(raw, files);
        }
    }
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

fn collect_missing_enclosing_paths<'a>(
    hits: &'a [SearchHit],
    default_path: &'a str,
) -> Vec<&'a str> {
    let mut missing = Vec::new();
    for h in hits {
        let p = h.path.as_deref().unwrap_or(default_path);
        if !p.is_empty() && !missing.contains(&p) {
            missing.push(p);
        }
    }
    missing
}

fn append_search_hit_line(out: &mut String, h: &SearchHit, sym: Option<(bool, &str)>) {
    if let Some((is_test, name)) = sym {
        let text = h.text.trim_end_matches(['\r', '\n']);
        let tag = if is_test { "[test]" } else { "[prod]" };
        out.push_str(&format!("{}: {}  // {} {}\n", h.line, text, tag, name));
    } else {
        out.push_str(&format!("{}: {}", h.line, h.text));
        if !out.ends_with('\n') {
            out.push('\n');
        }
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
        db.and_then(|c| {
            let missing = collect_missing_enclosing_paths(hits, default_path);
            (!missing.is_empty())
                .then(|| c.batch_enclosing_for_paths(&missing).ok()) // allow-discard: enclosing headers are optional
                .flatten()
        })
        .unwrap_or_default()
    };
    let mut out = String::new();
    let mut last_header: Option<&str> = None;
    for h in hits {
        if let Some(p) = h.path.as_deref().filter(|&p| last_header != Some(p)) {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&format!("## {p}\n"));
            last_header = Some(p);
        }
        let file_path = h.path.as_deref().unwrap_or(default_path);
        let syms = preloaded
            .and_then(|pre| pre.enclosing_symbols.get(file_path))
            .or_else(|| extra.get(file_path));
        let line_u64 = h.line as u64;
        let sym = syms
            .and_then(|list| find_enclosing_range(list, line_u64, line_u64))
            .map(|s| (s.is_test, s.name.as_str()));
        append_search_hit_line(&mut out, h, sym);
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
    let role = acdd_core::file_roles::classify_path(path);
    let flag = |on: bool, name: &str| on.then(|| name.to_owned());
    let list = |label: &str, items: &[&str]| {
        (!items.is_empty()).then(|| format!("{label}={}", items.join(",")))
    };
    let callers_part = (callers > 0).then(|| format!("callers={callers}"));
    let head: Vec<Option<String>> = match mode {
        ReadMode::Outline => return outline_shield(path, gov, callers),
        ReadMode::Snippet => {
            let impls_part = (impls > 0).then(|| {
                let sibs: Vec<&str> = pulse_str_list(pulse, "trait_siblings")
                    .into_iter()
                    .take(3)
                    .collect();
                if sibs.is_empty() {
                    format!("impls={impls}")
                } else {
                    format!("impls={impls} ({})", sibs.join(","))
                }
            });
            let tests: Vec<&str> = gov
                .map(|g| {
                    g.covering_tests
                        .iter()
                        .map(String::as_str)
                        .take(2)
                        .collect()
                })
                .unwrap_or_default();
            let inv_items: Vec<String> = gov
                .into_iter()
                .flat_map(|g| g.invariants.iter().take(2))
                .map(|i| match i.rule.as_deref().filter(|r| !r.is_empty()) {
                    Some(r) => format!("{}: {}", i.id, r.chars().take(60).collect::<String>()),
                    None => i.id.clone(),
                })
                .collect();
            vec![
                callers_part,
                impls_part,
                (!inv_items.is_empty()).then(|| format!("inv={}", inv_items.join("; "))),
                list("tests", &tests),
            ]
        }
        ReadMode::Lines => vec![
            flag(is_protected, "protected"),
            flag(role.is_archive(), "archive"),
            flag(role.is_doc(), "docs"),
            footer_hint.map(str::to_owned),
        ],
        ReadMode::Search => vec![list("zones", &zones)],
        ReadMode::Delta => {
            return value
                .pointer("/edit_pulse/findings")
                .and_then(Value::as_u64)
                .map(|n| format!("edit_pulse={n} findings"));
        }
        ReadMode::Auto | ReadMode::Raw => return None,
    };
    let head = head.into_iter().flatten().map(ShieldPart::Text);
    fit_shield(head.collect(), arch_rules)
}

/// Outline pre-edit shields of `paths` (the pre-tool hook seam) from one governance snapshot, which carries no
/// lint counts so it resolves no Git and evaluates no lint, and one batched caller count; shielded paths only.
pub fn outline_pre_edit_shields(
    db: &CodeMapReader,
    lint: &LintConfig,
    paths: &[String],
    protected: &[String],
) -> BTreeMap<String, String> {
    let (Ok(gov), Ok(callers)) = (
        preload_governance(db.conn(), Some(lint), paths, protected, true),
        db.caller_counts(paths),
    ) else {
        return BTreeMap::new();
    };
    let shield = |p: &String| {
        outline_shield(
            p,
            gov.cached_summary(p),
            callers.get(p).copied().unwrap_or(0),
        )
    };
    paths
        .iter()
        .filter_map(|p| Some((p.clone(), shield(p)?)))
        .collect()
}

/// Outline shield from a file's governance summary and `callers`: flags, `callers=`, `inv=`, headroom, persisted
/// `lint=` counts (when the summary carries them), and zones, then the source-scoped `rules=` tail.
fn outline_shield(path: &str, gov: Option<&FileGovernanceSummary>, callers: u64) -> Option<String> {
    let role = acdd_core::file_roles::classify_path(path);
    let text = |on: bool, s: String| on.then_some(ShieldPart::Text(s));
    let headroom = |label: &str, h: Option<Headroom>| {
        h.map(|h| ShieldPart::Text(format!("{label}={}/{}", h.used, h.limit)))
    };
    let head = [
        text(gov.is_some_and(|g| g.protected), "protected".to_owned()),
        text(role.is_archive(), "archive".to_owned()),
        text(callers > 0, format!("callers={callers}")),
        gov.map(|g| ShieldPart::List("inv", g.invariants.iter().map(|i| &*i.id).collect())),
        headroom("lines", gov.and_then(|g| g.prod_lines)),
        headroom("dir_entries", gov.and_then(|g| g.dir_entries)),
        (gov.and_then(|g| g.lint))
            .map(|c| ShieldPart::Text(format!("lint={}E/{}W", c.errors, c.warnings))),
        gov.map(|g| ShieldPart::List("zones", g.zones.iter().map(String::as_str).collect())),
    ];
    let rules = gov.map_or_else(Vec::new, |g| {
        (g.arch_rules.iter()).map(String::as_str).collect()
    });
    fit_shield(head.into_iter().flatten().collect(), rules)
}

/// A shield head part: a fixed signal, or a `label=` id list budgeted per id.
enum ShieldPart<'a> {
    Text(String),
    List(&'static str, Vec<&'a str>),
}

/// `label=` with as many leading `items` as fit in `room` bytes and the dropped tail marked `+N`, so a non-empty
/// list keeps at least its `label=+N` hint whenever that fits. One pass measures each prefix (`sum`: item bytes plus
/// one separator each); only the longest fitting prefix renders.
fn fit_list(label: &str, items: &[&str], room: usize) -> Option<String> {
    let sums = items.iter().scan(0, |sum, item| {
        *sum += item.len() + 1;
        Some(*sum)
    });
    let width = |&(listed, sum): &(usize, usize)| match items.len() - listed {
        0 => label.len() + sum,
        dropped => label.len() + sum + 3 + dropped.ilog10() as usize,
    };
    let fitting = std::iter::once(0).chain(sums).enumerate();
    let (listed, _) = fitting.filter(|prefix| width(prefix) <= room).last()?;
    let head = items[..listed].join(",");
    (!items.is_empty()).then(|| match items.len() - listed {
        0 => format!("{label}={head}"),
        dropped if listed == 0 => format!("{label}=+{dropped}"),
        dropped => format!("{label}={head} +{dropped}"),
    })
}

/// Joins the head parts in priority order within [`PRE_EDIT_SHIELD_MAX_BYTES`] minus the room the `rules=+N` marker
/// needs, skipping a part that no longer fits so later short signals stay (an oversized first text part alone is
/// UTF-8 truncated), then appends as many `rules=` ids as fit, marking the dropped tail as `+N`.
fn fit_shield<'a>(mut parts: Vec<ShieldPart<'a>>, rules: Vec<&'a str>) -> Option<String> {
    let reserve = (!rules.is_empty()).then(|| format!(" | rules=+{}", rules.len()).len());
    let tail = parts.len();
    parts.push(ShieldPart::List("rules", rules));
    let mut out = String::new();
    for (idx, part) in parts.into_iter().enumerate() {
        let sep = if out.is_empty() { "" } else { " | " };
        let cap = PRE_EDIT_SHIELD_MAX_BYTES - if idx == tail { 0 } else { reserve.unwrap_or(0) };
        let room = cap.saturating_sub(out.len() + sep.len());
        let fitted = match part {
            ShieldPart::Text(t) if t.len() <= room => Some(t),
            ShieldPart::Text(t) => out.is_empty().then(|| truncate_utf8_bytes(&t, room)),
            ShieldPart::List(label, items) => fit_list(label, &items, room),
        };
        out.extend(fitted.map(|part| format!("{sep}{part}")));
    }
    (!out.is_empty()).then_some(out)
}
