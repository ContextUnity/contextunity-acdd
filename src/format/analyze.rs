//! Compact Markdown presentation for the `code_map_analyze` diagnostic modes.

use super::fields::{page_items, scalar_text, strings, text_field, u64_field};
use super::text::{escape_text, inline_code};
use super::traversal::{format_repo_location, page_has_no_display_entries, write_page_stats};
use acdd_core::subsystems::ToolId;
use serde_json::Value;

pub(super) fn render_if_analyze(value: &Value, title: &str) -> Option<String> {
    if title != ToolId::CodeMapAnalyze.as_str() {
        return None;
    }
    let mode = text_field(value, "mode")?;
    let mut out = format!("# {} ({mode})\n\n", escape_text(title));
    match mode {
        "hotspots" => render_hotspots(&mut out, value),
        "boundary" => render_boundary(&mut out, value),
        "path" => render_path(&mut out, value),
        "entrypoints" => render_entrypoints(&mut out, value),
        "diff_impact" => render_diff_impact(&mut out, value),
        "cochange" => render_cochange(&mut out, value),
        "file_domains" => render_file_domains(&mut out, value),
        "score" => render_score(&mut out, value),
        "worktree_diff" => render_worktree_diff(&mut out, value),
        _ => return None,
    }
    Some(out)
}

fn write_summary(out: &mut String, obj: &Value, keys: &[(&str, &str)]) {
    let parts: Vec<String> = keys
        .iter()
        .filter_map(|(k, lbl)| {
            obj.get(*k)
                .filter(|v| !v.is_null())
                .map(|v| format!("**{lbl}:** `{}`", scalar_text(v)))
        })
        .collect();
    if !parts.is_empty() {
        out.push_str(&format!("- {}\n", parts.join(" | ")));
    }
}

fn write_obj_summary(out: &mut String, root: &Value, field: &str, keys: &[(&str, &str)]) {
    if let Some(sub) = root.get(field) {
        write_summary(out, sub, keys);
    }
}

fn render_section(
    out: &mut String,
    value: &Value,
    field: &str,
    heading: &str,
    mut fmt_item: impl FnMut(&Value) -> String,
) {
    let Some(page) = value.get(field) else {
        return;
    };
    let items = page_items(page);
    if page_has_no_display_entries(page, items) {
        return;
    }
    out.push_str(&format!("\n## {heading}\n\n"));
    write_page_stats(out, page, items);
    for item in items.into_iter().flatten() {
        out.push_str(&format!("- {}\n", fmt_item(item)));
    }
}

fn sym_ref(item: &Value) -> String {
    let name = text_field(item, "qualname")
        .or_else(|| text_field(item, "id"))
        .or_else(|| text_field(item, "name"))
        .unwrap_or("symbol");
    match format_repo_location(item) {
        Some(loc) => format!("{} ({})", inline_code(name), inline_code(&loc)),
        None => inline_code(name),
    }
}

fn write_analyze_header(out: &mut String, v: &Value, summary_fields: &[(&str, &str)]) {
    write_summary(out, v, &[("target", "target")]);
    write_obj_summary(out, v, "summary", summary_fields);
}

fn render_hotspots(out: &mut String, v: &Value) {
    write_analyze_header(
        out,
        v,
        &[
            ("total_symbols", "symbols"),
            ("tested_symbols", "tested"),
            ("untested_symbols", "untested"),
        ],
    );
    write_obj_summary(
        out,
        v,
        "pagerank",
        &[
            ("damping", "damping"),
            ("iterations", "iters"),
            ("converged", "converged"),
            ("graph_nodes", "nodes"),
            ("graph_edges", "edges"),
        ],
    );
    render_section(out, v, "hotspots", "Hotspots", |i| {
        let cov = if i["test_covered"].as_bool() == Some(true) {
            "tested"
        } else {
            "untested"
        };
        let (sc, pr) = (
            scalar_text(&i["hotspot_score"]),
            scalar_text(&i["pagerank"]),
        );
        let (fi, fo, cx) = (
            u64_field(i, "fan_in").unwrap_or(0),
            u64_field(i, "fan_out").unwrap_or(0),
            u64_field(i, "complexity_proxy").unwrap_or(0),
        );
        format!(
            "{} — score `{sc}`, pr `{pr}`, in `{fi}`/out `{fo}`, cx `{cx}`, `{cov}`",
            sym_ref(i)
        )
    });
}

