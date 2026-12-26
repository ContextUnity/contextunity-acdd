use crate::languages::profile::member_index::{
    ImplementorSet, LanguageMemberIndex, LanguageMemberResult,
};
use crate::linker::model::structural::{
    match_structural_implementors, CandidateMemberKind, MemberRequirement, StructuralCandidate,
    StructuralContract,
};
use crate::linker::value_flow::types::{SemanticResolver, Symbol, SymbolRole, TypeTarget};
use crate::models::Node;
use crate::semantic::types::primitives::SourcePosition;
use hashbrown::{HashMap, HashSet};
use std::hash::BuildHasher;

type MemberMap<'a> = HashMap<(&'a str, bool), Vec<&'a Node>>;

pub(crate) struct TypeScriptMembers<'a> {
    members: HashMap<&'a str, MemberMap<'a>>,
    fields: HashMap<&'a str, MemberMap<'a>>,
    implementors: HashMap<&'a str, Vec<&'a Node>>,
    structural_implementors: HashMap<&'a str, Vec<&'a Node>>,
    /// Classes whose chain reaches an external base, which may declare their missing members.
    open: HashSet<&'a str>,
}

impl<'a> TypeScriptMembers<'a> {
    pub(crate) fn build(
        all: &'a dyn crate::models::FactsLookup,
        resolver: &impl SemanticResolver<'a>,
    ) -> Self {
        let classes = collect_type_script_classes(all);
        let mut own = HashMap::<&str, MemberMap<'a>>::new();
        let mut own_fields = HashMap::<&str, MemberMap<'a>>::new();
        let mut parents = HashMap::<&str, Option<Vec<&Node>>>::new();
        let mut implements_targets = HashMap::<&str, Vec<&Node>>::new();
        let mut external_bases = HashSet::<&str>::new();
        for class in &classes {
            let Some(facts) = all.get_facts(&class.path) else {
                continue;
            };
            collect_own_class_members(class, facts, resolver, &mut own, &mut own_fields);
            let (bases, invalid, external) =
                collect_class_bases(class, facts, resolver, &mut implements_targets);
            if external {
                external_bases.insert(class.id.as_str());
            }
            parents.insert(class.id.as_str(), (!invalid).then_some(bases));
        }
        let mut members = HashMap::new();
        let mut fields = HashMap::new();
        let mut states = HashMap::new();
        let mut invalid = HashSet::new();
        for class in &classes {
            validate_chain(class.id.as_str(), &parents, &mut states, &mut invalid, 0);
        }
        for class in &invalid {
            parents.insert(class, None);
        }
        let mut implementors = HashMap::<&'a str, Vec<&'a Node>>::new();
        for class in &classes {
            inherited(class, &own, &parents, &mut members, &mut HashSet::new(), 0);
            if !own_fields.is_empty() {
                inherited(
                    class,
                    &own_fields,
                    &parents,
                    &mut fields,
                    &mut HashSet::new(),
                    0,
                );
            }
            record_concrete_implementors(class, &implements_targets, &parents, &mut implementors);
        }
        for list in implementors.values_mut() {
            list.sort_unstable_by(|a, b| a.id.cmp(&b.id));
            list.dedup_by(|a, b| a.id == b.id);
        }
        let open = classes
            .iter()
            .map(|class| class.id.as_str())
            .filter(|id| reaches_external(id, &parents, &external_bases, 0))
            .collect();
        let structural_implementors = compute_ts_structural_implementors(
            &classes,
            &parents,
            &members,
            &fields,
            &implementors,
            &open,
        );
        Self {
            members,
            fields,
            implementors,
            structural_implementors,
            open,
        }
    }

