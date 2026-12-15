//! Selection operations on the import context shared by language linkers.

use crate::languages::profile::ImportContext;
use crate::models::Node;

impl<'a> ImportContext<'_, 'a, '_> {
    /// Forgets the selected modules and candidate symbols.
    pub fn clear_selection(&mut self) {
        self.modules.clear();
        self.candidates.clear();
    }

    /// Replaces the selection with `nodes`, which are both the modules and the candidates.
    pub fn select(&mut self, nodes: Vec<&'a Node>) {
        self.modules.clear();
        self.modules.extend(nodes.iter().copied());
        self.candidates.clear();
        self.candidates.extend(nodes);
    }

    /// Replaces the candidate symbols with `nodes`.
    pub fn set_candidates(&mut self, nodes: impl IntoIterator<Item = &'a Node>) {
        self.candidates.clear();
        self.candidates.extend(nodes);
    }

    /// Keeps the candidate symbols that pass `keep`.
    pub fn retain_candidates(&mut self, keep: impl FnMut(&&'a Node) -> bool) {
        self.candidates.retain(keep);
    }

    pub fn push_module(&mut self, module: &'a Node) {
        self.modules.push(module);
    }

    pub fn extend_candidates(&mut self, nodes: impl IntoIterator<Item = &'a Node>) {
        self.candidates.extend(nodes);
    }

    pub fn push_candidate(&mut self, node: &'a Node) {
        self.candidates.push(node);
    }

    pub fn clear_candidates(&mut self) {
        self.candidates.clear();
    }

    /// Adds the declarations indexed under `namespace` for the importing family that pass `keep`.
    pub fn extend_candidates_in_namespace(
        &mut self,
        namespace: &str,
        keep: impl Fn(&Node) -> bool,
    ) {
        self.candidates.extend(
            self.modules_by_namespace
                .get(&self.family)
                .and_then(|namespaces| namespaces.get(namespace))
                .into_iter()
                .flatten()
                .copied()
                .filter(|node| keep(node)),
        );
    }

    /// Treats every selected module as a candidate.
    pub fn promote_modules(&mut self) {
        self.candidates.extend(self.modules.iter().copied());
    }

    /// Adds the modules indexed under `namespace` for the importing family that pass `keep`.
    pub fn extend_modules_in_namespace(&mut self, namespace: &str, keep: impl Fn(&Node) -> bool) {
        self.modules.extend(
            self.modules_by_namespace
                .get(&self.family)
                .and_then(|namespaces| namespaces.get(namespace))
                .into_iter()
                .flatten()
                .copied()
                .filter(|node| keep(node)),
        );
    }

    /// Adds the declarations of `module_path` that pass `keep(key, node)`, where `key` is the
    /// scratch lookup key rebuilt from `key_parts`.
    pub fn extend_candidates_keyed(
        &mut self,
        module_path: &str,
        key_parts: &[&str],
        keep: impl Fn(&str, &Node) -> bool,
    ) {
        self.lookup_key.clear();
        for part in key_parts {
            self.lookup_key.push_str(part);
        }
        let key = self.lookup_key.as_str();
        self.candidates.extend(
            self.by_module
                .get(module_path)
                .into_iter()
                .flatten()
                .copied()
                .filter(|node| keep(key, node)),
        );
    }
}
