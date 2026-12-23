use super::fields::{line_number, text_field, u64_field};
use super::text::{escape_text, inline_code};
use serde_json::Value;

pub(super) fn render(value: &Value, title: &str) -> String {
    match value.get("mode").and_then(Value::as_str) {
        Some("rule_catalog") => return render_catalog(value, title),
        Some("lint_eval") => return render_eval(value, title),
        _ => {}
    }
    if value.get("checked_paths").is_some() && value.get("lines").is_some() {
        return value
            .get("lines")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .take(6)
            .collect::<Vec<_>>()
            .join("\n");
    }
    let mut out = format!("# {}\n\n", escape_text(title));
    out.push_str("## Summary\n\n");

    let target = text_field(value, "target").filter(|s| !s.is_empty());
    match target {
        Some(t) => out.push_str(&format!("- **Target:** {}\n", inline_code(t))),
        None => out.push_str("- **Target:** workspace\n"),
    }
    if let Some(cats) = value.get("categories").and_then(Value::as_array) {
        let joined = cats
            .iter()
            .filter_map(Value::as_str)
            .map(inline_code)
            .collect::<Vec<_>>()
            .join(", ");
        if !joined.is_empty() {
            out.push_str(&format!("- **Categories:** {joined}\n"));
        }
    }
    render_skipped(&mut out, value);
    if let Some(sev) = text_field(value, "minimum_severity") {
        out.push_str(&format!("- **Minimum severity:** {}\n", inline_code(sev)));
    }
    if let Some(summary) = value.get("summary") {
        let total = u64_field(summary, "total").unwrap_or(0);
        let errors = u64_field(summary, "errors").unwrap_or(0);
        let warnings = u64_field(summary, "warnings").unwrap_or(0);
        let rules = u64_field(summary, "rules_evaluated").unwrap_or(0);
        out.push_str(&format!(
            "- **Total:** `{total}` (`{errors}` error(s), `{warnings}` warning(s), `{rules}` rule(s) evaluated)\n"
        ));
        if let Some(by_cat) = summary.get("by_category").and_then(Value::as_object) {
            let counts = by_cat
                .iter()
                .map(|(k, v)| format!("{}: `{}`", inline_code(k), v.as_u64().unwrap_or(0)))
                .collect::<Vec<_>>()
                .join(", ");
            if !counts.is_empty() {
                out.push_str(&format!("- **By category:** {counts}\n"));
            }
        }
    }

    out.push_str("\n## Violations\n\n");
    let items = value
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if items.is_empty() {
        out.push_str("No lint violations found.\n");
    }
    for item in items {
        render_violation(&mut out, item);
    }

    if value.get("has_more") == Some(&Value::Bool(true)) {
        let next_offset = u64_field(value, "next_offset").unwrap_or(0);
        let gen = text_field(value, "generation").unwrap_or("");
        out.push_str(&format!(
            "\n- **Continuation:** `offset={next_offset}` {}\n",
            inline_code(&format!("generation={gen}"))
        ));
    }
    if value.get("byte_limited") == Some(&Value::Bool(true)) {
        out.push_str("- **Budget:** truncated to response byte budget; narrow target/rules or page with `offset`.\n");
    }
    out
}

/// Lint categories a disabled subsystem removed from the run (for example `docs` with `modules.docs: false`) and
/// diff-scoped rules that could not compare against a baseline revision.
fn render_skipped(out: &mut String, value: &Value) {
    let lists = [
        ("skipped_categories", "category", "Skipped category"),
        ("skipped_rules", "rule_id", "Skipped rule"),
        ("partial_rules", "rule_id", "Partial coverage"),
    ];
    for (list, id_field, label) in lists {
        let entries = value.get(list).and_then(Value::as_array);
        for entry in entries.into_iter().flatten() {
            let id = text_field(entry, id_field).unwrap_or_default();
            let reason = text_field(entry, "reason").unwrap_or_default();
            let (id, reason) = (inline_code(id), escape_text(reason));
            out.push_str(&format!("- **{label}:** {id} ({reason})\n"));
        }
    }
}

fn render_violation(out: &mut String, item: &Value) {
    let sev = text_field(item, "severity")
        .unwrap_or("error")
        .to_ascii_uppercase();
    let cat = text_field(item, "category").unwrap_or("unknown");
    let rule_id = text_field(item, "rule_id").unwrap_or("unknown");
    let loc = format_item_location(item);
    let msg = text_field(item, "message").unwrap_or("");
    out.push_str(&format!(
        "- **[{sev}]** ({} / {}) {loc}: {}\n",
        inline_code(cat),
        inline_code(rule_id),
        escape_text(msg)
    ));
    for (field, label) in [
        ("invariant", "Invariant"),
        ("symbol", "Symbol"),
        ("target", "Target"),
    ] {
        if let Some(text) = text_field(item, field) {
            out.push_str(&format!("  - **{label}:** {}\n", inline_code(text)));
        }
    }
    let src_loc = item
        .get("rule_source")
        .map(format_item_location)
        .unwrap_or_default();
    if !src_loc.is_empty() {
        out.push_str(&format!("  - **Rule source:** {src_loc}\n"));
    }
    for (field, label) in [("suggestion", "Suggestion"), ("fix", "Fix")] {
        if let Some(text) = text_field(item, field) {
            out.push_str(&format!("  - **{label}:** {}\n", escape_text(text)));
        }
    }
}

