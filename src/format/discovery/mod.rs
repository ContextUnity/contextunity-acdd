use super::fields::{page_items, scalar_text, strings, text_field, u64_field};
use super::text::{append_fenced_block, escape_text, inline_code};
use serde_json::Value;
use std::{collections::HashSet, path::Path};

mod overview;
pub use overview::DiscoveryKind;
use overview::{operation_scope, render_json_section, render_page_continuation};

/// Builds a file URI from a path already resolved by the owning adapter.
pub(super) fn file_uri_for_path(path: &Path, line: Option<usize>) -> Option<String> {
    let path = path.to_str()?.replace('\\', "/");
    if !path.starts_with('/') {
        return None;
    }
    let mut uri = String::from("file://");
    for b in path.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' => {
                uri.push(char::from(b))
            }
            _ => uri.push_str(&format!("%{b:02X}")),
        }
    }
    if let Some(l) = line {
        uri.push_str(&format!("#L{l}"));
    }
    Some(uri)
}

pub(super) fn render(value: &Value, title: &str, kind: DiscoveryKind) -> String {
    if kind == DiscoveryKind::Ast && value.get("diagnostic").is_some() {
        return render_ast_diagnostic(&value["diagnostic"], title);
    }
    let mut out = format!("# {}\n\n", escape_text(title));
    match kind {
        DiscoveryKind::Overview => overview::render_overview(&mut out, value),
        DiscoveryKind::Inspect => render_inspect(&mut out, value),
        DiscoveryKind::Search => render_search(&mut out, value),
        DiscoveryKind::Ast => render_ast_matches(&mut out, value),
    }
    let scope = operation_scope(value, kind);
    for key in [
        "languages",
        "coverage_by_workspace",
        "documented_in",
        "analysis_gaps",
    ] {
        if let Some(p) = value
            .get(key)
            .filter(|p| p.get("has_more") == Some(&Value::Bool(true)))
        {
            render_page_continuation(&mut out, p, &key.replace('_', " "), scope.as_deref());
        }
    }
    out
}

pub(super) fn ast_legacy_error(d: &Value) -> String {
    let (code, lang) = (
        text_field(d, "code").unwrap_or("unsupported_ast_pattern"),
        text_field(d, "language").unwrap_or("unknown"),
    );
    let (sl, sc) = (
        u64_field(&d["span"], "start_line").unwrap_or(1),
        u64_field(&d["span"], "start_column").unwrap_or(1),
    );
    let (el, ec) = (
        u64_field(&d["span"], "end_line").unwrap_or(sl),
        u64_field(&d["span"], "end_column").unwrap_or(sc),
    );
    let hint = text_field(d, "hint").unwrap_or("No profile hint was supplied.");
    let examples = strings(&d["examples"])
        .into_iter()
        .map(|e| format!("  - {}", e.replace('\n', "\n    ")))
        .collect::<Vec<_>>()
        .join("\n");
    format!("{code}: Unsupported AST pattern for language '{lang}' at {sl}:{sc} to {el}:{ec}.\nHint: {hint}\nExamples of valid patterns for {lang}:\n{examples}")
}

fn render_ast_diagnostic(d: &Value, title: &str) -> String {
    let mut out = format!(
        "# {}\n\n> [!CAUTION]\n> **{}** for `{}`.\n",
        escape_text(title),
        escape_text(text_field(d, "code").unwrap_or("unsupported_ast_pattern")),
        escape_text(text_field(d, "language").unwrap_or("unknown"))
    );
    let coords: Vec<String> = [
        "start_byte",
        "end_byte",
        "start_line",
        "start_column",
        "end_line",
        "end_column",
    ]
    .into_iter()
    .filter_map(|f| u64_field(&d["span"], f).map(|v| format!("{f}={v}")))
    .collect();
    if !coords.is_empty() {
        out.push_str(&format!("> **Pattern span:** {}.\n", coords.join(", ")));
    }
    if let Some(hint) = text_field(d, "hint") {
        let quoted: String = hint
            .lines()
            .map(|l| format!("> {}\n", escape_text(l)))
            .collect();
        out.push_str(&format!("> **Hint:** {quoted}\n"));
    }
    let examples = strings(&d["examples"]);
    if !examples.is_empty() {
        out.push_str("\n**Valid patterns for this profile**\n\n");
        for ex in examples {
            out.push_str(&format!("- `{}`\n", code_span(&ex)));
        }
    }
    out
}

