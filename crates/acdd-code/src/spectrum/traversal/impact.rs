use super::{
    change_impact::changed_impact_with_path_options,
    types::{
        decode_edge_descriptor, edge_endpoints, normalize_scope, resolve_traversal_kinds,
        ImpactDirection, ReachedNodeDto, TraversalMode, TraversalOptions, ViaPredecessorDto,
        MAX_DEEP_TRAVERSAL_FRONTIER,
    },
};
use crate::models::{
    details::NodeDetailKey,
    stable_hash64,
    tags::{CoverageStatus, EdgeKind, NodeKind},
};
use crate::store::lattice::LatticeView;
use crate::store::paging;
use crate::store::reader;
use crate::store::reader::projection;
use crate::store::schema::not_archived_sql;
use acdd_core::response::{Detail, QueryOptions};
use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::path::Path;

// Stored decorates edges point from decorator to target; dependency walks reverse them.
pub(super) const FORWARD_DEPENDENCIES: &str =
    "'calls','possible_calls','inherits','implements','overrides','extends','includes','mutates','handles','references','calls_endpoint','defines_table','queries_table','mutates_table','references_table'";
pub(super) const REVERSE_DEPENDENCIES: &str = "'decorates'";
pub(super) const STRUCTURAL_DEPENDENCIES: &str = ",'imports','contains','documents'";

/// Counts immediate dependency links for a symbol ID in the given direction.
pub(crate) fn immediate_links(
    lattice: &dyn LatticeView,
    id: &str,
    inbound: bool,
    structural: bool,
) -> Result<usize> {
    let (forward, reverse) = if inbound {
        ("dst_hash", "src_hash")
    } else {
        ("src_hash", "dst_hash")
    };
    let extra = if structural {
        STRUCTURAL_DEPENDENCIES
    } else {
        ""
    };
    let hash_s = stable_hash64(id).to_string();
    let forward = lattice.query_count_str(
        &format!(
            "SELECT count(*) FROM edges WHERE {forward}=?1 AND kind IN({FORWARD_DEPENDENCIES}{extra})"
        ),
        &[&hash_s],
    )?;
    let reverse = lattice.query_count_str(
        &format!(
            "SELECT count(*) FROM edges WHERE {reverse}=?1 AND kind IN({REVERSE_DEPENDENCIES})"
        ),
        &[&hash_s],
    )?;
    Ok(forward.saturating_add(reverse))
}

fn admit_traversal(
    lattice: &dyn LatticeView,
    id: &str,
    depth: u32,
    direction: ImpactDirection,
) -> Result<usize> {
    if depth <= 1 {
        return Ok(0);
    }
    let immediate = immediate_links(lattice, id, direction.is_inbound(), true)?;
    if immediate > MAX_DEEP_TRAVERSAL_FRONTIER {
        bail!("selector {id} has {immediate} immediate graph links; depth {depth} would expand a broad graph before pagination. Retry with depth=1 and page the result, or select a narrower module or symbol. Reducing limit alone does not reduce traversal work");
    }
    Ok(immediate)
}

pub(super) fn custom_dependency_steps(
    direction: ImpactDirection,
    bounded: bool,
    forward: &str,
    reverse: &str,
) -> String {
    let (from, to) = edge_endpoints(direction);
    let depth = if bounded { ",w.depth+1" } else { "" };
    let guard = if bounded {
        "w.depth<CAST(?2 AS INTEGER) AND "
    } else {
        ""
    };
    if reverse.is_empty() {
        format!(
            "SELECT e.{to}{depth} FROM walk w JOIN edges e ON e.{from}=w.id WHERE {guard}e.kind IN({forward})"
        )
    } else {
        format!(
            "SELECT e.{to}{depth} FROM walk w JOIN edges e ON e.{from}=w.id WHERE {guard}e.kind IN({forward}) UNION SELECT e.{from}{depth} FROM walk w JOIN edges e ON e.{to}=w.id WHERE {guard}e.kind IN({reverse})"
        )
    }
}

