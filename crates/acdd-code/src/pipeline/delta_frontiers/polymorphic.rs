//! Bounded nominal polymorphic delta seeding and two-phase candidate hydration.

use super::super::invalidation::load_missing_old_facts;
use crate::languages;
use crate::linker::profile::ProfileLinker;
use crate::models::{tags::NodeKind, Facts, Node, NodeDetailKey};
use crate::semantic::typed_facts::TypedFacts;
use crate::store::writer::pipeline_session::PipelineDbSession;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};

const TYPE_KEYS: &[&str] = &[
    NodeDetailKey::BASES,
    NodeDetailKey::IS_PUBLIC,
    NodeDetailKey::RESTRICTED_VISIBILITY,
    NodeDetailKey::HAS_UNMODELED_SIGNATURES,
];
const MEMBER_KEYS: &[&str] = &[
    NodeDetailKey::IS_STATIC,
    NodeDetailKey::IS_PUBLIC,
    NodeDetailKey::RESTRICTED_VISIBILITY,
    NodeDetailKey::IS_STUB,
    NodeDetailKey::IS_OVERLOAD,
    NodeDetailKey::IS_OPTIONAL,
    NodeDetailKey::SIGNATURE,
    NodeDetailKey::RETURN_TYPE,
    NodeDetailKey::PARAM_TYPES,
];
const IS_OPTIONAL_IDX: usize = 5;

fn is_optional_sig((_, _, keys): &MemberSig) -> bool {
    keys.get(IS_OPTIONAL_IDX).and_then(Option::as_deref) == Some("true")
}

fn shape_keys(n: &Node, keys: &[&str]) -> Vec<Option<String>> {
    keys.iter()
        .map(|k| n.detail_get(k).map(ToString::to_string))
        .collect()
}

type MemberSig = (NodeKind, bool, Vec<Option<String>>);
type TypeHeader<'a> = (
    NodeKind,
    bool,
    Vec<Option<String>>,
    BTreeSet<(&'a str, &'a str)>,
);
type RefsAndMutations<'a> = (
    BTreeMap<&'a str, BTreeSet<(&'a str, &'a str)>>,
    BTreeMap<&'a str, BTreeSet<&'a str>>,
);

#[derive(PartialEq, Eq)]
struct PolyTypeShape<'a> {
    language: &'a str,
    header: TypeHeader<'a>,
    bindings: BTreeSet<&'a str>,
    mutated: BTreeSet<&'a str>,
    members: BTreeMap<&'a str, BTreeSet<MemberSig>>,
}

impl<'a> PolyTypeShape<'a> {
    fn names(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.members
            .keys()
            .copied()
            .chain(self.bindings.iter().copied())
            .chain(self.mutated.iter().copied())
    }
}

fn collect_refs_and_mutations<'a>(
    facts: &'a Facts,
    by_id: &std::collections::HashMap<&str, &'a Node>,
) -> RefsAndMutations<'a> {
    let mut refs: BTreeMap<&str, BTreeSet<(&str, &str)>> = BTreeMap::new();
    let mut mutated: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for r in &facts.references {
        if matches!(r.kind.as_str(), "inherits" | "implements" | "metaclass") {
            refs.entry(r.source.as_str())
                .or_default()
                .insert((r.kind.as_str(), r.expression.as_str()));
        } else if r.kind == "mutates" {
            if let Some(((head, tail), owner)) = r
                .expression
                .split_once('.')
                .zip(by_id.get(r.source.as_str()))
            {
                if languages::by_id(owner.language.as_str())
                    .is_some_and(|p| p.receiver(head, owner))
                {
                    mutated
                        .entry(owner.id.as_str())
                        .or_default()
                        .insert(tail.split('.').next().unwrap_or(tail));
                }
            }
        }
    }
    (refs, mutated)
}

fn type_shapes(facts: &Facts) -> BTreeMap<&str, PolyTypeShape<'_>> {
    let by_id: std::collections::HashMap<_, _> =
        facts.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let (mut refs, mutated) = collect_refs_and_mutations(facts, &by_id);
    let mut shapes: BTreeMap<_, _> = facts
        .nodes
        .iter()
        .filter(|n| matches!(n.kind, NodeKind::Class | NodeKind::Interface))
        .map(|n| {
            let r = refs.remove(n.id.as_str()).unwrap_or_default();
            (
                n.id.as_str(),
                PolyTypeShape {
                    language: n.language.as_str(),
                    header: (n.kind, n.is_test, shape_keys(n, TYPE_KEYS), r),
                    bindings: n.binding_names().collect(),
                    mutated: BTreeSet::new(),
                    members: BTreeMap::new(),
                },
            )
        })
        .collect();
    for e in facts.edges.iter().filter(|e| e.kind == "contains") {
        let Some(shape) = shapes.get_mut(e.src.as_str()) else {
            continue;
        };
        if let Some(attrs) = mutated.get(e.dst.as_str()) {
            shape.mutated.extend(attrs.iter().copied());
        }
        if let Some(m) = by_id.get(e.dst.as_str()).filter(|m| {
            matches!(
                m.kind,
                NodeKind::Method
                    | NodeKind::Function
                    | NodeKind::Field
                    | NodeKind::Property
                    | NodeKind::Variable
            )
        }) {
            shape.members.entry(m.name.as_str()).or_default().insert((
                m.kind,
                m.is_test,
                shape_keys(m, MEMBER_KEYS),
            ));
        }
    }
    shapes
}

