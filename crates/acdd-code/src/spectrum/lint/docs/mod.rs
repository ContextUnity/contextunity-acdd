//! Documentation integrity, symbol-claim verification, and rule-catalog lint checks.

pub(crate) mod catalog;
mod claims;
mod invariants;

pub(crate) use claims::{
    collect_claim_refs_from_details, is_document_link_target, load_symbol_claim_targets_for_paths,
    match_symbol_claim, DocIntegrityFinding, SymbolClaimRef, SymbolClaimTargets,
    TargetCandidateNode,
};
pub(crate) use invariants::{
    collect_scoped_doc_findings, document_diagnostics_paged, evaluate_doc_integrity_rule,
    evaluate_docs_lint,
};
