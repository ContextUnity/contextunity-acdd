//! Language-dispatched incremental scope analysis state for single-pass AST DFS.

use super::syntax::{ScopeBindings, ScopeVisitor, Syntax};
use crate::languages::{
    support::value_flow_core::GenericScopeAnalysis, types::CompiledSyntaxGrammar,
};
use std::{collections::HashSet, marker::PhantomData, sync::Arc};

enum LanguageAnalysis<'source, 'tree> {
    #[cfg(feature = "lang-python")]
    Python(
        Box<
            crate::languages::programming::python::value_flow::PythonValueFlowCollector<
                'source,
                'tree,
            >,
        >,
    ),
    #[cfg(feature = "lang-rust")]
    Rust(
        Box<
            crate::languages::programming::rust::value_flow::collector::RustValueFlowCollector<
                'source,
                'tree,
            >,
        >,
    ),
    #[cfg(feature = "lang-typescript")]
    TypeScript(
        Box<
            crate::languages::programming::typescript::value_flow::TypeScriptValueFlowCollector<
                'source,
                'tree,
            >,
        >,
    ),
    Generic(Box<GenericScopeAnalysis<'source, 'tree>>),
    #[cfg(test)]
    Traced {
        inner: Box<ScopeAnalysis<'source, 'tree>>,
        on_finish: Box<dyn FnOnce()>,
    },
    Marker(PhantomData<(&'source str, Syntax<'tree>)>),
}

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
    state: Option<LanguageAnalysis<'source, 'tree>>,
    marker: PhantomData<(&'source str, Syntax<'tree>)>,
}

impl Default for ScopeAnalysis<'_, '_> {
    fn default() -> Self {
        Self {
            state: Some(LanguageAnalysis::Marker(PhantomData)),
            marker: PhantomData,
        }
    }
}

impl<'source, 'tree> ScopeAnalysis<'source, 'tree> {
    #[cfg(feature = "lang-python")]
    pub(crate) fn python(root: Syntax<'tree>, source: &'source str) -> Self {
        Self {
            state: Some(LanguageAnalysis::Python(Box::new(
                crate::languages::programming::python::value_flow::PythonValueFlowCollector::new(
                    root,
                    source,
                    root.kind() == "module",
                ),
            ))),
            marker: PhantomData,
        }
    }

    #[cfg(feature = "lang-rust")]
    pub(crate) fn rust(root: Syntax<'tree>, source: &'source str) -> Self {
        Self {
            state: Some(LanguageAnalysis::Rust(Box::new(
                crate::languages::programming::rust::value_flow::collector::RustValueFlowCollector::new(
                    root, source,
                ),
            ))),
            marker: PhantomData,
        }
    }

    #[cfg(feature = "lang-typescript")]
    pub(crate) fn typescript(root: Syntax<'tree>, source: &'source str) -> Self {
        Self {
            state: Some(LanguageAnalysis::TypeScript(Box::new(
                crate::languages::programming::typescript::value_flow::TypeScriptValueFlowCollector::new(
                    root, source,
                ),
            ))),
            marker: PhantomData,
        }
    }

    pub(crate) fn generic(
        root: Syntax<'tree>,
        source: &'source str,
        compiled: Arc<CompiledSyntaxGrammar>,
        syntax: &'static crate::languages::types::TypeSyntax,
    ) -> Self {
        Self {
            state: Some(LanguageAnalysis::Generic(Box::new(
                GenericScopeAnalysis::new(root, source, compiled, syntax),
            ))),
            marker: PhantomData,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_finish_hook(self, on_finish: impl FnOnce() + 'static) -> Self {
        Self {
            state: Some(LanguageAnalysis::Traced {
                inner: Box::new(self),
                on_finish: Box::new(on_finish),
            }),
            marker: PhantomData,
        }
    }

    pub(crate) fn visit(&mut self, event: ScopeEvent<'tree, '_>) {
        let visitor: &mut dyn ScopeVisitor<'source, 'tree> = match self.state.as_mut() {
            #[cfg(feature = "lang-python")]
            Some(LanguageAnalysis::Python(visitor)) => &mut **visitor,
            #[cfg(feature = "lang-rust")]
            Some(LanguageAnalysis::Rust(visitor)) => &mut **visitor,
            #[cfg(feature = "lang-typescript")]
            Some(LanguageAnalysis::TypeScript(visitor)) => &mut **visitor,
            Some(LanguageAnalysis::Generic(visitor)) => &mut **visitor,
            #[cfg(test)]
            Some(LanguageAnalysis::Traced { inner, .. }) => return inner.visit(event),
            Some(LanguageAnalysis::Marker(_)) | None => return,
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
        match self.state.as_ref() {
            #[cfg(feature = "lang-python")]
            Some(LanguageAnalysis::Python(visitor)) => ScopeVisitor::wants_suspended(&**visitor),
            #[cfg(feature = "lang-rust")]
            Some(LanguageAnalysis::Rust(visitor)) => ScopeVisitor::wants_suspended(&**visitor),
            #[cfg(feature = "lang-typescript")]
            Some(LanguageAnalysis::TypeScript(visitor)) => visitor.wants_suspended(),
            Some(LanguageAnalysis::Generic(visitor)) => visitor.wants_suspended(),
            #[cfg(test)]
            Some(LanguageAnalysis::Traced { inner, .. }) => inner.wants_suspended(),
            Some(LanguageAnalysis::Marker(_)) | None => false,
        }
    }

    pub fn module_exports(
        &self,
        bindings: &ScopeBindings,
    ) -> Option<(
        Vec<crate::semantic::types::model::ExportBinding>,
        serde_json::Value,
    )> {
        match self.state.as_ref() {
            #[cfg(feature = "lang-python")]
            Some(LanguageAnalysis::Python(visitor)) => {
                ScopeVisitor::module_exports(&**visitor, bindings)
            }
            #[cfg(feature = "lang-rust")]
            Some(LanguageAnalysis::Rust(visitor)) => visitor.module_exports(bindings),
            #[cfg(feature = "lang-typescript")]
            Some(LanguageAnalysis::TypeScript(visitor)) => visitor.module_exports(bindings),
            Some(LanguageAnalysis::Generic(visitor)) => visitor.module_exports(bindings),
            #[cfg(test)]
            Some(LanguageAnalysis::Traced { inner, .. }) => inner.module_exports(bindings),
            Some(LanguageAnalysis::Marker(_)) | None => None,
        }
    }

    pub fn finish(
        self,
        collect_module_aliases: bool,
    ) -> (
        crate::semantic::types::model::ValueFlowFacts,
        Option<HashSet<String>>,
    ) {
        match self.state {
            #[cfg(feature = "lang-python")]
            Some(LanguageAnalysis::Python(visitor)) => visitor.finish(collect_module_aliases),
            #[cfg(feature = "lang-rust")]
            Some(LanguageAnalysis::Rust(visitor)) => visitor.finish(collect_module_aliases),
            #[cfg(feature = "lang-typescript")]
            Some(LanguageAnalysis::TypeScript(visitor)) => visitor.finish(collect_module_aliases),
            Some(LanguageAnalysis::Generic(visitor)) => visitor.finish(collect_module_aliases),
            #[cfg(test)]
            Some(LanguageAnalysis::Traced { inner, on_finish }) => {
                let result = inner.finish(collect_module_aliases);
                on_finish();
                result
            }
            Some(LanguageAnalysis::Marker(_)) | None => (Default::default(), None),
        }
    }
}
