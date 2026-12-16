//! Memoized resolution of Rust `use` aliases and glob re-exports across modules.

use crate::languages::types::{self, ImportPath, LanguageFamily};
use crate::linker::model::types::ModulesByNamespace;
use crate::models::Node;
use hashbrown::{HashMap, HashSet};

use super::crate_paths::{modules_at_import, normalize_module_import};
use super::visibility::{
    is_crate_visible, is_descendant_module, is_inline_module_declaration, is_module_scope,
    is_public_export, AliasKey, AliasTargets, ModuleVisibility, RUST_ALIAS_DEPTH,
};
use crate::languages::rust::visibility::{
    declared_restricted_scope, module_namespace, restricted_exports, within, RestrictedExport,
};

fn direct_members<'a>(
    all: &'a dyn crate::FactsLookup,
    module: &'a Node,
    name: &str,
) -> Vec<&'a Node> {
    let qualified = format!("{}.{}", module.qualname, name);
    all.get_facts(module.path.as_str())
        .into_iter()
        .flat_map(|facts| facts.nodes.iter())
        .filter(|node| {
            node.qualname == qualified && !matches!(node.kind.as_str(), "module" | "impl")
        })
        .collect()
}

fn extend_visible_members<'a>(
    all: &'a dyn crate::FactsLookup,
    module: &'a Node,
    name: &str,
    requester: &Node,
    public_only: bool,
    candidates: &mut Vec<&'a Node>,
) -> bool {
    let mut direct = direct_members(all, module, name);
    if public_only {
        direct.retain(|node| is_crate_visible(node, &requester.qualname));
    }
    let found = !direct.is_empty();
    candidates.extend(direct);
    found
}

fn is_public_glob(module: &Node, target: &str) -> bool {
    module
        .detail_entry(crate::models::details::NodeDetailKey::EXPORTS)
        .as_array()
        .is_some_and(|exports| {
            exports
                .iter()
                .any(|export| export["star"] == true && export["module"].as_str() == Some(target))
        })
}

pub(super) struct AliasResolver<'a, 'lookup> {
    pub(super) all: &'a dyn crate::FactsLookup,
    pub(super) modules_by_namespace: &'lookup ModulesByNamespace<'a>,
    pub(super) normalized_imports: &'lookup HashMap<(&'a str, &'a str), Option<ImportPath>>,
    pub(super) memo: HashMap<(AliasKey<'a>, usize), AliasTargets<'a>>,
    pub(super) visiting: HashSet<AliasKey<'a>>,
    pub(super) module_visibility: &'lookup ModuleVisibility,
}

fn merge_restricted_targets<'a>(
    mut targets: AliasTargets<'a>,
    module_qualname: &str,
    extra_scope: Option<&str>,
    scope: &mut Option<String>,
    candidates: &mut Vec<&'a Node>,
) {
    if !targets
        .scope
        .as_deref()
        .is_none_or(|s| within(module_qualname, s))
    {
        return;
    }
    targets.restrict(extra_scope);
    let mut combined = AliasTargets {
        nodes: targets.nodes,
        scope: scope.clone(),
    };
    combined.restrict(targets.scope.as_deref());
    *scope = combined.scope;
    candidates.extend(combined.nodes);
}

struct ResolvedImportStep<'a, 'b> {
    module: &'a Node,
    name: &'b str,
    public_only: bool,
    named_scope: Option<&'b str>,
    depth: usize,
    restricted: &'b [RestrictedExport],
}

impl<'a, 'lookup> AliasResolver<'a, 'lookup> {
    fn resolve_direct_alias(
        &self,
        module: &'a Node,
        name: &str,
        public_only: bool,
    ) -> (Option<AliasTargets<'a>>, bool) {
        let mut direct = direct_members(self.all, module, name);
        let module_declaration = direct.iter().any(|node| {
            node.kind == crate::models::tags::NodeKind::ModuleDeclaration
                && !is_inline_module_declaration(node)
        });
        direct.retain(|node| {
            node.kind != crate::models::tags::NodeKind::ModuleDeclaration
                || is_inline_module_declaration(node)
        });
        if direct.is_empty() {
            return (None, module_declaration);
        }
        if public_only {
            direct.retain(|node| is_crate_visible(node, &module.qualname));
        }
        let mut result = AliasTargets {
            nodes: direct,
            scope: None,
        };
        for node in result.nodes.clone() {
            if node.detail_entry(crate::models::details::NodeDetailKey::IS_PUBLIC) != true {
                let scope = declared_restricted_scope(node, &module.qualname)
                    .unwrap_or_else(|| module_namespace(&module.qualname).to_owned());
                result.restrict(Some(&scope));
            }
        }
        (Some(result), module_declaration)
    }

