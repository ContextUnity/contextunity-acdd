//! Rust module-visibility domains, alias-target restriction sets, and export predicates.

use crate::languages::programming::rust::visibility::{
    crate_namespace, declared_restricted_scope, within,
};
use crate::models::Node;
use hashbrown::HashMap;

pub(super) const RUST_ALIAS_DEPTH: usize = 64;

pub(super) type AliasKey<'a> = (&'a str, String, bool);

pub(in crate::linker::rust) fn is_inline_module_declaration(node: &Node) -> bool {
    node.kind == crate::models::tags::NodeKind::ModuleDeclaration
        && node.detail_entry(crate::models::details::NodeDetailKey::INLINE_MODULE) == true
}

pub(in crate::linker::rust) fn is_module_scope(node: &Node) -> bool {
    node.kind == crate::models::tags::NodeKind::Module || is_inline_module_declaration(node)
}

pub(super) fn canonical_namespace<'n>(
    name: &'n str,
    crate_root: &str,
) -> std::borrow::Cow<'n, str> {
    let base: std::borrow::Cow<'n, str> = if let Some(tail) = name.strip_prefix(crate_root) {
        let mut stripped = None;
        for entry in [".lib", ".main"] {
            if let Some(tail) = tail.strip_prefix(entry) {
                if tail.is_empty() || tail.starts_with('.') {
                    stripped = Some(format!("{crate_root}{tail}").into());
                    break;
                }
            }
        }
        stripped.unwrap_or(std::borrow::Cow::Borrowed(name))
    } else {
        std::borrow::Cow::Borrowed(name)
    };
    if base.contains(".mod.") {
        base.replace(".mod.", ".").into()
    } else if let Some(prefix) = base.strip_suffix(".mod") {
        prefix.to_owned().into()
    } else {
        base
    }
}

pub(super) struct ModuleDomain {
    pub(super) scope: String,
    pub(super) crate_root: String,
}

#[derive(Default)]
pub(super) struct ModuleVisibility {
    domains: HashMap<String, ModuleDomain>,
}

impl ModuleVisibility {
    pub(super) fn build(all: &dyn crate::FactsLookup) -> Self {
        let mut domains = HashMap::new();
        for declaration in all
            .values_facts()
            .flat_map(|facts| &facts.nodes)
            .filter(|node| {
                node.language == crate::models::tags::LanguageId::Rust
                    && node.kind == crate::models::tags::NodeKind::ModuleDeclaration
                    && node.detail_entry(crate::models::details::NodeDetailKey::IS_PUBLIC) != true
            })
        {
            let Some((owner, _)) = declaration.qualname.rsplit_once('.') else {
                continue;
            };
            let crate_root = crate_namespace(&declaration.path);
            let owner = canonical_namespace(owner, &crate_root);
            let scope = declared_restricted_scope(declaration, &owner)
                .unwrap_or_else(|| owner.into_owned());
            for namespace in [
                declaration.qualname.as_str().into(),
                canonical_namespace(&declaration.qualname, &crate_root),
            ] {
                domains.insert(
                    namespace.into_owned(),
                    ModuleDomain {
                        scope: scope.clone(),
                        crate_root: crate_root.clone(),
                    },
                );
            }
        }
        Self { domains }
    }

    pub(super) fn domains<'s>(
        &'s self,
        namespace: &'s str,
    ) -> impl Iterator<Item = &'s ModuleDomain> {
        std::iter::successors(Some(namespace), |namespace| {
            namespace.rsplit_once('.').map(|(parent, _)| parent)
        })
        .filter_map(|namespace| self.domains.get(namespace))
    }

    pub(super) fn visible(&self, namespace: &str, requester: &str) -> bool {
        self.domains(namespace).all(|domain| {
            within(
                &canonical_namespace(requester, &domain.crate_root),
                &domain.scope,
            )
        })
    }
}

#[derive(Clone)]
pub(super) struct AliasTargets<'a> {
    pub(super) nodes: Vec<&'a Node>,
    pub(super) scope: Option<String>,
}

impl<'a> AliasTargets<'a> {
    pub(super) fn restrict(&mut self, scope: Option<&str>) {
        let Some(scope) = scope else {
            return;
        };
        match self.scope.as_deref() {
            None => self.scope = Some(scope.to_owned()),
            Some(existing) if within(scope, existing) => self.scope = Some(scope.to_owned()),
            Some(existing) if within(existing, scope) => {}
            Some(_) => self.nodes.clear(),
        }
    }
}

pub(in crate::linker::rust) fn is_public_export(module: &Node, name: &str) -> bool {
    module
        .detail_entry(crate::models::details::NodeDetailKey::EXPORTS)
        .as_array()
        .is_some_and(|exports| {
            exports
                .iter()
                .any(|export| export["name"].as_str() == Some(name))
        })
}

pub(in crate::linker::rust) fn is_descendant_module(requester: &str, owner: &Node) -> bool {
    let namespace = owner
        .qualname
        .strip_suffix(".lib")
        .or_else(|| owner.qualname.strip_suffix(".main"))
        .or_else(|| owner.qualname.strip_suffix(".mod"))
        .unwrap_or(&owner.qualname);
    requester
        .strip_prefix(namespace)
        .is_some_and(|suffix| suffix.starts_with('.'))
}

pub(crate) fn field_visible(field: &Node, receiver: &Node, requester: &str) -> bool {
    let module = receiver
        .qualname
        .rsplit_once('.')
        .map_or("", |(module, _)| module);
    within(requester, module)
        || field.detail_entry(crate::models::details::NodeDetailKey::IS_PUBLIC) == true
        || declared_restricted_scope(field, module).is_some_and(|scope| within(requester, &scope))
}

pub(in crate::linker::rust) fn is_crate_visible(node: &Node, requester: &str) -> bool {
    let module = node
        .qualname
        .rsplit_once('.')
        .map_or("", |(module, _)| module);
    node.detail_entry(crate::models::details::NodeDetailKey::IS_PUBLIC) == true
        || declared_restricted_scope(node, module).is_some_and(|scope| within(requester, &scope))
}
