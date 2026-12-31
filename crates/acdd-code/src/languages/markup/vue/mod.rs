use crate::ast::syntax::parse_island;
use crate::languages::context::LanguageContext;
use crate::languages::manifests;
use crate::languages::profile::language_profile::{
    LanguageProfile, TreeExtractArgs, TreeExtractor,
};
use crate::languages::programming::typescript;
use crate::languages::types::{
    with_warm_parser, AstSearchCapabilities, ImportPath, LanguageFamily,
};
use crate::models::{Facts, Node, ReceiverHint};
use crate::semantic::types::model::ValueFlowFacts;
use acdd_core::contracts::facts::FileRole;
use anyhow::{Context, Result};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

mod common;
mod setup_facts;
mod template;
use common::{source_position, Position};
use setup_facts::{collect_setup_facts, RegisteredComponent, SetupFactOutputs};

struct Vue;
static VUE: Vue = Vue;
impl LanguageProfile for Vue {
    fn id(&self) -> &'static str {
        "vue"
    }
    fn parser_slot(&self, path: &str) -> &'static str {
        typescript::TYPESCRIPT.parser_slot(path)
    }
    fn flags(&self) -> crate::languages::profile::language_profile::ProfileFlags {
        use crate::languages::profile::language_profile::ProfileFlags as F;
        F::UNICODE_ESCAPES | F::IMPORT_FRONTIER
    }
    fn diagnostic_scope(&self) -> &'static str {
        "embedded JavaScript/TypeScript scripts; template and style syntax are not checked"
    }
    fn init_module_details(
        &self,
        node: crate::ast::syntax::Syntax<'_>,
        source: &str,
        offset: usize,
        file: &crate::languages::context::FileContext,
        module: &mut Node,
    ) {
        typescript::TYPESCRIPT.init_module_details(node, source, offset, file, module);
    }
    fn ast_search_capabilities(&self) -> AstSearchCapabilities {
        typescript::TYPESCRIPT.ast_search_capabilities()
    }
    fn syntax_grammar_spec(&self) -> Option<&'static crate::languages::types::SyntaxGrammarSpec> {
        typescript::TYPESCRIPT.syntax_grammar_spec()
    }
    fn syntax_grammar_spec_for_language(
        &self,
        language: &tree_sitter::Language,
    ) -> Option<&'static crate::languages::types::SyntaxGrammarSpec> {
        Some(typescript::grammar::spec_for_language(language))
    }
    fn reserved_words(&self) -> &'static [&'static str] {
        typescript::TYPESCRIPT.reserved_words()
    }
    fn manifest_filenames(&self) -> &'static [&'static str] {
        typescript::TYPESCRIPT.manifest_filenames()
    }
    fn extract_manifest_dependencies(&self, filename: &str, content: &str) -> Vec<String> {
        typescript::TYPESCRIPT.extract_manifest_dependencies(filename, content)
    }
    fn is_stdlib(&self, module: &str) -> bool {
        typescript::TYPESCRIPT.is_stdlib(module)
    }
    fn family(&self) -> LanguageFamily {
        LanguageFamily("javascript")
    }
    fn extensions(&self) -> &'static [&'static str] {
        &["vue"]
    }
    fn grammar(&self, path: &str) -> tree_sitter::Language {
        typescript::TYPESCRIPT.grammar(path)
    }
    fn symbol_kind(&self, kind: &str) -> Option<&'static str> {
        typescript::kind(kind)
    }
    fn node_prefix(&self, kind: &str) -> &'static str {
        typescript::TYPESCRIPT.node_prefix(kind)
    }
    fn module_name(&self, path: &str) -> String {
        typescript::TYPESCRIPT.module_name(path)
    }
    fn normalize_import(&self, owner: &str, module: &str) -> Option<ImportPath> {
        typescript::TYPESCRIPT.normalize_import(owner, module)
    }
    fn normalize_import_with_root(
        &self,
        root: Option<&std::path::Path>,
        owner: &str,
        module: &str,
    ) -> Option<ImportPath> {
        typescript::TYPESCRIPT.normalize_import_with_root(root, owner, module)
    }
    fn external_import(&self, module: &str) -> Option<&'static str> {
        typescript::TYPESCRIPT.external_import(module)
    }
    fn builtin(&self, name: &str) -> bool {
        typescript::TYPESCRIPT.builtin(name)
    }
    fn builtin_type(&self, name: &str) -> bool {
        typescript::TYPESCRIPT.builtin_type(name)
    }
    fn builtin_member(&self, receiver: &str, member: &str) -> bool {
        typescript::TYPESCRIPT.builtin_member(receiver, member)
    }
    fn builtin_generic(&self, receiver: &str) -> bool {
        typescript::TYPESCRIPT.builtin_generic(receiver)
    }

    fn finish(&self, facts: &mut Facts) {
        typescript::TYPESCRIPT.finish(facts);
        if !facts.nodes.iter().any(|node| {
            *node.detail_entry(crate::models::details::NodeDetailKey::DEFAULT_EXPORT) == true
        }) {
            if let Some(module) = facts
                .nodes
                .iter_mut()
                .find(|node| node.kind == crate::models::tags::NodeKind::Module)
            {
                module.set_detail(
                    crate::models::details::NodeDetailKey::DEFAULT_EXPORT,
                    serde_json::json!(true),
                );
            }
        }
    }
}

