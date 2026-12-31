//! Import-binding proven class ancestry and workspace framework conventions (`INV-CONVENTION-PROVEN-MATCH`).

use crate::languages::manifests::framework::override_pattern_matches;
use crate::models::{tags::EdgeKind, Reference};
use crate::semantic::typed_facts::{decode_facts, TypedFacts};
use crate::store::lattice::LatticeView;
use anyhow::Result;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

/// The `(path, project(facts))` of `local_facts` rows whose path `keep` admits; rows whose blob
/// fails to decode are skipped.
pub(crate) fn decode_local_facts_filtered<T: Send>(
    lattice: &dyn LatticeView,
    paths: Option<&[&str]>,
    keep: impl Fn(&str) -> bool,
    project: impl Fn(TypedFacts) -> T + Sync,
) -> Result<Vec<(String, T)>> {
    let blobs: Vec<(String, Vec<u8>)> = lattice
        .local_fact_blobs(paths)?
        .into_iter()
        .filter(|(path, _)| keep(path))
        .collect();
    Ok(blobs
        .into_par_iter()
        .filter_map(|(path, blob)| Some((path, project(decode_facts(&blob).ok()?)))) // allow-discard: skip corrupt fact blob
        .collect())
}

pub(crate) fn decode_local_facts<T: Send>(
    lattice: &dyn LatticeView,
    keep: impl Fn(&str) -> bool,
    project: impl Fn(TypedFacts) -> T + Sync,
) -> Result<Vec<(String, T)>> {
    decode_local_facts_filtered(lattice, None, keep, project)
}

/// Minimal class-node view consumed by [`ClassAncestry`] without coupling to `liveness`.
#[derive(Clone, Copy)]
pub(crate) struct AncestryNode<'a> {
    pub(crate) path: &'a str,
    pub(crate) name: &'a str,
    pub(crate) line: i64,
    pub(crate) bases_raw: Option<&'a str>,
    pub(crate) is_type: bool,
    pub(crate) has_decorators: bool,
}

#[derive(Default)]
pub(super) struct FileImportBindings {
    bindings: HashMap<String, Vec<String>>,
    dotted_modules: Vec<String>,
}

fn normalize_qualified(raw: &str) -> String {
    raw.trim().replace("::", ".").replace('/', ".")
}

fn split_head(expr: &str) -> (&str, &str) {
    match expr.find('.').into_iter().chain(expr.find("::")).min() {
        Some(i) if expr[i..].starts_with("::") => (&expr[..i], &expr[i + 2..]),
        Some(i) => (&expr[..i], &expr[i + 1..]),
        None => (expr, ""),
    }
}

pub(super) fn parse_raw_bases(raw: &str) -> Vec<&str> {
    raw.trim_matches(|c| matches!(c, '(' | ')' | '[' | ']' | ' '))
        .split(',')
        .filter_map(|p| p.split(['[', '=']).next())
        .map(str::trim)
        .filter(|b| !b.is_empty() && *b != "metaclass")
        .collect()
}

pub(super) fn collect_import_bindings(refs: &[Reference]) -> FileImportBindings {
    let mut out = FileImportBindings::default();
    for r in refs.iter().filter(|r| r.kind == EdgeKind::Imports.as_str()) {
        let expr = r.expression.trim();
        let module = r.module.as_deref().map(str::trim).filter(|m| !m.is_empty());
        let target = match module {
            Some(m) if expr.is_empty() || expr == m || expr == "*" => normalize_qualified(m),
            Some(m) => format!("{}.{}", normalize_qualified(m), normalize_qualified(expr)),
            None if !expr.is_empty() => normalize_qualified(expr),
            None => continue,
        };
        let alias = r.alias.as_deref().map(str::trim).filter(|a| !a.is_empty());
        let is_unaliased_dotted = target.contains('.')
            && module.is_some_and(|m| expr == m)
            && alias.is_none_or(|a| a == split_head(&target).0 && target != a);
        if is_unaliased_dotted {
            if !out.dotted_modules.contains(&target) {
                out.dotted_modules.push(target);
            }
        } else if let Some(a) = alias {
            out.bindings.entry(a.to_owned()).or_default().push(target);
        } else {
            let local = target.rsplit('.').next().unwrap_or(&target).to_owned();
            out.bindings.entry(local).or_default().push(target);
        }
    }
    out
}

