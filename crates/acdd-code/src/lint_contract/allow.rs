//! The lint allow baseline file and the deferred public-seam matching shared by lint gates.

use acdd_core::contracts::ids::RuleId;
use acdd_core::errors::{AcddError, ErrorCode};
use acdd_core::path_policy::normalize_rel_path;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Default workspace-relative path to the operator-regenerated lint allow baseline.
pub const DEFAULT_LINT_ALLOW_PATH: &str = ".acdd/lint/allow.yaml";
/// Filename excluded from `load_lint_architecture` rule merging inside `lint_dirs`.
pub(crate) const LINT_ALLOW_FILE_NAME: &str = "allow.yaml";

const fn default_allow_version() -> u32 {
    LintAllowFile::VERSION
}

/// Line-independent stable key for a single accepted lint finding in `.acdd/lint/allow.yaml`.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct LintAllowEntry {
    pub rule_id: RuleId,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Enclosing callable (loop owner) the entry is scoped to, e.g. `Server::admit`; unset matches any caller.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller: Option<String>,
    /// Owner-accepted reason the finding stays; `--write-allow` carries it over to the regenerated entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// How an allow entry accepted a finding: a scoped, reasoned exception or a legacy un-scoped omission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AllowStatus {
    SuppressedDocumented,
    SuppressedLegacy,
}

impl LintAllowEntry {
    /// Whether a finding raised in `caller` (a dotted indexed qualname) falls inside this entry's caller scope.
    pub fn covers_caller(&self, caller: Option<&str>) -> bool {
        self.caller.as_deref().is_none_or(|want| {
            let want = want.replace("::", ".");
            caller.is_some_and(|c| {
                c == want || c.strip_suffix(&want).is_some_and(|p| p.ends_with('.'))
            })
        })
    }

    /// Documented entries carry both a caller scope and a reason; every other entry is legacy.
    pub const fn status(&self) -> AllowStatus {
        if self.caller.is_some() && self.reason.is_some() {
            AllowStatus::SuppressedDocumented
        } else {
            AllowStatus::SuppressedLegacy
        }
    }

    /// Construct a normalized allow-baseline entry excluding line numbers.
    pub fn from_parts(
        rule_id: RuleId,
        path: &str,
        symbol: Option<&str>,
        target: Option<&str>,
    ) -> Self {
        let trim_opt = |v: Option<&str>| {
            v.map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let p = path.trim();
        Self {
            rule_id,
            path: normalize_rel_path(p).unwrap_or_else(|| p.to_owned()),
            symbol: trim_opt(symbol),
            target: trim_opt(target),
            caller: None,
            reason: None,
        }
    }

    /// The line-independent finding this entry accepts, without its reason.
    pub fn finding(&self) -> Self {
        Self {
            reason: None,
            ..self.clone()
        }
    }

    /// Validate entry fields fail-closed.
    pub fn validate(&self) -> Result<(), AcddError> {
        if normalize_rel_path(&self.path).is_none() {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "lint allow entry 'path' must be normalized relative, got '{}'",
                    self.path
                ),
            ));
        }
        if [&self.symbol, &self.target, &self.caller, &self.reason]
            .into_iter()
            .any(|v| v.as_deref().is_some_and(|s| s.trim().is_empty()))
        {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                "lint allow entry 'symbol'/'target'/'caller'/'reason' must not be empty",
            ));
        }
        Ok(())
    }
}

/// Operator-regenerated baseline of accepted lint findings (`.acdd/lint/allow.yaml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintAllowFile {
    #[serde(default = "default_allow_version")]
    pub version: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<LintAllowEntry>,
}

impl Default for LintAllowFile {
    fn default() -> Self {
        Self {
            version: Self::VERSION,
            entries: Vec::new(),
        }
    }
}

impl LintAllowFile {
    const VERSION: u32 =
        acdd_core::config::versions::SchemaVersionRegistry::LINT_ALLOW_SCHEMA_VERSION;

    /// Construct a normalized, deterministically sorted allow baseline from raw entries, keeping
    /// one entry per finding: an explicit reason wins over a reasonless copy, and among
    /// conflicting reasons the lexicographically first one. Reason text is kept verbatim.
    pub fn from_entries(mut entries: Vec<LintAllowEntry>) -> Self {
        for e in &mut entries {
            *e = LintAllowEntry {
                caller: e.caller.take(),
                reason: e.reason.take(),
                ..LintAllowEntry::from_parts(
                    e.rule_id.clone(),
                    &e.path,
                    e.symbol.as_deref(),
                    e.target.as_deref(),
                )
            };
        }
        entries.sort_by_cached_key(|e| (e.finding(), e.reason.is_none(), e.reason.clone()));
        entries.dedup_by(|a, b| a.finding() == b.finding());
        Self {
            version: Self::VERSION,
            entries,
        }
    }

