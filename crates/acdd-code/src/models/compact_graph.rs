use super::tags::{CoverageStatus, EdgeConfidence, EdgeKind, LanguageId, NodeKind, ReferenceKind};
use super::types::{
    Coverage as PublicCoverage, Edge as PublicEdge, Graph as PublicGraph, Reference,
};
use crate::semantic::types::primitives::SourcePosition;
use acdd_core::contracts::facts::UnresolvedReason;
use rayon::prelude::*;
use serde::{Serialize, Serializer};
use std::borrow::Cow;
use std::cmp::Ordering;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub enum CompactTag {
    Static(&'static str),
    Owned(Box<str>),
}

impl CompactTag {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Static(value) => value,
            Self::Owned(value) => value,
        }
    }

    pub fn known(value: &str) -> Option<&'static str> {
        use std::str::FromStr;
        EdgeKind::from_str(value)
            .ok()
            .map(|v| v.as_str())
            .or_else(|| EdgeConfidence::from_str(value).ok().map(|v| v.as_str()))
            .or_else(|| CoverageStatus::from_str(value).ok().map(|v| v.as_str()))
            .or_else(|| NodeKind::from_str(value).ok().map(|v| v.as_str()))
            .or_else(|| ReferenceKind::from_str(value).ok().map(|v| v.as_str()))
            .or_else(|| LanguageId::from_str(value).ok().map(|v| v.as_str()))
    }

    pub fn into_string(self) -> String {
        match self {
            Self::Static(value) => value.to_owned(),
            Self::Owned(value) => value.into_string(),
        }
    }
}

impl From<CompactTag> for String {
    fn from(tag: CompactTag) -> Self {
        tag.into_string()
    }
}

impl AsRef<str> for CompactTag {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl std::borrow::Borrow<str> for CompactTag {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl std::hash::Hash for CompactTag {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl From<&str> for CompactTag {
    fn from(value: &str) -> Self {
        Self::known(value).map_or_else(|| Self::Owned(value.into()), Self::Static)
    }
}

impl From<String> for CompactTag {
    fn from(value: String) -> Self {
        Self::known(&value).map_or_else(|| Self::Owned(value.into_boxed_str()), Self::Static)
    }
}

macro_rules! compact_tag_from_wire {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl From<$ty> for CompactTag {
                fn from(value: $ty) -> Self {
                    Self::Static(value.as_str())
                }
            }
        )+
    };
}

compact_tag_from_wire!(
    EdgeKind,
    EdgeConfidence,
    CoverageStatus,
    NodeKind,
    ReferenceKind,
    LanguageId,
);

impl Serialize for CompactTag {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl PartialEq for CompactTag {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for CompactTag {}

impl PartialOrd for CompactTag {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for CompactTag {
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl PartialEq<&str> for CompactTag {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

/// Returns the pooled `Arc<str>` equal to `value`, inserting it on first sight.
pub(crate) fn shared_from_pool<S: SharedStr>(
    pool: &mut hashbrown::HashSet<Arc<str>>,
    value: S,
) -> Arc<str> {
    if let Some(shared) = pool.get(value.as_str()) {
        return Arc::clone(shared);
    }
    let shared = value.into_arc();
    pool.insert(Arc::clone(&shared));
    shared
}

pub(crate) trait SharedStr {
    fn as_str(&self) -> &str;
    fn into_arc(self) -> Arc<str>;
}

impl SharedStr for &str {
    fn as_str(&self) -> &str {
        self
    }

    fn into_arc(self) -> Arc<str> {
        Arc::from(self)
    }
}

impl SharedStr for String {
    fn as_str(&self) -> &str {
        self
    }

    fn into_arc(self) -> Arc<str> {
        Arc::from(self.as_str())
    }
}

impl SharedStr for &String {
    fn as_str(&self) -> &str {
        self
    }

    fn into_arc(self) -> Arc<str> {
        Arc::from(self.as_str())
    }
}

impl SharedStr for Arc<str> {
    fn as_str(&self) -> &str {
        self
    }

    fn into_arc(self) -> Arc<str> {
        self
    }
}

impl SharedStr for &Arc<str> {
    fn as_str(&self) -> &str {
        self
    }

    fn into_arc(self) -> Arc<str> {
        Arc::clone(self)
    }
}

impl SharedStr for Cow<'_, str> {
    fn as_str(&self) -> &str {
        self.as_ref()
    }

    fn into_arc(self) -> Arc<str> {
        Arc::from(self.as_ref())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CompactEdge {
    pub src: Arc<str>,
    pub dst: Arc<str>,
    pub kind: EdgeKind,
    pub path: Arc<str>,
    pub line: usize,
    pub evidence: CompactTag,
    pub confidence: EdgeConfidence,
    pub in_loop: bool,
}

/// Borrowed handle to the edge just appended by [`CompactGraph::push_edge`].
pub(crate) struct EdgeHandle<'g>(&'g mut CompactEdge);

impl EdgeHandle<'_> {
    pub(crate) fn confidence(self, confidence: EdgeConfidence) {
        self.0.confidence = confidence;
    }
}

impl TryFrom<&PublicEdge> for CompactEdge {
    type Error = InvalidEdgeTag;