pub(super) fn resolve_one_base(base: &str, fb: &FileImportBindings) -> Vec<String> {
    let ((head, rest), norm) = (split_head(base), normalize_qualified(base));
    let mut resolved = Vec::new();
    for target in fb
        .bindings
        .get(&norm)
        .or_else(|| fb.bindings.get(head))
        .into_iter()
        .flatten()
    {
        let full = if rest.is_empty() || *target == norm {
            target.clone()
        } else {
            format!("{target}.{}", normalize_qualified(rest))
        };
        if !resolved.contains(&full) {
            resolved.push(full);
        }
    }
    if resolved.is_empty()
        && fb
            .dotted_modules
            .iter()
            .any(|m| norm == *m || norm.starts_with(&format!("{m}.")))
    {
        resolved.push(norm);
    }
    resolved
}

fn resolve_direct_bases(
    nodes: &HashMap<i64, AncestryNode<'_>>,
    bindings: &HashMap<String, FileImportBindings>,
    workspace_bases: &HashMap<i64, HashSet<String>>,
) -> HashMap<i64, Vec<(String, String)>> {
    nodes
        .iter()
        .filter_map(|(&h, node)| {
            let (raw, fb) = (node.bases_raw?, bindings.get(node.path)?);
            let ws_bases = workspace_bases.get(&h);
            let pairs: Vec<(String, String)> = parse_raw_bases(raw)
                .into_iter()
                .filter(|b| {
                    let simple = b.rsplit(['.', ':']).next().unwrap_or(b);
                    !ws_bases.is_some_and(|names| names.contains(simple))
                })
                .flat_map(|b| {
                    resolve_one_base(b, fb)
                        .into_iter()
                        .map(move |q| (b.to_owned(), q))
                })
                .collect();
            (!pairs.is_empty()).then_some((h, pairs))
        })
        .collect()
}

fn collect_transitive_bases(
    start: i64,
    direct: &HashMap<i64, Vec<(String, String)>>,
    parents: &HashMap<i64, Vec<i64>>,
) -> Vec<String> {
    let (mut seen, mut stack, mut out) = (HashSet::new(), vec![start], Vec::new());
    while let Some(c) = stack.pop() {
        if !seen.insert(c) {
            continue;
        }
        for (_, b) in direct.get(&c).into_iter().flatten() {
            if !out.contains(b) {
                out.push(b.clone());
            }
        }
        stack.extend(parents.get(&c).into_iter().flatten().copied());
    }
    out
}

/// Transitive class ancestry proving external bases strictly via per-file import bindings.
pub(crate) struct ClassAncestry {
    proven_bases: HashMap<i64, Vec<String>>,
    workspace_bases: HashMap<i64, HashSet<String>>,
    direct_by_raw: HashMap<i64, Vec<(String, String)>>,
    file_bindings: HashMap<String, FileImportBindings>,
}

