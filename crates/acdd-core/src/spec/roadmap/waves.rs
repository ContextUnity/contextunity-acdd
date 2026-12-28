//! Topological wave layering, Tarjan SCC cycle extraction, unblocks counting, and scope-overlap analysis.

use super::types::{SpecInfo, SpecWavesOutput};
use crate::path_policy::scopes_overlap;
use crate::spec::types::{RoadmapSpecEntry, RoadmapTaskEntry};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

type KahnWavesResult = (
    BTreeMap<usize, Vec<String>>,
    BTreeMap<String, usize>,
    BTreeSet<String>,
);

pub(super) fn compute_unblocks_counts(
    specs_by_id: &BTreeMap<&str, &SpecInfo>,
    forward_spec_edges: &BTreeMap<String, BTreeSet<String>>,
) -> BTreeMap<String, (usize, usize)> {
    let mut unblocks_counts = BTreeMap::new();
    let enqueue_children =
        |node: &str, visited: &mut BTreeSet<String>, queue: &mut VecDeque<String>| {
            if let Some(children) = forward_spec_edges.get(node) {
                for c in children {
                    if specs_by_id.contains_key(c.as_str()) && visited.insert(c.clone()) {
                        queue.push_back(c.clone());
                    }
                }
            }
        };
    for &spec_id in specs_by_id.keys() {
        let mut visited = BTreeSet::new();
        visited.insert(spec_id.to_owned());
        let mut queue = VecDeque::new();
        enqueue_children(spec_id, &mut visited, &mut queue);
        while let Some(curr) = queue.pop_front() {
            enqueue_children(&curr, &mut visited, &mut queue);
        }
        let spec_count = visited.len().saturating_sub(1);
        let task_count: usize = visited
            .iter()
            .filter(|id| id.as_str() != spec_id)
            .filter_map(|id| specs_by_id.get(id.as_str()))
            .map(|s| s.doc.tasks.len())
            .sum();
        unblocks_counts.insert(spec_id.to_owned(), (spec_count, task_count));
    }
    unblocks_counts
}

pub(super) fn apply_spec_overlaps<'a>(
    entries: &mut [RoadmapSpecEntry],
    info: impl Fn(&RoadmapSpecEntry) -> Option<&'a SpecInfo>,
) {
    let n = entries.len();
    for i in 0..n {
        let mut overlaps = BTreeSet::new();
        let Some(globs_i) = info(&entries[i]).map(|s| &s.effective_globs) else {
            continue;
        };
        for (j, other) in entries.iter().enumerate() {
            if i == j {
                continue;
            }
            let Some(globs_j) = info(other).map(|s| &s.effective_globs) else {
                continue;
            };
            if !globs_i.is_empty() && !globs_j.is_empty() && scopes_overlap(globs_i, globs_j) {
                overlaps.insert(other.spec_id.clone());
            }
        }
        entries[i].set_scope_overlaps(
            overlaps
                .into_iter()
                .map(|id| id.as_str().to_owned())
                .collect(),
        );
    }
}

fn kahn_propagate_waves(
    ids: &[String],
    mut in_degree: BTreeMap<String, usize>,
    adj: &BTreeMap<String, Vec<String>>,
    mut node_wave: BTreeMap<String, usize>,
) -> KahnWavesResult {
    let mut queue: VecDeque<String> = in_degree
        .iter()
        .filter(|&(_, &deg)| deg == 0)
        .map(|(id, _)| id.clone())
        .collect();
    let mut waves_by_idx: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    let mut processed = BTreeSet::new();

    while let Some(u) = queue.pop_front() {
        processed.insert(u.clone());
        let w = node_wave[&u];
        waves_by_idx.entry(w).or_default().push(u.clone());
        if let Some(nexts) = adj.get(&u) {
            for v in nexts {
                let next_w = node_wave[v].max(w + 1);
                node_wave.insert(v.clone(), next_w);
                if let Some(d) = in_degree.get_mut(v) {
                    *d = d.saturating_sub(1);
                    if *d == 0 {
                        queue.push_back(v.clone());
                    }
                }
            }
        }
    }

    let remaining: BTreeSet<String> = ids
        .iter()
        .filter(|id| !processed.contains(id.as_str()))
        .cloned()
        .collect();
    (waves_by_idx, node_wave, remaining)
}

