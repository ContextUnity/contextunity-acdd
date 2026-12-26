//! Strict, single-pass `local_facts` loader cached once per lint run on [`super::LintIndexData`].

use crate::ast::fingerprints::CallSite;
use crate::db::reader::sql::QueryBudget;
use crate::models::details::{live_detail_keys, NodeDetailKey};
use crate::semantic::types::primitives::TypeAnnotation;
use anyhow::{Context as _, Result};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Persisted ADR 0017 call-site facts for one callable node.
#[derive(Clone, Debug, Default)]
pub(in crate::db::lint) struct CallSiteFacts {
    pub(in crate::db::lint) truncated: bool,
    pub(in crate::db::lint) unrecorded_lines: HashSet<usize>,
    pub(in crate::db::lint) sites: Vec<CallSite>,
}

impl CallSiteFacts {
    /// Return the unique recorded site for `(line, callee)`, or `None` when truncated, unrecorded, or ambiguous.
    pub(in crate::db::lint) fn unique_site(&self, line: usize, callee: &str) -> Option<&CallSite> {
        if self.truncated || self.unrecorded_lines.contains(&line) {
            return None;
        }
        let mut matched = self
            .sites
            .iter()
            .filter(|s| s.line == line && s.callee == callee);
        let first = matched.next()?;
        matched.next().is_none().then_some(first)
    }
}

/// Full typed annotations loaded from binary `local_facts` (persisted `nodes.details` stores compact text).
#[derive(Clone, Default)]
pub(in crate::db::lint) struct NodeTypeFacts {
    pub(in crate::db::lint) receiver_type: Option<TypeAnnotation>,
    pub(in crate::db::lint) impl_trait: Option<TypeAnnotation>,
    pub(in crate::db::lint) field_type: Option<TypeAnnotation>,
    pub(in crate::db::lint) param_types: Vec<(String, TypeAnnotation)>,
    pub(in crate::db::lint) return_type: Option<TypeAnnotation>,
}

impl NodeTypeFacts {
    fn has_any(&self) -> bool {
        self.receiver_type.is_some()
            || self.impl_trait.is_some()
            || self.field_type.is_some()
            || !self.param_types.is_empty()
            || self.return_type.is_some()
    }
}

/// Strictly decoded `local_facts` bundle shared across all rule lanes of one lint run.
#[derive(Default)]
pub(in crate::db::lint) struct LocalFactsBundle {
    pub(in crate::db::lint) node_types: HashMap<i64, NodeTypeFacts>,
    pub(in crate::db::lint) call_sites: HashMap<i64, CallSiteFacts>,
    /// Closed detail keys present in `local_facts` (including evicted transient keys for `details_keys` parity).
    pub(in crate::db::lint) details_keys: HashMap<i64, Vec<NodeDetailKey>>,
}

fn decode_annotation(
    map: &serde_json::Map<String, Value>,
    key: &str,
    node_id: &str,
) -> Result<Option<TypeAnnotation>> {
    let Some(value) = map.get(key) else {
        return Ok(None);
    };
    TypeAnnotation::deserialize(value)
        .map(Some)
        .with_context(|| format!("decode {key} annotation for {node_id}"))
}

pub(super) fn decode_param_types_strict(
    map: &serde_json::Map<String, Value>,
    node_id: &str,
) -> Result<Vec<(String, TypeAnnotation)>> {
    let Some(raw) = map.get(NodeDetailKey::PARAM_TYPES) else {
        return Ok(Vec::new());
    };
    if raw.is_null() {
        return Ok(Vec::new());
    }
    let m = raw
        .as_object()
        .with_context(|| format!("param_types for {node_id} must be an object or null"))?;
    m.iter()
        .map(|(k, v)| {
            let ann = TypeAnnotation::deserialize(v)
                .with_context(|| format!("decode param_types[{k}] for {node_id}"))?;
            Ok((k.clone(), ann))
        })
        .collect()
}

pub(super) fn decode_param_types_lenient(
    map: &serde_json::Map<String, Value>,
) -> Vec<(String, TypeAnnotation)> {
    map.get(NodeDetailKey::PARAM_TYPES)
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some((k.clone(), TypeAnnotation::deserialize(v).ok()?)))
                .collect()
        })
        .unwrap_or_default()
}

