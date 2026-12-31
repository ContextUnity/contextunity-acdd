mod snapshot;

use super::types::{
    decode_edge_descriptor, edge_endpoints, predecessor_endpoints, resolve_traversal_kinds,
    reverse_predecessor_union, ImpactDirection, TraversalMode, TraversalOptions, ViaPredecessorDto,
    MAX_DEEP_TRAVERSAL_FRONTIER,
};
use crate::models::{
    details::NodeDetailKey,
    stable_hash64,
    tags::{EdgeKind, NodeKind},
};
use crate::store::lattice::LatticeView;
use crate::store::reader::projection;
use crate::store::{
    commitments::MetadataKey, paging, reader::selectors::strip_selector_uri_prefix,
    schema::not_archived_sql as not_archived,
};
use acdd_core::{
    path_policy::WorkspacePathPolicy,
    ports::code_client::{
        analyze::DiffImpactAnalyzeView,
        common::{
            ChangedFileView, ChangedSymbolView, CodeImpactDirection, CodePageView, DiffChangesView,
            DiffReachingTestConnectionView, DiffReachingTestView, DirectedEdgeView,
            GovernedAffectedDocView, ImpactChangesView, LineRangeView, ReachedNodeView,
            UnmappedChangeView, VerifiedCallPathNodeView, ViaPredecessorView,
        },
        nav::{GitChangesImpactView, GitChangesSelectorView},
    },
    response::{Detail, QueryOptions},
};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use snapshot::{collect_change_snapshot, ChangeSnapshot, ChangedRange};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::Path,
};

const MAX_CHANGE_SEEDS: usize = 64;
const MAX_CHANGE_RESULT_NODES: usize = 10_000;

fn excluded_ids_csv(ids: &[i64]) -> Option<String> {
    (!ids.is_empty()).then(|| ids.iter().map(i64::to_string).collect::<Vec<_>>().join(","))
}

fn change_ranges_json(ranges: &[ChangedRange]) -> Result<String> {
    Ok(serde_json::to_string(
        &ranges
            .iter()
            .map(|range| json!({"path":range.path,"start":range.start,"end":range.end}))
            .collect::<Vec<_>>(),
    )?)
}

fn changed_range_from_sql() -> String {
    format!(
        "json_each(?1) r JOIN path_dictionary p ON p.path=json_extract(r.value,'$.path') JOIN nodes n ON n.path_id=p.path_id AND n.kind NOT IN('{module}','file') AND n.line<=CAST(json_extract(r.value,'$.end') AS INTEGER) AND n.end_line>=CAST(json_extract(r.value,'$.start') AS INTEGER)",
        module = NodeKind::Module.as_str(),
    )
}

struct ChangedSeed {
    id: String,
    hash: i64,
    is_test: bool,
    record: ChangedSymbolView,
}

fn changed_symbol_from_row(row: &Value) -> Result<ChangedSymbolView> {
    Ok(ChangedSymbolView {
        id: row["id"]
            .as_str()
            .context("changed symbol has no public id")?
            .to_owned(),
        kind: row["kind"].as_str().unwrap_or_default().to_owned(),
        name: row["name"].as_str().unwrap_or_default().to_owned(),
        qualname: row["qualname"].as_str().unwrap_or_default().to_owned(),
        path: row["path"].as_str().unwrap_or_default().to_owned(),
        line: row["line"].as_i64().unwrap_or(0),
        end_line: row["end_line"].as_i64(),
        language: row["language"].as_str().map(str::to_owned),
        signature_touched: row["signature_touched"].as_i64() == Some(1),
    })
}

fn changed_symbols_page(
    lattice: &dyn LatticeView,
    ranges: &[ChangedRange],
    options: &QueryOptions,
    generation: &str,
) -> Result<(CodePageView<ChangedSymbolView>, Vec<ChangedSeed>)> {
    let ranges_json = change_ranges_json(ranges)?;
    let from = changed_range_from_sql();
    let total = lattice.query_count_str(
        &format!("SELECT count(DISTINCT n.node_hash) FROM {from}"),
        &[&ranges_json],
    )?;
    let limit = options.limit.to_string();
    let offset = options.offset.to_string();
    let columns = projection::nodes_with_path("n", Detail::Compact, "p.path");
    let sig_expr = "MAX(CASE WHEN n.line>=CAST(json_extract(r.value,'$.start') AS INTEGER) AND n.line<=CAST(json_extract(r.value,'$.end') AS INTEGER) THEN 1 ELSE 0 END) AS signature_touched";
    let page_rows = lattice.query_rows_str(
        &format!(
            "SELECT {columns},{sig_expr} FROM {from} GROUP BY n.node_hash ORDER BY p.path,n.line,n.id LIMIT CAST(?2 AS INTEGER) OFFSET CAST(?3 AS INTEGER)"
        ),
        &[&ranges_json, &limit, &offset],
        options.limit,
    )?;
    let page = page_rows
        .iter()
        .map(changed_symbol_from_row)
        .collect::<Result<Vec<_>>>()?;
    let seed_limit = MAX_CHANGE_SEEDS.saturating_add(1).to_string();
    let seed_rows = lattice.query_rows_str(
        &format!(
            "SELECT n.id,n.kind,n.name,n.qualname,p.path,n.line,n.end_line,n.is_test,{sig_expr} \
             FROM {from} GROUP BY n.node_hash ORDER BY p.path,n.line,n.id LIMIT CAST(?2 AS INTEGER)"
        ),
        &[&ranges_json, &seed_limit],
        MAX_CHANGE_SEEDS.saturating_add(1),
    )?;
    let mut seeds = Vec::with_capacity(seed_rows.len());
    for seed in &seed_rows {
        let is_test = seed["is_test"].as_i64() == Some(1);
        let record = changed_symbol_from_row(seed)?;
        seeds.push(ChangedSeed {
            hash: stable_hash64(&record.id),
            id: record.id.clone(),
            is_test,
            record,
        });
    }
    Ok((paging::page_view(page, total, options, generation), seeds))
}

