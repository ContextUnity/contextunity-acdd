use super::context::document_symbol_candidates;
use super::input::ResolutionInput;
use crate::docs::{markdown_slug, resolve_document_target};
use crate::languages::types::dotted_any;
use crate::models::json_usize;
use crate::models::tags::EdgeKind;
use crate::models::{Facts, Node};
use hashbrown::HashMap;

fn emit_doc_citations(
    all: &dyn crate::FactsLookup,
    path: &str,
    doc_id: &str,
    document_node: Option<&Node>,
    document_details: Option<&serde_json::Value>,
    graph: &mut crate::models::compact_graph::CompactGraph,
) {
    let Some(citations) = document_details
        .and_then(|details| details.get("citations"))
        .and_then(serde_json::Value::as_array)
    else {
        return;
    };
    for citation in citations {
        let Some(target) = citation["target"].as_str() else {
            continue;
        };
        let line = citation["line"]
            .as_u64()
            .map_or(document_node.map_or(1, |node| node.line), json_usize);
        let Some((target_path, anchor)) = resolve_document_target(path, target) else {
            continue;
        };
        let Some(target_facts) = all.get_facts(target_path.as_ref()) else {
            continue;
        };
        let matching_sections = target_facts
            .docs
            .iter()
            .filter(|section| anchor.is_empty() || markdown_slug(&section.section_title) == anchor)
            .collect::<Vec<_>>();
        if let [target_doc] = matching_sections.as_slice() {
            for (src, dst, kind) in [
                (doc_id, target_doc.doc_id.as_str(), EdgeKind::CitesDoc),
                (target_doc.doc_id.as_str(), doc_id, EdgeKind::CitedByDoc),
            ] {
                graph.push_edge(path, src, dst, kind, line, target);
            }
        }
    }
}

fn emit_doc_invariant_claims(
    path: &str,
    facts: &crate::models::Facts,
    document_details: Option<&serde_json::Value>,
    by_qual: &HashMap<&str, Vec<&Node>>,
    by_name: &HashMap<&str, Vec<&Node>>,
    by_suffix: &HashMap<&str, Vec<&Node>>,
    graph: &mut crate::models::compact_graph::CompactGraph,
) {
    let Some(claims) = document_details
        .and_then(|details| details.get("symbol_claims"))
        .and_then(serde_json::Value::as_array)
    else {
        return;
    };
    for claim in claims {
        let Some(name) = claim["name"].as_str() else {
            continue;
        };
        let explicit_path = claim["explicit_path"].as_bool().unwrap_or(false);
        let path_filter = explicit_path
            .then(|| claim["target_path"].as_str())
            .flatten();
        if explicit_path && path_filter.is_none()
            || path_filter.is_some_and(|path| path.split('/').any(|part| part == ".."))
        {
            continue;
        }
        let normalized = dotted_any(name).into_owned();
        let Some(candidates) = document_symbol_candidates(
            &normalized,
            name,
            path,
            path_filter,
            by_qual,
            by_name,
            by_suffix,
        ) else {
            continue;
        };
        let [target_node] = candidates.as_slice() else {
            continue;
        };
        let claim_line = claim["line"].as_u64().map_or(1, json_usize);
        for invariant in facts.nodes.iter().filter(|node| {
            node.kind == crate::models::tags::NodeKind::Invariant
                && claim_line >= node.line
                && claim_line <= node.end_line.max(node.line)
        }) {
            for (src, dst, kind) in [
                (&invariant.id, &target_node.id, EdgeKind::Governs),
                (&target_node.id, &invariant.id, EdgeKind::GovernedBy),
            ] {
                graph.push_edge(path, src.clone(), dst.clone(), kind, claim_line, name);
            }
        }
    }
}

pub(super) fn phase_documentation(
    input: &ResolutionInput<'_>,
    path: &str,
    facts: &Facts,
    graph: &mut crate::models::compact_graph::CompactGraph,
) {
    let all = input.all;
    let by_name = input.by_name;
    let by_qual = input.by_qual;
    let by_suffix = input.by_suffix;
    let doc_nodes_by_id: HashMap<&str, &Node> = facts
        .nodes
        .iter()
        .filter(|node| matches!(node.kind.as_str(), "document" | "invariant"))
        .map(|node| (node.id.as_str(), node))
        .collect();

    for doc in &facts.docs {
        let document_node = doc_nodes_by_id.get(doc.doc_id.as_str()).copied();
        let document_details = document_node.map(|node| &node.details);
        emit_doc_citations(
            all,
            path,
            doc.doc_id.as_str(),
            document_node,
            document_details,
            graph,
        );
        // Ingest stamps archived documents (configured file role); they make no live symbol claims.
        if document_details.is_some_and(|details| details["archived"] == true) {
            continue;
        }
        let references = collect_doc_symbol_references(doc, document_node, document_details);
        for (symbol, occurrence_line, explicit_path, target_path) in references {
            let normalized = dotted_any(&symbol).into_owned();
            let path_filter = explicit_path.then_some(target_path.as_deref()).flatten();
            if explicit_path && path_filter.is_none() {
                continue;
            }
            let Some(candidates) = document_symbol_candidates(
                &normalized,
                &symbol,
                path,
                path_filter,
                by_qual,
                by_name,
                by_suffix,
            ) else {
                continue;
            };
            if let [node] = candidates.as_slice() {
                for (src, dst, kind) in [
                    (doc.doc_id.as_str(), node.id.as_str(), EdgeKind::Documents),
                    (
                        node.id.as_str(),
                        doc.doc_id.as_str(),
                        EdgeKind::ReferencesDoc,
                    ),
                ] {
                    graph.push_edge(
                        path,
                        src.to_owned(),
                        dst.to_owned(),
                        kind,
                        occurrence_line,
                        symbol.clone(),
                    );
                }
            }
        }
        emit_doc_invariant_claims(
            path,
            facts,
            document_details,
            by_qual,
            by_name,
            by_suffix,
            graph,
        );
    }
}

fn collect_doc_symbol_references(
    doc: &crate::models::DocSection,
    document_node: Option<&Node>,
    document_details: Option<&serde_json::Value>,
) -> Vec<(String, usize, bool, Option<String>)> {
    let default_line = document_node.map_or(1, |node| node.line);
    if let Some(claims) = document_details
        .and_then(|details| details.get("symbol_claims"))
        .and_then(serde_json::Value::as_array)
        .filter(|claims| !claims.is_empty())
    {
        return claims
            .iter()
            .filter_map(|claim| {
                Some((
                    claim["name"].as_str()?.to_owned(),
                    claim["line"].as_u64().map_or(default_line, json_usize),
                    claim["explicit_path"].as_bool().unwrap_or(false),
                    claim["target_path"].as_str().map(str::to_owned),
                ))
            })
            .collect();
    }
    doc.referenced_symbols
        .iter()
        .map(|symbol| (symbol.clone(), default_line, false, None))
        .collect()
}
