use super::types::{CallableFingerprints, Diagnostic, DocSection, Edge, Node, Reference};
use crate::semantic::relations::{SemanticFact, SemanticTarget};
use crate::semantic::typed_facts::flow_store::FlowStore;
use crate::semantic::typed_facts::node_view::NodeView;
use crate::semantic::typed_facts::semantic_store::SemanticStore;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Per-file syntax activation signals observed during single-pass extraction.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileActivationSignals {
    /// Distinct manifest-declared syntax attributes or matched prefix hits observed in the file.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub syntax_attributes: BTreeSet<String>,
}

impl FileActivationSignals {
    /// Reports whether no syntax activation signals were observed for the file.
    pub fn is_empty(&self) -> bool {
        self.syntax_attributes.is_empty()
    }

    /// Records observed syntax attributes.
    pub fn record(&mut self, attributes: impl IntoIterator<Item = String>) {
        self.syntax_attributes.extend(attributes);
    }
}

#[derive(Serialize)]
#[serde(transparent)]
pub struct PublicNodesView<'node, 'flow>(Vec<NodeView<'node, 'flow>>);

impl<'node, 'flow> PublicNodesView<'node, 'flow> {
    pub fn new(facts: &'node Facts, flows: &'flow FlowStore) -> Self {
        Self(
            facts
                .nodes
                .iter()
                .enumerate()
                .map(|(index, node)| NodeView::new(node, flows, facts.semantic.state(index)))
                .collect(),
        )
    }
}

/// Single-pass literals and env-read sites for `syntax.special_case`.
#[derive(Debug, Clone, Default)]
pub struct SpecialCaseFacts {
    pub env_reads: Vec<(usize, String)>,
    pub decision_literals: Vec<(usize, String)>,
    pub string_literals: Vec<(usize, String)>,
    pub config_values: Vec<String>,
    pub incomplete: Option<String>,
}

impl SpecialCaseFacts {
    pub fn push_literal(
        &mut self,
        line: usize,
        val: String,
        is_decision: bool,
        is_config_val: bool,
    ) {
        if is_decision {
            self.decision_literals.push((line, val.clone()));
        }
        if is_config_val {
            self.config_values.push(val.clone());
        }
        self.string_literals.push((line, val));
    }

    pub fn push_env_read(&mut self, line: usize, name: String) {
        self.env_reads.push((line, name));
    }

    pub fn mark_incomplete(&mut self, reason: String) {
        self.incomplete = Some(reason);
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
/// Extracted per-file facts before cross-file linking and persistence.
pub struct Facts {
    #[serde(skip)]
    #[doc(hidden)]
    pub semantic: SemanticStore,
    #[serde(skip)]
    #[doc(hidden)]
    pub pending_flow_nodes: Vec<usize>,
    #[serde(skip)]
    #[doc(hidden)]
    pub special_case: SpecialCaseFacts,
    /// Declarations found in the file.
    pub nodes: Vec<Node>,
    /// Relationships resolved within the file.
    pub edges: Vec<Edge>,
    /// References requiring linker resolution.
    pub references: Vec<Reference>,
    /// Documentation sections extracted from the file.
    pub docs: Vec<DocSection>,
    /// Extraction diagnostics.
    pub errors: Vec<Diagnostic>,
    /// Per-file syntax activation signals observed during extraction.
    #[serde(default, skip_serializing_if = "FileActivationSignals::is_empty")]
    pub activation_signals: FileActivationSignals,
    /// Per-callable normalized AST statement fingerprints for structural clone detection.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub statement_fingerprints: Vec<CallableFingerprints>,
}

impl Serialize for Facts {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let field_count = 5
            + usize::from(!self.activation_signals.is_empty())
            + usize::from(!self.statement_fingerprints.is_empty());
        let mut state = serializer.serialize_struct("Facts", field_count)?;
        state.serialize_field("nodes", &PublicNodesView::new(self, &self.semantic.flows))?;
        state.serialize_field("edges", &self.edges)?;
        state.serialize_field("references", &self.references)?;
        state.serialize_field("docs", &self.docs)?;
        state.serialize_field("errors", &self.errors)?;
        if !self.activation_signals.is_empty() {
            state.serialize_field("activation_signals", &self.activation_signals)?;
        }
        if !self.statement_fingerprints.is_empty() {
            state.serialize_field("statement_fingerprints", &self.statement_fingerprints)?;
        }
        state.end()
    }
}

impl Facts {
    pub fn push_node(&mut self, node: Node) {
        self.nodes.push(node);
    }

    /// Defers the value-flow facts of the node that the next push appends.
    pub fn defer_next_node_flow(&mut self) {
        self.pending_flow_nodes.push(self.nodes.len());
    }