fn changed_first_frontier(
    lattice: &dyn LatticeView,
    seed_hashes: &[i64],
    direction: ImpactDirection,
    forward: &str,
    reverse: &str,
) -> Result<usize> {
    let seed_json = serde_json::to_string(seed_hashes)?;
    let (from, to) = edge_endpoints(direction);
    let reverse_edges = if reverse.is_empty() {
        String::new()
    } else {
        format!(
            " UNION ALL SELECT 1 FROM edges e JOIN json_each(?1) s ON e.{to}=CAST(s.value AS INTEGER) WHERE e.kind IN({reverse})"
        )
    };
    lattice.query_count_str(
        &format!(
            "SELECT count(*) FROM (SELECT 1 FROM edges e JOIN json_each(?1) s ON e.{from}=CAST(s.value AS INTEGER) WHERE e.kind IN({forward}){reverse_edges})"
        ),
        &[&seed_json],
    )
}

fn changed_reachability_cte(steps: &str) -> String {
    format!(
        "WITH RECURSIVE walk(id,depth,visited) AS (SELECT CAST(value AS INTEGER),0,printf(',%lld,',CAST(value AS INTEGER)) FROM json_each(?1) UNION {steps} LIMIT {}), reached(id,distance) AS MATERIALIZED (SELECT id,min(depth) FROM walk GROUP BY id)",
        MAX_CHANGE_RESULT_NODES.saturating_add(1)
    )
}

fn changed_dependency_steps(
    direction: ImpactDirection,
    forward: &str,
    reverse: &str,
    excluded_csv: Option<&str>,
) -> String {
    let (from, to) = edge_endpoints(direction);
    let (fwd_ex, rev_ex) = match excluded_csv {
        Some(ex) => (
            format!(
                " AND e.path_id NOT IN({ex}) AND (SELECT path_id FROM nodes WHERE node_hash=e.{to}) NOT IN({ex})"
            ),
            format!(
                " AND e.path_id NOT IN({ex}) AND (SELECT path_id FROM nodes WHERE node_hash=e.{from}) NOT IN({ex})"
            ),
        ),
        None => (String::new(), String::new()),
    };
    let forward_step = format!(
        "SELECT e.{to},w.depth+1,w.visited||printf('%lld,',e.{to}) FROM walk w JOIN edges e ON e.{from}=w.id WHERE w.depth<CAST(?2 AS INTEGER) AND e.kind IN({forward}) AND instr(w.visited,printf(',%lld,',e.{to}))=0{fwd_ex}"
    );
    if reverse.is_empty() {
        forward_step
    } else {
        format!(
            "{forward_step} UNION SELECT e.{from},w.depth+1,w.visited||printf('%lld,',e.{from}) FROM walk w JOIN edges e ON e.{to}=w.id WHERE w.depth<CAST(?2 AS INTEGER) AND e.kind IN({reverse}) AND instr(w.visited,printf(',%lld,',e.{from}))=0{rev_ex}"
        )
    }
}

fn decode_reached_node(raw: &Value, seed_ids: &[String]) -> Result<ReachedNodeView> {
    let id = raw["id"]
        .as_str()
        .context("change impact node has no id")?
        .to_owned();
    let distance = raw["distance"].as_u64();
    let is_seed = seed_ids.iter().any(|seed| seed == &id);
    let edge_val = decode_edge_descriptor(raw["__edge"].clone())?;
    let (edge, via) = if !is_seed && !edge_val.is_null() {
        (
            Some(
                serde_json::from_value::<DirectedEdgeView>(edge_val)
                    .context("decode change impact edge")?,
            ),
            None,
        )
    } else if !is_seed {
        if distance == Some(1) {
            bail!("depth-one change impact node has no persisted edge evidence");
        }
        let via_raw = raw["__via"]
            .as_str()
            .context("reached change impact node has no predecessor")?;
        let pred = ViaPredecessorDto::decode(via_raw)?;
        (
            None,
            Some(ViaPredecessorView {
                id: pred.id,
                name: pred.name,
                kind: pred.kind,
            }),
        )
    } else {
        (None, None)
    };
    Ok(ReachedNodeView {
        id,
        kind: raw["kind"].as_str().unwrap_or_default().to_owned(),
        name: raw["name"].as_str().unwrap_or_default().to_owned(),
        qualname: raw["qualname"].as_str().unwrap_or_default().to_owned(),
        path: raw["path"].as_str().unwrap_or_default().to_owned(),
        line: raw["line"].as_i64().unwrap_or(0),
        end_line: raw["end_line"].as_i64(),
        language: raw["language"].as_str().map(str::to_owned),
        distance,
        is_seed: Some(is_seed),
        edge,
        via,
    })
}

