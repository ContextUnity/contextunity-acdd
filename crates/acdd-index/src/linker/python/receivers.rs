use super::protocols::{classify_contract, is_subscriptable_generic, PythonContractKind};
use crate::languages::profile::member_index::{
    ImplementorSet, LanguageMemberIndex, LanguageMemberResult,
};
use crate::models::Node;
use hashbrown::{HashMap, HashSet};
use rayon::prelude::*;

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

impl<'a> From<PythonReceiverMember<'a>> for LanguageMemberResult<'a> {
    fn from(member: PythonReceiverMember<'a>) -> Self {
        match member {
            PythonReceiverMember::Local(node) => Self::Local(node),
            PythonReceiverMember::External(module, import_line, provider, hierarchy) => {
                Self::External {
                    module,
                    import_line,
                    provider,
                    hierarchy,
                }
            }
            PythonReceiverMember::Open => Self::Open,
            PythonReceiverMember::Ambiguous => Self::Ambiguous,
            PythonReceiverMember::Unknown => Self::Unknown,
        }
    }
}

fn is_python_stub_or_overload(node: &Node) -> bool {
    node.detail_entry(crate::models::details::NodeDetailKey::IS_STUB)
        .as_bool()
        .unwrap_or(false)
        || node
            .detail_entry(crate::models::details::NodeDetailKey::IS_OVERLOAD)
            .as_bool()
            .unwrap_or(false)
}

/// Canonical key, origin module, import line, and whether its member surface is unenumerated.
type ExternalBase<'a> = (String, &'a str, usize, bool);

/// Marker and structural Python bases whose runtime MRO entries do not shadow concrete mixin methods.
fn is_non_shadowing_marker_base(key: &str) -> bool {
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

/// Precomputes Python C3 order and member lookup before generic reference linking.
pub(crate) struct PythonMembers<'a> {
    members: HashMap<&'a str, HashMap<&'a str, PythonReceiverMember<'a>>>,
    supers: HashMap<&'a str, HashMap<&'a str, PythonReceiverMember<'a>>>,
    external_bases: HashMap<&'a str, Vec<ExternalBase<'a>>>,
    super_external_bases: HashMap<&'a str, Vec<ExternalBase<'a>>>,
    implementors: HashMap<&'a str, Vec<&'a Node>>,
    contracts: HashMap<&'a str, PythonContractKind>,
    generic_classes: HashSet<&'a str>,
}

fn find_enclosing_python_class<'a>(
    class_names: &HashMap<(&str, &str), Vec<&'a Node>>,
    path: &str,
    qualname: &str,
    child: &Node,
) -> Option<&'a Node> {
    let candidates = class_names.get(&(path, qualname))?;
    if candidates.len() == 1 {
        return Some(candidates[0]);
    }
    if let Some(enclosing) = candidates
        .iter()
        .find(|class| class.line <= child.line && child.end_line <= class.end_line)
    {
        return Some(*enclosing);
    }
    let child_is_stub = is_python_stub_or_overload(child);
    if let Some(matching) = candidates
        .iter()
        .find(|class| is_python_stub_or_overload(class) == child_is_stub)
    {
        return Some(*matching);
    }
    candidates.first().copied()
}

fn collect_python_mutation_owners<'a>(
    all: &'a dyn crate::FactsLookup,
    class_names: &HashMap<(&str, &str), Vec<&'a Node>>,
) -> (HashMap<&'a str, &'a Node>, HashSet<(&'a str, &'a str)>) {
    let mut mutating_members: HashMap<&str, Vec<&str>> = HashMap::new();
    for facts in all.values_facts() {
        for reference in facts.references.iter().filter(|r| r.kind == "mutates") {
            if let Some(("self" | "cls", member)) = reference.expression.split_once('.') {
                mutating_members
                    .entry(reference.source.as_str())
                    .or_default()
                    .push(member);
            }
        }
    }
    let mut mutation_owners = HashMap::new();
    let mut assigned_members = HashSet::new();
    if mutating_members.is_empty() {
        return (mutation_owners, assigned_members);
    }
    for facts in all.values_facts() {
        for node in &facts.nodes {
            let Some(members) = mutating_members.get(node.id.as_str()) else {
                continue;
            };
            let Some((mut scope, _)) = node.qualname.rsplit_once('.') else {
                continue;
            };
            while !scope.is_empty() {
                if let Some(class) =
                    find_enclosing_python_class(class_names, &node.path, scope, node)
                {
                    mutation_owners.insert(node.id.as_str(), class);
                    assigned_members
                        .extend(members.iter().map(|member| (class.id.as_str(), *member)));
                    break;
                }
                scope = scope.rsplit_once('.').map_or("", |(parent, _)| parent);
            }
        }
    }
    (mutation_owners, assigned_members)
}

