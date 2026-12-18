//! Read-only governance and reference projections consumed by claim-context lenses.

use super::codemap::CodeMapReader;
use super::codemap_handle::IndexError;
use crate::db::reader::selectors::select_detail_with_path;
use crate::db::reader::{CanonicalOwnerCard, SelectorError};
use crate::lint_config::LintConfig;
use crate::models::details::NodeDetailKey;
use acdd_core::response::Detail;
use serde_json::{json, Value};
use std::collections::BTreeMap;

impl CodeMapReader {
    /// Canonical owners of the active `single_owner` rules relevant to `scope` (all rules when `scope` is empty).
    pub fn canonical_owners(
        &self,
        lint: Option<&LintConfig>,
        scope: &[String],
    ) -> Result<Vec<CanonicalOwnerCard>, IndexError> {
        #[cfg(not(feature = "lint"))]
        {
            let _ = (lint, scope);
            Ok(Vec::new())
        }
        #[cfg(feature = "lint")]
        {
            use crate::db::reader::governance::{canonical_owners, load_governance};
            let validated = load_governance(self.conn(), lint).map_err(IndexError::from_anyhow)?;
            canonical_owners(self.conn(), &validated, scope).map_err(IndexError::from_anyhow)
        }
    }

    /// Compact signature outlines of reference `selectors` in request order, each distinct selector resolved once by
    /// the canonical `acdd read --selector` resolver; a selector resolving to no or several declarations yields
    /// `{"selector", "unresolved": true}`.
    pub fn reference_outlines(
        &self,
        selectors: &[String],
        max_sig_chars: usize,
    ) -> Result<Vec<Value>, IndexError> {
        let mut resolved: BTreeMap<&str, Value> = BTreeMap::new();
        let mut outlines = Vec::with_capacity(selectors.len());
        for selector in selectors {
            if !resolved.contains_key(selector.as_str()) {
                let outline = match select_detail_with_path(
                    self.conn(),
                    selector,
                    None,
                    Detail::Full,
                ) {
                    Ok(node) => {
                        let details = match &node["details"] {
                            Value::String(text) => {
                                serde_json::from_str(text).unwrap_or(Value::Null)
                            }
                            other => other.clone(),
                        };
                        let signature = details[NodeDetailKey::SIGNATURE]
                            .as_str()
                            .unwrap_or_default();
                        json!({"selector": selector, "qualname": node["qualname"], "line": node["line"],
                            "end_line": node["end_line"], "signature": signature.chars().take(max_sig_chars).collect::<String>()})
                    }
                    Err(err) if err.is::<SelectorError>() => {
                        json!({ "selector": selector, "unresolved": true })
                    }
                    Err(err) => return Err(IndexError::from_anyhow(err)),
                };
                resolved.insert(selector, outline);
            }
            outlines.push(resolved[selector.as_str()].clone());
        }
        Ok(outlines)
    }
}
