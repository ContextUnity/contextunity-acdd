use super::common::{source_node, NodeFields};
use crate::ast::syntax::{parse_island, Syntax};
use crate::languages::context::LanguageContext;
use crate::languages::profile::language_profile::{
    LanguageProfile, TreeExtractArgs, TreeExtractor,
};
use crate::languages::template::TemplateMasker;
use crate::models::{json_usize, Edge, Facts};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::sync::Arc;

pub(super) struct ScriptExtraction<'a> {
    pub(super) profile: &'a dyn LanguageProfile,
    pub(super) parser: &'a mut tree_sitter::Parser,
    pub(super) path: &'a str,
    pub(super) source: &'a str,
    pub(super) module: &'a str,
    pub(super) global_scope: &'a mut Option<usize>,
    pub(super) facts: &'a mut Facts,
    pub(super) flows: Option<&'a mut crate::semantic::typed_facts::FlowStore>,
    pub(super) rules: &'a Arc<LanguageContext>,
    pub(super) file_role: acdd_core::contracts::facts::FileRole,
    pub(super) tree_extract: TreeExtractor,
}

impl ScriptExtraction<'_> {
    pub(super) fn take_facts(&mut self) -> Facts {
        std::mem::take(self.facts)
    }

    pub(super) fn put_facts(&mut self, facts: Facts) {
        *self.facts = facts;
    }

    pub(super) fn flows_mut(&mut self) -> Option<&mut crate::semantic::typed_facts::FlowStore> {
        self.flows.as_deref_mut()
    }

    pub(super) fn facts_and_flows_mut(
        &mut self,
    ) -> (
        &mut Facts,
        Option<&mut crate::semantic::typed_facts::FlowStore>,
    ) {
        (self.facts, self.flows.as_deref_mut())
    }

    pub(super) fn set_global_scope(&mut self, index: usize) {
        *self.global_scope = Some(index);
    }
}

pub(super) struct Island<'a> {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) position: tree_sitter::Point,
    pub(super) kind: &'a str,
    pub(super) object_literal: bool,
    /// Scope suffix of an enclosing object scope, see [`enclosing_object_scope`].
    pub(super) within: Option<&'a str>,
}

fn parse_object_literal_island(
    parser: &mut tree_sitter::Parser,
    input: &str,
    offset: usize,
    position: tree_sitter::Point,
) -> Option<tree_sitter::Tree> {
    let mut padded = String::with_capacity(input.len() + 4);
    padded.push_str("(\n");
    padded.push_str(input);
    padded.push_str("\n)");
    let mut tree = parser.parse(&padded, None)?;
    tree.edit(&tree_sitter::InputEdit {
        start_byte: 0,
        old_end_byte: 2,
        new_end_byte: offset,
        start_position: tree_sitter::Point::new(0, 0),
        old_end_position: tree_sitter::Point::new(1, 0),
        new_end_position: position,
    });
    let lines = input.as_bytes().iter().filter(|&&b| b == b'\n').count();
    let end_position = if lines == 0 {
        tree_sitter::Point::new(position.row, position.column + input.len())
    } else {
        let last_line = input
            .rsplit_once('\n')
            .map_or(input.len(), |(_, tail)| tail.len());
        tree_sitter::Point::new(position.row + lines, last_line)
    };
    let tail_start = offset + input.len();
    tree.edit(&tree_sitter::InputEdit {
        start_byte: tail_start,
        old_end_byte: tail_start + 2,
        new_end_byte: tail_start,
        start_position: end_position,
        old_end_position: tree_sitter::Point::new(end_position.row + 1, 1),
        new_end_position: end_position,
    });
    Some(tree)
}

fn merge_classic_island(
    context: &mut ScriptExtraction<'_>,
    destination: &mut Facts,
    global_index: usize,
    facts: &mut Facts,
    island_flows: &mut crate::semantic::typed_facts::FlowStore,
) {
    let target = &mut destination.nodes_mut()[global_index];
    target.absorb_classic_fragment(facts.swap_remove_node(0));
    if let Some(flows) = context.flows_mut() {
        flows.merge_classic(&target.id, island_flows);
    } else {
        let mut public_flows = crate::semantic::typed_facts::FlowStore::default();
        public_flows.ingest(target);
        public_flows.merge_classic(&target.id, island_flows);
        if let Some(state) = public_flows.state(target) {
            *target.detail_entry_mut(crate::models::details::NodeDetailKey::VALUE_FLOW) =
                serde_json::to_value(state.view()).expect("parser-owned classic flow");
        }
    }
}