fn insert_python_class_node_member<'a>(
    members: &mut HashMap<&'a str, PythonReceiverMember<'a>>,
    node: &'a Node,
) {
    let callable = matches!(node.kind.as_str(), "function" | "method");
    let conditional = callable
        && node
            .detail_entry(crate::models::details::NodeDetailKey::IS_CONDITIONAL)
            .as_bool()
            .unwrap_or(false);
    let node_is_stub = is_python_stub_or_overload(node);
    match members.get(node.name.as_str()) {
        None => {
            members.insert(
                node.name.as_str(),
                if conditional {
                    PythonReceiverMember::Unknown
                } else {
                    PythonReceiverMember::Local(node)
                },
            );
        }
        Some(PythonReceiverMember::Local(existing)) => {
            let existing_is_stub = is_python_stub_or_overload(existing);
            if existing_is_stub && !node_is_stub {
                members.insert(node.name.as_str(), PythonReceiverMember::Local(node));
            } else if !existing_is_stub && node_is_stub {
                // keep existing non-stub
            } else if existing_is_stub && node_is_stub {
                // both are stubs/overloads; keep existing stub so runtime implementation can replace it
            } else if conditional || !callable {
                members.insert(node.name.as_str(), PythonReceiverMember::Ambiguous);
            } else {
                members.insert(node.name.as_str(), PythonReceiverMember::Local(node));
            }
        }
        Some(PythonReceiverMember::Ambiguous | PythonReceiverMember::Unknown)
            if callable && !node_is_stub =>
        {
            members.insert(
                node.name.as_str(),
                if conditional {
                    PythonReceiverMember::Ambiguous
                } else {
                    PythonReceiverMember::Local(node)
                },
            );
        }
        Some(PythonReceiverMember::Ambiguous | PythonReceiverMember::Unknown)
        | Some(PythonReceiverMember::External(..) | PythonReceiverMember::Open) => {}
    }
}

/// Records an assigned member as value-unknown. A field's identity remains known after
/// assignment even though its runtime value is not: call resolution treats field members as
/// unknown callables, while reference resolution can still link the exact field declaration.
fn mark_member_unknown<'k, 'a>(
    members: &mut HashMap<&'k str, PythonReceiverMember<'a>>,
    member: &'k str,
) {
    if !matches!(members.get(member), Some(PythonReceiverMember::Local(node)) if node.kind == crate::models::tags::NodeKind::Field)
    {
        members.insert(member, PythonReceiverMember::Unknown);
    }
}

