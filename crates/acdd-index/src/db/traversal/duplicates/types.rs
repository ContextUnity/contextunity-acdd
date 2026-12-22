use crate::languages::dependency_registry::DependencyRegistry;
use crate::models::tags::NodeKind;
use crate::models::StatementFingerprint;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::collections::HashSet;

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
    /// Declared `async`: a callable is only offered for reuse to one of the same parity.
    pub(crate) is_async: bool,
    /// Rust visibility restriction (`None`: unrestricted or not Rust), see `effective_restriction`.
    pub(crate) restriction: Option<String>,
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

/// Persisted Rust visibility as a restriction: `pub(..)` keeps its scope, bare `pub` (`is_public`) is unrestricted
/// (`None`), and a declaration persisting neither fact is private, i.e. `self`.
pub(super) fn effective_restriction(is_public: bool, restricted: Option<&str>) -> Option<String> {
    restricted
        .map(str::to_owned)
        .or_else(|| (!is_public).then(|| "self".to_owned()))
}

/// Namespace of the module declaring a callable: its qualified name minus the callable and, for methods, the type.
fn declaring_module(candidate: &DuplicateCandidate) -> &str {
    let depth = if candidate.kind == NodeKind::Method.as_str() {
        2
    } else {
        1
    };
    (0..depth).fold(candidate.qualname.as_str(), |name, _| {
        name.rsplit_once('.').map_or("", |(parent, _)| parent)
    })
}

/// Whether a probe can use an owner: its persisted visibility restriction must admit the probe's module (a
/// restriction never leaves its package) and an unrestricted owner in another manifest package needs a declared
/// dependency. Unknown facts (no registry, no manifest package or library name, trait impl members) keep the hint.
pub(super) fn owner_reachable(
    registry: Option<&DependencyRegistry>,
    probe: &DuplicateCandidate,
    owner: &DuplicateCandidate,
) -> bool {
    if owner.impl_trait.is_some() {
        return true;
    }
    if let Some(restriction) = owner.restriction.as_deref() {
        if let Some(profile) = crate::languages::for_path(std::path::Path::new(&owner.path)) {
            if !profile.visibility_restriction_admits(
                restriction,
                declaring_module(owner),
                &owner.path,
                &probe.qualname,
            ) {
                return false;
            }
        }
    }
    let Some(registry) = registry else {
        return true;
    };
    let (Some((family, owner_scope, Some(package))), Some((_, probe_scope, _))) = (
        registry.package_for_file(&owner.path),
        registry.package_for_file(&probe.path),
    ) else {
        return true;
    };
    probe_scope == owner_scope || registry.declares_for_path(family, &probe.path, package)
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
    /// Restrict the pool to test code (tests compare only with tests); `false` keeps the scope-derived pool.
    pub(crate) tests_only: bool,
    /// Manifest facts gating reuse hints to owners the probe package can depend on; `None` keeps every hint.
    pub(crate) registry: Option<&'a DependencyRegistry>,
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

/// Content hash of a statement run: the key exact and block clones are matched by.
pub(super) fn hash_statement_slice(stmts: &[StatementFingerprint]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for stmt in stmts {
        hasher.update(stmt.hash.to_le_bytes());
        hasher.update(stmt.token_count.to_le_bytes());
    }
    hasher.finalize().into()
}

pub(super) struct PreparedDupCandidate {
    pub(super) body_hash: Option<[u8; 32]>,
    pub(super) statements: Vec<StatementFingerprint>,
}

pub(super) fn dedup_sort_and_count_locations(
    candidates: &[DuplicateCandidate],
    mut raw: Vec<DuplicateLocation>,
    counted_duplicate_locations: &mut HashSet<(String, usize)>,
) -> Option<(Vec<DuplicateLocation>, usize)> {
    let mut unique = Vec::new();
    let mut seen = HashSet::new();
    for loc in raw.drain(..) {
        if seen.insert((candidates[loc.candidate_idx].path.as_str(), loc.line)) {
            unique.push(loc);
        }
    }
    if unique.len() < 2 {
        return None;
    }
    unique.sort_by(|a, b| {
        candidates[a.candidate_idx]
            .path
            .cmp(&candidates[b.candidate_idx].path)
            .then_with(|| a.line.cmp(&b.line))
    });
    let dup_count = unique[1..]
        .iter()
        .filter(|loc| {
            counted_duplicate_locations
                .insert((candidates[loc.candidate_idx].path.clone(), loc.line))
        })
        .count();
    Some((unique, dup_count))
}
