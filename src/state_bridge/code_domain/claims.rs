//! Thin host adapter for `code.claims` delegating to `acdd-code` over [`SubprocessCodeProvider`].

use super::super::common::{code_provider_for, resolve_worktree_adapter};
use super::common::CodeDomainProvider;
use acdd_core::ports::code_client::{
    CodeProviderClient, CodeRequest, CodeResponse, DomainCheckSpecWire, EffectiveAdapterWire,
    SymbolClaimEntryWire, SymbolClaimWire,
};
use acdd_core::ports::{DomainCheckOutcome, DomainCheckReq, FreshnessObservation};
use anyhow::Result;
use serde_json::Value;

fn parse_single_claim(e: &Value) -> SymbolClaimEntryWire {
    match e {
        Value::String(s) if !s.trim().is_empty() => {
            let sym = s.trim().to_owned();
            SymbolClaimEntryWire::Valid(SymbolClaimWire {
                path: None,
                symbol: sym.clone(),
                raw: sym,
            })
        }
        Value::Object(m) => match m.get("symbol").and_then(Value::as_str).map(str::trim) {
            Some(sym) if !sym.is_empty() => {
                let path = match m.get("path") {
                    None | Some(Value::Null) => None,
                    Some(Value::String(p)) if !p.trim().is_empty() => Some(p.trim().to_owned()),
                    _ => {
                        return SymbolClaimEntryWire::Malformed {
                            reason: "invalid symbol path".to_owned(),
                        };
                    }
                };
                let raw = path
                    .as_deref()
                    .map_or_else(|| sym.to_owned(), |p| format!("{p}::{sym}"));
                SymbolClaimEntryWire::Valid(SymbolClaimWire {
                    path,
                    symbol: sym.to_owned(),
                    raw,
                })
            }
            _ => SymbolClaimEntryWire::Malformed {
                reason: "missing or invalid symbol name".to_owned(),
            },
        },
        _ => SymbolClaimEntryWire::Malformed {
            reason: "malformed symbol citation".to_owned(),
        },
    }
}

fn parse_symbol_claims(params: &Value) -> Result<Vec<SymbolClaimEntryWire>, String> {
    let Some(symbols_val) = params.get("symbols") else {
        return Ok(Vec::new());
    };
    let Some(arr) = symbols_val.as_array() else {
        return Err("expected 'symbols' to be an array".to_owned());
    };
    Ok(arr.iter().map(parse_single_claim).collect())
}

impl CodeDomainProvider {
    fn claims_adapter(&self, req: &DomainCheckReq) -> Result<EffectiveAdapterWire> {
        Ok(EffectiveAdapterWire::from_adapter(
            &resolve_worktree_adapter(&self.root, &req.worktree, &self.config)?,
        ))
    }

    pub(super) fn observe_claims_freshness(
        &self,
        req: &DomainCheckReq,
    ) -> Result<FreshnessObservation> {
        let client = code_provider_for(&self.root, &req.worktree, self.code_db.as_deref());
        let resp = client.call(&CodeRequest::ObserveFreshness {
            spec: DomainCheckSpecWire::CodeClaims { claims: Vec::new() },
            adapter: self.claims_adapter(req)?,
            req: req.clone(),
        })?;
        match resp {
            CodeResponse::FreshnessObservation(obs) => Ok(obs),
            other => anyhow::bail!("unexpected code.claims freshness response: {other:?}"),
        }
    }

    pub(super) fn run_claims_check(
        &self,
        params: &Value,
        req: &DomainCheckReq,
    ) -> Result<DomainCheckOutcome> {
        let claims = match parse_symbol_claims(params) {
            Ok(c) => c,
            Err(reason) => {
                return Ok(DomainCheckOutcome::Failed {
                    summary: format!("CLAIM_HELD: malformed code.claims payload ({reason})"),
                    diagnostics: vec![format!("[CLAIM_HELD] {reason}")],
                });
            }
        };
        let client = code_provider_for(&self.root, &req.worktree, self.code_db.as_deref());
        let resp = client.call(&CodeRequest::RunDomainCheck {
            spec: DomainCheckSpecWire::CodeClaims { claims },
            adapter: self.claims_adapter(req)?,
            req: req.clone(),
        })?;
        match resp {
            CodeResponse::DomainCheckOutcome(outcome) => Ok(outcome),
            other => anyhow::bail!("unexpected code.claims response: {other:?}"),
        }
    }
}
