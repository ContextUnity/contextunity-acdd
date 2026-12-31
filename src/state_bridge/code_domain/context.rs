//! Thin host adapter for `code.symbols`, `code.tests`, and `code.external_callers` context lenses.

use super::super::common::{code_provider_for, resolve_worktree_adapter};
use super::common::CodeDomainProvider;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::ports::code_client::{
    CanonicalOwnerWire, CodeProviderClient, CodeRequest, CodeResponse, ContextLensReqWire,
    ContextLensRespWire, EffectiveAdapterWire, ReferenceOutlineWire, SymbolDiscoveryWire,
    TestDiscoveryWire,
};
use acdd_core::ports::DomainContextReq;
use acdd_state::context::budget::pack_json_lens;
use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SymbolsLensParams {
    #[serde(default)]
    reference_patterns: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyLensParams {}

fn parse_symbols_params(params: &Value) -> Result<SymbolsLensParams> {
    if params.is_null() {
        return Ok(SymbolsLensParams::default());
    }
    serde_json::from_value(params.clone()).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid code.symbols parameters: {err}"),
        )
        .into()
    })
}

fn ensure_empty_params(lens: &str, params: &Value) -> Result<()> {
    if params.is_null() {
        return Ok(());
    }
    let _: EmptyLensParams = serde_json::from_value(params.clone()).map_err(|err| {
        AcddError::new(
            ErrorCode::WorkflowSchemaInvalid,
            format!("invalid {lens} parameters: {err}"),
        )
    })?;
    Ok(())
}

fn push_guidance_entries(
    reference_outlines: Vec<ReferenceOutlineWire>,
    canonical_owners: Vec<CanonicalOwnerWire>,
    scored: &mut Vec<(u64, Value)>,
) {
    let mut guidance_idx = 0usize;
    for outline in reference_outlines {
        let score = u64::MAX >> guidance_idx.min(63);
        guidance_idx += 1;
        let val = match outline {
            ReferenceOutlineWire::Resolved {
                selector,
                qualname,
                line,
                end_line,
                signature,
            } => json!({
                "section": "reference_outlines",
                "selector": selector,
                "qualname": qualname,
                "line": line,
                "end_line": end_line,
                "signature": signature,
            }),
            ReferenceOutlineWire::Unresolved { selector } => json!({
                "section": "reference_outlines",
                "selector": selector,
                "unresolved": true,
            }),
        };
        scored.push((score, val));
    }
    for owner in canonical_owners {
        let CanonicalOwnerWire {
            rule,
            owners,
            concern,
        } = owner;
        let score = u64::MAX >> guidance_idx.min(63);
        guidance_idx += 1;
        let mut obj = json!({
            "section": "canonical_owners",
            "rule": rule,
            "owners": owners,
        });
        if let Some(c) = concern {
            obj["concern"] = json!(c);
        }
        scored.push((score, obj));
    }
}

impl CodeDomainProvider {
    fn context_adapter(&self, req: &DomainContextReq) -> Result<EffectiveAdapterWire> {
        Ok(EffectiveAdapterWire::from_adapter(
            &resolve_worktree_adapter(&self.root, &req.worktree, &self.config)?,
        ))
    }

    fn call_lens(
        &self,
        req: &DomainContextReq,
        wire_req: ContextLensReqWire,
    ) -> Result<ContextLensRespWire> {
        let client = code_provider_for(&self.root, &req.worktree, self.code_db.as_deref());
        match client.call(&CodeRequest::ContextLens { req: wire_req })? {
            CodeResponse::ContextLens(resp) => Ok(resp),
            other => anyhow::bail!("unexpected code context lens response: {other:?}"),
        }
    }

    pub(super) fn provide_symbols(&self, req: &DomainContextReq) -> Result<Value> {
        let parsed = parse_symbols_params(&req.params)?;
        let resp = self.call_lens(
            req,
            ContextLensReqWire::CodeSymbols {
                workspace_root: self.root.clone(),
                worktree: req.worktree.clone(),
                admitted_scope: req.admitted_scope.clone(),
                baseline_ref: req.baseline_ref.clone(),
                target: req.target.clone(),
                citation_text: req.citation_text.clone(),
                reference_patterns: parsed.reference_patterns,
                max_bytes: req.max_bytes,
                path_policy: req.path_policy.clone(),
                adapter: self.context_adapter(req)?,
            },
        )?;
        match resp {
            ContextLensRespWire::CodeSymbols {
                reference_outlines,
                canonical_owners,
                items,
            } => {
                let mut scored: Vec<(u64, Value)> = Vec::new();
                push_guidance_entries(reference_outlines, canonical_owners, &mut scored);
                for item in items {
                    let mut obj = json!({
                        "qualname": item.qualname,
                        "line": item.line,
                        "end_line": item.end_line,
                        "signature": item.signature,
                    });
                    if let Some(p) = item.path {
                        obj["path"] = json!(p);
                    }
                    if let Some(c) = item.callers {
                        obj["callers"] = json!(c);
                    }
                    if let Some(SymbolDiscoveryWire::RepoRrf) = item.discovery {
                        obj["discovery"] = json!("repo_rrf");
                    }
                    scored.push((item.score, obj));
                }
                Ok(pack_json_lens(
                    [("kind", json!("symbols"))],
                    scored.into_iter(),
                    req.max_bytes,
                )
                .0)
            }
            other => anyhow::bail!("unexpected code.symbols response: {other:?}"),
        }
    }

