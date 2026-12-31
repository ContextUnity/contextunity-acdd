use crate::linker::model::structural::{
    match_structural_implementors, CandidateMemberKind, MemberRequirement, StructuralCandidate,
    StructuralContract,
};
use crate::models::{details::NodeDetailKey, tags::NodeKind, Node};
use hashbrown::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub(crate) enum Base<'a> {
    Local(&'a str),
    External(String, &'a str, usize),
    Unknown,
}

impl PartialEq for Base<'_> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Local(left), Self::Local(right)) => left == right,
            (Self::External(left, ..), Self::External(right, ..)) => left == right,
            (Self::Unknown, Self::Unknown) => true,
            _ => false,
        }
    }
}
impl Eq for Base<'_> {}

#[derive(Clone, Copy)]
pub(crate) enum PythonReceiverMember<'a> {
    Local(&'a Node),
    External(
        &'a str,
        usize,
        Option<&'a str>,
        Option<(
            &'a str,
            &'a crate::languages::manifests::ClassHierarchyReceiverRule,
        )>,
    ),
    /// An unindexed base may declare the member.
    Open,
    Ambiguous,
    Unknown,
}

pub(super) fn is_python_stub_or_overload(node: &Node) -> bool {
    node.detail_entry(NodeDetailKey::IS_STUB)
        .as_bool()
        .unwrap_or(false)
        || node
            .detail_entry(NodeDetailKey::IS_OVERLOAD)
            .as_bool()
            .unwrap_or(false)
}

/// Marker and structural Python bases whose runtime MRO entries do not shadow concrete mixin methods.
pub(super) fn is_non_shadowing_marker_base(key: &str) -> bool {
    matches!(
        key,
        "abc.ABC"
            | "typing.Protocol"
            | "typing_extensions.Protocol"
            | "typing.Generic"
            | "typing_extensions.Generic"
            | "builtins.object"
    )
}

/// Resolved Python abstract contract classification derived from import/base resolution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PythonContractKind {
    Protocol,
    Abc,
}

/// Classifies a Python class strictly from its direct resolved external bases and optional metaclass.
pub(crate) fn classify_contract<'a>(
    direct_external_bases: impl IntoIterator<Item = &'a str>,
    metaclass_external: Option<&str>,
) -> Option<PythonContractKind> {
    let mut is_abc = metaclass_external == Some("abc.ABCMeta");
    for key in direct_external_bases {
        if matches!(key, "typing.Protocol" | "typing_extensions.Protocol") {
            return Some(PythonContractKind::Protocol);
        }
        if key == "abc.ABC" {
            is_abc = true;
        }
    }
    is_abc.then_some(PythonContractKind::Abc)
}

/// Reports whether a Python class accepts type subscript syntax (`Cls[T]`).
pub(crate) fn is_subscriptable_generic<'a>(
    class: &Node,
    direct_external_bases: impl IntoIterator<Item = &'a str>,
) -> bool {
    if direct_external_bases.into_iter().any(|key| {
        matches!(
            key,
            "typing.Generic"
                | "typing_extensions.Generic"
                | "typing.Protocol"
                | "typing_extensions.Protocol"
        )
    }) {
        return true;
    }
    class
        .detail_entry(NodeDetailKey::BASES)
        .as_str()
        .is_some_and(|bases| bases.contains('['))
}

pub(super) fn is_implicit_object_dunder(name: &str) -> bool {
    matches!(
        name,
        "__init__"
            | "__new__"
            | "__del__"
            | "__repr__"
            | "__str__"
            | "__eq__"
            | "__ne__"
            | "__hash__"
            | "__bool__"
            | "__dir__"
            | "__sizeof__"
            | "__format__"
            | "__reduce__"
            | "__reduce_ex__"
            | "__getstate__"
            | "__setstate__"
            | "__getattribute__"
            | "__setattr__"
            | "__delattr__"
            | "__init_subclass__"
            | "__subclasshook__"
    )
}

