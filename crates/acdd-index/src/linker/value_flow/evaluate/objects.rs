//! Object literals, typed as the callables their members declare.

use super::super::types::{Definitions, SemanticResolver, Symbol, SymbolRole, TypeTarget};
use crate::models::Node;
use crate::semantic::types::primitives::{ObjectMember, SourcePosition};
use hashbrown::HashMap;
use std::sync::Arc;

pub(super) fn evaluate_object<'a>(
    owner: &'a Node,
    members: &[ObjectMember],
    builtin_guard: bool,
    at: SourcePosition,
    resolver: &impl SemanticResolver<'a>,
    definitions: Option<&Definitions<'a>>,
) -> TypeTarget<'a> {
    if builtin_guard
        && !matches!(
            resolver.resolve_symbol(owner, "Object", at, SymbolRole::Type),
            Symbol::Type(TypeTarget::Builtin(name)) if name == "Object"
        )
    {
        return TypeTarget::Unknown;
    }
    let Some(definitions) = definitions else {
        return TypeTarget::Unknown;
    };
    let mut resolved = HashMap::new();
    for member in members {
        let Some([node]) = definitions
            .get(&(owner.path.as_str(), member.position))
            .map(Vec::as_slice)
        else {
            // A data member declares no symbol; it stays absent from the member map.
            continue;
        };
        if !matches!(node.kind.as_str(), "function" | "method" | "field")
            || resolved.contains_key(&member.name)
        {
            return TypeTarget::Unknown;
        }
        resolved.insert(member.name.clone(), *node);
    }
    TypeTarget::Object(Arc::new(resolved))
}
