//! Directory/glob scope resolution and line-scanning helpers for `acdd_read` search mode.

use crate::scanner::{workspace_files, PathPatterns, WalkOptions};
use crate::store::source::check_sensitive_path_with_case as sensitive_with_case;
use acdd_core::{
    config::{resolve_file_path, Adapter},
    contracts::model::ReadBounds,
};
use anyhow::{ensure, Context, Result};
use std::{
    borrow::Cow,
    collections::VecDeque,
    fs::{File, Metadata},
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

pub(super) struct SearchHit {
    pub(super) path: Option<String>,
    pub(super) line: usize,
    pub(super) text: String,
}

/// Strips workspace root prefix from absolute paths, resolving to workspace-relative path.
pub(crate) fn strip_root_path(path: &str, root: &Path) -> Option<String> {
    let p = Path::new(path);
    if !p.is_absolute()
        || p.components()
            .any(|part| part == std::path::Component::ParentDir)
    {
        return None;
    }
    if p.ancestors().any(|component| {
        !acdd_core::fs::path_identity::is_system_root_symlink(component)
            && std::fs::symlink_metadata(component)
                .is_ok_and(|metadata| metadata.file_type().is_symlink())
    }) {
        return None;
    }
    if let Ok(rel) = p.strip_prefix(root) {
        return Some(rel.to_string_lossy().into_owned());
    }
    if let (Some(can_p), Ok(can_root)) = (
        acdd_core::fs::path_identity::canonicalize_with_missing_tail(p),
        acdd_core::fs::canonicalize_path(root),
    ) {
        if let Ok(rel) = can_p.strip_prefix(&can_root) {
            return Some(rel.to_string_lossy().into_owned());
        }
    }
    let root_str = root.to_string_lossy();
    let root_trimmed = root_str.trim_end_matches('/');
    if let Some(rest) = path.strip_prefix(root_trimmed) {
        if rest.is_empty() {
            return Some(String::new());
        }
        if rest.starts_with([std::path::MAIN_SEPARATOR, '/']) {
            return Some(rest[1..].to_owned());
        }
    }
    None
}

pub(super) struct SearchMatcher<'a> {
    pattern: &'a str,
    regex: Option<regex::Regex>,
}

impl<'a> SearchMatcher<'a> {
    pub(super) fn new(pattern: Option<&'a str>, regex: bool) -> Result<Self> {
        let pattern = pattern.context("search requires pattern")?;
        ensure!(!pattern.is_empty(), "search pattern must not be empty");
        let regex = regex.then(|| regex::Regex::new(pattern)).transpose()?;
        Ok(Self { pattern, regex })
    }

    pub(super) fn is_match(&self, line: &str) -> bool {
        self.regex
            .as_ref()
            .map_or_else(|| line.contains(self.pattern), |r| r.is_match(line))
    }
}

pub(super) struct ScopedSearchFile {
    pub path: PathBuf,
    pub meta: Metadata,
    pub display_path: String,
}

pub(super) fn split_linked_workspace<'a>(
    root: &'a Path,
    adapter: &'a Adapter,
    raw_path: &'a str,
) -> (&'a Path, Cow<'a, str>, Option<String>) {
    if raw_path.starts_with('[') {
        if let Some((prefix, rest)) = raw_path.split_once("]/") {
            let ws_name = prefix.trim_start_matches('[');
            if let Some(lw) = adapter.linked_workspaces.iter().find(|w| w.name == ws_name) {
                return (
                    lw.path.as_path(),
                    Cow::Borrowed(rest.strip_prefix("./").unwrap_or(rest)),
                    Some(format!("[{ws_name}]/")),
                );
            }
        }
    }
    // Absolute spellings inside a linked workspace map to that owning root and its `[name]/` prefix.
    for lw in &adapter.linked_workspaces {
        if let Some(rel) = strip_root_path(raw_path, &lw.path) {
            return (&lw.path, Cow::Owned(rel), Some(format!("[{}]/", lw.name)));
        }
    }
    let rel = raw_path.strip_prefix("./").unwrap_or(raw_path);
    (root, Cow::Borrowed(rel), None)
}