fn render_inspect_invariants(out: &mut String, inv: &Value) {
    let direct = inv["direct"].as_array().cloned().unwrap_or_default();
    if !direct.is_empty() {
        out.push_str("\n> [!IMPORTANT] Governing Invariants\n> Direct governing invariants\n");
        for rule in direct {
            let src = &rule["source"];
            let link = match (text_field(src, "path"), u64_field(src, "line")) {
                (Some(p), Some(l)) => {
                    format!(" — {}", format_link(p, Some(l), text_field(src, "uri")))
                }
                _ => String::new(),
            };
            out.push_str(&format!(
                "\n> - `{}`: {}{link}",
                escape_text(text_field(&rule, "id").unwrap_or("invariant")),
                escape_text(text_field(&rule, "rule").unwrap_or(""))
            ));
        }
        out.push('\n');
    }
    for (f, lbl) in [
        ("omitted_direct", "Omitted direct invariants"),
        ("omitted_transitive", "Omitted one-hop invariant references"),
    ] {
        if let Some(c) = inv.get(f).filter(|v| v.as_u64().is_some_and(|n| n > 0)) {
            out.push_str(&format!("\n- {lbl}: {}\n", scalar_text(c)));
        }
    }
    if let Some(tr) = inv
        .get("transitive_ids")
        .and_then(Value::as_array)
        .filter(|t| !t.is_empty())
    {
        out.push_str("\n### One-hop or transitive invariant references\n\n");
        for id in tr.iter().filter_map(Value::as_str) {
            out.push_str(&format!("- `{}`\n", escape_text(id)));
        }
    }
    if let Some(srcs) = inv
        .get("omitted_sources")
        .and_then(Value::as_array)
        .filter(|s| !s.is_empty())
    {
        out.push_str("\n### One-hop invariant source references\n\n");
        for r in srcs {
            let src = &r["source"];
            let coord = match (
                text_field(src, "path"),
                u64_field(src, "line"),
                text_field(src, "uri"),
            ) {
                (Some(p), l, u) => format_link(p, l, u),
                (None, _, Some(u)) => format!("[source]({u})"),
                _ => "source coordinate unavailable".into(),
            };
            out.push_str(&format!(
                "- `{}`: {coord}\n",
                escape_text(text_field(r, "id").unwrap_or("invariant"))
            ));
        }
    }
}

fn render_inspect_docs_and_source(out: &mut String, value: &Value) {
    let doc_items = value.get("documents").and_then(page_items).unwrap_or(&[]);
    let mut seen_docs = HashSet::new();
    for key in ["documented_in", "analysis_gaps"] {
        if let Some(items) = value
            .get(key)
            .and_then(page_items)
            .filter(|i| !i.is_empty())
        {
            out.push_str(&format!("\n### {}\n\n", key.replace('_', " ")));
            for item in items {
                let content = (key == "documented_in")
                    .then(|| text_field(item, "doc_id"))
                    .flatten()
                    .filter(|id| seen_docs.insert((*id).to_owned()))
                    .and_then(|id| {
                        text_field(item, "content").or_else(|| {
                            doc_items
                                .iter()
                                .find(|d| text_field(d, "doc_id") == Some(id))
                                .and_then(|d| text_field(d, "content"))
                        })
                    });
                render_evidence_row(out, item, content, key == "documented_in");
            }
        }
    }
    for key in ["documents", "coverage"] {
        if let Some(page) = value.get(key) {
            if key == "coverage"
                && (page_items(page).is_some_and(|i| !i.is_empty())
                    || page.get("statuses").is_some())
            {
                render_json_section(out, key, page);
            }
            render_page_continuation(
                out,
                page,
                key,
                operation_scope(value, DiscoveryKind::Inspect).as_deref(),
            );
        }
    }
    if let Some(source) = text_field(value, "source") {
        render_inspect_source_preview(out, value, source);
    }
}