pub(super) fn compute_spec_waves(
    planned_ids: &[String],
    unsatisfied_blockers: &BTreeMap<String, BTreeSet<String>>,
    has_unsatisfied_external_blocker: &BTreeMap<String, bool>,
) -> SpecWavesOutput {
    let planned_set: BTreeSet<&str> = planned_ids.iter().map(String::as_str).collect();
    let mut in_degree: BTreeMap<String, usize> = BTreeMap::new();
    let mut adj: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut base_wave: BTreeMap<String, usize> = BTreeMap::new();

    for id in planned_ids {
        let mut deg = 0usize;
        let mut min_wave = usize::from(
            has_unsatisfied_external_blocker
                .get(id)
                .copied()
                .unwrap_or(false),
        );
        if let Some(blockers) = unsatisfied_blockers.get(id) {
            for b in blockers {
                if planned_set.contains(b.as_str()) {
                    deg += 1;
                    adj.entry(b.clone()).or_default().push(id.clone());
                } else {
                    // Any unsatisfied blocker outside `planned_ids` (in_progress, cancelled, etc.) keeps `id` out of Wave 0.
                    min_wave = min_wave.max(1);
                }
            }
        }
        in_degree.insert(id.clone(), deg);
        base_wave.insert(id.clone(), min_wave);
    }

    let (mut waves_by_idx, final_wave, remaining) =
        kahn_propagate_waves(planned_ids, in_degree, &adj, base_wave);
    let cycles = extract_true_cycles(&remaining, &adj);
    let cycle_members: BTreeSet<&str> = cycles.iter().flatten().map(String::as_str).collect();
    let non_cyclic: Vec<String> = remaining
        .iter()
        .filter(|id| !cycle_members.contains(id.as_str()))
        .cloned()
        .collect();
    if !non_cyclic.is_empty() {
        propagate_residual_non_cyclic(&non_cyclic, &adj, &final_wave, &mut waves_by_idx);
    }

    (waves_by_idx.into_iter().collect(), cycles)
}

fn propagate_residual_non_cyclic(
    non_cyclic: &[String],
    adj: &BTreeMap<String, Vec<String>>,
    final_wave: &BTreeMap<String, usize>,
    waves_by_idx: &mut BTreeMap<usize, Vec<String>>,
) {
    let non_cyclic_set: BTreeSet<&str> = non_cyclic.iter().map(String::as_str).collect();
    let mut res_in_deg: BTreeMap<String, usize> =
        non_cyclic.iter().map(|id| (id.clone(), 0usize)).collect();
    let mut res_adj: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let res_base_wave: BTreeMap<String, usize> = non_cyclic
        .iter()
        .map(|id| (id.clone(), final_wave.get(id).copied().unwrap_or(1).max(1)))
        .collect();
    for src in non_cyclic {
        if let Some(nexts) = adj.get(src) {
            for dst in nexts {
                if non_cyclic_set.contains(dst.as_str()) {
                    *res_in_deg.entry(dst.clone()).or_default() += 1;
                    res_adj.entry(src.clone()).or_default().push(dst.clone());
                }
            }
        }
    }
    let (res_waves, _, _) = kahn_propagate_waves(non_cyclic, res_in_deg, &res_adj, res_base_wave);
    for (w, ids) in res_waves {
        waves_by_idx.entry(w).or_default().extend(ids);
    }
}

fn extract_true_cycles(
    remaining: &BTreeSet<String>,
    adj: &BTreeMap<String, Vec<String>>,
) -> Vec<Vec<String>> {
    if remaining.is_empty() {
        return Vec::new();
    }
    struct Tarjan<'a> {
        remaining: &'a BTreeSet<String>,
        adj: &'a BTreeMap<String, Vec<String>>,
        index: usize,
        indices: BTreeMap<String, usize>,
        lowlink: BTreeMap<String, usize>,
        stack: Vec<String>,
        on_stack: BTreeSet<String>,
        cycles: Vec<Vec<String>>,
    }
    impl<'a> Tarjan<'a> {
        fn strongconnect(&mut self, v: &str) {
            let v_idx = self.index;
            self.index += 1;
            self.indices.insert(v.to_owned(), v_idx);
            self.lowlink.insert(v.to_owned(), v_idx);
            self.stack.push(v.to_owned());
            self.on_stack.insert(v.to_owned());

            let mut self_loop = false;
            for w in self.adj.get(v).into_iter().flatten() {
                if !self.remaining.contains(w) {
                    continue;
                }
                if w == v {
                    self_loop = true;
                }
                let candidate = if !self.indices.contains_key(w) {
                    self.strongconnect(w);
                    Some(self.lowlink[w])
                } else if self.on_stack.contains(w) {
                    Some(self.indices[w])
                } else {
                    None
                };
                if let Some(val) = candidate {
                    self.lowlink
                        .entry(v.to_owned())
                        .and_modify(|low_v| *low_v = (*low_v).min(val));
                }
            }

            if self.lowlink[v] == v_idx {
                self.pop_component(v, self_loop);
            }
        }

        fn pop_component(&mut self, root: &str, self_loop: bool) {
            let mut comp = Vec::new();
            while let Some(w) = self.stack.pop() {
                self.on_stack.remove(&w);
                let done = w == root;
                comp.push(w);
                if done {
                    break;
                }
            }
            if comp.len() > 1 || self_loop {
                comp.sort();
                self.cycles.push(comp);
            }
        }
    }

    let mut tarjan = Tarjan {
        remaining,
        adj,
        index: 0,
        indices: BTreeMap::new(),
        lowlink: BTreeMap::new(),
        stack: Vec::new(),
        on_stack: BTreeSet::new(),
        cycles: Vec::new(),
    };
    for v in remaining {
        if !tarjan.indices.contains_key(v) {
            tarjan.strongconnect(v);
        }
    }
    tarjan.cycles.sort();
    tarjan.cycles
}