fn has_glob_meta(path: &str) -> bool {
    path.contains(['*', '?', '[', ']'])
}

pub(super) fn is_directory_or_glob_search(root: &Path, adapter: &Adapter, path: &str) -> bool {
    let (_, rel_spec, linked) = split_linked_workspace(root, adapter, path);
    let rel_spec = rel_spec.as_ref();
    if linked.is_none() && path.starts_with('[') && path.contains("]/") {
        return false;
    }
    if rel_spec.is_empty() || rel_spec == "." || has_glob_meta(rel_spec) {
        return true;
    }
    resolve_file_path(root, adapter, path)
        .map(|resolved| resolved.is_dir())
        .unwrap_or(false)
}

fn is_binary_prefix(file: &Path) -> Result<bool> {
    let mut prefix = [0; 8192];
    let count = File::open(file)?.read(&mut prefix)?;
    Ok(prefix[..count].contains(&0))
}

fn normalize_rel_display(path: &Path) -> String {
    path.components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Single reader owner of configured and built-in sensitive checks for an owner-relative `rel`:
/// the owner-relative identity plus, for linked owners, the `[name]/rel` display identity, both
/// under the owning base volume's case rule (direct file, directory, glob, and batch reads).
pub(super) fn check_scope_sensitive(
    adapter: &Adapter,
    rel: &str,
    linked_prefix: Option<&str>,
    base_ci: bool,
) -> Result<()> {
    if let Some(prefix) = linked_prefix {
        sensitive_with_case(adapter, &format!("{prefix}{rel}"), base_ci)?;
    }
    Ok(sensitive_with_case(adapter, rel, base_ci)?)
}

/// Linked owner of a searched subtree other than the search base: canonical root, `[name]/`
/// prefix, and the owner's volume case rule.
type NestedOwner<'a> = (&'a Path, String, bool);

/// Checks a canonical searched `path` against every nested linked owner containing it, so walked
/// files keep the policy identity of the workspace that owns them (as direct reads do).
fn check_nested_owners(adapter: &Adapter, owners: &[NestedOwner<'_>], path: &Path) -> Result<()> {
    for (owner, prefix, owner_ci) in owners {
        if let Ok(rel) = path.strip_prefix(owner) {
            let rel = normalize_rel_display(rel);
            if !rel.is_empty() {
                check_scope_sensitive(adapter, &rel, Some(prefix), *owner_ci)?;
            }
        }
    }
    Ok(())
}

struct WalkScope<'a> {
    base_root: &'a Path,
    base_ci: bool,
    walk_dir: PathBuf,
    canonical_walk: PathBuf,
    nested_owners: Vec<NestedOwner<'a>>,
    glob_matcher: Option<PathPatterns>,
    linked_prefix: Option<String>,
}

fn resolve_glob_walk_dir(
    base_root: &Path,
    adapter: &Adapter,
    rel_spec: &str,
    raw_path: &str,
    linked_prefix: Option<&str>,
    base_ci: bool,
) -> Result<Option<(PathBuf, Option<PathPatterns>)>> {
    let mut prefix_parts = Vec::new();
    for segment in rel_spec.split('/').filter(|s| !s.is_empty() && *s != ".") {
        if has_glob_meta(segment) {
            break;
        }
        prefix_parts.push(segment);
    }
    let walk_dir = if prefix_parts.is_empty() {
        base_root.to_path_buf()
    } else {
        let prefix_rel = prefix_parts.join("/");
        check_scope_sensitive(adapter, &prefix_rel, linked_prefix, base_ci)?;
        let dir = acdd_core::fs::confined_io::checked_child(base_root, Path::new(&prefix_rel))?;
        if !dir.is_dir() {
            return Ok(None);
        }
        dir
    };
    let matcher = acdd_core::path_policy::normalize_rel_path(rel_spec)
        .context("search glob pattern must name a workspace-relative path")
        .and_then(|pattern| Ok(PathPatterns::glob(&pattern)?))
        .with_context(|| format!("invalid search glob pattern '{raw_path}'"))?;
    Ok(Some((walk_dir, Some(matcher))))
}

