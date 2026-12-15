use crate::languages::context::LanguageContext;
use crate::models::Facts;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct PreparedSyntaxContext {
    pub(super) language_context: Arc<LanguageContext>,
    pub(super) render_candidates: HashMap<String, Vec<usize>>,
    pub(super) loader_candidates: HashMap<String, Vec<usize>>,
    pub(super) named_route_candidates: HashMap<String, Vec<usize>>,
    pub(super) receiver_registration_candidates: HashMap<usize, HashMap<String, usize>>,
    pub(super) receiver_registration_conflicts: HashMap<usize, HashSet<String>>,
    pub(super) receiver_fact_node_cursor: usize,
    pub(super) receiver_fact_reference_cursor: usize,
    pub(super) receiver_class_ids: HashSet<String>,
    pub(super) receiver_imported_class_counts: HashMap<String, usize>,
    pub(super) model_factories: HashMap<String, Vec<(String, usize)>>,
    pub(super) model_attributes: HashMap<(String, Option<String>, String), Option<String>>,
    pub(super) model_index: Option<ModelIndex>,
    pub(super) class_registration_imports: HashSet<(String, String, String)>,
}

thread_local! {
    pub(super) static PREPARED_SYNTAX_CONTEXT: RefCell<Option<PreparedSyntaxContext>> = const { RefCell::new(None) };
}

#[derive(Clone)]
pub(super) struct ModelClass {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) path: String,
    pub(super) line: usize,
}

#[derive(Default)]
pub(super) struct ModelIndex {
    pub(super) owners: HashMap<String, ModelClass>,
    pub(super) classes: HashMap<String, Vec<ModelClass>>,
    pub(super) imports: HashMap<String, Vec<(String, String, usize)>>,
    pub(super) parents: HashMap<String, Vec<String>>,
    pub(super) explicit: HashSet<String>,
    pub(super) factories: HashMap<String, Vec<(String, usize)>>,
    pub(super) cache: HashMap<String, Vec<String>>,
}

impl ModelIndex {
    /// Remembers the resolved base chain of class `id`.
    pub(super) fn remember(&mut self, id: String, resolved: Vec<String>) {
        self.cache.insert(id, resolved);
    }
}

impl ModelIndex {
    pub(super) fn build(facts: &Facts, factories: HashMap<String, Vec<(String, usize)>>) -> Self {
        let mut result = Self {
            factories,
            ..Self::default()
        };
        for node in &facts.nodes {
            if node.kind == crate::models::tags::NodeKind::Class {
                let class = ModelClass {
                    id: node.id.clone(),
                    name: node.name.clone(),
                    path: node.path.clone(),
                    line: node.line,
                };
                result.owners.insert(node.id.clone(), class.clone());
                result
                    .classes
                    .entry(node.name.clone())
                    .or_default()
                    .push(class);
            }
        }
        for reference in &facts.references {
            match reference.kind.as_str() {
                "imports" if reference.source.starts_with("module:") => {
                    if let (Some(alias), Some(module)) = (&reference.alias, &reference.module) {
                        result.imports.entry(alias.clone()).or_default().push((
                            module.clone(),
                            reference.expression.clone(),
                            reference.line,
                        ));
                    }
                }
                "inherits" => result
                    .parents
                    .entry(reference.source.clone())
                    .or_default()
                    .push(reference.expression.clone()),
                "defines_table" => {
                    result.explicit.insert(reference.source.clone());
                }
                _ => {}
            }
        }
        result
    }
}
