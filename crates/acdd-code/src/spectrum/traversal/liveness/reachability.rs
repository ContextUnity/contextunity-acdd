use super::graph::follows_contains;
use super::types::{
    EdgeStrength, Liveness, LivenessEdgeKind, RootReason, RootReasons, SeedClosure,
};
use crate::models::tags::CoverageStatus;
use crate::store::reader::sql::UNRESOLVED_DEPENDENCIES_SQL;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

pub(crate) struct DanglingCall {
    pub(crate) path: String,
    pub(crate) symbol: String,
    pub(crate) kind: String,
    pub(crate) resolution: String,
}

fn build_siblings_by_qualname(liveness: &Liveness) -> HashMap<(&str, &str), Vec<i64>> {
    let mut siblings_by_qualname: HashMap<(&str, &str), Vec<i64>> = HashMap::new();
    for &nh in &liveness.candidates {
        if let Some(node) = liveness.nodes.get(&nh).filter(|n| !n.qualname.is_empty()) {
            siblings_by_qualname
                .entry((node.path.as_str(), node.qualname.as_str()))
                .or_default()
                .push(nh);
        }
    }
    siblings_by_qualname
}

fn enqueue_qualname_siblings(
    liveness: &Liveness,
    siblings_by_qualname: &HashMap<(&str, &str), Vec<i64>>,
    (node_hash, parent_hash, next_dist, zero_cost): (i64, i64, usize, bool),
    dist: &mut HashMap<i64, usize>,
    parents: &mut HashMap<i64, i64>,
    queue: &mut VecDeque<(usize, i64)>,
) {
    let Some(node) = liveness.nodes.get(&node_hash) else {
        return;
    };
    let Some(siblings) = siblings_by_qualname.get(&(node.path.as_str(), node.qualname.as_str()))
    else {
        return;
    };
    for &sib in siblings {
        if dist.get(&sib).is_none_or(|&d| next_dist < d) {
            dist.insert(sib, next_dist);
            if sib != parent_hash {
                parents.insert(sib, parent_hash);
            }
            if zero_cost {
                queue.push_front((next_dist, sib));
            } else {
                queue.push_back((next_dist, sib));
            }
        }
    }
}

pub(super) fn compute_live_from(
    liveness: &Liveness,
    roots: &HashSet<i64>,
) -> (HashSet<i64>, HashMap<i64, i64>) {
    let siblings_by_qualname = build_siblings_by_qualname(liveness);
    let mut dist: HashMap<i64, usize> = roots.iter().map(|&r| (r, 0)).collect();
    let mut parents: HashMap<i64, i64> = HashMap::new();
    let mut queue: VecDeque<(usize, i64)> = roots.iter().map(|&r| (0, r)).collect();

    while let Some((du, u)) = queue.pop_front() {
        if dist.get(&u).is_some_and(|&best| du > best) {
            continue;
        }
        let follow_contains = liveness
            .nodes
            .get(&u)
            .is_some_and(|n| follows_contains(&n.kind));
        enqueue_qualname_siblings(
            liveness,
            &siblings_by_qualname,
            (u, u, du, true),
            &mut dist,
            &mut parents,
            &mut queue,
        );
        for edge in liveness.edges.get(&u).into_iter().flatten() {
            let follow = match edge.kind {
                LivenessEdgeKind::Calls | LivenessEdgeKind::References => true,
                LivenessEdgeKind::Contains => follow_contains,
                LivenessEdgeKind::Other => false,
            };
            if !follow {
                continue;
            }
            let v = edge.dst;
            let Some(v_node) = liveness.nodes.get(&v) else {
                continue;
            };
            let next_dist = du + 1;
            if !liveness.candidates.contains(&v) {
                enqueue_qualname_siblings(
                    liveness,
                    &siblings_by_qualname,
                    (v, u, next_dist, false),
                    &mut dist,
                    &mut parents,
                    &mut queue,
                );
            }
            if v_node.is_test_ctx {
                continue;
            }
            if dist.get(&v).is_none_or(|&d| next_dist < d) {
                dist.insert(v, next_dist);
                parents.insert(v, u);
                queue.push_back((next_dist, v));
            }
        }
    }

    (dist.into_keys().collect(), parents)
}