fn resolve_search_scope<'a>(
    root: &'a Path,
    adapter: &'a Adapter,
    raw_path: &'a str,
) -> Result<Option<WalkScope<'a>>> {
    let (base_root, rel_spec, linked_prefix) = split_linked_workspace(root, adapter, raw_path);
    let rel_spec = rel_spec.as_ref();
    let base_ci = acdd_core::fs::path_identity::is_case_insensitive_volume(base_root);
    ensure!(
        !rel_spec.starts_with('/')
            && !rel_spec.contains('\\')
            && !rel_spec.contains('\0')
            && !Path::new(rel_spec)
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir)),
        "path must be a relative plain path without parent traversal"
    );
    let (walk_dir, glob_matcher) = if has_glob_meta(rel_spec) {
        let Some(resolved) = resolve_glob_walk_dir(
            base_root,
            adapter,
            rel_spec,
            raw_path,
            linked_prefix.as_deref(),
            base_ci,
        )?
        else {
            return Ok(None);
        };
        resolved
    } else {
        if rel_spec != "." && !rel_spec.is_empty() {
            check_scope_sensitive(adapter, rel_spec, linked_prefix.as_deref(), base_ci)?;
        }
        let walk_dir = if rel_spec.is_empty() || rel_spec == "." {
            base_root.to_path_buf()
        } else {
            acdd_core::fs::confined_io::checked_child(base_root, Path::new(rel_spec))?
        };
        ensure!(
            walk_dir.exists(),
            "FILE_NOT_FOUND: file '{raw_path}' does not exist"
        );
        (walk_dir, None)
    };
    let canonical_base = acdd_core::fs::canonicalize_path(base_root)?;
    let canonical_walk = acdd_core::fs::canonicalize_path(&walk_dir)?;
    let nested_owners: Vec<NestedOwner<'a>> = adapter
        .linked_workspaces
        .iter()
        .filter(|lw| {
            lw.path != canonical_base
                && (lw.path.starts_with(&canonical_walk) || canonical_walk.starts_with(&lw.path))
        })
        .map(|lw| {
            let owner_ci = acdd_core::fs::path_identity::is_case_insensitive_volume(&lw.path);
            (lw.path.as_path(), format!("[{}]/", lw.name), owner_ci)
        })
        .collect();
    check_nested_owners(adapter, &nested_owners, &canonical_walk)?;
    Ok(Some(WalkScope {
        base_root,
        base_ci,
        walk_dir,
        canonical_walk,
        nested_owners,
        glob_matcher,
        linked_prefix,
    }))
}

/// Walks files in a directory/glob search scope using the canonical `acdd_index::scanner` walker.
pub(super) fn walk_search_scope_files(
    root: &Path,
    adapter: &Adapter,
    raw_path: &str,
) -> Result<Vec<ScopedSearchFile>> {
    let targets_archive = raw_path.split('/').any(|segment| segment == "archive");
    let Some(scope) = resolve_search_scope(root, adapter, raw_path)? else {
        return Ok(Vec::new());
    };
    let WalkScope {
        base_root,
        base_ci,
        walk_dir,
        canonical_walk,
        nested_owners,
        glob_matcher,
        linked_prefix,
    } = scope;

    let options = WalkOptions {
        skip_hidden: true,
        ignore_requires_git: true,
        sort_by_name: true,
        ..WalkOptions::default()
    };
    let files = workspace_files(&walk_dir, options, move |name| {
        name != ".git" && name != ".acdd" && (targets_archive || name != "archive")
    });

    let mut out = Vec::new();
    for path in files {
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let Ok(rel) = path.strip_prefix(base_root) else {
            continue;
        };
        let rel_str = normalize_rel_display(rel);
        if !targets_archive && acdd_core::file_roles::classify_path(&rel_str).is_archive() {
            continue;
        }
        if glob_matcher
            .as_ref()
            .is_some_and(|matcher| !matcher.matches(&rel_str))
        {
            continue;
        }
        if check_scope_sensitive(adapter, &rel_str, linked_prefix.as_deref(), base_ci).is_err() {
            continue;
        }
        let Ok(walk_rel) = path.strip_prefix(&walk_dir) else {
            continue;
        };
        if check_nested_owners(adapter, &nested_owners, &canonical_walk.join(walk_rel)).is_err() {
            continue;
        }
        let display_path = match &linked_prefix {
            Some(prefix) => format!("{prefix}{rel_str}"),
            None => rel_str,
        };
        out.push(ScopedSearchFile {
            path,
            meta,
            display_path,
        });
    }
    Ok(out)
}