/// Resolves a class's direct `inherits` references within a single file's `Facts`
/// and checks whether `classify_contract` identifies it as a Python `Protocol`.
pub(super) fn is_python_protocol_in_facts(facts: &crate::models::Facts, node: &Node) -> bool {
    if node.kind != NodeKind::Class {
        return false;
    }
    let local_classes: HashSet<&str> = facts
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Class)
        .map(|n| n.name.as_str())
        .collect();
    let mut keys = Vec::new();
    for r in facts
        .references
        .iter()
        .filter(|r| r.source == node.id && r.kind == "inherits")
    {
        let expr = r.expression.split('[').next().unwrap_or(&r.expression);
        let (head, tail) = expr.split_once('.').unwrap_or((expr, ""));
        if local_classes.contains(head) {
            continue;
        }
        for imp in facts
            .references
            .iter()
            .filter(|i| i.kind == "imports" && i.alias.as_deref().unwrap_or(&i.expression) == head)
        {
            let module = imp.module.as_deref().unwrap_or(&imp.expression);
            let key = if !tail.is_empty() {
                format!("{module}.{tail}")
            } else if imp.expression != "*" && imp.expression != module {
                format!("{module}.{}", imp.expression)
            } else {
                expr.to_owned()
            };
            keys.push(key);
        }
    }
    classify_contract(keys.iter().map(String::as_str), None) == Some(PythonContractKind::Protocol)
}

fn is_python_static(node: &Node) -> bool {
    node.detail_entry(NodeDetailKey::IS_STATIC)
        .as_bool()
        .unwrap_or(false)
}

fn insert_protocol_local_requirements<'a>(
    base_id: &str,
    classes: &HashMap<&'a str, &'a Node>,
    own: &HashMap<&'a str, HashMap<&'a str, PythonReceiverMember<'a>>>,
    required: &mut HashMap<&'a str, MemberRequirement>,
) -> bool {
    let bindings: HashSet<&str> = classes
        .get(base_id)
        .map(|c| c.binding_names().collect())
        .unwrap_or_default();
    for (&name, &member) in own.get(base_id).into_iter().flatten() {
        let req = match member {
            PythonReceiverMember::Local(node) => match node.kind {
                NodeKind::Method | NodeKind::Function if !is_implicit_object_dunder(name) => {
                    MemberRequirement::Callable
                }
                NodeKind::Property => MemberRequirement::Data,
                _ => continue,
            },
            PythonReceiverMember::Unknown if bindings.contains(name) => MemberRequirement::Data,
            PythonReceiverMember::Ambiguous
            | PythonReceiverMember::Unknown
            | PythonReceiverMember::Open
            | PythonReceiverMember::External(..) => return false,
        };
        required.entry(name).or_insert(req);
    }
    for binding in bindings {
        required.entry(binding).or_insert(MemberRequirement::Data);
    }
    true
}

fn collect_protocol_requirements<'a>(
    order: &[Base<'a>],
    classes: &HashMap<&'a str, &'a Node>,
    own: &HashMap<&'a str, HashMap<&'a str, PythonReceiverMember<'a>>>,
) -> Option<Vec<(&'a str, MemberRequirement)>> {
    let mut required: HashMap<&'a str, MemberRequirement> = HashMap::new();
    for base in order {
        match base {
            Base::Local(base_id) => {
                if !insert_protocol_local_requirements(base_id, classes, own, &mut required) {
                    return None;
                }
            }
            Base::External(key, ..) if is_non_shadowing_marker_base(key) => {}
            Base::External(..) | Base::Unknown => return None,
        }
    }
    (!required.is_empty()).then(|| required.into_iter().collect())
}

