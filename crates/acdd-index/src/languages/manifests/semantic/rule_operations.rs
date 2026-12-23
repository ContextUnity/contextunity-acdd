use crate::languages::manifests::projections::{Api, Slot};
use crate::semantic::types::{
    framework_facts::{ExtractionRuleOrigin, NamedBindingFact, NamedBindingRole, SymbolOperand},
    primitives::{SourcePosition, StaticString},
};

pub(crate) fn execute_registry_rule(
    rule: &crate::languages::manifests::syntax::SyntaxRule,
    position: SourcePosition,
    member: Option<&str>,
    key: StaticString,
    receiver: impl FnOnce() -> SymbolOperand,
    target: impl FnOnce() -> SymbolOperand,
) -> Option<NamedBindingFact> {
    let crate::languages::manifests::syntax::SyntaxOperation::NamedBinding {
        domain,
        binding:
            crate::languages::manifests::projections::NamedBindingForm::AssignmentDefinition {
                member: expected,
                ..
            },
    } = &rule.operation
    else {
        return None;
    };
    if member != Some(expected) {
        return None;
    }
    Some(NamedBindingFact {
        origin: ExtractionRuleOrigin::new(&rule.pack, rule.id.as_str()),
        position,
        domain: domain.clone(),
        key,
        role: NamedBindingRole::RegistryDefinition {
            receiver: receiver(),
            target: target(),
        },
    })
}

pub(crate) fn execute_named_route_rule(
    rule: &crate::languages::manifests::syntax::SyntaxRule,
    owner: &str,
    position: SourcePosition,
    prove: impl FnOnce(&str, &str, usize) -> Option<String>,
    facts: &mut crate::models::Facts,
) {
    let crate::languages::manifests::syntax::SyntaxOperation::NamedRouteCall {
        module,
        export,
        argument,
        expression_prefix,
    } = &rule.operation
    else {
        return;
    };
    let Some(name) = prove(module, export, *argument).filter(|name| {
        !name.is_empty()
            && name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.' | ':'))
    }) else {
        return;
    };
    facts.push_reference(crate::models::Reference {
        source: owner.to_owned(),
        dynamic: false,
        expression: format!("{expression_prefix}{name}"),
        kind: "references_route".into(),
        line: position.line,
        column: position.column,
        alias: None,
        module: None,
        receiver_hint: Some(crate::models::ReceiverHint::NamedRoute {
            origin: ExtractionRuleOrigin::new(&rule.pack, rule.id.as_str()),
            key: name,
        }),
        in_loop: false,
    });
}

pub(crate) fn execute_configuration_rule(
    rule: &crate::languages::manifests::syntax::SyntaxRule,
    path: &str,
    enabled: impl FnOnce(&str, &str) -> Option<bool>,
    declared: impl Fn(&str, &str, &str) -> bool,
    callable: impl FnOnce(
        &str,
        &crate::languages::manifests::syntax::CallableImports,
    ) -> Option<
        crate::semantic::types::framework_facts::CallableImportConfiguration,
    >,
) -> Option<crate::semantic::types::framework_facts::ComponentConfigurationFact> {
    let crate::languages::manifests::syntax::SyntaxOperation::ComponentEnvironment {
        config_file,
        config_callee,
        enabled_key,
        modules_key,
        modules,
        callable_imports,
        ..
    } = &rule.operation
    else {
        return None;
    };
    if path.rsplit('/').next() != Some(config_file.as_str()) {
        return None;
    }
    Some(
        crate::semantic::types::framework_facts::ComponentConfigurationFact {
            origin: ExtractionRuleOrigin::new(&rule.pack, rule.id.as_str()),
            enabled: enabled(config_callee, enabled_key)?,
            modules: modules
                .keys()
                .filter(|name| declared(config_callee, modules_key, name))
                .cloned()
                .collect(),
            callable_imports: callable_imports
                .as_ref()
                .and_then(|descriptor| callable(config_callee, descriptor)),
        },
    )
}

pub(crate) fn object_factory_matches(
    rule: &crate::languages::manifests::syntax::SyntaxRule,
    callee: &str,
) -> bool {
    matches!(&rule.operation, crate::languages::manifests::syntax::SyntaxOperation::ObjectFactory { callees, .. }
        if callees.iter().any(|configured| callee == configured || (configured.starts_with('.') && callee.ends_with(configured))))
}

pub(crate) fn object_factory_guard(
    rule: &crate::languages::manifests::syntax::SyntaxRule,
    binding: &str,
) -> bool {
    matches!(&rule.operation, crate::languages::manifests::syntax::SyntaxOperation::ObjectFactory { unshadowed_globals, .. }
        if unshadowed_globals.iter().any(|name| name == binding))
}

pub(crate) fn execute_object_factory_rule(
    rule: &crate::languages::manifests::syntax::SyntaxRule,
    callee: &str,
) -> Option<crate::semantic::types::framework_facts::ObjectOwnershipFact> {
    object_factory_matches(rule, callee).then(|| {
        let binding = callee.split('.').next().unwrap_or("");
        crate::semantic::types::framework_facts::ObjectOwnershipFact {
            origin: ExtractionRuleOrigin::new(&rule.pack, rule.id.as_str()),
            guard: object_factory_guard(rule, binding).then(|| binding.to_owned()),
        }
    })
}

pub(crate) fn projection_object_matches(
    rule: &crate::languages::manifests::syntax::SyntaxRule,
    api: impl Fn(&Api) -> bool,
    target: impl FnOnce(&Slot) -> bool,
    members: impl FnOnce(usize, &str, &str) -> bool,
) -> bool {
    use crate::languages::manifests::{
        projections::{DefinitionKind, NamedBindingForm},
        syntax::SyntaxOperation,
    };
    match &rule.operation {
        SyntaxOperation::NamedBinding {
            binding:
                NamedBindingForm::CallDefinition {
                    callee,
                    target: slot,
                    target_kind: DefinitionKind::Object,
                    ..
                },
            ..
        } => api(callee) && target(slot),
        SyntaxOperation::FactoryMembers {
            callee,
            argument,
            state_member,
            actions_member,
            ..
        } => api(callee) && members(*argument, state_member, actions_member),
        _ => false,
    }
}