/// Validated line window and matcher one search scans with.
pub(super) struct SearchScan<'a> {
    start: usize,
    count: usize,
    context: usize,
    matcher: SearchMatcher<'a>,
}

/// Accumulated hits and byte accounting shared across the files of one search.
#[derive(Default)]
pub(super) struct SearchSink {
    hits: Vec<SearchHit>,
    approx_bytes: usize,
    kept: usize,
}

/// Match options one search request carries.
pub(super) struct SearchQuery<'q> {
    pub(super) pattern: Option<&'q str>,
    pub(super) regex: bool,
    pub(super) context: Option<usize>,
}

pub(super) fn validated_search_bounds<'q>(
    bounds: &ReadBounds,
    query: &SearchQuery<'q>,
) -> Result<SearchScan<'q>> {
    let start = bounds.start_line.unwrap_or(1);
    let count = bounds.line_count.unwrap_or(100);
    ensure!(
        start > 0 && count > 0 && count <= 10000,
        "line bounds require start_line >= 1 and line_count 1..=10000"
    );
    Ok(SearchScan {
        start,
        count,
        context: query.context.unwrap_or(0).min(100),
        matcher: SearchMatcher::new(query.pattern, query.regex)?,
    })
}

pub(super) fn search_directory_or_glob(
    root: &Path,
    adapter: &Adapter,
    raw_path: &str,
    bounds: &ReadBounds,
    query: &SearchQuery<'_>,
    preloaded_files: Option<&[ScopedSearchFile]>,
) -> Result<(Vec<SearchHit>, bool)> {
    const MAX_SEARCH_BYTES: usize = 48 * 1024;
    let scan = validated_search_bounds(bounds, query)?;
    let owned_files;
    let files: &[ScopedSearchFile] = match preloaded_files {
        Some(files) => files,
        None => {
            owned_files = walk_search_scope_files(root, adapter, raw_path)?;
            &owned_files
        }
    };

    let mut sink = SearchSink::default();
    let mut truncated = false;

    for file in files {
        if file.meta.len() > adapter.limits.max_file_bytes {
            continue;
        }
        // allow-discard: skip unreadable files as binary
        if is_binary_prefix(&file.path).unwrap_or(true) {
            continue;
        }

        let file_truncated = scan_matching_lines(
            BufReader::new(File::open(&file.path)?),
            &scan,
            MAX_SEARCH_BYTES,
            Some(&file.display_path),
            &mut sink,
        )?;
        if file_truncated {
            truncated = true;
            break;
        }
    }
    Ok((sink.hits, truncated))
}

impl SearchSink {
    pub(super) fn hits(&self) -> &[SearchHit] {
        &self.hits
    }

    fn push_match_hit(
        &mut self,
        group_path: Option<&str>,
        wrote_header: &mut bool,
        number: usize,
        text: &str,
    ) {
        if let Some(p) = group_path {
            if !*wrote_header {
                self.approx_bytes += p.len() + 5;
                *wrote_header = true;
            }
        }
        self.approx_bytes += text.len() + 16;
        self.hits.push(SearchHit {
            path: group_path.map(str::to_owned),
            line: number,
            text: text.to_owned(),
        });
    }