/// Language profiles provided by this module.
pub(crate) static PROFILES: &[&dyn LanguageProfile] = &[&VUE];

/// Setup-script facts accumulated across every `<script>` block of one component.
#[derive(Default)]
struct VueSetupState {
    macro_calls: Vec<crate::semantic::types::framework_facts::ComponentMacroFact>,
    setup_callables: BTreeMap<String, (ReceiverHint, Position)>,
    duplicate_callables: HashSet<String>,
    typed_props: BTreeMap<String, BTreeMap<String, Position>>,
    duplicate_typed_props: HashSet<String>,
    typed_iterables: BTreeMap<String, crate::semantic::types::primitives::TypeExpr>,
    duplicate_typed_iterables: HashSet<String>,
    typed_slots: Vec<crate::semantic::types::framework_facts::VueSlotFact>,
    typed_slots_invalid: bool,
    typed_slot_calls: usize,
    shadowed_producers: HashSet<String>,
    setup_reassignments: HashSet<String>,
    registered_components: BTreeMap<String, RegisteredComponent>,
    duplicate_components: HashSet<String>,
    component_reassignments: HashSet<String>,
}

impl VueSetupState {
    fn outputs(&mut self) -> SetupFactOutputs<'_> {
        SetupFactOutputs {
            macro_calls: &mut self.macro_calls,
            setup_callables: &mut self.setup_callables,
            duplicate_callables: &mut self.duplicate_callables,
            typed_props: &mut self.typed_props,
            duplicate_typed_props: &mut self.duplicate_typed_props,
            typed_iterables: &mut self.typed_iterables,
            duplicate_typed_iterables: &mut self.duplicate_typed_iterables,
            typed_slots: &mut self.typed_slots,
            typed_slots_invalid: &mut self.typed_slots_invalid,
            typed_slot_calls: &mut self.typed_slot_calls,
            shadowed_producers: &mut self.shadowed_producers,
            setup_reassignments: &mut self.setup_reassignments,
            registered_components: &mut self.registered_components,
            duplicate_components: &mut self.duplicate_components,
            component_reassignments: &mut self.component_reassignments,
        }
    }
}