fn changed_nodes_page(
    lattice: &dyn LatticeView,
    seed_ids: &[String],
    seed_hashes: &[i64],
    request: &TraversalOptions<'_>,
    generation: &str,
    excluded_csv: Option<&str>,
) -> Result<CodePageView<ReachedNodeView>> {
    if seed_hashes.is_empty() {
        return Ok(paging::page_view(Vec::new(), 0, request.page, generation));
    }
    let depth = request.depth;
    let direction = request.direction;
    let mode = request.mode;
    let (forward, reverse) = resolve_traversal_kinds(mode, request.edge_types, true);
    if depth > 0 {
        let immediate =
            changed_first_frontier(lattice, seed_hashes, direction, &forward, &reverse)?;
        if immediate > MAX_DEEP_TRAVERSAL_FRONTIER {
            bail!("Git change view has {immediate} immediate graph links; narrow the changed files or use depth=1 before paging");
        }
    }
    let seed_json = serde_json::to_string(seed_hashes)?;
    let steps = changed_dependency_steps(direction, &forward, &reverse, excluded_csv);
    let cte = changed_reachability_cte(&steps);
    let depth_s = depth.to_string();
    let walked = lattice.query_count_str(
        &format!("{cte} SELECT count(*) FROM walk"),
        &[&seed_json, &depth_s],
    )?;
    if walked > MAX_CHANGE_RESULT_NODES {
        bail!("Git change impact exceeds the {MAX_CHANGE_RESULT_NODES}-state work budget; narrow the changed files or reduce depth");
    }
    let node_ex = excluded_csv
        .map(|ex| format!(" WHERE n.path_id NOT IN({ex})"))
        .unwrap_or_default();
    let edge_ex = excluded_csv
        .map(|ex| format!(" AND e.path_id NOT IN({ex})"))
        .unwrap_or_default();
    let total = lattice.query_count_str(
        &format!("{cte} SELECT count(*) FROM reached r JOIN nodes n ON n.node_hash=r.id{node_ex}"),
        &[&seed_json, &depth_s],
    )?;
    if total > MAX_CHANGE_RESULT_NODES {
        bail!("Git change impact exceeds the {MAX_CHANGE_RESULT_NODES}-node work budget; narrow the changed files or reduce depth");
    }
    let options = request.page;
    let limit = i64::try_from(options.limit)?;
    let offset = i64::try_from(options.offset)?;
    let columns = projection::nodes("n", Detail::Compact);
    let (from, to) = edge_endpoints(direction);
    let reverse_edge = if reverse.is_empty() {
        String::new()
    } else {
        format!(" OR (e.{to} IN (SELECT CAST(value AS INTEGER) FROM json_each(?1)) AND e.{from}=n.node_hash AND e.kind IN({reverse}))")
    };
    let evidence = if options.detail == Detail::Full {
        ", 'evidence',(SELECT evidence FROM coverage_evidence WHERE evidence_id=e.evidence_id)"
    } else {
        ""
    };
    let edge = format!(
        "CASE WHEN r.distance=1 THEN (SELECT json_object('src_public_id',(SELECT id FROM nodes WHERE node_hash=e.src_hash),'dst_public_id',(SELECT id FROM nodes WHERE node_hash=e.dst_hash),'src_name',(SELECT name FROM nodes WHERE node_hash=e.src_hash),'dst_name',(SELECT name FROM nodes WHERE node_hash=e.dst_hash),'kind',e.kind,'path',(SELECT path FROM path_dictionary WHERE path_id=e.path_id),'line',e.line,'confidence',(SELECT evidence FROM coverage_evidence WHERE evidence_id=e.confidence_id),'occurrence_count',e.occurrence_count,'direction',CASE WHEN e.src_hash IN (SELECT CAST(value AS INTEGER) FROM json_each(?1)) THEN 'outbound' ELSE 'inbound' END{evidence}) FROM edges e WHERE (((e.{from} IN (SELECT CAST(value AS INTEGER) FROM json_each(?1)) AND e.{to}=n.node_hash AND e.kind IN({forward})){reverse_edge}){edge_ex}) ORDER BY e.kind,e.src_hash,e.dst_hash,e.path_id,e.line,e.evidence_id LIMIT 1) END AS __edge"
    );
    let (forward_current, forward_predecessor, reverse_current, reverse_predecessor) =
        predecessor_endpoints(direction);
    let reverse_via = reverse_predecessor_union(
        &reverse,
        reverse_current,
        reverse_predecessor,
        "r.distance",
        "n.node_hash",
    );
    let via = format!(
        "CASE WHEN r.distance>1 THEN (SELECT json_array(predecessor,predecessor_name,edge_kind) FROM (SELECT prior_node.id AS predecessor,prior_node.name AS predecessor_name,e.kind AS edge_kind FROM edges e JOIN reached prior ON prior.id=e.{forward_predecessor} AND prior.distance=r.distance-1 JOIN nodes prior_node ON prior_node.node_hash=prior.id WHERE e.{forward_current}=n.node_hash AND e.kind IN({forward}){edge_ex}{reverse_via}) ORDER BY predecessor,edge_kind LIMIT 1) END AS __via"
    );
    let sql = format!(
        "{cte} SELECT {columns},r.distance,{edge},{via} FROM reached r JOIN nodes n ON n.node_hash=r.id{node_ex} ORDER BY r.distance,n.id LIMIT CAST(?3 AS INTEGER) OFFSET CAST(?4 AS INTEGER)"
    );
    let limit_s = limit.to_string();
    let offset_s = offset.to_string();
    let raw_items = lattice.query_rows_str(
        &sql,
        &[&seed_json, &depth_s, &limit_s, &offset_s],
        options.limit,
    )?;
    let items = raw_items
        .iter()
        .map(|raw| decode_reached_node(raw, seed_ids))
        .collect::<Result<Vec<_>>>()?;
    Ok(paging::page_view(items, total, options, generation))
}

