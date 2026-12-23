//! Owning mutators of [`ValueFlowFacts`].

use super::framework_facts::ComponentMacroFact;
use super::model::{BindingFact, FieldFact, ValueExpr, ValueFlowFacts};
use super::primitives::TypeExpr;

impl ValueFlowFacts {
    pub fn push_binding(&mut self, binding: BindingFact) {
        self.bindings.push(binding);
    }

    pub fn push_field(&mut self, field: FieldFact) {
        self.fields.push(field);
    }

    /// Replaces the bindings receiving a component macro's result with its declared annotation.
    pub fn annotate_macro_bindings(&mut self, fact: &ComponentMacroFact) {
        let (Some(binding), Some(annotation)) = (&fact.binding, &fact.annotation) else {
            return;
        };
        for value in &mut self.bindings {
            if value.name == *binding
                && matches!(&value.value, ValueExpr::Call { callee, .. } if *callee == fact.callee)
            {
                value.annotate(annotation.clone());
            }
        }
    }

    /// Records the declared return type unless one is already recorded.
    pub fn set_return_type_if_none(&mut self, return_type: Option<TypeExpr>) {
        if self.return_type.is_none() {
            self.return_type = return_type;
        }
    }

    /// Orders bindings and fields deterministically by position, then name.
    pub fn sort_facts(&mut self) {
        self.bindings.sort_by(|left, right| {
            left.position
                .cmp(&right.position)
                .then_with(|| left.name.cmp(&right.name))
        });
        self.fields.sort_by(|left, right| {
            left.position
                .cmp(&right.position)
                .then_with(|| left.name.cmp(&right.name))
        });
    }
}

impl ValueFlowFacts {
    /// Performs offset lines.
    pub fn offset_lines(&mut self, offset: usize) {
        if let Some(framework) = self.framework.as_mut() {
            framework.offset_fact_positions(offset);
        }
        for position in self
            .bindings
            .iter_mut()
            .map(|fact| &mut fact.position)
            .chain(self.branch_joins.iter_mut().map(|fact| &mut fact.position))
            .chain(self.immutable_initializers.iter_mut())
            .chain(self.fields.iter_mut().map(|fact| &mut fact.position))
        {
            position.line = position.line.saturating_add(offset);
        }
        fn offset_members(value: &mut ValueExpr, offset: usize) {
            match value {
                ValueExpr::Call {
                    site: Some(site), ..
                } => {
                    site.position.line = site.position.line.saturating_add(offset);
                    if let Some(receiver) = site.receiver.as_deref_mut() {
                        offset_members(receiver, offset);
                    }
                }
                ValueExpr::Object { members, .. } => {
                    for member in members {
                        member.position.line = member.position.line.saturating_add(offset);
                    }
                }
                ValueExpr::Scoped { value, .. }
                | ValueExpr::Project { value, .. }
                | ValueExpr::CallbackParam { callee: value, .. } => {
                    offset_members(value, offset);
                }
                ValueExpr::BranchJoin { alternatives } => {
                    for alternative in alternatives {
                        offset_members(alternative, offset);
                    }
                }
                _ => {}
            }
        }
        for value in self
            .bindings
            .iter_mut()
            .map(|fact| &mut fact.value)
            .chain(self.branch_joins.iter_mut().map(|fact| &mut fact.value))
            .chain(self.fields.iter_mut().map(|fact| &mut fact.value))
        {
            offset_members(value, offset);
        }
        if let Some(value) = self
            .framework
            .as_mut()
            .and_then(|framework| framework.return_value.as_mut())
        {
            offset_members(value, offset);
        }
    }
}