fn extract_vue_file_impl(
    path: &str,
    source: &str,
    module: &str,
    typed: &mut crate::semantic::typed_facts::TypedFacts,
    rules: &Arc<LanguageContext>,
    file_role: FileRole,
    tree_extract: TreeExtractor,
) -> Result<()> {
    let (facts, mut flows) = (&mut typed.facts, Some(&mut typed.flows));
    extract_file_routes(path, module, facts, rules);
    let module_id = format!("module:{path}");
    let mut rest = source;
    let mut base = 0;
    let mut setup_positions = Vec::new();
    let mut script_setup_bindings = std::collections::BTreeSet::new();
    let mut state = VueSetupState::default();
    let mut script_setup_ranges_overflowed = false;
    while let Some(start) = rest.find("<script") {
        let opening = start
            + rest[start..]
                .find('>')
                .context("unterminated Vue script tag")?
            + 1;
        let end = opening
            + rest[opening..]
                .find("</script>")
                .context("unterminated Vue script block")?;
        let tag = &rest[start..opening];
        let script = &rest[opening..end];
        let setup_script = is_setup_script_tag(tag);
        let absolute_start = base + opening;
        let start_pos = source_position(source, absolute_start);
        if setup_script && setup_positions.len() < 128 {
            let end = source_position(source, absolute_start + script.len());
            setup_positions.push((start_pos, end));
        } else if setup_script {
            script_setup_ranges_overflowed = true;
        }
        let lang = if tag.contains("lang=\"ts\"") || tag.contains("lang='ts'") {
            "typescript"
        } else {
            "javascript"
        };
        let profile: &dyn LanguageProfile = if lang == "typescript" {
            &typescript::TYPESCRIPT
        } else {
            &typescript::JAVASCRIPT
        };
        let tree = with_warm_parser(lang, profile.grammar(path), |parser| {
            parse_island(
                parser,
                script,
                absolute_start,
                tree_sitter::Point::new(start_pos.line - 1, start_pos.column),
            )
        })?
        .context("Tree-sitter parse cancelled")?;
        collect_setup_facts(
            tree.root_node(),
            source,
            setup_script,
            lang == "typescript",
            &mut state.outputs(),
            rules,
        );
        let bindings = tree_extract(
            TreeExtractArgs {
                profile,
                root: tree.root_node(),
                path,
                source,
                module,
                owner: &module_id,
                language_context: rules,
                file_role,
            },
            facts,
            flows.as_deref_mut(),
        );
        if setup_script {
            script_setup_bindings.extend(bindings.all);
        }
        base += end + 9;
        rest = &source[base..];
    }

    enrich_vue_module_flows(
        path,
        facts,
        flows.as_deref_mut(),
        &mut state,
        script_setup_ranges_overflowed,
    );

    retain_valid_vue_bindings(facts, rules, &mut state);
    template::extract(
        path,
        source,
        module,
        template::TemplateBindings {
            setup_positions: &setup_positions,
            registered_components: &state.registered_components,
            typed_iterables: &state.typed_iterables,
        },
        facts,
        flows,
    )?;
    if !script_setup_ranges_overflowed {
        annotate_vue_setup_references(
            path,
            facts,
            &setup_positions,
            &script_setup_bindings,
            &state,
        );
    }
    Ok(())
}

fn apply_vue_module_flow_facts(
    flow: &mut ValueFlowFacts,
    typed_slots: &mut Vec<crate::semantic::types::framework_facts::VueSlotFact>,
    macro_calls: &[crate::semantic::types::framework_facts::ComponentMacroFact],
) {
    for fact in typed_slots.drain(..) {
        flow.push(fact);
    }
    for fact in macro_calls {
        flow.push(fact.clone());
        flow.annotate_macro_bindings(fact);
    }
}

