pub(in crate::linker) use crate::models::compact_graph::{compare_coverage, compare_edges};
use crate::models::compact_graph::{
    shared_from_pool, CompactCoverage as Coverage, CompactEdge as Edge, CompactGraph as Graph,
};
use acdd_core::contracts::facts::UnresolvedReason;
use hashbrown::HashSet;
use std::sync::Arc;

thread_local! {
    static LOCAL_GRAPH_BUFFER: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    static LOCAL_GRAPH_COMPRESSOR: std::cell::RefCell<Option<zstd::bulk::Compressor<'static>>> =
        const { std::cell::RefCell::new(None) };
    static LOCAL_GRAPH_DECODER: std::cell::RefCell<Option<zstd::zstd_safe::DCtx<'static>>> =
        const { std::cell::RefCell::new(None) };
}

fn clear_pack_scratch_current_thread() {
    LOCAL_GRAPH_COMPRESSOR.with(|slot| {
        slot.borrow_mut().take();
    });
}

fn clear_unpack_scratch_current_thread() {
    LOCAL_GRAPH_DECODER.with(|slot| {
        slot.borrow_mut().take();
    });
    LOCAL_GRAPH_BUFFER.with(|buffer| {
        *buffer.borrow_mut() = Vec::new();
    });
}

pub(in crate::linker) fn release_pack_scratch(parallel: bool) {
    if parallel {
        rayon::broadcast(|_| clear_pack_scratch_current_thread());
    }
    clear_pack_scratch_current_thread();
}

pub(in crate::linker) fn release_unpack_scratch(parallel: bool) {
    if parallel {
        rayon::broadcast(|_| clear_unpack_scratch_current_thread());
    }
    clear_unpack_scratch_current_thread();
}

pub(in crate::linker) enum GraphPart {
    Resident(Graph),
    Packed {
        bytes: Vec<u8>,
        edges: usize,
        coverage: usize,
    },
}

impl GraphPart {
    pub(in crate::linker) fn new(graph: Graph, pack: bool) -> Self {
        if !pack {
            return Self::Resident(graph);
        }
        if graph.edges.is_empty() && graph.coverage.is_empty() {
            return Self::Packed {
                bytes: Vec::new(),
                edges: 0,
                coverage: 0,
            };
        }
        let compressed = LOCAL_GRAPH_BUFFER.with(|buffer| {
            let mut bytes = buffer.borrow_mut();
            bytes.clear();
            for edge in &graph.edges {
                for value in [
                    edge.src.as_ref(),
                    edge.dst.as_ref(),
                    edge.kind.as_str(),
                    edge.path.as_ref(),
                    edge.evidence.as_str(),
                    edge.confidence.as_str(),
                ] {
                    write_string(&mut bytes, value);
                }
                bytes.extend_from_slice(&(edge.line as u64).to_le_bytes());
                bytes.push(u8::from(edge.in_loop));
            }
            for row in &graph.coverage {
                for value in [
                    row.path.as_ref(),
                    row.expression.as_str(),
                    row.status.as_str(),
                    row.evidence.as_ref(),
                ] {
                    write_string(&mut bytes, value);
                }
                bytes.extend_from_slice(&(row.line as u64).to_le_bytes());
                bytes.extend_from_slice(&(row.span as u64).to_le_bytes());
                bytes.extend_from_slice(&row.reason.id().cast_unsigned().to_le_bytes());
                bytes.push(u8::from(row.in_loop));
            }
            LOCAL_GRAPH_COMPRESSOR.with(|slot| {
                let mut slot = slot.borrow_mut();
                let compressor = slot.get_or_insert_with(|| {
                    zstd::bulk::Compressor::new(1).expect("graph zstd compressor initialization")
                });
                compressor
                    .compress(&bytes)
                    .expect("in-memory graph compression")
            })
        });
        Self::Packed {
            bytes: compressed,
            edges: graph.edges.len(),
            coverage: graph.coverage.len(),
        }
    }

    pub(in crate::linker) fn counts(&self) -> (usize, usize) {
        match self {
            Self::Resident(graph) => (graph.edges.len(), graph.coverage.len()),
            Self::Packed {
                edges, coverage, ..
            } => (*edges, *coverage),
        }
    }

