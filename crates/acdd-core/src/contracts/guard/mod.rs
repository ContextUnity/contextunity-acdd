//! Pure guard policy decision point (PDP) contracts for taint, effects, and floor precedence.

mod effect;
mod verdict;

pub use effect::{GuardEffect, GuardRuleId};
pub use verdict::{
    evaluate_guard, GuardDecision, GuardPolicy, GuardRequest, GuardRule, GuardRuleKind,
    GuardVerdict, TaintClass,
};
