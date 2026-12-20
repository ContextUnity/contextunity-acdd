//! Candidate ranking, citation matching, and frontmatter metadata parsing for `paths.*` / `specs.*` lenses.

use super::super::diff_paths::collect_active_diff_paths;
use super::super::spec_collection::{candidate_matches_diff_symbols, is_global_wildcard};
use super::super::worktree_db::open_code_db_readonly_result;
use acdd_core::file_roles::FileRoleClassifier;
use acdd_core::path_policy::{
    expand_glob_braces, glob_matches, scopes_overlap, WorkspacePathPolicy,
};
use acdd_core::ports::DomainContextReq;
use acdd_index::db::CodeMapReader;
use acdd_state::context::budget::pack_json_lens;
use anyhow::Result;
use serde_json::json;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub(super) struct RankedDocCandidate {
    pub(super) rel_path: String,
    pub(super) item_heading_ref: Option<String>,
    pub(super) explicit_scopes: Vec<String>,
    pub(super) explicit_symbols: Vec<String>,
    pub(super) is_global_fallback: bool,
    pub(super) id_tokens: Vec<String>,
    pub(super) title: Option<String>,
    pub(super) priority_bonus: u64,
    pub(super) payload: Value,
}

pub(super) fn rank_and_budget_candidates(
    root: &Path,
    code_db: Option<&Path>,
    kind: &str,
    mut candidates: Vec<RankedDocCandidate>,
    req: &DomainContextReq,
    max_bytes: usize,
) -> Result<Value> {
    candidates.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    let candidate_paths: BTreeSet<String> = candidates.iter().map(|c| c.rel_path.clone()).collect();
    let diff_paths = collect_active_diff_paths(&req.worktree, req.baseline_ref.as_deref());
    let diff_paths_vec: Vec<String> = diff_paths.iter().cloned().collect();

    let (scope_linked_paths, diff_linked_paths, diff_symbol_sections, diff_symbols) =
        if candidate_paths.is_empty() {
            (
                BTreeSet::new(),
                BTreeSet::new(),
                BTreeSet::new(),
                BTreeSet::new(),
            )
        } else if let Some(reader) = open_code_db_readonly_result(root, &req.worktree, code_db)? {
            let (symbols, changed_hashes) = if !diff_paths.is_empty() {
                reader.changed_symbol_seeds(
                    &req.worktree,
                    req.baseline_ref.as_deref(),
                    &diff_paths,
                )?
            } else {
                (BTreeSet::new(), BTreeSet::new())
            };
            let (scope_linked, diff_linked, symbol_sections) = collect_code_map_doc_edge_paths(
                &reader,
                &candidate_paths,
                &req.admitted_scope,
                &diff_paths,
                &changed_hashes,
                &req.path_policy,
            )?;
            (scope_linked, diff_linked, symbol_sections, symbols)
        } else {
            (
                BTreeSet::new(),
                BTreeSet::new(),
                BTreeSet::new(),
                BTreeSet::new(),
            )
        };

    let mut citation_corpus = String::new();
    if let Some(target) = req.target.as_deref() {
        citation_corpus.push_str(target);
        citation_corpus.push('\n');
    }
    if let Some(citation_text) = req.citation_text.as_deref() {
        citation_corpus.push_str(citation_text);
    }
    let citation_lower = citation_corpus.to_ascii_lowercase();

    let total = candidates.len();
    let mut scored = Vec::with_capacity(total);
    let score_ctx = DocScoreContext {
        admitted_scope: &req.admitted_scope,
        diff_paths: &diff_paths_vec,
        scope_linked_paths: &scope_linked_paths,
        diff_linked_paths: &diff_linked_paths,
        diff_symbol_sections: &diff_symbol_sections,
        diff_symbols: &diff_symbols,
        citation_lower: &citation_lower,
    };
    for (idx, cand) in candidates.into_iter().enumerate() {
        let Some(tier_base) = score_doc_candidate_tier(&cand, &score_ctx) else {
            continue;
        };
        let tie_break = u64::try_from(total - idx).unwrap_or(1);
        scored.push((tier_base + cand.priority_bonus + tie_break, cand.payload));
    }
    scored.sort_by_key(|a| std::cmp::Reverse(a.0));

    Ok(pack_json_lens([("kind", json!(kind))], scored.into_iter(), max_bytes).0)
}

struct DocScoreContext<'a> {
    admitted_scope: &'a [String],
    diff_paths: &'a [String],
    scope_linked_paths: &'a BTreeSet<String>,
    diff_linked_paths: &'a BTreeSet<String>,
    diff_symbol_sections: &'a BTreeSet<(String, String)>,
    diff_symbols: &'a BTreeSet<String>,
    citation_lower: &'a str,
}

