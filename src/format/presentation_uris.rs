use super::core::OperationKind;
use super::discovery::{file_uri_for_path, DiscoveryKind};
use acdd_core::config::{resolve_file_path, Adapter};
use acdd_core::fs::workspace_paths::canonical_root;
use acdd_core::subsystems::{PresentationKey, ToolId};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

#[derive(Deserialize, Serialize)]
struct SearchNodesEnvelopeDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    items: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    grouped_by_file: Option<BTreeMap<String, Value>>,
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

fn attach_manifest_uris(root: &Path, adapter: &Adapter, page: &mut Value) {
    let Some(items) = page.get_mut("items").and_then(Value::as_array_mut) else {
        return;
    };
    for item in items {
        let workspace = item["workspace"].as_str().unwrap_or("primary").to_owned();
        if let Some(relative) = item["root"].as_str() {
            if let Some(absolute) = resolve_component_path(root, adapter, &workspace, relative) {
                if let Some(uri) = file_uri_for_path(&absolute, None) {
                    item["root_uri"] = json!(uri);
                }
            }
        }
        if let Some(relative) = item["manifest_path"].as_str() {
            if let Some(absolute) = resolve_component_path(root, adapter, &workspace, relative) {
                if let Some(uri) = file_uri_for_path(&absolute, None) {
                    item["manifest_uri"] = json!(uri);
                }
            }
        }
    }
}

fn resolve_component_path(
    root: &Path,
    adapter: &Adapter,
    workspace: &str,
    relative: &str,
) -> Option<std::path::PathBuf> {
    if relative.is_empty() || relative == "." {
        if workspace == "primary" {
            return canonical_root(root).ok(); // allow-discard: URI attachment omits uncanonicalizable roots
        }
        return adapter
            .linked_workspaces
            .iter()
            .find(|linked| linked.name == workspace)
            .and_then(|linked| canonical_root(&linked.path).ok()); // allow-discard: omit uncanonicalizable linked root
    }
    let selector = if workspace == "primary" {
        relative.to_owned()
    } else {
        format!("[{workspace}]/{relative}")
    };
    resolve_file_path(root, adapter, &selector).ok() // allow-discard: URI attachment omits unresolvable paths
}

fn attach_document_uris(root: &Path, adapter: &Adapter, page: &mut Value) {
    let Some(items) = page.get_mut("items").and_then(Value::as_array_mut) else {
        return;
    };
    for item in items {
        let Some(path) = item.get("path").and_then(Value::as_str) else {
            continue;
        };
        let Ok(absolute) = resolve_file_path(root, adapter, path) else {
            continue;
        };
        let line = item
            .get("line")
            .and_then(Value::as_i64)
            .and_then(|line| usize::try_from(line).ok());
        if let Some(uri) = file_uri_for_path(&absolute, line) {
            item["uri"] = json!(uri);
        }
    }
}

/// Adds workspace-resolved URIs to documentation coordinates before Markdown rendering.
fn attach_document_presentation_uris(
    root: &Path,
    adapter: &Adapter,
    value: &mut Value,
    title: &str,
) {
    use {PresentationKey as K, ToolId as T};
    match PresentationKey::parse(title) {
        Some(K::Tool(T::AcddSearch) | K::SearchDocs) => {
            for k in ["docs", "sections"] {
                attach_page_uris(root, adapter, value.get_mut(k));
            }
        }
        Some(K::Tool(T::GetDoc)) => {
            for field in ["sections", "referenced_symbols"] {
                attach_page_uris(root, adapter, value.get_mut(field));
            }
            for field in ["cites_doc", "cited_by_doc"] {
                attach_page_uris_without_line(root, adapter, value.get_mut(field));
            }
            for candidate in value
                .pointer_mut("/referenced_symbol_candidates/items")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                for entity in ["source", "target"] {
                    if let Some(entity) = candidate.get_mut(entity) {
                        attach_uri_from_fields(root, adapter, entity, "path", "line");
                    }
                }
            }
        }
        _ => {}
    }
}

fn attach_page_uris(root: &Path, adapter: &Adapter, page: Option<&mut Value>) {
    let Some(items) = page
        .and_then(|page| page.get_mut("items"))
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for item in items {
        attach_uri_from_fields(root, adapter, item, "path", "line");
    }
}

fn attach_page_uris_without_line(root: &Path, adapter: &Adapter, page: Option<&mut Value>) {
    let Some(items) = page
        .and_then(|page| page.get_mut("items"))
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for item in items {
        let Some(path) = item.get("path").and_then(Value::as_str).map(str::to_owned) else {
            continue;
        };
        let Ok(absolute) = resolve_file_path(root, adapter, &path) else {
            continue;
        };
        if let Some(uri) = file_uri_for_path(&absolute, None) {
            item["uri"] = json!(uri);
        }
    }
}