#[derive(Serialize)]
struct TraversalResponseDto<'a> {
    selector: acdd_core::ports::code_client::common::CodeNodeRefView,
    direction: &'static str,
    depth: u32,
    mode: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    edge_types: Option<&'a [String]>,
    nodes: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    governing_invariants: Option<acdd_core::ports::code_client::common::GoverningInvariantsView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    affected_docs: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parse_errors: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parse_gaps: Option<u64>,
}

fn build_traversal_response(
    selector: acdd_core::ports::code_client::common::CodeNodeRefView,
    direction: ImpactDirection,
    depth: u32,
    mode: TraversalMode,
    edge_types: Option<&[String]>,
    nodes: Value,
) -> TraversalResponseDto<'_> {
    TraversalResponseDto {
        selector,
        direction: direction.as_str(),
        depth,
        mode: mode.as_str(),
        edge_types,
        nodes,
        governing_invariants: None,
        affected_docs: None,
        parse_errors: None,
        parse_gaps: None,
    }
}

fn path_diagnostic_counts(lattice: &dyn LatticeView, paths: &[&str]) -> Result<(u64, u64)> {
    let unique: std::collections::BTreeSet<&str> =
        paths.iter().copied().filter(|p| !p.is_empty()).collect();
    if unique.is_empty() {
        return Ok((0, 0));
    }
    let paths_json = serde_json::to_string(&unique)?;
    let best_effort_json =
        crate::languages::profile::language_profile::GrammarFidelity::best_effort_json()?;
    let errors = lattice.query_count_str(
        "SELECT count(*) FROM errors e LEFT JOIN files f ON f.path=e.path WHERE e.path IN (SELECT value FROM json_each(?1)) AND COALESCE(f.language,'') NOT IN (SELECT value FROM json_each(?2))",
        &[&paths_json, &best_effort_json],
    )?;
    let gaps = lattice.query_count_str(
        "SELECT count(*) FROM errors e JOIN files f ON f.path=e.path WHERE e.path IN (SELECT value FROM json_each(?1)) AND f.language IN (SELECT value FROM json_each(?2))",
        &[&paths_json, &best_effort_json],
    )?;
    Ok((u64::try_from(errors)?, u64::try_from(gaps)?))
}

/// Traverse direct indexed relationships with path scoping and bounded paging.
pub fn traverse_with_path_options(
    lattice: &dyn LatticeView,
    selector: &str,
    path: Option<&str>,
    request: &TraversalOptions<'_>,
) -> Result<Value> {
    Ok(serde_json::to_value(traverse_with_path_options_dto(
        lattice, selector, path, request,
    )?)?)
}

