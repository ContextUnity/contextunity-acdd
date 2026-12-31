#[path = "common/mod.rs"]
pub mod common;

use acdd_code::pipeline as writer;
use acdd_code::{
    spectrum::traversal,
    store::{reader, symbols},
};
use acdd_core::response::{CoverageOptions, QueryOptions};
#[cfg(feature = "lang-python")]
use acdd_core::response::{Detail, ResponsePolicy, SourceOptions};
#[cfg(feature = "lang-python")]
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::Connection;
use serde_json::Value;
#[cfg(feature = "lang-python")]
use std::{collections::BTreeSet, path::PathBuf};

#[cfg(feature = "lang-python")]
use common::Workspace;

#[cfg(feature = "lang-python")]
fn options(limit: usize) -> QueryOptions {
    QueryOptions::resolve(&ResponsePolicy::default(), Some(limit), 0, None, None).unwrap()
}

#[cfg(feature = "lang-python")]
fn continue_page(options: &mut QueryOptions, page: &Value) -> bool {
    assert_eq!(page["limit"], options.limit);
    assert_eq!(page["offset"], options.offset);
    if !page["has_more"].as_bool().unwrap() {
        assert!(page["next_offset"].is_null());
        return false;
    }
    let emitted = page["items"].as_array().unwrap().len();
    assert!(emitted > 0);
    assert_eq!(page["next_offset"], options.offset + emitted);
    options.offset += emitted;
    options.generation = Some(page["generation"].as_str().unwrap().to_owned());
    true
}

/// Fetches pages one at a time, handing each page section to `visit` until `continue_page` stops.
#[cfg(feature = "lang-python")]
fn drain_pages(
    query: &mut QueryOptions,
    mut fetch: impl FnMut(&QueryOptions) -> Value,
    mut visit: impl FnMut(&Value, &QueryOptions),
) {
    loop {
        let page = fetch(query);
        visit(&page, query);
        if !continue_page(query, &page) {
            break;
        }
    }
}

#[cfg(feature = "lang-python")]
fn persisted_state(conn: &Connection) -> Value {
    let schema = reader::rows(
        conn,
        "SELECT type,name,tbl_name,sql FROM sqlite_schema ORDER BY type,name,tbl_name",
        &[],
        100_000,
    )
    .unwrap();
    let table_names = {
        let mut statement = conn
            .prepare(
                "SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
            )
            .unwrap();
        statement
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    let tables = table_names
        .into_iter()
        .map(|name| {
            let quoted_name = name.replace('"', "\"\"");
            let mut rows = reader::rows(
                conn,
                &format!("SELECT * FROM \"{quoted_name}\""),
                &[],
                100_000,
            )
            .unwrap();
            rows.sort_by_key(|row| row.to_string());
            (name, rows)
        })
        .collect::<Vec<_>>();
    serde_json::json!({
        "schema": schema,
        "tables": tables,
        "pragmas": {
            "application_id": conn.query_row("PRAGMA application_id", [], |row| row.get::<_, i64>(0)).unwrap(),
            "freelist_count": conn.query_row("PRAGMA freelist_count", [], |row| row.get::<_, i64>(0)).unwrap(),
            "journal_mode": conn.query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0)).unwrap(),
            "page_count": conn.query_row("PRAGMA page_count", [], |row| row.get::<_, i64>(0)).unwrap(),
            "schema_version": conn.query_row("PRAGMA schema_version", [], |row| row.get::<_, i64>(0)).unwrap(),
            "user_version": conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0)).unwrap(),
        },
    })
}

#[cfg(feature = "lang-python")]
pub(crate) fn inspect_symbol(
    conn: &Connection,
    root: &std::path::Path,
    selector: &str,
    coverage: CoverageOptions,
    source: &SourceOptions,
    page: &QueryOptions,
) -> anyhow::Result<Value> {
    Ok(serde_json::to_value(symbols::inspect_with_path_options(
        conn,
        root,
        selector,
        None,
        &symbols::InspectOptions {
            show_doc: false,
            source,
            coverage,
            page,
        },
    )?)?)
}

#[cfg(feature = "lang-python")]
pub(crate) fn inspect_default(
    conn: &Connection,
    root: &std::path::Path,
    selector: &str,
    source: &SourceOptions,
    page: &QueryOptions,
) -> anyhow::Result<Value> {
    inspect_symbol(
        conn,
        root,
        selector,
        CoverageOptions::default(),
        source,
        page,
    )
}

pub(crate) fn query_op(
    conn: &Connection,
    operation: &str,
    selector: Option<&str>,
    path: Option<&str>,
    depth: u32,
    direction: traversal::ImpactDirection,
    page: &QueryOptions,
) -> anyhow::Result<Value> {
    traversal::query_with_path_options(
        conn,
        operation,
        selector,
        path,
        &traversal::GraphQueryOptions {
            lint: None,
            depth,
            direction,
            coverage: CoverageOptions::default(),
            page,
        },
    )
}

#[cfg(feature = "lang-python")]
pub(crate) fn explain_symbol(
    conn: &Connection,
    root: &std::path::Path,
    selector: &str,
    direction: reader::ExplainDirection,
    show_doc: bool,
    page: &QueryOptions,
    source: &SourceOptions,
) -> anyhow::Result<Value> {
    Ok(serde_json::to_value(symbols::explain_with_path_options(
        conn,
        root,
        selector,
        None,
        &symbols::SymbolExplainOptions {
            explain: reader::ExplainOptions {
                direction,
                show_doc,
                page,
            },
            source,
            coverage: CoverageOptions::default(),
        },
    )?)?)
}

#[cfg(feature = "lang-python")]
pub(crate) fn explain_default(
    conn: &Connection,
    root: &std::path::Path,
    selector: &str,
    direction: reader::ExplainDirection,
    page: &QueryOptions,
    source: &SourceOptions,
) -> anyhow::Result<Value> {
    explain_symbol(conn, root, selector, direction, false, page, source)
}

#[path = "query_context/ast_search.rs"]
mod ast_search;
#[cfg(feature = "lang-python")]
#[path = "query_context/diagnostics_and_source.rs"]
mod diagnostics_and_source;
#[path = "query_context/impact_context.rs"]
mod impact_context;
#[cfg(all(feature = "lang-python", feature = "lang-typescript"))]
#[path = "query_context/linked_workspaces.rs"]
mod linked_workspaces;
#[path = "query_context/live_edit_pulse.rs"]
mod live_edit_pulse;
#[cfg(feature = "lang-python")]
#[path = "query_context/ranking_and_coverage.rs"]
mod ranking_and_coverage;
#[cfg(feature = "lang-python")]
#[path = "query_context/rrf_hybrid_search.rs"]
mod rrf_hybrid_search;
#[cfg(feature = "lang-python")]
#[path = "query_context/search_and_paging.rs"]
mod search_and_paging;
#[cfg(feature = "lang-python")]
#[path = "query_context/selector_ergonomics.rs"]
mod selector_ergonomics;
#[cfg(feature = "lang-python")]
#[path = "query_context/symbol_context.rs"]
mod symbol_context;
