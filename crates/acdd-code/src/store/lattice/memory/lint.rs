//! Pure-Rust [`LintLattice`] implementation for [`InMemoryLattice`].

use super::types::{json_set, line_i64, range_matches, run_with_budget, InMemoryLattice, MemNode};
use crate::models::details::{NodeDetailFlags, NodeDetailKey};
use crate::models::sql_usize;
use crate::models::tags::{CoverageStatus, EdgeKind, LanguageId, NodeKind};
use crate::store::lattice::view::{
    path_in_scope, BudgetScope, LintLattice, RawAnalysisGapSpan, RawCallOccurrence,
    RawDocClaimTarget, RawErrorHandling, RawExternalCoverage, RawHomonym, RawLintEdge, RawLintFile,
    RawLintNode, RawScopedLintNode, RawStubExclusion, RawStubParam, RawSyntaxError,
    ScopedLintNodeFilter,
};
use crate::store::paging::ActiveBudget;
use crate::store::test_scope::{is_prod_extent_node, test_span};
use acdd_core::contracts::facts::{FileRole, UnresolvedReason};
use acdd_core::contracts::limits::QueryBudgetClass;
use acdd_core::file_roles::{classify_path, is_test_line};
use acdd_core::response::QueryOptions;
use anyhow::Result;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

type LineRanges = Vec<(usize, usize)>;

fn is_type_kind(kind: &str) -> bool {
    matches!(kind, "class" | "struct" | "enum" | "trait" | "interface")
}

fn detail_opt_string(val: &Value, key: &str) -> Option<String> {
    let field = val.get(key)?;
    (!field.is_null()).then(|| match field {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    })
}

fn needle(pattern: &str) -> &str {
    pattern.trim_matches('%')
}

impl InMemoryLattice {
    /// Walks `contains` ancestors; returns `None` when nested inside a function/method.
    fn homonym_ancestor_info(
        &self,
        parents: &HashMap<i64, Vec<i64>>,
        node_hash: i64,
    ) -> Option<(Option<String>, Option<bool>)> {
        let mut seen = HashSet::new();
        let mut stack: Vec<(i64, usize)> = parents
            .get(&node_hash)
            .into_iter()
            .flatten()
            .map(|&p| (p, 1))
            .collect();
        let (mut deepest_pub, mut direct_name) = (None, None);
        while let Some((h, depth)) = stack.pop() {
            if !seen.insert(h) {
                continue;
            }
            if let Some(&idx) = self.node_by_hash.get(&h) {
                let o = &self.nodes[idx];
                if matches!(o.kind.as_str(), "function" | "method") {
                    return None;
                }
                Self::record_owner_type(o, depth, &mut direct_name, &mut deepest_pub);
            }
            stack.extend(
                parents
                    .get(&h)
                    .into_iter()
                    .flatten()
                    .map(|&p| (p, depth + 1)),
            );
        }
        Some((direct_name, deepest_pub.and_then(|(_, p)| p)))
    }

    fn record_owner_type(
        owner: &MemNode,
        depth: usize,
        direct_name: &mut Option<String>,
        deepest_pub: &mut Option<(usize, Option<bool>)>,
    ) {
        if !is_type_kind(&owner.kind) {
            return;
        }
        if depth == 1 && direct_name.is_none() {
            *direct_name = Some(owner.name.clone());
        }
        if deepest_pub.is_none_or(|(d, _)| depth > d) {
            let is_pub = owner
                .details_val
                .get(NodeDetailKey::IS_PUBLIC)
                .and_then(Value::as_bool);
            *deepest_pub = Some((depth, is_pub));
        }
    }
}