/// Adds the presentation URIs that apply to one CLI or MCP tool response in Markdown output.
pub(crate) fn attach_response_presentation_uris(
    root: &Path,
    adapter: &Adapter,
    value: &mut Value,
    title: &str,
    operation: OperationKind,
    discovery: Option<DiscoveryKind>,
) {
    use {PresentationKey as K, ToolId as T};
    let key = PresentationKey::parse(title);
    if let Some(kind) = discovery {
        attach_presentation_uris(root, adapter, value, kind);
    } else if matches!(key, Some(K::SearchDocs | K::Tool(T::GetDoc))) {
        attach_document_presentation_uris(root, adapter, value, title);
    } else if title == T::CodeMapLint.as_str() {
        attach_lint_presentation_uris(root, adapter, value);
    } else if operation == OperationKind::Navigation
        && matches!(
            key,
            Some(
                K::Tests
                    | K::Tool(
                        T::CodeMapImpact | T::CodeMapExplain | T::CodeMapAnalyze | T::CodeMapQuery
                    )
            )
        )
    {
        attach_traversal_presentation_uris(root, adapter, value);
    }
}

/// Adds absolute coordinates for Markdown presentation after canonical path resolution.
fn attach_presentation_uris(
    root: &Path,
    adapter: &Adapter,
    value: &mut Value,
    kind: DiscoveryKind,
) {
    match kind {
        DiscoveryKind::Overview => attach_overview_uris(root, adapter, value),
        DiscoveryKind::Inspect => attach_inspect_uris(root, adapter, value),
        DiscoveryKind::Search => attach_search_uris(root, adapter, value),
        DiscoveryKind::Ast => attach_ast_uris(root, adapter, value),
    }
}

fn attach_overview_uris(root: &Path, adapter: &Adapter, value: &mut Value) {
    if !value.get("workspace_root").is_some_and(Value::is_string) {
        value["workspace_root"] = json!(root.display().to_string());
    }
    if let Some(manifests) = value.pointer_mut("/discovery/manifest_components") {
        attach_manifest_uris(root, adapter, manifests);
    }
    if let Some(hubs) = value.pointer_mut("/discovery/documentation_hubs") {
        attach_document_uris(root, adapter, hubs);
    }
    for key in [
        "/discovery/active_runs/items",
        "/discovery/active_milestones/items",
    ] {
        for item in value
            .pointer_mut(key)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if let Some(path) = item
                .get("spec_path")
                .or_else(|| item.get("path"))
                .and_then(Value::as_str)
                .map(str::to_owned)
            {
                attach_uri(root, adapter, item, &path, "line");
            }
        }
    }
}

/// Adds workspace-resolved URIs to lint violation coordinates before Markdown rendering.
fn attach_lint_presentation_uris(root: &Path, adapter: &Adapter, value: &mut Value) {
    let Some(items) = value.get_mut("items").and_then(Value::as_array_mut) else {
        return;
    };
    for item in items {
        attach_uri_from_fields(root, adapter, item, "path", "line");
        if let Some(rule_source) = item.get_mut("rule_source") {
            attach_uri_from_fields(root, adapter, rule_source, "path", "line");
        }
    }
}

fn attach_array_items_uris(
    root: &Path,
    adapter: &Adapter,
    parent: Option<&mut Value>,
    array_key: &str,
    nested_key: Option<&str>,
    line_key: &str,
) {
    let Some(items) = parent
        .and_then(|value| value.get_mut(array_key))
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for item in items {
        let target = match nested_key {
            Some(key) => item.get_mut(key),
            None => Some(item),
        };
        if let Some(target) = target {
            attach_uri_from_fields(root, adapter, target, "path", line_key);
        }
    }
}

/// Adds guarded file links for supplied traversal coordinates in Markdown output.
fn attach_traversal_presentation_uris(root: &Path, adapter: &Adapter, value: &mut Value) {
    for field in ["selector", "node"] {
        if let Some(entry) = value.get_mut(field) {
            attach_uri_from_fields(root, adapter, entry, "path", "line");
        }
    }
    for field in [
        "nodes",
        "changed_symbols",
        "tests",
        "unmapped_changes",
        "analysis_gaps",
        "untested_public_surface",
        "errors",
        "parse_gaps",
        "resolution",
        "external_imports",
        "doc_diagnostics",
        "diagnostics",
        "top_files",
        "resolution_statuses",
        "resolution_causes",
        "parse_error_languages",
        "parse_gap_languages",
        "dead_tails",
    ] {
        if let Some(page) = value.get_mut(field) {
            attach_traversal_page(root, adapter, page, "line");
        }
    }
    for (field, line_key) in [
        ("incoming", "line"),
        ("outgoing", "line"),
        ("affected_docs", "__no_line"),
        ("documents", "doc_line"),
    ] {
        attach_array_items_uris(root, adapter, value.get_mut(field), "items", None, line_key);
    }
    if let Some(page) = value.get_mut("phantom_tested") {
        attach_traversal_page(root, adapter, page, "line");
        if let Some(items) = page.get_mut("items").and_then(Value::as_array_mut) {
            for item in items {
                attach_array_items_uris(root, adapter, Some(item), "test_callers", None, "line");
            }
        }
    }
    if let Some(page) = value.get_mut("dangling_calls") {
        attach_traversal_page(root, adapter, page, "__no_line");
    }
    if let Some(invariants) = value.get_mut("governing_invariants") {
        for key in ["direct", "omitted_sources"] {
            attach_array_items_uris(root, adapter, Some(invariants), key, Some("source"), "line");
        }
    }
    attach_array_items_uris(
        root,
        adapter,
        value.get_mut("changes"),
        "files",
        None,
        "__no_line",
    );
    if let Some(calls) = value.get_mut("summary").and_then(|s| s.get_mut("calls")) {
        for direction in ["inbound", "outbound"] {
            attach_array_items_uris(
                root,
                adapter,
                calls.get_mut(direction),
                "preview",
                None,
                "line",
            );
        }
    }
}

