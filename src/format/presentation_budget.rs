use super::core::{OperationKind, OutputFormat};
use super::discovery::{self, DiscoveryKind};
use super::presentation::{compact, is_noop_freshness, render_for_operation};
use super::presentation_page_tails::trim_page_tails;
use acdd_core::subsystems::ToolId;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize, Serialize)]
struct AcddReadEnvelopeDto {
    #[serde(rename = "Hints", default, skip_serializing)]
    hints: Option<Value>,
    #[serde(flatten)]
    fields: BTreeMap<String, Value>,
}

#[derive(Deserialize, Serialize)]
struct GenerationNodeDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    generation: Option<Value>,
    #[serde(flatten)]
    children: BTreeMap<String, Value>,
}

fn compact_for_format(value: &mut Value, opts: PresentationOptions<'_>) {
    compact(value, opts.operation, opts.explain);
    if opts.output_format == OutputFormat::Markdown
        && opts.operation == OperationKind::Navigation
        && value.get("freshness").is_some_and(is_noop_freshness)
    {
        if let Some(obj) = value.as_object_mut() {
            obj.remove("freshness");
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct PresentationOptions<'a> {
    pub(crate) output_format: OutputFormat,
    pub(crate) operation: OperationKind,
    pub(crate) title: &'a str,
    pub(crate) explain: Option<bool>,
    pub(crate) discovery: Option<DiscoveryKind>,
}

pub(crate) enum BoundedPresentation {
    Ok(String),
    AstDiagnostic(String),
    Oversized(String),
}

pub(crate) fn render_with_acdd_read_hints(value: &Value, opts: PresentationOptions<'_>) -> String {
    if opts.title == ToolId::AcddRead.as_str() && opts.output_format == OutputFormat::Markdown {
        let parsed = value
            .is_object()
            .then(|| serde_json::from_value::<AcddReadEnvelopeDto>(value.clone()).ok())
            .flatten();
        let (body, hints) = match parsed {
            Some(dto) => (
                serde_json::to_value(&dto).unwrap_or_else(|_| value.clone()),
                dto.hints,
            ),
            None => (value.clone(), None),
        };
        let mut rendered = render_for_operation(
            &body,
            opts.output_format,
            opts.title,
            opts.discovery,
            opts.operation,
        );
        if let Some(hints) = hints.and_then(|value| value.as_str().map(str::to_owned)) {
            rendered.push_str("\nHints: ");
            rendered.push_str(&hints.replace('\n', "\n       "));
            rendered.push('\n');
        }
        rendered
    } else {
        render_for_operation(
            value,
            opts.output_format,
            opts.title,
            opts.discovery,
            opts.operation,
        )
    }
}

fn render_fitting_budget(
    value: &mut Value,
    opts: PresentationOptions<'_>,
    budget: usize,
    measure_bytes: &dyn Fn(&str) -> usize,
) -> Option<String> {
    compact_for_format(value, opts);
    let rendered = render_with_acdd_read_hints(value, opts);
    (measure_bytes(&rendered) <= budget).then_some(rendered)
}

pub(crate) fn present_value_bounded(
    mut value: Value,
    budget: usize,
    opts: PresentationOptions<'_>,
    measure_bytes: &dyn Fn(&str) -> usize,
) -> BoundedPresentation {
    if opts.discovery == Some(DiscoveryKind::Ast) && value.get("diagnostic").is_some() {
        let diagnostic = &value["diagnostic"];
        let rendered = match opts.output_format {
            OutputFormat::Markdown => render_with_acdd_read_hints(&value, opts),
            OutputFormat::Json => discovery::ast_legacy_error(diagnostic),
        };
        return if measure_bytes(&rendered) <= budget {
            BoundedPresentation::AstDiagnostic(rendered)
        } else {
            BoundedPresentation::Oversized(
                "AST diagnostic exceeds the response byte limit; reduce the pattern or use JSON output."
                    .to_owned(),
            )
        };
    }

    let saved_generations = GenerationSnapshot::capture(&value);
    if let Some(rendered) = render_fitting_budget(&mut value, opts, budget, measure_bytes) {
        return BoundedPresentation::Ok(rendered);
    }

    if let Some(snapshot) = &saved_generations {
        snapshot.restore(&mut value);
    }
    if opts.title == ToolId::AcddRead.as_str() {
        return present_acdd_read_trimmed(&mut value, opts, budget, measure_bytes);
    }

    let allow_tasks = opts.operation == OperationKind::Navigation && value.get("tasks").is_some();
    let allow_items = matches!(
        opts.operation,
        OperationKind::Navigation | OperationKind::Sql
    );
    while trim_page_tails(&mut value, allow_tasks, allow_items) {
        if let Some(candidate) = render_fitting_budget(&mut value, opts, budget, measure_bytes) {
            return BoundedPresentation::Ok(candidate);
        }
        if let Some(snapshot) = &saved_generations {
            snapshot.restore(&mut value);
        }
    }
    compact(&mut value, opts.operation, opts.explain);
    BoundedPresentation::Oversized(oversized_response_message(
        &value,
        opts,
        budget,
        measure_bytes,
    ))
}

fn present_acdd_read_trimmed(
    value: &mut Value,
    opts: PresentationOptions<'_>,
    budget: usize,
    measure_bytes: &dyn Fn(&str) -> usize,
) -> BoundedPresentation {
    if !trim_snippet_source_to_budget(value, opts, budget, measure_bytes) {
        let msg = if value.get("source_preview").is_some() {
            "Snippet line exceeds the serialized response byte budget; use a larger response budget or read the local source file. No partial line was returned."
                .to_owned()
        } else {
            oversized_response_message(value, opts, budget, measure_bytes)
        };
        return BoundedPresentation::Oversized(msg);
    }
    match render_fitting_budget(value, opts, budget, measure_bytes) {
        Some(rendered) => BoundedPresentation::Ok(rendered),
        None => BoundedPresentation::Oversized(oversized_response_message(
            value,
            opts,
            budget,
            measure_bytes,
        )),
    }
}

struct GenerationSnapshot {
    generation: Option<Value>,
    children: Vec<(String, GenerationSnapshot)>,
}

impl GenerationSnapshot {
    fn capture(value: &Value) -> Option<Self> {
        let obj = value.as_object()?;
        let generation = obj.get("generation").cloned();
        let mut children = Vec::new();
        for (key, child) in obj {
            if let Some(snap) = Self::capture(child) {
                children.push((key.clone(), snap));
            }
        }
        (generation.is_some() || !children.is_empty()).then_some(Self {
            generation,
            children,
        })
    }

    fn restore(&self, value: &mut Value) {
        if !value.is_object() {
            return;
        }
        let Ok(mut node) = serde_json::from_value::<GenerationNodeDto>(value.clone()) else {
            return;
        };
        if let Some(gen) = &self.generation {
            node.generation = Some(gen.clone());
        }
        for (key, snap) in &self.children {
            if let Some(child) = node.children.get_mut(key) {
                snap.restore(child);
            }
        }
        if let Ok(encoded) = serde_json::to_value(node) {
            *value = encoded;
        }
    }
}

fn oversized_response_message(
    value: &Value,
    opts: PresentationOptions<'_>,
    budget: usize,
    measure_bytes: &dyn Fn(&str) -> usize,
) -> String {
    let is_task_list = opts.operation == OperationKind::Navigation && value.get("tasks").is_some();
    if is_task_list {
        if value
            .get("tasks")
            .and_then(Value::as_array)
            .is_some_and(|tasks| tasks.len() == 1)
        {
            let mut metadata = value.clone();
            metadata["tasks"] = json!([]);
            compact_for_format(&mut metadata, opts);
            let rendered = render_with_acdd_read_hints(&metadata, opts);
            if measure_bytes(&rendered) <= budget {
                "One complete task record exceeds the configured byte limit. Request compact task details, a smaller page, or a narrower filter; no partial task or continuation was returned."
                    .to_owned()
            } else {
                "Required task-list pagination metadata exceeds the configured byte limit. Narrow the workspace or filters; no partial task or continuation was returned."
                    .to_owned()
            }
        } else {
            "Task-list pagination metadata exceeds the configured byte limit. Narrow the workspace or filters; no partial task or continuation was returned."
                .to_owned()
        }
    } else {
        "Output exceeds the response byte limit because a complete item cannot fit. Use detail='compact', a smaller page, a narrower filter, or read the oversized record from its source; no partial item was returned and no continuation was consumed."
            .to_owned()
    }
}

#[derive(Deserialize, Serialize)]
struct SourcePreviewDto {
    #[serde(default)]
    start_line: Option<usize>,
    #[serde(default)]
    end_line: Option<usize>,
    #[serde(default)]
    body_lines: usize,
    #[serde(default)]
    leading_lines: usize,
    #[serde(default)]
    omitted_leading_lines: usize,
    #[serde(default)]
    omitted_body_lines: usize,
    #[serde(default)]
    has_more: bool,
    #[serde(default)]
    truncated_line: bool,
    #[serde(default)]
    next_source_offset: Option<usize>,
    #[serde(default)]
    continuation_hint: Option<String>,
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

#[derive(Deserialize, Serialize)]
struct SourceCandidateDto {
    #[serde(default)]
    source: String,
    source_preview: SourcePreviewDto,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    header: Option<String>,
    node: Value,
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

fn trim_snippet_source_to_budget(
    value: &mut Value,
    opts: PresentationOptions<'_>,
    budget: usize,
    measure_bytes: &dyn Fn(&str) -> usize,
) -> bool {
    let Some(source) = value.get("source").and_then(Value::as_str) else {
        return false;
    };
    let Some(preview) = value.get("source_preview") else {
        return false;
    };
    let Some(node_line) = value["node"]["line"]
        .as_u64()
        .and_then(|line| usize::try_from(line).ok())
    else {
        return false;
    };
    let Some(body_offset) = preview["body_offset"]
        .as_u64()
        .and_then(|number| usize::try_from(number).ok())
    else {
        return false;
    };
    let Some(total_body_lines) = preview["total_body_lines"]
        .as_u64()
        .and_then(|number| usize::try_from(number).ok())
    else {
        return false;
    };
    let Some(body_lines) = preview["body_lines"]
        .as_u64()
        .and_then(|number| usize::try_from(number).ok())
    else {
        return false;
    };
    let Some(leading_lines) = preview["leading_lines"]
        .as_u64()
        .and_then(|number| usize::try_from(number).ok())
    else {
        return false;
    };
    let omitted_leading = preview["omitted_leading_lines"]
        .as_u64()
        .and_then(|number| usize::try_from(number).ok())
        .unwrap_or_default();
    let Some(body_end) = body_offset.checked_add(body_lines) else {
        return false;
    };
    if body_end > total_body_lines {
        return false;
    }

    let source_lines = source.split_inclusive('\n').collect::<Vec<_>>();
    if leading_lines > source_lines.len() {
        return false;
    }
    let leading_parts = &source_lines[..leading_lines];
    let body_parts = &source_lines[leading_lines..];
    if body_parts.len() < body_lines {
        return false;
    }
    let source_page = SnippetSourcePage {
        node_line,
        body_offset,
        total_body_lines,
        original_leading: leading_lines,
        omitted_leading,
    };
    let fits = |candidate: &mut Value| {
        compact_for_format(candidate, opts);
        let rendered = render_with_acdd_read_hints(candidate, opts);
        measure_bytes(&rendered) <= budget
    };

    if body_lines > 0 {
        for kept_leading in (0..=leading_lines).rev() {
            let leading_text = leading_parts[leading_lines - kept_leading..].concat();
            match search_best_body_slice(
                value,
                &source_page,
                kept_leading,
                body_lines,
                &leading_text,
                body_parts,
                &fits,
            ) {
                Some(Some(candidate)) => {
                    *value = candidate;
                    return true;
                }
                Some(None) => {}
                None => return false,
            }
        }
    } else if body_offset == total_body_lines {
        for kept_leading in (0..=leading_lines).rev() {
            let leading_text = leading_parts[leading_lines - kept_leading..].concat();
            let Some(mut candidate) =
                snippet_source_candidate(value, &source_page, kept_leading, 0, &leading_text, "")
            else {
                return false;
            };
            if fits(&mut candidate) {
                *value = candidate;
                return true;
            }
        }
    }

    false
}

fn search_best_body_slice(
    value: &Value,
    source_page: &SnippetSourcePage,
    kept_leading: usize,
    body_lines: usize,
    leading_text: &str,
    body_parts: &[&str],
    fits: &impl Fn(&mut Value) -> bool,
) -> Option<Option<Value>> {
    let mut low = 1;
    let mut high = body_lines;
    let mut best = None;
    while low <= high {
        let kept_body = low + (high - low) / 2;
        let body_text = body_parts[..kept_body].concat();
        let mut candidate = snippet_source_candidate(
            value,
            source_page,
            kept_leading,
            kept_body,
            leading_text,
            &body_text,
        )?;
        if fits(&mut candidate) {
            best = Some(candidate);
            low = kept_body.saturating_add(1);
        } else {
            high = kept_body - 1;
        }
    }
    Some(best)
}

struct SnippetSourcePage {
    node_line: usize,
    body_offset: usize,
    total_body_lines: usize,
    original_leading: usize,
    omitted_leading: usize,
}

fn snippet_source_candidate(
    original: &Value,
    page: &SnippetSourcePage,
    leading_lines: usize,
    body_lines: usize,
    leading: &str,
    body: &str,
) -> Option<Value> {
    let next = page.body_offset.checked_add(body_lines)?;
    let more = next < page.total_body_lines;
    let start_line = if leading_lines > 0 {
        page.node_line.checked_sub(leading_lines)?
    } else {
        page.node_line.checked_add(page.body_offset)?
    };
    let end_line = if body_lines > 0 {
        page.node_line.checked_add(next.checked_sub(1)?)
    } else if leading_lines > 0 {
        page.node_line.checked_sub(1)
    } else {
        None
    };
    let hint = if more {
        Some("Repeat the same tool and selector with show_source=true, next_source_offset as source_offset, and this generation.".to_owned())
    } else {
        None
    };
    let dropped_leading = page.original_leading.checked_sub(leading_lines)?;
    let omitted_leading = page.omitted_leading.checked_add(dropped_leading)?;
    let start_line_value = (!leading.is_empty() || !body.is_empty()).then_some(start_line);
    let mut candidate: SourceCandidateDto = serde_json::from_value(original.clone()).ok()?;
    candidate.source = format!("{leading}{body}");
    candidate.source_preview.start_line = start_line_value;
    candidate.source_preview.end_line = end_line;
    candidate.source_preview.body_lines = body_lines;
    candidate.source_preview.leading_lines = leading_lines;
    candidate.source_preview.omitted_leading_lines = omitted_leading;
    candidate.source_preview.omitted_body_lines = page.total_body_lines.saturating_sub(next);
    candidate.source_preview.has_more = more;
    candidate.source_preview.truncated_line = false;
    candidate.source_preview.next_source_offset = more.then_some(next);
    candidate.source_preview.continuation_hint = hint;
    if let (Some(path), Some(start), Some(end)) = (
        candidate.node["path"].as_str(),
        start_line_value.and_then(|line| u64::try_from(line).ok()),
        end_line.and_then(|line| u64::try_from(line).ok()),
    ) {
        candidate.header = Some(format!(
            "{} {} in {path}:{start}-{end}",
            candidate.node["kind"].as_str().unwrap_or("symbol"),
            candidate.node["qualname"]
                .as_str()
                .or_else(|| candidate.node["name"].as_str())
                .unwrap_or("symbol")
        ));
    } else {
        candidate.header = None;
    }
    serde_json::to_value(candidate).ok()
}