    pub(crate) fn implementors(&self, base_id: &str) -> &[&'a Node] {
        self.implementors.get(base_id).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn lookup(&self, receiver: &Node, member: &str, associated: bool) -> &[&'a Node] {
        let Some(members) = self.members.get(receiver.id.as_str()) else {
            return &[];
        };
        let hash = members.hasher().hash_one((member, associated));
        members
            .raw_entry()
            .from_hash(hash, |(name, is_static)| {
                *name == member && *is_static == associated
            })
            .map_or(&[], |(_, nodes)| nodes.as_slice())
    }

    pub(crate) fn lookup_field(&self, receiver: &Node, member: &str) -> &[&'a Node] {
        let Some(fields) = self.fields.get(receiver.id.as_str()) else {
            return &[];
        };
        let hash = fields.hasher().hash_one((member, false));
        fields
            .raw_entry()
            .from_hash(hash, |(name, is_static)| *name == member && !*is_static)
            .map_or(&[], |(_, nodes)| nodes.as_slice())
    }
}

impl LanguageMemberIndex for TypeScriptMembers<'_> {
    fn language_ids(&self) -> &'static [&'static str] {
        &["typescript", "javascript", "vue"]
    }

    fn lookup_member<'a>(
        &'a self,
        receiver: &Node,
        member: &str,
        associated: bool,
        _caller: &Node,
    ) -> LanguageMemberResult<'a> {
        let hits = self.lookup(receiver, member, associated);
        if hits.is_empty() && self.open.contains(receiver.id.as_str()) {
            return LanguageMemberResult::Open;
        }
        LanguageMemberResult::from_hits(hits)
    }

    fn lookup_property<'a>(&'a self, receiver: &Node, member: &str) -> LanguageMemberResult<'a> {
        LanguageMemberResult::from_hits(self.lookup_field(receiver, member))
    }

    fn implementors(&self, base: &Node) -> Option<ImplementorSet<'_>> {
        Some(ImplementorSet {
            nominal: TypeScriptMembers::implementors(self, base.id.as_str()),
            structural: self
                .structural_implementors
                .get(base.id.as_str())
                .map_or(&[], Vec::as_slice),
        })
    }
}

fn collect_type_script_classes(all: &dyn crate::models::FactsLookup) -> Vec<&Node> {
    all.values_facts()
        .flat_map(|facts| &facts.nodes)
        .filter(|node| {
            matches!(node.language.as_str(), "typescript" | "javascript" | "vue")
                && (matches!(node.kind.as_str(), "class" | "interface" | "enum")
                    || (node.language == crate::models::tags::LanguageId::Javascript
                        && node.kind == crate::models::tags::NodeKind::Function
                        && *node.detail_entry(
                            crate::models::details::NodeDetailKey::PROTOTYPE_CONSTRUCTOR,
                        ) == true))
        })
        .collect()
}

fn is_valid_prototype_method<'a>(
    class: &'a Node,
    method: &'a Node,
    resolver: &impl SemanticResolver<'a>,
) -> bool {
    if *method.detail_entry(crate::models::details::NodeDetailKey::PROTOTYPE) != true {
        return true;
    }
    if *method.detail_entry(crate::models::details::NodeDetailKey::PROTOTYPE_VALID) != true {
        return false;
    }
    let assignment_line = method
        .detail_entry(crate::models::details::NodeDetailKey::PROTOTYPE_ASSIGNMENT_LINE)
        .as_u64()
        .map_or(method.line, crate::models::json_usize);
    let assignment_column = method
        .detail_entry(crate::models::details::NodeDetailKey::PROTOTYPE_ASSIGNMENT_COLUMN)
        .as_u64()
        .map_or_else(|| method.column(), crate::models::json_usize);
    let lexical_class = resolver.resolve_symbol(
        method,
        &class.name,
        SourcePosition {
            line: assignment_line,
            column: assignment_column,
        },
        SymbolRole::Constructor,
    );
    let exact_owner =
        matches!(lexical_class, Symbol::Type(TypeTarget::Local(node)) if node.id == class.id);
    let class_visible = class.kind == crate::models::tags::NodeKind::Function
        || class.line < assignment_line
        || (class.line == assignment_line
            && class
                .detail_entry(crate::models::details::NodeDetailKey::COLUMN)
                .as_u64()
                .unwrap_or(0)
                < assignment_column as u64);
    exact_owner && class_visible
}

