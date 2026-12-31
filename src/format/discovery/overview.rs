//! `code_map_overview` Markdown layout: workspace summary, resolution health, and discovery hubs.

use crate::format::fields::{page_items, scalar_text, strings, text_field, u64_field};
use crate::format::text::{append_fenced_block, escape_text, inline_code};
use serde_json::Value;

/// Semantic discovery operations with a domain-specific Markdown layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoveryKind {
    /// Workspace inventory and indexed health.
    Overview,
    /// One selected symbol and its verified context.
    Inspect,
    /// Ranked symbol matches and bounded graph context.
    Search,
    /// AST matches or a profile-provided syntax diagnostic.
    Ast,
}

pub(super) fn render_json_section(out: &mut String, title: &str, value: &Value) {
    out.push_str(&format!("\n## {}\n\n", escape_text(title)));
    append_fenced_block(
        out,
        "json",
        &serde_json::to_string_pretty(value).unwrap_or_else(|_| "null".into()),
        0,
    );
}

pub(super) fn render_page_continuation(
    out: &mut String,
    page: &Value,
    name: &str,
    scope: Option<&str>,
) {
    if page.get("has_more") == Some(&Value::Bool(true)) {
        let next = page
            .get("next_offset")
            .map(scalar_text)
            .unwrap_or_else(|| "unknown".into());
        match text_field(page, "generation") {
            Some(gen) => {
                let gen = if gen.len() == 64 && gen.bytes().all(|b| b.is_ascii_hexdigit()) {
                    &gen[..8]
                } else {
                    gen
                };
                out.push_str(&format!(
                    "\nContinue {name}{} at offset {next} with generation {}.\n",
                    scope
                        .map(|s| format!(" for {}", inline_code(s)))
                        .unwrap_or_else(|| " for the same original request scope".into()),
                    inline_code(gen)
                ));
            }
            None => out.push_str(&format!(
                "\nMore {name} remain at offset {next}, but the accepted generation is unavailable; continuation cannot be safely replayed.\n"
            )),
        }
    }
    if page.get("computation_truncated") == Some(&Value::Bool(true)) {
        out.push_str("\nThe bounded computation was truncated; totals may be unavailable.\n");
    }
}

pub(super) fn operation_scope(value: &Value, kind: DiscoveryKind) -> Option<String> {
    if let Some(scope) = value.get("request_scope").and_then(Value::as_object) {
        let entries: Vec<String> = scope
            .iter()
            .filter(|(k, v)| {
                k.as_str() != "workspace_root" && !v.is_null() && v.as_bool() != Some(false)
            })
            .map(|(k, v)| {
                format!(
                    "{k}={}",
                    v.as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| v.to_string())
                )
            })
            .collect();
        if !entries.is_empty() {
            return Some(entries.join(", "));
        }
    }
    match kind {
        DiscoveryKind::Overview => text_field(value, "path")
            .map(|p| format!("path={p}"))
            .or_else(|| text_field(value, "workspace_root").map(|r| format!("workspace_root={r}"))),
        DiscoveryKind::Inspect => match (
            text_field(&value["node"], "id"),
            text_field(&value["node"], "path"),
        ) {
            (Some(id), Some(p)) => Some(format!("selector={id}, path={p}")),
            (Some(id), None) => Some(format!("selector={id}")),
            _ => None,
        },
        DiscoveryKind::Search => text_field(value, "pattern").map(|p| format!("pattern={p}")),
        DiscoveryKind::Ast => Some(format!(
            "pattern={}, language={}",
            text_field(value, "pattern")?,
            text_field(value, "language").unwrap_or("language unavailable")
        )),
    }
}
fn render_overview_counts_and_languages(out: &mut String, value: &Value) {
    render_overview_counts(out, value);
    let Some(languages) = value
        .get("languages")
        .and_then(page_items)
        .filter(|l| !l.is_empty())
    else {
        return;
    };
    out.push_str("\n## Languages\n\n");
    for lang in languages {
        let files = lang
            .get("files")
            .map(scalar_text)
            .unwrap_or_else(|| "unavailable".into());
        out.push_str(&format!(
            "- `{}`: {files} files",
            escape_text(text_field(lang, "language").unwrap_or("unknown"))
        ));
        for (f, d) in [
            ("resolved", "resolved"),
            ("unresolved", "unresolved"),
            ("ambiguous", "ambiguous"),
            ("external_imports", "external references"),
            ("parse_errors", "parse errors"),
            ("parse_gaps", "parse gaps"),
        ] {
            if let Some(c) = lang
                .get(f)
                .filter(|c| !(f == "parse_gaps" && c.as_u64() == Some(0)))
            {
                out.push_str(&format!("; {d}: {}", scalar_text(c)));
            }
        }
        out.push('\n');
    }
}