    fn flush_prior_context(
        &mut self,
        prior: &VecDeque<(usize, String)>,
        last: &mut usize,
        (count, max_bytes): (usize, usize),
        group_path: Option<&str>,
        wrote_header: &mut bool,
    ) {
        for (n, text) in prior {
            let header_cost = if !*wrote_header {
                group_path.map_or(0, |p| p.len() + 5)
            } else {
                0
            };
            if *n > *last
                && self.kept < count
                && self.approx_bytes + header_cost + text.len() + 32 <= max_bytes
            {
                self.push_match_hit(group_path, wrote_header, *n, text);
                self.kept += 1;
                *last = *n;
            }
        }
    }
}

fn read_bounded_utf8_line(
    reader: &mut impl BufRead,
    raw_line: &mut Vec<u8>,
) -> Result<Option<String>> {
    raw_line.clear();
    let bytes = reader
        .by_ref()
        .take(1024 * 1024 + 1)
        .read_until(b'\n', raw_line)?;
    if bytes == 0 {
        return Ok(None);
    }
    ensure!(bytes <= 1024 * 1024, "line exceeds reader byte limit");
    Ok(Some(std::str::from_utf8(raw_line)?.to_owned()))
}

fn emit_search_hit_line(
    sink: &mut SearchSink,
    path_prefix: Option<&str>,
    state: (&mut bool, &mut usize),
    prior: &VecDeque<(usize, String)>,
    limits: (usize, usize),
    hit: (usize, &str, bool),
) -> bool {
    let (wrote_header, last) = state;
    let (count, max_bytes) = limits;
    let (number, line, matched) = hit;
    if matched {
        sink.flush_prior_context(prior, last, limits, path_prefix, wrote_header);
    }
    let header_cost = if !*wrote_header {
        path_prefix.map_or(0, |p| p.len() + 5)
    } else {
        0
    };
    if sink.kept >= count || sink.approx_bytes + header_cost + line.len() + 32 > max_bytes {
        return true;
    }
    sink.push_match_hit(path_prefix, wrote_header, number, line);
    sink.kept += 1;
    *last = number;
    false
}

pub(super) fn scan_matching_lines(
    mut reader: impl BufRead,
    scan: &SearchScan<'_>,
    max_bytes: usize,
    path_prefix: Option<&str>,
    sink: &mut SearchSink,
) -> Result<bool> {
    let SearchScan {
        start,
        count,
        context,
        matcher,
    } = scan;
    let (start, count, context) = (*start, *count, *context);
    let mut prior: VecDeque<(usize, String)> = VecDeque::new();
    let mut after = 0;
    let mut last = 0;
    let mut wrote_header = false;
    let mut raw_line = Vec::new();
    let mut number = 0;
    let saved = (sink.hits.len(), sink.approx_bytes, sink.kept);
    loop {
        let line = match read_bounded_utf8_line(&mut reader, &mut raw_line) {
            Ok(Some(s)) => s,
            Ok(None) => return Ok(false),
            Err(_) if path_prefix.is_some() => {
                sink.hits.truncate(saved.0);
                sink.approx_bytes = saved.1;
                sink.kept = saved.2;
                return Ok(false);
            }
            Err(err) => return Err(err),
        };
        number += 1;
        if number < start {
            continue;
        }
        let matched = matcher.is_match(&line);
        if matched {
            after = context + 1;
        }
        if after > 0
            && emit_search_hit_line(
                sink,
                path_prefix,
                (&mut wrote_header, &mut last),
                &prior,
                (count, max_bytes),
                (number, &line, matched),
            )
        {
            return Ok(true);
        }
        after = after.saturating_sub(1);
        prior.push_back((number, line));
        while prior.len() > context {
            prior.pop_front();
        }
    }
}