impl<'a> PythonMembers<'a> {
    pub(crate) fn build(
        all: &'a dyn crate::FactsLookup,
        mut resolve: impl FnMut(&'a Node, &str) -> Base<'a>,
        mut framework_receiver: impl FnMut(
            &str,
            &str,
        ) -> Option<(
            &'a str,
            &'a str,
            &'a crate::languages::manifests::ClassHierarchyReceiverRule,
        )>,
    ) -> Self {
        let classes: HashMap<&str, &Node> = all
            .values_facts()
            .flat_map(|facts| &facts.nodes)
            .filter(|node| {
                node.language == crate::models::tags::LanguageId::Python
                    && node.kind == crate::models::tags::NodeKind::Class
            })
            .map(|node| (node.id.as_str(), node))
            .collect();
        if classes.is_empty() {
            return Self {
                members: HashMap::new(),
                supers: HashMap::new(),
                external_bases: HashMap::new(),
                super_external_bases: HashMap::new(),
                implementors: HashMap::new(),
                contracts: HashMap::new(),
                generic_classes: HashSet::new(),
            };
        }
        let mut bases: HashMap<&str, Vec<Base<'a>>> = HashMap::new();
        let mut metaclasses: HashMap<&str, Base<'a>> = HashMap::new();
        let mut own: HashMap<&str, HashMap<&str, PythonReceiverMember<'a>>> = HashMap::new();
        let mut class_names: HashMap<(&str, &str), Vec<&'a Node>> = HashMap::new();
        for class in classes.values() {
            class_names
                .entry((class.path.as_str(), class.qualname.as_str()))
                .or_default()
                .push(*class);
        }
        let (mutation_owners, mut assigned_members) =
            collect_python_mutation_owners(all, &class_names);
        // Fields declared in the class body (`n: int`) are members even when nothing stores.
        let declared = classes
            .values()
            .flat_map(|class| (class.binding_names()).map(move |name| (class.id.as_str(), name)));
        assigned_members.extend(declared);
        for facts in all.values_facts() {
            Self::collect_file_class_members(facts, &class_names, &assigned_members, &mut own);
            for reference in &facts.references {
                let Some(class) = classes.get(reference.source.as_str()) else {
                    if let ("mutates", Some(("self" | "cls", member))) = (
                        reference.kind.as_str(),
                        reference.expression.split_once('.'),
                    ) {
                        if let Some(owner) = mutation_owners.get(reference.source.as_str()) {
                            mark_member_unknown(own.entry(owner.id.as_str()).or_default(), member);
                        }
                    }
                    continue;
                };
                if reference.kind == "inherits" {
                    bases
                        .entry(class.id.as_str())
                        .or_default()
                        .push(resolve(class, reference.expression.as_str()));
                } else if reference.kind == crate::models::tags::ReferenceKind::Metaclass.as_str() {
                    metaclasses.insert(
                        class.id.as_str(),
                        resolve(class, reference.expression.as_str()),
                    );
                }
            }
        }
        for class in classes.values() {
            for binding in class.binding_names() {
                mark_member_unknown(own.entry(class.id.as_str()).or_default(), binding);
            }
        }
        let (contracts, generic_classes) = classify_python_classes(&classes, &bases, &metaclasses);
        let mut class_ids: Vec<&'a str> = classes.keys().copied().collect();
        class_ids.sort_unstable();
        let orders = class_ids
            .par_iter()
            .map(|&id| {
                (
                    id,
                    linearize(id, &bases, &mut HashMap::new(), &mut HashSet::new()),
                )
            })
            .collect();
        Self {
            members: own,
            supers: HashMap::new(),
            external_bases: HashMap::new(),
            super_external_bases: HashMap::new(),
            implementors: HashMap::new(),
            contracts,
            generic_classes,
        }
        .finish(&classes, &class_ids, &orders, &mut framework_receiver)
    }

    fn collect_file_class_members(
        facts: &'a crate::models::Facts,
        class_names: &HashMap<(&'a str, &'a str), Vec<&'a Node>>,
        assigned_members: &HashSet<(&'a str, &'a str)>,
        own: &mut HashMap<&'a str, HashMap<&'a str, PythonReceiverMember<'a>>>,
    ) {
        let assigned_fields: HashSet<&str> = facts
            .edges
            .iter()
            .filter(|edge| edge.kind == "mutates")
            .map(|edge| edge.dst.as_str())
            .collect();
        for node in &facts.nodes {
            let Some(class) = node.qualname.rsplit_once('.').and_then(|(parent, _)| {
                find_enclosing_python_class(class_names, &node.path, parent, node)
            }) else {
                continue;
            };
            // PythonReceiverMember reads create synthetic field nodes; they do not override methods.
            let synthetic_read = node.kind == crate::models::tags::NodeKind::Field
                && !assigned_fields.contains(node.id.as_str())
                && !assigned_members.contains(&(class.id.as_str(), node.name.as_str()));
            if !synthetic_read {
                insert_python_class_node_member(own.entry(class.id.as_str()).or_default(), node);
            }
        }
    }

    fn inherit_members_for_order(
        order: &[Base<'a>],
        class_path: &str,
        super_call: bool,
        own: &HashMap<&'a str, HashMap<&'a str, PythonReceiverMember<'a>>>,
        framework_receiver: &mut impl FnMut(
            &str,
            &str,
        ) -> Option<(
            &'a str,
            &'a str,
            &'a crate::languages::manifests::ClassHierarchyReceiverRule,
        )>,
    ) -> (
        HashMap<&'a str, PythonReceiverMember<'a>>,
        Vec<ExternalBase<'a>>,
    ) {
        let mut inherited = HashMap::new();
        let mut external_bases = Vec::new();
        let mut remaining = order.iter().skip(usize::from(super_call));
        for base in remaining.by_ref() {
            match base {
                Base::Local(base_id) => {
                    if let Some(members) = own.get(base_id) {
                        for (name, member) in members {
                            inherited.entry(*name).or_insert(*member);
                        }
                    }
                }
                Base::External(key, origin, line) => {
                    if is_non_shadowing_marker_base(key) {
                        continue;
                    }
                    let configured = framework_receiver(class_path, key);
                    // Only a configured rule or a member vocabulary enumerates an unindexed base.
                    let open = configured.is_none()
                        && !crate::languages::profile::vocabularies::has_python_members(key);
                    if let Some((provider, pack, rule)) = configured {
                        Self::insert_framework_receiver_members(
                            &mut inherited,
                            origin,
                            *line,
                            provider,
                            pack,
                            rule,
                        );
                    }
                    external_bases.push((key.clone(), *origin, *line, open));
                    // An unindexed base can override any later base's members.
                    break;
                }
                Base::Unknown => break,
            }
        }
        if let Some((.., open)) = external_bases.last() {
            Self::shadow_later_members(&mut inherited, remaining, own, *open);
        }
        (inherited, external_bases)
    }

    /// A later workspace declaration may be overridden by the unindexed base: claim neither.
    fn shadow_later_members<'b>(
        inherited: &mut HashMap<&'a str, PythonReceiverMember<'a>>,
        later: impl Iterator<Item = &'b Base<'a>>,
        own: &HashMap<&'a str, HashMap<&'a str, PythonReceiverMember<'a>>>,
        open: bool,
    ) where
        'a: 'b,
    {
        let shadowed = later.filter_map(|base| match base {
            Base::Local(base_id) => own.get(base_id),
            _ => None,
        });
        for name in shadowed.flat_map(|members| members.keys()) {
            inherited.entry(*name).or_insert(if open {
                PythonReceiverMember::Open
            } else {
                PythonReceiverMember::Unknown
            });
        }
    }

    fn insert_framework_receiver_members(
        inherited: &mut HashMap<&'a str, PythonReceiverMember<'a>>,
        origin: &'a str,
        line: usize,
        provider: &'a str,
        pack: &'a str,
        rule: &'a crate::languages::manifests::ClassHierarchyReceiverRule,
    ) {
        for name in &rule.members {
            if name
                .split_once('.')
                .is_some_and(|(head, _)| inherited.contains_key(head))
            {
                continue;
            }
            inherited
                .entry(name.as_str())
                .or_insert(PythonReceiverMember::External(
                    origin,
                    line,
                    Some(provider),
                    Some((pack, rule)),
                ));
        }
    }

    fn record_class_order(
        &mut self,
        id: &'a str,
        class_node: &'a Node,
        order: &[Base<'a>],
        own: &HashMap<&'a str, HashMap<&'a str, PythonReceiverMember<'a>>>,
        framework_receiver: &mut impl FnMut(
            &str,
            &str,
        ) -> Option<(
            &'a str,
            &'a str,
            &'a crate::languages::manifests::ClassHierarchyReceiverRule,
        )>,
    ) {
        if !is_python_stub_or_overload(class_node) && !self.contracts.contains_key(id) {
            for base_id in order.iter().skip(1).filter_map(|base| match base {
                Base::Local(base_id) => Some(*base_id),
                _ => None,
            }) {
                self.implementors
                    .entry(base_id)
                    .or_default()
                    .push(class_node);
            }
        }
        let path = class_node.path.as_str();
        let (inherited, ext_bases) =
            Self::inherit_members_for_order(order, path, false, own, framework_receiver);
        self.members.insert(id, inherited);
        if !ext_bases.is_empty() {
            self.external_bases.insert(id, ext_bases);
        }
        let (super_inherited, super_ext_bases) =
            Self::inherit_members_for_order(order, path, true, own, framework_receiver);
        self.supers.insert(id, super_inherited);
        if !super_ext_bases.is_empty() {
            self.super_external_bases.insert(id, super_ext_bases);
        }
    }

    fn finish(
        mut self,
        classes: &HashMap<&'a str, &'a Node>,
        class_ids: &[&'a str],
        orders: &HashMap<&'a str, Option<Vec<Base<'a>>>>,
        framework_receiver: &mut impl FnMut(
            &str,
            &str,
        ) -> Option<(
            &'a str,
            &'a str,
            &'a crate::languages::manifests::ClassHierarchyReceiverRule,
        )>,
    ) -> Self {
        let own = std::mem::take(&mut self.members);
        for &id in class_ids {
            match orders.get(id).and_then(Option::as_deref) {
                Some(order) => {
                    self.record_class_order(id, classes[id], order, &own, framework_receiver);
                }
                None => {
                    if let Some(members) = own.get(id) {
                        self.members.insert(id, members.clone());
                    }
                }
            }
        }
        for list in self.implementors.values_mut() {
            list.sort_unstable_by(|a, b| a.id.cmp(&b.id));
            list.dedup_by(|a, b| a.id == b.id);
        }
        self
    }

    pub(crate) fn implementors(&self, base_id: &str) -> &[&'a Node] {
        self.implementors.get(base_id).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn lookup(
        &self,
        class: &Node,
        member: &str,
        super_call: bool,
    ) -> PythonReceiverMember<'a> {
        let map = if super_call {
            &self.supers
        } else {
            &self.members
        };
        if let Some((head, _)) = member.split_once('.') {
            if map
                .get(class.id.as_str())
                .is_some_and(|members| members.contains_key(head))
            {
                return PythonReceiverMember::Unknown;
            }
        }
        if let Some(result) = map
            .get(class.id.as_str())
            .and_then(|members| members.get(member))
        {
            return *result;
        }
        let ext_map = if super_call {
            &self.super_external_bases
        } else {
            &self.external_bases
        };
        let Some(bases) = ext_map.get(class.id.as_str()) else {
            return PythonReceiverMember::Unknown;
        };
        if let Some(profile) = crate::languages::by_id("python") {
            for (key, origin, line, _) in bases {
                if profile.builtin_member(key, member) {
                    return PythonReceiverMember::External(origin, *line, Some(origin), None);
                }
            }
        }
        if bases.iter().any(|(.., open)| *open) {
            PythonReceiverMember::Open
        } else {
            PythonReceiverMember::Unknown
        }
    }

    pub(crate) fn return_policy(
        &self,
        class: &Node,
        member: &str,
    ) -> Option<(
        &'a str,
        &'a crate::languages::manifests::ClassHierarchyReceiverRule,
        &'a crate::languages::manifests::ReturnPolicy,
    )> {
        let PythonReceiverMember::External(_, _, _, Some((pack, rule))) =
            self.lookup(class, member, false)
        else {
            return None;
        };
        Some((pack, rule, rule.returns.get(member)?))
    }
}

impl LanguageMemberIndex for PythonMembers<'_> {
    fn language_ids(&self) -> &'static [&'static str] {
        &["python"]
    }

    fn handles_receiver(&self, receiver: &Node) -> bool {
        receiver.kind == crate::models::tags::NodeKind::Class
    }

    fn lookup_local_member<'a>(
        &'a self,
        receiver: &Node,
        member: &str,
        _associated: bool,
        caller: &Node,
    ) -> LanguageMemberResult<'a> {
        self.lookup_member(receiver, member, false, caller)
    }

    fn lookup_member<'a>(
        &'a self,
        receiver: &Node,
        member: &str,
        super_call: bool,
        _caller: &Node,
    ) -> LanguageMemberResult<'a> {
        self.lookup(receiver, member, super_call).into()
    }

    fn implementors(&self, base: &Node) -> Option<ImplementorSet<'_>> {
        Some(ImplementorSet {
            nominal: PythonMembers::implementors(self, base.id.as_str()),
            structural: &[],
        })
    }

    fn is_abstract_contract(&self, candidate: &Node) -> bool {
        self.contracts.contains_key(candidate.id.as_str())
    }

    fn is_subscriptable_generic(&self, candidate: &Node) -> bool {
        self.generic_classes.contains(candidate.id.as_str())
    }

    fn return_policy(
        &self,
        receiver: &Node,
        member: &str,
    ) -> Option<(
        &str,
        &crate::languages::manifests::ClassHierarchyReceiverRule,
        &crate::languages::manifests::ReturnPolicy,
    )> {
        PythonMembers::return_policy(self, receiver, member)
    }
}

