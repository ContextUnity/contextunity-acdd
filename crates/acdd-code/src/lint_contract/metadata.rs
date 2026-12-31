//! Rule classification: the single owner of score-axis routing and dominance ranking.

pub use acdd_core::contracts::facts::ScoreAxisId;

use crate::lint_contract::rule::ArchRuleSpec;
use crate::lint_contract::settings::BuiltinRuleId;
use serde::{Deserialize, Serialize};

/// Which finding wins when several rules fire on the same `(path, symbol)`: lower variants dominate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DominanceRank {
    DeadTails,
    Visibility,
    Shape,
}

/// Axis and optional dominance rank of one rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleMetadata {
    pub axis: ScoreAxisId,
    pub dominance: Option<DominanceRank>,
}

impl BuiltinRuleId {
    /// Score axis and dominance rank of this built-in rule.
    pub const fn metadata(self) -> RuleMetadata {
        use BuiltinRuleId as R;
        use DominanceRank as D;
        use ScoreAxisId as A;
        let (axis, dominance) = match self {
            R::SyntaxFileProdLinesExceeded
            | R::SyntaxCognitiveComplexityExceeded
            | R::DesignDepthWideDirectory
            | R::DesignDepthTangle
            | R::CyclesScc
            | R::SyntaxIntraCrateTypeHomonym => (A::ModularityCohesion, None),
            R::DesignDepthShallowModule
            | R::DesignDepthPassThrough
            | R::DesignDepthFieldLeak
            | R::DesignDepthTestOnlyParam
            | R::DesignDepthExtractedStateCarrier => (A::ApiEncapsulation, Some(D::Shape)),
            R::DesignDepthOverWideVisibility => (A::ApiEncapsulation, Some(D::Visibility)),
            R::DeadTailsUnreachable
            | R::DeadTailsPhantomTested
            | R::DeadTailsDanglingCall
            | R::DeadTailsUnusedPublicApi => (A::DuplicationDeadWeight, Some(D::DeadTails)),
            R::DuplicatesExact
            | R::DuplicatesBlock
            | R::DuplicatesSimilar
            | R::DuplicatesReuseHint
            | R::DuplicatesParallelHelper
            | R::DuplicatesSignatureHomonym => (A::DuplicationDeadWeight, None),
            R::SyntaxTestFileLinesExceeded
            | R::SyntaxTestFunctionLinesExceeded
            | R::SyntaxTestStrength
            | R::SyntaxWeakenedAssertion
            | R::SyntaxTestWithoutProductionPath => (A::TestSignalIsolation, None),
            R::DocsStoredError
            | R::DocsBrokenSymbolClaim
            | R::DocsStaleSymbolRange
            | R::DocsDuplicateInvariant
            | R::DocsOrphanInvariant
            | R::DocsInvariantWithoutTestReach
            | R::DocsInvalidArchRule
            | R::DocsDuplicateRuleId
            | R::DocsUnusedArchZone => (A::BoundaryDocAlignment, None),
            R::SyntaxParse
            | R::SyntaxParseGap
            | R::SyntaxFactBudgetExceeded
            | R::SyntaxSuppressionGrowth
            | R::SyntaxSpecialCase
            | R::SyntaxReachableStub
            | R::SyntaxAlwaysTrueEquality
            | R::SyntaxSwallowedError
            | R::UnresolvedImport => (A::AgentIntegrityErrorHygiene, None),
            R::PerfNoIoInLoop => (A::Performance, None),
        };
        RuleMetadata { axis, dominance }
    }
}

impl ArchRuleSpec {
    /// Score axis of this repository rule: its declared `axis`, else `Performance` for loop-site rules, else
    /// the boundary axis every other architecture rule defaults to.
    pub fn metadata(&self) -> RuleMetadata {
        let axis = if let Some(axis) = self.common.axis {
            axis
        } else if self.in_loop.is_some() {
            ScoreAxisId::Performance
        } else {
            ScoreAxisId::BoundaryDocAlignment
        };
        RuleMetadata {
            axis,
            dominance: None,
        }
    }
}