fn render_overview_counts(out: &mut String, value: &Value) {
    let Some(counts) = value.get("counts").filter(|c| c.is_object()) else {
        return;
    };
    let line = |counts: &Value| {
        [
            ("files", "files"),
            ("nodes", "nodes"),
            ("edges", "edges"),
            ("doc_sections", "doc sections"),
            ("parse_errors", "parse errors"),
            ("parse_gaps", "parse gaps"),
            ("unresolved", "unresolved"),
            ("external_imports", "external"),
        ]
        .into_iter()
        .filter_map(|(k, lbl)| {
            counts
                .get(k)
                .filter(|c| !(k == "parse_gaps" && c.as_u64() == Some(0)))
                .map(|c| format!("{lbl}: {}", scalar_text(c)))
        })
        .collect::<Vec<_>>()
        .join(" | ")
    };
    if let (Some(primary), Some(linked)) = (counts.get("primary"), counts.get("linked")) {
        out.push_str(&format!(
            "\n## Indexed counts\n\n- Primary: {}\n- Linked workspaces: {}\n",
            line(primary),
            line(linked)
        ));
    } else {
        let totals = line(counts);
        if !totals.is_empty() {
            out.push_str(&format!("\n## Indexed counts\n\n- {totals}\n"));
        }
    }
}

const OVERVIEW_HUB_CAP: usize = 8;

fn render_overview_discovery(out: &mut String, container: &Value, scope: Option<&str>) {
    if let Some(m) = container
        .get("manifest_components")
        .filter(|v| !v.is_null())
    {
        render_manifest_components(out, m, scope);
    }
    if let Some(hubs) = container.get("documentation_hubs").filter(|v| !v.is_null()) {
        out.push_str("\n## Discovery documentation hub\n\n");
        if hubs.get("available") == Some(&Value::Bool(false)) {
            out.push_str(&format!(
                "Documentation hub unavailable: {}\n",
                text_field(hubs, "cause").unwrap_or("indexed document inventory unavailable")
            ));
        } else {
            let items = page_items(hubs).unwrap_or(&[]);
            for item in items.iter().take(OVERVIEW_HUB_CAP) {
                let (path, sec) = (
                    text_field(item, "path").unwrap_or("unknown document"),
                    text_field(item, "section_title").unwrap_or("document"),
                );
                let anchor = u64_field(item, "line")
                    .map(|l| format!("#L{l}"))
                    .unwrap_or_default();
                match text_field(item, "uri") {
                    Some(u) => out.push_str(&format!(
                        "- [{} — {}{anchor}]({u})\n",
                        escape_text(path),
                        escape_text(sec)
                    )),
                    None => out.push_str(&format!(
                        "- `{}` — {}{anchor}\n",
                        escape_text(path),
                        escape_text(sec)
                    )),
                }
            }
            if items.len() > OVERVIEW_HUB_CAP {
                out.push_str(&format!(
                    "- … and {} more hubs\n",
                    items.len() - OVERVIEW_HUB_CAP
                ));
            }
            render_page_continuation(out, hubs, "documentation hubs", scope);
        }
    }
    if let Some(runs) = container.get("active_runs").filter(|v| !v.is_null()) {
        render_discovery_active_runs(out, runs);
    }
}

fn render_discovery_active_runs(out: &mut String, runs: &Value) {
    out.push_str("\n## Discovery active runs\n\n");
    if text_field(runs, "availability") == Some("unavailable") {
        out.push_str(&format!(
            "Active run inventory unavailable: {}\n",
            text_field(runs, "cause").unwrap_or("state inventory unavailable")
        ));
    } else if page_items(runs).unwrap_or(&[]).is_empty() {
        out.push_str("No active runs.\n");
    } else {
        for item in page_items(runs).unwrap_or(&[]) {
            let rid = text_field(item, "run_id").unwrap_or("run");
            let rname = text_field(item, "run_name").unwrap_or(rid);
            let meta = format!(
                "`{}`; status=`{}`; workflow=`{}`; isolation=`{}`",
                escape_text(rid),
                escape_text(text_field(item, "status").unwrap_or("active")),
                escape_text(text_field(item, "profile_id").unwrap_or("default")),
                escape_text(text_field(item, "isolation").unwrap_or("worktree"))
            );
            match (text_field(item, "spec_path"), text_field(item, "uri")) {
                (Some(_), Some(u)) => {
                    out.push_str(&format!("- [{}]({u}) ({meta})\n", escape_text(rname)))
                }
                (Some(s), None) => out.push_str(&format!(
                    "- **{}** ({meta}; spec=`{}`)\n",
                    escape_text(rname),
                    escape_text(s)
                )),
                (None, _) => out.push_str(&format!("- **{}** ({meta})\n", escape_text(rname))),
            }
        }
    }
}

