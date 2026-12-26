use super::local_facts::{self, NodeTypeFacts};
use crate::models::{
    details::{persisted_detail_keys, NodeDetailKey},
    tags::{EdgeConfidence, EdgeKind, NodeKind},
};
use crate::semantic::types::primitives::{TypeAnnotation, TypeExpr};
use acdd_core::contracts::facts::{
    EntrypointCategory, FileRole, TestRole, UnresolvedReason, Visibility,
};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub(in crate::db::lint) struct IndexedFile {
    pub(in crate::db::lint) language: Option<String>,
    /// Persisted `files.file_role`.
    pub(in crate::db::lint) role: FileRole,
    /// Indexed content digest that a verified source read must match.
    pub(in crate::db::lint) digest: String,
}

#[derive(Debug, Clone)]
pub(in crate::db::lint) struct IndexedNode {
    pub(in crate::db::lint) hash: i64,
    pub(in crate::db::lint) id: String,
    pub(in crate::db::lint) kind: String,
    pub(in crate::db::lint) name: String,
    pub(in crate::db::lint) qualname: String,
    pub(in crate::db::lint) path: String,
    pub(in crate::db::lint) line: usize,
    pub(in crate::db::lint) end_line: usize,
    pub(in crate::db::lint) is_test: bool,
    pub(in crate::db::lint) explicit_is_public: Option<bool>,
    pub(in crate::db::lint) language: String,
    pub(in crate::db::lint) generated: bool,
    pub(in crate::db::lint) decorators: Vec<String>,
    pub(in crate::db::lint) pass_through_exempt: bool,
    pub(in crate::db::lint) receiver_type: Option<TypeAnnotation>,
    pub(in crate::db::lint) impl_trait: Option<TypeAnnotation>,
    pub(in crate::db::lint) test_role: Option<TestRole>,
    pub(in crate::db::lint) entrypoint: Option<EntrypointCategory>,
    pub(in crate::db::lint) details_keys: Vec<NodeDetailKey>,
    pub(in crate::db::lint) field_type: Option<TypeAnnotation>,
    pub(in crate::db::lint) params: Vec<String>,
    pub(in crate::db::lint) param_types: Vec<(String, TypeAnnotation)>,
    pub(in crate::db::lint) return_type: Option<TypeAnnotation>,
}

#[derive(Debug, Clone)]
pub(in crate::db::lint) struct IndexedEdge {
    pub(in crate::db::lint) src_hash: i64,
    pub(in crate::db::lint) dst_hash: i64,
    pub(in crate::db::lint) kind: EdgeKind,
    pub(in crate::db::lint) path: String,
    pub(in crate::db::lint) line: usize,
    pub(in crate::db::lint) confidence: EdgeConfidence,
    /// Persisted multiplicity of this edge.
    pub(in crate::db::lint) occurrence_count: i64,
}

impl IndexedEdge {
    /// Whether this edge meets the canonical built-in confidence gate (`exact`/`inferred`, or `possible` on `possible_calls`).
    pub(in crate::db::lint) fn is_confident(&self) -> bool {
        self.occurrence_count > 0
            && super::super::catalog::rules::is_default_edge_confidence(self.kind, self.confidence)
    }
}

#[derive(Debug, Clone)]
pub(in crate::db::lint) struct ExternalOccurrence {
    pub(in crate::db::lint) path: String,
    pub(in crate::db::lint) line: Option<usize>,
    pub(in crate::db::lint) symbol: String,
    pub(in crate::db::lint) module_symbol: Option<String>,
    /// The module of an import with no indexed provider, also when it equals `symbol`; `None` for other rows.
    pub(in crate::db::lint) import_module: Option<String>,
    /// Whether this occurrence lies inside a loop construct (`None` when sourced from summary dependencies without a site).
    pub(in crate::db::lint) in_loop: Option<bool>,
}

impl ExternalOccurrence {
    /// The occurrence a persisted external coverage row records.
    pub(in crate::db::lint) fn from_coverage(
        path: String,
        line: usize,
        symbol: String,
        reason: UnresolvedReason,
        evidence: &str,
        in_loop: bool,
    ) -> Self {
        let module = external_module_subject(reason, evidence);
        let import_module = module
            .clone()
            .filter(|_| reason == UnresolvedReason::MissingIndexedImport);
        Self {
            path,
            line: Some(line),
            module_symbol: module.filter(|m| m != &symbol),
            import_module,
            symbol,
            in_loop: Some(in_loop),
        }
    }

    pub(in crate::db::lint) fn matches_prefix(&self, prefix: &str) -> bool {
        acdd_lint::external_symbol_matches_prefix(&self.symbol, prefix)
            || self
                .module_symbol
                .as_deref()
                .is_some_and(|m| acdd_lint::external_symbol_matches_prefix(m, prefix))
    }

    pub(in crate::db::lint) fn display_symbol(&self) -> &str {
        if matches!(self.symbol.as_str(), "default" | "*") {
            self.module_symbol.as_deref().unwrap_or(&self.symbol)
        } else {
            &self.symbol
        }
    }
}

/// Whether an external coverage row is a real external-symbol occurrence; unverified method calls
/// (`NoWorkspaceMethod`) name no external symbol.
pub(in crate::db::lint) fn is_external_symbol_reason(reason: UnresolvedReason) -> bool {
    reason != UnresolvedReason::NoWorkspaceMethod
}