fn traverse_depth_one_page(
    lattice: &dyn LatticeView,
    id: &str,
    id_hash: i64,
    steps: &str,
    kinds: (&str, &str),
    request: &TraversalOptions<'_>,
) -> Result<(Vec<Value>, usize)> {
    let (forward, reverse) = kinds;
    let direction = request.direction;
    let options = request.page;
    let columns = projection::nodes("n", options.detail);
    let base = format!(
        "WITH RECURSIVE walk(id,depth) AS (SELECT CAST(?1 AS INTEGER),0 UNION {steps}), reached(id,distance) AS (SELECT id,min(depth) FROM walk GROUP BY id) SELECT {columns},r.distance FROM reached r JOIN nodes n ON n.node_hash=r.id ORDER BY r.distance,n.id"
    );
    let id_hash_s = id_hash.to_string();
    let count = lattice.query_rows_str(
        &format!("SELECT count(*) total FROM ({base})"),
        &[&id_hash_s, "1"],
        1,
    )?;
    let total = usize::try_from(
        count[0]["total"]
            .as_u64()
            .context("traversal total is missing")?,
    )?;
    let limit = i64::try_from(options.limit)?;
    let offset = i64::try_from(options.offset)?;
    let (from, to) = edge_endpoints(direction);
    let reverse_edge = if reverse.is_empty() {
        String::new()
    } else {
        format!(
            " OR (e.{to}=CAST(?1 AS INTEGER) AND e.{from}=n.node_hash AND e.kind IN({reverse}))"
        )
    };
    let evidence = if options.detail == Detail::Full {
        ", 'evidence',(SELECT evidence FROM coverage_evidence WHERE evidence_id=e.evidence_id)"
    } else {
        ""
    };
    let edge_json = format!(
        "CASE WHEN r.distance=1 THEN (SELECT json_object('src_public_id',(SELECT id FROM nodes WHERE node_hash=e.src_hash),'dst_public_id',(SELECT id FROM nodes WHERE node_hash=e.dst_hash),'src_name',(SELECT name FROM nodes WHERE node_hash=e.src_hash),'dst_name',(SELECT name FROM nodes WHERE node_hash=e.dst_hash),'kind',e.kind,'path',(SELECT path FROM path_dictionary WHERE path_id=e.path_id),'line',e.line,'confidence',(SELECT evidence FROM coverage_evidence WHERE evidence_id=e.confidence_id),'occurrence_count',e.occurrence_count,'direction',CASE WHEN e.src_hash=CAST(?1 AS INTEGER) THEN 'outbound' ELSE 'inbound' END{evidence}) FROM edges e WHERE ((e.{from}=CAST(?1 AS INTEGER) AND e.{to}=n.node_hash AND e.kind IN({forward})){reverse_edge}) ORDER BY e.kind,e.src_hash,e.dst_hash,e.path_id,e.line,e.evidence_id LIMIT 1) END AS __edge"
    );
    let page_sql = format!(
        "WITH RECURSIVE walk(id,depth) AS (SELECT CAST(?1 AS INTEGER),0 UNION {steps}), reached(id,distance) AS (SELECT id,min(depth) FROM walk GROUP BY id) SELECT {columns},r.distance,{edge_json} FROM reached r JOIN nodes n ON n.node_hash=r.id ORDER BY r.distance,n.id LIMIT CAST(?3 AS INTEGER) OFFSET CAST(?4 AS INTEGER)"
    );
    let limit_s = limit.to_string();
    let offset_s = offset.to_string();
    let raw_items = lattice.query_rows_str(
        &page_sql,
        &[&id_hash_s, "1", &limit_s, &offset_s],
        options.limit,
    )?;
    let mut items = Vec::with_capacity(raw_items.len());
    for raw in raw_items {
        let mut row: ReachedNodeDto = serde_json::from_value(raw)?;
        let edge = decode_edge_descriptor(row.__edge.take().unwrap_or(Value::Null))?;
        row.is_seed = Some(row.fields.get("id").and_then(Value::as_str) == Some(id));
        if !edge.is_null() {
            row.edge = Some(edge);
        }
        items.push(serde_json::to_value(row)?);
    }
    Ok((items, total))
}

