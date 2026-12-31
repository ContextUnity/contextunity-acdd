//! Pure-Rust in-memory [`LatticeView`] and [`LintLattice`] backend (zero SQLite, zero SQL).

mod lint;
mod types;

pub(crate) use types::InMemoryLattice;
use types::{json_set, line_i64, run_with_budget};

use super::view::{
    path_in_scope, BudgetScope, CycleEdgeRow, LatticeView, LivenessEdgeRow, RawDuplicateCandidate,
    RawLivenessNode, RawMapperCandidate, RawNodeSummary, ShadowedStdlibRow,
};
use crate::models::details::{NodeDetailFlags, NodeDetailKey};
use crate::models::sql_usize;
use crate::models::tags::{CoverageStatus, EdgeKind, NodeKind};
use crate::store::commitments::MetadataKey;
use crate::store::test_scope::{test_span, FileRoles};
use acdd_core::contracts::facts::{
    EdgeConfidence, FileRole, TestRole, UnresolvedReason, MACRO_EXPANSION_NOT_ANALYZED_MARKER,
};
use acdd_core::contracts::limits::QueryBudgetClass;
use acdd_core::file_roles::{classify_path, TestLineSpans};
use acdd_core::response::QueryOptions;
use anyhow::{bail, Result};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

fn is_liveness_edge_kind(kind: &str) -> bool {
    matches!(
        EdgeKind::parse(kind),
        Some(
            EdgeKind::Calls
                | EdgeKind::References
                | EdgeKind::PossibleCalls
                | EdgeKind::Implements
                | EdgeKind::Inherits
                | EdgeKind::Bases
                | EdgeKind::Extends
                | EdgeKind::Overrides
                | EdgeKind::Contains
                | EdgeKind::Handles
                | EdgeKind::ReferencesDoc
                | EdgeKind::Documents
                | EdgeKind::Governs
                | EdgeKind::Decorates
        )
    )
}

fn sqlite_glob_match(pattern: &str, text: &str) -> bool {
    let mut pat = pattern.chars();
    let Some(pc) = pat.next() else {
        return text.is_empty();
    };
    if pc == '*' {
        let rest = pat.as_str();
        return sqlite_glob_match(rest, text)
            || text
                .chars()
                .next()
                .is_some_and(|c| sqlite_glob_match(pattern, &text[c.len_utf8()..]));
    }
    text.chars().next().is_some_and(|tc| {
        (pc == '?' || pc == tc) && sqlite_glob_match(pat.as_str(), &text[tc.len_utf8()..])
    })
}

impl InMemoryLattice {
    fn file_is_test(&self, path: &str) -> bool {
        self.file_by_path
            .get(path)
            .is_some_and(|&i| self.files[i].is_test)
    }

    fn file_is_archive(&self, path: &str) -> bool {
        self.file_by_path
            .get(path)
            .is_some_and(|&i| self.files[i].file_role == FileRole::Archive)
    }

    fn is_test_case_node(n: &types::MemNode) -> bool {
        n.is_test
            && n.details_val
                .get("test_role")
                .and_then(Value::as_str)
                .is_some_and(|r| r == TestRole::TestCase.as_str())
    }

    fn collect_inbound_tests(
        &self,
        rev: &HashMap<i64, Vec<i64>>,
        target_path: &str,
        seeds: impl IntoIterator<Item = i64>,
    ) -> Vec<(String, String)> {
        let mut queue: VecDeque<i64> = VecDeque::new();
        let mut seen: HashSet<i64> = HashSet::new();
        for src in seeds {
            if seen.insert(src) {
                queue.push_back(src);
            }
        }
        let mut found = HashSet::new();
        while let Some(h) = queue.pop_front() {
            if let Some(&idx) = self.node_by_hash.get(&h) {
                let n = &self.nodes[idx];
                if Self::is_test_case_node(n) {
                    found.insert((target_path.to_owned(), format!("{}:{}", n.path, n.name)));
                }
            }
            for &src in rev.get(&h).into_iter().flatten() {
                if seen.insert(src) {
                    queue.push_back(src);
                }
            }
        }
        found.into_iter().collect()
    }

    fn is_module_macro_call(&self, e: &types::MemEdge) -> bool {
        if e.kind != EdgeKind::Calls.as_str() {
            return false;
        }
        let (Some(&si), Some(&di)) = (
            self.node_by_hash.get(&e.src_hash),
            self.node_by_hash.get(&e.dst_hash),
        ) else {
            return false;
        };
        matches!(
            self.nodes[si].kind.as_str(),
            "module" | "module_declaration"
        ) && self.nodes[di].kind == NodeKind::Macro.as_str()
    }

    fn collect_dep_shadow_rows(
        &self,
        impl_langs: &HashMap<i64, Vec<&str>>,
        out: &mut HashSet<ShadowedStdlibRow>,
    ) {
        let imports = EdgeKind::Imports.as_str();
        for d in self.deps.iter().filter(|d| d.kind == imports) {
            if d.symbol == "*" || d.symbol.ends_with("::*") || d.symbol.ends_with(".*") {
                out.insert((d.owner_id, None, None));
            }
            for &lang in impl_langs.get(&d.owner_id).into_iter().flatten() {
                out.insert((d.owner_id, Some(d.symbol.clone()), Some(lang.to_owned())));
            }
        }
    }
}