fn enrich_vue_module_flows(
    path: &str,
    facts: &mut Facts,
    flows: Option<&mut crate::semantic::typed_facts::FlowStore>,
    state: &mut VueSetupState,
    script_setup_ranges_overflowed: bool,
) {
    let typed_slots_invalid = state.typed_slots_invalid;
    let VueSetupState {
        macro_calls,
        typed_slots,
        shadowed_producers,
        setup_reassignments,
        ..
    } = state;
    macro_calls.retain(|fact| {
        !shadowed_producers.contains(&fact.callee)
            && !setup_reassignments.contains(&fact.callee)
            && fact
                .binding
                .as_ref()
                .is_none_or(|binding| !setup_reassignments.contains(binding))
    });
    let Some(module_node) = facts
        .nodes
        .iter_mut()
        .find(|node| node.kind == crate::models::tags::NodeKind::Module && node.path == path)
    else {
        return;
    };
    if script_setup_ranges_overflowed {
        macro_calls.clear();
    }
    if typed_slots_invalid
        || !macro_calls.iter().any(|fact| {
            fact.role == crate::semantic::types::framework_facts::ComponentMacroRole::Slots
        })
    {
        typed_slots.clear();
    }
    if macro_calls.is_empty() && typed_slots.is_empty() {
        return;
    }
    if let Some(store) = flows {
        if !matches!(
            store.state(module_node),
            Some(crate::semantic::typed_facts::FlowState::Invalid(_))
        ) {
            let mut flow = store.take(&module_node.id).unwrap_or_default();
            apply_vue_module_flow_facts(&mut flow, typed_slots, macro_calls);
            store.insert(module_node.id.clone(), flow);
            module_node.set_detail(
                crate::models::details::NodeDetailKey::VALUE_FLOW,
                serde_json::Value::Null,
            );
        }
    } else {
        let mut flow = module_node
            .detail_get(crate::models::details::NodeDetailKey::VALUE_FLOW)
            .and_then(|value| serde_json::from_value::<ValueFlowFacts>(value.clone()).ok())
            .unwrap_or_default();
        apply_vue_module_flow_facts(&mut flow, typed_slots, macro_calls);
        module_node.set_detail(
            crate::models::details::NodeDetailKey::VALUE_FLOW,
            serde_json::to_value(flow).expect("valid component flow"),
        );
    }
}

fn retain_valid_vue_bindings(
    facts: &Facts,
    rules: &Arc<LanguageContext>,
    state: &mut VueSetupState,
) {
    let VueSetupState {
        registered_components,
        duplicate_components,
        component_reassignments,
        typed_iterables,
        duplicate_typed_iterables,
        setup_reassignments,
        ..
    } = state;
    let imported_aliases: HashSet<&str> = facts
        .references
        .iter()
        .filter(|reference| reference.kind == "imports" && reference.module.is_some())
        .filter_map(|reference| reference.alias.as_deref())
        .collect();
    let imported_component_wrappers: HashSet<String> = rules
        .syntax_rules
        .iter()
        .filter_map(|rule| {
            let manifests::syntax::SyntaxOperation::ComponentOptions { module, export, .. } =
                &rule.operation
            else {
                return None;
            };
            facts
                .references
                .iter()
                .any(|reference| {
                    reference.kind == "imports"
                        && reference.expression == *export
                        && reference.alias.as_deref() == Some(export)
                        && reference.module.as_deref() == Some(module)
                })
                .then(|| rule.key())
        })
        .collect();
    registered_components.retain(|name, component| {
        !duplicate_components.contains(name)
            && !component_reassignments.contains(component.alias.as_str())
            && imported_aliases.contains(component.alias.as_str())
            && component
                .wrapper
                .as_ref()
                .is_none_or(|key| imported_component_wrappers.contains(key))
    });
    typed_iterables.retain(|name, _| {
        !duplicate_typed_iterables.contains(name) && !setup_reassignments.contains(name)
    });
}

fn count_typed_prop_field_paths(
    typed_props: &BTreeMap<String, BTreeMap<String, Position>>,
) -> HashMap<(usize, &str), usize> {
    let mut counts: HashMap<(usize, &str), usize> = HashMap::new();
    for properties in typed_props.values() {
        for (member_path, position) in properties {
            if let Some(member) = member_path.rsplit('.').next() {
                *counts.entry((position.line, member)).or_default() += 1;
            }
        }
    }
    counts
}

