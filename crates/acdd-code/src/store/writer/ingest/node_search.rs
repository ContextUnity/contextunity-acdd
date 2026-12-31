//! Node search-text composition and batched FTS insertion for file persistence.

use super::super::batch::{BorrowedSqlValue, MultiValueBatch};
use crate::models::{Node, NodeDetailKey};
use crate::semantic::typed_facts::TypedFacts;
use anyhow::Result;
use rayon::prelude::*;
use rusqlite::Connection;
use serde_json::Value;
use std::time::Instant;

pub(super) fn push_node_search_row(
    tx: &Connection,
    owned_search_batch: &mut Vec<SearchRow>,
    reusable_search_buffers: &mut Vec<String>,
    owned_search_batch_rows: usize,
    fts_insert_ms: &mut f64,
    search_id: i64,
    text: String,
) -> Result<()> {
    owned_search_batch.push(SearchRow { search_id, text });
    if owned_search_batch.len() == owned_search_batch_rows {
        *fts_insert_ms +=
            flush_owned_search_batch(tx, owned_search_batch, reusable_search_buffers)?;
    }
    Ok(())
}

pub(crate) fn append_node_search_text(search: &mut String, node: &Node, facts: &TypedFacts) {
    let doc = node
        .detail_get(NodeDetailKey::DOC)
        .and_then(Value::as_str)
        .unwrap_or("");
    search.reserve(node.name.len() + node.qualname.len() + node.path.len() + doc.len() + 16);
    search.push_str(&node.name);
    search.push(' ');
    search.push_str(&node.qualname);
    search.push(' ');
    search.push_str(&node.path);
    if !doc.is_empty() {
        search.push(' ');
        search.push_str(doc);
    }
    if matches!(node.kind.as_str(), "function" | "method" | "constructor") {
        for (name, annotation) in node.parameter_types() {
            let ty = annotation.text.as_str();
            search.push(' ');
            search.push_str(name);
            search.push(':');
            search.push_str(ty);
            write_type_tokens(search, "acddtakes", ty);
        }
        if let Some(ty) = declared_return_type(node, facts) {
            search.push_str(" returns:");
            search.push_str(&ty);
            write_type_tokens(search, "acddreturns", &ty);
        }
    }
    if let Some(decorators) = node
        .detail_get(NodeDetailKey::DECORATORS)
        .and_then(Value::as_array)
    {
        for decorator in decorators.iter().filter_map(Value::as_str) {
            search.push(' ');
            search.push_str(decorator);
        }
    }
    if node.kind == crate::models::tags::NodeKind::Module {
        let mut expressions: Vec<_> = facts
            .references
            .iter()
            .map(|reference| reference.expression.as_str())
            .collect();
        if expressions.len() >= 8192 {
            expressions.par_sort_unstable();
        } else {
            expressions.sort_unstable();
        }
        expressions.dedup();
        for expression in expressions {
            search.push(' ');
            search.push_str(expression);
        }
    }
}

fn write_type_tokens(search: &mut String, prefix: &str, text: &str) {
    for token in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
    {
        search.push(' ');
        search.push_str(prefix);
        search.push_str(token);
    }
}

/// The callable's declared return type: the typed signature fact its profile published at extraction
/// (`Promise<Widget>`, a Rust async fn's `Widget`) first, else its typed flow return (the async payload when
/// the direct return is `Unknown`).
pub(super) fn declared_return_type(node: &Node, facts: &TypedFacts) -> Option<String> {
    use crate::semantic::types::primitives::TypeExpr;
    if let Some(declared) = node
        .detail_get(NodeDetailKey::RETURN_TYPE)
        .and_then(|value| value.as_str().or_else(|| value["text"].as_str()))
    {
        return Some(declared.to_owned());
    }
    let flow = facts.flows.get(node)?;
    let ty = flow
        .return_type
        .as_ref()
        .filter(|ty| !matches!(ty, TypeExpr::Unknown))
        .or(flow.async_return_type.as_ref())?;
    let output = ty.declared_text();
    (!output.is_empty()).then_some(output)
}

pub(super) struct SearchRow {
    pub(super) search_id: i64,
    pub(super) text: String,
}

pub(super) fn flush_owned_search_batch(
    tx: &Connection,
    batch: &mut Vec<SearchRow>,
    reusable_buffers: &mut Vec<String>,
) -> Result<f64> {
    batch.sort_unstable_by_key(|row| row.search_id);
    let started = Instant::now();
    let mut rows = MultiValueBatch::<2, BorrowedSqlValue<'_>>::new(
        tx,
        "INSERT INTO node_search(rowid,search_text) VALUES",
    )?;
    for row in batch.iter() {
        rows.push([
            BorrowedSqlValue::Integer(row.search_id),
            BorrowedSqlValue::Text(&row.text),
        ])?;
    }
    rows.flush()?;
    drop(rows);
    let fts_ms = started.elapsed().as_secs_f64() * 1000.;
    for row in batch.drain(..) {
        reusable_buffers.push(row.text);
    }
    Ok(fts_ms)
}