fn score_doc_candidate_tier(cand: &RankedDocCandidate, ctx: &DocScoreContext<'_>) -> Option<u64> {
    if !ctx.citation_lower.trim().is_empty() && is_direct_citation(cand, ctx.citation_lower) {
        return Some(1_u64 << 56);
    }
    let non_global_scopes: Vec<String> = cand
        .explicit_scopes
        .iter()
        .filter(|s| !is_global_wildcard(s))
        .cloned()
        .collect();
    let diff_symbol_hit = (!ctx.diff_symbols.is_empty()
        && candidate_matches_diff_symbols(&cand.explicit_symbols, ctx.diff_symbols))
        || cand.item_heading_ref.as_ref().is_some_and(|heading| {
            ctx.diff_symbol_sections
                .contains(&(cand.rel_path.clone(), heading.clone()))
        });
    let diff_scope_hit = !ctx.diff_paths.is_empty()
        && ((cand.rel_path == "AGENTS.md" && ctx.diff_paths.iter().any(|p| p == "AGENTS.md"))
            || (!non_global_scopes.is_empty()
                && scopes_overlap(ctx.diff_paths, &non_global_scopes)));
    if diff_symbol_hit || diff_scope_hit || ctx.diff_linked_paths.contains(&cand.rel_path) {
        let diff_subtier = if diff_symbol_hit {
            1_u64 << 44
        } else if diff_scope_hit {
            1_u64 << 43
        } else {
            0
        };
        return Some((1_u64 << 48) + diff_subtier);
    }
    if !ctx.admitted_scope.is_empty()
        && (cand.rel_path == "AGENTS.md"
            || (!non_global_scopes.is_empty()
                && scopes_overlap(ctx.admitted_scope, &non_global_scopes)))
    {
        return Some(1_u64 << 42);
    }
    if ctx.scope_linked_paths.contains(&cand.rel_path) {
        return Some(1_u64 << 28);
    }
    cand.is_global_fallback.then_some(1_u64 << 14)
}

pub(super) fn first_markdown_heading(markdown: &str) -> Option<String> {
    markdown
        .lines()
        .find_map(|line| line.trim().strip_prefix("# ").map(str::trim))
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub(super) fn is_archived_doc_rel(roles: &FileRoleClassifier, rel_path: &str) -> bool {
    roles.classify(rel_path).is_archive()
        || rel_path
            .split('/')
            .any(|seg| seg.starts_with('.') && seg != "." && seg != "..")
}

pub(super) fn any_glob_matches(globs: &[String], rel_path: &str) -> bool {
    globs.iter().any(|pattern| {
        expand_glob_braces(pattern).into_iter().any(|variant| {
            glob_matches(&variant, rel_path)
                || variant
                    .strip_prefix("**/")
                    .is_some_and(|rest| glob_matches(rest, rel_path))
        })
    })
}

pub(super) fn classify_path_candidate(
    rel: &str,
    frontmatter_scopes: &[String],
    owner_agents: &BTreeMap<String, bool>,
) -> (Vec<String>, bool, u64) {
    if rel == "AGENTS.md" {
        return (
            if frontmatter_scopes.is_empty() {
                vec!["**".to_owned()]
            } else {
                frontmatter_scopes.to_vec()
            },
            frontmatter_scopes.is_empty()
                || frontmatter_scopes.iter().any(|s| is_global_wildcard(s)),
            400,
        );
    }
    if rel.ends_with("/AGENTS.md") {
        let is_owner = owner_agents.get(rel).copied().unwrap_or(false);
        let bonus = if is_owner { 500 } else { 0 };
        if frontmatter_scopes.is_empty() {
            if let Some((dir, _)) = rel.rsplit_once('/') {
                return (vec![format!("{dir}/**")], false, bonus);
            }
        }
        return (
            frontmatter_scopes.to_vec(),
            frontmatter_scopes.iter().any(|s| is_global_wildcard(s)),
            bonus,
        );
    }
    if rel == "TESTS.md" {
        if frontmatter_scopes.is_empty() {
            return (
                vec!["tests/**".to_owned(), "TESTS.md".to_owned()],
                false,
                200,
            );
        }
        return (
            frontmatter_scopes.to_vec(),
            frontmatter_scopes.iter().any(|s| is_global_wildcard(s)),
            200,
        );
    }
    let is_global =
        frontmatter_scopes.is_empty() || frontmatter_scopes.iter().any(|s| is_global_wildcard(s));
    (frontmatter_scopes.to_vec(), is_global, 0)
}

fn is_generic_basename_stem(stem: &str) -> bool {
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "AGENTS" | "TESTS" | "README" | "INDEX" | "MOD" | "LIB"
    )
}

