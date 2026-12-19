use super::syntax::{text, ScopeBindings, Syntax};
use super::walk::{advance_cursor, walk_in_order, BitStack};
use crate::languages::types::{BindingLhsRule, BindingRule, CompiledSyntaxGrammar, KindFlag};
use std::collections::HashSet;

pub(crate) fn walk_pattern_skip_type<'tree>(
    pattern: Syntax<'tree>,
    syntax: &CompiledSyntaxGrammar,
    mut emit: impl FnMut(Syntax<'tree>),
) {
    if syntax
        .classify(pattern.kind_id())
        .and_then(|k| k.binding_rule())
        == Some(BindingRule::Ident)
    {
        emit(pattern);
        return;
    }
    let mut cursor = pattern.walk();
    loop {
        let node = cursor.node();
        let descend = if cursor.field_name() == Some("type") {
            false
        } else {
            match syntax
                .classify(node.kind_id())
                .and_then(|k| k.binding_rule())
            {
                Some(BindingRule::Ident) => {
                    emit(node);
                    false
                }
                Some(
                    BindingRule::PatternSkipType
                    | BindingRule::PatternSkipTypeInner
                    | BindingRule::Container,
                ) => true,
                _ => false,
            }
        };
        if !advance_cursor(&mut cursor, descend) {
            return;
        }
    }
}

pub(crate) struct BindingCollector<'source, 'tree> {
    source: &'source str,
    syntax: Option<std::sync::Arc<CompiledSyntaxGrammar>>,
    body: Option<Syntax<'tree>>,
    states: BitStack,
    params: HashSet<&'source str>,
    names: HashSet<&'source str>,
}

fn find_ident_child<'tree>(
    node: Syntax<'tree>,
    syntax: &CompiledSyntaxGrammar,
) -> Option<Syntax<'tree>> {
    let mut c = node.walk();
    let found = node.named_children(&mut c).find(|child| {
        syntax
            .classify(child.kind_id())
            .and_then(|k| k.binding_rule())
            == Some(BindingRule::Ident)
    });
    found
}

fn collect_parameter_bindings<'a>(
    node: Syntax<'_>,
    source: &'a str,
    syntax: &CompiledSyntaxGrammar,
    out: &mut HashSet<&'a str>,
) {
    let mut found = false;
    for field in ["name", "pattern", "declarator"] {
        let mut c = node.walk();
        for child in node.children_by_field_name(field, &mut c) {
            found = true;
            binding_names(child, source, Some(syntax), out);
        }
    }
    if found {
        return;
    }
    if let Some(child) = find_ident_child(node, syntax) {
        out.insert(text(child, source));
    }
}

pub(crate) fn binding_names<'a>(
    node: Syntax<'_>,
    source: &'a str,
    syntax: Option<&CompiledSyntaxGrammar>,
    out: &mut HashSet<&'a str>,
) {
    let Some(syntax) = syntax else {
        return;
    };
    let Some(rule) = syntax
        .classify(node.kind_id())
        .and_then(|k| k.binding_rule())
    else {
        return;
    };
    match rule {
        BindingRule::PatternSkipType => {
            walk_pattern_skip_type(node, syntax, |binding| {
                out.insert(text(binding, source));
            });
        }
        BindingRule::Ident => {
            out.insert(text(node, source));
        }
        BindingRule::Parameter => collect_parameter_bindings(node, source, syntax, out),
        BindingRule::Field(field_name) => {
            if let Some(inner) = node.child_by_field_name(field_name) {
                binding_names(inner, source, Some(syntax), out);
            }
        }
        BindingRule::FirstChild => {
            if let Some(inner) = node.named_child(0) {
                binding_names(inner, source, Some(syntax), out);
            }
        }
        BindingRule::FirstNonTypeChild => {
            if let Some(inner) = node
                .named_child(0)
                .filter(|&n| Some(n) != node.child_by_field_name("type"))
            {
                binding_names(inner, source, Some(syntax), out);
            }
        }
        BindingRule::PatternSkipTypeInner => {}
        BindingRule::Container => {
            let mut c = node.walk();
            for child in node.named_children(&mut c) {
                binding_names(child, source, Some(syntax), out);
            }
        }
    }
}

/// The identifiers a callable's parameters bind, sorted; property keys and default values bind nothing.
pub(crate) fn callable_param_bindings(
    node: Syntax<'_>,
    source: &str,
    syntax: Option<&CompiledSyntaxGrammar>,
) -> Vec<String> {
    let Some(syntax) = syntax else {
        return Vec::new();
    };
    let names = collect_callable_param_names(node, source, syntax);
    let mut names: Vec<String> = names.into_iter().map(str::to_owned).collect();
    names.sort_unstable();
    names
}

