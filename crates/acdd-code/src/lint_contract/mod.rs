//! Pure architectural, graph hygiene, and documentation lint contracts and configuration.

#![forbid(unsafe_code)]

#[macro_use]
mod closed_enums;
mod acdd_rule;
mod allow;
mod architecture;
mod ast_pattern;
mod check_input;
pub mod lint_file;
mod load;
mod metadata;
mod positions;
mod rule;
mod rule_examples;
mod selector;
mod settings;
pub use acdd_rule::parse_acdd_rule_block;
pub use allow::{
    parse_deferred_seams, qualname_matches_seam, AllowStatus, LintAllowEntry, LintAllowFile,
    DEFAULT_LINT_ALLOW_PATH,
};
pub use architecture::{
    external_symbol_matches_prefix, normalize_external_symbol_segments, ArchitectureConfig,
};
pub use ast_pattern::{AstMatch, AstPatternSpec};
#[cfg(any(test, feature = "test-support"))]
pub use check_input::lint_check_input_schema;
pub use closed_enums::{LintCategory, LintSeverity};
pub use lint_file::validate_lint_file_yaml;
pub use load::load_architecture;
pub use metadata::{DominanceRank, ScoreAxisId};
pub use positions::RuleSource;
pub use rule::{ArchRuleKind, ArchRuleSpec};
#[cfg(any(test, feature = "test-support"))]
pub use rule_examples::{RuleExampleFile, RuleExampleFixture, RuleExamples};
pub use selector::{TypePatterns, ZoneSelector};
pub use settings::{
    BuiltinRuleId, BuiltinRuleKind, CommonSettings, EffectiveSetting, EffectiveSettingValue,
    OptionValue, ResolvedRule, RuleDecl, RuleOption, RuleOverride, RuleSettings,
    DUPLICATE_HINT_PERCENT, DUPLICATE_MIN_LINES, DUPLICATE_SIMILAR_PERCENT,
};

#[cfg(test)]
mod tests {
    use super::*;
    use acdd_core::errors::ErrorCode;
    use serde_json::json;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn lint_enums_roundtrip_and_reject_unknown_values() {
        assert_eq!(LintCategory::ALL.len(), 6);
        assert_eq!(
            LintCategory::DEFAULT_VERIFY,
            [LintCategory::Arch, LintCategory::Syntax, LintCategory::Docs]
        );
        for &cat in LintCategory::ALL {
            assert_eq!(cat.to_string(), cat.as_str());
            assert_eq!(cat.as_str().parse::<LintCategory>().unwrap(), cat);
            assert_eq!(
                serde_json::from_value::<LintCategory>(json!(cat.as_str())).unwrap(),
                cat
            );
        }
        assert_eq!(
            "bogus".parse::<LintCategory>().unwrap_err().code,
            ErrorCode::WorkflowSchemaInvalid
        );

        assert_eq!(LintSeverity::default(), LintSeverity::Error);
        assert!(LintSeverity::Error.meets_threshold(LintSeverity::Warn));
        assert!(!LintSeverity::Warn.meets_threshold(LintSeverity::Error));
        for &sev in LintSeverity::ALL {
            assert_eq!(sev.as_str().parse::<LintSeverity>().unwrap(), sev);
        }
        assert_eq!(ArchRuleKind::ALL.len(), 11);
        assert_eq!(
            "builtin".parse::<ArchRuleKind>().unwrap(),
            ArchRuleKind::Builtin
        );
        for &k in ArchRuleKind::ALL {
            assert_eq!(k.as_str().parse::<ArchRuleKind>().unwrap(), k);
        }
    }