fn traverse_with_path_options_dto<'a>(
    lattice: &dyn LatticeView,
    selector: &str,
    path: Option<&str>,
    request: &'a TraversalOptions<'a>,
) -> Result<TraversalResponseDto<'a>> {
    let depth = request.depth;
    let direction = request.direction;
    let mode = request.mode;
    let edge_types = request.edge_types;
    let options = request.page;
    if depth > 16 {
        bail!("depth must be <=16");
    }
    let generation = lattice.generation(options)?;
    let node = lattice.select_detail_with_path(selector, path, options.detail)?;
    let id = node.id.as_str();
    let id_hash = stable_hash64(id);
    let immediate = admit_traversal(lattice, id, depth, direction)?;
    let (forward, reverse) = resolve_traversal_kinds(mode, edge_types, true);

    if depth == 0 || (depth > 1 && immediate == 0) {
        let items = if options.offset == 0 {
            let mut seed: ReachedNodeDto = serde_json::from_value(serde_json::to_value(&node)?)?;
            seed.distance = Some(0);
            seed.is_seed = Some(true);
            vec![serde_json::to_value(seed)?]
        } else {
            Vec::new()
        };
        return Ok(build_traversal_response(
            node,
            direction,
            depth,
            mode,
            edge_types,
            paging::value(items, 1, options, &generation),
        ));
    }
    let steps = custom_dependency_steps(direction, true, &forward, &reverse);
    if depth == 1 {
        let (items, total) =
            traverse_depth_one_page(lattice, id, id_hash, &steps, (&forward, &reverse), request)?;
        return Ok(build_traversal_response(
            node,
            direction,
            depth,
            mode,
            edge_types,
            paging::value(items, total, options, &generation),
        ));
    }
    // Reuse the bounded reachability result for the exact count, page, and path evidence.
    let columns = projection::nodes("n", options.detail);
    let (forward_from, forward_to, reverse_from, reverse_to) =
        super::predecessor_endpoints(direction);
    let reverse_union = super::reverse_predecessor_union(
        &reverse,
        reverse_from,
        reverse_to,
        "p.distance",
        "p.__hash",
    );
    let sql = if immediate <= 3 && options.offset == 0 {
        format!(
            "WITH RECURSIVE walk(id,depth) AS (SELECT CAST(?1 AS INTEGER),0 UNION {steps}), \
        reached(id,distance) AS (SELECT id,min(depth) FROM walk GROUP BY id), \
        page AS (SELECT {columns},n.node_hash __hash,r.distance,count(*) OVER() __total FROM reached r JOIN nodes n ON n.node_hash=r.id ORDER BY r.distance,n.id LIMIT CAST(?3 AS INTEGER) OFFSET CAST(?4 AS INTEGER)) \
        SELECT p.*,CASE WHEN p.distance=0 THEN NULL ELSE (SELECT json_array(predecessor,predecessor_name,edge_kind) FROM ( \
            SELECT predecessor.id AS predecessor,predecessor.name AS predecessor_name,e.kind AS edge_kind FROM edges e JOIN reached prior ON prior.id=e.{forward_to} AND prior.distance=p.distance-1 JOIN nodes predecessor ON predecessor.node_hash=e.{forward_to} WHERE e.{forward_from}=p.__hash AND e.kind IN({forward}) \
            {reverse_union} \
        ) ORDER BY predecessor,edge_kind LIMIT 1) END __reason FROM page p"
        )
    } else {
        format!(
            "WITH RECURSIVE walk(id,depth) AS (SELECT CAST(?1 AS INTEGER),0 UNION {steps}), \
        reached(id,distance) AS MATERIALIZED (SELECT id,min(depth) FROM walk GROUP BY id), \
        page AS (SELECT {columns},n.node_hash __hash,r.distance FROM reached r JOIN nodes n ON n.node_hash=r.id ORDER BY r.distance,n.id LIMIT CAST(?3 AS INTEGER) OFFSET CAST(?4 AS INTEGER)) \
        SELECT totals.__total,p.*,CASE WHEN p.distance=0 THEN NULL ELSE (SELECT json_array(predecessor,predecessor_name,edge_kind) FROM ( \
            SELECT predecessor.id AS predecessor,predecessor.name AS predecessor_name,e.kind AS edge_kind FROM edges e JOIN reached prior ON prior.id=e.{forward_to} AND prior.distance=p.distance-1 JOIN nodes predecessor ON predecessor.node_hash=e.{forward_to} WHERE e.{forward_from}=p.__hash AND e.kind IN({forward}) \
            {reverse_union} \
        ) ORDER BY predecessor,edge_kind LIMIT 1) END __reason \
        FROM (SELECT count(*) __total FROM reached r JOIN nodes n ON n.node_hash=r.id) totals \
        LEFT JOIN page p ON 1 ORDER BY p.distance,p.id"
        )
    };
    let id_hash_s = id_hash.to_string();
    let depth_s = depth.to_string();
    let limit_s = options.limit.to_string();
    let offset_s = options.offset.to_string();
    let raw_items = lattice.query_rows_str(
        &sql,
        &[&id_hash_s, &depth_s, &limit_s, &offset_s],
        options.limit,
    )?;
    let total = raw_items
        .first()
        .and_then(|row| row["__total"].as_u64())
        .context("traversal total is missing")?;
    let total = usize::try_from(total)?;
    let mut items = Vec::with_capacity(raw_items.len());
    for raw in raw_items {
        if raw["id"].is_null() {
            continue;
        }
        let mut row: ReachedNodeDto = serde_json::from_value(raw)?;
        let reason = row.__reason.take();
        if row.fields.get("id").and_then(Value::as_str) == Some(id) {
            row.is_seed = Some(true);
        } else {
            row.is_seed = Some(false);
            let reason = reason.context("reached node has no predecessor")?;
            row.via = Some(ViaPredecessorDto::decode(&reason)?);
        }
        items.push(serde_json::to_value(row)?);
    }
    Ok(build_traversal_response(
        node,
        direction,
        depth,
        mode,
        edge_types,
        paging::value(items, total, options, &generation),
    ))
}

