use crate::models::StatementFingerprint;
use std::collections::BTreeSet;

#[cfg(feature = "lint")]
pub(crate) use acdd_lint::DUPLICATE_MIN_LINES;
#[cfg(feature = "lint")]
use acdd_lint::{DUPLICATE_HINT_PERCENT, DUPLICATE_SIMILAR_PERCENT};
// Lint rule defaults owned by `acdd_lint`; a binary without the `lint` feature keeps the same values.
#[cfg(not(feature = "lint"))]
pub(crate) const DUPLICATE_MIN_LINES: usize = 5;
#[cfg(not(feature = "lint"))]
const DUPLICATE_SIMILAR_PERCENT: usize = 80;
#[cfg(not(feature = "lint"))]
const DUPLICATE_HINT_PERCENT: usize = 45;

pub(crate) struct FileDuplicateGroup {
    pub(crate) digest: String,
    pub(crate) size_bytes: u64,
    pub(crate) locations: Vec<String>,
}

pub(crate) struct DuplicateCandidate {
    pub(crate) name: String,
    pub(crate) qualname: String,
    pub(crate) kind: String,
    pub(crate) line: usize,
    pub(crate) end_line: usize,
    pub(crate) path: String,
    pub(crate) signature: String,
    pub(crate) inbound_callers: usize,
    pub(crate) impl_trait: Option<String>,
    pub(crate) is_standard_mapper_impl: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct DuplicateLocation {
    pub(crate) candidate_idx: usize,
    pub(crate) line: usize,
    pub(crate) end_line: usize,
}

/// How the members of a duplicate group match; each kind is reported by its own built-in rule.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum MatchType {
    Exact,
    Block,
    Similar,
}

impl MatchType {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Block => "block",
            Self::Similar => "similar",
        }
    }
}

pub(crate) struct DuplicateGroup {
    pub(crate) rep_idx: usize,
    pub(crate) line_count: usize,
    pub(crate) match_type: MatchType,
    pub(crate) locations: Vec<DuplicateLocation>,
    pub(crate) duplicated_lines: usize,
}

/// Graph-ranked partial-similarity (`0.45..0.80`) reuse hint pointing to an existing canonical owner.
#[derive(Debug, Clone)]
pub(crate) struct ReuseHint {
    pub(crate) probe_name: String,
    pub(crate) probe_path: String,
    pub(crate) probe_line: usize,
    pub(crate) owner_name: String,
    pub(crate) owner_path: String,
    pub(crate) owner_line: usize,
    pub(crate) owner_signature: String,
    pub(crate) inbound_callers: usize,
    pub(crate) similarity: f64,
}

/// Live in-memory file overlay injected into canonical symbol duplicate scanning.
pub(crate) struct LiveDuplicateFile<'a> {
    pub(crate) path: &'a str,
    pub(crate) typed: &'a crate::typed_facts::TypedFacts,
    pub(crate) unchanged_callables:
        Option<&'a std::collections::HashSet<super::baseline::BaselineCallableEntry>>,
}

/// Unified request for asymmetric Probe-vs-Workspace duplicate scanning.
pub(crate) struct DuplicateScanRequest<'a> {
    pub(crate) scope: &'a str,
    pub(crate) probe_paths: Option<&'a [String]>,
    pub(crate) thresholds: DuplicateThresholds,
}

/// Named duplicate-detection thresholds; lint `settings:` override the defaults when the `lint` feature is compiled.
#[derive(Clone, Copy)]
pub(crate) struct DuplicateThresholds {
    pub(crate) min_lines: usize,
    pub(crate) similar_percent: usize,
    pub(crate) hint_percent: usize,
}

impl Default for DuplicateThresholds {
    fn default() -> Self {
        Self {
            min_lines: DUPLICATE_MIN_LINES,
            similar_percent: DUPLICATE_SIMILAR_PERCENT,
            hint_percent: DUPLICATE_HINT_PERCENT,
        }
    }
}

pub(crate) struct SymbolDuplicateReport {
    pub(crate) candidates: Vec<DuplicateCandidate>,
    pub(crate) candidate_statements: Vec<Vec<StatementFingerprint>>,
    pub(crate) groups: Vec<DuplicateGroup>,
    pub(crate) reuse_hints: Vec<ReuseHint>,
    pub(crate) total_duplicated_lines: usize,
    pub(crate) stale_files: BTreeSet<String>,
}

pub(super) fn effective_stmt_hash(s: &StatementFingerprint, use_skeleton: bool) -> u64 {
    if use_skeleton && s.skeleton_hash != 0 {
        s.skeleton_hash
    } else {
        s.hash
    }
}

pub(super) fn path_matches_probe(path: &str, scope: &str, probe_paths: Option<&[String]>) -> bool {
    if let Some(paths) = probe_paths {
        if !paths.is_empty() {
            return paths.iter().any(|p| {
                let p = p.trim_end_matches('/');
                path == p || path.starts_with(&format!("{p}/"))
            });
        }
    }
    if scope.is_empty() {
        return true;
    }
    let s = scope.trim_end_matches('/');
    path == s || path.starts_with(&format!("{s}/"))
}