fn render_boundary(out: &mut String, v: &Value) {
    write_analyze_header(
        out,
        v,
        &[
            ("scoped_symbols", "symbols"),
            ("public_symbols", "public"),
            ("inbound_external_callers", "inbound"),
            ("internal_only_public_count", "internal_only_pub"),
        ],
    );
    render_section(out, v, "inbound_callers", "Inbound external callers", |i| {
        let loc = text_field(i, "caller_path")
            .map(|p| match u64_field(i, "caller_line") {
                Some(l) => format!(" ({})", inline_code(&format!("{p}:{l}"))),
                None => format!(" ({})", inline_code(p)),
            })
            .unwrap_or_default();
        let (c, k, t) = (
            text_field(i, "caller").unwrap_or("?"),
            text_field(i, "edge_kind").unwrap_or("edge"),
            text_field(i, "target").unwrap_or("?"),
        );
        format!("{} --[{k}]--> {}{loc}", inline_code(c), inline_code(t))
    });
    render_section(
        out,
        v,
        "outbound_dependencies",
        "Outbound dependencies",
        |i| {
            let (t, s, n) = (
                text_field(i, "target").unwrap_or("?"),
                text_field(i, "scope").unwrap_or("external"),
                u64_field(i, "edge_count").unwrap_or(0),
            );
            format!("{} [{s}] (`{n}` edges)", inline_code(t))
        },
    );
    render_section(
        out,
        v,
        "internal_only_public",
        "Internal-only public symbols",
        |i| {
            format!(
                "{} — external `0`, internal `{}`",
                sym_ref(i),
                u64_field(i, "internal_caller_count").unwrap_or(0)
            )
        },
    );
}

fn render_path(out: &mut String, v: &Value) {
    for (k, lbl) in [("from", "From"), ("to", "To")] {
        if let Some(node) = v.get(k) {
            out.push_str(&format!("- **{lbl}:** {}\n", sym_ref(node)));
        }
    }
    write_summary(
        out,
        v,
        &[
            ("reachable", "reachable"),
            ("shortest_hops", "shortest_hops"),
            ("total_paths", "paths"),
        ],
    );
    let Some(paths) = v.get("paths").and_then(Value::as_array) else {
        return;
    };
    out.push_str("\n## Paths\n\n");
    if paths.is_empty() {
        out.push_str("No path found within depth budget.\n");
    }
    for (idx, p) in paths.iter().enumerate() {
        let hops = u64_field(p, "hops").unwrap_or(0);
        let chain: Vec<String> = p
            .get("edges")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|e| {
                format!(
                    "{} --[{}]--> {}",
                    inline_code(text_field(e, "src").unwrap_or("?")),
                    text_field(e, "kind").unwrap_or("edge"),
                    inline_code(text_field(e, "dst").unwrap_or("?"))
                )
            })
            .collect();
        if chain.is_empty() {
            out.push_str(&format!("{}. (`{hops}` hops, self)\n", idx + 1));
        } else {
            out.push_str(&format!(
                "{}. (`{hops}` hops) {}\n",
                idx + 1,
                chain.join(" -> ")
            ));
        }
    }
}

fn render_entrypoints(out: &mut String, v: &Value) {
    if let Some(t) = v.get("target") {
        out.push_str(&format!("- **Target:** {}\n", sym_ref(t)));
    }
    write_obj_summary(
        out,
        v,
        "summary",
        &[
            ("total_roots", "roots"),
            ("explicit_entrypoints", "explicit"),
            ("uncalled_public_roots", "public_roots"),
        ],
    );
    render_section(out, v, "roots", "Entrypoint roots", |i| {
        let chain: Vec<&str> = i
            .get("call_path")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let suffix = if chain.is_empty() {
            String::new()
        } else {
            format!(" — {}", chain.join(" -> "))
        };
        format!(
            "[{}] {} (`{}` hops){suffix}",
            text_field(i, "category").unwrap_or("root"),
            sym_ref(i),
            u64_field(i, "hops").unwrap_or(0)
        )
    });
}

fn render_diff_impact(out: &mut String, v: &Value) {
    write_summary(
        out,
        v,
        &[
            ("target", "target"),
            ("base", "base"),
            ("complete", "complete"),
        ],
    );
    render_section(out, v, "changed_symbols", "Changed symbols", |i| {
        let sig = if i["signature_touched"].as_bool() == Some(true) {
            " `[signature_touched]`"
        } else {
            ""
        };
        format!("{}{sig}", sym_ref(i))
    });
    render_section(out, v, "uncovered_symbols", "Uncovered symbols", sym_ref);
    render_section(out, v, "tests", "Affected tests", |i| {
        format!(
            "{} (`{}` hops)",
            sym_ref(i),
            u64_field(i, "hops").unwrap_or(0)
        )
    });
    render_section(out, v, "affected_docs", "Governed documents", |i| {
        let loc = format_repo_location(i)
            .map(|l| inline_code(&l))
            .unwrap_or_default();
        let (inv, title) = (
            text_field(i, "invariant_id").unwrap_or("INV"),
            text_field(i, "section_title").unwrap_or(""),
        );
        format!("{} {loc} — {title}", inline_code(inv))
    });
    render_section(out, v, "nodes", "Reached nodes", |i| {
        format!(
            "{} (d=`{}`)",
            sym_ref(i),
            u64_field(i, "distance").unwrap_or(0)
        )
    });
    render_section(out, v, "unmapped_changes", "Unmapped changes", |i| {
        format!(
            "{} — `{}`",
            inline_code(text_field(i, "path").unwrap_or("?")),
            text_field(i, "reason").unwrap_or("unmapped")
        )
    });
}

