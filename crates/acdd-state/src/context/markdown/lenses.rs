use serde_json::{Map, Value};

fn join_json_str_list(arr: Option<&Value>) -> String {
    arr.and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

fn render_instructions_lens(out: &mut String, val: &Value) {
    out.push_str("\n## Repository Instructions - MANDATORY\n\n");
    let directive = val
        .get("directive")
        .and_then(Value::as_str)
        .unwrap_or("MANDATORY: read repository rules for respective scope.");
    out.push_str(directive);
    out.push_str(" Read via `get_doc(path_or_id=...)` / `acdd docs get <path>`.\n\n");
    for item in val
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let path = item.get("path").and_then(Value::as_str).unwrap_or_default();
        let headings = join_json_str_list(item.get("headings"));
        if headings.is_empty() {
            out.push_str(&format!("- `{path}`\n"));
        } else {
            out.push_str(&format!("- `{path}` — headings: {headings}\n"));
        }
    }
}

fn render_workspace_config_lens(out: &mut String, val: &Value) {
    out.push_str("\n## Workspace Configuration\n\n");
    for key in ["docs_roots", "workflows_dirs", "available_workflows"] {
        if let Some(arr) = val.get(key) {
            out.push_str(&format!("- {key}: [{}]\n", join_json_str_list(Some(arr))));
        }
    }
    if let Some(max_meta) = val
        .pointer("/limits/max_metadata_bytes")
        .and_then(Value::as_u64)
    {
        out.push_str(&format!("- limits.max_metadata_bytes: {max_meta}\n"));
    }
    if let Some(zones) = val.get("architecture_zones").and_then(Value::as_object) {
        for (zone, globs) in zones {
            out.push_str(&format!(
                "- zone `{zone}`: [{}]\n",
                join_json_str_list(Some(globs))
            ));
        }
    }
    for (name, spec) in val
        .get("specs")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let next_ids = spec
            .get("next_ids")
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| format!("{k}={s}")))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let location = spec
            .get("default_draft_dir")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                let pats = join_json_str_list(spec.get("patterns"));
                (!pats.is_empty()).then_some(pats)
            })
            .or_else(|| {
                spec.get("path")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            })
            .unwrap_or_default();
        let prefixes = join_json_str_list(spec.get("prefixes"));
        let mut meta = Vec::new();
        if !prefixes.is_empty() {
            meta.push(format!("prefixes: [{prefixes}]"));
        }
        if let Some(d) = spec.get("digits").and_then(Value::as_u64) {
            meta.push(format!("digits: {d}"));
        }
        if let Some(w) = spec
            .get("workflow")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            meta.push(format!("workflow: `{w}`"));
        }
        if !next_ids.is_empty() {
            meta.push(format!("next: {next_ids}"));
        }
        if meta.is_empty() {
            out.push_str(&format!("- spec `{name}`: `{location}`\n"));
        } else {
            out.push_str(&format!(
                "- spec `{name}`: `{location}` ({})\n",
                meta.join(", ")
            ));
        }
    }
}

fn render_docs_invariants_lens(out: &mut String, val: &Value) {
    out.push_str("\n## Governing Invariants\n\n");
    for item in val
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let id = item.get("id").and_then(Value::as_str).unwrap_or_default();
        let path = item.get("path").and_then(Value::as_str).unwrap_or_default();
        let line = item.get("line").and_then(Value::as_u64).unwrap_or(0);
        let loc = if line > 0 {
            format!("{path}:{line}")
        } else {
            path.to_owned()
        };
        let enforced = if item.get("enforced").and_then(Value::as_bool) == Some(true) {
            " [ENFORCED]"
        } else {
            ""
        };
        let rule = item.get("rule").and_then(Value::as_str).unwrap_or_default();
        if rule.is_empty() {
            out.push_str(&format!("- `{id}`{enforced} (`{loc}`)\n"));
        } else {
            out.push_str(&format!("- `{id}`{enforced} (`{loc}`): {rule}\n"));
        }
    }
}

fn render_adrs_lens(out: &mut String, val: &Value) {
    out.push_str("\n## Architectural Decision Records - MANDATORY\n\n");
    out.push_str("Read relevant ADRs via `get_doc(path_or_id=...)` / `acdd docs get <path>`.\n\n");
    for item in val
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let path = item.get("path").and_then(Value::as_str).unwrap_or_default();
        out.push_str(&format!("- {title}: `{path}`\n"));
    }
}

