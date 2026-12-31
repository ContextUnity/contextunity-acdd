//! `type_contract` rule evaluation over persisted `field`, `parameter`, and `return_type` facts.

use crate::lint_contract::{ArchitectureConfig, TypePatterns};
use crate::models::tags::NodeKind;
use crate::semantic::types::primitives::{TypeAnnotation, TypeExpr};
use crate::spectrum::lint::catalog::membership::SelectorPaths;
use crate::spectrum::lint::catalog::rules::{push_arch_violation, LoadedRule};
use crate::spectrum::lint::types::{IndexedNode, LintIndexData, LintViolation};
use std::collections::{BTreeMap, HashMap};

/// Canonical nominal type key from a parsed `TypeExpr`, ignoring reference/mutability flags.
fn type_expr_key(expr: &TypeExpr) -> Option<String> {
    match expr {
        TypeExpr::Path { segments, args, .. } if !segments.is_empty() => {
            let base = segments.join("::");
            if args.is_empty() {
                Some(base)
            } else {
                let inner: Vec<String> = args.iter().filter_map(type_expr_key).collect();
                Some(format!("{base}<{}>", inner.join(", ")))
            }
        }
        TypeExpr::Named { name } => Some(name.clone()),
        TypeExpr::Applied { base, args } => {
            let inner: Vec<String> = args.iter().filter_map(type_expr_key).collect();
            if inner.is_empty() {
                Some(base.clone())
            } else {
                Some(format!("{base}<{}>", inner.join(", ")))
            }
        }
        TypeExpr::Array { item } => type_expr_key(item).map(|t| format!("[{t}]")),
        TypeExpr::Range { item } => type_expr_key(item).map(|t| format!("Range<{t}>")),
        TypeExpr::CallArguments { .. } | TypeExpr::Path { .. } | TypeExpr::Unknown => None,
    }
}

fn nominal_type_key(ann: &TypeAnnotation) -> Option<String> {
    type_expr_key(&ann.expr).or_else(|| {
        let trimmed = ann.text.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    })
}

/// Return `true` when `base` is listed in the rule's `skip_containers` config.
fn is_skipped_container(base: &str, skip_containers: &[String]) -> bool {
    skip_containers.iter().any(|c| c == base)
}

/// Match `pattern` against a parsed `TypeExpr`'s typed segments/nodes (respecting qualified boundaries).
fn expr_matches_pattern(expr: &TypeExpr, pattern: &str, skip_containers: &[String]) -> bool {
    let pat = pattern.trim();
    match expr {
        TypeExpr::Path { segments, args, .. } => {
            if !segments.is_empty() {
                let joined = segments.join("::");
                if joined == pat
                    || TypePatterns::matches_text(pat, &joined)
                    || (!pat.contains("::")
                        && !pat.contains('.')
                        && segments.iter().any(|s| s == pat))
                {
                    return true;
                }
                if segments
                    .last()
                    .is_some_and(|last| is_skipped_container(last, skip_containers))
                {
                    return false;
                }
            }
            args.iter()
                .any(|a| expr_matches_pattern(a, pat, skip_containers))
        }
        TypeExpr::Named { name } => name == pat || TypePatterns::matches_text(pat, name),
        TypeExpr::Applied { base, args } => {
            if base == pat || TypePatterns::matches_text(pat, base) {
                return true;
            }
            if base
                .rsplit("::")
                .next()
                .is_some_and(|last| is_skipped_container(last, skip_containers))
            {
                return false;
            }
            args.iter()
                .any(|a| expr_matches_pattern(a, pat, skip_containers))
        }
        TypeExpr::Array { item } | TypeExpr::Range { item } => {
            expr_matches_pattern(item, pat, skip_containers)
        }
        TypeExpr::CallArguments { .. } | TypeExpr::Unknown => false,
    }
}

fn first_annotation_match<'a>(
    patterns: &'a [String],
    skip_containers: &[String],
    ann: &TypeAnnotation,
) -> Option<&'a str> {
    patterns.iter().map(String::as_str).find(|pat| {
        if pat.contains('*') || pat.contains('?') || matches!(ann.expr, TypeExpr::Unknown) {
            TypePatterns::matches_text(pat, &ann.text)
        } else {
            expr_matches_pattern(&ann.expr, pat, skip_containers)
        }
    })
}