/// Impact either one exact selector or the selected Git change view.
pub fn impact_with_path_options(
    lattice: &dyn LatticeView,
    root: &Path,
    selector: Option<&str>,
    changes: Option<&str>,
    path: Option<&str>,
    request: &TraversalOptions<'_>,
) -> Result<acdd_core::ports::code_client::ImpactResultView> {
    let empty_selector = selector.is_some_and(|value| value.trim().is_empty());
    match (
        selector.filter(|value| !value.trim().is_empty()),
        changes.filter(|value| !value.trim().is_empty()),
    ) {
        (Some(selector), None) => {
            let mut result = traverse_with_path_options_dto(lattice, selector, path, request)?;
            let selected_id = if result.selector.id.is_empty() {
                selector.to_owned()
            } else {
                result.selector.id.clone()
            };
            let selected_path = if result.selector.path.is_empty() {
                selector.to_owned()
            } else {
                result.selector.path.clone()
            };
            result.governing_invariants = Some(crate::store::lattice::governing_invariants_on(
                lattice,
                crate::store::lattice::GoverningInvariantTarget::NodeId(&selected_id),
                Some(5),
                false,
            )?);
            let path_is_indexed = lattice.path_is_indexed(&selected_path)?;
            let refs_doc = EdgeKind::ReferencesDoc.as_str();
            let na_d = not_archived_sql("d.path");
            result.affected_docs = Some(if path_is_indexed {
                lattice.query_page_str(
                    &format!(
                        "SELECT d.doc_id,d.path,d.section_title,d.doc_type,e.line FROM edges e JOIN nodes symbol ON symbol.node_hash=e.src_hash JOIN path_dictionary sp ON sp.path_id=symbol.path_id JOIN nodes dn ON dn.node_hash=e.dst_hash JOIN doc_sections d ON d.doc_id=dn.id WHERE e.kind='{refs_doc}' AND sp.path=?1 AND {na_d} UNION SELECT d.doc_id,d.path,d.section_title,d.doc_type,CAST(json_extract(c.value,'$.line') AS INTEGER) FROM nodes dn JOIN doc_sections d ON d.doc_id=dn.id JOIN json_each(dn.details,'$.symbol_claims') c WHERE json_extract(c.value,'$.target_path')=?1 AND {na_d} ORDER BY 2,1,5"
                    ),
                    &[&selected_path],
                    request.page,
                )?
            } else {
                let hash_s = stable_hash64(&selected_id).to_string();
                lattice.query_page_str(
                    &format!(
                        "SELECT DISTINCT d.doc_id,d.path,d.section_title,d.doc_type,e.line FROM edges e JOIN nodes dn ON dn.node_hash=e.dst_hash JOIN doc_sections d ON d.doc_id=dn.id WHERE e.kind='{refs_doc}' AND e.src_hash=CAST(?1 AS INTEGER) AND {na_d} ORDER BY d.path,d.doc_id,e.line"
                    ),
                    &[&hash_s],
                    request.page,
                )?
            });
            let mut diag_paths: Vec<&str> = vec![selected_path.as_str()];
            if let Some(items) = result.nodes.get("items").and_then(Value::as_array) {
                diag_paths.extend(
                    items
                        .iter()
                        .filter_map(|i| i.get("path").and_then(Value::as_str)),
                );
            }
            let (errs, gaps) = path_diagnostic_counts(lattice, &diag_paths)?;
            result.parse_errors = Some(errs);
            result.parse_gaps = Some(gaps);
            Ok(acdd_core::ports::code_client::ImpactResultView::Symbol(
                serde_json::from_value(serde_json::to_value(result)?)?,
            ))
        }
        (None, Some(mode)) => {
            let mut view = changed_impact_with_path_options(lattice, root, mode, path, request)?;
            let diag_paths: Vec<&str> = view
                .changes
                .files
                .iter()
                .map(|f| f.path.as_str())
                .chain(view.nodes.items.iter().map(|n| n.path.as_str()))
                .collect();
            let (errs, gaps) = path_diagnostic_counts(lattice, &diag_paths)?;
            view.parse_errors = Some(errs);
            view.parse_gaps = Some(gaps);
            Ok(acdd_core::ports::code_client::ImpactResultView::GitChanges(
                view,
            ))
        }
        (Some(_), Some(_)) => bail!("provide exactly one of selector or changes"),
        (None, None) if empty_selector => {
            let raw = traverse_with_path_options(
                lattice,
                selector.context("empty selector was unexpectedly absent")?,
                path,
                request,
            )?;
            Ok(acdd_core::ports::code_client::ImpactResultView::Symbol(
                serde_json::from_value(raw)?,
            ))
        }
        (None, None) => bail!("provide exactly one of selector or changes"),
    }
}