fn resolve_base_refs(
    path: &str,
    facts: &Facts,
    shape: &PolyTypeShape<'_>,
    out: &mut BTreeMap<String, BTreeSet<(String, String)>>,
) {
    let Some(profile) = languages::by_id(shape.language) else {
        return;
    };
    let entry = out.entry(shape.language.to_owned()).or_default();
    for (_, expr) in &shape.header.3 {
        let expr = expr.split('[').next().unwrap_or(expr);
        let (head, tail) = expr.split_once('.').unwrap_or((expr, ""));
        for imp in facts
            .references
            .iter()
            .filter(|r| r.kind == "imports" && r.alias.as_deref().unwrap_or(&r.expression) == head)
        {
            let module = imp.module.as_deref().unwrap_or(&imp.expression);
            let sym = if !tail.is_empty() {
                tail.rsplit('.').next().unwrap_or(tail)
            } else if imp.expression == "*" || imp.expression == module {
                head
            } else {
                imp.expression.as_str()
            };
            if let Some(norm) = profile.normalize_import_with_root(None, path, module) {
                entry.insert((norm.namespace, sym.to_owned()));
            }
        }
    }
}

fn structural_contract_hashes(
    session: &PipelineDbSession,
    changed_members: &BTreeSet<String>,
    changed_langs: &BTreeSet<String>,
    facts: &BTreeMap<String, TypedFacts>,
) -> Result<BTreeSet<i64>> {
    let mut out = BTreeSet::new();
    for lang in changed_langs {
        let Some(profile) = languages::by_id(lang) else {
            continue;
        };
        let Some(prefilter) = profile.linker().structural_contract_prefilter() else {
            continue;
        };
        let filtered: BTreeSet<String> = changed_members
            .iter()
            .filter(|m| profile.linker().is_structural_member(m))
            .cloned()
            .collect();
        let candidates = session.load_structural_contract_candidates(
            &filtered,
            lang,
            prefilter.node_kinds,
            prefilter.ref_token,
        )?;
        if candidates.is_empty() {
            continue;
        }
        let cand_paths: BTreeSet<String> = candidates.iter().map(|(p, _, _)| p.clone()).collect();
        let loaded = load_missing_old_facts(session, &cand_paths, facts)?;
        for (path, id, hash) in candidates {
            let Some(tf) = facts.get(&path).or_else(|| loaded.get(&path)) else {
                continue;
            };
            if tf
                .facts
                .nodes
                .iter()
                .any(|n| n.id == id && profile.linker().is_structural_contract(&path, &tf.facts, n))
            {
                out.insert(hash);
            }
        }
    }
    Ok(out)
}

type BaseRefMap = BTreeMap<String, BTreeSet<(String, String)>>;

fn load_base_hashes(session: &PipelineDbSession, refs: &BaseRefMap) -> Result<BTreeSet<i64>> {
    let mut out = BTreeSet::new();
    for (lang, r) in refs {
        out.extend(session.load_resolved_base_type_hashes(r, lang)?);
    }
    Ok(out)
}

fn collect_side_change(
    path: &str,
    tf: Option<&TypedFacts>,
    shape: Option<&PolyTypeShape<'_>>,
    hdr: bool,
    refs: &mut (BaseRefMap, BaseRefMap),
    changed: &mut (BTreeSet<String>, BTreeSet<String>),
) {
    let (Some(tf), Some(shape)) = (tf, shape) else {
        return;
    };
    resolve_base_refs(path, &tf.facts, shape, &mut refs.0);
    if hdr {
        resolve_base_refs(path, &tf.facts, shape, &mut refs.1);
        if let Some(m) = tf.facts.nodes.iter().find(|n| n.kind == NodeKind::Module) {
            let local = shape
                .header
                .3
                .iter()
                .map(|(_, e)| e.split('[').next().unwrap_or(e))
                .filter(|n| !n.contains('.') && tf.facts.nodes.iter().any(|x| x.name == *n));
            refs.1
                .entry(shape.language.to_owned())
                .or_default()
                .extend(local.map(|n| (m.qualname.clone(), n.to_owned())));
        }
    }
    changed.0.insert(shape.language.to_owned());
    changed.1.extend(shape.names().map(str::to_owned));
}