    /// Parse and strictly validate a YAML allow-baseline payload.
    pub fn parse_yaml(yaml: &str) -> Result<Self, AcddError> {
        let parsed: Self = serde_yaml::from_str(yaml).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("invalid lint allow file: {err}"),
            )
        })?;
        parsed.validate()?;
        Ok(Self::from_entries(parsed.entries))
    }

    /// Validate schema version and every entry fail-closed.
    pub fn validate(&self) -> Result<(), AcddError> {
        if self.version != Self::VERSION {
            return Err(AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!(
                    "unsupported lint allow file version {}; expected {}",
                    self.version,
                    Self::VERSION
                ),
            ));
        }
        self.entries.iter().try_for_each(LintAllowEntry::validate)
    }

    /// Serialize to deterministic YAML after normalizing and sorting entries.
    pub fn to_yaml(&self) -> Result<String, AcddError> {
        self.validate()?;
        serde_yaml::to_string(&Self::from_entries(self.entries.clone())).map_err(|err| {
            AcddError::new(
                ErrorCode::WorkflowSchemaInvalid,
                format!("failed to serialize lint allow file: {err}"),
            )
        })
    }
}

fn seg_norm_eq(a: &str, b: &str) -> bool {
    a == b
        || (a.contains(['-', '_'])
            && b.contains(['-', '_'])
            && a.replace('-', "_") == b.replace('-', "_"))
}

fn segs_eq(a: &[&str], b: &[&str]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| seg_norm_eq(x, y))
}

/// Parse valid, non-wildcard blueprint `outgoing_seams` contract refs into path segments.
pub fn parse_deferred_seams(raw_seams: &[String]) -> Vec<Vec<&str>> {
    raw_seams
        .iter()
        .filter_map(|raw| {
            let t = raw.trim();
            if t.is_empty() || t.contains(|c: char| c.is_whitespace() || "*?{}()/\\".contains(c)) {
                return None;
            }
            let segs: Vec<&str> = t.split("::").flat_map(|p| p.split('.')).collect();
            let bad = segs.len() < 2
                || segs.iter().any(|s| {
                    s.is_empty()
                        || !s
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                })
                || segs.iter().all(|s| {
                    matches!(
                        *s,
                        "crate" | "crates" | "src" | "lib" | "mod" | "self" | "super" | "main"
                    )
                });
            (!bad).then_some(segs)
        })
        .collect()
}

/// Match an indexed symbol/export qualname against a parsed `outgoing_seams` segment slice.
pub fn qualname_matches_seam(qn: &str, pkg_ident: Option<&str>, seam: &[&str]) -> bool {
    let nsegs: Vec<&str> = qn.split('.').filter(|s| !s.is_empty()).collect();
    if nsegs.is_empty() || seam.is_empty() {
        return false;
    }
    if segs_eq(seam, &nsegs) {
        return true;
    }
    let after_src = nsegs
        .iter()
        .position(|&s| s == "src")
        .map(|i| &nsegs[i + 1..]);
    let after_lib = after_src
        .and_then(|r| {
            r.first()
                .filter(|&&s| matches!(s, "lib" | "main"))
                .map(|_| &r[1..])
        })
        .or_else(|| {
            nsegs
                .first()
                .filter(|&&s| matches!(s, "lib" | "main"))
                .map(|_| &nsegs[1..])
        });
    let local = |r: &[&str]| {
        !r.is_empty()
            && (after_src.is_some_and(|s| segs_eq(r, s))
                || after_lib.is_some_and(|s| segs_eq(r, s)))
    };
    if seam[0] == "crate" {
        return local(&seam[1..]);
    }
    let cdir = (nsegs.len() >= 2 && nsegs[0] == "crates").then_some(nsegs[1]);
    let cident = pkg_ident.or(cdir);
    (seam[0] == "crates"
        && seam.len() >= 3
        && cdir.is_some_and(|d| seg_norm_eq(d, seam[1]))
        && local(&seam[2..]))
        || (cident.is_some_and(|c| seg_norm_eq(c, seam[0])) && local(&seam[1..]))
        || (seam[0] != "crates" && local(seam))
}
