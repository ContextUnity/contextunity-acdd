use crate::ast::bindings::{binding_scope_kind, BindingCollector};
use crate::ast::declarations;
use crate::ast::syntax::{text, ScopeBindings};
use crate::ast::walk::walk_in_order;
use crate::languages::context::LanguageContext;
use crate::languages::manifests;
use crate::languages::manifests::framework::RoutePrefixRule;
use crate::languages::types::CompiledSyntaxGrammar;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tree_sitter::Node as Syntax;

/// Per-file route prefixes discovered from framework constructors and class decorators.
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct RouteContext {
    pub(super) main_walk: bool,
    pub(super) root: usize,
    pub(super) providers: Vec<(RoutePrefixRule, PrefixBindings)>,
    pub(crate) lexical: LexicalBindings,
    pub(super) prepared_bindings: HashMap<usize, ScopeBindings>,
    #[cfg(feature = "lang-python")]
    pub(super) defer_python_orm: bool,
}

#[derive(Debug, Default)]
pub(crate) struct LexicalBindings {
    pub(super) root: usize,
    pub(super) syntax: Option<Arc<CompiledSyntaxGrammar>>,
    #[cfg(feature = "lang-python")]
    pub(super) python_module: bool,
    pub(super) scopes: HashMap<usize, HashSet<String>>,
    #[cfg(feature = "lang-python")]
    pub(super) python_writes:
        HashMap<usize, crate::languages::programming::python::lexical::BindingWrites>,
    #[cfg(feature = "lang-python")]
    pub(super) python_class_lines: HashMap<usize, usize>,
}

impl LexicalBindings {
    fn record_scope(&mut self, scope_id: usize, names: HashSet<String>) {
        self.scopes.insert(scope_id, names);
    }

    /// Records what a closed Python scope wrote, and the line a class scope starts on.
    #[cfg(feature = "lang-python")]
    fn record_python_scope(
        &mut self,
        scope: Syntax<'_>,
        writes: crate::languages::programming::python::lexical::BindingWrites,
    ) {
        if scope.kind() == "class_definition" {
            self.python_class_lines
                .insert(scope.start_position().row + 1, scope.id());
        }
        self.python_writes.insert(scope.id(), writes);
    }
    #[cfg(feature = "lang-python")]
    fn python_scope<'tree>(&self, node: Syntax<'tree>, name: &str) -> Option<Syntax<'tree>> {
        if self.scopes.is_empty() {
            return None;
        }
        crate::languages::programming::python::lexical::lexical_binding_owner_with(node, |scope| {
            self.scopes
                .get(&scope.id())
                .is_some_and(|names| names.contains(name))
                || self
                    .python_writes
                    .get(&scope.id())
                    .is_some_and(|writes| writes.count(name) != 0)
        })
    }

    pub(crate) fn owner(&self, node: Syntax<'_>, name: &str) -> Option<usize> {
        if self.scopes.is_empty() {
            return None;
        }
        #[cfg(feature = "lang-python")]
        if self.python_module {
            return self.python_scope(node, name).map(|owner| owner.id());
        }
        let mut parent = node.parent();
        while let Some(scope) = parent {
            if binding_scope_kind(self.syntax.as_deref(), scope.kind_id())
                && self
                    .scopes
                    .get(&scope.id())
                    .is_some_and(|names| names.contains(name))
            {
                return Some(scope.id());
            }
            parent = scope.parent();
        }
        Some(self.root)
    }
}

