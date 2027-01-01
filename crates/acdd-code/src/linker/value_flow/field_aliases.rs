//! Field-receiver fallback and module/class alias resolution helpers for [`ValueFlowIndex`].

use super::evaluate::third_party_origin;
use super::lookup::IndexAccess;
use super::types::{symbol_type, ReadTrace, SemanticResolver, Symbol, SymbolRole, TypeTarget};
use crate::models::Node;
use crate::semantic::types::{model::ValueExpr, primitives::SourcePosition};

impl<'a> dyn IndexAccess<'a> + 'a {
    /// The value bound to `name`, else the third-party namespace imported under it
    /// (`require('pkg')` and `import pkg` leave no local value entry).
    pub(super) fn named_receiver(
        &self,
        owner: &'a Node,
        name: &str,
        at: SourcePosition,
        resolver: &impl SemanticResolver<'a>,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> Option<TypeTarget<'a>> {
        self.value_expression(owner, name, at, resolver, trace)
            .filter(|value| !matches!(value, TypeTarget::Unknown))
            .cloned()
            .or_else(|| {
                let imported =
                    symbol_type(resolver.resolve_symbol(owner, name, at, SymbolRole::Type));
                third_party_origin(owner, &imported)
            })
    }

    pub(super) fn resolve_fallback_member_receiver(
        &self,
        owner: &'a Node,
        receiver_expr: &ValueExpr,
        at: SourcePosition,
        resolver: &impl SemanticResolver<'a>,
        trace: Option<&ReadTrace<'a, '_>>,
    ) -> TypeTarget<'a> {
        let ValueExpr::Alias { name } = receiver_expr else {
            return TypeTarget::Unknown;
        };
        let is_unrebound_receiver = owner
            .detail_entry(crate::models::details::NodeDetailKey::RECEIVER_NAME)
            .as_str()
            == Some(name.as_str())
            && !owner.rebinding_names().any(|r| r == name.as_str());
        let is_unbound_class = self.lookup(owner, name, at, trace).is_none();
        if !is_unrebound_receiver && !is_unbound_class {
            return TypeTarget::Unknown;
        }
        let target = symbol_type(resolver.resolve_symbol(owner, name, at, SymbolRole::Type));
        if is_unrebound_receiver
            || matches!(
                target,
                TypeTarget::Local(node) if node.kind == crate::models::tags::NodeKind::Class
            )
        {
            target
        } else {
            TypeTarget::Unknown
        }
    }

    pub(super) fn resolve_field_receiver_type(
        &self,
        owner: &'a Node,
        receiver: &str,
        at: SourcePosition,
        resolver: &impl SemanticResolver<'a>,
        trace: Option<&ReadTrace<'a, '_>>,
        binding: Option<&TypeTarget<'a>>,
    ) -> TypeTarget<'a> {
        if let Some(bound) = binding {
            return bound.clone();
        }
        if receiver.contains('.') {
            if let Some(target) = self.value_expression(owner, receiver, at, resolver, trace) {
                return target.clone();
            }
        }
        symbol_type(resolver.resolve_symbol(owner, receiver, at, SymbolRole::Type))
    }

    pub(super) fn resolve_unbound_field_target(
        owner: &'a Node,
        receiver: &str,
        member: &str,
        receiver_type: &TypeTarget<'a>,
        at: SourcePosition,
        resolver: &impl SemanticResolver<'a>,
    ) -> Option<TypeTarget<'a>> {
        if let Some(aliased) =
            Self::resolve_field_receiver_alias(owner, receiver, member, receiver_type, at, resolver)
        {
            return Some(aliased);
        }
        if receiver.contains('.') {
            return None;
        }
        let TypeTarget::Local(node) = receiver_type else {
            return None;
        };
        if !matches!(
            node.kind.as_str(),
            "class" | "struct" | "interface" | "enum"
        ) {
            return None;
        }
        Some(
            match resolver.resolve_symbol(
                owner,
                &format!("{receiver}.{member}"),
                at,
                SymbolRole::Callable,
            ) {
                Symbol::Callable(node) => TypeTarget::Callable(node),
                _ => TypeTarget::Unknown,
            },
        )
    }

    fn resolve_field_receiver_alias(
        owner: &'a Node,
        receiver: &str,
        member: &str,
        receiver_type: &TypeTarget<'a>,
        at: SourcePosition,
        resolver: &impl SemanticResolver<'a>,
    ) -> Option<TypeTarget<'a>> {
        if let TypeTarget::Local(module_node) = receiver_type {
            if module_node.kind == crate::models::tags::NodeKind::Module {
                return Self::resolve_module_alias_member(module_node, member, at, resolver);
            }
        }
        if !receiver.contains('.') && matches!(receiver_type, TypeTarget::Unknown) {
            return Self::resolve_qualified_class_alias(owner, receiver, member, at, resolver);
        }
        None
    }

    fn resolve_module_alias_member(
        module_node: &'a Node,
        member: &str,
        at: SourcePosition,
        resolver: &impl SemanticResolver<'a>,
    ) -> Option<TypeTarget<'a>> {
        if let Symbol::Type(TypeTarget::Local(class)) =
            resolver.resolve_symbol(module_node, member, at, SymbolRole::Type)
        {
            if class.kind == crate::models::tags::NodeKind::Class {
                return Some(TypeTarget::ClassType(Box::new(TypeTarget::Local(class))));
            }
        }
        if let Symbol::Callable(node) =
            resolver.resolve_symbol(module_node, member, at, SymbolRole::Callable)
        {
            return Some(TypeTarget::Callable(node));
        }
        None
    }

    fn resolve_qualified_class_alias(
        owner: &'a Node,
        receiver: &str,
        member: &str,
        at: SourcePosition,
        resolver: &impl SemanticResolver<'a>,
    ) -> Option<TypeTarget<'a>> {
        let Symbol::Type(TypeTarget::Local(class)) =
            resolver.resolve_symbol(owner, &format!("{receiver}.{member}"), at, SymbolRole::Type)
        else {
            return None;
        };
        (class.kind == crate::models::tags::NodeKind::Class)
            .then(|| TypeTarget::ClassType(Box::new(TypeTarget::Local(class))))
    }
}