impl ClassAncestry {
    /// Builds proven external base sets using a single filtered `local_facts` scan.
    pub(crate) fn build(
        lattice: &dyn LatticeView,
        nodes: &HashMap<i64, AncestryNode<'_>>,
        inherit_edges: &[(i64, i64)],
        include_decorated: bool,
    ) -> Result<Self> {
        let (mut parents, mut workspace_bases): (
            HashMap<i64, Vec<i64>>,
            HashMap<i64, HashSet<String>>,
        ) = Default::default();
        for &(class, base) in inherit_edges {
            parents.entry(class).or_default().push(base);
            if let Some(bn) = nodes.get(&base) {
                workspace_bases
                    .entry(class)
                    .or_default()
                    .insert(bn.name.to_owned());
            }
        }
        let mut local_types: HashMap<(&str, &str), i64> = HashMap::new();
        for n in nodes.values().filter(|n| n.is_type) {
            local_types
                .entry((n.path, n.name))
                .and_modify(|l| *l = (*l).min(n.line))
                .or_insert(n.line);
        }
        for (&h, node) in nodes {
            if let Some(raw) = node.bases_raw {
                for b in parse_raw_bases(raw) {
                    if !b.contains('.')
                        && !b.contains("::")
                        && local_types
                            .get(&(node.path, b))
                            .is_some_and(|&def_line| def_line < node.line)
                    {
                        workspace_bases.entry(h).or_default().insert(b.to_owned());
                    }
                }
            }
        }
        let paths: HashSet<&str> = nodes
            .values()
            .filter(|n| n.bases_raw.is_some() || (include_decorated && n.has_decorators))
            .map(|n| n.path)
            .collect();
        let file_bindings: HashMap<String, FileImportBindings> = if paths.is_empty() {
            HashMap::new()
        } else {
            let path_refs: Vec<&str> = paths.iter().copied().collect();
            decode_local_facts_filtered(
                lattice,
                Some(&path_refs),
                |_| true,
                |t| collect_import_bindings(&t.facts.references),
            )?
            .into_iter()
            .collect()
        };
        let direct_by_raw = resolve_direct_bases(nodes, &file_bindings, &workspace_bases);
        let proven_bases = nodes
            .keys()
            .filter(|h| direct_by_raw.contains_key(h) || parents.contains_key(h))
            .filter_map(|&h| {
                let out = collect_transitive_bases(h, &direct_by_raw, &parents);
                (!out.is_empty()).then_some((h, out))
            })
            .collect();
        Ok(Self {
            proven_bases,
            workspace_bases,
            direct_by_raw,
            file_bindings,
        })
    }

    pub(crate) fn inherits_proven_base(&self, class_hash: i64, target_base: &str) -> bool {
        let target = normalize_qualified(target_base);
        self.proven_bases
            .get(&class_hash)
            .is_some_and(|bases| bases.iter().any(|b| b == &target))
    }

    pub(crate) fn has_workspace_base(&self, class_hash: i64, name: &str) -> bool {
        self.workspace_bases
            .get(&class_hash)
            .is_some_and(|names| names.contains(name))
    }
}

fn norm_set(raw: HashSet<String>) -> HashSet<String> {
    raw.into_iter().map(|b| normalize_qualified(&b)).collect()
}

/// Per-workspace framework rule inputs collected from enabled manifests.
#[derive(Default)]
pub(crate) struct WorkspaceConventions {
    pub(crate) modeled_bases: HashSet<String>,
    pub(crate) override_rules: Vec<(String, Vec<String>)>,
    pub(crate) member_rules: Vec<(String, Vec<String>)>,
    pub(crate) data_carrier_bases: HashSet<String>,
    pub(crate) data_carrier_decorators: HashSet<String>,
    pub(crate) per_file_name_bases: HashSet<String>,
    pub(crate) exported_entrypoints: HashSet<String>,
    pub(crate) test_drivers: Vec<String>,
}

/// Per-workspace framework conventions backed by import-proven [`ClassAncestry`].
pub(crate) struct FrameworkConventions {
    pub(crate) ancestry: ClassAncestry,
    workspaces: HashMap<String, WorkspaceConventions>,
}