    pub(in crate::linker) fn into_graph(self) -> Graph {
        let (bytes, edges, coverage) = match self {
            Self::Packed {
                bytes,
                edges,
                coverage,
            } => (bytes, edges, coverage),
            Self::Resident(graph) => return graph,
        };
        if edges == 0 && coverage == 0 {
            return Graph::default();
        }
        LOCAL_GRAPH_DECODER.with(|slot| {
            let mut slot = slot.borrow_mut();
            let context = slot.get_or_insert_with(|| {
                zstd::zstd_safe::DCtx::try_create()
                    .expect("failed to allocate graph decompression context")
            });
            context.init().expect("graph decompression context reset");
            LOCAL_GRAPH_BUFFER.with(|buffer| {
                let mut raw = buffer.borrow_mut();
                raw.clear();
                {
                    let mut decoder =
                        zstd::stream::read::Decoder::with_context(bytes.as_slice(), context);
                    std::io::Read::read_to_end(&mut decoder, &mut raw)
                        .expect("graph compression is lossless");
                }
                drop(bytes);
                let mut cursor = raw.as_slice();
                let mut path_pool = HashSet::<Arc<str>>::new();
                let mut node_id_pool = HashSet::<Arc<str>>::new();
                let mut evidence_pool = HashSet::<Arc<str>>::new();
                let edges = (0..edges)
                    .map(|_| {
                        let src = shared_from_pool(&mut node_id_pool, read_str(&mut cursor));
                        let dst = shared_from_pool(&mut node_id_pool, read_str(&mut cursor));
                        let kind = crate::models::tags::EdgeKind::parse(read_str(&mut cursor))
                            .expect("internally encoded edge kind");
                        let path = shared_from_pool(&mut path_pool, read_str(&mut cursor));
                        let evidence = read_str(&mut cursor).into();
                        let confidence =
                            crate::models::tags::EdgeConfidence::parse(read_str(&mut cursor))
                                .expect("internally encoded edge confidence");
                        let line = read_number(&mut cursor);
                        let in_loop = read_bool(&mut cursor);
                        Edge {
                            src,
                            dst,
                            kind,
                            path,
                            line,
                            evidence,
                            confidence,
                            in_loop,
                        }
                    })
                    .collect();
                let coverage = (0..coverage)
                    .map(|_| {
                        let path = shared_from_pool(&mut path_pool, read_str(&mut cursor));
                        let expression = read_str(&mut cursor).to_owned();
                        let status = read_str(&mut cursor).into();
                        let evidence = shared_from_pool(&mut evidence_pool, read_str(&mut cursor));
                        let line = read_number(&mut cursor);
                        let span = read_number(&mut cursor);
                        let reason = UnresolvedReason::from_id(
                            i64::try_from(read_number(&mut cursor)).unwrap_or(0),
                        );
                        let in_loop = read_bool(&mut cursor);
                        Coverage {
                            path,
                            line,
                            span,
                            expression,
                            status,
                            reason,
                            evidence,
                            in_loop,
                        }
                    })
                    .collect();
                debug_assert!(cursor.is_empty());
                Graph {
                    edges,
                    coverage,
                    path_arc: None,
                    path_pool: HashSet::new(),
                    node_id_pool: HashSet::new(),
                    evidence_pool: HashSet::new(),
                }
            })
        })
    }
}

fn write_string(bytes: &mut Vec<u8>, value: &str) {
    bytes.extend_from_slice(&(value.len() as u64).to_le_bytes());
    bytes.extend_from_slice(value.as_bytes());
}

fn read_number(bytes: &mut &[u8]) -> usize {
    let (number, rest) = bytes.split_at(8);
    *bytes = rest;
    usize::try_from(u64::from_le_bytes(
        number.try_into().expect("eight-byte graph field"),
    ))
    .expect("graph field exceeds usize")
}

fn read_bool(bytes: &mut &[u8]) -> bool {
    let (&byte, rest) = bytes.split_first().expect("one-byte graph bool");
    *bytes = rest;
    byte != 0
}