fn render_cochange(out: &mut String, v: &Value) {
    write_summary(out, v, &[("target", "target"), ("base", "base")]);
    write_obj_summary(
        out,
        v,
        "summary",
        &[
            ("commits_scanned", "commits_scanned"),
            ("commits_skipped_large", "skipped_large"),
            ("unlinked_pairs", "unlinked_pairs"),
        ],
    );
    render_section(out, v, "pairs", "Unlinked co-change pairs", |i| {
        let (a, b) = (
            text_field(i, "file_a").unwrap_or("?"),
            text_field(i, "file_b").unwrap_or("?"),
        );
        let (c, conf) = (
            u64_field(i, "cochange_count").unwrap_or(0),
            scalar_text(&i["confidence"]),
        );
        format!(
            "{} <-> {} — `{c}` co-changes (confidence `{conf}`)",
            inline_code(a),
            inline_code(b)
        )
    });
}

fn render_file_domains(out: &mut String, v: &Value) {
    write_summary(out, v, &[("target", "target")]);
    write_obj_summary(
        out,
        v,
        "summary",
        &[
            ("files_analyzed", "files"),
            ("multi_domain", "multi_domain"),
            ("oversized_callables", "oversized_callables"),
            ("cohesive", "cohesive"),
        ],
    );
    render_section(out, v, "files", "File domains", |i| {
        let plan: String = strings(&i["split_plan"])
            .iter()
            .map(|step| format!("\n  - {}", escape_text(step)))
            .collect();
        format!(
            "{} — `{}` (`{}` prod lines){plan}",
            inline_code(text_field(i, "path").unwrap_or("?")),
            text_field(i, "classification").unwrap_or("?"),
            u64_field(i, "prod_lines").unwrap_or(0),
        )
    });
}

