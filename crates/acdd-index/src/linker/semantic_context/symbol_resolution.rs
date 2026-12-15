//! Symbol resolution hub: `resolve_symbol` and the named-binding lookups it recurses through.
//!
//! Kept in one module so the resolution recursion is intra-module rather than a cross-module cycle.

use super::context::{
    languages, Context, LanguageMemberLookup, Node, SemanticResolver, SourcePosition, Symbol,
    SymbolRole, TypeTarget,
};
use super::shadowing::scope_nodes_shadow_value;
use crate::languages::profile::ProfileLinker;

impl<'a> Context<'a> {
    pub(super) fn resolve_symbol(
        &self,
        owner: &'a Node,
        name: &str,
        at: SourcePosition,
        role: SymbolRole,
    ) -> Symbol<'a> {
        if let Some(symbol) = languages::by_id(owner.language.as_str())
            .and_then(|profile| profile.linker().special_symbol(self, owner, name, at, role))
        {
            return symbol;
        }
        self.resolve_symbol_raw(owner, name, at, role)
    }

    pub(in crate::linker) fn named_target(
        &self,
        owner: &'a Node,
        domain: &str,
        key: &str,
        origin: Option<&crate::semantic::ExtractionRuleOrigin>,
    ) -> Symbol<'a> {
        use crate::semantic::{NamedBindingRole, NamedTargetKind, SymbolOperand};
        let scope = crate::linker::facts::named_bindings::project(&owner.path, self.dependencies);
        let Some(scope_id) = self.lookup_path(scope) else {
            return Symbol::Unknown;
        };
        let origin_scopes = origin.and_then(|origin| {
            self.lookup_symbol(&origin.pack)
                .zip(self.lookup_symbol(&origin.rule))
                .and_then(|(pack, rule)| self.named.scopes(scope_id, pack, rule))
        });
        let mut scoped_ids = Vec::new();
        if let Some(scopes) = origin_scopes {
            scoped_ids.extend_from_slice(scopes);
        } else {
            scoped_ids.push(scope_id);
        }
        let (Some(domain), Some(key)) = (self.lookup_symbol(domain), self.lookup_symbol(key))
        else {
            return Symbol::Unknown;
        };
        let mut selected = None;
        let mut count = 0usize;
        let mut uncertain = false;
        for scope in scoped_ids {
            let (matching, unknown) = self.named.definitions(scope, domain, key);
            count += matching.len();
            selected = selected.or_else(|| matching.first());
            uncertain |= unknown;
        }
        if uncertain || count == 0 {
            return Symbol::Unknown;
        }
        if count != 1 {
            return Symbol::Ambiguous;
        }
        let Some(definition) = selected else {
            return Symbol::Unknown;
        };
        let NamedBindingRole::Definition {
            target,
            target_kind,
        } = &definition.fact.role
        else {
            return Symbol::Unknown;
        };
        match target {
            SymbolOperand::Node { id } => {
                let Some(target) = self.interner.lookup_node(self.index.by_id, id) else {
                    return Symbol::Unknown;
                };
                if target.path != definition.owner.path {
                    return Symbol::Unknown;
                }
                match target_kind {
                    NamedTargetKind::Object
                        if target.kind == crate::models::tags::NodeKind::Object =>
                    {
                        Symbol::Type(TypeTarget::Local(target))
                    }
                    NamedTargetKind::ListenerScope
                        if target.kind == crate::models::tags::NodeKind::TemplateScope =>
                    {
                        Symbol::Type(TypeTarget::Local(target))
                    }
                    NamedTargetKind::Callable
                        if matches!(target.kind.as_str(), "function" | "method") =>
                    {
                        Symbol::Callable(target)
                    }
                    _ => Symbol::Unknown,
                }
            }
            SymbolOperand::Name { expression } if *target_kind == NamedTargetKind::Callable => {
                match self.resolve_symbol(
                    definition.owner,
                    expression,
                    definition.fact.position,
                    SymbolRole::Callable,
                ) {
                    symbol @ (Symbol::Callable(_) | Symbol::Ambiguous) => symbol,
                    _ => Symbol::Unknown,
                }
            }
            _ => Symbol::Unknown,
        }
    }

    pub(in crate::linker) fn named_member(
        &self,
        owner: &'a Node,
        name: &str,
        at: SourcePosition,
    ) -> Option<Symbol<'a>> {
        use crate::semantic::{NamedBindingRole, StaticString, ValueExpr};
        use languages::manifests::{projections::NamedBindingForm, syntax::SyntaxOperation};
        let (root, _) = name.split_once('.')?;
        let rules = self.dependencies.language_context_for_path(&owner.path);
        for &index in rules.named_member_rules(root) {
            let rule = &rules.syntax_rules[index];
            let SyntaxOperation::NamedBinding {
                domain,
                binding: NamedBindingForm::MemberReference { root },
            } = &rule.operation
            else {
                continue;
            };
            let Some(tail) = name
                .strip_prefix(root.as_str())
                .and_then(|tail| tail.strip_prefix('.'))
            else {
                continue;
            };
            let (key, member) = tail.split_once('.').unwrap_or((tail, ""));
            let proven = self.value_flow(owner).is_some_and(|flow| {
                flow.named_bindings().any(|fact| {
                    fact.origin.pack == rule.pack
                        && fact.origin.rule == rule.id
                        && fact.position.line == at.line
                        && matches!(fact.role, NamedBindingRole::Reference)
                        && matches!(&fact.key, StaticString::Literal { value } if value == key)
                })
            });
            if !proven {
                return Some(Symbol::Unknown);
            }
            let target = self.named_target(owner, domain.as_str(), key, None);
            if member.is_empty() {
                return Some(target);
            }
            let Symbol::Type(TypeTarget::Local(object)) = target else {
                return Some(target);
            };
            let Some(ValueExpr::Object { members, .. }) = self
                .value_flow(object)
                .and_then(|flow| flow.return_value.as_ref())
            else {
                return Some(Symbol::Unknown);
            };
            let matching: Vec<_> = members.iter().filter(|item| item.name == member).collect();
            let [item] = matching.as_slice() else {
                return Some(Symbol::Unknown);
            };
            let nodes = self
                .lookup_path(&object.path)
                .and_then(|path| self.named.positions.get(&(path, item.position)))
                .map_or(&[][..], Vec::as_slice);
            let matching: Vec<_> = nodes
                .iter()
                .copied()
                .filter(|node| node.name == member)
                .collect();
            return Some(match matching.as_slice() {
                [node] => Symbol::Callable(node),
                [] => Symbol::Unknown,
                _ => Symbol::Ambiguous,
            });
        }
        None
    }

    pub(in crate::linker) fn resolve_symbol_raw(
        &self,
        owner: &'a Node,
        raw_name: &str,
        at: SourcePosition,
        role: SymbolRole,
    ) -> Symbol<'a> {
        if let Some(symbol) = self.named_member(owner, raw_name, at) {
            return symbol;
        }
        let Some(name) = crate::linker::model::types::receiver_type_name(raw_name) else {
            return Symbol::Unknown;
        };
        let lookup = LanguageMemberLookup::new(self);
        if let Some(symbol) = languages::by_id(owner.language.as_str()).and_then(|profile| {
            profile
                .linker()
                .receiver_symbol(&lookup, owner, &name, &mut |receiver| {
                    self.resolve_symbol(owner, receiver, at, SymbolRole::Type)
                })
        }) {
            return symbol;
        }
        let (head, member) = name.split_once('.').unwrap_or((&name, ""));
        if let Some(symbol) = self.resolve_receiver_access_symbol(owner, head, member) {
            return symbol;
        }
        let mut scope = owner.qualname.as_str();
        let mut lookup_key = String::with_capacity(128);
        loop {
            let scope_nodes = self.index.by_qual.get(scope);
            if let Some(nodes) = scope_nodes {
                for node in nodes.iter().copied().filter(|node| node.path == owner.path) {
                    if let Some(symbol) = self.resolve_symbol_in_node(
                        owner,
                        node,
                        &NameQuery {
                            scope,
                            name: &name,
                            head,
                            member,
                            at,
                            role,
                        },
                        &mut lookup_key,
                    ) {
                        return symbol;
                    }
                }
            }
            if !member.is_empty() && matches!(role, SymbolRole::Callable) {
                if let Symbol::Type(TypeTarget::Local(receiver)) = Self::classify(
                    self.index
                        .by_qual
                        .get(super::super::qualified(&mut lookup_key, scope, head))
                        .into_iter()
                        .flatten()
                        .copied()
                        .filter(|node| {
                            node.path == owner.path && Self::visible(owner, node, at, role)
                        }),
                    SymbolRole::Type,
                ) {
                    return self.member(receiver, member, true, owner);
                }
            }
            let local = self
                .index
                .by_qual
                .get(super::super::qualified(&mut lookup_key, scope, &name))
                .into_iter()
                .flatten()
                .copied()
                .filter(|node| node.path == owner.path && Self::visible(owner, node, at, role));
            if local.clone().next().is_some() {
                return Self::classify(local, role);
            }
            if !member.is_empty() {
                let owner_ws = languages::workspace_path(&owner.path).0;
                if let Some(submodules) =
                    self.index
                        .by_qual
                        .get(super::super::qualified(&mut lookup_key, scope, head))
                {
                    let eof = SourcePosition {
                        line: usize::MAX,
                        column: usize::MAX,
                    };
                    let mut nested_key = String::with_capacity(64);
                    for module in submodules.iter().copied().filter(|node| {
                        (node.kind == crate::models::tags::NodeKind::Module
                            || (node.kind == crate::models::tags::NodeKind::ModuleDeclaration
                                && node.detail_entry(
                                    crate::models::details::NodeDetailKey::INLINE_MODULE,
                                ) == true))
                            && node.language == owner.language
                            && languages::workspace_path(&node.path).0 == owner_ws
                    }) {
                        if module.kind == crate::models::tags::NodeKind::ModuleDeclaration {
                            if let Some(state) = self.import_state(owner.language.as_str()) {
                                let hits = state.resolve_path(
                                    module,
                                    member,
                                    &owner.qualname,
                                    Some(self.index.by_qual),
                                );
                                if !hits.is_empty() {
                                    let symbol = Self::classify(hits.into_iter(), role);
                                    if !matches!(symbol, Symbol::Unknown) {
                                        return symbol;
                                    }
                                }
                            }
                        }
                        let (sub_head, sub_tail) = member.split_once('.').unwrap_or((member, ""));
                        if let Some(symbol) = self.resolve_symbol_in_node(
                            module,
                            module,
                            &NameQuery {
                                scope: module.qualname.as_str(),
                                name: member,
                                head: sub_head,
                                member: sub_tail,
                                at: eof,
                                role,
                            },
                            &mut nested_key,
                        ) {
                            if !matches!(symbol, Symbol::Unknown) {
                                return symbol;
                            }
                        }
                    }
                }
            }
            if scope_nodes_shadow_value(owner, raw_name, head, role, scope_nodes) {
                return Symbol::Unknown;
            }
            let Some((parent, _)) = scope.rsplit_once('.') else {
                break;
            };
            scope = parent;
        }
        if let Some(symbol) = languages::by_id(owner.language.as_str())
            .and_then(|profile| profile.linker().external_symbol(self, owner, &name, role))
        {
            return symbol;
        }
        let builtin = languages::by_id(owner.language.as_str()).is_some_and(|profile| {
            profile.builtin_type(&name)
                || profile
                    .linker()
                    .builtin_type_symbol(owner, profile, &name, role)
        });
        if builtin
            || self
                .receiver_type(&owner.path, &name)
                .is_some_and(|receiver| receiver.module.is_none())
        {
            Symbol::Type(TypeTarget::Builtin(name.into_owned()))
        } else {
            Symbol::Unknown
        }
    }
}

/// One dotted symbol name being resolved inside a lexical scope.
#[derive(Clone, Copy)]
pub(super) struct NameQuery<'q> {
    pub(super) scope: &'q str,
    pub(super) name: &'q str,
    pub(super) head: &'q str,
    pub(super) member: &'q str,
    pub(super) at: SourcePosition,
    pub(super) role: SymbolRole,
}
