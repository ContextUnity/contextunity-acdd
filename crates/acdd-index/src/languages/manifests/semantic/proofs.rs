use crate::languages::manifests::projections::Api;
use crate::models::{Facts, Node, ReceiverHint};
use crate::semantic::SourcePosition;
use crate::semantic::{ValueExpr, ValueFlowFacts};
use crate::typed_facts::FlowStore;

fn has_name(node: &Node, field: &str, name: &str) -> bool {
    match field {
        "bindings" => node.binding_names().any(|binding| binding == name),
        "rebindings" => node.rebinding_names().any(|binding| binding == name),
        _ => node
            .detail_entry(field)
            .as_array()
            .is_some_and(|names| names.iter().any(|value| value.as_str() == Some(name))),
    }
}

pub(crate) fn lexical_scopes<'a>(owner: &'a Node, facts: &'a Facts) -> Vec<&'a Node> {
    let mut scopes: Vec<_> = facts
        .nodes
        .iter()
        .filter(|node| {
            node.id == owner.id
                || node.kind == crate::models::tags::NodeKind::Module
                || (owner
                    .qualname
                    .strip_prefix(&node.qualname)
                    .is_some_and(|suffix| suffix.starts_with('.'))
                    && node.has_binding_names())
        })
        .collect();
    scopes.sort_unstable_by_key(|node| std::cmp::Reverse(node.qualname.len()));
    scopes
}

fn import_binds(reference: &crate::models::Reference, scope: &Node, name: &str) -> bool {
    reference.source == scope.id
        && reference.kind == "imports"
        && reference.alias.as_deref().unwrap_or(&reference.expression) == name
}

pub(crate) fn unshadowed(scopes: &[&Node], name: &str, facts: &Facts) -> bool {
    !scopes.iter().any(|scope| {
        has_name(scope, "bindings", name)
            || has_name(scope, "rebindings", name)
            || facts
                .references
                .iter()
                .any(|reference| import_binds(reference, scope, name))
    })
}

pub(crate) fn unique_initializer<'a>(
    flow: &'a ValueFlowFacts,
    name: &str,
) -> Option<(
    &'a crate::semantic::BindingFact,
    &'a crate::semantic::BindingFact,
)> {
    let writes: Vec<_> = flow
        .bindings
        .iter()
        .filter(|write| write.name == name)
        .collect();
    let [first, second] = writes.as_slice() else {
        return None;
    };
    if first.conditional || second.conditional {
        return None;
    }
    let (declaration, initializer) = match (&first.value, &second.value) {
        (ValueExpr::Unknown, value) if !matches!(value, ValueExpr::Unknown) => (*first, *second),
        (value, ValueExpr::Unknown) if !matches!(value, ValueExpr::Unknown) => (*second, *first),
        _ => return None,
    };
    (declaration.position < initializer.position).then_some((declaration, initializer))
}

pub(crate) fn api_proven(
    api: &Api,
    callee: &str,
    owner: &Node,
    position: SourcePosition,
    facts: &Facts,
    flows: &FlowStore,
    file_import_mask: u64,
) -> bool {
    let scopes = lexical_scopes(owner, facts);
    match api {
        Api::Global { name } => callee == name && unshadowed(&scopes, name, facts),
        Api::GlobalMember { receiver, member } => {
            let Some(actual) = callee
                .strip_suffix(member.as_str())
                .and_then(|head| head.strip_suffix('.'))
            else {
                return false;
            };
            let root = receiver.split('.').next().expect("validated receiver");
            if !unshadowed(&scopes, root, facts) {
                return false;
            }
            if actual == receiver {
                return true;
            }
            if actual.contains('.') {
                return false;
            }
            let Some(scope) = scopes
                .iter()
                .find(|scope| has_name(scope, "bindings", actual))
            else {
                return false;
            };
            let Some(flow) = flows.get(scope) else {
                return false;
            };
            let Some((_, binding)) = unique_initializer(flow, actual) else {
                return false;
            };
            if binding.position >= position {
                return false;
            }
            match &binding.value {
                ValueExpr::Alias { name } => name == receiver,
                ValueExpr::Field {
                    receiver: base,
                    member,
                } => {
                    receiver
                        .strip_prefix(base.as_str())
                        .and_then(|tail| tail.strip_prefix('.'))
                        == Some(member.as_str())
                }
                _ => false,
            }
        }
        Api::Imported { module, export } => {
            let required_mask = crate::interner::LinkerInterner::package_mask(module);
            if file_import_mask & required_mask != required_mask {
                return false;
            }
            let (alias, member) = callee
                .split_once('.')
                .map_or((callee, None), |(alias, member)| (alias, Some(member)));
            let Some(scope) = scopes.iter().find(|scope| {
                has_name(scope, "bindings", alias)
                    || facts
                        .references
                        .iter()
                        .any(|reference| import_binds(reference, scope, alias))
            }) else {
                return false;
            };
            if has_name(scope, "rebindings", alias) {
                return false;
            }
            let mut imports = facts
                .references
                .iter()
                .filter(|reference| import_binds(reference, scope, alias));
            let Some(import) = imports.next() else {
                return false;
            };
            imports.next().is_none()
                && import.module.as_deref() == Some(module)
                && !matches!(import.receiver_hint, Some(ReceiverHint::TypeOnlyImport))
                && match member {
                    None => import.expression == *export,
                    Some(member) => import.expression == "*" && member == export,
                }
        }
        Api::ConstructedMember { .. } => false,
    }
}