fn removal_assessment(
    dependencies: usize,
    exact_dependencies: bool,
    target_unresolved: usize,
    target_errors: usize,
) -> Value {
    let mut reasons = Vec::new();
    if dependencies > 0 {
        reasons.push(if exact_dependencies {
            json!({"kind":"incoming_dependencies","scope":"selection","count":dependencies})
        } else {
            json!({"kind":"incoming_dependencies","scope":"selection","at_least":dependencies})
        });
    }
    if target_unresolved > 0 {
        reasons.push(
            json!({"kind":"unresolved_references","scope":"target","count":target_unresolved}),
        );
    }
    if target_errors > 0 {
        reasons.push(json!({"kind":"parse_errors","scope":"target","count":target_errors}));
    }
    json!({"verdict":if reasons.is_empty() {"no_indexed_blockers"} else {"blocked"},"blocking_reasons":reasons})
}

fn removal_diagnostics(
    lattice: &dyn LatticeView,
    selected_ids: &[String],
) -> Result<(usize, usize, usize)> {
    let ids = serde_json::to_string(selected_ids)?;
    let best_effort_json =
        crate::languages::profile::language_profile::GrammarFidelity::best_effort_json()?;
    let target_unresolved = lattice.query_count_str(
        &format!(
            "SELECT count(*) FROM resolution_coverage c JOIN coverage_expressions x ON x.expression_id=c.expression_id JOIN path_dictionary p ON p.path_id=c.path_id WHERE c.status IN('{unresolved}','{ambiguous}') AND (x.expression IN (SELECT n.name FROM nodes n WHERE n.id IN (SELECT value FROM json_each(?1))) OR x.expression IN (SELECT n.qualname FROM nodes n WHERE n.id IN (SELECT value FROM json_each(?1))) OR p.path IN (SELECT np.path FROM nodes n JOIN path_dictionary np ON np.path_id=n.path_id WHERE n.kind='{module}' AND n.id IN (SELECT value FROM json_each(?1))) OR (EXISTS(SELECT 1 FROM nodes n WHERE n.kind='{module}' AND n.id IN (SELECT value FROM json_each(?1))) AND p.path IN (SELECT ep.path FROM edges e JOIN path_dictionary ep ON ep.path_id=e.path_id JOIN nodes m ON m.node_hash=e.dst_hash JOIN path_dictionary mp ON mp.path_id=m.path_id WHERE e.kind='{imports}' AND mp.path IN (SELECT np.path FROM nodes n JOIN path_dictionary np ON np.path_id=n.path_id WHERE n.kind='{module}' AND n.id IN (SELECT value FROM json_each(?1))))))",
            unresolved = CoverageStatus::Unresolved.as_str(),
            ambiguous = CoverageStatus::Ambiguous.as_str(),
            module = NodeKind::Module.as_str(),
            imports = EdgeKind::Imports.as_str(),
        ),
        &[&ids],
    )?;
    let target_errors = lattice.query_count_str(
        "SELECT count(*) FROM errors e LEFT JOIN files f ON f.path=e.path WHERE e.path IN (SELECT p.path FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.id IN (SELECT value FROM json_each(?1))) AND COALESCE(f.language,'') NOT IN (SELECT value FROM json_each(?2))",
        &[&ids, &best_effort_json],
    )?;
    let target_parse_gaps = lattice.query_count_str(
        "SELECT count(*) FROM errors e JOIN files f ON f.path=e.path WHERE e.path IN (SELECT p.path FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.id IN (SELECT value FROM json_each(?1))) AND f.language IN (SELECT value FROM json_each(?2))",
        &[&ids, &best_effort_json],
    )?;
    Ok((target_unresolved, target_errors, target_parse_gaps))
}