#[derive(Debug, Default)]
pub(super) struct PrefixBindings {
    routers: HashMap<ReceiverBinding, Option<String>>,
    controllers: HashMap<usize, Option<String>>,
    attachments: HashMap<ReceiverBinding, Vec<(ReceiverBinding, Option<String>)>>,
    writes: HashMap<ReceiverBinding, usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ReceiverBinding {
    owner: usize,
    name: String,
}

fn receiver_binding(
    lexical: &LexicalBindings,
    node: Syntax<'_>,
    name: &str,
) -> Option<ReceiverBinding> {
    let head = name.split('.').next()?;
    Some(ReceiverBinding {
        owner: lexical.owner(node, head)?,
        name: name.into(),
    })
}

fn attachment_bindings(
    lexical: &LexicalBindings,
    node: Syntax<'_>,
    source: &str,
    configured: &str,
    child_argument: usize,
) -> Option<(ReceiverBinding, ReceiverBinding)> {
    let actual = callee(node, source).filter(|actual| callee_matches(actual, configured))?;
    let (parent, _) = actual.rsplit_once('.')?;
    let child = positional_argument(node, source, child_argument)
        .filter(|child| child.kind() == "identifier")?;
    Some((
        receiver_binding(lexical, node, text(child, source))?,
        receiver_binding(lexical, node, parent)?,
    ))
}

#[cfg(feature = "lang-python")]
fn python_summary_candidates(source: &str, rules: &LanguageContext) -> bool {
    use crate::languages::manifests::{
        projections::{Api, NamedBindingForm},
        syntax::SyntaxOperation,
        SemanticOperation,
    };
    let api_candidate = |api: &Api| match api {
        Api::Imported { module, export } => source.contains(module) && source.contains(export),
        Api::ConstructedMember {
            module,
            member,
            constructors,
        } => {
            source.contains(module)
                && source.contains(member)
                && constructors.iter().any(|export| source.contains(export))
        }
        Api::Global { .. } | Api::GlobalMember { .. } => true,
    };
    (source.contains('@')
        && rules.route_decorators.iter().any(|rule| {
            source.contains(&rule.callee)
                && (rule.callee.contains('.') || !rule.prefixes.is_empty())
        }))
        || rules.route_calls.iter().any(|rule| {
            source.contains(&rule.callee)
                && (rule.callee.contains('.') || !rule.prefixes.is_empty())
        })
        || rules
            .semantic_rules
            .iter()
            .filter(|rule| rule.active)
            .any(|rule| match &rule.rule.operation {
                SemanticOperation::SymbolAttachment {
                    language, callee, ..
                } if language == "python" => api_candidate(callee),
                SemanticOperation::EndpointProjection {
                    language,
                    callee,
                    attachment,
                    ..
                } if language == "python" => {
                    api_candidate(callee) && api_candidate(&attachment.callee)
                }
                SemanticOperation::ClassAttributeToTable {
                    language,
                    attribute,
                    bases,
                    ..
                } if language == "python" && !bases.is_empty() => source.contains(attribute),
                _ => false,
            })
        || rules
            .syntax_rules
            .iter()
            .filter(|rule| rule.language == "python")
            .any(|rule| match &rule.operation {
                SyntaxOperation::NamedBinding { binding, .. } => match binding {
                    NamedBindingForm::CallReference { callee, .. } => api_candidate(callee),
                    NamedBindingForm::AssignmentDefinition { member, .. } => {
                        source.contains(member)
                    }
                    _ => true,
                },
                _ => false,
            })
}

impl RouteContext {
    fn set_prepared_bindings(&mut self, prepared_bindings: HashMap<usize, ScopeBindings>) {
        self.prepared_bindings = prepared_bindings;
    }

    /// Clears the router prefixes of names that are not written exactly once.
    fn drop_rewritten_prefixes(&mut self, python_root: bool) {
        for (_, bindings) in &mut self.providers {
            for (name, prefix) in &mut bindings.routers {
                #[cfg(feature = "lang-python")]
                let writes = if python_root && !name.name.contains('.') {
                    self.lexical
                        .python_writes
                        .get(&name.owner)
                        .map_or(0, |writes| writes.count(&name.name))
                } else {
                    bindings.writes.get(name).copied().unwrap_or_default()
                };
                #[cfg(not(feature = "lang-python"))]
                let writes = {
                    let _ = python_root;
                    bindings.writes.get(name).copied().unwrap_or_default()
                };
                if writes != 1 {
                    *prefix = None;
                }
            }
        }
    }

