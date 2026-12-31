//! Flat Compressed Sparse Row graph (`CsrGraph`) projected strictly from [`LatticeView`].

use crate::store::lattice::{view::path_in_scope, LatticeView};
use crate::store::reader::{AmbiguousCandidate, SelectorError};
use anyhow::Result;
use std::collections::BTreeMap;

/// Deterministic node metadata aligned 1:1 with CSR indices `0..nodes.len()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsrNode {
    pub hash: i64,
    pub id: String,
    pub kind: String,
    pub name: String,
    pub path: String,
    pub line: i64,
    pub cognitive_complexity: u32,
}

/// Pure-Rust forward + reverse CSR graph with reproducible index and edge ordering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsrGraph {
    pub nodes: Vec<CsrNode>,
    pub offsets: Vec<usize>,
    pub targets: Vec<u32>,
    pub edge_kinds: Vec<String>,
    pub rev_offsets: Vec<usize>,
    pub rev_targets: Vec<u32>,
}

impl CsrGraph {
    /// Projects a deterministic `CsrGraph` from `lattice`, optionally restricted to `scope`.
    pub fn from_lattice(lattice: &dyn LatticeView, scope: Option<&str>) -> Result<Self> {
        let prefix = match scope {
            None => "",
            Some(raw) => {
                let trimmed = raw.trim().trim_end_matches('/');
                if trimmed.is_empty() {
                    return Err(SelectorError::InvalidSyntax {
                        selector: raw.to_owned(),
                        reason: "explicit --scope must not be blank".to_owned(),
                    }
                    .into());
                }
                trimmed
            }
        };
        let mut nodes: Vec<CsrNode> = lattice
            .load_liveness_nodes()?
            .into_iter()
            .filter(|n| !n.generated && path_in_scope(&n.path, prefix))
            .map(|n| CsrNode {
                hash: n.hash,
                id: n.id,
                kind: n.kind,
                name: n.name,
                path: n.path,
                line: n.line,
                cognitive_complexity: parse_complexity(&n.details_raw),
            })
            .collect();
        nodes.sort_by(|a, b| {
            (&a.id, &a.path, a.line, a.hash).cmp(&(&b.id, &b.path, b.line, b.hash))
        });
        nodes.dedup_by_key(|n| n.hash);

        let index_by_hash: BTreeMap<i64, u32> = nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| u32::try_from(i).ok().map(|idx| (n.hash, idx)))
            .collect();

        let (mut fwd, mut rev) = (Vec::new(), Vec::new());
        for (src_h, kind, dst_h, _, _) in lattice.load_liveness_edges()? {
            if let (Some(&s), Some(&d)) = (index_by_hash.get(&src_h), index_by_hash.get(&dst_h)) {
                fwd.push((s, d, kind.clone()));
                rev.push((d, s, kind));
            }
        }
        fwd.sort();
        fwd.dedup();
        rev.sort();
        rev.dedup();

        let (offsets, targets, edge_kinds) = pack_csr(nodes.len(), fwd);
        let (rev_offsets, rev_targets, _) = pack_csr(nodes.len(), rev);
        Ok(Self {
            nodes,
            offsets,
            targets,
            edge_kinds,
            rev_offsets,
            rev_targets,
        })
    }

    /// Outgoing neighbor CSR indices for `idx`.
    #[must_use]
    pub fn out_neighbors(&self, idx: u32) -> &[u32] {
        slice_row(&self.offsets, &self.targets, idx)
    }

    /// Incoming neighbor CSR indices for `idx`.
    #[must_use]
    pub fn in_neighbors(&self, idx: u32) -> &[u32] {
        slice_row(&self.rev_offsets, &self.rev_targets, idx)
    }

    /// Resolves a selector (`id` first, then unique `name`), failing closed if missing/ambiguous.
    pub fn find_node(&self, selector: &str) -> Result<u32> {
        let q = selector.trim();
        if let Some(pos) = self.nodes.iter().position(|n| n.id == q) {
            return u32::try_from(pos).map_err(Into::into);
        }
        let matches: Vec<usize> = self
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| (n.name == q).then_some(i))
            .collect();
        match matches.as_slice() {
            [only] => u32::try_from(*only).map_err(Into::into),
            [] => Err(SelectorError::NotFound {
                selector: q.to_owned(),
                suggestions: Vec::new(),
            }
            .into()),
            many => Err(SelectorError::Ambiguous {
                selector: q.to_owned(),
                candidates: many
                    .iter()
                    .take(10)
                    .map(|&i| {
                        let n = &self.nodes[i];
                        AmbiguousCandidate {
                            id: n.id.clone(),
                            path: n.path.clone(),
                            line: n.line,
                            qualname: n.name.clone(),
                            signature: String::new(),
                        }
                    })
                    .collect(),
            }
            .into()),
        }
    }
}

fn slice_row<'a>(offsets: &[usize], targets: &'a [u32], idx: u32) -> &'a [u32] {
    let i = idx as usize;
    offsets
        .get(i)
        .zip(offsets.get(i + 1))
        .map_or(&[], |(&s, &e)| &targets[s..e])
}

fn pack_csr(n: usize, edges: Vec<(u32, u32, String)>) -> (Vec<usize>, Vec<u32>, Vec<String>) {
    let mut offsets = vec![0usize; n + 1];
    let (mut targets, mut kinds) = (
        Vec::with_capacity(edges.len()),
        Vec::with_capacity(edges.len()),
    );
    for (src, dst, kind) in edges {
        offsets[src as usize + 1] += 1;
        targets.push(dst);
        kinds.push(kind);
    }
    for i in 0..n {
        offsets[i + 1] += offsets[i];
    }
    (offsets, targets, kinds)
}

fn parse_complexity(raw: &str) -> u32 {
    if !raw.contains("cognitive_complexity") {
        return 0;
    }
    serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .and_then(|v| v.get("cognitive_complexity")?.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0)
}