fn resolve_call_path_nodes(
    lattice: &dyn LatticeView,
    chains: &[Vec<i64>],
) -> Result<HashMap<i64, (String, String, i64)>> {
    let unique: Vec<i64> = chains
        .iter()
        .flatten()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if unique.is_empty() {
        return Ok(HashMap::new());
    }
    lattice.node_locations(&unique)
}

pub(super) fn verified_reaching_tests_page_typed(
    lattice: &dyn LatticeView,
    seed_hashes: &[i64],
    depth: u32,
    options: &QueryOptions,
    generation: &str,
    excluded_csv: Option<&str>,
) -> Result<CodePageView<DiffReachingTestView>> {
    if seed_hashes.is_empty() {
        return Ok(paging::page_view(Vec::new(), 0, options, generation));
    }
    let seed_json = serde_json::to_string(seed_hashes)?;
    let calls = EdgeKind::Calls.as_str();
    let max_walk = MAX_CHANGE_RESULT_NODES.saturating_add(1);
    let step_ex = excluded_csv
        .map(|ex| {
            format!(
                " AND e.path_id NOT IN({ex}) AND (SELECT path_id FROM nodes WHERE node_hash=e.src_hash) NOT IN({ex})"
            )
        })
        .unwrap_or_default();
    let node_ex = excluded_csv
        .map(|ex| format!(" AND n.path_id NOT IN({ex})"))
        .unwrap_or_default();
    let cte = format!(
        "WITH RECURSIVE walk(id,depth,visited,chain) AS (\
           SELECT CAST(value AS INTEGER),0,printf(',%lld,',CAST(value AS INTEGER)),printf('%lld',CAST(value AS INTEGER)) FROM json_each(?1) \
           UNION \
           SELECT e.src_hash,w.depth+1,w.visited||printf('%lld,',e.src_hash),printf('%lld,',e.src_hash)||w.chain \
           FROM walk w JOIN edges e ON e.dst_hash=w.id \
           WHERE w.depth<CAST(?2 AS INTEGER) AND e.kind='{calls}' AND instr(w.visited,printf(',%lld,',e.src_hash))=0{step_ex} \
           LIMIT {max_walk}\
         ), reached(id,hops) AS MATERIALIZED (SELECT id,min(depth) FROM walk GROUP BY id)"
    );
    let depth_s = depth.to_string();
    let walked = lattice.query_count_str(
        &format!("{cte} SELECT count(*) FROM walk"),
        &[&seed_json, &depth_s],
    )?;
    if walked > MAX_CHANGE_RESULT_NODES {
        bail!(
            "Git change test mapping exceeds the {MAX_CHANGE_RESULT_NODES}-state work budget; narrow the changed files or reduce depth"
        );
    }
    let filter = format!(
        "FROM reached r JOIN nodes n ON n.node_hash=r.id JOIN path_dictionary p ON p.path_id=n.path_id WHERE n.is_test=1 AND json_extract(n.details,'$.test_role')='test_case'{node_ex}"
    );
    let total = lattice.query_count_str(
        &format!("{cte} SELECT count(*) {filter}"),
        &[&seed_json, &depth_s],
    )?;
    if total > MAX_CHANGE_RESULT_NODES {
        bail!("Git change test mapping exceeds the {MAX_CHANGE_RESULT_NODES}-test work budget");
    }
    let cols = projection::nodes_with_path("n", Detail::Compact, "p.path");
    let limit = i64::try_from(options.limit)?;
    let offset = i64::try_from(options.offset)?;
    let limit_s = limit.to_string();
    let offset_s = offset.to_string();
    let raw_items = lattice.query_rows_str(
        &format!(
            "{cte} SELECT {cols},json_extract(n.details,'$.test_role') AS test_role,r.hops,\
             (SELECT w.chain FROM walk w WHERE w.id=r.id AND w.depth=r.hops ORDER BY w.chain LIMIT 1) AS __chain \
             {filter} ORDER BY r.hops,p.path,n.line,n.id LIMIT CAST(?3 AS INTEGER) OFFSET CAST(?4 AS INTEGER)"
        ),
        &[&seed_json, &depth_s, &limit_s, &offset_s],
        options.limit,
    )?;
    let chains: Vec<Vec<i64>> = raw_items
        .iter()
        .map(|item| {
            item["__chain"]
                .as_str()
                .unwrap_or("")
                .split(',')
                .filter_map(|part| part.parse::<i64>().ok())
                .collect()
        })
        .collect();
    let node_info = resolve_call_path_nodes(lattice, &chains)?;
    let items: Vec<DiffReachingTestView> = raw_items
        .iter()
        .zip(chains)
        .map(|(item, chain)| {
            let call_path: Vec<String> = chain
                .iter()
                .filter_map(|h| node_info.get(h).map(|(id, _, _)| id.clone()))
                .collect();
            let path_nodes: Vec<VerifiedCallPathNodeView> = chain
                .iter()
                .filter_map(|h| {
                    node_info
                        .get(h)
                        .map(|(id, path, line)| VerifiedCallPathNodeView {
                            id: id.clone(),
                            name: None,
                            path: path.clone(),
                            line: *line,
                            test_role: None,
                        })
                })
                .collect();
            DiffReachingTestView {
                id: item["id"].as_str().unwrap_or_default().to_owned(),
                kind: item["kind"].as_str().unwrap_or_default().to_owned(),
                name: item["name"].as_str().unwrap_or_default().to_owned(),
                qualname: item["qualname"].as_str().unwrap_or_default().to_owned(),
                path: item["path"].as_str().unwrap_or_default().to_owned(),
                line: item["line"].as_i64().unwrap_or(0),
                end_line: item["end_line"].as_i64(),
                language: item["language"].as_str().map(str::to_owned),
                test_role: item["test_role"].as_str().map(str::to_owned),
                hops: item["hops"].as_u64().unwrap_or(0),
                connection: DiffReachingTestConnectionView {
                    kind: calls.to_owned(),
                    call_path,
                    verified_call_path_nodes: path_nodes,
                },
            }
        })
        .collect();
    Ok(paging::page_view(items, total, options, generation))
}