fn render_inspect_source_preview(out: &mut String, value: &Value, source: &str) {
    out.push_str("\n### Source preview\n\n");
    let preview = &value["source_preview"];
    if !preview.is_null() {
        out.push_str(&format!(
            "Source range: lines {}-{}.\n\n",
            preview
                .get("start_line")
                .map(scalar_text)
                .unwrap_or_else(|| "unavailable".into()),
            preview
                .get("end_line")
                .map(scalar_text)
                .unwrap_or_else(|| "unavailable".into())
        ));
    }
    append_fenced_block(out, "text", source, 0);
    if preview.is_null() {
        return;
    }
    let flags: Vec<String> = [
        ("body_offset", true),
        ("body_lines", false),
        ("total_body_lines", false),
        ("has_more", false),
        ("truncated_line", true),
        ("omitted_leading_lines", true),
        ("omitted_body_lines", true),
    ]
    .into_iter()
    .filter_map(|(f, skip_inactive)| {
        let v = preview.get(f)?;
        if skip_inactive && (v.as_u64() == Some(0) || v.as_bool() == Some(false)) {
            return None;
        }
        Some(format!("{f}={}", scalar_text(v)))
    })
    .collect();
    if !flags.is_empty() {
        out.push_str(&format!("\nSource preview state: {}.\n", flags.join(", ")));
    }
    if let Some(hint) = text_field(preview, "continuation_hint") {
        out.push_str(&format!("Source preview note: {}\n", escape_text(hint)));
    }
    if preview.get("has_more") == Some(&Value::Bool(true))
        && preview.get("truncated_line") != Some(&Value::Bool(true))
    {
        out.push_str(&format!(
            "Continue source for {} in {} with source_offset {} and generation {}.\n",
            inline_code(text_field(&value["node"], "id").unwrap_or("the same selected symbol")),
            inline_code(text_field(&value["node"], "path").unwrap_or("the selected path")),
            preview
                .get("next_source_offset")
                .map(scalar_text)
                .unwrap_or_else(|| "unavailable".into()),
            inline_code(text_field(value, "generation").unwrap_or("unavailable"))
        ));
    }
}

fn render_inspect(out: &mut String, value: &Value) {
    let (node, summary) = (&value["node"], &value["summary"]);
    out.push_str("## Symbol\n\n");
    if let Some(name) = text_field(node, "qualname").or_else(|| text_field(node, "name")) {
        out.push_str(&format!("- **{}**", escape_text(name)));
        if let Some(k) = text_field(node, "kind") {
            out.push_str(&format!(" (`{}`)", escape_text(k)));
        }
        if let Some(s) = text_field(node, "signature")
            .or_else(|| text_field(summary, "signature"))
            .or_else(|| text_field(&node["details"], "signature"))
        {
            let sig = code_span(s);
            out.push_str(&format!(" — `{sig}`"));
        }
        out.push('\n');
    }
    if let (Some(p), Some(l)) = (text_field(node, "path"), u64_field(node, "line")) {
        out.push_str(&format!(
            "- Source: {}\n",
            format_link(p, Some(l), text_field(node, "uri"))
        ));
    }
    if let Some(doc) = text_field(node, "docstring")
        .or_else(|| text_field(summary, "docstring"))
        .or_else(|| text_field(&node["details"], "doc"))
    {
        out.push_str(&format!(
            "\n{}\n",
            doc.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        ));
    }
    render_inspect_container(out, node, summary);
    if let Some(calls) = summary.get("calls").and_then(Value::as_object) {
        let mut hdr = false;
        for (dir, title, role) in [
            ("inbound", "Callers", "caller"),
            ("outbound", "Calls", "callee"),
        ] {
            if let Some(count) = calls.get(dir).and_then(|r| r.get("count")) {
                if !std::mem::replace(&mut hdr, true) {
                    out.push_str("\n### Available relation categories\n\n");
                }
                out.push_str(&format!("- {title}: {}\n", scalar_text(count)));
                render_graph_items(out, calls[dir].get("preview"), role);
            }
        }
    }
    render_inspect_invariants(out, &value["governing_invariants"]);
    render_inspect_docs_and_source(out, value);
}

fn render_inspect_container(out: &mut String, node: &Value, summary: &Value) {
    if let Some(c) = text_field(node, "container") {
        out.push_str(&format!("- Container: `{}`\n", escape_text(c)));
    } else if let Some(c) = summary.get("container").filter(|v| !v.is_null()) {
        let name = text_field(c, "qualname")
            .or_else(|| text_field(c, "name"))
            .unwrap_or("container");
        let path = text_field(c, "path").unwrap_or("");
        let coord = u64_field(c, "line")
            .map(|l| format!("{path}#L{l}"))
            .unwrap_or_else(|| path.to_owned());
        match text_field(c, "uri") {
            Some(u) => out.push_str(&format!("- Container: [{}]({u})\n", escape_text(name))),
            None => out.push_str(&format!(
                "- Container: `{}` at `{}`\n",
                escape_text(name),
                escape_text(&coord)
            )),
        }
    }
}