pub(super) fn render_overview(out: &mut String, value: &Value) {
    out.push_str("## Workspace\n\n");
    let root = text_field(value, "workspace_root")
        .or_else(|| text_field(&value["workspace"], "root"))
        .or_else(|| text_field(&value["metadata"], "workspace_root"));
    if let Some(r) = root {
        out.push_str(&format!("- Root: `{}`\n", escape_text(r)));
    }
    if let Some(p) = text_field(value, "path") {
        out.push_str(&format!("- Path: `{}`\n", escape_text(p)));
    }
    let scope = operation_scope(value, DiscoveryKind::Overview)
        .or_else(|| root.map(|r| format!("workspace_root={r}")));
    for (k, lbl) in [("worktree", "Worktree"), ("branch", "Branch")] {
        if let Some(v) = text_field(&value["workspace"], k) {
            out.push_str(&format!("- {lbl}: `{}`\n", escape_text(v)));
        }
    }
    if let Some(f) = value.get("freshness") {
        let st = text_field(f, "status").unwrap_or("unavailable");
        if !matches!(st, "matched" | "source_inventory_matched") {
            out.push_str(&format!(
                "- Freshness warning: {} ({})\n",
                escape_text(st),
                escape_text(
                    text_field(f, "cause")
                        .or_else(|| text_field(f, "refresh"))
                        .unwrap_or("freshness evidence unavailable")
                )
            ));
        }
    }
    let compiled = strings(&value["compiled_profiles"]);
    render_overview_counts_and_languages(out, value);
    render_overview_skipped_and_coverage(out, value);
    if let Some(files) = value.get("files") {
        render_overview_files(out, files, scope.as_deref());
    }
    if let Some(comp) = value.get("components") {
        render_overview_components(out, comp, scope.as_deref());
    }
    if value.get("compiled_profiles").is_some() {
        if compiled.is_empty() {
            out.push_str("\n- Compiled profiles: none\n");
        } else {
            let inline: Vec<String> = compiled
                .iter()
                .map(|p| format!("`{}`", escape_text(p)))
                .collect();
            out.push_str(&format!(
                "\n- **Compiled profiles:** {}\n",
                inline.join(", ")
            ));
        }
    }
    if let Some(scopes) = value.get("coverage_by_workspace").and_then(page_items) {
        out.push_str("\n## Resolution health\n\n");
        for ws in scopes {
            out.push_str(&format!(
                "### {}\n\n",
                escape_text(text_field(ws, "name").unwrap_or("workspace"))
            ));
            render_resolution_health(out, ws);
        }
    }
    for c in [value.get("discovery"), Some(value)].into_iter().flatten() {
        render_overview_discovery(out, c, scope.as_deref());
    }
    if let Some(c) = value.get("cycles") {
        render_json_section(out, "Dependency cycles", c);
    }
    if let Some(t) = value.get("topology") {
        render_json_section(out, "Module topology", t);
    }
    render_overview_lint_zones(out, value);
    render_canonical_owners(out, value);
    render_overview_metadata(out, value);
}

/// Compact `single_owner` owner cards (`rule`: owners — concern), omitted when none are configured.
fn render_canonical_owners(out: &mut String, value: &Value) {
    let Some(cards) = value.get("canonical_owners").and_then(Value::as_array) else {
        return;
    };
    if cards.is_empty() {
        return;
    }
    out.push_str("\n## Canonical Owners\n\n");
    for card in cards {
        let owners: Vec<String> = strings(&card["owners"])
            .iter()
            .map(|o| format!("`{}`", escape_text(o)))
            .collect();
        let concern = text_field(card, "concern")
            .map(|c| format!(" — {}", escape_text(c)))
            .unwrap_or_default();
        out.push_str(&format!(
            "- `{}`: {}{concern}\n",
            escape_text(text_field(card, "rule").unwrap_or_default()),
            owners.join(", ")
        ));
    }
}