    fn call_empty_param_lens(
        &self,
        lens: &str,
        req: &DomainContextReq,
        wire_req: ContextLensReqWire,
    ) -> Result<ContextLensRespWire> {
        ensure_empty_params(lens, &req.params)?;
        self.call_lens(req, wire_req)
    }

    pub(super) fn provide_tests(&self, req: &DomainContextReq) -> Result<Value> {
        let resp = self.call_empty_param_lens(
            "code.tests",
            req,
            ContextLensReqWire::CodeTests {
                workspace_root: self.root.clone(),
                worktree: req.worktree.clone(),
                admitted_scope: req.admitted_scope.clone(),
                baseline_ref: req.baseline_ref.clone(),
                target: req.target.clone(),
                max_bytes: req.max_bytes,
                path_policy: req.path_policy.clone(),
                adapter: self.context_adapter(req)?,
            },
        )?;
        match resp {
            ContextLensRespWire::CodeTests { items } => {
                let scored = items.into_iter().map(|i| {
                    let discovery = match i.discovery {
                        TestDiscoveryWire::Graph => "graph",
                        TestDiscoveryWire::LiveAst => "live_ast",
                    };
                    (
                        i.score,
                        json!({
                            "path": i.path,
                            "name": i.name,
                            "qualname": i.qualname,
                            "line": i.line,
                            "discovery": discovery,
                        }),
                    )
                });
                Ok(pack_json_lens([("kind", json!("tests"))], scored, req.max_bytes).0)
            }
            other => anyhow::bail!("unexpected code.tests response: {other:?}"),
        }
    }

    pub(super) fn provide_external_callers(&self, req: &DomainContextReq) -> Result<Value> {
        let resp = self.call_empty_param_lens(
            "code.external_callers",
            req,
            ContextLensReqWire::CodeExternalCallers {
                workspace_root: self.root.clone(),
                worktree: req.worktree.clone(),
                admitted_scope: req.admitted_scope.clone(),
                baseline_ref: req.baseline_ref.clone(),
                target: req.target.clone(),
                max_bytes: req.max_bytes,
                path_policy: req.path_policy.clone(),
                adapter: self.context_adapter(req)?,
            },
        )?;
        match resp {
            ContextLensRespWire::CodeExternalCallers {
                items,
                total,
                truncated,
            } => {
                let scored = items.into_iter().map(|i| {
                    let mut obj = json!({
                        "path": i.path,
                        "symbol": i.symbol,
                        "signature_changed": i.signature_changed,
                        "external_callers": i.external_callers,
                    });
                    if let Some(ext_total) = i.external_callers_total {
                        obj["external_callers_total"] = json!(ext_total);
                    }
                    (i.score, obj)
                });
                let (mut packed, _) =
                    pack_json_lens([("kind", json!("external_callers"))], scored, req.max_bytes);
                if packed
                    .get("total")
                    .and_then(Value::as_u64)
                    .is_some_and(|t| usize::try_from(t).unwrap_or(0) < total)
                {
                    packed["total"] = json!(total);
                }
                if truncated {
                    packed["truncated"] = json!(true);
                }
                Ok(packed)
            }
            other => anyhow::bail!("unexpected code.external_callers response: {other:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use acdd_core::contracts::facts::TestRole;

    fn is_test_case_role(details: &Value) -> bool {
        details
            .get("test_role")
            .and_then(Value::as_str)
            .and_then(TestRole::parse)
            == Some(TestRole::TestCase)
    }

    #[test]
    fn test_role_matches_only_the_typed_test_case_variant() {
        for (role, expected) in [
            (json!("test_case"), true),
            (json!("test_helper"), false),
            (json!("TEST_CASE"), false),
            (json!("test_case "), false),
            (json!(7), false),
            (Value::Null, false),
        ] {
            assert_eq!(is_test_case_role(&json!({ "test_role": role })), expected);
        }
    }

    #[test]
    fn symbols_and_empty_params_reject_unknown_keys() {
        let sym_err = parse_symbols_params(&json!({ "bogus": 1 }))
            .err()
            .expect("unknown key rejected")
            .downcast::<AcddError>()
            .expect("AcddError");
        assert_eq!(sym_err.code, ErrorCode::WorkflowSchemaInvalid);
        assert!(
            sym_err.message.contains("unknown field `bogus`"),
            "{}",
            sym_err.message
        );
        let parsed = parse_symbols_params(&json!({ "reference_patterns": ["foo"] })).unwrap();
        assert_eq!(parsed.reference_patterns, vec!["foo".to_owned()]);
        assert!(parse_symbols_params(&Value::Null)
            .unwrap()
            .reference_patterns
            .is_empty());
        let empty_err = ensure_empty_params("code.tests", &json!({ "extra": true }))
            .unwrap_err()
            .downcast::<AcddError>()
            .expect("AcddError");
        assert_eq!(empty_err.code, ErrorCode::WorkflowSchemaInvalid);
        assert!(
            empty_err.message.contains("unknown field `extra`"),
            "{}",
            empty_err.message
        );
        assert_eq!(ensure_empty_params("code.tests", &Value::Null).unwrap(), ());
        assert_eq!(ensure_empty_params("code.tests", &json!({})).unwrap(), ());
    }
}
