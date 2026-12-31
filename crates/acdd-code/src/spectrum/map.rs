//! Deterministic Spectrum Architecture Map projections (PageRank, Kosaraju SCC, Blast-Radius, JSON/GraphML).

use super::csr::CsrGraph;
use crate::store::lattice::LatticeView;
use acdd_core::response::{QueryOptions, ResponsePolicy};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, fmt::Write as _};

const PAGERANK_DAMPING: f64 = 0.85;
const PAGERANK_MAX_ITERS: usize = 100;
const PAGERANK_TOLERANCE: f64 = 1e-9;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Json,
    GraphMl,
}

#[derive(Debug, Clone, Default)]
pub struct MapOptions<'a> {
    pub scope: Option<&'a str>,
    pub seed: Option<&'a str>,
    pub max_depth: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MapNodeDto {
    pub index: u32,
    pub id: String,
    pub kind: String,
    pub name: String,
    pub path: String,
    pub line: i64,
    pub pagerank: f64,
    pub scc_id: u32,
    pub in_degree: u32,
    pub out_degree: u32,
    pub cognitive_complexity: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MapEdgeDto {
    pub source: u32,
    pub target: u32,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MapSccDto {
    pub id: u32,
    pub members: Vec<u32>,
    pub has_cycle: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BlastRadiusDto {
    pub seed: String,
    pub seed_index: u32,
    pub max_depth: usize,
    pub impacted: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ArchitectureMapDto {
    pub generation: String,
    pub node_count: usize,
    pub edge_count: usize,
    pub nodes: Vec<MapNodeDto>,
    pub edges: Vec<MapEdgeDto>,
    pub sccs: Vec<MapSccDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blast_radius: Option<BlastRadiusDto>,
}

fn idx_u32(i: usize) -> u32 {
    u32::try_from(i).unwrap_or(u32::MAX)
}

/// Computes deterministic PageRank with dangling-node mass redistribution (`sum == 1.0`).
#[must_use]
fn pagerank(csr: &CsrGraph) -> Vec<f64> {
    let n = csr.nodes.len();
    if n == 0 {
        return Vec::new();
    }
    let nf = n as f64;
    let (mut ranks, mut next) = (vec![1.0 / nf; n], vec![0.0; n]);
    for _ in 0..PAGERANK_MAX_ITERS {
        let dangling: f64 = ranks
            .iter()
            .enumerate()
            .filter_map(|(u, &r)| csr.out_neighbors(idx_u32(u)).is_empty().then_some(r))
            .sum();
        next.fill((1.0 - PAGERANK_DAMPING) / nf + PAGERANK_DAMPING * dangling / nf);
        for (u, &r) in ranks.iter().enumerate() {
            let outs = csr.out_neighbors(idx_u32(u));
            if !outs.is_empty() {
                let share = PAGERANK_DAMPING * r / outs.len() as f64;
                outs.iter().for_each(|&v| next[v as usize] += share);
            }
        }
        let diff: f64 = ranks.iter().zip(&next).map(|(a, b)| (a - b).abs()).sum();
        std::mem::swap(&mut ranks, &mut next);
        if diff < PAGERANK_TOLERANCE {
            break;
        }
    }
    ranks
}

/// Computes canonical strongly connected components iteratively via two-pass Kosaraju.
#[must_use]
fn kosaraju_sccs(csr: &CsrGraph) -> Vec<Vec<u32>> {
    let order = kosaraju_finish_order(csr);
    let mut visited = vec![false; csr.nodes.len()];
    let mut sccs = Vec::new();
    for root in order.into_iter().rev() {
        if !visited[root as usize] {
            sccs.push(kosaraju_collect_component(csr, root, &mut visited));
        }
    }
    sccs.sort_by_key(|c| c[0]);
    sccs
}

fn kosaraju_finish_order(csr: &CsrGraph) -> Vec<u32> {
    let n = csr.nodes.len();
    let (mut visited, mut order, mut stack) = (vec![false; n], Vec::with_capacity(n), Vec::new());
    for start in 0..n {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        stack.push((idx_u32(start), 0usize));
        while let Some((node, pos)) = stack.last_mut() {
            if let Some(&next) = csr.out_neighbors(*node).get(*pos) {
                *pos += 1;
                if !visited[next as usize] {
                    visited[next as usize] = true;
                    stack.push((next, 0));
                }
            } else {
                order.push(*node);
                stack.pop();
            }
        }
    }
    order
}

fn kosaraju_collect_component(csr: &CsrGraph, root: u32, visited: &mut [bool]) -> Vec<u32> {
    visited[root as usize] = true;
    let (mut work, mut comp) = (vec![root], Vec::new());
    while let Some(node) = work.pop() {
        comp.push(node);
        for &prev in csr.in_neighbors(node) {
            if !visited[prev as usize] {
                visited[prev as usize] = true;
                work.push(prev);
            }
        }
    }
    comp.sort_unstable();
    comp
}

/// Computes bounded reverse-reachability (callers/dependents) from `seed` within `max_depth`.
fn blast_radius(csr: &CsrGraph, seed: &str, max_depth: usize) -> Result<BlastRadiusDto> {
    let seed_idx = csr.find_node(seed)?;
    let mut visited = vec![false; csr.nodes.len()];
    visited[seed_idx as usize] = true;
    let (mut queue, mut impacted) = (VecDeque::from([(seed_idx, 0usize)]), Vec::new());
    while let Some((node, depth)) = queue.pop_front() {
        if depth >= max_depth {
            continue;
        }
        for &caller in csr.in_neighbors(node) {
            if !visited[caller as usize] {
                visited[caller as usize] = true;
                impacted.push(caller);
                queue.push_back((caller, depth + 1));
            }
        }
    }
    impacted.sort_unstable();
    Ok(BlastRadiusDto {
        seed: seed.trim().to_owned(),
        seed_index: seed_idx,
        max_depth,
        impacted,
    })
}

/// Builds the full deterministic [`ArchitectureMapDto`] over `lattice`.
pub(crate) fn build_architecture_map(
    lattice: &dyn LatticeView,
    opts: &MapOptions<'_>,
) -> Result<ArchitectureMapDto> {
    let page = QueryOptions::resolve(&ResponsePolicy::default(), None, 0, None, None)?;
    let generation = lattice.generation(&page)?;
    let csr = CsrGraph::from_lattice(lattice, opts.scope)?;
    let ranks = pagerank(&csr);
    let blast = opts
        .seed
        .map(|s| blast_radius(&csr, s, opts.max_depth))
        .transpose()?;

    let mut scc_of = vec![0u32; csr.nodes.len()];
    let sccs: Vec<MapSccDto> = kosaraju_sccs(&csr)
        .into_iter()
        .enumerate()
        .map(|(id, members)| {
            let scc_id = idx_u32(id);
            let has_cycle = members.len() > 1
                || members
                    .first()
                    .is_some_and(|&m| csr.out_neighbors(m).contains(&m));
            members.iter().for_each(|&m| scc_of[m as usize] = scc_id);
            MapSccDto {
                id: scc_id,
                members,
                has_cycle,
            }
        })
        .collect();

    let nodes: Vec<MapNodeDto> = csr
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let idx = idx_u32(i);
            MapNodeDto {
                index: idx,
                id: n.id.clone(),
                kind: n.kind.clone(),
                name: n.name.clone(),
                path: n.path.clone(),
                line: n.line,
                pagerank: (ranks[i] * 1e9).round() / 1e9,
                scc_id: scc_of[i],
                in_degree: idx_u32(csr.in_neighbors(idx).len()),
                out_degree: idx_u32(csr.out_neighbors(idx).len()),
                cognitive_complexity: n.cognitive_complexity,
            }
        })
        .collect();

    let mut edges = Vec::with_capacity(csr.targets.len());
    for src in 0..csr.nodes.len() {
        for pos in csr.offsets[src]..csr.offsets[src + 1] {
            edges.push(MapEdgeDto {
                source: idx_u32(src),
                target: csr.targets[pos],
                kind: csr.edge_kinds[pos].clone(),
            });
        }
    }
    Ok(ArchitectureMapDto {
        generation,
        node_count: nodes.len(),
        edge_count: edges.len(),
        nodes,
        edges,
        sccs,
        blast_radius: blast,
    })
}

/// Serializes an [`ArchitectureMapDto`] as byte-deterministic JSON or XML-escaped GraphML.
pub fn export_architecture_map(map: &ArchitectureMapDto, format: ExportFormat) -> Result<String> {
    match format {
        ExportFormat::Json => serde_json::to_string_pretty(map).map_err(Into::into),
        ExportFormat::GraphMl => render_graphml(map),
    }
}

fn escape_xml(input: &str) -> Result<String> {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if !matches!(ch, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
        {
            anyhow::bail!(
                "INVALID_XML_CHAR: forbidden XML 1.0 character U+{:04X}",
                ch as u32
            );
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    Ok(out)
}

fn render_graphml(map: &ArchitectureMapDto) -> Result<String> {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <graphml xmlns=\"http://graphml.graphdrawing.org/xmlns\">\n\
         <key id=\"id\" for=\"node\" attr.name=\"id\" attr.type=\"string\"/>\n\
         <key id=\"name\" for=\"node\" attr.name=\"name\" attr.type=\"string\"/>\n\
         <key id=\"path\" for=\"node\" attr.name=\"path\" attr.type=\"string\"/>\n\
         <key id=\"kind\" for=\"node\" attr.name=\"kind\" attr.type=\"string\"/>\n\
         <key id=\"pagerank\" for=\"node\" attr.name=\"pagerank\" attr.type=\"double\"/>\n\
         <key id=\"scc_id\" for=\"node\" attr.name=\"scc_id\" attr.type=\"int\"/>\n\
         <key id=\"in_degree\" for=\"node\" attr.name=\"in_degree\" attr.type=\"int\"/>\n\
         <key id=\"out_degree\" for=\"node\" attr.name=\"out_degree\" attr.type=\"int\"/>\n\
         <key id=\"complexity\" for=\"node\" attr.name=\"complexity\" attr.type=\"int\"/>\n\
         <key id=\"blast_impacted\" for=\"node\" attr.name=\"blast_impacted\" attr.type=\"boolean\"/>\n\
         <key id=\"blast_seed\" for=\"graph\" attr.name=\"blast_seed\" attr.type=\"string\"/>\n\
         <key id=\"blast_max_depth\" for=\"graph\" attr.name=\"blast_max_depth\" attr.type=\"int\"/>\n\
         <key id=\"edge_kind\" for=\"edge\" attr.name=\"kind\" attr.type=\"string\"/>\n\
         <graph id=\"architecture_map\" edgedefault=\"directed\">\n",
    );
    if let Some(br) = &map.blast_radius {
        writeln!(
            out,
            "<data key=\"blast_seed\">{}</data><data key=\"blast_max_depth\">{}</data>",
            escape_xml(&br.seed)?,
            br.max_depth
        )?;
    }
    for n in &map.nodes {
        let impacted = map
            .blast_radius
            .as_ref()
            .is_some_and(|br| br.impacted.binary_search(&n.index).is_ok());
        writeln!(
            out,
            "<node id=\"n{}\"><data key=\"id\">{}</data><data key=\"name\">{}</data><data key=\"path\">{}</data><data key=\"kind\">{}</data><data key=\"pagerank\">{:.9}</data><data key=\"scc_id\">{}</data><data key=\"in_degree\">{}</data><data key=\"out_degree\">{}</data><data key=\"complexity\">{}</data><data key=\"blast_impacted\">{impacted}</data></node>",
            n.index, escape_xml(&n.id)?, escape_xml(&n.name)?, escape_xml(&n.path)?, escape_xml(&n.kind)?, n.pagerank, n.scc_id, n.in_degree, n.out_degree, n.cognitive_complexity
        )?;
    }
    for (idx, e) in map.edges.iter().enumerate() {
        writeln!(
            out,
            "<edge id=\"e{idx}\" source=\"n{}\" target=\"n{}\"><data key=\"edge_kind\">{}</data></edge>",
            e.source, e.target, escape_xml(&e.kind)?
        )?;
    }
    out.push_str("</graph>\n</graphml>\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spectrum::csr::CsrNode;

    fn linear_csr(n: usize) -> CsrGraph {
        let nodes = (0..n)
            .map(|i| CsrNode {
                hash: i64::try_from(i + 1).unwrap(),
                id: format!("n{i}"),
                kind: "function".to_owned(),
                name: format!("fn_{i}"),
                path: "src/chain.rs".to_owned(),
                line: i64::try_from(i + 1).unwrap(),
                cognitive_complexity: 1,
            })
            .collect();
        let mut offsets = vec![0usize; n + 1];
        let mut targets = Vec::with_capacity(n.saturating_sub(1));
        let mut edge_kinds = Vec::with_capacity(n.saturating_sub(1));
        let mut rev_offsets = vec![0usize; n + 1];
        let mut rev_targets = Vec::with_capacity(n.saturating_sub(1));
        for i in 0..n {
            offsets[i + 1] = offsets[i] + usize::from(i + 1 < n);
            rev_offsets[i + 1] = rev_offsets[i] + usize::from(i > 0);
            if i + 1 < n {
                targets.push(u32::try_from(i + 1).unwrap());
                edge_kinds.push("calls".to_owned());
            }
            if i > 0 {
                rev_targets.push(u32::try_from(i - 1).unwrap());
            }
        }
        CsrGraph {
            nodes,
            offsets,
            targets,
            edge_kinds,
            rev_offsets,
            rev_targets,
        }
    }

    #[test]
    fn csr_map_handles_empty_and_deep_chain_without_overflow() {
        let empty = linear_csr(0);
        assert!(pagerank(&empty).is_empty());
        assert!(kosaraju_sccs(&empty).is_empty());
        assert!(matches!(
            blast_radius(&empty, "missing", 2)
                .unwrap_err()
                .downcast_ref::<crate::store::reader::SelectorError>(),
            Some(crate::store::reader::SelectorError::NotFound { selector, .. })
                if selector == "missing"
        ));

        let chain = linear_csr(2_000);
        let sum: f64 = pagerank(&chain).iter().sum();
        assert!((sum - 1.0).abs() < 1e-6, "pagerank sum={sum}");
        assert_eq!(kosaraju_sccs(&chain).len(), 2_000);
        let br = blast_radius(&chain, "fn_1999", 3).unwrap();
        assert_eq!(br.impacted, vec![1_996, 1_997, 1_998]);
    }

    #[test]
    fn in_memory_lattice_kills_csr_offset_damping_and_degree_mutations() {
        use crate::models::compact_graph::{CompactEdge, CompactGraph, CompactTag};
        use crate::models::tags::{EdgeKind, LanguageId, NodeKind};
        use crate::models::Node;
        use crate::semantic::typed_facts::TypedFacts;
        use crate::store::commitments::MetadataKey;
        use crate::store::lattice::InMemoryLattice;
        use acdd_core::contracts::facts::EdgeConfidence;
        use std::collections::BTreeMap;
        use std::sync::Arc;

        let mk_node = |name: &str, line: usize| Node {
            id: format!("src/g.rs::{name}"),
            kind: NodeKind::Function,
            name: name.to_owned(),
            qualname: name.to_owned(),
            path: "src/g.rs".to_owned(),
            line,
            end_line: line,
            is_test: false,
            language: LanguageId::Rust,
            generated: false,
            details: serde_json::json!({}),
            native_semantic: None,
        };
        let mut catalog = BTreeMap::new();
        let mut tf = TypedFacts::default();
        tf.facts.nodes = vec![mk_node("a", 1), mk_node("b", 2), mk_node("c", 3)];
        catalog.insert("src/g.rs".to_owned(), tf);
        let edge = |s: &str, d: &str, kind: EdgeKind| CompactEdge {
            src: Arc::from(format!("src/g.rs::{s}")),
            dst: Arc::from(format!("src/g.rs::{d}")),
            kind,
            path: Arc::from("src/g.rs"),
            line: 1,
            evidence: CompactTag::from("test"),
            confidence: EdgeConfidence::Exact,
            in_loop: false,
        };
        let graph = CompactGraph {
            edges: vec![
                edge("a", "b", EdgeKind::Calls),
                edge("a", "b", EdgeKind::References),
                edge("b", "a", EdgeKind::Calls),
                edge("c", "b", EdgeKind::Calls),
            ],
            ..CompactGraph::default()
        };
        let files = vec![("src/g.rs".to_owned(), "rust".to_owned(), false)];
        let mem = InMemoryLattice::from_catalog(&files, &catalog, &graph)
            .unwrap()
            .with_metadata(MetadataKey::OutputRoot, "mem-gen");

        let csr = CsrGraph::from_lattice(&mem, None).unwrap();
        assert_eq!(csr.offsets, vec![0, 2, 3, 4]);
        assert_eq!(csr.targets, vec![1, 1, 0, 1]);
        assert_eq!(csr.rev_offsets, vec![0, 1, 4, 4]);
        assert_eq!(csr.rev_targets, vec![1, 0, 0, 2]);

        let dto = build_architecture_map(
            &mem,
            &MapOptions {
                scope: None,
                seed: Some("b"),
                max_depth: 1,
            },
        )
        .unwrap();
        assert_eq!(dto.edge_count, 4);
        assert_eq!(dto.nodes.iter().map(|n| n.out_degree).sum::<u32>(), 4);
        assert_eq!(dto.nodes.iter().map(|n| n.in_degree).sum::<u32>(), 4);
        assert_eq!(dto.sccs.len(), 2);
        assert_eq!(dto.sccs[0].members, vec![0, 1]);
        assert!(dto.sccs[0].has_cycle);
        assert_eq!(dto.sccs[1].members, vec![2]);
        assert!(!dto.sccs[1].has_cycle);
        // Exact PageRank for 0->{1,1}, 1->{0}, 2->{1} at damping=0.85:
        // pr(2)=0.05, pr(0)=0.05+0.85*pr(1), pr(1)=0.05+0.85*(pr(0)+0.05) => pr(1)=0.491015, pr(0)=0.467363?
        // Verify exact analytical solution: pr(1) = (0.05 + 0.85*0.10) / (1 - 0.85^2) = 0.135 / 0.2775 = 0.486486486.
        assert!((dto.nodes[2].pagerank - 0.05).abs() < 1e-6);
        assert!(
            (dto.nodes[1].pagerank - 0.486_486_486).abs() < 1e-5,
            "got {}",
            dto.nodes[1].pagerank
        );
        assert!(
            (dto.nodes[0].pagerank - 0.463_513_514).abs() < 1e-5,
            "got {}",
            dto.nodes[0].pagerank
        );
        let xml = export_architecture_map(&dto, ExportFormat::GraphMl).unwrap();
        assert!(xml.contains("<data key=\"blast_seed\">b</data>"));
        assert!(xml.contains("<data key=\"in_degree\">3</data>"));
        assert!(xml.contains("<data key=\"out_degree\">2</data>"));
        assert!(xml.contains("<data key=\"blast_impacted\">true</data>"));

        let mut bad = dto.clone();
        bad.nodes[0].path = "bad\u{0001}path.rs".to_owned();
        assert!(export_architecture_map(&bad, ExportFormat::GraphMl)
            .unwrap_err()
            .to_string()
            .contains("INVALID_XML_CHAR"));
    }
}