fn collect_binding_typed_prop_fields<'a>(
    path: &str,
    nodes: &'a [Node],
    binding: &'a str,
    properties: &'a BTreeMap<String, Position>,
    origin: &'a crate::semantic::types::framework_facts::ExtractionRuleOrigin,
    field_path_counts: &HashMap<(usize, &str), usize>,
    typed_prop_fields: &mut BTreeMap<
        (&'a str, &'a str),
        (
            &'a str,
            &'a crate::semantic::types::framework_facts::ExtractionRuleOrigin,
        ),
    >,
) {
    for (member_path, position) in properties {
        let Some(member) = member_path.rsplit('.').next() else {
            continue;
        };
        if field_path_counts.get(&(position.line, member)) != Some(&1) {
            continue;
        }
        let mut matches = nodes.iter().filter(|node| {
            node.path == path
                && node.kind == crate::models::tags::NodeKind::Field
                && node.name == member
                && node.line == position.line
        });
        if let (Some(field), None) = (matches.next(), matches.next()) {
            typed_prop_fields.insert((binding, member_path.as_str()), (field.id.as_str(), origin));
        }
    }
}

fn collect_typed_prop_fields<'a>(
    path: &str,
    nodes: &'a [Node],
    typed_props: &'a BTreeMap<String, BTreeMap<String, Position>>,
    duplicate_typed_props: &HashSet<String>,
    macro_calls: &'a [crate::semantic::types::framework_facts::ComponentMacroFact],
    setup_reassignments: &HashSet<String>,
) -> BTreeMap<
    (&'a str, &'a str),
    (
        &'a str,
        &'a crate::semantic::types::framework_facts::ExtractionRuleOrigin,
    ),
> {
    // Synthetic type-literal fields carry a line and name, but no column or
    // parent path. Reject a repeated name on the same line rather than
    // assigning one indexed field to two different nested property paths.
    let field_path_counts = count_typed_prop_field_paths(typed_props);
    let mut typed_prop_fields = BTreeMap::new();
    for (binding, properties) in typed_props {
        if duplicate_typed_props.contains(binding) || setup_reassignments.contains(binding) {
            continue;
        }
        let mut origins = macro_calls.iter().filter(|fact| {
            fact.role == crate::semantic::types::framework_facts::ComponentMacroRole::Props
                && fact.binding.as_ref() == Some(binding)
        });
        let (Some(fact), None) = (origins.next(), origins.next()) else {
            continue;
        };
        collect_binding_typed_prop_fields(
            path,
            nodes,
            binding.as_str(),
            properties,
            &fact.origin,
            &field_path_counts,
            &mut typed_prop_fields,
        );
    }
    typed_prop_fields
}

fn annotate_vue_setup_call_reference(
    reference: &mut crate::models::Reference,
    nodes: &[Node],
    nodes_by_id: &HashMap<&str, &Node>,
    setup_positions: &[(Position, Position)],
    state: &VueSetupState,
) {
    let at = Position {
        line: reference.line,
        column: reference.column,
    };
    let owner = nodes_by_id.get(reference.source.as_str()).copied();
    let in_template =
        owner.is_some_and(|node| node.kind == crate::models::tags::NodeKind::TemplateScope);
    let in_setup = setup_positions
        .iter()
        .any(|(start, end)| *start <= at && at < *end);
    if !in_template && !in_setup {
        return;
    }
    let expr = reference.expression.as_str();
    let Some((hint, declaration)) = state.setup_callables.get(expr) else {
        return;
    };
    let producer_valid = matches!(
        hint,
        ReceiverHint::ConfiguredMacroCallable { producer, .. }
            if !state.shadowed_producers.contains(producer)
                && !state.setup_reassignments.contains(producer)
    );
    if producer_valid
        && !state.setup_reassignments.contains(expr)
        && !state.duplicate_callables.contains(expr)
        && (in_template || *declaration < at)
        && !setup_callable_shadowed(owner, expr, nodes)
    {
        reference.receiver_hint = Some(hint.clone());
    }
}