fn collect_own_class_members<'a>(
    class: &'a Node,
    facts: &'a crate::models::Facts,
    resolver: &impl SemanticResolver<'a>,
    own: &mut HashMap<&'a str, MemberMap<'a>>,
    own_fields: &mut HashMap<&'a str, MemberMap<'a>>,
) {
    let prefix = format!("{}.", class.qualname);
    let methods = own.entry(class.id.as_str()).or_default();
    for method in &facts.nodes {
        let is_method = matches!(method.kind.as_str(), "method" | "function")
            || (matches!(class.kind.as_str(), "enum" | "interface")
                && method.kind == crate::models::tags::NodeKind::Field);
        let is_field = method.kind == crate::models::tags::NodeKind::Field;
        if !is_method && !is_field {
            continue;
        }
        let Some(name) = method
            .detail_entry(crate::models::details::NodeDetailKey::PROTOTYPE_MEMBER)
            .as_str()
            .or_else(|| {
                method
                    .qualname
                    .strip_prefix(&prefix)
                    .filter(|name| !name.contains('.'))
            })
        else {
            continue;
        };
        if !is_valid_prototype_method(class, method, resolver) {
            continue;
        }
        if is_field {
            own_fields
                .entry(class.id.as_str())
                .or_default()
                .entry((
                    name,
                    *method.detail_entry(crate::models::details::NodeDetailKey::IS_STATIC) == true,
                ))
                .or_default()
                .push(method);
        }
        if is_method {
            methods
                .entry((
                    name,
                    *method.detail_entry(crate::models::details::NodeDetailKey::IS_STATIC) == true,
                ))
                .or_default()
                .push(method);
        }
    }
    for candidates in methods.values_mut() {
        if candidates
            .iter()
            .any(|node| *node.detail_entry(crate::models::details::NodeDetailKey::IS_STUB) != true)
        {
            candidates.retain(|node| {
                *node.detail_entry(crate::models::details::NodeDetailKey::IS_STUB) != true
            });
        }
        candidates.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    }
    if let Some(fields) = own_fields.get_mut(class.id.as_str()) {
        for candidates in fields.values_mut() {
            candidates.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        }
    }
}

fn collect_class_bases<'a>(
    class: &'a Node,
    facts: &'a crate::models::Facts,
    resolver: &impl SemanticResolver<'a>,
    implements_targets: &mut HashMap<&'a str, Vec<&'a Node>>,
) -> (Vec<&'a Node>, bool, bool) {
    let mut bases = Vec::new();
    let mut invalid = false;
    let mut external = false;
    for reference in facts.references.iter().filter(|reference| {
        reference.source == class.id && matches!(reference.kind.as_str(), "inherits" | "implements")
    }) {
        match resolver.resolve_symbol(
            class,
            &reference.expression,
            reference.position(),
            SymbolRole::Type,
        ) {
            Symbol::Type(TypeTarget::Local(base))
                if matches!(base.kind.as_str(), "class" | "interface") =>
            {
                if reference.kind == "inherits" {
                    if !bases.iter().any(|node: &&Node| node.id == base.id) {
                        bases.push(base);
                    }
                } else if !implements_targets
                    .get(class.id.as_str())
                    .is_some_and(|list| list.iter().any(|node| node.id == base.id))
                {
                    implements_targets
                        .entry(class.id.as_str())
                        .or_default()
                        .push(base);
                }
            }
            Symbol::Type(TypeTarget::External { .. }) if reference.kind == "inherits" => {
                external = true;
            }
            _ if reference.kind == "inherits" => invalid = true,
            _ => {}
        }
    }
    if class.kind == crate::models::tags::NodeKind::Class && bases.len() > 1 {
        invalid = true;
    }
    (bases, invalid, external)
}

