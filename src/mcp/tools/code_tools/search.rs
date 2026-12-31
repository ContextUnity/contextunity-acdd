//! `acdd_search` execution: scope gating, federated code/docs search, and file grouping.

use super::super::inputs::SearchSymbols;
use crate::{format::OutputFormat, state_bridge};
use acdd_code::store::{reader, symbols};
use acdd_core::subsystems::SubsystemId;
use serde_json::Value;

pub(super) fn execute_acdd_search_read(
    root: &std::path::Path,
    c: &acdd_code::reader::codemap::CodeMapReader,
    p: &SearchSymbols,
    page: &acdd_core::response::QueryOptions,
    adapter: &acdd_code::scanner::Adapter,
    lint: &acdd_code::lint_contract::ArchitectureConfig,
    format: OutputFormat,
) -> anyhow::Result<Value> {
    let pattern = p.pattern()?;
    let code_ok = adapter.modules.is_subsystem_enabled(SubsystemId::Code);
    let docs_ok = adapter.modules.is_subsystem_enabled(SubsystemId::Docs);

    let path = p.path()?;
    let scope = p.resolve_scope()?;
    let doc_sections = || -> anyhow::Result<Value> {
        let docs = c.search_docs_with_options(
            pattern,
            &reader::DocSearchOptions {
                doc_type: p.doc_type.as_deref(),
                component: path.filter(|s| !s.is_empty()),
                include_excerpt: p.include_excerpt,
                page,
            },
        )?;
        Ok(docs.get("sections").cloned().unwrap_or_default())
    };
    let search_opts = symbols::SearchOptions {
        kind: p.kind.as_deref(),
        classification: p.classification,
        path: path.filter(|path| !path.is_empty()),
        include_docs: p.include_docs,
        exact: p.exact,
        page,
    };
    let federated = |scope| {
        c.search_federated(
            root,
            pattern,
            &search_opts,
            &symbols::FederatedSearch {
                scope,
                include_preview: p.include_preview,
                include_pulse: p.include_pulse.unwrap_or(true),
                lint: state_bridge::lint_if_enabled(adapter, lint),
            },
        )
    };
    let mut res = if scope == symbols::SearchScope::Docs
        || (scope == symbols::SearchScope::All && !code_ok && docs_ok)
    {
        let sections = doc_sections()?;
        serde_json::json!({
            "pattern": pattern,
            "scope": scope.as_str(),
            "docs": sections,
            "sections": sections,
        })
    } else if scope == symbols::SearchScope::All
        && code_ok
        && (!docs_ok || p.doc_type.is_some() || p.include_excerpt)
    {
        let mut combined = federated(symbols::SearchScope::Code)?;
        for extra in [symbols::SearchScope::Rules, symbols::SearchScope::Config] {
            let key = extra.as_str();
            if let Some(bucket) = federated(extra)?.get(key).cloned() {
                combined[key] = bucket;
            }
        }
        if docs_ok {
            let sections = doc_sections()?;
            combined["docs"] = sections.clone();
            combined["sections"] = sections;
        }
        combined["scope"] = serde_json::json!("all");
        combined
    } else {
        federated(scope)?
    };
    if p.group_by_file {
        group_search_nodes_by_file(&mut res);
    }
    if format == OutputFormat::Markdown {
        res["request_scope"] = serde_json::json!({
            "workspace_root": root.display().to_string(),
            "pattern": pattern,
            "scope": scope.as_str(),
            "kind": p.kind,
            "classification": p.classification.map(acdd_core::response::SymbolClassification::as_str),
            "path": path,
            "exact": p.exact,
            "include_docs": p.include_docs,
        });
    }
    Ok(res)
}

pub(super) fn ensure_search_scope_enabled(
    scope: symbols::SearchScope,
    code_ok: bool,
    docs_ok: bool,
) -> anyhow::Result<()> {
    match scope {
        symbols::SearchScope::Code | symbols::SearchScope::Rules | symbols::SearchScope::Config
            if !code_ok =>
        {
            anyhow::bail!(
                "FEATURE_DISABLED: acdd_search scope '{}' requires enabled 'code' subsystem",
                scope.as_str()
            );
        }
        symbols::SearchScope::Docs if !docs_ok => {
            anyhow::bail!(
                "FEATURE_DISABLED: acdd_search scope 'docs' requires enabled 'docs' subsystem"
            );
        }
        symbols::SearchScope::All if !code_ok && !docs_ok => {
            anyhow::bail!(
                "FEATURE_DISABLED: acdd_search requires enabled 'code' or 'docs' subsystem"
            );
        }
        _ => Ok(()),
    }
}

fn group_search_nodes_by_file(res: &mut Value) {
    let Some(items) = res
        .get_mut("nodes")
        .and_then(|nodes| nodes.get_mut("items"))
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    let mut grouped: std::collections::BTreeMap<String, Vec<Value>> =
        std::collections::BTreeMap::new();
    for mut item in items.drain(..) {
        let path = item["path"].as_str().unwrap_or("").to_string();
        if let Some(object) = item.as_object_mut() {
            object.remove("path");
        }
        grouped.entry(path).or_default().push(item);
    }
    res["nodes"]["grouped_by_file"] = serde_json::to_value(grouped).unwrap_or_default();
}
