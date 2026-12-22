//! Constructors of embedded rule pack entries and their example fixtures.

use acdd_lint::{
    ArchRuleKind, ArchRuleSpec, ArchitectureConfig, BuiltinRuleId, CommonSettings, RuleExampleFile,
    RuleExampleFixture,
};

pub(in crate::db::lint) fn fixture_file(path: &str, code: &str) -> RuleExampleFile {
    RuleExampleFile {
        path: path.to_owned(),
        code: code.to_owned(),
    }
}

pub(in crate::db::lint) fn multi_fixture(
    name: &str,
    files: Vec<RuleExampleFile>,
) -> RuleExampleFixture {
    RuleExampleFixture {
        name: Some(name.to_owned()),
        files,
        ..Default::default()
    }
}

pub(in crate::db::lint) fn single_fixture(
    name: &str,
    path: &str,
    code: &str,
) -> RuleExampleFixture {
    RuleExampleFixture {
        name: Some(name.to_owned()),
        path: Some(path.to_owned()),
        code: Some(code.to_owned()),
        ..Default::default()
    }
}

pub(in crate::db::lint) fn builtin_rule(
    arch: &ArchitectureConfig,
    id: BuiltinRuleId,
) -> ArchRuleSpec {
    let rule = arch.settings.rule(id);
    ArchRuleSpec {
        id: id.to_string(),
        common: CommonSettings {
            enabled: Some(rule.enabled()),
            severity: Some(rule.severity()),
            invariant: rule.invariant().map(str::to_owned),
            ..Default::default()
        },
        kind: ArchRuleKind::Builtin,
        from: None,
        to: None,
        owner_paths: Vec::new(),
        entrypoints: Vec::new(),
        zones: Vec::new(),
        depth: None,
        edge_kinds: Vec::new(),
        confidences: Vec::new(),
        in_loop: None,
        consistent_param_types: false,
        forbid_external_symbols: Vec::new(),
        include_tests: false,
        ast_pattern: None,
        message: Some(rule.decl.description.to_owned()),
        fix: Some(rule.decl.fix.to_owned()),
        examples: None,
    }
}
