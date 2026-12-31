use crate::languages::dependency_registry::DependencyRegistry;
use crate::linker::facts::semantic;
use crate::linker::{model::types, semantic_context, value_flow};
use crate::models::Node;
use crate::semantic::typed_facts::FlowState;
use hashbrown::HashMap;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(crate) struct ResolutionInput<'a> {
    pub(in crate::linker) all: &'a (dyn crate::FactsLookup + Sync),
    pub(in crate::linker) interner: &'a crate::models::interner::LinkerInterner<'a>,
    pub(in crate::linker) owners: Option<&'a std::collections::BTreeSet<String>>,
    pub(in crate::linker) dependency_registry: &'a DependencyRegistry,
    pub(in crate::linker) flows:
        Option<&'a HashMap<crate::models::interner::SymbolId, &'a FlowState>>,
    pub(in crate::linker) sort_per_file: bool,
    pub(in crate::linker) occurrences: Option<&'a BTreeMap<String, Vec<u8>>>,
    pub(in crate::linker) by_name: &'a HashMap<&'a str, Vec<&'a Node>>,
    pub(in crate::linker) index: types::LinkerIndex<'a>,
    pub(in crate::linker) by_suffix: &'a HashMap<&'a str, Vec<&'a Node>>,
    pub(in crate::linker) children_by_parent:
        &'a HashMap<crate::models::interner::SymbolId, Vec<&'a Node>>,
    pub(in crate::linker) semantic_context: &'a semantic_context::Context<'a>,
    pub(in crate::linker) prepared_semantic_facts: &'a semantic::PreparedSemanticFacts<'a>,
    pub(in crate::linker) module_nodes: &'a [&'a Node],
    pub(in crate::linker) value_flow: &'a value_flow::ValueFlowIndex<'a>,
}

impl<'a> std::ops::Deref for ResolutionInput<'a> {
    type Target = types::LinkerIndex<'a>;

    fn deref(&self) -> &Self::Target {
        &self.index
    }
}