pub(super) fn compute_task_waves(
    task_ids: &[String],
    unsatisfied_local: &BTreeMap<String, BTreeSet<String>>,
    has_unsatisfied_ext: &BTreeMap<String, bool>,
) -> BTreeMap<String, usize> {
    let mut in_deg: BTreeMap<String, usize> = BTreeMap::new();
    let mut adj: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut base_wave: BTreeMap<String, usize> = BTreeMap::new();
    for id in task_ids {
        let blockers = unsatisfied_local.get(id);
        in_deg.insert(id.clone(), blockers.map_or(0, BTreeSet::len));
        base_wave.insert(
            id.clone(),
            usize::from(has_unsatisfied_ext.get(id).copied().unwrap_or(false)),
        );
        if let Some(bs) = blockers {
            for b in bs {
                adj.entry(b.clone()).or_default().push(id.clone());
            }
        }
    }
    let (_, task_wave, _) = kahn_propagate_waves(task_ids, in_deg, &adj, base_wave);
    task_wave
}

pub(super) fn apply_task_overlaps(entries: &mut [RoadmapTaskEntry]) {
    let n = entries.len();
    for i in 0..n {
        let mut overlaps = BTreeSet::new();
        for (j, other) in entries.iter().enumerate() {
            if i == j || entries[i].wave != other.wave {
                continue;
            }
            if !entries[i].scope.is_empty()
                && !other.scope.is_empty()
                && scopes_overlap(&entries[i].scope, &other.scope)
            {
                overlaps.insert(other.task_ref.clone());
            }
        }
        entries[i].set_scope_overlaps(
            overlaps
                .into_iter()
                .map(|id| id.as_str().to_owned())
                .collect(),
        );
    }
}

#[cfg(test)]
mod roadmap_graph_tests {
    use super::*;
    use std::path::PathBuf;

    fn blockers(rows: &[(&str, &[&str])]) -> BTreeMap<String, BTreeSet<String>> {
        rows.iter()
            .map(|(id, deps)| {
                (
                    (*id).to_owned(),
                    deps.iter().map(|dep| (*dep).to_owned()).collect(),
                )
            })
            .collect()
    }

    fn spec_info(id: &str, task_count: usize) -> SpecInfo {
        let tasks = (1..=task_count)
            .map(|index| {
                format!(
                    "### task: T-{index:02}\n```yaml\ntask_ref: T-{index:02}\nscope: [src/{id}/{index}/**]\nacceptance_criteria: [done]\n```\n"
                )
            })
            .collect::<String>();
        let doc = crate::spec::document::parse_spec(&format!(
            "---\nid: {id}\ntitle: {id}\nstatus: planned\n---\n{tasks}"
        ))
        .unwrap();
        SpecInfo {
            spec_id: crate::contracts::ids::SpecId::new(id).unwrap(),
            effective_spec: "milestones".to_owned(),
            roadmap_visible: true,
            path: format!("docs/milestones/{id}.md"),
            doc,
            checkout: PathBuf::new(),
            effective_globs: Vec::new(),
            is_archived: false,
            source_worktree: None,
            divergence: Vec::new(),
        }
    }