    #[cfg(feature = "lang-python")]
    pub(crate) fn defer_python_orm(&self) -> bool {
        self.defer_python_orm
    }

    #[cfg(feature = "lang-python")]
    pub(crate) fn set_defer_python_orm(&mut self) {
        self.defer_python_orm = true;
    }
    #[cfg(feature = "lang-python")]
    pub(crate) fn python_module_write_count(&self, name: &str) -> usize {
        self.lexical
            .python_writes
            .get(&self.lexical.root)
            .map_or(0, |w| w.count(name))
    }

    #[cfg(feature = "lang-python")]
    pub(crate) fn python_class_write_count(&self, line: usize, name: &str) -> usize {
        self.lexical
            .python_class_lines
            .get(&line)
            .and_then(|id| self.lexical.python_writes.get(id))
            .map_or(0, |w| w.count(name))
    }
    pub(crate) fn prepare(
        root: Syntax<'_>,
        source: &str,
        rules: &LanguageContext,
        syntax: Option<Arc<CompiledSyntaxGrammar>>,
    ) -> Self {
        #[cfg(feature = "lang-python")]
        if root.kind() == "module"
            && *root.language() == tree_sitter_python::LANGUAGE.into()
            && root.parent().is_none()
            && !root.has_error()
        {
            return if python_summary_candidates(source, rules) {
                Self {
                    main_walk: true,
                    lexical: LexicalBindings {
                        syntax,
                        ..LexicalBindings::default()
                    },
                    ..Self::default()
                }
            } else {
                Self::build_with_python_admission(root, source, rules, syntax, Some(false))
            };
        }
        Self::build(root, source, rules, syntax)
    }

    pub(crate) fn uses_main_walk(&self) -> bool {
        self.main_walk
    }