fn governed_affected_docs_page(
    lattice: &dyn LatticeView,
    seed_hashes: &[i64],
    options: &QueryOptions,
    generation: &str,
    excluded_csv: Option<&str>,
) -> Result<CodePageView<GovernedAffectedDocView>> {
    if seed_hashes.is_empty() {
        return Ok(paging::page_view(Vec::new(), 0, options, generation));
    }
    let seed_json = serde_json::to_string(seed_hashes)?;
    let governs = EdgeKind::Governs.as_str();
    let refs_doc = EdgeKind::ReferencesDoc.as_str();
    let rule_key = NodeDetailKey::RULE;
    let ex = |a: &str| excluded_csv.map(|e| format!(" AND {a}.path_id NOT IN({e})"));
    let (inv_ex, dn_ex) = (ex("inv").unwrap_or_default(), ex("dn").unwrap_or_default());
    let (na_p, na_d) = (not_archived("p.path"), not_archived("d.path"));
    let body = format!(
        "SELECT COALESCE(d.doc_id,inv.id) AS doc_id,p.path AS path,\
                COALESCE(d.section_title,inv.name) AS section_title,\
                COALESCE(d.doc_type,'invariant') AS doc_type,\
                inv.name AS invariant_id,json_extract(inv.details,'$.{rule_key}') AS rule,\
                inv.line AS line,target.id AS target_symbol \
         FROM json_each(?1) s \
         JOIN edges e ON e.dst_hash=CAST(s.value AS INTEGER) AND e.kind='{governs}' \
         JOIN nodes inv ON inv.node_hash=e.src_hash \
         JOIN path_dictionary p ON p.path_id=inv.path_id \
         JOIN nodes target ON target.node_hash=e.dst_hash \
         LEFT JOIN doc_sections d ON d.path=p.path AND d.is_invariant=1 AND instr(d.invariants,inv.name)>0 \
         WHERE {na_p}{inv_ex} \
         UNION \
         SELECT d.doc_id AS doc_id,d.path AS path,d.section_title AS section_title,\
                d.doc_type AS doc_type,d.invariants AS invariant_id,NULL AS rule,\
                e.line AS line,target.id AS target_symbol \
         FROM json_each(?1) s \
         JOIN edges e ON e.src_hash=CAST(s.value AS INTEGER) AND e.kind='{refs_doc}' \
         JOIN nodes target ON target.node_hash=e.src_hash \
         JOIN nodes dn ON dn.node_hash=e.dst_hash \
         JOIN doc_sections d ON d.doc_id=dn.id \
         WHERE d.is_invariant=1 \
           AND {na_d}{dn_ex} \
           AND NOT EXISTS (\
             SELECT 1 FROM edges ge JOIN nodes inv ON inv.node_hash=ge.src_hash \
             JOIN path_dictionary ip ON ip.path_id=inv.path_id \
             WHERE ge.dst_hash=e.src_hash AND ge.kind='{governs}' AND ip.path=d.path\
           )"
    );
    let total =
        lattice.query_count_str(&format!("SELECT count(*) FROM ({body})"), &[&seed_json])?;
    let limit_s = options.limit.to_string();
    let offset_s = options.offset.to_string();
    let raw_items = lattice.query_rows_str(
        &format!(
            "SELECT * FROM ({body}) ORDER BY path,line,doc_id,invariant_id LIMIT CAST(?2 AS INTEGER) OFFSET CAST(?3 AS INTEGER)"
        ),
        &[&seed_json, &limit_s, &offset_s],
        options.limit,
    )?;
    let items: Vec<GovernedAffectedDocView> = raw_items
        .iter()
        .map(|row| GovernedAffectedDocView {
            doc_key: row["doc_id"].as_str().unwrap_or_default().to_owned(),
            path: row["path"].as_str().unwrap_or_default().to_owned(),
            section_title: row["section_title"].as_str().unwrap_or_default().to_owned(),
            doc_type: row["doc_type"].as_str().unwrap_or_default().to_owned(),
            invariant_key: row["invariant_id"].as_str().unwrap_or_default().to_owned(),
            rule: row["rule"].as_str().map(str::to_owned),
            line: row["line"].as_i64(),
            target_symbol: row["target_symbol"].as_str().unwrap_or_default().to_owned(),
        })
        .collect();
    Ok(paging::page_view(items, total, options, generation))
}