fn attach_traversal_page(root: &Path, adapter: &Adapter, page: &mut Value, line: &str) {
    if let Some(items) = page.get_mut("items").and_then(Value::as_array_mut) {
        for item in items {
            attach_uri_from_fields(root, adapter, item, "path", line);
            if let Some(edge) = item.get_mut("edge") {
                attach_uri_from_fields(root, adapter, edge, "path", "line");
            }
            if let Some(path_nodes) = item
                .pointer_mut("/connection/verified_call_path_nodes")
                .and_then(Value::as_array_mut)
            {
                for node in path_nodes {
                    attach_uri_from_fields(root, adapter, node, "path", "line");
                }
            }
        }
    }
}

fn attach_inspect_uris(root: &Path, adapter: &Adapter, value: &mut Value) {
    attach_uri_from_fields(root, adapter, &mut value["node"], "path", "line");
    if let Some(summary) = value.get_mut("summary") {
        attach_uri_from_fields(root, adapter, &mut summary["container"], "path", "line");
        for direction in ["inbound", "outbound"] {
            if let Some(items) = summary["calls"][direction]["preview"].as_array_mut() {
                for item in items {
                    attach_uri_from_fields(root, adapter, item, "path", "line");
                }
            }
        }
    }
    for rule in value["governing_invariants"]["direct"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        attach_uri_from_fields(root, adapter, &mut rule["source"], "path", "line");
    }
    for source in value["governing_invariants"]["omitted_sources"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        attach_uri_from_fields(root, adapter, &mut source["source"], "path", "line");
    }
    for (field, line) in [
        ("documented_in", "doc_line"),
        ("analysis_gaps", "line"),
        ("documents", "doc_line"),
    ] {
        if let Some(items) = value[field]["items"].as_array_mut() {
            for item in items {
                attach_uri_from_fields(root, adapter, item, "path", line);
            }
        }
    }
}

fn attach_search_uris(root: &Path, adapter: &Adapter, value: &mut Value) {
    for bucket in ["docs", "rules", "config", "sections"] {
        attach_page_uris(root, adapter, value.get_mut(bucket));
    }
    let Ok(mut nodes) = serde_json::from_value::<SearchNodesEnvelopeDto>(value["nodes"].clone())
    else {
        return;
    };
    let attach_pulse = |item: &mut Value| {
        for ptr in [
            "/graph_pulse/callers/preview",
            "/graph_pulse/covering_tests/items",
        ] {
            for e in item
                .pointer_mut(ptr)
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                attach_uri_from_fields(root, adapter, e, "path", "line");
            }
        }
    };
    for item in nodes.items.iter_mut().flatten() {
        attach_uri_from_fields(root, adapter, item, "path", "line");
        attach_pulse(item);
    }
    for (path, items) in nodes.grouped_by_file.iter_mut().flatten() {
        for item in items.as_array_mut().into_iter().flatten() {
            attach_uri(root, adapter, item, path, "line");
            attach_pulse(item);
        }
    }
    if let Ok(encoded) = serde_json::to_value(nodes) {
        value["nodes"] = encoded;
    }
}

fn attach_uri_from_fields(
    root: &Path,
    adapter: &Adapter,
    item: &mut Value,
    path_field: &str,
    line_field: &str,
) {
    if let Some(path) = item
        .get(path_field)
        .and_then(Value::as_str)
        .map(str::to_owned)
    {
        attach_uri(root, adapter, item, &path, line_field);
    }
}

fn attach_uri(root: &Path, adapter: &Adapter, item: &mut Value, path: &str, line_field: &str) {
    let Ok(absolute) = resolve_file_path(root, adapter, path) else {
        return;
    };
    let line = item
        .get(line_field)
        .or_else(|| {
            (line_field == "line")
                .then(|| item.get("start_line"))
                .flatten()
        })
        .and_then(|l| {
            l.as_i64()
                .or_else(|| l.as_u64().and_then(|u| i64::try_from(u).ok()))
        })
        .and_then(|l| usize::try_from(l).ok());
    if let Some(uri) = file_uri_for_path(&absolute, line) {
        item["uri"] = json!(uri);
    }
}

fn attach_ast_uris(root: &Path, adapter: &Adapter, result: &mut Value) {
    let items = match result.get_mut("matches") {
        Some(Value::Array(items)) => Some(items),
        Some(Value::Object(page)) => page.get_mut("items").and_then(Value::as_array_mut),
        _ => None,
    };
    for item in items.into_iter().flatten() {
        attach_uri_from_fields(root, adapter, item, "path", "line");
    }
}
