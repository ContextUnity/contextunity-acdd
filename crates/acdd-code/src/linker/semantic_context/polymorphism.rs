use super::context::Context;
use crate::languages::profile::member_index::LanguageMemberResult;
use crate::models::Node;
use hashbrown::HashSet;

/// Resolved polymorphic dispatch targets separated by nominal and structural satisfaction.
pub(in crate::linker) struct PolymorphicTargets<'a> {
    pub(in crate::linker) nominal: Vec<&'a Node>,
    pub(in crate::linker) structural: Vec<&'a Node>,
}

impl<'a> Context<'a> {
    pub(in crate::linker) fn is_abstract_contract(&self, candidate: &Node) -> bool {
        self.member_state(candidate.language.as_str())
            .is_some_and(|state| state.is_abstract_contract(candidate))
    }

    pub(in crate::linker) fn is_subscriptable_generic(&self, candidate: &Node) -> bool {
        self.member_state(candidate.language.as_str())
            .is_some_and(|state| state.is_subscriptable_generic(candidate))
    }

    pub(in crate::linker) fn polymorphic_implementors(
        &self,
        abstract_type: &Node,
        member: &str,
        contract_decl: &Node,
        caller_is_test: bool,
    ) -> Option<PolymorphicTargets<'a>> {
        let state = self.member_state(abstract_type.language.as_str())?;
        let impls = state.implementors(abstract_type)?;
        let mut seen = HashSet::new();
        let mut collect = |candidates: &[&Node]| {
            let mut methods = Vec::new();
            for implementor in candidates {
                if !caller_is_test && implementor.is_test {
                    continue;
                }
                if let LanguageMemberResult::Local(node) = self.lookup_language_member(
                    abstract_type.language.as_str(),
                    implementor,
                    member,
                    false,
                    contract_decl,
                ) {
                    if node.id != contract_decl.id && seen.insert(node.id.as_str()) {
                        methods.push(node);
                    }
                }
            }
            methods
        };
        let nominal = collect(impls.nominal);
        let structural = collect(impls.structural);
        (!nominal.is_empty() || !structural.is_empty()).then_some(PolymorphicTargets {
            nominal,
            structural,
        })
    }
}