    #[test]
    fn pure_roadmap_graph_matrix() {
        struct Case {
            ids: Vec<&'static str>,
            blockers: Vec<(&'static str, Vec<&'static str>)>,
            external: Vec<&'static str>,
            waves: Vec<(usize, Vec<&'static str>)>,
            cycles: Vec<Vec<&'static str>>,
        }

        let cases = [
            Case {
                ids: vec!["A", "B", "C"],
                blockers: vec![("B", vec!["A"]), ("C", vec!["B"])],
                external: Vec::new(),
                waves: vec![(0, vec!["A"]), (1, vec!["B"]), (2, vec!["C"])],
                cycles: Vec::new(),
            },
            Case {
                ids: vec!["A", "B"],
                blockers: Vec::new(),
                external: vec!["B"],
                waves: vec![(0, vec!["A"]), (1, vec!["B"])],
                cycles: Vec::new(),
            },
            Case {
                ids: vec!["A", "C1", "C2", "D", "MIX-B", "MIX-1", "SELF"],
                blockers: vec![
                    ("C1", vec!["C2"]),
                    ("C2", vec!["C1"]),
                    ("D", vec!["C1"]),
                    ("MIX-B", vec!["A"]),
                    ("MIX-1", vec!["MIX-B", "C1"]),
                    ("SELF", vec!["SELF"]),
                ],
                external: Vec::new(),
                waves: vec![(0, vec!["A"]), (1, vec!["MIX-B", "D"]), (2, vec!["MIX-1"])],
                cycles: vec![vec!["C1", "C2"], vec!["SELF"]],
            },
        ];

        for case in cases {
            let ids: Vec<String> = case.ids.iter().map(|s| (*s).to_owned()).collect();
            let blocker_map = blockers(
                &case
                    .blockers
                    .iter()
                    .map(|(k, v)| (*k, v.as_slice()))
                    .collect::<Vec<_>>(),
            );
            let external_map: BTreeMap<String, bool> = case
                .external
                .iter()
                .map(|id| ((*id).to_owned(), true))
                .collect();
            let (waves, cycles) = compute_spec_waves(&ids, &blocker_map, &external_map);
            let actual_waves: Vec<(usize, Vec<String>)> = waves
                .into_iter()
                .map(|(w, mut list)| {
                    list.sort();
                    (w, list)
                })
                .collect();
            let expected_waves: Vec<(usize, Vec<String>)> = case
                .waves
                .into_iter()
                .map(|(w, list)| {
                    let mut sorted: Vec<String> = list.into_iter().map(str::to_owned).collect();
                    sorted.sort();
                    (w, sorted)
                })
                .collect();
            let expected_cycles: Vec<Vec<String>> = case
                .cycles
                .into_iter()
                .map(|list| list.into_iter().map(str::to_owned).collect())
                .collect();
            assert_eq!(actual_waves, expected_waves);
            assert_eq!(cycles, expected_cycles);
        }

        let specs = BTreeMap::from([
            ("A".to_owned(), spec_info("A", 1)),
            ("B".to_owned(), spec_info("B", 2)),
            ("C".to_owned(), spec_info("C", 3)),
        ]);
        let forward = blockers(&[("A", &["B", "C"]), ("B", &["C"])]);
        let spec_refs: BTreeMap<&str, &SpecInfo> =
            specs.iter().map(|(k, v)| (k.as_str(), v)).collect();
        let counts = compute_unblocks_counts(&spec_refs, &forward);
        assert_eq!(counts["A"], (2, 5));
        assert_eq!(counts["B"], (1, 3));
        assert_eq!(counts["C"], (0, 0));

        let task_ids = vec!["T-01".to_owned(), "T-02".to_owned(), "T-03".to_owned()];
        let task_waves = compute_task_waves(
            &task_ids,
            &blockers(&[("T-03", &["T-01"])]),
            &BTreeMap::from([("T-02".to_owned(), true)]),
        );
        assert_eq!(task_waves["T-01"], 0);
        assert_eq!(task_waves["T-02"], 1);
        assert_eq!(task_waves["T-03"], 1);

        let mut tasks = vec![
            RoadmapTaskEntry {
                task_ref: "T-01".to_owned(),
                target: None,
                status: "ready".to_owned(),
                wave: 0,
                depends_on: Vec::new(),
                blocks: Vec::new(),
                scope: vec!["src/a/**".to_owned()],
                scope_overlaps: Vec::new(),
                active_gates: Vec::new(),
            },
            RoadmapTaskEntry {
                task_ref: "T-02".to_owned(),
                target: None,
                status: "ready".to_owned(),
                wave: 0,
                depends_on: Vec::new(),
                blocks: Vec::new(),
                scope: vec!["src/a/mod.rs".to_owned()],
                scope_overlaps: Vec::new(),
                active_gates: Vec::new(),
            },
            RoadmapTaskEntry {
                task_ref: "T-03".to_owned(),
                target: None,
                status: "planned".to_owned(),
                wave: 1,
                depends_on: Vec::new(),
                blocks: Vec::new(),
                scope: vec!["src/a/**".to_owned()],
                scope_overlaps: Vec::new(),
                active_gates: Vec::new(),
            },
        ];
        apply_task_overlaps(&mut tasks);
        assert_eq!(tasks[0].scope_overlaps, vec!["T-02"]);
        assert_eq!(tasks[1].scope_overlaps, vec!["T-01"]);
        assert!(tasks[2].scope_overlaps.is_empty());
    }
}