/// Returns removal proof or blocked dependents for a symbol selector.
pub fn removal_paged_with_path(
    lattice: &dyn LatticeView,
    selector: &str,
    path: Option<&str>,
    options: &QueryOptions,
) -> Result<Value> {
    let normalized_path = reader::strip_selector_uri_prefix(selector.trim());
    if normalized_path.ends_with(".md") {
        return Err(reader::SelectorError::DocLink {
            target: normalized_path.to_owned(),
        }
        .into());
    }
    let generation = lattice.generation(options)?;
    let selected_node = lattice.select_detail_with_path(selector, path, Detail::Compact)?;
    let file_count = lattice.query_count_str(
        "SELECT count(*) FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE p.path=?1",
        &[normalized_path],
    )?;
    let (selection, selected_id) = if file_count > 0 {
        (
            "SELECT n.node_hash FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE p.path=?1",
            normalized_path.to_owned(),
        )
    } else {
        (
            "SELECT node_hash FROM nodes WHERE id=?1",
            selected_node.id.clone(),
        )
    };
    if file_count > 10000 {
        bail!("removal scope exceeds 10000 nodes");
    }
    let selected = format!("selected(hash) AS ({selection})");
    let dependency_rows = format!(
        "SELECT e.src_hash,e.dst_hash,e.kind FROM edges e WHERE e.dst_hash IN(SELECT hash FROM selected) AND e.src_hash NOT IN(SELECT hash FROM selected) AND e.kind NOT IN('{contains}','{refs_doc}',{REVERSE_DEPENDENCIES}) UNION SELECT e.src_hash,e.dst_hash,e.kind FROM edges e WHERE e.src_hash IN(SELECT hash FROM selected) AND e.dst_hash NOT IN(SELECT hash FROM selected) AND e.kind IN({REVERSE_DEPENDENCIES})",
        contains = EdgeKind::Contains.as_str(),
        refs_doc = EdgeKind::ReferencesDoc.as_str(),
    );
    let dependency_cte =
        format!("WITH {selected}, dependencies AS MATERIALIZED ({dependency_rows})");
    let selection_sql = if file_count > 0 {
        "SELECT n.id FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE p.path=?1 ORDER BY n.id"
    } else {
        "SELECT id FROM nodes WHERE id=?1 ORDER BY id"
    };
    let diagnostic_selected = lattice.query_rows_str(selection_sql, &[&selected_id], 10001)?;
    let selected_ids: Vec<String> = diagnostic_selected
        .iter()
        .filter_map(|node| node["id"].as_str().map(str::to_owned))
        .collect();
    let (target_unresolved, target_errors, target_parse_gaps) =
        removal_diagnostics(lattice, &selected_ids)?;
    let selected_total = selected_ids.len();
    let selected_items = selected_ids
        .iter()
        .skip(options.offset)
        .take(options.limit)
        .map(|id| json!({"id":id}))
        .collect();
    let selected_page = paging::value(selected_items, selected_total, options, &generation);
    let callers = lattice.query_page_str(
        &format!(
            "{dependency_cte} SELECT {} FROM dependencies d JOIN edges e ON e.src_hash=d.src_hash AND e.dst_hash=d.dst_hash AND e.kind=d.kind ORDER BY e.path_id,e.line,e.src_hash,e.dst_hash,e.kind",
            projection::edges("e", options.detail)
        ),
        &[&selected_id],
        options,
    )?;
    let dependency_count = callers["total"]
        .as_u64()
        .map(usize::try_from)
        .transpose()?
        .ok_or_else(|| anyhow::anyhow!("removal dependency total is missing"))?;
    let safe_to_remove = dependency_count == 0 && target_unresolved == 0 && target_errors == 0;
    let assessment = removal_assessment(dependency_count, true, target_unresolved, target_errors);
    Ok(json!({
        "assessment": assessment,
        "selector": selector,
        "selected_ids": selected_page,
        "incoming_dependencies": callers,
        "safe_to_remove": safe_to_remove,
        "unresolved_references": target_unresolved,
        "parse_errors": target_errors,
        "parse_gaps": target_parse_gaps,
        "proof_scope": "indexed static references only; dynamic entrypoints and external callers require separate authority",
        "generation": generation
    }))
}