    fn resolve_target_module_alias(
        &mut self,
        step: &ResolvedImportStep<'a, '_>,
        reference: &crate::models::Reference,
        target_module: &'a Node,
        tail: &str,
        scope: &mut Option<String>,
        candidates: &mut Vec<&'a Node>,
    ) -> bool {
        let glob = reference.alias.as_deref() == Some("*");
        let raw = reference.module.as_deref().unwrap_or(&reference.expression);
        let require_public = step.public_only
            || (step.module.qualname != target_module.qualname
                && !is_descendant_module(&step.module.qualname, target_module));
        if glob {
            if !matches!(tail, "" | "*") {
                return false;
            }
            if !step.public_only
                && is_descendant_module(&step.module.qualname, target_module)
                && self
                    .visiting
                    .iter()
                    .any(|(id, alias, _)| *id == target_module.id && alias == step.name)
            {
                return true;
            }
            match self.resolve(target_module, step.name, require_public, step.depth + 1) {
                Some(targets) => {
                    let export_scope = step
                        .restricted
                        .iter()
                        .find(|export| export.module.as_deref() == Some(raw))
                        .map(|export| export.scope.as_str());
                    merge_restricted_targets(
                        targets,
                        &step.module.qualname,
                        export_scope,
                        scope,
                        candidates,
                    );
                    true
                }
                None => false,
            }
        } else if tail.is_empty() {
            candidates.push(target_module);
            let mut targets = AliasTargets {
                nodes: std::mem::take(candidates),
                scope: scope.take(),
            };
            if !is_public_export(step.module, step.name) {
                for domain in self.module_visibility.domains(&target_module.qualname) {
                    targets.restrict(Some(&domain.scope));
                }
            }
            *candidates = targets.nodes;
            *scope = targets.scope;
            true
        } else if tail.contains('.') {
            if extend_visible_members(
                self.all,
                target_module,
                tail,
                step.module,
                require_public,
                candidates,
            ) {
                true
            } else {
                self.resolve_nested_member_alias(
                    step,
                    target_module,
                    tail,
                    require_public,
                    scope,
                    candidates,
                )
            }
        } else {
            match self.resolve(target_module, tail, require_public, step.depth + 1) {
                Some(targets) if !targets.nodes.is_empty() => {
                    merge_restricted_targets(
                        targets,
                        &step.module.qualname,
                        step.named_scope,
                        scope,
                        candidates,
                    );
                    true
                }
                _ => false,
            }
        }
    }

    fn resolve_nested_member_alias(
        &mut self,
        step: &ResolvedImportStep<'a, '_>,
        target_module: &'a Node,
        tail: &str,
        require_public: bool,
        scope: &mut Option<String>,
        candidates: &mut Vec<&'a Node>,
    ) -> bool {
        if step.depth >= RUST_ALIAS_DEPTH {
            return false;
        }
        let Some((head, rest)) = tail.split_once('.') else {
            return false;
        };
        let Some(targets) = self.resolve(target_module, head, require_public, step.depth + 1)
        else {
            return false;
        };
        let mut mid_candidates = Vec::new();
        let mut mid_scope = scope.clone();
        merge_restricted_targets(
            targets,
            &step.module.qualname,
            None,
            &mut mid_scope,
            &mut mid_candidates,
        );
        if mid_candidates.is_empty() {
            return false;
        }
        let mut ok = false;
        for mid in mid_candidates {
            if is_module_scope(mid) {
                let mid_public = step.public_only
                    || (step.module.qualname != mid.qualname
                        && !is_descendant_module(&step.module.qualname, mid));
                if rest.contains('.') {
                    if extend_visible_members(
                        self.all,
                        mid,
                        rest,
                        step.module,
                        mid_public,
                        candidates,
                    ) {
                        ok = true;
                    } else {
                        let next_step = ResolvedImportStep {
                            module: step.module,
                            name: step.name,
                            public_only: step.public_only,
                            named_scope: step.named_scope,
                            depth: step.depth + 1,
                            restricted: step.restricted,
                        };
                        ok |= self.resolve_nested_member_alias(
                            &next_step,
                            mid,
                            rest,
                            mid_public,
                            &mut mid_scope,
                            candidates,
                        );
                    }
                } else if let Some(resolved) = self.resolve(mid, rest, mid_public, step.depth + 1) {
                    if !resolved.nodes.is_empty() {
                        merge_restricted_targets(
                            resolved,
                            &step.module.qualname,
                            step.named_scope,
                            &mut mid_scope,
                            candidates,
                        );
                        ok = true;
                    }
                }
            } else {
                let mut direct = direct_members(self.all, mid, rest);
                if step.public_only {
                    direct.retain(|node| is_crate_visible(node, &step.module.qualname));
                }
                if !direct.is_empty() {
                    candidates.extend(direct);
                    ok = true;
                }
            }
        }
        if ok {
            *scope = mid_scope;
        }
        ok
    }