fn record_concrete_implementors<'a>(
    class: &'a Node,
    implements_targets: &HashMap<&'a str, Vec<&'a Node>>,
    parents: &HashMap<&'a str, Option<Vec<&'a Node>>>,
    implementors: &mut HashMap<&'a str, Vec<&'a Node>>,
) {
    if class.kind != crate::models::tags::NodeKind::Class
        || *class.detail_entry(crate::models::details::NodeDetailKey::IS_ABSTRACT) == true
    {
        return;
    }
    let mut visited = HashSet::new();
    visited.insert(class.id.as_str());
    let mut stack: Vec<(&'a Node, usize)> = Vec::new();
    push_direct_bases(
        class.id.as_str(),
        implements_targets,
        parents,
        1,
        &mut stack,
    );
    while let Some((base, depth)) = stack.pop() {
        if depth > 128 || !visited.insert(base.id.as_str()) {
            continue;
        }
        implementors
            .entry(base.id.as_str())
            .or_default()
            .push(class);
        push_direct_bases(
            base.id.as_str(),
            implements_targets,
            parents,
            depth + 1,
            &mut stack,
        );
    }
}

fn push_direct_bases<'a>(
    id: &str,
    implements_targets: &HashMap<&'a str, Vec<&'a Node>>,
    parents: &HashMap<&'a str, Option<Vec<&'a Node>>>,
    next_depth: usize,
    stack: &mut Vec<(&'a Node, usize)>,
) {
    for base in implements_targets
        .get(id)
        .into_iter()
        .flatten()
        .copied()
        .chain(
            parents
                .get(id)
                .and_then(|o| o.as_ref())
                .into_iter()
                .flatten()
                .copied(),
        )
    {
        stack.push((base, next_depth));
    }
}

fn validate_chain<'a>(
    class: &'a str,
    parents: &HashMap<&'a str, Option<Vec<&'a Node>>>,
    states: &mut HashMap<&'a str, u8>,
    invalid: &mut HashSet<&'a str>,
    depth: usize,
) -> bool {
    if states.get(class) == Some(&2) {
        return !invalid.contains(class);
    }
    if depth >= 128 || states.get(class) == Some(&1) {
        invalid.insert(class);
        return false;
    }
    states.insert(class, 1);
    let valid = match parents.get(class) {
        Some(Some(bases)) => bases
            .iter()
            .all(|base| validate_chain(base.id.as_str(), parents, states, invalid, depth + 1)),
        Some(None) | None => false,
    };
    if !valid {
        invalid.insert(class);
    }
    states.insert(class, 2);
    valid
}

fn inherited<'a>(
    class: &'a Node,
    own: &HashMap<&'a str, MemberMap<'a>>,
    parents: &HashMap<&'a str, Option<Vec<&'a Node>>>,
    completed: &mut HashMap<&'a str, MemberMap<'a>>,
    visiting: &mut HashSet<&'a str>,
    depth: usize,
) -> MemberMap<'a> {
    if let Some(members) = completed.get(class.id.as_str()) {
        return members.clone();
    }
    let direct = own.get(class.id.as_str()).cloned().unwrap_or_default();
    if depth >= 128 || !visiting.insert(class.id.as_str()) {
        return direct;
    }
    let mut result = direct.clone();
    if let Some(Some(bases)) = parents.get(class.id.as_str()) {
        for base in bases {
            if visiting.contains(base.id.as_str()) {
                continue;
            }
            let base_members = inherited(base, own, parents, completed, visiting, depth + 1);
            merge_inherited_members(&direct, base_members, &mut result);
        }
    }
    visiting.remove(class.id.as_str());
    completed.insert(class.id.as_str(), result.clone());
    result
}

fn merge_inherited_members<'a>(
    direct: &MemberMap<'a>,
    base_members: MemberMap<'a>,
    result: &mut MemberMap<'a>,
) {
    for (key, methods) in base_members {
        if direct.contains_key(&key) {
            continue;
        }
        let candidates = result.entry(key).or_default();
        for method in methods {
            if !candidates.iter().any(|node| node.id == method.id) {
                candidates.push(method);
            }
        }
        candidates.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    }
}

/// Whether `class` or a workspace ancestor extends a base outside the workspace.
fn reaches_external(
    class: &str,
    parents: &HashMap<&str, Option<Vec<&Node>>>,
    external_bases: &HashSet<&str>,
    depth: usize,
) -> bool {
    external_bases.contains(class)
        || depth < 128
            && parents
                .get(class)
                .and_then(Option::as_ref)
                .is_some_and(|bases| {
                    bases.iter().any(|base| {
                        reaches_external(base.id.as_str(), parents, external_bases, depth + 1)
                    })
                })
}

