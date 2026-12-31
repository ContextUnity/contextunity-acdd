//! Symbol resolution hub: `resolve_symbol` and the named-binding lookups it recurses through.
//!
//! Kept in one module so the resolution recursion is intra-module rather than a cross-module cycle.

use super::context::{
    languages, Context, Imported, LanguageMemberLookup, Node, ReceiverHint, SemanticResolver,
    SourcePosition, Symbol, SymbolRole, TypeTarget,
};
use super::shadowing::scope_nodes_shadow_value;
use crate::languages::profile::ProfileLinker;
use hashbrown::HashMap;
use std::sync::RwLock;

/// Owner identity (the address of its borrow), position and role of one resolution.
type MemoSite = (usize, SourcePosition, SymbolRole);

const MEMO_SHARDS: usize = 32;

type MemoShard = RwLock<HashMap<MemoSite, HashMap<Box<str>, Unborrowed>>>;

/// A resolution that borrows nothing from the graph. Only these are memoized: storing
/// `Symbol<'a>` behind a lock would make `Context<'a>` invariant in `'a`.
#[derive(Clone)]
enum Unborrowed {
    External { module: String, import_line: usize },
    Ambiguous,
    Unknown,
}

impl Unborrowed {
    fn of(symbol: &Symbol<'_>) -> Option<Self> {
        match symbol {
            Symbol::Type(TypeTarget::External {
                module,
                import_line,
            }) => Some(Self::External {
                module: module.clone(),
                import_line: *import_line,
            }),
            Symbol::Ambiguous => Some(Self::Ambiguous),
            Symbol::Unknown => Some(Self::Unknown),
            Symbol::Type(_) | Symbol::Callable(_) => None,
        }
    }

    fn symbol<'a>(self) -> Symbol<'a> {
        match self {
            Self::External {
                module,
                import_line,
            } => Symbol::Type(TypeTarget::External {
                module,
                import_line,
            }),
            Self::Ambiguous => Symbol::Ambiguous,
            Self::Unknown => Symbol::Unknown,
        }
    }
}

/// Resolutions of a finalized context, sharded by name site so parallel linking rarely contends.
#[derive(Default)]
pub(super) struct SymbolMemo {
    shards: [MemoShard; MEMO_SHARDS],
}

impl<'a> Context<'a> {
    /// Memoizes `resolve_symbol` from here on; call only once no further state is attached.
    pub(in crate::linker) fn with_symbol_memo(mut self) -> Self {
        self.symbol_memo = Some(SymbolMemo::default());
        self
    }