/// The module named by an external coverage row's typed `subject`; only import-backed reasons carry one.
pub(in crate::db::lint) fn external_module_subject(
    reason: UnresolvedReason,
    subject: &str,
) -> Option<String> {
    let trimmed = subject.trim();
    (reason.subject_is_module() && !trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// `(path, line, in_loop)` spots per `(caller, callee)` pair.
pub(in crate::db::lint) type CallOccurrences = HashMap<(i64, i64), Vec<(String, usize, bool)>>;

/// Lint-relevant facts persisted in a node's details.
#[derive(Default)]
pub(in crate::db::lint) struct NodeLintDetails {
    pub(in crate::db::lint) decorators: Vec<String>,
    pub(in crate::db::lint) pass_through_exempt: bool,
    pub(in crate::db::lint) receiver_type: Option<TypeAnnotation>,
    pub(in crate::db::lint) impl_trait: Option<TypeAnnotation>,
    pub(in crate::db::lint) explicit_is_public: Option<bool>,
    pub(in crate::db::lint) test_role: Option<TestRole>,
    pub(in crate::db::lint) entrypoint: Option<EntrypointCategory>,
    pub(in crate::db::lint) details_keys: Vec<NodeDetailKey>,
    pub(in crate::db::lint) field_type: Option<TypeAnnotation>,
    pub(in crate::db::lint) params: Vec<String>,
    pub(in crate::db::lint) param_types: Vec<(String, TypeAnnotation)>,
    pub(in crate::db::lint) return_type: Option<TypeAnnotation>,
}

/// Shared JSON column decoder that surfaces malformed persisted facts as SQLite conversion errors.
pub(in crate::db::lint) fn decode_json_col<T: serde::de::DeserializeOwned>(
    col: usize,
    raw: &str,
) -> rusqlite::Result<T> {
    serde_json::from_str(raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(col, rusqlite::types::Type::Text, Box::new(e))
    })
}

impl NodeLintDetails {
    pub(in crate::db::lint) fn parse(raw: &str) -> Self {
        serde_json::from_str::<Value>(raw).map_or_else(
            |_| Self::default(),
            |val| Self {
                details_keys: persisted_detail_keys(&val),
                ..Self::from_value(&val)
            },
        )
    }

    /// Facts of an already-decoded details object (live nodes carry the intrinsic `entrypoint_base`).
    pub(in crate::db::lint) fn from_value(val: &Value) -> Self {
        let text = |key| val.get(key).and_then(Value::as_str);
        let str_list = |key| {
            val.get(key)
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        let annotation = |key| {
            val.get(key)
                .and_then(|v| TypeAnnotation::deserialize(v).ok())
        };
        Self {
            decorators: str_list(NodeDetailKey::DECORATORS),
            pass_through_exempt: crate::models::details::AttributeRoles::of(val)
                .pass_through_exempt,
            receiver_type: annotation(NodeDetailKey::RECEIVER_TYPE),
            impl_trait: annotation(NodeDetailKey::IMPL_TRAIT),
            explicit_is_public: val.get(NodeDetailKey::IS_PUBLIC).and_then(Value::as_bool),
            test_role: text(NodeDetailKey::TEST_ROLE).and_then(TestRole::parse),
            entrypoint: text(NodeDetailKey::ENTRYPOINT)
                .or_else(|| text(NodeDetailKey::ENTRYPOINT_BASE))
                .and_then(EntrypointCategory::parse),
            field_type: annotation("field_type"),
            params: str_list(NodeDetailKey::PARAMS),
            param_types: val
                .as_object()
                .map(local_facts::decode_param_types_lenient)
                .unwrap_or_default(),
            return_type: annotation(NodeDetailKey::RETURN_TYPE),
            ..Self::default()
        }
    }
}

impl IndexedNode {
    pub(in crate::db::lint) fn visibility(&self) -> Visibility {
        if self.is_public() {
            Visibility::Public
        } else {
            Visibility::Private
        }
    }

    pub(in crate::db::lint) fn is_public(&self) -> bool {
        self.explicit_is_public == Some(true)
    }

    /// Unqualified receiver type name without generic arguments.
    pub(in crate::db::lint) fn receiver_base(&self) -> Option<&str> {
        let TypeExpr::Path { segments, .. } = &self.receiver_type.as_ref()?.expr else {
            return None;
        };
        segments.last().map(String::as_str)
    }

    pub(in crate::db::lint) fn fill_missing_types(&mut self, facts: NodeTypeFacts) {
        self.receiver_type = self.receiver_type.take().or(facts.receiver_type);
        self.impl_trait = self.impl_trait.take().or(facts.impl_trait);
        self.field_type = self.field_type.take().or(facts.field_type);
        if self.param_types.is_empty() {
            self.param_types = facts.param_types;
        }
        self.return_type = self.return_type.take().or(facts.return_type);
    }

    pub(in crate::db::lint) fn merge_details_keys(&mut self, keys: &[NodeDetailKey]) {
        for &key in keys {
            if !self.details_keys.contains(&key) {
                self.details_keys.push(key);
            }
        }
    }

    pub(in crate::db::lint) fn is_type_declaration(&self) -> bool {
        matches!(
            NodeKind::parse(&self.kind),
            Some(NodeKind::Class | NodeKind::Struct | NodeKind::Enum)
        )
    }

    pub(in crate::db::lint) fn is_callable(&self) -> bool {
        matches!(
            NodeKind::parse(&self.kind),
            Some(NodeKind::Function | NodeKind::Method | NodeKind::Constructor)
        )
    }
}