fn render_score(out: &mut String, v: &Value) {
    let score = v["overall_score"].as_f64().unwrap_or(0.0);
    let slop = v["ai_slop_index"].as_f64().unwrap_or(0.0);
    let grade = text_field(v, "grade").unwrap_or("?");
    let cov = text_field(v, "coverage").unwrap_or("?");
    out.push_str(&format!(
        "- **Cleanliness Score**: `{score:.2}` / 100 (Grade `{grade}`)\n\
         - **AI-Slop Index**: `{slop:.2}`\n\
         - **Coverage**: `{cov}`\n\n"
    ));
    if let Some(delta) = v.get("delta").filter(|d| d.is_object()) {
        render_score_delta(out, text_field(v, "baseline_ref").unwrap_or("?"), delta);
    }
    if let Some(axes) = v["axes"].as_array() {
        out.push_str("## Axes\n\n| Axis | Score | Findings | Density | Coverage |\n|---|---:|---:|---:|---|\n");
        for a in axes {
            let unavailable = text_field(a, "coverage") == Some("unavailable");
            let num = |key: &str| {
                if unavailable {
                    "—".to_owned()
                } else {
                    format!("{:.2}", a[key].as_f64().unwrap_or(0.0))
                }
            };
            out.push_str(&format!(
                "| {} | {} | {} | {} | `{}` |\n",
                escape_text(text_field(a, "label").unwrap_or("?")),
                num("score"),
                u64_field(a, "raw_findings").unwrap_or(0),
                num("density"),
                text_field(a, "coverage").unwrap_or("?"),
            ));
        }
        out.push('\n');
    }
    render_section(out, v, "hotspots", "Top Hotspots", |i| {
        let location = match text_field(i, "symbol") {
            Some(symbol) => format!("{} :: {}", text_field(i, "path").unwrap_or("?"), symbol),
            None => text_field(i, "path").unwrap_or("?").to_owned(),
        };
        let signals = i["top_signals"]
            .as_array()
            .map(|s| {
                s.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .filter(|s| !s.is_empty())
            .map_or_else(String::new, |s| format!(" [{s}]"));
        format!(
            "{}{signals} — impact `{:.2}`, findings `{}`",
            inline_code(&location),
            i["weighted_impact"].as_f64().unwrap_or(0.0),
            u64_field(i, "finding_count").unwrap_or(0),
        )
    });
    if let Some(rules) = v["suggested_rules"].as_array() {
        out.push_str("## Suggested Draft Rules\n\n");
        if rules.is_empty() {
            out.push_str("No recurring smells requiring draft rules.\n");
        } else {
            for r in rules {
                out.push_str(&format!(
                    "- `{}` [`{}`] (`{}` × {}): {}\n",
                    text_field(r, "id").unwrap_or("?"),
                    text_field(r, "kind").unwrap_or("rule"),
                    text_field(r, "signal").unwrap_or("?"),
                    u64_field(r, "count").unwrap_or(0),
                    escape_text(text_field(r, "rationale").unwrap_or("")),
                ));
            }
        }
    }
}

fn render_score_delta(out: &mut String, base_ref: &str, delta: &Value) {
    let before = delta["overall_before"].as_f64().unwrap_or(0.0);
    let after = delta["overall_after"].as_f64().unwrap_or(0.0);
    let diff = delta["overall_delta"].as_f64().unwrap_or(0.0);
    out.push_str(&format!(
        "## Baseline Delta (`{}`)\n\n\
         - Overall: `{before:.2}` -> `{after:.2}` (`{diff:+.2}`)\n\n",
        escape_text(base_ref)
    ));
    let Some(d_axes) = delta["axes"].as_array() else {
        return;
    };
    out.push_str(
        "| Axis | Before | After | Delta | Findings Delta | Status |\n|---|---:|---:|---:|---:|---|\n",
    );
    for a in d_axes {
        let status = if a["regressed"].as_bool() == Some(true) {
            "REGRESSED"
        } else {
            "ok"
        };
        out.push_str(&format!(
            "| {} | {:.2} | {:.2} | {:+.2} | {:+} | `{status}` |\n",
            escape_text(text_field(a, "label").unwrap_or("?")),
            a["before"].as_f64().unwrap_or(0.0),
            a["after"].as_f64().unwrap_or(0.0),
            a["delta"].as_f64().unwrap_or(0.0),
            a["findings_delta"].as_i64().unwrap_or(0),
        ));
    }
    out.push('\n');
}

fn join_str_field(v: &Value, field: &str) -> String {
    v[field]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

fn render_worktree_diff(out: &mut String, v: &Value) {
    write_obj_summary(
        out,
        v,
        "summary",
        &[
            ("active_worktrees", "active_worktrees"),
            ("overlays_scanned", "overlays_scanned"),
            ("stale_overlays", "stale_overlays"),
            ("changed_files", "changed_files"),
            ("modified_symbols", "modified_symbols"),
            ("overlapping_files", "overlapping_files"),
            ("overlapping_symbols", "overlapping_symbols"),
            ("impacted_callers", "impacted_callers"),
            ("diagnostics", "diagnostics"),
        ],
    );
    render_section(out, v, "overlapping_files", "Overlapping files", |i| {
        format!(
            "{} — {}",
            inline_code(text_field(i, "path").unwrap_or("?")),
            join_str_field(i, "worktrees")
        )
    });
    render_section(out, v, "overlapping_symbols", "Overlapping symbols", |i| {
        format!("{} — {}", sym_ref(i), join_str_field(i, "worktrees"))
    });
    render_section(out, v, "impacted_callers", "Impacted callers", |i| {
        format!("{} -> {}", sym_ref(i), join_str_field(i, "target_symbols"))
    });
    render_section(out, v, "diagnostics", "Diagnostics", |i| {
        format!(
            "`{}` ({}): {}",
            text_field(i, "code").unwrap_or("DIAG"),
            text_field(i, "worktree").unwrap_or("?"),
            text_field(i, "message").unwrap_or("")
        )
    });
}

#[cfg(test)]
mod tests {
    use super::render_if_analyze;
    use acdd_core::subsystems::ToolId;
    use serde_json::json;

    #[test]
    fn score_markdown_shows_hotspot_symbols_and_dashes_unavailable_axes() {
        let rendered = render_if_analyze(
            &json!({"mode":"score","overall_score":90.0,"ai_slop_index":10.0,"grade":"A","coverage":"partial",
                "axes":[{"label":"Performance","score":0.0,"raw_findings":0,"density":0.0,"coverage":"unavailable"}],
                "hotspots":[
                    {"path":"src/a.rs","symbol":"f","weighted_impact":2.0,"finding_count":1,"top_signals":["x.y","z"]},
                    {"path":"src/b.rs","weighted_impact":1.0,"finding_count":1,"top_signals":[]}]}),
            ToolId::CodeMapAnalyze.as_str(),
        )
        .unwrap();
        for needle in [
            "| Performance | — | 0 | — | `unavailable` |",
            "`src/a.rs :: f` [x.y, z] —",
            "`src/b.rs` —",
        ] {
            assert!(rendered.contains(needle), "missing {needle}: {rendered}");
        }
    }
}