fn render_overview_metadata(out: &mut String, value: &Value) {
    match value.get("metadata") {
        Some(Value::Array(entries)) if entries.is_empty() => {}
        Some(Value::Array(entries)) => {
            out.push_str("\n## Workspace metadata\n\n");
            for e in entries {
                out.push_str(&format!(
                    "- `{}`: `{}`\n",
                    escape_text(text_field(e, "key").unwrap_or("metadata key unavailable")),
                    e.get("value")
                        .map(scalar_text)
                        .unwrap_or_else(|| "unavailable".into())
                ));
            }
        }
        Some(meta) => render_json_section(out, "Workspace metadata", meta),
        None => {}
    }
}

fn render_overview_skipped_and_coverage(out: &mut String, value: &Value) {
    if let Some(skipped) = value.get("skipped_files").filter(|v| v.is_object()) {
        let total = u64_field(skipped, "total").unwrap_or(0);
        if total > 0 {
            let breakdown = skipped
                .get("by_reason")
                .and_then(Value::as_object)
                .map(|m| {
                    m.iter()
                        .map(|(k, v)| format!("{k}: {}", scalar_text(v)))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            out.push_str(&format!("\n## Skipped files ({total})\n\n"));
            if !breakdown.is_empty() {
                out.push_str(&format!("- {breakdown}\n"));
            }
            if let Some(largest) = skipped.get("largest").and_then(Value::as_array) {
                for item in largest {
                    let path = text_field(item, "path").unwrap_or("file");
                    let reason = text_field(item, "reason").unwrap_or("skipped");
                    let bytes = u64_field(item, "bytes").unwrap_or(0);
                    out.push_str(&format!(
                        "- `{}` ({reason}, {bytes} bytes)\n",
                        escape_text(path)
                    ));
                }
            }
        }
    }
    if let Some(dirs) = value.get("directory_coverage").and_then(Value::as_array) {
        if !dirs.is_empty() {
            out.push_str("\n## Tracked directory coverage\n\n");
            for item in dirs.iter().take(15) {
                let dir = text_field(item, "directory").unwrap_or(".");
                let indexed = u64_field(item, "indexed").unwrap_or(0);
                let tracked = u64_field(item, "tracked").unwrap_or(0);
                let pct = item.get("share").and_then(Value::as_f64).unwrap_or(0.0) * 100.0;
                out.push_str(&format!(
                    "- `{}`: {indexed}/{tracked} indexed ({pct:.1}%)\n",
                    escape_text(dir)
                ));
            }
        }
    }
}

fn render_overview_files(out: &mut String, files: &Value, scope: Option<&str>) {
    let items = page_items(files).unwrap_or(&[]);
    if items.is_empty() {
        return;
    }
    out.push_str("\n## Files\n\n");
    for item in items {
        let p = text_field(item, "path").unwrap_or("file");
        let lang = text_field(item, "language").unwrap_or("unknown");
        let syms = u64_field(item, "symbols").unwrap_or(0);
        out.push_str(&format!(
            "- `{}` ({lang}, {syms} symbols)\n",
            escape_text(p)
        ));
    }
    render_page_continuation(out, files, "files", scope);
}

fn render_overview_components(out: &mut String, comp: &Value, scope: Option<&str>) {
    out.push_str("\n## Directory components\n\n");
    let items = page_items(comp).unwrap_or(&[]);
    if items.is_empty() && u64_field(comp, "total") == Some(0) {
        out.push_str("No directory components were indexed.\n");
    }
    for item in items {
        let id = text_field(item, "id")
            .map(|i| format!(" (`{}`)", escape_text(i)))
            .unwrap_or_default();
        out.push_str(&format!(
            "- **{}**{id} — `{}`\n",
            escape_text(text_field(item, "name").unwrap_or("component")),
            escape_text(text_field(item, "path").unwrap_or("path unavailable"))
        ));
    }
    render_page_continuation(out, comp, "directory components", scope);
}

fn format_health_metric(health: &Value) -> String {
    if text_field(health, "availability") == Some("available") {
        let pct = health
            .get("percent")
            .and_then(Value::as_f64)
            .map(|v| format!("{v:.1}%"))
            .unwrap_or_else(|| "unavailable".into());
        format!(
            "{pct} ({} / {} non-external references)",
            u64_field(health, "resolved").unwrap_or(0),
            u64_field(health, "denominator").unwrap_or(0)
        )
    } else {
        format!(
            "unavailable ({})",
            escape_text(text_field(health, "cause").unwrap_or("insufficient indexed evidence"))
        )
    }
}

fn render_resolution_health(out: &mut String, scope: &Value) {
    let health = &scope["resolution_health"];
    out.push_str(&format!(
        "Resolution Health: {}\n",
        format_health_metric(health)
    ));
    if let (Some(r), Some(u), Some(a)) = (
        u64_field(scope, "resolved"),
        u64_field(scope, "unresolved"),
        u64_field(scope, "ambiguous"),
    ) {
        out.push_str(&format!("Resolved: {r}; unresolved: {u}; ambiguous: {a}\n"));
    }
    out.push_str(&format!(
        "External references: {} (excluded from health); external crate count: unavailable\n",
        scope
            .get("external_imports")
            .map(scalar_text)
            .unwrap_or_else(|| "unavailable".into())
    ));
    let mut has_partition = false;
    for (key, label) in [("prod", "Prod"), ("tests", "Tests")] {
        if let Some(bucket) = health.get(key).filter(|v| v.is_object()) {
            if !has_partition {
                out.push('\n');
                has_partition = true;
            }
            out.push_str(&format!("- {label}: {}", format_health_metric(bucket)));
            if let (Some(u), Some(a), Some(ext)) = (
                u64_field(bucket, "unresolved"),
                u64_field(bucket, "ambiguous"),
                u64_field(bucket, "external_imports"),
            ) {
                out.push_str(&format!(
                    " — unresolved: {u}; ambiguous: {a}; external: {ext}"
                ));
            }
            out.push('\n');
        }
    }
    let reasons = &scope["diagnostic_reasons"];
    let sep = if has_partition { "\n" } else { "" };
    if text_field(reasons, "availability") != Some("available") {
        out.push_str(&format!(
            "{sep}Diagnostic reasons: unavailable ({})\n",
            escape_text(text_field(reasons, "cause").unwrap_or("diagnostic aggregate unavailable"))
        ));
        return;
    }
    let Some(counts) = reasons.get("counts").and_then(Value::as_object) else {
        out.push_str(&format!(
            "{sep}Diagnostic reasons: unavailable (reason matrix not supplied)\n"
        ));
        return;
    };
    render_diagnostic_reason_counts(out, counts, sep);
}

fn render_diagnostic_reason_counts(
    out: &mut String,
    counts: &serde_json::Map<String, Value>,
    sep: &str,
) {
    let reason_label = |r: &str| {
        acdd_core::contracts::facts::UnresolvedReason::parse(r)
            .map_or("Recorded reason", |reason| reason.label())
    };
    let mut non_ext_lines = Vec::new();
    let mut external_rows = Vec::new();
    for (reason, statuses) in counts {
        let Some(statuses) = statuses.as_object() else {
            continue;
        };
        let total: u64 = statuses
            .iter()
            .filter(|(s, _)| s.as_str() != "external")
            .filter_map(|(_, c)| c.as_u64())
            .sum();
        if total > 0 {
            non_ext_lines.push(format!("- {} ({reason}): {total}\n", reason_label(reason)));
            for (status, n) in statuses
                .iter()
                .filter(|(s, _)| s.as_str() != "external")
                .filter_map(|(s, c)| c.as_u64().filter(|&n| n > 0).map(|n| (s, n)))
            {
                non_ext_lines.push(format!("  - Reason ({reason}, status={status}): {n}\n"));
            }
        }
        if let Some(n) = statuses
            .get("external")
            .and_then(Value::as_u64)
            .filter(|&n| n > 0)
        {
            external_rows.push((reason.as_str(), n));
        }
    }
    if !non_ext_lines.is_empty() {
        out.push_str("\nNon-external diagnostic references:\n");
        for line in &non_ext_lines {
            out.push_str(line);
        }
    }
    if !external_rows.is_empty() {
        if non_ext_lines.is_empty() {
            out.push_str(sep);
        }
        out.push_str("External-status diagnostic references:\n");
        for (reason, n) in external_rows {
            out.push_str(&format!(
                "- {} (reason={reason}, status=external): {n}\n",
                reason_label(reason)
            ));
        }
    }
}

fn render_manifest_components(out: &mut String, page: &Value, scope: Option<&str>) {
    out.push_str("\n## Manifest components\n\n");
    if text_field(page, "availability") == Some("unavailable")
        || page.get("available") == Some(&Value::Bool(false))
    {
        out.push_str(&format!(
            "Manifest inventory unavailable: {}\n",
            text_field(page, "cause").unwrap_or("inventory bounds prevented a complete scan")
        ));
        return;
    }
    let items = page_items(page).unwrap_or(&[]);
    if items.is_empty() {
        out.push_str(
            "No declared package components were found in the bounded manifest inventory.\n",
        );
    }
    for c in items {
        render_manifest_component_item(out, c);
    }
    for d in strings(&page["diagnostics"]) {
        out.push_str(&format!("- Manifest diagnostic: {}\n", escape_text(&d)));
    }
    for d in page
        .get("diagnostics")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
    {
        let path = d
            .get("manifest_path")
            .or_else(|| d.get("path"))
            .and_then(Value::as_str)
            .unwrap_or("manifest");
        let code = d
            .get("code")
            .and_then(Value::as_str)
            .unwrap_or("manifest_diagnostic");
        let reason = d
            .get("reason")
            .or_else(|| d.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("could not establish package identity");
        out.push_str(&format!(
            "- Manifest diagnostic at `{}` (`{}`): {}\n",
            escape_text(path),
            escape_text(code),
            escape_text(reason)
        ));
    }
    if page.get("diagnostics_truncated") == Some(&Value::Bool(true)) {
        out.push_str(&format!(
            "- Manifest diagnostics truncated; {} found.\n",
            page.get("diagnostic_total")
                .map(scalar_text)
                .unwrap_or_else(|| "unknown".into())
        ));
    } else if page.get("diagnostics_available") == Some(&Value::Bool(false)) {
        out.push_str(&format!(
            "- Manifest diagnostics unavailable: {}\n",
            text_field(page, "diagnostics_cause")
                .unwrap_or("inventory bounds prevented a complete scan")
        ));
    }
    render_page_continuation(out, page, "manifest components", scope);
}

fn render_manifest_component_item(out: &mut String, c: &Value) {
    let unit = text_field(c, "unit").unwrap_or("package");
    let name = text_field(c, "name").unwrap_or(if unit == "workspace" {
        "workspace"
    } else {
        "unnamed component"
    });
    out.push_str(&format!(
        "- **{}** (`{}`, {unit})",
        escape_text(name),
        text_field(c, "ecosystem").unwrap_or("unknown ecosystem")
    ));
    if let Some(ws) = text_field(c, "workspace").filter(|w| *w != "primary") {
        out.push_str(&format!(" · workspace `{}`", escape_text(ws)));
    }
    if let Some(d) = text_field(c, "description") {
        out.push_str(&format!(": {}", escape_text(d)));
    }
    if let Some(r) = text_field(c, "root").filter(|r| !r.is_empty()) {
        match text_field(c, "root_uri") {
            Some(u) => out.push_str(&format!(" — [root `{}`]({u})", escape_text(r))),
            None => out.push_str(&format!(" — root `{}`", escape_text(r))),
        }
    }
    if let (Some(p), Some(u)) = (
        text_field(c, "manifest_path"),
        text_field(c, "manifest_uri"),
    ) {
        out.push_str(&format!(" · [manifest `{}`]({u})", escape_text(p)));
    }
    let members: Vec<String> = c
        .get("workspace_members")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(escape_text)
        .collect();
    if !members.is_empty() {
        out.push_str(&format!(
            " · declared workspace members: {}",
            members.join(", ")
        ));
    }
    out.push('\n');
}

pub(super) fn render_overview_lint_zones(out: &mut String, value: &Value) {
    for (field, key, label) in [
        ("lint_zones", "name", "Lint zones"),
        ("active_lint_rules", "id", "Active lint rules"),
    ] {
        if let Some(arr) = value.get(field).and_then(Value::as_array) {
            let names: Vec<String> = arr
                .iter()
                .filter_map(|v| {
                    v.as_str()
                        .or_else(|| text_field(v, key))
                        .map(|s| format!("`{}`", escape_text(s)))
                })
                .collect();
            if !names.is_empty() {
                out.push_str(&format!("\n- **{label}:** {}\n", names.join(", ")));
            }
        }
    }
}