fn uncovered_symbols_page(
    lattice: &dyn LatticeView,
    seeds: &[ChangedSeed],
    options: &QueryOptions,
    generation: &str,
) -> Result<CodePageView<ChangedSymbolView>> {
    let prod_seeds: Vec<&ChangedSeed> = seeds.iter().filter(|s| !s.is_test).collect();
    if prod_seeds.is_empty() {
        return Ok(paging::page_view(Vec::new(), 0, options, generation));
    }
    let prod_hashes: Vec<i64> = prod_seeds.iter().map(|s| s.hash).collect();
    let covered: HashSet<i64> =
        crate::spectrum::traversal::verified_calls_covered_hashes(lattice, Some(&prod_hashes))?;
    let uncovered: Vec<ChangedSymbolView> = prod_seeds
        .into_iter()
        .filter(|s| !covered.contains(&s.hash))
        .map(|s| s.record.clone())
        .collect();
    let total = uncovered.len();
    let items = uncovered
        .into_iter()
        .skip(options.offset)
        .take(options.limit)
        .collect();
    Ok(paging::page_view(items, total, options, generation))
}

fn snapshot_file_views(snapshot: &ChangeSnapshot) -> Vec<ChangedFileView> {
    snapshot
        .files
        .iter()
        .map(|file| ChangedFileView {
            path: file.path.clone(),
            status: file.status.clone(),
            old_path: file.old_path.clone(),
            ranges: file
                .ranges
                .iter()
                .map(|range| LineRangeView {
                    start: range.start as u64,
                    end: range.end as u64,
                })
                .collect(),
        })
        .collect()
}

fn validate_snapshot_continuation(
    lattice: &dyn LatticeView,
    page_opts: &QueryOptions,
    fingerprint: &str,
) -> Result<String> {
    let mut page = page_opts.clone();
    page.generation = Some(
        lattice
            .metadata_optional(MetadataKey::OutputRoot)?
            .context("missing output_root metadata")?,
    );
    let graph_generation = lattice.generation(&page)?;
    if let Some(previous) = page_opts.generation.as_deref() {
        anyhow::ensure!(
            previous.len() >= 8 && fingerprint.starts_with(previous),
            "Git change view changed; restart at offset 0 without generation"
        );
    }
    if page_opts.offset > 0 && page_opts.generation.is_none() {
        bail!("continuation requires generation from the previous page");
    }
    Ok(graph_generation)
}

struct CoreChangeImpact {
    snapshot: ChangeSnapshot,
    excluded_csv: Option<String>,
    graph_generation: String,
    changed_symbols: CodePageView<ChangedSymbolView>,
    seeds: Vec<ChangedSeed>,
    seed_hashes: Vec<i64>,
    nodes: CodePageView<ReachedNodeView>,
    unmapped_changes: CodePageView<UnmappedChangeView>,
    complete: bool,
}