    fn try_from(edge: &PublicEdge) -> Result<Self, Self::Error> {
        let path = Arc::from(edge.path.as_str());
        Self::with_path(edge, &path)
    }
}

/// An edge has an unrecognized kind or confidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidEdgeTag;

impl CompactEdge {
    fn with_path(edge: &PublicEdge, path: &Arc<str>) -> Result<Self, InvalidEdgeTag> {
        Ok(Self {
            src: Arc::from(edge.src.as_str()),
            dst: Arc::from(edge.dst.as_str()),
            kind: EdgeKind::parse(&edge.kind).ok_or(InvalidEdgeTag)?,
            path: Arc::clone(path),
            line: edge.line,
            evidence: edge.evidence.as_str().into(),
            confidence: EdgeConfidence::parse(&edge.confidence).ok_or(InvalidEdgeTag)?,
            in_loop: edge.in_loop,
        })
    }
}

impl From<CompactEdge> for PublicEdge {
    fn from(edge: CompactEdge) -> Self {
        Self {
            src: edge.src.as_ref().to_owned(),
            dst: edge.dst.as_ref().to_owned(),
            kind: edge.kind.as_str().to_owned(),
            path: edge.path.as_ref().to_owned(),
            line: edge.line,
            evidence: edge.evidence.into_string(),
            confidence: edge.confidence.as_str().to_owned(),
            in_loop: edge.in_loop,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CompactCoverage {
    pub path: Arc<str>,
    pub line: usize,
    pub span: usize,
    pub expression: String,
    pub status: CompactTag,
    pub reason: UnresolvedReason,
    pub evidence: Arc<str>,
    pub in_loop: bool,
}

impl From<CompactCoverage> for PublicCoverage {
    fn from(coverage: CompactCoverage) -> Self {
        Self {
            path: coverage.path.as_ref().to_owned(),
            line: coverage.line,
            span: coverage.span,
            expression: coverage.expression,
            status: coverage.status.into_string(),
            evidence: coverage.evidence.as_ref().to_owned(),
            in_loop: coverage.in_loop,
        }
    }
}

/// Sub-stage execution timings (in milliseconds) captured during cross-file linking.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LinkerTimings {
    pub interner_ms: f64,
    pub namespace_ms: f64,
    pub inheritance_ms: f64,
    pub semantic_context_ms: f64,
    pub value_flow_ms: f64,
    pub resolve_ms: f64,
    pub framework_ms: f64,
    pub merge_ms: f64,
}

#[derive(Debug, Clone, Default)]
pub struct CompactGraph {
    pub edges: Vec<CompactEdge>,
    pub coverage: Vec<CompactCoverage>,
    pub path_arc: Option<Arc<str>>,
    pub path_pool: hashbrown::HashSet<Arc<str>>,
    pub node_id_pool: hashbrown::HashSet<Arc<str>>,
    pub evidence_pool: hashbrown::HashSet<Arc<str>>,
}
pub(crate) fn compare_edges(a: &CompactEdge, b: &CompactEdge) -> std::cmp::Ordering {
    (&a.path, a.line, &a.src, &a.dst, a.kind.as_str()).cmp(&(
        &b.path,
        b.line,
        &b.src,
        &b.dst,
        b.kind.as_str(),
    ))
}

pub(crate) fn compare_coverage(a: &CompactCoverage, b: &CompactCoverage) -> std::cmp::Ordering {
    (
        &a.path,
        a.line,
        a.span,
        &a.expression,
        &a.status,
        &a.evidence,
        a.reason,
    )
        .cmp(&(
            &b.path,
            b.line,
            b.span,
            &b.expression,
            &b.status,
            &b.evidence,
            b.reason,
        ))
}

impl CompactGraph {
    /// Orders edges and coverage rows canonically.
    pub fn sort(&mut self) {
        self.edges.par_sort_by(compare_edges);
        self.coverage.par_sort_by(compare_coverage);
    }

    pub fn intern_arc(pool: &mut hashbrown::HashSet<Arc<str>>, value: Arc<str>) -> Arc<str> {
        if let Some(existing) = pool.get(value.as_ref()) {
            return Arc::clone(existing);
        }
        pool.insert(Arc::clone(&value));
        value
    }

    fn shared_path(&mut self, path: &str) -> Arc<str> {
        if let Some(shared) = self
            .path_arc
            .as_ref()
            .filter(|shared| shared.as_ref() == path)
        {
            return Arc::clone(shared);
        }
        shared_from_pool(&mut self.path_pool, path)
    }

    pub fn try_push_public_edge(&mut self, edge: &PublicEdge) -> Result<(), InvalidEdgeTag> {
        let kind = EdgeKind::parse(&edge.kind).ok_or(InvalidEdgeTag)?;
        let confidence = EdgeConfidence::parse(&edge.confidence).ok_or(InvalidEdgeTag)?;
        let path = self.shared_path(&edge.path);
        let src = shared_from_pool(&mut self.node_id_pool, edge.src.as_str());
        let dst = shared_from_pool(&mut self.node_id_pool, edge.dst.as_str());
        self.edges.push(CompactEdge {
            src,
            dst,
            kind,
            path,
            line: edge.line,
            evidence: edge.evidence.as_str().into(),
            confidence,
            in_loop: edge.in_loop,
        });
        Ok(())
    }

    /// Moves the rows of `other` in without re-interning their shared strings.
    pub fn append(&mut self, mut other: CompactGraph) {
        self.edges.append(&mut other.edges);
        self.coverage.append(&mut other.coverage);
    }

    pub fn merge(&mut self, other: CompactGraph) {
        self.edges.reserve(other.edges.len());
        for mut edge in other.edges {
            edge.src = Self::intern_arc(&mut self.node_id_pool, edge.src);
            edge.dst = Self::intern_arc(&mut self.node_id_pool, edge.dst);
            edge.path = Self::intern_arc(&mut self.path_pool, edge.path);
            self.edges.push(edge);
        }
        self.coverage.reserve(other.coverage.len());
        for mut coverage in other.coverage {
            coverage.path = Self::intern_arc(&mut self.path_pool, coverage.path);
            coverage.evidence = Self::intern_arc(&mut self.evidence_pool, coverage.evidence);
            self.coverage.push(coverage);
        }
    }

    pub fn clear_pools(&mut self) {
        self.path_arc = None;
        self.path_pool = hashbrown::HashSet::new();
        self.node_id_pool = hashbrown::HashSet::new();
        self.evidence_pool = hashbrown::HashSet::new();
    }

    /// Appends an exact edge; the returned handle lowers its confidence when the proof is weaker.
    pub(crate) fn push_edge<S, D, E, K>(
        &mut self,
        path: &str,
        src: S,
        dst: D,
        kind: K,
        line: usize,
        evidence: E,
    ) -> Option<EdgeHandle<'_>>
    where
        S: SharedStr,
        D: SharedStr,
        E: Into<CompactTag>,
        K: Into<Option<EdgeKind>>,
    {
        let kind = kind.into()?;
        let path = self.shared_path(path);
        let src = shared_from_pool(&mut self.node_id_pool, src);
        let dst = shared_from_pool(&mut self.node_id_pool, dst);
        self.edges.push(CompactEdge {
            src,
            dst,
            kind,
            path,
            line,
            evidence: evidence.into(),
            confidence: EdgeConfidence::Exact,
            in_loop: false,
        });
        self.edges.last_mut().map(EdgeHandle)
    }

    pub(crate) fn push_coverage<P, S, E>(
        &mut self,
        path: &str,
        at: SourcePosition,
        expression: P,
        status: S,
        evidence: E,
    ) where
        P: Into<String>,
        S: Into<CompactTag>,
        E: SharedStr,
    {
        self.push_coverage_reason(
            path,
            at,
            expression,
            status,
            UnresolvedReason::Unclassified,
            evidence,
        );
    }

    /// Pushes a coverage row whose `evidence` is the compact subject of `reason`.
    ///
    /// Only unresolved and external outcomes carry a reason; an unresolved row always has a typed one.
    pub(crate) fn push_coverage_reason<P, S, E>(
        &mut self,
        path: &str,
        at: SourcePosition,
        expression: P,
        status: S,
        reason: UnresolvedReason,
        evidence: E,
    ) where
        P: Into<String>,
        S: Into<CompactTag>,
        E: SharedStr,
    {
        let status = status.into();
        debug_assert!(
            !CoverageStatus::carries_reason(status.as_str())
                || reason != UnresolvedReason::Unclassified,
            "unresolved/external coverage at {path}:{} needs a typed UnresolvedReason",
            at.line
        );
        let reason = if CoverageStatus::carries_reason(status.as_str()) {
            reason
        } else {
            UnresolvedReason::Unclassified
        };
        let path = self.shared_path(path);
        let evidence = shared_from_pool(&mut self.evidence_pool, evidence);
        self.coverage.push(CompactCoverage {
            path,
            line: at.line,
            span: at.column,
            expression: expression.into(),
            status,
            reason,
            evidence,
            in_loop: false,
        });
    }

    pub(crate) fn reference_edge<D: SharedStr, K: Into<Option<EdgeKind>>>(
        &mut self,
        path: &str,
        reference: &Reference,
        target: D,
        kind: K,
        confidence: EdgeConfidence,
    ) {
        if let Some(edge) = self.push_edge(
            path,
            reference.source.as_str(),
            target,
            kind,
            reference.line,
            reference.expression.as_str(),
        ) {
            edge.0.in_loop = reference.in_loop;
            edge.confidence(confidence);
        }
    }

    /// Records `reference` coverage classified by `reason`, with only its compact `subject` as evidence.
    pub fn reference_coverage_reason<S: Into<CompactTag>>(
        &mut self,
        path: &str,
        reference: &Reference,
        status: S,
        reason: UnresolvedReason,
        subject: Cow<'static, str>,
    ) {
        self.push_coverage_reason(
            path,
            reference.position(),
            reference.expression.clone(),
            status,
            reason,
            subject,
        );
    }

    pub fn reference_coverage<S: Into<CompactTag>>(
        &mut self,
        path: &str,
        reference: &Reference,
        status: S,
        evidence: Cow<'static, str>,
    ) {
        self.push_coverage(
            path,
            reference.position(),
            reference.expression.clone(),
            status,
            evidence,
        );
    }
}

impl From<CompactGraph> for PublicGraph {
    fn from(graph: CompactGraph) -> Self {
        Self {
            edges: graph.edges.into_iter().map(Into::into).collect(),
            coverage: graph.coverage.into_iter().map(Into::into).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_edge_rejects_unknown_tags() {
        let edge = PublicEdge {
            src: "source".into(),
            dst: "target".into(),
            kind: "calls".into(),
            path: "a.rs".into(),
            line: 1,
            evidence: "call".into(),
            confidence: "exact".into(),
            in_loop: false,
        };
        let compact = CompactEdge::try_from(&edge).unwrap();
        assert_eq!(compact.kind, EdgeKind::Calls);
        assert_eq!(compact.confidence, EdgeConfidence::Exact);
        for custom in [
            PublicEdge {
                kind: "custom-kind-雪".into(),
                ..edge.clone()
            },
            PublicEdge {
                confidence: "confidence-🧭".into(),
                ..edge.clone()
            },
        ] {
            assert!(CompactEdge::try_from(&custom).is_err());
            let mut graph = CompactGraph::default();
            assert!(graph.try_push_public_edge(&custom).is_err());
            assert!(graph.edges.is_empty());
        }
    }

    #[test]
    fn push_edge_and_push_coverage_preserve_wire_parity() {
        let at = SourcePosition { line: 1, column: 0 };
        let mut typed_graph = CompactGraph::default();
        typed_graph.push_edge("a.rs", "a", "b", EdgeKind::Calls, 1, "call");
        typed_graph.push_coverage("a.rs", at, "b", CoverageStatus::Resolved, "call");
        let mut wire_graph = CompactGraph::default();
        wire_graph
            .try_push_public_edge(&PublicEdge {
                src: "a".into(),
                dst: "b".into(),
                kind: "calls".into(),
                path: "a.rs".into(),
                line: 1,
                evidence: "call".into(),
                confidence: "exact".into(),
                in_loop: false,
            })
            .unwrap();
        wire_graph.push_coverage("a.rs", at, "b", "resolved", "call");
        assert_eq!(typed_graph.edges.len(), 1);
        assert_eq!(typed_graph.edges[0].dst.as_ref(), "b");
        assert_eq!(
            serde_json::to_value(&typed_graph.edges).unwrap(),
            serde_json::to_value(&wire_graph.edges).unwrap()
        );
        assert_eq!(
            serde_json::to_value(&typed_graph.coverage).unwrap(),
            serde_json::to_value(&wire_graph.coverage).unwrap()
        );
    }
}
