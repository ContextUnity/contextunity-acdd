pub mod value_flow_core;

#[cfg(any(feature = "lang-csharp", feature = "lang-php"))]
pub(in crate::languages) fn parse_namespace_line(source: &str) -> Option<&str> {
    for line in source.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed
            .strip_prefix("namespace")
            .filter(|rest| rest.chars().next().is_some_and(char::is_whitespace))
        {
            let ns = rest.trim().trim_end_matches([';', '{']).trim();
            if !ns.is_empty() && !ns.chars().any(char::is_whitespace) {
                return Some(ns);
            }
        }
    }
    None
}

#[cfg(any(feature = "lang-c", feature = "lang-cpp"))]
pub(crate) mod c_family;

#[cfg(any(
    feature = "lang-c",
    feature = "lang-cpp",
    feature = "lang-csharp",
    feature = "lang-java",
    feature = "lang-kotlin",
    feature = "lang-php",
    feature = "lang-ruby"
))]
mod shared {
    use crate::ast::syntax::{text, ScopeBindings};
    use crate::languages::profile::language_profile::LanguageProfile;
    use std::collections::BTreeSet;
    use tree_sitter::Node as Syntax;

    pub(in crate::languages) fn child<'tree>(
        node: Syntax<'tree>,
        kinds: &[&str],
    ) -> Option<Syntax<'tree>> {
        let mut cursor = node.walk();
        let found = node
            .named_children(&mut cursor)
            .find(|n| kinds.contains(&n.kind()));
        found
    }

    #[cfg(any(feature = "lang-java", feature = "lang-kotlin", feature = "lang-php"))]
    pub(in crate::languages) fn named<'a>(
        node: Syntax<'_>,
        source: &'a str,
        kinds: &[&str],
    ) -> Option<&'a str> {
        child(node, kinds).map(|n| text(n, source))
    }

    pub(in crate::languages) fn declarator(node: Syntax<'_>) -> Syntax<'_> {
        let mut current = node;
        while let Some(inner) = current.child_by_field_name("declarator").or_else(|| {
            (current.kind() == "parenthesized_declarator")
                .then(|| current.named_child(0))
                .flatten()
        }) {
            current = inner;
        }
        current
    }

    pub(in crate::languages) fn bindings(
        profile: &dyn LanguageProfile,
        root: Syntax<'_>,
        source: &str,
        parameters: &[&str],
        locals: &[&str],
    ) -> ScopeBindings {
        let mut bound = BTreeSet::new();
        let mut rebindings = BTreeSet::new();
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            if node != root && profile.symbol(node).is_some() {
                continue;
            }
            let parameter = parameters.contains(&node.kind());
            if parameter || locals.contains(&node.kind()) {
                let mut cursor = node.walk();
                let mut names: Vec<_> = node
                    .children_by_field_name("declarator", &mut cursor)
                    .map(declarator)
                    .collect();
                if names.is_empty() {
                    names.extend(
                        node.child_by_field_name("name")
                            .or_else(|| node.child_by_field_name("left"))
                            .or_else(|| {
                                child(node, &["simple_identifier", "identifier", "variable_name"])
                            }),
                    );
                }
                for name in names {
                    let name = text(name, source).to_owned();
                    bound.insert(name.clone());
                    if !parameter {
                        rebindings.insert(name);
                    }
                }
            }
            let mut c = node.walk();
            stack.extend(node.named_children(&mut c));
        }
        ScopeBindings {
            all: bound.into_iter().collect(),
            rebindings: rebindings.into_iter().collect(),
        }
    }
}

#[cfg(any(
    feature = "lang-c",
    feature = "lang-cpp",
    feature = "lang-csharp",
    feature = "lang-java",
    feature = "lang-kotlin",
    feature = "lang-php",
    feature = "lang-ruby"
))]
pub(super) use shared::*;