fn compute_core_change_impact(
    lattice: &dyn LatticeView,
    root: &Path,
    mode: &str,
    path_scope: Option<&str>,
    base: Option<&str>,
    policy: Option<&WorkspacePathPolicy>,
    request: &TraversalOptions<'_>,
) -> Result<CoreChangeImpact> {
    let snapshot = collect_change_snapshot(lattice, root, mode, path_scope, base, policy, false)?;
    let graph_generation =
        validate_snapshot_continuation(lattice, request.page, &snapshot.fingerprint)?;
    let excluded_csv = excluded_ids_csv(&lattice.disallowed_path_ids(&snapshot.exposure)?);
    let (changed_symbols, mut seeds) = changed_symbols_page(
        lattice,
        &snapshot.ranges,
        request.page,
        &snapshot.fingerprint,
    )?;
    let seed_overflow = seeds.len() > MAX_CHANGE_SEEDS;
    seeds.truncate(MAX_CHANGE_SEEDS);
    let seed_ids: Vec<String> = seeds.iter().map(|s| s.id.clone()).collect();
    let seed_hashes: Vec<i64> = seeds.iter().map(|s| s.hash).collect();
    let mut unmapped: Vec<UnmappedChangeView> = snapshot
        .unmapped
        .iter()
        .map(|item| UnmappedChangeView {
            path: item["path"].as_str().unwrap_or_default().to_owned(),
            reason: item["reason"].as_str().unwrap_or_default().to_owned(),
            old_path: item["old_path"].as_str().map(str::to_owned),
            start: item["start"].as_u64(),
            end: item["end"].as_u64(),
            limit: item["limit"].as_u64(),
        })
        .collect();
    if seed_overflow {
        unmapped.push(UnmappedChangeView {
            path: "*".to_owned(),
            reason: "seed_budget_exceeded".to_owned(),
            old_path: None,
            start: None,
            end: None,
            limit: Some(MAX_CHANGE_SEEDS as u64),
        });
    }
    let nodes = changed_nodes_page(
        lattice,
        &seed_ids,
        &seed_hashes,
        request,
        &snapshot.fingerprint,
        excluded_csv.as_deref(),
    )?;
    let unmapped_total = unmapped.len();
    let unmapped_items = unmapped
        .into_iter()
        .skip(request.page.offset)
        .take(request.page.limit)
        .collect();
    let complete = unmapped_total == 0;
    let unmapped_changes = paging::page_view(
        unmapped_items,
        unmapped_total,
        request.page,
        &snapshot.fingerprint,
    );
    Ok(CoreChangeImpact {
        snapshot,
        excluded_csv,
        graph_generation,
        changed_symbols,
        seeds,
        seed_hashes,
        nodes,
        unmapped_changes,
        complete,
    })
}

fn ensure_snapshot_stable(
    lattice: &dyn LatticeView,
    root: &Path,
    mode: &str,
    path_scope: Option<&str>,
    base: Option<&str>,
    policy: Option<&WorkspacePathPolicy>,
    expected_fingerprint: &str,
) -> Result<()> {
    let final_snapshot =
        collect_change_snapshot(lattice, root, mode, path_scope, base, policy, false)?;
    anyhow::ensure!(
        final_snapshot.fingerprint == expected_fingerprint,
        "Git change view changed while computing impact; restart at offset 0"
    );
    Ok(())
}

fn record_symbol_seed_row(row: &Value, names: &mut BTreeSet<String>, hashes: &mut BTreeSet<i64>) {
    if let Some(h) = row["seed_hash"].as_i64() {
        hashes.insert(h);
    }
    if let Some(name) = row["name"].as_str().filter(|s| !s.is_empty()) {
        names.insert(name.to_owned());
    }
    if let Some(qn) = row["qualname"].as_str().filter(|s| !s.is_empty()) {
        names.insert(qn.to_owned());
    }
}

fn collect_symbol_seed_rows(
    lattice: &dyn LatticeView,
    sql: &str,
    param: &str,
    names: &mut BTreeSet<String>,
    hashes: &mut BTreeSet<i64>,
) -> Result<()> {
    for row in lattice.query_rows_str(sql, &[param], 100_000)? {
        record_symbol_seed_row(&row, names, hashes);
    }
    Ok(())
}

/// Collect `(symbol_names_and_qualnames, changed_node_hashes)` for declarations overlapping
/// active Git diff hunks against `base` (defaulting to `HEAD`), plus declarations in newly
/// added/untracked indexed files (`diff_paths`).
pub fn collect_changed_symbol_seeds(
    lattice: &dyn LatticeView,
    root: &Path,
    base: Option<&str>,
    diff_paths: &BTreeSet<String>,
) -> Result<(BTreeSet<String>, BTreeSet<i64>)> {
    let mut names = BTreeSet::new();
    let mut hashes = BTreeSet::new();
    let Ok(snapshot) = collect_change_snapshot(lattice, root, "head", None, base, None, true)
    else {
        // Large or unavailable diff snapshots return empty symbol seeds cleanly;
        // file-level diff overlap in docs_domain ranking still handles them.
        return Ok((names, hashes));
    };
    let covered_paths: BTreeSet<String> = snapshot.files.iter().map(|f| f.path.clone()).collect();
    let effective_ranges: Vec<ChangedRange> = snapshot
        .files
        .iter()
        .flat_map(|file| file.ranges.iter().cloned())
        .collect();
    if !effective_ranges.is_empty() {
        let ranges_json = change_ranges_json(&effective_ranges)?;
        let from = changed_range_from_sql();
        let sql = format!(
            "SELECT DISTINCT n.node_hash AS seed_hash, n.name, n.qualname FROM {from} \
             WHERE n.kind NOT IN ('doc', 'doc_section', 'invariant', 'component')"
        );
        collect_symbol_seed_rows(lattice, &sql, &ranges_json, &mut names, &mut hashes)?;
    }
    let untracked_paths: BTreeSet<&String> = diff_paths
        .iter()
        .filter(|p| !covered_paths.contains(*p))
        .collect();
    if !untracked_paths.is_empty() {
        let paths_json = serde_json::to_string(&untracked_paths)?;
        let sql = "SELECT DISTINCT n.node_hash AS seed_hash, n.name, n.qualname
             FROM nodes n
             JOIN path_dictionary p ON p.path_id = n.path_id
             WHERE p.path IN (SELECT value FROM json_each(?1))
               AND n.kind NOT IN ('file', 'module', 'doc', 'doc_section', 'invariant', 'component')";
        collect_symbol_seed_rows(lattice, sql, &paths_json, &mut names, &mut hashes)?;
    }
    Ok((names, hashes))
}

