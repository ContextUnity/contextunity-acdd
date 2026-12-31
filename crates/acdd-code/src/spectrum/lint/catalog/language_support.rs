//! Unsupported-language notes for built-in rule descriptions, derived from profile facts.

use crate::languages::profile::{language_profile::LanguageProfile, profile_owners};
use crate::lint_contract::BuiltinRuleId;

/// Fact a profile must publish for a rule to see its language.
#[derive(Clone, Copy)]
enum RequiredFact {
    Mutations,
    Signatures,
    EcosystemManifest,
}

const REQUIRED: &[(BuiltinRuleId, RequiredFact)] = &[
    (
        BuiltinRuleId::UnresolvedImport,
        RequiredFact::EcosystemManifest,
    ),
    (BuiltinRuleId::DesignDepthFieldLeak, RequiredFact::Mutations),
    (
        BuiltinRuleId::DesignDepthPassThrough,
        RequiredFact::Signatures,
    ),
    (
        BuiltinRuleId::DesignDepthTestOnlyParam,
        RequiredFact::Signatures,
    ),
];

/// Value-flow profiles own a mutation shape and publish signatures through their own hooks; grammar
/// profiles declare a [`SignatureSpec`](crate::languages::types::SignatureSpec).
fn supports(profile: &dyn LanguageProfile, fact: RequiredFact) -> bool {
    let mutations = profile_owners(profile.id()).mutation_shape.is_some();
    match fact {
        RequiredFact::Mutations => mutations,
        RequiredFact::EcosystemManifest => {
            crate::languages::types::Ecosystem::from_family(profile.family().0).is_some()
        }
        RequiredFact::Signatures => {
            mutations
                || profile
                    .syntax_grammar_spec()
                    .is_some_and(|spec| spec.signature.is_some())
        }
    }
}

/// `description` followed by the code languages whose profiles lack a fact the rule requires.
pub(crate) fn describe(rule: &str, description: &str) -> String {
    let required = REQUIRED
        .iter()
        .find(|(id, _)| id.as_str() == rule)
        .map(|&(_, fact)| fact);
    let mut unsupported: Vec<&str> = required.map_or_else(Vec::new, |fact| {
        crate::languages::profiles()
            .filter(|profile| !supports(*profile, fact))
            .map(|profile| profile.id())
            .collect()
    });
    unsupported.sort_unstable();
    unsupported.dedup();
    if unsupported.is_empty() {
        description.to_owned()
    } else {
        format!(
            "{description} Unsupported languages: {}.",
            unsupported.join(", ")
        )
    }
}