fn check_node_type_patterns(
    loaded: &LoadedRule,
    node: &IndexedNode,
    tp: &TypePatterns,
    violations: &mut Vec<LintViolation>,
) {
    let mut report = |msg: String| {
        push_arch_violation(
            violations,
            loaded,
            node.path.clone(),
            Some(node.line),
            msg,
            Some(node.qualname.clone()),
            None,
        );
    };
    if !tp.field.is_empty() && node.kind == NodeKind::Field {
        if let Some((ty, pat)) = node.field_type.as_ref().and_then(|ann| {
            first_annotation_match(&tp.field, &tp.skip_containers, ann).map(|p| (&ann.text, p))
        }) {
            report(format!(
                "field '{}' has disallowed type '{ty}' (matches pattern '{pat}')",
                node.qualname
            ));
        }
    }
    if !tp.parameter.is_empty() {
        for (param, param_ty) in &node.param_types {
            if let Some(pat) = first_annotation_match(&tp.parameter, &tp.skip_containers, param_ty)
            {
                report(format!(
                    "parameter '{param}' of '{}' has disallowed type '{}' (matches pattern '{pat}')",
                    node.qualname, param_ty.text
                ));
            }
        }
    }
    if let Some((ty, pat)) = (!tp.return_type.is_empty())
        .then_some(node.return_type.as_ref())
        .flatten()
        .and_then(|ann| {
            first_annotation_match(&tp.return_type, &tp.skip_containers, ann)
                .map(|p| (&ann.text, p))
        })
    {
        report(format!(
            "return_type of '{}' is '{ty}' (matches pattern '{pat}')",
            node.qualname
        ));
    }
}

fn check_consistent_param_types(
    loaded: &LoadedRule,
    candidates: &[&IndexedNode],
    violations: &mut Vec<LintViolation>,
) {
    let mut by_param: HashMap<&str, BTreeMap<String, Vec<&IndexedNode>>> = HashMap::new();
    for &node in candidates {
        for (param, ty) in &node.param_types {
            let Some(norm) = nominal_type_key(ty) else {
                continue;
            };
            by_param
                .entry(param.as_str())
                .or_default()
                .entry(norm)
                .or_default()
                .push(node);
        }
    }
    let mut params: Vec<_> = by_param.into_iter().collect();
    params.sort_by_key(|(name, _)| *name);
    for (param, types) in params {
        if types.len() < 2 {
            continue;
        }
        let type_list: Vec<&str> = types.keys().map(String::as_str).collect();
        let summary = type_list.join(", ");
        // Report the minority (or lexicographically later on a tie) declarations so fixes point to outliers.
        let max_count = types.values().map(Vec::len).max().unwrap_or(0);
        let majority = types
            .iter()
            .find(|(_, nodes)| nodes.len() == max_count)
            .map(|(ty, _)| ty.as_str());
        for (ty, nodes) in &types {
            if Some(ty.as_str()) == majority {
                continue;
            }
            for &node in nodes {
                push_arch_violation(
                    violations,
                    loaded,
                    node.path.clone(),
                    Some(node.line),
                    format!(
                        "inconsistent nominal type '{ty}' for parameter '{param}' in '{}' (seen: {summary})",
                        node.qualname
                    ),
                    Some(node.qualname.clone()),
                    None,
                );
            }
        }
    }
}