impl Liveness {
    /// Production-live vertices and BFS parent pointers after removing `excluded` root reasons.
    pub(crate) fn prod_live_excluding(
        &self,
        excluded: RootReasons,
    ) -> (HashSet<i64>, HashMap<i64, i64>) {
        if excluded.is_empty() {
            debug_assert!(self.roots.values().all(|r| !r.contains(RootReason::Export)));
        }
        let roots: HashSet<i64> = self
            .roots
            .iter()
            .filter_map(|(&h, &reasons)| (!reasons.without(excluded).is_empty()).then_some(h))
            .collect();
        compute_live_from(self, &roots)
    }

    /// Vertices reachable strictly from `RootReason::Entrypoint` roots and their parent pointers.
    pub(crate) fn entry_live(&self) -> (HashSet<i64>, HashMap<i64, i64>) {
        let roots: HashSet<i64> = self
            .roots
            .iter()
            .filter_map(|(&h, &reasons)| reasons.contains(RootReason::Entrypoint).then_some(h))
            .collect();
        compute_live_from(self, &roots)
    }

    /// Shortest entrypoint-to-`target` witness path using precomputed `entry_live` and `entry_parents`.
    pub(crate) fn witness_path(
        entry_live: &HashSet<i64>,
        entry_parents: &HashMap<i64, i64>,
        target: i64,
    ) -> Option<Vec<i64>> {
        if !entry_live.contains(&target) {
            return None;
        }
        let mut path = vec![target];
        let mut cur = target;
        while let Some(&parent) = entry_parents.get(&cur) {
            if path.contains(&parent) {
                break;
            }
            path.push(parent);
            cur = parent;
        }
        path.reverse();
        Some(path)
    }

    /// Every node hash reachable from any test node over `Calls | References | Contains(callable)` (including `Possible`).
    pub(crate) fn test_reachable_hashes(&self) -> HashSet<i64> {
        let mask = LivenessEdgeKind::mask_calls_or_refs() | LivenessEdgeKind::Contains.bit();
        let mut seen = HashSet::new();
        for (&seed, _) in self.nodes.iter().filter(|(_, n)| n.is_test_ctx) {
            self.reach_from_seed(seed, mask, true, None, None, &mut seen);
        }
        seen
    }

    /// Maps each test-reachable node in `filter` to its test callers.
    pub(crate) fn test_callers_for(&self, filter: &HashSet<i64>) -> HashMap<i64, Vec<i64>> {
        let mut callers_of: HashMap<i64, Vec<i64>> = HashMap::new();
        if filter.is_empty() {
            return callers_of;
        }
        let mask = LivenessEdgeKind::mask_calls_or_refs() | LivenessEdgeKind::Contains.bit();
        for (&seed, _) in self
            .nodes
            .iter()
            .filter(|(s, n)| n.is_test_ctx && self.edges.contains_key(s))
        {
            let mut local_seen = HashSet::new();
            for target in self
                .reach_from_seed(seed, mask, true, Some(filter), None, &mut local_seen)
                .reached
            {
                callers_of.entry(target).or_default().push(seed);
            }
        }
        callers_of
    }

    /// Single-seed closure over `kind_mask`; skips `Possible` (setting `has_possible`) unless `include_possible`.
    /// Stops expanding outgoing edges of any node whose path is in `stop_paths` (keeping that node in `reached`).
    pub(crate) fn reach_from_seed(
        &self,
        seed: i64,
        kind_mask: u8,
        include_possible: bool,
        filter: Option<&HashSet<i64>>,
        stop_paths: Option<&HashSet<String>>,
        seen: &mut HashSet<i64>,
    ) -> SeedClosure {
        let mut reached = Vec::new();
        let mut has_possible = false;
        let mut queue = VecDeque::from([seed]);
        let allowed = |nh: &i64| filter.is_none_or(|d| d.contains(nh));
        while let Some(u) = queue.pop_front() {
            if u != seed {
                reached.push(u);
            }
            let u_node = self.nodes.get(&u);
            if stop_paths.is_some_and(|paths| u_node.is_some_and(|n| paths.contains(&n.path))) {
                continue;
            }
            let follow_contains = u_node.is_some_and(|n| follows_contains(&n.kind));
            for edge in self.edges.get(&u).into_iter().flatten() {
                if edge.strength == EdgeStrength::Possible {
                    has_possible = true;
                    if !include_possible {
                        continue;
                    }
                }
                if (kind_mask & edge.kind.bit()) != 0
                    && (edge.kind != LivenessEdgeKind::Contains || follow_contains)
                    && edge.dst != seed
                    && allowed(&edge.dst)
                    && seen.insert(edge.dst)
                {
                    queue.push_back(edge.dst);
                }
            }
        }
        SeedClosure {
            reached,
            has_possible,
        }
    }
}