    /// Defers the value-flow facts of every node from `first` on.
    pub fn defer_flows_from(&mut self, first: usize) {
        self.pending_flow_nodes.extend(first..self.nodes.len());
    }

    /// Appends a node whose value-flow facts the deferred projection fills in later.
    pub fn push_deferred_node(&mut self, node: Node) {
        self.pending_flow_nodes.push(self.nodes.len());
        self.nodes.push(node);
    }

    pub fn push_edge(&mut self, edge: Edge) {
        self.edges.push(edge);
    }

    pub fn push_reference(&mut self, reference: Reference) {
        self.references.push(reference);
    }

    pub fn push_error(&mut self, error: Diagnostic) {
        self.errors.push(error);
    }

    /// Element-level access to the declaration, relationship, and reference rows at once; rows
    /// change in place but are never added or removed, which keeps deferred node indexes valid.
    pub fn rows_mut(&mut self) -> (&mut [Node], &mut [Edge], &mut [Reference]) {
        (&mut self.nodes, &mut self.edges, &mut self.references)
    }

    /// Marks every call reference at `position` in `source` to `callee` as statically resolved.
    pub fn mark_call_static(
        &mut self,
        source: &str,
        position: crate::semantic::types::primitives::SourcePosition,
        callee: &str,
    ) {
        for reference in &mut self.references {
            if reference.kind == "calls"
                && reference.source == source
                && reference.position() == position
                && reference.expression == callee
            {
                reference.mark_static();
            }
        }
    }

    pub fn take_pending_flows(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.pending_flow_nodes)
    }

    pub fn take_fingerprints(&mut self) -> Vec<CallableFingerprints> {
        std::mem::take(&mut self.statement_fingerprints)
    }

    pub fn set_fingerprints(&mut self, fingerprints: Vec<CallableFingerprints>) {
        self.statement_fingerprints = fingerprints;
    }

    /// Restores the skeleton hashes `local_facts` omits from the `(node_id, hashes)` pairs of the
    /// matching `statement_skeletons` row; `false` when the two rows do not describe the same
    /// statements.
    pub(crate) fn restore_skeleton_hashes(&mut self, skeletons: Vec<(String, Vec<u64>)>) -> bool {
        let mut skeletons = skeletons.into_iter();
        let restored = self
            .statement_fingerprints
            .iter_mut()
            .filter(|entry| !entry.statements.is_empty())
            .all(|entry| {
                let Some((node_id, hashes)) = skeletons.next() else {
                    return false;
                };
                if node_id != entry.node_id.as_str() || hashes.len() != entry.statements.len() {
                    return false;
                }
                for (statement, hash) in entry.statements.iter_mut().zip(hashes) {
                    statement.skeleton_hash = hash;
                }
                true
            });
        restored && skeletons.next().is_none()
    }

    pub fn push_fingerprints(&mut self, fingerprints: CallableFingerprints) {
        self.statement_fingerprints.push(fingerprints);
    }

    pub fn set_references(&mut self, references: Vec<Reference>) {
        self.references = references;
    }

    /// Stores a semantic fact and, when it attaches to a declaration, the reference that keys it.
    pub fn push_semantic_fact(&mut self, fact: SemanticFact) {
        if matches!(&fact.identity.target, SemanticTarget::ImportedSymbol { .. }) {
            return;
        }
        let key = fact.identity.dependency_key();
        let occurrence = fact.occurrence.clone();
        if self.semantic.push(&mut self.nodes, fact) {
            self.references.push(Reference {
                source: occurrence.owner_id.0,
                expression: key,
                kind: "semantic_key".into(),
                line: occurrence.line,
                column: occurrence.column,
                alias: None,
                module: None,
                dynamic: false,
                receiver_hint: None,
                in_loop: false,
            });
        }
    }

    /// Drops what the stage persists elsewhere: edges, semantic store, deferred flows, and
    /// unless kept the references, documentation, and navigation data of every node.
    pub fn strip_for_stage(&mut self, keep_references: bool, keep_navigation_data: bool) {
        self.edges = Vec::new();
        self.semantic = Default::default();
        self.pending_flow_nodes = Vec::new();
        if !keep_references {
            self.references = Vec::new();
        }
        if !keep_navigation_data {
            self.docs = Vec::new();
            for node in &mut self.nodes {
                node.strip_navigation_data();
            }
        }
    }

    pub fn nodes_mut(&mut self) -> &mut [Node] {
        &mut self.nodes
    }

    pub fn references_mut(&mut self) -> &mut [Reference] {
        &mut self.references
    }