    pub(super) fn resolve(
        &mut self,
        module: &'a Node,
        name: &str,
        public_only: bool,
        depth: usize,
    ) -> Option<AliasTargets<'a>> {
        if depth >= RUST_ALIAS_DEPTH {
            return None;
        }
        let (direct_res, module_declaration) = self.resolve_direct_alias(module, name, public_only);
        if let Some(result) = direct_res {
            return Some(result);
        }
        let facts = self.all.get_facts(module.path.as_str())?;
        let is_private_mod_decl = |reference: &crate::models::Reference| -> bool {
            let Some(alias) = reference.alias.as_deref() else {
                return false;
            };
            facts.nodes.iter().any(|node| {
                node.kind == crate::models::tags::NodeKind::ModuleDeclaration
                    && node.line == reference.line
                    && node.name == alias
                    && node.detail_entry(crate::models::details::NodeDetailKey::IS_PUBLIC) != true
                    && declared_restricted_scope(node, &module.qualname).is_none()
            })
        };
        let imports_alias = |reference: &crate::models::Reference, alias: &str| {
            reference.kind == "imports"
                && reference.source == module.id
                && reference.alias.as_deref() == Some(alias)
        };
        let named = facts.references.iter().any(|reference| {
            imports_alias(reference, name) && (!public_only || !is_private_mod_decl(reference))
        });
        if module_declaration && !named {
            return None;
        }
        let restricted = restricted_exports(module);
        let named_scope = restricted
            .iter()
            .find(|export| export.name == name && export.module.is_none())
            .map(|export| export.scope.as_str());
        if public_only && named && !is_public_export(module, name) && named_scope.is_none() {
            return Some(AliasTargets {
                nodes: Vec::new(),
                scope: None,
            });
        }
        let memo_key = ((module.id.as_str(), name.to_owned(), public_only), depth);
        if let Some(candidates) = self.memo.get(&memo_key) {
            return Some(candidates.clone());
        }
        let (key, _) = memo_key;
        if !self.visiting.insert(key.clone()) {
            return None;
        }
        let mut candidates = Vec::new();
        let mut scope: Option<String> = None;
        let mut complete = true;
        let step = ResolvedImportStep {
            module,
            name,
            public_only,
            named_scope,
            depth,
            restricted: &restricted,
        };
        let workspace = types::workspace_path(&module.path).0;
        let exported = |reference: &crate::models::Reference| {
            !is_private_mod_decl(reference)
                && (named
                    || is_public_glob(
                        module,
                        reference.module.as_deref().unwrap_or(&reference.expression),
                    )
                    || restricted
                        .iter()
                        .any(|export| export.module.as_deref() == reference.module.as_deref()))
        };
        for reference in facts.references.iter().filter(|reference| {
            imports_alias(reference, if named { name } else { "*" })
                && (!public_only || exported(reference))
        }) {
            let glob = reference.alias.as_deref() == Some("*");
            let raw = reference.module.as_deref().unwrap_or(&reference.expression);
            let Some(normalized) = normalize_module_import(module, raw, self.normalized_imports)
            else {
                complete &= glob;
                continue;
            };
            let modules = modules_at_import(
                self.modules_by_namespace,
                LanguageFamily("rust"),
                &normalized,
                workspace,
                |namespace| self.module_visibility.visible(namespace, &module.qualname),
            );
            if glob && modules.is_empty() && !normalized.relative {
                continue;
            }
            if modules.is_empty() || (glob && modules.len() != 1) {
                complete = false;
                continue;
            }
            for (target_module, tail) in modules {
                complete &= self.resolve_target_module_alias(
                    &step,
                    reference,
                    target_module,
                    &tail,
                    &mut scope,
                    &mut candidates,
                );
            }
        }
        self.visiting.remove(&key);
        if !complete {
            return None;
        }
        candidates.sort_by(|left, right| left.id.cmp(&right.id));
        candidates.dedup_by_key(|node| node.id.as_str());
        if public_only
            && !candidates.is_empty()
            && !self.public_view_matches_local(module, name, depth, module_declaration, &candidates)
        {
            return None;
        }
        let mut result = AliasTargets {
            nodes: candidates,
            scope,
        };
        if named && !is_public_export(module, name) {
            result.restrict(Some(
                named_scope.unwrap_or_else(|| module_namespace(&module.qualname)),
            ));
        }
        self.memo.insert((key, depth), result.clone());
        Some(result)
    }

    fn public_view_matches_local(
        &mut self,
        module: &'a Node,
        name: &str,
        depth: usize,
        module_declaration: bool,
        candidates: &[&'a Node],
    ) -> bool {
        let Some(local) = self.resolve(module, name, false, depth) else {
            return false;
        };
        let is_candidate = |node: &Node| candidates.iter().any(|candidate| candidate.id == node.id);
        let comparable = local
            .nodes
            .iter()
            .filter(|node| {
                !module_declaration
                    || node.kind != crate::models::tags::NodeKind::Module
                    || is_candidate(node)
            })
            .count();
        comparable == candidates.len()
            && candidates
                .iter()
                .all(|candidate| local.nodes.iter().any(|node| node.id == candidate.id))
    }
}