fn collect_callable_param_names<'source>(
    node: Syntax<'_>,
    source: &'source str,
    syntax: &CompiledSyntaxGrammar,
) -> HashSet<&'source str> {
    let mut param_names = HashSet::new();
    for field in ["parameters", "parameter"] {
        if let Some(parameters) = node.child_by_field_name(field) {
            binding_names(parameters, source, Some(syntax), &mut param_names);
        }
    }
    let mut decl = node.child_by_field_name("declarator");
    while let Some(current) = decl {
        if let Some(parameters) = current.child_by_field_name("parameters") {
            binding_names(parameters, source, Some(syntax), &mut param_names);
            break;
        }
        decl = current.child_by_field_name("declarator");
    }
    let mut c = node.walk();
    for child in node
        .named_children(&mut c)
        .filter(|n| syntax.has_flag(n.kind_id(), KindFlag::ParamListChild))
    {
        binding_names(child, source, Some(syntax), &mut param_names);
    }
    param_names
}

impl<'source, 'tree> BindingCollector<'source, 'tree> {
    pub(crate) fn new_with_syntax(
        node: Syntax<'tree>,
        source: &'source str,
        syntax: Option<std::sync::Arc<CompiledSyntaxGrammar>>,
    ) -> Self {
        let Some(syntax_ref) = syntax.as_deref() else {
            return Self {
                source,
                syntax: None,
                body: None,
                states: BitStack::new(),
                params: Default::default(),
                names: Default::default(),
            };
        };
        let entry = syntax_ref.classify(node.kind_id());
        let is_callable = entry.is_some_and(|k| k.is_callable_scope());
        let is_module = entry.is_some_and(|k| {
            k.has_flag(KindFlag::ModuleScope) || k.has_flag(KindFlag::ClassBindingScope)
        });
        if !is_callable && !is_module {
            return Self {
                source,
                syntax,
                body: None,
                states: BitStack::new(),
                params: Default::default(),
                names: Default::default(),
            };
        }
        let params = if is_callable {
            collect_callable_param_names(node, source, syntax_ref)
        } else {
            HashSet::new()
        };
        let body = node
            .child_by_field_name("body")
            .or_else(|| is_module.then_some(node));
        Self {
            source,
            syntax,
            body,
            states: BitStack::new(),
            params,
            names: Default::default(),
        }
    }

    pub(crate) fn enter(&mut self, n: Syntax<'tree>) {
        let Some(syntax) = self.syntax.as_deref() else {
            self.states.push(false);
            return;
        };
        let source = self.source;
        let kind_id = n.kind_id();
        let active = self.body == Some(n)
            || (self.states.last().unwrap_or(false) && !binding_scope_kind(Some(syntax), kind_id));
        self.states.push(active);
        if !active {
            return;
        }
        let Some(lhs_rule) = syntax.classify(kind_id).and_then(|k| k.binding_lhs()) else {
            return;
        };
        let lhs = match lhs_rule {
            BindingLhsRule::Field(field_name) => n.child_by_field_name(field_name),
            BindingLhsRule::Declarator { fallback_ident } => n
                .child_by_field_name("name")
                .or_else(|| n.child_by_field_name("pattern"))
                .or_else(|| n.child_by_field_name("declarator"))
                .or_else(|| {
                    fallback_ident
                        .then(|| find_ident_child(n, syntax))
                        .flatten()
                }),
            BindingLhsRule::FirstIdent => find_ident_child(n, syntax),
            BindingLhsRule::AllChildren => {
                let mut c = n.walk();
                for child in n.named_children(&mut c) {
                    binding_names(child, source, Some(syntax), &mut self.names);
                }
                None
            }
        };
        if let Some(lhs) = lhs {
            let callable = n
                .child_by_field_name("value")
                .or_else(|| n.child_by_field_name("right"))
                .is_some_and(|rhs| syntax.has_flag(rhs.kind_id(), KindFlag::CallableValue));
            if !callable {
                binding_names(lhs, source, Some(syntax), &mut self.names);
            }
        }
    }

    pub(crate) fn exit(&mut self) {
        self.states.pop();
    }

    pub(crate) fn finish(self) -> ScopeBindings {
        let mut rebindings: Vec<String> = self.names.into_iter().map(str::to_owned).collect();
        rebindings.sort_unstable();
        let mut all: Vec<String> = self
            .params
            .into_iter()
            .map(str::to_owned)
            .chain(rebindings.iter().cloned())
            .collect();
        all.sort_unstable();
        all.dedup();
        ScopeBindings { all, rebindings }
    }
}

pub(crate) fn binding_scope_kind(syntax: Option<&CompiledSyntaxGrammar>, kind_id: u16) -> bool {
    syntax.is_some_and(|s| s.classify(kind_id).is_some_and(|k| k.is_binding_scope()))
}

/// Extracts scope bindings for a syntax node using its profile's compiled grammar table.
pub(crate) fn scope_bindings(
    node: Syntax<'_>,
    source: &str,
    syntax: Option<std::sync::Arc<CompiledSyntaxGrammar>>,
) -> ScopeBindings {
    let mut collector = BindingCollector::new_with_syntax(node, source, syntax);
    walk_in_order(node, false, &mut |node, entering| {
        if entering {
            collector.enter(node);
        } else {
            collector.exit();
        }
    });
    collector.finish()
}