fn namespace_island_facts(
    facts: &mut Facts,
    island_flows: &mut crate::semantic::typed_facts::FlowStore,
    owner: &str,
    start: usize,
    kind: &str,
) -> std::collections::HashMap<String, String> {
    let mut ids = std::collections::HashMap::new();
    for node in facts.nodes_mut() {
        if node.id != owner {
            let previous = std::mem::take(&mut node.id);
            node.id = format!("{previous}:html:{start}:{kind}");
            island_flows.rename(&previous, node.id.clone());
            ids.insert(previous, node.id.clone());
        }
    }
    island_flows.remap_nodes(&ids);
    facts.remap_node_ids(&ids);
    ids
}

fn materialize_embedded_flows(
    facts: &mut Facts,
    island_flows: &crate::semantic::typed_facts::FlowStore,
) {
    for node in facts.nodes_mut() {
        if let Some(state) = island_flows.state(node) {
            *node.detail_entry_mut(crate::models::details::NodeDetailKey::VALUE_FLOW) =
                serde_json::to_value(state.view()).expect("parser-owned embedded flow");
        }
    }
}

fn build_island_node_mapping(
    facts: &Facts,
    kind: &str,
    global_index: usize,
    offset: usize,
) -> std::collections::HashMap<usize, usize> {
    facts
        .pending_flow_nodes
        .iter()
        .copied()
        .chain(facts.semantic.entries().map(|(index, _)| *index))
        .map(|index| {
            let target = if kind == "classic" && index == 0 {
                global_index
            } else {
                offset + index
            };
            (index, target)
        })
        .collect()
}

fn add_handler_event_binding(facts: &mut Facts, owner: &str) {
    if let Some(scope) = facts.nodes.iter_mut().find(|node| node.id == owner) {
        let mut bindings: std::collections::BTreeSet<String> =
            scope.binding_names().map(str::to_owned).collect();
        bindings.insert("event".into());
        let rebindings = scope.rebinding_names().map(str::to_owned).collect();
        scope.set_bindings(bindings.into_iter().collect(), rebindings);
    }
}

pub(super) fn extract_island(
    context: &mut ScriptExtraction<'_>,
    island: Island<'_>,
) -> Result<Option<usize>> {
    let Island {
        start,
        end,
        position,
        kind,
        object_literal,
        within,
    } = island;
    let original = &context.source[start..end];
    let script = TemplateMasker::mask(original, |_| {}, None);
    let trimmed = script.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let tree = if object_literal && trimmed.starts_with('{') && trimmed.ends_with('}') {
        parse_object_literal_island(context.parser, script.as_ref(), start, position)
    } else {
        parse_island(context.parser, script.as_ref(), start, position)
    }
    .context("embedded JavaScript parse cancelled")?;
    let row = position.row;
    let column = position.column;
    let root = tree.root_node();
    let line = row + 1;
    let global_owner = format!("html-js:{}:classic", context.path);
    let global_qualname = format!("{}.classic", context.module);
    let global_index = ensure_global_scope(
        context,
        &global_owner,
        &global_qualname,
        position,
        root.end_position().row + 1,
    );
    let (owner, scope) = if kind == "classic" {
        (global_owner.clone(), global_qualname.clone())
    } else {
        (
            format!("html-js:{}:{start}:{kind}", context.path),
            format!(
                "{global_qualname}{}.{kind}@{start}",
                within.unwrap_or_default()
            ),
        )
    };
    let mut island = Facts::default();
    let mut island_flows = crate::semantic::typed_facts::FlowStore::default();
    let facts = &mut island;
    facts.push_node(source_node(
        context.path,
        "javascript",
        NodeFields {
            id: owner.clone(),
            kind: "template_scope".into(),
            name: format!("{kind}@{start}"),
            qualname: scope.clone(),
            line,
            end_line: root.end_position().row + 1,
            details: json!({"column":column,"embedded_language":"javascript","lexical_boundary":true,"html_import_owner":format!("module:{}", context.path)}),
        },
    ));
    if kind == "handler" {
        facts.nodes[0].set_detail(
            crate::models::details::NodeDetailKey::HTML_HANDLER,
            json!(true),
        );
    }
    if kind != "classic" {
        facts.push_edge(Edge {
            src: global_owner,
            dst: owner.clone(),
            kind: "contains".into(),
            path: context.path.into(),
            line,
            evidence: format!("embedded JavaScript {kind}"),
            confidence: "exact".into(),
            in_loop: false,
        });
    }
    let errors = facts.errors.len();
    (context.tree_extract)(
        TreeExtractArgs {
            profile: context.profile,
            root,
            path: context.path,
            source: context.source,
            module: &scope,
            owner: &owner,
            language_context: context.rules,
            file_role: context.file_role,
        },
        facts,
        Some(&mut island_flows),
    );
    if matches!(script, std::borrow::Cow::Owned(_)) {
        facts.errors.truncate(errors);
    }
    for diagnostic in &mut facts.errors[errors..] {
        diagnostic.message = format!("embedded JavaScript: {}", diagnostic.message);
    }
    let require_imports = require_import_positions(root, context.source, start, end);
    if !require_imports.is_empty() {
        facts.nodes[0].set_detail(
            crate::models::details::NodeDetailKey::REQUIRE_IMPORTS,
            Value::Array(require_imports),
        );
    }
    if kind == "handler" {
        add_handler_event_binding(facts, &owner);
    }
    let ids = namespace_island_facts(facts, &mut island_flows, &owner, start, kind);
    let offset = context.facts.nodes.len();
    let scope_node_index = if kind == "classic" {
        global_index
    } else {
        offset
    };
    let node_mapping = build_island_node_mapping(facts, kind, global_index, offset);
    if kind == "classic" {
        let mut destination = context.take_facts();
        merge_classic_island(
            context,
            &mut destination,
            global_index,
            facts,
            &mut island_flows,
        );
        context.put_facts(destination);
    }
    if context.flows.is_none() {
        materialize_embedded_flows(facts, &island_flows);
    }
    context.facts.append_remapped(facts, &node_mapping, &ids);
    if let Some(flows) = context.flows_mut() {
        flows.append(&mut island_flows);
    }
    Ok(Some(scope_node_index))
}