pub(super) fn build_doc_id_tokens(rel_path: &str, explicit_id: Option<&str>) -> Vec<String> {
    let mut tokens = Vec::new();
    if let Some(id) = explicit_id.map(str::trim).filter(|s| !s.is_empty()) {
        tokens.push(id.to_owned());
    }
    if let Some(stem) = Path::new(rel_path).file_stem().and_then(|s| s.to_str()) {
        if stem.len() >= 4 && !is_generic_basename_stem(stem) && !tokens.iter().any(|t| t == stem) {
            tokens.push(stem.to_owned());
        }
        let prefix = stem.split('-').next().unwrap_or_default();
        if prefix.len() >= 4
            && prefix.bytes().all(|b| b.is_ascii_digit())
            && rel_path.starts_with("docs/adr/")
        {
            for adr_id in [format!("ADR-{prefix}"), format!("ADR {prefix}")] {
                if !tokens.iter().any(|t| t == &adr_id) {
                    tokens.push(adr_id);
                }
            }
        }
    }
    tokens
}

fn is_citation_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'/' | b'#')
}

fn contains_ascii_ci_word(haystack_lower: &str, needle: &str) -> bool {
    let needle_lower = needle.trim().to_ascii_lowercase();
    if needle_lower.is_empty() {
        return false;
    }
    let bytes = haystack_lower.as_bytes();
    let mut start = 0;
    while let Some(pos) = haystack_lower[start..].find(&needle_lower) {
        let abs = start + pos;
        let end = abs + needle_lower.len();
        let left_ok =
            abs == 0 || (!is_citation_ident_char(bytes[abs - 1]) && bytes[abs - 1] != b'.');
        let right_ok = end == bytes.len()
            || (!is_citation_ident_char(bytes[end])
                && !(bytes[end] == b'.'
                    && bytes.get(end + 1).is_some_and(u8::is_ascii_alphanumeric)));
        if left_ok && right_ok {
            return true;
        }
        start = abs
            + haystack_lower[abs..]
                .chars()
                .next()
                .map_or(1, char::len_utf8);
    }
    false
}

fn is_direct_citation(cand: &RankedDocCandidate, citation_lower: &str) -> bool {
    let is_generic_root_doc = matches!(
        cand.rel_path.as_str(),
        "AGENTS.md" | "TESTS.md" | "README.md"
    );
    if !is_generic_root_doc && contains_ascii_ci_word(citation_lower, &cand.rel_path) {
        return true;
    }
    if cand
        .id_tokens
        .iter()
        .any(|token| contains_ascii_ci_word(citation_lower, token))
    {
        return true;
    }
    cand.title
        .as_deref()
        .is_some_and(|title| title.len() >= 4 && contains_ascii_ci_word(citation_lower, title))
}

type DocEdgeMatches = (
    BTreeSet<String>,
    BTreeSet<String>,
    BTreeSet<(String, String)>,
);

fn collect_code_map_doc_edge_paths(
    reader: &CodeMapReader,
    candidate_paths: &BTreeSet<String>,
    admitted_scope: &[String],
    diff_paths: &BTreeSet<String>,
    changed_hashes: &BTreeSet<i64>,
    policy: &WorkspacePathPolicy,
) -> Result<DocEdgeMatches> {
    let mut scope_linked = BTreeSet::new();
    let mut diff_linked = BTreeSet::new();
    let mut symbol_sections = BTreeSet::new();
    if admitted_scope.is_empty() && diff_paths.is_empty() {
        return Ok((scope_linked, diff_linked, symbol_sections));
    }
    let rows = reader.doc_edge_endpoints(candidate_paths)?;
    let mut record_endpoint =
        |doc_path: &str, doc_kind: &str, doc_name: &str, peer_path: &str, peer_hash: i64| {
            if !candidate_paths.contains(doc_path) {
                return;
            }
            if !changed_hashes.is_empty()
                && changed_hashes.contains(&peer_hash)
                && doc_kind == "doc_section"
            {
                symbol_sections.insert((doc_path.to_owned(), doc_name.to_owned()));
            }
            if !diff_paths.is_empty() && diff_paths.contains(peer_path) {
                diff_linked.insert(doc_path.to_owned());
            }
            if !admitted_scope.is_empty() && policy.is_scope_admitted(peer_path, admitted_scope) {
                scope_linked.insert(doc_path.to_owned());
            }
        };
    for row in rows {
        record_endpoint(
            &row.src_path,
            &row.src_kind,
            &row.src_name,
            &row.dst_path,
            row.dst_hash,
        );
        record_endpoint(
            &row.dst_path,
            &row.dst_kind,
            &row.dst_name,
            &row.src_path,
            row.src_hash,
        );
    }
    Ok((scope_linked, diff_linked, symbol_sections))
}