fn render_search(out: &mut String, value: &Value) {
    let query = text_field(&value["request_scope"], "pattern")
        .or_else(|| text_field(value, "query"))
        .or_else(|| text_field(value, "pattern"));
    let page = &value["nodes"];
    let items = page_items(page).unwrap_or(&[]);
    let groups = page.get("grouped_by_file").and_then(Value::as_object);
    let grouped_count: usize = groups
        .into_iter()
        .flat_map(|g| g.values())
        .filter_map(Value::as_array)
        .map(Vec::len)
        .sum();
    let (docs_items, rules_items, config_items) = (
        page_items(&value["docs"]).unwrap_or(&[]),
        page_items(&value["rules"]).unwrap_or(&[]),
        page_items(&value["config"]).unwrap_or(&[]),
    );
    let has_federated =
        !docs_items.is_empty() || !rules_items.is_empty() || !config_items.is_empty();
    let scope = operation_scope(value, DiscoveryKind::Search);
    if items.is_empty() && grouped_count == 0 && !has_federated {
        if u64_field(page, "total").unwrap_or(0) == 0 {
            out.push_str(&format!("## Search\n\nNo indexed matches for `{}`. This result is limited to the request and does not establish global absence. Try a narrower symbol name or widen the kind/path scope.\n", escape_text(query.unwrap_or("the requested pattern"))));
        } else {
            out.push_str("No matches are present on this page; the total or remaining search scope is unavailable.\n");
        }
        render_page_continuation(out, page, "search results", scope.as_deref().or(query));
        return;
    }
    let active_page = select_search_page(value, !items.is_empty() || grouped_count > 0);
    let total_label = match u64_field(active_page, "total") {
        Some(t) if t > 1000 => "1000+".to_owned(),
        Some(t) => t.to_string(),
        None if active_page.get("has_more") == Some(&Value::Bool(true)) => "1000+".to_owned(),
        None => (docs_items.len() + rules_items.len() + config_items.len()).to_string(),
    };
    out.push_str(&format!(
        "## Search for `{}` — {total_label} indexed matches\n\n",
        escape_text(query.unwrap_or("the requested pattern"))
    ));
    let mut index = 1;
    for item in items {
        render_search_item(out, item, text_field(item, "path").unwrap_or(""), index);
        index += 1;
    }
    for (path, entries) in groups.into_iter().flatten() {
        for item in entries.as_array().into_iter().flatten() {
            render_search_item(out, item, path, index);
            index += 1;
        }
    }
    render_federated_buckets(out, docs_items, rules_items, config_items);
    let mut rendered = false;
    for (bucket, label) in search_continuation_buckets(value) {
        render_page_continuation(out, bucket, label, scope.as_deref().or(query));
        rendered = true;
    }
    if !rendered {
        render_page_continuation(
            out,
            active_page,
            "search results",
            scope.as_deref().or(query),
        );
    }
}

