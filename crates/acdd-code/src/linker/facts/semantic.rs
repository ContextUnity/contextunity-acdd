use crate::languages::{
    dependency_registry::DependencyRegistry,
    semantic::{self, SemanticFact, SemanticRelation},
    types::{workspace_path, LanguageFamily},
};
use crate::models::interner::{LinkerInterner, PathId, SymbolId};
use crate::models::{compact_graph::CompactGraph as Graph, Node};
use crate::semantic::types::primitives::SourcePosition;
use acdd_core::contracts::facts::UnresolvedReason;
use hashbrown::HashMap;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct PreparedSemanticFacts<'a> {
    pub(crate) interner: &'a LinkerInterner<'a>,
    pub(crate) facts: BTreeMap<PathId, Vec<std::borrow::Cow<'a, SemanticFact>>>,
    pub(crate) errors: BTreeMap<PathId, Vec<(usize, String, String)>>,
}

/// Canonical declarative framework rule action model.
#[derive(Clone, Copy, Debug)]
pub(crate) enum DeclarativeRulePrimitive {
    /// Emits a route or endpoint match edge and coverage entry (`EmitRoute`).
    EmitRoute {
        kind: crate::models::tags::EdgeKind,
        resolved_prefix: &'static str,
        ambiguous_prefix: &'static str,
    },
    /// Emits a declarative semantic occurrence edge (`EmitEdge`).
    EmitEdge { evidence: &'static str },
}

type OccurrenceKey = (SymbolId, usize, usize, SemanticRelation);
pub(in crate::linker) type OccurrenceValue = (SymbolId, BTreeSet<SymbolId>, bool, bool);

#[derive(Default)]
pub(in crate::linker) struct OccurrenceTable {
    entries: BTreeMap<OccurrenceKey, OccurrenceValue>,
}

impl OccurrenceTable {
    pub(in crate::linker) fn entry(
        &mut self,
        owner: SymbolId,
        line: usize,
        column: usize,
        relation: SemanticRelation,
        expression: &str,
        interner: &LinkerInterner<'_>,
    ) -> &mut OccurrenceValue {
        let expression = interner
            .lookup_symbol(expression)
            .expect("semantic occurrence expression");
        self.entries
            .entry((owner, line, column, relation))
            .or_insert_with(|| (expression, BTreeSet::new(), false, false))
    }

    pub(in crate::linker) fn emit_all(
        self,
        graph: &mut Graph,
        path: &str,
        primitive: DeclarativeRulePrimitive,
        interner: &LinkerInterner<'_>,
    ) {
        let DeclarativeRulePrimitive::EmitEdge { evidence } = primitive else {
            return;
        };
        for ((owner, line, column, relation), (expression, targets, ambiguous, unresolved)) in
            self.entries
        {
            let expression = interner.resolve_symbol(expression).to_owned();
            // The rule's manifest-declared evidence label is the subject of every outcome.
            let (status, reason) = if ambiguous || targets.len() > 1 {
                ("ambiguous", UnresolvedReason::Unclassified)
            } else if unresolved || targets.is_empty() {
                ("unresolved", UnresolvedReason::NoLexicalCandidate)
            } else {
                ("resolved", UnresolvedReason::Unclassified)
            };
            if status == "resolved" {
                graph.push_edge(
                    path,
                    interner.resolve_symbol(owner),
                    interner.resolve_symbol(targets.into_iter().next().expect("resolved target")),
                    crate::models::tags::EdgeKind::parse(relation.as_str()),
                    line,
                    expression.as_str(),
                );
            }
            let at = SourcePosition { line, column };
            graph.push_coverage_reason(path, at, expression, status, reason, evidence);
        }
    }
}

pub(in crate::linker) struct CompositionInput<'a, 'lookup> {
    pub(in crate::linker) nodes: &'lookup [&'a Node],
    pub(in crate::linker) by_id: &'lookup HashMap<SymbolId, &'a Node>,
    pub(in crate::linker) semantic: &'lookup PreparedSemanticFacts<'a>,
}

fn extend_semantic_state<'a>(
    state: &'a crate::semantic::typed_facts::SemanticState,
    line: usize,
    qualname: &str,
    facts: &mut Vec<std::borrow::Cow<'a, SemanticFact>>,
    errors: &mut Vec<(usize, String, String)>,
) {
    match state {
        crate::semantic::typed_facts::SemanticState::Valid { facts: values, .. } => {
            facts.extend(values.iter().map(std::borrow::Cow::Borrowed));
        }
        crate::semantic::typed_facts::SemanticState::Invalid { error, .. } => {
            errors.push((line, qualname.to_owned(), error.clone()));
        }
    }
}

