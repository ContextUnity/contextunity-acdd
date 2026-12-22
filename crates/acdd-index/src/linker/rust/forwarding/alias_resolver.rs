//! Memoized resolution of Rust `use` aliases and glob re-exports across modules.

use crate::languages::types::{self, ImportPath, LanguageFamily};
use crate::linker::model::types::ModulesByNamespace;
use crate::models::Node;
use hashbrown::{HashMap, HashSet};

use super::crate_paths::{modules_at_import, normalize_module_import};
use super::module_files::{declaration_root, declared_module_file};
use super::visibility::{
    is_crate_visible, is_descendant_module, is_inline_module_declaration, is_module_scope,
    is_public_export, AliasKey, AliasTargets, ModuleVisibility, RUST_ALIAS_DEPTH,
};
use crate::languages::programming::rust::visibility::{
    declared_restricted_scope, module_namespace, within, RestrictedExport,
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

/// An out-of-line `mod` declaration names no item: its `mod` reference binds the declared file.
fn is_file_binding(node: &Node) -> bool {
    node.kind == crate::models::tags::NodeKind::ModuleDeclaration
        && !is_inline_module_declaration(node)
}

fn extend_visible_members<'a>(
    all: &'a dyn crate::FactsLookup,
    module: &'a Node,
    name: &str,
    requester: &Node,
    public_only: bool,
    candidates: &mut Vec<&'a Node>,
) -> bool {
    let mut direct: Vec<_> = (direct_members(all, module, name).into_iter())
        .filter(|node| !is_file_binding(node))
        .collect();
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
    pub(super) declared_by: &'lookup HashMap<&'a str, Option<&'a Node>>,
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
        let module_declaration = direct.iter().any(|node| is_file_binding(node));
        direct.retain(|node| !is_file_binding(node));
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
            self.resolve_glob_module_alias(
                step,
                (raw, target_module, tail, require_public),
                scope,
                candidates,
            )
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
            ok |= self.resolve_nested_mid_candidate(step, mid, rest, &mut mid_scope, candidates);
        }
        if ok {
            *scope = mid_scope;
        }
        ok
    }

    fn resolve_glob_module_alias(
        &mut self,
        step: &ResolvedImportStep<'a, '_>,
        (raw, target_module, tail, require_public): (&str, &'a Node, &str, bool),
        scope: &mut Option<String>,
        candidates: &mut Vec<&'a Node>,
    ) -> bool {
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
        let Some(targets) = self.resolve(target_module, step.name, require_public, step.depth + 1)
        else {
            return false;
        };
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

    fn resolve_nested_mid_candidate(
        &mut self,
        step: &ResolvedImportStep<'a, '_>,
        mid: &'a Node,
        rest: &str,
        mid_scope: &mut Option<String>,
        candidates: &mut Vec<&'a Node>,
    ) -> bool {
        if !is_module_scope(mid) {
            let mut direct = direct_members(self.all, mid, rest);
            if step.public_only {
                direct.retain(|node| is_crate_visible(node, &step.module.qualname));
            }
            if direct.is_empty() {
                return false;
            }
            candidates.extend(direct);
            return true;
        }
        let mid_public = step.public_only
            || (step.module.qualname != mid.qualname
                && !is_descendant_module(&step.module.qualname, mid));
        if rest.contains('.') {
            if extend_visible_members(self.all, mid, rest, step.module, mid_public, candidates) {
                return true;
            }
            let next_step = ResolvedImportStep {
                module: step.module,
                name: step.name,
                public_only: step.public_only,
                named_scope: step.named_scope,
                depth: step.depth + 1,
                restricted: step.restricted,
            };
            return self.resolve_nested_member_alias(
                &next_step, mid, rest, mid_public, mid_scope, candidates,
            );
        }
        // `use self::name` inside the module binding `name` re-imports that binding: no target.
        if mid.id == step.module.id && rest == step.name {
            return true;
        }
        let Some(resolved) = self.resolve(mid, rest, mid_public, step.depth + 1) else {
            return false;
        };
        if resolved.nodes.is_empty() {
            return false;
        }
        merge_restricted_targets(
            resolved,
            &step.module.qualname,
            step.named_scope,
            mid_scope,
            candidates,
        );
        true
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
        let named = facts.references.iter().any(|reference| {
            reference_imports_alias(reference, &module.id, name)
                && (!public_only || !is_private_mod_decl(facts, module, reference))
        });
        if module_declaration && !named {
            return None;
        }
        let restricted = RestrictedExport::of_module(module);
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
        let step = ResolvedImportStep {
            module,
            name,
            public_only,
            named_scope,
            depth,
            restricted: &restricted,
        };
        let complete =
            self.resolve_import_references(facts, &step, named, &mut scope, &mut candidates);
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

    fn resolve_import_references(
        &mut self,
        facts: &crate::models::Facts,
        step: &ResolvedImportStep<'a, '_>,
        named: bool,
        scope: &mut Option<String>,
        candidates: &mut Vec<&'a Node>,
    ) -> bool {
        let module = step.module;
        let workspace = types::workspace_path(&module.path).0;
        let target_alias = if named { step.name } else { "*" };
        let mut complete = true;
        for reference in facts.references.iter().filter(|reference| {
            reference_imports_alias(reference, &module.id, target_alias)
                && (!step.public_only
                    || (!is_private_mod_decl(facts, module, reference)
                        && (named
                            || is_public_glob(
                                module,
                                reference.module.as_deref().unwrap_or(&reference.expression),
                            )
                            || step
                                .restricted
                                .iter()
                                .any(|e| e.module.as_deref() == reference.module.as_deref()))))
        }) {
            // A `mod` declaration, also inside an inline module, binds exactly the file it names.
            let all = self.all;
            let is_file = |node: &&Node| node.kind == crate::models::tags::NodeKind::Module;
            if let Some(declared) = facts.nodes.iter().find(is_file).and_then(|file| {
                let indexed = |path: &str| all.contains_facts(path);
                declared_module_file(
                    &module.path,
                    reference,
                    (file, module),
                    &facts.nodes,
                    &indexed,
                )
            }) {
                complete &= declared
                    .and_then(|target| all.get_facts(&target)?.nodes.iter().find(is_file))
                    .is_some_and(|target| {
                        self.resolve_target_module_alias(
                            step, reference, target, "", scope, candidates,
                        )
                    });
                continue;
            }
            let glob = reference.alias.as_deref() == Some("*");
            let raw = reference.module.as_deref().unwrap_or(&reference.expression);
            let Some(normalized) = (!self.ambiguous_root(module, raw))
                .then(|| normalize_module_import(module, raw, self.normalized_imports))
                .flatten()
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
                    step,
                    reference,
                    target_module,
                    &tail,
                    scope,
                    candidates,
                );
            }
        }
        complete
    }

    /// Whether `raw` starts at `crate`, or at a file module's `super`, in a file whose `mod`
    /// chain is ambiguous: per-file normalization would pick one of its owners.
    fn ambiguous_root(&self, module: &Node, raw: &str) -> bool {
        let head = raw.split("::").next();
        (head == Some("crate")
            || head == Some("super") && module.kind == crate::models::tags::NodeKind::Module)
            && declaration_root(self.declared_by, &module.path).is_none()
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

fn reference_imports_alias(
    reference: &crate::models::Reference,
    source: &str,
    alias: &str,
) -> bool {
    reference.kind == "imports"
        && reference.source == source
        && reference.alias.as_deref() == Some(alias)
}

fn is_private_mod_decl(
    facts: &crate::models::Facts,
    module: &Node,
    reference: &crate::models::Reference,
) -> bool {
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
}