fn render_search_item(out: &mut String, item: &Value, path: &str, index: usize) {
    let name = text_field(item, "qualname")
        .or_else(|| text_field(item, "name"))
        .unwrap_or("indexed symbol");
    out.push_str(&format!("{index}. **{}**", escape_text(name)));
    let tags: Vec<&str> = ["kind", "classification"]
        .into_iter()
        .filter_map(|k| text_field(item, k))
        .collect();
    if !tags.is_empty() {
        out.push_str(&format!(" (`{}`)", tags.join("`, `")));
    }
    if !path.is_empty() || text_field(item, "uri").is_some() {
        out.push_str(&format!(
            " — {}",
            format_link(path, u64_field(item, "line"), text_field(item, "uri"))
        ));
    }
    if let Some(callers) = u64_field(item, "inbound_callers").filter(|&c| c > 0) {
        out.push_str(&format!(" · {callers} callers"));
    }
    let full = text_field(item, "uri").is_some();
    if let Some(reason) = text_field(item, "match_reason") {
        let lbl = match reason {
            "exact_name" => "exact symbol name",
            "name_prefix" => "name prefix",
            "exact_qualified_name" => "exact qualified name",
            "name_fragment" => "name fragment",
            "indexed_text" => "indexed text",
            "name_pattern" => "name pattern",
            "qualified_pattern" => "qualified-name pattern",
            _ => reason,
        };
        out.push_str(&format!(
            "{}`{}`",
            if full { " · Match reason: " } else { " · " },
            escape_text(lbl)
        ));
    }
    out.push('\n');
    let mut details = Vec::new();
    if let Some(s) = text_field(item, "signature") {
        details.push(format!("`{}`", code_span(&compact_inline(s, 120))));
    }
    if let Some(d) = text_field(item, "docstring_first_sentence") {
        let doc = escape_text(&compact_inline(d, 120));
        details.push(if full {
            format!("Documentation: {doc}")
        } else {
            doc
        });
    }
    if let Some(s) =
        text_field(item, "match_snippet").filter(|_| text_field(item, "source").is_none())
    {
        details.push(format!("match: `{}`", code_span(&compact_inline(s, 120))));
    }
    let pulse = &item["graph_pulse"];
    if let Some(summary) = format_search_graph_pulse(pulse, full) {
        details.push(summary);
    }
    if !details.is_empty() {
        out.push_str(&format!("   {}\n", details.join(" | ")));
    }
    if full && !pulse.is_null() {
        render_graph_items(out, pulse.pointer("/callers/preview"), "caller");
        render_graph_items(out, pulse.pointer("/covering_tests/items"), "test");
    }
    if let Some(source) = text_field(item, "source") {
        append_fenced_block(out, "text", source, 0);
    }
}

fn format_search_graph_pulse(pulse: &Value, full: bool) -> Option<String> {
    if pulse.is_null() {
        return None;
    }
    let mut p_parts = Vec::new();
    for (k, desc) in [("callers", "callers"), ("implementations", "impls")] {
        if let Some(n) = pulse.get(k) {
            if let Some(c) = u64_field(n, "count").filter(|&c| c > 0) {
                p_parts.push(format!("{c} {desc}"));
            } else if text_field(n, "availability") == Some("unavailable") {
                p_parts.push(format!("{desc}: unavailable"));
            }
        }
    }
    if let Some(tests) = pulse.get("covering_tests") {
        let total = u64_field(tests, "total").unwrap_or(0);
        match text_field(tests, "discovery_method") {
            Some("graph") if total > 0 => p_parts.push(if full {
                format!("verified covering tests: {total}")
            } else {
                format!("{total} tests")
            }),
            Some(m) if total > 0 => p_parts.push(format!("tests: {m}")),
            None if text_field(tests, "availability") == Some("unavailable") => {
                p_parts.push("tests: unavailable".to_owned())
            }
            _ => {}
        }
    }
    (!p_parts.is_empty()).then(|| format!("pulse: {}", p_parts.join(", ")))
}

fn render_graph_items(out: &mut String, items: Option<&Value>, role: &str) {
    for item in items.and_then(Value::as_array).into_iter().flatten() {
        let name = text_field(item, "qualname")
            .or_else(|| text_field(item, "name"))
            .unwrap_or("indexed symbol");
        let path = text_field(item, "path").unwrap_or("");
        let coord = u64_field(item, "line")
            .map(|l| format!("{path}#L{l}"))
            .unwrap_or_else(|| path.to_owned());
        match text_field(item, "uri") {
            Some(uri) => out.push_str(&format!(
                "    - {role}: [{} — `{}`]({uri})\n",
                escape_text(name),
                escape_text(&coord)
            )),
            None if coord.is_empty() => {
                out.push_str(&format!("    - {role}: {}\n", escape_text(name)))
            }
            None => out.push_str(&format!(
                "    - {role}: {} at `{}`\n",
                escape_text(name),
                escape_text(&coord)
            )),
        }
    }
}