type FileSemanticFacts<'a> = (
    Vec<std::borrow::Cow<'a, SemanticFact>>,
    Vec<(usize, String, String)>,
);

pub(crate) fn collect_file_semantic_facts<'a>(
    source: &'a crate::models::Facts,
) -> FileSemanticFacts<'a> {
    let mut facts = Vec::new();
    let mut errors = Vec::new();
    if source.semantic.is_complete() {
        for (_, entry) in source.semantic.entries() {
            extend_semantic_state(
                &entry.state,
                entry.line,
                &entry.qualname,
                &mut facts,
                &mut errors,
            );
        }
        return (facts, errors);
    }
    for (index, node) in source.nodes.iter().enumerate() {
        if let Some(state) = source.semantic.state(index) {
            extend_semantic_state(state, node.line, &node.qualname, &mut facts, &mut errors);
            continue;
        }
        match semantic::decode(node) {
            Ok(values) => facts.extend(values.into_iter().map(std::borrow::Cow::Owned)),
            Err(error) => errors.push((node.line, node.qualname.clone(), error.to_string())),
        }
    }
    (facts, errors)
}

impl<'a> PreparedSemanticFacts<'a> {
    pub(in crate::linker) fn build(
        all: &'a (dyn crate::FactsLookup + Sync),
        interner: &'a LinkerInterner<'a>,
    ) -> Self {
        let entries: Vec<_> = all.iter_facts().collect();
        let files: Vec<_> = entries
            .par_iter()
            .filter_map(|&(path, source)| {
                let (facts, errors) = collect_file_semantic_facts(source);
                (!facts.is_empty() || !errors.is_empty()).then(|| {
                    (
                        interner.lookup_path(path).expect("catalog path"),
                        facts,
                        errors,
                    )
                })
            })
            .collect();
        let mut prepared = Self {
            interner,
            facts: BTreeMap::new(),
            errors: BTreeMap::new(),
        };
        for (path, facts, errors) in files {
            if !facts.is_empty() {
                prepared.facts.insert(path, facts);
            }
            if !errors.is_empty() {
                prepared.errors.insert(path, errors);
            }
        }
        prepared
    }
}

pub(in crate::linker) const ENDPOINT_ROUTE_PRIMITIVE: DeclarativeRulePrimitive =
    DeclarativeRulePrimitive::EmitRoute {
        kind: crate::models::tags::EdgeKind::CallsEndpoint,
        resolved_prefix: "endpoint route",
        ambiguous_prefix: "ambiguous endpoint route",
    };

pub(in crate::linker) const NAMED_ROUTE_PRIMITIVE: DeclarativeRulePrimitive =
    DeclarativeRulePrimitive::EmitRoute {
        kind: crate::models::tags::EdgeKind::ReferencesRoute,
        resolved_prefix: "unique route name",
        ambiguous_prefix: "ambiguous route name",
    };

/// Source location of a route reference whose match is being emitted.
pub(in crate::linker) struct RouteSite<'s> {
    pub(in crate::linker) path: &'s str,
    pub(in crate::linker) src: &'s str,
    pub(in crate::linker) at: SourcePosition,
    pub(in crate::linker) expression: &'s str,
}

pub(in crate::linker) fn emit_route_match<E>(
    graph: &mut Graph,
    site: RouteSite<'_>,
    primitive: DeclarativeRulePrimitive,
    matched: Result<Option<&Node>, E>,
    resolved_value: Option<&str>,
    error_value: &str,
) {
    let RouteSite {
        path,
        src,
        at,
        expression,
    } = site;
    let line = at.line;
    let DeclarativeRulePrimitive::EmitRoute {
        kind,
        resolved_prefix,
        ambiguous_prefix,
    } = primitive
    else {
        return;
    };
    let (status, evidence) = match matched {
        Ok(Some(route)) => {
            graph.push_edge(path, src, route.id.clone(), kind, line, expression);
            (
                "resolved",
                format!(
                    "{resolved_prefix}: {}",
                    resolved_value.unwrap_or(&route.name)
                ),
            )
        }
        Ok(None) => {
            graph.push_coverage_reason(
                path,
                at,
                expression,
                "unresolved",
                UnresolvedReason::NoLexicalCandidate,
                error_value,
            );
            return;
        }
        Err(_) => ("ambiguous", format!("{ambiguous_prefix}: {error_value}")),
    };
    graph.push_coverage(path, at, expression, status, evidence);
}

pub(in crate::linker) fn project_scope(
    path: &str,
    family: LanguageFamily,
    dependencies: &DependencyRegistry,
) -> String {
    dependencies
        .nearest_manifest_scope_for_path(family, path)
        .unwrap_or_else(|| workspace_path(path).0)
        .to_owned()
}