fn read_str<'a>(bytes: &mut &'a [u8]) -> &'a str {
    let length = read_number(bytes);
    let (value, rest) = bytes.split_at(length);
    *bytes = rest;
    std::str::from_utf8(value).expect("graph strings were encoded internally")
}

#[cfg(test)]
mod tests {
    use super::GraphPart;
    use crate::models::compact_graph::CompactGraph as Graph;
    use crate::semantic::types::primitives::SourcePosition;
    use std::sync::Arc;

    #[test]
    fn packed_graph_part_roundtrips_and_interns_shared_strings() {
        let empty = GraphPart::new(Graph::default(), true).into_graph();
        assert!(empty.edges.is_empty());
        assert!(empty.coverage.is_empty());

        let mut first = Graph::default();
        first.push_edge(
            "src/a.rs",
            "fn:a",
            "fn:b",
            crate::models::tags::EdgeKind::Calls,
            10,
            "b()",
        );
        first.push_edge(
            "src/a.rs",
            "fn:a",
            "fn:b",
            crate::models::tags::EdgeKind::Calls,
            12,
            "b()",
        );
        first.push_coverage(
            "src/a.rs",
            SourcePosition {
                line: 10,
                column: 0,
            },
            "b()",
            "resolved",
            "1 lexically justified candidates; implementor resolved=true, heuristic=false",
        );
        first.push_coverage(
            "src/a.rs",
            SourcePosition {
                line: 14,
                column: 4,
            },
            "c()",
            "resolved",
            "1 lexically justified candidates; implementor resolved=true, heuristic=false",
        );

        let unpacked_first = GraphPart::new(first, true).into_graph();
        assert_eq!(unpacked_first.edges.len(), 2);
        assert!(Arc::ptr_eq(
            &unpacked_first.edges[0].src,
            &unpacked_first.edges[1].src
        ));
        assert!(Arc::ptr_eq(
            &unpacked_first.edges[0].dst,
            &unpacked_first.edges[1].dst
        ));
        assert!(Arc::ptr_eq(
            &unpacked_first.edges[0].path,
            &unpacked_first.coverage[0].path
        ));
        assert!(Arc::ptr_eq(
            &unpacked_first.coverage[0].evidence,
            &unpacked_first.coverage[1].evidence
        ));

        let mut second = Graph::default();
        second.push_edge(
            "src/a.rs",
            "fn:b",
            "fn:a",
            crate::models::tags::EdgeKind::Calls,
            20,
            "a()",
        );
        second.push_coverage_reason(
            "src/a.rs",
            SourcePosition {
                line: 22,
                column: 0,
            },
            "d()",
            "unresolved",
            acdd_core::contracts::facts::UnresolvedReason::NoLexicalCandidate,
            "d",
        );
        second.push_coverage(
            "src/a.rs",
            SourcePosition {
                line: 24,
                column: 0,
            },
            "e()",
            "resolved",
            "1 lexically justified candidates; implementor resolved=true, heuristic=false",
        );
        let unpacked_second = GraphPart::new(second, true).into_graph();

        let mut merged = Graph::default();
        merged.merge(unpacked_first);
        merged.merge(unpacked_second);
        assert!(Arc::ptr_eq(&merged.edges[0].src, &merged.edges[2].dst));
        assert!(Arc::ptr_eq(&merged.edges[0].dst, &merged.edges[2].src));
        assert!(Arc::ptr_eq(&merged.edges[0].path, &merged.edges[2].path));
        assert!(Arc::ptr_eq(
            &merged.coverage[0].evidence,
            &merged.coverage[3].evidence
        ));
        assert_eq!(merged.coverage[1].span, 4);
        assert_eq!(merged.coverage[2].evidence.as_ref(), "d");
        assert_eq!(
            merged.coverage[2].reason,
            acdd_core::contracts::facts::UnresolvedReason::NoLexicalCandidate
        );
        merged.clear_pools();
        assert!(merged.path_pool.is_empty());
        assert!(merged.node_id_pool.is_empty());
        assert!(merged.evidence_pool.is_empty());
    }
}