    /// Rewrites reference sources and edge endpoints through an old-to-new node id map.
    pub fn remap_node_ids(&mut self, ids: &std::collections::HashMap<String, String>) {
        for reference in &mut self.references {
            if let Some(id) = ids.get(&reference.source) {
                reference.source.clone_from(id);
            }
        }
        for edge in &mut self.edges {
            edge.remap_endpoints(ids);
        }
    }

    pub fn retain_edges(&mut self, keep: impl FnMut(&Edge) -> bool) {
        self.edges.retain(keep);
    }

    pub fn retain_references(&mut self, keep: impl FnMut(&Reference) -> bool) {
        self.references.retain(keep);
    }

    /// Moves every fact of `other` onto the end of `self`: deferred node indexes follow `node_mapping`
    /// and the semantic store follows `node_mapping` and `ids`.
    pub fn append_remapped(
        &mut self,
        other: &mut Facts,
        node_mapping: &std::collections::HashMap<usize, usize>,
        ids: &std::collections::HashMap<String, String>,
    ) {
        self.pending_flow_nodes.extend(
            std::mem::take(&mut other.pending_flow_nodes)
                .into_iter()
                .map(|index| node_mapping[&index]),
        );
        self.semantic
            .append_remapped(&mut other.semantic, node_mapping, ids);
        self.nodes.append(&mut other.nodes);
        self.edges.append(&mut other.edges);
        self.references.append(&mut other.references);
        self.docs.append(&mut other.docs);
        self.errors.append(&mut other.errors);
    }

    /// Puts rows appended by deferred events back into source order; `base` holds the
    /// node, edge and reference counts before the first deferred event.
    #[cfg(feature = "lang-python")]
    pub fn restore_append_order(
        &mut self,
        base: (usize, usize, usize),
        nodes: Vec<(usize, usize)>,
        edges: Vec<(usize, usize)>,
        references: Vec<(usize, usize)>,
    ) {
        restore_append_order(&mut self.nodes, base.0, nodes);
        restore_append_order(&mut self.edges, base.1, edges);
        restore_append_order(&mut self.references, base.2, references);
    }

    pub fn swap_remove_node(&mut self, index: usize) -> Node {
        self.nodes.swap_remove(index)
    }

    pub fn extend_edges(&mut self, edges: impl IntoIterator<Item = Edge>) {
        self.edges.extend(edges);
    }

    pub fn clear_pending_flows(&mut self) {
        self.pending_flow_nodes.clear();
    }

    pub fn retain_nodes(&mut self, keep: impl FnMut(&Node) -> bool) {
        let tracked: std::collections::HashSet<_> = self
            .pending_flow_nodes
            .iter()
            .copied()
            .chain(self.semantic.entries().map(|(i, _)| *i))
            .collect();
        if tracked.is_empty() {
            self.nodes.retain(keep);
            let ids: std::collections::HashSet<String> =
                self.nodes.iter().map(|node| node.id.clone()).collect();
            self.statement_fingerprints
                .retain(|entry| ids.contains(entry.node_id.as_str()));
            self.semantic.flows.retain_nodes(&ids);
            return;
        }
        let mut mapping = std::collections::HashMap::new();
        let (mut old, mut new) = (0, 0);
        let mut keep = keep;
        self.nodes.retain(|node| {
            let retained = keep(node);
            if retained {
                if tracked.contains(&old) {
                    mapping.insert(old, new);
                }
                new += 1;
            }
            old += 1;
            retained
        });
        self.pending_flow_nodes.retain_mut(|index| {
            if let Some(new) = mapping.get(index) {
                *index = *new;
                true
            } else {
                false
            }
        });
        self.semantic.remap_order(&mapping, true);
        let ids: std::collections::HashSet<String> =
            self.nodes.iter().map(|node| node.id.clone()).collect();
        self.statement_fingerprints
            .retain(|entry| ids.contains(entry.node_id.as_str()));
        self.semantic.flows.retain_nodes(&ids);
    }

    pub fn remap_deferred_nodes(&mut self, base: usize, batches: &[(usize, usize)]) {
        let mut mapping = std::collections::HashMap::new();
        for old in self
            .pending_flow_nodes
            .iter()
            .copied()
            .chain(self.semantic.entries().map(|(i, _)| *i))
        {
            let mut appended = 0;
            let mut mapped = None;
            for &(frontier, count) in batches {
                if old < base {
                    if frontier <= old {
                        appended += count;
                    }
                } else if old - base >= appended && old - base < appended + count {
                    mapped = Some(frontier + appended + (old - base - appended));
                    break;
                } else {
                    appended += count;
                }
            }
            mapping.insert(
                old,
                mapped.unwrap_or(old + if old < base { appended } else { 0 }),
            );
        }
        self.remap_node_order(&mapping);
    }

