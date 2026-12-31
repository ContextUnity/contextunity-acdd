//! Per-file HTML template reference resolution state.

pub(super) struct TemplateReferenceState<'a, 'b> {
    pub(super) templates: &'b super::templates::TemplateRegistry<'a>,
    pub(super) scripts: &'b super::scripts::ScriptRegistry<'a>,
    pub(super) loads: Vec<&'b crate::models::Reference>,
    pub(super) registry_rules: Vec<&'b crate::languages::manifests::syntax::SyntaxRule>,
    pub(super) rules: Vec<&'b crate::languages::manifests::syntax::SyntaxRule>,
}

impl crate::linker::profile::traits::ReferenceExtension for TemplateReferenceState<'_, '_> {
    fn builtin_in_scope(
        &self,
        expression: &str,
        reference: &crate::models::Reference,
        profile: Option<&dyn crate::languages::LanguageProfile>,
    ) -> Option<bool> {
        if !profile.is_some_and(|profile| profile.id() == "html") {
            return None;
        }
        if super::templates::match_template_symbol(expression, &self.rules, |tag, library| {
            self.loads.iter().any(|load| {
                load.expression == library
                    && load.line < reference.line
                    && load.alias.as_deref().is_none_or(|selected| selected == tag)
            })
        })
        .is_some()
        {
            return Some(true);
        }
        Some(
            expression.starts_with("template.")
                && profile.is_some_and(|profile| profile.builtin(expression)),
        )
    }
    fn syntax_rules(&self) -> &[&crate::languages::manifests::syntax::SyntaxRule] {
        &self.rules
    }
    fn candidates<'a>(
        &'a self,
        path: &str,
        owner: Option<&crate::models::Node>,
        reference: &crate::models::Reference,
        name: &str,
    ) -> Vec<&'a crate::models::Node> {
        use crate::models::{details::NodeDetailKey, tags::LanguageId, tags::NodeKind};
        let handler = owner.is_some_and(|owner| {
            owner.kind == NodeKind::TemplateScope
                && owner.detail_entry(NodeDetailKey::HTML_HANDLER) == true
        });
        // All classic code of a page sees the scripts that page loads; modules stay private.
        let classic = owner.is_some_and(|owner| {
            owner.language == LanguageId::Javascript && !owner.qualname.contains(".classic.module@")
        });
        if handler || classic && !self.scripts.declares_inline(path, name) {
            let found = self
                .scripts
                .providers(path, name, reference.line, reference.column);
            if handler || !found.is_empty() {
                return found;
            }
        }
        self.scripts.globals(path, name)
    }
    fn resolve(&self, phase: &mut crate::linker::profile::traits::ReferencePhase<'_, '_>) -> bool {
        super::expression_registry::resolve_reference(
            phase.input,
            self.templates,
            phase.path,
            &self.loads,
            &self.registry_rules,
            phase.reference,
            phase.graph,
        )
    }
}