pub(crate) fn diff_impact_with_options(
    lattice: &dyn LatticeView,
    root: &Path,
    target: &str,
    base: Option<&str>,
    policy: Option<&WorkspacePathPolicy>,
    options: &QueryOptions,
    budget: &crate::store::lattice::view::BudgetCheck<'_>,
) -> Result<DiffImpactAnalyzeView> {
    budget()?;
    let trimmed = strip_selector_uri_prefix(target.trim()).trim_end_matches('/');
    let path_scope = (!trimmed.is_empty() && trimmed != ".").then_some(trimmed);
    let request = TraversalOptions {
        depth: 4,
        direction: ImpactDirection::Inbound,
        mode: TraversalMode::Calls,
        edge_types: None,
        page: options,
    };
    let core =
        compute_core_change_impact(lattice, root, "head", path_scope, base, policy, &request)?;
    let fp = &core.snapshot.fingerprint;
    let ex = core.excluded_csv.as_deref();
    budget()?;
    let tests =
        verified_reaching_tests_page_typed(lattice, &core.seed_hashes, 12, options, fp, ex)?;
    budget()?;
    let uncovered_symbols = uncovered_symbols_page(lattice, &core.seeds, options, fp)?;
    budget()?;
    let affected_docs = governed_affected_docs_page(lattice, &core.seed_hashes, options, fp, ex)?;
    ensure_snapshot_stable(lattice, root, "head", path_scope, base, policy, fp)?;
    Ok(DiffImpactAnalyzeView {
        mode: "diff_impact".to_owned(),
        target: path_scope.unwrap_or("").to_owned(),
        base: base.map(str::to_owned),
        generation: fp.clone(),
        graph_generation: core.graph_generation,
        changes: DiffChangesView {
            mode: core.snapshot.mode.clone(),
            base: base.map(str::to_owned),
            files: snapshot_file_views(&core.snapshot),
        },
        changed_symbols: core.changed_symbols,
        nodes: core.nodes,
        tests,
        uncovered_symbols,
        affected_docs,
        unmapped_changes: core.unmapped_changes,
        complete: core.complete,
    })
}

pub(super) fn changed_impact_with_path_options(
    lattice: &dyn LatticeView,
    root: &Path,
    mode: &str,
    path_scope: Option<&str>,
    request: &TraversalOptions<'_>,
) -> Result<GitChangesImpactView> {
    if request.depth > 16 {
        bail!("depth must be <=16");
    }
    let core = compute_core_change_impact(lattice, root, mode, path_scope, None, None, request)?;
    let fp = &core.snapshot.fingerprint;
    let ex = core.excluded_csv.as_deref();
    let tests = verified_reaching_tests_page_typed(
        lattice,
        &core.seed_hashes,
        request.depth.max(12),
        request.page,
        fp,
        ex,
    )?;
    ensure_snapshot_stable(lattice, root, mode, path_scope, None, None, fp)?;
    let direction = match request.direction {
        ImpactDirection::Inbound => CodeImpactDirection::Inbound,
        ImpactDirection::Outbound => CodeImpactDirection::Outbound,
    };
    Ok(GitChangesImpactView {
        selector: GitChangesSelectorView {
            kind: "git_changes".to_owned(),
            mode: core.snapshot.mode.clone(),
        },
        direction,
        depth: request.depth,
        mode: request.mode.as_str().to_owned(),
        generation: fp.clone(),
        graph_generation: core.graph_generation,
        changes: ImpactChangesView {
            mode: core.snapshot.mode.clone(),
            files: snapshot_file_views(&core.snapshot),
        },
        changed_symbols: core.changed_symbols,
        nodes: core.nodes,
        tests,
        unmapped_changes: core.unmapped_changes,
        complete: core.complete,
        parse_errors: None,
        parse_gaps: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn record_symbol_seed_row_reads_seed_hash_by_key_not_first_column() {
        // Alphabetically `name` and `qualname` precede `seed_hash` in serde_json::Map (BTreeMap).
        let row = json!({
            "name": "zeta",
            "qualname": "src.zeta",
            "seed_hash": 4242_i64,
        });
        let mut names = BTreeSet::new();
        let mut hashes = BTreeSet::new();
        record_symbol_seed_row(&row, &mut names, &mut hashes);
        assert!(
            hashes.contains(&4242),
            "expected seed_hash=4242 in {hashes:?}"
        );
        assert!(names.contains("zeta"));
        assert!(names.contains("src.zeta"));
    }
}