fn annotate_vue_template_reference(
    reference: &mut crate::models::Reference,
    nodes: &[Node],
    nodes_by_id: &HashMap<&str, &Node>,
    script_setup_bindings: &std::collections::BTreeSet<String>,
    typed_prop_fields: &BTreeMap<
        (&str, &str),
        (
            &str,
            &crate::semantic::types::framework_facts::ExtractionRuleOrigin,
        ),
    >,
) {
    if script_setup_bindings.contains(reference.expression.as_str()) {
        reference.receiver_hint = Some(ReceiverHint::VueSetupBinding);
    }
    let expression = if reference.expression.contains("?.") {
        std::borrow::Cow::Owned(reference.expression.replace("?.", "."))
    } else {
        std::borrow::Cow::Borrowed(reference.expression.as_str())
    };
    let Some((binding, member_path)) = expression.split_once('.') else {
        return;
    };
    if member_path.is_empty() {
        return;
    }
    let Some((field_id, origin)) = typed_prop_fields.get(&(binding, member_path)) else {
        return;
    };
    let owner = nodes_by_id.get(reference.source.as_str()).copied();
    if !setup_callable_shadowed(owner, binding, nodes) {
        reference.receiver_hint = Some(ReceiverHint::ConfiguredTypedMember {
            origin: (*origin).clone(),
            field_id: crate::models::SymbolNodeId::new(*field_id),
        });
    }
}

fn annotate_vue_setup_references(
    path: &str,
    facts: &mut Facts,
    setup_positions: &[(Position, Position)],
    script_setup_bindings: &std::collections::BTreeSet<String>,
    state: &VueSetupState,
) {
    let (nodes, _, references) = facts.rows_mut();
    let typed_prop_fields = collect_typed_prop_fields(
        path,
        nodes,
        &state.typed_props,
        &state.duplicate_typed_props,
        &state.macro_calls,
        &state.setup_reassignments,
    );
    let nodes_by_id: HashMap<&str, &Node> =
        nodes.iter().map(|node| (node.id.as_str(), node)).collect();
    let template_scopes: HashSet<&str> = nodes
        .iter()
        .filter(|node| node.kind == crate::models::tags::NodeKind::TemplateScope)
        .map(|node| node.id.as_str())
        .collect();
    for reference in references {
        if reference.kind == "calls" {
            annotate_vue_setup_call_reference(
                reference,
                nodes,
                &nodes_by_id,
                setup_positions,
                state,
            );
        } else if reference.kind == "references"
            && template_scopes.contains(reference.source.as_str())
        {
            annotate_vue_template_reference(
                reference,
                nodes,
                &nodes_by_id,
                script_setup_bindings,
                &typed_prop_fields,
            );
        }
    }
}

fn extract_file_routes(path: &str, module: &str, facts: &mut Facts, rules: &LanguageContext) {
    for rule in &rules.syntax_rules {
        let manifests::syntax::SyntaxOperation::FileRoute {
            directory,
            extension,
            index,
            method,
        } = &rule.operation
        else {
            continue;
        };
        let Some(relative) = path
            .strip_prefix(directory)
            .and_then(|value| value.strip_suffix(extension))
        else {
            continue;
        };
        // Each hyphen-delimited part is a static identifier; other syntax has no mapping.
        let mut segments: Vec<_> = relative.split('/').collect();
        if segments.iter().any(|segment| {
            !segment.split('-').all(|part| {
                let mut chars = part.chars();
                chars
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                    && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
            })
        }) {
            continue;
        }
        if segments.last().is_some_and(|segment| *segment == index) {
            segments.pop();
        }
        let route_path = format!("/{}", segments.join("/"));
        let id = format!("route:{path}:1:0:{method}:{route_path}");
        let origin = crate::semantic::types::framework_facts::ExtractionRuleOrigin {
            pack: rule.pack.clone(),
            rule: rule.id.to_string(),
        };
        if facts.nodes.iter().any(|node| node.id == id) {
            continue;
        }
        let name = format!("{method} {route_path}");
        facts.push_deferred_node(Node {
    native_semantic: None,
            id: id.clone(), kind: crate::models::tags::NodeKind::Route, name: name.clone(),
            qualname: format!("{module}.{name}"), path: path.into(), line: 1, end_line: 1,
            is_test: false, language: crate::models::tags::LanguageId::Vue, generated: false,
            details: serde_json::json!({"method":method,"route_path":route_path,"handler":null,"handlers":[],"route_name":null,"include_module":null,"include_namespace":null,"value_flow":ValueFlowFacts { framework: Some(Box::new(crate::semantic::types::model::FrameworkScopeFacts { facts: vec![crate::semantic::types::model::FrameworkFact::RuleOrigin(origin)], ..Default::default() })), ..Default::default() }}),
        });
        facts.push_edge(crate::models::Edge {
            src: format!("module:{path}"),
            dst: id,
            kind: "contains".into(),
            path: path.into(),
            line: 1,
            evidence: "file route projection".into(),
            confidence: "exact".into(),
            in_loop: false,
        });
    }
}