fn render_catalog(value: &Value, title: &str) -> String {
    let mut out = format!("# {}\n\n## Summary\n\n", escape_text(title));
    let total = u64_field(value, "total").unwrap_or(0);
    let repo = u64_field(value, "repository_count").unwrap_or(0);
    let embedded = u64_field(value, "embedded_count").unwrap_or(0);
    out.push_str(&format!(
        "- **Total:** `{total}` (`{repo}` repository, `{embedded}` embedded)\n"
    ));
    render_skipped(&mut out, value);
    if let Some(disabled) = value.get("disabled_rules").and_then(Value::as_array) {
        let ids: Vec<String> = disabled
            .iter()
            .filter_map(|entry| Some((text_field(entry, "id")?, text_field(entry, "source"))))
            .map(|(id, source)| match source {
                Some(src) => format!(
                    "{} ({})",
                    inline_code(id),
                    escape_text(&format!("override: {src}"))
                ),
                None => inline_code(id),
            })
            .collect();
        if !ids.is_empty() {
            out.push_str(&format!("- **Disabled:** {}\n", ids.join(", ")));
        }
    }
    out.push_str("\n## Rules\n\n");
    let rules = value
        .get("rules")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if rules.is_empty() {
        out.push_str("No active rules.\n");
        return out;
    }
    for r in rules {
        let id = text_field(r, "id").unwrap_or("unknown");
        let origin = text_field(r, "origin").unwrap_or("unknown");
        let cat = text_field(r, "category").unwrap_or("arch");
        let kind = text_field(r, "kind").unwrap_or("unknown");
        let sev = text_field(r, "severity").unwrap_or("error");
        let src = text_field(r, "source").unwrap_or("unrecorded");
        out.push_str(&format!(
            "- {} ({} / {}, origin: {}, severity: {}, source: {})\n",
            inline_code(id),
            inline_code(cat),
            inline_code(kind),
            inline_code(origin),
            inline_code(sev),
            inline_code(src),
        ));
        if let Some(inv) = text_field(r, "invariant") {
            out.push_str(&format!("  - **Invariant:** {}\n", inline_code(inv)));
        }
        let settings = r.get("settings").and_then(Value::as_array);
        for s in settings.into_iter().flatten() {
            let name = text_field(s, "name").unwrap_or("unknown");
            let value = s.get("value").map(Value::to_string).unwrap_or_default();
            let origin =
                text_field(s, "source").map_or("default".to_owned(), |f| format!("override: {f}"));
            out.push_str(&format!(
                "  - **Setting:** {} = {} ({})\n",
                inline_code(name),
                inline_code(&value),
                escape_text(&origin)
            ));
        }
        if let Some(desc) = text_field(r, "description") {
            out.push_str(&format!("  - **Description:** {}\n", escape_text(desc)));
        }
        if let Some(fix) = text_field(r, "fix") {
            out.push_str(&format!("  - **Fix:** {}\n", escape_text(fix)));
        }
    }
    out
}

fn render_eval(value: &Value, title: &str) -> String {
    let mut out = format!("# {} (eval)\n\n", escape_text(title));
    if let Some(summary) = value.get("summary") {
        let rules = u64_field(summary, "rules_evaluated").unwrap_or(0);
        let skipped = u64_field(summary, "rules_without_examples").unwrap_or(0);
        let total = u64_field(summary, "fixtures_total").unwrap_or(0);
        let passed = u64_field(summary, "fixtures_passed").unwrap_or(0);
        let errors = u64_field(summary, "errors").unwrap_or(0);
        let n_a = u64_field(summary, "fixtures_not_applicable").unwrap_or(0);
        out.push_str(&format!(
            "- **Summary:** `{passed}/{total}` fixture(s) passed, `{errors}` failed, `{n_a}` not applicable (`{rules}` rule(s) evaluated, `{skipped}` without examples)\n\n"
        ));
    }
    let items = value
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    for item in items {
        let passed = item.get("passed").and_then(Value::as_bool).unwrap_or(false);
        let not_applicable = text_field(item, "actual") == Some("not_applicable");
        let status = match (passed, not_applicable) {
            (_, true) => "N/A",
            (true, _) => "PASS",
            _ => "FAIL",
        };
        let rule_id = text_field(item, "rule_id").unwrap_or("unknown");
        let expected = text_field(item, "expected").unwrap_or("?");
        let actual = text_field(item, "actual").unwrap_or("?");
        let name = text_field(item, "name").unwrap_or("");
        let label = if name.is_empty() {
            String::new()
        } else {
            format!(" ({})", escape_text(name))
        };
        out.push_str(&format!(
            "- **[{status}]** {}{label} — expected `{expected}`, actual `{actual}`\n",
            inline_code(rule_id)
        ));
        if let Some(detail) = text_field(item, "detail") {
            out.push_str(&format!("  - {}\n", escape_text(detail)));
        }
    }
    out
}

fn format_item_location(item: &Value) -> String {
    let Some(path) = text_field(item, "path") else {
        return String::new();
    };
    let label = match line_number(item) {
        Some(line) => inline_code(&format!("{path}:{line}")),
        None => inline_code(path),
    };
    match text_field(item, "uri") {
        Some(uri) => format!("[{label}]({uri})"),
        None => label,
    }
}
