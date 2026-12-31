//! Language-dispatched incremental scope analysis state for single-pass AST DFS.

use super::syntax::{ScopeBindings, ScopeVisitor, Syntax};
use std::{collections::HashSet, marker::PhantomData};

/// One shared-traversal event delivered to the language analysis.
pub(crate) enum ScopeEvent<'tree, 'kind> {
    Enter(Syntax<'tree>, &'kind str),
    Exit(Syntax<'tree>),
    Module(Syntax<'tree>, bool),
    EnterSuspended(Syntax<'tree>),
    ExitSuspended(Syntax<'tree>),
}

/// Incremental language body analysis driven exclusively by shared traversal events.
pub struct ScopeAnalysis<'source, 'tree> {
    visitor: Option<Box<dyn ScopeVisitor<'source, 'tree> + 'tree>>,
    #[cfg(test)]
    on_finish: Option<Box<dyn FnOnce()>>,
    marker: PhantomData<(&'source str, Syntax<'tree>)>,
}

impl Default for ScopeAnalysis<'_, '_> {
    fn default() -> Self {
        Self {
            visitor: None,
            #[cfg(test)]
            on_finish: None,
            marker: PhantomData,
        }
    }
}

impl<'source, 'tree> ScopeAnalysis<'source, 'tree> {
    /// Wrap a language-owned [`ScopeVisitor`] without coupling `ast/scope_analysis.rs` to `languages/`.
    pub(crate) fn from_visitor(visitor: impl ScopeVisitor<'source, 'tree> + 'tree) -> Self {
        Self {
            visitor: Some(Box::new(visitor)),
            #[cfg(test)]
            on_finish: None,
            marker: PhantomData,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_finish_hook(mut self, on_finish: impl FnOnce() + 'static) -> Self {
        self.on_finish = Some(Box::new(on_finish));
        self
    }

    pub(crate) fn visit(&mut self, event: ScopeEvent<'tree, '_>) {
        let Some(visitor) = self.visitor.as_deref_mut() else {
            return;
        };
        match event {
            ScopeEvent::Enter(node, kind) => visitor.enter_with_kind(node, kind),
            ScopeEvent::Exit(node) => visitor.exit(node),
            ScopeEvent::Module(node, entering) => visitor.observe_module_event(node, entering),
            ScopeEvent::EnterSuspended(node) => visitor.enter_suspended(node),
            ScopeEvent::ExitSuspended(node) => visitor.exit_suspended(node),
        }
    }

    pub(crate) fn wants_suspended(&self) -> bool {
        self.visitor
            .as_deref()
            .is_some_and(ScopeVisitor::wants_suspended)
    }

    pub fn module_exports(
        &self,
        bindings: &ScopeBindings,
    ) -> Option<(
        Vec<crate::semantic::types::model::ExportBinding>,
        serde_json::Value,
    )> {
        self.visitor
            .as_deref()
            .and_then(|visitor| visitor.module_exports(bindings))
    }

    pub fn finish(
        self,
        collect_module_aliases: bool,
    ) -> (
        crate::semantic::types::model::ValueFlowFacts,
        Option<HashSet<String>>,
    ) {
        let result = match self.visitor {
            Some(visitor) => visitor.finish(collect_module_aliases),
            None => (Default::default(), None),
        };
        #[cfg(test)]
        if let Some(on_finish) = self.on_finish {
            on_finish();
        }
        result
    }
}