pub(super) fn untested_paged(
    lattice: &dyn LatticeView,
    selector: Option<&str>,
    path: Option<&str>,
    options: &QueryOptions,
) -> Result<Value> {
    let scope = normalize_scope(selector, path, "untested selector")?;
    let (lower, upper) = reader::path_bounds(&scope);
    let nodes = lattice.query_page_str(
        &format!(
            "SELECT {},json_extract(n.details,'$.{sig}') AS signature FROM nodes n JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.kind IN('{function}','{method}') AND n.is_test=0 AND (?1='' OR p.path=?1 OR (p.path>=?2 AND p.path<?3)) AND NOT EXISTS (SELECT 1 FROM edges e JOIN nodes caller ON caller.node_hash=e.src_hash WHERE e.dst_hash=n.node_hash AND e.kind='{calls}' AND caller.is_test=1) ORDER BY p.path,n.line,n.id",
            projection::nodes_with_path("n", options.detail, "p.path"),
            sig = NodeDetailKey::SIGNATURE,
            function = NodeKind::Function.as_str(),
            method = NodeKind::Method.as_str(),
            calls = EdgeKind::Calls.as_str(),
        ),
        &[&scope, &lower, &upper],
        options,
    )?;
    Ok(
        json!({"nodes":nodes,"meaning":"no direct indexed test caller; not a runtime coverage proof"}),
    )
}

pub(super) fn implementations_paged(
    lattice: &dyn LatticeView,
    selector: &str,
    path: Option<&str>,
    options: &QueryOptions,
) -> Result<Value> {
    let selected = lattice.select_detail_with_path(selector, path, options.detail)?;
    let id = selected.id.as_str();
    let kind = selected.kind.as_str();
    let is_type = kind == "record"
        || matches!(
            NodeKind::parse(kind),
            Some(
                NodeKind::Class
                    | NodeKind::Struct
                    | NodeKind::Trait
                    | NodeKind::Interface
                    | NodeKind::Enum
                    | NodeKind::Type
            )
        );
    anyhow::ensure!(is_type, "implementations selector must identify a type");
    let sql = format!(
        "WITH RECURSIVE descendants(hash) AS (SELECT node_hash FROM nodes WHERE id=?1 UNION SELECT e.src_hash FROM descendants d JOIN edges e ON e.dst_hash=d.hash JOIN nodes child ON child.node_hash=e.src_hash WHERE e.kind IN('{inherits}','{implements}','{extends}') AND child.kind IN('{class}','{struct_k}','{trait_k}','{interface}','{enum_k}','record','{type_k}')) SELECT {} FROM descendants d JOIN nodes n ON n.node_hash=d.hash JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.id<>?1 ORDER BY p.path,n.line,n.id",
        projection::nodes_with_path("n", options.detail, "p.path"),
        inherits = EdgeKind::Inherits.as_str(),
        implements = EdgeKind::Implements.as_str(),
        extends = EdgeKind::Extends.as_str(),
        class = NodeKind::Class.as_str(),
        struct_k = NodeKind::Struct.as_str(),
        trait_k = NodeKind::Trait.as_str(),
        interface = NodeKind::Interface.as_str(),
        enum_k = NodeKind::Enum.as_str(),
        type_k = NodeKind::Type.as_str(),
    );
    Ok(json!({"selector":id,"nodes":lattice.query_page_str(&sql, &[id], options)?}))
}