fn setup_callable_shadowed(owner: Option<&Node>, name: &str, nodes: &[Node]) -> bool {
    let Some(owner) = owner else {
        return true;
    };
    let mut scope = owner.qualname.as_str();
    while !scope.is_empty() {
        if nodes.iter().any(|node| {
            node.path == owner.path
                && node.kind != crate::models::tags::NodeKind::Module
                && node.qualname == scope
                && node.binding_names().any(|candidate| candidate == name)
        }) {
            return true;
        }
        scope = scope.rsplit_once('.').map_or("", |(parent, _)| parent);
    }
    false
}

fn is_setup_script_tag(tag: &str) -> bool {
    let Some(rest) = tag.strip_prefix("<script") else {
        return false;
    };
    if !rest
        .bytes()
        .next()
        .is_some_and(|boundary| boundary.is_ascii_whitespace() || boundary == b'>')
    {
        return false;
    }
    let Some(attributes) = rest.strip_suffix('>').map(str::as_bytes) else {
        return false;
    };
    let end_of = |from: usize, keep: &dyn Fn(u8) -> bool| {
        attributes[from..]
            .iter()
            .position(|byte| !keep(*byte))
            .map_or(attributes.len(), |offset| from + offset)
    };
    let (mut setup, mut source, mut index) = (false, false, 0);
    while index < attributes.len() {
        let name_start = end_of(index, &|byte| byte.is_ascii_whitespace() || byte == b'/');
        index = end_of(name_start, &|byte| {
            !byte.is_ascii_whitespace() && !matches!(byte, b'=' | b'/')
        });
        if name_start == index {
            index += 1;
            continue;
        }
        let name = &attributes[name_start..index];
        setup |= name.eq_ignore_ascii_case(b"setup");
        source |= name.eq_ignore_ascii_case(b"src");
        index = end_of(index, &|byte| byte.is_ascii_whitespace());
        if attributes.get(index) != Some(&b'=') {
            continue;
        }
        index = end_of(index + 1, &|byte| byte.is_ascii_whitespace());
        match attributes.get(index).copied() {
            Some(quote @ (b'\'' | b'"')) => {
                let Some(close) = attributes[index + 1..]
                    .iter()
                    .position(|byte| *byte == quote)
                else {
                    return false;
                };
                index += close + 2;
            }
            _ => index = end_of(index, &|byte| !byte.is_ascii_whitespace()),
        }
    }
    setup && !source
}

pub(crate) fn extract_typed(
    path: &str,
    source: &str,
    module: &str,
    typed: &mut crate::semantic::typed_facts::TypedFacts,
    rules: &Arc<LanguageContext>,
    file_role: FileRole,
    tree_extract: TreeExtractor,
) -> Result<()> {
    extract_vue_file_impl(path, source, module, typed, rules, file_role, tree_extract)?;
    VUE.finish(&mut typed.facts);
    typed.project_named_selectors();
    Ok(())
}
