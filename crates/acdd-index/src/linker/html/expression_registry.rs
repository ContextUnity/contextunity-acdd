use super::templates::{Match, TemplateRegistry};
use crate::languages;
use crate::languages::manifests::syntax::RuleProvenance;
use crate::linker::{resolution::input::ResolutionInput, semantic_context, value_flow};
use crate::models::{compact_graph::CompactGraph as Graph, Node, Reference};
use acdd_core::contracts::facts::UnresolvedReason;
use hashbrown::HashMap;

/// Combine configured registries without replacing the existing library/builtin
/// fallback when no scoped registration claims this occurrence.
pub(in crate::linker) fn registry_symbol<'a>(
    owner: &'a Node,
    kind: &str,
    name: &str,
    rules: &[&languages::manifests::syntax::SyntaxRule],
    context: &semantic_context::Context<'a>,
) -> Option<(value_flow::Symbol<'a>, String)> {
    use value_flow::Symbol;
    let mut selected: Option<Symbol<'a>> = None;
    let mut provenance = String::new();
    for rule in rules {
        let languages::manifests::syntax::SyntaxOperation::NamedBinding { domain, .. } =
            &rule.operation
        else {
            continue;
        };
        let Some(symbol) = context.template_named_target(owner, domain, name, kind) else {
            continue;
        };
        provenance.push_str(&rule.provenance().to_string());
        selected = Some(match (selected, symbol) {
            (Some(Symbol::Ambiguous), _) | (_, Symbol::Ambiguous) => Symbol::Ambiguous,
            (Some(Symbol::Unknown), _) | (_, Symbol::Unknown) => Symbol::Unknown,
            (Some(Symbol::Callable(previous)), Symbol::Callable(next))
                if previous.id != next.id =>
            {
                Symbol::Ambiguous
            }
            (_, symbol) => symbol,
        });
    }
    selected.map(|symbol| (symbol, provenance))
}

struct TemplateFile<'a> {
    module: &'a Node,
    variables: HashMap<&'a str, Vec<&'a Node>>,
    macros: HashMap<&'a str, Vec<&'a Node>>,
    imports: Vec<&'a Reference>,
}

pub(in crate::linker) struct ExpressionRegistry<'a> {
    files: HashMap<&'a str, TemplateFile<'a>>,
}

impl<'a> ExpressionRegistry<'a> {
    pub(in crate::linker) fn build(all: &'a dyn crate::FactsLookup) -> Self {
        let mut files = HashMap::new();
        for (path, facts) in all.iter_facts() {
            let Some(module) = facts.nodes.iter().find(|node| {
                node.kind == crate::models::tags::NodeKind::Module
                    && node.language == crate::models::tags::LanguageId::Html
            }) else {
                continue;
            };
            let mut variables: HashMap<&str, Vec<&Node>> = HashMap::new();
            let mut macros: HashMap<&str, Vec<&Node>> = HashMap::new();
            for node in &facts.nodes {
                match (
                    node.kind.as_str(),
                    node.detail_entry(crate::models::details::NodeDetailKey::TEMPLATE_BINDING)
                        .as_str(),
                ) {
                    ("variable", Some("variable")) => {
                        variables.entry(&node.name).or_default().push(node)
                    }
                    ("function", Some("function")) => {
                        macros.entry(&node.name).or_default().push(node)
                    }
                    _ => {}
                }
            }
            let imports = facts
                .references
                .iter()
                .filter(|reference| reference.kind == "template_bindings")
                .collect();
            files.insert(
                path,
                TemplateFile {
                    module,
                    variables,
                    macros,
                    imports,
                },
            );
        }
        Self { files }
    }