pub(crate) fn eval_type_contract(
    index: &LintIndexData,
    arch: &ArchitectureConfig,
    loaded: &LoadedRule,
    violations: &mut Vec<LintViolation>,
) {
    let spec = &loaded.spec;
    let Some(from_sel) = &spec.from else {
        return;
    };
    let nodes = index.nodes.as_ref().expect("nodes loaded");
    let from = SelectorPaths::new(from_sel, &arch.zones);
    let mut candidates: Vec<&IndexedNode> = nodes
        .values()
        .filter(|n| {
            !n.generated
                && !index.file_role(&n.path).is_archive()
                && index.scope.in_scope(&n.path)
                && (spec.include_tests || (!n.is_test && !index.is_test_location(&n.path, n.line)))
                && from.matches_node(n, index.file_language(&n.path))
        })
        .collect();
    candidates.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.line.cmp(&b.line)));

    if let Some(tp) = from_sel.type_patterns.as_ref().filter(|tp| !tp.is_empty()) {
        for &node in &candidates {
            check_node_type_patterns(loaded, node, tp, violations);
        }
    }
    if spec.consistent_param_types {
        check_consistent_param_types(loaded, &candidates, violations);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spectrum::lint::types::LintScope;
    use rusqlite::Connection;

    fn fn_node(hash: i64, name: &str, param_ty: TypeAnnotation) -> IndexedNode {
        IndexedNode {
            hash,
            id: name.into(),
            kind: NodeKind::Function,
            name: name.into(),
            qualname: format!("src/a.rs.{name}"),
            path: "src/a.rs".into(),
            line: usize::try_from(hash).unwrap(),
            end_line: usize::try_from(hash).unwrap() + 1,
            is_test: false,
            explicit_is_public: Some(true),
            language: Some(crate::models::tags::LanguageId::Rust),
            generated: false,
            decorators: vec![],
            pass_through_exempt: false,
            receiver_type: None,
            impl_trait: None,
            test_role: None,
            entrypoint: None,
            details_keys: vec![],
            field_type: None,
            params: vec![],
            param_types: vec![("user".into(), param_ty)],
            return_type: None,
        }
    }

    #[test]
    fn consistent_param_types_and_qualified_segment_boundaries() {
        let pkg_id = TypeAnnotation {
            text: "pkg::Id".into(),
            expr: TypeExpr::Path {
                segments: vec!["pkg".into(), "Id".into()],
                args: vec![],
                reference: false,
                mutable: false,
            },
        };
        let pkg_ident = TypeAnnotation {
            text: "pkg::Identifier".into(),
            expr: TypeExpr::Path {
                segments: vec!["pkg".into(), "Identifier".into()],
                args: vec![],
                reference: false,
                mutable: false,
            },
        };
        let pats = vec!["pkg::Id".to_owned()];
        assert_eq!(first_annotation_match(&pats, &[], &pkg_id), Some("pkg::Id"));
        assert_eq!(first_annotation_match(&pats, &[], &pkg_ident), None);
        assert!(TypePatterns::matches_text("pkg::Id", "Option<pkg::Id>"));
        assert!(!TypePatterns::matches_text("pkg::Id", "pkg::Identifier"));

        // Configured `skip_containers` do not trigger inner key/value scalar matches, while
        // unconfigured containers (Option/Vec or empty list) still match, and matching the
        // container name itself still fires.
        let string_ty = TypeExpr::Named {
            name: "String".into(),
        };
        let btree_map_ann = TypeAnnotation {
            text: "std::collections::BTreeMap<String, usize>".into(),
            expr: TypeExpr::Path {
                segments: vec!["std".into(), "collections".into(), "BTreeMap".into()],
                args: vec![
                    string_ty.clone(),
                    TypeExpr::Named {
                        name: "usize".into(),
                    },
                ],
                reference: false,
                mutable: false,
            },
        };
        let hash_map_ann = TypeAnnotation {
            text: "&HashMap<&str, usize>".into(),
            expr: TypeExpr::Applied {
                base: "HashMap".into(),
                args: vec![
                    TypeExpr::Named { name: "str".into() },
                    TypeExpr::Named {
                        name: "usize".into(),
                    },
                ],
            },
        };
        let option_str_ann = TypeAnnotation {
            text: "Option<String>".into(),
            expr: TypeExpr::Path {
                segments: vec!["Option".into()],
                args: vec![string_ty],
                reference: false,
                mutable: false,
            },
        };
        let str_pats = vec!["String".to_owned(), "str".to_owned()];
        let skip = vec!["BTreeMap".to_owned(), "HashMap".to_owned()];
        assert_eq!(
            first_annotation_match(&str_pats, &skip, &btree_map_ann),
            None
        );
        assert_eq!(
            first_annotation_match(&str_pats, &skip, &hash_map_ann),
            None
        );
        assert_eq!(
            first_annotation_match(&str_pats, &[], &btree_map_ann),
            Some("String")
        );
        assert_eq!(
            first_annotation_match(&str_pats, &skip, &option_str_ann),
            Some("String")
        );
        assert_eq!(
            first_annotation_match(&["BTreeMap".to_owned()], &skip, &btree_map_ann),
            Some("BTreeMap")
        );

        let conn = Connection::open_in_memory().unwrap();
        crate::store::schema::initialize_code_map_schema(&conn).unwrap();
        let scope = LintScope::from_request(&conn, None, None).unwrap();
        let mut index = LintIndexData::load_base(&conn, scope).unwrap();
        let arch: ArchitectureConfig = serde_yaml::from_str(
            "rules:\n  - id: CPT\n    kind: type_contract\n    consistent_param_types: true\n    from: { paths: [\"src/**\"] }\n",
        )
        .unwrap();
        let loaded = LoadedRule {
            rule_id: acdd_core::contracts::ids::RuleId::new(arch.rules[0].id.as_str()).unwrap(),
            spec: arch.rules[0].clone(),
            source: None,
        };
        // Pass: same nominal type differing only by ref/mutability.
        let mut pkg_id_mut = pkg_id.clone();
        if let TypeExpr::Path {
            reference, mutable, ..
        } = &mut pkg_id_mut.expr
        {
            *reference = true;
            *mutable = true;
        }
        index.nodes = Some(HashMap::from([
            (1, fn_node(1, "f1", pkg_id.clone())),
            (2, fn_node(2, "f2", pkg_id_mut)),
        ]));
        let mut violations = Vec::new();
        eval_type_contract(&index, &arch, &loaded, &mut violations);
        assert!(violations.is_empty(), "expected pass: {violations:?}");
        // Fail: differing nominal types for same parameter name.
        index.nodes = Some(HashMap::from([
            (1, fn_node(1, "f1", pkg_id)),
            (2, fn_node(2, "f2", pkg_ident)),
        ]));
        eval_type_contract(&index, &arch, &loaded, &mut violations);
        assert_eq!(violations.len(), 1, "expected 1 outlier: {violations:?}");
    }
}
