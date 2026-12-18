//! Configured component, autoimport, and callable-scope lookups on the semantic `Context`.

use super::context::{
    CallableCandidates, Context, FactoryDeclarations, ImportPath, Node, Reference,
};

impl<'a> Context<'a> {
    pub(in crate::linker) fn component_builtin(&self, path: &str, tag: &str) -> Option<&str> {
        let tag = self.lookup_symbol(tag)?;
        self.component_builtins
            .get(&self.lookup_path(path)?)?
            .get(&tag)
            .map(String::as_str)
    }

    pub(in crate::linker) fn component_candidates(&self, path: &str, tag: &str) -> Vec<&'a Node> {
        let (Some(path), Some(tag)) = (self.lookup_path(path), self.lookup_symbol(tag)) else {
            return Vec::new();
        };
        let mut candidates: Vec<_> = self
            .component_consumers
            .get(&path)
            .into_iter()
            .flatten()
            .filter_map(|&index| self.component_candidates.get(index)?.get(&tag))
            .flatten()
            .copied()
            .collect();
        candidates.sort_unstable_by(|left, right| left.id.cmp(&right.id));
        candidates.dedup_by(|left, right| left.id == right.id);
        candidates
    }

    pub(in crate::linker) fn autoimport(&self, path: &str, name: &str) -> bool {
        let Some(path) = self.lookup_path(path) else {
            return false;
        };
        let Some(name) = self.lookup_symbol(name) else {
            return false;
        };
        self.autoimports
            .get(&path)
            .is_some_and(|names| names.contains_key(&name))
            || self
                .implicit_builtins
                .get(&path)
                .is_some_and(|names| names.contains_key(&name))
    }

    /// Only configured, complete exported callables supplement ordinary lexical calls.
    pub(in crate::linker) fn implicit_callables(&self, owner: &Node, name: &str) -> Vec<&'a Node> {
        let mut candidates = Vec::new();
        let Some(name_id) = self.lookup_symbol(name) else {
            return candidates;
        };
        let Some(path) = self.lookup_path(&owner.path) else {
            return candidates;
        };
        for scope in self
            .callable_scopes
            .get(&path)
            .into_iter()
            .flatten()
            .filter(|scope| scope.implicit)
        {
            if scope.incomplete {
                return Vec::new();
            }
            let Some(found) = scope.names.get(&name_id) else {
                continue;
            };
            if found.incomplete {
                return Vec::new();
            }
            for node in &found.nodes {
                if candidates
                    .iter()
                    .any(|previous: &&Node| previous.id == node.id)
                {
                    continue;
                }
                if candidates.len() == 8 {
                    return Vec::new();
                }
                candidates.push(*node);
            }
        }
        if !candidates.is_empty() && !self.configured_unshadowed(owner, name) {
            candidates.clear();
        }
        candidates
    }

    /// Confined aliases normalize into the existing canonical import path.
    pub(in crate::linker) fn callable_import_path(
        &self,
        path: &str,
        reference: &Reference,
    ) -> Option<ImportPath> {
        let (module, _) = self.callable_import_module(path, reference)?;
        Some(ImportPath {
            namespace: module.qualname.clone(),
            relative: true,
            symbol_path: false,
        })
    }

    pub(super) fn callable_import_module(
        &self,
        path: &str,
        reference: &Reference,
    ) -> Option<(&'a Node, &CallableCandidates<'a>)> {
        let source = reference.module.as_deref()?;
        let path = self.lookup_path(path)?;
        let mut selected: Option<(&Node, &CallableCandidates<'a>)> = None;
        for scope in self.callable_scopes.get(&path).into_iter().flatten() {
            if scope.incomplete {
                return None;
            }
            for alias in &scope.aliases {
                let alias = self.interner.resolve_symbol(*alias);
                let Some(tail) = source.strip_prefix(alias) else {
                    continue;
                };
                if tail
                    .split('/')
                    .any(|part| part.is_empty() || matches!(part, "." | ".."))
                    || tail.contains('\\')
                {
                    return None;
                }
                let module = scope.modules.get(&self.lookup_path(tail)?)?;
                let target = module
                    .exports
                    .get(&self.lookup_symbol(reference.expression.as_str())?)?;
                if target.incomplete || target.nodes.is_empty() {
                    return None;
                }
                if selected.is_some_and(|(previous, _)| previous.id != module.owner.id) {
                    return None;
                }
                selected = Some((module.owner, target));
            }
        }
        let selected = selected?;
        let alias = reference.alias.as_deref()?;
        let owner = reference.source.as_str();
        let owner_id = self.lookup_symbol(owner)?;
        let alias_id = self.lookup_symbol(alias)?;
        let rebound = match self.factory_declarations.get(&owner_id) {
            Some(FactoryDeclarations::Indexed { rebindings, .. }) => {
                rebindings.is_some_and(|names| names.binary_search(&alias_id).is_ok())
            }
            Some(FactoryDeclarations::Raw(node)) => {
                node.rebinding_names().any(|name| name == alias)
            }
            None => false,
        };
        if rebound || self.factory_bindings.contains_key(&(owner_id, alias_id)) {
            return None;
        }
        Some(selected)
    }

    pub(in crate::linker) fn autoimport_evidence(&self, path: &str, name: &str) -> Option<&str> {
        let path = self.lookup_path(path)?;
        let name = self.lookup_symbol(name)?;
        self.autoimports
            .get(&path)
            .and_then(|names| names.get(&name))
            .or_else(|| {
                self.implicit_builtins
                    .get(&path)
                    .and_then(|names| names.get(&name))
            })
            .map(String::as_str)
    }
}