    fn observe(&mut self, node: Syntax<'_>, source: &str, track_bare_writes: bool) {
        let assignment = matches!(node.kind(), "assignment" | "variable_declarator")
            .then(|| {
                let name = node
                    .child_by_field_name("left")
                    .or_else(|| node.child_by_field_name("name"))?;
                let value = node
                    .child_by_field_name("right")
                    .or_else(|| node.child_by_field_name("value"))?;
                Some((text(name, source), value, std::cell::OnceCell::new()))
            })
            .flatten();
        let is_call = matches!(node.kind(), "call" | "call_expression");
        let is_class = matches!(node.kind(), "class_definition" | "class_declaration");
        for (rule, bindings) in &mut self.providers {
            if let Some(assignment) = &assignment {
                Self::observe_assignment(
                    &self.lexical,
                    rule,
                    bindings,
                    node,
                    source,
                    assignment,
                    track_bare_writes,
                );
            }
            match rule {
                RoutePrefixRule::Attachment {
                    callee: configured,
                    child_argument,
                    prefix_keyword,
                } if is_call => {
                    let Some((child, parent)) = attachment_bindings(
                        &self.lexical,
                        node,
                        source,
                        configured,
                        *child_argument,
                    ) else {
                        continue;
                    };
                    let prefix = router_prefix(node, source, configured, prefix_keyword)
                        .flatten()
                        .map(str::to_owned);
                    bindings
                        .attachments
                        .entry(child)
                        .or_default()
                        .push((parent, prefix));
                }
                RoutePrefixRule::ClassDecorator { callee, argument } if is_class => {
                    if let Some(syntax) = self.lexical.syntax.as_deref() {
                        if let Some(prefix) =
                            controller_prefix(node, source, syntax, callee, *argument)
                        {
                            bindings
                                .controllers
                                .insert(node.id(), prefix.map(str::to_owned));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn observe_assignment(
        lexical: &LexicalBindings,
        rule: &RoutePrefixRule,
        bindings: &mut PrefixBindings,
        node: Syntax<'_>,
        source: &str,
        assignment: &(
            &str,
            Syntax<'_>,
            std::cell::OnceCell<Option<ReceiverBinding>>,
        ),
        track_bare_writes: bool,
    ) {
        let (name, value, binding) = assignment;
        let track_writes = track_bare_writes || name.contains('.');
        let prefix = match rule {
            RoutePrefixRule::Constructor { callee, keyword } => {
                router_prefix(*value, source, callee, keyword)
            }
            _ => None,
        };
        let Some(binding) = (track_writes || prefix.is_some())
            .then(|| binding.get_or_init(|| receiver_binding(lexical, node, name)))
            .and_then(Option::as_ref)
        else {
            return;
        };
        if track_writes {
            *bindings.writes.entry(binding.clone()).or_default() += 1;
        }
        if let Some(prefix) = prefix {
            bindings
                .routers
                .insert(binding.clone(), prefix.map(str::to_owned));
        }
    }

    pub(crate) fn build(
        root: Syntax<'_>,
        source: &str,
        rules: &LanguageContext,
        syntax: Option<Arc<CompiledSyntaxGrammar>>,
    ) -> Self {
        Self::build_with_python_admission(root, source, rules, syntax, None)
    }

    fn build_with_python_admission(
        root: Syntax<'_>,
        source: &str,
        rules: &LanguageContext,
        syntax: Option<Arc<CompiledSyntaxGrammar>>,
        python_admission: Option<bool>,
    ) -> Self {
        let mut builder = RouteContextBuilder::new_with_python_admission(
            root,
            source,
            rules,
            syntax,
            python_admission,
        );
        if builder.active {
            walk_in_order(root, false, &mut |node, entering| {
                let kind = if entering { node.kind() } else { "" };
                builder.observe_with_kind(node, kind, entering);
            });
        }
        builder.finish()
    }

    #[cfg(feature = "lang-python")]
    pub(crate) fn lexical_scope<'tree>(
        &self,
        node: Syntax<'tree>,
        name: &str,
    ) -> Option<Syntax<'tree>> {
        if self.lexical.python_module {
            return self.lexical.python_scope(node, name);
        }
        let owner = self.lexical.owner(node, name)?;
        crate::ast::walk::ancestors(node).find(|scope| scope.id() == owner)
    }

    /// Moves raw Python summaries into the consuming traversal without retaining a copy.
    pub(crate) fn take_python_bindings(&mut self) -> HashMap<usize, ScopeBindings> {
        std::mem::take(&mut self.prepared_bindings)
    }

    /// Returns completed Python write multiplicity, including wildcard uncertainty.
    #[cfg(feature = "lang-python")]
    pub(crate) fn lexical_write_count(&self, owner: usize, name: &str) -> usize {
        self.lexical
            .python_writes
            .get(&owner)
            .map_or(0, |writes| writes.count(name))
    }

    pub(super) fn prefix_for(
        &self,
        node: Syntax<'_>,
        route_callee: &str,
        allowed: &[RoutePrefixRule],
    ) -> Result<Option<String>, ()> {
        let mut ancestor = self
            .providers
            .iter()
            .any(|(rule, bindings)| allowed.contains(rule) && !bindings.controllers.is_empty())
            .then_some(node);
        while let Some(current) = ancestor {
            let prefixes: Vec<_> = self
                .providers
                .iter()
                .filter(|(rule, _)| allowed.contains(rule))
                .filter_map(|(_, bindings)| bindings.controllers.get(&current.id()))
                .collect();
            if !prefixes.is_empty() {
                return match prefixes.as_slice() {
                    [Some(prefix)] => Ok(Some(prefix.clone())),
                    _ => Err(()),
                };
            }
            ancestor = current.parent();
        }
        let Some((receiver, _)) = route_callee.rsplit_once('.') else {
            return Ok(None);
        };
        let Some(binding) = receiver_binding(&self.lexical, node, receiver) else {
            return Err(());
        };
        if !self
            .providers
            .iter()
            .filter(|(rule, _)| allowed.contains(rule))
            .any(|(_, bindings)| bindings.routers.contains_key(&binding))
        {
            if binding.owner != self.root
                || self
                    .providers
                    .iter()
                    .filter(|(rule, _)| allowed.contains(rule))
                    .any(|(_, bindings)| bindings.routers.keys().any(|key| key.name == receiver))
            {
                return Err(());
            }
            return Ok(None);
        }
        self.receiver_prefix(&binding, allowed, &mut Vec::new())
            .map(Some)
    }

    fn receiver_prefix(
        &self,
        receiver: &ReceiverBinding,
        allowed: &[RoutePrefixRule],
        visited: &mut Vec<ReceiverBinding>,
    ) -> Result<String, ()> {
        if visited.len() >= 32 || visited.iter().any(|name| name == receiver) {
            return Err(());
        }
        visited.push(receiver.clone());
        let prefixes: Vec<_> = self
            .providers
            .iter()
            .filter(|(rule, _)| allowed.contains(rule))
            .filter_map(|(_, bindings)| bindings.routers.get(receiver))
            .collect();
        let prefix = match prefixes.as_slice() {
            [Some(prefix)] => prefix.clone(),
            _ => return Err(()),
        };
        let attachments: Vec<_> = self
            .providers
            .iter()
            .filter(|(rule, _)| allowed.contains(rule))
            .flat_map(|(_, bindings)| bindings.attachments.get(receiver).into_iter().flatten())
            .collect();
        match attachments.as_slice() {
            [] => Ok(prefix),
            [(parent, Some(attached))] => {
                let root = self.receiver_prefix(parent, allowed, visited)?;
                Ok(prefixed_path(
                    Some(&prefixed_path(Some(&root), attached)),
                    &prefix,
                ))
            }
            _ => Err(()),
        }
    }

    pub(super) fn is_router_receiver(
        &self,
        node: Syntax<'_>,
        route_callee: &str,
        allowed: &[RoutePrefixRule],
    ) -> bool {
        let Some((receiver, _)) = route_callee.rsplit_once('.') else {
            return false;
        };
        let Some(binding) = receiver_binding(&self.lexical, node, receiver) else {
            return false;
        };
        self.providers
            .iter()
            .filter(|(rule, _)| allowed.contains(rule))
            .any(|(_, bindings)| bindings.routers.contains_key(&binding))
    }
}

pub(crate) struct RouteContextBuilder<'source, 'tree> {
    root: Syntax<'tree>,
    source: &'source str,
    context: RouteContext,
    active: bool,
    #[cfg(feature = "lang-python")]
    python_root: bool,
    candidates: Vec<Syntax<'tree>>,
    prepared_bindings: HashMap<usize, ScopeBindings>,
    collectors: Vec<(Syntax<'tree>, BindingCollector<'source, 'tree>)>,
    #[cfg(feature = "lang-python")]
    python_collectors: Vec<(
        Syntax<'tree>,
        crate::languages::programming::python::lexical::BindingWriteCollector<'source, 'tree>,
    )>,
}

impl<'source, 'tree> RouteContextBuilder<'source, 'tree> {
    fn inactive(context: RouteContext, root: Syntax<'tree>, source: &'source str) -> Self {
        Self {
            root,
            source,
            context,
            active: false,
            #[cfg(feature = "lang-python")]
            python_root: root.kind() == "module",
            candidates: Vec::new(),
            prepared_bindings: HashMap::new(),
            collectors: Vec::new(),
            #[cfg(feature = "lang-python")]
            python_collectors: Vec::new(),
        }
    }

    /// Reuses the Python admission already established by RouteContext::prepare.
    pub(crate) fn for_main_walk(
        root: Syntax<'tree>,
        source: &'source str,
        rules: &LanguageContext,
        syntax: Option<Arc<CompiledSyntaxGrammar>>,
    ) -> Self {
        Self::new_with_python_admission(root, source, rules, syntax, Some(true))
    }

    fn new_with_python_admission(
        root: Syntax<'tree>,
        source: &'source str,
        rules: &LanguageContext,
        syntax: Option<Arc<CompiledSyntaxGrammar>>,
        python_admission: Option<bool>,
    ) -> Self {
        let mut tree_root = root;
        while let Some(parent) = tree_root.parent() {
            tree_root = parent;
        }
        let mut context = RouteContext {
            root: root.id(),
            lexical: LexicalBindings {
                root: tree_root.id(),
                syntax,
                #[cfg(feature = "lang-python")]
                python_module: tree_root.kind() == "module",
                ..LexicalBindings::default()
            },
            ..RouteContext::default()
        };
        if python_admission == Some(false) {
            return Self::inactive(context, root, source);
        }
        #[cfg(feature = "lang-typescript")]
        if root.kind() == "program"
            && root.parent().is_none()
            && !root.has_error()
            && [
                tree_sitter_javascript::LANGUAGE.into(),
                tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
                tree_sitter_typescript::LANGUAGE_TSX.into(),
            ]
            .iter()
            .any(|language| *root.language() == *language)
            && !rules
                .route_decorators
                .iter()
                .map(|rule| (&rule.callee, &rule.prefixes))
                .chain(
                    rules
                        .route_calls
                        .iter()
                        .map(|rule| (&rule.callee, &rule.prefixes)),
                )
                .any(|(callee, prefixes)| {
                    source.contains(callee) && (callee.contains('.') || !prefixes.is_empty())
                })
        {
            // Only matching dotted or prefix-bearing route rows can observe
            // these summaries. Other semantic producers use their own facts.
            return Self::inactive(context, root, source);
        }
        #[cfg(feature = "lang-python")]
        if python_admission.is_none()
            && root.kind() == "module"
            && *root.language() == tree_sitter_python::LANGUAGE.into()
            && root.parent().is_none()
            && !root.has_error()
            && !python_summary_candidates(source, rules)
        {
            // No configured consumer can observe these summaries. The main
            // extractor retains its normal binding collector fallback.
            return Self::inactive(context, root, source);
        }
        for rule in rules
            .route_decorators
            .iter()
            .flat_map(|rule| &rule.prefixes)
            .chain(rules.route_calls.iter().flat_map(|rule| &rule.prefixes))
        {
            if !context
                .providers
                .iter()
                .any(|(existing, _)| existing == rule)
            {
                context
                    .providers
                    .push((rule.clone(), PrefixBindings::default()));
            }
        }
        let semantic_bindings = rules.semantic_rules.iter().any(|rule| {
            rule.active
                && matches!(
                    rule.rule.operation,
                    manifests::semantic::SemanticOperation::SymbolAttachment { .. }
                        | manifests::semantic::SemanticOperation::EndpointProjection { .. }
                )
        }) || rules.syntax_rules.iter().any(|rule| {
            rule.language == "python"
                && matches!(
                    rule.operation,
                    manifests::syntax::SyntaxOperation::NamedBinding { .. }
                        | manifests::syntax::SyntaxOperation::ClassMethodRegistration { .. }
                )
        });
        if rules.route_decorators.is_empty() && rules.route_calls.is_empty() && !semantic_bindings {
            return Self::inactive(context, root, source);
        }

        let mut builder = Self::inactive(context, root, source);
        builder.active = true;
        builder
    }

    pub(crate) fn observe_with_kind(
        &mut self,
        node: Syntax<'tree>,
        kind: &str,
        entering: bool,
    ) -> bool {
        if !self.active {
            return false;
        }
        if !entering {
            return self.exit_node(node);
        }
        self.enter_node(node, kind);
        false
    }

    fn enter_node(&mut self, node: Syntax<'tree>, kind: &str) {
        let syntax = self.context.lexical.syntax.as_deref();
        let scope = node == self.root || binding_scope_kind(syntax, node.kind_id());
        if let Some((_, collector)) = self.collectors.last_mut() {
            collector.enter(node);
            if scope {
                collector.exit();
            }
        }
        if scope {
            let mut collector = BindingCollector::new_with_syntax(
                node,
                self.source,
                self.context.lexical.syntax.clone(),
            );
            collector.enter(node);
            self.collectors.push((node, collector));
        }
        #[cfg(feature = "lang-python")]
        if self.python_root {
            let python_scope =
                matches!(kind, "module" | "function_definition" | "class_definition");
            if let Some((_, collector)) = self.python_collectors.last_mut() {
                collector.enter(node, kind);
                if python_scope {
                    collector.exit();
                }
            }
            if python_scope {
                let mut collector =
                    crate::languages::programming::python::lexical::BindingWriteCollector::new(
                        node,
                        self.source,
                    );
                collector.enter(node, kind);
                self.python_collectors.push((node, collector));
            }
        }
        if !self.context.providers.is_empty()
            && matches!(
                kind,
                "assignment"
                    | "variable_declarator"
                    | "call"
                    | "call_expression"
                    | "class_definition"
                    | "class_declaration"
            )
        {
            self.candidates.push(node);
        }
    }

    fn exit_node(&mut self, node: Syntax<'tree>) -> bool {
        #[cfg(feature = "lang-python")]
        if self.python_root {
            if self
                .python_collectors
                .last()
                .is_some_and(|(scope_node, _)| *scope_node == node)
            {
                let (scope_node, collector) = self
                    .python_collectors
                    .pop()
                    .expect("Python scope entry precedes exit");
                self.context
                    .lexical
                    .record_python_scope(scope_node, collector.finish());
            } else if let Some((_, collector)) = self.python_collectors.last_mut() {
                collector.exit();
            }
        }
        if self
            .collectors
            .last()
            .is_some_and(|(scope_node, _)| *scope_node == node)
        {
            let (scope_node, collector) = self.collectors.pop().expect("scope entry precedes exit");
            let bindings = collector.finish();
            #[cfg(feature = "lang-python")]
            let (names, prepared_bindings): (HashSet<_>, bool) =
                if self.context.lexical.python_module {
                    let writes = self.context.lexical.python_writes.get(&scope_node.id());
                    let names = bindings
                        .all
                        .iter()
                        .filter(|name| writes.is_none_or(|writes| writes.count(name) == 0))
                        .cloned()
                        .collect();
                    self.prepared_bindings.insert(scope_node.id(), bindings);
                    (names, true)
                } else {
                    (bindings.all.into_iter().collect(), false)
                };
            #[cfg(not(feature = "lang-python"))]
            let (names, prepared_bindings): (HashSet<_>, bool) =
                (bindings.all.into_iter().collect(), false);
            #[cfg(feature = "lang-python")]
            let names = {
                let mut names = names;
                if self.python_root {
                    let writes = self.context.lexical.python_writes.get(&scope_node.id());
                    names.extend(
                        crate::languages::programming::python::lexical::type_parameter_names(
                            scope_node,
                            self.source,
                        )
                        .into_iter()
                        .filter(|name| {
                            !self.context.lexical.python_module
                                || writes.is_none_or(|writes| writes.count(name) == 0)
                        }),
                    );
                }
                names
            };
            self.context.lexical.record_scope(scope_node.id(), names);
            return prepared_bindings;
        } else if let Some((_, collector)) = self.collectors.last_mut() {
            collector.exit();
        }
        false
    }

    pub(crate) fn take_bindings(&mut self, node: Syntax<'_>) -> Option<ScopeBindings> {
        self.prepared_bindings.remove(&node.id())
    }

    pub(crate) fn finish(mut self) -> RouteContext {
        #[cfg(feature = "lang-python")]
        let track_bare_writes = !self.python_root;
        #[cfg(not(feature = "lang-python"))]
        let track_bare_writes = true;
        for candidate in self.candidates {
            self.context
                .observe(candidate, self.source, track_bare_writes);
        }
        #[cfg(feature = "lang-python")]
        let python_root = self.python_root;
        #[cfg(not(feature = "lang-python"))]
        let python_root = false;
        self.context.drop_rewritten_prefixes(python_root);
        self.context.set_prepared_bindings(self.prepared_bindings);

        self.context
    }
}

pub(super) fn route_literal<'a>(node: Syntax<'_>, source: &'a str) -> Option<&'a str> {
    if !matches!(node.kind(), "string" | "string_literal") {
        return None;
    }
    let value = text(node, source);
    let bytes = value.as_bytes();
    let quote = bytes.first().copied()?;
    (matches!(quote, b'\'' | b'"') && value.len() >= 2 && bytes.last() == Some(&quote))
        .then(|| &value[1..value.len() - 1])
}
pub(super) fn callee<'source>(node: Syntax<'_>, source: &'source str) -> Option<&'source str> {
    node.child_by_field_name("function")
        .map(|f| &source[f.byte_range()])
}
pub(super) fn callee_matches(actual: &str, configured: &str) -> bool {
    actual == configured || (configured.starts_with('.') && actual.ends_with(configured))
}
pub(super) fn positional_argument<'t>(
    node: Syntax<'t>,
    source: &str,
    idx: usize,
) -> Option<Syntax<'t>> {
    let args = node.child_by_field_name("arguments")?;
    let mut cursor = args.walk();
    let result = args
        .named_children(&mut cursor)
        .filter(|child| !matches!(child.kind(), "keyword_argument" | "comment"))
        .nth(idx)
        .filter(|arg| !text(*arg, source).is_empty());
    result
}
pub(super) fn positional_arguments<'t>(node: Syntax<'t>) -> Vec<Syntax<'t>> {
    let Some(args) = node.child_by_field_name("arguments") else {
        return Vec::new();
    };
    let mut cursor = args.walk();
    args.named_children(&mut cursor)
        .filter(|child| !matches!(child.kind(), "keyword_argument" | "comment"))
        .collect()
}
pub(super) fn router_prefix<'s>(
    value: Syntax<'_>,
    source: &'s str,
    configured: &str,
    keyword: &str,
) -> Option<Option<&'s str>> {
    if !matches!(value.kind(), "call" | "call_expression")
        || !callee_matches(callee(value, source)?, configured)
    {
        return None;
    }
    let Some(args) = value.child_by_field_name("arguments") else {
        return Some(None);
    };
    let mut cursor = args.walk();
    for arg in args.named_children(&mut cursor) {
        if arg.kind() == "keyword_argument"
            && arg
                .child_by_field_name("name")
                .is_some_and(|n| text(n, source) == keyword)
        {
            return Some(
                arg.child_by_field_name("value")
                    .and_then(|v| route_literal(v, source)),
            );
        }
    }
    Some(Some(""))
}
pub(super) fn controller_prefix<'s>(
    node: Syntax<'_>,
    source: &'s str,
    syntax: &CompiledSyntaxGrammar,
    configured: &str,
    argument: usize,
) -> Option<Option<&'s str>> {
    let mut matches = declarations::decorators(node, syntax)
        .into_iter()
        .filter_map(|dec| {
            let call = dec
                .named_child(0)
                .filter(|c| matches!(c.kind(), "call" | "call_expression"))?;
            callee_matches(callee(call, source)?, configured).then(|| {
                positional_argument(call, source, argument)
                    .map_or(Some(""), |v| route_literal(v, source))
            })
        });
    let first = matches.next()?;
    Some(matches.next().is_none().then_some(first).flatten())
}
pub(crate) fn prefixed_path(prefix: Option<&str>, path: &str) -> String {
    let Some(prefix) = prefix.filter(|p| !p.is_empty()) else {
        return path.to_owned();
    };
    let mut joined = format!("{}/{}", prefix.trim_matches('/'), path.trim_matches('/'));
    if prefix.starts_with('/') || path.starts_with('/') {
        joined.insert(0, '/');
    }
    if path.ends_with('/') && !joined.ends_with('/') {
        joined.push('/');
    }
    joined
}