fn render_generic_paths_lens(out: &mut String, key: &str, val: &Value) {
    out.push_str(&format!("\n## Path Context (`{key}`)\n\n"));
    out.push_str(
        "Read relevant documents via `get_doc(path_or_id=...)` / `acdd docs get <path>`.\n\n",
    );
    let items = val
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    for item in items {
        let path = item.get("path").and_then(Value::as_str).unwrap_or_default();
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !title.is_empty() && title != path {
            out.push_str(&format!("- {title}: `{path}`\n"));
        } else {
            out.push_str(&format!("- `{path}`\n"));
        }
    }
    let total = val
        .get("total")
        .and_then(Value::as_u64)
        .map_or(items.len(), |t| usize::try_from(t).unwrap_or(usize::MAX));
    let overflow = total.saturating_sub(items.len());
    if overflow > 0 {
        out.push_str(&format!("- ... (+{overflow} more)\n"));
    }
}

fn render_specs_lens(out: &mut String, key: &str, val: &Value) {
    out.push_str(&format!("\n## Spec Context (`{key}`)\n\n"));
    let items = val
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    for item in items {
        let spec_id = item
            .get("spec_id")
            .or_else(|| item.get("id"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let path = item.get("path").and_then(Value::as_str).unwrap_or_default();
        let item_ref = item.get("ref").and_then(Value::as_str).unwrap_or_default();
        let status = item
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let summary = item
            .get("summary")
            .or_else(|| item.get("title"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        let label = if item_ref.is_empty() {
            spec_id.to_owned()
        } else {
            format!("{spec_id}#{item_ref}")
        };
        let mut meta = Vec::new();
        if !status.is_empty() {
            meta.push(status.to_owned());
        }
        if !path.is_empty() {
            meta.push(format!("`{path}`"));
        }
        let meta_str = if meta.is_empty() {
            String::new()
        } else {
            format!(" ({})", meta.join(", "))
        };
        if summary.is_empty() {
            out.push_str(&format!("- `{label}`{meta_str}\n"));
        } else {
            out.push_str(&format!("- `{label}`{meta_str}: {summary}\n"));
        }
    }
    let total = val
        .get("total")
        .and_then(Value::as_u64)
        .map_or(items.len(), |t| usize::try_from(t).unwrap_or(usize::MAX));
    let overflow = total.saturating_sub(items.len());
    if overflow > 0 {
        out.push_str(&format!("- ... (+{overflow} more)\n"));
    }
}

pub(super) fn render_context_lenses_markdown(out: &mut String, lenses: &Map<String, Value>) {
    for (key, val) in lenses {
        match key.as_str() {
            "paths.instructions" => render_instructions_lens(out, val),
            "paths.adrs" => render_adrs_lens(out, val),
            other if other.starts_with("paths.") => render_generic_paths_lens(out, other, val),
            other if other.starts_with("specs.") => render_specs_lens(out, other, val),
            "docs.workspace_config" => render_workspace_config_lens(out, val),
            "docs.invariants" => render_docs_invariants_lens(out, val),
            "code.symbols" => render_code_symbols_lens(out, val),
            "code.tests" => render_code_tests_lens(out, val),
            "code.external_callers" => render_code_external_callers_lens(out, val),
            other => render_generic_context_lens(out, other, val),
        }
    }
}

fn render_code_symbols_lens(out: &mut String, val: &Value) {
    out.push_str("\n## Scoped Symbols\n\n");
    let keys = ["reference_outlines", "canonical_owners", "items"];
    let section = |key| (val[key].as_array().into_iter().flatten()).map(move |i| (key, i));
    for (key, item) in keys.into_iter().flat_map(section) {
        let text = |key: &str| item.get(key).and_then(Value::as_str).unwrap_or_default();
        let line = item.get("line").and_then(Value::as_u64).unwrap_or(0);
        let end = item.get("end_line").and_then(Value::as_u64).unwrap_or(line);
        let entry = match key {
            "canonical_owners" => {
                let owners: Vec<&str> = (item.get("owners").and_then(Value::as_array).into_iter())
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                format!(
                    "- Canonical owner `{}`: `{}` — {}",
                    text("rule"),
                    owners.join("`, `"),
                    text("concern")
                )
            }
            "reference_outlines" if item.get("unresolved").is_some() => {
                format!("- Reference `{}`: unresolved", text("selector"))
            }
            "reference_outlines" => format!(
                "- Reference `{}` → `{}` : {line}:{end} : `{}`",
                text("selector"),
                text("qualname"),
                text("signature")
            ),
            _ => format!(
                "- `{}` : {line}:{end} : `{}`",
                text("qualname"),
                text("signature")
            ),
        };
        out.push_str(&entry);
        out.push('\n');
    }
}

fn render_code_tests_lens(out: &mut String, val: &Value) {
    out.push_str("\n## Scoped Tests\n\n");
    for item in val
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let qn = item
            .get("qualname")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let path = item.get("path").and_then(Value::as_str).unwrap_or_default();
        let line = item.get("line").and_then(Value::as_u64).unwrap_or(0);
        out.push_str(&format!("- `{qn}` (`{path}:{line}`)\n"));
    }
}

fn render_code_external_callers_lens(out: &mut String, val: &Value) {
    out.push_str("\n## External Callers\n\n");
    let items = val
        .get("items")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    for item in items {
        let sym = item
            .get("symbol")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let path = item.get("path").and_then(Value::as_str).unwrap_or_default();
        let sig_chg = item
            .get("signature_changed")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let callers = join_json_str_list(item.get("external_callers"));
        let shown_callers = item
            .get("external_callers")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        let total_callers = item
            .get("external_callers_total")
            .and_then(Value::as_u64)
            .map_or(shown_callers, |t| usize::try_from(t).unwrap_or(usize::MAX));
        let caller_overflow = total_callers.saturating_sub(shown_callers);
        let flag = if sig_chg { " [SIG CHANGED]" } else { "" };
        if caller_overflow > 0 {
            out.push_str(&format!(
                "- `{sym}` (`{path}`{flag}) -> {callers} (+{caller_overflow} more)\n"
            ));
        } else {
            out.push_str(&format!("- `{sym}` (`{path}`{flag}) -> {callers}\n"));
        }
    }
    let total = val
        .get("total")
        .and_then(Value::as_u64)
        .map_or(items.len(), |t| usize::try_from(t).unwrap_or(usize::MAX));
    let overflow = total.saturating_sub(items.len());
    if overflow > 0 {
        out.push_str(&format!("- ... (+{overflow} more)\n"));
    }
}

fn fmt_md_code_span(raw: &str) -> String {
    let s = raw.replace('\r', "\\r").replace('\n', "\\n");
    let f = "`".repeat(s.split(|c| c != '`').map(str::len).max().unwrap_or(0) + 1);
    let p = s.starts_with('`') || s.ends_with('`') || (s.starts_with(' ') && s.ends_with(' '));
    let pad = ["", " "][usize::from(p && s.contains(|c| c != ' '))];
    format!("{f}{pad}{s}{pad}{f}")
}

fn fmt_lens_key(k: &str) -> String {
    if !k.is_empty()
        && k.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        k.to_owned()
    } else {
        fmt_md_code_span(k)
    }
}

fn fmt_lens_val(val: &Value) -> String {
    match val {
        Value::String(s) if s.is_empty() => "\"\"".to_owned(),
        Value::String(s) => fmt_md_code_span(s),
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(fmt_lens_val).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(m) => format!(
            "{{{}}}",
            m.iter()
                .map(|(k, v)| format!("{}: {}", fmt_lens_key(k), fmt_lens_val(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        other => other.to_string(),
    }
}

fn render_generic_context_lens(out: &mut String, name: &str, val: &Value) {
    out.push_str(&format!("\n### Context: `{}`\n\n", name.replace('`', "")));
    let Some(obj) = val.as_object() else {
        out.push_str(&format!("- {}\n", fmt_lens_val(val)));
        return;
    };
    for (k, v) in obj {
        let rendered = match v {
            Value::Null => continue,
            Value::Array(a) if a.is_empty() => continue,
            Value::String(s) if s.is_empty() => continue,
            Value::Array(a) => a.iter().map(fmt_lens_val).collect::<Vec<_>>().join(", "),
            _ => fmt_lens_val(v),
        };
        out.push_str(&format!("- **{}**: {rendered}\n", fmt_lens_key(k)));
    }
}