    pub fn remap_node_order(&mut self, old_to_new: &std::collections::HashMap<usize, usize>) {
        for index in &mut self.pending_flow_nodes {
            if let Some(new) = old_to_new.get(index) {
                *index = *new;
            }
        }
        self.semantic.remap_order(old_to_new, false);
    }
}

impl AsRef<Facts> for Facts {
    fn as_ref(&self) -> &Facts {
        self
    }
}

/// Object-safe read view over a path-keyed catalog of file [`Facts`], allowing
/// internal linker passes to compile once rather than monomorphizing per `AsRef<Facts>` type.
pub trait FactsLookup {
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn get_facts(&self, path: &str) -> Option<&Facts>;
    fn get_entry<'a>(&'a self, path: &str) -> Option<(&'a str, &'a Facts)>;
    fn contains_facts(&self, path: &str) -> bool {
        self.get_facts(path).is_some()
    }
    fn iter_facts<'a>(&'a self) -> Box<dyn Iterator<Item = (&'a str, &'a Facts)> + 'a>;
    fn values_facts<'a>(&'a self) -> Box<dyn Iterator<Item = &'a Facts> + 'a>;
    fn keys_facts<'a>(&'a self) -> Box<dyn Iterator<Item = &'a str> + 'a>;
}

impl<F: AsRef<Facts>> FactsLookup for std::collections::BTreeMap<String, F> {
    fn len(&self) -> usize {
        std::collections::BTreeMap::len(self)
    }

    fn get_facts(&self, path: &str) -> Option<&Facts> {
        self.get(path).map(AsRef::as_ref)
    }

    fn get_entry<'a>(&'a self, path: &str) -> Option<(&'a str, &'a Facts)> {
        self.get_key_value(path)
            .map(|(key, facts)| (key.as_str(), facts.as_ref()))
    }

    fn contains_facts(&self, path: &str) -> bool {
        self.contains_key(path)
    }

    fn iter_facts<'a>(&'a self) -> Box<dyn Iterator<Item = (&'a str, &'a Facts)> + 'a> {
        Box::new(
            self.iter()
                .map(|(path, facts)| (path.as_str(), facts.as_ref())),
        )
    }

    fn values_facts<'a>(&'a self) -> Box<dyn Iterator<Item = &'a Facts> + 'a> {
        Box::new(self.values().map(AsRef::as_ref))
    }

    fn keys_facts<'a>(&'a self) -> Box<dyn Iterator<Item = &'a str> + 'a> {
        Box::new(self.keys().map(String::as_str))
    }
}

impl FactsLookup for std::collections::BTreeMap<&str, &Facts> {
    fn len(&self) -> usize {
        std::collections::BTreeMap::len(self)
    }

    fn get_facts(&self, path: &str) -> Option<&Facts> {
        self.get(path).copied()
    }

    fn get_entry<'a>(&'a self, path: &str) -> Option<(&'a str, &'a Facts)> {
        self.get_key_value(path).map(|(&key, &facts)| (key, facts))
    }

    fn contains_facts(&self, path: &str) -> bool {
        self.contains_key(path)
    }

    fn iter_facts<'a>(&'a self) -> Box<dyn Iterator<Item = (&'a str, &'a Facts)> + 'a> {
        Box::new(self.iter().map(|(&path, &facts)| (path, facts)))
    }

    fn values_facts<'a>(&'a self) -> Box<dyn Iterator<Item = &'a Facts> + 'a> {
        Box::new(self.values().copied())
    }

    fn keys_facts<'a>(&'a self) -> Box<dyn Iterator<Item = &'a str> + 'a> {
        Box::new(self.keys().copied())
    }
}

#[cfg(feature = "lang-python")]
fn restore_append_order<T>(values: &mut Vec<T>, base_len: usize, batches: Vec<(usize, usize)>) {
    if values.len() == base_len {
        return;
    }
    let append_only =
        batches
            .iter()
            .try_fold((0usize, 0usize), |(total, previous), &(frontier, count)| {
                if frontier < previous
                    || frontier > base_len
                    || (count != 0 && frontier != base_len)
                {
                    return None;
                }
                total.checked_add(count).map(|total| (total, frontier))
            });
    if append_only.is_some_and(|(total, _)| total == values.len() - base_len) {
        return;
    }
    let mut original = std::mem::take(values);
    let appended = original.split_off(base_len);
    let mut original = original.into_iter();
    let mut appended = appended.into_iter();
    let mut cursor = 0;
    for (frontier, count) in batches {
        values.extend(original.by_ref().take(frontier - cursor));
        cursor = frontier;
        values.extend(appended.by_ref().take(count));
    }
    values.extend(original);
    debug_assert!(appended.next().is_none());
}
