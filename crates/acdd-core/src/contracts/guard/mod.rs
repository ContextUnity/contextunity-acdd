//! Pure guard policy decision point (PDP) contracts for taint, effects, floor precedence,
//! and hidden-Unicode / control-plane / skill diff scanning.

mod diff;
mod effect;
mod unicode;
mod verdict;

pub use diff::{
    scan_guard_diff, GuardDiffChangeKind, GuardDiffEntry, GuardDiffFinding, GuardDiffFindingKind,
    GuardDiffInput, GuardDiffReport,
};
pub use effect::{GuardEffect, GuardRuleId};
pub use unicode::HiddenUnicodeKind;
pub use verdict::{
    evaluate_guard, GuardDecision, GuardPolicy, GuardRequest, GuardRule, GuardRuleKind,
    GuardVerdict, TaintClass,
};