impl FrameworkConventions {
    pub(crate) fn build(
        lattice: &dyn LatticeView,
        nodes: &HashMap<i64, AncestryNode<'_>>,
        inherit_edges: &[(i64, i64)],
        by_ws: HashMap<String, WorkspaceConventions>,
    ) -> Result<Self> {
        let include_decorated = by_ws
            .values()
            .any(|c| !c.data_carrier_decorators.is_empty());
        let ancestry = ClassAncestry::build(lattice, nodes, inherit_edges, include_decorated)?;
        let workspaces = by_ws
            .into_iter()
            .map(|(ws, mut c)| {
                c.modeled_bases = norm_set(c.modeled_bases);
                c.data_carrier_bases = norm_set(c.data_carrier_bases);
                c.data_carrier_decorators = norm_set(c.data_carrier_decorators);
                c.per_file_name_bases = norm_set(c.per_file_name_bases);
                c.override_rules = c
                    .override_rules
                    .into_iter()
                    .map(|(b, pats)| (normalize_qualified(&b), pats))
                    .collect();
                c.member_rules = c
                    .member_rules
                    .into_iter()
                    .map(|(b, members)| (normalize_qualified(&b), members))
                    .collect();
                (ws, c)
            })
            .collect();
        Ok(Self {
            ancestry,
            workspaces,
        })
    }

    fn inherits_any(&self, class_hash: i64, bases: &HashSet<String>) -> bool {
        bases
            .iter()
            .any(|b| self.ancestry.inherits_proven_base(class_hash, b))
    }

    pub(crate) fn is_modeled_raw_base(&self, ws: &str, class_hash: i64, raw_base: &str) -> bool {
        self.workspaces.get(ws).is_some_and(|c| {
            self.ancestry
                .direct_by_raw
                .get(&class_hash)
                .is_some_and(|pairs| {
                    pairs
                        .iter()
                        .any(|(raw, qual)| raw == raw_base && c.modeled_bases.contains(qual))
                })
        })
    }

    pub(crate) fn matches_override(&self, ws: &str, class_hash: i64, member: &str) -> bool {
        self.workspaces.get(ws).is_some_and(|c| {
            c.override_rules.iter().any(|(base, pats)| {
                self.ancestry.inherits_proven_base(class_hash, base)
                    && pats.iter().any(|p| override_pattern_matches(p, member))
            })
        })
    }

    pub(crate) fn matches_class_member(&self, ws: &str, class_hash: i64, member: &str) -> bool {
        self.workspaces.get(ws).is_some_and(|c| {
            c.member_rules.iter().any(|(base, members)| {
                self.ancestry.inherits_proven_base(class_hash, base)
                    && members.iter().any(|m| m == member)
            })
        })
    }

    pub(crate) fn is_data_carrier(
        &self,
        ws: &str,
        class_hash: i64,
        path: &str,
        decorators: &[String],
    ) -> bool {
        let Some(c) = self.workspaces.get(ws) else {
            return false;
        };
        if self.inherits_any(class_hash, &c.data_carrier_bases) {
            return true;
        }
        !c.data_carrier_decorators.is_empty()
            && self.ancestry.file_bindings.get(path).is_some_and(|fb| {
                decorators.iter().any(|d| {
                    let norm = d
                        .trim()
                        .trim_start_matches('@')
                        .split('(')
                        .next()
                        .unwrap_or("")
                        .trim();
                    resolve_one_base(norm, fb)
                        .iter()
                        .any(|q| c.data_carrier_decorators.contains(q))
                })
            })
    }

    pub(crate) fn is_per_file_name(&self, ws: &str, class_hash: i64) -> bool {
        self.workspaces
            .get(ws)
            .is_some_and(|c| self.inherits_any(class_hash, &c.per_file_name_bases))
    }

    pub(crate) fn is_exported_entrypoint(&self, ws: &str, name: &str, qualname: &str) -> bool {
        self.workspaces.get(ws).is_some_and(|c| {
            c.exported_entrypoints.contains(name) || c.exported_entrypoints.contains(qualname)
        })
    }

    pub(crate) fn test_drivers(&self, ws: &str) -> &[String] {
        self.workspaces
            .get(ws)
            .map_or(&[], |c| c.test_drivers.as_slice())
    }
}