fn collect_ts_contract_requirements<'a>(
    iface_id: &str,
    members: &HashMap<&'a str, MemberMap<'a>>,
    fields: &HashMap<&'a str, MemberMap<'a>>,
) -> Vec<(&'a str, MemberRequirement)> {
    use crate::models::{details::NodeDetailKey, tags::NodeKind};
    let mut req_map = HashMap::new();
    for (&(name, is_static), nodes) in members
        .get(iface_id)
        .into_iter()
        .chain(fields.get(iface_id))
        .flatten()
    {
        if is_static
            || nodes
                .iter()
                .all(|n| *n.detail_entry(NodeDetailKey::IS_OPTIONAL) == true)
        {
            continue;
        }
        let callable = nodes
            .iter()
            .any(|n| matches!(n.kind, NodeKind::Method | NodeKind::Function));
        let entry = req_map.entry(name).or_insert(MemberRequirement::Data);
        if callable {
            *entry = MemberRequirement::Callable;
        }
    }
    req_map.into_iter().collect()
}

fn collect_ts_candidate_capabilities<'a>(
    class_id: &str,
    members: &HashMap<&'a str, MemberMap<'a>>,
    fields: &HashMap<&'a str, MemberMap<'a>>,
) -> HashMap<&'a str, CandidateMemberKind> {
    use crate::models::{details::NodeDetailKey, tags::NodeKind};
    let ok = |n: &Node| {
        n.detail_entry(NodeDetailKey::RESTRICTED_VISIBILITY)
            .is_null()
            && *n.detail_entry(NodeDetailKey::IS_STUB) != true
            && *n.detail_entry(NodeDetailKey::IS_OPTIONAL) != true
    };
    let mut cap = HashMap::new();
    for (&(name, is_static), nodes) in members.get(class_id).into_iter().flatten() {
        if !is_static && nodes.iter().any(|n| n.kind != NodeKind::Field && ok(n)) {
            cap.insert(name, CandidateMemberKind::Callable);
        }
    }
    for (&(name, is_static), nodes) in fields.get(class_id).into_iter().flatten() {
        if !is_static && nodes.iter().any(|n| ok(n)) {
            cap.entry(name).or_insert(CandidateMemberKind::Data);
        }
    }
    cap
}

fn compute_ts_structural_implementors<'a>(
    classes: &[&'a Node],
    parents: &HashMap<&'a str, Option<Vec<&'a Node>>>,
    members: &HashMap<&'a str, MemberMap<'a>>,
    fields: &HashMap<&'a str, MemberMap<'a>>,
    nominal_implementors: &HashMap<&'a str, Vec<&'a Node>>,
    open: &HashSet<&'a str>,
) -> HashMap<&'a str, Vec<&'a Node>> {
    use crate::models::{details::NodeDetailKey, tags::NodeKind};
    let unmodeled: HashSet<&'a str> = classes
        .iter()
        .filter(|n| *n.detail_entry(NodeDetailKey::HAS_UNMODELED_SIGNATURES) == true)
        .map(|n| n.id.as_str())
        .collect();
    let contracts: Vec<StructuralContract<'a>> = classes
        .iter()
        .copied()
        .filter(|n| {
            n.kind == NodeKind::Interface
                && parents.get(n.id.as_str()).is_some_and(Option::is_some)
                && !open.contains(n.id.as_str())
                && !reaches_external(n.id.as_str(), parents, &unmodeled, 0)
        })
        .filter_map(|iface| {
            let required = collect_ts_contract_requirements(iface.id.as_str(), members, fields);
            let nominal = nominal_implementors
                .get(iface.id.as_str())
                .into_iter()
                .flatten()
                .map(|n| n.id.as_str())
                .collect();
            (!required.is_empty()).then_some(StructuralContract {
                id: iface.id.as_str(),
                required,
                nominal,
            })
        })
        .collect();
    if contracts.is_empty() {
        return HashMap::new();
    }
    let candidates: Vec<StructuralCandidate<'a>> = classes
        .iter()
        .copied()
        .filter(|c| {
            c.kind == NodeKind::Class && *c.detail_entry(NodeDetailKey::IS_ABSTRACT) != true
        })
        .filter_map(|node| {
            let members = collect_ts_candidate_capabilities(node.id.as_str(), members, fields);
            (!members.is_empty()).then_some(StructuralCandidate { node, members })
        })
        .collect();
    match_structural_implementors(&contracts, &candidates)
}