fn insert_candidate_local_capabilities<'a>(
    base_id: &str,
    own: &HashMap<&'a str, HashMap<&'a str, PythonReceiverMember<'a>>>,
    data_attrs: &HashMap<&'a str, Vec<&'a str>>,
    members: &mut HashMap<&'a str, Option<CandidateMemberKind>>,
) {
    let attrs: HashSet<&str> = data_attrs
        .get(base_id)
        .into_iter()
        .flatten()
        .copied()
        .collect();
    for (&name, &member) in own.get(base_id).into_iter().flatten() {
        let kind = match member {
            PythonReceiverMember::Local(node) => match node.kind {
                NodeKind::Method | NodeKind::Function => {
                    (!is_python_static(node)).then_some(CandidateMemberKind::Callable)
                }
                NodeKind::Property | NodeKind::Field => Some(CandidateMemberKind::Data),
                _ => continue,
            },
            PythonReceiverMember::Unknown if attrs.contains(name) => {
                Some(CandidateMemberKind::Data)
            }
            PythonReceiverMember::Ambiguous | PythonReceiverMember::Unknown => None,
            PythonReceiverMember::Open | PythonReceiverMember::External(..) => continue,
        };
        members.entry(name).or_insert(kind);
    }
    for attr in attrs {
        members
            .entry(attr)
            .or_insert(Some(CandidateMemberKind::Data));
    }
}

fn collect_candidate_capabilities<'a>(
    order: &[Base<'a>],
    own: &HashMap<&'a str, HashMap<&'a str, PythonReceiverMember<'a>>>,
    data_attrs: &HashMap<&'a str, Vec<&'a str>>,
) -> HashMap<&'a str, CandidateMemberKind> {
    let mut members: HashMap<&'a str, Option<CandidateMemberKind>> = HashMap::new();
    for base in order {
        match base {
            Base::Local(base_id) => {
                insert_candidate_local_capabilities(base_id, own, data_attrs, &mut members);
            }
            Base::External(key, ..) if is_non_shadowing_marker_base(key) => {}
            Base::External(..) | Base::Unknown => break,
        }
    }
    members
        .into_iter()
        .filter_map(|(name, kind)| kind.map(|k| (name, k)))
        .collect()
}

/// Computes structural implementors for all complete Python `Protocol` contracts.
pub(super) fn compute_python_structural_implementors<'a>(
    classes: &HashMap<&'a str, &'a Node>,
    class_ids: &[&'a str],
    orders: &HashMap<&'a str, Option<Vec<Base<'a>>>>,
    own: &HashMap<&'a str, HashMap<&'a str, PythonReceiverMember<'a>>>,
    assigned_members: &HashSet<(&'a str, &'a str)>,
    contracts_map: &HashMap<&'a str, PythonContractKind>,
    nominal_implementors: &HashMap<&'a str, Vec<&'a Node>>,
) -> HashMap<&'a str, Vec<&'a Node>> {
    let mut contracts = Vec::new();
    for &id in class_ids {
        if contracts_map.get(id) != Some(&PythonContractKind::Protocol) {
            continue;
        }
        let Some(order) = orders.get(id).and_then(Option::as_deref) else {
            continue;
        };
        let Some(required) = collect_protocol_requirements(order, classes, own) else {
            continue;
        };
        let nominal = nominal_implementors
            .get(id)
            .into_iter()
            .flatten()
            .map(|n| n.id.as_str())
            .collect();
        contracts.push(StructuralContract {
            id,
            required,
            nominal,
        });
    }
    if contracts.is_empty() {
        return HashMap::new();
    }
    let mut data_attrs: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
    for &(class_id, attr) in assigned_members {
        data_attrs.entry(class_id).or_default().push(attr);
    }
    let mut candidates = Vec::new();
    for &id in class_ids {
        let class_node = classes[id];
        if contracts_map.contains_key(id) || is_python_stub_or_overload(class_node) {
            continue;
        }
        let Some(order) = orders.get(id).and_then(Option::as_deref) else {
            continue;
        };
        let members = collect_candidate_capabilities(order, own, &data_attrs);
        if !members.is_empty() {
            candidates.push(StructuralCandidate {
                node: class_node,
                members,
            });
        }
    }
    match_structural_implementors(&contracts, &candidates)
}