pub(super) fn polymorphic_caller_owners(
    session: &PipelineDbSession,
    changed_paths: &BTreeSet<String>,
    facts: &BTreeMap<String, TypedFacts>,
    old_modified_facts: &BTreeMap<String, TypedFacts>,
) -> Result<BTreeSet<String>> {
    if changed_paths.is_empty() {
        return Ok(BTreeSet::new());
    }
    let fetched = load_missing_old_facts(session, changed_paths, old_modified_facts)?;
    let mut changed_ids = BTreeSet::new();
    let mut refs = (BaseRefMap::new(), BaseRefMap::new());
    let mut changed = (BTreeSet::new(), BTreeSet::new());
    for path in changed_paths {
        let old_t = old_modified_facts.get(path).or_else(|| fetched.get(path));
        let new_t = facts.get(path);
        let old = old_t.map(|t| type_shapes(&t.facts)).unwrap_or_default();
        let new = new_t.map(|t| type_shapes(&t.facts)).unwrap_or_default();
        for key in old
            .keys()
            .chain(new.keys())
            .copied()
            .collect::<BTreeSet<_>>()
        {
            if old.get(key) != new.get(key) {
                changed_ids.insert(key.to_owned());
                let hdr = old.get(key).map(|s| &s.header) != new.get(key).map(|s| &s.header);
                for (tf, shape) in [(old_t, old.get(key)), (new_t, new.get(key))] {
                    collect_side_change(path, tf, shape, hdr, &mut refs, &mut changed);
                }
            }
        }
    }
    if changed_ids.is_empty() {
        return Ok(BTreeSet::new());
    }
    let resolved_hashes = load_base_hashes(session, &refs.0)?;
    let header_base_hashes = load_base_hashes(session, &refs.1)?;
    changed
        .1
        .extend(session.load_ancestor_member_names(&header_base_hashes)?);
    let mut contract_hashes =
        session.load_nominal_contract_hashes(&changed_ids, &resolved_hashes)?;
    contract_hashes.extend(structural_contract_hashes(
        session, &changed.1, &changed.0, facts,
    )?);
    session.load_polymorphic_caller_owners(&contract_hashes)
}

type ContractShape = (
    String,
    BTreeSet<String>,
    BTreeSet<String>,
    BTreeSet<String>,
    Vec<String>,
);

fn bind_contract_bases(
    pending: Vec<(String, String, BaseRefMap)>,
    shapes: &mut BTreeMap<String, ContractShape>,
    by_file: &BTreeMap<(String, String), String>,
    by_mod: &BTreeMap<String, Vec<(String, String)>>,
) {
    for (id, path, refs) in pending {
        let Some((lang, _, _, _, bases)) = shapes.get_mut(&id) else {
            continue;
        };
        let mut resolved: Vec<String> = bases
            .iter()
            .filter(|e| !e.contains('.'))
            .filter_map(|e| by_file.get(&(path.clone(), e.clone())).cloned())
            .collect();
        for (ns, sym) in refs.get(lang.as_str()).into_iter().flatten() {
            let norm_ns = ns.replace('/', ".");
            resolved.extend(
                by_mod
                    .get(sym.as_str())
                    .into_iter()
                    .flatten()
                    .filter(|(m, _)| m == &norm_ns || m.ends_with(&format!(".{norm_ns}")))
                    .map(|(_, t)| t.clone()),
            );
        }
        *bases = resolved;
    }
}

fn collect_contract_member_sets(
    id: &str,
    shapes: &BTreeMap<String, ContractShape>,
    sets: &mut (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>),
    visited: &mut BTreeSet<String>,
) {
    if !visited.insert(id.to_owned()) {
        return;
    }
    let Some((_, callables, required, all, bases)) = shapes.get(id) else {
        return;
    };
    sets.0.extend(callables.iter().cloned());
    sets.1.extend(required.iter().cloned());
    sets.2.extend(all.iter().cloned());
    for target in bases {
        collect_contract_member_sets(target, shapes, sets, visited);
    }
}