    pub(in crate::linker) fn resolve_with_context(
        &self,
        owner: &str,
        reference: &Reference,
        context: &languages::LanguageContext,
    ) -> Match<'a> {
        let Some(file) = self.files.get(owner) else {
            return Match::Missing;
        };
        if let Some(name) = reference.expression.strip_prefix("template.variable.") {
            return Self::resolve_template_variable(
                file.module,
                &file.variables,
                name,
                reference.line,
            );
        }
        let Some(callee) = reference.expression.strip_prefix("template.macro.") else {
            return Match::Missing;
        };
        let (alias, selected_name) = callee
            .split_once('.')
            .map_or((callee, None), |(alias, name)| (alias, Some(name)));
        let mut selected: Option<(&Node, &Node)> = None;
        if selected_name.is_none() {
            if let Some(macros) = file.macros.get(alias) {
                for symbol in macros
                    .iter()
                    .copied()
                    .filter(|node| node.line < reference.line)
                {
                    if selected.is_some() {
                        return Match::Ambiguous;
                    }
                    selected = Some((file.module, symbol));
                }
            }
        }
        for import in
            file.imports.iter().copied().filter(|import| {
                import.line < reference.line && import.alias.as_deref() == Some(alias)
            })
        {
            let Some(target) = import.module.as_deref().and_then(|target| {
                languages::markup::html::local_template_target(owner, target, context)
            }) else {
                continue;
            };
            let Some(provider) = self.files.get(target.as_str()) else {
                continue;
            };
            let macro_name = match selected_name {
                Some(name) if import.expression == "*" => name,
                None if import.expression != "*" => import.expression.as_str(),
                _ => continue,
            };
            let Some(macros) = provider.macros.get(macro_name) else {
                continue;
            };
            if macros.len() != 1 {
                return Match::Ambiguous;
            }
            let symbol = macros[0];
            if selected.is_some_and(|(_, existing)| existing.id != symbol.id) {
                return Match::Ambiguous;
            }
            selected = Some((provider.module, symbol));
        }
        selected.map_or(Match::Missing, |(module, symbol)| Match::Unique {
            module,
            symbol,
            origin: None,
        })
    }

    fn resolve_template_variable(
        module: &'a Node,
        variables: &HashMap<&'a str, Vec<&'a Node>>,
        name: &str,
        line: usize,
    ) -> Match<'a> {
        let Some(bindings) = variables.get(name) else {
            return Match::Missing;
        };
        let mut latest: Option<&Node> = None;
        for node in bindings.iter().copied().filter(|node| node.line < line) {
            if latest.is_some_and(|previous| previous.line == node.line) {
                return Match::Ambiguous;
            }
            if latest.is_none_or(|previous| previous.line < node.line) {
                latest = Some(node);
            }
        }
        latest.map_or(Match::Missing, |symbol| Match::Unique {
            module,
            symbol,
            origin: None,
        })
    }
}

pub(in crate::linker) fn resolve_reference(
    input: &ResolutionInput<'_>,
    templates: &TemplateRegistry<'_>,
    path: &str,
    loads: &[&Reference],
    registry_rules: &[&languages::manifests::syntax::SyntaxRule],
    reference: &Reference,
    graph: &mut Graph,
) -> bool {
    if reference.kind != "references"
        || !input
            .profiles
            .get(path)
            .is_some_and(|profile| profile.id() == "html")
    {
        return false;
    }
    if reference.expression.starts_with("template.variable.")
        || reference.expression.starts_with("template.macro.")
    {
        return true;
    }
    let Some((kind, name)) = reference
        .expression
        .strip_prefix("template.tag.")
        .map(|name| ("tag", name))
        .or_else(|| {
            reference
                .expression
                .strip_prefix("template.filter.")
                .map(|name| ("filter", name))
        })
    else {
        return false;
    };
    if let Some(owner) = input
        .interner
        .lookup_node(input.by_id, reference.source.as_str())
    {
        if let Some((symbol, provenance)) =
            registry_symbol(owner, kind, name, registry_rules, input.semantic_context)
        {
            let (status, reason, evidence) = match symbol {
                value_flow::Symbol::Callable(target) => {
                    graph.push_edge(
                        path,
                        reference.source.clone(),
                        target.id.clone(),
                        crate::models::tags::EdgeKind::References,
                        reference.line,
                        format!(
                            "configured template {kind} from {}{provenance}",
                            target.path
                        ),
                    );
                    (
                        "resolved",
                        UnresolvedReason::Unclassified,
                        format!(
                            "configured template {kind} registered in {}{provenance}",
                            target.path
                        ),
                    )
                }
                value_flow::Symbol::Ambiguous => (
                    "ambiguous",
                    UnresolvedReason::Unclassified,
                    format!("configured template {kind} {name} has multiple providers{provenance}"),
                ),
                _ => ("unresolved", UnresolvedReason::AnalysisGap, name.to_owned()),
            };
            graph.reference_coverage_reason(path, reference, status, reason, evidence.into());
            return true;
        }
    }
    match templates.symbol(
        path,
        loads,
        reference,
        kind,
        name,
        input.dependency_registry,
    ) {
        Match::Unique {
            module,
            symbol,
            origin,
        } => {
            let provenance = origin
                .as_ref()
                .map(|origin| RuleProvenance::of(origin).to_string())
                .unwrap_or_default();
            graph.push_edge(
                path,
                reference.source.clone(),
                symbol.id.clone(),
                crate::models::tags::EdgeKind::References,
                reference.line,
                format!(
                    "template {kind} from {} via {}{provenance}",
                    symbol.path, module.path
                ),
            );
            graph.reference_coverage(
                path,
                reference,
                "resolved",
                format!("template {kind} registered in {}{provenance}", symbol.path).into(),
            );
            true
        }
        Match::Ambiguous => {
            graph.reference_coverage(
                path,
                reference,
                "ambiguous",
                format!("template {kind} {name} has multiple registered providers").into(),
            );
            true
        }
        Match::Missing => false,
    }
}