fn render_ast_matches(out: &mut String, value: &Value) {
    let page = &value["matches"];
    let matches = page_items(page).unwrap_or(&[]);
    let (pattern, language) = (
        text_field(value, "pattern").unwrap_or("the requested pattern"),
        text_field(value, "language").unwrap_or("language unavailable"),
    );
    out.push_str(&format!(
        "## AST search for `{}` in `{}`\n\n",
        escape_text(pattern),
        escape_text(language)
    ));
    let total_unavail = text_field(page, "total_status") == Some("unavailable")
        || page.get("computation_truncated") == Some(&Value::Bool(true))
        || value.get("truncated") == Some(&Value::Bool(true));
    if let Some(total) = u64_field(page, "total").filter(|_| !total_unavail) {
        out.push_str(&format!("{total} total matches\n\n"));
    } else if total_unavail {
        out.push_str(&format!(
            "{} matches on this page; total unavailable\n\n",
            matches.len()
        ));
    } else {
        out.push_str(&format!("{} matches\n\n", matches.len()));
    }
    if matches.is_empty() {
        out.push_str("No AST matches were returned for the bounded search.\n");
    }
    for m in matches {
        render_ast_match_item(out, m);
    }
    if total_unavail {
        out.push_str("\n- Total: unavailable for this bounded search.\n");
    } else if let Some(t) = page.get("total") {
        out.push_str(&format!("\n- Total: {}\n", scalar_text(t)));
    }
    if page.is_object() {
        let scope = operation_scope(value, DiscoveryKind::Ast)
            .unwrap_or_else(|| format!("pattern={pattern}, language={language}"));
        render_page_continuation(out, page, "AST matches", Some(&scope));
    }
    if let Some(t) = value.get("truncated") {
        out.push_str(&format!("\n- Search truncated: {}\n", scalar_text(t)));
    }
}

fn render_ast_match_item(out: &mut String, m: &Value) {
    out.push_str("- Match");
    if let Some(path) = text_field(m, "path") {
        let lbl = match (u64_field(m, "line"), u64_field(m, "end_line")) {
            (Some(l), Some(e)) if e != l => format!("{path}#L{l}-L{e}"),
            (Some(l), _) => format!("{path}#L{l}"),
            _ => path.to_owned(),
        };
        match text_field(m, "uri") {
            Some(u) => out.push_str(&format!(" in [{}]({u})", escape_text(&lbl))),
            None => out.push_str(&format!(" in `{}`", escape_text(&lbl))),
        }
    }
    out.push('\n');
    if let Some(snippet) = text_field(m, "snippet").or_else(|| text_field(m, "text")) {
        out.push_str("  - Matched syntax:\n\n");
        append_fenced_block(out, "text", snippet, 0);
    }
    for k in ["captures", "enclosing"] {
        if let Some(f) = m.get(k) {
            out.push_str(&format!(
                "  - {k}: `{}`\n",
                f.as_str().map(code_span).unwrap_or_else(|| f.to_string())
            ));
        }
    }
}

fn render_evidence_row(out: &mut String, item: &Value, content: Option<&str>, include_meta: bool) {
    let path = text_field(item, "path").unwrap_or("indexed evidence");
    out.push_str(&format!(
        "- {}",
        format_link(
            path,
            u64_field(item, "doc_line").or_else(|| u64_field(item, "line")),
            text_field(item, "uri")
        )
    ));
    let section = text_field(item, "section_title")
        .or_else(|| {
            (!include_meta)
                .then(|| text_field(item, "reason"))
                .flatten()
        })
        .unwrap_or("");
    if !section.is_empty() {
        out.push_str(&format!(" — {}", escape_text(section)));
    }
    if include_meta {
        let mut meta = Vec::new();
        if let Some(id) = text_field(item, "doc_id") {
            meta.push(format!("id {}", inline_code(id)));
        }
        if let Some(dt) = text_field(item, "doc_type") {
            meta.push(format!("type {}", inline_code(dt)));
        }
        if let Some(l) = u64_field(item, "line") {
            meta.push(format!("citation line {l}"));
        }
        if !meta.is_empty() {
            out.push_str(&format!(" ({})", meta.join(", ")));
        }
    }
    out.push('\n');
    if let Some(c) = content.filter(|c| !c.is_empty()) {
        out.push('\n');
        for l in c.lines() {
            out.push_str(&format!("> {}\n", escape_text(l)));
        }
        out.push('\n');
    }
}

pub(super) fn code_span(value: &str) -> String {
    value.replace('`', "\\`").replace('\n', " ")
}

pub(super) fn compact_inline(text: &str, max_chars: usize) -> String {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() <= max_chars {
        normalized
    } else {
        let mut s: String = normalized.chars().take(max_chars).collect();
        s.push('…');
        s
    }
}