fn require_import_positions(
    root: Syntax<'_>,
    source: &str,
    start: usize,
    end: usize,
) -> Vec<Value> {
    let mut positions = Vec::new();
    for (offset, _) in source[start..end].match_indices("require") {
        let function_start = start + offset;
        let function_end = function_start + "require".len();
        let Some(function) = root.descendant_for_byte_range(function_start, function_end) else {
            continue;
        };
        if function.kind() != "identifier"
            || function.start_byte() != function_start
            || function.end_byte() != function_end
        {
            continue;
        }
        let Some(call) = function.parent().filter(|parent| {
            parent.kind() == "call_expression"
                && parent.child_by_field_name("function") == Some(function)
        }) else {
            continue;
        };

        let call_position = call.start_position();
        if let Some(parent) = call.parent().filter(|parent| match parent.kind() {
            "variable_declarator" => parent.child_by_field_name("value") == Some(call),
            "assignment_expression" => parent.child_by_field_name("right") == Some(call),
            _ => false,
        }) {
            let position = parent.start_position();
            positions.push(json!([
                position.row + 1,
                position.column,
                call_position.row + 1,
                call_position.column
            ]));
        }
        positions.push(json!([
            call_position.row + 1,
            call_position.column,
            call_position.row + 1,
            call_position.column
        ]));
    }
    positions
}

fn ensure_global_scope(
    context: &mut ScriptExtraction<'_>,
    owner: &str,
    qualname: &str,
    position: tree_sitter::Point,
    end_line: usize,
) -> usize {
    if let Some(index) = *context.global_scope {
        let node = &mut context.facts.nodes_mut()[index];
        if (position.row + 1, position.column) < (node.line, node.column()) {
            node.line = position.row + 1;
            node.set_detail(
                crate::models::details::NodeDetailKey::COLUMN,
                json!(position.column),
            );
        }
        node.end_line = node.end_line.max(end_line);
        return index;
    }
    let next = context.facts.nodes.len();
    context.facts.push_node(source_node(
        context.path,
        "javascript",
        NodeFields {
            id: owner.into(),
            kind: "template_scope".into(),
            name: "classic scripts".into(),
            qualname: qualname.into(),
            line: position.row + 1,
            end_line,
            details: json!({"column":position.column,"embedded_language":"javascript","classic_global":true,"lexical_boundary":true,"html_import_owner":format!("module:{}", context.path)}),
        },
    ));
    context.facts.push_edge(Edge {
        src: format!("module:{}", context.path),
        dst: owner.into(),
        kind: "contains".into(),
        path: context.path.into(),
        line: position.row + 1,
        evidence: "classic JavaScript environment".into(),
        confidence: "exact".into(),
        in_loop: false,
    });
    context.set_global_scope(next);
    next
}