fn build_contract_shape(
    shape: &PolyTypeShape<'_>,
    profile: &dyn languages::LanguageProfile,
) -> ContractShape {
    let linker = profile.linker();
    let is_req = |m: &&str| {
        shape
            .members
            .get(m)
            .is_none_or(|sigs| !sigs.iter().all(is_optional_sig))
    };
    let callables = shape
        .members
        .iter()
        .filter(|(m, sigs)| {
            linker.is_structural_member(m)
                && !sigs.iter().all(is_optional_sig)
                && sigs
                    .iter()
                    .any(|(k, ..)| matches!(k, NodeKind::Method | NodeKind::Function))
        })
        .map(|(m, _)| (*m).to_owned())
        .collect();
    let all_names = shape
        .names()
        .filter(|m| linker.is_structural_member(m))
        .map(str::to_owned)
        .collect();
    let req_names = shape
        .names()
        .filter(|m| linker.is_structural_member(m) && is_req(m))
        .map(str::to_owned)
        .collect();
    let bases = shape
        .header
        .3
        .iter()
        .map(|(_, expr)| expr.split('[').next().unwrap_or(expr).to_owned())
        .collect();
    (
        shape.language.to_owned(),
        callables,
        req_names,
        all_names,
        bases,
    )
}

fn build_structural_queries(
    struct_contracts: Vec<(String, String)>,
    all_shapes: &BTreeMap<String, ContractShape>,
    accessed: &BTreeSet<String>,
    base_ids: &mut BTreeSet<String>,
) -> Vec<(String, BTreeSet<String>, BTreeSet<String>)> {
    let mut out = Vec::new();
    for (id, lang) in struct_contracts {
        let mut sets = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        collect_contract_member_sets(&id, all_shapes, &mut sets, &mut BTreeSet::new());
        if sets.2.iter().any(|m| accessed.contains(m)) {
            base_ids.insert(id);
            if !sets.1.is_empty() {
                out.push((lang, sets.0, sets.1));
            }
        }
    }
    out
}

pub(in crate::pipeline) fn polymorphic_candidate_files(
    session: &PipelineDbSession,
    facts: &BTreeMap<String, TypedFacts>,
    caller_reachable: &BTreeSet<String>,
    affected: &BTreeSet<String>,
) -> Result<BTreeSet<String>> {
    crate::linker::ensure_profile_linker_dispatch();
    let accessed: BTreeSet<String> = affected
        .iter()
        .filter_map(|p| facts.get(p))
        .flat_map(|t| t.facts.references.iter())
        .filter(|r| matches!(r.kind.as_str(), "calls" | "references"))
        .flat_map(|r| {
            let tail = r.expression.rsplit('.').next().map(str::to_owned);
            std::iter::once(r.expression.clone()).chain(tail)
        })
        .collect();
    if accessed.is_empty() {
        return Ok(BTreeSet::new());
    }
    let mut base_ids = BTreeSet::new();
    let mut all_shapes: BTreeMap<String, ContractShape> = BTreeMap::new();
    let mut by_file: BTreeMap<(String, String), String> = BTreeMap::new();
    let mut by_mod: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut pending_refs: Vec<(String, String, BaseRefMap)> = Vec::new();
    let mut struct_contracts: Vec<(String, String)> = Vec::new();
    for path in caller_reachable {
        let Some(typed) = facts.get(path) else {
            continue;
        };
        let mod_qual = typed
            .facts
            .nodes
            .iter()
            .find(|n| n.kind == NodeKind::Module)
            .map(|n| n.qualname.replace('/', "."))
            .unwrap_or_default();
        let by_id: std::collections::HashMap<_, _> = typed
            .facts
            .nodes
            .iter()
            .map(|n| (n.id.as_str(), n))
            .collect();
        for (id, shape) in type_shapes(&typed.facts) {
            let Some(profile) = languages::by_id(shape.language) else {
                continue;
            };
            let mut refs = BTreeMap::new();
            resolve_base_refs(path, &typed.facts, &shape, &mut refs);
            pending_refs.push((id.to_owned(), path.clone(), refs));
            all_shapes.insert(id.to_owned(), build_contract_shape(&shape, profile));
            if let Some(node) = by_id.get(id) {
                by_file.insert((path.clone(), node.name.clone()), id.to_owned());
                by_mod
                    .entry(node.name.clone())
                    .or_default()
                    .push((mod_qual.clone(), id.to_owned()));
                if profile
                    .linker()
                    .is_structural_contract(path, &typed.facts, node)
                {
                    struct_contracts.push((id.to_owned(), shape.language.to_owned()));
                }
            }
            if shape.names().any(|m| accessed.contains(m)) {
                base_ids.insert(id.to_owned());
            }
        }
    }
    bind_contract_bases(pending_refs, &mut all_shapes, &by_file, &by_mod);
    let struct_queries =
        build_structural_queries(struct_contracts, &all_shapes, &accessed, &mut base_ids);
    let mut files = session.load_nominal_candidate_files(&base_ids)?;
    if !struct_queries.is_empty() {
        files.extend(session.load_structural_candidate_files(&struct_queries)?);
    }
    Ok(files)
}