impl LintLattice for InMemoryLattice {
    fn lint_indexed_files(&self) -> Result<Vec<RawLintFile>> {
        Ok(self
            .files
            .iter()
            .map(|f| {
                (
                    f.path.clone(),
                    Some(f.language.clone()),
                    f.file_role,
                    f.digest.clone(),
                )
            })
            .collect())
    }
    fn lint_over_budget_module_details(&self, pattern: &str) -> Result<Vec<(String, String)>> {
        let pat = needle(pattern);
        Ok(self
            .nodes
            .iter()
            .filter(|n| n.kind == "module" && n.details_raw.contains(pat))
            .map(|n| (n.path.clone(), n.details_raw.clone()))
            .collect())
    }
    fn lint_nodes(&self) -> Result<Vec<RawLintNode>> {
        Ok(self
            .nodes
            .iter()
            .map(|n| RawLintNode {
                hash: n.hash,
                id: n.id.clone(),
                kind: n.kind.clone(),
                name: n.name.clone(),
                qualname: n.qualname.clone(),
                path: n.path.clone(),
                line: n.line,
                end_line: n.end_line,
                is_test: n.is_test,
                language: n.language.clone(),
                generated: n.generated,
                details_raw: n.details_raw.clone(),
            })
            .collect())
    }
    fn lint_edges(&self) -> Result<Vec<RawLintEdge>> {
        Ok(self
            .edges
            .iter()
            .map(|e| {
                (
                    e.src_hash,
                    e.dst_hash,
                    e.kind.clone(),
                    e.path.clone(),
                    e.line,
                    e.confidence.clone(),
                    e.occurrence_count,
                )
            })
            .collect())
    }
    fn lint_call_occurrences(&self) -> Result<Vec<RawCallOccurrence>> {
        Ok(self
            .occurrences
            .iter()
            .filter(|o| matches!(o.kind.as_str(), "calls" | "possible_calls"))
            .map(|o| (o.src_hash, o.dst_hash, o.path.clone(), o.line, o.in_loop))
            .collect())
    }
    fn lint_external_coverage(&self) -> Result<Vec<RawExternalCoverage>> {
        let mut rows: Vec<RawExternalCoverage> = self
            .coverage
            .iter()
            .filter(|c| c.status == CoverageStatus::External.as_str())
            .map(|c| {
                (
                    c.path.clone(),
                    c.line,
                    c.expression.clone(),
                    c.evidence.clone(),
                    c.reason_id,
                    c.in_loop,
                )
            })
            .collect();
        rows.sort_by(|a, b| (&a.0, a.1, &a.2).cmp(&(&b.0, b.1, &b.2)));
        Ok(rows)
    }
    fn lint_unresolved_dep_symbols(
        &self,
        status: &str,
        prod_only: bool,
    ) -> Result<Vec<(String, String)>> {
        let mut seen = HashSet::new();
        let mut rows: Vec<(String, String)> = self
            .coverage
            .iter()
            .filter(|c| c.status != "resolved" && c.status == status)
            .filter(|c| !prod_only || !c.expression.is_empty())
            .filter(|c| {
                !prod_only
                    || self
                        .file_by_path
                        .get(&c.path)
                        .is_none_or(|&i| !self.files[i].is_test)
            })
            .filter(|c| seen.insert((c.path.as_str(), c.expression.as_str())))
            .map(|c| (c.path.clone(), c.expression.clone()))
            .collect();
        if !prod_only {
            rows.sort();
        }
        Ok(rows)
    }
    fn lint_local_facts_blobs(&self) -> Result<Vec<(String, Vec<u8>)>> {
        Ok(self
            .files
            .iter()
            .filter_map(|f| {
                let blob = f.facts_blob.as_ref()?;
                (!matches!(
                    f.file_role,
                    FileRole::Documentation | FileRole::Archive | FileRole::Generated
                ))
                .then(|| (f.path.clone(), blob.clone()))
            })
            .collect())
    }
    fn lint_doc_rule_details(&self, pattern: &str) -> Result<Vec<(String, String)>> {
        let pat = needle(pattern);
        let mut rows: Vec<_> = self
            .nodes
            .iter()
            .filter(|n| {
                n.kind == "document"
                    && n.details_raw.contains(pat)
                    && !classify_path(&n.path).is_archive()
            })
            .collect();
        rows.sort_by(|a, b| (&a.path, a.line, &a.id).cmp(&(&b.path, b.line, &b.id)));
        Ok(rows
            .into_iter()
            .map(|n| (n.path.clone(), n.details_raw.clone()))
            .collect())
    }
    fn lint_wire_schema_hashes(&self) -> Result<HashSet<i64>> {
        Ok(self
            .nodes
            .iter()
            .filter(|n| {
                n.details_val
                    .pointer("/attribute_roles/wire_schema")
                    .and_then(Value::as_bool)
                    == Some(true)
            })
            .map(|n| n.hash)
            .collect())
    }
    fn lint_node_stub_exclusions(&self, lower: &str, upper: &str) -> Result<Vec<RawStubExclusion>> {
        Ok(self
            .nodes
            .iter()
            .filter(|n| n.path.as_str() >= lower && n.path.as_str() < upper)
            .filter_map(|n| {
                let f = &self.files[*self.file_by_path.get(&n.path)?];
                Some((
                    n.hash,
                    n.path.clone(),
                    n.kind.clone(),
                    n.generated,
                    n.details_raw.clone(),
                    f.generated,
                    Some(f.language.clone()),
                    f.file_role.as_str().to_owned(),
                ))
            })
            .collect())
    }
    fn lint_unresolved_references(&self) -> Result<Vec<(String, i64, String)>> {
        Ok(self
            .coverage
            .iter()
            .filter(|c| c.status == CoverageStatus::Unresolved.as_str())
            .map(|c| (c.path.clone(), c.line, c.expression.clone()))
            .collect())
    }
    fn lint_callable_details(&self) -> Result<Vec<(i64, String)>> {
        Ok(self
            .nodes
            .iter()
            .filter(|n| !n.generated && matches!(n.kind.as_str(), "function" | "method"))
            .map(|n| (n.hash, n.details_raw.clone()))
            .collect())
    }
    fn lint_error_handling_rows(&self) -> Result<Vec<RawErrorHandling>> {
        Ok(self
            .nodes
            .iter()
            .filter_map(|n| {
                Some((
                    n.hash,
                    n.path.clone(),
                    n.qualname.clone(),
                    n.language.clone(),
                    detail_opt_string(&n.details_val, "error_handling_facts")?,
                ))
            })
            .collect())
    }
    fn lint_line_callees(&self, src_hashes: &[i64]) -> Result<Vec<(i64, i64, i64, String)>> {
        let srcs: HashSet<i64> = src_hashes.iter().copied().collect();
        Ok(self
            .occurrences
            .iter()
            .filter(|o| o.kind == EdgeKind::Calls.as_str() && srcs.contains(&o.src_hash))
            .filter_map(|o| {
                let src = &self.nodes[*self.node_by_hash.get(&o.src_hash)?];
                let dst = &self.nodes[*self.node_by_hash.get(&o.dst_hash)?];
                (o.path == src.path).then(|| (o.src_hash, o.line, dst.hash, dst.name.clone()))
            })
            .collect())
    }
    fn lint_test_facts_by_ids(&self, ids_json: &str) -> Result<Vec<(String, Option<String>)>> {
        let ids = json_set(ids_json);
        Ok(self
            .nodes
            .iter()
            .filter(|n| ids.contains(&n.id))
            .map(|n| {
                (
                    n.id.clone(),
                    detail_opt_string(&n.details_val, "test_facts"),
                )
            })
            .collect())
    }
    fn lint_unresolved_symbol_hashes(&self, loaders: &[&str]) -> Result<HashSet<i64>> {
        let loader_set: HashSet<&str> = loaders.iter().copied().collect();
        let excluded = [
            UnresolvedReason::MissingIndexedImport.id(),
            UnresolvedReason::AliasTargetMissing.id(),
            UnresolvedReason::TypeOnlyImport.id(),
        ];
        let mut by_path: HashMap<&str, Vec<&MemNode>> = HashMap::new();
        for n in &self.nodes {
            by_path.entry(&n.path).or_default().push(n);
        }
        let mut out = HashSet::new();
        for c in &self.coverage {
            let unres = (c.status == CoverageStatus::Unresolved.as_str()
                || c.status == CoverageStatus::Ambiguous.as_str())
                && !excluded.contains(&c.reason_id);
            if !unres && !loader_set.contains(c.expression.as_str()) {
                continue;
            }
            for n in by_path.get(c.path.as_str()).into_iter().flatten() {
                if c.line >= n.line && c.line <= n.end_line.max(n.line) {
                    out.insert(n.hash);
                }
            }
        }
        Ok(out)
    }
    fn lint_stub_param_rows(&self) -> Result<Vec<RawStubParam>> {
        Ok(self
            .nodes
            .iter()
            .filter_map(|n| {
                let stub = detail_opt_string(&n.details_val, NodeDetailKey::STUB_KIND);
                let param = detail_opt_string(&n.details_val, "param_reads");
                (stub.is_some() || param.is_some()).then(|| {
                    (
                        n.hash,
                        n.path.clone(),
                        n.qualname.clone(),
                        n.line,
                        stub,
                        param,
                    )
                })
            })
            .collect())
    }
    fn lint_module_export_details(&self) -> Result<Vec<(i64, String)>> {
        Ok(self
            .nodes
            .iter()
            .filter(|n| n.kind == "module" && !n.is_test && n.details_raw.contains("\"exports\""))
            .map(|n| (n.hash, n.details_raw.clone()))
            .collect())
    }
    fn lint_build_script_paths(&self) -> Result<Vec<String>> {
        Ok(self
            .files
            .iter()
            .filter(|f| f.path == "build.rs" || f.path.ends_with("/build.rs"))
            .map(|f| f.path.clone())
            .collect())
    }
    fn lint_import_edge_pairs(&self) -> Result<Vec<(i64, i64)>> {
        Ok(self
            .edges
            .iter()
            .filter(|e| e.kind == EdgeKind::Imports.as_str())
            .map(|e| (e.src_hash, e.dst_hash))
            .collect())
    }
    fn lint_edge_evidence_rows(&self) -> Result<Vec<(i64, String, i64, String)>> {
        Ok(self
            .occurrences
            .iter()
            .filter(|o| {
                matches!(
                    o.kind.as_str(),
                    "calls" | "references" | "possible_calls" | "implements" | "imports"
                )
            })
            .map(|o| (o.src_hash, o.kind.clone(), o.dst_hash, o.evidence.clone()))
            .collect())
    }
    fn lint_prod_node_details(&self) -> Result<Vec<(i64, String)>> {
        Ok(self
            .nodes
            .iter()
            .filter(|n| !n.is_test && n.details_raw != "{}")
            .map(|n| (n.hash, n.details_raw.clone()))
            .collect())
    }
    fn lint_namesake_rows(&self, names_json: &str) -> Result<Vec<(String, String, bool, String)>> {
        let names = json_set(names_json);
        Ok(self
            .nodes
            .iter()
            .filter(|n| names.contains(&n.name))
            .map(|n| {
                (
                    n.path.clone(),
                    n.qualname.clone(),
                    n.is_test || n.generated,
                    n.kind.clone(),
                )
            })
            .collect())
    }
    fn lint_syntax_errors(
        &self,
        prefix: &str,
        lower: &str,
        upper: &str,
        profiles_json: &str,
    ) -> Result<Vec<RawSyntaxError>> {
        let profiles = json_set(profiles_json);
        let mut rows: Vec<RawSyntaxError> = self
            .errors
            .iter()
            .filter(|(p, _, _, _)| range_matches(p, prefix, lower, upper))
            .filter_map(|(p, line, end_line, msg)| {
                let lang = self
                    .file_by_path
                    .get(p)
                    .map(|&i| self.files[i].language.as_str())?;
                profiles
                    .contains(lang)
                    .then(|| (p.clone(), *line, *end_line, lang.to_owned(), msg.clone()))
            })
            .collect();
        rows.sort();
        Ok(rows)
    }
    fn lint_analysis_gap_spans(&self, best_effort_json: &str) -> Result<Vec<RawAnalysisGapSpan>> {
        let best_effort = json_set(best_effort_json);
        let mut out = Vec::new();
        for (p, line, end_line, _) in &self.errors {
            if self
                .file_by_path
                .get(p)
                .is_some_and(|&i| best_effort.contains(&self.files[i].language))
            {
                let start = sql_usize(*line, 1);
                let end = sql_usize(*end_line, 1).max(start);
                out.push((p.clone(), start, end, true));
            }
        }
        for c in &self.coverage {
            if c.expression == acdd_core::contracts::facts::MACRO_EXPANSION_NOT_ANALYZED_MARKER {
                let line = sql_usize(c.line, 1);
                out.push((c.path.clone(), line, line, false));
            }
        }
        Ok(out)
    }
    fn lint_type_homonym_rows(&self) -> Result<Vec<RawHomonym>> {
        let mut parents: HashMap<i64, Vec<i64>> = HashMap::new();
        for e in &self.edges {
            if e.kind == EdgeKind::Contains.as_str() {
                parents.entry(e.dst_hash).or_default().push(e.src_hash);
            }
        }
        let mut candidates: Vec<&MemNode> = self
            .nodes
            .iter()
            .filter(|n| !n.is_test && !n.generated && is_type_kind(&n.kind))
            .collect();
        candidates.sort_by(|a, b| (&a.path, a.line, &a.id).cmp(&(&b.path, b.line, &b.id)));
        let mut out = Vec::new();
        for n in candidates {
            let Some((direct_name, owner_pub)) = self.homonym_ancestor_info(&parents, n.hash)
            else {
                continue;
            };
            out.push((
                n.name.clone(),
                n.qualname.clone(),
                n.path.clone(),
                n.line,
                n.language.clone(),
                direct_name,
                n.details_val
                    .get(NodeDetailKey::IS_PUBLIC)
                    .and_then(Value::as_bool),
                owner_pub,
                n.hash,
            ));
        }
        Ok(out)
    }
    fn lint_scoped_nodes(
        &self,
        prefix: &str,
        lower: &str,
        upper: &str,
        filter: ScopedLintNodeFilter<'_>,
    ) -> Result<Vec<RawScopedLintNode>> {
        let mut rows: Vec<&MemNode> = self
            .nodes
            .iter()
            .filter(|n| !n.generated && range_matches(&n.path, prefix, lower, upper))
            .filter(|n| match filter {
                ScopedLintNodeFilter::ProdWithDetail(pat) => {
                    !n.is_test
                        && !matches!(n.kind.as_str(), "module" | "file")
                        && n.details_raw.contains(needle(pat))
                }
                ScopedLintNodeFilter::ModuleWithDetail(pat) => {
                    !n.is_test && n.kind == "module" && n.details_raw.contains(needle(pat))
                }
                ScopedLintNodeFilter::TestSpanOver(max_fn) => {
                    n.is_test
                        && matches!(n.kind.as_str(), "function" | "method")
                        && (n.end_line - n.line + 1) > line_i64(max_fn)
                }
            })
            .collect();
        rows.sort_by(|a, b| (&a.path, a.line, &a.id).cmp(&(&b.path, b.line, &b.id)));
        Ok(rows
            .into_iter()
            .map(|n| {
                (
                    n.qualname.clone(),
                    n.path.clone(),
                    n.line,
                    n.end_line,
                    n.details_raw.clone(),
                )
            })
            .collect())
    }
    fn lint_broken_doc_links(&self, doc_path: &str) -> Result<Vec<(String, i64, Option<String>)>> {
        if classify_path(doc_path).is_archive() {
            return Ok(Vec::new());
        }
        let cites: HashSet<(i64, i64, &str)> = self
            .edges
            .iter()
            .filter(|e| e.kind == EdgeKind::CitesDoc.as_str())
            .map(|e| (e.src_hash, e.line, e.evidence.as_str()))
            .collect();
        let mut out = Vec::new();
        for n in self
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Document.as_str() && n.path == doc_path)
        {
            for c in n
                .details_val
                .get("citations")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let line = c.get("line").and_then(Value::as_i64).unwrap_or(0);
                let target = c.get("target").and_then(Value::as_str);
                if !target.is_some_and(|t| cites.contains(&(n.hash, line, t))) {
                    out.push((n.path.clone(), line, target.map(str::to_owned)));
                }
            }
        }
        out.sort();
        Ok(out)
    }
    fn lint_doc_metadata_nodes(&self, doc_path: &str) -> Result<Vec<(String, i64, String)>> {
        let mut rows: Vec<&MemNode> = self
            .nodes
            .iter()
            .filter(|n| {
                n.kind == NodeKind::Document.as_str()
                    && (doc_path.is_empty() || n.path == doc_path)
                    && !classify_path(&n.path).is_archive()
            })
            .collect();
        rows.sort_by(|a, b| (&a.path, a.line, &a.id).cmp(&(&b.path, b.line, &b.id)));
        Ok(rows
            .into_iter()
            .map(|n| (n.path.clone(), n.line, n.details_raw.clone()))
            .collect())
    }
    fn lint_stored_doc_errors(&self) -> Result<Vec<(String, i64, String, String)>> {
        let mut rows: Vec<_> = self
            .errors
            .iter()
            .filter_map(|(p, line, _, msg)| {
                let f = &self.files[*self.file_by_path.get(p)?];
                (f.file_role == FileRole::Documentation)
                    .then(|| (p.clone(), *line, f.language.clone(), msg.clone()))
            })
            .collect();
        rows.sort();
        Ok(rows)
    }
    fn lint_indexed_code_paths(&self, paths_json: &str) -> Result<HashSet<String>> {
        let paths = json_set(paths_json);
        let md = LanguageId::Markdown.as_str();
        Ok(self
            .files
            .iter()
            .filter(|f| paths.contains(&f.path) && f.language != md)
            .map(|f| f.path.clone())
            .collect())
    }
    fn lint_doc_claim_targets(&self, paths_json: &str) -> Result<Vec<RawDocClaimTarget>> {
        let paths = json_set(paths_json);
        let mut rows: Vec<&MemNode> = self
            .nodes
            .iter()
            .filter(|n| {
                paths.contains(&n.path)
                    && !matches!(
                        n.kind.as_str(),
                        "document" | "invariant" | "module" | "file" | "impl"
                    )
            })
            .collect();
        rows.sort_by(|a, b| (&a.path, a.line, &a.id).cmp(&(&b.path, b.line, &b.id)));
        Ok(rows
            .into_iter()
            .map(|n| {
                (
                    n.path.clone(),
                    n.id.clone(),
                    n.name.clone(),
                    n.qualname.clone(),
                    n.line,
                    n.end_line,
                )
            })
            .collect())
    }
    fn lint_governed_invariant_edges(&self) -> Result<Vec<(i64, i64)>> {
        Ok(self
            .edges
            .iter()
            .filter(|e| e.kind == EdgeKind::Governs.as_str())
            .filter(|e| {
                self.node_by_hash
                    .get(&e.src_hash)
                    .is_some_and(|&i| self.nodes[i].kind == NodeKind::Invariant.as_str())
            })
            .map(|e| (e.src_hash, e.dst_hash))
            .collect())
    }
    fn lint_indexed_file_count(&self, prefix: &str, lower: &str, upper: &str) -> Result<usize> {
        Ok(self
            .files
            .iter()
            .filter(|f| range_matches(&f.path, prefix, lower, upper))
            .count())
    }
    fn lint_supported_source_count(
        &self,
        prefix: &str,
        lower: &str,
        upper: &str,
        profiles_json: &str,
    ) -> Result<usize> {
        let profiles = json_set(profiles_json);
        Ok(self
            .files
            .iter()
            .filter(|f| {
                range_matches(&f.path, prefix, lower, upper) && profiles.contains(&f.language)
            })
            .count())
    }
    fn lint_supported_language_counts(
        &self,
        prefix: &str,
        lower: &str,
        upper: &str,
        profiles_json: &str,
        limit: usize,
    ) -> Result<Vec<(String, usize)>> {
        let profiles = json_set(profiles_json);
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for f in &self.files {
            if range_matches(&f.path, prefix, lower, upper) && profiles.contains(&f.language) {
                *counts.entry(f.language.clone()).or_default() += 1;
            }
        }
        Ok(counts.into_iter().take(limit).collect())
    }
    fn lint_syntax_diagnostics_page(
        &self,
        prefix: &str,
        lower: &str,
        upper: &str,
        profiles_json: &str,
        options: &QueryOptions,
    ) -> Result<Value> {
        let full = options.detail == acdd_core::response::Detail::Full;
        let items: Vec<Value> = self
            .lint_syntax_errors(prefix, lower, upper, profiles_json)?
            .into_iter()
            .skip(options.offset)
            .take(options.limit)
            .map(|(path, line, end_line, lang, message)| {
                let (rule_id, severity) = if crate::languages::profile::language_profile::GrammarFidelity::for_language(&lang).is_best_effort() {
                    ("syntax.parse_gap", "warn")
                } else {
                    ("syntax.parse", "error")
                };
                let (msg, truncated) = if !full && message.len() > 512 {
                    (message.chars().take(512).collect::<String>(), 1i64)
                } else {
                    (message, 0i64)
                };
                serde_json::json!({
                    "rule_id": rule_id, "severity": severity, "language": lang,
                    "path": path, "line": line, "end_line": end_line, "message": msg, "message_truncated": truncated,
                })
            })
            .collect();
        Ok(serde_json::json!({ "items": items }))
    }
    fn prod_max_end_by_path(&self, prefixes: &[&str]) -> Result<BTreeMap<String, usize>> {
        let mut by_path: BTreeMap<&str, (FileRole, LineRanges, LineRanges)> = BTreeMap::new();
        for n in &self.nodes {
            if !prefixes.iter().any(|p| path_in_scope(&n.path, p)) {
                continue;
            }
            let role = self
                .file_by_path
                .get(&n.path)
                .map_or_else(|| classify_path(&n.path), |&i| self.files[i].file_role);
            let entry = by_path
                .entry(&n.path)
                .or_insert_with(|| (role, Vec::new(), Vec::new()));
            let (line, end_line) = (sql_usize(n.line, 1), sql_usize(n.end_line, 1));
            let flags = NodeDetailFlags::from_value(&n.details_val);
            if let Some(span) = test_span(n.is_test, &flags, line, end_line) {
                entry.1.push(span);
            }
            if is_prod_extent_node(n.is_test, n.generated, &n.kind) {
                entry.2.push((line, end_line));
            }
        }
        Ok(by_path
            .into_iter()
            .filter(|(_, (role, ..))| !(role.is_test() || role.is_doc() || role.is_archive()))
            .filter_map(|(path, (_, spans, nodes))| {
                let max_end = nodes
                    .into_iter()
                    .filter(|(line, _)| !is_test_line(&spans, false, *line))
                    .map(|(_, end)| end)
                    .max()?;
                Some((path.to_owned(), max_end))
            })
            .collect())
    }
    fn lint_db_path(&self) -> Option<PathBuf> {
        None
    }
    fn active_budget_snapshot(&self) -> Option<ActiveBudget> {
        None
    }
    fn with_budget_duration(&self, _d: Duration, f: &mut BudgetScope<'_>) -> Result<()> {
        run_with_budget(f)
    }
    fn with_budget_class(&self, _c: QueryBudgetClass, f: &mut BudgetScope<'_>) -> Result<()> {
        run_with_budget(f)
    }
    fn with_budget_snapshot(
        &self,
        _s: Option<ActiveBudget>,
        _fb: QueryBudgetClass,
        f: &mut BudgetScope<'_>,
    ) -> Result<()> {
        run_with_budget(f)
    }
    fn live_link_neighbors(
        &self,
        _keys_json: &str,
        _live_json: &str,
    ) -> Result<Vec<crate::models::Node>> {
        anyhow::bail!("live_link_neighbors is not supported on InMemoryLattice")
    }
}