    #[test]
    fn arch_rule_spec_and_architecture_config_validation_matrix() {
        let valid_yaml = r#"
zones:
  core: ["crates/acdd-core/src/**"]
  index: ["crates/acdd-index/src/**"]
rules:
  - id: INV-CORE-LEAF
    invariant: INV-CORE-LEAF
    severity: error
    kind: forbid_dependency
    from: { zones: ["core"] }
    to: { zones: ["index"], external_symbols: ["rusqlite"] }
    edge_kinds: ["imports", "calls", "references"]
    confidences: ["exact", "inferred"]
  - id: INV-ALLOW-ONLY
    kind: allow_only_dependencies
    from: { paths: ["src/{cli,mcp}/**"] }
    to: { zones: ["core"] }
    forbid_external_symbols: ["rusqlite"]
  - id: INV-GIT-OWNER
    kind: single_owner
    owner_paths: ["crates/acdd-core/src/git.rs"]
    to: { external_symbols: ["std::process::Command"] }
  - id: INV-NO-ZONES-CYCLE
    kind: forbid_cycles
    zones: ["core", "index"]
    depth: 2
  - id: INV-BOUNDARY
    kind: boundary_entry
    to: { zones: ["index"] }
    entrypoints: ["**/mod.rs", "**/lib.rs"]
  - id: INV-TRAIT
    kind: must_implement
    from: { paths: ["src/providers/**"], decorators: ["provider"], languages: ["python"] }
    to: { symbols: ["DomainProvider"] }
  - id: INV-DOCS
    kind: doc_integrity
    severity: warn
    from: { paths: ["docs/**"] }
  - id: INV-AST
    kind: ast_pattern
    from: { paths: ["src/**", "crates/**"], exclude_paths: ["crates/acdd-core/src/git.rs"], languages: ["rust"] }
    ast_pattern: 'Command::new("git")'
"#;
        let cfg: ArchitectureConfig = serde_yaml::from_str(valid_yaml).unwrap();
        assert!(!cfg.is_empty());
        assert_eq!(
            cfg.zone_names(),
            BTreeSet::from(["core".to_owned(), "index".to_owned()])
        );
        cfg.validate().unwrap();

        let bad_configs: &[(&str, &str)] = &[
            ("unknown_top_level_field", "zones: {}\nunknown_field: true\n"),
            ("unknown_selector_field", "rules:\n  - id: r1\n    kind: doc_integrity\n    from: { paths: [\"docs/**\"], bogus: 1 }\n"),
            ("empty_selector", "rules:\n  - id: r1\n    kind: doc_integrity\n    from: {}\n"),
            ("exclude_only_selector", "rules:\n  - id: r1\n    kind: doc_integrity\n    from: { exclude_paths: [\"docs/archive/**\"] }\n"),
            ("unknown_zone_ref", "zones:\n  core: [\"crates/acdd-core/**\"]\nrules:\n  - id: r1\n    kind: forbid_dependency\n    from: { zones: [\"missing\"] }\n    to: { zones: [\"core\"] }\n"),
            ("duplicate_rule_id", "rules:\n  - id: dup\n    kind: doc_integrity\n  - id: dup\n    kind: doc_integrity\n"),
            ("invalid_zone_glob", "zones:\n  bad: [\"../outside/**\"]\n"),
            ("empty_zone_globs", "zones:\n  empty: []\n"),
            ("forbid_dep_missing_to", "rules:\n  - id: r1\n    kind: forbid_dependency\n    from: { paths: [\"src/**\"] }\n"),
            ("single_owner_missing_owners", "rules:\n  - id: r1\n    kind: single_owner\n    to: { external_symbols: [\"rusqlite\"] }\n"),
            ("boundary_missing_entrypoints", "rules:\n  - id: r1\n    kind: boundary_entry\n    to: { paths: [\"src/**\"] }\n"),
            ("ast_pattern_missing_pattern", "rules:\n  - id: r1\n    kind: ast_pattern\n    from: { paths: [\"src/**\"] }\n"),
            ("ast_pattern_empty_any_of", "rules:\n  - id: r1\n    kind: ast_pattern\n    from: { paths: [\"src/**\"] }\n    ast_pattern: { any_of: [] }\n"),
            ("ast_pattern_modifier_only", "rules:\n  - id: r1\n    kind: ast_pattern\n    from: { paths: [\"src/**\"] }\n    ast_pattern: { not: foo }\n"),
            ("ast_pattern_null_not", "rules:\n  - id: r1\n    kind: ast_pattern\n    from: { paths: [\"src/**\"] }\n    ast_pattern: { pattern: foo, not: null }\n"),
            ("forbid_cycles_zero_depth", "rules:\n  - id: r1\n    kind: forbid_cycles\n    depth: 0\n"),
            ("forbid_external_symbols_on_forbid_dependency", "rules:\n  - id: r1\n    kind: forbid_dependency\n    from: { paths: [\"src/**\"] }\n    to: { zones: [\"core\"] }\n    forbid_external_symbols: [\"rusqlite\"]\n"),
        ];
        for &(label, yaml) in bad_configs {
            if let Ok(cfg) = serde_yaml::from_str::<ArchitectureConfig>(yaml) {
                let err = cfg
                    .validate()
                    .expect_err(&format!("{label}: expected validation failure"));
                assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid, "{label}: {err}");
            }
        }
    }

    #[test]
    fn zone_selector_matches_paths_and_external_symbol_prefixes() {
        let zones = BTreeMap::from([(
            "core".to_owned(),
            vec!["crates/{acdd-core,acdd-leaf}/src/**".to_owned()],
        )]);
        let sel = ZoneSelector {
            zones: vec!["core".to_owned()],
            paths: vec!["src/shared/*.rs".to_owned()],
            exclude_paths: vec!["crates/acdd-core/src/git.rs".to_owned()],
            ..ZoneSelector::default()
        };
        assert!(sel.has_path_scope());
        assert!(sel.matches_path("crates/acdd-core/src/lib.rs", &zones));
        assert!(sel.matches_path("crates/acdd-leaf/src/mod.rs", &zones));
        assert!(sel.matches_path("src/shared/fmt.rs", &zones));
        assert!(!sel.matches_path("crates/acdd-core/src/git.rs", &zones));
        assert!(!sel.matches_path("crates/acdd-index/src/lib.rs", &zones));
        assert!(!sel.matches_path("../outside.rs", &zones));

        let ext_only = ZoneSelector {
            external_symbols: vec!["rusqlite".to_owned()],
            ..ZoneSelector::default()
        };
        assert!(!ext_only.has_path_scope());
        assert!(!ext_only.matches_path("crates/acdd-core/src/lib.rs", &zones));

        for &(sym, pre, expected) in &[
            ("rusqlite::Connection", "rusqlite", true),
            ("rusqlite.connect", "rusqlite", true),
            ("rusqlite/driver", "rusqlite", true),
            ("rusqlite:v1", "rusqlite", true),
            ("rusqlite", "rusqlite", true),
            ("rusqlite_helper", "rusqlite", false),
            ("rusqlite_helper::open", "rusqlite", false),
            ("std::process::Command::new", "std::process::Command", true),
            ("std.process.Command", "std::process::Command", true),
            ("std::process::CommandArgs", "std::process::Command", false),
            ("anything", "", false),
        ] {
            assert_eq!(
                external_symbol_matches_prefix(sym, pre),
                expected,
                "{sym:?} vs {pre:?}"
            );
        }
    }

    #[test]
    fn lint_check_input_schema_validates_contract() {
        let schema = lint_check_input_schema();
        schema.validate_schema("$").unwrap();
        let _json_schema = schemars::schema_for!(ArchitectureConfig);

        for (label, val, expect_ok) in [
            ("empty", json!({}), true),
            (
                "valid",
                json!({"categories": ["arch", "docs"], "severity": "warn", "rules": ["INV-CORE-LEAF"], "target": "crates/acdd-core/src"}),
                true,
            ),
            ("bad_cat", json!({"categories": ["bogus"]}), false),
            ("bad_sev", json!({"severity": "fatal"}), false),
            ("empty_rule", json!({"rules": [""]}), false),
            ("empty_target", json!({"target": ""}), false),
            ("extra_prop", json!({"extra": true}), false),
        ] {
            assert_eq!(
                schema.validate_value(&val, "$").is_ok(),
                expect_ok,
                "{label}"
            );
        }
    }

    #[test]
    fn arch_rule_fix_and_examples_validation_matrix() {
        let valid = r#"
zones:
  core: ["crates/acdd-core/src/**"]
rules:
  - id: ARCH-EX
    kind: ast_pattern
    from: { zones: ["core"], languages: ["rust"] }
    ast_pattern: "std::fs::read_to_string($P)"
    fix: "Use acdd_core::fs::confined_io::read_confined_utf8."
    examples:
      fail:
        - name: direct_read
          path: "crates/acdd-core/src/bad.rs"
          code: 'pub fn f() { let _ = std::fs::read_to_string("a"); }'
      pass:
        - files:
            - path: "crates/acdd-core/src/good.rs"
              code: 'pub fn g() -> usize { 1 }'
      skip:
        - path: "src/cli/other.rs"
          code: 'pub fn h() { let _ = std::fs::read_to_string("a"); }'
"#;
        let cfg: ArchitectureConfig = serde_yaml::from_str(valid).unwrap();
        assert!(cfg.validate().is_ok());

        let invalid_cases = [
            ("empty_fix", "fix: \"   \""),
            ("empty_examples", "examples: {}"),
            ("empty_fixture", "examples:\n      fail: [{}]"),
            ("path_without_code", "examples:\n      pass:\n        - path: \"src/a.rs\""),
            (
                "both_single_and_files",
                "examples:\n      fail:\n        - path: \"src/a.rs\"\n          code: \"fn a() {}\"\n          files:\n            - path: \"src/b.rs\"\n              code: \"fn b() {}\"",
            ),
            (
                "traversal_path",
                "examples:\n      fail:\n        - path: \"../escape.rs\"\n          code: \"fn a() {}\"",
            ),
            (
                "empty_code",
                "examples:\n      pass:\n        - path: \"src/a.rs\"\n          code: \"   \"",
            ),
            (
                "duplicate_files",
                "examples:\n      pass:\n        - files:\n            - path: \"src/a.rs\"\n              code: \"fn a() {}\"\n            - path: \"./src/a.rs\"\n              code: \"fn b() {}\"",
            ),
        ];
        for (label, snippet) in invalid_cases {
            let yaml = format!("rules:\n  - id: R1\n    kind: doc_integrity\n    {snippet}\n");
            let parsed: ArchitectureConfig = serde_yaml::from_str(&yaml).unwrap();
            let err = parsed.validate().expect_err(label);
            assert_eq!(err.code, ErrorCode::WorkflowSchemaInvalid, "{label}: {err}");
        }

        let bad_tp = "rules:\n  - id: R2\n    kind: type_contract\n    from:\n      paths: [\"src/**\"]\n      type_patterns:\n        bogus_slot: [\"String\"]\n";
        let err = serde_yaml::from_str::<ArchitectureConfig>(bad_tp)
            .expect_err("unknown type_patterns key must fail")
            .to_string();
        for valid_key in ["field", "parameter", "return_type"] {
            assert!(err.contains(valid_key), "missing '{valid_key}' in: {err}");
        }
    }

    #[test]
    fn lint_contract_hardening_matrix() {
        for (yaml, expect_ok, expect_needle) in [
            ("rules: []\n", true, ""),
            ("version: 0\nrules: []\n", false, "SCHEMA_VERSION_SKEW"),
            ("version: 1\nrules: []\n", true, ""),
            ("version: 2\nrules: []\n", false, "SCHEMA_VERSION_SKEW"),
            (
                "settings:\n  syntax.parse:\n    severity: warning\n",
                false,
                "unknown variant",
            ),
            ("settings:\n  syntax.parse:\n    severity: warn\n", true, ""),
        ] {
            let res = validate_lint_file_yaml(".acdd/lint/test.yaml", yaml);
            assert_eq!(res.is_ok(), expect_ok, "yaml={yaml:?}, res={res:?}");
            if let Err(err) = res {
                assert!(
                    err.to_string().contains(expect_needle),
                    "yaml={yaml:?}, err={err}"
                );
            }
        }
        assert!(serde_json::from_value::<LintSeverity>(json!("warning")).is_err());
        assert_eq!(
            serde_json::from_value::<LintSeverity>(json!("warn")).unwrap(),
            LintSeverity::Warn
        );
        for val in [
            settings::EffectiveSettingValue::Bool(true),
            settings::EffectiveSettingValue::Severity(LintSeverity::Warn),
            settings::EffectiveSettingValue::Str("INV-TEST".to_owned()),
            settings::EffectiveSettingValue::Count(42),
            settings::EffectiveSettingValue::Names(vec!["a".to_owned(), "b".to_owned()]),
        ] {
            let encoded = serde_json::to_string(&val).unwrap();
            let decoded: settings::EffectiveSettingValue = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, val, "encoded={encoded}");
        }
    }
}
