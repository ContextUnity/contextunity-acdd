//! Bounded nominal polymorphic delta seeding and two-phase candidate hydration.

use super::super::invalidation::load_missing_old_facts;
use crate::db::writer::pipeline_session::PipelineDbSession;
use crate::languages;
use crate::models::{tags::NodeKind, Facts, Node, NodeDetailKey};
use crate::typed_facts::TypedFacts;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};

const TYPE_KEYS: &[&str] = &[
    NodeDetailKey::BASES,
    NodeDetailKey::IS_PUBLIC,
    NodeDetailKey::RESTRICTED_VISIBILITY,
];
const MEMBER_KEYS: &[&str] = &[
    NodeDetailKey::IS_STATIC,
    NodeDetailKey::IS_PUBLIC,
    NodeDetailKey::RESTRICTED_VISIBILITY,
    NodeDetailKey::IS_STUB,
    NodeDetailKey::IS_OVERLOAD,
    NodeDetailKey::SIGNATURE,
    NodeDetailKey::RETURN_TYPE,
    NodeDetailKey::PARAM_TYPES,
];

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
    let (mut changed_ids, mut resolved_bases) = (BTreeSet::new(), BTreeMap::new());
    for path in changed_paths {
        let old_t = old_modified_facts.get(path).or_else(|| fetched.get(path));
        let new_t = facts.get(path);
        let Some(ref_facts) = new_t.or(old_t).map(|t| &t.facts) else {
            continue;
        };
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
                for shape in old.get(key).into_iter().chain(new.get(key)) {
                    resolve_base_refs(path, ref_facts, shape, &mut resolved_bases);
                }
            }
        }
    }
    if changed_ids.is_empty() {
        return Ok(BTreeSet::new());
    }
    let mut resolved_hashes = BTreeSet::new();
    for (lang, refs) in &resolved_bases {
        resolved_hashes.extend(session.load_resolved_base_type_hashes(refs, lang)?);
    }
    let contract_hashes = session.load_nominal_contract_hashes(&changed_ids, &resolved_hashes)?;
    session.load_polymorphic_caller_owners(&contract_hashes)
}

pub(in crate::pipeline) fn polymorphic_candidate_files(
    session: &PipelineDbSession,
    facts: &BTreeMap<String, TypedFacts>,
    caller_reachable: &BTreeSet<String>,
    affected: &BTreeSet<String>,
) -> Result<BTreeSet<String>> {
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
    for typed in caller_reachable.iter().filter_map(|p| facts.get(p)) {
        for (id, shape) in type_shapes(&typed.facts) {
            if shape.names().any(|m| accessed.contains(m)) {
                base_ids.insert(id.to_owned());
            }
        }
    }
    session.load_nominal_candidate_files(&base_ids)
}