    pub(super) fn resolve_symbol(
        &self,
        owner: &'a Node,
        name: &str,
        at: SourcePosition,
        role: SymbolRole,
    ) -> Symbol<'a> {
        let Some(memo) = &self.symbol_memo else {
            return self.resolve_symbol_uncached(owner, name, at, role);
        };
        let site = (std::ptr::from_ref(owner) as usize, at, role);
        let shard = &memo.shards[at.line.wrapping_add(at.column) % MEMO_SHARDS];
        let cached = shard
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&site)
            .and_then(|names| names.get(name))
            .cloned();
        if let Some(cached) = cached {
            return cached.symbol();
        }
        // Resolution recurses into this memo, so no shard lock is held while computing.
        let symbol = self.resolve_symbol_uncached(owner, name, at, role);
        if let Some(cacheable) = Unborrowed::of(&symbol) {
            shard
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .entry(site)
                .or_default()
                .insert(name.into(), cacheable);
        }
        symbol
    }

    fn resolve_symbol_uncached(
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
        origin: Option<&crate::semantic::types::framework_facts::ExtractionRuleOrigin>,
    ) -> Symbol<'a> {
        use crate::semantic::types::framework_facts::{
            NamedBindingRole, NamedTargetKind, SymbolOperand,
        };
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
        use crate::semantic::types::{
            framework_facts::NamedBindingRole, model::ValueExpr, primitives::StaticString,
        };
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
                        && fact.origin.rule == rule.id.as_str()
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
        let Some(name) = crate::linker::model::types::symbol_path_name(raw_name) else {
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
            if let Some(symbol) = self.resolve_symbol_in_lexical_scope(
                owner,
                &NameQuery {
                    scope,
                    name: &name,
                    head,
                    member,
                    at,
                    role,
                },
                raw_name,
                &mut lookup_key,
            ) {
                return symbol;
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

    fn resolve_symbol_in_lexical_scope(
        &self,
        owner: &'a Node,
        query: &NameQuery<'_>,
        raw_name: &str,
        lookup_key: &mut String,
    ) -> Option<Symbol<'a>> {
        let scope_nodes = self.index.by_qual.get(query.scope);
        if let Some(nodes) = scope_nodes {
            for node in nodes.iter().copied().filter(|node| node.path == owner.path) {
                if let Some(symbol) = self.resolve_symbol_in_node(owner, node, query, lookup_key) {
                    return Some(symbol);
                }
            }
        }
        if !query.member.is_empty() && matches!(query.role, SymbolRole::Callable) {
            if let Symbol::Type(TypeTarget::Local(receiver)) = Self::classify(
                self.index
                    .by_qual
                    .get(super::super::qualified(lookup_key, query.scope, query.head))
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|node| {
                        node.path == owner.path && Self::visible(owner, node, query.at, query.role)
                    }),
                SymbolRole::Type,
            ) {
                return Some(self.member(receiver, query.member, true, owner));
            }
        }
        let local = self
            .index
            .by_qual
            .get(super::super::qualified(lookup_key, query.scope, query.name))
            .into_iter()
            .flatten()
            .copied()
            .filter(|node| {
                node.path == owner.path && Self::visible(owner, node, query.at, query.role)
            });
        if local.clone().next().is_some() {
            return Some(Self::classify(local, query.role));
        }
        if let Some(symbol) = self.resolve_submodule_member(
            owner,
            query.scope,
            query.head,
            query.member,
            query.role,
            lookup_key,
        ) {
            return Some(symbol);
        }
        scope_nodes_shadow_value(owner, raw_name, query.head, query.role, scope_nodes)
            .then_some(Symbol::Unknown)
    }

    /// Resolves `head.member` through same-workspace modules (or inline module declarations) named `head` in `scope`.
    fn resolve_submodule_member(
        &self,
        owner: &'a Node,
        scope: &str,
        head: &str,
        member: &str,
        role: SymbolRole,
        lookup_key: &mut String,
    ) -> Option<Symbol<'a>> {
        if member.is_empty() {
            return None;
        }
        let submodules = self
            .index
            .by_qual
            .get(super::super::qualified(lookup_key, scope, head))?;
        let owner_ws = languages::workspace_path(&owner.path).0;
        let eof = SourcePosition {
            line: usize::MAX,
            column: usize::MAX,
        };
        let (sub_head, sub_tail) = member.split_once('.').unwrap_or((member, ""));
        let mut nested_key = String::with_capacity(64);
        for module in submodules.iter().copied().filter(|node| {
            (node.kind == crate::models::tags::NodeKind::Module
                || (node.kind == crate::models::tags::NodeKind::ModuleDeclaration
                    && node.detail_entry(crate::models::details::NodeDetailKey::INLINE_MODULE)
                        == true))
                && node.language == owner.language
                && languages::workspace_path(&node.path).0 == owner_ws
        }) {
            let declared = (module.kind == crate::models::tags::NodeKind::ModuleDeclaration)
                .then(|| self.import_state(owner.language.as_str()))
                .flatten()
                .map(|state| {
                    let hits = state.resolve_path(
                        module,
                        member,
                        &owner.qualname,
                        Some(self.index.by_qual),
                    );
                    Self::classify(hits.into_iter(), role)
                });
            let nested = || {
                self.resolve_symbol_in_node(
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
                )
            };
            if let Some(symbol) = declared
                .filter(|symbol| !matches!(symbol, Symbol::Unknown))
                .or_else(nested)
                .filter(|symbol| !matches!(symbol, Symbol::Unknown))
            {
                return Some(symbol);
            }
        }
        None
    }

    pub(super) fn resolve_receiver_access_symbol(
        &self,
        owner: &'a Node,
        head: &str,
        member: &str,
    ) -> Option<Symbol<'a>> {
        let receiver_access = languages::by_id(owner.language.as_str())
            .and_then(|profile| profile.linker().receiver_access(owner, head));
        let (associated, include_interface) =
            receiver_access.filter(|_| !owner.rebinding_names().any(|name| name == head))?;
        let mut scope = owner.qualname.as_str();
        while let Some((parent, _)) = scope.rsplit_once('.') {
            if let Some(class) = self.nodes_in_path(parent, &owner.path).find(|n| {
                n.kind == crate::models::tags::NodeKind::Class
                    || (include_interface && n.kind == crate::models::tags::NodeKind::Interface)
            }) {
                return Some(if member.is_empty() {
                    Symbol::Type(TypeTarget::Local(class))
                } else {
                    self.member(class, member, associated, owner)
                });
            }
            scope = parent;
        }
        None
    }

    fn resolve_imported_node_targets(
        &self,
        owner: &'a Node,
        targets: &[&'a Node],
        member: &str,
        role: SymbolRole,
        lookup_key: &mut String,
    ) -> Symbol<'a> {
        if member.is_empty() {
            return Self::classify(targets.iter().copied(), role);
        }
        if let Some(result) = languages::by_id(owner.language.as_str()).and_then(|profile| {
            profile
                .linker()
                .imported_member_path(self, owner, targets, member, role)
        }) {
            return result;
        }
        if matches!(role, SymbolRole::Callable) {
            if let [target] = targets {
                if matches!(
                    target.kind.as_str(),
                    "class" | "struct" | "enum" | "interface"
                ) {
                    return self.member(target, member, true, owner);
                }
            }
        }
        let mut nodes = Vec::new();
        for target in targets {
            if target.kind == crate::models::tags::NodeKind::Module
                && languages::by_id(target.language.as_str())
                    .is_some_and(|profile| profile.linker().uses_module_exports())
            {
                let (export, rest) = member.split_once('.').unwrap_or((member, ""));
                let Some(exported) = self
                    .index
                    .package_exports
                    .get(target.language.as_str())
                    .and_then(|exports| {
                        self.lookup_path(target.path.as_str())
                            .and_then(|path| exports.get(&path))
                    })
                    .and_then(|exports| {
                        self.lookup_symbol(export)
                            .and_then(|name| exports.get(&name))
                    })
                else {
                    continue;
                };
                let Some(exported) = exported else {
                    return Symbol::Ambiguous;
                };
                if rest.is_empty() {
                    nodes.push(*exported);
                } else if targets.len() == 1
                    && matches!(role, SymbolRole::Callable)
                    && matches!(exported.kind.as_str(), "class" | "interface")
                {
                    return self.member(exported, rest, true, owner);
                }
                continue;
            }
            nodes.extend(
                self.index
                    .by_qual
                    .get(super::super::qualified(
                        lookup_key,
                        &target.qualname,
                        member,
                    ))
                    .into_iter()
                    .flatten()
                    .copied()
                    .filter(|node| node.path == target.path),
            );
        }
        Self::classify(nodes.into_iter(), role)
    }

    fn resolve_imported_symbol_in_scope(
        &self,
        owner: &'a Node,
        query: &NameQuery<'_>,
        import: &Imported<'a>,
        lookup_key: &mut String,
    ) -> Symbol<'a> {
        let NameQuery {
            scope,
            name,
            head,
            member,
            at,
            role,
        } = *query;
        let imported_at = match import {
            Imported::Nodes(_, position, _) | Imported::External(_, position, _, _) => {
                Some(*position)
            }
            Imported::Unknown => None,
        };
        if let Some(imported_at) = imported_at {
            let local = self
                .index
                .by_qual
                .get(super::super::qualified(lookup_key, scope, name))
                .into_iter()
                .flatten()
                .copied()
                .filter(|candidate| {
                    candidate.path == owner.path
                        && SourcePosition {
                            line: candidate.line,
                            column: candidate.column(),
                        } > imported_at
                        && Self::visible(owner, candidate, at, role)
                });
            if local.clone().next().is_some() {
                return Self::classify(local, role);
            }
        }
        let type_only = match import {
            Imported::Nodes(_, _, type_only) => *type_only,
            Imported::External(_, _, reference, _) => matches!(
                reference.receiver_hint.as_ref(),
                Some(ReceiverHint::TypeOnlyImport)
            ),
            Imported::Unknown => false,
        };
        if type_only && matches!(role, SymbolRole::Callable | SymbolRole::Constructor) {
            return Symbol::Unknown;
        }
        match import {
            Imported::Nodes(targets, position, _)
                if *position <= at
                    || languages::by_id(owner.language.as_str()).is_some_and(|profile| {
                        profile.linker().import_visible_before_position(owner)
                    }) =>
            {
                self.resolve_imported_node_targets(owner, targets, member, role, lookup_key)
            }
            Imported::External(module, position, reference, _) if *position <= at => {
                if let Some(symbol) =
                    languages::by_id(owner.language.as_str()).and_then(|profile| {
                        profile.linker().external_import_type(
                            owner,
                            module,
                            reference,
                            (head, member),
                            role,
                            position.line,
                        )
                    })
                {
                    return symbol;
                }
                let matched = self
                    .lookup_path(&owner.path)
                    .and_then(|path| self.receiver_types.get(&path))
                    .into_iter()
                    .flat_map(|receivers| receivers.iter())
                    .find(|receiver| {
                        matches!(role, SymbolRole::Type)
                            && receiver.module.as_deref() == Some(module)
                            && receiver.export.as_deref().is_some_and(|export| {
                                (reference.expression == export && member.is_empty())
                                    || (reference.expression == *module && member == export)
                            })
                    });
                Symbol::Type(TypeTarget::External {
                    module: matched.map_or_else(|| module.clone(), |r| r.name.clone()),
                    import_line: position.line,
                })
            }
            _ => Symbol::Unknown,
        }
    }

    pub(super) fn resolve_symbol_in_node(
        &self,
        owner: &'a Node,
        node: &'a Node,
        query: &NameQuery<'_>,
        lookup_key: &mut String,
    ) -> Option<Symbol<'a>> {
        let NameQuery { head, at, .. } = *query;
        if self.import_states.values().any(|state| {
            state.tracks_binding(node, head) && !state.admits_binding(node, head, owner, at)
        }) {
            return Some(Symbol::Unknown);
        }
        if (node.rebinding_names().any(|n| n == head) || self.node_has_rebinding(node, head))
            && !self.admits_commonjs_binding(node, head, owner, at)
        {
            return Some(Symbol::Unknown);
        }
        let import = self
            .lookup_symbol(&node.id)
            .and_then(|node_id| self.imports.get(&node_id))
            .and_then(|aliases| self.lookup_symbol(head).and_then(|head| aliases.get(&head)))?;
        Some(self.resolve_imported_symbol_in_scope(owner, query, import, lookup_key))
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