impl LatticeView for InMemoryLattice {
    fn generation(&self, _options: &QueryOptions) -> Result<String> {
        Ok(self
            .metadata
            .get(MetadataKey::OutputRoot.as_str())
            .cloned()
            .unwrap_or_else(|| "in-memory".to_owned()))
    }
    fn with_budget(&self, _fallback: QueryBudgetClass, f: &mut BudgetScope<'_>) -> Result<()> {
        run_with_budget(f)
    }
    fn scope_is_test(&self, scope: &str) -> Result<bool> {
        Ok(FileRoles::default().scope_is_test(scope))
    }
    fn resolve_scope(&self, target: &str) -> Result<String> {
        super::view::resolve_scope_with(target, |cleaned, prefix, end| {
            Ok(self
                .files
                .iter()
                .any(|f| f.path == cleaned || (f.path.as_str() >= prefix && f.path.as_str() < end)))
        })
    }
    fn indexed_file_digest(&self, path: &str) -> Result<Option<String>> {
        Ok(self
            .file_by_path
            .get(path)
            .map(|&i| self.files[i].digest.clone()))
    }
    fn range_has_indexed_symbol(&self, path: &str, start: usize, end: usize) -> Result<bool> {
        let (s, e) = (line_i64(start), line_i64(end));
        Ok(self.nodes.iter().any(|n| {
            n.path == path
                && !matches!(n.kind.as_str(), "module" | "file")
                && n.line <= e
                && n.end_line >= s
        }))
    }
    fn node_locations(&self, hashes: &[i64]) -> Result<HashMap<i64, (String, String, i64)>> {
        Ok(hashes
            .iter()
            .filter_map(|&h| {
                let n = &self.nodes[*self.node_by_hash.get(&h)?];
                Some((h, (n.id.clone(), n.path.clone(), n.line)))
            })
            .collect())
    }
    fn node_hashes_in_scope(&self, path: &str, limit: usize) -> Result<HashSet<i64>> {
        let (prefix, end) = crate::store::reader::selectors::path_bounds(path);
        let mut out = HashSet::new();
        for n in &self.nodes {
            if (n.path == path || (n.path >= prefix && n.path < end))
                && out.insert(n.hash)
                && out.len() > limit
            {
                bail!("cycle scope exceeds node budget");
            }
        }
        Ok(out)
    }
    fn runtime_import_edges(&self, limit: usize) -> Result<HashSet<(i64, i64)>> {
        let inferred = EdgeConfidence::Inferred.as_str();
        let mut out = HashSet::new();
        for o in &self.occurrences {
            if o.kind != EdgeKind::Imports.as_str() || o.confidence == inferred {
                continue;
            }
            let Some(&si) = self.node_by_hash.get(&o.src_hash) else {
                continue;
            };
            if matches!(self.nodes[si].kind.as_str(), "function" | "method") {
                continue;
            }
            if out.insert((o.src_hash, o.dst_hash)) && out.len() > limit {
                bail!("runtime import analysis exceeds {limit} edge budget");
            }
        }
        Ok(out)
    }
    fn cycle_edges(&self, kinds_sql: &str, limit: usize) -> Result<Vec<CycleEdgeRow>> {
        let kinds: HashSet<&str> = kinds_sql
            .trim()
            .trim_start_matches('(')
            .trim_end_matches(')')
            .split(',')
            .map(|s| s.trim().trim_matches('\''))
            .filter(|s| !s.is_empty())
            .collect();
        let mut out = Vec::new();
        for e in &self.edges {
            if !kinds.contains(e.kind.as_str()) {
                continue;
            }
            let (Some(&si), Some(&di)) = (
                self.node_by_hash.get(&e.src_hash),
                self.node_by_hash.get(&e.dst_hash),
            ) else {
                continue;
            };
            let (src, dst) = (&self.nodes[si], &self.nodes[di]);
            if src.is_test
                || dst.is_test
                || src.generated
                || dst.generated
                || self.file_is_test(&src.path)
                || self.file_is_test(&dst.path)
                || self.file_is_archive(&src.path)
                || self.file_is_archive(&dst.path)
            {
                continue;
            }
            if out.len() >= limit {
                bail!("cycle analysis exceeds {limit} edge budget");
            }
            out.push((
                e.src_hash,
                e.dst_hash,
                e.kind.clone(),
                src.details_raw.clone(),
                dst.details_raw.clone(),
            ));
        }
        Ok(out)
    }
    fn load_liveness_nodes(&self) -> Result<Vec<RawLivenessNode>> {
        Ok(self
            .nodes
            .iter()
            .map(|n| RawLivenessNode {
                hash: n.hash,
                id: n.id.clone(),
                kind: n.kind.clone(),
                name: n.name.clone(),
                qualname: n.qualname.clone(),
                path: n.path.clone(),
                line: n.line,
                end_line: n.end_line,
                base_test: n.is_test || self.file_is_test(&n.path),
                generated: n.generated,
                language: n.language.clone(),
                details_raw: n.details_raw.clone(),
            })
            .collect())
    }
    fn load_liveness_edges(&self) -> Result<Vec<LivenessEdgeRow>> {
        Ok(self
            .edges
            .iter()
            .filter(|e| is_liveness_edge_kind(&e.kind))
            .map(|e| {
                (
                    e.src_hash,
                    e.kind.clone(),
                    e.dst_hash,
                    e.confidence.clone(),
                    e.occurrence_count,
                )
            })
            .collect())
    }
    fn coverage_rows(
        &self,
        include_external: bool,
        production_only: bool,
    ) -> Result<Vec<(String, i64, String)>> {
        let (unres, ext) = (
            CoverageStatus::Unresolved.as_str(),
            CoverageStatus::External.as_str(),
        );
        Ok(self
            .coverage
            .iter()
            .filter(|c| c.status == unres || (include_external && c.status == ext))
            .filter(|c| !production_only || !self.file_is_test(&c.path))
            .map(|c| (c.path.clone(), c.line, c.expression.clone()))
            .collect())
    }
    fn unresolved_coverage_count(
        &self,
        path: &str,
        start_line: i64,
        end_line: i64,
    ) -> Result<usize> {
        let (unres, ambig) = (
            CoverageStatus::Unresolved.as_str(),
            CoverageStatus::Ambiguous.as_str(),
        );
        Ok(self
            .coverage
            .iter()
            .filter(|c| {
                c.path == path
                    && c.line >= start_line
                    && c.line <= end_line
                    && (c.status == unres || c.status == ambig)
            })
            .count())
    }
    fn verified_covered_hashes(&self) -> Result<HashSet<i64>> {
        let mut adj: HashMap<i64, Vec<i64>> = HashMap::new();
        for e in &self.edges {
            if e.kind == EdgeKind::Calls.as_str() {
                adj.entry(e.src_hash).or_default().push(e.dst_hash);
            }
        }
        let mut covered = HashSet::new();
        let mut queue: VecDeque<i64> = VecDeque::new();
        for n in &self.nodes {
            if Self::is_test_case_node(n) && covered.insert(n.hash) {
                queue.push_back(n.hash);
            }
        }
        while let Some(h) = queue.pop_front() {
            for &dst in adj.get(&h).into_iter().flatten() {
                if covered.insert(dst) {
                    queue.push_back(dst);
                }
            }
        }
        Ok(covered)
    }
    fn covering_tests_for_paths(
        &self,
        paths: &[String],
        max_per_path: usize,
    ) -> Result<BTreeMap<String, Vec<String>>> {
        if paths.is_empty() || max_per_path == 0 {
            return Ok(BTreeMap::new());
        }
        let target_set: HashSet<&str> = paths.iter().map(String::as_str).collect();
        let mut rev: HashMap<i64, Vec<i64>> = HashMap::new();
        for e in &self.edges {
            if e.kind == EdgeKind::Calls.as_str() {
                rev.entry(e.dst_hash).or_default().push(e.src_hash);
            }
        }
        let mut seeds_by_path: HashMap<&str, Vec<i64>> = HashMap::new();
        for n in &self.nodes {
            if target_set.contains(n.path.as_str()) {
                let entry = seeds_by_path.entry(n.path.as_str()).or_default();
                entry.extend(rev.get(&n.hash).into_iter().flatten().copied());
            }
        }
        let mut sorted: Vec<(String, String)> = seeds_by_path
            .into_iter()
            .flat_map(|(tp, seeds)| self.collect_inbound_tests(&rev, tp, seeds))
            .collect();
        sorted.sort();
        let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (tp, tid) in sorted {
            let list = out.entry(tp).or_default();
            if list.len() < max_per_path {
                list.push(tid);
            }
        }
        Ok(out)
    }
    fn planned_doc_sections(&self) -> Result<Vec<(i64, String)>> {
        let mut out = Vec::new();
        for sec in &self.doc_sections {
            if classify_path(&sec.path).is_archive() {
                continue;
            }
            if let Some(n) = self.nodes.iter().find(|n| n.id == sec.doc_id.as_str()) {
                if n.details_val.get("status").and_then(Value::as_str) == Some("planned") {
                    out.push((n.hash, sec.referenced_symbols.clone()));
                }
            }
        }
        Ok(out)
    }
    fn indexed_duplicate_files(
        &self,
        scope: &str,
        include_tests: bool,
    ) -> Result<Vec<(String, u64, String, String)>> {
        let eligible: Vec<_> = self
            .files
            .iter()
            .filter(|f| path_in_scope(&f.path, scope) && (include_tests || !f.is_test))
            .collect();
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for f in &eligible {
            *counts.entry(f.digest.as_str()).or_default() += 1;
        }
        let mut rows: Vec<_> = eligible
            .into_iter()
            .filter(|f| counts.get(f.digest.as_str()).copied().unwrap_or(0) > 1)
            .map(|f| {
                (
                    f.digest.clone(),
                    f.size,
                    f.path.clone(),
                    f.file_role.as_str().to_owned(),
                )
            })
            .collect();
        rows.sort_by(|a, b| {
            (std::cmp::Reverse(a.1), &a.0, &a.2).cmp(&(std::cmp::Reverse(b.1), &b.0, &b.2))
        });
        Ok(rows)
    }
    fn duplicate_candidates(&self, include_tests: bool) -> Result<Vec<RawDuplicateCandidate>> {
        let mut inbound: HashMap<i64, HashSet<i64>> = HashMap::new();
        let mut impl_owner: HashMap<i64, String> = HashMap::new();
        let trait_ptr = format!("/{}/text", NodeDetailKey::IMPL_TRAIT);
        for e in &self.edges {
            if e.kind == EdgeKind::Calls.as_str() {
                inbound.entry(e.dst_hash).or_default().insert(e.src_hash);
            } else if e.kind == EdgeKind::Contains.as_str() {
                if let Some(&oi) = self.node_by_hash.get(&e.src_hash) {
                    let owner = &self.nodes[oi];
                    if owner.kind == NodeKind::Impl.as_str() {
                        if let Some(t) = owner
                            .details_val
                            .pointer(&trait_ptr)
                            .and_then(Value::as_str)
                        {
                            impl_owner.entry(e.dst_hash).or_insert_with(|| t.to_owned());
                        }
                    }
                }
            }
        }
        let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
        let mut nodes: Vec<_> = self
            .nodes
            .iter()
            .filter(|n| matches!(n.kind.as_str(), "function" | "method"))
            .filter(|n| {
                include_tests || (!n.is_test && !n.generated && !self.file_is_test(&n.path))
            })
            .collect();
        nodes.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
        Ok(nodes
            .into_iter()
            .map(|n| RawDuplicateCandidate {
                id: n.id.clone(),
                name: n.name.clone(),
                qualname: n.qualname.clone(),
                kind: n.kind.clone(),
                line: sql_usize(n.line, 0),
                end_line: sql_usize(n.end_line, 0),
                path: n.path.clone(),
                signature: s(&n.details_val, "signature").unwrap_or_default(),
                inbound_callers: inbound.get(&n.hash).map_or(0, HashSet::len),
                impl_trait: n
                    .details_val
                    .pointer(&trait_ptr)
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| impl_owner.get(&n.hash).cloned()),
                is_public: n
                    .details_val
                    .get(NodeDetailKey::IS_PUBLIC)
                    .and_then(Value::as_bool),
                restricted_visibility: s(&n.details_val, NodeDetailKey::RESTRICTED_VISIBILITY),
                is_async: n
                    .details_val
                    .get(NodeDetailKey::ASYNC)
                    .and_then(Value::as_bool),
            })
            .collect())
    }
    fn shadowed_stdlib_paths(&self) -> Result<Vec<ShadowedStdlibRow>> {
        let mut out: HashSet<ShadowedStdlibRow> = HashSet::new();
        let impl_langs: HashMap<i64, Vec<&str>> = {
            let mut m: HashMap<i64, Vec<&str>> = HashMap::new();
            for n in &self.nodes {
                if n.kind == NodeKind::Impl.as_str() {
                    m.entry(n.path_id).or_default().push(&n.language);
                }
            }
            m
        };
        for c in &self.coverage {
            if c.expression == MACRO_EXPANSION_NOT_ANALYZED_MARKER {
                out.insert((c.path_id, None, None));
            }
        }
        for e in &self.edges {
            if self.is_module_macro_call(e) {
                out.insert((e.path_id, None, None));
            }
        }
        for n in &self.nodes {
            if matches!(n.kind.as_str(), "module" | "module_declaration" | "import") {
                for &lang in impl_langs.get(&n.path_id).into_iter().flatten() {
                    out.insert((n.path_id, Some(n.name.clone()), Some(lang.to_owned())));
                }
            }
        }
        self.collect_dep_shadow_rows(&impl_langs, &mut out);
        Ok(out.into_iter().collect())
    }
    fn standard_mapper_candidates(&self) -> Result<Vec<RawMapperCandidate>> {
        let trait_text = format!("/{}/text", NodeDetailKey::IMPL_TRAIT);
        let trait_segs = format!("/{}/expr/segments", NodeDetailKey::IMPL_TRAIT);
        let impl_srcs: HashSet<i64> = self
            .edges
            .iter()
            .filter(|e| e.kind == EdgeKind::Implements.as_str())
            .map(|e| e.src_hash)
            .collect();
        let mut out = Vec::new();
        for e in &self.edges {
            if e.kind != EdgeKind::Contains.as_str() {
                continue;
            }
            let (Some(&mi), Some(&oi)) = (
                self.node_by_hash.get(&e.dst_hash),
                self.node_by_hash.get(&e.src_hash),
            ) else {
                continue;
            };
            let (m, owner) = (&self.nodes[mi], &self.nodes[oi]);
            if m.kind != NodeKind::Method.as_str()
                || owner.kind != NodeKind::Impl.as_str()
                || owner.details_val.pointer(&trait_text).is_none()
                || impl_srcs.contains(&m.hash)
                || impl_srcs.contains(&owner.hash)
            {
                continue;
            }
            let segs = owner
                .details_val
                .pointer(&trait_segs)
                .map(|v| serde_json::to_string(v).unwrap_or_default());
            let matches: Vec<_> = self
                .coverage
                .iter()
                .filter(|c| c.path_id == owner.path_id && c.line == owner.line)
                .collect();
            if matches.is_empty() {
                out.push(RawMapperCandidate {
                    id: m.id.clone(),
                    owner_path_id: owner.path_id,
                    impl_trait_segments: segs,
                    coverage_status: String::new(),
                    expression: String::new(),
                    evidence: String::new(),
                    reason: UnresolvedReason::from_id(0),
                    language: owner.language.clone(),
                    name: m.name.clone(),
                });
            } else {
                for c in matches {
                    out.push(RawMapperCandidate {
                        id: m.id.clone(),
                        owner_path_id: owner.path_id,
                        impl_trait_segments: segs.clone(),
                        coverage_status: c.status.clone(),
                        expression: c.expression.clone(),
                        evidence: c.evidence.clone(),
                        reason: UnresolvedReason::from_id(c.reason_id),
                        language: owner.language.clone(),
                        name: m.name.clone(),
                    });
                }
            }
        }
        Ok(out)
    }
    fn statement_skeleton_blobs(&self, _paths: &[&str]) -> Result<Vec<(String, Vec<u8>)>> {
        Ok(Vec::new())
    }
    fn local_fact_blobs(&self, paths: Option<&[&str]>) -> Result<Vec<(String, Vec<u8>)>> {
        let filter: Option<HashSet<&str>> = paths.map(|p| p.iter().copied().collect());
        Ok(self
            .files
            .iter()
            .filter_map(|f| {
                let blob = f.facts_blob.as_ref()?;
                filter
                    .as_ref()
                    .is_none_or(|s| s.contains(f.path.as_str()))
                    .then(|| (f.path.clone(), blob.clone()))
            })
            .collect())
    }
    fn local_fact_blobs_for_expressions(&self, exprs: &[&str]) -> Result<Vec<(String, Vec<u8>)>> {
        let set: HashSet<&str> = exprs.iter().copied().collect();
        let matching: HashSet<&str> = self
            .coverage
            .iter()
            .filter(|c| set.contains(c.expression.as_str()))
            .map(|c| c.path.as_str())
            .collect();
        Ok(self
            .files
            .iter()
            .filter_map(|f| {
                let blob = f.facts_blob.as_ref()?;
                matching
                    .contains(f.path.as_str())
                    .then(|| (f.path.clone(), blob.clone()))
            })
            .collect())
    }
    fn unresolved_relative_deps(
        &self,
        scope: &str,
        rooted_globs: &[&str],
    ) -> Result<Vec<super::view::RawUnresolvedDep>> {
        if rooted_globs.is_empty() {
            return Ok(Vec::new());
        }
        let unres = CoverageStatus::Unresolved.as_str();
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for c in &self.coverage {
            if c.status == unres
                && path_in_scope(&c.path, scope)
                && rooted_globs
                    .iter()
                    .any(|g| sqlite_glob_match(g, &c.expression))
                && !c.expression.contains('(')
                && !c.expression.contains('.')
                && seen.insert((c.path.as_str(), c.expression.as_str(), c.line))
            {
                out.push((
                    c.path.clone(),
                    c.expression.clone(),
                    "unresolved".to_owned(),
                    unres.to_owned(),
                    c.line,
                ));
            }
        }
        Ok(out)
    }
    fn file_domain_paths(&self, scope: &str) -> Result<Vec<String>> {
        let mut paths: Vec<String> = self
            .nodes
            .iter()
            .filter(|n| {
                path_in_scope(&n.path, scope)
                    && !n.is_test
                    && !n.generated
                    && !matches!(n.kind.as_str(), "document" | "invariant")
            })
            .map(|n| n.path.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        paths.sort();
        Ok(paths)
    }
    fn file_domain_nodes(&self, paths_json: &str) -> Result<Vec<RawNodeSummary>> {
        let paths = json_set(paths_json);
        let mut rows: Vec<_> = self
            .nodes
            .iter()
            .filter(|n| {
                paths.contains(&n.path)
                    && !n.is_test
                    && !n.generated
                    && !matches!(n.kind.as_str(), "document" | "invariant")
            })
            .collect();
        rows.sort_by(|a, b| (&a.path, a.line, &a.id).cmp(&(&b.path, b.line, &b.id)));
        Ok(rows
            .into_iter()
            .map(|n| RawNodeSummary {
                hash: n.hash,
                id: n.id.clone(),
                kind: n.kind.clone(),
                name: n.name.clone(),
                qualname: n.qualname.clone(),
                path: n.path.clone(),
                line: n.line,
                end_line: n.end_line,
                language: n.language.clone(),
                details_raw: n.details_raw.clone(),
                entrypoint: n.entrypoint.clone(),
                cognitive_complexity: n.cognitive_complexity,
            })
            .collect())
    }
    fn file_domain_edges(&self, paths_json: &str) -> Result<Vec<(i64, i64, String)>> {
        let paths = json_set(paths_json);
        let mut rows: Vec<_> = self
            .edges
            .iter()
            .filter_map(|e| {
                let s = &self.nodes[*self.node_by_hash.get(&e.src_hash)?];
                let d = &self.nodes[*self.node_by_hash.get(&e.dst_hash)?];
                (paths.contains(&s.path) && s.path_id == d.path_id)
                    .then(|| (e.src_hash, e.dst_hash, e.kind.clone()))
            })
            .collect();
        rows.sort();
        Ok(rows)
    }
    fn metadata_optional(&self, key: MetadataKey) -> Result<Option<String>> {
        Ok(self.metadata.get(key.as_str()).cloned())
    }
    fn file_roles(&self) -> Result<FileRoles> {
        Ok(FileRoles::default())
    }
    fn test_line_spans(&self) -> Result<TestLineSpans> {
        let mut spans = TestLineSpans::new();
        for n in &self.nodes {
            let flags = NodeDetailFlags::from_value(&n.details_val);
            if let Some(span) = test_span(
                n.is_test,
                &flags,
                sql_usize(n.line, 0),
                sql_usize(n.end_line, 0),
            ) {
                spans.entry(n.path.clone()).or_default().push(span);
            }
        }
        Ok(spans)
    }
    fn path_is_indexed(&self, path: &str) -> Result<bool> {
        Ok(self.file_by_path.contains_key(path))
    }
    fn select_detail_with_path(
        &self,
        _: &str,
        _: Option<&str>,
        _: acdd_core::response::Detail,
    ) -> Result<acdd_core::ports::code_client::common::CodeNodeRefView> {
        bail!("select_detail_with_path is not supported on InMemoryLattice")
    }
    fn directory_path(&self, _: &str) -> Result<Option<String>> {
        Ok(None)
    }
    fn indexed_path_suggestions(&self, _: &str) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    fn query_page_str(&self, _: &str, _: &[&str], _: &QueryOptions) -> Result<Value> {
        bail!("query_page_str is not supported on InMemoryLattice")
    }
    fn query_count_str(&self, _: &str, _: &[&str]) -> Result<usize> {
        bail!("query_count_str is not supported on InMemoryLattice")
    }
    fn query_rows_str(&self, _: &str, _: &[&str], _: usize) -> Result<Vec<Value>> {
        bail!("query_rows_str is not supported on InMemoryLattice")
    }
    fn disallowed_path_ids(
        &self,
        _: &crate::store::source::PathExposureFilter,
    ) -> Result<Vec<i64>> {
        Ok(Vec::new())
    }
    fn search_symbols(
        &self,
        _: &str,
        _: &crate::store::symbols::SearchOptions<'_>,
    ) -> Result<Value> {
        bail!("search_symbols is not supported on InMemoryLattice")
    }
    fn query_opaque_page(&self, _: &str, _: &QueryOptions) -> Result<Value> {
        bail!("query_opaque_page is not supported on InMemoryLattice")
    }
    fn unwired_paged(&self, _: &QueryOptions) -> Result<(Value, usize)> {
        bail!("unwired_paged is not supported on InMemoryLattice")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::languages::dependency_registry::DependencyRegistry;
    use crate::linker::link_compact_with_typed_registry;
    use crate::models::compact_graph::{CompactEdge, CompactGraph};
    use crate::models::tags::{EdgeKind, LanguageId, NodeKind};
    use crate::models::{stable_hash64, Node};
    use crate::semantic::typed_facts::TypedFacts;
    use crate::store::lattice::{open_test_lattice_seeded, LintLattice, OwnedSqliteLattice};
    use crate::store::writer::dictionary::PathDictionaryCache;
    use crate::store::writer::graph_persistence::{
        persist_graph, CachedNodePath, PersistGraphParams,
    };
    use std::borrow::Cow;
    use std::sync::Arc;

    fn seed_sqlite_independent(
        files: &[(String, String, bool)],
        catalog: &BTreeMap<String, TypedFacts>,
        graph: &CompactGraph,
        gen: &str,
    ) -> OwnedSqliteLattice {
        let sql = open_test_lattice_seeded("");
        let conn = &sql.0;
        let mut path_cache = PathDictionaryCache::new();
        let mut node_paths: hashbrown::HashMap<Cow<'_, str>, Option<CachedNodePath>> =
            hashbrown::HashMap::new();
        conn.execute(
            "INSERT INTO metadata(key, value) VALUES (?1, ?2)",
            rusqlite::params![MetadataKey::OutputRoot.as_str(), gen],
        )
        .unwrap();
        for (path, lang, _) in files {
            let role = classify_path(path);
            let pid = path_cache.get_or_insert(conn, path).unwrap();
            conn.execute(
                "INSERT INTO files(path, status, digest, size, language, is_test, generated, path_hash, file_role) \
                 VALUES (?1, 'indexed', 'eval', 0, ?2, ?3, 0, ?4, ?5)",
                rusqlite::params![path, lang, i64::from(role.is_test()), stable_hash64(path) as i64, role.as_str()],
            )
            .unwrap();
            let typed = &catalog[path];
            for (i, n) in typed.facts.nodes.iter().enumerate() {
                let nh = stable_hash64(&n.id) as i64;
                let details = serde_json::to_string(
                    &n.navigation_details_with_documentation(&n.details)
                        .persisted(None, None, false),
                )
                .unwrap();
                conn.execute(
                    "INSERT OR IGNORE INTO nodes(node_id, id, kind, name, qualname, path_id, owner_path_id, line, end_line, is_test, language, generated, details, node_hash) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                    rusqlite::params![
                        (pid * 10_000) + line_i64(i + 1), n.id, n.kind.as_str(), n.name, n.qualname,
                        pid, line_i64(n.line), line_i64(n.end_line), i64::from(n.is_test),
                        n.language.as_str(), i64::from(n.generated), details, nh,
                    ],
                )
                .unwrap();
                node_paths.insert(
                    Cow::Owned(n.id.clone()),
                    Some(CachedNodePath::from_shared(&n.id, Arc::from(path.as_str()))),
                );
            }
            for sec in &typed.facts.docs {
                conn.execute(
                    "INSERT OR IGNORE INTO doc_sections(doc_id, path, section_title, doc_type, content, invariants, referenced_symbols, mtime, size, is_invariant) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    rusqlite::params![
                        sec.doc_id.as_str(), sec.path, sec.section_title, sec.doc_type, sec.content,
                        serde_json::to_string(&sec.invariants).unwrap(),
                        serde_json::to_string(&sec.referenced_symbols).unwrap(),
                        sec.mtime, sec.size, i64::from(sec.is_invariant),
                    ],
                )
                .unwrap();
            }
        }
        persist_graph(
            conn,
            &mut path_cache,
            &mut node_paths,
            PersistGraphParams {
                graph,
                facts: catalog,
                dependency_owners: None,
                materialize_edges: true,
            },
            None,
        )
        .unwrap();
        sql
    }

    fn path_map_sql(sql: &OwnedSqliteLattice) -> HashMap<i64, String> {
        let mut stmt = sql
            .0
            .prepare("SELECT path_id, path FROM path_dictionary")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    #[test]
    fn in_memory_and_sqlite_lattice_parity_matrix() {
        let mut catalog = BTreeMap::new();
        let src_a = "use std::io::*;\nuse std::fmt;\npub struct S;\nimpl S { pub fn m(&self) {} }\n\
                     pub fn helper(x: i32) -> i32 { x + 1 }\n\
                     pub fn caller(xs: &[i32]) -> i32 { let mut s = 0; for &x in xs { s += helper(x); } s += helper(1); crate::missing_mod::missing_fn(); s }\n";
        let src_b = "from a import helper\n";
        let src_py = "import b\nfrom typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    import a\ndef f():\n    import b\n";
        for (path, lang, src) in [
            ("src/lib.rs", LanguageId::Rust, src_a),
            ("a.py", LanguageId::Python, src_py),
            ("b.py", LanguageId::Python, src_b),
        ] {
            let extracted = crate::ast::extract(path, lang.as_str(), src).unwrap();
            catalog.insert(path.to_owned(), TypedFacts::from_public(extracted));
        }
        catalog.insert("docs/planned.md".to_owned(), TypedFacts::default());
        catalog.insert("docs/done.md".to_owned(), TypedFacts::default());
        // Inject an invariant node + Governs edge directly into the shared fixture inputs.
        let helper_id = catalog["src/lib.rs"]
            .facts
            .nodes
            .iter()
            .find(|n| n.name == "helper")
            .unwrap()
            .id
            .clone();
        let inv_id = "inv:src/lib.rs:INV-1";
        catalog
            .get_mut("src/lib.rs")
            .unwrap()
            .facts
            .nodes
            .push(Node {
                id: inv_id.into(),
                kind: NodeKind::Invariant,
                name: "INV-1".into(),
                qualname: "INV-1".into(),
                path: "src/lib.rs".into(),
                language: LanguageId::Markdown,
                line: 1,
                end_line: 1,
                is_test: false,
                generated: false,
                details: serde_json::json!({}),
                native_semantic: None,
            });
        // Add doc_sections matching docs/planned.md and docs/done.md doc node ids.
        for (path, status) in [
            ("docs/planned.md", "planned"),
            ("docs/done.md", "completed"),
        ] {
            let tf = catalog.get_mut(path).unwrap();
            let did = format!("doc:{path}:{status}");
            tf.facts.nodes.push(Node {
                id: did.clone(),
                kind: NodeKind::Document,
                name: status.into(),
                qualname: status.into(),
                path: path.into(),
                language: LanguageId::Markdown,
                line: 1,
                end_line: 2,
                is_test: false,
                generated: false,
                details: serde_json::json!({"status": status}),
                native_semantic: None,
            });
            tf.facts.docs.push(crate::models::DocSection {
                doc_id: acdd_core::contracts::ids::DocId::new(&did).unwrap(),
                path: path.into(),
                section_title: status.into(),
                doc_type: "spec".into(),
                content: String::new(),
                invariants: Vec::new(),
                referenced_symbols: vec!["helper".into()],
                mtime: 0.0,
                size: 0,
                is_invariant: false,
            });
        }

        let registry = DependencyRegistry::bundled_framework_rules();
        let mut graph = link_compact_with_typed_registry(&catalog, None, None, registry);
        graph.edges.push(CompactEdge {
            src: Arc::from(inv_id),
            dst: Arc::from(helper_id.as_str()),
            kind: EdgeKind::Governs,
            path: Arc::from("src/lib.rs"),
            line: 1,
            evidence: crate::models::compact_graph::CompactTag::from("explicit"),
            confidence: EdgeConfidence::Exact,
            in_loop: false,
        });
        let b_mod_id = catalog["b.py"].facts.nodes[0].id.clone();
        for sym in ["target::*", "std::fmt"] {
            graph.edges.push(CompactEdge {
                src: Arc::from(helper_id.as_str()),
                dst: Arc::from(b_mod_id.as_str()),
                kind: EdgeKind::Imports,
                path: Arc::from("src/lib.rs"),
                line: 1,
                evidence: crate::models::compact_graph::CompactTag::from(sym),
                confidence: EdgeConfidence::Exact,
                in_loop: false,
            });
        }

        let files = vec![
            ("src/lib.rs".to_owned(), "rust".to_owned(), false),
            ("a.py".to_owned(), "python".to_owned(), false),
            ("b.py".to_owned(), "python".to_owned(), false),
            ("docs/planned.md".to_owned(), "markdown".to_owned(), true),
            ("docs/done.md".to_owned(), "markdown".to_owned(), true),
        ];
        let mem = InMemoryLattice::from_catalog(&files, &catalog, &graph)
            .unwrap()
            .with_metadata(MetadataKey::OutputRoot, "gen-parity");
        let sql = seed_sqlite_independent(&files, &catalog, &graph, "gen-parity");

        // Compare full sorted rows across both backends.
        let (mut mf, mut sf) = (
            mem.lint_indexed_files().unwrap(),
            sql.lint_indexed_files().unwrap(),
        );
        mf.sort();
        sf.sort();
        assert_eq!(mf, sf);

        let (mut ml, mut sl) = (
            mem.load_liveness_edges().unwrap(),
            sql.load_liveness_edges().unwrap(),
        );
        ml.sort();
        sl.sort();
        assert_eq!(ml, sl);
        assert!(
            ml.iter().any(|e| e.4 >= 2),
            "fixture must include duplicate edge occurrence_count >= 2"
        );

        let (mut mc, mut sc) = (
            mem.cycle_edges("('imports')", 1000).unwrap(),
            sql.cycle_edges("('imports')", 1000).unwrap(),
        );
        mc.sort();
        sc.sort();
        assert_eq!(mc, sc);
        assert_eq!(
            mem.runtime_import_edges(1000).unwrap(),
            sql.runtime_import_edges(1000).unwrap()
        );

        let (mut mr, mut sr) = (
            mem.coverage_rows(true, true).unwrap(),
            sql.coverage_rows(true, true).unwrap(),
        );
        mr.sort();
        sr.sort();
        assert_eq!(mr, sr);

        let (mut md, mut sd) = (
            mem.unresolved_relative_deps("", &["crate::*", "super::*"])
                .unwrap(),
            sql.unresolved_relative_deps("", &["crate::*", "super::*"])
                .unwrap(),
        );
        md.sort();
        sd.sort();
        assert_eq!(md, sd);

        let (mp, sp) = (
            mem.planned_doc_sections().unwrap(),
            sql.planned_doc_sections().unwrap(),
        );
        assert_eq!(mp.len(), 1, "expected only planned doc section");
        assert_eq!(mp, sp);

        let (mg, sg) = (
            mem.lint_governed_invariant_edges().unwrap(),
            sql.lint_governed_invariant_edges().unwrap(),
        );
        assert_eq!(mg.len(), 1, "expected invariant Governs edge");
        assert_eq!(mg, sg);

        // Normalize path_id -> path string for full row equality on shadowed_stdlib_paths & standard_mapper_candidates.
        let mem_pm: HashMap<i64, String> = mem
            .path_ids
            .iter()
            .map(|(p, &id)| (id, p.clone()))
            .collect();
        let sql_pm = path_map_sql(&sql);
        let mut ms: Vec<_> = mem
            .shadowed_stdlib_paths()
            .unwrap()
            .into_iter()
            .map(|(id, s, l)| (mem_pm[&id].clone(), s, l))
            .collect();
        let mut ss: Vec<_> = sql
            .shadowed_stdlib_paths()
            .unwrap()
            .into_iter()
            .map(|(id, s, l)| (sql_pm[&id].clone(), s, l))
            .collect();
        ms.sort();
        ss.sort();
        assert_eq!(ms, ss);
        assert!(
            ms.iter().any(|(p, s, _)| p == "src/lib.rs" && s.is_none()),
            "glob import row missing"
        );
        assert!(
            ms.iter()
                .any(|(p, s, _)| p == "src/lib.rs" && s.as_deref() == Some("std::fmt")),
            "impl-file import row missing"
        );

        let mut mm: Vec<_> = mem
            .standard_mapper_candidates()
            .unwrap()
            .into_iter()
            .map(|r| {
                (
                    r.id,
                    mem_pm[&r.owner_path_id].clone(),
                    r.impl_trait_segments,
                    r.coverage_status,
                    r.expression,
                    r.evidence,
                    r.reason.id(),
                    r.language,
                    r.name,
                )
            })
            .collect();
        let mut sm: Vec<_> = sql
            .standard_mapper_candidates()
            .unwrap()
            .into_iter()
            .map(|r| {
                (
                    r.id,
                    sql_pm[&r.owner_path_id].clone(),
                    r.impl_trait_segments,
                    r.coverage_status,
                    r.expression,
                    r.evidence,
                    r.reason.id(),
                    r.language,
                    r.name,
                )
            })
            .collect();
        mm.sort();
        sm.sort();
        assert_eq!(mm, sm);

        let dup_key = |r: crate::store::lattice::view::RawDuplicateCandidate| {
            (
                (r.id, r.name, r.qualname, r.kind, r.line, r.end_line, r.path),
                (
                    r.signature,
                    r.inbound_callers,
                    r.impl_trait,
                    r.is_public,
                    r.restricted_visibility,
                    r.is_async,
                ),
            )
        };
        let mut mdup: Vec<_> = mem
            .duplicate_candidates(false)
            .unwrap()
            .into_iter()
            .map(dup_key)
            .collect();
        let mut sdup: Vec<_> = sql
            .duplicate_candidates(false)
            .unwrap()
            .into_iter()
            .map(dup_key)
            .collect();
        mdup.sort();
        sdup.sort();
        assert_eq!(mdup, sdup);

        assert_eq!(
            mem.lint_unresolved_symbol_hashes(&[]).unwrap(),
            sql.lint_unresolved_symbol_hashes(&[]).unwrap()
        );
        assert_eq!(
            mem.file_domain_paths("").unwrap(),
            sql.file_domain_paths("").unwrap()
        );
        assert_eq!(
            mem.indexed_duplicate_files("", true).unwrap(),
            sql.indexed_duplicate_files("", true).unwrap()
        );
        assert_eq!(
            mem.prod_max_end_by_path(&[""]).unwrap(),
            sql.prod_max_end_by_path(&[""]).unwrap()
        );
        assert_eq!(
            mem.verified_covered_hashes().unwrap(),
            sql.verified_covered_hashes().unwrap()
        );
        assert_eq!(mem.lint_db_path(), None);

        // resolve_scope + node_hashes_in_scope parity
        assert!(mem
            .resolve_scope("missing.rs")
            .unwrap_err()
            .to_string()
            .contains("PATH_NOT_INDEXED"));
        assert_eq!(
            mem.resolve_scope("file://src/lib.rs/").unwrap(),
            sql.resolve_scope("file://src/lib.rs/").unwrap()
        );
        for scope in ["", "src", "src/", "src/lib.rs", "missing"] {
            assert_eq!(
                mem.node_hashes_in_scope(scope, 1000).unwrap(),
                sql.node_hashes_in_scope(scope, 1000).unwrap(),
                "scope={scope:?}"
            );
        }
        assert!(mem.node_hashes_in_scope("src", 1).is_err());
        assert!(sql.node_hashes_in_scope("src", 1).is_err());
    }
}