fn is_dangling_internal_symbol(
    symbol: &str,
    node_names: &HashSet<String>,
    module_names: &HashSet<String>,
) -> bool {
    let Some((syntax, relative)) = crate::languages::types::token_relative_any(symbol) else {
        return false;
    };
    let rest = relative.rest;
    if rest.is_empty()
        || symbol.contains('(')
        || symbol.contains('.')
        || symbol.contains('\n')
        || symbol.contains('\r')
        || symbol.contains(' ')
    {
        return false;
    }
    let segs: Vec<&str> = syntax.segments(rest).collect();
    let (Some(&first), Some(&last)) = (segs.first(), segs.last()) else {
        return false;
    };
    let is_lower_ident = |s: &str| {
        !s.is_empty()
            && s.as_bytes()[0].is_ascii_lowercase()
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    };
    if !is_lower_ident(first) || !is_lower_ident(last) {
        return false;
    }
    if segs
        .iter()
        .any(|s| s.as_bytes().first().is_some_and(u8::is_ascii_uppercase))
    {
        return false;
    }
    !node_names.contains(last) && !module_names.contains(last)
}

pub(crate) fn collect_dangling_calls(
    conn: &Connection,
    scope: &str,
    lower: &str,
    upper: &str,
    liveness: &Liveness,
) -> Result<Vec<DanglingCall>> {
    let rooted = crate::languages::types::token_relative_globs()
        .iter()
        .map(|glob| format!("d.symbol GLOB '{glob}'"))
        .collect::<Vec<_>>()
        .join(" OR ");
    if rooted.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT p.path, d.symbol, d.kind, d.resolution
         FROM {UNRESOLVED_DEPENDENCIES_SQL} d
         JOIN path_dictionary p ON p.path_id = d.owner_id
         WHERE d.resolution = '{unresolved}'
           AND (?1 = '' OR p.path = ?1 OR (p.path >= ?2 AND p.path < ?3))
           AND ({rooted})
           AND d.symbol NOT GLOB '*(*'
           AND d.symbol NOT GLOB '*.*'",
        unresolved = CoverageStatus::Unresolved.as_str(),
    ))?;
    let mut seen = BTreeSet::new();
    let mut rows = stmt.query(rusqlite::params![scope, lower, upper])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        let symbol: String = row.get(1)?;
        let kind: String = row.get(2)?;
        let resolution: String = row.get(3)?;
        if is_dangling_internal_symbol(&symbol, &liveness.node_names, &liveness.module_names) {
            seen.insert((path, symbol, kind, resolution));
        }
    }
    Ok(seen
        .into_iter()
        .map(|(path, symbol, kind, resolution)| DanglingCall {
            path,
            symbol,
            kind,
            resolution,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::super::types::{LivenessEdge, LivenessNode, RootReason, RootReasons};
    use super::*;
    use crate::store::schema::SCHEMA_DDL;

    fn mk(hash: i64, path: &str, kind: &str, q: &str, is_test_ctx: bool) -> LivenessNode {
        LivenessNode {
            hash,
            id: format!("n{hash}"),
            kind: kind.into(),
            name: q.into(),
            qualname: q.into(),
            path: path.into(),
            line: 1,
            end_line: 1,
            is_test_ctx,
            generated: false,
            language: "rust".into(),
            flags: Default::default(),
            bases_raw: None,
            syntax_bits: 0,
            exports_raw: Vec::new(),
        }
    }

    fn edge(dst: i64, kind: LivenessEdgeKind, strength: EdgeStrength) -> LivenessEdge {
        LivenessEdge {
            dst,
            kind,
            strength,
        }
    }

    #[test]
    fn witness_path_handles_non_candidate_siblings_cycles_and_test_plus_entry() {
        let nodes = [
            (1, mk(1, "src/main.rs", "function", "main", false)),
            (2, mk(2, "src/lib.rs", "function", "alias", false)),
            (3, mk(3, "src/lib.rs", "function", "alias", false)),
            (4, mk(4, "src/lib.rs", "function", "cyc_a", false)),
            (5, mk(5, "src/lib.rs", "function", "cyc_b", false)),
            (6, mk(6, "src/test.rs", "function", "t_fn", true)),
            (7, mk(7, "src/lib.rs", "function", "a", false)),
            (8, mk(8, "src/lib.rs", "function", "sib", false)),
            (9, mk(9, "src/lib.rs", "function", "sib", false)),
            (10, mk(10, "src/lib.rs", "constant", "outer_obj", false)),
            (11, mk(11, "src/lib.rs", "constant", "inner_obj", false)),
            (12, mk(12, "src/lib.rs", "function", "target_fn", false)),
            (13, mk(13, "src/lib.rs", "function", "export_only", false)),
            (
                14,
                mk(14, "src/lib.rs", "function", "entry_and_export", false),
            ),
            (
                15,
                mk(15, "src/lib.rs", "function", "possible_target", false),
            ),
        ]
        .into_iter()
        .collect();
        let edges = HashMap::from([
            (
                1,
                vec![
                    edge(2, LivenessEdgeKind::Calls, EdgeStrength::Proven),
                    edge(4, LivenessEdgeKind::Calls, EdgeStrength::Proven),
                    edge(7, LivenessEdgeKind::Calls, EdgeStrength::Proven),
                    edge(8, LivenessEdgeKind::Calls, EdgeStrength::Proven),
                    edge(10, LivenessEdgeKind::References, EdgeStrength::Proven),
                    edge(12, LivenessEdgeKind::Contains, EdgeStrength::Proven),
                ],
            ),
            (
                4,
                vec![edge(5, LivenessEdgeKind::Calls, EdgeStrength::Proven)],
            ),
            (
                5,
                vec![edge(4, LivenessEdgeKind::Calls, EdgeStrength::Proven)],
            ),
            (
                6,
                vec![edge(3, LivenessEdgeKind::Calls, EdgeStrength::Proven)],
            ),
            (
                7,
                vec![edge(9, LivenessEdgeKind::Calls, EdgeStrength::Proven)],
            ),
            (
                10,
                vec![edge(11, LivenessEdgeKind::References, EdgeStrength::Proven)],
            ),
            (
                11,
                vec![edge(12, LivenessEdgeKind::References, EdgeStrength::Proven)],
            ),
            (
                12,
                vec![edge(15, LivenessEdgeKind::Calls, EdgeStrength::Possible)],
            ),
        ]);
        let mut r1 = RootReasons::EMPTY;
        r1.insert(RootReason::Entrypoint);
        let mut r13 = RootReasons::EMPTY;
        r13.insert(RootReason::Export);
        let mut r14 = RootReasons::EMPTY;
        r14.insert(RootReason::Entrypoint);
        r14.insert(RootReason::Export);
        let liveness = Liveness {
            nodes,
            edges,
            candidates: HashSet::from([1, 3, 4, 5, 7, 8, 9, 12, 13, 14, 15]),
            roots: HashMap::from([(1, r1), (13, r13), (14, r14)]),
            node_names: HashSet::new(),
            module_names: HashSet::new(),
            enclosing: HashMap::new(),
            callable_roles: Default::default(),
            conventions: std::sync::Arc::new(
                crate::spectrum::traversal::framework_conventions::FrameworkConventions::build(
                    &Connection::open_in_memory().unwrap(),
                    &HashMap::new(),
                    &[],
                    HashMap::new(),
                )
                .unwrap(),
            ),
        };
        let (entry_live, entry_parents) = liveness.entry_live();
        assert_eq!(
            (
                Liveness::witness_path(&entry_live, &entry_parents, 3),
                Liveness::witness_path(&entry_live, &entry_parents, 5),
                Liveness::witness_path(&entry_live, &entry_parents, 6),
                Liveness::witness_path(&entry_live, &entry_parents, 9),
                entry_live.contains(&12),
            ),
            (
                Some(vec![1, 3]),
                Some(vec![1, 4, 5]),
                None,
                Some(vec![1, 8, 9]),
                true,
            )
        );
        let (excl_export, _) = liveness.prod_live_excluding(RootReasons::EXPORT);
        assert!(!excl_export.contains(&13));
        assert!(excl_export.contains(&14));

        let closure = liveness.reach_from_seed(
            10,
            LivenessEdgeKind::mask_calls_or_refs(),
            false,
            None,
            None,
            &mut HashSet::new(),
        );
        assert_eq!(closure.reached, vec![11, 12]);
        assert!(closure.has_possible);

        let stopped = liveness.reach_from_seed(
            10,
            LivenessEdgeKind::mask_calls_or_refs(),
            false,
            None,
            Some(&HashSet::from(["src/lib.rs".to_owned()])),
            &mut HashSet::new(),
        );
        assert!(stopped.reached.is_empty());
        assert!(!stopped.has_possible);

        let contains_only = liveness.reach_from_seed(
            1,
            LivenessEdgeKind::Calls.bit(),
            false,
            None,
            None,
            &mut HashSet::new(),
        );
        assert!(!contains_only.reached.contains(&10));
        assert!(!contains_only.reached.contains(&12));
    }

    #[test]
    fn sqlite_confidence_and_zero_occurrence_edges_excluded() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA_DDL).unwrap();
        conn.execute_batch(
            "INSERT INTO path_dictionary(path_id, path) VALUES (1, 'src/main.rs');
             INSERT INTO files(path, status, digest, size, language, is_test, generated, path_hash)
             VALUES ('src/main.rs', 'indexed', 'aa', 0, 'rust', 0, 0, 11);
             INSERT INTO coverage_evidence(evidence_id, evidence)
             VALUES (1, 'exact'), (2, 'heuristic'), (3, 'possible');
             INSERT INTO nodes(node_hash, id, kind, name, qualname, path_id, owner_path_id, line, end_line, language, generated, details, is_test)
             VALUES (1, 'main', 'function', 'main', 'main', 1, 1, 1, 2, 'rust', 0, '{}', 0),
                    (2, 'low_conf', 'function', 'low_conf', 'low_conf', 1, 1, 3, 4, 'rust', 0, '{}', 0),
                    (3, 'zero_occ', 'function', 'zero_occ', 'zero_occ', 1, 1, 5, 6, 'rust', 0, '{}', 0),
                    (4, 'poss_fn', 'function', 'poss_fn', 'poss_fn', 1, 1, 7, 8, 'rust', 0, '{}', 0),
                    (5, 'test_fn', 'function', 'test_fn', 'test_fn', 1, 1, 9, 10, 'rust', 0, '{}', 1),
                    (6, 'multi_callee', 'function', 'multi_callee', 'multi_callee', 1, 1, 11, 12, 'rust', 0, '{}', 0);
             INSERT INTO edges(src_hash, dst_hash, kind, path_id, line, evidence_id, confidence_id, occurrence_count)
             VALUES (1, 2, 'calls', 1, 1, 1, 2, 1),
                    (1, 3, 'calls', 1, 2, 1, 1, 0),
                    (1, 4, 'possible_calls', 1, 3, 1, 3, 1),
                    (5, 4, 'possible_calls', 1, 4, 1, 3, 1),
                    (1, 6, 'calls', 1, 5, 1, 1, 1),
                    (1, 6, 'references', 1, 6, 1, 1, 1);",
        )
        .unwrap();
        let liveness = Liveness::load(
            &conn,
            crate::languages::dependency_registry::DependencyRegistry::bundled_framework_rules(),
            &[],
        )
        .unwrap();
        let (live, _) = liveness.prod_live_excluding(RootReasons::EMPTY);
        assert!(live.contains(&1));
        assert!(!live.contains(&2));
        assert!(!live.contains(&3));
        assert!(liveness.test_reachable_hashes().contains(&4));
        assert_eq!(
            liveness.test_callers_for(&HashSet::from([4])).get(&4),
            Some(&vec![5])
        );
        let closure = liveness.reach_from_seed(
            1,
            LivenessEdgeKind::mask_calls_or_refs(),
            false,
            None,
            None,
            &mut HashSet::new(),
        );
        assert_eq!(closure.reached, vec![6]);
        assert!(closure.has_possible);
        let (_, fwd) = liveness.into_nodes_and_fwd();
        assert_eq!(fwd[&1].iter().filter(|&&d| d == 6).count(), 1);
    }
}