fn classify_python_classes<'a>(
    classes: &HashMap<&'a str, &'a Node>,
    bases: &HashMap<&'a str, Vec<Base<'a>>>,
    metaclasses: &HashMap<&'a str, Base<'a>>,
) -> (HashMap<&'a str, PythonContractKind>, HashSet<&'a str>) {
    let mut contracts = HashMap::new();
    let mut generic_classes = HashSet::new();
    for (&id, &class) in classes {
        let external_keys = || {
            bases
                .get(id)
                .into_iter()
                .flatten()
                .filter_map(|base| match base {
                    Base::External(key, ..) => Some(key.as_str()),
                    _ => None,
                })
        };
        let metaclass_key = match metaclasses.get(id) {
            Some(Base::External(key, ..)) => Some(key.as_str()),
            _ => None,
        };
        if let Some(kind) = classify_contract(external_keys(), metaclass_key) {
            contracts.insert(id, kind);
        }
        if is_subscriptable_generic(class, external_keys()) {
            generic_classes.insert(id);
        }
    }
    (contracts, generic_classes)
}

fn linearize<'a>(
    id: &'a str,
    bases: &HashMap<&'a str, Vec<Base<'a>>>,
    cache: &mut HashMap<&'a str, Option<Vec<Base<'a>>>>,
    active: &mut HashSet<&'a str>,
) -> Option<Vec<Base<'a>>> {
    if let Some(order) = cache.get(id) {
        return order.clone();
    }
    if !active.insert(id) {
        return None;
    }
    let direct = bases.get(id).cloned().unwrap_or_default();
    let mut sequences = Vec::new();
    let mut valid = true;
    for base in &direct {
        match base {
            Base::Local(base_id) => match linearize(base_id, bases, cache, active) {
                Some(order) => sequences.push(order),
                None => valid = false,
            },
            Base::External(..) | Base::Unknown => sequences.push(vec![base.clone()]),
        }
    }
    sequences.push(direct);
    let mut order = vec![Base::Local(id)];
    while valid && sequences.iter().any(|sequence| !sequence.is_empty()) {
        let head = sequences
            .iter()
            .filter_map(|sequence| sequence.first())
            .find(|head| {
                !sequences
                    .iter()
                    .any(|sequence| sequence.iter().skip(1).any(|item| item == *head))
            })
            .cloned();
        let Some(head) = head else {
            valid = false;
            break;
        };
        order.push(head.clone());
        for sequence in &mut sequences {
            if sequence.first() == Some(&head) {
                sequence.remove(0);
            }
        }
    }
    active.remove(id);
    let result = valid.then_some(order);
    cache.insert(id, result.clone());
    result
}