fn rewrite_shadowed_require_imports(facts: &mut Facts) {
    let positions: std::collections::HashMap<_, _> = facts
        .nodes
        .iter()
        .flat_map(|node| {
            node.detail_entry(crate::models::details::NodeDetailKey::REQUIRE_IMPORTS)
                .as_array()
                .into_iter()
                .flatten()
        })
        .filter_map(|position| {
            Some((
                (
                    json_usize(position[0].as_u64()?),
                    json_usize(position[1].as_u64()?),
                ),
                (
                    json_usize(position[2].as_u64()?),
                    json_usize(position[3].as_u64()?),
                ),
            ))
        })
        .collect();
    let mut calls = std::collections::HashSet::new();
    facts.references.retain_mut(|reference| {
        if reference.kind != "imports" {
            return true;
        }
        match positions.get(&(reference.line, reference.column)) {
            Some(&(line, column)) => {
                reference.kind = "calls".into();
                reference.expression = "require".into();
                reference.line = line;
                reference.column = column;
                reference.alias = None;
                reference.module = None;
                calls.insert((reference.source.clone(), line, column))
            }
            None => true,
        }
    });
}

fn sort_classic_global_details(node: &mut crate::models::Node) {
    for key in ["bindings", "rebindings"] {
        if let Some(values) = node.detail_entry_mut(key).as_array_mut() {
            values.sort_by(|left, right| left.as_str().cmp(&right.as_str()));
            values.dedup();
        }
    }
    for key in ["bindings", "fields"] {
        if let Some(values) = node
            .detail_get_mut(crate::models::details::NodeDetailKey::VALUE_FLOW)
            .and_then(serde_json::Value::as_object_mut)
            .and_then(|flow| flow.get_mut(key))
            .and_then(serde_json::Value::as_array_mut)
        {
            values.sort_by(|left, right| {
                (
                    left["position"]["line"].as_u64(),
                    left["position"]["column"].as_u64(),
                    left["name"].as_str(),
                )
                    .cmp(&(
                        right["position"]["line"].as_u64(),
                        right["position"]["column"].as_u64(),
                        right["name"].as_str(),
                    ))
            });
        }
    }
    if let Some(values) = node
        .detail_get_mut(crate::models::details::NodeDetailKey::VALUE_FLOW)
        .and_then(serde_json::Value::as_object_mut)
        .and_then(|flow| flow.get_mut("immutable_initializers"))
        .and_then(serde_json::Value::as_array_mut)
    {
        values.sort_by(|left, right| {
            (left["line"].as_u64(), left["column"].as_u64())
                .cmp(&(right["line"].as_u64(), right["column"].as_u64()))
        });
    }
}

pub(super) fn finish(facts: &mut Facts) {
    let globals: std::collections::HashSet<_> = facts
        .nodes
        .iter()
        .filter(|node| {
            *node.detail_entry(crate::models::details::NodeDetailKey::CLASSIC_GLOBAL) == true
        })
        .map(|node| node.id.as_str())
        .collect();
    let require_declarations: std::collections::HashSet<_> = facts
        .nodes
        .iter()
        .filter(|node| node.name == "require" && matches!(node.kind.as_str(), "function" | "class"))
        .map(|node| node.id.as_str())
        .collect();
    let shadowed_require = facts.nodes.iter().any(|node| {
        globals.contains(node.id.as_str())
            && node.binding_names().any(|candidate| candidate == "require")
    }) || facts.edges.iter().any(|edge| {
        edge.kind == "contains"
            && globals.contains(edge.src.as_str())
            && require_declarations.contains(edge.dst.as_str())
    });
    if shadowed_require {
        rewrite_shadowed_require_imports(facts);
    }
    for node in facts.nodes_mut() {
        node.take_detail("require_imports");
    }
    for node in facts.nodes.iter_mut().filter(|node| {
        *node.detail_entry(crate::models::details::NodeDetailKey::CLASSIC_GLOBAL) == true
    }) {
        sort_classic_global_details(node);
    }
}

pub(super) fn finish_typed(facts: &mut Facts, flows: &mut crate::semantic::typed_facts::FlowStore) {
    finish(facts);
    for node in facts.nodes.iter().filter(|node| {
        *node.detail_entry(crate::models::details::NodeDetailKey::CLASSIC_GLOBAL) == true
    }) {
        if let Some(flow) = flows.get_mut(&node.id) {
            flow.bindings.sort_by(|left, right| {
                (left.position, &left.name).cmp(&(right.position, &right.name))
            });
            flow.immutable_initializers.sort_unstable();
            flow.fields.sort_by(|left, right| {
                (left.position, &left.name).cmp(&(right.position, &right.name))
            });
        }
    }
}

pub(super) fn script_kind(node: Syntax<'_>, source: &str) -> &'static str {
    let mut cursor = node.walk();
    let module = node
        .named_children(&mut cursor)
        .find(|node| node.kind() == "start_tag")
        .and_then(|tag| super::common::attribute_value(tag, source, "type"))
        .is_some_and(|value| value.eq_ignore_ascii_case("module"));
    if module {
        "module"
    } else {
        "classic"
    }
}