pub(super) fn select_search_page(value: &Value, has_code: bool) -> &Value {
    if has_code {
        return &value["nodes"];
    }
    for key in ["docs", "rules", "config"] {
        if page_items(&value[key]).is_some_and(|items| !items.is_empty()) {
            return &value[key];
        }
    }
    &value["nodes"]
}

pub(super) fn render_federated_buckets(
    out: &mut String,
    docs_items: &[Value],
    rules_items: &[Value],
    config_items: &[Value],
) {
    if !docs_items.is_empty() {
        out.push_str("\n### Docs\n\n");
        for (i, item) in docs_items.iter().enumerate() {
            let title = text_field(item, "section_title")
                .or_else(|| text_field(item, "title"))
                .unwrap_or("section");
            let path = text_field(item, "path").unwrap_or("");
            let line = u64_field(item, "start_line")
                .or_else(|| u64_field(item, "line"))
                .map(|l| format!("#L{l}"))
                .unwrap_or_default();
            let loc = match text_field(item, "uri") {
                Some(u) => format!("[{}{}]({u})", escape_text(path), line),
                None => format!("`{}{}`", escape_text(path), line),
            };
            out.push_str(&format!("{}. **{}** — {loc}\n", i + 1, escape_text(title)));
            if let Some(excerpt) = text_field(item, "excerpt").filter(|e| !e.is_empty()) {
                out.push_str(&format!(
                    "   > {}\n",
                    escape_text(&compact_inline(excerpt, 200))
                ));
            }
        }
    }
    for (heading, items, keys) in [
        ("Rules", rules_items, ("id", "id", "rule", "message")),
        ("Config", config_items, ("path", "key", "language", "value")),
    ] {
        render_federated_kv_bucket(out, heading, items, keys);
    }
}

fn render_federated_kv_bucket(
    out: &mut String,
    heading: &str,
    items: &[Value],
    (id_key, alt_key, desc_key, alt_desc): (&str, &str, &str, &str),
) {
    if items.is_empty() {
        return;
    }
    out.push_str(&format!("\n### {heading}\n\n"));
    for (i, item) in items.iter().enumerate() {
        let id = text_field(item, id_key)
            .or_else(|| text_field(item, alt_key))
            .or_else(|| text_field(item, "name"))
            .unwrap_or(heading);
        let path = text_field(item, "path");
        let line = u64_field(item, "line")
            .or_else(|| u64_field(item, "start_line"))
            .map(|l| format!("#L{l}"))
            .unwrap_or_default();
        let uri = text_field(item, "uri");
        let label = if heading == "Config" {
            match uri {
                Some(u) => format!("[{}{}]({u})", escape_text(id), line),
                None => format!("**`{}`**", escape_text(id)),
            }
        } else {
            let loc = match (path, uri) {
                (Some(p), Some(u)) => format!(" ([{}{}]({u}))", escape_text(p), line),
                (Some(p), None) => format!(" (`{}{}`)", escape_text(p), line),
                _ => String::new(),
            };
            format!("**`{}`**{loc}", escape_text(id))
        };
        let desc = text_field(item, desc_key)
            .or_else(|| text_field(item, alt_desc))
            .or_else(|| text_field(item, "description"))
            .unwrap_or("");
        let suffix = if desc.is_empty() {
            String::new()
        } else {
            format!(" — {}", escape_text(&compact_inline(desc, 120)))
        };
        out.push_str(&format!("{}. {label}{suffix}\n", i + 1));
    }
}

pub(super) fn format_link(path: &str, line: Option<u64>, uri: Option<&str>) -> String {
    let label = line
        .map(|l| format!("{path}#L{l}"))
        .unwrap_or_else(|| path.to_owned());
    match uri {
        Some(u) => format!("[{}]({u})", escape_text(&label)),
        None => format!("`{}`", escape_text(&label)),
    }
}

pub(crate) fn search_continuation_buckets(value: &Value) -> Vec<(&Value, &'static str)> {
    [
        (&value["nodes"], "search results"),
        (&value["docs"], "doc results"),
        (&value["rules"], "rule results"),
        (&value["config"], "config results"),
    ]
    .into_iter()
    .filter(|(b, _)| b.get("has_more") == Some(&Value::Bool(true)))
    .collect()
}