/// Decode all `local_facts` blobs strictly (fail-closed on corrupt blobs, type annotations, or call-site payloads).
pub(super) fn load_local_facts_bundle(conn: &Connection) -> Result<LocalFactsBundle> {
    let budget = QueryBudget::inherit_or(
        conn,
        acdd_core::contracts::limits::QueryBudgetClass::Interactive,
    );
    budget.check()?;
    let mut stmt = conn.prepare(
        "SELECT lf.path, lf.facts_blob
         FROM local_facts lf
         JOIN files f ON f.path = lf.path
         WHERE f.status = ?1 AND f.file_role NOT IN (?2, ?3, ?4)",
    )?;
    let mut rows = stmt.query([
        acdd_core::contracts::facts::FileStatus::Indexed.as_str(),
        acdd_core::contracts::facts::FileRole::Documentation.as_str(),
        acdd_core::contracts::facts::FileRole::Archive.as_str(),
        acdd_core::contracts::facts::FileRole::Generated.as_str(),
    ])?;
    let mut out = LocalFactsBundle::default();
    while let Some(row) = rows.next()? {
        let (path, blob): (String, Vec<u8>) = (row.get(0)?, row.get(1)?);
        let typed = crate::typed_facts::decode_facts(&blob)
            .with_context(|| format!("decode local_facts blob for {path}"))?;
        for mut node in typed.facts.nodes {
            let hash = crate::models::stable_hash64(&node.id);
            let keys = live_detail_keys(&node.details, node.native_semantic.as_deref());
            if !keys.is_empty() {
                out.details_keys.insert(hash, keys);
            }
            let native_params = node
                .native_semantic
                .as_deref()
                .and_then(|s| s.parameter_types().map(<[_]>::to_vec));
            let Some(m) = node.details.as_object_mut() else {
                if let Some(param_types) = native_params {
                    out.node_types.insert(
                        hash,
                        NodeTypeFacts {
                            param_types,
                            ..Default::default()
                        },
                    );
                }
                continue;
            };
            let param_types = match native_params {
                Some(params) => params,
                None => decode_param_types_strict(m, &node.id)?,
            };
            let tf = NodeTypeFacts {
                receiver_type: decode_annotation(m, NodeDetailKey::RECEIVER_TYPE, &node.id)?,
                impl_trait: decode_annotation(m, NodeDetailKey::IMPL_TRAIT, &node.id)?,
                field_type: decode_annotation(m, "field_type", &node.id)?,
                param_types,
                return_type: decode_annotation(m, NodeDetailKey::RETURN_TYPE, &node.id)?,
            };
            if tf.has_any() {
                out.node_types.insert(hash, tf);
            }
            let truncated = m.contains_key(NodeDetailKey::CALL_SITES_TRUNCATED);
            let unrecorded_lines: HashSet<usize> = m
                .remove(NodeDetailKey::CALL_SITES_UNRECORDED)
                .map(serde_json::from_value::<Vec<usize>>)
                .transpose()
                .with_context(|| format!("decode call_sites_unrecorded for {}", node.id))?
                .into_iter()
                .flatten()
                .collect();
            let sites: Vec<CallSite> = m
                .remove(NodeDetailKey::CALL_SITES)
                .map(serde_json::from_value)
                .transpose()
                .with_context(|| format!("decode call_sites for {}", node.id))?
                .unwrap_or_default();
            if truncated || !unrecorded_lines.is_empty() || !sites.is_empty() {
                out.call_sites.insert(
                    hash,
                    CallSiteFacts {
                        truncated,
                        unrecorded_lines,
                        sites,
                    },
                );
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_site_fails_closed_on_ambiguous_unrecorded_and_truncated() {
        let site = |callee: &str, line| CallSite {
            callee: callee.into(),
            line,
            args: vec![],
            keywords: vec![],
        };
        let info = CallSiteFacts {
            truncated: false,
            unrecorded_lines: HashSet::from([3]),
            sites: vec![
                site("foo", 1),
                site("foo", 2),
                site("foo", 2),
                site("foo", 3),
            ],
        };
        assert_eq!(info.unique_site(1, "foo").map(|s| s.line), Some(1));
        assert!(info.unique_site(2, "foo").is_none());
        assert!(info.unique_site(3, "foo").is_none());
        let trunc = CallSiteFacts {
            truncated: true,
            ..info
        };
        assert!(trunc.unique_site(1, "foo").is_none());
    }
}
